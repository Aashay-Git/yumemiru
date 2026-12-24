//! A small toolkit for the settings window: text, buttons, switches and sliders, drawn with Direct2D. Everything is drawn
//! again after each click or movement, and a widget answers right where it's drawn. Sizes are in units of 1/96 inch.

use crate::covers::Look;
use std::collections::HashMap;
use windows::core::{w, Interface, Result, HSTRING};
use windows::Win32::Foundation::{HWND, SIZE};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{DeleteObject, HPALETTE};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY};
use windows_numerics::{Matrix3x2, Vector2};
use yumemiru_core::picture::{Picture, Rect};

/// Colours as 0xRRGGBB.
#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub back: u32,
    pub side: u32,
    pub card: u32,
    pub hover: u32,
    pub line: u32,
    pub text: u32,
    pub dim: u32,
    pub accent: u32,
    pub on_accent: u32,
    pub warn: u32,
}

/// The colours of the window: what they're called, whether they're dark, and back, side, card, hover, line, text, dim text,
/// accent and the text on it. The dark ones come first. Every text has a contrast of 4.5 or more on what it stands on.
pub const THEMES: [((&str, &str), bool, [u32; 9]); 20] = [
    (("night", "Night"), true, [0x14141c, 0x0f0f16, 0x1d1d28, 0x2a2a39, 0x303041, 0xececf4, 0xa0a0b6, 0xffd696, 0x1a1408]),
    (("black", "Black"), true, [0x000000, 0x000000, 0x0f0f12, 0x1d1d22, 0x2a2a30, 0xf2f2f2, 0x9a9aa2, 0xffd696, 0x1a1408]),
    (("graphite", "Graphite"), true, [0x1b1c1e, 0x151617, 0x252629, 0x323438, 0x3b3d42, 0xeeeeee, 0xa6a8ad, 0x8ab4f8, 0x0d1626]),
    (("ocean", "Ocean"), true, [0x0d1722, 0x09111a, 0x142333, 0x1d3247, 0x253d56, 0xe6f0f8, 0x8fa9bf, 0x5cc8ff, 0x06202e]),
    (("aurora", "Aurora"), true, [0x0c1a1a, 0x081313, 0x122626, 0x1b3636, 0x234444, 0xe4f4f1, 0x8db3ac, 0x5eead4, 0x06231e]),
    (("forest", "Forest"), true, [0x131a14, 0x0d130e, 0x1c261d, 0x28362a, 0x334435, 0xe9f2e8, 0x9db19d, 0x9ad77f, 0x10200a]),
    (("coffee", "Coffee"), true, [0x1c1613, 0x15100e, 0x281f1b, 0x382c26, 0x463830, 0xf5ece4, 0xb8a596, 0xe8b07a, 0x26160a]),
    (("crimson", "Crimson"), true, [0x1b1014, 0x140b0e, 0x28181d, 0x392229, 0x4a2d36, 0xf7eaed, 0xbd9aa3, 0xff7d92, 0x2b0a11]),
    (("yozakura", "Yozakura"), true, [0x1a121c, 0x130d15, 0x271b2a, 0x37273b, 0x46334b, 0xf6eaf5, 0xb7a0b8, 0xff9ecf, 0x2d0e20]),
    (("violet", "Violet"), true, [0x15121f, 0x0f0d17, 0x201b2f, 0x2e2743, 0x3a3254, 0xeeeaf9, 0xa79fc0, 0xb9a1ff, 0x170e2e]),
    (("neon", "Neon"), true, [0x0b0b14, 0x07070d, 0x141426, 0x20203a, 0x2c2c50, 0xecebff, 0x9b98c4, 0xff5fd2, 0x2a0620]),
    (("terminal", "Terminal"), true, [0x0a0f0a, 0x060a06, 0x111a11, 0x1b291b, 0x263826, 0xd8f5d8, 0x87ab87, 0x58e06a, 0x052209]),
    (("day", "Day"), false, [0xf5f4fa, 0xe9e7f2, 0xffffff, 0xeeecf6, 0xd9d6e6, 0x22202c, 0x625f76, 0x5552cc, 0xffffff]),
    (("snow", "Snow"), false, [0xf6f8fb, 0xe8edf4, 0xffffff, 0xedf2f8, 0xd3dce8, 0x1c2430, 0x57657a, 0x1f6fbf, 0xffffff]),
    (("paper", "Paper"), false, [0xf7f1e3, 0xece3cf, 0xfffaf0, 0xf3ead8, 0xddd0b6, 0x352b1e, 0x6e604b, 0x96601a, 0xffffff]),
    (("sakura", "Sakura"), false, [0xfdf4f6, 0xf8e4ea, 0xffffff, 0xfbecf1, 0xeed0da, 0x3a2630, 0x7e5a68, 0xc43f6c, 0xffffff]),
    (("matcha", "Matcha"), false, [0xf3f6ee, 0xe3ead8, 0xffffff, 0xecf2e3, 0xcfdac0, 0x26301f, 0x5b6a4f, 0x4c7a2c, 0xffffff]),
    (("mint", "Mint"), false, [0xeff8f5, 0xdcefe8, 0xffffff, 0xe6f4ef, 0xc5e0d6, 0x1a2e28, 0x4e6d63, 0x157a5a, 0xffffff]),
    (("lavender", "Lavender"), false, [0xf7f4fd, 0xeae3f8, 0xffffff, 0xf1ecfb, 0xd8cdee, 0x2b2438, 0x6a5f82, 0x7248c4, 0xffffff]),
    (("peach", "Peach"), false, [0xfff5ef, 0xfbe6da, 0xffffff, 0xfdeee5, 0xf0d3c2, 0x3a271d, 0x80614f, 0xb9500f, 0xffffff]),
];

pub fn palette(theme: &str, accent: &str) -> Palette {
    let (_, dark, c) = THEMES.iter().find(|t| t.0 .0 == theme).unwrap_or(&THEMES[0]);
    let mut t = Palette {
        dark: *dark,
        back: c[0],
        side: c[1],
        card: c[2],
        hover: c[3],
        line: c[4],
        text: c[5],
        dim: c[6],
        accent: c[7],
        on_accent: c[8],
        warn: if *dark { 0xffb35c } else { 0xb25400 },
    };
    // On a light window the pale versions would be hard to see.
    if let Some((on_dark, on_light)) = match accent {
        "moon" => Some((0xffd696, 0x96650a)),
        "sky" => Some((0x78bdff, 0x1f6fbf)),
        "rose" => Some((0xff8fb0, 0xc43f6c)),
        "mint" => Some((0x74dcae, 0x1c7f55)),
        "violet" => Some((0xb8a0ff, 0x6b48cf)),
        "orange" => Some((0xffa664, 0xb8560f)),
        "red" => Some((0xff8080, 0xc03030)),
        "teal" => Some((0x5eead4, 0x13756b)),
        "grey" => Some((0xd0d0d8, 0x55555f)),
        _ => None,
    } {
        (t.accent, t.on_accent) = if t.dark { (on_dark, 0x15120d) } else { (on_light, 0xffffff) };
    }
    t
}

pub fn colour(c: u32, a: f32) -> D2D1_COLOR_F {
    let f = |n: u32| (c >> n & 255) as f32 / 255.0;
    D2D1_COLOR_F { r: f(16), g: f(8), b: f(0), a }
}

fn frect(r: &Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x0, top: r.y0, right: r.x1, bottom: r.y1 }
}

pub fn inside(r: &Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x0 && p.0 < r.x1 && p.1 >= r.y0 && p.1 < r.y1
}

/// How text is written: its size, how bold, and where it stands in its space.
#[derive(Clone, Copy)]
pub struct Ink<'a> {
    pub size: f32,
    pub bold: bool,
    pub colour: u32,
    pub centre: bool,
    pub wrap: bool,
    pub font: &'a str,
}

pub const UI_FONT: &str = "Segoe UI";

pub fn ink(size: f32, colour: u32) -> Ink<'static> {
    Ink { size, bold: false, colour, centre: false, wrap: false, font: UI_FONT }
}

impl<'a> Ink<'a> {
    pub fn bold(self) -> Self {
        Ink { bold: true, ..self }
    }
    pub fn centre(self) -> Self {
        Ink { centre: true, ..self }
    }
    pub fn wrap(self) -> Self {
        Ink { wrap: true, ..self }
    }
    pub fn font(self, font: &str) -> Ink<'_> {
        Ink { size: self.size, bold: self.bold, colour: self.colour, centre: self.centre, wrap: self.wrap, font }
    }
}

/// What the mouse did since the last drawing.
#[derive(Default, Clone, Copy)]
pub struct Input {
    pub at: (f32, f32),
    pub pressed: bool,
    pub released: bool,
    /// The right button was let go, or the left one went down for the second time.
    pub right: bool,
    pub double: bool,
    pub wheel: f32,
    /// The scrolling came from a key, so it doesn't matter where the mouse is.
    pub by_key: bool,
}

pub struct Ui {
    pub target: ID2D1HwndRenderTarget,
    write: IDWriteFactory,
    formats: HashMap<(String, u32, bool, bool, bool), IDWriteTextFormat>,
    pub pal: Palette,
    pub input: Input,
    /// The widget the mouse button went down on.
    held: Option<String>,
    /// Something lies on top, so nothing here reacts.
    pub covered: bool,
    /// The mouse is over text that can be selected.
    pub beam: bool,
    clip: Vec<Rect>,
    /// Pictures that were asked for, by what they're of. None when there isn't one.
    pictures: HashMap<String, Option<ID2D1Bitmap>>,
    made: HashMap<String, Option<ID2D1Bitmap>>,
}

/// The picture in the content of a file. `b` has to stay as long as this is used.
unsafe fn decode(f: &IWICImagingFactory, b: &[u8]) -> Result<IWICBitmapSource> {
    unsafe {
        let s = f.CreateStream()?;
        s.InitializeFromMemory(b)?;
        f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?.cast()
    }
}

/// A picture from a file, or a cover made from the icon of a program.
fn load(target: &ID2D1HwndRenderTarget, what: &Look) -> Result<ID2D1Bitmap> {
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let file;
        let source: IWICBitmapSource = match what {
            Look::Cover(p) => {
                file = crate::covers::read(p)?;
                decode(&f, &file)?
            }
            Look::Icon(exe) => {
                let i: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(exe.as_str()), None)?;
                let b = i.GetImage(SIZE { cx: 256, cy: 256 }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)?;
                let r = f.CreateBitmapFromHBITMAP(b, HPALETTE::default(), WICBitmapUsePremultipliedAlpha);
                let _ = DeleteObject(b.into());
                let (r, mut p) = (r?, Picture::default());
                let (mut w, mut h) = (0, 0);
                r.GetSize(&mut w, &mut h)?;
                (p.w, p.h, p.px) = (w as usize, h as usize, vec![0; (w * h * 4) as usize]);
                r.CopyPixels(std::ptr::null(), w * 4, &mut p.px)?;
                let c = crate::covers::from_icon(&p);
                f.CreateBitmapFromMemory(c.w as u32, c.h as u32, &GUID_WICPixelFormat32bppPBGRA, c.w as u32 * 4, &c.px)?.cast()?
            }
        };
        // No larger than it's shown, or a cover would take megabytes.
        let (mut w, mut h) = (0, 0);
        source.GetSize(&mut w, &mut h)?;
        let k = (600.0 / h.max(1) as f32).min(1.0);
        let s = f.CreateBitmapScaler()?;
        s.Initialize(&source, ((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1), WICBitmapInterpolationModeFant)?;
        let c = f.CreateFormatConverter()?;
        c.Initialize(&s, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        target.CreateBitmapFromWicBitmap(&c, None)
    }
}

impl Ui {
    pub fn new(window: HWND, w: u32, h: u32, dpi: f32, pal: Palette) -> Result<Ui> {
        unsafe {
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let f: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            // Drawn by the processor, like the overlay: the graphics card belongs to the game.
            let p = D2D1_RENDER_TARGET_PROPERTIES { r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, dpiX: dpi, dpiY: dpi, ..Default::default() };
            let q = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd: window,
                pixelSize: D2D_SIZE_U { width: w, height: h },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            Ok(Ui {
                target: f.CreateHwndRenderTarget(&p, &q)?,
                write,
                formats: HashMap::new(),
                pal,
                input: Input::default(),
                held: None,
                covered: false,
                beam: false,
                clip: vec![],
                pictures: HashMap::new(),
                made: HashMap::new(),
            })
        }
    }

    /// Every font on this PC, and whether its letters are only signs.
    pub fn fonts(&self) -> Vec<(String, bool)> {
        let mut v = Vec::new();
        unsafe {
            let mut all = None;
            if self.write.GetSystemFontCollection(&mut all, false).is_err() {
                return v;
            }
            let Some(all) = all else { return v };
            for i in 0..all.GetFontFamilyCount() {
                let one = || -> Result<(String, bool)> {
                    let f = all.GetFontFamily(i)?;
                    let n = f.GetFamilyNames()?;
                    let (mut at, mut there) = (0, false.into());
                    n.FindLocaleName(w!("en-us"), &mut at, &mut there)?;
                    let at = if there.as_bool() { at } else { 0 };
                    let mut b = vec![0u16; n.GetStringLength(at)? as usize + 1];
                    n.GetString(at, &mut b)?;
                    let font = f.GetFirstMatchingFont(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)?;
                    let odd = font.IsSymbolFont().as_bool() || !font.HasCharacter('e' as u32)?.as_bool();
                    Ok((String::from_utf16_lossy(&b[..b.len() - 1]), odd))
                };
                v.extend(one());
            }
        }
        v.sort_by_key(|f| f.0.to_lowercase());
        v
    }

    fn format(&mut self, i: &Ink) -> Result<IDWriteTextFormat> {
        let k = (i.font.to_string(), (i.size * 10.0) as u32, i.bold, i.centre, i.wrap);
        if let Some(f) = self.formats.get(&k) {
            return Ok(f.clone());
        }
        // Looking through hundreds of fonts shouldn't pile up.
        if self.formats.len() > 200 {
            self.formats.clear();
        }
        unsafe {
            let f = self.write.CreateTextFormat(
                &HSTRING::from(i.font),
                None,
                if i.bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                i.size,
                w!("en-us"),
            )?;
            f.SetWordWrapping(if i.wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
            f.SetTextAlignment(if i.centre { DWRITE_TEXT_ALIGNMENT_CENTER } else { DWRITE_TEXT_ALIGNMENT_LEADING })?;
            if !i.wrap {
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                let dots = self.write.CreateEllipsisTrimmingSign(&f)?;
                f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dots)?;
            }
            self.formats.insert(k, f.clone());
            Ok(f)
        }
    }

    fn layout(&mut self, s: &str, i: &Ink, w: f32, h: f32) -> Result<(IDWriteTextLayout, DWRITE_TEXT_METRICS)> {
        let f = self.format(i)?;
        unsafe {
            let t: Vec<u16> = s.encode_utf16().collect();
            let l = self.write.CreateTextLayout(&t, &f, w.max(1.0), h.max(1.0))?;
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            Ok((l, m))
        }
    }

    /// How wide and high this text is within a width.
    pub fn measure(&mut self, s: &str, i: Ink, w: f32) -> (f32, f32) {
        self.layout(s, &i, w, 4000.0).map_or((0.0, i.size * 1.4), |(_, m)| (m.widthIncludingTrailingWhitespace, m.height))
    }

    pub fn text(&mut self, r: &Rect, s: &str, i: Ink) {
        self.text_at(r, s, i, 1.0);
    }

    pub fn text_at(&mut self, r: &Rect, s: &str, i: Ink, alpha: f32) {
        let Ok((l, _)) = self.layout(s, &i, r.w(), r.h()) else { return };
        unsafe {
            if let Ok(b) = self.target.CreateSolidColorBrush(&colour(i.colour, alpha), None) {
                self.target.DrawTextLayout(Vector2 { x: r.x0, y: r.y0 }, &l, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            }
        }
    }

    pub fn fill(&self, r: &Rect, round: f32, c: u32, alpha: f32) {
        unsafe {
            if let Ok(b) = self.target.CreateSolidColorBrush(&colour(c, alpha), None) {
                self.target.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: frect(r), radiusX: round, radiusY: round }, &b);
            }
        }
    }

    /// A picture that fills its place. Says whether there was one.
    pub fn picture(&mut self, r: &Rect, round: f32, what: &Look) -> bool {
        let id = format!("{what:?}");
        if !self.pictures.contains_key(&id) {
            let p = load(&self.target, what).ok();
            self.pictures.insert(id.clone(), p);
        }
        let Some(Some(b)) = self.pictures.get(&id) else { return false };
        unsafe {
            let s = b.GetSize();
            let k = (r.w() / s.width).max(r.h() / s.height);
            let (x, y) = ((r.x0 + r.x1 - s.width * k) / 2.0, (r.y0 + r.y1 - s.height * k) / 2.0);
            let how = D2D1_BITMAP_BRUSH_PROPERTIES { interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, ..Default::default() };
            let place = D2D1_BRUSH_PROPERTIES { opacity: 1.0, transform: Matrix3x2 { m11: k, m12: 0.0, m21: 0.0, m22: k, m31: x, m32: y } };
            if let Ok(brush) = self.target.CreateBitmapBrush(b, Some(&how), Some(&place)) {
                self.target.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: frect(r), radiusX: round, radiusY: round }, &brush);
            }
        }
        true
    }

    /// A picture made here, to be drawn as often as needed.
    pub fn keep_picture(&mut self, id: &str, p: &Picture) {
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let b = unsafe {
            self.target.CreateBitmap(D2D_SIZE_U { width: p.w as u32, height: p.h as u32 }, Some(p.px.as_ptr() as _), p.w as u32 * 4, &props)
        };
        self.made.insert(id.into(), b.ok());
    }

    pub fn kept_picture(&self, id: &str, r: &Rect, round: f32) {
        let Some(Some(b)) = self.made.get(id) else { return };
        unsafe {
            let k = r.w() / b.GetSize().width;
            let place =
                D2D1_BRUSH_PROPERTIES { opacity: 1.0, transform: Matrix3x2 { m11: k, m12: 0.0, m21: 0.0, m22: k, m31: r.x0, m32: r.y0 } };
            if let Ok(brush) = self.target.CreateBitmapBrush(b, None, Some(&place)) {
                self.target.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: frect(r), radiusX: round, radiusY: round }, &brush);
            }
        }
    }

    /// Load the pictures again: one of them was changed.
    pub fn forget_pictures(&mut self) {
        self.pictures.clear();
    }

    pub fn frame(&self, r: &Rect, round: f32, c: u32) {
        unsafe {
            if let Ok(b) = self.target.CreateSolidColorBrush(&colour(c, 1.0), None) {
                let r = Rect::new(r.x0 + 0.5, r.y0 + 0.5, r.x1 - 0.5, r.y1 - 0.5);
                self.target.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: frect(&r), radiusX: round, radiusY: round }, &b, 1.0, None);
            }
        }
    }

    pub fn circle(&self, x: f32, y: f32, r: f32, c: u32) {
        self.fill(&Rect::new(x - r, y - r, x + r, y + r), r, c, 1.0);
    }

    pub fn push_clip(&mut self, r: &Rect) {
        unsafe { self.target.PushAxisAlignedClip(&frect(r), D2D1_ANTIALIAS_MODE_ALIASED) };
        self.clip.push(*r);
    }

    pub fn pop_clip(&mut self) {
        if self.clip.pop().is_some() {
            unsafe { self.target.PopAxisAlignedClip() };
        }
    }

    pub fn over(&self, r: &Rect) -> bool {
        !self.covered && inside(r, self.input.at) && self.clip.iter().all(|c| inside(c, self.input.at))
    }

    /// Any place that can be clicked. Gives whether the mouse is over it, and whether it was clicked.
    pub fn click(&mut self, id: &str, r: &Rect) -> (bool, bool) {
        let over = self.over(r);
        if over && self.input.pressed {
            self.held = Some(id.into());
        }
        (over, over && self.input.released && self.held.as_deref() == Some(id))
    }

    pub fn button(&mut self, id: &str, r: &Rect, label: &str, strong: bool) -> bool {
        let (over, clicked) = self.click(id, r);
        let p = self.pal;
        if strong {
            self.fill(r, 7.0, p.accent, if over { 0.86 } else { 1.0 });
        } else {
            self.fill(r, 7.0, if over { p.hover } else { p.card }, 1.0);
            self.frame(r, 7.0, p.line);
        }
        self.text(
            &Rect::new(r.x0 + 8.0, r.y0, r.x1 - 8.0, r.y1),
            label,
            ink(13.0, if strong { p.on_accent } else { p.text }).bold().centre(),
        );
        clicked
    }

    /// Words that can be clicked.
    pub fn link(&mut self, id: &str, r: &Rect, label: &str) -> bool {
        let (over, clicked) = self.click(id, r);
        let p = self.pal;
        if over {
            self.fill(r, 6.0, p.hover, 1.0);
        }
        self.text(r, label, ink(12.5, p.accent).bold().centre());
        clicked
    }

    pub fn toggle(&mut self, id: &str, r: &Rect, on: bool) -> bool {
        let (over, clicked) = self.click(id, r);
        let p = self.pal;
        let round = r.h() / 2.0;
        self.fill(
            r,
            round,
            if on {
                p.accent
            } else if over {
                p.hover
            } else {
                p.back
            },
            1.0,
        );
        if !on {
            self.frame(r, round, p.dim);
        }
        self.circle(if on { r.x1 - round } else { r.x0 + round }, r.y0 + round, round - 4.0, if on { p.on_accent } else { p.dim });
        clicked
    }

    /// A small box to tick, with words behind it.
    pub fn tick(&mut self, id: &str, r: &Rect, label: &str, on: bool) -> bool {
        let (over, clicked) = self.click(id, r);
        let (p, m) = (self.pal, r.y0 + 11.0);
        let b = Rect::new(r.x0, m - 9.0, r.x0 + 18.0, m + 9.0);
        self.fill(
            &b,
            4.0,
            if on {
                p.accent
            } else if over {
                p.hover
            } else {
                p.back
            },
            1.0,
        );
        self.frame(&b, 4.0, if on { p.accent } else { p.dim });
        if on {
            self.text(&b, "\u{E73E}", ink(11.0, p.on_accent).font("Segoe MDL2 Assets").centre());
        }
        self.text(&Rect::new(r.x0 + 28.0, r.y0 + 1.0, r.x1, r.y1), label, ink(13.5, p.text).wrap());
        clicked
    }

    /// Gives the value under the mouse while it's dragged, and whether it was let go.
    pub fn slider(&mut self, id: &str, r: &Rect, share: f32) -> Option<(f32, bool)> {
        self.click(id, &Rect::new(r.x0 - 8.0, r.y0, r.x1 + 8.0, r.y1));
        let held = self.held.as_deref() == Some(id);
        let share = if held { ((self.input.at.0 - r.x0) / r.w()).clamp(0.0, 1.0) } else { share };
        let (p, y, x) = (self.pal, (r.y0 + r.y1) / 2.0, r.x0 + share * r.w());
        self.fill(&Rect::new(r.x0, y - 2.0, r.x1, y + 2.0), 2.0, p.line, 1.0);
        self.fill(&Rect::new(r.x0, y - 2.0, x, y + 2.0), 2.0, p.accent, 1.0);
        self.circle(x, y, if held { 9.0 } else { 8.0 }, p.accent);
        held.then_some((share, self.input.released))
    }

    /// Something that opens a list: the current value and a small arrow.
    pub fn opener(&mut self, id: &str, r: &Rect, label: &str, font: &str) -> bool {
        let (over, clicked) = self.click(id, r);
        let p = self.pal;
        self.fill(r, 7.0, if over { p.hover } else { p.back }, 1.0);
        self.frame(r, 7.0, p.line);
        self.text(&Rect::new(r.x0 + 12.0, r.y0, r.x1 - 28.0, r.y1), label, ink(13.5, p.text).font(font));
        self.text(&Rect::new(r.x1 - 26.0, r.y0, r.x1 - 8.0, r.y1), "\u{E70D}", ink(9.0, p.dim).font("Segoe MDL2 Assets").centre());
        clicked
    }

    /// A bar at the right edge for something longer than its space. Moves `at`, which counts from the top.
    pub fn scroll(&mut self, id: &str, r: &Rect, long: f32, at: &mut f32) {
        let most = (long - r.h()).max(0.0);
        if self.over(r) || self.input.by_key && !self.covered {
            *at -= self.input.wheel;
        }
        *at = at.clamp(0.0, most);
        if most <= 0.0 {
            return;
        }
        let track = Rect::new(r.x1 - 10.0, r.y0 + 2.0, r.x1 - 2.0, r.y1 - 2.0);
        self.click(id, &track);
        let bar = (track.h() * r.h() / long).max(28.0);
        if self.held.as_deref() == Some(id) {
            *at = ((self.input.at.1 - track.y0 - bar / 2.0) / (track.h() - bar) * most).clamp(0.0, most);
        }
        let y = track.y0 + (track.h() - bar) * *at / most;
        self.fill(&Rect::new(track.x0 + 2.0, y, track.x1 - 1.0, y + bar), 2.5, self.pal.dim, 0.55);
    }

    pub fn end(&mut self) {
        if self.input.released {
            self.held = None;
        }
        self.input = Input { at: self.input.at, ..Default::default() };
    }

    pub fn holding(&self) -> bool {
        self.held.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_locked_picture_of_a_hidden_game_can_be_shown() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        let d = crate::files::Temp::new("cover-shown");
        // Two pixels: the smallest kind of picture file, whole.
        let mut b = b"BM\x3E\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x02\0\0\0\x01\0\0\0\x01\0\x18\0".to_vec();
        b.resize(62, 0);
        let p = crate::covers::own(&d, "hidden-00000001");
        crate::covers::write(&p, &b).unwrap();
        assert!(!std::fs::read(&p).unwrap().starts_with(b"BM"));
        let size = |b: &[u8]| unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let (mut w, mut h) = (0, 0);
            decode(&f, b)?.GetSize(&mut w, &mut h).map(|_| (w, h))
        };
        assert_eq!(size(&crate::covers::read(&p).unwrap()).unwrap(), (2, 1));
        assert!(size(b"no picture").is_err() && size(b"").is_err());
    }

    fn contrast(a: u32, b: u32) -> f32 {
        let light = |c: u32| {
            let f = |n: u32| {
                let v = (c >> n & 255) as f32 / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * f(16) + 0.7152 * f(8) + 0.0722 * f(0) + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn every_theme_can_be_read_with_every_accent() {
        for t in &THEMES {
            for a in ["theme", "moon", "sky", "rose", "mint", "violet", "orange", "red", "teal", "grey"] {
                let p = palette(t.0 .0, a);
                assert_eq!(p.dark, contrast(p.back, 0) < contrast(p.back, 0xffffff));
                for (c, on, least) in [
                    (p.text, p.hover, 7.0),
                    (p.text, p.back, 7.0),
                    (p.dim, p.back, 4.5),
                    (p.dim, p.side, 4.5),
                    (p.dim, p.card, 4.5),
                    (p.accent, p.card, 3.8),
                    (p.on_accent, p.accent, 4.5),
                    (p.warn, p.card, 3.8),
                ] {
                    assert!(contrast(c, on) >= least, "{} with {a}: {c:06x} on {on:06x} is {:.1}", t.0 .1, contrast(c, on));
                }
            }
        }
    }
}
