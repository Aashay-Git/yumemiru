//! A captured picture (BGRA, 4 bytes a pixel) and the few operations the app needs on it.

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self { x0, y0, x1, y1 }
    }
    pub fn w(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn h(&self) -> f32 {
        self.y1 - self.y0
    }
    pub fn area(&self) -> f32 {
        self.w().max(0.0) * self.h().max(0.0)
    }
    pub fn union(&self, o: &Rect) -> Rect {
        Rect::new(self.x0.min(o.x0), self.y0.min(o.y0), self.x1.max(o.x1), self.y1.max(o.y1))
    }
    pub fn overlap(&self, o: &Rect) -> f32 {
        Rect::new(self.x0.max(o.x0), self.y0.max(o.y0), self.x1.min(o.x1), self.y1.min(o.y1)).area()
    }
    /// Does one lie on the other, or in it? A word and the line it's in do, however long the line is.
    pub fn on(&self, o: &Rect) -> bool {
        self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1 && self.overlap(o) > 0.4 * self.area().min(o.area())
    }
    /// Shared area divided by combined area: 1 is identical, 0 is apart.
    pub fn iou(&self, o: &Rect) -> f32 {
        let i = if self.x0 < o.x1 && o.x0 < self.x1 && self.y0 < o.y1 && o.y0 < self.y1 { self.overlap(o) } else { 0.0 };
        i / (self.area() + o.area() - i).max(1e-6)
    }
    pub fn grow(&self, x: f32, y: f32, w: usize, h: usize) -> Rect {
        Rect::new((self.x0 - x).max(0.0), (self.y0 - y).max(0.0), (self.x1 + x).min(w as f32), (self.y1 + y).min(h as f32))
    }
}

#[derive(Clone, Default)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl Picture {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, px: vec![0; w * h * 4] }
    }

    pub fn at(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * self.w + x) * 4;
        [self.px[i], self.px[i + 1], self.px[i + 2]]
    }

    pub fn crop(&self, r: &Rect) -> Picture {
        let (x0, y0) = (r.x0.max(0.0) as usize, r.y0.max(0.0) as usize);
        let (x1, y1) = ((r.x1.ceil() as usize).min(self.w), (r.y1.ceil() as usize).min(self.h));
        if x1 <= x0 || y1 <= y0 {
            return Picture::default();
        }
        let mut out = Picture::new(x1 - x0, y1 - y0);
        for y in y0..y1 {
            let s = (y * self.w + x0) * 4;
            let d = (y - y0) * out.w * 4;
            out.px[d..d + out.w * 4].copy_from_slice(&self.px[s..s + out.w * 4]);
        }
        out
    }

    /// Rows become columns.
    pub fn on_its_side(&self) -> Picture {
        let mut o = Picture::new(self.h, self.w);
        for y in 0..self.h {
            for x in 0..self.w {
                let (a, b) = ((y * self.w + x) * 4, (x * self.h + y) * 4);
                o.px[b..b + 4].copy_from_slice(&self.px[a..a + 4]);
            }
        }
        o
    }

    pub fn resized(&self, w: usize, h: usize) -> Picture {
        let mut o = Picture::new(w.max(1), h.max(1));
        for (d, c) in o.px.chunks_exact_mut(4).zip(self.resize_bgr(w.max(1), h.max(1)).chunks_exact(3)) {
            d[..3].copy_from_slice(c);
            d[3] = 255;
        }
        o
    }

    /// Bilinear resize to `nw` by `nh`, as 3 bytes a pixel (BGR). Matches the sampling the OCR models expect.
    pub fn resize_bgr(&self, nw: usize, nh: usize) -> Vec<u8> {
        let mut out = vec![0u8; nw * nh * 3];
        if self.w == 0 || self.h == 0 {
            return out;
        }
        let (sx, sy) = (self.w as f32 / nw as f32, self.h as f32 / nh as f32);
        let cols: Vec<(usize, usize, i32)> = (0..nw)
            .map(|x| {
                let f = ((x as f32 + 0.5) * sx - 0.5).max(0.0);
                let a = (f as usize).min(self.w - 1);
                (a * 4, (a + 1).min(self.w - 1) * 4, ((f - a as f32) * 256.0) as i32)
            })
            .collect();
        for y in 0..nh {
            let f = ((y as f32 + 0.5) * sy - 0.5).max(0.0);
            let a = (f as usize).min(self.h - 1);
            let b = (a + 1).min(self.h - 1);
            let fy = ((f - a as f32) * 256.0) as i32;
            let (ra, rb) = (&self.px[a * self.w * 4..(a + 1) * self.w * 4], &self.px[b * self.w * 4..(b + 1) * self.w * 4]);
            let row = &mut out[y * nw * 3..(y + 1) * nw * 3];
            for (d, &(l, r, fx)) in row.chunks_exact_mut(3).zip(&cols) {
                for c in 0..3 {
                    let t = ra[l + c] as i32 * (256 - fx) + ra[r + c] as i32 * fx;
                    let u = rb[l + c] as i32 * (256 - fx) + rb[r + c] as i32 * fx;
                    d[c] = ((t * (256 - fy) + u * fy + (1 << 15)) >> 16) as u8;
                }
            }
        }
        out
    }

    /// The visible game area when a fullscreen 4:3 game sits inside black side bars (pillarboxes).
    pub fn content_bounds(&self) -> Rect {
        let full = Rect::new(0.0, 0.0, self.w as f32, self.h as f32);
        if self.w < 100 || self.h < 100 {
            return full;
        }
        let rows = (0..self.h).step_by(4);
        let row_n = rows.clone().count();
        let black_col = |x: usize| {
            let b = (0..self.h).step_by(4).filter(|&y| luma(self.at(x, y)) <= 8).count();
            b * 50 >= row_n * 49
        };
        let mut lx = 0;
        while lx < self.w && black_col(lx) {
            lx += 1;
        }
        let mut rx = self.w;
        while rx > lx && black_col(rx - 1) {
            rx -= 1;
        }
        let (bar_l, bar_r) = (lx, self.w - rx);
        if lx < rx
            && bar_l >= self.w / 25
            && bar_r >= self.w / 25
            && bar_l <= self.w / 4
            && bar_r <= self.w / 4
            && bar_l.abs_diff(bar_r) <= (self.w / 40).max(16)
        {
            Rect::new(lx as f32, 0.0, rx as f32, self.h as f32)
        } else {
            full
        }
    }

    /// From an uncompressed BMP file with 32 bits for each pixel, or 24 as Paint saves them.
    pub fn from_bmp(b: &[u8]) -> Result<Picture, &'static str> {
        // 3 is for uncompressed ones that also say which byte is which colour.
        if b.len() < 54 || &b[..2] != b"BM" || !matches!((b[28], b[30]), (24, 0) | (32, 0 | 3)) {
            return Err("the picture has to be a BMP with 24 or 32 bits");
        }
        let n = |o: usize| i32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let (start, w, h) = (n(10) as u32 as usize, n(18).max(0) as usize, n(22));
        let (rows, each) = (h.unsigned_abs() as usize, b[28] as usize / 8);
        // Every row is filled up to four bytes.
        let row = (w * each).next_multiple_of(4);
        if w == 0 || b.len().saturating_sub(start) / row < rows {
            return Err("the picture is cut short");
        }
        let mut p = Picture::new(w, rows);
        for y in 0..rows {
            // Most are stored from the bottom up.
            let from = if h < 0 { y } else { rows - 1 - y };
            for (to, px) in p.px[y * w * 4..][..w * 4].chunks_exact_mut(4).zip(b[start + from * row..].chunks_exact(each)) {
                to[3] = 255;
                to[..each].copy_from_slice(px);
            }
        }
        Ok(p)
    }

    /// A plain uncompressed BMP file, which the image model's server accepts.
    pub fn to_bmp(&self) -> Vec<u8> {
        let size = 54 + self.px.len();
        let mut b = Vec::with_capacity(size);
        b.extend_from_slice(b"BM");
        b.extend_from_slice(&(size as u32).to_le_bytes());
        b.extend_from_slice(&[0; 4]);
        b.extend_from_slice(&54u32.to_le_bytes());
        b.extend_from_slice(&40u32.to_le_bytes());
        b.extend_from_slice(&(self.w as i32).to_le_bytes());
        b.extend_from_slice(&(-(self.h as i32)).to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&32u16.to_le_bytes());
        b.extend_from_slice(&[0; 24]);
        b.extend_from_slice(&self.px);
        b
    }
}

pub fn luma(p: [u8; 3]) -> i32 {
    (p[0] as i32 * 29 + p[1] as i32 * 150 + p[2] as i32 * 77) >> 8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_pillarbox_content_bounds_and_ignores_black_screens() {
        let mut p = Picture::new(1920, 1080);
        for y in 0..1080 {
            for x in 240..1680 {
                p.px[(y * 1920 + x) * 4..][..4].copy_from_slice(&[80, 100, 120, 255]);
            }
        }
        assert_eq!(p.content_bounds(), Rect::new(240.0, 0.0, 1680.0, 1080.0));

        let black = Picture::new(1920, 1080);
        assert_eq!(black.content_bounds(), Rect::new(0.0, 0.0, 1920.0, 1080.0));

        let mut wide = Picture::new(640, 480);
        wide.px.fill(100);
        assert_eq!(wide.content_bounds(), Rect::new(0.0, 0.0, 640.0, 480.0));
    }

    #[test]
    fn a_picture_that_paint_saved_can_be_opened() {
        let mut p = Picture::new(3, 2);
        p.px = (0..24).map(|i| if i % 4 == 3 { 255 } else { i }).collect();
        assert_eq!(Picture::from_bmp(&p.to_bmp()).unwrap().px, p.px);
        // 24 bits, from the bottom up, with three bytes at the end of each row that mean nothing.
        let mut b = p.to_bmp()[..54].to_vec();
        b[22..26].copy_from_slice(&2i32.to_le_bytes());
        b[28] = 24;
        for y in [1, 0] {
            p.px[y * 12..][..12].chunks(4).for_each(|x| b.extend(&x[..3]));
            b.extend([9; 3]);
        }
        assert_eq!(Picture::from_bmp(&b).unwrap().px, p.px);
        assert!(Picture::from_bmp(&b[..b.len() - 1]).is_err());
        b[28] = 8;
        assert!(Picture::from_bmp(&b).is_err() && Picture::from_bmp(b"BM").is_err());
    }
}
