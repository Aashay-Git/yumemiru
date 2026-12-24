//! Finds lines of text with meikiocr, and reads them with meikiocr and PP-OCRv5 together.
//! How the meiki models are used follows meikiocr by rtr46 (https://github.com/rtr46/meikiocr, Apache-2.0).

use ort::environment::Environment;
use ort::session::Session;
use ort::value::Tensor;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use yumemiru_core::menu;
use yumemiru_core::picture::{Picture, Rect};
use yumemiru_core::text::{distance, japanese_count, letters_differ, looks_like_label, merge, numbers_of, settle, Seen};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
type R<T> = Result<T, Error>;

/// A slower, stronger reader for decorative text the quick ones can't settle.
pub trait StrongReader {
    fn read(&self, line: &Picture) -> Option<String>;
}

pub struct Reader {
    find: Session,
    meiki: Session,
    pp: Session,
    letters: Vec<String>,
    /// More copies of the PP-OCR reader for pages with many words, opened when the first of those comes.
    helpers: Vec<Session>,
    env: Environment,
    dir: PathBuf,
    /// What the readers saw in exactly these pixels. Menus are opened again and again.
    seen: HashMap<(bool, u64), Vec<Seen>>,
}

/// How many copies there are. One word on four threads takes nearly as long as on one, so it's better to read several at once.
const HELPERS: usize = 3;
/// Fewer new words than this aren't worth the trouble.
const MANY: usize = 4;
const MOST_SEEN: usize = 3000;

const PP: &str = "ppocr/inference.onnx";
const LETTERS: &str = "ppocr/inference.yml";

/// The letters that PP-OCR knows, in its own order: a list at the end of the file that describes it. Some are in quotes,
/// like `'!'`, where a quote itself is written twice.
fn letters_in(description: &str) -> Vec<String> {
    let lines = description.lines().skip_while(|l| l.trim() != "character_dict:").skip(1);
    lines
        .map_while(|l| l.trim_start_matches(' ').strip_prefix("- "))
        .map(|l| match l.strip_prefix('\'').and_then(|l| l.strip_suffix('\'')) {
            Some(q) if !q.is_empty() => q.replace("''", "'"),
            _ => l.strip_prefix('"').and_then(|l| l.strip_suffix('"')).filter(|q| !q.is_empty()).unwrap_or(l).to_string(),
        })
        .collect()
}

fn print_of(p: &Picture) -> u64 {
    let mut h = DefaultHasher::new();
    (p.w, p.h).hash(&mut h);
    h.write(&p.px);
    h.finish()
}

#[derive(Debug, Clone)]
pub struct Reading {
    pub text: String,
    pub sure: f32,
    /// The quick readers disagreed and nothing settled it.
    pub doubtful: bool,
    /// A sentence where the quick readers see different letters. The careful reader can settle it.
    pub split: bool,
}

fn open(env: &Environment, dir: &Path, file: &str, threads: usize) -> R<Session> {
    let b = Session::builder(env).map_err(|e| e.to_string())?;
    let b = b.with_intra_threads(threads).map_err(|e| e.to_string())?;
    // Let idle threads sleep. By default they spin, burning processor time the game could use.
    let mut b = b.with_intra_op_spinning(false).map_err(|e| e.to_string())?;
    b.commit_from_file(dir.join(file)).map_err(|e| format!("{file}: {e}").into())
}

fn to_chw(bgr: &[u8], w: usize, h: usize, out_w: usize, out_h: usize, f: impl Fn(u8) -> f32, pad: f32) -> Vec<f32> {
    let mut v = vec![pad; 3 * out_w * out_h];
    for c in 0..3 {
        for y in 0..h {
            let o = c * out_w * out_h + y * out_w;
            for x in 0..w {
                v[o + x] = f(bgr[(y * w + x) * 3 + c]);
            }
        }
    }
    v
}

/// PP-OCR's reading of one line.
fn pp(reader: &mut Session, letters: &[String], p: &Picture) -> R<Vec<Seen>> {
    const H: usize = 48;
    let w = ((p.w as f32 * H as f32 / p.h.max(1) as f32).round() as usize).clamp(16, 3200);
    // A few fixed widths, so the library can reuse its memory between lines.
    let full = w.max(320).next_multiple_of(160);
    let x = to_chw(&p.resize_bgr(w, H), w, H, full, H, |v| v as f32 / 127.5 - 1.0, 0.0);
    let out = reader.run(ort::inputs!["x" => Tensor::from_array(([1usize, 3, H, full], x))?])?;
    let (shape, v) = out[0].try_extract_tensor::<f32>()?;
    let n = shape[2] as usize;
    let (mut seen, mut last) = (Vec::new(), 0usize);
    for row in v.chunks_exact(n) {
        let (i, q) = row.iter().enumerate().fold((0, f32::MIN), |m, (i, &q)| if q > m.1 { (i, q) } else { m });
        if i != 0 && i != last {
            // The one after the last letter is a space, which Japanese doesn't need.
            seen.extend(letters.get(i - 1).map_or("", |s| s.as_str()).chars().map(|c| (c, q)));
        }
        last = i;
    }
    let end = seen.iter().rposition(|x| !x.0.is_whitespace()).map_or(0, |i| i + 1);
    seen.truncate(end);
    seen.drain(..seen.iter().take_while(|x| x.0.is_whitespace()).count());
    Ok(seen)
}

fn text(v: &[Seen]) -> String {
    v.iter().map(|x| x.0).collect()
}

fn sure(v: &[Seen]) -> f32 {
    v.iter().map(|x| x.1).sum::<f32>() / v.len().max(1) as f32
}

impl Reader {
    /// `dir` is the folder holding `onnxruntime.dll`, `meiki` and `ppocr`.
    pub fn open(dir: &Path, threads: usize) -> R<Self> {
        // The official library reports usage to Microsoft unless told not to. This app sends nothing to anyone.
        let env = ort::init_from(dir.join("onnxruntime.dll"))
            .map_err(|e| e.to_string())?
            .with_telemetry(false)
            .build()
            .map_err(|e| e.to_string())?;
        let letters = std::fs::read_to_string(dir.join(LETTERS)).map_err(|e| format!("{LETTERS}: {e}"))?;
        let letters = letters_in(&letters);
        if letters.is_empty() {
            return Err(format!("{LETTERS} has no list of letters in it").into());
        }
        Ok(Self {
            find: open(&env, dir, "meiki/meiki.text.detect.v0.1.960x544.onnx", threads)?,
            meiki: open(&env, dir, "meiki/meiki.text.rec.v0.960x32.onnx", threads)?,
            pp: open(&env, dir, PP, threads)?,
            letters,
            helpers: vec![],
            env,
            dir: dir.into(),
            seen: HashMap::new(),
        })
    }

    /// Where the lines of text are.
    pub fn find(&mut self, p: &Picture, least: f32) -> R<Vec<(Rect, f32)>> {
        const W: usize = 960;
        const H: usize = 544;
        let k = (W as f32 / p.w as f32).min(H as f32 / p.h as f32);
        let (w, h) = (((p.w as f32 * k).round() as usize).clamp(1, W), ((p.h as f32 * k).round() as usize).clamp(1, H));
        let x = to_chw(&p.resize_bgr(w, h), w, h, W, H, |v| v as f32 / 255.0, 0.0);
        let x = Tensor::from_array(([1usize, 3, H, W], x))?;
        let size = Tensor::from_array(([1usize, 2], vec![W as i64, H as i64]))?;
        let out = self.find.run(ort::inputs!["images" => x, "orig_target_sizes" => size])?;
        let (_, boxes) = out["boxes"].try_extract_tensor::<f32>()?;
        let (_, scores) = out["scores"].try_extract_tensor::<f32>()?;
        let mut v: Vec<(Rect, f32)> = boxes
            .chunks_exact(4)
            .zip(scores)
            .filter(|(_, &s)| s > least)
            .map(|(b, &s)| (Rect::new((b[0] / k).max(0.0), (b[1] / k).max(0.0), (b[2] / k).min(p.w as f32), (b[3] / k).min(p.h as f32)), s))
            .filter(|(r, _)| r.w() > 6.0 && r.h() > 6.0)
            .collect();
        // The same line is sometimes found twice. Keep the surer one.
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut keep: Vec<(Rect, f32)> = Vec::new();
        for c in v {
            if keep.iter().all(|o| shared(&o.0, &c.0) < 0.6 * o.0.area().min(c.0.area())) {
                keep.push(c);
            }
        }
        Ok(keep)
    }

    fn read_meiki(&mut self, p: &Picture) -> R<Vec<Seen>> {
        self.remembered(true, p, |s| Ok(s.meiki_letters(p)?.iter().map(|g| (g.2, g.3)).collect()))
    }

    fn read_pp(&mut self, p: &Picture) -> R<Vec<Seen>> {
        self.remembered(false, p, |s| pp(&mut s.pp, &s.letters, p))
    }

    fn remembered(&mut self, meiki: bool, p: &Picture, read: impl FnOnce(&mut Self) -> R<Vec<Seen>>) -> R<Vec<Seen>> {
        let k = (meiki, print_of(p));
        if let Some(t) = self.seen.get(&k) {
            return Ok(t.clone());
        }
        let t = read(self)?;
        self.keep(k, t.clone());
        Ok(t)
    }

    fn keep(&mut self, k: (bool, u64), t: Vec<Seen>) {
        if self.seen.len() >= MOST_SEEN {
            self.seen.clear();
        }
        self.seen.insert(k, t);
    }

    /// Read many short words at once, so that `read` finds them done. meiki gets them side by side in one strip. Its answer
    /// only counts when PP-OCR says the same; if not, `read` looks at the word by itself.
    pub fn prepare(&mut self, p: &Picture, all: &[Rect]) -> R<()> {
        const GAP: usize = 16;
        // The same cut-outs that `read` makes.
        let cut = |r: &Rect, k: f32| p.crop(&r.grow(r.h() * k, r.h() * k, p.w, p.h));
        let words: Vec<(Picture, Picture)> = all
            .iter()
            .filter(|r| r.w() < 7.0 * r.h())
            .map(|r| (cut(r, 0.08), cut(r, 0.0)))
            .filter(|w| w.1.w > 0 && w.1.h > 0 && !self.seen.contains_key(&(false, print_of(&w.0))))
            .collect();
        if words.len() < MANY {
            return Ok(());
        }
        let mut strip = Picture::new(960, 32);
        let mut quick: Vec<Vec<Seen>> = Vec::new();
        let mut at: Vec<(usize, usize)> = Vec::new();
        for i in 0..=words.len() {
            let w = words.get(i).map_or(0, |w| ((w.1.w * 32) as f32 / w.1.h as f32).round().max(1.0) as usize);
            let x = at.last().map_or(0, |a| a.1 + GAP);
            if i == words.len() || x + w > strip.w {
                let got = self.meiki_letters(&strip)?;
                for (a, b) in at.drain(..) {
                    quick.push(got.iter().filter(|g| (a as f32..b as f32).contains(&((g.0 + g.1) / 2.0))).map(|g| (g.2, g.3)).collect());
                }
                strip.px.fill(0);
            }
            if let Some((_, one)) = words.get(i) {
                let x = at.last().map_or(0, |a| a.1 + GAP);
                let small = one.resize_bgr(w, 32);
                for y in 0..32 {
                    for q in 0..w {
                        strip.px[(y * 960 + x + q) * 4..][..3].copy_from_slice(&small[(y * w + q) * 3..][..3]);
                    }
                }
                at.push((x, x + w));
            }
        }
        // 477/477 and MP need no second opinion: they aren't translated.
        let plain = |t: &[Seen]| sure(t) >= 0.6 && t.len() >= 2 && t.iter().all(|x| x.0.is_ascii());
        while self.helpers.len() < HELPERS {
            self.helpers.push(open(&self.env, &self.dir, PP, 1)?);
        }
        let (next, done) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
        let (letters, words, quick) = (&self.letters, &words, &quick);
        std::thread::scope(|s| {
            for h in &mut self.helpers {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(w) = words.get(i) else { break };
                    let t = if plain(&quick[i]) { Ok(quick[i].clone()) } else { pp(h, letters, &w.0) };
                    done.lock().unwrap().push((i, t));
                });
            }
        });
        for (i, t) in done.into_inner().unwrap() {
            let t = t?;
            let (a, b) = (text(&t), text(&quick[i]));
            if distance(&a, &b) == 0.0 || japanese_count(&a) + japanese_count(&b) == 0 {
                self.keep((true, print_of(&words[i].1)), quick[i].clone());
            }
            self.keep((false, print_of(&words[i].0)), t);
        }
        Ok(())
    }

    /// Every letter meiki finds: from where to where, which one, and how sure it is.
    fn meiki_letters(&mut self, p: &Picture) -> R<Vec<(f32, f32, char, f32)>> {
        const W: usize = 960;
        const H: usize = 32;
        let mut w = (p.w as f32 * H as f32 / p.h.max(1) as f32).round().max(1.0) as usize;
        let mut h = H;
        if w > W {
            h = ((H * W) as f32 / w as f32).round().max(1.0) as usize;
            w = W;
        }
        let x = to_chw(&p.resize_bgr(w, h), w, h, W, H, |v| v as f32 / 255.0, 0.0);
        let x = Tensor::from_array(([1usize, 3, H, W], x))?;
        let size = Tensor::from_array(([1usize, 2], vec![W as i64, H as i64]))?;
        let out = self.meiki.run(ort::inputs!["images" => x, "orig_target_sizes" => size])?;
        let codes: Vec<u32> = match out["char_codes"].try_extract_tensor::<i64>() {
            Ok((_, v)) => v.iter().map(|&c| c as u32).collect(),
            Err(_) => out["char_codes"].try_extract_tensor::<i32>()?.1.iter().map(|&c| c as u32).collect(),
        };
        let (_, boxes) = out["boxes"].try_extract_tensor::<f32>()?;
        let (_, scores) = out["scores"].try_extract_tensor::<f32>()?;
        let mut order: Vec<usize> = (0..codes.len()).filter(|&i| scores[i] >= 0.1).collect();
        order.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
        let mut got: Vec<(f32, f32, char, f32)> = Vec::new();
        for i in order {
            let (a, b) = (boxes[i * 4].min(w as f32), boxes[i * 4 + 2].min(w as f32));
            if got.iter().all(|g| ((b.min(g.1) - a.max(g.0)).max(0.0)) / (b - a + 1e-6) <= 0.3) {
                got.push((a, b, char::from_u32(codes[i]).unwrap_or(' '), scores[i]));
            }
        }
        got.sort_by(|a, b| a.0.total_cmp(&b.0));
        Ok(got)
    }

    /// What each quick reader sees on its own, and how sure it is. For measuring.
    pub fn read_both(&mut self, p: &Picture, r: &Rect) -> R<[(String, f32); 2]> {
        let pad = |k: f32| p.crop(&r.grow(r.h() * k, r.h() * k, p.w, p.h));
        Ok([self.read_pp(&pad(0.08))?, self.read_meiki(&pad(0.0))?].map(|v| (text(&v), sure(&v))))
    }

    /// Furigana: a dozen pixels high and often touching the word below, so that a little less or more in the picture
    /// changes what's read. Only meiki can read letters that small. `None` if it doesn't look like kana.
    pub fn read_furigana(&mut self, p: &Picture, r: &Rect) -> R<Option<String>> {
        let mut best: Option<(String, f32)> = None;
        for (up, down) in [(0.0, 0.0), (0.08, 0.08), (0.08, -0.12), (0.08, -0.25)] {
            let v =
                self.read_meiki(&p.crop(&Rect::new(r.x0 - r.h() * 0.08, r.y0 - r.h() * up, r.x1 + r.h() * 0.08, r.y1 + r.h() * down)))?;
            let (t, s) = (text(&v), sure(&v));
            if s >= 0.5 && t.chars().all(|c| matches!(c, '\u{3041}'..='\u{30FC}')) && best.as_ref().is_none_or(|b| s > b.1) {
                best = Some((t, s));
            }
        }
        Ok(best.map(|b| b.0))
    }

    /// Read everything anew. For measuring.
    pub fn forget(&mut self) {
        self.seen.clear();
    }

    /// Read one line. `strong` is only used for text that the quick readers can't agree on.
    pub fn read(&mut self, p: &Picture, r: &Rect, strong: Option<&dyn StrongReader>) -> R<Reading> {
        let mut out = self.read_words(p, r, strong)?;
        let pp = self.read_pp(&p.crop(&r.grow(r.h() * 0.08, r.h() * 0.08, p.w, p.h)))?;
        if pp.iter().any(|x| x.0.is_ascii_digit()) && sure(&pp) >= 0.7 {
            match numbers_of(&out.text, &text(&pp)) {
                Some(t) => out.text = t,
                None if sure(&pp) >= 0.93 => out = Reading { text: text(&pp), sure: sure(&pp), doubtful: false, split: false },
                None => {}
            }
        }
        Ok(out)
    }

    fn read_words(&mut self, p: &Picture, r: &Rect, strong: Option<&dyn StrongReader>) -> R<Reading> {
        let pad = |k: f32| p.crop(&r.grow(r.h() * k, r.h() * k, p.w, p.h));
        let normal = pad(0.08);
        let (a, b) = (self.read_pp(&normal)?, self.read_meiki(&pad(0.0))?);
        let (pp, pp_sure, mk, mk_sure) = (text(&a), sure(&a), text(&b), sure(&b));
        if distance(&pp, &mk) == 0.0 {
            return Ok(Reading { text: pp, sure: pp_sure.max(mk_sure), doubtful: false, split: false });
        }
        if japanese_count(&pp) + japanese_count(&mk) == 0 {
            return Ok(Reading { text: pp, sure: pp_sure.min(mk_sure), doubtful: false, split: false });
        }
        let short = looks_like_label(&pp) && looks_like_label(&mk);
        if !short {
            let (merged, close) = merge(&a, &b);
            // The careful reader is slow. Where one of the quick ones is much surer, it would only say the same.
            let split = close && letters_differ(&pp, &mk);
            let settled = strong.filter(|_| split).and_then(|s| s.read(&pad(0.15))).and_then(|t| settle(&t, &pp, &mk));
            let split = split && settled.is_none();
            let text = settled.unwrap_or(merged);
            return Ok(Reading { text, sure: pp_sure.max(mk_sure), doubtful: pp_sure < 0.9, split });
        }
        let mut all = vec![mk, pp];
        for k in [0.08, 0.16] {
            all.push(text(&self.read_meiki(&pad(k))?));
        }
        let close = menu::snap(&all);
        if let Some(s) = close.filter(|s| s.off <= 0.34 && s.lead > 0.2) {
            return Ok(Reading { text: s.word.into(), sure: 1.0 - s.off, doubtful: false, split: false });
        }
        if let Some(t) = agreed(&all) {
            return Ok(Reading { text: t, sure: 0.9, doubtful: false, split: false });
        }
        if let Some(t) = strong.and_then(|s| s.read(&pad(0.15))) {
            all.push(t.clone());
            if let Some(s) = menu::snap(&all).filter(|s| s.off <= 0.45 && s.lead > 0.2) {
                return Ok(Reading { text: s.word.into(), sure: 1.0 - s.off, doubtful: false, split: false });
            }
            return Ok(Reading { text: outvoted(&all, &t).unwrap_or(t), sure: 0.8, doubtful: false, split: false });
        }
        // No strong reader: take the reading most like the others.
        let best = (0..all.len()).min_by(|&a, &b| {
            let t = |i: usize| all.iter().map(|o| distance(o, &all[i])).sum::<f32>() + if i == 1 { 0.0 } else { 0.05 };
            t(a).total_cmp(&t(b))
        });
        Ok(Reading { text: all.swap_remove(best.unwrap_or(1)), sure: pp_sure.min(mk_sure).max(0.4), doubtful: true, split: false })
    }
}

/// Two different readers seeing exactly the same word is better proof than the careful reader alone, which sometimes makes
/// a word up. `all` is meiki, PP-OCR, then meiki again with more room around the line.
fn agreed(all: &[String]) -> Option<String> {
    let pp = &all[1];
    (japanese_count(pp) >= 3 && all[2..].contains(pp)).then(|| pp.clone())
}

/// The careful reader's word is like none of the others, while two of them are the same: then those are right.
fn outvoted(all: &[String], strong: &str) -> Option<String> {
    let quick = &all[..4];
    if quick.iter().any(|q| q == strong) {
        return None;
    }
    let twin = quick.iter().find(|q| japanese_count(q) >= 3 && quick.iter().filter(|o| o == q).count() >= 2)?;
    let near = quick.iter().map(|q| distance(q, twin)).sum::<f32>() / quick.len() as f32;
    (near <= 0.25 && distance(strong, twin) <= 0.5).then(|| twin.clone())
}

fn shared(a: &Rect, b: &Rect) -> f32 {
    (a.x1.min(b.x1) - a.x0.max(b.x0)).max(0.0) * (a.y1.min(b.y1) - a.y0.max(b.y0)).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn letters_come_out_of_their_quotes() {
        let l = letters_in("PostProcess:\n  character_dict:\n  - \u{3000}\n  - 一\n  - '!'\n  - ''''\n  - '\"'\n  - '-'\n");
        assert_eq!(l, ["\u{3000}", "一", "!", "'", "\"", "-"]);
        assert!(letters_in("character_dict_path: x").is_empty());
    }

    // The kind of mistakes the readers really make.
    #[test]
    fn two_readers_that_agree_are_believed() {
        assert_eq!(agreed(&s(&["抹奈ラテ", "抹茶ラテ", "抹茶ラテ", "拮荼ラテ"])).as_deref(), Some("抹茶ラテ"));
        assert_eq!(agreed(&s(&["バリスター", "バリスタ", "バリスタ", "バリスタ"])).as_deref(), Some("バリスタ"));
        assert_eq!(agreed(&s(&["スカコ", "ス九", "ズカコ", "スカフ"])), None);
    }

    #[test]
    fn a_word_made_up_by_the_careful_reader_is_outvoted() {
        assert_eq!(outvoted(&s(&["バリスター", "エリスタ", "バリスタ", "バリスタ", "パリスク"]), "パリスク").as_deref(), Some("バリスタ"));
        // It's still believed where the quick readers are lost, or where one of them says the same.
        assert_eq!(outvoted(&s(&["社会実路", "社会実", "社会集騎。", "社会集頼:"]), "社会実験:"), None);
        assert_eq!(outvoted(&s(&["アッハビカタ", "7/ビカA", "アソピカタ", "アリピカワ"]), "アソビカタ"), None);
    }
}
