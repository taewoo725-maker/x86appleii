// made in Kim.T.W. 수정일 : 2026-12-27
//! 내장 작은 글꼴(X86MSX `font`)

/// 글자 하나
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph {
    /// 가로 폭(점)
    pub adv: u8,
    bpr: u8,
    off: u32,
}

/// 글꼴
pub struct Font {
    tab: &'static [u8],
    bits: &'static [u8],
    /// 줄 높이
    pub height: u32,
    /// 기준선(위에서부터)
    pub ascent: u32,
    /// 4비트 알파(부드러운 글꼴, 9.0.23 `UiFont.aa`). 아니면 1비트 점글꼴
    aa: bool,
    /// 배율 2 에서 대신 그리는 두 배 글꼴 (글자표, 비트맵, 줄 높이, 기준선) — 9.0.23 `UiFont.hd`
    hd: Option<(&'static [u8], &'static [u8], u32, u32)>,
    /// 내장 글꼴: USB 글꼴이 [`install`] 되어 있으면 그것을 씀
    swap: bool,
}

const REC: usize = 12;

/// 내장 작은 글꼴(줄 높이 16)
pub static SMALL: Font = Font {
    tab: include_bytes!("../data/font_small.tab"),
    bits: include_bytes!("../data/font_small.bits"),
    height: 16,
    ascent: 14,
    aa: false,
    hd: None,
    swap: true,
};

impl Font {
    fn src(&self) -> &Font {
        self
    }

    /// 글자 수
    pub fn count(&self) -> usize {
        self.src().tab.len() / REC
    }

    fn rec(&self, i: usize) -> (u32, Glyph) {
        let r = &self.tab[i * REC..i * REC + REC];
        let cp = u32::from_le_bytes([r[0], r[1], r[2], r[3]]);
        (
            cp,
            Glyph {
                off: u32::from_le_bytes([r[4], r[5], r[6], r[7]]),
                adv: r[8],
                bpr: r[9],
            },
        )
    }

    /// 코드 포인트 `cp` 의 글자(9.0.23 `font_glyph`: 이진 탐색). 없으면 `None`.
    pub fn glyph(&self, cp: u32) -> Option<Glyph> {
        let f = self.src();
        let (mut lo, mut hi) = (0isize, (f.tab.len() / REC) as isize - 1);
        while lo <= hi {
            let mid = (lo + hi) / 2;
            let (c, g) = f.rec(mid as usize);
            if c == cp {
                return Some(g);
            }
            if c < cp {
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
        }
        None
    }

    /// 글자 없으면 '?' 로 (9.0.23 `draw_glyph`)
    pub fn glyph_or_q(&self, cp: u32) -> Option<Glyph> {
        self.glyph(cp).or_else(|| self.glyph(u32::from(b'?')))
    }

    /// 글자 `g` 의 `r` 줄 `c` 칸 진하기 0~15 (9.0.23 `glyph_a`: 1비트 글꼴은 0 또는 15)
    pub fn alpha(&self, g: Glyph, r: u32, c: u32) -> u8 {
        let f = self.src();
        if f.aa {
            let at = g.off as usize + r as usize * usize::from(g.bpr) + (c >> 1) as usize;
            let v = f.bits.get(at).copied().unwrap_or(0);
            if c & 1 != 0 { v & 15 } else { v >> 4 }
        } else {
            let at = g.off as usize + r as usize * usize::from(g.bpr) + (c >> 3) as usize;
            if f.bits.get(at).is_some_and(|b| b & (0x80 >> (c & 7)) != 0) {
                15
            } else {
                0
            }
        }
    }

    /// 글자 `g` 의 `r` 줄 `c` 칸이 켜져 있는가 (부드러운 글꼴은 반 넘게 진하면)
    pub fn pixel(&self, g: Glyph, r: u32, c: u32) -> bool {
        self.alpha(g, r, c) >= 8
    }

    /// 배율 2 에서 대신 그리는 두 배 글꼴 (9.0.23 `UiFont.hd` — 파일 글꼴의 아홉째)
    pub fn hd(&self) -> Option<Font> {
        let f = self.src();
        f.hd.map(|(tab, bits, height, ascent)| Font {
            tab,
            bits,
            height,
            ascent,
            aa: f.aa,
            hd: None,
            swap: false,
        })
    }

    /// 문자열(UTF-8)의 가로 폭(점)
    pub fn text_width(&self, s: &str) -> u32 {
        s.chars()
            .map(|ch| self.glyph_or_q(ch as u32).map_or(0, |g| u32::from(g.adv)))
            .sum()
    }
}
