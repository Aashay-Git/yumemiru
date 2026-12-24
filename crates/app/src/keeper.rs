//! Starts and stops the two engines: the translator and the careful reader. Nothing is loaded until a game is open,
//! both are put away when there's nothing to do, and one that stops by itself is started again.

use crate::brain::Brain;
use crate::engine::{self, Careful, Chip, Chips, Engine, Job};
use crate::parts::{self, Translators};
use crate::saved::{self, Session};
use crate::scene::Shared;
use crate::settings::WhenFull;
use crate::settings::{Mode, Output, Settings};
use crate::{log, readings, Error};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use yumemiru_core::prompt::Style;

const NO_TRANSLATOR: &str = "No translator is there. The Library page says what's missing.";

/// The game may only be restarting, so what's loaded stays for a moment after it closes.
const GAME_CLOSED: Duration = Duration::from_secs(20);

/// How often to look again whether a game's files can be opened, when they couldn't.
const TRY_AGAIN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });

/// Which translator runs, and where the two engines go.
#[derive(Clone, PartialEq, Debug)]
pub struct Plan {
    /// The lighter translator, not the best one.
    light: bool,
    /// The player's own model, in place of the best one.
    own: Option<PathBuf>,
    translator: Chip,
    careful: Chip,
}

impl Plan {
    /// What the player wants, as far as this PC and the files in the folder allow it.
    pub fn new(set: &Settings, chips: &Chips, have: &Translators) -> Plan {
        let own = parts::own_model(set);
        let mut light = set.runs() == Mode::GameFirst;
        // A heavy game keeps the graphics card for itself.
        let mut translator = if light { Chip::Side } else { Chip::Main };
        // The best one would spill over into the PC's normal memory on a small card, which is many times slower.
        let too_large = set.mode == Mode::Auto && !chips.fit_for_best();
        let other = if light {
            have.light.is_none() && (have.best.is_some() || own.is_some())
        } else {
            own.is_none() && (too_large || have.best.is_none()) && have.light.is_some()
        };
        if other {
            (light, translator) = (!light, Chip::Main);
        }
        let own = own.filter(|_| !light);
        let wanted = engine::wanted(set);
        // The engine finds out itself how much of an unknown model fits on a card.
        let usual = if own.is_some() { translator } else { chips.with_room(translator) };
        translator = chips.forced.0.or(wanted.0).unwrap_or(usual);
        // Next to each other they often don't fit. The careful reader is small enough for the processor.
        let apart = match translator {
            _ if chips.tight() => Chip::Processor,
            Chip::Processor => Chip::Processor,
            Chip::Main => Chip::Side,
            _ => Chip::Main,
        };
        Plan { light, own, translator, careful: chips.forced.1.or(wanted.1).unwrap_or(apart) }
    }

    /// Would it change nothing to go over to the other plan? On a PC with one chip, several names mean the same place.
    fn same(&self, o: &Plan, chips: &Chips) -> bool {
        self.light == o.light && self.own == o.own && chips.same(self.translator, o.translator) && chips.same(self.careful, o.careful)
    }

    pub fn style(&self) -> Style {
        if self.light {
            Style::Hy
        } else if self.own.is_some() {
            Style::Other
        } else {
            Style::Sugoi
        }
    }
}

/// While it loads, `go_on` can say that it isn't needed any more.
pub fn start_translator(
    root: &Path,
    job: &Job,
    chips: &Chips,
    plan: &Plan,
    have: &Translators,
    go_on: &dyn Fn() -> bool,
) -> Result<(Engine, bool), Error> {
    let t = Instant::now();
    let model = if plan.light { &have.light } else { &have.best };
    let model = plan.own.as_ref().or(model.as_ref()).ok_or(NO_TRANSLATOR)?;
    let e = Engine::start(root, job, chips, plan.translator, model, plan.own.is_some(), 2048, &[], "engine-translate.log", go_on)?;
    let loaded = t.elapsed().as_secs_f32();
    let slow = e.warm_up(plan.style())?;
    log!("translator ready: loaded in {loaded:.1}s, warmed up by {:.1}s{}", t.elapsed().as_secs_f32(), if slow { ", slowly" } else { "" });
    Ok((e, slow))
}

pub fn start_strong_reader(root: &Path, job: &Job, chips: &Chips, plan: &Plan, go_on: &dyn Fn() -> bool) -> Result<Engine, Error> {
    let t = Instant::now();
    let (model, eye) = engine::strong_reader_files(root);
    let e = Engine::start(root, job, chips, plan.careful, &model, false, 2048, &["--mmproj", &eye, "--jinja"], "engine-reader.log", go_on)?;
    let blank = yumemiru_core::picture::Picture::new(160, 48);
    yumemiru_reader::StrongReader::read(&e, &blank);
    log!("strong reader ready in {:.1}s", t.elapsed().as_secs_f32());
    Ok(e)
}

/// How long to wait after this many failed starts. It never gives up for good: the reason may go away, like another
/// program that was using the graphics card.
fn rest(fails: u32) -> Duration {
    Duration::from_secs(match fails {
        0 => 0,
        1 | 2 => 3,
        3 => 30,
        4 => 60,
        _ => 180,
    })
}

fn should_unload(paused_for: Option<Duration>, idle_for: Duration, closed_for: Option<Duration>, set: &Settings) -> Option<&'static str> {
    let limit = Duration::from_secs(set.idle_unload_minutes as u64 * 60);
    if paused_for.is_some_and(|d| d >= Duration::from_secs(2)) {
        Some("paused")
    } else if closed_for.is_some_and(|d| d >= GAME_CLOSED) {
        Some("the game was closed")
    } else if !limit.is_zero() && idle_for >= limit {
        Some("idle")
    } else {
        None
    }
}

/// Incognito was switched on or off for the game of this session. The game's files are opened again the other way, and
/// what was saved before it was switched on goes.
fn go_incognito(s: &mut Session, current: &mut Option<(String, Brain)>, on: bool) {
    if s.incognito == on {
        return;
    }
    s.incognito = on;
    // This closes its files too.
    *current = None;
    if on {
        s.forget();
        log!("incognito: what was saved since the game was opened is gone");
    }
}

/// Should the translator go on loading for this game, with the settings it began with? That can take minutes. Incognito
/// doesn't wait so long: what was saved goes, and then it's loaded again.
fn goes_on(sh: &Shared, began: &Settings, game: Option<&str>) -> bool {
    sh.wants() && (began.incognito || !game.is_some_and(|g| sh.incognito(g)))
}

#[derive(Clone)]
pub struct Keeper {
    pub sh: Arc<Shared>,
    pub root: PathBuf,
    pub job: Arc<Job>,
    /// The translating thread asks for them when a game opens: that starts the engine for a moment. `None` until it has
    /// answered, and again when its files have changed.
    pub chips: Arc<Mutex<Option<Arc<Chips>>>>,
    pub strong: Careful,
    pub game: Arc<Mutex<Option<String>>>,
    /// Made by the translating thread. The careful reader follows it.
    pub plan: Arc<Mutex<Option<Plan>>>,
}

impl Keeper {
    fn chips(&self) -> Option<Arc<Chips>> {
        self.chips.lock().unwrap().clone()
    }

    /// Would the game get more of the graphics card if it was one of the heavy ones?
    pub fn lighter_helps(&self, set: &Settings) -> bool {
        let (Some(now), Some(chips)) = (self.plan.lock().unwrap().clone(), self.chips()) else { return false };
        let heavy = Settings { mode: Mode::AutoLight, ..set.clone() };
        !Plan::new(&heavy, &chips, &parts::translators(&self.root)).same(&now, &chips)
    }

    /// Keeps the careful reader running while the translator is, on the chip that suits the mode.
    pub fn careful(self) {
        let mut plan = None;
        let (mut fails, mut since) = (0, Instant::now());
        while !self.sh.stopping() {
            std::thread::sleep(Duration::from_millis(250));
            let set = self.sh.set();
            let now = self.plan.lock().unwrap().clone();
            let chips = self.chips();
            let wanted = set.strong_reader && now.is_some() && chips.is_some() && self.sh.awake.load(Ordering::Relaxed);
            let running = self.strong.read().unwrap().clone();
            match running {
                Some(_) if !wanted || plan != now => {
                    *self.strong.write().unwrap() = None;
                    log!("strong reader unloaded");
                    fails = 0;
                }
                Some(e) if !e.alive() => {
                    *self.strong.write().unwrap() = None;
                    fails = if since.elapsed() > Duration::from_secs(120) { 1 } else { fails + 1 };
                    since = Instant::now();
                    log!("the strong reader stopped by itself; starting it again");
                }
                None if wanted && since.elapsed() >= rest(fails) => {
                    plan = now.clone();
                    let (Some(p), Some(chips)) = (&now, chips) else { continue };
                    let go_on = || !self.sh.stopping() && *self.plan.lock().unwrap() == now;
                    match start_strong_reader(&self.root, &self.job, &chips, p, &go_on) {
                        Ok(e) => *self.strong.write().unwrap() = Some(Arc::new(e)),
                        Err(e) => {
                            fails += 1;
                            log!("strong reader unavailable: {e}");
                        }
                    }
                    since = Instant::now();
                }
                None if !wanted => fails = 0,
                _ => {}
            }
        }
    }

    /// The translating thread: loads the model, unloads it when paused, idle or without a game, and reloads on demand.
    pub fn think(self) {
        let sh = &self.sh;
        saved::lock_old(&self.root);
        // Made when a game is open: it needs to know the graphics chips.
        let mut plan: Option<Plan> = None;
        let mut have = parts::translators(&self.root);
        let mut files = parts::engine(&self.root);
        let mut looked = Instant::now();
        let mut engine: Option<Engine> = None;
        let mut current: Option<(String, Brain)> = None;
        let mut paused_since: Option<Instant> = None;
        let mut last_use = Instant::now();
        // Whether an engine should be loaded, and whether this game has had one: it's loaded as soon as a game opens.
        let (mut wanted, mut met) = (false, false);
        let mut closed_since: Option<Instant> = None;
        let (mut fails, mut failed_at, mut errors) = (0u32, Instant::now(), 0);
        // The chips couldn't be asked for, so everything is on the processor.
        let mut guessed = false;
        // What was saved before each game was opened.
        let mut sessions: HashMap<String, Session> = HashMap::new();
        let wishes = |s: &Settings| (s.output, s.endings, s.name_order, s.instruction.clone());
        let mut wished = wishes(&sh.set());
        // The game of the last round.
        let mut last: Option<String> = None;
        // What the player was told about a translator that didn't start.
        let mut trouble: Option<String> = None;
        // The game whose files couldn't be opened, once the player knows, and when that was last tried.
        let mut warned: Option<String> = None;
        let mut tried = Instant::now();
        let say_damaged = |g: &str| {
            if saved::was_damaged(g) {
                sh.warn("The saved translations of this game were damaged, so new ones were begun. The old file was kept.");
            }
        };
        let mut measured: Option<Instant> = None;
        let mut asked: Option<Instant> = None;
        let nap = |d: Duration| {
            let s = sh.scene.lock().unwrap();
            drop(sh.news.wait_timeout(s, d).unwrap());
        };
        while !sh.stopping() {
            // The settings of one game never go with the files of another: incognito would delete the wrong session.
            let game = self.game.lock().unwrap().clone();
            // Hidden while it's played, or shown again: the session goes on.
            for (from, to) in std::mem::take(&mut *sh.renamed.lock().unwrap()) {
                if let Some(mut s) = sessions.remove(&from) {
                    s.rename(&self.root, &to);
                    sessions.insert(to.clone(), s);
                }
                last = last.map(|l| if l == from { to } else { l });
            }
            let Some(set) = sh.set_of(game.as_deref()) else {
                nap(Duration::from_millis(20));
                continue;
            };
            *sh.mode.lock().unwrap() = Some(set.runs());
            let open = sh.target.load(Ordering::Relaxed) != 0;
            closed_since = if open { None } else { closed_since.or(Some(Instant::now())) };
            // Spelling needs no translator.
            let spells = set.output == Output::Romaji && readings::there();
            if engine.is_none() && looked.elapsed() > Duration::from_secs(5) {
                looked = Instant::now();
                let now = (parts::translators(&self.root), parts::engine(&self.root));
                if now.1 != files {
                    *self.chips.lock().unwrap() = None;
                }
                if (&now.0, &now.1) != (&have, &files) {
                    (have, files) = now;
                    fails = 0;
                }
            }
            if open && files.is_some() && self.chips().is_none() && failed_at.elapsed() >= rest(fails) {
                match Chips::find(&self.root, &self.job) {
                    Ok(c) => {
                        *self.chips.lock().unwrap() = Some(Arc::new(c));
                        if let Some(t) = trouble.take() {
                            sh.unsay(&t);
                        }
                        fails = 0;
                    }
                    Err(e) => {
                        (fails, failed_at) = (fails + 1, Instant::now());
                        log!("couldn't ask for the graphics chips ({fails}): {e}");
                        if fails >= 3 {
                            // A broken driver, for example. Slow is better than nothing. The next game asks again.
                            log!("going on without a graphics chip");
                            *self.chips.lock().unwrap() = Some(Arc::new(Chips::unknown()));
                            guessed = true;
                            failed_at = failed_at.checked_sub(rest(fails)).unwrap_or(failed_at);
                        } else if !spells {
                            let t = format!("The translator couldn't start. Trying again in {} seconds. {e}", rest(fails).as_secs());
                            sh.say(&t);
                            trouble = Some(t);
                        }
                    }
                }
            }
            if !open || spells || sh.paused.load(Ordering::Relaxed) {
                // Nobody is waiting for it now.
                if let Some(t) = trouble.take() {
                    sh.unsay(&t);
                }
            }
            let chips = self.chips();
            let now = if open || engine.is_some() {
                Some(Plan::new(&set, chips.as_deref().unwrap_or(&Chips::unknown()), &have))
            } else {
                plan.clone()
            };
            if now != plan {
                // Both engines go before a new one is loaded, or they wouldn't fit next to each other.
                plan = now;
                self.plan.lock().unwrap().clone_from(&plan);
                *sh.light.lock().unwrap() = plan.as_ref().map(|p| p.light);
                sh.awake.store(false, Ordering::Relaxed);
                sh.engine_loaded.store(false, Ordering::Relaxed);
                wanted = engine.take().is_some() || wanted;
                (current, fails) = (None, 0);
                while self.strong.read().unwrap().is_some() && !sh.stopping() {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            if wishes(&set) != wished {
                // What's on the screen is done again the new way.
                wished = wishes(&set);
                current = None;
                for it in &mut sh.scene.lock().unwrap().items {
                    it.en.iter_mut().for_each(|e| *e = None);
                    it.part = None;
                }
                sh.redraw();
            }
            // A while after it was closed, a game's files are let go.
            let g = game.filter(|_| closed_since.is_none_or(|t| t.elapsed() < GAME_CLOSED));
            if current.as_ref().is_some_and(|c| g.as_ref() != Some(&c.0)) {
                current = None;
            }
            if let Some(ref g) = g {
                let window = sh.target.load(Ordering::Relaxed);
                let new = !sessions.get_mut(g).is_some_and(|s| s.goes_on(window));
                if (new || current.is_none()) && !set.incognito && warned.as_ref() != Some(g) {
                    saved::wait_for(&self.root, g);
                }
                if new {
                    sessions.insert(g.clone(), Session::start(&self.root, g, window, set.incognito));
                    // The next game, or the same one another day: earlier lines are no help any more.
                    (current, warned) = (None, None);
                    // The question about room may come back too.
                    asked = None;
                    if std::mem::take(&mut guessed) {
                        *self.chips.lock().unwrap() = None;
                    }
                }
                if let Some(s) = sessions.get_mut(g) {
                    go_incognito(s, &mut current, set.incognito);
                }
            }
            last.clone_from(&g);
            if measured.is_none_or(|t| t.elapsed() > Duration::from_secs(20)) {
                measured = Some(Instant::now());
                if saved::make_room(&self.root, set.space_mb, set.when_full == WhenFull::Oldest, g.as_deref()) {
                    if set.when_full == WhenFull::Stop {
                        sh.flash("No room for saved files: nothing new is saved");
                    }
                    asked = None;
                }
                if saved::full()
                    && set.when_full == WhenFull::Ask
                    && !set.incognito
                    && open
                    && asked.is_none_or(|t: Instant| t.elapsed() > saved::ASK_AGAIN)
                {
                    asked = Some(Instant::now());
                    sh.ask_room.store(true, Ordering::Relaxed);
                }
            }
            let paused = sh.paused.load(Ordering::Relaxed);
            if paused {
                paused_since.get_or_insert_with(Instant::now);
            } else if paused_since.take().is_some() {
                // Resuming is also how the player says "try again".
                (fails, met) = (0, false);
                last_use = Instant::now();
            }
            if let Some(why) = should_unload(paused_since.map(|t| t.elapsed()), last_use.elapsed(), closed_since.map(|t| t.elapsed()), &set)
            {
                if engine.take().is_some() {
                    log!("translator unloaded ({why})");
                }
                wanted = false;
                met &= open;
                sh.engine_loaded.store(false, Ordering::Relaxed);
                sh.awake.store(false, Ordering::Relaxed);
            }
            if paused {
                nap(Duration::from_millis(250));
                continue;
            }
            if open && !met {
                (met, wanted) = (true, true);
                last_use = Instant::now();
            }
            if let (Some(g), Some(p)) = (&g, &plan) {
                if current.as_ref().is_none_or(|c| c.0 != *g) {
                    if let Some(s) = sessions.get_mut(g) {
                        s.look_again(&self.root);
                    }
                    let b = Brain::open(&self.root, g, p.style(), &set).or_else(|e| {
                        tried = Instant::now();
                        log!("couldn't open the game's saved files, so nothing is saved: {e}");
                        if warned.as_ref() != Some(g) {
                            warned = Some(g.clone());
                            sh.warn("YumeMiru can't open this game's names list or saved lines. It still translates, but saves nothing until it can.");
                        }
                        Brain::open(&self.root, g, p.style(), &Settings { incognito: true, ..(*set).clone() })
                    });
                    say_damaged(g);
                    match b {
                        Ok(b) => {
                            if b.saves() {
                                warned = None;
                            }
                            current = Some((g.clone(), b));
                        }
                        Err(e) => {
                            log!("couldn't get ready for the game: {e}");
                            std::thread::sleep(Duration::from_secs(2));
                            continue;
                        }
                    }
                }
            }
            if let (Some(g), Some((_, b))) = (&g, current.as_mut()) {
                if warned.as_ref() == Some(g) && !set.incognito && tried.elapsed() > TRY_AGAIN {
                    tried = Instant::now();
                    if !saved::held(&self.root, g) {
                        if let Some(s) = sessions.get_mut(g) {
                            s.look_again(&self.root);
                        }
                        if let Ok(files) = Brain::open(&self.root, g, b.style, &set) {
                            log!("the game's saved files can be opened now, so they're used");
                            b.take_files(files, sh);
                            say_damaged(g);
                            warned = None;
                        }
                    }
                }
            }
            if spells {
                // The careful reader still helps.
                if engine.take().is_some() {
                    log!("translator unloaded (romaji)");
                }
                sh.awake.store(wanted, Ordering::Relaxed);
                sh.engine_loaded.store(wanted, Ordering::Relaxed);
                if let Some((_, b)) = current.as_mut() {
                    if b.fill(sh) {
                        (last_use, wanted) = (Instant::now(), true);
                        sh.redraw();
                    }
                }
                nap(Duration::from_millis(150));
                continue;
            }
            if engine.as_ref().is_some_and(|e| !e.alive()) {
                // Noticed right away, not only when there's something to translate.
                log!("the translator stopped by itself; starting it again");
                engine = None;
                sh.engine_loaded.store(false, Ordering::Relaxed);
                (fails, failed_at, errors) = (fails + 1, Instant::now(), 0);
            }
            if engine.is_none() {
                if let Some((_, b)) = current.as_mut() {
                    if b.fill(sh) {
                        sh.redraw();
                    }
                    if !wanted && open && b.has_work(sh) {
                        wanted = true;
                        last_use = Instant::now();
                    }
                }
                // Without the chips there's nowhere to load it. When the engine's files are missing, that has to be said.
                let ready = chips.is_some() || files.is_none();
                let Some(p) = plan.as_ref().filter(|_| wanted && ready && failed_at.elapsed() >= rest(fails)) else {
                    nap(Duration::from_millis(250));
                    continue;
                };
                sh.say("Loading the translator…");
                sh.awake.store(true, Ordering::Relaxed);
                let go_on = || goes_on(sh, &set, g.as_deref());
                let e = match &chips {
                    Some(c) => start_translator(&self.root, &self.job, c, p, &have, &go_on),
                    None if have == Translators::default() && p.own.is_none() => Err(NO_TRANSLATOR.into()),
                    None => Err("Its engine isn't there. The Library page says what's missing.".into()),
                };
                match e {
                    Ok((e, slow)) => {
                        engine = Some(e);
                        if slow {
                            // The next slow line settles it.
                            sh.slow.fetch_add(3, Ordering::Relaxed);
                        }
                        sh.engine_loaded.store(true, Ordering::Relaxed);
                        last_use = Instant::now();
                        sh.say("");
                        if chips.is_some_and(|c| c.none()) {
                            sh.flash("No graphics card that can translate was found, so this will be slow");
                        }
                    }
                    // Paused, or another mode or incognito was chosen while it was loading.
                    Err(_) if !go_on() => {
                        log!("the translator isn't needed any more");
                        sh.say("");
                    }
                    Err(e) => {
                        (fails, failed_at) = (fails + 1, Instant::now());
                        log!("translator failed to start ({fails}): {e}");
                        if std::mem::take(&mut guessed) {
                            *self.chips.lock().unwrap() = None;
                        }
                        let again = if have == Translators::default() && p.own.is_none() || files.is_none() {
                            String::new()
                        } else {
                            format!(" Trying again in {} seconds.", rest(fails).as_secs())
                        };
                        let t = format!("The translator couldn't start.{again} {e}");
                        sh.say(&t);
                        trouble = Some(t);
                        continue;
                    }
                }
            }
            let (Some((_, b)), Some(e)) = (current.as_mut(), engine.as_ref()) else {
                nap(Duration::from_millis(250));
                continue;
            };
            match b.step(e, sh) {
                Ok(worked) => {
                    if worked {
                        (fails, errors) = (0, 0);
                        last_use = Instant::now();
                    }
                }
                Err(x) => {
                    log!("translating failed: {x}");
                    errors += 1;
                    std::thread::sleep(Duration::from_millis(500));
                    // One that's still there but only gives errors is no better than one that has stopped.
                    if !e.alive() || errors >= 3 {
                        log!("starting the translator again");
                        engine = None;
                        sh.engine_loaded.store(false, Ordering::Relaxed);
                        (fails, failed_at, errors) = (fails + 1, Instant::now(), 0);
                    }
                }
            }
        }
        sh.engine_loaded.store(false, Ordering::Relaxed);
        // The player may have switched incognito on and then quit, before the loop came to it.
        if let Some(s) = last.as_ref().filter(|g| sh.incognito(g)).and_then(|g| sessions.get_mut(g)) {
            go_incognito(s, &mut current, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Temp;

    #[test]
    fn unloads_when_paused_idle_or_without_a_game() {
        let set = Settings::default();
        let s = Duration::from_secs;
        assert_eq!(should_unload(Some(s(1)), s(0), None, &set), None);
        assert_eq!(should_unload(Some(s(2)), s(0), None, &set), Some("paused"));
        assert_eq!(should_unload(None, s(299), None, &set), None);
        assert_eq!(should_unload(None, s(300), None, &set), Some("idle"));
        assert_eq!(should_unload(None, s(0), Some(s(5)), &set), None);
        assert_eq!(should_unload(None, s(0), Some(s(20)), &set), Some("the game was closed"));
        assert_eq!(should_unload(None, s(9999), None, &Settings { idle_unload_minutes: 0, ..set }), None);
    }

    #[test]
    fn what_runs_depends_on_the_pc_and_the_files() {
        let yes = || Some(PathBuf::new());
        let (both, best, light) =
            (Translators { best: yes(), light: yes() }, Translators { best: yes(), light: None }, Translators { best: None, light: yes() });
        let (large, small) = (Chips::made_up(&[(false, 8188), (true, 8000)]), Chips::made_up(&[(false, 6144), (true, 8000)]));
        let set = |mode| Settings { mode, ..Default::default() };
        let plan = |m, c: &Chips, h: &Translators| {
            let p = Plan::new(&set(m), c, h);
            (p.light, p.translator, p.careful)
        };
        assert_eq!(plan(Mode::Auto, &large, &both), (false, Chip::Main, Chip::Side));
        assert_eq!(plan(Mode::AutoLight, &large, &both), (true, Chip::Side, Chip::Main));
        // The best one doesn't fit, unless the player insists.
        assert_eq!(plan(Mode::Auto, &small, &both), (true, Chip::Main, Chip::Side));
        assert_eq!(plan(Mode::Quality, &small, &both), (false, Chip::Main, Chip::Side));
        // One card for everything: the careful reader only goes there if there's room for both.
        let one = |memory| plan(Mode::Auto, &Chips::made_up(&[(false, memory)]), &both);
        assert_eq!(one(8188), (false, Chip::Main, Chip::Processor));
        assert_eq!(one(6144), (true, Chip::Main, Chip::Processor));
        assert_eq!(one(12288), (false, Chip::Main, Chip::Side));
        assert_eq!(plan(Mode::Auto, &Chips::made_up(&[(true, 8000)]), &both), (true, Chip::Main, Chip::Side));
        // Only one of them is there.
        assert!(!plan(Mode::GameFirst, &large, &best).0 && !plan(Mode::Auto, &small, &best).0);
        assert!(plan(Mode::Quality, &large, &light).0);
    }

    #[test]
    fn a_model_of_the_players_own_takes_the_place_of_the_best_one() {
        let d = crate::files::Temp::new("own-model");
        let f = d.join("mine.gguf");
        std::fs::write(&f, "").unwrap();
        let set = |mode| Settings { mode, own_model: f.display().to_string(), ..Default::default() };
        let have = Translators { best: Some(PathBuf::new()), light: Some(PathBuf::new()) };
        // Also on a card that's too small for ours, and for a game that was heavy with ours.
        for (mode, card) in [(Mode::Auto, 12282), (Mode::AutoLight, 12282), (Mode::Quality, 8188), (Mode::Auto, 4096)] {
            let p = Plan::new(&set(mode), &Chips::made_up(&[(false, card)]), &have);
            assert_eq!((p.style(), p.translator, p.own.as_ref()), (Style::Other, Chip::Main, Some(&f)));
        }
        let c = Chips::made_up(&[(false, 12282)]);
        assert_eq!(Plan::new(&set(Mode::GameFirst), &c, &have).style(), Style::Hy);
        // Without the lighter one, and without any of ours.
        assert_eq!(Plan::new(&set(Mode::GameFirst), &c, &Translators::default()).style(), Style::Other);
        std::fs::remove_file(&f).unwrap();
        assert_eq!(Plan::new(&set(Mode::Auto), &c, &have).style(), Style::Sugoi);
    }

    #[test]
    fn a_card_that_is_too_small_is_left_out() {
        let have = Translators { best: Some(PathBuf::new()), light: Some(PathBuf::new()) };
        let plan = |mode, cards: &[(bool, u32)]| {
            let p = Plan::new(&Settings { mode, ..Default::default() }, &Chips::made_up(cards), &have);
            (p.light, p.translator, p.careful)
        };
        let nowhere = (true, Chip::Processor, Chip::Processor);
        for mode in [Mode::Auto, Mode::AutoLight, Mode::GameFirst] {
            assert_eq!(plan(mode, &[(false, 2048)]), nowhere);
            assert_eq!(plan(mode, &[(false, 4096)]), nowhere);
            assert_eq!(plan(mode, &[]), nowhere);
            assert_eq!(plan(mode, &[(false, 4096), (true, 8000)]), (true, Chip::Side, Chip::Main));
            // A PC with 16 GB, and one with 8.
            assert_ne!(plan(mode, &[(true, 8000)]).1, Chip::Processor);
            assert_eq!(plan(mode, &[(true, 4000)]), nowhere);
        }
        assert_eq!(plan(Mode::Auto, &[(false, 6144)]), (true, Chip::Main, Chip::Processor));
        assert_eq!(plan(Mode::Auto, &[(false, 8188)]), (false, Chip::Main, Chip::Processor));
        assert_eq!(plan(Mode::Auto, &[(false, 12282)]), (false, Chip::Main, Chip::Side));
        // The better one needs even more.
        assert_eq!(plan(Mode::Quality, &[(false, 4096)]), (false, Chip::Processor, Chip::Processor));
        // Whoever chooses a chip gets it.
        let chosen = |s: &str, cards: &[(bool, u32)]| {
            let set = Settings { translator_chip: s.into(), ..Default::default() };
            let p = Plan::new(&set, &Chips::made_up(cards), &have);
            (p.translator, p.careful)
        };
        assert_eq!(chosen("main", &[(false, 4096)]).0, Chip::Main);
        assert_eq!(chosen("processor", &[(false, 12282), (true, 8000)]), (Chip::Processor, Chip::Processor));
    }

    #[test]
    fn a_heavy_game_changes_nothing_when_the_lighter_one_runs_there_already() {
        let yes = || Some(PathBuf::new());
        let same = |cards: &[(bool, u32)], have: &Translators| {
            let c = Chips::made_up(cards);
            let plan = |mode| Plan::new(&Settings { mode, ..Default::default() }, &c, have);
            plan(Mode::Auto).same(&plan(Mode::AutoLight), &c)
        };
        let (both, best) = (Translators { best: yes(), light: yes() }, Translators { best: yes(), light: None });
        for one in [&[(false, 6144)][..], &[(false, 4096)], &[(true, 8000)], &[], &[(false, 4096), (true, 8000)]] {
            assert!(same(one, &both), "{one:?}");
        }
        assert!(same(&[(false, 8188)], &best));
        // From the better one to the lighter one, and from the card to the chip in the processor.
        assert!(!same(&[(false, 8188)], &both) && !same(&[(false, 6144), (true, 8000)], &both));
    }

    #[test]
    fn a_game_whose_files_are_held_can_still_be_translated() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = std::env::temp_dir().join(format!("yumemiru-held-game-{}", std::process::id()));
        let set = Settings::default();
        let open = |set: &Settings| Brain::open(&d, "a", yumemiru_core::prompt::Style::Sugoi, set);
        assert!(open(&set).is_ok());
        for p in [saved::lines(&d, "a"), saved::names_file(&d, "a")] {
            let before = std::fs::read(&p).unwrap();
            let h = std::fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
            assert!(open(&set).is_err());
            assert!(open(&Settings { incognito: true, ..set.clone() }).is_ok());
            drop(h);
            assert_eq!(std::fs::read(&p).unwrap(), before);
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_failed_start_is_forgotten_when_nobody_waits_for_it() {
        let d = std::env::temp_dir().join(format!("yumemiru-no-translator-{}", std::process::id()));
        let sh = Arc::new(Shared::default());
        sh.use_settings(Some("a"), Arc::new(Settings { incognito: true, ..Default::default() }));
        let game = Arc::new(Mutex::new(Some("a".to_string())));
        let k = Keeper {
            sh: sh.clone(),
            root: d.clone(),
            job: Arc::new(Job::new().unwrap()),
            chips: Default::default(),
            strong: Default::default(),
            game,
            plan: Default::default(),
        };
        let note = || sh.note.lock().unwrap().clone();
        let becomes = |right: &dyn Fn(&str) -> bool| {
            let t = Instant::now();
            while !right(&note()) {
                assert!(t.elapsed() < Duration::from_secs(20), "{}", note());
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let failed = |n: &str| n.starts_with("The translator couldn't start");
        sh.target.store(1, Ordering::Relaxed);
        let thread = std::thread::spawn(move || k.think());
        becomes(&failed);
        sh.paused.store(true, Ordering::Relaxed);
        becomes(&str::is_empty);
        sh.paused.store(false, Ordering::Relaxed);
        becomes(&failed);
        sh.target.store(0, Ordering::Relaxed);
        becomes(&str::is_empty);
        // What somebody else said since then stays.
        sh.target.store(1, Ordering::Relaxed);
        sh.paused.store(true, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(400));
        sh.paused.store(false, Ordering::Relaxed);
        becomes(&failed);
        sh.say("The text reader couldn't start.");
        sh.paused.store(true, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(note(), "The text reader couldn't start.");
        sh.quit.store(true, Ordering::Relaxed);
        thread.join().unwrap();
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_pc_whose_chips_cant_be_asked_for_translates_on_the_processor() {
        let d = Temp::new("no-chips");
        parts::pretend_engine(&d);
        let sh = Arc::new(Shared::default());
        sh.use_settings(Some("a"), Arc::new(Settings { incognito: true, ..Default::default() }));
        let k = Keeper {
            sh: sh.clone(),
            root: d.to_path_buf(),
            job: Arc::new(Job::new().unwrap()),
            chips: Default::default(),
            strong: Default::default(),
            game: Arc::new(Mutex::new(Some("a".to_string()))),
            plan: Default::default(),
        };
        sh.target.store(1, Ordering::Relaxed);
        let thread = std::thread::spawn(move || k.think());
        let t = Instant::now();
        // Then it's only the translator that's missing here.
        while !sh.note.lock().unwrap().contains(NO_TRANSLATOR) {
            assert!(t.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
        }
        // It really tried before.
        assert!(t.elapsed() > rest(1) + rest(2));
        sh.quit.store(true, Ordering::Relaxed);
        thread.join().unwrap();
    }

    /// The translating thread with games to open, but without any translator. It ends with the test.
    struct Play {
        sh: Arc<Shared>,
        game: Arc<Mutex<Option<String>>>,
        thread: Option<std::thread::JoinHandle<()>>,
        d: Temp,
    }

    impl Play {
        fn new(name: &str) -> Play {
            let d = Temp::new(name);
            let (sh, game) = (Arc::new(Shared::default()), Arc::new(Mutex::new(None)));
            let k = Keeper {
                sh: sh.clone(),
                root: d.to_path_buf(),
                job: Arc::new(Job::new().unwrap()),
                chips: Default::default(),
                strong: Default::default(),
                game: game.clone(),
                plan: Default::default(),
            };
            Play { sh, game, thread: Some(std::thread::spawn(move || k.think())), d }
        }

        /// This game is in front now, with these settings.
        fn open(&self, game: &str, window: isize, incognito: bool) {
            self.sh.use_settings(Some(game), Arc::new(Settings { incognito, ..Default::default() }));
            *self.game.lock().unwrap() = Some(game.into());
            self.sh.target.store(window, Ordering::Relaxed);
            self.round();
        }

        /// Wait until the thread has gone through everything once more. Known words are filled in once in each round, so
        /// the second one stands for a round that began after this was called.
        fn round(&self) {
            self.show("はじめから");
            self.show("つづきから");
        }

        /// Put this on the screen, and wait until it has its English.
        fn show(&self, word: &str) {
            use yumemiru_core::layout::Kind;
            let r = yumemiru_core::picture::Rect::new(20.0, 20.0, 320.0, 50.0);
            let para = yumemiru_core::layout::Para {
                rect: r,
                lines: vec![r],
                kind: if word.ends_with('。') { Kind::Prose } else { Kind::Label },
                units: vec![word.into()],
                has_cursor: false,
                tall: false,
                over: vec![],
                rows: vec![],
            };
            self.sh.scene.lock().unwrap().items = vec![crate::scene::Item::new(para)];
            let t = Instant::now();
            while !self.sh.scene.lock().unwrap().items.iter().all(|i| i.done()) {
                assert!(t.elapsed() < Duration::from_secs(60), "the thread is stuck");
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        fn say(&self, game: &str, en: &str) {
            saved::open(&self.d, game).unwrap().say("夢", en).unwrap();
        }

        fn history(&self, game: &str) -> Vec<String> {
            saved::open(&self.d, game).unwrap().history().into_iter().map(|l| l.en).collect()
        }

        fn quit(&mut self) {
            self.sh.quit.store(true, Ordering::Relaxed);
            self.sh.news.notify_all();
            self.thread.take().into_iter().for_each(|t| drop(t.join()));
        }
    }

    impl Drop for Play {
        fn drop(&mut self) {
            self.quit();
        }
    }

    #[test]
    fn incognito_also_deletes_what_was_saved_before_the_game_was_hidden() {
        let p = Play::new("hidden-meanwhile");
        p.say("a", "Before");
        p.open("a", 1, false);
        p.say("a", "Dream");
        let code = "hidden-0000000a";
        crate::hidden::rename(&p.d, "a", code).unwrap();
        p.sh.renamed.lock().unwrap().push(("a".into(), code.into()));
        p.open(code, 1, false);
        p.say(code, "Another dream");
        assert_eq!(p.history(code), ["Before", "Dream", "Another dream"]);
        p.open(code, 1, true);
        assert_eq!(p.history(code), ["Before"]);
    }

    #[test]
    fn lines_on_the_screen_are_only_saved_under_their_own_game() {
        let p = Play::new("two-games");
        p.open("a", 1, false);
        p.open("b", 2, false);
        // On the screen is something of B, and the translating thread still has A.
        p.sh.new_game("b");
        p.sh.use_settings(Some("a"), Arc::new(Settings::default()));
        *p.game.lock().unwrap() = Some("a".into());
        std::thread::sleep(Duration::from_millis(500));
        let word = |t: &str| {
            let r = yumemiru_core::picture::Rect::new(20.0, 20.0, 320.0, 50.0);
            crate::scene::Item::new(yumemiru_core::layout::Para {
                rect: r,
                lines: vec![r],
                kind: yumemiru_core::layout::Kind::Label,
                units: vec![t.into()],
                has_cursor: false,
                tall: false,
                over: vec![],
                rows: vec![],
            })
        };
        p.sh.scene.lock().unwrap().items = vec![word("はじめから")];
        std::thread::sleep(Duration::from_millis(1500));
        assert!(!p.sh.scene.lock().unwrap().items[0].done());
        p.sh.use_settings(Some("b"), Arc::new(Settings::default()));
        *p.game.lock().unwrap() = Some("b".into());
        p.round();
    }

    #[test]
    fn incognito_right_before_quitting_still_deletes_the_session() {
        let mut p = Play::new("last-moment");
        p.open("a", 1, false);
        p.say("a", "Dream");
        assert!(saved::names_file(&p.d, "a").exists());
        let sh = p.sh.clone();
        // The thread needs the scene in every round, so it can't get back to the settings before the end.
        let scene = sh.scene.lock().unwrap();
        std::thread::sleep(Duration::from_millis(500));
        sh.use_settings(Some("a"), Arc::new(Settings { incognito: true, ..Default::default() }));
        sh.quit.store(true, Ordering::Relaxed);
        drop(scene);
        p.quit();
        assert!(!saved::lines(&p.d, "a").exists() && !saved::names_file(&p.d, "a").exists());
    }

    #[test]
    fn a_translator_that_loads_notices_incognito() {
        let sh = Shared::default();
        let set = |incognito| Settings { incognito, ..Default::default() };
        sh.use_settings(Some("a"), Arc::new(set(false)));
        assert!(goes_on(&sh, &set(false), Some("a")));
        sh.use_settings(Some("a"), Arc::new(set(true)));
        assert!(!goes_on(&sh, &set(false), Some("a")));
        // It was on from the start, or it's on for another game that was opened meanwhile.
        assert!(goes_on(&sh, &set(true), Some("a")) && goes_on(&sh, &set(false), Some("b")));
    }

    #[test]
    fn quitting_deletes_nothing_of_a_game_without_incognito() {
        let mut p = Play::new("just-quit");
        p.open("a", 1, false);
        p.say("a", "Dream");
        // The settings are those of another game that's just being opened.
        p.sh.use_settings(Some("b"), Arc::new(Settings { incognito: true, ..Default::default() }));
        p.quit();
        assert_eq!(p.history("a"), ["Dream"]);
    }

    #[test]
    fn files_that_another_program_holds_at_first_are_used_once_they_are_free() {
        use std::os::windows::fs::OpenOptionsExt;
        let p = Play::new("held-at-first");
        p.say("a", "Dream");
        std::fs::write(saved::names_file(&p.d, "a"), "朝だ。 = It's morning.\n").unwrap();
        // The thread itself looks at all files when it starts.
        let hold = |p: std::path::PathBuf| {
            let t = Instant::now();
            loop {
                match std::fs::OpenOptions::new().read(true).share_mode(0).open(&p) {
                    Ok(h) => return h,
                    Err(e) => assert!(t.elapsed() < Duration::from_secs(60), "{e}"),
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let h = (hold(saved::lines(&p.d, "a")), hold(saved::names_file(&p.d, "a")));
        p.open("a", 1, false);
        assert!(p.sh.flash.lock().unwrap().as_ref().unwrap().0.contains("can't open this game's names list"));
        *p.sh.flash.lock().unwrap() = None;
        drop(h);
        // Only the names list knows this one.
        p.show("朝だ。");
        p.round();
        assert!(p.sh.flash.lock().unwrap().is_none());
        assert_eq!(p.sh.history.lock().unwrap().len(), 1);
        assert_eq!(p.history("a"), ["Dream", "It's morning."]);
        // From then on there's something to go back to.
        p.open("a", 1, true);
        assert_eq!(p.history("a"), ["Dream"]);
    }

    #[test]
    fn going_back_and_forth_between_two_games_forgets_nothing() {
        let p = Play::new("two-games");
        // Only the second one is incognito.
        p.open("a", 1, false);
        p.say("a", "Dream");
        p.open("b", 2, true);
        // This stands for what mustn't be touched when nobody has switched anything.
        p.say("b", "Sea");
        for _ in 0..2 {
            p.open("a", 1, false);
            p.open("b", 2, true);
        }
        assert_eq!((p.history("a"), p.history("b")), (vec!["Dream".to_string()], vec!["Sea".to_string()]));
        // Switched on for the first one too, while it's in front.
        p.open("a", 1, false);
        p.open("a", 1, true);
        assert!(!saved::lines(&p.d, "a").exists());
    }

    #[test]
    fn it_keeps_trying_but_less_and_less_often() {
        assert_eq!(rest(0), Duration::ZERO);
        assert!((1..12).all(|n| rest(n) <= rest(n + 1) && rest(n) > Duration::ZERO));
    }
}
