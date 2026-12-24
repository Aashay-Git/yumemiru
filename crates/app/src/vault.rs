//! Keeps what's saved about games readable only for this Windows account, through YumeMiru. One key locks everything. The
//! key itself is in `data/key.bin`, locked by Windows. On another PC or account it can't be opened, and saving starts anew.

use crate::{files, log};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use windows::core::w;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::*;
use yumemiru_core::store::Lock;

static KEY: OnceLock<Arc<Vault>> = OnceLock::new();

const NONCE: usize = 12;
const TAG: usize = 16;

pub struct Vault {
    aes: BCRYPT_KEY_HANDLE,
    marks: [u8; 32],
    /// Will it still be there next time?
    lasts: bool,
}

// The key is only read, which Windows allows from any thread.
unsafe impl Send for Vault {}
unsafe impl Sync for Vault {}

/// Locked or opened by Windows for this account.
fn windows_lock(b: &[u8], open: bool) -> Option<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as _ };
    let mut to = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if open {
            CryptUnprotectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).ok()?;
        } else {
            CryptProtectData(&from, w!("YumeMiru"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).ok()?;
        }
        let v = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(to.pbData as _)));
        Some(v)
    }
}

fn random(b: &mut [u8]) {
    let r = unsafe { BCryptGenRandom(None, b, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    assert!(r.is_ok(), "Windows gave no random numbers");
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    random(&mut b);
    b
}

/// A PIN, scrambled slowly, so that trying them all takes long.
pub fn scramble(pin: &str, salt: &str) -> [u8; 32] {
    let mut out = [0; 32];
    let r =
        unsafe { BCryptDeriveKeyPBKDF2(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(pin.as_bytes()), Some(salt.as_bytes()), 200_000, &mut out, 0) };
    assert!(r.is_ok(), "Windows can't scramble a PIN");
    out
}

/// A key that belongs to this one, for another purpose.
fn mix(key: &[u8], what: &[u8]) -> [u8; 32] {
    let mut out = [0; 32];
    let _ = unsafe { BCryptHash(BCRYPT_HMAC_SHA256_ALG_HANDLE, Some(key), what, &mut out) };
    out
}

impl Vault {
    fn new(key: &[u8]) -> Vault {
        let mut aes = BCRYPT_KEY_HANDLE::default();
        let r = unsafe { BCryptGenerateSymmetricKey(BCRYPT_AES_GCM_ALG_HANDLE, &mut aes, None, &mix(key, b"text"), 0) };
        assert!(r.is_ok(), "Windows can't lock files");
        Vault { aes, marks: mix(key, b"marks"), lasts: true }
    }

    /// `lock` is what Windows does for this account. `Err` is for the player, and then every key is still there.
    fn at(root: &Path, lock: impl Fn(&[u8], bool) -> Option<Vec<u8>>) -> Result<Vault, String> {
        let p = root.join("data/key.bin");
        let read = |p: &Path| files::read(p).map_err(|e| files::held(p, e));
        let opened = |b: &[u8]| lock(b, true).filter(|k| k.len() == 32);
        let here = read(&p)?;
        if let Some(k) = here.as_deref().and_then(opened) {
            return Ok(Vault::new(&k));
        }
        // This account may have been here before another one, and then its key was put aside.
        for old in files::others(&p, "key") {
            let Some(k) = read(&old)?.as_deref().and_then(opened) else { continue };
            log!("back on a Windows account that was here before");
            if here.is_some() {
                files::rename(&p, &files::aside(&p))?;
            }
            files::rename(&old, &p)?;
            return Ok(Vault::new(&k));
        }
        let mut k = [0; 32];
        random(&mut k);
        // When Windows can't lock anything right now, it couldn't open the old key either, so that one stays.
        let new = lock(&k, false);
        if here.is_some() && new.is_some() {
            log!("the saved files belong to another Windows account; starting anew");
            files::rename(&p, &files::aside(&p))?;
        }
        let _ = std::fs::create_dir_all(root.join("data"));
        let lasts = matches!(new.map(|b| files::write(&p, &b)), Some(Ok(())));
        if !lasts {
            log!("couldn't keep the key: what's saved now can't be read next time");
        }
        let mut v = Vault::new(&k);
        v.lasts = lasts;
        Ok(v)
    }

    fn cipher(&self, input: &[u8], nonce: &mut [u8], tag: &mut [u8], open: bool) -> Option<Vec<u8>> {
        let info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
            cbSize: size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
            dwInfoVersion: 1,
            pbNonce: nonce.as_mut_ptr(),
            cbNonce: nonce.len() as u32,
            pbTag: tag.as_mut_ptr(),
            cbTag: tag.len() as u32,
            ..Default::default()
        };
        let mut out = vec![0; input.len()];
        let mut n = 0;
        let info = Some(&info as *const _ as *const _);
        let r = unsafe {
            if open {
                BCryptDecrypt(self.aes, Some(input), info, None, Some(&mut out), &mut n, BCRYPT_FLAGS(0))
            } else {
                BCryptEncrypt(self.aes, Some(input), info, None, Some(&mut out), &mut n, BCRYPT_FLAGS(0))
            }
        };
        out.truncate(n as usize);
        r.is_ok().then_some(out)
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        let _ = unsafe { BCryptDestroyKey(self.aes) };
    }
}

impl Lock for Vault {
    /// A number used only once, a seal, then what's locked.
    fn hide_bytes(&self, b: &[u8]) -> Vec<u8> {
        let (mut nonce, mut tag) = ([0; NONCE], [0; TAG]);
        random(&mut nonce);
        let body = self.cipher(b, &mut nonce, &mut tag, false).unwrap_or_default();
        [&nonce[..], &tag[..], &body[..]].concat()
    }

    fn show_bytes(&self, b: &[u8]) -> Option<Vec<u8>> {
        let (mut nonce, rest) = (b.get(..NONCE)?.to_vec(), &b[NONCE..]);
        let (mut tag, body) = (rest.get(..TAG)?.to_vec(), &rest[TAG..]);
        self.cipher(body, &mut nonce, &mut tag, true)
    }

    fn mark(&self, s: &str) -> Vec<u8> {
        mix(&self.marks, s.as_bytes())[..16].to_vec()
    }
}

/// Called once at the start.
pub fn open(root: &Path) -> Result<(), String> {
    let _ = KEY.set(Arc::new(Vault::at(root, windows_lock)?));
    Ok(())
}

fn key() -> &'static Arc<Vault> {
    // Tests don't call `open`.
    KEY.get_or_init(|| Arc::new(Vault::new(&[7; 32])))
}

pub fn lock() -> Arc<dyn Lock> {
    key().clone()
}

/// Can what's locked now be opened after a restart? If not, nothing that's readable should be replaced by it.
pub fn lasts() -> bool {
    key().lasts
}

/// The key of somebody else.
#[cfg(test)]
pub fn other(n: u8) -> Vault {
    Vault::new(&[n; 32])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_key_opens_it() {
        let d = std::env::temp_dir().join(format!("yumemiru-vault-{}", std::process::id()));
        let at = || Vault::at(&d, windows_lock).unwrap();
        let a = at();
        let text = "夜明けまであと少し";
        let b = a.hide(text);
        assert_ne!(b, a.hide(text), "the same text never looks the same twice");
        assert!(!b.windows(6).any(|w| text.as_bytes().windows(6).any(|t| t == w)));
        // The key is kept, so it still opens after a restart.
        let again = at();
        assert_eq!(again.show(&b).as_deref(), Some(text));
        assert_eq!(a.mark(text), again.mark(text));
        assert_eq!(a.show(&a.hide("")).as_deref(), Some(""));
        let other = Vault::new(&[1; 32]);
        assert_eq!(other.show(&b), None);
        assert_ne!(other.mark(text), a.mark(text));
        let mut broken = b.clone();
        *broken.last_mut().unwrap() ^= 1;
        assert_eq!(a.show(&broken), None);
        // A key from elsewhere: kept aside, and saving goes on with a new one.
        std::fs::write(d.join("data/key.bin"), b"nonsense").unwrap();
        assert_eq!(at().show(&b), None);
        assert_eq!(std::fs::read(d.join("data/key.old.bin")).unwrap(), b"nonsense");
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Another account: only the same one opens what it locked.
    fn account(who: u8) -> impl Fn(&[u8], bool) -> Option<Vec<u8>> {
        move |b, open| if open { b.strip_prefix(&[who]).map(<[u8]>::to_vec) } else { Some([&[who], b].concat()) }
    }

    #[test]
    fn an_account_that_comes_back_finds_its_key_again() {
        let d = std::env::temp_dir().join(format!("yumemiru-accounts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let at = |who| Vault::at(&d, account(who)).unwrap();
        let texts: Vec<_> = [1, 2, 3].map(|who| at(who).hide("夢")).into();
        for who in [1, 2, 3, 1, 1, 3, 2] {
            let v = at(who);
            for (n, t) in texts.iter().enumerate() {
                assert_eq!(v.show(t).is_some(), n + 1 == who as usize);
            }
        }
        assert_eq!(files::others(&d.join("data/key.bin"), "key").len(), 2);
        // An account that can't lock anything right now leaves the key where it is.
        assert!(!Vault::at(&d, |_, _| None).unwrap().lasts && at(2).lasts);
        assert!(at(2).show(&texts[1]).is_some());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_key_that_another_program_holds_is_not_replaced() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = std::env::temp_dir().join(format!("yumemiru-key-held-{}", std::process::id()));
        let t = Vault::at(&d, account(1)).unwrap().hide("夢");
        let h = std::fs::OpenOptions::new().read(true).share_mode(0).open(d.join("data/key.bin")).unwrap();
        assert!(Vault::at(&d, account(1)).err().unwrap().contains("key.bin"));
        drop(h);
        assert!(Vault::at(&d, account(1)).unwrap().show(&t).is_some());
        std::fs::remove_dir_all(d).unwrap();
    }
}
