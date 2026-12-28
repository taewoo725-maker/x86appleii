// made in Kim.T.W. 수정일 : 2026-12-11
//! SH-2 시험: 손으로 계산한 값과 비교한다 (산술·분기·지연 슬롯·곱셈 누산·예외·인터럽트·온칩 타이머·SCI·A/D·DMAC·버스 시간).
//! 코드는 온칩 ROM 의 H'1000 에서 시작하고 SP 는 온칩 RAM 맨 위(H'FFFFFC00)다. ROM 빈 곳은 NOP 로 채운다.

use super::bus::CLS_CS1;
use super::*;

const BASE: u32 = 0x1000;
const SP0: u32 = 0xFFFF_FC00;
const RAM: u32 = 0xFFFF_F000;

struct TestHost {
    rom: Vec<u8>,
    ram: Vec<u8>,
    ext: Vec<u8>,
    tx: Vec<(u8, u8, bool, u64)>,
    wdtovf: Vec<u64>,
    pins: Pins,
    ports: Vec<(Port, u16, u16)>,
}

impl TestHost {
    fn new() -> Self {
        let mut rom = vec![0u8; 0x10000];
        for i in 0..0x8000 {
            rom[2 * i + 1] = 0x09; // NOP
        }
        TestHost { rom, ram: vec![0; 0xC00], ext: vec![0; 0x10000], tx: Vec::new(), wdtovf: Vec::new(), pins: Pins::NONE, ports: Vec::new() }
    }
    fn rom32(&mut self, a: u32, v: u32) {
        for i in 0..4 {
            self.rom[a as usize + i] = (v >> (24 - 8 * i)) as u8;
        }
    }
    fn rom16(&mut self, a: u32, v: u16) {
        self.rom[a as usize] = (v >> 8) as u8;
        self.rom[a as usize + 1] = v as u8;
    }
    fn ram_byte(&self, off: u32) -> u8 {
        self.ram[off as usize]
    }
    fn ram32(&self, a: u32) -> u32 {
        let o = (a - RAM) as usize;
        u32::from_be_bytes([self.ram[o], self.ram[o + 1], self.ram[o + 2], self.ram[o + 3]])
    }
    fn set_ram32(&mut self, a: u32, v: u32) {
        let o = (a - RAM) as usize;
        self.ram[o..o + 4].copy_from_slice(&v.to_be_bytes());
    }
    fn set_ram16(&mut self, a: u32, v: u16) {
        let o = (a - RAM) as usize;
        self.ram[o..o + 2].copy_from_slice(&v.to_be_bytes());
    }
}

impl Host for TestHost {
    fn read8(&mut self, a: u32) -> u8 {
        match a {
            0..=0xFFFF => self.rom[a as usize],
            0xFFFF_F000..=0xFFFF_FBFF => self.ram[(a - RAM) as usize],
            0x40_0000..=0x40_FFFF => self.ext[(a - 0x40_0000) as usize],
            _ => 0xFF,
        }
    }
    fn write8(&mut self, a: u32, v: u8) {
        match a {
            0xFFFF_F000..=0xFFFF_FBFF => self.ram[(a - RAM) as usize] = v,
            0x40_0000..=0x40_FFFF => self.ext[(a - 0x40_0000) as usize] = v,
            0x50_0000..=0x50_007F => self.pins.irq[0] = Some(true),
            _ => {}
        }
    }
    fn take_pins(&mut self) -> Pins {
        let p = self.pins;
        self.pins = Pins::NONE;
        p
    }
    fn serial_tx(&mut self, ch: u8, byte: u8, mpb: bool, at: u64) {
        self.tx.push((ch, byte, mpb, at));
    }
    fn wdtovf(&mut self, at: u64) {
        self.wdtovf.push(at);
    }
    fn port_write(&mut self, port: Port, dr: u16, ior: u16) {
        self.ports.push((port, dr, ior));
    }
}

/// 큰 객체를 위해 스택이 큰 스레드에서 돌린다.
fn big<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

/// 코드를 H'1000 에 놓고 리셋까지 해 둔다. 예외 벡터는 아래 처리기 주소로 채운다.
fn setup(code: &[u16]) -> (Box<Machine>, TestHost) {
    let mut h = TestHost::new();
    h.rom32(0, BASE);
    h.rom32(4, SP0);
    h.rom32(4 * 4, 0x2000); // 일반 불법 명령
    h.rom32(6 * 4, 0x2100); // 슬롯 불법 명령
    h.rom32(9 * 4, 0x2200); // CPU 주소 오류
    h.rom32(10 * 4, 0x2280); // DMA 주소 오류
    h.rom32(11 * 4, 0x2300); // NMI
    h.rom32(32 * 4, 0x2400); // TRAPA #32
    for v in 64..72u32 {
        h.rom32(v * 4, 0x2500 + 0x10 * (v - 64));
    }
    h.rom32(88 * 4, 0x2700); // TGI0A
    h.rom32(129 * 4, 0x2800); // RXI0
    h.rom32(144 * 4, 0x2600); // CMI0
    h.rom16(0x2400, 0x002B); // RTE
    h.rom16(0x2600, 0x001B); // SLEEP
    h.rom16(0x2700, 0x001B);
    h.rom16(0x2800, 0x001B);
    for (i, w) in code.iter().enumerate() {
        h.rom16(BASE + 2 * i as u32, *w);
    }
    let mut m = Box::new(Machine::new());
    m.map_memory(0x40_0000, 0x1_0000, CLS_CS1);
    m.map_device(0x50_0000, 0x80, CLS_CS1);
    m.reset(&mut h);
    (m, h)
}

fn steps(m: &mut Machine, h: &mut TestHost, n: usize) -> u32 {
    let mut c = 0;
    for _ in 0..n {
        c += m.step(h);
    }
    c
}

#[test]
fn reset_loads_vectors() {
    big(|| {
        let (m, _h) = setup(&[]);
        assert_eq!(m.regs().pc, BASE);
        assert_eq!(m.regs().r[15], SP0);
        assert_eq!(m.regs().sr, 0xF0);
        assert_eq!(m.resets(), 1);
    });
}

#[test]
fn add_sub_mov() {
    big(|| {
        let (mut m, mut h) = setup(&[0xE105, 0xE207, 0x321C, 0x3128]);
        assert_eq!(steps(&mut m, &mut h, 4), 4);
        assert_eq!(m.regs().r[2], 12);
        assert_eq!(m.regs().r[1], 0xFFFF_FFF9);
        assert_eq!(m.regs().pc, BASE + 8);
    });
}

#[test]
fn bra_delay_slot() {
    big(|| {
        // MOV #1,R1 / BRA +2 / (슬롯) ADD #1,R1 / 건너뜀 x2 / H'100A: ADD #16,R1
        let (mut m, mut h) = setup(&[0xE101, 0xA002, 0x7101, 0x7101, 0x7101, 0x7110]);
        m.run(&mut h, 5);
        assert_eq!(m.regs().r[1], 18);
        assert_eq!(m.regs().pc, BASE + 0xC);
        assert_eq!(m.now(), 5);
    });
}

#[test]
fn bts_taken_and_not_taken() {
    big(|| {
        let (mut m, mut h) = setup(&[0x0018, 0x8D02, 0xE105, 0xE206, 0xE206, 0xE307]);
        m.run(&mut h, 5);
        assert_eq!((m.regs().r[1], m.regs().r[2], m.regs().r[3]), (5, 0, 7));
        assert_eq!(m.now(), 5);
        let (mut m, mut h) = setup(&[0x0008, 0x8D02, 0xE105, 0xE206, 0x0009, 0xE307]);
        m.run(&mut h, 6);
        assert_eq!((m.regs().r[1], m.regs().r[2], m.regs().r[3]), (5, 6, 7));
        assert_eq!(m.now(), 6);
    });
}

#[test]
fn bt_bf_cycles() {
    big(|| {
        // SETT / BT 가 잡히면 3상태, 그 다음 MOV #7
        let (mut m, mut h) = setup(&[0x0018, 0x8902, 0xE105, 0xE206, 0xE206, 0xE307]);
        m.run(&mut h, 5);
        assert_eq!((m.regs().r[1], m.regs().r[2], m.regs().r[3]), (0, 0, 7));
        assert_eq!(m.now(), 5);
        // SETT / BF 는 안 잡히면 1상태
        let (mut m, mut h) = setup(&[0x0018, 0x8B02, 0xE105, 0xE206, 0xE206, 0xE307]);
        m.run(&mut h, 6);
        assert_eq!((m.regs().r[1], m.regs().r[2], m.regs().r[3]), (5, 6, 7));
        assert_eq!(m.now(), 6);
    });
}

#[test]
fn jsr_rts() {
    big(|| {
        let mut code = vec![0x0009u16; 18];
        code[0] = 0x410B; // JSR @R1
        code[16] = 0x000B; // H'1020: RTS
        code[17] = 0xE505; // 슬롯 MOV #5,R5
        let (mut m, mut h) = setup(&code);
        m.cpu_mut().regs.r[1] = 0x1020;
        assert_eq!(m.step(&mut h), 3);
        assert_eq!(m.regs().pc, 0x1020);
        assert_eq!(m.regs().pr, BASE + 4);
        assert_eq!(m.step(&mut h), 3);
        assert_eq!(m.regs().pc, BASE + 4);
        assert_eq!(m.regs().r[5], 5);
    });
}

#[test]
fn multiply() {
    big(|| {
        let code = [
            0xE1FD, 0xE207, 0x221F, 0x031A, 0x221E, 0x041A, 0x321D, 0x050A, 0x3215, 0x060A, 0x0217, 0x071A,
        ];
        let (mut m, mut h) = setup(&code);
        steps(&mut m, &mut h, 12);
        let r = m.regs();
        assert_eq!(r.r[3], 0xFFFF_FFEB); // -3 * 7 (MULS.W)
        assert_eq!(r.r[4], 0x0006_FFEB); // 65533 * 7 (MULU.W)
        assert_eq!(r.r[5], 0xFFFF_FFFF); // DMULS.L 상위
        assert_eq!(r.r[6], 6); // DMULU.L 상위: 7 * (2^32 - 3) = 6 * 2^32 + (2^32 - 21)
        assert_eq!(r.r[7], 0xFFFF_FFEB); // MUL.L 하위
    });
}

#[test]
fn mac_word_and_long() {
    big(|| {
        let (mut m, mut h) = setup(&[0x421F]);
        h.set_ram16(RAM, 0x0003);
        h.set_ram16(RAM + 0x10, 0xFFFE);
        m.cpu_mut().regs.r[1] = RAM;
        m.cpu_mut().regs.r[2] = RAM + 0x10;
        m.step(&mut h);
        assert_eq!((m.regs().mach, m.regs().macl), (0xFFFF_FFFF, 0xFFFF_FFFA)); // -6
        assert_eq!((m.regs().r[1], m.regs().r[2]), (RAM + 2, RAM + 0x12));

        // S = 1: 32비트로 포화, MACH 비트 0 이 넘침 표시
        let (mut m, mut h) = setup(&[0x421F]);
        h.set_ram16(RAM, 1);
        h.set_ram16(RAM + 0x10, 1);
        m.cpu_mut().regs.r[1] = RAM;
        m.cpu_mut().regs.r[2] = RAM + 0x10;
        m.cpu_mut().regs.sr |= 2;
        m.cpu_mut().regs.macl = 0x7FFF_FFFF;
        m.step(&mut h);
        assert_eq!((m.regs().mach, m.regs().macl), (1, 0x7FFF_FFFF));

        // MAC.L: 2^16 * 2^16 = 2^32
        let (mut m, mut h) = setup(&[0x021F]);
        h.set_ram32(RAM, 0x0001_0000);
        h.set_ram32(RAM + 0x10, 0x0001_0000);
        m.cpu_mut().regs.r[1] = RAM;
        m.cpu_mut().regs.r[2] = RAM + 0x10;
        m.step(&mut h);
        assert_eq!((m.regs().mach, m.regs().macl), (1, 0));
        assert_eq!((m.regs().r[1], m.regs().r[2]), (RAM + 4, RAM + 0x14));
    });
}

#[test]
fn div1_unsigned_32_by_32() {
    big(|| {
        let mut code = vec![0x0019u16]; // DIV0U
        for _ in 0..32 {
            code.push(0x4124); // ROTCL R1
            code.push(0x3024); // DIV1 R2,R0
        }
        code.push(0x4124);
        let (mut m, mut h) = setup(&code);
        m.cpu_mut().regs.r[1] = 100;
        m.cpu_mut().regs.r[2] = 7;
        steps(&mut m, &mut h, code.len());
        assert_eq!(m.regs().r[1], 14);
        // 큰 값: 4,000,000,000 / 3 = 1,333,333,333
        let (mut m, mut h) = setup(&code);
        m.cpu_mut().regs.r[1] = 4_000_000_000;
        m.cpu_mut().regs.r[2] = 3;
        steps(&mut m, &mut h, code.len());
        assert_eq!(m.regs().r[1], 1_333_333_333);
    });
}

#[test]
fn loads_stores_pc_relative() {
    big(|| {
        let code = [0xD102, 0x2212, 0x6322, 0x6421, 0x6520, 0x0009, 0xDEAD, 0xBEEF];
        let (mut m, mut h) = setup(&code);
        m.cpu_mut().regs.r[2] = RAM + 0x400;
        steps(&mut m, &mut h, 5);
        let r = m.regs();
        assert_eq!(r.r[1], 0xDEAD_BEEF);
        assert_eq!(r.r[3], 0xDEAD_BEEF);
        assert_eq!(r.r[4], 0xFFFF_DEAD);
        assert_eq!(r.r[5], 0xFFFF_FFDE);
        assert_eq!(h.ram32(RAM + 0x400), 0xDEAD_BEEF);
    });
}

#[test]
fn alu_shifts_and_extends() {
    big(|| {
        let (mut m, mut h) = setup(&[0x4100, 0x332E, 0x643B, 0x665E, 0x675D, 0x6859]);
        {
            let r = &mut m.cpu_mut().regs;
            r.r[1] = 0x8000_0001;
            r.r[2] = 2;
            r.r[3] = 5;
            r.r[5] = 0x1234_8081;
        }
        steps(&mut m, &mut h, 6);
        let r = m.regs();
        assert_eq!(r.r[1], 2);
        assert_eq!(r.r[3], 8); // 5 + 2 + T(1)
        assert_eq!(r.sr & 1, 0);
        assert_eq!(r.r[4], 0xFFFF_FFF8);
        assert_eq!(r.r[6], 0xFFFF_FF81);
        assert_eq!(r.r[7], 0x0000_8081);
        assert_eq!(r.r[8], 0x8081_1234);
    });
}

#[test]
fn tas_byte() {
    big(|| {
        let (mut m, mut h) = setup(&[0x411B]);
        m.cpu_mut().regs.r[1] = RAM + 0x500;
        assert_eq!(m.step(&mut h), 4);
        assert_eq!(h.ram_byte(0x500), 0x80);
        assert_eq!(m.regs().sr & 1, 1);
    });
}

#[test]
fn unmapped_reads_ones() {
    big(|| {
        let (mut m, mut h) = setup(&[0x6212]);
        m.cpu_mut().regs.r[1] = 0x30_0000;
        m.step(&mut h);
        assert_eq!(m.regs().r[2], 0xFFFF_FFFF);
    });
}

#[test]
fn illegal_instruction_exception() {
    big(|| {
        let (mut m, mut h) = setup(&[0xE105, 0xFFFF]);
        steps(&mut m, &mut h, 2);
        assert_eq!(m.regs().pc, 0x2000);
        assert_eq!(m.regs().r[15], SP0 - 8);
        assert_eq!(h.ram32(SP0 - 8), BASE + 2); // 불법 명령의 주소
        assert_eq!(h.ram32(SP0 - 4), 0xF0);
    });
}

#[test]
fn slot_illegal_exception() {
    big(|| {
        let (mut m, mut h) = setup(&[0xA002, 0xA000]);
        m.step(&mut h);
        assert_eq!(m.regs().pc, 0x2100);
        assert_eq!(h.ram32(SP0 - 8), BASE + 8); // 분기 목적지
    });
}

#[test]
fn address_error_exception() {
    big(|| {
        let (mut m, mut h) = setup(&[0x6212]);
        m.cpu_mut().regs.r[1] = RAM + 1;
        m.step(&mut h);
        assert_eq!(m.regs().pc, 0x2200);
        assert_eq!(h.ram32(SP0 - 8), BASE + 2);
    });
}

#[test]
fn trapa_and_rte() {
    big(|| {
        let (mut m, mut h) = setup(&[0xC320]);
        assert_eq!(m.step(&mut h), 8);
        assert_eq!(m.regs().pc, 0x2400);
        assert_eq!(h.ram32(SP0 - 8), BASE + 2);
        assert_eq!(h.ram32(SP0 - 4), 0xF0);
        m.step(&mut h); // RTE + 슬롯
        assert_eq!(m.regs().pc, BASE + 2);
        assert_eq!(m.regs().r[15], SP0);
        assert_eq!(m.regs().sr, 0xF0);
    });
}

#[test]
fn irq_pin_entry_and_mask() {
    big(|| {
        let (mut m, mut h) = setup(&[]);
        m.bus_write16(&mut h, 0xFFFF_8348, 0x5000); // IRQ0 수준 5
        m.cpu_mut().regs.sr = 0;
        m.set_irq_pin(0, true);
        let c = m.step(&mut h);
        assert_eq!(m.regs().pc, 0x2500);
        assert_eq!(m.regs().sr & 0xF0, 0x50);
        assert_eq!(h.ram32(SP0 - 8), BASE + 2);
        assert_eq!(h.ram32(SP0 - 4), 0);
        assert_eq!(c, 1 + 7 + 2);
        // 마스크가 같거나 높으면 받지 않는다
        let (mut m, mut h) = setup(&[]);
        m.bus_write16(&mut h, 0xFFFF_8348, 0x5000);
        m.cpu_mut().regs.sr = 0x50;
        m.set_irq_pin(0, true);
        m.step(&mut h);
        assert_eq!(m.regs().pc, BASE + 2);
    });
}

#[test]
fn irq_priority_and_edge_latch() {
    big(|| {
        let (mut m, mut h) = setup(&[]);
        m.bus_write16(&mut h, 0xFFFF_8348, 0x3700); // IRQ0 수준 3, IRQ1 수준 7
        m.cpu_mut().regs.sr = 0;
        m.set_irq_pin(0, true);
        m.set_irq_pin(1, true);
        m.step(&mut h);
        assert_eq!(m.regs().pc, 0x2510); // 벡터 65
        // 모서리 감지: 핀이 올라가도 붙잡힌 요청은 받아들여진다
        let (mut m, mut h) = setup(&[]);
        m.bus_write16(&mut h, 0xFFFF_8358, 0x0080);
        m.bus_write16(&mut h, 0xFFFF_8348, 0x5000);
        m.cpu_mut().regs.sr = 0;
        m.set_irq_pin(0, true);
        m.set_irq_pin(0, false);
        assert_eq!(m.bus_read16(&mut h, 0xFFFF_835A) & 0x80, 0x80);
        m.step(&mut h);
        assert_eq!(m.regs().pc, 0x2500);
        assert_eq!(m.bus_read16(&mut h, 0xFFFF_835A) & 0x80, 0);
    });
}

#[test]
fn nmi_ignores_mask() {
    big(|| {
        let (mut m, mut h) = setup(&[]);
        assert!(m.set_nmi_pin(false)); // 떨어지는 모서리 (ICR NMIE = 0)
        m.step(&mut h);
        assert_eq!(m.regs().pc, 0x2300);
        assert_eq!(m.regs().sr & 0xF0, 0xF0);
    });
}

#[test]
fn device_write_changes_irq_pin() {
    big(|| {
        // MOV.B R1,@R2 로 장치 창에 쓰면 호스트가 IRQ0 를 내린다
        let (mut m, mut h) = setup(&[0x2210]);
        m.bus_write16(&mut h, 0xFFFF_8348, 0x3000);
        m.cpu_mut().regs.sr = 0;
        m.cpu_mut().regs.r[2] = 0x50_0000;
        m.step(&mut h);
        assert_eq!(m.regs().pc, 0x2500);
    });
}

#[test]
fn bsc_wait_changes_external_access_time() {
    big(|| {
        // 기본 WCR1 = H'FFFF: CS1 은 16비트 버스, 한 박자 2 + 15 상태, 긴낱말은 두 박자
        let (mut m, mut h) = setup(&[0x6212]);
        m.cpu_mut().regs.r[1] = 0x40_0000;
        assert_eq!(m.step(&mut h), 34);
        // 대기 0 으로 바꾸면 (2 + 0) * 2
        let (mut m, mut h) = setup(&[0x6212]);
        m.bus_write16(&mut h, 0xFFFF_8624, 0x0000);
        m.cpu_mut().regs.r[1] = 0x40_0000;
        assert_eq!(m.step(&mut h), 4);
    });
}

#[test]
fn cmt_compare_match_interrupt() {
    big(|| {
        let (mut m, mut h) = setup(&[]);
        m.bus_write16(&mut h, 0xFFFF_8354, 0x0060); // CMI0 수준 6
        m.bus_write16(&mut h, 0xFFFF_83D6, 99); // CMCOR0
        m.bus_write16(&mut h, 0xFFFF_83D2, 0x0040); // CMIE, phi/8
        m.bus_write16(&mut h, 0xFFFF_83D0, 1); // STR0
        m.cpu_mut().regs.sr = 0;
        m.run(&mut h, 799);
        assert_eq!(m.regs().sr & 0xF0, 0);
        assert_eq!(m.cmt_cmcsr(0, 799) & 0x80, 0);
        m.run(&mut h, 20);
        assert_eq!(m.regs().sr & 0xF0, 0x60);
        assert!(m.cpu().sleeping);
        assert_eq!(h.ram32(SP0 - 4), 0);
        let now = m.now();
        assert_eq!(m.cmt_cmcsr(0, now) & 0x80, 0x80);
    });
}

#[test]
fn wdt_interval_overflow() {
    big(|| {
        let (mut m, mut h) = setup(&[]);
        m.bus_write16(&mut h, 0xFFFF_8610, 0xA520); // TME, 인터벌, phi/2
        m.bus_write16(&mut h, 0xFFFF_8610, 0x5AF0); // TCNT = H'F0
        assert_eq!(m.wdt_tcnt(&mut h, 20), 0xF0 + 10);
        assert_eq!(m.wdt_tcsr(&mut h, 20) & 0x80, 0);
        assert_eq!(m.wdt_tcnt(&mut h, 40), 4); // 16 클록째(32 상태)에 넘치고 4 클록 더 셈
        assert_eq!(m.wdt_tcsr(&mut h, 40) & 0x80, 0x80);
    });
}

#[test]
fn wdt_watchdog_reset() {
    big(|| {
        let (mut m, mut h) = setup(&[0xE177]);
        m.bus_write16(&mut h, 0xFFFF_8612, 0x5A40); // RSTE
        m.bus_write16(&mut h, 0xFFFF_8610, 0xA560); // TME, 워치독, phi/2
        m.bus_write16(&mut h, 0xFFFF_8610, 0x5AFF);
        m.run(&mut h, 1); // MOV #H'77,R1 까지
        assert_eq!(m.regs().r[1], 0x77);
        m.run(&mut h, 20); // 2 상태에 넘쳐 안쪽 리셋
        assert_eq!(m.resets(), 2);
        assert_eq!(h.wdtovf, vec![2]);
        assert_eq!(m.bus_read8(&mut h, 0xFFFF_8613) & 0x80, 0x80);
    });
}

#[test]
fn sci_transmit_frame() {
    big(|| {
        let (mut m, mut h) = setup(&[]);
        m.bus_write8(&mut h, 0xFFFF_81A1, 0); // BRR: 비트 = 32 상태, 프레임 = 10 비트
        m.bus_write8(&mut h, 0xFFFF_81A2, 0x20); // TE
        m.bus_write8(&mut h, 0xFFFF_81A3, 0x41);
        m.bus_read8(&mut h, 0xFFFF_81A4);
        m.bus_write8(&mut h, 0xFFFF_81A4, 0x00); // TDRE 지움 → 송신 시작
        m.run(&mut h, 319);
        assert!(h.tx.is_empty());
        m.run(&mut h, 3);
        assert_eq!(h.tx, vec![(0, 0x41, false, 320)]);
        let now = m.now();
        assert_eq!(m.sci_ssr(&mut h, 0, now) & 0x84, 0x84); // TDRE, TEND
    });
}

#[test]
fn sci_receive_and_overrun() {
    big(|| {
        let (mut m, mut h) = setup(&[]);
        m.bus_write8(&mut h, 0xFFFF_81A1, 0);
        m.bus_write8(&mut h, 0xFFFF_81A2, 0x10); // RE
        m.sci_receive_byte(&mut h, 0, 0x55, false, false, false);
        m.sci_receive_byte(&mut h, 0, 0x66, false, false, false);
        m.run(&mut h, 321);
        assert_eq!(m.bus_read8(&mut h, 0xFFFF_81A4) & 0x60, 0x40); // RDRF
        assert_eq!(m.bus_read8(&mut h, 0xFFFF_81A5), 0x55);
        m.run(&mut h, 340); // 두 번째 프레임은 640 에 끝난다
        assert_eq!(m.bus_read8(&mut h, 0xFFFF_81A4) & 0x60, 0x60); // ORER
        assert_eq!(m.bus_read8(&mut h, 0xFFFF_81A5), 0x55);
    });
}

#[test]
fn adc_single_conversion() {
    big(|| {
        let (mut m, mut h) = setup(&[]);
        m.set_adc_input(&mut h, 2, 0x200);
        m.bus_write8(&mut h, 0xFFFF_8428, 0x22); // ADST, AN2
        m.run(&mut h, 100);
        assert!(m.adc_converting(&mut h));
        m.run(&mut h, 200);
        assert!(!m.adc_converting(&mut h));
        assert_eq!(m.bus_read16(&mut h, 0xFFFF_8424), 0x8000);
        assert_eq!(m.adc_adcsr(&mut h) & 0xA0, 0x80); // ADF 서고 ADST 내려감
    });
}

fn dmac_copy(chcr: u32) -> (Box<Machine>, TestHost) {
    let (mut m, mut h) = setup(&[]);
    for i in 0..4u32 {
        h.ram[0x100 + i as usize] = (i + 1) as u8;
    }
    m.bus_write16(&mut h, 0xFFFF_86B0, 1); // DME
    m.bus_write32(&mut h, 0xFFFF_86C0, RAM + 0x100);
    m.bus_write32(&mut h, 0xFFFF_86C4, RAM + 0x200);
    m.bus_write32(&mut h, 0xFFFF_86C8, 4);
    m.bus_write32(&mut h, 0xFFFF_86CC, chcr);
    (m, h)
}

#[test]
fn dmac_auto_cycle_steal() {
    big(|| {
        let (mut m, mut h) = dmac_copy(0x5401);
        m.run(&mut h, 5);
        assert_eq!(m.dmac.transfers(), 1);
        m.run(&mut h, 100);
        assert_eq!(&h.ram[0x200..0x204], &[1, 2, 3, 4]);
        assert_eq!(m.dmac_chcr(0) & 2, 2); // TE
        assert_eq!(m.dmac_dmatcr(0), 0);
        assert_eq!(m.dmac_sar(0), RAM + 0x104);
        assert_eq!(m.dmac_dar(0), RAM + 0x204);
    });
}

#[test]
fn dmac_auto_burst() {
    big(|| {
        let (mut m, mut h) = dmac_copy(0x5421);
        m.run(&mut h, 12);
        assert_eq!(m.dmac.transfers(), 4);
        assert_eq!(&h.ram[0x200..0x204], &[1, 2, 3, 4]);
    });
}

#[test]
fn dmac_adc_request_moves_result_byte() {
    big(|| {
        let (mut m, mut h) = setup(&[]);
        m.set_adc_input(&mut h, 0, 0x155);
        m.bus_write16(&mut h, 0xFFFF_86B0, 1);
        m.bus_write32(&mut h, 0xFFFF_86C0, 0xFFFF_8420); // ADDRA 위 바이트
        m.bus_write32(&mut h, 0xFFFF_86C4, RAM + 0x300);
        m.bus_write32(&mut h, 0xFFFF_86C8, 1);
        m.bus_write32(&mut h, 0xFFFF_86CC, 0x0B01); // RS = ADI, 바이트, DE
        m.bus_write8(&mut h, 0xFFFF_8428, 0x60); // ADIE, ADST, AN0
        m.run(&mut h, 400);
        assert_eq!(h.ram[0x300], 0x55); // H'155 << 6 = H'5540
        assert_eq!(m.dmac_chcr(0) & 2, 2);
    });
}

#[test]
fn mtu_counts_and_clears_on_match() {
    big(|| {
        let (mut m, mut h) = setup(&[]);
        m.bus_write8(&mut h, 0xFFFF_8240, 1); // 채널 0 시작 (phi/1)
        m.run(&mut h, 1000);
        let now = m.now();
        assert_eq!(m.mtu_tcnt(&mut h, 0) as u64, now);

        let (mut m, mut h) = setup(&[]);
        m.bus_write16(&mut h, 0xFFFF_834E, 0x4000); // TGI0A 수준 4
        m.bus_write16(&mut h, 0xFFFF_8268, 99); // TGRA0
        m.bus_write8(&mut h, 0xFFFF_8260, 0x20); // TGRA 에서 지움
        m.bus_write8(&mut h, 0xFFFF_8264, 0x01); // TGIEA
        m.bus_write8(&mut h, 0xFFFF_8240, 1);
        m.cpu_mut().regs.sr = 0;
        m.run(&mut h, 99);
        assert_eq!(m.regs().sr & 0xF0, 0);
        m.run(&mut h, 20);
        assert_eq!(m.regs().sr & 0xF0, 0x40);
        assert!(m.cpu().sleeping);
        let now = m.now();
        assert_eq!(m.mtu_tsr(&mut h, 0) & 1, 1);
        assert_eq!(m.mtu_tcnt(&mut h, 0) as u64 % 100, now % 100);
    });
}

#[test]
fn ports_data_register_and_host_hook() {
    big(|| {
        let (mut m, mut h) = setup(&[]);
        m.reset(&mut h);
        m.set_port_pins(Port::E, 0x0005);
        m.bus_write16(&mut h, 0xFFFF_83B4, 0x00F0); // IOR: 상위 4핀 출력
        m.bus_write16(&mut h, 0xFFFF_83B0, 0x00A0); // DR
        // 출력 핀은 래치, 입력 핀은 호스트 수준
        assert_eq!(m.bus_read16(&mut h, 0xFFFF_83B0), 0x00A5);
        assert_eq!(h.ports.last().copied(), Some((Port::E, 0x00A0, 0x00F0)));
    });
}

#[test]
fn host_event_slot() {
    big(|| {
        let (mut m, mut h) = setup(&[]);
        m.schedule_host_event(3, 50);
        assert!(m.host_event_pending(3));
        m.run(&mut h, 60);
        assert!(!m.host_event_pending(3));
        m.schedule_host_event(2, 1000);
        m.cancel_host_event(2);
        assert!(!m.host_event_pending(2));
    });
}

#[test]
fn object_size_is_reasonable() {
    assert!(core::mem::size_of::<Machine>() < 400_000);
}


/// 속도 재기 (`--ignored --nocapture`): 아무 일 없는 명령 몇 가지의 명령당 시간
#[test]
#[ignore]
fn speed_simple_loops() {
    big(|| {
        for (name, w) in [("NOP", 0x0009u16), ("ADD #1,R1", 0x7101), ("MOV R1,R2", 0x6213), ("MOV.L @R15,R2 (온칩 RAM 읽기)", 0x62F2)] {
            let mut h = TestHost::new();
            for i in 0..0x7000 {
                h.rom16(BASE + 2 * i, w);
            }
            h.rom32(0, BASE);
            h.rom32(4, SP0);
            let mut m = Box::new(Machine::new());
            m.reset(&mut h);
            let n = 20_000_000u64;
            let t = std::time::Instant::now();
            let i0 = m.cpu().insn_count;
            // 코드 끝에 닿기 전에 PC 를 되돌리며 몇 번 나눠 돌린다
            let mut done = 0;
            while done < n {
                m.cpu_mut().regs.pc = BASE;
                done += m.run(&mut h, 20_000);
            }
            let ns = t.elapsed().as_nanos() as f64;
            let insns = (m.cpu().insn_count - i0) as f64;
            std::println!("{name}: {:.2} ns/명령 ({} 명령)", ns / insns, insns);
        }
    });
}

/// 속도 재기용 호스트: 16·32비트 읽기를 바로 한다 (보드의 `Bus` 처럼)
struct FastHost {
    rom: Vec<u8>,
    ram: Vec<u8>,
}

impl Host for FastHost {
    fn read8(&mut self, a: u32) -> u8 {
        if a < 0x10000 {
            self.rom[a as usize]
        } else {
            self.ram[(a.wrapping_sub(RAM) as usize) % 0xC00]
        }
    }
    fn write8(&mut self, a: u32, v: u8) {
        self.ram[(a.wrapping_sub(RAM) as usize) % 0xC00] = v;
    }
    #[inline(always)]
    fn read16(&mut self, a: u32) -> u16 {
        if a < 0x10000 {
            u16::from_be_bytes([self.rom[a as usize], self.rom[a as usize + 1]])
        } else {
            let o = (a.wrapping_sub(RAM) as usize) % 0xC00;
            u16::from_be_bytes([self.ram[o], self.ram[o + 1]])
        }
    }
    #[inline(always)]
    fn read32(&mut self, a: u32) -> u32 {
        if a < 0x10000 {
            let o = a as usize;
            u32::from_be_bytes([self.rom[o], self.rom[o + 1], self.rom[o + 2], self.rom[o + 3]])
        } else {
            let o = (a.wrapping_sub(RAM) as usize) % 0xC00;
            u32::from_be_bytes([self.ram[o], self.ram[o + 1], self.ram[o + 2], self.ram[o + 3]])
        }
    }
}

#[test]
#[ignore]
fn speed_simple_loops_fast_host() {
    big(|| {
        for (name, w) in [("NOP", 0x0009u16), ("ADD #1,R1", 0x7101), ("MOV R1,R2", 0x6213), ("MOV.L @R15,R2 (온칩 RAM 읽기)", 0x62F2), ("MOV.L @R15,R2 + ADD", 0x0000)] {
            let mut h = FastHost { rom: vec![0; 0x10000], ram: vec![0; 0xC00] };
            for i in 0..0x7000u32 {
                let ww = if w == 0 { if i % 2 == 0 { 0x62F2 } else { 0x7101 } } else { w };
                h.rom[(BASE + 2 * i) as usize] = (ww >> 8) as u8;
                h.rom[(BASE + 2 * i) as usize + 1] = ww as u8;
            }
            h.rom[0..4].copy_from_slice(&BASE.to_be_bytes());
            h.rom[4..8].copy_from_slice(&SP0.to_be_bytes());
            let mut m = Box::new(Machine::new());
            m.reset(&mut h);
            let n = 20_000_000u64;
            let t = std::time::Instant::now();
            let i0 = m.cpu().insn_count;
            let mut done = 0;
            while done < n {
                m.cpu_mut().regs.pc = BASE;
                done += m.run(&mut h, 20_000);
            }
            let ns = t.elapsed().as_nanos() as f64;
            let insns = (m.cpu().insn_count - i0) as f64;
            std::println!("{name}: {:.2} ns/명령 ({} 명령)", ns / insns, insns);
        }
    });
}
