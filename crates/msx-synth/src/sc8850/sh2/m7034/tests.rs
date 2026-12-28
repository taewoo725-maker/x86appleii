// made in Kim.T.W. 수정일 : 2026-12-13
//! SH7034 시험 — gearmulator (GPL-3.0) `source/cpu/sh2/tests/test_sh7034.cpp` 이식:
//! 메모리 배치(거울·그림자), SH-1 명령 집합, INTC 배치, ITU, DMAC, BSC 시간·리프레시, 포트와 A/D.
//! 덧붙여 JV-1080 온칩 ROM 으로 켜 보는 시험 (기본은 건너뜀, `--ignored` 로 돈다).

use super::super::bus::{CLS_CS1, CLS_CS3, CLS_DRAM};
use super::super::*;

const ROM: u32 = 0x0000_1000;
const RAM: u32 = 0x0FFF_F000;
const RAM_MIRROR: u32 = 0x0F00_F000;
const EXT_RAM: u32 = 0x0100_0000;
const MARKER: u32 = RAM + 0xF00;

/// 범위마다 바이트 배열을 둔 호스트. 칩이 거울을 본래 주소로 돌려주므로 본래 주소만 안다.
struct Mem {
    regions: Vec<(u32, Vec<u8>, bool)>,
    ports: Vec<(Port, u16, u16)>,
    tx: Vec<u8>,
}

impl Mem {
    fn new() -> Self {
        Mem { regions: Vec::new(), ports: Vec::new(), tx: Vec::new() }
    }
    fn add(&mut self, base: u32, size: usize, writable: bool) {
        self.regions.push((base, vec![0; size], writable));
    }
    fn find(&mut self, a: u32) -> Option<(&mut Vec<u8>, usize, bool)> {
        for (b, m, w) in self.regions.iter_mut() {
            if a >= *b && ((a - *b) as usize) < m.len() {
                return Some((m, (a - *b) as usize, *w));
            }
        }
        None
    }
    /// 적재 (ROM 에도 쓴다).
    fn load(&mut self, a: u32, bytes: &[u8]) {
        for (i, v) in bytes.iter().enumerate() {
            if let Some((m, o, _)) = self.find(a + i as u32) {
                m[o] = *v;
            }
        }
    }
    fn poke32(&mut self, a: u32, v: u32) {
        self.load(a, &v.to_be_bytes());
    }
    fn code(&mut self, a: u32, words: &[u16]) {
        for (i, w) in words.iter().enumerate() {
            self.load(a + 2 * i as u32, &w.to_be_bytes());
        }
    }
}

impl Host for Mem {
    fn read8(&mut self, a: u32) -> u8 {
        match self.find(a) {
            Some((m, o, _)) => m[o],
            None => 0xFF,
        }
    }
    fn write8(&mut self, a: u32, v: u8) {
        if let Some((m, o, true)) = self.find(a) {
            m[o] = v;
        }
    }
    fn port_write(&mut self, port: Port, dr: u16, ior: u16) {
        self.ports.push((port, dr, ior));
    }
    fn serial_tx(&mut self, _ch: u8, byte: u8, _mpb: bool, _at: u64) {
        self.tx.push(byte);
    }
}

fn big<F: FnOnce() + Send + 'static>(f: F) {
    std::thread::Builder::new().stack_size(64 << 20).spawn(f).unwrap().join().unwrap();
}

/// 원본 시험의 `System`: 벡터 4-115 의 처리기는 자기 벡터 번호를 표시 칸에 쓰고 돌아간다.
struct System {
    m: Box<Machine7034>,
    h: Mem,
}

impl System {
    fn new() -> Self {
        let mut h = Mem::new();
        h.add(0, 0x1_0000, false);
        h.add(0x0FFF_0000, 0x1_0000, true);
        h.add(EXT_RAM, 0x1_0000, true);
        let mut m = Box::new(Machine7034::new(2));
        m.map_memory(EXT_RAM, 0x1_0000, CLS_DRAM);
        for v in 4..116u32 {
            let hd = 0x8000 + v * 16;
            h.poke32(v * 4, hd);
            // MOV #v,R0 ; MOV.L R0,@R1 ; RTE ; NOP
            h.code(hd, &[0xE000 | (v as u16 & 0x7F), 0x2102, 0x002B, 0x0009]);
        }
        h.code(ROM, &[0x0009, 0xAFFD, 0x0009]); // NOP ; BRA -6 ; NOP
        h.poke32(0, ROM);
        h.poke32(4, RAM_MIRROR + 0xFF0); // SP 는 RAM 의 그림자로
        m.reset(&mut h);
        m.cpu_mut().regs.sr &= !0xF0;
        m.cpu_mut().regs.r[1] = MARKER;
        System { m, h }
    }
    fn rd8(&mut self, a: u32) -> u8 {
        self.m.bus_read8(&mut self.h, a)
    }
    fn rd16(&mut self, a: u32) -> u16 {
        self.m.bus_read16(&mut self.h, a)
    }
    fn rd32(&mut self, a: u32) -> u32 {
        self.m.bus_read32(&mut self.h, a)
    }
    fn wr8(&mut self, a: u32, v: u8) {
        self.m.bus_write8(&mut self.h, a, v);
    }
    fn wr16(&mut self, a: u32, v: u16) {
        self.m.bus_write16(&mut self.h, a, v);
    }
    fn wr32(&mut self, a: u32, v: u32) {
        self.m.bus_write32(&mut self.h, a, v);
    }
    fn run(&mut self, n: u64) {
        self.m.run(&mut self.h, n);
    }
    fn set_pc(&mut self, pc: u32) {
        self.m.cpu_mut().regs.pc = pc;
    }
    fn wait_vector(&mut self, max: u64) -> u32 {
        self.wr32(MARKER, 0);
        let mut t = 0;
        while t < max && self.rd32(MARKER) == 0 {
            self.run(1);
            t += 1;
        }
        self.rd32(MARKER)
    }
}

#[test]
fn memory_map() {
    big(|| {
        let mut s = System::new();
        // 영역 7 의 그림자로 쓴 데이터는 온칩 RAM 에 닿는다. 코드도 같다.
        s.wr32(RAM + 0x100, 0x1122_3344);
        assert_eq!(s.rd32(RAM_MIRROR + 0x100), 0x1122_3344);
        s.h.code(ROM + 0x20, &[0x6103, 0xE042, 0x2102, 0xAFFE, 0x0009]);
        s.set_pc(ROM + 0x20);
        s.m.cpu_mut().regs.r[0] = RAM_MIRROR + 0x200;
        s.run(20);
        assert_eq!(s.rd32(RAM + 0x200), 0x42);
        // RAM 그림자에서 실행
        s.h.code(RAM + 0x300, &[0xE07E, 0xAFFE, 0x0009]);
        s.set_pc(RAM_MIRROR + 0x300);
        s.run(10);
        assert_eq!(s.m.regs().r[0], 0x7E);
        // 온칩 ROM 은 영역 0 의 두 A27 쪽에 모두 보인다.
        assert_eq!(s.rd16(0x0800_0000 + ROM), s.rd16(ROM));
        // A28-A31 은 풀지 않는다.
        assert_eq!(s.rd32(0xF000_0000 | (RAM + 0x100)), 0x1122_3344);
        // 레지스터는 H'5FFFE00: WDT TCSR, ADCSR, SCI0 SMR, IPRA, WCR1 의 리셋 값.
        assert_eq!(s.rd8(0x05FF_FFB8), 0x18);
        assert_eq!(s.rd8(0x05FF_FEE8), 0x00);
        assert_eq!(s.rd8(0x05FF_FEC0), 0x00);
        assert_eq!(s.rd16(0x05FF_FF84), 0x0000);
        assert_eq!(s.rd16(0x05FF_FFA2), 0xFFFF);
    });
}

#[test]
fn sh1_subset() {
    big(|| {
        let mut s = System::new();
        s.h.code(ROM + 0x40, &[0x4010, 0x0009]); // DT R0: SH-2 전용 → 일반 불법, 벡터 4
        s.set_pc(ROM + 0x40);
        assert_eq!(s.wait_vector(50), 4);
        // BRAF·MUL.L·BT/S 도 불법
        for code in [0x0023u16, 0x0127, 0x8D02, 0x312D] {
            s.h.code(ROM + 0x50, &[code, 0x0009, 0x0009]);
            s.set_pc(ROM + 0x50);
            assert_eq!(s.wait_vector(50), 4, "코드 {code:04X}");
        }
        // MULS.W 는 SH-1 에도 있다.
        s.h.code(ROM + 0x60, &[0x22FF, 0x001A, 0xAFFE, 0x0009]);
        s.set_pc(ROM + 0x60);
        s.m.cpu_mut().regs.r[2] = 3;
        s.m.cpu_mut().regs.r[15] = 7;
        s.run(10);
        assert_eq!(s.m.regs().r[0], 21);
    });
}

#[test]
fn intc_layout() {
    big(|| {
        let mut s = System::new();
        s.wr16(0x05FF_FF86, 0x0500); // IPRB: IRQ5 수준 5
        s.m.set_irq_pin(5, true);
        assert_eq!(s.wait_vector(100), 69);
        s.m.set_irq_pin(5, false);
        // ICR 비트 2 (IRQ5S) 로 모서리 감지: 낮은 수준이 이어져도 새 요청이 아니다.
        s.wr16(0x05FF_FF8E, 0x0004);
        s.m.set_irq_pin(5, true);
        assert_eq!(s.wait_vector(100), 69);
        assert_eq!(s.wait_vector(100), 0);
        s.m.set_irq_pin(5, false);
        s.m.set_irq_pin(5, true);
        assert_eq!(s.wait_vector(100), 69);
        s.m.set_irq_pin(5, false);
        assert_eq!(s.m.intc().vector_of(irq::ADI), 109);
        assert_eq!(s.m.intc().vector_of(irq::TGI3A), 92);
    });
}

#[test]
fn itu() {
    big(|| {
        let mut s = System::new();
        s.wr16(0x05FF_FF88, 0x0060); // IPRC: ITU0 수준 6
        s.wr8(0x05FF_FF04, 0x20); // TCR0: GRA 로 지움, φ/1
        s.wr16(0x05FF_FF0A, 99); // GRA0
        s.wr8(0x05FF_FF06, 0x01); // TIER0: IMIEA
        s.wr8(0x05FF_FF00, 0x01); // TSTR: 채널 0
        let t0 = s.m.now();
        s.run(50);
        let now = s.m.now();
        assert_eq!(s.m.itu_tcnt(0), (now - t0) as u16);
        assert_eq!(s.wait_vector(200), 80);
        let d = s.m.now() - t0;
        assert!((99..140).contains(&d), "{d}");
        // 깃발은 1 로 읽고 0 을 써야 지워진다. 계수는 GRA 뒤 0 으로 돌아갔다.
        assert!(s.rd8(0x05FF_FF07) & 1 != 0);
        s.wr8(0x05FF_FF07, 0xF8);
        assert_eq!(s.rd8(0x05FF_FF07) & 1, 0);
        assert!(s.m.itu_tcnt(0) < 99);
        // 다음 주기: 100 눈금 뒤
        let t1 = s.m.now();
        assert_eq!(s.wait_vector(200), 80);
        assert!(s.m.now() - t1 <= 100 + 12);
        // GRA 에 닿지 않는 넘침: 채널 1 (φ/4), H'FFF0 부터
        s.wr16(0x05FF_FF8A, 0x000A);
        s.wr16(0x05FF_FF88, 0x0006);
        s.wr8(0x05FF_FF0E, 0x02); // TCR1: φ/4
        s.wr16(0x05FF_FF12, 0xFFF0); // TCNT1
        s.wr8(0x05FF_FF10, 0x04); // TIER1: OVIE
        s.wr8(0x05FF_FF00, 0x02); // TSTR: 채널 1 만
        assert_eq!(s.wait_vector(200), 86);
    });
}

#[test]
fn dmac() {
    big(|| {
        let mut s = System::new();
        for i in 0..4u32 {
            s.wr16(EXT_RAM + i * 2, 0x1230 + i as u16);
        }
        s.wr16(0x05FF_FF88, 0x7000); // IPRC: DMAC0/1 수준 7
        s.wr32(0x05FF_FF40, EXT_RAM); // SAR0
        s.wr32(0x05FF_FF44, EXT_RAM + 0x100); // DAR0
        s.wr16(0x05FF_FF4A, 4); // TCR0
        s.wr16(0x05FF_FF48, 0x0001); // DMAOR: DME
        s.wr16(0x05FF_FF4E, 0x5C1D); // CHCR0: 증가·자동·버스트·낱말·IE·DE
        assert_eq!(s.wait_vector(200), 72);
        for i in 0..4u32 {
            assert_eq!(s.rd16(EXT_RAM + 0x100 + i * 2), 0x1230 + i as u16);
        }
        assert!(s.rd16(0x05FF_FF4E) & 0x0002 != 0); // TE
        assert_eq!(s.rd16(0x05FF_FF4A), 0);
        assert_eq!(s.m.dmac34().transfers(), 4);
    });
}

#[test]
fn bsc_timing() {
    big(|| {
        let mut s = System::new();
        // 리셋: WCR1 = H'FFFF, WCR3 = H'F800 → 영역 1 (DRAM) 2상태, 영역 2 는 1 + 4상태.
        assert_eq!(s.m.bus_timing().classes[CLS_DRAM as usize].cycles(2), 2);
        assert_eq!(s.m.bus_timing().classes[CLS_CS1 as usize].cycles(2), 5);
        s.wr16(0x05FF_FFA2, 0x0000); // WCR1: 대기 없음
        s.wr16(0x05FF_FFA6, 0x8000); // WCR3: 긴 대기 1
        assert_eq!(s.m.bus_timing().classes[CLS_DRAM as usize].cycles(2), 1);
        assert_eq!(s.m.bus_timing().classes[CLS_CS1 as usize].cycles(2), 2);
        assert_eq!(s.m.bus_timing().classes[bus::CLS_AREA6 as usize].cycles(2), 4);
        // DRAM 영역 낱말 읽기는 RW1 이 서면 한 상태 더 든다.
        s.h.code(ROM + 0x80, &[0x6501, 0xAFFE, 0x0009]); // MOV.W @R0,R5 ; 돌기
        s.m.cpu_mut().regs.r[0] = EXT_RAM;
        s.set_pc(ROM + 0x80);
        assert_eq!(s.m.step(&mut s.h), 1);
        s.wr16(0x05FF_FFA2, 0x0200); // RW1
        s.set_pc(ROM + 0x80);
        assert_eq!(s.m.step(&mut s.h), 2);
        // 리프레시 타이머: RTCOR 9, φ/2 → 20상태마다 CMF, CMIE 면 CMI (벡터 113).
        s.wr16(0x05FF_FF8C, 0x0050); // IPRE: WDT/REF 수준 5
        s.wr16(0x05FF_FFB2, 0x9609); // RTCOR = 9
        s.wr16(0x05FF_FFAE, 0xA548); // RTCSR: CMIE, CKS = 1
        assert_eq!(s.wait_vector(100), 113);
    });
}

#[test]
fn ports_and_adc() {
    big(|| {
        let mut s = System::new();
        s.m.ports34_set_input_b(0x00FF);
        s.wr16(0x05FF_FFC6, 0xFF00); // PBIOR: 위 바이트 출력
        s.wr16(0x05FF_FFC2, 0xA5A5); // PBDR
        let (p, dr, ior) = *s.h.ports.last().unwrap();
        assert_eq!(p, Port::B);
        assert_eq!(dr & ior, 0xA500);
        assert_eq!(s.rd16(0x05FF_FFC2), 0xA5FF); // 출력은 레지스터, 입력은 핀
        s.m.ports34_set_input_c(0x3C);
        assert_eq!(s.rd16(0x05FF_FFD0), 0x3C);
        // SBYCR
        s.wr8(0x05FF_FFBC, 0x80);
        assert_eq!(s.rd8(0x05FF_FFBC), 0x9F);
        assert!(s.m.cpu().standby_request);
        s.wr8(0x05FF_FFBC, 0x00);
        // H'5FFFEE0 의 A/D: AN2 한 번 변환.
        s.m.set_adc_input(&mut s.h, 2, 0x2AB);
        s.wr8(0x05FF_FEE8, 0x22); // ADST, CH2
        s.run(300);
        assert!(s.rd8(0x05FF_FEE8) & 0x80 != 0);
        assert_eq!(s.rd16(0x05FF_FEE4), 0x2AB << 6);
    });
}

#[test]
fn sci0_at_new_base() {
    big(|| {
        let mut s = System::new();
        s.wr8(0x05FF_FEC1, 0); // BRR0 = 0: 비트 32상태
        s.wr8(0x05FF_FEC2, 0x30); // SCR0: TE RE
        s.rd8(0x05FF_FEC4);
        s.wr8(0x05FF_FEC3, 0x5A); // TDR0
        s.wr8(0x05FF_FEC4, 0x7F); // TDRE 지움
        s.run(1000);
        assert_eq!(s.h.tx, vec![0x5A]);
        s.m.sci_receive(&mut s.h, 0, 0x90);
        s.run(1000);
        assert!(s.rd8(0x05FF_FEC4) & 0x40 != 0); // RDRF
        assert_eq!(s.rd8(0x05FF_FEC5), 0x90);
    });
}

#[test]
fn watchdog_reset_keeps_bsc() {
    big(|| {
        let mut s = System::new();
        s.wr16(0x05FF_FFA2, 0x0000); // WCR1
        s.wr16(0x05FF_FFBA, 0x5A40); // RSTCSR: RSTE
        s.wr16(0x05FF_FFB8, 0xA560); // TCSR: WT/IT, TME, φ/2
        let r0 = s.m.resets();
        s.run(2000);
        assert!(s.m.resets() > r0);
        assert_eq!(s.rd16(0x05FF_FFA2), 0x00FD); // 워치독(수동) 리셋은 BSC 를 그대로 둔다
    });
}

// --- JV-1080 켜 보기 ---------------------------------------------------------------------------

const JV_DIR: &str = "H:/msx/NEWmsx/MIDI관련 ROM,패널/jv1080/";

/// nu10b 판의 메모리: 온칩 ROM, DRAM 128 KB (영역 1 에 되풀이), 프로그램 ROM 1 MB, 카드 창·작업·배터리 SRAM,
/// XP 레지스터와 게이트 어레이는 0 을 읽는 장치로 둔다.
fn jv_machine(cpu_rom: Vec<u8>, prog: Vec<u8>) -> (Box<Machine7034>, Mem) {
    let mut h = Mem::new();
    h.regions.push((0, cpu_rom, false));
    h.regions.push((0x0200_0000, prog, false));
    h.add(0x0FFF_0000, 0x1_0000, true);
    h.add(0x0100_0000, 0x2_0000, true);
    h.add(0x0228_0000, 0x8_0000, true);
    h.add(0x0230_0000, 0x1_0000, true);
    h.add(0x0238_0000, 0x1_0000, true);
    h.add(0x0400_0000, 0x4000, true);
    h.add(0x0438_0000, 0x80, true);
    let mut m = Box::new(Machine7034::new(2));
    m.map_memory(0x0100_0000, 0x2_0000, CLS_DRAM);
    let mut a = 0x0102_0000;
    while a < 0x0200_0000 {
        m.mirror(a, 0x2_0000, 0x0100_0000);
        a += 0x2_0000;
    }
    m.map_memory(0x0200_0000, 0x10_0000, CLS_CS1);
    m.map_memory(0x0228_0000, 0x8_0000, CLS_CS1);
    m.map_memory(0x0230_0000, 0x1_0000, CLS_CS1);
    m.map_memory(0x0238_0000, 0x1_0000, CLS_CS1);
    m.map_device(0x0400_0000, 0x4000, CLS_CS3);
    m.map_device(0x0438_0000, 0x80, CLS_CS3);
    m.set_noexec(0x0400_0000, 0x4000, true);
    m.set_noexec(0x0438_0000, 0x80, true);
    for area in 1..=4u32 {
        m.mirror(0x0800_0000 + area * 0x0100_0000, 0x0100_0000, area * 0x0100_0000);
    }
    m.reset(&mut h);
    (m, h)
}

#[test]
#[ignore]
fn jv1080_boot_smoke() {
    big(|| {
        let (Ok(cpu_rom), Ok(prog)) =
            (std::fs::read(format!("{JV_DIR}jv1080_internal.bin")), std::fs::read(format!("{JV_DIR}jv1080_program.bin")))
        else {
            println!("JV-1080 ROM 없음: 건너뜀");
            return;
        };
        assert_eq!(cpu_rom.len(), 0x1_0000);
        assert_eq!(prog.len(), 0x10_0000);
        let (mut m, mut h) = jv_machine(cpu_rom, prog);
        let vec_of = |h: &mut Mem, v: u32| h.read32(v * 4);
        let ill = vec_of(&mut h, 4);
        let slot = vec_of(&mut h, 6);
        let addr = vec_of(&mut h, 9);
        println!("리셋 PC={:08X} SP={:08X} 불법={ill:08X} 슬롯={slot:08X} 주소오류={addr:08X}", m.regs().pc, m.regs().r[15]);
        let target = 5_000_000u64;
        let mut bad = 0u32;
        let mut last_bad = 0u32;
        while m.now() < target {
            let before = m.regs().pc;
            m.step(&mut h);
            let pc = m.regs().pc;
            if pc != before.wrapping_add(2) && (pc == ill || pc == slot) && m.cpu().exc_count > 0 {
                bad += 1;
                last_bad = before;
                if bad > 16 {
                    break;
                }
            }
        }
        println!(
            "끝: 상태 {} PC={:08X} SR={:08X} 명령 {} 예외 {} 불법 {bad} (마지막 {last_bad:08X})",
            m.now(),
            m.regs().pc,
            m.regs().sr,
            m.cpu().insn_count,
            m.cpu().exc_count
        );
        assert!(bad <= 16, "불법 명령이 되풀이된다 (마지막 {last_bad:08X})");
    });
}
