// made in Kim.T.W. 수정일 : 2026-12-26
//! NMOS 6502 / 65C02 코어, 버스 사이클 단위. X86APPLEII 2.9.11 `src/cpu6502.c` 를 옮김.
//!
//! 명령이 쓰는 모든 사이클(더미 읽기·쓰기 포함)이 [`Bus`] 의 `read`/`write` 한 번이고 `cycles` 가 1 늘어난다.
//! 그래서 소프트 스위치가 더미 접근에 반응하는 것과 디스크·스피커 타이밍이 실제 기계와 같다.
//! 더미 접근 주소는 실제 칩과 같다:
//!   NMOS  인덱스 페이지 넘김 = (base 상위) | (ea 하위), 읽고-고쳐-쓰기 = 읽기 → 옛 값 쓰기 → 새 값 쓰기
//!   65C02 인덱스 페이지 넘김 = 마지막 오퍼랜드 바이트, 읽고-고쳐-쓰기 = 읽기 → 다시 읽기 → 쓰기,
//!         10진 ADC/SBC 는 한 사이클 더
//! 65C02 는 Apple IIe Enhanced 의 Rockwell 비트 명령 없는 판이다 (BBR/BBS/RMB/SMB, WAI/STP = NOP).

pub const C: u8 = 0x01;
pub const Z: u8 = 0x02;
pub const I: u8 = 0x04;
pub const D: u8 = 0x08;
pub const B: u8 = 0x10;
pub const U: u8 = 0x20;
pub const V: u8 = 0x40;
pub const N: u8 = 0x80;

/// CPU 가 보는 메모리와 장치
pub trait Bus {
    fn read(&mut self, addr: u16) -> u8;
    fn write(&mut self, addr: u16, v: u8);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Model {
    #[default]
    Nmos6502,
    Cmos65C02,
}

#[derive(Clone, Debug)]
pub struct Cpu {
    pub pc: u16,
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub s: u8,
    pub p: u8,
    pub model: Model,
    /// NMOS JAM(KIL) 명령으로 멈춤
    pub jammed: bool,
    /// IRQ 선 (장치들이 비트로 올림, 0 이 아니면 요청)
    pub irq: u8,
    /// NMI 요청 (에지: 다음 명령 앞에서 처리하고 내린다)
    pub nmi: bool,
    /// 누적 사이클 = 버스 접근 수
    pub cycles: u64,
}

/// 읽고-고쳐-쓰기 연산
#[derive(Clone, Copy)]
enum Rmw {
    Asl,
    Rol,
    Lsr,
    Ror,
    Dec,
    Inc,
    Tsb,
    Trb,
    // NMOS 비공식 조합
    Slo,
    Rla,
    Sre,
    Rra,
    Dcp,
    Isc,
}

fn word(lo: u8, hi: u8) -> u16 {
    u16::from_le_bytes([lo, hi])
}

impl Cpu {
    pub const fn new(model: Model) -> Self {
        Self { pc: 0, a: 0, x: 0, y: 0, s: 0xFD, p: U | I, model, jammed: false, irq: 0, nmi: false, cycles: 0 }
    }

    fn cmos(&self) -> bool {
        self.model == Model::Cmos65C02
    }

    // ───── 버스 ─────

    #[inline]
    fn rd<M: Bus>(&mut self, m: &mut M, a: u16) -> u8 {
        self.cycles += 1;
        m.read(a)
    }

    #[inline]
    fn wr<M: Bus>(&mut self, m: &mut M, a: u16, v: u8) {
        self.cycles += 1;
        m.write(a, v);
    }

    /// PC 자리 바이트를 읽고 PC 를 올림
    #[inline]
    fn fetch<M: Bus>(&mut self, m: &mut M) -> u8 {
        let v = self.rd(m, self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    /// 쓰지 않는 PC 자리 읽기 (1바이트 명령의 둘째 사이클)
    #[inline]
    fn idle<M: Bus>(&mut self, m: &mut M) {
        self.rd(m, self.pc);
    }

    fn push<M: Bus>(&mut self, m: &mut M, v: u8) {
        self.wr(m, 0x100 | u16::from(self.s), v);
        self.s = self.s.wrapping_sub(1);
    }

    /// 스택 자리 읽기 (올리지 않음)
    fn peek_stack<M: Bus>(&mut self, m: &mut M) -> u8 {
        self.rd(m, 0x100 | u16::from(self.s))
    }

    fn pull<M: Bus>(&mut self, m: &mut M) -> u8 {
        self.s = self.s.wrapping_add(1);
        self.peek_stack(m)
    }

    fn read_word<M: Bus>(&mut self, m: &mut M, a: u16) -> u16 {
        let lo = self.rd(m, a);
        let hi = self.rd(m, a.wrapping_add(1));
        word(lo, hi)
    }

    /// 영 페이지 안에서 도는 두 바이트 주소
    fn zp_word<M: Bus>(&mut self, m: &mut M, z: u8) -> u16 {
        let lo = self.rd(m, u16::from(z));
        let hi = self.rd(m, u16::from(z.wrapping_add(1)));
        word(lo, hi)
    }

    // ───── 주소 지정 ─────

    fn am_imm(&mut self) -> u16 {
        let a = self.pc;
        self.pc = self.pc.wrapping_add(1);
        a
    }

    fn am_zp<M: Bus>(&mut self, m: &mut M) -> u16 {
        u16::from(self.fetch(m))
    }

    fn am_zpi<M: Bus>(&mut self, m: &mut M, i: u8) -> u16 {
        let b = self.fetch(m);
        self.rd(m, u16::from(b));
        u16::from(b.wrapping_add(i))
    }

    fn am_abs<M: Bus>(&mut self, m: &mut M) -> u16 {
        let lo = self.fetch(m);
        let hi = self.fetch(m);
        word(lo, hi)
    }

    /// 인덱스 더미: `always` 면 페이지를 안 넘어도 (쓰기·읽고-고쳐-쓰기)
    fn idx_dummy<M: Bus>(&mut self, m: &mut M, base: u16, ea: u16, always: bool) {
        if !always && (base ^ ea) & 0xFF00 == 0 {
            return;
        }
        let a = if self.cmos() { self.pc.wrapping_sub(1) } else { (base & 0xFF00) | (ea & 0xFF) };
        self.rd(m, a);
    }

    fn am_absi<M: Bus>(&mut self, m: &mut M, i: u8, always: bool) -> u16 {
        let base = self.am_abs(m);
        let ea = base.wrapping_add(u16::from(i));
        self.idx_dummy(m, base, ea, always);
        ea
    }

    fn am_indx<M: Bus>(&mut self, m: &mut M) -> u16 {
        let b = self.fetch(m);
        self.rd(m, u16::from(b));
        self.zp_word(m, b.wrapping_add(self.x))
    }

    fn am_indy<M: Bus>(&mut self, m: &mut M, always: bool) -> u16 {
        let b = self.fetch(m);
        let base = self.zp_word(m, b);
        let ea = base.wrapping_add(u16::from(self.y));
        self.idx_dummy(m, base, ea, always);
        ea
    }

    /// 65C02 `(zp)`
    fn am_zpind<M: Bus>(&mut self, m: &mut M) -> u16 {
        let b = self.fetch(m);
        self.zp_word(m, b)
    }

    /// `aaabbbcc` 의 `bbb` (cc = 01·11 공통 배치). `always` = 쓰기라서 인덱스 더미를 늘 읽음
    fn am_group<M: Bus>(&mut self, m: &mut M, bbb: u8, always: bool) -> u16 {
        match bbb {
            0 => self.am_indx(m),
            1 => self.am_zp(m),
            2 => self.am_imm(),
            3 => self.am_abs(m),
            4 => self.am_indy(m, always),
            5 => self.am_zpi(m, self.x),
            6 => self.am_absi(m, self.y, always),
            _ => self.am_absi(m, self.x, always),
        }
    }

    // ───── 연산 ─────

    fn setf(&mut self, f: u8, on: bool) {
        self.p = if on { self.p | f } else { self.p & !f };
    }

    fn nz(&mut self, v: u8) {
        self.p = (self.p & !(N | Z)) | (v & N) | if v == 0 { Z } else { 0 };
    }

    fn lda(&mut self, v: u8) {
        self.a = v;
        self.nz(v);
    }

    fn ldx(&mut self, v: u8) {
        self.x = v;
        self.nz(v);
    }

    fn ldy(&mut self, v: u8) {
        self.y = v;
        self.nz(v);
    }

    fn cmp(&mut self, r: u8, v: u8) {
        self.setf(C, r >= v);
        self.nz(r.wrapping_sub(v));
    }

    fn bit(&mut self, v: u8) {
        self.setf(Z, self.a & v == 0);
        self.p = (self.p & 0x3F) | (v & 0xC0);
    }

    /// 65C02 10진 ADC/SBC 의 덧붙는 사이클은 `extra` 를 읽는다 (NMOS 는 쓰지 않음)
    fn adc<M: Bus>(&mut self, m: &mut M, v: u8, extra: u16) {
        let (a, v, cin) = (u32::from(self.a), u32::from(v), u32::from(self.p & C));
        if self.p & D == 0 {
            let r = a + v + cin;
            self.setf(V, !(a ^ v) & (a ^ r) & 0x80 != 0);
            self.setf(C, r > 0xFF);
            self.lda(r as u8);
            return;
        }
        let mut lo = (a & 0x0F) + (v & 0x0F) + cin;
        if lo > 9 {
            lo += 6;
        }
        let mut hi = (a >> 4) + (v >> 4) + u32::from(lo > 0x0F);
        let bin = (a + v + cin) & 0xFF;
        self.setf(V, ((hi << 4) ^ a) & !(a ^ v) & 0x80 != 0);
        if !self.cmos() {
            self.setf(Z, bin == 0);
            self.setf(N, hi & 8 != 0);
        }
        if hi > 9 {
            hi += 6;
        }
        self.setf(C, hi > 15);
        self.a = ((hi << 4) | (lo & 0x0F)) as u8;
        if self.cmos() {
            self.nz(self.a);
            self.rd(m, extra);
        }
    }

    fn sbc<M: Bus>(&mut self, m: &mut M, v: u8, extra: u16) {
        let (a, v) = (i32::from(self.a), i32::from(v));
        let borrow = i32::from(self.p & C == 0);
        let r = a - v - borrow;
        let decimal = self.p & D != 0;
        self.setf(V, (a ^ v) & (a ^ r) & 0x80 != 0);
        self.setf(C, r >= 0);
        if !decimal {
            self.lda(r as u8);
            return;
        }
        let mut lo = (a & 0x0F) - (v & 0x0F) - borrow;
        if !self.cmos() {
            self.nz(r as u8);
            let mut hi = (a >> 4) - (v >> 4);
            if lo & 0x10 != 0 {
                lo -= 6;
                hi -= 1;
            }
            if hi & 0x10 != 0 {
                hi -= 6;
            }
            self.a = ((hi << 4) | (lo & 0x0F)) as u8;
        } else {
            let mut res = r;
            if res < 0 {
                res -= 0x60;
            }
            if lo < 0 {
                res -= 0x06;
            }
            self.a = res as u8;
            self.nz(self.a);
            self.rd(m, extra);
        }
    }

    fn asl(&mut self, v: u8) -> u8 {
        self.setf(C, v & 0x80 != 0);
        let r = v << 1;
        self.nz(r);
        r
    }

    fn lsr(&mut self, v: u8) -> u8 {
        self.setf(C, v & 1 != 0);
        let r = v >> 1;
        self.nz(r);
        r
    }

    fn rol(&mut self, v: u8) -> u8 {
        let ci = self.p & C;
        self.setf(C, v & 0x80 != 0);
        let r = (v << 1) | ci;
        self.nz(r);
        r
    }

    fn ror(&mut self, v: u8) -> u8 {
        let ci = self.p & C;
        self.setf(C, v & 1 != 0);
        let r = (v >> 1) | (ci << 7);
        self.nz(r);
        r
    }

    /// 읽고-고쳐-쓰기의 값 바꾸기. `ea` 는 RRA·ISC 의 덧셈·뺄셈에 넘긴다
    fn modify<M: Bus>(&mut self, m: &mut M, op: Rmw, v: u8, ea: u16) -> u8 {
        match op {
            Rmw::Asl => self.asl(v),
            Rmw::Rol => self.rol(v),
            Rmw::Lsr => self.lsr(v),
            Rmw::Ror => self.ror(v),
            Rmw::Dec | Rmw::Inc => {
                let r = if matches!(op, Rmw::Inc) { v.wrapping_add(1) } else { v.wrapping_sub(1) };
                self.nz(r);
                r
            }
            Rmw::Tsb => {
                self.setf(Z, self.a & v == 0);
                v | self.a
            }
            Rmw::Trb => {
                self.setf(Z, self.a & v == 0);
                v & !self.a
            }
            Rmw::Slo => {
                let r = self.asl(v);
                self.lda(self.a | r);
                r
            }
            Rmw::Rla => {
                let r = self.rol(v);
                self.lda(self.a & r);
                r
            }
            Rmw::Sre => {
                let r = self.lsr(v);
                self.lda(self.a ^ r);
                r
            }
            Rmw::Rra => {
                let r = self.ror(v);
                self.adc(m, r, ea);
                r
            }
            Rmw::Dcp => {
                let r = v.wrapping_sub(1);
                self.cmp(self.a, r);
                r
            }
            Rmw::Isc => {
                let r = v.wrapping_add(1);
                self.sbc(m, r, ea);
                r
            }
        }
    }

    fn rmw<M: Bus>(&mut self, m: &mut M, ea: u16, op: Rmw) {
        let v = self.rd(m, ea);
        if self.cmos() {
            self.rd(m, ea);
        } else {
            self.wr(m, ea, v);
        }
        let r = self.modify(m, op, v, ea);
        self.wr(m, ea, r);
    }

    fn branch<M: Bus>(&mut self, m: &mut M, cond: bool) {
        let off = self.fetch(m) as i8;
        if !cond {
            return;
        }
        self.idle(m);
        let np = self.pc.wrapping_add_signed(i16::from(off));
        if (np ^ self.pc) & 0xFF00 != 0 {
            self.rd(m, (self.pc & 0xFF00) | (np & 0xFF));
        }
        self.pc = np;
    }

    fn interrupt<M: Bus>(&mut self, m: &mut M, vec: u16, brk: bool) {
        if brk {
            self.fetch(m);
        } else {
            self.idle(m);
            self.idle(m);
        }
        let [lo, hi] = self.pc.to_le_bytes();
        self.push(m, hi);
        self.push(m, lo);
        self.push(m, if brk { self.p | B | U } else { (self.p & !B) | U });
        self.p |= I;
        if self.cmos() {
            self.p &= !D;
        }
        self.pc = self.read_word(m, vec);
    }

    /// NMOS SHA/SHX/SHY/TAS: 값 = reg & (상위 + 1), 페이지를 넘으면 상위 주소가 그 값이 된다
    fn sh_store<M: Bus>(&mut self, m: &mut M, base: u16, idx: u8, reg: u8) {
        let mut ea = base.wrapping_add(u16::from(idx));
        self.rd(m, (base & 0xFF00) | (ea & 0xFF));
        let v = reg & ((base >> 8) as u8).wrapping_add(1);
        if (base ^ ea) & 0xFF00 != 0 {
            ea = (u16::from(v) << 8) | (ea & 0xFF);
        }
        self.wr(m, ea, v);
    }

    /// RESET: 7 사이클, $FFFC 벡터
    pub fn reset<M: Bus>(&mut self, m: &mut M) {
        self.idle(m);
        self.idle(m);
        // 쓰기 대신 읽기 3번 (스택 포인터만 줄어듦)
        for _ in 0..3 {
            self.peek_stack(m);
            self.s = self.s.wrapping_sub(1);
        }
        self.p |= I | U;
        if self.cmos() {
            self.p &= !D;
        }
        self.pc = self.read_word(m, 0xFFFC);
        self.jammed = false;
    }

    /// 명령 하나 (먼저 NMI/IRQ 확인). 쓴 사이클 수
    pub fn step<M: Bus>(&mut self, m: &mut M) -> u32 {
        let start = self.cycles;
        if self.nmi {
            self.nmi = false;
            self.interrupt(m, 0xFFFA, false);
        } else if self.irq != 0 && self.p & I == 0 {
            self.interrupt(m, 0xFFFE, false);
        } else if self.jammed {
            self.idle(m);
        } else {
            let op = self.fetch(m);
            if !self.common(m, op) {
                if self.cmos() {
                    self.cmos_op(m, op);
                } else {
                    self.nmos_op(m, op);
                }
            }
        }
        (self.cycles - start) as u32
    }

    /// `cycles` 가 `until` 이상이 될 때까지
    pub fn run<M: Bus>(&mut self, m: &mut M, until: u64) {
        while self.cycles < until {
            self.step(m);
        }
    }

    /// 두 칩에 함께 있는 명령. 아니면 `false`
    fn common<M: Bus>(&mut self, m: &mut M, op: u8) -> bool {
        let (aaa, bbb, cc) = (op >> 5, (op >> 2) & 7, op & 3);
        // ORA AND EOR ADC STA LDA CMP SBC × 8 주소 지정 (0x89 = STA # 는 없음)
        if cc == 1 && op != 0x89 {
            if aaa == 4 {
                let ea = self.am_group(m, bbb, true);
                self.wr(m, ea, self.a);
                return true;
            }
            let ea = self.am_group(m, bbb, false);
            let v = self.rd(m, ea);
            match aaa {
                0 => self.lda(self.a | v),
                1 => self.lda(self.a & v),
                2 => self.lda(self.a ^ v),
                // 즉시값 10진의 덧사이클은 synertek65c02 시험이 고정 주소를 읽는다
                3 => self.adc(m, v, if bbb == 2 { 0x56 } else { ea }),
                5 => self.lda(v),
                6 => self.cmp(self.a, v),
                _ => self.sbc(m, v, if bbb == 2 { 0x00 } else { ea }),
            }
            return true;
        }
        match op {
            // ASL ROL LSR ROR DEC INC (메모리)
            0x06 | 0x16 | 0x0E | 0x1E | 0x26 | 0x36 | 0x2E | 0x3E | 0x46 | 0x56 | 0x4E | 0x5E | 0x66 | 0x76 | 0x6E | 0x7E | 0xC6 | 0xD6 | 0xCE | 0xDE | 0xE6 | 0xF6 | 0xEE | 0xFE => {
                let kind = [Rmw::Asl, Rmw::Rol, Rmw::Lsr, Rmw::Ror, Rmw::Asl, Rmw::Asl, Rmw::Dec, Rmw::Inc][usize::from(aaa)];
                let ea = match bbb {
                    1 => self.am_zp(m),
                    3 => self.am_abs(m),
                    5 => self.am_zpi(m, self.x),
                    // abs,X: NMOS 와 DEC/INC 는 늘 더미, 65C02 시프트는 페이지를 넘을 때만
                    _ => {
                        let always = aaa >= 6 || !self.cmos();
                        self.am_absi(m, self.x, always)
                    }
                };
                self.rmw(m, ea, kind);
            }
            // 누산기 시프트
            0x0A | 0x2A | 0x4A | 0x6A => {
                self.idle(m);
                let v = self.a;
                self.a = match aaa {
                    0 => self.asl(v),
                    1 => self.rol(v),
                    2 => self.lsr(v),
                    _ => self.ror(v),
                };
            }
            // STX STY
            0x86 => {
                let a = self.am_zp(m);
                self.wr(m, a, self.x);
            }
            0x96 => {
                let a = self.am_zpi(m, self.y);
                self.wr(m, a, self.x);
            }
            0x8E => {
                let a = self.am_abs(m);
                self.wr(m, a, self.x);
            }
            0x84 => {
                let a = self.am_zp(m);
                self.wr(m, a, self.y);
            }
            0x94 => {
                let a = self.am_zpi(m, self.x);
                self.wr(m, a, self.y);
            }
            0x8C => {
                let a = self.am_abs(m);
                self.wr(m, a, self.y);
            }
            // LDX
            0xA2 | 0xA6 | 0xB6 | 0xAE | 0xBE => {
                let ea = match op {
                    0xA2 => self.am_imm(),
                    0xA6 => self.am_zp(m),
                    0xB6 => self.am_zpi(m, self.y),
                    0xAE => self.am_abs(m),
                    _ => self.am_absi(m, self.y, false),
                };
                let v = self.rd(m, ea);
                self.ldx(v);
            }
            // LDY CPX CPY BIT
            0xA0 | 0xA4 | 0xB4 | 0xAC | 0xBC | 0xE0 | 0xE4 | 0xEC | 0xC0 | 0xC4 | 0xCC | 0x24 | 0x2C => {
                let ea = match op {
                    0xA0 | 0xC0 | 0xE0 => self.am_imm(),
                    0xA4 | 0xC4 | 0xE4 | 0x24 => self.am_zp(m),
                    0xB4 => self.am_zpi(m, self.x),
                    0xBC => self.am_absi(m, self.x, false),
                    _ => self.am_abs(m),
                };
                let v = self.rd(m, ea);
                match aaa {
                    1 => self.bit(v),
                    5 => self.ldy(v),
                    6 => self.cmp(self.y, v),
                    _ => self.cmp(self.x, v),
                }
            }
            // 레지스터
            0xAA => {
                self.idle(m);
                self.ldx(self.a);
            }
            0x8A => {
                self.idle(m);
                self.lda(self.x);
            }
            0xA8 => {
                self.idle(m);
                self.ldy(self.a);
            }
            0x98 => {
                self.idle(m);
                self.lda(self.y);
            }
            0xBA => {
                self.idle(m);
                self.ldx(self.s);
            }
            0x9A => {
                self.idle(m);
                self.s = self.x;
            }
            0xE8 => {
                self.idle(m);
                self.ldx(self.x.wrapping_add(1));
            }
            0xCA => {
                self.idle(m);
                self.ldx(self.x.wrapping_sub(1));
            }
            0xC8 => {
                self.idle(m);
                self.ldy(self.y.wrapping_add(1));
            }
            0x88 => {
                self.idle(m);
                self.ldy(self.y.wrapping_sub(1));
            }
            0xEA => self.idle(m),
            // 플래그: CLC SEC CLI SEI CLV CLD SED
            0x18 | 0x38 | 0x58 | 0x78 | 0xB8 | 0xD8 | 0xF8 => {
                self.idle(m);
                let (f, on) = match op {
                    0x18 => (C, false),
                    0x38 => (C, true),
                    0x58 => (I, false),
                    0x78 => (I, true),
                    0xB8 => (V, false),
                    0xD8 => (D, false),
                    _ => (D, true),
                };
                self.setf(f, on);
            }
            // 분기: BPL BMI BVC BVS BCC BCS BNE BEQ
            0x10 | 0x30 | 0x50 | 0x70 | 0x90 | 0xB0 | 0xD0 | 0xF0 => {
                let f = [N, V, C, Z][usize::from(op >> 6)];
                self.branch(m, (self.p & f != 0) == (op & 0x20 != 0));
            }
            // 스택·점프
            0x48 => {
                self.idle(m);
                self.push(m, self.a);
            }
            0x08 => {
                self.idle(m);
                self.push(m, self.p | B | U);
            }
            0x68 => {
                self.idle(m);
                self.peek_stack(m);
                let v = self.pull(m);
                self.lda(v);
            }
            0x28 => {
                self.idle(m);
                self.peek_stack(m);
                self.p = (self.pull(m) | U) & !B;
            }
            0x20 => {
                let lo = self.fetch(m);
                self.peek_stack(m);
                let [pl, ph] = self.pc.to_le_bytes();
                self.push(m, ph);
                self.push(m, pl);
                let hi = self.rd(m, self.pc);
                self.pc = word(lo, hi);
            }
            0x60 => {
                self.idle(m);
                self.peek_stack(m);
                let lo = self.pull(m);
                let hi = self.pull(m);
                self.pc = word(lo, hi);
                self.fetch(m);
            }
            0x40 => {
                self.idle(m);
                self.peek_stack(m);
                self.p = (self.pull(m) | U) & !B;
                let lo = self.pull(m);
                let hi = self.pull(m);
                self.pc = word(lo, hi);
            }
            0x00 => self.interrupt(m, 0xFFFE, true),
            0x4C => self.pc = self.am_abs(m),
            0x6C => {
                let ptr = self.am_abs(m);
                let wrapped = (ptr & 0xFF00) | (ptr.wrapping_add(1) & 0xFF);
                let lo = self.rd(m, ptr);
                let mut hi = self.rd(m, wrapped);
                if self.cmos() {
                    hi = self.rd(m, ptr.wrapping_add(1));
                }
                self.pc = word(lo, hi);
            }
            _ => return false,
        }
        true
    }

    /// NMOS 에만 있는 명령 (비공식 명령)
    fn nmos_op<M: Bus>(&mut self, m: &mut M, op: u8) {
        let (aaa, bbb) = (op >> 5, (op >> 2) & 7);
        match op {
            // SLO RLA SRE RRA DCP ISC × 7 주소 지정
            _ if op & 3 == 3 && bbb != 2 && aaa != 4 && aaa != 5 => {
                let kind = [Rmw::Slo, Rmw::Rla, Rmw::Sre, Rmw::Rra, Rmw::Slo, Rmw::Slo, Rmw::Dcp, Rmw::Isc][usize::from(aaa)];
                let ea = self.am_group(m, bbb, true);
                self.rmw(m, ea, kind);
            }
            // SAX
            0x87 | 0x97 | 0x8F | 0x83 => {
                let ea = match op {
                    0x87 => self.am_zp(m),
                    0x97 => self.am_zpi(m, self.y),
                    0x8F => self.am_abs(m),
                    _ => self.am_indx(m),
                };
                self.wr(m, ea, self.a & self.x);
            }
            // LAX
            0xA7 | 0xB7 | 0xAF | 0xBF | 0xA3 | 0xB3 => {
                let ea = match op {
                    0xA7 => self.am_zp(m),
                    0xB7 => self.am_zpi(m, self.y),
                    0xAF => self.am_abs(m),
                    0xBF => self.am_absi(m, self.y, false),
                    0xA3 => self.am_indx(m),
                    _ => self.am_indy(m, false),
                };
                let v = self.rd(m, ea);
                self.x = v;
                self.lda(v);
            }
            // ANC
            0x0B | 0x2B => {
                let v = self.fetch(m);
                self.lda(self.a & v);
                self.setf(C, self.a & 0x80 != 0);
            }
            // ALR
            0x4B => {
                let v = self.fetch(m);
                self.a = self.lsr(self.a & v);
            }
            0x6B => {
                let v = self.fetch(m);
                self.arr(v);
            }
            // ANE
            0x8B => {
                let v = self.fetch(m);
                self.lda((self.a | 0xEE) & self.x & v);
            }
            // LXA
            0xAB => {
                let v = self.fetch(m);
                self.x = (self.a | 0xEE) & v;
                self.lda(self.x);
            }
            // SBX
            0xCB => {
                let v = self.fetch(m);
                let t = self.a & self.x;
                self.setf(C, t >= v);
                self.ldx(t.wrapping_sub(v));
            }
            0xEB => {
                let v = self.fetch(m);
                self.sbc(m, v, 0);
            }
            // LAS
            0xBB => {
                let ea = self.am_absi(m, self.y, false);
                let v = self.rd(m, ea) & self.s;
                self.x = v;
                self.s = v;
                self.lda(v);
            }
            // SHY SHX SHA TAS
            0x9C => {
                let b = self.am_abs(m);
                self.sh_store(m, b, self.x, self.y);
            }
            0x9E => {
                let b = self.am_abs(m);
                self.sh_store(m, b, self.y, self.x);
            }
            0x9F => {
                let b = self.am_abs(m);
                self.sh_store(m, b, self.y, self.a & self.x);
            }
            0x9B => {
                let b = self.am_abs(m);
                self.s = self.a & self.x;
                self.sh_store(m, b, self.y, self.s);
            }
            0x93 => {
                let z = self.fetch(m);
                let b = self.zp_word(m, z);
                self.sh_store(m, b, self.y, self.a & self.x);
            }
            // NOP 들
            0x1A | 0x3A | 0x5A | 0x7A | 0xDA | 0xFA => self.idle(m),
            0x80 | 0x82 | 0x89 | 0xC2 | 0xE2 => {
                self.fetch(m);
            }
            0x04 | 0x44 | 0x64 => {
                let ea = self.am_zp(m);
                self.rd(m, ea);
            }
            0x14 | 0x34 | 0x54 | 0x74 | 0xD4 | 0xF4 => {
                let ea = self.am_zpi(m, self.x);
                self.rd(m, ea);
            }
            0x0C => {
                let ea = self.am_abs(m);
                self.rd(m, ea);
            }
            0x1C | 0x3C | 0x5C | 0x7C | 0xDC | 0xFC => {
                let ea = self.am_absi(m, self.x, false);
                self.rd(m, ea);
            }
            // JAM
            _ => {
                self.idle(m);
                self.jammed = true;
                self.pc = self.pc.wrapping_sub(1);
            }
        }
    }

    /// NMOS ARR (AND + ROR, 10진 모드의 보정 포함)
    fn arr(&mut self, v: u8) {
        let t = self.a & v;
        let ci = self.p & C;
        self.a = (t >> 1) | (ci << 7);
        if self.p & D == 0 {
            self.nz(self.a);
            self.setf(C, self.a & 0x40 != 0);
            self.setf(V, ((self.a >> 6) ^ (self.a >> 5)) & 1 != 0);
            return;
        }
        let (ah, al) = (t >> 4, t & 15);
        self.setf(N, ci != 0);
        self.setf(Z, self.a == 0);
        self.setf(V, (t ^ self.a) & 0x40 != 0);
        if al + (al & 1) > 5 {
            self.a = (self.a & 0xF0) | (self.a.wrapping_add(6) & 0x0F);
        }
        let carry = ah + (ah & 1) > 5;
        self.setf(C, carry);
        if carry {
            self.a = self.a.wrapping_add(0x60);
        }
    }

    /// 65C02 에만 있는 명령
    fn cmos_op<M: Bus>(&mut self, m: &mut M, op: u8) {
        match op {
            // BRA
            0x80 => self.branch(m, true),
            // (zp)
            0x12 | 0x32 | 0x52 | 0x72 | 0x92 | 0xB2 | 0xD2 | 0xF2 => {
                let ea = self.am_zpind(m);
                if op == 0x92 {
                    self.wr(m, ea, self.a);
                    return;
                }
                let v = self.rd(m, ea);
                match op {
                    0x12 => self.lda(self.a | v),
                    0x32 => self.lda(self.a & v),
                    0x52 => self.lda(self.a ^ v),
                    0x72 => self.adc(m, v, ea),
                    0xB2 => self.lda(v),
                    0xD2 => self.cmp(self.a, v),
                    _ => self.sbc(m, v, ea),
                }
            }
            // TSB TRB
            0x04 | 0x14 => {
                let ea = self.am_zp(m);
                self.rmw(m, ea, if op == 0x04 { Rmw::Tsb } else { Rmw::Trb });
            }
            0x0C | 0x1C => {
                let ea = self.am_abs(m);
                self.rmw(m, ea, if op == 0x0C { Rmw::Tsb } else { Rmw::Trb });
            }
            // BIT zp,X · abs,X · #
            0x34 => {
                let ea = self.am_zpi(m, self.x);
                let v = self.rd(m, ea);
                self.bit(v);
            }
            0x3C => {
                let ea = self.am_absi(m, self.x, false);
                let v = self.rd(m, ea);
                self.bit(v);
            }
            0x89 => {
                let v = self.fetch(m);
                self.setf(Z, self.a & v == 0);
            }
            // STZ
            0x64 | 0x74 | 0x9C | 0x9E => {
                let ea = match op {
                    0x64 => self.am_zp(m),
                    0x74 => self.am_zpi(m, self.x),
                    0x9C => self.am_abs(m),
                    _ => self.am_absi(m, self.x, true),
                };
                self.wr(m, ea, 0);
            }
            // INC A · DEC A
            0x1A => {
                self.idle(m);
                self.lda(self.a.wrapping_add(1));
            }
            0x3A => {
                self.idle(m);
                self.lda(self.a.wrapping_sub(1));
            }
            // PHY PHX PLY PLX
            0x5A | 0xDA => {
                self.idle(m);
                self.push(m, if op == 0x5A { self.y } else { self.x });
            }
            0x7A | 0xFA => {
                self.idle(m);
                self.peek_stack(m);
                let v = self.pull(m);
                if op == 0x7A {
                    self.ldy(v);
                } else {
                    self.ldx(v);
                }
            }
            // JMP (abs,X)
            0x7C => {
                let lo = self.fetch(m);
                let hi = self.rd(m, self.pc);
                self.rd(m, self.pc.wrapping_sub(1));
                let ptr = word(lo, hi).wrapping_add(u16::from(self.x));
                self.pc = self.read_word(m, ptr);
            }
            // 정의 안 된 명령 = NOP (바이트 수·사이클은 synertek65c02 시험 기준)
            0x02 | 0x22 | 0x42 | 0x62 | 0x82 | 0xC2 | 0xE2 => {
                self.fetch(m);
            }
            0x44 => {
                let ea = self.am_zp(m);
                self.rd(m, ea);
            }
            0x54 | 0xD4 | 0xF4 | 0xDB => {
                let ea = self.am_zpi(m, self.x);
                self.rd(m, ea);
            }
            0x5C | 0xDC | 0xFC => {
                self.am_abs(m);
                self.rd(m, self.pc.wrapping_sub(1));
            }
            0xCB => self.idle(m),
            _ => match op & 0x0F {
                // 1바이트 1사이클
                0x03 | 0x0B => {}
                // RMB/SMB 자리
                0x07 => {
                    let ea = if op & 0x10 != 0 { self.am_zpi(m, self.x) } else { self.am_zp(m) };
                    self.rd(m, ea);
                }
                // BBR/BBS 자리
                0x0F => {
                    self.am_abs(m);
                    if op & 0x10 != 0 {
                        self.rd(m, self.pc.wrapping_sub(1));
                    }
                }
                _ => self.idle(m),
            },
        }
    }
}
