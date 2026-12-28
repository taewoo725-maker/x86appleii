// made in Kim.T.W. 수정일 : 2026-12-27
//! 그리기 면(X86MSX `overlay` 에서 MIDI 창에 필요한 것만)
use crate::damage;
use crate::font::Font;

/// 그리기 면: 뒤 버퍼와 크기, 화소 순서
pub struct Canvas<'a> {
    pub buf: &'a mut [u32],
    pub w: u32,
    pub h: u32,
    /// 화소가 BGR 순서인가(`Screen::bgr`)
    pub bgr: bool,
}

/// 메뉴 색 (0x00RRGGBB)
pub const BACK: u32 = 0x001F_2650;

pub const BORDER: u32 = 0x003D_4780;

pub const TITLE_BG: u32 = 0x002A_3262;

pub const TEXT: u32 = 0x00F4_F6FF;

pub const SEL_BG: u32 = 0x004F_E374;

pub const SEL_TEXT: u32 = 0x0003_1A0A;

impl Canvas<'_> {
    /// `0x00RRGGBB` → 화면 화소 값
    pub fn px(&self, rgb: u32) -> u32 {
        if self.bgr {
            rgb
        } else {
            ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF)
        }
    }

    fn put(&mut self, x: u32, y: u32, v: u32) {
        if x >= self.w || y >= self.h {
            return;
        }
        match damage::mode(self.buf) {
            damage::OFF => damage::touched(self.buf),
            damage::PROBE => {}
            damage::RECORD => return damage::record_px(x, y, v),
            _ if !damage::dirty_px(x, y) => return,
            _ => {}
        }
        if let Some(p) = self.buf.get_mut((y * self.w + x) as usize) {
            *p = v;
        }
    }

    /// 화면 순서 화소 값을 그대로 쓴다 (`buf` 에 바로 쓰지 말고 이것으로 — [`damage`])
    pub(crate) fn put_raw(&mut self, x: u32, y: u32, v: u32) {
        self.put(x, y, v);
    }

    /// 섞기 전 확인: 기록 때는 읽지 않고 적어 두기만, 자르기 때는 바뀐 타일만. 돌려줌 = 섞어야 하나
    #[inline]
    fn blends(&self, x: u32, y: u32, a: u32, fg: u32) -> bool {
        match damage::mode(self.buf) {
            damage::RECORD => {
                damage::record_px(x, y, damage::key(&[2, a, fg]));
                false
            }
            damage::CLIP => damage::dirty_px(x, y),
            _ => true,
        }
    }

    /// 한 점을 진하기 `a`(0~255)만큼 섞는다 (새 글꼴·선 그림)
    pub(crate) fn blend(&mut self, x: u32, y: u32, a: u32, fg: u32) {
        if a == 0 || x >= self.w || y >= self.h || !self.blends(x, y, a, fg) {
            return;
        }
        let Some(&o) = self.buf.get((y * self.w + x) as usize) else {
            return;
        };
        let o = self.px(o);
        let mix = |sh: u32| (((o >> sh) & 255) * (255 - a) + ((fg >> sh) & 255) * a) / 255;
        let v = self.px((mix(16) << 16) | (mix(8) << 8) | mix(0));
        self.put(x, y, v);
    }

    /// 사각형 채우기 (화면 밖은 잘림)
    pub fn fill_rect(&mut self, x: u32, y: u32, w: u32, h: u32, rgb: u32) {
        let v = self.px(rgb);
        let (x1, y1) = ((x + w).min(self.w), (y + h).min(self.h));
        if x >= x1 || y >= y1 {
            return;
        }
        let m = damage::mode(self.buf);
        if m == damage::RECORD {
            return damage::record_fill(self, x, y, w, h, v);
        }
        if m == damage::OFF {
            damage::touched(self.buf);
        }
        if m == damage::PROBE {
            damage::probe_fill(self, x, y, w, h);
        }
        if m != damage::CLIP {
            for yy in y..y1 {
                let row = (yy * self.w) as usize;
                if let Some(s) = self.buf.get_mut(row + x as usize..row + x1 as usize) {
                    s.fill(v);
                }
            }
            return;
        }
        // 자르기: 타일 줄마다 바뀐 타일이 이어진 구간만
        for ty in y >> damage::SHIFT..=(y1 - 1) >> damage::SHIFT {
            let (ya, yb) = (
                (ty << damage::SHIFT).max(y),
                ((ty + 1) << damage::SHIFT).min(y1),
            );
            let (mut tx, last) = (x >> damage::SHIFT, (x1 - 1) >> damage::SHIFT);
            while tx <= last {
                if !damage::dirty_tile(tx, ty) {
                    tx += 1;
                    continue;
                }
                let from = (tx << damage::SHIFT).max(x);
                while tx <= last && damage::dirty_tile(tx, ty) {
                    tx += 1;
                }
                let to = (tx << damage::SHIFT).min(x1);
                for yy in ya..yb {
                    let row = (yy * self.w) as usize;
                    if let Some(s) = self.buf.get_mut(row + from as usize..row + to as usize) {
                        s.fill(v);
                    }
                }
            }
        }
    }

    /// 미리 만들어 둔 화면 화소(`px` 로 바꾼 값) `w`×`h` 를 줄째 복사한다 (화면 밖은 잘림). `id` = 그림 내용이 같으면 같은 값 — 바뀐 곳만 그리기([`damage`])가 이 값으로 같은 그림인지 안다
    pub fn blit(&mut self, x: u32, y: u32, w: u32, h: u32, src: &[u32], id: u32) {
        let (x1, y1) = ((x + w).min(self.w), (y + h).min(self.h));
        if x >= x1 || y >= y1 || src.len() < (w * h) as usize {
            return;
        }
        let m = damage::mode(self.buf);
        if m == damage::RECORD {
            damage::op(self, i64::from(x), i64::from(y), i64::from(w), i64::from(h), || damage::key(&[8, x, y, w, h, id]));
            return;
        }
        if m == damage::OFF {
            damage::touched(self.buf);
        }
        let n = (x1 - x) as usize;
        for yy in y..y1 {
            let s = ((yy - y) * w) as usize;
            let row = (yy * self.w) as usize;
            if m != damage::CLIP {
                if let Some(d) = self.buf.get_mut(row + x as usize..row + x1 as usize) {
                    d.copy_from_slice(&src[s..s + n]);
                }
                continue;
            }
            // 자르기: 바뀐 타일에 걸친 구간만
            let ty = yy >> damage::SHIFT;
            let (mut tx, last) = (x >> damage::SHIFT, (x1 - 1) >> damage::SHIFT);
            while tx <= last {
                if !damage::dirty_tile(tx, ty) {
                    tx += 1;
                    continue;
                }
                let from = (tx << damage::SHIFT).max(x);
                while tx <= last && damage::dirty_tile(tx, ty) {
                    tx += 1;
                }
                let to = (tx << damage::SHIFT).min(x1);
                if let Some(d) = self.buf.get_mut(row + from as usize..row + to as usize) {
                    let o = s + (from - x) as usize;
                    d.copy_from_slice(&src[o..o + (to - from) as usize]);
                }
            }
        }
    }

    /// 화면 전체를 `rgb` 쪽으로 `a`/255 만큼 섞는다 (팝업 뒤 어둡게)
    pub(crate) fn shade(&mut self, a: u32, rgb: u32) {
        let (w, h) = (self.w, self.h);
        if !damage::op(self, 0, 0, i64::from(w), i64::from(h), || {
            damage::key(&[3, a, rgb])
        }) {
            return;
        }
        let clip = damage::mode(self.buf) == damage::CLIP;
        for y in 0..h {
            for x in 0..w {
                if !clip || damage::dirty_px(x, y) {
                    self.blend(x, y, a, rgb);
                }
            }
        }
    }

    /// 테두리(1점)
    pub fn frame(&mut self, x: u32, y: u32, w: u32, h: u32, rgb: u32) {
        if w == 0 || h == 0 {
            return;
        }
        self.fill_rect(x, y, w, 1, rgb);
        self.fill_rect(x, y + h - 1, w, 1, rgb);
        self.fill_rect(x, y, 1, h, rgb);
        self.fill_rect(x + w - 1, y, 1, h, rgb);
    }

    /// 한 글자를 그린다(9.0.23 `draw_glyph`, 배율 1). `bg` 가 `Some` 이면 칸 배경도 칠한다. 그린 폭을 돌려준다.
    pub fn glyph(&mut self, f: &Font, x: u32, y: u32, cp: u32, fg: u32, bg: Option<u32>) -> u32 {
        self.glyph_s(f, x, y, cp, fg, bg, 1)
    }

    /// 배율 `s`(정수)로 키워 그린다 — 한 점이 `s`×`s` 점. 그린 폭(키운 뒤)을 돌려준다.
    #[allow(clippy::too_many_arguments)]
    pub fn glyph_s(
        &mut self,
        f: &Font,
        x: u32,
        y: u32,
        cp: u32,
        fg: u32,
        bg: Option<u32>,
        s: u32,
    ) -> u32 {
        let Some(g) = f.glyph_or_q(cp) else { return 0 };
        let w = u32::from(g.adv) * s;
        let gh = f.hd().map_or(0, |h| h.height).max(f.height * s);
        let key = || {
            damage::key(&[
                4,
                core::ptr::from_ref(f) as usize as u32,
                x,
                y,
                cp,
                fg,
                bg.unwrap_or(u32::MAX),
                s,
            ])
        };
        if !damage::op(
            self,
            i64::from(x),
            i64::from(y),
            i64::from(w),
            i64::from(gh),
            key,
        ) {
            return w;
        }
        if let Some(b) = bg {
            self.fill_rect(x, y, w, f.height * s, b);
        }
        // 9.0.23 5.3.34: 배율 2 이고 글꼴 파일에 두 배 글꼴이 있으면 키우지 않고 그 글자를 그대로 (자리·줄 높이는 같음)
        if s == 2
            && let Some(hf) = f.hd()
            && let Some(hg) = hf.glyph(cp)
        {
            for r in 0..hf.height {
                for c in 0..w {
                    let a = if c < u32::from(hg.adv) {
                        hf.alpha(hg, r, c)
                    } else {
                        0
                    };
                    self.put_aa(x + c, y + r, a, fg);
                }
            }
            return w;
        }
        for r in 0..f.height {
            for c in 0..u32::from(g.adv) {
                let a = f.alpha(g, r, c);
                if a != 0 {
                    for sy in 0..s {
                        for sx in 0..s {
                            self.put_aa(x + c * s + sx, y + r * s + sy, a, fg);
                        }
                    }
                }
            }
        }
        w
    }

    /// 부드러운 글꼴 한 점 (9.0.23 `put_aa`): 진하기 `a` 0~15, 15 면 글자 색, 그 사이는 지금 화면 색 위에 섞음
    fn put_aa(&mut self, x: u32, y: u32, a: u8, fg: u32) {
        if a == 0 || x >= self.w || y >= self.h {
            return;
        }
        if a >= 15 {
            let v = self.px(fg);
            self.put(x, y, v);
            return;
        }
        if !self.blends(x, y, u32::from(a), fg) {
            return;
        }
        let Some(&o) = self.buf.get((y * self.w + x) as usize) else {
            return;
        };
        let o = self.px(o); // 화면 순서 → 0x00RRGGBB (같은 바꿈)
        let a = u32::from(a);
        let mix = |sh: u32| (((o >> sh) & 255) * (15 - a) + ((fg >> sh) & 255) * a) / 15;
        let v = self.px((mix(16) << 16) | (mix(8) << 8) | mix(0));
        self.put(x, y, v);
    }

    /// 문자열(UTF-8)을 그린다. 그린 폭을 돌려준다.
    pub fn text(&mut self, f: &Font, x: u32, y: u32, s: &str, fg: u32, bg: Option<u32>) -> u32 {
        self.text_s(f, x, y, s, fg, bg, 1)
    }

    /// 배율 `sc` 로 문자열을 그린다.
    #[allow(clippy::too_many_arguments)]
    pub fn text_s(
        &mut self,
        f: &Font,
        x: u32,
        y: u32,
        s: &str,
        fg: u32,
        bg: Option<u32>,
        sc: u32,
    ) -> u32 {
        let mut w = 0;
        for ch in s.chars() {
            w += self.glyph_s(f, x + w, y, ch as u32, fg, bg, sc);
        }
        w
    }
}

/// 메뉴 키(HID 사용 번호나 스캔 코드를 앞단이 이 값으로 바꿔 넘긴다)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Enter,
    Esc,
    /// 왼쪽·오른쪽 (믹서 음량 — 목록 메뉴는 무시)
    Left,
    Right,
    /// `[`·`]`·`\` (믹서 좌우 팬: 왼쪽으로 −10 · 오른쪽으로 +10 · 가운데 — 9.0.23 믹서 키. 목록 메뉴는 무시)
    PanLeft,
    PanRight,
    PanCenter,
    /// Space (9.0.23 믹서: Enter 처럼 끄기/켜기 — 목록 메뉴는 무시)
    Space,
    /// Tab (9.0.23 속성 창: 다음 탭 — 그 밖의 창은 무시)
    Tab,
    /// 윗줄 숫자 1~8 (9.0.23 속성 창: 탭 번호 — 그 밖의 창은 무시)
    Num(u8),
    /// PgUp·PgDn (상태 불러오기 창)
    PageUp,
    PageDown,
    /// `A` (속성 창 소리 탭: AUTO — 그 밖의 창은 무시)
    Auto,
    /// Ins (속성 창 MIDI: 음원 꽂기 · MIDI 전면창: 파일 고르기 — 그 밖의 창은 무시)
    Insert,
    /// Del (MIDI 전면창: 파일 연주 멈춤 — 그 밖의 창은 무시)
    Delete,
}

impl Key {
    /// USB HID 사용 번호(키보드 보고의 키 칸) → 메뉴 키
    pub fn from_hid(usage: u8) -> Option<Key> {
        match usage {
            0x2F => Some(Key::PanLeft),   // [
            0x30 => Some(Key::PanRight),  // ]
            0x31 => Some(Key::PanCenter), // \
            0x2C => Some(Key::Space),
            0x04 => Some(Key::Auto),
            0x2B => Some(Key::Tab),
            0x1E..=0x25 => Some(Key::Num(usage - 0x1E + 1)),
            0x52 => Some(Key::Up),
            0x51 => Some(Key::Down),
            0x28 | 0x58 => Some(Key::Enter), // Enter, 키패드 Enter
            0x29 => Some(Key::Esc),
            0x50 => Some(Key::Left),
            0x4F => Some(Key::Right),
            0x4B => Some(Key::PageUp),
            0x4E => Some(Key::PageDown),
            0x49 => Some(Key::Insert),
            0x4C => Some(Key::Delete),
            _ => None,
        }
    }
}

/// 도움말·메모 글 색
pub const HELP: u32 = 0x00AA_B3E0;

pub const NOTE: u32 = 0x004F_E374;

/// 폭 `max`(점, 배율 1) 안에 들어가는 앞부분
pub fn fit<'s>(f: &Font, s: &'s str, max: u32) -> &'s str {
    let mut w = 0;
    for (i, ch) in s.char_indices() {
        let a = f.glyph_or_q(ch as u32).map_or(0, |g| u32::from(g.adv));
        if w + a > max {
            return &s[..i];
        }
        w += a;
    }
    s
}
