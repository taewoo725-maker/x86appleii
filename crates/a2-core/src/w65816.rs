// made in Kim.T.W. 수정일 : 2026-12-27
//! WDC 65C816 코어 (Apple IIgs), 버스 사이클 단위.
//!
//! 명령이 쓰는 모든 사이클이 [`Bus816`] 의 `read`/`write`/`idle` 한 번이고 `cycles` 가 1 늘어난다.
//! 신호(VDA·VPA·VPB·MLB·E·M·X)를 함께 넘겨 FPI/Mega II 가 느린 쪽 접근을 가를 수 있게 한다.
//! 검증: SingleStepTests/65816 (`examples/harte816.rs`).

// 상태 레지스터
pub const C: u8 = 0x01;
pub const Z: u8 = 0x02;
pub const I: u8 = 0x04;
pub const D: u8 = 0x08;
/// 색인 레지스터 8비트 (에뮬레이션 모드에서는 B)
pub const X: u8 = 0x10;
/// 누산기·메모리 8비트
pub const M: u8 = 0x20;
pub const V: u8 = 0x40;
pub const N: u8 = 0x80;

/// 버스 신호
pub mod sig {
    pub const VDA: u8 = 0x01;
    pub const VPA: u8 = 0x02;
    pub const VPB: u8 = 0x04;
    pub const MLB: u8 = 0x08;
    pub const E: u8 = 0x10;
    pub const M: u8 = 0x20;
    pub const X: u8 = 0x40;
}

/// CPU 가 보는 메모리와 장치. 주소는 24비트
pub trait Bus816 {
    fn read(&mut self, addr: u32, signals: u8) -> u8;
    fn write(&mut self, addr: u32, v: u8, signals: u8);
    /// 메모리를 쓰지 않는 사이클 (VDA·VPA 모두 꺼짐)
    fn idle(&mut self, addr: u32, signals: u8);
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cpu816 {
    pub pc: u16,
    pub a: u16,
    pub x: u16,
    pub y: u16,
    pub s: u16,
    /// 다이렉트 페이지
    pub d: u16,
    /// 데이터 뱅크
    pub dbr: u8,
    /// 프로그램 뱅크
    pub pbr: u8,
    pub p: u8,
    /// 에뮬레이션 모드
    pub e: bool,
    /// STP 로 멈춤 (리셋만 풀림)
    pub stopped: bool,
    /// WAI 로 기다림
    pub waiting: bool,
    /// IRQ 선 (0 이 아니면 요청)
    pub irq: u8,
    /// NMI 요청 (에지)
    pub nmi: bool,
    pub cycles: u64,
}

/// 데이터의 둘째 바이트가 있는 곳
#[derive(Clone, Copy)]
enum Wrap {
    /// 24비트 그대로 +1 (뱅크를 넘어감)
    Long,
    /// 뱅크 0 안에서 돎 (다이렉트 페이지·스택)
    Bank0,
}

#[derive(Clone, Copy)]
struct Ea {
    addr: u32,
    wrap: Wrap,
}

impl Ea {
    fn next(self) -> u32 {
        match self.wrap {
            Wrap::Long => self.addr.wrapping_add(1) & 0xFF_FFFF,
            Wrap::Bank0 => u32::from((self.addr as u16).wrapping_add(1)),
        }
    }
}

/// 주소 지정 방식
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Dp,
    DpX,
    DpY,
    DpInd,
    DpIndX,
    DpIndY,
    DpLong,
    DpLongY,
    Abs,
    AbsX,
    AbsY,
    Long,
    LongX,
    Sr,
    SrIndY,
}

/// 색인 방식에서 추가 사이클이 늘 있는지 (쓰기) 페이지를 넘을 때만인지 (읽기)
#[derive(Clone, Copy, PartialEq)]
enum Access {
    Read,
    Write,
}

#[derive(Clone, Copy)]
enum Alu {
    Ora,
    And,
    Eor,
    Adc,
    Lda,
    Cmp,
    Sbc,
}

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
}

impl Cpu816 {
    pub fn new() -> Self {
        Self { s: 0x01FF, p: M | X | I, e: true, ..Self::default() }
    }

    fn m8(&self) -> bool {
        self.p & M != 0
    }

    fn x8(&self) -> bool {
        self.p & X != 0
    }

    fn signals(&self, base: u8) -> u8 {
        base | if self.e { sig::E } else { 0 } | if self.m8() { sig::M } else { 0 } | if self.x8() { sig::X } else { 0 }
    }

    fn read(&mut self, bus: &mut impl Bus816, addr: u32, kind: u8) -> u8 {
        self.cycles += 1;
        bus.read(addr, self.signals(kind))
    }

    fn write(&mut self, bus: &mut impl Bus816, addr: u32, v: u8, kind: u8) {
        self.cycles += 1;
        bus.write(addr, v, self.signals(kind));
    }

    fn idle(&mut self, bus: &mut impl Bus816, addr: u32, kind: u8) {
        self.cycles += 1;
        bus.idle(addr, self.signals(kind));
    }

    fn code(&self, pc: u16) -> u32 {
        u32::from(self.pbr) << 16 | u32::from(pc)
    }

    /// 다음 바이트 자리의 빈 사이클
    fn io(&mut self, bus: &mut impl Bus816) {
        let a = self.code(self.pc);
        self.idle(bus, a, 0);
    }

    /// 방금 읽은 바이트 자리의 빈 사이클
    fn io_last(&mut self, bus: &mut impl Bus816) {
        let a = self.code(self.pc.wrapping_sub(1));
        self.idle(bus, a, 0);
    }

    fn fetch(&mut self, bus: &mut impl Bus816) -> u8 {
        let a = self.code(self.pc);
        self.pc = self.pc.wrapping_add(1);
        self.read(bus, a, sig::VPA)
    }

    fn fetch16(&mut self, bus: &mut impl Bus816) -> u16 {
        u16::from_le_bytes([self.fetch(bus), self.fetch(bus)])
    }

    // ── 스택 ──

    /// 6502 때부터 있던 명령: 에뮬레이션 모드에서 페이지 1 안에서 돈다
    fn push(&mut self, bus: &mut impl Bus816, v: u8) {
        self.write(bus, u32::from(self.s), v, sig::VDA);
        self.s = if self.e { 0x100 | (self.s.wrapping_sub(1) & 0xFF) } else { self.s.wrapping_sub(1) };
    }

    fn pull(&mut self, bus: &mut impl Bus816) -> u8 {
        self.s = if self.e { 0x100 | (self.s.wrapping_add(1) & 0xFF) } else { self.s.wrapping_add(1) };
        self.read(bus, u32::from(self.s), sig::VDA)
    }

    /// 65816 에서 새로 생긴 명령: 16비트 S 그대로 쓰고, 끝에서 [`Self::fix_stack`]
    fn push_new(&mut self, bus: &mut impl Bus816, v: u8) {
        self.write(bus, u32::from(self.s), v, sig::VDA);
        self.s = self.s.wrapping_sub(1);
    }

    fn pull_new(&mut self, bus: &mut impl Bus816) -> u8 {
        self.s = self.s.wrapping_add(1);
        self.read(bus, u32::from(self.s), sig::VDA)
    }

    fn fix_stack(&mut self) {
        if self.e {
            self.s = 0x100 | (self.s & 0xFF);
        }
    }

    // ── 플래그 ──

    fn flag(&mut self, f: u8, on: bool) {
        if on {
            self.p |= f;
        } else {
            self.p &= !f;
        }
    }

    fn nz(&mut self, v: u16, byte: bool) {
        let (v, top) = if byte { (v & 0xFF, 0x80) } else { (v, 0x8000) };
        self.flag(Z, v == 0);
        self.flag(N, v & top != 0);
    }

    /// M·X·E 가 바뀐 뒤 레지스터를 맞춘다
    fn fix_widths(&mut self) {
        if self.e {
            self.p |= M | X;
            self.s = 0x100 | (self.s & 0xFF);
        }
        if self.x8() {
            self.x &= 0xFF;
            self.y &= 0xFF;
        }
    }

    // ── 주소 ──

    /// 다이렉트 페이지 오프셋을 읽고, DL 이 0 이 아니면 한 사이클 더
    fn dp_offset(&mut self, bus: &mut impl Bus816) -> u16 {
        let off = u16::from(self.fetch(bus));
        if self.d & 0xFF != 0 {
            self.io_last(bus);
        }
        off
    }

    /// 6502 방식의 다이렉트 주소: 에뮬레이션 모드에서 DL = 0 이면 페이지 안에서 돈다
    fn dp(&self, off: u16) -> u16 {
        if self.e && self.d & 0xFF == 0 { self.d | (off & 0xFF) } else { self.d.wrapping_add(off) }
    }

    fn bank(&self, addr: u16) -> u32 {
        u32::from(self.dbr) << 16 | u32::from(addr)
    }

    /// `base` + 색인. 페이지를 넘거나 16비트 색인이거나 쓰기면 빈 사이클
    fn indexed(&mut self, bus: &mut impl Bus816, base: u32, index: u16, access: Access) -> u32 {
        let addr = base.wrapping_add(u32::from(index)) & 0xFF_FFFF;
        if access == Access::Write || !self.x8() || (base ^ addr) & 0xFFFF_FF00 != 0 {
            self.idle(bus, base & 0xFF_FF00 | addr & 0xFF, 0);
        }
        addr
    }

    fn pointer(&mut self, bus: &mut impl Bus816, lo: u16, hi: u16) -> u16 {
        u16::from_le_bytes([self.read(bus, u32::from(lo), sig::VDA), self.read(bus, u32::from(hi), sig::VDA)])
    }

    fn address(&mut self, bus: &mut impl Bus816, mode: Mode, access: Access) -> Ea {
        let long = |addr| Ea { addr, wrap: Wrap::Long };
        let bank0 = |addr: u16| Ea { addr: u32::from(addr), wrap: Wrap::Bank0 };
        match mode {
            Mode::Dp => {
                let off = self.dp_offset(bus);
                bank0(self.d.wrapping_add(off))
            }
            Mode::DpX | Mode::DpY => {
                let off = self.dp_offset(bus);
                self.io_last(bus);
                let index = if mode == Mode::DpX { self.x } else { self.y };
                bank0(self.dp(off.wrapping_add(index)))
            }
            Mode::DpInd | Mode::DpIndY => {
                let off = self.dp_offset(bus);
                let ptr = self.pointer(bus, self.dp(off), self.dp(off.wrapping_add(1)));
                let base = self.bank(ptr);
                if mode == Mode::DpInd {
                    long(base)
                } else {
                    long(self.indexed(bus, base, self.y, access))
                }
            }
            Mode::DpIndX => {
                let off = self.dp_offset(bus);
                self.io_last(bus);
                let lo = self.dp(off.wrapping_add(self.x));
                let hi = self.dp(off.wrapping_add(self.x).wrapping_add(1));
                let ptr = self.pointer(bus, lo, hi);
                long(self.bank(ptr))
            }
            Mode::DpLong | Mode::DpLongY => {
                let off = self.dp_offset(bus);
                let at = self.d.wrapping_add(off);
                let ptr = self.pointer(bus, at, at.wrapping_add(1));
                let bank = self.read(bus, u32::from(at.wrapping_add(2)), sig::VDA);
                let base = u32::from(bank) << 16 | u32::from(ptr);
                long(if mode == Mode::DpLong { base } else { base.wrapping_add(u32::from(self.y)) & 0xFF_FFFF })
            }
            Mode::Abs => {
                let a = self.fetch16(bus);
                long(self.bank(a))
            }
            Mode::AbsX | Mode::AbsY => {
                let a = self.fetch16(bus);
                let base = self.bank(a);
                let index = if mode == Mode::AbsX { self.x } else { self.y };
                long(self.indexed(bus, base, index, access))
            }
            Mode::Long | Mode::LongX => {
                let a = self.fetch16(bus);
                let bank = self.fetch(bus);
                let base = u32::from(bank) << 16 | u32::from(a);
                long(if mode == Mode::Long { base } else { base.wrapping_add(u32::from(self.x)) & 0xFF_FFFF })
            }
            Mode::Sr => {
                let off = u16::from(self.fetch(bus));
                self.io_last(bus);
                bank0(self.s.wrapping_add(off))
            }
            Mode::SrIndY => {
                let off = u16::from(self.fetch(bus));
                self.io_last(bus);
                let at = self.s.wrapping_add(off);
                let ptr = self.pointer(bus, at, at.wrapping_add(1));
                self.idle(bus, u32::from(at.wrapping_add(1)), 0);
                long(self.bank(ptr).wrapping_add(u32::from(self.y)) & 0xFF_FFFF)
            }
        }
    }

    fn load(&mut self, bus: &mut impl Bus816, ea: Ea, byte: bool) -> u16 {
        let lo = self.read(bus, ea.addr, sig::VDA);
        let hi = if byte { 0 } else { self.read(bus, ea.next(), sig::VDA) };
        u16::from_le_bytes([lo, hi])
    }

    fn store(&mut self, bus: &mut impl Bus816, ea: Ea, v: u16, byte: bool) {
        self.write(bus, ea.addr, v as u8, sig::VDA);
        if !byte {
            self.write(bus, ea.next(), (v >> 8) as u8, sig::VDA);
        }
    }

    /// 즉시 값이거나 `mode` 의 메모리에서 읽는다
    fn operand(&mut self, bus: &mut impl Bus816, mode: Option<Mode>, byte: bool) -> u16 {
        match mode {
            Some(mode) => {
                let ea = self.address(bus, mode, Access::Read);
                self.load(bus, ea, byte)
            }
            None => {
                if byte {
                    u16::from(self.fetch(bus))
                } else {
                    self.fetch16(bus)
                }
            }
        }
    }

    // ── 연산 ──

    fn set_a(&mut self, v: u16) {
        self.a = if self.m8() { self.a & 0xFF00 | v & 0xFF } else { v };
    }

    /// ADC 와 SBC. 10진 모드는 네 비트씩 보정하고, V 는 맨 위 자리를 보정하기 전 값으로 정한다
    fn add(&mut self, value: u16, subtract: bool) {
        let byte = self.m8();
        let digits = if byte { 2 } else { 4 };
        let max: i32 = if byte { 0xFF } else { 0xFFFF };
        let a = i32::from(self.a) & max;
        let v = i32::from(if subtract { !value } else { value }) & max;
        let mut carry = i32::from(self.p & C != 0);
        let decimal = self.p & D != 0;
        let mut r = if decimal { 0 } else { a + v + carry };
        if decimal {
            for n in 0..digits {
                let shift = n * 4;
                let low = (1 << shift) - 1;
                r = (a & (0xF << shift)) + (v & (0xF << shift)) + (carry << shift) + (r & low);
                if n == digits - 1 {
                    break;
                }
                if subtract {
                    if r < (0x10 << shift) {
                        r -= 0x6 << shift;
                    }
                } else if r > (0xA << shift) - 1 {
                    r += 0x6 << shift;
                }
                carry = i32::from(r > (0x10 << shift) - 1);
            }
        }
        let top = (max + 1) >> 1;
        self.flag(V, !(a ^ v) & (a ^ r) & top != 0);
        if decimal {
            let shift = (digits - 1) * 4;
            if subtract {
                if r <= max {
                    r -= 0x6 << shift;
                }
            } else if r > (0xA << shift) - 1 {
                r += 0x6 << shift;
            }
        }
        self.flag(C, r > max);
        let r = (r & max) as u16;
        self.nz(r, byte);
        self.set_a(r);
    }

    fn compare(&mut self, reg: u16, v: u16, byte: bool) {
        let max = if byte { 0xFF } else { 0xFFFF };
        let (a, b) = (reg & max, v & max);
        self.flag(C, a >= b);
        self.nz(a.wrapping_sub(b), byte);
    }

    fn alu(&mut self, op: Alu, v: u16) {
        let byte = self.m8();
        match op {
            Alu::Ora | Alu::And | Alu::Eor | Alu::Lda => {
                let r = match op {
                    Alu::Ora => self.a | v,
                    Alu::And => self.a & v,
                    Alu::Eor => self.a ^ v,
                    _ => v,
                };
                self.set_a(r);
                self.nz(r, byte);
            }
            Alu::Adc => self.add(v, false),
            Alu::Sbc => self.add(v, true),
            Alu::Cmp => self.compare(self.a, v, byte),
        }
    }

    fn bit(&mut self, v: u16, immediate: bool) {
        let byte = self.m8();
        let max = if byte { 0xFF } else { 0xFFFF };
        self.flag(Z, self.a & v & max == 0);
        if !immediate {
            let top = if byte { 0x80 } else { 0x8000 };
            self.flag(N, v & top != 0);
            self.flag(V, v & (top >> 1) != 0);
        }
    }

    fn modify(&mut self, op: Rmw, v: u16) -> u16 {
        let byte = self.m8();
        let max: u16 = if byte { 0xFF } else { 0xFFFF };
        let top: u16 = if byte { 0x80 } else { 0x8000 };
        let carry = u16::from(self.p & C != 0);
        let r = match op {
            Rmw::Asl | Rmw::Rol => {
                self.flag(C, v & top != 0);
                v << 1 | if matches!(op, Rmw::Rol) { carry } else { 0 }
            }
            Rmw::Lsr | Rmw::Ror => {
                self.flag(C, v & 1 != 0);
                (v & max) >> 1 | if matches!(op, Rmw::Ror) { carry * top } else { 0 }
            }
            Rmw::Dec => v.wrapping_sub(1),
            Rmw::Inc => v.wrapping_add(1),
            Rmw::Tsb | Rmw::Trb => {
                self.flag(Z, self.a & v & max == 0);
                return if matches!(op, Rmw::Tsb) { v | self.a & max } else { v & !self.a & max };
            }
        } & max;
        self.nz(r, byte);
        r
    }

    fn rmw(&mut self, bus: &mut impl Bus816, op: Rmw, mode: Mode) {
        let ea = self.address(bus, mode, Access::Write);
        let byte = self.m8();
        let kind = sig::VDA | sig::MLB;
        let lo = self.read(bus, ea.addr, kind);
        let (hi, last) = if byte { (0, ea.addr) } else { (self.read(bus, ea.next(), kind), ea.next()) };
        let v = u16::from_le_bytes([lo, hi]);
        // 고치는 사이클: 에뮬레이션 모드에서는 6502 처럼 옛 값을 쓴다
        if self.e {
            self.write(bus, last, lo, sig::MLB);
        } else {
            self.idle(bus, last, sig::MLB);
        }
        let r = self.modify(op, v);
        if !byte {
            self.write(bus, ea.next(), (r >> 8) as u8, kind);
        }
        self.write(bus, ea.addr, r as u8, kind);
    }

    /// 누산기에 하는 읽고-고치기
    fn rmw_a(&mut self, bus: &mut impl Bus816, op: Rmw) {
        self.io(bus);
        let max = if self.m8() { 0xFF } else { 0xFFFF };
        let r = self.modify(op, self.a & max);
        self.set_a(r);
    }

    // ── 분기와 인터럽트 ──

    fn branch(&mut self, bus: &mut impl Bus816, take: bool) {
        let off = self.fetch(bus) as i8;
        if take {
            let to = self.pc.wrapping_add_signed(off.into());
            self.io_last(bus);
            if self.e && (to ^ self.pc) & 0xFF00 != 0 {
                self.io_last(bus);
            }
            self.pc = to;
        }
    }

    /// PC 를 쌓고 벡터로. `software` 는 BRK·COP
    fn interrupt(&mut self, bus: &mut impl Bus816, native: u16, emulation: u16, software: bool) {
        if !self.e {
            self.push(bus, self.pbr);
        }
        self.push(bus, (self.pc >> 8) as u8);
        self.push(bus, self.pc as u8);
        // 에뮬레이션 모드의 하드웨어 인터럽트는 B = 0 으로 쌓는다
        self.push(bus, if self.e && !software { self.p & !X } else { self.p });
        self.p = (self.p | I) & !D;
        self.pbr = 0;
        let vector = if self.e { emulation } else { native };
        let lo = self.read(bus, u32::from(vector), sig::VDA | sig::VPB);
        let hi = self.read(bus, u32::from(vector) + 1, sig::VDA | sig::VPB);
        self.pc = u16::from_le_bytes([lo, hi]);
    }

    pub fn reset(&mut self, bus: &mut impl Bus816) {
        (self.e, self.stopped, self.waiting, self.nmi) = (true, false, false, false);
        (self.d, self.dbr, self.pbr) = (0, 0, 0);
        self.p = (self.p | I) & !D;
        self.fix_widths();
        let lo = self.read(bus, 0xFFFC, sig::VDA | sig::VPB);
        let hi = self.read(bus, 0xFFFD, sig::VDA | sig::VPB);
        self.pc = u16::from_le_bytes([lo, hi]);
    }

    /// 블록 이동 한 바이트. A 가 `$FFFF` 가 될 때까지 같은 명령을 다시 읽는다
    fn block_move(&mut self, bus: &mut impl Bus816, step: u16) {
        self.dbr = self.fetch(bus);
        let src = self.fetch(bus);
        let v = self.read(bus, u32::from(src) << 16 | u32::from(self.x), sig::VDA);
        let to = self.bank(self.y);
        self.write(bus, to, v, sig::VDA);
        self.idle(bus, to, 0);
        self.idle(bus, to, 0);
        let max = if self.x8() { 0xFF } else { 0xFFFF };
        self.x = self.x.wrapping_add(step) & max;
        self.y = self.y.wrapping_add(step) & max;
        self.a = self.a.wrapping_sub(1);
        if self.a != 0xFFFF {
            self.pc = self.pc.wrapping_sub(3);
        }
    }

    fn push_reg(&mut self, bus: &mut impl Bus816, v: u16, byte: bool) {
        self.io(bus);
        if !byte {
            self.push(bus, (v >> 8) as u8);
        }
        self.push(bus, v as u8);
    }

    fn pull_reg(&mut self, bus: &mut impl Bus816, byte: bool) -> u16 {
        self.io(bus);
        self.io(bus);
        let lo = self.pull(bus);
        let hi = if byte { 0 } else { self.pull(bus) };
        let v = u16::from_le_bytes([lo, hi]);
        self.nz(v, byte);
        v
    }

    /// 레지스터 옮기기: 폭은 받는 쪽
    fn transfer(&mut self, bus: &mut impl Bus816, v: u16, byte: bool) -> u16 {
        self.io(bus);
        let v = if byte { v & 0xFF } else { v };
        self.nz(v, byte);
        v
    }

    fn step_index(&mut self, bus: &mut impl Bus816, v: u16, by: u16) -> u16 {
        self.io(bus);
        let r = v.wrapping_add(by) & if self.x8() { 0xFF } else { 0xFFFF };
        self.nz(r, self.x8());
        r
    }

    /// 명령 하나 (또는 인터럽트 하나). 쓴 사이클 수
    pub fn step(&mut self, bus: &mut impl Bus816) -> u32 {
        let start = self.cycles;
        if self.stopped || (self.waiting && !self.nmi && self.irq == 0) {
            self.io(bus);
        } else if self.nmi || (self.irq != 0 && self.p & I == 0) {
            let nmi = core::mem::replace(&mut self.nmi, false);
            self.waiting = false;
            let a = self.code(self.pc);
            self.read(bus, a, sig::VDA | sig::VPA);
            self.io(bus);
            if nmi {
                self.interrupt(bus, 0xFFEA, 0xFFFA, false);
            } else {
                self.interrupt(bus, 0xFFEE, 0xFFFE, false);
            }
        } else {
            // IRQ 가 막혀 있어도 WAI 는 풀린다
            self.waiting = false;
            let a = self.code(self.pc);
            self.pc = self.pc.wrapping_add(1);
            let op = self.read(bus, a, sig::VDA | sig::VPA);
            self.execute(bus, op);
        }
        (self.cycles - start) as u32
    }

    fn execute(&mut self, bus: &mut impl Bus816, op: u8) {
        // ORA·AND·EOR·ADC·STA·LDA·CMP·SBC: 아래 다섯 비트가 주소 방식
        let mode = match op & 0x1F {
            0x01 => Some(Some(Mode::DpIndX)),
            0x03 => Some(Some(Mode::Sr)),
            0x05 => Some(Some(Mode::Dp)),
            0x07 => Some(Some(Mode::DpLong)),
            0x09 if op != 0x89 => Some(None),
            0x0D => Some(Some(Mode::Abs)),
            0x0F => Some(Some(Mode::Long)),
            0x11 => Some(Some(Mode::DpIndY)),
            0x12 => Some(Some(Mode::DpInd)),
            0x13 => Some(Some(Mode::SrIndY)),
            0x15 => Some(Some(Mode::DpX)),
            0x17 => Some(Some(Mode::DpLongY)),
            0x19 => Some(Some(Mode::AbsY)),
            0x1D => Some(Some(Mode::AbsX)),
            0x1F => Some(Some(Mode::LongX)),
            _ => None,
        };
        if let Some(mode) = mode {
            let alu = match op >> 5 {
                0 => Alu::Ora,
                1 => Alu::And,
                2 => Alu::Eor,
                3 => Alu::Adc,
                4 => {
                    // STA
                    if let Some(mode) = mode {
                        let ea = self.address(bus, mode, Access::Write);
                        self.store(bus, ea, self.a, self.m8());
                    }
                    return;
                }
                5 => Alu::Lda,
                6 => Alu::Cmp,
                _ => Alu::Sbc,
            };
            let v = self.operand(bus, mode, self.m8());
            self.alu(alu, v);
            return;
        }

        let (m8, x8) = (self.m8(), self.x8());
        match op {
            // 읽고-고쳐-쓰기
            0x06 => self.rmw(bus, Rmw::Asl, Mode::Dp),
            0x0E => self.rmw(bus, Rmw::Asl, Mode::Abs),
            0x16 => self.rmw(bus, Rmw::Asl, Mode::DpX),
            0x1E => self.rmw(bus, Rmw::Asl, Mode::AbsX),
            0x0A => self.rmw_a(bus, Rmw::Asl),
            0x26 => self.rmw(bus, Rmw::Rol, Mode::Dp),
            0x2E => self.rmw(bus, Rmw::Rol, Mode::Abs),
            0x36 => self.rmw(bus, Rmw::Rol, Mode::DpX),
            0x3E => self.rmw(bus, Rmw::Rol, Mode::AbsX),
            0x2A => self.rmw_a(bus, Rmw::Rol),
            0x46 => self.rmw(bus, Rmw::Lsr, Mode::Dp),
            0x4E => self.rmw(bus, Rmw::Lsr, Mode::Abs),
            0x56 => self.rmw(bus, Rmw::Lsr, Mode::DpX),
            0x5E => self.rmw(bus, Rmw::Lsr, Mode::AbsX),
            0x4A => self.rmw_a(bus, Rmw::Lsr),
            0x66 => self.rmw(bus, Rmw::Ror, Mode::Dp),
            0x6E => self.rmw(bus, Rmw::Ror, Mode::Abs),
            0x76 => self.rmw(bus, Rmw::Ror, Mode::DpX),
            0x7E => self.rmw(bus, Rmw::Ror, Mode::AbsX),
            0x6A => self.rmw_a(bus, Rmw::Ror),
            0xC6 => self.rmw(bus, Rmw::Dec, Mode::Dp),
            0xCE => self.rmw(bus, Rmw::Dec, Mode::Abs),
            0xD6 => self.rmw(bus, Rmw::Dec, Mode::DpX),
            0xDE => self.rmw(bus, Rmw::Dec, Mode::AbsX),
            0x3A => self.rmw_a(bus, Rmw::Dec),
            0xE6 => self.rmw(bus, Rmw::Inc, Mode::Dp),
            0xEE => self.rmw(bus, Rmw::Inc, Mode::Abs),
            0xF6 => self.rmw(bus, Rmw::Inc, Mode::DpX),
            0xFE => self.rmw(bus, Rmw::Inc, Mode::AbsX),
            0x1A => self.rmw_a(bus, Rmw::Inc),
            0x04 => self.rmw(bus, Rmw::Tsb, Mode::Dp),
            0x0C => self.rmw(bus, Rmw::Tsb, Mode::Abs),
            0x14 => self.rmw(bus, Rmw::Trb, Mode::Dp),
            0x1C => self.rmw(bus, Rmw::Trb, Mode::Abs),

            // LDX·LDY·CPX·CPY
            0xA2 | 0xA6 | 0xAE | 0xB6 | 0xBE => {
                let mode = match op {
                    0xA2 => None,
                    0xA6 => Some(Mode::Dp),
                    0xAE => Some(Mode::Abs),
                    0xB6 => Some(Mode::DpY),
                    _ => Some(Mode::AbsY),
                };
                self.x = self.operand(bus, mode, x8);
                self.nz(self.x, x8);
            }
            0xA0 | 0xA4 | 0xAC | 0xB4 | 0xBC => {
                let mode = match op {
                    0xA0 => None,
                    0xA4 => Some(Mode::Dp),
                    0xAC => Some(Mode::Abs),
                    0xB4 => Some(Mode::DpX),
                    _ => Some(Mode::AbsX),
                };
                self.y = self.operand(bus, mode, x8);
                self.nz(self.y, x8);
            }
            0xE0 | 0xE4 | 0xEC | 0xC0 | 0xC4 | 0xCC => {
                let mode = match op & 0x0F {
                    0x00 => None,
                    0x04 => Some(Mode::Dp),
                    _ => Some(Mode::Abs),
                };
                let v = self.operand(bus, mode, x8);
                let reg = if op >= 0xE0 { self.x } else { self.y };
                self.compare(reg, v, x8);
            }

            // STX·STY·STZ
            0x86 | 0x8E | 0x96 | 0x84 | 0x8C | 0x94 | 0x64 | 0x74 | 0x9C | 0x9E => {
                let (mode, v, byte) = match op {
                    0x86 => (Mode::Dp, self.x, x8),
                    0x8E => (Mode::Abs, self.x, x8),
                    0x96 => (Mode::DpY, self.x, x8),
                    0x84 => (Mode::Dp, self.y, x8),
                    0x8C => (Mode::Abs, self.y, x8),
                    0x94 => (Mode::DpX, self.y, x8),
                    0x64 => (Mode::Dp, 0, m8),
                    0x74 => (Mode::DpX, 0, m8),
                    0x9C => (Mode::Abs, 0, m8),
                    _ => (Mode::AbsX, 0, m8),
                };
                let ea = self.address(bus, mode, Access::Write);
                self.store(bus, ea, v, byte);
            }

            // BIT
            0x89 => {
                let v = self.operand(bus, None, m8);
                self.bit(v, true);
            }
            0x24 | 0x2C | 0x34 | 0x3C => {
                let mode = match op {
                    0x24 => Mode::Dp,
                    0x2C => Mode::Abs,
                    0x34 => Mode::DpX,
                    _ => Mode::AbsX,
                };
                let v = self.operand(bus, Some(mode), m8);
                self.bit(v, false);
            }

            // 분기
            0x10 => self.branch(bus, self.p & N == 0),
            0x30 => self.branch(bus, self.p & N != 0),
            0x50 => self.branch(bus, self.p & V == 0),
            0x70 => self.branch(bus, self.p & V != 0),
            0x90 => self.branch(bus, self.p & C == 0),
            0xB0 => self.branch(bus, self.p & C != 0),
            0xD0 => self.branch(bus, self.p & Z == 0),
            0xF0 => self.branch(bus, self.p & Z != 0),
            0x80 => self.branch(bus, true),
            0x82 => {
                let off = self.fetch16(bus);
                self.io_last(bus);
                self.pc = self.pc.wrapping_add(off);
            }

            // 점프와 호출
            0x4C => self.pc = self.fetch16(bus),
            0x5C => {
                let to = self.fetch16(bus);
                self.pbr = self.fetch(bus);
                self.pc = to;
            }
            0x6C | 0xDC => {
                let at = self.fetch16(bus);
                let to = self.pointer(bus, at, at.wrapping_add(1));
                if op == 0xDC {
                    self.pbr = self.read(bus, u32::from(at.wrapping_add(2)), sig::VDA);
                }
                self.pc = to;
            }
            0x7C => {
                let base = self.fetch16(bus);
                self.io_last(bus);
                let at = base.wrapping_add(self.x);
                let lo = self.read(bus, self.code(at), sig::VDA);
                let hi = self.read(bus, self.code(at.wrapping_add(1)), sig::VDA);
                self.pc = u16::from_le_bytes([lo, hi]);
            }
            0x20 => {
                let to = self.fetch16(bus);
                self.io_last(bus);
                let back = self.pc.wrapping_sub(1);
                self.push(bus, (back >> 8) as u8);
                self.push(bus, back as u8);
                self.pc = to;
            }
            0xFC => {
                let lo = self.fetch(bus);
                // 높은 주소를 읽기 전에 돌아올 곳(지금 PC = 마지막 바이트)을 쌓는다
                self.push_new(bus, (self.pc >> 8) as u8);
                self.push_new(bus, self.pc as u8);
                let base = u16::from_le_bytes([lo, self.fetch(bus)]);
                self.io_last(bus);
                let at = base.wrapping_add(self.x);
                let lo = self.read(bus, self.code(at), sig::VDA);
                let hi = self.read(bus, self.code(at.wrapping_add(1)), sig::VDA);
                self.pc = u16::from_le_bytes([lo, hi]);
                self.fix_stack();
            }
            0x22 => {
                let to = self.fetch16(bus);
                self.push_new(bus, self.pbr);
                self.idle(bus, u32::from(self.s.wrapping_add(1)), 0);
                let bank = self.fetch(bus);
                let back = self.pc.wrapping_sub(1);
                self.push_new(bus, (back >> 8) as u8);
                self.push_new(bus, back as u8);
                (self.pbr, self.pc) = (bank, to);
                self.fix_stack();
            }
            0x60 => {
                self.io(bus);
                self.io(bus);
                let lo = self.pull(bus);
                let hi = self.pull(bus);
                self.idle(bus, u32::from(self.s), 0);
                self.pc = u16::from_le_bytes([lo, hi]).wrapping_add(1);
            }
            0x6B => {
                self.io(bus);
                self.io(bus);
                let lo = self.pull_new(bus);
                let hi = self.pull_new(bus);
                self.pbr = self.pull_new(bus);
                self.pc = u16::from_le_bytes([lo, hi]).wrapping_add(1);
                self.fix_stack();
            }
            0x40 => {
                self.io(bus);
                self.io(bus);
                // 새 M·X 는 명령이 끝난 뒤에 신호에 나타난다
                let p = self.pull(bus);
                let lo = self.pull(bus);
                let hi = self.pull(bus);
                self.pc = u16::from_le_bytes([lo, hi]);
                if !self.e {
                    self.pbr = self.pull(bus);
                }
                self.p = p;
                self.fix_widths();
            }
            0x00 | 0x02 => {
                self.fetch(bus);
                if op == 0x00 {
                    self.interrupt(bus, 0xFFE6, 0xFFFE, true);
                } else {
                    self.interrupt(bus, 0xFFE4, 0xFFF4, true);
                }
            }

            // 플래그
            0x18 => {
                self.io(bus);
                self.p &= !C;
            }
            0x38 => {
                self.io(bus);
                self.p |= C;
            }
            0x58 => {
                self.io(bus);
                self.p &= !I;
            }
            0x78 => {
                self.io(bus);
                self.p |= I;
            }
            0xB8 => {
                self.io(bus);
                self.p &= !V;
            }
            0xD8 => {
                self.io(bus);
                self.p &= !D;
            }
            0xF8 => {
                self.io(bus);
                self.p |= D;
            }
            0xC2 | 0xE2 => {
                let bits = self.fetch(bus);
                self.io_last(bus);
                if op == 0xC2 {
                    self.p &= !bits;
                } else {
                    self.p |= bits;
                }
                self.fix_widths();
            }
            0xFB => {
                self.io(bus);
                let carry = self.p & C != 0;
                self.flag(C, self.e);
                self.e = carry;
                self.fix_widths();
            }

            // 옮기기
            0xAA => self.x = self.transfer(bus, self.a, x8),
            0xA8 => self.y = self.transfer(bus, self.a, x8),
            0x9B => self.y = self.transfer(bus, self.x, x8),
            0xBB => self.x = self.transfer(bus, self.y, x8),
            0xBA => self.x = self.transfer(bus, self.s, x8),
            0x8A => {
                let v = self.transfer(bus, self.x, m8);
                self.set_a(v);
            }
            0x98 => {
                let v = self.transfer(bus, self.y, m8);
                self.set_a(v);
            }
            0x5B => self.d = self.transfer(bus, self.a, false),
            0x7B => self.a = self.transfer(bus, self.d, false),
            0x3B => self.a = self.transfer(bus, self.s, false),
            0x1B => {
                self.io(bus);
                self.s = self.a;
                self.fix_stack();
            }
            0x9A => {
                self.io(bus);
                self.s = self.x;
                self.fix_stack();
            }
            0xEB => {
                self.io(bus);
                self.io(bus);
                self.a = self.a.rotate_left(8);
                self.nz(self.a, true);
            }
            0xE8 => self.x = self.step_index(bus, self.x, 1),
            0xC8 => self.y = self.step_index(bus, self.y, 1),
            0xCA => self.x = self.step_index(bus, self.x, 0xFFFF),
            0x88 => self.y = self.step_index(bus, self.y, 0xFFFF),

            // 스택
            0x48 => self.push_reg(bus, self.a, m8),
            0xDA => self.push_reg(bus, self.x, x8),
            0x5A => self.push_reg(bus, self.y, x8),
            0x08 => self.push_reg(bus, self.p.into(), true),
            0x8B => self.push_reg(bus, self.dbr.into(), true),
            0x4B => self.push_reg(bus, self.pbr.into(), true),
            0x68 => {
                let v = self.pull_reg(bus, m8);
                self.set_a(v);
            }
            0xFA => self.x = self.pull_reg(bus, x8),
            0x7A => self.y = self.pull_reg(bus, x8),
            0x28 => {
                self.io(bus);
                self.io(bus);
                self.p = self.pull(bus);
                self.fix_widths();
            }
            0xAB => {
                self.io(bus);
                self.io(bus);
                self.dbr = self.pull_new(bus);
                self.nz(self.dbr.into(), true);
                self.fix_stack();
            }
            0x0B => {
                self.io(bus);
                self.push_new(bus, (self.d >> 8) as u8);
                self.push_new(bus, self.d as u8);
                self.fix_stack();
            }
            0x2B => {
                self.io(bus);
                self.io(bus);
                let lo = self.pull_new(bus);
                let hi = self.pull_new(bus);
                self.d = u16::from_le_bytes([lo, hi]);
                self.nz(self.d, false);
                self.fix_stack();
            }
            0xF4 => {
                let v = self.fetch16(bus);
                self.push_new(bus, (v >> 8) as u8);
                self.push_new(bus, v as u8);
                self.fix_stack();
            }
            0xD4 => {
                let off = self.dp_offset(bus);
                let at = self.d.wrapping_add(off);
                let v = self.pointer(bus, at, at.wrapping_add(1));
                self.push_new(bus, (v >> 8) as u8);
                self.push_new(bus, v as u8);
                self.fix_stack();
            }
            0x62 => {
                let off = self.fetch16(bus);
                self.io_last(bus);
                let v = self.pc.wrapping_add(off);
                self.push_new(bus, (v >> 8) as u8);
                self.push_new(bus, v as u8);
                self.fix_stack();
            }

            // 그 밖
            0x54 => self.block_move(bus, 1),
            0x44 => self.block_move(bus, 0xFFFF),
            0xEA => self.io(bus),
            // WDM: 둘째 바이트는 읽지 않고 넘긴다
            0x42 => {
                self.io(bus);
                self.pc = self.pc.wrapping_add(1);
            }
            0xDB | 0xCB => {
                self.io(bus);
                self.io(bus);
                if op == 0xDB {
                    self.stopped = true;
                } else {
                    self.waiting = true;
                }
            }
            // ALU 무리는 위에서 처리
            _ => {}
        }
    }
}

/// 시험 묶음에 없는 것: 리셋, IRQ·NMI, WAI·STP
#[cfg(test)]
mod tests {
    use super::*;

    struct Ram([u8; 0x10000]);

    impl Bus816 for Ram {
        fn read(&mut self, a: u32, _: u8) -> u8 {
            self.0[a as usize & 0xFFFF]
        }
        fn write(&mut self, a: u32, v: u8, _: u8) {
            self.0[a as usize & 0xFFFF] = v;
        }
        fn idle(&mut self, _: u32, _: u8) {}
    }

    fn machine(code: &[u8]) -> (Cpu816, Ram) {
        let mut ram = Ram([0; 0x10000]);
        ram.0[0x8000..0x8000 + code.len()].copy_from_slice(code);
        // 벡터: 리셋 8000, 에뮬레이션 IRQ 9000·NMI A000, 네이티브 IRQ B000·NMI C000
        for (at, to) in [(0xFFFC, 0x80u8), (0xFFFE, 0x90), (0xFFFA, 0xA0), (0xFFEE, 0xB0), (0xFFEA, 0xC0)] {
            ram.0[at + 1] = to;
        }
        let mut cpu = Cpu816::new();
        cpu.reset(&mut ram);
        (cpu, ram)
    }

    #[test]
    fn reset_and_emulation_interrupts() {
        let (mut c, mut ram) = machine(&[0x58, 0xEA, 0xEA]);
        assert_eq!((c.pc, c.e, c.p & (M | X | I)), (0x8000, true, M | X | I));
        c.irq = 1;
        c.step(&mut ram); // CLI: I 가 서 있어 먼저 실행
        assert_eq!(c.pc, 0x8001);
        c.step(&mut ram);
        assert_eq!(c.pc, 0x9000);
        assert!(c.p & I != 0);
        // PC 8001, B = 0 인 P
        assert_eq!((ram.0[0x1FF], ram.0[0x1FE], ram.0[0x1FD] & X), (0x80, 0x01, 0));
        c.irq = 0;
        c.nmi = true;
        c.step(&mut ram);
        assert_eq!((c.pc, c.nmi), (0xA000, false));
    }

    #[test]
    fn native_interrupt_pushes_bank() {
        // CLC, XCE (네이티브), CLI, NOP
        let (mut c, mut ram) = machine(&[0x18, 0xFB, 0x58, 0xEA]);
        for _ in 0..3 {
            c.step(&mut ram);
        }
        assert!(!c.e);
        let s = c.s;
        c.irq = 1;
        c.step(&mut ram);
        assert_eq!((c.pc, c.s), (0xB000, s - 4));
    }

    #[test]
    fn wai_and_stp() {
        // WAI, NOP, STP
        let (mut c, mut ram) = machine(&[0xCB, 0xEA, 0xDB]);
        c.step(&mut ram);
        assert!(c.waiting);
        c.step(&mut ram);
        assert_eq!(c.pc, 0x8001);
        // I 가 서 있으면 IRQ 는 처리하지 않고 다음 명령으로 깨어난다
        c.irq = 1;
        c.step(&mut ram);
        assert_eq!((c.pc, c.waiting), (0x8002, false));
        c.irq = 0;
        c.step(&mut ram);
        c.nmi = true;
        c.step(&mut ram);
        assert_eq!((c.pc, c.stopped), (0x8003, true));
        c.reset(&mut ram);
        assert_eq!((c.pc, c.stopped), (0x8000, false));
    }
}
