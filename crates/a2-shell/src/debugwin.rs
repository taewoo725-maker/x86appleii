// made in Kim.T.W. 수정일 : 2026-12-29
//! 도움말 ▸ 디버거: Apple 을 멈춰 놓고 레지스터·명령·메모리·스택을 본다. 6502·65C02 기종만.

use a2_core::disasm;
use a2_core::machine::Machine;

use crate::gfx::Canvas;
use crate::menu::{ACC, Draw, FAINT, LINE, MUTED, PANEL, Scale, TEXT};
use crate::textbuf::Buf;
use crate::uifont::{Face, Fonts};

const CODE: usize = 14;
const MEM: usize = 8;

/// 창이 앱에 시키는 일
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    /// 창 안에서만 바뀜
    Stay,
    Close,
    Step,
    /// `JSR` 이면 돌아올 때까지
    Over,
    Frame,
    RunTo(u16),
}

#[derive(Clone, Copy, Default)]
struct Row {
    at: u16,
    bytes: [u8; 3],
    len: u16,
    text: Option<disasm::Line>,
}

pub struct DebugWin {
    open: bool,
    mem: u16,
    /// 주소를 치는 중: (실행할 주소인가, 값, 자릿수)
    entry: Option<(bool, u16, u8)>,
    said: &'static str,
    regs: (u16, u8, u8, u8, u8, u8),
    code: [Row; CODE],
    data: [[Option<u8>; 8]; MEM],
    stack: [u8; 8],
}

impl Default for DebugWin {
    fn default() -> Self {
        Self::new()
    }
}

impl DebugWin {
    pub fn new() -> Self {
        Self { open: false, mem: 0, entry: None, said: "", regs: Default::default(), code: [Row::default(); CODE], data: [[None; 8]; MEM], stack: [0; 8] }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self, apple: &mut Machine) {
        (self.open, self.entry, self.said) = (true, None, "");
        self.look(apple);
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn say(&mut self, s: &'static str) {
        self.said = s;
    }

    /// 지금 명령이 `JSR` 이면 그 다음 주소
    pub fn after_call(&self) -> Option<u16> {
        (self.code[0].bytes[0] == 0x20).then(|| self.code[0].at.wrapping_add(3))
    }

    /// 기계의 지금 상태를 읽어 둔다
    pub fn look(&mut self, apple: &mut Machine) {
        let c = &apple.cpu;
        self.regs = (c.pc, c.a, c.x, c.y, c.s, c.p);
        let cmos = apple.cpu.model == a2_core::cpu::Model::Cmos65C02;
        let mut at = self.regs.0;
        for row in &mut self.code {
            let read: [Option<u8>; 3] = core::array::from_fn(|i| apple.debug_read(at.wrapping_add(i as u16)));
            let bytes = read.map(|b| b.unwrap_or(0));
            let text = read[0].map(|_| disasm::line(at, bytes, cmos));
            let len = text.map_or(1, |t| t.len);
            *row = Row { at, bytes, len, text };
            at = at.wrapping_add(len);
        }
        for (n, row) in self.data.iter_mut().enumerate() {
            let from = self.mem.wrapping_add(n as u16 * 8);
            *row = core::array::from_fn(|i| apple.debug_read(from.wrapping_add(i as u16)));
        }
        let s = self.regs.4;
        self.stack = core::array::from_fn(|i| apple.debug_read(0x100 + u16::from(s.wrapping_add(1 + i as u8))).unwrap_or(0));
    }

    pub fn key(&mut self, a: u8, apple: &mut Machine) -> Cmd {
        self.said = "";
        if let Some((run, v, n)) = self.entry {
            match (a, (a as char).to_digit(16)) {
                (_, Some(d)) if n < 4 => self.entry = Some((run, v << 4 | d as u16, n + 1)),
                (0x08, _) if n > 0 => self.entry = Some((run, v >> 4, n - 1)),
                (b'\r', _) if n > 0 => {
                    self.entry = None;
                    if run {
                        return Cmd::RunTo(v);
                    }
                    self.mem = v;
                    self.look(apple);
                }
                (0x1B, _) => self.entry = None,
                _ => {}
            }
            return Cmd::Stay;
        }
        match a.to_ascii_uppercase() {
            b'S' | b' ' => return Cmd::Step,
            b'N' => return Cmd::Over,
            b'F' => return Cmd::Frame,
            b'G' | 0x1B => return Cmd::Close,
            b'R' => self.entry = Some((true, 0, 0)),
            b'M' => self.entry = Some((false, 0, 0)),
            0x0B | 0x0A => {
                self.mem = if a == 0x0B { self.mem.wrapping_sub(8) } else { self.mem.wrapping_add(8) };
                self.look(apple);
            }
            _ => {}
        }
        Cmd::Stay
    }

    pub fn draw(&self, c: &mut Canvas<'_>, f: &Fonts<'_>) {
        let k = Scale::of(c.w, c.h);
        let mut d = Draw { c, f, k };
        let (w, h) = (d.p(760), d.p(520));
        let (x, y) = (d.c.w.saturating_sub(w) / 2, d.c.h.saturating_sub(h) / 2);
        let t = d.line();
        d.c.boxed(x, y, w, h, d.p(16), t, LINE, PANEL);
        let rh = d.p(24);
        let (pc, a, xr, yr, s, p) = self.regs;
        d.text(Face::Bold, x + d.p(22), y + d.p(12), d.p(30), "디버거", 17, ACC, w / 4);
        let head = Buf::<64>::of(format_args!("PC {pc:04X}   A {a:02X}   X {xr:02X}   Y {yr:02X}   S {s:02X}   P {p:02X}"));
        d.text(Face::Semi, x + d.p(120), y + d.p(12), d.p(30), head.as_str(), 15, TEXT, w);
        let mut flags = [b'.'; 8];
        for (i, ch) in flags.iter_mut().enumerate() {
            if p & (0x80 >> i) != 0 {
                *ch = b"NV-BDIZC"[i];
            }
        }
        d.text(Face::Semi, x + w - d.p(120), y + d.p(12), d.p(30), core::str::from_utf8(&flags).unwrap_or(""), 15, ACC, d.p(100));
        d.c.rect(x + d.p(16), y + d.p(48), w - d.p(32), t, LINE);

        let top = y + d.p(58);
        for (i, row) in self.code.iter().enumerate() {
            let ry = top + i * rh;
            if i == 0 {
                d.c.rrect(x + d.p(14), ry, d.p(320), rh, d.p(5), 0x2C_6E_3E);
            }
            let fg = if i == 0 { TEXT } else { MUTED };
            let at = Buf::<8>::of(format_args!("{:04X}", row.at));
            d.text(Face::Regular, x + d.p(22), ry, rh, at.as_str(), 14, fg, d.p(50));
            let mut hex = Buf::<12>::default();
            let _ = core::fmt::Write::write_fmt(&mut hex, format_args!("{:02X}", row.bytes[0]));
            for b in &row.bytes[1..usize::from(row.len)] {
                let _ = core::fmt::Write::write_fmt(&mut hex, format_args!(" {b:02X}"));
            }
            match row.text {
                Some(line) => {
                    d.text(Face::Regular, x + d.p(82), ry, rh, hex.as_str(), 13, FAINT, d.p(90));
                    d.text(Face::Semi, x + d.p(180), ry, rh, line.text(), 14, fg, d.p(150));
                }
                None => {
                    d.text(Face::Regular, x + d.p(82), ry, rh, "(카드 ROM·I/O 는 안 읽음)", 12, FAINT, d.p(240));
                }
            }
        }

        let mx = x + d.p(356);
        d.text(Face::Semi, mx, top, rh, "메모리", 13, ACC, d.p(100));
        for (n, row) in self.data.iter().enumerate() {
            let ry = top + (n + 1) * rh;
            let at = Buf::<8>::of(format_args!("{:04X}", self.mem.wrapping_add(n as u16 * 8)));
            d.text(Face::Regular, mx, ry, rh, at.as_str(), 14, MUTED, d.p(50));
            for (i, b) in row.iter().enumerate() {
                let v = b.map_or(Buf::<4>::of(format_args!("--")), |b| Buf::of(format_args!("{b:02X}")));
                d.text(Face::Regular, mx + d.p(56 + i * 30), ry, rh, v.as_str(), 14, TEXT, d.p(28));
                let ch = b.map(|b| b & 0x7F).filter(|b| (0x20..0x7F).contains(b)).unwrap_or(b'.');
                let ch = [ch];
                d.text(Face::Regular, mx + d.p(304 + i * 10), ry, rh, core::str::from_utf8(&ch).unwrap_or("."), 13, MUTED, d.p(12));
            }
        }
        let sy = top + (MEM + 2) * rh;
        d.text(Face::Semi, mx, sy, rh, "스택 (위부터)", 13, ACC, d.p(160));
        for (i, b) in self.stack.iter().enumerate() {
            let v = Buf::<4>::of(format_args!("{b:02X}"));
            d.text(Face::Regular, mx + d.p(56 + i * 30), sy + rh, rh, v.as_str(), 14, TEXT, d.p(28));
        }

        let foot = y + h - d.p(38);
        match self.entry {
            Some((run, v, n)) => {
                let what = if run { "실행할 주소" } else { "메모리 주소" };
                let mut text = Buf::<48>::of(format_args!("{what}: $"));
                if n > 0 {
                    let _ = core::fmt::Write::write_fmt(&mut text, format_args!("{v:0w$X}", w = usize::from(n)));
                }
                d.text(Face::Semi, x + d.p(22), foot, d.p(26), text.as_str(), 14, ACC, w);
            }
            None => {
                let foot_text = if self.said.is_empty() { "S 한 명령 · N 건너뛰기 · F 한 화면 · R 주소까지 · M 메모리 · ↑↓ · G Esc 계속" } else { self.said };
                d.text(Face::Regular, x + d.p(22), foot, d.p(26), foot_text, 12, if self.said.is_empty() { FAINT } else { ACC }, w - d.p(44));
            }
        }
    }
}
