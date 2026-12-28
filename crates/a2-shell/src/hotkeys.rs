// made in Kim.T.W. 수정일 : 2026-12-27
//! 프로그램 단축키 표 — 동작마다 키 하나와 수식 키(Ctrl·Alt·Shift). 처음 값은 X86APPLEII 2.9.11 과 같고, 바꾸면 메뉴와 키 안내에도 바뀐 키가 보인다.
//! 설정 `HotkeysR=` 에 한 줄에 4자(키 번호, 수식 키의 16진)씩 저장한다. C 판의 `Hotkeys=` 는 줄 차례가 달라 건드리지 않는다.
//! 줄을 늘릴 때는 [`ROWS`] 의 **끝에만** 붙인다 (저장된 차례가 어긋나지 않게).

use crate::keys::{self, Code};
use crate::menu::{Act, HARDS, STATES, TEXTS};
use crate::screen::Monitor;
use crate::textbuf::Buf;
use core::fmt::Write;

pub const SHIFT: u8 = 1;
pub const CTRL: u8 = 2;
pub const ALT: u8 = 4;

/// 세트 1 키 번호(확장 + 0x80)와 수식 키. 키 0 = 없음
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Combo {
    pub code: Code,
    pub mods: u8,
}

const NONE: Combo = Combo { code: 0, mods: 0 };

const fn key(code: Code, mods: u8) -> Combo {
    Combo { code, mods }
}

/// 단축키가 하는 일
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hot {
    Menu,
    SpeedNext,
    MonitorNext,
    Do(Act),
}

impl Hot {
    /// 지금 속도·모니터에서 할 일. 메뉴 열기는 메뉴가 스스로 하므로 `None`
    pub fn act(self, speed: u8, monitor: Monitor) -> Option<Act> {
        match self {
            Self::Menu => None,
            Self::SpeedNext => Some(Act::Speed(match speed {
                1 => 2,
                2 => 4,
                4 => 0,
                _ => 1,
            })),
            Self::MonitorNext => Some(Act::Monitor(monitor.next())),
            Self::Do(a) => Some(a),
        }
    }
}

const UP: Code = 0xC8;
const DOWN: Code = 0xD0;
const DELETE: Code = 0xD3;

pub const N: usize = 30;
/// (이름, 하는 일, 처음 키)
pub static ROWS: [(&str, Hot, Combo); N] = [
    ("메뉴 열기·닫기", Hot::Menu, key(keys::F10, 0)),
    ("리셋 (Ctrl+Reset)", Hot::Do(Act::Reset), key(keys::F12, 0)),
    ("콜드 부팅 (전원 다시 켜기)", Hot::Do(Act::PowerCycle), key(keys::F12, CTRL)),
    ("멈춤 / 계속", Hot::Do(Act::Pause), NONE),
    ("속도 바꾸기", Hot::SpeedNext, key(keys::F2, 0)),
    ("드라이브 1: 디스크 넣기", Hot::Do(Act::Browse(0)), key(keys::F3, 0)),
    ("드라이브 1: 꺼내기", Hot::Do(Act::Eject(0)), key(keys::F3, SHIFT)),
    ("드라이브 1: 다음 디스크", Hot::Do(Act::NextDisk(0)), NONE),
    ("드라이브 2: 디스크 넣기", Hot::Do(Act::Browse(1)), key(keys::F4, 0)),
    ("드라이브 2: 꺼내기", Hot::Do(Act::Eject(1)), key(keys::F4, SHIFT)),
    ("드라이브 2: 다음 디스크", Hot::Do(Act::NextDisk(1)), NONE),
    ("하드 디스크 1 넣기", Hot::Do(Act::Browse(HARDS[0])), key(keys::F3, CTRL)),
    ("하드 디스크 2 넣기", Hot::Do(Act::Browse(HARDS[1])), key(keys::F4, CTRL)),
    ("빠른 저장", Hot::Do(Act::QuickSave), key(keys::F8, 0)),
    ("빠른 불러오기", Hot::Do(Act::QuickLoad), key(keys::F7, 0)),
    ("상태를 새 파일로 저장", Hot::Do(Act::SaveState), key(keys::F8, ALT)),
    ("상태 목록", Hot::Do(Act::Browse(STATES)), key(keys::F7, ALT)),
    ("화면 저장 (PNG)", Hot::Do(Act::Screenshot), key(keys::PRTSC, 0)),
    ("텍스트 붙여넣기", Hot::Do(Act::Browse(TEXTS)), NONE),
    ("모니터 바꾸기", Hot::MonitorNext, key(keys::F5, 0)),
    ("스캔라인", Hot::Do(Act::Scanlines), key(keys::F5, SHIFT)),
    ("음량 크게", Hot::Do(Act::VolUp), key(UP, CTRL)),
    ("음량 작게", Hot::Do(Act::VolDown), key(DOWN, CTRL)),
    ("무음", Hot::Do(Act::Mute), key(keys::F9, SHIFT)),
    ("CPU 상태 보기", Hot::Do(Act::CpuView), NONE),
    ("진단 화면", Hot::Do(Act::StatusScreen), key(keys::F6, CTRL)),
    ("진단 기록 저장", Hot::Do(Act::SaveDiag), key(keys::F6, SHIFT)),
    ("디스크 1로 먼저 부팅", Hot::Do(Act::FloppyFirst), NONE),
    ("MIDI 전면창", Hot::Do(Act::MidiFront), key(keys::F9, 0)),
    ("영상 녹화 시작·멈춤", Hot::Do(Act::VidRec), key(keys::PRTSC, SHIFT)),
];

/// 메뉴 열기의 줄 (비울 수 없음)
const MENU: usize = 0;
const MUTE: usize = 23;

/// 글자 키의 이름 (세트 1 번호 0x02~0x35 자리)
const CAPS: &str = "  1234567890-=  QWERTYUIOP[]  ASDFGHJKL;'` \\ZXCVBNM,./";

/// 키 이름. 단축키로 쓸 수 없는 키는 `None`
pub fn name(code: Code) -> Option<&'static str> {
    Some(match code {
        0x01 => "Esc",
        0x0E => "Backspace",
        0x0F => "Tab",
        0x1C => "Enter",
        0x39 => "Space",
        0x3B => "F1",
        keys::F2 => "F2",
        keys::F3 => "F3",
        keys::F4 => "F4",
        keys::F5 => "F5",
        keys::F6 => "F6",
        keys::F7 => "F7",
        keys::F8 => "F8",
        keys::F9 => "F9",
        keys::F10 => "F10",
        keys::F11 => "F11",
        keys::F12 => "F12",
        0x37 => "키패드 *",
        0x46 => "Scroll Lock",
        0x47 => "키패드 7",
        0x48 => "키패드 8",
        0x49 => "키패드 9",
        0x4A => "키패드 -",
        0x4B => "키패드 4",
        0x4C => "키패드 5",
        0x4D => "키패드 6",
        0x4E => "키패드 +",
        0x4F => "키패드 1",
        0x50 => "키패드 2",
        0x51 => "키패드 3",
        0x52 => "키패드 0",
        0x53 => "키패드 .",
        0x9C => "키패드 Enter",
        0xB5 => "키패드 /",
        keys::PRTSC => "PrtSc",
        keys::PAUSE => "Pause",
        0xC7 => "Home",
        UP => "↑",
        0xC9 => "Page Up",
        0xCB => "←",
        0xCD => "→",
        0xCF => "End",
        DOWN => "↓",
        0xD1 => "Page Down",
        0xD2 => "Insert",
        DELETE => "Delete",
        0xDD => "메뉴 키",
        0x02..=0x35 => {
            let i = usize::from(code);
            CAPS.get(i..i + 1).filter(|s| *s != " ")?
        }
        _ => return None,
    })
}

pub type ComboText = Buf<40>;

/// "Ctrl+Shift+F3". 없으면 빈 글
pub fn combo_text(c: Combo) -> ComboText {
    let mut t = ComboText::default();
    if let Some(n) = name(c.code) {
        for (bit, s) in [(CTRL, "Ctrl+"), (ALT, "Alt+"), (SHIFT, "Shift+")] {
            if c.mods & bit != 0 {
                let _ = t.write_str(s);
            }
        }
        let _ = t.write_str(n);
    }
    t
}

/// 수식 키 없이 눌러도 Apple 의 글자가 아닌 키
fn alone_ok(code: Code) -> bool {
    matches!(code, 0x3B..=0x44 | 0x46 | keys::F11 | keys::F12 | keys::PRTSC | keys::PAUSE | 0xC7 | 0xC9 | 0xCF | 0xD1 | 0xD2 | 0xDD)
}

/// 단축키로 쓸 수 있는 조합인가. 안 되면 까닭
pub fn check(c: Combo) -> Result<(), &'static str> {
    if c.mods & (CTRL | ALT) == CTRL | ALT && c.code == DELETE {
        Err("Ctrl+Alt+Delete 는 쓸 수 없습니다")
    } else if name(c.code).is_none() || c.mods > 7 {
        Err("이 키는 쓸 수 없습니다")
    } else if c.mods & (CTRL | ALT) == 0 && !alone_ok(c.code) {
        Err("글자·방향 키는 Ctrl 이나 Alt 와 함께 눌러 주세요")
    } else {
        Ok(())
    }
}

/// 단축키 표
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hotkeys([Combo; N]);

impl Default for Hotkeys {
    fn default() -> Self {
        Self(core::array::from_fn(|i| ROWS[i].2))
    }
}

/// 처음 값의 글로 줄을 찾는다 (메뉴의 하위 칸 이름 옆 글)
fn row_by_default(text: &str) -> Option<usize> {
    ROWS.iter().position(|r| r.2.code != 0 && combo_text(r.2).as_str() == text)
}

impl Hotkeys {
    pub fn get(&self, row: usize) -> Combo {
        self.0[row]
    }

    /// 누른 키가 하는 일. 리셋·콜드 부팅은 사과 키(Alt)를 누른 채로도 된다
    pub fn find(&self, code: Code, mods: u8) -> Option<Hot> {
        let row = |c: Combo| self.0.iter().position(|&x| x == c && c.code != 0).map(|i| ROWS[i].1);
        row(key(code, mods)).or_else(|| row(key(code, mods & !ALT)).filter(|h| matches!(h, Hot::Do(Act::Reset | Act::PowerCycle))))
    }

    /// 같은 조합을 쓰는 다른 줄
    pub fn used_by(&self, row: usize, c: Combo) -> Option<usize> {
        (0..N).find(|&i| i != row && self.0[i] == c && c.code != 0)
    }

    /// 줄에 키를 붙인다. 그 키를 쓰던 다른 줄은 비운다
    pub fn set(&mut self, row: usize, c: Combo) -> Result<(), &'static str> {
        check(c)?;
        let from = self.used_by(row, c);
        if from == Some(MENU) {
            return Err("메뉴 여는 키는 비울 수 없습니다. 먼저 메뉴의 키를 바꾸세요");
        }
        if let Some(i) = from {
            self.0[i] = NONE;
        }
        self.0[row] = c;
        Ok(())
    }

    pub fn clear(&mut self, row: usize) -> Result<(), &'static str> {
        if row == MENU {
            return Err("메뉴 여는 키는 비울 수 없습니다");
        }
        self.0[row] = NONE;
        Ok(())
    }

    /// 처음 값과 다른 줄인가
    pub fn changed(&self, row: usize) -> bool {
        self.0[row] != ROWS[row].2
    }

    /// 하는 일의 지금 키 (없으면 빈 글)
    pub fn text_of(&self, hot: Hot) -> ComboText {
        ROWS.iter().position(|r| r.1 == hot).map_or_else(ComboText::default, |i| combo_text(self.0[i]))
    }

    /// 메뉴 줄에 보일 키: 단축키가 있는 동작이면 지금 키, 아니면 처음 키 글이 같은 줄의 지금 키, 그것도 아니면 그 글 그대로
    pub fn label(&self, act: Option<Act>, text: &str) -> ComboText {
        let row = act.and_then(|a| ROWS.iter().position(|r| r.1 == Hot::Do(a))).or_else(|| row_by_default(text));
        row.map_or_else(|| ComboText::of(format_args!("{text}")), |i| combo_text(self.0[i]))
    }

    /// 설정 파일의 글. 깨졌거나 쓸 수 없는 줄은 처음 값, 겹치면 앞 줄만
    pub fn parse(text: &str) -> Self {
        let mut t = Self::default();
        for (i, h) in text.trim().as_bytes().chunks(4).take(N).enumerate() {
            let Some(v) = core::str::from_utf8(h).ok().filter(|s| s.len() == 4).and_then(|s| u16::from_str_radix(s, 16).ok()) else { continue };
            let c = key((v >> 8) as u8, v as u8);
            if c.code == 0 || check(c).is_ok() {
                t.0[i] = c;
            }
        }
        // 옛 설정의 무음 = F9 는 MIDI 전면창에 내준다
        if text.trim().len() < 29 * 4 && t.0[MUTE] == key(keys::F9, 0) {
            t.0[MUTE] = key(keys::F9, SHIFT);
        }
        for i in 0..N {
            if t.0[i].code == 0 || t.0[..i].contains(&t.0[i]) {
                t.0[i] = NONE;
            }
        }
        if t.0[MENU].code == 0 {
            let first = ROWS[MENU].2;
            if let Some(i) = t.used_by(MENU, first) {
                t.0[i] = NONE;
            }
            t.0[MENU] = first;
        }
        t
    }

    pub fn write(&self, out: &mut dyn Write) -> core::fmt::Result {
        self.0.iter().try_for_each(|c| write!(out, "{:02X}{:02X}", c.code, c.mods))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(h: &Hotkeys) -> String {
        let mut s = String::new();
        h.write(&mut s).unwrap();
        s
    }

    #[test]
    fn defaults_are_valid_and_unique() {
        let h = Hotkeys::default();
        for (i, r) in ROWS.iter().enumerate() {
            if r.2.code != 0 {
                assert_eq!(check(r.2), Ok(()), "{}", r.0);
                assert_eq!(h.used_by(i, r.2), None, "{}", r.0);
                assert_eq!(h.find(r.2.code, r.2.mods), Some(r.1));
            }
            assert_eq!(ROWS.iter().filter(|o| o.1 == r.1).count(), 1, "{}", r.0);
        }
        assert_eq!(combo_text(key(keys::F3, SHIFT)).as_str(), "Shift+F3");
        assert_eq!(combo_text(key(UP, CTRL)).as_str(), "Ctrl+↑");
        assert_eq!([0x02, 0x10, 0x1E, 0x2B, 0x2C, 0x35].map(|c| name(c).unwrap()), ["1", "Q", "A", "\\", "Z", "/"]);
    }

    #[test]
    fn set_steals_and_round_trips() {
        let mut h = Hotkeys::default();
        // 무음(23) 에 빠른 저장(13) 의 F8
        assert_eq!(h.used_by(23, key(keys::F8, 0)), Some(13));
        assert_eq!(h.set(23, key(keys::F8, 0)), Ok(()));
        assert_eq!((h.get(13), h.find(keys::F8, 0), h.find(keys::F9, 0)), (NONE, Some(Hot::Do(Act::Mute)), Some(Hot::Do(Act::MidiFront))));
        assert!(h.changed(13) && h.changed(23) && !h.changed(1));
        assert_eq!(h.label(Some(Act::Mute), "F9").as_str(), "F8");
        assert_eq!(h.label(Some(Act::QuickSave), "F8").as_str(), "");
        assert_eq!(Hotkeys::parse(&saved(&h)), h);
        // 메뉴 키는 못 뺏고 못 비운다. 바꾸는 것은 된다
        assert!(h.set(1, key(keys::F10, 0)).is_err() && h.clear(0).is_err());
        assert_eq!(h.set(0, key(keys::F11, 0)), Ok(()));
        assert_eq!((h.find(keys::F11, 0), h.find(keys::F10, 0)), (Some(Hot::Menu), None));
    }

    #[test]
    fn refuses_typing_keys() {
        for (c, ok) in [(key(0x1E, 0), false), (key(0x1E, SHIFT), false), (key(0x1E, CTRL), true), (key(UP, 0), false), (key(DELETE, CTRL | ALT), false), (key(0x3A, CTRL), false), (key(0x2A, CTRL), false), (key(0xDD, 0), true)] {
            assert_eq!(check(c).is_ok(), ok, "{c:?}");
        }
    }

    /// Alt(사과 키)를 누른 채 리셋이 된다. 다른 단축키는 정확히 같아야 한다
    #[test]
    fn apple_key_reset() {
        let h = Hotkeys::default();
        assert_eq!(h.find(keys::F12, ALT), Some(Hot::Do(Act::Reset)));
        assert_eq!(h.find(keys::F12, ALT | CTRL), Some(Hot::Do(Act::PowerCycle)));
        assert_eq!(h.find(keys::F8, ALT), Some(Hot::Do(Act::SaveState)));
        assert_eq!(h.find(keys::F3, ALT), None);
        assert_eq!(h.find(0, 0), None);
    }

    #[test]
    fn junk_falls_back() {
        assert_eq!(Hotkeys::parse(""), Hotkeys::default());
        assert_eq!(Hotkeys::parse("zz?한글#$%"), Hotkeys::default());
        // 메뉴가 비었거나 겹치면 F10 을 되찾는다: 1줄 = 없음, 2줄 = F10
        let h = Hotkeys::parse("00004400");
        assert_eq!((h.get(0), h.get(1)), (key(keys::F10, 0), NONE));
        // 글자 키 혼자는 버린다
        assert_eq!(Hotkeys::parse("1E00"), Hotkeys::default());
    }

    #[test]
    fn labels() {
        let h = Hotkeys::default();
        assert_eq!(h.label(None, "F2").as_str(), "F2");
        assert_eq!(h.label(Some(Act::CapsLock), "Caps Lock").as_str(), "Caps Lock");
        assert_eq!(h.text_of(Hot::SpeedNext).as_str(), "F2");
    }
}
