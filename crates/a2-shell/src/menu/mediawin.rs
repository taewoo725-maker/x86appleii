// made in Kim.T.W. 수정일 : 2026-12-28
//! 디스크 창·하드 디스크 창. X86MSX `diskwin.rs`·`hardwin.rs` 의 순서(창 → 파일 고르기 → 창으로 돌아와 들어가는 움직임 → 리셋하고 실행)와
//! 움직임 시간을 옮기고 그림은 Apple II 로 그렸다. 여기는 상태·키·그림만, 실제로 넣고 빼는 일은 앱이 한다.

use super::diskanim::DiskAnim;
use super::{ACC, Act, CHIP, Draw, FAINT, HARDS, VHDS, MUTED, ON_ACC, Rect, Scale, TEXT};
use crate::disklist::Name;
use crate::gfx::Canvas;
use crate::keys::{self, Key};
use crate::uifont::{Face, Fonts};
use a2_midiwin::hardwin::{self, HardWin};
use a2_midiwin::overlay::Canvas as WinCanvas;

/// 최근 파일 줄 수
pub const RECENT: usize = 8;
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

pub struct MediaWin {
    kind: Option<Kind>,
    sel: usize,
    units: Units,
    recent: [Option<Name>; RECENT],
    /// 최근 파일 풀다운의 고른 줄
    dd: Option<usize>,
    note: &'static str,
    /// 단축키로 열었으면 그 키: 연 뒤 바로 다시 누르면 닫힘
    opener: Option<u8>,
    /// 하드 창 (X86MSX 것)
    hw: Option<HardWin>,
    /// 움직임이 끝나 앱이 할 일
    pending: Option<Ev>,
}

impl Default for MediaWin {
    fn default() -> Self {
        Self::new()
    }
}

/// 가상 하드의 이름은 `/` 로 끝난다
fn is_virtual(n: &Name) -> bool {
    n.as_str().ends_with('/')
}

/// 하드 창에 보일 상태: 0·1 = 이미지 하드, 2·3 = 가상 하드
fn hard_state(units: &Units) -> hardwin::State {
    let mut st = hardwin::State { write_ok: true, ..Default::default() };
    for (i, name) in units.names.iter().enumerate() {
        let Some(name) = name else { continue };
        let virt = is_virtual(name);
        let u = &mut st.unit[if virt { hardwin::IMG_N + i } else { i }];
        u.present = true;
        u.name.push(name.as_str().trim_end_matches('/'));
        u.path.push(if virt { crate::folders::VIRT } else { crate::folders::hard() }).push("/").push(name.as_str().trim_end_matches('/'));
        if virt {
            (st.vhd_any, u.mib) = (true, 32);
        } else {
            st.img_on = true;
        }
    }
    st
}

fn hard_event(e: hardwin::Event) -> Ev {
    use hardwin::Event as H;
    match e {
        H::None => Ev::None,
        H::Close => Ev::Close,
        H::Insert(n) => Ev::Act(Act::Browse(HARDS[usize::from(n & 1)])),
        H::Vhd(n) => Ev::Act(Act::Browse(VHDS[usize::from(n & 1)])),
        H::Eject(n) | H::VhdOff(n) => Ev::Act(Act::EjectHard(n & 1)),
        H::Run => Ev::Run(false),
        H::RunDisk => Ev::Run(true),
    }
}

impl MediaWin {
    pub const fn new() -> Self {
        Self { kind: None, sel: 0, units: Units { names: [None; 2], protect: [false; 2] }, recent: [None; RECENT], dd: None, note: "", opener: None, hw: None, pending: None }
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
        let sel = sel.min(1);
        *self = Self { kind: Some(kind), sel, units, ..Self::new() };
        if kind == Kind::Hard {
            let st = hard_state(&units);
            let mut hw = HardWin::new(&st);
            // 메뉴에서 고른 번호의 칸으로
            let tab = usize::from(st.vhd_any);
            hw.focus((tab * hardwin::IMG_N + sel) as u8, false);
            self.hw = Some(hw);
        }
    }

    pub fn close(&mut self) {
        (self.kind, self.dd, self.hw, self.pending) = (None, None, None, None);
    }

    /// 선택창이 위에 떠 있으면 하드 창은 왼쪽 위로 비껴 그린다
    pub fn set_behind(&mut self, behind: bool) {
        if let Some(hw) = self.hw.as_mut() {
            hw.behind = behind;
        }
    }

    /// 창을 연 단축키
    pub fn opened_by(&mut self, key: u8) {
        self.opener = Some(key);
    }

    /// 고른 칸의 최근 파일 (최근 것부터)
    pub fn set_recent(&mut self, recent: [Option<Name>; RECENT]) {
        self.recent = recent;
    }

    /// 지금 든 것. 하드 창은 새로 든 칸의 움직임을 시작한다 (플로피 움직임은 [`DiskAnim`])
    pub fn sync(&mut self, units: Units) -> bool {
        let old = core::mem::replace(&mut self.units, units);
        let changed = old.names != units.names || old.protect != units.protect;
        if let Some(hw) = self.hw.as_mut().filter(|_| changed) {
            hw.update(&hard_state(&units));
            for i in 0..2 {
                if old.names[i] != units.names[i]
                    && let Some(name) = units.names[i]
                {
                    hw.focus((if is_virtual(&name) { hardwin::IMG_N + i } else { i }) as u8, true);
                }
            }
        }
        changed
    }

    /// 화면마다. 다시 그려야 하면 `true`
    pub fn step(&mut self, now_ms: u64) -> bool {
        let Some(hw) = self.hw.as_mut() else { return false };
        let (redraw, e) = hw.step(now_ms);
        if e != hardwin::Event::None {
            self.pending = Some(hard_event(e));
        }
        redraw
    }

    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// 움직임이 끝나 생긴 일 (꺼내기·마운트 풀기)
    pub fn take_pending(&mut self) -> Option<Ev> {
        self.pending.take()
    }

    fn recent_count(&self) -> usize {
        self.recent.iter().take_while(|r| r.is_some()).count()
    }

    pub fn key(&mut self, k: Key) -> Ev {
        self.key_with(k, false)
    }

    /// 하드 창의 키: F1 최근 파일·F3 쓰기 보호는 우리 것, 나머지는 X86MSX 창이 받는다
    fn hard_key(&mut self, k: Key, shift: bool) -> Ev {
        let Some(hw) = self.hw.as_mut() else { return Ev::None };
        self.sel = hw.cur() % 2;
        let code = match k {
            Key::Ascii(0x1B) | Key::Fn(keys::F10) => return Ev::Close,
            Key::Fn(keys::F1) => {
                if self.recent_count() > 0 {
                    self.dd = Some(0);
                } else if let Some(hw) = self.hw.as_mut() {
                    hw.note = "최근 파일이 없습니다";
                }
                return Ev::None;
            }
            Key::Fn(keys::F3) => return Ev::Act(Act::ProtectHard(self.sel as u8)),
            Key::Fn(keys::F2) => 0x3C,
            Key::Fn(keys::F4) => 0x3E,
            Key::Fn(keys::F5) => 0x3F,
            Key::Ascii(b'\r') => 0x1C,
            Key::Ascii(0x0B) => 0x48,
            Key::Ascii(0x0A) => 0x50,
            Key::Ascii(0x08) => 0x4B,
            Key::Ascii(0x15) => 0x4D,
            Key::Ascii(b'i' | b'I') => 0x17,
            _ => return Ev::None,
        };
        let e = hw.key_with(code, shift);
        self.sel = hw.cur() % 2;
        hard_event(e)
    }

    fn code(&self) -> u8 {
        self.sel as u8
    }

    pub fn key_with(&mut self, k: Key, shift: bool) -> Ev {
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
        if kind == Kind::Hard {
            return self.hard_key(k, shift);
        }
        let there = self.units.names[self.sel].is_some();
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
            Key::Fn(keys::F2) => return Ev::Act(Act::Protect(self.sel as u8)),
            Key::Fn(keys::F3) if there => return Ev::Act(Act::NextDisk(self.sel as u8)),
            Key::Fn(keys::F4) if there => return Ev::Act(Act::Eject(self.sel as u8)),
            Key::Fn(keys::F5) => return Ev::Run(true),
            _ => {}
        }
        Ev::None
    }

    fn chips(&self) -> &'static [(&'static str, &'static str)] {
        &[("Enter", "디스크 넣기"), ("F1", "최근 파일"), ("F2", "쓰기 보호"), ("F3", "다음 디스크"), ("F4", "꺼내기"), ("F5", "리셋하고 실행"), ("Esc", "닫기")]
    }

    /// 그리고 창의 자리 (x, y, 폭, 높이)를 돌려준다. `anim` 이 도는 중이면 플로피 창은 그 움직임을 그린다
    pub fn draw(&mut self, c: &mut Canvas<'_>, f: &Fonts<'_>, anim: &DiskAnim) -> (usize, usize, usize, usize) {
        let area = match self.kind {
            Some(Kind::Disk) if anim.active() => return anim.draw(c, f),
            Some(Kind::Disk) => DiskAnim::idle(self.sel, self.units.names, self.units.protect).scene(c, f, Some((self.chips(), self.note))),
            Some(Kind::Hard) => {
                let Some(hw) = self.hw.as_mut() else { return (0, 0, 0, 0) };
                let (w, h) = (c.w as u32, c.h as u32);
                let r = hw.draw(&mut WinCanvas { buf: &mut c.px[..], w, h, bgr: true });
                (r.0 as usize, r.1 as usize, r.2 as usize, r.3 as usize)
            }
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
        assert_eq!(w.key_with(Key::Fn(keys::F5), true), Ev::Run(true));
        assert_eq!(w.key(Key::Fn(keys::F3)), Ev::Act(Act::ProtectHard(1)));
        assert_eq!(w.key(Key::Fn(keys::F2)), Ev::None);
        assert_eq!(w.key(Key::Ascii(b'\r')), Ev::None, "이미지 하드가 있으면 가상 하드는 못 쓴다");
        assert_eq!(w.key(Key::Ascii(0x1B)), Ev::Close);
        w.open(Kind::Hard, 0, units(Some("TEST/"), None));
        assert_eq!(w.key(Key::Ascii(b'\r')), Ev::Act(Act::Browse(VHDS[0])), "가상 하드 탭으로 열린다");
        // 마운트 풀기는 튀어나오는 움직임이 끝난 뒤에
        assert_eq!(w.key(Key::Fn(keys::F4)), Ev::None);
        w.step(0);
        w.step(5000);
        assert_eq!(w.take_pending(), Some(Ev::Act(Act::EjectHard(0))));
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
        assert!(w.sync(units(Some("ProDOS 8MB.hdv"), None)));
        for (sw, sh) in [(640usize, 480usize), (1280, 800), (1920, 1080)] {
            let mut px = vec![0x00_20_40u32; sw * sh];
            let mut now = 0;
            while w.step(now) && now < 2000 {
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
