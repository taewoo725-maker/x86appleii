// made in Kim.T.W. 수정일 : 2026-12-13
//! SH7042 시험 — 원본 `cpu/sh2/tests/test_sh7042.cpp` 를 옮긴 것: 구성·벡터, DMAC 채널 2, MTU 채널 3·4, A/D 두 대, 포트.
//! 벡터마다 처리기가 (벡터 & 0x7F) 를 표지 칸(온칩 RAM + 0xF00)에 적고 돌아온다.

use super::bus::CLS_CS1;
use super::*;

const RAM: u32 = 0xFFFF_F000;
const EXT: u32 = 0x0040_0000;
const MARKER: u32 = RAM + 0xF00;

struct Host42 {
    rom: Vec<u8>,
    ram: Vec<u8>,
    ext: Vec<u8>,
}

impl Host for Host42 {
    fn read8(&mut self, a: u32) -> u8 {
        match a {
            0..=0x3_FFFF => self.rom[a as usize],
            0xFFFF_F000..=0xFFFF_FFFF => self.ram[(a - RAM) as usize],
            0x40_0000..=0x40_FFFF => self.ext[(a - EXT) as usize],
            _ => 0xFF,
        }
    }
    fn write8(&mut self, a: u32, v: u8) {
        match a {
            0xFFFF_F000..=0xFFFF_FFFF => self.ram[(a - RAM) as usize] = v,
            0x40_0000..=0x40_FFFF => self.ext[(a - EXT) as usize] = v,
            _ => {}
        }
    }
}

struct Sys {
    m: Box<Machine>,
    h: Host42,
}

impl Sys {
    fn new() -> Self {
        let mut rom = vec![0xFFu8; 0x4_0000];
        let put16 = |rom: &mut Vec<u8>, at: u32, w: u16| {
            rom[at as usize] = (w >> 8) as u8;
            rom[at as usize + 1] = w as u8;
        };
        let put32 = |rom: &mut Vec<u8>, at: u32, v: u32| rom[at as usize..at as usize + 4].copy_from_slice(&v.to_be_bytes());
        for v in 4..160u32 {
            let h = 0x8000 + v * 16;
            put32(&mut rom, v * 4, h);
            // MOV #(v & 7F),R0 ; MOV.L R0,@R1 ; RTE ; NOP
            for (i, w) in [0xE000 | (v & 0x7F) as u16, 0x2102, 0x002B, 0x0009].iter().enumerate() {
                put16(&mut rom, h + 2 * i as u32, *w);
            }
        }
        for (i, w) in [0x0009u16, 0xAFFD, 0x0009].iter().enumerate() {
            put16(&mut rom, 0x1000 + 2 * i as u32, *w);
        }
        put32(&mut rom, 0, 0x1000);
        put32(&mut rom, 4, RAM + 0xFF0);
        let mut h = Host42 { rom, ram: vec![0; 0x1000], ext: vec![0; 0x1_0000] };
        let mut m = Box::new(Machine::new());
        m.init(ChipModel::Sh7042, 2);
        m.map_memory(EXT, 0x1_0000, CLS_CS1);
        m.reset(&mut h);
        m.bus_write16(&mut h, 0xFFFF_8624, 0); // WCR1
        m.cpu_mut().regs.sr &= !0xF0;
        m.cpu_mut().regs.r[1] = MARKER;
        Sys { m, h }
    }
    fn r8(&mut self, a: u32) -> u8 {
        self.m.bus_read8(&mut self.h, a)
    }
    fn r16(&mut self, a: u32) -> u16 {
        self.m.bus_read16(&mut self.h, a)
    }
    fn r32(&mut self, a: u32) -> u32 {
        self.m.bus_read32(&mut self.h, a)
    }
    fn w8(&mut self, a: u32, v: u8) {
        self.m.bus_write8(&mut self.h, a, v);
    }
    fn w16(&mut self, a: u32, v: u16) {
        self.m.bus_write16(&mut self.h, a, v);
    }
    fn w32(&mut self, a: u32, v: u32) {
        self.m.bus_write32(&mut self.h, a, v);
    }
    fn run(&mut self, n: u64) {
        self.m.run(&mut self.h, n);
    }
    fn marker(&mut self) -> u32 {
        self.r32(MARKER)
    }
    fn wait_vector(&mut self, max: u64) -> u32 {
        self.w32(MARKER, 0);
        let mut t = 0;
        while t < max && self.marker() == 0 {
            self.run(1);
            t += 1;
        }
        self.marker()
    }
}

fn big<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

#[test]
fn sh7042_config_and_vectors() {
    big(|| {
        let mut s = Sys::new();
        assert_eq!(s.m.cfg().rom_size, 0x4_0000);
        assert_eq!(s.m.bus_class(0x3_FFFE), bus::CLS_ONCHIP_ROM);
        let i = s.m.intc;
        assert_eq!(i.vector_of(irq::IRQ4), 68);
        assert_eq!(i.vector_of(irq::DEI2), 80);
        assert_eq!(i.vector_of(irq::TGI3A), 112);
        assert_eq!(i.vector_of(irq::TCI4V), 124);
        assert_eq!(i.vector_of(irq::ADI1), 137);
        assert_eq!(i.vector_of(irq::SWDTEND), 140);
        assert_eq!(i.vector_of(irq::OEI), 156);
        // IRQ5: IPRB 비트 11-8
        s.w16(0xFFFF_834A, 0x0600);
        s.m.set_irq_pin(5, true);
        assert_eq!(s.wait_vector(100), 69);
        s.m.set_irq_pin(5, false);
    });
}

#[test]
fn sh7042_dmac_four_channels() {
    big(|| {
        let mut s = Sys::new();
        for i in 0..8 {
            s.w8(EXT + i, 0xA0 + i as u8);
        }
        s.w16(0xFFFF_834C, 0x0070); // IPRC: DMAC2/3 수준 7
        s.w32(0xFFFF_86E0, EXT); // SAR2
        s.w32(0xFFFF_86E4, EXT + 0x100); // DAR2
        s.w32(0xFFFF_86E8, 0x0100_0008); // DMATCR2: 24비트, 윗 바이트는 버림
        assert_eq!(s.r32(0xFFFF_86E8), 8);
        s.w16(0xFFFF_86B0, 0x0001); // DMAOR: DME
        s.w32(0xFFFF_86EC, 0x0000_5425); // CHCR2: 늘림, 자동 요청, 버스트, 바이트, IE, DE
        assert_eq!(s.wait_vector(300), 80);
        for i in 0..8 {
            assert_eq!(s.r8(EXT + 0x100 + i), 0xA0 + i as u8);
        }
        assert!(s.r32(0xFFFF_86EC) & 2 != 0);
    });
}

#[test]
fn sh7042_mtu_channels_3_and_4() {
    big(|| {
        let mut s = Sys::new();
        // 채널 3: TGRA 에서 지움, phi/1, TGRA = TGRB = 3; 깃발은 TSR3 (H'FFFF822C)
        s.w8(0xFFFF_8208, 0x00);
        s.w16(0xFFFF_8218, 3);
        s.w16(0xFFFF_821A, 3);
        s.w8(0xFFFF_8200, 0x20);
        s.w8(0xFFFF_8240, 0x40); // CST3
        s.run(6);
        let tsr3 = s.r8(0xFFFF_822C);
        assert_eq!(tsr3 & 3, 3);
        s.w8(0xFFFF_822C, tsr3 & !1);
        assert_eq!(s.r8(0xFFFF_822C) & 3, 2);
        assert!(s.r16(0xFFFF_8210) < 4);
        // TGI3A (벡터 112, IPRE 비트 7-4)
        s.w16(0xFFFF_8350, 0x0050);
        s.w8(0xFFFF_8208, 0x01);
        assert_eq!(s.wait_vector(100), 112);
        s.w8(0xFFFF_8208, 0x00);
        // 채널 4 넘침 phi/4: TCI4V 벡터 124, IPRF 비트 11-8
        s.w8(0xFFFF_8240, 0x00);
        s.w16(0xFFFF_8352, 0x0500);
        s.w8(0xFFFF_8201, 0x01);
        s.w16(0xFFFF_8212, 0xFFF0);
        s.w8(0xFFFF_8209, 0x10);
        s.w8(0xFFFF_8240, 0x80); // CST4
        assert_eq!(s.wait_vector(200), 124);
        // 채널 3 의 phi/256 (TPSC = 4)
        s.w8(0xFFFF_8240, 0x00);
        s.w8(0xFFFF_8200, 0x04);
        s.w16(0xFFFF_8210, 0);
        s.w8(0xFFFF_8240, 0x40);
        s.run(256 * 10 + 4);
        assert_eq!(s.r16(0xFFFF_8210), 10);
        // TGR3C 는 있고, 담아 두기만 하는 레지스터는 값을 지킨다
        s.w16(0xFFFF_8224, 0x1234);
        assert_eq!(s.r16(0xFFFF_8224), 0x1234);
        s.w8(0xFFFF_820A, 0x3F); // TOER
        assert_eq!(s.r8(0xFFFF_820A), 0x3F);
    });
}

#[test]
fn sh7042_two_adc_units() {
    big(|| {
        let mut s = Sys::new();
        s.m.set_adc_unit_input(&mut s.h, 0, 3, 0x123);
        s.m.set_adc_unit_input(&mut s.h, 1, 2, 0x2AB);
        s.w8(0xFFFF_8410, 0x23); // ADCSR0: ADST, CH3
        s.w8(0xFFFF_8411, 0x22); // ADCSR1: ADST, CH2
        s.run(300);
        assert!(s.r8(0xFFFF_8410) & 0x80 != 0);
        assert!(s.r8(0xFFFF_8411) & 0x80 != 0);
        assert_eq!(s.r16(0xFFFF_8406), 0x123 << 6); // ADDRD0
        assert_eq!(s.r16(0xFFFF_840C), 0x2AB << 6); // ADDRC1
        // ADI1 (벡터 137) 은 IPRG 비트 15-12
        s.w16(0xFFFF_8354, 0x4000);
        s.w8(0xFFFF_8411, 0x62);
        assert_eq!(s.wait_vector(400), 137 & 0x7F);
    });
}

#[test]
fn sh7042_ports() {
    big(|| {
        let mut s = Sys::new();
        s.w32(0xFFFF_8384, 0x00FF_00FF); // PAIOR
        s.w32(0xFFFF_8380, 0x00A5_C33C); // PADR
        assert_eq!(s.m.ports7042().output(Port7042::A), 0x00A5_003C);
        s.m.set_ports7042_input(Port7042::A, 0x0000_1100);
        assert_eq!(s.r32(0xFFFF_8380), 0x00A5_113C);
        s.w16(0xFFFF_83B4, 0xFF00); // PEIOR
        s.w16(0xFFFF_83B0, 0x1234); // PEDR
        s.m.set_ports7042_input(Port7042::E, 0x00FF);
        assert_eq!(s.r16(0xFFFF_83B0), 0x12FF);
        s.w8(0xFFFF_8700, 0x81); // DTEA
        assert_eq!(s.r8(0xFFFF_8700), 0x81);
        s.w16(0xFFFF_838C, 0x5555); // PACRL1 (담아 두기만)
        assert_eq!(s.r16(0xFFFF_838C), 0x5555);
    });
}
