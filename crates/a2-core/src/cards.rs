// made in Kim.T.W. 수정일 : 2026-12-27
//! 꽂는 카드들의 장치와 펌웨어: 마우스, 프린터, Super Serial, 시계, 메모리(Saturn·RamWorks), Z80.
//! 펌웨어는 모두 X86APPLEII 가 쓴 짧은 것이고 Apple 이나 카드 회사의 코드가 아니다.
//! 마우스·프린터·시계는 X86APPLEII 2.9.11 `src/apple2.c`·`src/hdd.c` 를 옮김 (마우스의 BASIC 쓰임새는 새로 씀).

use crate::addon::{Grappler, Midi, Sam};
use crate::mockingboard::Mockingboard;
use crate::uthernet::Uthernet;
use crate::slots::{Card, Slots};
use crate::state::{Reader, Writer};
use crate::videx::Videx;
use crate::z80::Z80;

/// `Cpu::irq` 의 비트
pub(crate) const IRQ_MB: u8 = 1;
pub(crate) const IRQ_MOUSE: u8 = 2;
pub(crate) const IRQ_MIDI: u8 = 4;

/// RamWorks 의 뱅크 수 (0 = 처음부터 있는 보조 64 KB)
pub(crate) const RW_BANKS: usize = 16;
const SATURN_BANKS: usize = 8;

/// 화면 구멍을 쓰는 마우스 펌웨어의 상태
#[derive(Clone, Copy, Default)]
pub(crate) struct Mouse {
    x: i32,
    y: i32,
    dx: i32,
    dy: i32,
    min: [i32; 2],
    max: [i32; 2],
    /// 비트 0 켬, 1 움직이면, 2 단추면, 3 수직 귀선마다 인터럽트
    mode: u8,
    status: u8,
    pub irq: u8,
    button: bool,
    last_button: bool,
    moved: bool,
    /// 부른 결과 (비트 0 → C)
    result: u8,
    /// `INPUT X,Y,B` 로 넘길 글과 넘긴 수
    text: [u8; 20],
    sent: u8,
}

impl Mouse {
    const STATE: usize = 9 * 4 + 12;

    pub fn reset(&mut self) {
        *self = Self { button: self.button, max: [1023; 2], ..Self::default() };
    }

    pub fn motion(&mut self, dx: i32, dy: i32, button: bool) {
        self.dx = self.dx.saturating_add(dx).clamp(-0x10000, 0x10000);
        self.dy = self.dy.saturating_add(dy).clamp(-0x10000, 0x10000);
        self.button = button;
    }

    /// 쌓인 움직임을 위치로 (경계 안)
    fn apply(&mut self) {
        self.moved |= self.dx != 0 || self.dy != 0;
        for (axis, (at, d)) in [(&mut self.x, &mut self.dx), (&mut self.y, &mut self.dy)].into_iter().enumerate() {
            *at = (*at + *d).min(self.max[axis]).max(self.min[axis]);
            *d = 0;
        }
    }

    /// 화면 구멍: X $0478+n/$0578+n, Y $04F8+n/$05F8+n, 상태 $0778+n, 방식 $07F8+n
    fn show(&self, ram: &mut [u8], slot: usize) {
        let ([xl, xh, ..], [yl, yh, ..]) = (self.x.to_le_bytes(), self.y.to_le_bytes());
        for (base, v) in [(0x478, xl), (0x578, xh), (0x4F8, yl), (0x5F8, yh), (0x778, self.status), (0x7F8, self.mode)] {
            ram[base + slot] = v;
        }
    }

    fn read(&mut self) -> u8 {
        self.apply();
        let bit = |on: bool, b: u8| if on { b } else { 0 };
        let status = bit(self.button, 0x80) | bit(self.last_button, 0x40) | bit(self.moved, 0x20) | self.status & 0x0E;
        (self.last_button, self.moved) = (self.button, false);
        // 인터럽트 비트는 읽으면 지운다
        self.status = status & 0xF1;
        status
    }

    /// 펌웨어 함수 `f` (`$Cn12+f` 의 차례). `a` 는 부른 쪽의 A
    fn call(&mut self, f: u8, a: u8, ram: &mut [u8], slot: usize) {
        let word = |ram: &[u8], n: usize| i32::from(i16::from_le_bytes([ram[0x478 + n], ram[0x578 + n]]));
        self.result = 0;
        match f {
            // SETMOUSE
            0 => {
                self.mode = a & 0x0F;
                if a & 1 == 0 {
                    self.irq = 0;
                }
            }
            // SERVEMOUSE: 이 카드의 인터럽트면 C = 0
            1 => {
                self.result = u8::from(self.irq == 0);
                if self.irq != 0 {
                    self.status = self.status & 0xF1 | self.irq;
                    self.irq = 0;
                }
            }
            // READMOUSE
            2 => {
                let status = self.read();
                self.show(ram, slot);
                ram[0x778 + slot] = status;
                return;
            }
            // CLEARMOUSE
            3 => (self.x, self.y, self.dx, self.dy) = (0, 0, 0, 0),
            // POSMOUSE: 구멍에 적힌 자리로
            4 => (self.x, self.y) = (word(ram, slot), word(ram, 0x80 + slot)),
            // CLAMPMOUSE: A = 0 은 X, 1 은 Y. 최소 $0478/$0578, 최대 $04F8/$05F8
            5 => {
                let axis = usize::from(a & 1);
                (self.min[axis], self.max[axis]) = (word(ram, 0), word(ram, 0x80));
                self.apply();
            }
            // HOMEMOUSE
            6 => (self.x, self.y) = (self.min[0], self.min[1]),
            // INITMOUSE
            _ => self.reset(),
        }
        self.show(ram, slot);
    }

    /// 수직 귀선마다: 고른 인터럽트를 올린다
    pub fn vbl(&mut self) {
        if self.mode & 1 != 0 {
            let moved = self.dx != 0 || self.dy != 0;
            self.irq |= self.mode & 8 | if moved { self.mode & 2 } else { 0 } | if self.button != self.last_button { self.mode & 4 } else { 0 };
        }
    }

    /// `PR#n` 뒤에 온 글자: Ctrl-A 켬, Ctrl-@ 끔
    fn basic_out(&mut self, c: u8) {
        match c & 0x7F {
            1 => {
                self.reset();
                self.mode = 1;
            }
            0 => self.mode = 0,
            _ => {}
        }
    }

    /// `IN#n` 의 다음 글자. 한 줄은 `+00123,+00045,+4` (단추: 1 누른 채, 2 막 눌림, 3 막 뗌, 4 뗀 채. 키가 눌렸으면 음수)
    fn basic_in(&mut self, key: bool) -> u8 {
        if self.text[usize::from(self.sent)] == 0 {
            let status = self.read();
            let button = [4, 3, 2, 1][usize::from(status >> 6)];
            self.text = [0; 20];
            let mut n = 0;
            let mut put = |c: u8| {
                self.text[n] = c;
                n += 1;
            };
            for v in [self.x, self.y] {
                put(if v < 0 { b'-' } else { b'+' });
                for div in [10000, 1000, 100, 10, 1] {
                    put(b'0' + (v.abs() / div % 10) as u8);
                }
                put(b',');
            }
            put(if key { b'-' } else { b'+' });
            put(b'0' + button);
            put(b'\r');
            self.sent = 0;
        }
        let c = self.text[usize::from(self.sent)];
        self.sent += 1;
        c | 0x80
    }

    fn write_state(&self, w: &mut Writer<'_>) {
        for v in [self.x, self.y, self.dx, self.dy, self.min[0], self.min[1], self.max[0], self.max[1], 0] {
            w.u32(v as u32);
        }
        w.bytes(&[self.mode, self.status, self.irq, self.result, u8::from(self.button), u8::from(self.last_button), u8::from(self.moved), 0, 0, 0, 0, 0]);
    }

    fn read_state(&mut self, r: &mut Reader<'_>) {
        self.reset();
        let ([x0, y0], [x1, y1]) = (&mut self.min, &mut self.max);
        for v in [&mut self.x, &mut self.y, &mut self.dx, &mut self.dy, x0, y0, x1, y1, &mut 0] {
            *v = (r.u32() as i32).clamp(-0x10000, 0x10000);
        }
        (self.mode, self.status, self.irq, self.result) = (r.u8() & 15, r.u8(), r.u8() & 14, r.u8() & 1);
        (self.button, self.last_button, self.moved) = (r.flag(), r.flag(), r.flag());
        self.button = false;
        r.bytes(&mut [0; 5]);
    }
}

/// 카드가 내보낸 글자를 바깥(USB 파일)으로 넘기는 통. 차면 버린다 (한 프레임에 이만큼 보낼 수 없다)
pub(crate) struct Out {
    buf: [u8; 4096],
    n: usize,
}

impl Out {
    const fn new() -> Self {
        Self { buf: [0; 4096], n: 0 }
    }

    pub fn put(&mut self, v: u8) {
        if let Some(b) = self.buf.get_mut(self.n) {
            *b = v;
            self.n += 1;
        }
    }

    pub fn take(&mut self, out: &mut [u8]) -> usize {
        let n = self.n.min(out.len());
        out[..n].copy_from_slice(&self.buf[..n]);
        self.buf.copy_within(n..self.n, 0);
        self.n -= n;
        n
    }
}

pub(crate) struct Cards {
    /// 슬롯마다의 펌웨어 (디스크 카드들은 따로)
    pub rom: [[u8; 256]; 8],
    /// 슬롯 번호가 낮은 것부터
    pub mb: [Mockingboard; 3],
    pub vx: Videx,
    pub sam: Sam,
    pub grappler: Grappler,
    pub midi: Midi,
    pub net: Uthernet,
    pub mouse: Mouse,
    /// 프린터, 직렬
    pub out: [Out; 2],
    /// Super Serial 의 6551: 명령, 제어
    acia: [u8; 2],
    /// 해, 달, 날, 시, 분, 초
    pub time: [i32; 6],
    pub z80: Z80,
    /// Z80 이 버스를 쥐고 있음
    pub z80_on: bool,
    /// Saturn 의 지금 뱅크 (0 = 본래의 Language Card 자리)와 나머지 16 KB 일곱 개
    pub sat_bank: u8,
    pub sat: [u8; (SATURN_BANKS - 1) * 0x4000],
    /// RamWorks 의 지금 뱅크와 나머지 64 KB 열다섯 개
    pub rw_bank: u8,
    pub rw: [u8; (RW_BANKS - 1) * 0x10000],
}

impl Cards {
    pub fn new() -> Self {
        Self {
            rom: [[0; 256]; 8],
            mb: [Mockingboard::new(), Mockingboard::new(), Mockingboard::new()],
            vx: Videx::new(),
            sam: Sam::new(),
            grappler: Grappler::default(),
            midi: Midi::new(),
            net: Uthernet::new(),
            mouse: Mouse { x: 0, y: 0, dx: 0, dy: 0, min: [0; 2], max: [1023; 2], mode: 0, status: 0, irq: 0, button: false, last_button: false, moved: false, result: 0, text: [0; 20], sent: 0 },
            out: [Out::new(), Out::new()],
            acia: [0; 2],
            time: [2026, 1, 1, 0, 0, 0],
            z80: Z80::new(),
            z80_on: false,
            sat_bank: 0,
            sat: [0; (SATURN_BANKS - 1) * 0x4000],
            rw_bank: 0,
            rw: [0; (RW_BANKS - 1) * 0x10000],
        }
    }

    /// 꽂힌 카드의 펌웨어를 만든다
    pub fn build(&mut self, slots: &Slots) {
        // 사운드 판의 종류는 꽂을 때 정한다: 상태 저장의 크기가 여기에 달렸다
        let kinds = slots.card.iter().filter(|&&c| matches!(c, Card::Mockingboard | Card::Phasor));
        for (m, &kind) in self.mb.iter_mut().zip(kinds) {
            m.set_phasor(kind == Card::Phasor);
        }
        for (n, rom) in self.rom.iter_mut().enumerate() {
            *rom = match slots.card[n] {
                Card::Mouse => mouse_rom(n as u8),
                Card::Printer | Card::Grappler => printer_rom(n as u8),
                Card::SuperSerial => serial_rom(n as u8),
                Card::Clock => clock_rom(n as u8),
                _ => [0; 256],
            };
        }
    }

    /// 리셋 선. `cold` 면 전원까지
    pub fn reset(&mut self, now: u64, cold: bool) {
        self.mb.iter_mut().for_each(|m| m.reset(now));
        self.vx.reset(cold);
        self.sam.reset();
        self.grappler = Grappler::default();
        self.midi.reset();
        self.net.reset();
        self.mouse.reset();
        (self.acia, self.rw_bank, self.z80_on) = ([0; 2], 0, false);
        self.z80.reset();
        if cold {
            self.sat_bank = 0;
            self.sat.fill(0);
            self.rw.fill(0);
        }
    }

    /// 마우스 `$C0n0~7` = 함수, `8` = 결과, `9` = BASIC 의 글자
    pub fn mouse_io(&mut self, n: u8, write: bool, v: u8, ram: &mut [u8], slot: usize, key: bool) -> Option<u8> {
        match (n, write) {
            (0..8, true) => self.mouse.call(n, v, ram, slot),
            (8, false) => return Some(self.mouse.result),
            (9, true) => self.mouse.basic_out(v),
            (9, false) => return Some(self.mouse.basic_in(key)),
            _ => return None,
        }
        Some(0)
    }

    /// Super Serial `$C0n1·2` = 스위치, `8~B` = 6551. 받는 글자는 없다
    pub fn serial_io(&mut self, n: u8, write: bool, v: u8) -> Option<u8> {
        Some(match (n, write) {
            // 9600 bps, 프린터 방식 / 8비트
            (1, false) => 0xE1,
            (2, false) => 0x1D,
            (8, true) => {
                self.out[1].put(v);
                0
            }
            (8, false) => 0,
            // 쓰면 프로그램 리셋. 보낼 자리는 늘 비어 있다
            (9, true) => {
                self.acia[0] &= 0xE0;
                0
            }
            (9, false) => 0x10,
            (10 | 11, true) => {
                self.acia[usize::from(n & 1)] = v;
                0
            }
            (10 | 11, false) => self.acia[usize::from(n & 1)],
            _ => return None,
        })
    }

    /// 시계 카드: `$0200` 에 `MM,WW,DD,HH,MM,SS` + CR (비트 7 켬, WW = 요일, 0 이 일요일)
    pub fn clock_read(&self, ram: &mut [u8]) {
        let [year, month, day, h, m, s] = self.time;
        // 3월을 첫 달로 센 날수의 나머지
        let y = year - i32::from(month < 3);
        let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * ((month + 9) % 12) + 2) / 5 + day;
        for (i, v) in [month, (days + 2) % 7, day, h, m, s].into_iter().enumerate() {
            let v = v.clamp(0, 99) as u8;
            ram[0x200 + i * 3..][..3].copy_from_slice(&[0xB0 + v / 10, 0xB0 + v % 10, if i < 5 { 0xAC } else { 0x8D }]);
        }
    }

    /// 상태 파일에 들어가는 크기 (꽂힌 카드만)
    pub fn state_size(slots: &Slots) -> usize {
        let on = |c: Card, n: usize| if slots.has(c) { n } else { 0 };
        on(Card::Saturn, 1 + (SATURN_BANKS - 1) * 0x4000) + on(Card::RamWorks, 1 + (RW_BANKS - 1) * 0x10000) + slots.sound_boards() * Mockingboard::STATE + slots.count(Card::Phasor) * Mockingboard::PHASOR_STATE + on(Card::Videx, Videx::STATE) + on(Card::Mouse, Mouse::STATE) + on(Card::SuperSerial, 2) + on(Card::Z80, 1 + Z80::STATE) + on(Card::Midi, Midi::STATE)
    }

    pub fn write_state(&self, slots: &Slots, w: &mut Writer<'_>) {
        if slots.has(Card::Saturn) {
            w.u8(self.sat_bank);
            w.bytes(&self.sat);
        }
        if slots.has(Card::RamWorks) {
            w.u8(self.rw_bank);
            w.bytes(&self.rw);
        }
        self.mb.iter().take(slots.sound_boards()).for_each(|m| m.write_state(w));
        if slots.has(Card::Mouse) {
            self.mouse.write_state(w);
        }
        if slots.has(Card::SuperSerial) {
            w.bytes(&self.acia);
        }
        if slots.has(Card::Z80) {
            w.flag(self.z80_on);
            self.z80.write_state(w);
        }
        if slots.has(Card::Videx) {
            self.vx.write_state(w);
        }
        // 뒤에 더한 칸 (옛 상태 파일에는 없다)
        if slots.has(Card::Midi) {
            self.midi.write_state(w);
        }
    }

    pub fn read_state(&mut self, slots: &Slots, r: &mut Reader<'_>, now: u64) {
        self.reset(now, false);
        if slots.has(Card::Saturn) {
            self.sat_bank = r.u8() & 7;
            r.bytes(&mut self.sat);
        }
        if slots.has(Card::RamWorks) {
            self.rw_bank = r.u8();
            r.bytes(&mut self.rw);
        }
        // 판의 종류를 슬롯 순서대로 (Phasor 는 더 읽는다)
        let kinds = slots.card.iter().filter(|&&c| matches!(c, Card::Mockingboard | Card::Phasor));
        for (m, &kind) in self.mb.iter_mut().zip(kinds) {
            m.set_phasor(kind == Card::Phasor);
            m.read_state(r, now);
        }
        if slots.has(Card::Mouse) {
            self.mouse.read_state(r);
        }
        if slots.has(Card::SuperSerial) {
            r.bytes(&mut self.acia);
        }
        if slots.has(Card::Z80) {
            self.z80_on = r.flag();
            self.z80.read_state(r);
        }
        if slots.has(Card::Videx) {
            self.vx.read_state(r);
        }
        if slots.has(Card::Midi) && r.data.len() >= Midi::STATE {
            self.midi.read_state(r);
        }
    }
}

/// 가장 큰 카드 상태 (Saturn 과 RamWorks 는 함께 꽂히지 않는다)
pub(crate) const STATE_MAX: usize = 1 + (RW_BANKS - 1) * 0x10000 + 3 * Mockingboard::STATE + Mockingboard::PHASOR_STATE + Mouse::STATE + 2 + 1 + Z80::STATE + Videx::STATE + Midi::STATE;

// ───────── 펌웨어 ─────────

/// 글자를 주고받는 카드의 머리: 처음 불리면 `$36`·`$38` 의 입구를 `$Cn07`(내보내기)·`$Cn05`(들이기)로 바꾸고,
/// 그다음부터는 바로 `body` 로 간다 (C = 1 이면 들이기). `$Cn0B`=01, `$Cn0C`=`kind` 는 Pascal 1.1 식별 바이트
fn char_card(slot: u8, kind: u8, first: u8, body: u8, code: &[u8]) -> [u8; 256] {
    let cn = 0xC0 + slot;
    let mut r = [0; 256];
    #[rustfmt::skip]
    let head = [
        0x2C, 0xFF, cn,               // BIT $CnFF (= $40 이라 V = 1)
        0x70, first - 0x05,           // BVS 처음
        0x38, 0x90,                   // $05 SEC, 다음 바이트를 건너뜀
        0x18, 0xB8,                   // $07 CLC / CLV
        0x50, body - 0x0B,            // BVC body
        0x01, kind,
    ];
    r[..head.len()].copy_from_slice(&head);
    r[0xFF] = 0x40;
    #[rustfmt::skip]
    let init = [
        0x48,                         // PHA
        0xA5, 0x39, 0xC9, cn,         // KSW 가 이 카드의 $Cn00 이면 들이기
        0xD0, 0x0C,
        0xA5, 0x38, 0xD0, 0x08,
        0xA9, 0x05, 0x85, 0x38,
        0x68, 0x38, 0xB0, body.wrapping_sub(first + 19),
        0xA9, 0x07, 0x85, 0x36,
        0x68, 0x18, 0x90, body.wrapping_sub(first + 27),
    ];
    r[usize::from(first)..][..init.len()].copy_from_slice(&init);
    r[usize::from(body)..][..code.len()].copy_from_slice(code);
    r
}

fn serial_rom(slot: u8) -> [u8; 256] {
    let io = 0x80 + (slot << 4);
    #[rustfmt::skip]
    let mut r = char_card(slot, 0x31, 0x11, 0x30, &[
        0xB0, 0x06,                   // BCS 들이기
        0x8D, io + 8, 0xC0,           // STA 자료
        0x4C, 0xF0, 0xFD,             // JMP COUT1 (화면에도)
        0x48,                         // 들이기: 받은 글자가 있으면 그것, 없으면 키보드
        0xAD, io + 9, 0xC0, 0x29, 0x08,
        0xF0, 0x09,
        0x68, 0x91, 0x28,             // 커서 자리의 글자를 되돌림
        0xAD, io + 8, 0xC0, 0x09, 0x80, 0x60,
        0x68, 0x4C, 0x1B, 0xFD,       // JMP KEYIN
    ]);
    // Pascal 1.1 입구: 처음, 읽기, 쓰기, 상태
    #[rustfmt::skip]
    let pascal = [
        0xA2, 0x00, 0x60,                               // $60 LDX #0, RTS
        0xAD, io + 8, 0xC0, 0xA2, 0x00, 0x60,           // $63
        0x8D, io + 8, 0xC0, 0xA2, 0x00, 0x60,           // $69
        0xA2, 0x00, 0x4A, 0xB0, 0x02, 0x38, 0x60, 0x18, 0x60, // $6F 보낼 수 있음 = C, 받은 것은 없음
    ];
    r[0x60..0x60 + pascal.len()].copy_from_slice(&pascal);
    r[0x0D..0x11].copy_from_slice(&[0x60, 0x63, 0x69, 0x6F]);
    r
}

fn mouse_rom(slot: u8) -> [u8; 256] {
    let io = 0x80 + (slot << 4);
    #[rustfmt::skip]
    let mut r = char_card(slot, 0x20, 0x1A, 0x80, &[
        0xB0, 0x04,                   // BCS 들이기
        0x8D, io + 9, 0xC0, 0x60,
        0x91, 0x28,                   // 커서 자리의 글자를 되돌림
        0xAD, io + 9, 0xC0, 0x60,
    ]);
    // Pascal 입구 넷은 오류로 답한다
    r[0x0D..0x11].copy_from_slice(&[0xA0; 4]);
    r[0xA0..0xA4].copy_from_slice(&[0xA2, 0x03, 0x38, 0x60]);
    r[0xFB] = 0xD6;
    // 함수 여덟 개: STA $C0n0+f, LDA $C0n8, LSR (결과 → C), RTS
    for f in 0..8 {
        let at = 0x40 + f * 8;
        r[0x12 + f] = at as u8;
        r[at..at + 8].copy_from_slice(&[0x8D, io + f as u8, 0xC0, 0xAD, io + 8, 0xC0, 0x4A, 0x60]);
    }
    r
}

fn printer_rom(slot: u8) -> [u8; 256] {
    let mut r = [0; 256];
    r[..6].copy_from_slice(&[0x8D, 0x80 + (slot << 4), 0xC0, 0x4C, 0xF0, 0xFD]); // STA $C0n0, JMP COUT1
    r
}

/// ProDOS 의 ThunderClock 드라이버가 찾는 서명($Cn00/02/04/06 = 08 28 58 70)과 입구 `$Cn08` 읽기, `$Cn0B` 방식
fn clock_rom(slot: u8) -> [u8; 256] {
    let cn = 0xC0 + slot;
    let mut r = [0; 256];
    r[..15].copy_from_slice(&[0x08, 0x78, 0x28, 0x2C, 0x58, 0xFF, 0x70, 0x06, 0x4C, 0x10, cn, 0x4C, 0x20, cn, 0x60]);
    r[0x10..0x14].copy_from_slice(&[0x8D, 0x80 + (slot << 4), 0xC0, 0x60]);
    r[0x20] = 0x60;
    r
}
