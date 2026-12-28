// made in Kim.T.W. 수정일 : 2026-12-26
//! 뒷버퍼(화소 0x00RRGGBB)에 그리는 판과 메뉴 부품. 모양은 NEWmsx `shell` 의 `status::rrect`·`browse_ui` 를 따른다.

use a2_core::font;

/// 뒷버퍼에 그리는 판
pub struct Canvas<'a> {
    pub px: &'a mut [u32],
    pub w: usize,
    pub h: usize,
}

impl Canvas<'_> {
    pub fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, rgb: u32) {
        // Blt 화소는 늘 B,G,R 차례라 0x00RRGGBB 그대로다
        for row in y..(y + h).min(self.h) {
            let line = &mut self.px[row * self.w..(row + 1) * self.w];
            for p in line.iter_mut().skip(x).take(w) {
                *p = rgb;
            }
        }
    }

    /// 한 점을 진하기 `a`(0~255)만큼 섞는다
    pub fn blend(&mut self, x: usize, y: usize, a: u32, fg: u32) {
        if a == 0 || x >= self.w || y >= self.h {
            return;
        }
        let p = &mut self.px[y * self.w + x];
        let o = *p;
        let mix = |sh: u32| (((o >> sh) & 255) * (255 - a) + ((fg >> sh) & 255) * a) / 255;
        *p = (mix(16) << 16) | (mix(8) << 8) | mix(0);
    }

    /// 5x7 대문자 글 (상태 화면용)
    pub fn text(&mut self, x: usize, y: usize, scale: usize, rgb: u32, s: &str) {
        for (i, c) in s.bytes().enumerate() {
            let c = c.to_ascii_uppercase();
            let glyph = &font::FONT[usize::from(if (0x20..0x60).contains(&c) { c - 0x20 } else { b'?' - 0x20 })];
            for (row, bits) in glyph.iter().enumerate() {
                for col in 0..5 {
                    if bits & (0x10 >> col) != 0 {
                        self.rect(x + (i * 6 + col) * scale, y + row * scale, scale, scale, rgb);
                    }
                }
            }
        }
    }

    /// 둥근 사각형
    pub fn rrect(&mut self, x: usize, y: usize, w: usize, h: usize, r: usize, rgb: u32) {
        if w == 0 || h == 0 {
            return;
        }
        let r = r.min(h / 2).min(w / 2);
        for i in 0..r {
            let dy = r - i;
            let mut inn = r;
            for k in (0..=r).rev() {
                if k * k + dy * dy <= r * r + r {
                    inn = r - k;
                    break;
                }
            }
            self.rect(x + inn, y + i, w - 2 * inn, 1, rgb);
            self.rect(x + inn, y + h - 1 - i, w - 2 * inn, 1, rgb);
        }
        self.rect(x, y + r, w, h - 2 * r, rgb);
    }

    /// 선 색 `line`(굵기 `t`) 둥근 틀 + 안쪽 `fill`
    #[allow(clippy::too_many_arguments)]
    pub fn boxed(&mut self, x: usize, y: usize, w: usize, h: usize, r: usize, t: usize, line: u32, fill: u32) {
        self.rrect(x, y, w, h, r, line);
        self.rrect(x + t, y + t, w.saturating_sub(2 * t), h.saturating_sub(2 * t), r.saturating_sub(t), fill);
    }

    /// 24×24 칸 선분 그림을 `size` 점으로 (둥근 끝, 4 점 표본으로 매끈하게)
    pub fn icon(&mut self, x: usize, y: usize, size: usize, segs: &[[i8; 4]], rgb: u32) {
        // 1/8 점 단위
        let s = size as i64 * 8;
        let r = (s / 24).max(6);
        for py in 0..size {
            for px in 0..size {
                let mut hit = 0;
                for (ox, oy) in [(2, 2), (6, 2), (2, 6), (6, 6)] {
                    let (qx, qy) = (px as i64 * 8 + ox, py as i64 * 8 + oy);
                    if segs.iter().any(|g| near(qx, qy, g.map(|v| i64::from(v) * s / 24), r)) {
                        hit += 1;
                    }
                }
                self.blend(x + px, y + py, hit * 255 / 4, rgb);
            }
        }
    }

    /// 24×24 칸의 채운 그림을 `size` 점으로. 뒤의 도형이 위에 온다 (2×2 표본으로 매끈하게)
    pub fn art(&mut self, x: usize, y: usize, size: usize, shapes: &[Shape]) {
        // 1/8 점 단위
        let s = size as i64 * 8;
        let at = |v: i8| i64::from(v) * s / 24;
        for py in 0..size {
            for px in 0..size {
                let (mut hit, mut sum) = (0, [0u32; 3]);
                for (ox, oy) in [(2, 2), (6, 2), (2, 6), (6, 6)] {
                    let q = (px as i64 * 8 + ox, py as i64 * 8 + oy);
                    if let Some(rgb) = shapes.iter().rev().find_map(|sh| sh.color_at(q, &at)) {
                        hit += 1;
                        for (i, v) in sum.iter_mut().enumerate() {
                            *v += rgb >> (16 - 8 * i) & 0xFF;
                        }
                    }
                }
                if hit > 0 {
                    let [r, g, b] = sum.map(|v| v / hit);
                    self.blend(x + px, y + py, hit * 255 / 4, r << 16 | g << 8 | b);
                }
            }
        }
    }
}

/// [`Canvas::art`] 의 도형. 좌표는 24×24 칸, 끝의 값은 색
#[derive(Clone, Copy)]
pub enum Shape {
    /// 왼쪽, 위, 너비, 높이, 모서리 반지름
    Box(i8, i8, i8, i8, i8, u32),
    /// 가운데, 반지름
    Dot(i8, i8, i8, u32),
    /// 두 끝, 굵기의 반 (1/4 칸)
    Line(i8, i8, i8, i8, i8, u32),
    /// 세 꼭짓점
    Tri([i8; 6], u32),
}

impl Shape {
    fn color_at(&self, (qx, qy): (i64, i64), at: &impl Fn(i8) -> i64) -> Option<u32> {
        let (inside, rgb) = match *self {
            Self::Box(x, y, w, h, r, c) => {
                let (x0, y0, x1, y1, r) = (at(x), at(y), at(x + w), at(y + h), at(r));
                // 모서리에서는 안쪽 네모에서 r 안
                let (dx, dy) = ((x0 + r - qx).max(qx - (x1 - r)).max(0), (y0 + r - qy).max(qy - (y1 - r)).max(0));
                (qx >= x0 && qx < x1 && qy >= y0 && qy < y1 && dx * dx + dy * dy <= r * r, c)
            }
            Self::Dot(x, y, r, c) => {
                let (dx, dy, r) = (qx - at(x), qy - at(y), at(r));
                (dx * dx + dy * dy <= r * r, c)
            }
            Self::Line(ax, ay, bx, by, half, c) => (near(qx, qy, [at(ax), at(ay), at(bx), at(by)], at(half) / 4), c),
            Self::Tri([ax, ay, bx, by, cx, cy], c) => {
                let side = |x0: i8, y0: i8, x1: i8, y1: i8| (at(x1) - at(x0)) * (qy - at(y0)) - (at(y1) - at(y0)) * (qx - at(x0));
                let v = [side(ax, ay, bx, by), side(bx, by, cx, cy), side(cx, cy, ax, ay)];
                (v.iter().all(|&v| v >= 0) || v.iter().all(|&v| v <= 0), c)
            }
        };
        inside.then_some(rgb)
    }
}

/// 점이 선분에서 `r` 안인지
fn near(px: i64, py: i64, [ax, ay, bx, by]: [i64; 4], r: i64) -> bool {
    let (dx, dy, vx, vy) = (bx - ax, by - ay, px - ax, py - ay);
    let len = dx * dx + dy * dy;
    let t = vx * dx + vy * dy;
    if t <= 0 || len == 0 {
        vx * vx + vy * vy <= r * r
    } else if t >= len {
        (px - bx) * (px - bx) + (py - by) * (py - by) <= r * r
    } else {
        let c = vx * dy - vy * dx;
        c * c <= r * r * len
    }
}
