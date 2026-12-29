// made in Kim.T.W. 수정일 : 2026-12-29
//! Apple 화면(560×192 색 번호)을 PC 화면에 4:3 으로 키워 그린다. 색·모니터 종류는 X86APPLEII 2.9.11 (`fe.c`).

use crate::gfx::Canvas;
use a2_core::video::{HEIGHT, WIDTH};

/// LoRes 16색
const RGB: [u32; 16] = [
    0x00_00_00, 0xDD_00_33, 0x00_00_99, 0xDD_22_DD, 0x00_77_22, 0x55_55_55, 0x22_22_FF, 0x66_AA_FF, 0x88_55_00, 0xFF_66_00, 0xAA_AA_AA, 0xFF_99_88, 0x11_DD_00, 0xFF_FF_00,
    0x44_FF_99, 0xFF_FF_FF,
];

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Monitor {
    #[default]
    Color,
    Gray,
    Green,
    Amber,
    /// 컬러, 윤곽 선명
    Sharp,
}

impl Monitor {
    pub fn next(self) -> Self {
        match self {
            Self::Color => Self::Sharp,
            Self::Sharp => Self::Gray,
            Self::Gray => Self::Green,
            Self::Green => Self::Amber,
            Self::Amber => Self::Color,
        }
    }

    /// 단색 모니터인지
    pub fn is_mono(self) -> bool {
        matches!(self, Self::Gray | Self::Green | Self::Amber)
    }
}

/// 모니터 종류에 맞춘 색
pub(crate) fn tint(c: u32, m: Monitor) -> u32 {
    let (r, g, b) = (c >> 16, (c >> 8) & 255, c & 255);
    let l = (r * 30 + g * 59 + b * 11) / 100;
    match m {
        Monitor::Color | Monitor::Sharp => c,
        Monitor::Gray => l << 16 | l << 8 | l,
        Monitor::Green => (l * 20 / 100) << 16 | l << 8 | (l * 30 / 100),
        Monitor::Amber => l << 16 | (l * 70 / 100) << 8,
    }
}

pub(crate) fn palette(m: Monitor) -> [u32; 16] {
    RGB.map(|c| tint(c, m))
}

/// 그림이 놓일 자리 `(x, y, 폭, 높이)`: 4:3, 가운데
pub fn place(w: usize, h: usize) -> (usize, usize, usize, usize) {
    let (mut sw, mut sh) = (h * 4 / 3, h);
    if sw > w {
        (sw, sh) = (w, w * 3 / 4);
    }
    ((w - sw) / 2, (h - sh) / 2, sw, sh)
}

/// `0x00RRGGBB` 그림(`width`×`height`)을 [`place`] 자리에 키워 그린다 (IIgs 화면)
pub fn draw_rgb(c: &mut Canvas<'_>, src: &[u32], width: usize, height: usize, monitor: Monitor, scanlines: bool, mask: bool) {
    let (x, y, sw, sh) = place(c.w, c.h);
    let cw = c.w;
    for sy in 0..height {
        let (y0, y1) = (y + sy * sh / height, y + (sy + 1) * sh / height);
        if y1 <= y0 {
            continue;
        }
        let row = &src[sy * width..(sy + 1) * width];
        let first = y0 * cw + x;
        let step = (width << 16) / sw.max(1);
        let mut at = 0;
        for p in &mut c.px[first..first + sw] {
            let v = row[at >> 16];
            *p = if monitor.is_mono() { tint(v, monitor) } else { v };
            at += step;
        }
        if mask {
            shadow(&mut c.px[first..first + sw]);
        }
        for dy in y0 + 1..y1 {
            c.px.copy_within(first..first + sw, dy * cw + x);
        }
        // 스캔라인: Apple 줄마다 마지막 줄을 어둡게 (그림은 두 줄이 한 줄)
        if scanlines && sy & 1 == 1 {
            for p in &mut c.px[(y1 - 1) * cw + x..][..sw] {
                *p = (*p >> 1) & 0x7F_7F_7F;
            }
        }
    }
}

/// 섀도 마스크: 칸마다 R·G·B 하나만 밝게, 나머지는 3/4. 늘리기 전 첫 줄에만 해서 부담이 거의 없다
fn shadow(row: &mut [u32]) {
    const DIM: [u32; 3] = [0x00_FFFF, 0xFF_00FF, 0xFF_FF00];
    for three in row.chunks_mut(3) {
        for (p, dim) in three.iter_mut().zip(DIM) {
            *p -= (*p >> 2) & 0x3F_3F3F & dim;
        }
    }
}

/// 그림만 그린다 (둘레는 건드리지 않음)
pub fn draw(c: &mut Canvas<'_>, frame: &[u8], monitor: Monitor, scanlines: bool, mask: bool) {
    let pal = palette(monitor);
    let (x, y, sw, sh) = place(c.w, c.h);
    let cw = c.w;
    for sy in 0..HEIGHT {
        let (y0, y1) = (y + sy * sh / HEIGHT, y + (sy + 1) * sh / HEIGHT);
        if y1 <= y0 {
            continue;
        }
        let src = &frame[sy * WIDTH..(sy + 1) * WIDTH];
        let first = y0 * cw + x;
        // 첫 줄을 16.16 고정 소수점으로 늘리고 나머지는 베낀다
        let step = (WIDTH << 16) / sw.max(1);
        let mut at = 0;
        for p in &mut c.px[first..first + sw] {
            *p = pal[usize::from(src[at >> 16] & 15)];
            at += step;
        }
        if mask {
            shadow(&mut c.px[first..first + sw]);
        }
        for dy in y0 + 1..y1 {
            c.px.copy_within(first..first + sw, dy * cw + x);
        }
        // 스캔라인: 마지막 줄을 어둡게
        if scanlines && y1 - y0 >= 2 {
            for p in &mut c.px[(y1 - 1) * cw + x..][..sw] {
                *p = (*p >> 1) & 0x7F_7F_7F;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_mask_keeps_one_colour_per_column() {
        let mut row = [0x80_8080; 4];
        shadow(&mut row);
        assert_eq!(row, [0x80_6060, 0x60_8060, 0x60_6080, 0x80_6060]);
    }

    #[test]
    fn placed_in_middle_4_by_3() {
        assert_eq!(place(1920, 1080), (240, 0, 1440, 1080));
        assert_eq!(place(800, 1000), (0, 200, 800, 600));
    }

    #[test]
    fn draws_inside_the_rect_only() {
        for (w, h) in [(640usize, 480usize), (1920, 1080), (1280, 1024)] {
            let mut px = vec![0x12_34_56u32; w * h];
            let frame = vec![15u8; WIDTH * HEIGHT];
            draw(&mut Canvas { px: &mut px, w, h }, &frame, Monitor::Color, false, false);
            let (x, y, sw, sh) = place(w, h);
            for (i, p) in px.iter().enumerate() {
                let inside = (x..x + sw).contains(&(i % w)) && (y..y + sh).contains(&(i / w));
                assert_eq!(*p, if inside { 0xFF_FF_FF } else { 0x12_34_56 }, "{w}x{h} {i}");
            }
        }
    }

    #[test]
    fn green_monitor() {
        assert_eq!(palette(Monitor::Green)[15], 0x33_FF_4C);
        assert_eq!(palette(Monitor::Amber)[15], 0xFF_B2_00);
    }
}
