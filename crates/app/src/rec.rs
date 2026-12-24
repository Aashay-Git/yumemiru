//! Records what the game showed, so a problem can be replayed and fixed without playing again.
//! Only what changed between pictures is stored, which keeps still scenes tiny. Recordings stay on this PC.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Result, Write};
use std::path::Path;
use std::time::Instant;
use yumemiru_core::picture::Picture;

const MOST: u64 = 3 << 30;

pub struct Recorder {
    f: BufWriter<File>,
    prev: Vec<u8>,
    size: (usize, usize),
    start: Instant,
    written: u64,
}

fn word(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]])
}

/// Pairs of (unchanged pixels, changed pixels), each followed by the changed pixels.
fn pack(prev: &[u8], now: &[u8]) -> Vec<u8> {
    let n = now.len() / 4;
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let a = i;
        while i < n && word(prev, i) == word(now, i) {
            i += 1;
        }
        let b = i;
        // Short unchanged stretches inside a change aren't worth a new pair.
        let mut same = 0;
        while i < n && same < 4 {
            same = if word(prev, i) == word(now, i) { same + 1 } else { 0 };
            i += 1;
        }
        out.extend(((b - a) as u32).to_le_bytes());
        out.extend(((i - b) as u32).to_le_bytes());
        out.extend(&now[b * 4..i * 4]);
    }
    out
}

fn unpack(prev: &mut [u8], d: &[u8]) {
    let (mut at, mut i) = (0, 0);
    while i + 8 <= d.len() {
        at += word(&d[i..], 0) as usize * 4;
        let n = word(&d[i..], 1) as usize * 4;
        i += 8;
        if at + n > prev.len() || i + n > d.len() {
            return;
        }
        prev[at..at + n].copy_from_slice(&d[i..i + n]);
        at += n;
        i += n;
    }
}

impl Recorder {
    pub fn create(p: &Path) -> Result<Recorder> {
        Ok(Recorder {
            f: BufWriter::with_capacity(1 << 20, File::create(p)?),
            prev: vec![],
            size: (0, 0),
            start: Instant::now(),
            written: 0,
        })
    }

    pub fn add(&mut self, p: &Picture) -> Result<()> {
        if self.written > MOST {
            return Ok(());
        }
        // The player starts anew with a black picture for each new size, also when it has as many points as the one before.
        if self.size != (p.w, p.h) {
            self.size = (p.w, p.h);
            self.prev = vec![0; p.px.len()];
        }
        let d = pack(&self.prev, &p.px);
        for n in [self.start.elapsed().as_millis() as u32, p.w as u32, p.h as u32, d.len() as u32] {
            self.f.write_all(&n.to_le_bytes())?;
        }
        self.f.write_all(&d)?;
        self.f.flush()?;
        self.written += d.len() as u64 + 16;
        self.prev.copy_from_slice(&p.px);
        Ok(())
    }
}

pub struct Player {
    f: BufReader<File>,
    now: Picture,
}

impl Player {
    pub fn open(p: &Path) -> Result<Player> {
        Ok(Player { f: BufReader::with_capacity(1 << 20, File::open(p)?), now: Picture::default() })
    }

    /// The next picture and when it was shown, in milliseconds.
    pub fn next(&mut self) -> Option<(u64, Picture)> {
        let mut h = [0u8; 16];
        self.f.read_exact(&mut h).ok()?;
        let (w, hh) = (word(&h, 1) as usize, word(&h, 2) as usize);
        if (w, hh) != (self.now.w, self.now.h) {
            self.now = Picture::new(w, hh);
            self.now.px.fill(0);
        }
        let mut d = vec![0; word(&h, 3) as usize];
        self.f.read_exact(&mut d).ok()?;
        unpack(&mut self.now.px, &d);
        Some((word(&h, 0) as u64, self.now.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_turned_on_its_side_plays_back_right() {
        let d = crate::files::Temp::new("turned");
        let f = d.join("a.ymrec");
        let mut r = Recorder::create(&f).unwrap();
        let pictures: Vec<Picture> = [(20, 10), (10, 20)]
            .map(|(w, h)| {
                let mut p = Picture::new(w, h);
                p.px.fill(7);
                p
            })
            .into();
        pictures.iter().for_each(|p| r.add(p).unwrap());
        drop(r);
        let mut p = Player::open(&f).unwrap();
        for right in &pictures {
            let got = p.next().unwrap().1;
            assert_eq!((got.w, got.h, &got.px), (right.w, right.h, &right.px));
        }
    }

    #[test]
    fn recordings_play_back_exactly() {
        let a: Vec<u8> = (0..4000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut b = a.clone();
        b[400..440].fill(1);
        b[3996..].fill(9);
        let mut out = vec![0; 4000];
        unpack(&mut out, &pack(&vec![0; 4000], &a));
        assert_eq!(out, a);
        let d = pack(&a, &b);
        assert!(d.len() < 120);
        unpack(&mut out, &d);
        assert_eq!(out, b);
    }
}
