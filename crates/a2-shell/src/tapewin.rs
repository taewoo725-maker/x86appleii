// made in Kim.T.W. 수정일 : 2026-12-28
//! 테이프 창 (파일 ▸ 테이프) — X86MSX `shell/src/tapewin.rs` 를 옮김: 왼쪽 "최근 테이프" 꽂이, 오른쪽 카세트 녹음기.
//! 넣기: 뚜껑이 열리고 → 테이프가 꽂이에서 날아와 들어가고 → 뚜껑이 닫힌다. 꺼내기: 그 반대. 되감기: 릴이 거꾸로 돌고 카운터가 줄어든다.
//! X86MSX 와 다른 점: Apple II 는 모터 제어가 없어 재생·녹음·멈춤을 사람이 누르고, 창이 열린 채로 Apple 이 돈다.
//! 여기는 상태·키·그림만, 실제로 넣고 빼는 일은 앱(`tapes.rs`)이 한다.

use crate::disklist::Name;
use crate::gfx::Canvas;
use crate::keys::{self, Key};
use crate::tapelist::RECENT;
use crate::uifont::{Face, Fonts};
use a2_core::tape::Motion;

/// 넣기: ① 뚜껑 열림 ② 꽂이에서 뚜껑 위로 날아옴 ③ 안으로 떨어짐 ④ 뚜껑 닫힘
const OPEN_MS: u64 = 260;
const FLY_MS: u64 = 460;
const DROP_MS: u64 = 220;
const CLOSE_MS: u64 = 260;
const LOAD_MS: u64 = OPEN_MS + FLY_MS + DROP_MS + CLOSE_MS;
/// 꺼내기: ① 뚜껑 열림 ② 솟음 ③ 꽂이로 날아감 ④ 뚜껑 닫힘
const POP_MS: u64 = 200;
const BACK_MS: u64 = 440;
const OUT_MS: u64 = OPEN_MS + POP_MS + BACK_MS + CLOSE_MS;

const PANEL: u32 = 0x1F_26_50;
const HEADBG: u32 = 0x2A_32_62;
const LINE: u32 = 0x3D_47_80;
const TEXT: u32 = 0xF4_F6_FF;
const MUTED: u32 = 0xAA_B3_E0;
const ACC: u32 = 0x4F_E3_74;
const ON_ACC: u32 = 0x03_1A_0A;
const SHADOW: u32 = 0x11_12_2C;
const BODY: u32 = 0xAE_B9_C1;
const BODY_EDGE: u32 = 0x5C_62_6B;
const TOPBAR: u32 = 0xD9_E0_E4;
const BAR2: u32 = 0xC8_D0_D5;
const FRAME: u32 = 0x7D_88_91;
const LID: u32 = 0x10_12_15;
const COVER: u32 = 0x2A_2E_34;
const WHITE: u32 = 0xF3_F3_F0;
const PAPER: u32 = 0xE9_E2_C8;
const INK: u32 = 0x20_25_2A;
const BROWN: u32 = 0x5B_4A_3F;
const CREAM: u32 = 0xE6_DF_D4;
const PLATE: u32 = 0x4D_53_59;
const BTN: u32 = 0x7B_83_8B;
const RED: u32 = 0xD4_47_2E;
const RACK_ROW: u32 = 0x2B_2F_3A;
const STRIPES: [u32; 6] = [0x61_BB_46, 0xFD_B8_27, 0xF5_82_1F, 0xE0_3A_3E, 0x96_3D_97, 0x00_9D_DC];

/// 앱이 창에 알려 주는 상태
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct State {
    pub present: bool,
    pub name: Name,
    /// 지금 자리·길이·담을 수 있는 길이 (1/10초)
    pub pos: u32,
    pub len: u32,
    pub room: u32,
    pub motion: Motion,
    /// 녹음 방지
    pub locked: bool,
    pub sound: bool,
    pub fast: bool,
    pub recent: [Name; RECENT],
    pub recent_n: usize,
}

impl Default for State {
    fn default() -> Self {
        Self { present: false, name: Name::EMPTY, pos: 0, len: 0, room: 0, motion: Motion::Stop, locked: false, sound: false, fast: false, recent: [Name::EMPTY; RECENT], recent_n: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    None,
    Close,
    /// 파일 고르기로
    Insert,
    /// 넣는 움직임이 끝남 — 창이 사라지고 직전 메뉴 없이 화면으로 (X86MSX 순서)
    Loaded,
    /// 꽂이의 n 번째 최근 테이프를 넣음
    Pick(u8),
    /// 빈 새 테이프
    New,
    Play,
    Record,
    Stop,
    /// 되감는 움직임이 끝남 — 이제 처음으로
    Rewind,
    /// 다음 프로그램으로 빨리감기
    Forward,
    /// 꺼내는 움직임이 끝남 — 이제 뺀다
    Eject,
    Sound,
    Fast,
}

/// 고른 자리
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Focus {
    /// 꽂이의 줄. 최근 테이프 다음 줄은 "새 테이프"
    Rack(usize),
    Lid,
    /// 녹음 · 재생 · 되감기 · 빨리감기 · 정지/꺼냄 · 소리
    Button(usize),
}

const BUTTONS: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Move {
    Load,
    Out,
    Rewind,
}

#[derive(Clone, Copy)]
struct Anim {
    kind: Move,
    start: Option<u64>,
    t: u64,
    /// 움직임 전체 길이 (ms) — 되감기는 자리에 따라 다름
    len: u64,
    /// 되감기가 시작할 때의 자리
    from: u32,
}

pub struct TapeWin {
    st: State,
    focus: Focus,
    anim: Option<Anim>,
    now: u64,
}

/// 높이 800(좁은 화면은 폭 1080) 설계를 화면에 맞추는 배율
#[derive(Clone, Copy)]
struct Scale(usize, usize);

impl Scale {
    fn of(c: &Canvas<'_>) -> Self {
        if c.w * 800 < c.h * 1080 { Self(c.w, 1080) } else { Self(c.h, 800) }
    }
    fn p(self, v: usize) -> usize {
        (v * self.0 + self.1 / 2) / self.1
    }
    fn line(self) -> usize {
        self.p(1).max(1)
    }
}

type Rect = (usize, usize, usize, usize);

fn ease(f: u64) -> usize {
    let f = f.min(1000);
    (f * f * (3000 - 2 * f) / 1_000_000) as usize
}

fn mix(a: u32, b: u32, pct: u32) -> u32 {
    [16, 8, 0].iter().fold(0, |c, sh| c | ((((a >> sh) & 255) * pct + ((b >> sh) & 255) * (100 - pct)) / 100) << sh)
}

/// 두 점 사이를 `c` 로 휘어 가는 길 위의 `f`(0~1000) 자리
fn bez(s: (usize, usize), c: (usize, usize), e: (usize, usize), f: usize) -> (usize, usize) {
    let g = 1000 - f;
    let at = |a: usize, b: usize, d: usize| (g * g * a + 2 * g * f * b + f * f * d) / 1_000_000;
    (at(s.0, c.0, e.0), at(s.1, c.1, e.1))
}

/// 삼각형 단추 그림 (오른쪽·왼쪽으로 뾰족)
fn tri(c: &mut Canvas<'_>, x: usize, y: usize, w: usize, h: usize, right: bool, col: u32) {
    let half = (h / 2).max(1);
    for i in 0..h {
        let d = if i < half { i } else { h - 1 - i };
        let sw = ((d + 1) * w / half).clamp(1, w.max(1));
        c.rect(if right { x } else { x + w - sw }, y + i, sw, 1, col);
    }
}

/// 확장자를 뗀 이름
fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(a, _)| a)
}

/// "1:05"
fn clock(tenths: u32, out: &mut [u8; 8]) -> &str {
    let s = tenths / 10;
    let mut n = 0;
    for (d, show) in [(s / 6000 % 10, s >= 6000), (s / 600 % 10, s >= 600), (s / 60 % 10, true), (10, true), (s % 60 / 10, true), (s % 10, true)] {
        if show {
            out[n] = b'0' + d as u8;
            n += 1;
        }
    }
    core::str::from_utf8(&out[..n]).unwrap_or("")
}

struct Pen<'c, 'p, 'f> {
    c: &'c mut Canvas<'p>,
    f: &'c Fonts<'f>,
    k: Scale,
}

impl Pen<'_, '_, '_> {
    fn p(&self, v: usize) -> usize {
        self.k.p(v)
    }

    /// `v` 는 설계 점, 자리는 화면 점
    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, face: Face, x: usize, y: usize, h: usize, s: &str, v: usize, rgb: u32, max: usize) -> usize {
        self.f.draw(self.c, face, x as u32, y as u32, h as u32, s, self.k.p(v) as u32, rgb, max as u32) as usize
    }

    fn width(&self, face: Face, s: &str, v: usize) -> usize {
        self.f.width(face, s, self.p(v) as u32) as usize
    }

    /// 칸 `x..x+w` 가운데에
    #[allow(clippy::too_many_arguments)]
    fn center(&mut self, face: Face, (x, w): (usize, usize), y: usize, h: usize, s: &str, v: usize, rgb: u32) {
        let tw = self.width(face, s, v);
        self.text(face, (x + w / 2).saturating_sub(tw / 2), y, h, s, v, rgb, tw + self.p(4));
    }

    /// 녹음기의 뚜껑 창: 어두운 창 안에 흰 선으로 그린 카세트. `open` 0~1000 = 뚜껑이 열린 정도(닫힘 = 투명, 열릴수록 뚜껑 판이 위로 접힘).
    /// `frac` = 테이프를 감은 정도(릴 크기), `phase` = 릴 돌림
    fn lid(&mut self, lid: Rect, tape: Option<&str>, frac: usize, phase: usize, open: usize) {
        let k = self.k;
        let p = |v: usize| k.p(v);
        let lt = k.line();
        self.c.rrect(lid.0, lid.1, lid.2, lid.3, p(5), FRAME);
        let i = p(3);
        let (ix, iy, iw, ih) = (lid.0 + i, lid.1 + i, lid.2.saturating_sub(2 * i), lid.3.saturating_sub(2 * i));
        self.c.rrect(ix, iy, iw, ih, p(3), LID);
        if let Some(name) = tape {
            let pc = |v: usize, of: usize| v * of / 1000;
            let big = ih >= p(70);
            self.c.boxed(ix + pc(86, iw), iy + pc(45, ih), pc(829, iw), pc(667, ih), if big { p(8) } else { p(4) }, lt, WHITE, LID);
            let cy = iy + pc(459, ih);
            let radius = |f: usize| (pc(58, ih) + f * pc(34, ih) / 1000).max(p(4));
            for (cx, r, ph) in [(ix + pc(326, iw), radius(1000 - frac), phase % 12), (ix + pc(674, iw), radius(frac), (23 - phase % 12) % 12)] {
                self.hub(cx, cy, r, ph);
            }
            let win = (ix + pc(406, iw), iy + pc(392, ih), pc(187, iw), pc(135, ih));
            self.c.boxed(win.0, win.1, win.2, win.3, p(4), lt, WHITE, LID);
            if big {
                self.text(Face::Regular, win.0 + p(3), win.1, win.3, stem(name), 10, WHITE, win.2.saturating_sub(p(6)));
                self.c.boxed(ix + pc(230, iw), iy + pc(613, ih), pc(540, iw), pc(99, ih), p(3), lt, WHITE, LID);
                let (ax, ay, aw) = (ix + pc(396, iw), iy + pc(676, ih), pc(194, iw));
                self.c.rect(ax, ay, aw, lt, WHITE);
                for j in 0..3 {
                    self.c.rect((ax + aw).saturating_sub(j + 1), ay.saturating_sub(2 - j), 1, 2 * (2 - j) + lt, WHITE);
                }
            }
        }
        // 뚜껑 판: 닫힘(0) = 안 그림, 열림(1000) = 위쪽 가는 띠만 남음
        if open > 0 {
            let strip = p(9).min(ih);
            let h = strip + (ih - strip) * (1000 - open.min(1000)) / 1000;
            self.c.rrect(ix, iy, iw, h, p(3), mix(0xA8_B2_BA, COVER, (open / 10) as u32));
            self.c.rect(ix + p(3), iy + h.saturating_sub(lt), iw.saturating_sub(p(6)), lt, FRAME);
        }
    }

    /// 릴 하나: 고리와 도는 이 셋
    fn hub(&mut self, cx: usize, cy: usize, r: usize, ph: usize) {
        const RING: [(i32, i32); 12] = [(0, -1000), (500, -866), (866, -500), (1000, 0), (866, 500), (500, 866), (0, 1000), (-500, 866), (-866, 500), (-1000, 0), (-866, -500), (-500, -866)];
        self.c.boxed(cx.saturating_sub(r), cy.saturating_sub(r), 2 * r, 2 * r, r, self.k.line(), WHITE, LID);
        let d = self.p(2).max(2);
        for s in 0..3 {
            let (ux, uy) = RING[(ph + 4 * s) % 12];
            let at = |c: usize, u: i32| (c as i32 + u * (r as i32 * 55 / 100) / 1000).max(0) as usize;
            self.c.rrect(at(cx, ux).saturating_sub(d / 2), at(cy, uy).saturating_sub(d / 2), d, d, d / 2, WHITE);
        }
    }

    /// 날아가는 카세트 (몸통 + 라벨 + 구멍 둘)
    fn cassette(&mut self, x: usize, y: usize, w: usize, h: usize) {
        let k = self.k;
        let p = |v: usize| k.p(v);
        self.c.rrect(x + p(2), y + p(3), w, h, p(4), SHADOW);
        self.c.rrect(x, y, w, h, p(4), PAPER);
        self.c.rrect(x + w / 12, y + h / 8, w - w / 6, h / 4, p(2), mix(INK, PAPER, 35));
        let r = (h / 6).max(p(3));
        for cx in [x + w / 4, x + w * 3 / 4] {
            self.c.rrect(cx.saturating_sub(r), (y + h * 62 / 100).saturating_sub(r), 2 * r, 2 * r, r, LID);
        }
    }

    /// 아래 키 줄. 한 줄에 안 들어가면 다음 줄로. 쓴 줄 수를 돌려준다 (`show` 가 아니면 세기만)
    fn chips(&mut self, x: usize, y: usize, w: usize, chips: &[(&str, &str)], show: bool) -> usize {
        let (mut off, mut row) = (0, 0);
        for &(key, what) in chips {
            let kw = self.width(Face::Semi, key, 11) + self.p(16);
            let tw = self.width(Face::Regular, what, 12);
            let all = kw + self.p(6) + tw;
            if off > 0 && off + all > w {
                (off, row) = (0, row + 1);
            }
            if show {
                let (cx, cy) = (x + off, y + row * self.p(28));
                self.c.rrect(cx, cy + self.p(4), kw, self.p(20), self.p(6), HEADBG);
                self.text(Face::Semi, cx + self.p(8), cy + self.p(4), self.p(20), key, 11, MUTED, kw);
                self.text(Face::Regular, cx + kw + self.p(6), cy, self.p(28), what, 12, MUTED, tw + self.p(2));
            }
            off += all + self.p(16);
        }
        row + 1
    }
}

impl TapeWin {
    pub fn new(st: &State) -> Self {
        Self { st: *st, focus: if st.present { Focus::Button(1) } else { Focus::Lid }, anim: None, now: 0 }
    }

    /// 상태 바꾸기. 그림이 달라질 일이면 `true`
    pub fn update(&mut self, st: &State) -> bool {
        // 카운터는 1초에 한 번만
        let changed = State { pos: 0, len: 0, ..self.st } != State { pos: 0, len: 0, ..*st } || self.st.pos / 10 != st.pos / 10;
        self.st = *st;
        if let Focus::Rack(i) = self.focus {
            self.focus = Focus::Rack(i.min(st.recent_n));
        }
        changed
    }

    fn animate(&mut self, kind: Move, len: u64) {
        self.anim = Some(Anim { kind, start: None, t: 0, len, from: self.st.pos });
    }

    /// 방금 넣었다 — 뚜껑이 열리고 꽂이에서 날아와 들어가고 닫히는 움직임부터
    pub fn inserted(&mut self) {
        if self.st.present {
            self.focus = Focus::Button(if self.st.len == 0 { 0 } else { 1 });
            self.animate(Move::Load, LOAD_MS);
        }
    }

    /// 릴이 돌아야 하는가
    fn spinning(&self) -> bool {
        self.st.present && self.anim.map_or(self.st.motion != Motion::Stop, |a| a.kind == Move::Rewind)
    }

    /// 지금 화면에 보일 자리: 되감는 동안은 줄어듦
    fn shown_pos(&self) -> u32 {
        match self.anim {
            Some(a) if a.kind == Move::Rewind => (u64::from(a.from) * a.len.saturating_sub(a.t) / a.len.max(1)) as u32,
            _ => self.st.pos,
        }
    }

    /// 뚜껑이 열린 정도 0~1000
    fn open_of(&self) -> usize {
        let Some(a) = self.anim else { return 0 };
        let shut = match a.kind {
            Move::Load => OPEN_MS + FLY_MS + DROP_MS,
            Move::Out => OPEN_MS + POP_MS + BACK_MS,
            Move::Rewind => return 0,
        };
        if a.t < OPEN_MS {
            ease(a.t * 1000 / OPEN_MS)
        } else if a.t < shut {
            1000
        } else {
            1000 - ease((a.t - shut) * 1000 / CLOSE_MS)
        }
    }

    /// 시간 흐르기. `(다시 그릴까, 일)`
    pub fn step(&mut self, now_ms: u64) -> (bool, Event) {
        // 릴은 60 ms 마다 한 칸
        let turned = self.spinning() && now_ms / 60 != self.now / 60;
        self.now = now_ms;
        let Some(mut a) = self.anim else { return (turned, Event::None) };
        a.t = now_ms.saturating_sub(*a.start.get_or_insert(now_ms));
        if a.t < a.len {
            self.anim = Some(a);
            return (true, Event::None);
        }
        (true, self.finish())
    }

    /// 움직임을 끝내고 그 끝에 할 일
    fn finish(&mut self) -> Event {
        match self.anim.take().map(|a| a.kind) {
            None => Event::None,
            // 빈 새 테이프는 창에 남는다 (녹음을 눌러야 하므로)
            Some(Move::Load) if self.st.len == 0 => Event::None,
            Some(Move::Load) => Event::Loaded,
            Some(Move::Out) => {
                self.focus = Focus::Lid;
                Event::Eject
            }
            Some(Move::Rewind) => Event::Rewind,
        }
    }

    /// 움직이는 동안 닫기·재생·녹음을 누르면 기다리게 하지 않고 바로 끝낸다. [`Self::key`] 보다 먼저 부르고, 돌려준 일을 먼저 한다.
    /// (Enter 나 F3 는 누르고 있으면 되풀이되므로 움직임을 끊지 않는다)
    pub fn hasten(&mut self, k: Key) -> Event {
        match k {
            Key::Fn(keys::F10) | Key::Ascii(0x1B | b'P' | b'p' | b'R' | b'r') => self.finish(),
            _ => Event::None,
        }
    }

    fn eject(&mut self) -> Event {
        if self.st.present {
            self.animate(Move::Out, OUT_MS);
            // 움직이는 동안 테이프는 서 있다
            return Event::Stop;
        }
        Event::None
    }

    /// 되감기 시작: 자리가 멀수록 오래 (0.45~1.55 초). 처음이면 감을 것이 없음
    fn rewind(&mut self) -> Event {
        if !self.st.present || self.st.pos == 0 {
            return Event::None;
        }
        self.animate(Move::Rewind, 450 + (u64::from(self.st.pos) * 1100 / u64::from(self.st.len.max(1))).min(1100));
        Event::Stop
    }

    fn press(&mut self, i: usize) -> Event {
        let on = self.st.present;
        match i {
            0 if on => Event::Record,
            1 if on => Event::Play,
            2 => self.rewind(),
            3 if on => Event::Forward,
            // 돌고 있으면 정지, 서 있으면 꺼내기
            4 if self.st.motion != Motion::Stop => Event::Stop,
            4 => self.eject(),
            5 => Event::Sound,
            _ => Event::None,
        }
    }

    fn enter(&mut self) -> Event {
        match self.focus {
            Focus::Lid => Event::Insert,
            Focus::Rack(i) if i < self.st.recent_n => Event::Pick(i as u8),
            Focus::Rack(_) => Event::New,
            Focus::Button(i) => self.press(i),
        }
    }

    pub fn key(&mut self, k: Key) -> Event {
        // 움직이는 동안은 기다린다 (소리·속도 스위치는 언제나)
        if self.anim.is_some() && !matches!(k, Key::Ascii(b'M' | b'm' | b'T' | b't')) {
            return Event::None;
        }
        match k {
            Key::Fn(keys::F10) => return Event::Close,
            Key::Fn(keys::F3) => return self.rewind(),
            Key::Fn(keys::F4) => return self.eject(),
            Key::Fn(_) | Key::Other(_) => {}
            Key::Ascii(a) => match a.to_ascii_uppercase() {
                0x1B => return Event::Close,
                b'\r' => return self.enter(),
                b'P' => return self.press(1),
                b'R' => return self.press(0),
                b' ' | b'S' if self.st.motion != Motion::Stop => return Event::Stop,
                b'N' => return Event::New,
                b'M' => return Event::Sound,
                b'T' => return Event::Fast,
                // ↑ ↓ ← →
                0x0B => {
                    self.focus = match self.focus {
                        Focus::Rack(i) => Focus::Rack(i.saturating_sub(1)),
                        _ => Focus::Lid,
                    }
                }
                0x0A => {
                    self.focus = match self.focus {
                        Focus::Rack(i) => Focus::Rack((i + 1).min(self.st.recent_n)),
                        Focus::Lid => Focus::Button(1),
                        f => f,
                    }
                }
                0x08 => {
                    self.focus = match self.focus {
                        Focus::Button(i) if i > 0 => Focus::Button(i - 1),
                        Focus::Rack(i) => Focus::Rack(i),
                        _ => Focus::Rack(0),
                    }
                }
                0x15 => {
                    self.focus = match self.focus {
                        Focus::Button(i) => Focus::Button((i + 1).min(BUTTONS - 1)),
                        Focus::Rack(_) => Focus::Lid,
                        f => f,
                    }
                }
                _ => {}
            },
        }
        Event::None
    }

    pub fn draw(&self, c: &mut Canvas<'_>, f: &Fonts<'_>) {
        let k = Scale::of(c);
        let p = |v: usize| k.p(v);
        let t = k.line();
        let mut d = Pen { c, f, k };
        let st = &self.st;
        let chips = [
            ("Esc", "닫기"),
            ("P", "재생"),
            ("R", "녹음"),
            ("Space", "정지"),
            ("F3", "되감기"),
            ("F4", "꺼내기"),
            ("N", "새 테이프"),
            ("M", if st.sound { "테이프 소리: 켬" } else { "테이프 소리: 끔" }),
            ("T", if st.fast { "읽고 쓸 때 최대 속도: 켬" } else { "읽고 쓸 때 최대 속도: 끔" }),
        ];
        let (w, body_h, head) = (p(700).min(d.c.w), p(300), p(52));
        let lw = w.saturating_sub(p(48));
        let rows = d.chips(0, 0, lw, &chips, false);
        let h = (head + p(16) + body_h + p(14) + rows * p(28)).min(d.c.h);
        let (x, y) = ((d.c.w - w) / 2, (d.c.h - h) / 2);
        let lx = x + p(24);
        d.c.rrect(x + p(6), y + p(12), w, h, p(14), SHADOW);
        d.c.boxed(x, y, w, h, p(14), t, LINE, PANEL);
        for (i, &col) in STRIPES.iter().enumerate() {
            d.c.rect(lx + i * p(4), y + (head - p(28)) / 2, p(4), p(28), col);
        }
        let tx = lx + p(4) * 6 + p(12);
        let tw = d.text(Face::Bold, tx, y, head, "카세트 테이프", 17, TEXT, p(300));
        let (tag, col) = match (self.anim, st.motion) {
            (Some(Anim { kind: Move::Rewind, .. }), _) => ("되감는 중", ACC),
            (_, Motion::Play) => ("재생 중", ACC),
            (_, Motion::Record) => ("녹음 중", 0xFF_6A_55),
            _ => ("정지", MUTED),
        };
        let gw = d.width(Face::Regular, tag, 11) + p(20);
        d.c.boxed(tx + tw + p(14), y + (head - p(26)) / 2, gw, p(26), p(13), t, col, PANEL);
        d.text(Face::Regular, tx + tw + p(24), y, head, tag, 11, col, gw);
        // 지금 자리 / 길이
        if st.present {
            let (mut a, mut b) = ([0; 8], [0; 8]);
            let (a, b) = (clock(self.shown_pos(), &mut a), clock(st.len, &mut b));
            let bw = d.width(Face::Regular, b, 13);
            let sw = d.width(Face::Regular, " / ", 13);
            let aw = d.width(Face::Semi, a, 13);
            let right = lx + lw;
            d.text(Face::Regular, right.saturating_sub(bw), y, head, b, 13, MUTED, bw + p(2));
            d.text(Face::Regular, right.saturating_sub(bw + sw), y, head, " / ", 13, MUTED, sw + p(2));
            d.text(Face::Semi, right.saturating_sub(bw + sw + aw), y, head, a, 13, TEXT, aw + p(2));
        }
        d.c.rect(lx, y + head, lw, t, LINE);

        // 왼쪽 최근 테이프 꽂이
        let by = y + head + p(8);
        let rw = p(176);
        let on_rack = matches!(self.focus, Focus::Rack(_));
        d.c.boxed(lx, by, rw, body_h, p(8), t, if on_rack { ACC } else { LINE }, HEADBG);
        d.text(Face::Semi, lx + p(12), by, p(28), "최근 테이프", 12, MUTED, rw);
        for i in 0..=st.recent_n.min(RECENT) {
            let new = i == st.recent_n.min(RECENT);
            let (rx, ry, w, h) = (lx + p(8), by + p(30) + if new { RECENT } else { i } * p(26) + if new { p(6) } else { 0 }, rw - p(16), p(22));
            let on = self.focus == Focus::Rack(i);
            d.c.rrect(rx, ry, w, h, p(5), if on { ACC } else { RACK_ROW });
            let label = if new { "+ 새 테이프" } else { stem(st.recent[i].as_str()) };
            d.text(Face::Regular, rx + p(8), ry, h, label, 12, if on { ON_ACC } else { TEXT }, w.saturating_sub(p(12)));
        }
        if st.recent_n == 0 {
            d.text(Face::Regular, lx + p(12), by + p(34), p(22), "아직 없음", 12, MUTED, rw);
        }

        // 오른쪽 카세트 녹음기
        let dx = lx + rw + p(16);
        let dw = lw.saturating_sub(rw + p(16));
        let edge = if on_rack { (BODY_EDGE, p(1)) } else { (ACC, p(3)) };
        d.c.rrect(dx + p(3), by + p(5), dw, body_h, p(10), SHADOW);
        d.c.rrect(dx, by, dw, body_h, p(10), edge.0);
        d.c.rrect(dx + edge.1, by + edge.1, dw.saturating_sub(2 * edge.1), body_h.saturating_sub(2 * edge.1), p(9), BODY);
        d.c.rrect(dx + p(12), by + p(10), dw.saturating_sub(p(24)), p(6), p(2), TOPBAR);
        // 뚜껑 창 (넣는 곳) + 오른쪽 갈색 라벨 판
        let lid = (dx + p(14), by + p(22), dw * 68 / 100, p(182));
        let shown = st.present
            && self.anim.is_none_or(|a| match a.kind {
                Move::Load => a.t >= OPEN_MS + FLY_MS + DROP_MS,
                Move::Out => a.t < OPEN_MS + POP_MS,
                Move::Rewind => true,
            });
        // 녹음 중에는 끝이 정해지지 않아 테이프 전체에 견준다
        let whole = if st.motion == Motion::Record { st.room } else { st.len };
        let frac = (self.shown_pos() as usize * 1000).checked_div(whole as usize).map_or(0, |f| f.min(1000));
        let ph = if self.spinning() { (self.now / 60 % 12) as usize } else { 0 };
        let ph = if self.anim.is_some() { (24 - ph) % 12 } else { ph };
        if self.focus == Focus::Lid {
            d.c.rrect(lid.0 - p(3), lid.1 - p(3), lid.2 + p(6), lid.3 + p(6), p(7), ACC);
        }
        d.lid(lid, shown.then_some(st.name.as_str()), frac, ph, self.open_of());
        if !st.present && self.anim.is_none() {
            d.center(Face::Regular, (lid.0, lid.2), lid.1, lid.3, "Enter = 테이프 고르기 (.WAV)", 13, FRAME);
        }
        let px = lid.0 + lid.2 + p(6);
        let pn = (px, lid.1, (dx + dw).saturating_sub(px + p(14)), lid.3);
        d.c.rrect(pn.0, pn.1, pn.2, pn.3, p(3), BROWN);
        d.center(Face::Bold, (pn.0, pn.2), pn.1 + p(18), p(24), "X86APPLE", 15, mix(CREAM, WHITE, 70));
        for (i, s) in ["DATA", "RECORDER"].iter().enumerate() {
            d.center(Face::Semi, (pn.0, pn.2), pn.1 + pn.3 * 48 / 100 + i * p(22), p(22), s, 14, CREAM);
        }
        if st.present && st.locked {
            d.center(Face::Semi, (pn.0, pn.2), pn.1 + pn.3 - p(28), p(22), "녹음 방지", 11, 0xFF_B3_A0);
        }
        d.c.rrect(dx + p(12), lid.1 + lid.3 + p(8), dw.saturating_sub(p(24)), p(6), p(2), BAR2);

        // 카운터 · 버튼 다섯 (이름은 버튼 위, 그림은 버튼 안) · 소리 단추
        let y1 = lid.1 + lid.3 + p(26);
        let cb = (dx + p(14), y1 + p(18), p(44), p(26));
        d.c.rrect(cb.0, cb.1, cb.2, cb.3, p(3), mix(PLATE, BODY, 80));
        d.c.rrect(cb.0 + p(4), cb.1 + p(4), cb.2 - p(8), cb.3 - p(8), p(2), 0xD9_DD_E0);
        let n = self.shown_pos() / 10 % 1000;
        let digits = [n / 100, n / 10 % 10, n % 10].map(|v| b'0' + v as u8);
        d.center(Face::Semi, (cb.0, cb.2), cb.1 + p(4), cb.3 - p(8), core::str::from_utf8(&digits).unwrap_or(""), 12, INK);
        d.center(Face::Regular, (cb.0, cb.2), cb.1 + cb.3 + p(4), p(16), "카운터", 11, INK);
        let (bw, gap, xb) = (p(40), p(4), dx + p(78));
        let xs = xb + 4 * bw + 3 * gap + p(40);
        d.c.rrect(xb - p(4), y1 + p(14), 4 * bw + 3 * gap + p(8), p(42), p(3), PLATE);
        d.c.rrect(xs - p(4), y1 + p(14), p(60), p(42), p(3), PLATE);
        let at = |i: usize| xb + i * (bw + gap);
        let keys = [("녹음", at(0), bw), ("재생", at(1), bw), ("되감기", at(2), bw), ("빨리감기", at(3), bw), ("정지·꺼냄", xs, p(52)), ("소리", xs + p(84), p(34))];
        for (i, &(name, bx, bwi)) in keys.iter().enumerate() {
            let (ky, kh) = (y1 + p(18), p(34));
            let live = match i {
                0 => st.present && !st.locked,
                5 => true,
                _ => st.present,
            };
            let down = matches!((i, st.motion), (0 | 1, Motion::Record) | (1, Motion::Play));
            if self.focus == Focus::Button(i) {
                d.c.rrect(bx - p(3), ky - p(3), bwi + p(6), kh + p(6), p(5), ACC);
            }
            let face = match i {
                5 if st.sound => RED,
                5 => mix(RED, PLATE, 25),
                _ if down => mix(BTN, INK, 45),
                _ if live => BTN,
                _ => mix(BTN, PLATE, 40),
            };
            // 눌린 단추는 조금 내려가 있다
            let sink = if down { p(3) } else { 0 };
            d.c.rrect(bx, ky + sink, bwi, kh - sink, p(3), face);
            if !down {
                d.c.rect(bx + p(3), ky + t, bwi.saturating_sub(p(6)), t, mix(face, WHITE, 70));
            }
            d.center(Face::Regular, (bx, bwi), y1 - p(2), p(16), name, 11, if i == 0 { 0xA0_30_18 } else { INK });
            let (cx, cy) = (bx + bwi / 2, ky + sink + (kh - sink) / 2);
            let ink = if live { WHITE } else { BODY_EDGE };
            match i {
                0 => d.c.rrect(cx - p(5), cy - p(5), p(10), p(10), p(5), if down { RED } else { ink }),
                1 => tri(d.c, cx - p(5), cy - p(7), p(11), p(14), true, ink),
                2 | 3 => [cx - p(11), cx + p(1)].into_iter().for_each(|tx| tri(d.c, tx, cy - p(7), p(10), p(14), i == 3, ink)),
                4 => d.c.rect(cx - p(6), cy - p(6), p(12), p(12), ink),
                _ => {}
            }
        }

        // 아래 키 줄
        let cmd = by + body_h + p(8);
        d.c.rect(lx, cmd, lw, t, LINE);
        d.chips(lx, cmd + p(7), lw, &chips, true);

        // 날아가는 카세트 (뚜껑이 열려 있는 동안)
        let Some(a) = self.anim else { return };
        let (cw, ch) = (p(120), p(74));
        let target = (lid.0 + lid.2 / 2 - cw / 2, lid.1 + lid.3 / 2 - ch / 2);
        let above = (target.0, lid.1.saturating_sub(p(40)));
        let start = (lx + rw / 2 - cw / 2, by + p(34));
        let ctl = ((start.0 + above.0) / 2, by.saturating_sub(p(18)));
        // (꽂이 → 뚜껑 위, 뚜껑 위 → 안) 의 진행. 꺼낼 때는 거꾸로
        let (fly, drop) = match a.kind {
            _ if a.t < OPEN_MS => return,
            Move::Load if a.t < OPEN_MS + FLY_MS => (ease((a.t - OPEN_MS) * 1000 / FLY_MS), 0),
            Move::Load if a.t < OPEN_MS + FLY_MS + DROP_MS => (1000, ease((a.t - OPEN_MS - FLY_MS) * 1000 / DROP_MS)),
            Move::Out if a.t < OPEN_MS + POP_MS => (1000, 1000 - ease((a.t - OPEN_MS) * 1000 / POP_MS)),
            Move::Out if a.t < OPEN_MS + POP_MS + BACK_MS => (1000 - ease((a.t - OPEN_MS - POP_MS) * 1000 / BACK_MS), 0),
            _ => return,
        };
        let (fx, fy) = bez(start, ctl, above, fly);
        d.cassette(fx, fy + (target.1 - above.1) * drop / 1000, cw, ch);
    }
}

/// 창을 닫아도 테이프가 도는 동안 화면 오른쪽 아래에 보이는 작은 녹음기: 릴이 도는 뚜껑 창 · 이름 · 자리
pub fn draw_running(c: &mut Canvas<'_>, f: &Fonts<'_>, st: &State, now_ms: u64) {
    let k = Scale::of(c);
    // 화면을 덜 가리게 7할 크기
    let k = Scale(k.0 * 7, k.1 * 10);
    let p = |v: usize| k.p(v);
    let mut d = Pen { c, f, k };
    let (w, h) = (p(400).min(d.c.w), p(150).min(d.c.h));
    let (x, y) = (d.c.w.saturating_sub(w + p(16)), d.c.h.saturating_sub(h + p(20)));
    d.c.rrect(x + p(4), y + p(6), w, h, p(12), SHADOW);
    d.c.rrect(x, y, w, h, p(12), BODY_EDGE);
    d.c.rrect(x + p(2), y + p(2), w.saturating_sub(p(4)), h.saturating_sub(p(4)), p(10), BODY);
    let bar = p(26).min(h / 3);
    d.c.rrect(x + p(2), y + p(2), w.saturating_sub(p(4)), bar, p(10), TOPBAR);
    d.c.rect(x + p(2), y + p(2) + bar / 2, w.saturating_sub(p(4)), bar - bar / 2, TOPBAR);
    d.text(Face::Semi, x + p(14), y + p(6), p(18), "DATA RECORDER", 13, INK, w / 2);
    // 표시등: 녹음은 깜박이는 빨강, 재생은 초록
    let rec = st.motion == Motion::Record;
    let lamp = p(10);
    let lx = x + w.saturating_sub(p(96));
    let on = !rec || (now_ms / 350).is_multiple_of(2);
    d.c.rrect(lx, y + p(2) + bar.saturating_sub(lamp) / 2, lamp, lamp, lamp / 2, if !on { BTN } else if rec { RED } else { 0x2E_A0_4E });
    d.text(Face::Semi, lx + lamp + p(6), y + p(6), p(18), if rec { "녹음 중" } else { "재생 중" }, 13, INK, p(80));
    let whole = if rec { st.room } else { st.len };
    let frac = (st.pos as usize * 1000).checked_div(whole as usize).map_or(0, |f| f.min(1000));
    let top = y + p(2) + bar + p(8);
    let lid = (x + p(12), top, p(190), (y + h).saturating_sub(top + p(14)));
    d.lid(lid, Some(""), frac, (now_ms / 60 % 12) as usize, 0);
    // 이름표(갈색): 이름 · 진행 막대 · 자리
    let px = lid.0 + lid.2 + p(10);
    let pn = (px, lid.1, (x + w).saturating_sub(px + p(12)), lid.3);
    d.c.rrect(pn.0, pn.1, pn.2, pn.3, p(5), BROWN);
    let inner = pn.2.saturating_sub(p(20));
    d.text(Face::Semi, pn.0 + p(10), pn.1 + p(8), p(26), stem(st.name.as_str()), 17, CREAM, inner);
    let by = pn.1 + pn.3.saturating_sub(p(44));
    d.c.rrect(pn.0 + p(10), by, inner, p(10), p(5), PLATE);
    if frac > 0 {
        d.c.rrect(pn.0 + p(10), by, (inner * frac / 1000).max(p(10)).min(inner), p(10), p(5), ACC);
    }
    let (mut a, mut b) = ([0; 8], [0; 8]);
    let n = d.text(Face::Semi, pn.0 + p(10), by + p(14), p(22), clock(st.pos, &mut a), 15, CREAM, inner);
    if !rec {
        let m = d.text(Face::Regular, pn.0 + p(10) + n, by + p(14), p(22), " / ", 15, PAPER, inner);
        d.text(Face::Regular, pn.0 + p(10) + n + m, by + p(14), p(22), clock(st.len, &mut b), 15, PAPER, inner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: Key = Key::Ascii(0x0B);
    const DOWN: Key = Key::Ascii(0x0A);
    const LEFT: Key = Key::Ascii(0x08);
    const RIGHT: Key = Key::Ascii(0x15);
    const ENTER: Key = Key::Ascii(b'\r');
    const ESC: Key = Key::Ascii(0x1B);
    const F3: Key = Key::Fn(keys::F3);
    const F4: Key = Key::Fn(keys::F4);

    fn state(present: bool) -> State {
        let mut st = State { present, pos: 120, len: 480, room: 5700, recent_n: 2, sound: true, ..State::default() };
        if present {
            st.name = Name::new("GAMES-1.WAV").unwrap();
        }
        st.recent[0] = Name::new("GAMES-1.WAV").unwrap();
        st.recent[1] = Name::new("미로 찾기.wav").unwrap();
        st
    }

    #[test]
    fn arrows_walk_rack_lid_and_buttons() {
        let mut w = TapeWin::new(&state(false));
        assert_eq!(w.key(ENTER), Event::Insert, "비었으면 뚜껑에서 시작, Enter = 고르기");
        w.key(LEFT);
        assert_eq!(w.key(ENTER), Event::Pick(0));
        w.key(DOWN);
        assert_eq!(w.key(ENTER), Event::Pick(1));
        w.key(DOWN);
        w.key(DOWN);
        assert_eq!(w.key(ENTER), Event::New, "마지막 줄 = 새 테이프");
        w.key(UP);
        assert_eq!(w.key(ENTER), Event::Pick(1));
        w.key(RIGHT);
        w.key(DOWN);
        assert_eq!(w.focus, Focus::Button(1));
        assert_eq!(w.key(ENTER), Event::None, "테이프가 없으면 재생이 없음");
        w.key(LEFT);
        w.key(LEFT);
        assert_eq!(w.focus, Focus::Rack(0), "단추 왼쪽 끝에서 꽂이로");
        assert_eq!(w.key(ESC), Event::Close);
        assert_eq!(w.key(Key::Fn(keys::F10)), Event::Close);
    }

    #[test]
    fn buttons_and_letters() {
        let mut st = state(true);
        let mut w = TapeWin::new(&st);
        assert_eq!(w.key(ENTER), Event::Play, "테이프가 있으면 재생에서 시작");
        w.key(LEFT);
        assert_eq!(w.key(ENTER), Event::Record);
        assert_eq!((w.key(Key::Ascii(b'p')), w.key(Key::Ascii(b'R'))), (Event::Play, Event::Record));
        assert_eq!((w.key(Key::Ascii(b'm')), w.key(Key::Ascii(b't')), w.key(Key::Ascii(b'n'))), (Event::Sound, Event::Fast, Event::New));
        assert_eq!(w.key(Key::Ascii(b' ')), Event::None, "서 있으면 멈출 것이 없음");
        // 도는 동안 정지·꺼냄은 먼저 정지
        st.motion = Motion::Play;
        w.update(&st);
        (0..4).for_each(|_| assert_eq!(w.key(RIGHT), Event::None));
        assert_eq!((w.key(ENTER), w.key(Key::Ascii(b' '))), (Event::Stop, Event::Stop));
        assert!(w.anim.is_none());
        st.motion = Motion::Stop;
        w.update(&st);
        w.key(ENTER);
        assert!(w.anim.is_some(), "서 있으면 꺼낸다");
    }

    #[test]
    fn eject_opens_the_lid_returns_the_tape_then_fires_once() {
        let mut w = TapeWin::new(&state(false));
        w.key(F4);
        assert!(w.anim.is_none(), "테이프가 없으면 꺼낼 것이 없음");
        let mut w = TapeWin::new(&state(true));
        assert_eq!(w.key(F4), Event::Stop, "먼저 멈춘다");
        w.step(1000);
        assert_eq!(w.open_of(), 0, "막 시작");
        w.step(1000 + OPEN_MS + 10);
        assert_eq!(w.open_of(), 1000, "뚜껑이 열림");
        assert_eq!(w.key(ESC), Event::None, "꺼내는 중에는 기다림");
        w.step(1000 + OUT_MS - CLOSE_MS / 2);
        assert!((1..1000).contains(&w.open_of()), "뚜껑이 닫히는 중");
        assert_eq!(w.step(1000 + OUT_MS).1, Event::Eject);
        assert_eq!(w.step(1000 + OUT_MS + 10).1, Event::None, "한 번만");
        assert_eq!(w.focus, Focus::Lid, "이어서 다른 테이프를 고르게");
    }

    #[test]
    fn keys_during_a_move_are_not_lost() {
        let st = State { present: true, pos: 280, len: 280, ..State::default() };
        let mut w = TapeWin::new(&st);
        assert_eq!(w.key(Key::Fn(keys::F3)), Event::Stop);
        w.step(1000);
        // 되풀이된 F3·Enter 는 움직임을 끊지 않는다
        for k in [Key::Fn(keys::F3), Key::Ascii(b'\r')] {
            assert_eq!((w.hasten(k), w.key(k)), (Event::None, Event::None));
        }
        assert_eq!(w.hasten(Key::Ascii(b'p')), Event::Rewind, "감는 일이 먼저");
        assert_eq!(w.key(Key::Ascii(b'p')), Event::Play);
        assert_eq!(w.step(9000).1, Event::None, "감는 일은 한 번만");
        // 꺼내는 중에 닫아도 테이프는 나온다
        assert_eq!(w.key(Key::Fn(keys::F4)), Event::Stop);
        assert_eq!(w.hasten(Key::Ascii(0x1B)), Event::Eject);
        assert_eq!(w.key(Key::Ascii(0x1B)), Event::Close);
    }

    #[test]
    fn rewind_runs_backwards_then_fires_once() {
        let mut w = TapeWin::new(&State { pos: 0, ..state(true) });
        w.key(F3);
        assert!(w.anim.is_none(), "처음이면 감을 것이 없음");
        let mut w = TapeWin::new(&state(true));
        assert_eq!(w.key(F3), Event::Stop);
        w.step(2000);
        assert!(w.spinning());
        let len = w.anim.unwrap().len;
        assert!((450..=1550).contains(&len));
        w.step(2000 + len / 2);
        assert!((1..120).contains(&w.shown_pos()), "카운터가 줄어듦");
        assert_eq!(w.step(2000 + len).1, Event::Rewind);
        assert_eq!(w.step(2000 + len + 10).1, Event::None, "한 번만");
    }

    #[test]
    fn insert_opens_flies_drops_closes_and_reels_turn_only_while_running() {
        let mut w = TapeWin::new(&state(true));
        w.inserted();
        w.step(0);
        w.step(OPEN_MS + 10);
        assert_eq!(w.open_of(), 1000, "뚜껑 열림");
        w.step(OPEN_MS + FLY_MS + DROP_MS + CLOSE_MS / 2);
        assert!((1..1000).contains(&w.open_of()), "닫히는 중");
        w.step(LOAD_MS + 1);
        assert!(w.anim.is_none() && !w.spinning(), "서 있으면 안 돎");
        assert!(w.update(&State { motion: Motion::Play, ..state(true) }) && w.spinning());
        assert!(w.step(LOAD_MS + 100).0, "돌 때는 다시 그림");
        assert!(!w.step(LOAD_MS + 101).0, "릴이 같은 칸이면 그대로");
    }

    #[test]
    fn clock_text() {
        for (t, s) in [(0, "0:00"), (59, "0:05"), (650, "1:05"), (6000, "10:00"), (100_000, "166:40")] {
            assert_eq!(clock(t, &mut [0; 8]), s);
        }
    }

    /// 모든 모습을 여러 화면 크기에서 그려도 넘치지 않는다. `A2_TAPE_PPM=폴더` 를 주면 그림으로 남긴다
    #[test]
    fn draws_every_state_at_all_sizes() {
        let mut store = vec![0u8; crate::uifont::need()];
        let f = Fonts::unpack(&mut store).expect("글꼴");
        let dir = std::env::var("A2_TAPE_PPM").ok();
        for (w, h) in [(320usize, 200usize), (640, 480), (1280, 800), (1920, 1080)] {
            let mut px = vec![0u32; w * h];
            let mut shot = |name: &str, draw: &dyn Fn(&mut Canvas<'_>)| {
                px.fill(0x10_14_30);
                draw(&mut Canvas { px: &mut px, w, h });
                assert!(px.iter().any(|&p| p == BODY), "{name} {w}x{h}");
                if let Some(dir) = dir.as_ref().filter(|_| w == 1280) {
                    let mut out = format!("P6 {w} {h} 255\n").into_bytes();
                    out.extend(px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
                    std::fs::write(format!("{dir}/tape_{name}.ppm"), out).unwrap();
                }
            };
            for (name, st, kind, t) in [
                ("empty", state(false), None, 0),
                ("play", State { motion: Motion::Play, ..state(true) }, None, 0),
                ("record", State { motion: Motion::Record, ..state(true) }, None, 0),
                ("locked", State { locked: true, sound: false, ..state(true) }, None, 0),
                ("fly", state(true), Some(Move::Load), OPEN_MS + 250),
                ("drop", state(true), Some(Move::Load), OPEN_MS + FLY_MS + 120),
                ("close", state(true), Some(Move::Load), LOAD_MS - 120),
                ("pop", state(true), Some(Move::Out), OPEN_MS + 150),
                ("back", state(true), Some(Move::Out), OPEN_MS + POP_MS + 200),
                ("rewind", state(true), Some(Move::Rewind), 300),
            ] {
                let mut win = TapeWin::new(&st);
                win.now = 120;
                win.anim = kind.map(|kind| Anim { kind, start: Some(0), t, len: 1200, from: 120 });
                shot(name, &|c| win.draw(c, &f));
            }
            for motion in [Motion::Play, Motion::Record] {
                shot(if motion == Motion::Play { "small_play" } else { "small_rec" }, &|c| draw_running(c, &f, &State { motion, ..state(true) }, 130));
            }
        }
    }
}
