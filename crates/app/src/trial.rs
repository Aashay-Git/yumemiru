//! `YumeMiru.exe --image in.bmp --out out.bmp`: the whole app on one picture, without a game. For tests.

use crate::brain::Brain;
use crate::engine::{Chips, Job};
use crate::eyes::{self, Eyes, Got, Source, Strong};
use crate::keeper::{start_strong_reader, start_translator, Plan};
use crate::overlay::Painter;
use crate::rec::Player;
use crate::scene::Shared;
use crate::settings::Settings;
use crate::{log, parts};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use yumemiru_core::picture::Picture;

/// `input` can be one picture or a folder of them.
pub fn run(root: &Path, set: &Settings, job: &Job, input: &Path, out: &Path, game: &str) -> Result<(), crate::Error> {
    let files: Vec<_> = if input.is_dir() {
        let mut v: Vec<_> = std::fs::read_dir(input)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "bmp"))
            .collect();
        v.sort();
        std::fs::create_dir_all(out)?;
        v
    } else {
        vec![input.to_path_buf()]
    };
    let chips = Chips::find(root, job)?;
    let have = parts::translators(root);
    let plan = Plan::new(set, &chips, &have);
    let engine = start_translator(root, job, &chips, &plan, &have, &|| true)?.0;
    let strong = set.strong_reader.then(|| start_strong_reader(root, job, &chips, &plan, &|| true)).transpose()?;
    let mut e = Eyes::open(root)?;
    let mut brain = Brain::open(root, game, plan.style(), set)?;
    let mut painter = Painter::new(set)?;
    // `--deep` does what the rescan key does.
    let deep = std::env::args().any(|a| a == "--deep");
    for f in files {
        let mut p = Picture::from_bmp(&std::fs::read(&f)?)?;
        let sh = Arc::new(Shared::default());
        sh.scene.lock().unwrap().swapped = std::env::args().any(|a| a == "--swap");
        sh.use_settings(Some(game), Arc::new(set.clone()));
        let t = Instant::now();
        let paras = e.read(&p, strong.as_ref().map_or(Strong::No, Strong::Wait), deep, None)?;
        let read = t.elapsed();
        eyes::show_pages(&sh, &p, &e.pages, |_| true, deep);
        sh.scene.lock().unwrap().others.clone_from(&e.others);
        eyes::show(&sh, &p, paras, |_| false, |_| false, &[], |_| true, deep, &[]);
        e.look_for_colours(&p, &sh);
        let coloured = |i: &crate::scene::Item| i.tints.is_none() && i.marked.as_ref().is_some_and(|m| !m.is_empty());
        while !brain.idle(&sh) || sh.scene.lock().unwrap().items.iter().any(coloured) {
            brain.step(&engine, &sh)?;
        }
        let translated = t.elapsed();
        let t2 = Instant::now();
        painter.draw(&sh.scene.lock().unwrap(), false, "", None, &set.history_key, p.w as i32, p.h as i32)?;
        log!(
            "{}: read {} ms, everything {} ms, drawing {} ms",
            f.display(),
            read.as_millis(),
            translated.as_millis(),
            t2.elapsed().as_millis()
        );
        painter.over(&mut p);
        let o = if input.is_dir() { out.join(f.file_name().unwrap_or_default()) } else { out.to_path_buf() };
        std::fs::write(o, p.to_bmp())?;
    }
    Ok(())
}

/// Plays a recording at its real speed, as if it were the game.
struct Replay {
    player: Player,
    start: Instant,
    next: Option<(u64, Picture)>,
}

impl Source for Replay {
    fn get(&mut self, sh: &Shared) -> Got {
        let now = self.start.elapsed().as_millis() as u64;
        let mut got = None;
        while self.next.as_ref().is_some_and(|n| n.0 <= now) {
            got = self.next.take().map(|n| n.1);
            self.next = self.player.next();
        }
        match got {
            Some(p) => {
                *sh.picture.lock().unwrap() = Some(p.clone());
                Got::Picture(p)
            }
            None if self.next.is_none() => {
                sh.quit.store(true, Ordering::Relaxed);
                Got::End
            }
            None => Got::Nothing,
        }
    }
}

/// `--replay file --out folder`: the whole app on a recording, saving what the player would have seen twice a second.
pub fn replay(
    root: &Path,
    set: &Settings,
    job: Arc<Job>,
    input: &Path,
    out: &Path,
    game: String,
    story: Option<String>,
) -> Result<(), crate::Error> {
    std::fs::create_dir_all(out)?;
    let chips = Chips::find(root, &job)?;
    let have = parts::translators(root);
    let plan = Plan::new(set, &chips, &have);
    let engine = start_translator(root, &job, &chips, &plan, &have, &|| true)?.0;
    let strong = crate::engine::Careful::default();
    if set.strong_reader {
        *strong.write().unwrap() = Some(Arc::new(start_strong_reader(root, &job, &chips, &plan, &|| true)?));
    }
    let (eyes, mut brain, mut painter) = (Eyes::open(root)?, Brain::open(root, &game, plan.style(), set)?, Painter::new(set)?);
    let sh = Arc::new(Shared::default());
    sh.scene.lock().unwrap().swapped = std::env::args().any(|a| a == "--swap");
    sh.use_settings(Some(&game), Arc::new(set.clone()));
    if let Some(f) = story {
        sh.script.lock().unwrap().1 = crate::ahead::read(Path::new(&f)).map(Arc::new);
    }
    let mut player = Player::open(input)?;
    let next = player.next();
    log!("replay starts");
    let start = Instant::now();
    let s = sh.clone();
    std::thread::spawn(move || eyes::run(s, eyes, strong, Replay { player, start, next }));
    let s = sh.clone();
    std::thread::spawn(move || {
        while !s.stopping() {
            if let Err(e) = brain.step(&engine, &s) {
                log!("translating failed: {e}");
            }
        }
    });
    let mut inks = std::collections::HashMap::new();
    while !sh.stopping() {
        std::thread::sleep(Duration::from_millis(500));
        let Some(mut p) = sh.picture.lock().unwrap().clone() else { continue };
        for i in &sh.scene.lock().unwrap().items {
            let ink = i.patch.as_ref().map(|q| q.ink);
            if inks.insert(i.id, ink) != Some(ink) {
                log!(
                    "letters {}: {} {}",
                    i.id,
                    ink.map_or("not found".into(), |[b, g, r]| format!("#{r:02x}{g:02x}{b:02x}")),
                    log::words(&i.para.text())
                );
            }
        }
        painter.draw(&sh.scene.lock().unwrap(), false, "", None, &set.history_key, p.w as i32, p.h as i32)?;
        painter.over(&mut p);
        let mut half = Picture::new(p.w / 2, p.h / 2);
        for (d, c) in half.px.chunks_exact_mut(4).zip(p.resize_bgr(p.w / 2, p.h / 2).chunks_exact(3)) {
            d[..3].copy_from_slice(c);
        }
        std::fs::write(out.join(format!("{:07}.bmp", start.elapsed().as_millis())), half.to_bmp())?;
    }
    Ok(())
}
