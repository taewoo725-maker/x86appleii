// made in Kim.T.W. 수정일 : 2026-12-27
//! 하드 디스크 카드 (보통 슬롯 7): ProDOS 블록 장치, 한 카드에 2대. X86APPLEII 2.9.11 `src/hdd.c`·`apple2.c` 를 옮김.
//! 이미지는 메모리에 올리지 않고 [`BlockIo`] 로 블록씩 읽고 쓴다. 카드는 이미지를 하나라도 넣었을 때만 보인다.
//!
//! `$C0F0` 쓰기 = 명령 실행 (영 페이지 `$42` 명령, `$43` 장치, `$44~45` 버퍼, `$46~47` 블록),
//! `$C0F4` 쓰기 = 부팅 읽기 (플로피가 있으면 사양), `$C0F1` 결과, `$C0F2~3` STATUS 의 블록 수.

/// 처음에 꽂혀 있는 슬롯
pub const SLOT: u8 = 7;
pub const UNITS: usize = 2;
/// ProDOS 볼륨의 가장 큰 블록 수
pub const MAX_BLOCKS: u32 = 65535;

pub const ERR_IO: u8 = 0x27;
pub const ERR_NO_DEVICE: u8 = 0x28;
pub const ERR_PROTECTED: u8 = 0x2B;
pub const ERR_BLOCK: u8 = 0x2D;
const ERR_COMMAND: u8 = 0x01;

/// 이미지의 블록을 읽고 쓰는 쪽. 실패하면 `false`
pub trait BlockIo {
    fn read(&mut self, unit: usize, block: u32, data: &mut [u8; 512]) -> bool;
    fn write(&mut self, unit: usize, block: u32, data: &[u8; 512]) -> bool;
}

/// 이미지가 없을 때
pub struct NoBlocks;

impl BlockIo for NoBlocks {
    fn read(&mut self, _: usize, _: u32, _: &mut [u8; 512]) -> bool {
        false
    }
    fn write(&mut self, _: usize, _: u32, _: &[u8; 512]) -> bool {
        false
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Unit {
    pub blocks: u32,
    pub protect: bool,
}

pub(crate) struct Card {
    pub units: [Option<Unit>; UNITS],
    pub err: u8,
    pub x: u8,
    pub y: u8,
    /// 실행을 기다리는 명령 (명령을 쓴 CPU 명령이 끝나면 바로 처리)
    pub pending: bool,
    /// 이 사이클까지 사용 중 표시
    pub busy_until: [u64; UNITS],
    pub rom: [u8; 256],
}

impl Card {
    pub fn new() -> Self {
        Self { units: [None; UNITS], err: 0, x: 0, y: 0, pending: false, busy_until: [0; UNITS], rom: rom(SLOT) }
    }

    /// SmartPort 로 처리한 장치의 사용 중 표시
    pub fn touch(&mut self, busy: &mut [bool; UNITS], now: u64) {
        for (until, busy) in self.busy_until.iter_mut().zip(busy) {
            if core::mem::take(busy) {
                *until = now + 102_048;
            }
        }
    }

    /// 다른 슬롯으로 (이미지는 그대로)
    pub fn plug(&mut self, slot: u8) {
        self.rom = rom(slot);
    }

    pub fn present(&self) -> bool {
        self.units.iter().any(Option::is_some)
    }
}

/// 카드 ROM (X86APPLEII 가 만든 256 바이트, Apple 코드 아님): 부팅 = 블록 0 → `$0800`, `JMP $0801`
fn rom(slot: u8) -> [u8; 256] {
    let (s16, cn, io) = (slot << 4, 0xC0 + slot, 0x80 + (slot << 4));
    #[rustfmt::skip]
    let boot = [
        0xA2, 0x20, 0xA0, 0x00, 0xA2, 0x03, 0x86, 0x3C,   // 자동 시작 ROM 이 찾는 서명 바이트
        0xA9, 0x01, 0x85, 0x42,                           // 명령 = READ
        0xA9, s16, 0x85, 0x43,                            // 장치 = 이 슬롯의 1번
        0xA9, 0x00, 0x85, 0x44, 0xA9, 0x08, 0x85, 0x45,   // 버퍼 = $0800
        0xA9, 0x00, 0x85, 0x46, 0x85, 0x47,               // 블록 0
        0x20, 0xF0, cn,                                   // JSR $CnF0 (부팅 읽기)
        0xB0, 0x05,                                       // BCS 실패
        0xA2, s16, 0x4C, 0x01, 0x08,                      // LDX #슬롯x16, JMP $0801
        // 실패: 자동 시작 ROM 이 찾는 중이면 다음 슬롯으로 ($FABA), 아니면 BASIC
        0xA5, 0x00, 0xD0, 0x09, 0xA5, 0x01, 0xC9, cn, 0xD0, 0x03, 0x4C, 0xBA, 0xFA,
        0x4C, 0x00, 0xE0,
    ];
    #[rustfmt::skip]
    let entry = [                                         // $CnE0 드라이버 입구
        0x8D, io, 0xC0,                                   // STA $C0n0 → 명령 실행
        0xAE, io + 2, 0xC0, 0xAC, io + 3, 0xC0,           // LDX $C0n2, LDY $C0n3
        0xAD, io + 1, 0xC0, 0xC9, 0x01, 0x60,             // LDA $C0n1, CMP #1 (오류면 C = 1), RTS
    ];
    let boot_read = [0x8D, io + 4, 0xC0, 0x4C, 0xE3, cn]; // $CnF0: STA $C0n4, JMP $CnE3
    let mut r = [0; 256];
    r[..boot.len()].copy_from_slice(&boot);
    r[0xE0..0xE0 + entry.len()].copy_from_slice(&entry);
    r[0xF0..0xF0 + boot_read.len()].copy_from_slice(&boot_read);
    (r[0xFE], r[0xFF]) = (0x17, 0xE0); // 2대, 읽기·쓰기·상태 / 입구
    r
}

/// 명령 하나: 영 페이지의 요청을 읽어 처리한다. `mem` 은 CPU 가 보는 메모리 (I/O 자리는 건드리지 않음)
pub(crate) trait Dma {
    fn load(&mut self, a: u16) -> u8;
    fn store(&mut self, a: u16, v: u8);
}

pub(crate) struct Request {
    pub command: u8,
    pub unit: u8,
    pub buffer: u16,
    pub block: u32,
}

impl Card {
    /// `now` 사이클에 요청을 처리하고 결과를 `err`·`x`·`y` 에 둔다
    pub fn run(&mut self, q: &Request, now: u64, mem: &mut impl Dma, io: &mut dyn BlockIo) {
        let u = usize::from(q.unit >> 7);
        (self.x, self.y) = (0, 0);
        let Some(unit) = self.units[u] else {
            self.err = ERR_NO_DEVICE;
            return;
        };
        self.busy_until[u] = now + 102_048; // 0.1초
        let mut data = [0u8; 512];
        self.err = match q.command {
            0 => {
                let n = unit.blocks.min(MAX_BLOCKS);
                (self.x, self.y) = (n as u8, (n >> 8) as u8);
                0 // 쓰기 금지는 WRITE 에서 알림
            }
            1 if q.block >= unit.blocks => ERR_BLOCK,
            1 => {
                if io.read(u, q.block, &mut data) {
                    for (i, &b) in data.iter().enumerate() {
                        mem.store(q.buffer.wrapping_add(i as u16), b);
                    }
                    0
                } else {
                    ERR_IO
                }
            }
            2 if unit.protect => ERR_PROTECTED,
            2 if q.block >= unit.blocks => ERR_BLOCK,
            2 => {
                for (i, b) in data.iter_mut().enumerate() {
                    *b = mem.load(q.buffer.wrapping_add(i as u16));
                }
                if io.write(u, q.block, &data) { 0 } else { ERR_IO }
            }
            3 if unit.protect => ERR_PROTECTED,
            3 => 0, // FORMAT: 할 일 없음
            _ => ERR_COMMAND,
        };
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::machine::{Machine, System};
    use std::boxed::Box;
    use std::vec;
    use std::vec::Vec;

    struct Ram(Vec<u8>);

    impl BlockIo for Ram {
        fn read(&mut self, _: usize, b: u32, d: &mut [u8; 512]) -> bool {
            d.copy_from_slice(&self.0[b as usize * 512..][..512]);
            true
        }
        fn write(&mut self, _: usize, b: u32, d: &[u8; 512]) -> bool {
            self.0[b as usize * 512..][..512].copy_from_slice(d);
            true
        }
    }

    /// 켜면 블록 0 으로 부팅하고, 부팅 코드가 부른 드라이버가 블록 1 을 쓴다. 쓰기 금지면 안 쓴다
    #[test]
    fn boots_and_writes_blocks() {
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(|| {
                for (system, protect) in [(System::Plus, false), (System::Enhanced, true)] {
                    let mut image = Ram(vec![0; 4 * 512]);
                    // $0801: 명령 = WRITE, 블록 1, 버퍼 $0800 → JSR $C7E0, 결과를 $06 에
                    let code = [1, 0xA9, 2, 0x85, 0x42, 0xA9, 1, 0x85, 0x46, 0x20, 0xE0, 0xC7, 0x85, 0x06, 0x4C, 0x0E, 0x08];
                    image.0[..code.len()].copy_from_slice(&code);
                    let mut m = Box::new(Machine::new());
                    m.set_system(system);
                    if system.is_e() {
                        // //e ROM 없이: 리셋 벡터를 $C700 으로
                        let mut rom = vec![0; 0x4000];
                        (rom[0x3FFC], rom[0x3FFD]) = (0x00, 0xC7);
                        assert!(m.load_rom(&rom));
                    }
                    assert!(m.insert_hdd(0, 4, protect));
                    m.power_on();
                    if !system.is_e() {
                        m.set_pc(0xC700);
                    }
                    for _ in 0..3 {
                        m.run_frame_with(&mut image);
                    }
                    assert_eq!(m.peek(0x06), if protect { ERR_PROTECTED } else { 0 });
                    assert_eq!(image.0[512..512 + code.len()] == code, !protect);
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// 자동 시작 ROM 이 슬롯 7 을 볼 때 드라이브 1 에 디스크가 있으면: 처음 값은 사양하고, 하드 먼저로 바꾸면 부팅한다
    #[test]
    fn floppy_first_is_a_choice() {
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(|| {
                for (floppy_first, disk, boots) in [(true, true, false), (false, true, true), (true, false, true)] {
                    let mut image = Ram(vec![0; 4 * 512]);
                    image.0[..7].copy_from_slice(&[1, 0xA9, 0x5A, 0x85, 0x06, 0xF0, 0xFE]);
                    let mut m = Box::new(Machine::new());
                    // 자동 시작 흉내 ROM: $00·$01 에 $C700 을 두고 JMP $C700. 카드가 사양하면 $FABA 에서 멈춤
                    let mut rom = vec![0; 0x3000];
                    rom[0x2000..0x200B].copy_from_slice(&[0xA9, 0, 0x85, 0, 0xA9, 0xC7, 0x85, 1, 0x4C, 0, 0xC7]);
                    rom[0x2ABA..0x2ABD].copy_from_slice(&[0x4C, 0xBA, 0xFA]);
                    (rom[0x2FFC], rom[0x2FFD]) = (0x00, 0xF0);
                    assert!(m.load_rom(&rom));
                    assert!(m.insert_hdd(0, 4, false));
                    if disk {
                        assert!(m.insert_disk(0, &vec![0; crate::nib::DSK_SIZE], crate::nib::Order::Dos, false));
                    }
                    m.set_floppy_first(floppy_first);
                    m.power_on();
                    m.run_frame_with(&mut image);
                    assert_eq!(m.peek(0x06) == 0x5A, boots, "{floppy_first} {disk}");
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// 조이스틱: 읽는 프로그램이 재는 시간이 패들 자리에 따라 는다. 단추는 비트 7
    #[test]
    fn paddles_and_buttons() {
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(|| {
                let mut m = Box::new(Machine::new());
                // 모니터의 PREAD 와 같은 셈: LDA $C070, LDY #0, NOP NOP, 되풀이 LDA $C064 BPL, INY, BNE
                let mut rom = vec![0; 0x3000];
                let code = [0xAD, 0x70, 0xC0, 0xA0, 0, 0xEA, 0xEA, 0xAD, 0x64, 0xC0, 0x10, 0x04, 0xC8, 0xD0, 0xF8, 0x88, 0x84, 0x06, 0xAD, 0x61, 0xC0, 0x85, 0x07, 0x4C, 0x17, 0xF0];
                rom[0x2000..0x2000 + code.len()].copy_from_slice(&code);
                (rom[0x2FFC], rom[0x2FFD]) = (0x00, 0xF0);
                assert!(m.load_rom(&rom));
                for v in [0u8, 60, 127, 200, 255] {
                    m.set_paddle(0, v);
                    m.set_button(0, v == 60);
                    m.power_on();
                    m.run_frame();
                    assert!(m.peek(0x06).abs_diff(v) <= 1, "{v} → {}", m.peek(0x06));
                    assert_eq!(m.peek(0x07) & 0x80 != 0, v == 60);
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
