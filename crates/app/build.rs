//! Puts moon.ico and the version into the program, where Windows looks for them. Written as a compiled resource file by
//! hand, so no extra tools or crates are needed: the linker takes it as it is.

fn entry(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for n in [0xffff, kind, 0xffff, id] {
        out.extend(n.to_le_bytes());
    }
    // Version, how it's loaded, language (English), and two more versions.
    out.extend(0u32.to_le_bytes());
    out.extend(0x1030u16.to_le_bytes());
    out.extend(0x0409u16.to_le_bytes());
    out.extend([0; 8]);
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// One block of the version details: its name, its value, and the blocks inside it.
fn block(name: &str, text: bool, value: &[u8], inside: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0; 6];
    b.extend(wide(name));
    b.resize(b.len().next_multiple_of(4), 0);
    b.extend(value);
    for i in inside {
        b.resize(b.len().next_multiple_of(4), 0);
        b.extend(i);
    }
    // Texts are counted in letters, everything else in bytes.
    let size = if text { value.len() / 2 } else { value.len() };
    let head = [b.len() as u16, size as u16, text as u16];
    b[..6].copy_from_slice(&head.map(u16::to_le_bytes).concat());
    b
}

/// What Windows shows under Properties, Details.
fn version() -> Vec<u8> {
    let of = |k: &str| std::env::var(k).unwrap_or_default();
    let v = of("CARGO_PKG_VERSION");
    let n: Vec<u32> = v.split(['.', '-']).map(|x| x.parse().unwrap_or(0)).collect();
    let (high, low) = (n[0] << 16 | n[1], n[2] << 16);
    // Signature, layout, version of the file and of the product, flags, system (Windows), kind (program), no date.
    let fixed = [0xFEEF_04BD, 0x1_0000, high, low, high, low, 0x3F, 0, 0x4_0004, 1, 0, 0, 0u32].map(u32::to_le_bytes).concat();
    let texts = [
        ("CompanyName", of("CARGO_PKG_AUTHORS")),
        ("FileDescription", "YumeMiru".into()),
        ("FileVersion", v.clone()),
        ("InternalName", "YumeMiru".into()),
        ("LegalCopyright", format!("Copyright (c) 2026 {}. MIT licence", of("CARGO_PKG_AUTHORS"))),
        ("OriginalFilename", "YumeMiru.exe".into()),
        ("ProductName", "YumeMiru".into()),
        ("ProductVersion", v),
    ];
    let texts: Vec<Vec<u8>> = texts.iter().map(|(k, t)| block(k, true, &wide(t), &[])).collect();
    // 0409: English. 04b0: Unicode.
    let texts = block("StringFileInfo", true, &[], &[block("040904b0", true, &[], &texts)]);
    let language = block("VarFileInfo", true, &[], &[block("Translation", false, &[0x09, 0x04, 0xb0, 0x04], &[])]);
    block("VS_VERSION_INFO", false, &fixed, &[texts, language])
}

fn main() {
    println!("cargo:rerun-if-changed=moon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    let ico = std::fs::read("moon.ico").expect("moon.ico is missing: run icon.py");
    let n = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut out = Vec::new();
    // Every such file starts with an empty entry.
    out.extend(0u32.to_le_bytes());
    out.extend(32u32.to_le_bytes());
    out.extend([0xff, 0xff, 0, 0, 0xff, 0xff, 0, 0]);
    out.extend([0; 16]);
    let mut list = ico[..6].to_vec();
    for i in 0..n {
        let e = &ico[6 + i * 16..][..16];
        let at = |k: usize| u32::from_le_bytes([e[k], e[k + 1], e[k + 2], e[k + 3]]) as usize;
        let id = i as u16 + 1;
        entry(&mut out, 3, id, &ico[at(12)..][..at(8)]);
        list.extend(&e[..12]);
        list.extend(id.to_le_bytes());
    }
    entry(&mut out, 14, 1, &list);
    entry(&mut out, 16, 1, &version());
    let f = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("moon.res");
    std::fs::write(&f, out).unwrap();
    println!("cargo:rustc-link-arg-bins={}", f.display());
}
