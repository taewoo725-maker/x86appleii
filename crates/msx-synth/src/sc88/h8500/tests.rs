// made in Kim.T.W. 수정일 : 2026-12-10
//! H8/500 시험 공통 도구. 원본 `tests/*.cpp` 의 값을 그대로 옮긴 시험들이 이 판(board)을 쓴다.
//!
//! 원본의 `Bus`/`Machine` 대신 평평한 메모리를 가진 `TestHost` 와 `H8500` 한 개를 묶은 `Board` 를 쓴다.
//! `H8500` 은 덩치가 커서(1.7 MiB) 시험마다 큰 스택 스레드에서 만든다.

use super::{BusClass, ChipModel, Host, Pins, H8500};

mod cpu_t;
mod decode_t;
mod frt_t;
mod h8532_t;
mod intc_t;
mod machine_t;
mod sci_t;
mod speed_t;
mod tmr_t;
mod wdt_t;

/// 시험 본문을 큰 스택 스레드에서 돌린다 (실패하면 그대로 패닉을 넘긴다).
pub fn run_big<F: FnOnce() + Send + 'static>(f: F) {
    let h = std::thread::Builder::new().stack_size(64 << 20).spawn(f).expect("thread");
    if let Err(e) = h.join() {
        std::panic::resume_unwind(e);
    }
}

/// 시험 함수를 만든다.
macro_rules! tcase {
    ($name:ident, $body:block) => {
        #[test]
        fn $name() {
            $crate::sc88::h8500::tests::run_big(|| $body);
        }
    };
}
pub(crate) use tcase;

/// 장치 칸이 쓰기를 받았을 때 하는 일.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DevMode {
    /// 읽기·쓰기를 기록하고 마지막 쓴 값을 돌려준다.
    Probe,
    /// 쓰기를 받으면 CPU 인터럽트 요청을 내린다 (`IrqSource`).
    IrqAck,
    /// 쓰기를 받으면 0x0120 의 해독 캐시를 버리게 한다.
    Invalidate,
}

/// 호스트 사건 칸이 불렸을 때 하는 일.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SlotAct {
    Log,
    /// CPU 에 (수준 2, 벡터 32) 인터럽트를 올린다 (`IrqSource::fire`).
    Irq,
    /// 해독 캐시 전체를 버리게 한다.
    InvalAll,
}

/// 시험용 호스트: 평평한 메모리와 장치 칸 하나.
pub struct TestHost {
    pub mem: Vec<u8>,
    pub rom: Option<(u32, u32)>,
    pub dev: Option<(u32, u32)>,
    pub dev_mode: DevMode,
    pub dev_reads: Vec<u32>,
    pub dev_writes: Vec<u32>,
    pub dev_value: u8,
    pub dev_now: u64,
    pub accepted_at: u64,
    pub pins: Pins,
    pub slot_act: [SlotAct; 4],
    pub events: Vec<(u8, u64, u64)>,
    pub seen_when: u64,
    pub seen_now: u64,
    pub sent: Vec<(u8, u64)>,
    pub adc_on: bool,
    pub adc_value: u16,
    pub adc_seen: u32,
    pub adc_low_seen: bool,
}

impl TestHost {
    pub fn new() -> Self {
        TestHost {
            mem: vec![0u8; 1 << 22],
            rom: None,
            dev: None,
            dev_mode: DevMode::Probe,
            dev_reads: Vec::new(),
            dev_writes: Vec::new(),
            dev_value: 0x5A,
            dev_now: 0,
            accepted_at: 0,
            pins: Pins::NONE,
            slot_act: [SlotAct::Log; 4],
            events: Vec::new(),
            seen_when: 0,
            seen_now: 0,
            sent: Vec::new(),
            adc_on: false,
            adc_value: 0,
            adc_seen: 99,
            adc_low_seen: false,
        }
    }

    fn idx(&self, a: u32) -> usize {
        a as usize & (self.mem.len() - 1)
    }

    fn in_dev(&self, a: u32) -> bool {
        matches!(self.dev, Some((b, s)) if a >= b && a < b + s)
    }
}

impl Host for TestHost {
    fn read8(&mut self, addr: u32) -> u8 {
        if self.in_dev(addr) {
            self.dev_reads.push(addr);
            return if self.dev_mode == DevMode::Probe { self.dev_value } else { 0 };
        }
        self.mem[self.idx(addr)]
    }

    fn write8(&mut self, addr: u32, v: u8) {
        if self.in_dev(addr) {
            self.dev_writes.push(addr);
            match self.dev_mode {
                DevMode::Probe => self.dev_value = v,
                DevMode::IrqAck => {
                    self.accepted_at = self.dev_now;
                    self.pins.cpu_irq = Some((0, 0));
                }
                DevMode::Invalidate => self.pins.invalidate = Some((0x0120, 1)),
            }
            return;
        }
        if matches!(self.rom, Some((b, s)) if addr >= b && addr < b + s) {
            return;
        }
        let i = self.idx(addr);
        self.mem[i] = v;
    }

    fn device_time(&mut self, now: u64) {
        self.dev_now = now;
    }

    fn serial_tx(&mut self, _ch: u8, byte: u8, at: u64) {
        self.sent.push((byte, at));
    }

    fn adc_sample(&mut self, ch: u8) -> Option<u16> {
        self.adc_seen = ch as u32;
        if ch < 4 {
            self.adc_low_seen = true;
        }
        if self.adc_on {
            Some(self.adc_value)
        } else {
            None
        }
    }

    fn on_event(&mut self, slot: u8, when: u64, now: u64) {
        self.events.push((slot, when, now));
        match self.slot_act[slot as usize & 3] {
            SlotAct::Log => {}
            SlotAct::Irq => {
                self.seen_when = when;
                self.seen_now = now;
                self.pins.cpu_irq = Some((2, 32));
            }
            SlotAct::InvalAll => self.pins.invalidate_all = true,
        }
    }

    fn take_pins(&mut self) -> Pins {
        std::mem::take(&mut self.pins)
    }
}

/// 칩 한 개와 호스트를 묶은 시험판.
pub struct Board {
    pub c: Box<H8500>,
    pub h: TestHost,
}

impl Board {
    /// 칩만 만든다 (메모리 배치 없음).
    pub fn bare(model: ChipModel, mode: u8) -> Board {
        Board { c: Box::new(H8500::new(model, mode)), h: TestHost::new() }
    }

    /// H8/510 최소 모드 (모드 2) 에 바깥 RAM 이 0 번지부터 H'FE80 앞까지 있는 판.
    pub fn std() -> Board {
        Board::with(ChipModel::H8_510, 2)
    }

    /// 칩을 만들고 레지스터 영역 앞까지 16비트 2상태 RAM 을 둔다.
    pub fn with(model: ChipModel, mode: u8) -> Board {
        let mut b = Board::bare(model, mode);
        b.c.map_memory(0x0000, 0xFE80, BusClass::W16S2, 0);
        b
    }

    pub fn poke(&mut self, addr: u32, bytes: &[u8]) {
        for (i, b) in bytes.iter().enumerate() {
            let a = self.h.idx(addr + i as u32);
            self.h.mem[a] = *b;
        }
    }

    pub fn poke16(&mut self, addr: u32, v: u16) {
        self.poke(addr, &[(v >> 8) as u8, v as u8]);
    }

    pub fn peek16(&self, addr: u32) -> u16 {
        let a = self.h.idx(addr);
        ((self.h.mem[a] as u16) << 8) | self.h.mem[a + 1] as u16
    }

    pub fn peek8(&self, addr: u32) -> u8 {
        self.h.mem[self.h.idx(addr)]
    }

    /// 리셋 벡터에 `pc` 를 두고 리셋한 뒤 SP 를 정한다.
    pub fn start(&mut self, pc: u16, sp: u16) {
        self.poke16(0, pc);
        self.c.invalidate_all();
        self.c.reset(&mut self.h);
        self.c.cpu.regs.r[7] = sp;
    }

    pub fn step(&mut self) -> u32 {
        self.c.step(&mut self.h)
    }

    pub fn run(&mut self, n: u64) -> u64 {
        self.c.run(&mut self.h, n)
    }

    pub fn now(&self) -> u64 {
        self.c.cpu.cycles
    }

    pub fn rd8(&mut self, a: u32) -> u8 {
        self.c.bus_read8(&mut self.h, a)
    }

    pub fn wr8(&mut self, a: u32, v: u8) {
        self.c.bus_write8(&mut self.h, a, v);
    }

    pub fn rd16(&mut self, a: u32) -> u16 {
        self.c.bus_read16(&mut self.h, a)
    }

    pub fn wr16(&mut self, a: u32, v: u16) {
        self.c.bus_write16(&mut self.h, a, v);
    }

    /// 마스크 레벨을 정한다.
    pub fn set_mask(&mut self, mask: u8) {
        let sr = self.c.cpu.regs.sr;
        self.c.cpu.regs.sr = (sr & !super::cpu::SR_MASK_BITS) | ((mask as u16) << super::cpu::SR_MASK_SHIFT);
    }

    /// 인터럽트 시험용 시작: H'0100 에 NOP 반복, 벡터 H'10..H'7F 마다 자기 핸들러 (주소를 H'F100 에 적고 RTE).
    pub fn start_vectors(&mut self, mask: u8) {
        self.poke16(0, 0x0100);
        self.poke(0x0100, &[0x00, 0x00, 0x20, 0xFC]);
        let mut v = 0x10u32;
        while v < 0x80 {
            let h = handler(v as u8);
            self.poke16(v, h);
            self.poke(h as u32, &[0x58, 0x00, v as u8, 0x1D, 0xF1, 0x00, 0x90, 0x0A]);
            v += 2;
        }
        self.c.invalidate_all();
        self.c.reset(&mut self.h);
        self.c.cpu.regs.r[7] = 0xF000;
        self.set_mask(mask);
    }

    pub fn marker(&self) -> u16 {
        self.peek16(0xF100)
    }

    /// 핸들러가 표시를 쓸 때까지 (최대 `max` 번) 한 상태씩 돌린다. (벡터 주소, 그때 시각).
    pub fn wait_vector(&mut self, max: u64) -> (u16, u64) {
        self.poke16(0xF100, 0);
        let mut t = 0;
        while t < max && self.marker() == 0 {
            self.run(1);
            t += 1;
        }
        (self.marker(), self.now())
    }
}

/// 인터럽트 시험용 핸들러 주소.
pub fn handler(vector_addr: u8) -> u16 {
    0x0500 + (vector_addr as u16 - 0x10) * 4
}
