// made in Kim.T.W. 수정일 : 2026-12-28
//! 디스크 창·하드 디스크 창. X86MSX `diskwin.rs`·`hardwin.rs` 의 순서(창 → 파일 고르기 → 창으로 돌아와 들어가는 움직임 → 리셋하고 실행)와
//! 움직임 시간을 옮기고 그림은 Apple II 로 그렸다. 여기는 상태·키·그림만, 실제로 넣고 빼는 일은 앱이 한다.

use super::diskanim::DiskAnim;
use super::{ACC, Act, CHIP, Draw, FAINT, HARDS, LED, LINE, MUTED, ON_ACC, PANEL, Rect, SHADOW, STRIPES, Scale, TEXT};
use crate::disklist::Name;
use crate::gfx::Canvas;
use crate::keys::{self, Key};
use crate::uifont::{Face, Fonts};

/// 최근 파일 줄 수
pub const RECENT: usize = 8;
/// 하드가 들어가는 움직임: 날아감 · 꽂힘(호박색 테두리) · 원판이 돌며 읽음
const FLY: u64 = 420;
const CLICK: u64 = 130;
const READ: u64 = 560;
/// 꺼냄: 열쇠가 눌림 · 거꾸로 날아 나감
const PUSH: u64 = 140;
const OUT: u64 = 640;

const AMBER: u32 = 0xFF_B0_30;
const CASE: u32 = 0xD6_CB_B0;
const CASE_HI: u32 = 0xEA_E2_CC;
const SLOT: u32 = 0x03_03_05;
const DRIVE: u32 = 0x4A_50_66;
const DRIVE_HI: u32 = 0x5C_63_7C;
const LED_DARK: u32 = 0x4A_1C_1A;
const PAPER: u32 = 0xF4_F1_E6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Disk,
    Hard,
}

/// 앱이 화면마다 알려 주는 것
#[derive(Clone, Copy, Default, Debug)]
pub struct Units {
    pub names: [Option<Name>; 2],
    pub protect: [bool; 2],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ev {
    None,
    Close,
    /// 앱이 할 일 (파일 고르기·최근·쓰기 보호·다음·꺼내기). 창은 남는다
    Act(Act),
    /// 창을 닫고 다시 시작해 부팅. 값 = 플로피 먼저
    Run(bool),
}

#[derive(Clone, Copy)]
struct Fly {
    unit: usize,
    load: bool,
    name: Name,
    start: Option<u64>,
    t: u64,
}

pub struct MediaWin {
    kind: Option<Kind>,
    sel: usize,
    units: Units,
    recent: [Option<Name>; RECENT],
    /// 최근 파일 풀다운의 고른 줄
    dd: Option<usize>,
    /// 하드 디스크가 들어가거나 나오는 움직임
    fly: Option<Fly>,
    note: &'static str,
    /// 단축키로 열었으면 그 키: 연 뒤 바로 다시 누르면 닫힘
    opener: Option<u8>,
}

impl Default for MediaWin {
    fn default() -> Self {
        Self::new()
    }
}

fn ease(t: u64, len: u64) -> usize {
    let f = (t * 1000 / len).min(1000);
    (f * f * (3000 - 2 * f) / 1_000_000) as usize
}

impl MediaWin {
    pub const fn new() -> Self {
        Self { kind: None, sel: 0, units: Units { names: [None; 2], protect: [false; 2] }, recent: [None; RECENT], dd: None, fly: None, note: "", opener: None }
    }

    pub fn is_open(&self) -> bool {
        self.kind.is_some()
    }

    pub fn kind(&self) -> Option<Kind> {
        self.kind
    }

    pub fn sel(&self) -> usize {
        self.sel
    }

    pub fn open(&mut self, kind: Kind, sel: usize, units: Units) {
        *self = Self { kind: Some(kind), sel: sel.min(1), units, ..Self::new() };
    }

    pub fn close(&mut self) {
        (self.kind, self.dd, self.fly) = (None, None, None);
    }

    /// 창을 연 단축키
    pub fn opened_by(&mut self, key: u8) {
        self.opener = Some(key);
    }

    /// 고른 칸의 최근 파일 (최근 것부터)
    pub fn set_recent(&mut self, recent: [Option<Name>; RECENT]) {
        self.recent = recent;
    }

    /// 지금 든 것. 하드 창은 달라진 칸의 움직임을 시작한다 (플로피 움직임은 [`DiskAnim`])
    pub fn sync(&mut self, units: Units) -> bool {
        let old = core::mem::replace(&mut self.units, units);
        if self.kind == Some(Kind::Hard) {
            for i in 0..2 {
                let (was, now) = (old.names[i], units.names[i]);
                if was != now
                    && let Some(name) = now.or(was)
                {
                    self.fly = Some(Fly { unit: i, load: now.is_some(), name, start: None, t: 0 });
                }
            }
        }
        old.names != units.names || old.protect != units.protect
    }

    /// 화면마다. 다시 그려야 하면 `true`
    pub fn step(&mut self, now_ms: u64) -> bool {
        let Some(mut a) = self.fly else { return false };
        a.t = now_ms.saturating_sub(*a.start.get_or_insert(now_ms));
        self.fly = (a.t < if a.load { FLY + CLICK + READ } else { PUSH + OUT }).then_some(a);
        true
    }

    fn recent_count(&self) -> usize {
        self.recent.iter().take_while(|r| r.is_some()).count()
    }

    fn code(&self) -> u8 {
        match self.kind {
            Some(Kind::Hard) => HARDS[self.sel],
            _ => self.sel as u8,
        }
    }

    pub fn key(&mut self, k: Key) -> Ev {
        let Some(kind) = self.kind else { return Ev::None };
        const UP: u8 = 0x0B;
        const DOWN: u8 = 0x0A;
        const LEFT: u8 = 0x08;
        const RIGHT: u8 = 0x15;
        const ESC: u8 = 0x1B;
        self.note = "";
        // 파일 고르기 창과 같이: 연 키를 다시 누르면 닫는다. 다른 키를 누른 뒤에는 F3·F4 가 제 일을 한다
        if self.opener.take().is_some_and(|o| k == Key::Fn(o)) {
            return Ev::Close;
        }
        let place = self.sel as u8 + if kind == Kind::Hard { 2 } else { 0 };
        if let Some(d) = self.dd {
            match k {
                Key::Ascii(ESC) | Key::Fn(keys::F1) => self.dd = None,
                Key::Ascii(UP) => self.dd = Some(d.saturating_sub(1)),
                Key::Ascii(DOWN) => self.dd = Some((d + 1).min(self.recent_count().saturating_sub(1))),
                Key::Ascii(b'\r') => {
                    self.dd = None;
                    return Ev::Act(Act::Recent(place, d as u8));
                }
                _ => {}
            }
            return Ev::None;
        }
        let there = self.units.names[self.sel].is_some();
        let hard = kind == Kind::Hard;
        match k {
            Key::Ascii(ESC) | Key::Fn(keys::F10) => return Ev::Close,
            Key::Ascii(LEFT | UP) => self.sel = 0,
            Key::Ascii(RIGHT | DOWN) => self.sel = 1,
            Key::Ascii(b'\r') => return Ev::Act(Act::Browse(self.code())),
            Key::Fn(keys::F1) => {
                if self.recent_count() > 0 {
                    self.dd = Some(0);
                } else {
                    self.note = "최근 파일이 없습니다";
                }
            }
            Key::Fn(keys::F2) if hard => return Ev::Act(Act::ProtectHard(self.sel as u8)),
            Key::Fn(keys::F2) => return Ev::Act(Act::Protect(self.sel as u8)),
            Key::Fn(keys::F3) if !hard && there => return Ev::Act(Act::NextDisk(self.sel as u8)),
            Key::Fn(keys::F4) if there && hard => return Ev::Act(Act::EjectHard(self.sel as u8)),
            Key::Fn(keys::F4) if there => return Ev::Act(Act::Eject(self.sel as u8)),
            Key::Fn(keys::F5) => return Ev::Run(!hard),
            _ => {}
        }
        Ev::None
    }

    fn chips(&self) -> &'static [(&'static str, &'static str)] {
        match self.kind {
            Some(Kind::Hard) => &[("Enter", "하드 넣기"), ("F1", "최근 파일"), ("F2", "쓰기 보호"), ("F4", "꺼내기"), ("F5", "리셋하고 실행"), ("Esc", "닫기")],
            _ => &[("Enter", "디스크 넣기"), ("F1", "최근 파일"), ("F2", "쓰기 보호"), ("F3", "다음 디스크"), ("F4", "꺼내기"), ("F5", "리셋하고 실행"), ("Esc", "닫기")],
        }
    }

    /// 그리고 창의 자리 (x, y, 폭, 높이)를 돌려준다. `anim` 이 도는 중이면 플로피 창은 그 움직임을 그린다
    pub fn draw(&self, c: &mut Canvas<'_>, f: &Fonts<'_>, anim: &DiskAnim) -> (usize, usize, usize, usize) {
        let area = match self.kind {
            Some(Kind::Disk) if anim.active() => return anim.draw(c, f),
            Some(Kind::Disk) => DiskAnim::idle(self.sel, self.units.names, self.units.protect).scene(c, f, Some((self.chips(), self.note))),
            Some(Kind::Hard) => self.draw_hard(c, f),
            None => return (0, 0, 0, 0),
        };
        if let Some(d) = self.dd {
            self.draw_recent(c, f, area, d);
        }
        area
    }

    fn draw_recent(&self, c: &mut Canvas<'_>, f: &Fonts<'_>, (x, y, w, _): (usize, usize, usize, usize), d: usize) {
        let k = Scale::of(c.w, c.h);
        let mut g = Draw { c, f, k };
        let (bw, rh, n) = (g.p(340), g.p(28), self.recent_count());
        let r = Rect { x: x + if self.sel == 0 { g.p(30) } else { w - bw - g.p(30) }, y: y + g.p(70), w: bw, h: n * rh + g.p(44) };
        g.card(r, 10, CHIP);
        g.text(Face::Bold, r.x + g.p(12), r.y + g.p(6), g.p(26), "최근 파일", 12, ACC, r.w - g.p(24));
        for (i, name) in self.recent.iter().take(n).enumerate() {
            let ry = r.y + g.p(36) + i * rh;
            if i == d {
                g.c.rrect(r.x + g.p(6), ry, r.w - g.p(12), rh, g.p(6), ACC);
            }
            let s = name.as_ref().map_or("", Name::leaf);
            g.text(Face::Regular, r.x + g.p(14), ry, rh, s, 12, if i == d { ON_ACC } else { TEXT }, r.w - g.p(28));
        }
    }

    fn draw_hard(&self, c: &mut Canvas<'_>, f: &Fonts<'_>) -> (usize, usize, usize, usize) {
        let k = Scale::of(c.w, c.h);
        let mut g = Draw { c, f, k };
        let (w, h) = (g.p(800), g.p(430));
        let r = g.center(w, h);
        g.card(r, 16, PANEL);
        let line = g.line();
        g.text(Face::Bold, r.x + g.p(22), r.y + g.p(12), g.p(30), "하드 디스크", 17, ACC, w - g.p(44));
        g.c.rect(r.x + g.p(16), r.y + g.p(48), w - g.p(32), line, LINE);

        let (uw, uh, uy) = (g.p(340), g.p(190), r.y + g.p(172));
        for i in 0..2 {
            let ux = r.x + g.p(40) + i * (uw + g.p(40));
            let fly = self.fly.filter(|a| a.unit == i);
            // 날아오는 동안에는 빈 자리, 나가는 동안에도 빈 자리
            let inside = match fly {
                Some(a) if a.load => (a.t >= FLY).then_some(a.name),
                Some(_) => None,
                None => self.units.names[i],
            };
            let flash = fly.is_some_and(|a| a.load && (FLY..FLY + CLICK).contains(&a.t));
            let reading = fly.filter(|a| a.load && a.t >= FLY + CLICK).map(|a| a.t);
            let sel = i == self.sel;
            let rad = g.p(12);
            g.c.rrect(ux + g.p(3), uy + g.p(7), uw, uh, rad, SHADOW);
            g.c.boxed(ux, uy, uw, uh, rad, if flash || sel { g.p(3).max(2) } else { line }, if flash { AMBER } else if sel { ACC } else { CASE_HI }, CASE);
            // 꽂는 자리
            let (sx, sy, sw, sh) = (ux + g.p(20), uy + g.p(18), uw - g.p(40), g.p(104));
            g.c.rrect(sx, sy, sw, sh, g.p(8), SLOT);
            if let Some(name) = inside {
                g.platter((sx + g.p(6), sy + g.p(6), sw - g.p(12), sh - g.p(12)), &name, reading);
            }
            // 여섯 색 줄, 이름, 불
            let by = uy + uh - g.p(52);
            for (j, &col) in STRIPES.iter().enumerate() {
                g.c.rect(ux + g.p(22), by + g.p(6) + j * g.p(3), g.p(14), g.p(3), col);
            }
            g.text(Face::Bold, ux + g.p(44), by + g.p(2), g.p(24), if i == 0 { "하드 디스크 1" } else { "하드 디스크 2" }, 13, SLOT, g.p(140));
            let led = if reading.is_some_and(|t| t / 90 % 2 == 0) || flash { AMBER } else if inside.is_some() { LED } else { LED_DARK };
            g.c.rrect(ux + uw - g.p(32), by + g.p(9), g.p(10), g.p(10), g.p(5), led);
            let state = match (inside, self.units.protect[i]) {
                (None, _) => "비어 있음",
                (Some(_), true) => "마운트됨 · 쓰기 보호",
                (Some(_), false) => "마운트됨",
            };
            let tw = g.width(Face::Semi, state, 11);
            g.text(Face::Semi, ux + uw - g.p(40) - tw, by + g.p(2), g.p(24), state, 11, SLOT, tw + g.p(2));
        }

        // 날아가는 하드: 위 가운데에서 꽂는 자리까지 휘어 간다 (나올 때는 거꾸로)
        if let Some(a) = self.fly {
            let at = match a.load {
                true if a.t < FLY => Some(ease(a.t, FLY)),
                false if a.t >= PUSH => Some(1000 - ease(a.t - PUSH, OUT)),
                _ => None,
            };
            if let Some(at) = at {
                let (pw, ph) = (g.p(288), g.p(92));
                let to = (r.x + g.p(66) + a.unit * (uw + g.p(40)), uy + g.p(24));
                let from = (r.x + w / 2 - pw / 2, r.y + g.p(56));
                let x = (from.0 * (1000 - at) + to.0 * at) / 1000;
                let lift = g.p(46) * (4 * at * (1000 - at) / 1000) / 1000;
                let y = ((from.1 * (1000 - at) + to.1 * at) / 1000).saturating_sub(lift);
                g.platter((x, y, pw, ph), &a.name, None);
            }
        }
        if !self.note.is_empty() {
            g.text(Face::Regular, r.x + g.p(22), r.y + h - g.p(66), g.p(22), self.note, 12, ACC, w - g.p(44));
        }
        g.chips((r.x + g.p(22), r.y + h - g.p(36), w - g.p(44)), self.chips());
        (r.x, r.y, w, h)
    }
}

impl Draw<'_, '_, '_> {
    /// 아래 키 줄
    pub(crate) fn chips(&mut self, (x, y, w): (usize, usize, usize), chips: &[(&str, &str)]) {
        let mut at = x;
        for &(key, what) in chips {
            let kw = self.width(Face::Semi, key, 10) + self.p(12);
            let tw = self.width(Face::Regular, what, 11);
            if at + kw + tw + self.p(5) > x + w {
                break;
            }
            self.c.rrect(at, y + self.p(3), kw, self.p(18), self.p(5), CHIP);
            self.text(Face::Semi, at + self.p(6), y + self.p(3), self.p(18), key, 10, MUTED, kw);
            self.text(Face::Regular, at + kw + self.p(5), y, self.p(24), what, 11, FAINT, tw + self.p(2));
            at += kw + tw + self.p(16);
        }
    }

    /// 하드 한 개: 원판이 든 통과 이름표. `spin` = 읽는 중이면 지난 시간
    fn platter(&mut self, (x, y, w, h): (usize, usize, usize, usize), name: &Name, spin: Option<u64>) {
        let line = self.line();
        self.c.rrect(x, y, w, h, self.p(6), DRIVE);
        self.c.rect(x + self.p(5), y + line, w - self.p(10), line, DRIVE_HI);
        let d = h - self.p(16);
        let (cx, cy) = (x + self.p(8) + d / 2, y + h / 2);
        self.c.rrect(cx - d / 2, cy - d / 2, d, d, d / 2, 0xC9_CF_DC);
        self.c.rrect(cx - d / 8, cy - d / 8, d / 4, d / 4, d / 8, DRIVE);
        if let Some(t) = spin {
            // 도는 점
            const RING: [(i32, i32); 8] = [(0, -1000), (707, -707), (1000, 0), (707, 707), (0, 1000), (-707, 707), (-1000, 0), (-707, -707)];
            let (ux, uy) = RING[(t / 45 % 8) as usize];
            let at = |c: usize, u: i32| (c as i32 + u * (d as i32 * 3 / 8) / 1000).max(0) as usize;
            let dot = self.p(7);
            self.c.rrect(at(cx, ux).saturating_sub(dot / 2), at(cy, uy).saturating_sub(dot / 2), dot, dot, dot / 2, AMBER);
        }
        let (lx, lw) = (x + d + self.p(18), w.saturating_sub(d + self.p(28)));
        self.c.rrect(lx, y + h / 2 - self.p(16), lw, self.p(32), self.p(4), PAPER);
        let s = name.leaf();
        let s = s.rsplit_once('.').map_or(s, |v| v.0);
        self.text(Face::Bold, lx + self.p(8), y + h / 2 - self.p(16), self.p(32), s, 12, ON_ACC, lw.saturating_sub(self.p(14)));
    }
}

#[cfg(test)]
mod tests {
    use super::super::diskanim::ppm;
    use super::*;

    fn units(a: Option<&str>, b: Option<&str>) -> Units {
        Units { names: [a.and_then(Name::new), b.and_then(Name::new)], protect: [false, true] }
    }

    #[test]
    fn keys_give_the_same_order_as_x86msx() {
        let mut w = MediaWin::new();
        assert_eq!(w.key(Key::Ascii(b'\r')), Ev::None);
        w.open(Kind::Disk, 0, units(None, Some("b.dsk")));
        assert_eq!(w.key(Key::Ascii(b'\r')), Ev::Act(Act::Browse(0)));
        assert_eq!(w.key(Key::Fn(keys::F4)), Ev::None, "빈 드라이브는 꺼낼 것이 없다");
        assert_eq!(w.key(Key::Fn(keys::F1)), Ev::None);
        w.key(Key::Ascii(0x15));
        assert_eq!(w.key(Key::Fn(keys::F4)), Ev::Act(Act::Eject(1)));
        assert_eq!(w.key(Key::Fn(keys::F3)), Ev::Act(Act::NextDisk(1)));
        let mut r = [None; RECENT];
        r[0] = Name::new("x.dsk");
        w.set_recent(r);
        assert_eq!(w.key(Key::Fn(keys::F1)), Ev::None);
        assert_eq!(w.key(Key::Ascii(b'\r')), Ev::Act(Act::Recent(1, 0)));
        assert_eq!(w.key(Key::Fn(keys::F5)), Ev::Run(true));
        w.open(Kind::Hard, 1, units(Some("a.hdv"), None));
        assert_eq!(w.key(Key::Ascii(b'\r')), Ev::Act(Act::Browse(HARDS[1])));
        assert_eq!(w.key(Key::Fn(keys::F5)), Ev::Run(false));
        assert_eq!(w.key(Key::Ascii(0x1B)), Ev::Close);
        w.open(Kind::Disk, 1, units(None, Some("b.dsk")));
        w.opened_by(keys::F4);
        assert_eq!(w.key(Key::Fn(keys::F4)), Ev::Close, "연 키를 다시 누르면 꺼내지 않고 닫는다");
        w.opened_by(keys::F4);
        w.key(Key::Ascii(0x15));
        assert_eq!(w.key(Key::Fn(keys::F4)), Ev::Act(Act::Eject(1)));
    }

    #[test]
    fn hard_moves_when_the_unit_changes_and_draws() {
        let mut store = vec![0u8; crate::uifont::need()];
        let f = Fonts::unpack(&mut store).expect("글꼴");
        let anim = DiskAnim::new();
        let mut w = MediaWin::new();
        w.open(Kind::Hard, 0, units(None, None));
        assert!(!w.step(0));
        assert!(w.sync(units(Some("ProDOS 8MB.hdv"), None)));
        for (sw, sh) in [(640usize, 480usize), (1280, 800), (1920, 1080)] {
            let mut px = vec![0x00_20_40u32; sw * sh];
            let mut now = 0;
            while w.step(now) {
                let (x, y, dw, dh) = w.draw(&mut Canvas { px: &mut px, w: sw, h: sh }, &f, &anim);
                assert!(x + dw <= sw && y + dh <= sh);
                if sw == 1280 && (now == 200 || now == 800) {
                    ppm(&format!("hard_{now:04}"), &px, sw, sh);
                }
                now += 100;
            }
            w.draw(&mut Canvas { px: &mut px, w: sw, h: sh }, &f, &anim);
            if sw == 1280 {
                ppm("hard_idle", &px, sw, sh);
                w.open(Kind::Disk, 0, units(Some("Karateka.dsk"), None));
                w.draw(&mut Canvas { px: &mut px, w: sw, h: sh }, &f, &anim);
                ppm("disk_idle", &px, sw, sh);
                w.open(Kind::Hard, 0, units(None, None));
            }
            w.sync(units(Some("a.hdv"), None));
        }
    }
}
