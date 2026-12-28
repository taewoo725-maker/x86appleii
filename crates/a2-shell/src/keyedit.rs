// made in Kim.T.W. 수정일 : 2026-12-27
//! 단축키 바꾸기 창 — 줄을 고르고 Enter 를 누른 뒤 새 키를 누른다. 다른 동작이 쓰는 키면 먼저 묻는다.
//! 바뀐 표는 설정에 들어가 저절로 USB 에 저장된다.

use crate::hotkeys::{self, Combo, Hotkeys, N, ROWS};
use crate::keys::Code;
use crate::menu::{ACC, CHIP, Draw, FAINT, LED, LINE, MUTED, ON_ACC, PANEL, TEXT};
use crate::textbuf::Buf;
use crate::uifont::Face;

const ESC: Code = 0x01;
const F5: Code = 0x3F;

/// 한 번에 보이는 줄
const SHOWN: usize = 14;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    List,
    /// 새 키를 기다림
    Wait,
    /// 이 키를 쓰던 줄에서 가져올지
    Ask(Combo, usize),
}

/// 창의 상태
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyEdit {
    sel: usize,
    mode: Mode,
    note: &'static str,
}

impl Default for KeyEdit {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyEdit {
    pub const fn new() -> Self {
        Self { sel: 0, mode: Mode::List, note: "" }
    }

    fn put(&mut self, table: &mut Hotkeys, c: Combo) {
        self.mode = Mode::List;
        self.note = match table.set(self.sel, c) {
            Ok(()) => "바꿨습니다",
            Err(why) => why,
        };
    }

    /// 누른 키 하나 (세트 1 번호와 수식 키). 창을 닫으라면 `true`
    pub fn press(&mut self, code: Code, mods: u8, table: &mut Hotkeys) -> bool {
        self.note = "";
        match self.mode {
            Mode::Wait => {
                let c = Combo { code, mods };
                if code == ESC && mods == 0 {
                    self.mode = Mode::List;
                } else if let Err(why) = hotkeys::check(c) {
                    self.note = why; // 계속 기다림
                } else if let Some(from) = table.used_by(self.sel, c) {
                    self.mode = Mode::Ask(c, from);
                } else {
                    self.put(table, c);
                }
            }
            Mode::Ask(c, _) => match code {
                0x1C | 0x9C => self.put(table, c),
                ESC => self.mode = Mode::List,
                _ => {}
            },
            Mode::List => match code {
                ESC => return true,
                0xC8 => self.sel = (self.sel + N - 1) % N,
                0xD0 => self.sel = (self.sel + 1) % N,
                0xC9 | 0xCB => self.sel = self.sel.saturating_sub(SHOWN),
                0xD1 | 0xCD => self.sel = (self.sel + SHOWN).min(N - 1),
                0xC7 => self.sel = 0,
                0xCF => self.sel = N - 1,
                0x1C | 0x9C => self.mode = Mode::Wait,
                0xD3 | 0x0E => {
                    self.note = match table.clear(self.sel) {
                        Ok(()) => "키를 비웠습니다",
                        Err(why) => why,
                    }
                }
                F5 => {
                    *table = Hotkeys::default();
                    self.note = "모두 처음 값으로 되돌렸습니다";
                }
                _ => {}
            },
        }
        false
    }

    pub(crate) fn draw(&self, d: &mut Draw<'_, '_, '_>, table: &Hotkeys) {
        let (w, rh) = (d.p(660), d.p(30));
        let h = d.p(56) + SHOWN * rh + d.p(76);
        let r = d.center(w, h);
        d.card(r, 16, PANEL);
        d.text(Face::Bold, r.x + d.p(22), r.y + d.p(12), d.p(30), "단축키 바꾸기", 17, ACC, w - d.p(200));
        let changed = (0..N).filter(|&i| table.changed(i)).count();
        let count = if changed == 0 { Buf::<32>::of(format_args!("모두 처음 값")) } else { Buf::of(format_args!("{changed}개 바꿈")) };
        let cw = d.width(Face::Regular, count.as_str(), 12);
        d.text(Face::Regular, (r.x + w).saturating_sub(cw + d.p(22)), r.y + d.p(12), d.p(30), count.as_str(), 12, MUTED, cw + d.p(2));
        let line = d.line();
        d.c.rect(r.x + d.p(16), r.y + d.p(48), w - d.p(32), line, LINE);
        let mut y = r.y + d.p(56);
        let top = self.sel / SHOWN * SHOWN;
        let kx = r.x + d.p(330);
        for (i, row) in ROWS.iter().enumerate().skip(top).take(SHOWN) {
            let on = i == self.sel;
            if on {
                d.c.rrect(r.x + d.p(10), y, w - d.p(20), rh, d.p(9), ACC);
            }
            let (face, fg) = if on { (Face::Semi, ON_ACC) } else { (Face::Regular, TEXT) };
            d.text(face, r.x + d.p(22), y, rh, row.0, 14, fg, d.p(296));
            if on && self.mode == Mode::Wait {
                d.text(Face::Bold, kx, y, rh, "새 키를 누르세요 (Esc 취소)", 13, fg, w - d.p(350));
            } else {
                let t = hotkeys::combo_text(table.get(i));
                let kw = d.width(Face::Regular, t.as_str(), 13);
                if kw == 0 {
                    d.text(face, kx + d.p(8), y, rh, "-", 13, if on { fg } else { FAINT }, d.p(40));
                } else {
                    if !on {
                        d.c.rrect(kx, y + d.p(4), kw + d.p(16), rh - d.p(8), d.p(6), CHIP);
                    }
                    d.text(face, kx + d.p(8), y, rh, t.as_str(), 13, fg, kw + d.p(12));
                }
                if table.changed(i) {
                    d.text(Face::Regular, r.x + w - d.p(80), y, rh, "바꿈", 12, if on { ON_ACC } else { ACC }, d.p(60));
                }
            }
            y += rh;
        }
        let ny = r.y + d.p(56) + SHOWN * rh + d.p(8);
        if let Mode::Ask(c, from) = self.mode {
            let ask = Buf::<200>::of(format_args!("{} 은(는) \"{}\" 이(가) 쓰고 있습니다. 가져올까요?", hotkeys::combo_text(c).as_str(), ROWS[from].0));
            d.text(Face::Semi, r.x + d.p(22), ny, d.p(24), ask.as_str(), 13, LED, w - d.p(44));
        } else {
            d.text(Face::Semi, r.x + d.p(22), ny, d.p(24), self.note, 13, ACC, w - d.p(44));
        }
        let foot = match self.mode {
            Mode::List => "↑↓ 고르기 · Enter 바꾸기 · Delete 비우기 · F5 모두 처음 값 · Esc 닫기",
            Mode::Wait => "Ctrl · Alt · Shift 와 함께 눌러도 됩니다 · Esc 취소",
            Mode::Ask(..) => "Enter 가져오기 · Esc 그만두기",
        };
        d.text(Face::Regular, r.x + d.p(22), r.y + h - d.p(34), d.p(24), foot, 12, FAINT, w - d.p(44));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys;

    const ENTER: Code = 0x1C;
    const DOWN: Code = 0xD0;

    #[test]
    fn change_conflict_clear_reset() {
        let (mut e, mut t) = (KeyEdit::new(), Hotkeys::default());
        // 리셋 → Ctrl+R
        e.press(DOWN, 0, &mut t);
        e.press(ENTER, 0, &mut t);
        assert!(!e.press(0x13, 0, &mut t), "글자 혼자는 안 됨");
        assert!(e.mode == Mode::Wait && !e.note.is_empty());
        e.press(0x13, hotkeys::CTRL, &mut t);
        assert_eq!((e.mode, hotkeys::combo_text(t.get(1)).as_str()), (Mode::List, "Ctrl+R"));
        // F9 는 MIDI 전면창이 씀: 물어보고, Esc 면 그대로
        e.press(ENTER, 0, &mut t);
        e.press(keys::F9, 0, &mut t);
        assert!(matches!(e.mode, Mode::Ask(..)));
        e.press(ESC, 0, &mut t);
        assert_eq!(hotkeys::combo_text(t.get(1)).as_str(), "Ctrl+R");
        e.press(ENTER, 0, &mut t);
        e.press(keys::F9, 0, &mut t);
        e.press(ENTER, 0, &mut t);
        assert_eq!((hotkeys::combo_text(t.get(1)).as_str(), t.get(28).code), ("F9", 0));
        // 비우기, 모두 처음 값
        e.press(0xD3, 0, &mut t);
        assert_eq!(t.get(1).code, 0);
        e.press(F5, 0, &mut t);
        assert_eq!(t, Hotkeys::default());
        // 메뉴 키(첫 줄)는 못 비움
        e.press(0xC7, 0, &mut t);
        e.press(0xD3, 0, &mut t);
        assert_eq!(t, Hotkeys::default());
        assert!(e.press(ESC, 0, &mut t));
    }

    /// 메뉴의 F10 은 가져올 수 없다
    #[test]
    fn menu_key_is_safe() {
        let (mut e, mut t) = (KeyEdit::new(), Hotkeys::default());
        for (k, m) in [(DOWN, 0), (ENTER, 0), (keys::F10, 0), (ENTER, 0)] {
            e.press(k, m, &mut t);
        }
        assert_eq!(t, Hotkeys::default());
        assert!(e.note.contains("메뉴"));
    }
}
