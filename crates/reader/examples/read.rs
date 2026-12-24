//! Shows what's found and read in pictures, for tuning: every line with what each reader makes of it, then the paragraphs.
//! `cargo run --release -p yumemiru-reader --example read -- <runtime/ocr folder> <picture.bmp>...`
//! The pictures have to be BMP files with 24 or 32 bits.

use std::time::Instant;
use yumemiru_core::{layout, picture::Picture};

fn open(path: &str) -> Picture {
    let b = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    Picture::from_bmp(&b).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [dir, pictures @ ..] = &a[..] else { return println!("read <runtime/ocr folder> <picture.bmp>...") };
    let mut r = yumemiru_reader::Reader::open(dir.as_ref(), 4).unwrap();
    for f in pictures {
        let p = open(f);
        let start = Instant::now();
        let found = r.find(&p, 0.35).unwrap();
        println!("{f}: {} lines found in {:?}", found.len(), start.elapsed());
        let mut lines = Vec::new();
        for (b, score) in &found {
            let [pp, meiki] = r.read_both(&p, b).unwrap();
            let x = r.read(&p, b, None).unwrap();
            println!("  {score:.2} at {:.0},{:.0} {:.0}x{:.0}: {}", b.x0, b.y0, b.w(), b.h(), x.text);
            if pp.0 != meiki.0 {
                println!("       PP-OCR {:.2} {}\n       meiki  {:.2} {}", pp.1, pp.0, meiki.1, meiki.0);
            }
            lines.push(layout::Line { rect: *b, text: x.text, sure: x.sure, tone: None });
        }
        println!("  All of it took {:?}. In paragraphs:", start.elapsed());
        for p in layout::paragraphs(lines) {
            println!("  {:?} {}", p.kind, p.units.join(" / "));
            p.over.iter().for_each(|o| println!("    {:?} is read {}", o.word, o.kana));
        }
    }
}
