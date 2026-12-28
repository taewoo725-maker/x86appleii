// made in Kim.T.W. 수정일 : 2026-12-26
//! 메뉴 글꼴 (Inter + Noto Sans KR, OFL 1.1). NEWmsx `shell/src/uifont.rs` 를 옮김 — 그릴 때 필요한 크기로 줄인다.
//! 글꼴 자료 형식은 `data/uifont/*.uifz` ("UIF1": 머리 16 바이트, 글자 표 16 바이트씩, 4비트 진하기).

use crate::gfx::Canvas;
use crate::pngdec::zlib_uncompress;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Regular,
    Semi,
    Bold,
}

const PACKED: [&[u8]; 3] = [
    include_bytes!("../data/uifont/ui400.uifz"),
    include_bytes!("../data/uifont/ui600.uifz"),
    include_bytes!("../data/uifont/ui700.uifz"),
];

const HEAD: usize = 16;
const REC: usize = 16;

pub struct Fonts<'a> {
    d: [&'a [u8]; 3],
}

fn unpacked_len(p: &[u8]) -> usize {
    u32::from_le_bytes([p[0], p[1], p[2], p[3]]) as usize
}

/// [`Fonts::unpack`] 에 줄 메모리 크기
pub fn need() -> usize {
    PACKED.iter().map(|p| unpacked_len(p)).sum()
}

#[derive(Clone, Copy)]
struct Glyph<'a> {
    w: u32,
    h: u32,
    left: i32,
    top: i32,
    adv: u32,
    bits: &'a [u8],
}

fn le32(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

#[derive(Clone, Copy)]
struct Src<'a> {
    d: &'a [u8],
    em: u32,
    line: u32,
    n: usize,
}

impl<'a> Src<'a> {
    fn new(d: &'a [u8]) -> Self {
        let le16 = |o: usize| u32::from(u16::from_le_bytes([d[o], d[o + 1]]));
        Self { d, em: le16(4).max(1), line: le16(8), n: le32(d, 12) as usize }
    }

    fn find(&self, cp: u32) -> Option<Glyph<'a>> {
        let (mut lo, mut hi) = (0, self.n);
        while lo < hi {
            let m = (lo + hi) / 2;
            let o = HEAD + m * REC;
            let c = le32(self.d, o);
            if c < cp {
                lo = m + 1;
            } else if c > cp {
                hi = m;
            } else {
                let (w, h) = (u32::from(self.d[o + 8]), u32::from(self.d[o + 9]));
                let at = HEAD + self.n * REC + le32(self.d, o + 4) as usize;
                let bits = self.d.get(at..at + (w.div_ceil(2) * h) as usize)?;
                let left = i32::from(self.d[o + 10] as i8);
                let top = i32::from(self.d[o + 11] as i8);
                let adv = u32::from(u16::from_le_bytes([self.d[o + 12], self.d[o + 13]]));
                return Some(Glyph { w, h, left, top, adv, bits });
            }
        }
        None
    }
}

fn alpha(g: &Glyph<'_>, x: u32, y: u32) -> u32 {
    let b = g.bits[(y * g.w.div_ceil(2) + x / 2) as usize];
    u32::from(if x & 1 == 0 { b >> 4 } else { b & 15 })
}

fn blit(c: &mut Canvas<'_>, g: &Glyph<'_>, x256: i64, y256: i64, px: u32, em: u32, rgb: u32) {
    let k = i64::from(px) * 256 / i64::from(em);
    if g.w == 0 || k <= 0 {
        return;
    }
    let (x0, y0) = (x256 + i64::from(g.left) * k, y256 + i64::from(g.top) * k);
    let (x1, y1) = (x0 + i64::from(g.w) * k, y0 + i64::from(g.h) * k);
    for ty in y0.div_euclid(256)..=(y1 - 1).div_euclid(256) {
        for tx in x0.div_euclid(256)..=(x1 - 1).div_euclid(256) {
            // 화면 한 점에 걸친 원본 점들의 넓이 평균
            let (l, t) = (tx * 256, ty * 256);
            let mut sum = 0i64;
            let mut sy = (t - y0).max(0) / k;
            while sy < i64::from(g.h) && y0 + sy * k < t + 256 {
                let oy = (y0 + (sy + 1) * k).min(t + 256) - (y0 + sy * k).max(t);
                let mut sx = (l - x0).max(0) / k;
                while sx < i64::from(g.w) && x0 + sx * k < l + 256 {
                    let ox = (x0 + (sx + 1) * k).min(l + 256) - (x0 + sx * k).max(l);
                    sum += ox * oy * i64::from(alpha(g, sx as u32, sy as u32));
                    sx += 1;
                }
                sy += 1;
            }
            let a = (sum * 255 / (15 * 256 * 256)) as u32;
            if a != 0 && tx >= 0 && ty >= 0 {
                c.blend(tx as usize, ty as usize, a.min(255), rgb);
            }
        }
    }
}

impl<'a> Fonts<'a> {
    pub fn unpack(store: &'a mut [u8]) -> Option<Self> {
        let mut rest = store;
        let mut d: [&'a [u8]; 3] = [&[]; 3];
        for (slot, p) in d.iter_mut().zip(PACKED) {
            let n = unpacked_len(p);
            if rest.len() < n {
                return None;
            }
            let (a, b) = rest.split_at_mut(n);
            rest = b;
            if zlib_uncompress(a, &p[4..]) != Some(n) || !a.starts_with(b"UIF1") {
                return None;
            }
            *slot = a;
        }
        Some(Self { d })
    }

    fn glyph(&self, face: Face, ch: char) -> Option<(Glyph<'a>, u32)> {
        let src = Src::new(self.d[face as usize]);
        src.find(u32::from(ch)).or_else(|| src.find(u32::from('?'))).map(|g| (g, src.em))
    }

    /// 1/256 점 단위 글자 폭
    fn adv(&self, face: Face, ch: char, px: u32) -> i64 {
        self.glyph(face, ch).map_or(0, |(g, em)| i64::from(g.adv) * i64::from(px) * 16 / i64::from(em))
    }

    pub fn width(&self, face: Face, s: &str, px: u32) -> u32 {
        let sum: i64 = s.chars().map(|ch| self.adv(face, ch, px)).sum();
        (sum + 255).div_euclid(256) as u32
    }

    /// 높이 `h` 칸의 세로 가운데에 글을 그린다. `max` 폭을 넘으면 `…`. 그린 폭을 돌려준다.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, c: &mut Canvas<'_>, face: Face, x: u32, y: u32, h: u32, s: &str, px: u32, rgb: u32, max: u32) -> u32 {
        let src = Src::new(self.d[face as usize]);
        let k = i64::from(px) * 256 / i64::from(src.em);
        let base = i64::from(y) * 256 + (i64::from(h) * 256 - i64::from(src.line) * k) / 2;
        let cut = self.width(face, s, px) > max;
        let limit = if cut { max.saturating_sub(self.width(face, "…", px)) } else { max };
        let start = i64::from(x) * 256;
        let mut pen = start;
        for ch in s.chars() {
            let adv = self.adv(face, ch, px);
            if (pen + adv - start + 255) / 256 > i64::from(limit) {
                break;
            }
            if let Some((g, em)) = self.glyph(face, ch) {
                blit(c, &g, pen, base, px, em, rgb);
            }
            pen += adv;
        }
        if cut && let Some((g, em)) = self.glyph(face, '…') {
            blit(c, &g, pen, base, px, em, rgb);
            pen += self.adv(face, '…', px);
        }
        ((pen - start + 255) / 256) as u32
    }
}
