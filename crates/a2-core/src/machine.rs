// made in Kim.T.W. 수정일 : 2026-12-29
//! Apple ][+, //e, //c, Laser 128 본체: 48 KB RAM, 12 KB ROM, 슬롯 0 Language Card 16 KB, 슬롯 6 Disk II, 소프트 스위치, 화면, 키보드, 스피커, 패들.
//! //e 는 보조 메모리 64 KB(80열·더블 해상도), 16 KB ROM, 소문자. X86APPLEII 2.9.11 `src/apple2.c` 의 II+·//e 부분을 옮김.
//! 슬롯에는 [`crate::slots::Slots`] 대로 꽂힌 카드만 있다 (잇는 곳은 `machine/slotbus.rs`). //c 는 슬롯이 없고 ROM 2뱅크·내장 마우스·직렬 포트가 있다.
//! Integer BASIC ][ 는 아직 없다.
//!
//! 시간: 프레임 = 262줄 × 65사이클. 줄마다 CPU 를 65사이클 돌리고 표시 줄이면 그 순간의 스위치로 그린다.

mod slotbus;

use crate::cards::Cards;
use crate::hdd::{self, BlockIo, NoBlocks};
use crate::iic::{self, Iic};
use crate::laser::{self, Laser};
use crate::bootrom;
use crate::cpu::{Bus, Cpu, Model};
use crate::disk2::Disk2;
use crate::font;
use crate::nib::Order;
use crate::slots::{Card, Slots};
use crate::state::{Reader, Writer};
use crate::tape::Tape;
use crate::video::{self, HEIGHT, Mode, WIDTH};

pub const CYCLES_LINE: u64 = 65;
pub const LINES: usize = 262;
pub const CYCLES_FRAME: u64 = CYCLES_LINE * LINES as u64;
/// CPU 클럭 (Hz × 100)
pub const CLOCK_HZ_X100: u64 = 102_048_432;
const MAX_TOGGLES: usize = 8192;
const KEY_QUEUE: usize = 32;
/// 1,020,484.32 / 48,000 × 65536
const SAMPLE_FX: i64 = 1_393_298;

/// 대체 ROM $D000~$FFFF (X86APPLEII 자체 제작). Apple ROM 이 없을 때 씀
const ALTROM: &[u8; 0x3000] = include_bytes!("altrom.bin");

/// 기종
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum System {
    #[default]
    Plus,
    /// 원판 //e (6502)
    E,
    /// Enhanced //e (65C02, MouseText)
    Enhanced,
    /// //c (65C02, 128 KB, 슬롯 없음)
    C,
    /// IIgs — [`Machine`] 이 아니라 [`crate::iigs::Iigs`] 로 돌린다 (고르기·설정에서만 씀)
    Gs,
    /// //c+ (//c 에 4 MHz 가속기와 MIG)
    CPlus,
    /// Laser 128 (VTech 의 //c 호환기. 속은 //e 처럼 동작한다)
    Laser,
    /// Laser 128EX (3.6 MHz)
    LaserEx,
    /// Laser 128EX/2 (3.6 MHz, 시계, 3.5 컨트롤러)
    LaserEx2,
    /// 원조 Apple ][ (Integer BASIC). 하드웨어는 ][+ 와 같고 ROM 만 다르다
    II,
}

impl System {
    /// //c 와 //c+: 슬롯이 없고 마우스·직렬이 붙박이
    pub fn is_iic(self) -> bool {
        matches!(self, Self::C | Self::CPlus)
    }

    /// 카세트 단자가 있는 기종 (][+ 와 //e)
    pub fn has_tape(self) -> bool {
        matches!(self, Self::II | Self::Plus | Self::E | Self::Enhanced)
    }

    pub fn is_laser(self) -> bool {
        matches!(self, Self::Laser | Self::LaserEx | Self::LaserEx2)
    }

    /// 하드 디스크 카드를 꽂을 슬롯 7 이 있는지. 128EX/2 의 슬롯 7 은 붙박이 3.5 컨트롤러다
    pub fn has_hdd_slot(self) -> bool {
        !self.is_iic() && self != Self::LaserEx2
    }

    pub fn is_e(self) -> bool {
        !matches!(self, Self::II | Self::Plus)
    }

    fn cpu(self) -> Model {
        if matches!(self, Self::Enhanced | Self::C | Self::CPlus) || self.is_laser() { Model::Cmos65C02 } else { Model::Nmos6502 }
    }
}

/// CPU 가 보는 쪽 (메모리와 장치)
struct Hw {
    system: System,
    /// //e 보조 메모리 ($0000~$BFFF 와 Language Card)
    aux: [u8; 0xC000],
    aux_lc: [u8; 0x4000],
    /// //e 내장 ROM $C000~$CFFF
    cxrom: [u8; 0x1000],
    ramrd: bool,
    ramwrt: bool,
    intcxrom: bool,
    altzp: bool,
    slotc3rom: bool,
    /// 내장 80열 펌웨어가 $C800~$CFFF 를 차지함
    intc8rom: bool,
    /// 키가 눌려 있음 (//e 의 $C010 비트 7)
    akd: bool,
    ram: [u8; 0xC000],
    rom: [u8; 0x3000],
    lc: [u8; 0x4000],
    lc_read: bool,
    lc_bank2: bool,
    lc_write: bool,
    lc_prewrite: bool,
    mode: Mode,
    annunciator: [bool; 4],
    /// 키 래치 (비트 7 = 새 키)
    kbd: u8,
    queue: [u8; KEY_QUEUE],
    queued: usize,
    buttons: [bool; 3],
    paddles: [u8; 4],
    paddle_start: u64,
    speaker: bool,
    /// 이 프레임의 스피커 토글 시각 (프레임 시작 기준 사이클)
    toggles: [u32; MAX_TOGGLES],
    ntoggles: usize,
    /// 버스 접근 수 = CPU 사이클
    cycles: u64,
    frame_start: u64,
    disk: Disk2,
    /// 둘째 Disk II 카드 (드라이브 3·4)
    disk_b: Disk2,
    /// 슬롯 6 ROM: 진짜 P5 (`real_disk_rom`) 또는 대체 ROM
    disk_rom: [u8; 256],
    real_disk_rom: bool,
    hdd: hdd::Card,
    /// 자동 시작 때 하드 디스크보다 드라이브 1 이 먼저
    floppy_first: bool,
    iic: Iic,
    tape: Tape,
    laser: Laser,
    slots: Slots,
    cards: Cards,
}

impl bootrom::Board for Hw {
    fn disk(&mut self) -> &mut Disk2 {
        &mut self.disk
    }
    fn cycles(&mut self) -> &mut u64 {
        &mut self.cycles
    }
    fn main_ram(&mut self) -> &mut [u8] {
        &mut self.ram
    }
    fn slot_visible(&self) -> bool {
        !(self.system.is_e() && self.intcxrom)
    }
    fn disk_slot(&self) -> u8 {
        self.slots.disk_slot().unwrap_or(0) as u8
    }
}

impl Hw {
    /// Language Card 스위치 ($C080+n): 비트 3 = 뱅크, 비트 0·1 = 읽기 RAM/ROM 과 쓰기 허용.
    /// 쓰기 허용은 홀수 주소를 연속 두 번 "읽어야" 켜진다
    fn lc_switch(&mut self, lo: u8, write: bool) {
        self.lc_bank2 = lo & 8 == 0;
        self.lc_read = matches!(lo & 3, 0 | 3);
        if lo & 1 != 0 {
            if write {
                self.lc_prewrite = false;
            } else {
                self.lc_write |= self.lc_prewrite;
                self.lc_prewrite = true;
            }
        } else {
            self.lc_write = false;
            self.lc_prewrite = false;
        }
    }

    fn lc_index(&self, a: u16) -> usize {
        if a >= 0xE000 { 8192 + usize::from(a - 0xE000) } else { usize::from(a - 0xD000) + if self.lc_bank2 { 4096 } else { 0 } }
    }

    /// //e: $0000~$BFFF 가 보조 메모리 쪽인지 (ALTZP, RAMRD/RAMWRT, 80STORE + PAGE2)
    fn in_aux(&self, a: u16, write: bool) -> bool {
        if a < 0x200 {
            return self.altzp;
        }
        if self.mode.s80store && ((0x400..0x800).contains(&a) || (self.mode.hires && (0x2000..0x4000).contains(&a))) {
            return self.mode.page2;
        }
        if write { self.ramwrt } else { self.ramrd }
    }

    /// //e 의 $C000~$C01F: 쓰기 = MMU·IOU 스위치, $C011~$C01F = 상태
    fn iie_io(&mut self, lo: u8, write: bool) -> u8 {
        if lo < 0x10 {
            if !write {
                return self.kbd;
            }
            let on = lo & 1 != 0;
            match lo >> 1 {
                0 => self.mode.s80store = on,
                1 => self.ramrd = on,
                2 => self.ramwrt = on,
                3 => self.intcxrom = on,
                4 => self.altzp = on,
                5 => self.slotc3rom = on,
                6 => self.mode.col80 = on,
                _ => self.mode.altchar = on,
            }
            return 0;
        }
        // $C010~$C01F 는 어디에 써도 키 스트로브를 지운다 (상태 읽기와 다름)
        if write {
            self.kbd &= 0x7F;
            return 0;
        }
        let k = self.kbd & 0x7F;
        let f = match lo {
            0x10 => {
                self.kbd &= 0x7F;
                self.akd
            }
            0x11 => self.lc_bank2,
            0x12 => self.lc_read,
            0x13 => self.ramrd,
            0x14 => self.ramwrt,
            0x15 => self.intcxrom,
            0x16 => self.altzp,
            0x17 => self.slotc3rom,
            0x18 => self.mode.s80store,
            // 1 = 화면 그리는 중, 0 = 수직 귀선
            0x19 => (self.cycles - self.frame_start) % CYCLES_FRAME < HEIGHT as u64 * CYCLES_LINE,
            0x1A => self.mode.text,
            0x1B => self.mode.mixed,
            0x1C => self.mode.page2,
            0x1D => self.mode.hires,
            0x1E => self.mode.altchar,
            _ => self.mode.col80,
        };
        k | (u8::from(f) << 7)
    }

    fn io(&mut self, a: u16, write: bool, v: u8) -> u8 {
        let lo = a as u8;
        if self.system == System::CPlus
            && let Some(r) = self.accel_io(lo, write, v)
        {
            return r;
        }
        if self.system.is_iic()
            && let Some(r) = self.iic_io(lo, write, v)
        {
            return r;
        }
        if self.system.is_laser()
            && let Some(r) = self.laser_io(lo, write, v)
        {
            return r;
        }
        if self.system.is_e() && lo < 0x20 {
            return self.iie_io(lo, write);
        }
        match lo >> 4 {
            0x0 => return self.kbd,
            0x1 => {
                self.kbd &= 0x7F;
                return self.kbd;
            }
            0x2 => self.tape.toggle(self.cycles),
            0x3 => {
                self.speaker = !self.speaker;
                if self.ntoggles < MAX_TOGGLES {
                    self.toggles[self.ntoggles] = (self.cycles - self.frame_start) as u32;
                    self.ntoggles += 1;
                }
            }
            0x5 => {
                let on = lo & 1 != 0;
                match lo & 0x0F {
                    0 | 1 => self.mode.text = on,
                    2 | 3 => self.mode.mixed = on,
                    4 | 5 => self.mode.page2 = on,
                    6 | 7 => self.mode.hires = on,
                    _ => {
                        self.annunciator[usize::from(lo >> 1) & 3] = on;
                        // //e: $C05E = 더블 해상도 켬, $C05F = 끔
                        if lo & 0x0E == 0x0E && self.system.is_e() {
                            self.mode.dhires = !on;
                        }
                    }
                }
            }
            0x6 => {
                return match lo & 7 {
                    n @ 1..=3 => u8::from(self.buttons[usize::from(n) - 1]) << 7,
                    n @ 4..=7 => {
                        let t = self.cycles - self.paddle_start;
                        u8::from(t < u64::from(self.paddles[usize::from(n) - 4]) * 11) << 7
                    }
                    _ => u8::from(self.tape.read(self.cycles)) << 7,
                };
            }
            0x7 => {
                self.paddle_start = self.cycles;
                if write {
                    self.ramworks(lo, v);
                }
            }
            0x8..=0xF => return self.slot_io(lo, write, v),
            _ => {}
        }
        0
    }

    fn paddle_bit(&self, n: usize) -> u8 {
        let t = self.cycles - self.paddle_start;
        u8::from(t < u64::from(self.paddles[n]) * 11) << 7
    }

    /// //c 만의 `$C0xx`. `None` 이면 //e 와 같은 처리
    fn iic_io(&mut self, lo: u8, write: bool, v: u8) -> Option<u8> {
        let k = self.kbd & 0x7F;
        let bit = |on: bool| u8::from(on) << 7;
        let c = &mut self.iic;
        Some(match lo {
            0x15 | 0x17 if !write => {
                c.irq &= !iic::IRQ_XY;
                k | bit(if lo == 0x15 { c.sw.xirq } else { c.sw.yirq })
            }
            0x19 if !write => k | bit(c.irq & iic::IRQ_VBL != 0),
            0x40 => bit(c.sw.xymask),
            0x41 => bit(c.sw.vblmask),
            0x42 => bit(c.sw.x0edge),
            0x43 => bit(c.sw.y0edge),
            0x48 => {
                (c.sw.xirq, c.sw.yirq) = (false, false);
                c.irq &= !iic::IRQ_XY;
                0
            }
            // 40/80 단추는 올라온 채
            0x60 | 0x68 => 0,
            0x63 | 0x6B => bit(!c.button),
            0x66 | 0x6E => bit(c.sw.mx1),
            0x67 | 0x6F => bit(c.sw.my1),
            0x64 | 0x6C => self.paddle_bit(0),
            0x65 | 0x6D => self.paddle_bit(1),
            0x20..0x30 => {
                c.sw.romsw = !c.sw.romsw;
                if !c.sw.romsw {
                    (c.plus.mig_page, self.disk.int35, self.disk.sel35) = (0, false, false);
                }
                0
            }
            0x44..0x50 => 0,
            0x58..0x60 if !c.sw.ioudis => {
                match lo {
                    0x58 => c.sw.xymask = false,
                    0x59 => c.sw.xymask = true,
                    0x5A => {
                        c.sw.vblmask = false;
                        c.irq &= !iic::IRQ_VBL;
                    }
                    0x5B => c.sw.vblmask = true,
                    0x5C => c.sw.x0edge = false,
                    0x5D => c.sw.x0edge = true,
                    0x5E => c.sw.y0edge = false,
                    _ => c.sw.y0edge = true,
                }
                0
            }
            0x70..0x80 => {
                c.irq &= !iic::IRQ_VBL;
                self.paddle_start = self.cycles;
                match (lo >= 0x78, write) {
                    (false, _) => 0,
                    (true, true) => {
                        c.sw.ioudis = lo & 1 == 0;
                        0
                    }
                    (true, false) => bit(if lo & 1 != 0 { self.mode.dhires } else { c.sw.ioudis }),
                }
            }
            // 슬롯 1~5 자리: 직렬 포트 2개만
            0x98..0x9C => {
                // 포트 1 (프린터) 에 보낸 글자
                if write && lo == 0x98 && self.slots.card[1] == Card::Builtin {
                    self.cards.out[0].put(v);
                }
                self.iic.acia(0, lo & 3, write, v)
            }
            0xA8..0xAC => c.acia(1, lo & 3, write, v),
            0x90..0xE0 => 0,
            _ => return None,
        })
    }

    /// Laser 128 만의 `$C0xx`. `None` 이면 //e 와 같은 처리
    fn laser_io(&mut self, lo: u8, write: bool, v: u8) -> Option<u8> {
        let bit = |on: bool| u8::from(on) << 7;
        let (c, l) = (&mut self.iic, &mut self.laser);
        let fast = self.system != System::Laser;
        if lo >= 0x90 {
            l.touch((lo >> 4) - 8, self.cycles);
        }
        if lo >> 4 == 3 {
            l.touch_speaker(self.cycles);
        }
        Some(match lo {
            // 40/80 스위치는 80 쪽: 40 쪽이면 펌웨어가 80열 ROM($C300)을 꺼 버린다
            0x60 if !write => 0,
            0x63 if !write => bit(!c.button),
            0x66 if !write => bit(c.sw.mx1),
            0x67 if !write => bit(c.sw.my1),
            0x70..0x80 => {
                if write {
                    c.irq &= !iic::IRQ_VBL;
                }
                match lo {
                    0x74 if write && fast => l.speed = v,
                    0x78 if self.system == System::LaserEx2 => {
                        if !write {
                            return Some(l.clock.read());
                        }
                        l.clock.write(v);
                    }
                    _ => return None,
                }
                0
            }
            // 프린터는 아직 잇지 않아 보낸 글자를 버린다
            0x90..0x98 => 0,
            0x98..0x9C => c.acia(0, lo & 3, write, v),
            0xA8..0xAC => c.acia(1, lo & 3, write, v),
            0xC0..0xD0 => {
                let s = &mut c.sw;
                match (lo & 15, write) {
                    (0 | 1, true) => s.x0edge = lo & 1 != 0,
                    (2 | 3, true) => s.y0edge = lo & 1 != 0,
                    (4 | 5, true) => s.xymask = lo & 1 != 0,
                    (6, true) => {
                        s.vblmask = false;
                        c.irq &= !iic::IRQ_VBL;
                    }
                    (7, true) => s.vblmask = true,
                    (15, true) => {
                        (s.xirq, s.yirq) = (false, false);
                        c.irq &= !iic::IRQ_XY;
                    }
                    (8, false) => return Some(bit(s.x0edge)),
                    (9, false) => return Some(bit(s.y0edge)),
                    (10, false) => return Some(bit(s.xymask)),
                    (11, false) => return Some(bit(s.vblmask)),
                    (12, false) => return Some(bit(s.xirq)),
                    (13, false) => return Some(bit(s.yirq)),
                    (14, false) => return Some(bit(c.irq & iic::IRQ_VBL != 0)),
                    _ => {}
                }
                0
            }
            0xD0..0xD4 if !l.orig => l.ram_io(lo & 3, write, v),
            0xE8 | 0xE9 => {
                l.fdc_on = lo & 1 != 0;
                return None;
            }
            // 펌웨어는 여기로 슬롯 7 의 ROM 뱅크와 3.5 드라이브를 고른다 (MAME 의 $CFF8 이 아님).
            // Q7 이 높으면 디스크에 쓸 바이트다
            0xED if write && !l.orig && !self.disk.q7 => {
                l.udc = v;
                self.disk.off525 = self.system == System::LaserEx2 && v & 4 != 0;
                return None;
            }
            _ => return None,
        })
    }

    /// Laser 128 의 `$C100~$CFFF` 읽기 (쓰기도 슬롯을 고르는 일은 같다)
    fn laser_rom(&mut self, a: u16) -> u8 {
        let own = self.cxrom[usize::from(a - 0xC000)];
        let l = &mut self.laser;
        let n = (a >> 8) as u8 & 15;
        if n < 8 && !self.intcxrom {
            if n == 3 && !self.slotc3rom {
                self.intc8rom = true;
                return own;
            }
            if !l.builtin(self.system, n) {
                return if n == 7 && self.hdd.present() { self.hdd.rom[usize::from(a & 0xFF)] } else { self.floating_bus() };
            }
            l.touch(n, self.cycles);
            if l.c8slot == 0 {
                l.c8slot = n;
            }
        }
        let v = if self.intcxrom || (n >= 8 && self.intc8rom) { Some(own) } else { l.slot_rom(&self.iic.rom2, a) };
        if a == 0xCFFF {
            self.intc8rom = false;
            if !self.intcxrom {
                l.c8slot = 0;
            }
        }
        v.unwrap_or_else(|| self.floating_bus())
    }

    /// `$C0F0~$C0FF`: 하드 디스크 카드
    fn hdd_io(&mut self, lo: u8, write: bool) -> u8 {
        match lo & 15 {
            0 => self.hdd.pending |= write,
            4 if write => {
                // 자동 시작 ROM 이 슬롯을 내려가며 찾는 중이고 드라이브 1 에 디스크가 있으면 플로피가 먼저 (고를 수 있음)
                if self.floppy_first && self.floppy_waits() {
                    self.hdd.err = hdd::ERR_NO_DEVICE;
                } else {
                    self.hdd.pending = true;
                }
            }
            1 | 4 => {}
            2 => return self.hdd.x,
            3 => return self.hdd.y,
            _ => return self.floating_bus(),
        }
        self.hdd.err
    }

    /// 하드 디스크를 넣고 뺀 것을 SmartPort 에 알린다
    fn attach(&mut self) {
        self.disk.port.attached = self.hdd.units.map(|u| self.system.is_iic() && u.is_some());
    }

    /// 기다리는 하드 디스크 명령을 처리한다 (DMA 처럼 한 번에)
    fn hdd_run(&mut self, io: &mut dyn BlockIo) {
        self.hdd.pending = false;
        let z = &self.ram;
        let q = hdd::Request { command: z[0x42], unit: z[0x43], buffer: u16::from_le_bytes([z[0x44], z[0x45]]), block: u32::from(u16::from_le_bytes([z[0x46], z[0x47]])) };
        let mut card = core::mem::replace(&mut self.hdd, hdd::Card::new());
        card.run(&q, self.cycles, self, io);
        self.hdd = card;
    }

    /// //c·//c+: 3.5 드라이브와 SmartPort 하드 디스크의 블록을 읽고 쓴다
    fn port_run(&mut self, io: &mut dyn BlockIo) {
        // 켤 때 $C500 부터 찾는 중이고 5.25 에 디스크가 있으면 하드는 한 번 사양한다 (슬롯 7 카드와 같음)
        let scanning = self.system == System::CPlus && self.ram[0] == 0 && self.ram[1] == 0xC5 && self.disk.d[0].loaded;
        self.disk.port.scanning = scanning;
        self.disk.service(&self.hdd.units, io);
        self.hdd.touch(&mut self.disk.port.busy, self.cycles);
    }

    /// 떠 있는 버스: 비디오 회로가 이 사이클에 읽는 바이트 (근사)
    fn floating_bus(&self) -> u8 {
        let t = (self.cycles - self.frame_start) % CYCLES_FRAME;
        let line = (t / CYCLES_LINE) as usize % HEIGHT;
        let h = (t % CYCLES_LINE).saturating_sub(25) as usize;
        let textmode = self.mode.text || (self.mode.mixed && line >= 160);
        let page2 = self.mode.page2;
        let a = if !textmode && self.mode.hires {
            0x2000 + if page2 { 0x2000 } else { 0 } + (line & 7) * 0x400 + ((line >> 3) & 7) * 0x80 + (line >> 6) * 0x28 + h
        } else {
            let row = line >> 3;
            0x400 + if page2 { 0x400 } else { 0 } + (row & 7) * 0x80 + (row >> 3) * 0x28 + h
        };
        self.ram[a]
    }
}

impl Hw {
    /// 버스 접근 하나. `cycles` 는 늘 1 MHz 시간이라 //c+ 가 빠를 때는 네 번에 하나씩 간다
    fn tick(&mut self) {
        if self.system.is_laser() {
            self.cycles += u64::from(self.laser.tick(self.cycles));
            return;
        }
        if self.system == System::CPlus && self.iic.plus.turbo(self.cycles) {
            self.iic.plus.frac += 1;
            if self.iic.plus.frac < 4 {
                return;
            }
            self.iic.plus.frac = 0;
        }
        self.cycles += 1;
    }

    /// //c+ 의 MIG 창 (ROM 둘째 뱅크의 $CCxx·$CExx)
    fn mig_window(&self, a: u16) -> bool {
        self.system == System::CPlus && self.iic.sw.romsw && matches!(a >> 8, 0xCC | 0xCE)
    }

    fn mig_read(&mut self, a: u16) -> u8 {
        let at = a - 0xCC00;
        match at {
            0x240..0x260 => self.disk.hdsel = false,
            0x260..0x280 => self.disk.hdsel = true,
            _ => {}
        }
        self.iic.plus.mig_ram_io(at, None).unwrap_or_else(|| self.floating_bus())
    }

    fn mig_write(&mut self, a: u16, v: u8) {
        match a - 0xCC00 {
            0x40 => self.disk.iwm_reset(),
            0x80..0xA0 => self.disk.int35 = true,
            0xC0..0xE0 => self.disk.int35 = false,
            0x240..0x260 => self.disk.sel35 = false,
            0x260..0x280 => self.disk.sel35 = true,
            at => {
                self.iic.plus.mig_ram_io(at, Some(v));
            }
        }
    }

    /// //c+ 의 가속기: 느려질 곳을 살피고, 풀려 있으면 $C058~$C05F 읽기에 답한다
    fn accel_io(&mut self, lo: u8, write: bool, v: u8) -> Option<u8> {
        let now = self.cycles;
        self.iic.plus.touch(lo, now);
        if write {
            if (0x5A..0x60).contains(&lo) {
                self.iic.plus.write(lo, v);
            }
            return None;
        }
        let a = &self.iic.plus;
        if !a.unlocked {
            return None;
        }
        Some(match lo {
            0x58 => 0xC0,
            0x59 => 0x20,
            0x5A | 0x5D | 0x5F => 0,
            0x5B => 0x03 | u8::from(now < a.slow_until) << 3 | u8::from(!a.fast) << 4 | u8::from(a.gameio & 0x80 != 0) << 5 | ((now >> 9) as u8 & 1) << 7,
            0x5C => a.slotspk,
            0x5E => {
                u8::from(self.altzp) << 7
                    | u8::from(self.ramrd) << 6
                    | u8::from(self.ramwrt) << 5
                    | u8::from(self.mode.s80store) << 4
                    | u8::from(self.mode.hires) << 3
                    | u8::from(self.mode.page2) << 2
                    | u8::from(!self.lc_bank2) << 1
                    | u8::from(!self.lc_read)
            }
            _ => return None,
        })
    }
}

impl Bus for Hw {
    fn read(&mut self, a: u16) -> u8 {
        self.tick();
        // //c: 슬롯이 없어 $C100~$FFFF 는 늘 내장 ROM
        if self.system.is_iic() {
            return match a {
                0x0000..0xC000 => if self.in_aux(a, false) { self.aux[usize::from(a)] } else { self.ram[usize::from(a)] },
                0xC000..0xC100 => self.io(a, false, 0),
                0xD000.. if self.lc_read => if self.altzp { self.aux_lc[self.lc_index(a)] } else { self.lc[self.lc_index(a)] },
                _ if self.mig_window(a) => self.mig_read(a),
                _ if self.iic.sw.romsw && self.iic.rom32 => self.iic.rom2[usize::from(a - 0xC000)],
                0xD000.. => self.rom[usize::from(a - 0xD000)],
                _ => self.cxrom[usize::from(a - 0xC000)],
            };
        }
        if self.system.is_e() {
            match a {
                0x0000..0xC000 => return if self.in_aux(a, false) { self.aux_load(usize::from(a)) } else { self.ram[usize::from(a)] },
                0xC100..0xD000 if self.system.is_laser() => return self.laser_rom(a),
                0xC100..0xD000 => {
                    if a == 0xCFFF {
                        self.intc8rom = false;
                    }
                    let own = self.cxrom[usize::from(a - 0xC000)];
                    if a >= 0xC800 {
                        return if self.intcxrom || self.intc8rom { own } else { self.floating_bus() };
                    }
                    if self.intcxrom {
                        return own;
                    }
                    // 슬롯 3 = 내장 80열 펌웨어
                    if a >> 8 == 0xC3 && !self.slotc3rom {
                        self.intc8rom = true;
                        return own;
                    }
                }
                0xD000.. if self.lc_read && self.altzp => return self.aux_load(0xC000 + self.lc_index(a)),
                _ => {}
            }
        }
        match a {
            0x0000..0xC000 => self.ram[usize::from(a)],
            0xC000..0xC100 => self.io(a, false, 0),
            0xC100..0xC800 => self.slot_rom(a),
            0xC800..0xD000 => self.c8_read(a),
            0xD000.. => {
                if self.lc_read {
                    self.lc_load(self.lc_index(a))
                } else {
                    self.rom[usize::from(a - 0xD000)]
                }
            }
        }
    }

    fn write(&mut self, a: u16, v: u8) {
        self.tick();
        // 잠금 풀기는 $5A 쓰기가 잇달아야 한다
        if self.system == System::CPlus && !(a == 0xC05A && v == 0x5A) {
            self.iic.plus.stage = 0;
        }
        if self.system.is_e() {
            match a {
                0x0000..0xC000 if self.in_aux(a, true) => {
                    self.aux_store(usize::from(a), v);
                    return;
                }
                0xC100..0xD000 if self.system.is_iic() => {
                    if self.mig_window(a) {
                        self.mig_write(a, v);
                    }
                    return;
                }
                0xC100..0xD000 if self.system.is_laser() => {
                    // 슬롯 7 컨트롤러의 RAM
                    if (0xC800..0xCC00).contains(&a) && !self.intcxrom && !self.intc8rom && self.laser.c8slot == 7 {
                        self.laser.ram7[usize::from(a - 0xC800)] = v;
                    }
                    self.laser_rom(a);
                    return;
                }
                0xC100..0xD000 => {
                    if a == 0xCFFF {
                        self.intc8rom = false;
                    }
                    if a >> 8 == 0xC3 && !self.slotc3rom {
                        self.intc8rom = true;
                    } else if a < 0xC800 && !self.intcxrom {
                        self.slot_write(a, v);
                    }
                    return;
                }
                0xD000.. if self.lc_write && self.altzp => {
                    self.aux_store(0xC000 + self.lc_index(a), v);
                    return;
                }
                _ => {}
            }
        }
        match a {
            0x0000..0xC000 => self.ram[usize::from(a)] = v,
            0xC000..0xC100 => {
                self.io(a, true, v);
            }
            0xC100..0xC800 => self.slot_write(a, v),
            0xC800..0xD000 => self.c8_write(a, v),
            0xD000.. if self.lc_write => self.lc_store(self.lc_index(a), v),
            _ => {}
        }
    }
}

/// 하드 디스크의 DMA: 스위치를 건드리지 않고 사이클도 세지 않는다. I/O 자리는 읽으면 0, 쓰면 버림
impl hdd::Dma for Hw {
    fn load(&mut self, a: u16) -> u8 {
        if (0xC000..0xD000).contains(&a) {
            return 0;
        }
        let now = self.cycles;
        let v = self.read(a);
        self.cycles = now;
        v
    }
    fn store(&mut self, a: u16, v: u8) {
        if !(0xC000..0xD000).contains(&a) {
            let now = self.cycles;
            self.write(a, v);
            self.cycles = now;
        }
    }
}

/// Apple II 한 대. 배열이 커서 스택이 작은 곳에서는 만들지 않는다 (디스크 두 장과 Laser 의 확장 RAM 포함 약 1.8 MB)
pub struct Machine {
    pub cpu: Cpu,
    hw: Hw,
    charrom: [u8; 2048],
    vidrom: [u8; 4096],
    frame: [u8; WIDTH * HEIGHT],
    frames: u32,
    speaker_at_start: bool,
    /// 다음 소리 표본의 시작 (프레임 시작 기준, 사이클 × 65536)
    sample_fx: i64,
}

/// 내장 글꼴로 만든 문자 ROM (진짜 341-0036 이 없을 때)
fn builtin_charrom() -> [u8; 2048] {
    let mut c = [0; 2048];
    for i in 0..64 {
        // 화면 코드 & $3F → 글자
        let ascii = if i < 0x20 { 0x40 + i } else { i };
        for r in 0..7 {
            c[i * 8 + r] = font::FONT[ascii - 0x20][r] << 1;
        }
    }
    c
}

/// 내장 글꼴로 만든 //e 문자 ROM (진짜 342-0133/0265 가 없을 때). 값은 뒤집혀 있고 비트 0 = 왼쪽. 소문자는 대문자 모양
pub(crate) fn builtin_vidrom(system: System) -> [u8; 4096] {
    let mut v = [0; 4096];
    for (c, glyph) in v.as_chunks_mut::<8>().0.iter_mut().enumerate() {
        let mouse = (matches!(system, System::Enhanced | System::C | System::CPlus) || system.is_laser()) && (0x40..0x60).contains(&c);
        for (r, out) in glyph.iter_mut().enumerate() {
            let low = c & 0x3F;
            let ascii = if low < 0x20 { 0x40 + low } else { low };
            let bits = if mouse || r >= 7 { 0 } else { font::FONT[ascii - 0x20][r] };
            // 5점을 7점 칸 가운데로, 비트 0 = 왼쪽
            let rev = (0..5).filter(|k| bits & (0x10 >> k) != 0).fold(0u8, |x, k| x | 1 << (k + 1));
            *out = if c < 0x80 && !mouse { rev } else { !rev };
        }
    }
    v
}

impl Machine {
    /// ROM 없이 만든다 (대체 ROM, 내장 글꼴). 이어서 [`Self::power_on`]
    pub fn new() -> Self {
        Self {
            cpu: Cpu::new(Model::Nmos6502),
            hw: Hw {
                system: System::Plus,
                aux: [0; 0xC000],
                aux_lc: [0; 0x4000],
                cxrom: [0; 0x1000],
                ramrd: false,
                ramwrt: false,
                intcxrom: false,
                altzp: false,
                slotc3rom: false,
                intc8rom: false,
                akd: false,
                ram: [0; 0xC000],
                rom: *ALTROM,
                lc: [0; 0x4000],
                lc_read: false,
                lc_bank2: true,
                lc_write: true,
                lc_prewrite: false,
                mode: Mode { text: true, ..Mode::default() },
                annunciator: [false; 4],
                kbd: 0,
                queue: [0; KEY_QUEUE],
                queued: 0,
                buttons: [false; 3],
                paddles: [255; 4],
                paddle_start: 0,
                speaker: false,
                toggles: [0; MAX_TOGGLES],
                ntoggles: 0,
                cycles: 0,
                frame_start: 0,
                disk: Disk2::new(),
                disk_b: Disk2::new(),
                disk_rom: bootrom::make(),
                real_disk_rom: false,
                hdd: hdd::Card::new(),
                floppy_first: true,
                iic: Iic::new(),
                tape: Tape::new(),
                laser: Laser::new(),
                slots: Slots::standard(System::Plus),
                cards: Cards::new(),
            },
            charrom: builtin_charrom(),
            vidrom: builtin_vidrom(System::Plus),
            frame: [0; WIDTH * HEIGHT],
            frames: 0,
            speaker_at_start: false,
            sample_fx: 0,
        }
    }

    pub fn system(&self) -> System {
        self.hw.system
    }

    /// 기종을 바꾼다: ROM 은 처음 것으로, 디스크는 뺀다 (저장은 부르는 쪽이 먼저). 이어서 ROM 을 넣고 [`Self::power_on`]
    pub fn set_system(&mut self, system: System) {
        self.hw.system = system;
        self.hw.tape.stop();
        self.hw.tape.rebase(0);
        self.hw.laser.power_on();
        self.set_slots(Slots::standard(system));
        self.hw.rom = *ALTROM;
        self.hw.cxrom = [0; 0x1000];
        self.hw.disk_rom = bootrom::make();
        self.hw.real_disk_rom = false;
        self.eject_disk(0);
        self.eject_disk(1);
        self.hw.hdd = hdd::Card::new();
        self.hw.attach();
        self.hw.disk.port.reset();
        self.eject_35(0);
        self.eject_35(1);
        let c = &mut self.hw.iic;
        (c.rom32, c.sw, c.button, c.acia_cmd, c.acia_ctl) = (false, iic::Switches::default(), false, [0; 2], [0; 2]);
        c.reset(true);
        (c.plus.mig_ram, c.plus.mig_page, c.plus.frac) = ([0; 0x800], 0, 0);
        (self.hw.disk.int35, self.hw.disk.sel35) = (false, false);
        self.hw.disk.off525 = false;
        self.hw.disk.iwm = system.is_iic() || system.is_laser();
        self.hw.disk.iwm_reset();
        self.charrom = builtin_charrom();
        self.vidrom = builtin_vidrom(system);
        self.hw.mode = Mode { text: true, mono: self.hw.mode.mono, sharp: self.hw.mode.sharp, iie: system.is_e(), ..Mode::default() };
        self.cpu = Cpu::new(system.cpu());
        (self.hw.cycles, self.hw.frame_start, self.hw.paddle_start, self.sample_fx) = (0, 0, 0, 0);
    }

    /// ROM 을 넣는다. ][+: 12 KB, 또는 16·20·32 KB 파일의 끝 12 KB. //e: 16·32 KB 파일의 끝 16 KB.
    /// //c: 16 KB, 또는 32 KB (앞 = 뱅크 1, 뒤 = 뱅크 2). Laser: 32 KB, 내용으로 기종도 본다. 맞지 않으면 `false`
    pub fn load_rom(&mut self, image: &[u8]) -> bool {
        if self.hw.system.is_laser() {
            let Some((_, orig)) = laser::identify(image).filter(|&(s, _)| s == self.hw.system) else { return false };
            self.hw.laser.orig = orig;
            self.hw.cxrom.copy_from_slice(&image[..0x1000]);
            self.hw.rom.copy_from_slice(&image[0x1000..0x4000]);
            self.hw.iic.rom2.copy_from_slice(&image[0x4000..]);
            return true;
        }
        if self.hw.system.is_e() {
            if !matches!(image.len(), 0x4000 | 0x8000) {
                return false;
            }
            let first = if self.hw.system.is_iic() { 0 } else { image.len() - 0x4000 };
            let (cx, rom) = image[first..first + 0x4000].split_at(0x1000);
            if self.hw.system.is_iic() {
                self.hw.iic.rom32 = image.len() == 0x8000;
                self.hw.iic.rom2.copy_from_slice(&image[image.len() - 0x4000..]);
            }
            self.hw.cxrom.copy_from_slice(cx);
            self.hw.rom.copy_from_slice(rom);
            return true;
        }
        if !matches!(image.len(), 0x3000 | 0x4000 | 0x5000 | 0x8000) {
            return false;
        }
        self.hw.rom.copy_from_slice(&image[image.len() - 0x3000..]);
        true
    }

    /// Grappler+ 로 그림 인쇄를 시켰으면 그 쪽(참 = 2 쪽)의 고해상도 화면을 흑백 점으로 그린다
    pub fn take_printer_picture(&mut self, out: &mut [u8; WIDTH * HEIGHT]) -> bool {
        let Some(page2) = self.hw.cards.grappler.take_dump() else { return false };
        let mode = Mode { text: false, hires: true, mono: true, page2, ..Mode::default() };
        let source = video::Source { ram: &self.hw.ram, aux: &self.hw.aux, charrom: &self.charrom, vidrom: &self.vidrom };
        for (y, line) in out.chunks_mut(WIDTH).enumerate() {
            video::line(&source, mode, y, line);
        }
        true
    }

    /// MIDI 카드가 보낸 바이트를 꺼낸다
    pub fn take_midi(&mut self, out: &mut [u8]) -> usize {
        self.hw.cards.midi.take(out)
    }

    /// MIDI 로 들어온 바이트
    pub fn midi_in(&mut self, b: u8) {
        self.hw.cards.midi.receive(b);
    }

    /// Uthernet 카드의 일을 처리한다 (화면 프레임마다)
    pub fn service_net(&mut self, net: &mut dyn crate::uthernet::NetPort) {
        if self.hw.slots.has(Card::Uthernet) {
            self.hw.cards.net.service(net);
        }
    }

    /// ][+ 80칸 카드의 펌웨어 (Videx Videoterm 1 KB)
    pub fn load_videx_rom(&mut self, image: &[u8]) -> bool {
        self.hw.cards.vx.load_rom(image)
    }

    /// 80칸 카드의 글자 ROM (2 KB)
    pub fn load_videx_chars(&mut self, image: &[u8]) -> bool {
        self.hw.cards.vx.load_chars(image)
    }

    /// 문자 ROM. ][+: 341-0036 의 앞 512 바이트 (64 글자). //e: 342-0133/0265 4 KB. Laser: 그것 또는 VT27-0706-0 8 KB
    pub fn load_char_rom(&mut self, image: &[u8]) -> bool {
        if self.hw.system.is_laser()
            && let Ok(rom) = <&[u8; 0x2000]>::try_from(image)
        {
            self.vidrom = laser::char_rom(rom);
            return true;
        }
        if self.hw.system.is_e() {
            let Ok(rom) = <&[u8; 4096]>::try_from(image) else { return false };
            self.vidrom = *rom;
            return true;
        }
        if !(512..=4096).contains(&image.len()) {
            return false;
        }
        for (d, s) in self.charrom.iter_mut().zip(&image[..512]) {
            *d = s & 0x7F;
        }
        true
    }

    /// 진짜 Disk II 부트 ROM (P5, 256 바이트). 크기가 다르면 `false`
    pub fn load_disk_rom(&mut self, image: &[u8]) -> bool {
        let Ok(rom) = <&[u8; 256]>::try_from(image) else { return false };
        self.hw.disk_rom = *rom;
        self.hw.real_disk_rom = true;
        true
    }

    /// 드라이브 0·1 은 첫 Disk II (또는 붙박이), 2·3 은 둘째 카드
    fn unit(&self, drive: usize) -> &Disk2 {
        if drive & 2 != 0 { &self.hw.disk_b } else { &self.hw.disk }
    }

    fn unit_mut(&mut self, drive: usize) -> &mut Disk2 {
        if drive & 2 != 0 { &mut self.hw.disk_b } else { &mut self.hw.disk }
    }

    /// 드라이브(0~3)에 디스크 이미지를 넣는다. 크기가 다르면 `false` 이고 먼저 있던 디스크는 그대로
    pub fn insert_disk(&mut self, drive: usize, image: &[u8], order: Order, write_protect: bool) -> bool {
        self.hw.slots.has_drive(self.hw.system, drive) && self.unit_mut(drive).insert(drive & 1, image, order, write_protect)
    }

    pub fn set_write_protect(&mut self, drive: usize, write_protect: bool) {
        self.unit_mut(drive).protect(drive & 1, write_protect);
    }

    pub fn eject_disk(&mut self, drive: usize) {
        self.unit_mut(drive).eject(drive & 1);
    }

    pub fn disk_loaded(&self, drive: usize) -> bool {
        self.unit(drive).d[drive & 1].loaded
    }

    /// 넣은 뒤로 바뀐 내용이 있고 아직 저장하지 않았는지
    pub fn disk_dirty(&self, drive: usize) -> bool {
        self.unit(drive).d[drive & 1].dirty
    }

    /// 넣을 때의 형식으로 이미지를 만든다. 섹터를 못 읽으면 `None`
    pub fn disk_image(&self, drive: usize, out: &mut [u8]) -> Option<usize> {
        self.unit(drive).save(drive & 1, out)
    }

    /// `.woz` 처럼 원래 파일에 덧써야 하는 디스크면 그 파일 길이
    pub fn disk_patch_len(&self, drive: usize) -> Option<usize> {
        self.unit(drive).patch_len(drive & 1)
    }

    /// 저장이 끝났다고 표시
    pub fn disk_saved(&mut self, drive: usize) {
        self.unit_mut(drive).d[drive & 1].dirty = false;
    }

    pub fn tape(&self) -> &Tape {
        &self.hw.tape
    }

    pub fn tape_mut(&mut self) -> &mut Tape {
        &mut self.hw.tape
    }

    /// 모터가 도는 드라이브 (비트 0 = 드라이브 1)
    /// 하드 디스크 이미지를 넣는다. 블록이 없거나 드라이브 번호가 틀리면 `false`
    pub fn insert_hdd(&mut self, unit: usize, blocks: u32, protect: bool) -> bool {
        if !self.takes_hdd() {
            return false;
        }
        // 하드 디스크 카드가 꽂혀 있어야 한다 (//c 는 SmartPort 하드)
        let Some(u) = self.hw.hdd.units.get_mut(unit).filter(|_| blocks > 0 && (self.hw.system.is_iic() || self.hw.slots.has(Card::HardDisk))) else { return false };
        *u = Some(hdd::Unit { blocks: blocks.min(hdd::MAX_BLOCKS), protect });
        self.hw.attach();
        true
    }

    /// 하드 디스크를 달 수 있는지: //c 는 SmartPort 가 있는 ROM (판 0·3·4) 일 때만
    pub fn takes_hdd(&self) -> bool {
        // $FBBF = //c 의 ROM 판. $FF 는 SmartPort 가 없는 첫 판
        if self.hw.system == System::LaserEx2 {
            return false;
        }
        self.hw.system != System::C || self.hw.iic.rom32 && self.hw.rom[0xFBBF - 0xD000] != 0xFF
    }

    /// //c+ 내장 3.5 드라이브에 넣는다. 없는 드라이브거나 800 KB 가 아니면 `false`
    /// (//c+ 펌웨어는 블록 자리를 언제나 양면으로 셈해 400 KB 는 둘째 트랙부터 못 읽는다).
    /// 블록은 [`BlockIo`] 의 [`crate::sony::UNIT`] 으로 읽고 쓴다. 먼저 [`Self::flush_35`]
    pub fn insert_35(&mut self, drive: usize, blocks: u32, protect: bool) -> bool {
        self.hw.system == System::CPlus && drive == 0 && blocks == crate::sony::BLOCKS_800K && self.hw.disk.d35[0].insert(blocks, protect)
    }

    pub fn eject_35(&mut self, drive: usize) {
        self.hw.disk.d35[drive & 1].eject();
    }

    pub fn protect_35(&mut self, drive: usize, protect: bool) {
        self.hw.disk.d35[drive & 1].wp = protect;
    }

    /// 아직 이미지에 옮기지 않은 것을 쓴다. 실패하면 `false`
    pub fn flush_35(&mut self, io: &mut dyn BlockIo) -> bool {
        self.hw.disk.flush_35(io)
    }

    /// 펌웨어가 디스크를 꺼냈으면 한 번만 `true`
    pub fn take_ejected_35(&mut self, drive: usize) -> bool {
        self.hw.disk.d35[drive & 1].take_ejected()
    }

    /// 방금 읽거나 쓴 3.5 드라이브 (비트 0 = 1번)
    pub fn active_35(&self) -> u8 {
        self.hw.disk.active_35(self.now())
    }

    pub fn eject_hdd(&mut self, unit: usize) {
        if let Some(u) = self.hw.hdd.units.get_mut(unit) {
            *u = None;
        }
        self.hw.attach();
    }

    /// 하드 디스크가 있어도 드라이브 1 의 디스크로 먼저 부팅할지 (처음 값 = 예)
    pub fn set_floppy_first(&mut self, on: bool) {
        self.hw.floppy_first = on;
    }

    pub fn set_hdd_protect(&mut self, unit: usize, protect: bool) {
        if let Some(Some(u)) = self.hw.hdd.units.get_mut(unit) {
            u.protect = protect;
        }
    }

    /// 방금 읽거나 쓴 하드 디스크 (비트 0 = 1번)
    pub fn hdd_active(&self) -> u8 {
        (0..hdd::UNITS).filter(|&u| self.hw.hdd.units[u].is_some() && self.hw.cycles < self.hw.hdd.busy_until[u]).fold(0, |b, u| b | 1 << u)
    }

    /// 5.25 드라이브의 머리가 움직인 횟수
    pub fn disk_steps(&self) -> u32 {
        self.hw.disk.steps.wrapping_add(self.hw.disk_b.steps)
    }

    pub fn disk_active(&self) -> u8 {
        self.hw.disk.active(self.now()) | self.hw.disk_b.active(self.now()) << 2
    }

    /// 전원 켜기 (콜드 부팅)
    pub fn power_on(&mut self) {
        // 켤 때 RAM 은 $00/$FF 줄무늬, 자동 시작 ROM 이 콜드 스타트하게 $3F4 를 깸
        for (i, b) in self.hw.ram.iter_mut().enumerate() {
            *b = if i & 2 != 0 { 0xFF } else { 0 };
        }
        self.hw.ram[0x3F4] = 0;
        self.hw.mode = Mode { text: true, mono: self.hw.mode.mono, sharp: self.hw.mode.sharp, iie: self.hw.system.is_e(), ..Mode::default() };
        if self.hw.system.is_e() {
            for (i, b) in self.hw.aux.iter_mut().enumerate() {
                *b = if i & 2 != 0 { 0xFF } else { 0 };
            }
            self.hw.aux_lc = [0; 0x4000];
        }
        self.hw.akd = false;
        self.hw.kbd = 0;
        self.hw.queued = 0;
        self.hw.lc = [0; 0x4000];
        (self.hw.lc_read, self.hw.lc_bank2, self.hw.lc_write, self.hw.lc_prewrite) = (false, true, true, false);
        self.hw.iic.reset(true);
        if self.hw.system.is_laser() {
            self.hw.laser.power_on();
        }
        self.hw.cards.reset(self.hw.cycles, true);
        self.reset();
    }

    /// Ctrl+Reset
    pub fn reset(&mut self) {
        // //e: 리셋 선이 MMU·IOU 스위치를 끄고 Language Card 는 ROM 읽기·뱅크 2
        if self.hw.system.is_e() {
            let h = &mut self.hw;
            (h.ramrd, h.ramwrt, h.intcxrom, h.altzp, h.slotc3rom, h.intc8rom) = (false, false, false, false, false, false);
            (h.mode.s80store, h.mode.col80, h.mode.altchar, h.mode.dhires) = (false, false, false, false);
            h.annunciator[3] = true;
            (h.lc_read, h.lc_bank2, h.lc_write, h.lc_prewrite) = (false, true, true, false);
        }
        if self.hw.system.is_iic() {
            self.hw.intcxrom = true;
            self.hw.iic.reset(false);
            self.hw.disk.iwm_reset();
            (self.hw.disk.int35, self.hw.disk.sel35) = (false, false);
            self.hw.disk.port.reset();
            self.hw.disk.port.decline_boot = true;
        }
        if self.hw.system.is_laser() {
            self.hw.iic.reset(false);
            self.hw.laser.reset();
            self.hw.disk.iwm_reset();
            self.hw.disk.off525 = false;
            // 1·2·3 을 누른 채 리셋하면 속도를 고른다: 키보드는 누르고 있는 글자를 되풀이해 보낸다
            if self.hw.akd {
                self.hw.kbd |= 0x80;
            }
        }
        self.hw.cards.reset(self.hw.cycles, false);
        self.cpu.irq = 0;
        self.cpu.reset(&mut self.hw);
    }

    pub fn set_mono(&mut self, mono: bool) {
        self.hw.mode.mono = mono;
    }

    /// 선명 컬러 ([`video::Mode::sharp`])
    pub fn set_sharp(&mut self, sharp: bool) {
        self.hw.mode.sharp = sharp;
    }

    /// 눌린 글자. ][+ 는 소문자가 대문자가 된다. 앞 키를 프로그램이 가져가기 전이면 줄에 세운다
    pub fn key(&mut self, ascii: u8) {
        let c = if self.hw.system.is_e() { ascii } else { ascii.to_ascii_uppercase() } & 0x7F;
        self.hw.akd = true;
        if self.hw.kbd & 0x80 == 0 && self.hw.queued == 0 {
            self.hw.kbd = c | 0x80;
        } else if self.hw.queued < KEY_QUEUE {
            self.hw.queue[self.hw.queued] = c;
            self.hw.queued += 1;
        }
    }

    /// 누른 키를 모두 뗌
    pub fn key_up(&mut self) {
        self.hw.akd = false;
    }

    /// 128EX/2 의 시계에 줄 PC 시계 (1904-01-01 부터의 초, 현지 시각). 프레임마다 부른다
    pub fn set_clock(&mut self, seconds: i64) {
        self.hw.laser.clock.set_now(seconds);
    }

    pub(crate) fn laser_orig(&self) -> bool {
        self.hw.laser.orig
    }

    /// 마우스의 움직임과 단추 (//c·Laser 128 은 내장, 그 밖은 마우스 카드). 마우스가 없으면 `false`
    pub fn mouse(&mut self, dx: i32, dy: i32, button: bool) -> bool {
        if !self.hw.system.is_iic() && !self.hw.system.is_laser() {
            let card = self.hw.slots.has(Card::Mouse);
            if card {
                self.hw.cards.mouse.motion(dx, dy, button);
            }
            return card;
        }
        if self.hw.system.is_iic() && self.hw.slots.card[4] == Card::None {
            return false;
        }
        // 인터럽트는 두 칸에 한 번이라, PC 1칸 = //c 1칸이 되게 두 배. Laser 펌웨어는 한 번에 2 씩 센다
        let gain = if self.hw.system.is_laser() { 1 } else { 2 };
        let c = &mut self.hw.iic;
        c.mcount_x = c.mcount_x.saturating_add(dx.saturating_mul(gain)).clamp(-4096, 4096);
        c.mcount_y = c.mcount_y.saturating_add(dy.saturating_mul(gain)).clamp(-4096, 4096);
        c.button = button;
        true
    }

    /// 게임 단추 0~2 (//e 의 Open Apple = 0, Solid Apple = 1)
    pub fn set_button(&mut self, n: usize, down: bool) {
        if let Some(b) = self.hw.buttons.get_mut(n) {
            *b = down;
        }
    }

    /// 패들 0~3 의 자리 (0~255, 조이스틱은 0 = 왼쪽·1 = 위. 연결 안 된 패들은 255)
    pub fn set_paddle(&mut self, n: usize, v: u8) {
        if let Some(p) = self.hw.paddles.get_mut(n) {
            *p = v;
        }
    }

    /// 지금 [`Self::key`] 로 더 넣을 수 있는 글자 수 (붙여넣기용)
    pub fn key_room(&self) -> usize {
        (KEY_QUEUE - self.hw.queued).saturating_sub(usize::from(self.hw.kbd & 0x80 != 0))
    }

    fn feed_key(&mut self) {
        if self.hw.queued == 0 || self.hw.kbd & 0x80 != 0 {
            return;
        }
        self.hw.kbd = self.hw.queue[0] | 0x80;
        self.hw.queue.copy_within(1.., 0);
        self.hw.queued -= 1;
    }

    /// 한 프레임 (17,030 사이클)
    pub fn run_frame(&mut self) {
        self.run_frame_with(&mut NoBlocks);
    }

    /// 한 프레임. 하드 디스크의 블록은 `io` 로 읽고 쓴다
    pub fn run_frame_with(&mut self, io: &mut dyn BlockIo) {
        self.hw.frame_start = self.now();
        self.speaker_at_start = self.hw.speaker;
        self.hw.ntoggles = 0;
        self.hw.tape.begin_frame(self.hw.cycles);
        self.hw.cards.mb.iter_mut().for_each(|m| m.begin(self.sample_fx));
        self.hw.cards.sam.begin(self.sample_fx);
        self.frames = self.frames.wrapping_add(1);
        self.hw.mode.flash = (self.frames / 16) & 1 != 0;
        for line in 0..LINES {
            if line & 15 == 0 {
                self.feed_key();
            }
            let until = self.hw.frame_start + (line as u64 + 1) * CYCLES_LINE;
            let iic = self.hw.system.is_iic() || self.hw.system.is_laser();
            if iic {
                self.hw.iic.mouse_step();
                // 수직 귀선이 시작될 때 VBL 인터럽트
                if line == HEIGHT && self.hw.iic.sw.vblmask {
                    self.hw.iic.irq |= iic::IRQ_VBL;
                }
            }
            if line == HEIGHT {
                self.cards_vbl();
            }
            let live = !iic && self.hw.cards_live();
            let trap = !iic && !self.hw.real_disk_rom && self.hw.disk.d.iter().any(|d| d.loaded);
            if iic {
                while self.now() < until {
                    self.cpu.irq = self.hw.iic.irq;
                    self.cpu.step(&mut self.hw);
                    if self.hw.disk.pending() {
                        self.hw.port_run(io);
                    }
                    if self.hw.hdd.pending {
                        self.hw.hdd_run(io);
                    }
                }
                self.cpu.irq = self.hw.iic.irq;
            } else if live || trap || self.hw.hdd.present() {
                while self.cpu.cycles < until {
                    if live {
                        if self.hw.cards.z80_on {
                            self.run_z80(until, io);
                            continue;
                        }
                        self.cpu.irq = self.hw.cards_irq();
                    }
                    if !(trap && bootrom::hook(&mut self.cpu, &mut self.hw)) {
                        self.cpu.step(&mut self.hw);
                        if self.hw.hdd.pending {
                            self.hw.hdd_run(io);
                        }
                    }
                }
            } else {
                self.cpu.run(&mut self.hw, until);
            }
            if line < HEIGHT {
                let out = &mut self.frame[line * WIDTH..(line + 1) * WIDTH];
                if self.hw.videx_shown() {
                    self.hw.cards.vx.line(line, self.hw.mode.flash, out);
                } else {
                    let source = video::Source { ram: &self.hw.ram, aux: &self.hw.aux, charrom: &self.charrom, vidrom: &self.vidrom };
                    video::line(&source, self.hw.mode, line, out);
                }
            }
        }
        self.hw.tape.advance(self.hw.cycles);
        self.settle_35(io);
    }

    /// 프레임 끝: 쓰기가 멎은 3.5 디스크를 이미지로
    fn settle_35(&mut self, io: &mut dyn BlockIo) {
        let now = self.now();
        self.hw.disk.settle(now, io);
    }

    /// 1 MHz 시간. //c+ 와 Laser 는 CPU 가 더 빨리 돌 수 있어 버스 쪽 시계를 본다
    fn now(&self) -> u64 {
        if self.hw.system == System::CPlus || self.hw.system.is_laser() { self.hw.cycles } else { self.cpu.cycles }
    }

    /// 지금 CPU 클록 (kHz). //c+ 는 가속기가 켜져 있으면 네 배
    pub fn clock_khz(&self) -> u32 {
        if self.hw.system == System::CPlus && self.hw.iic.plus.turbo(self.hw.cycles) { 4082 } else { 1020 }
    }

    /// 560×192 색 번호
    pub fn frame(&self) -> &[u8; WIDTH * HEIGHT] {
        &self.frame
    }

    /// 지난 [`Self::run_frame`] 의 스피커 소리 (48 kHz 모노). 쓴 표본 수
    pub fn audio(&mut self, out: &mut [i16]) -> usize {
        let (n, total) = self.audio_speaker(out);
        self.audio_boards(total, &mut out[..n]);
        n
    }

    /// [`Self::audio`] 를 둘로: `spk` 에는 스피커·테이프·S.A.M., `mb` 에는 Mockingboard 만. 쓴 표본 수
    pub fn audio_split(&mut self, spk: &mut [i16], mb: &mut [i16]) -> usize {
        let room = spk.len().min(mb.len());
        let (n, total) = self.audio_speaker(&mut spk[..room]);
        mb[..n].fill(0);
        self.audio_boards(total, &mut mb[..n]);
        n
    }

    fn audio_boards(&mut self, total: i64, out: &mut [i16]) {
        for mb in self.hw.cards.mb.iter_mut().take(self.hw.slots.sound_boards()) {
            mb.mix(total, out);
        }
    }

    fn audio_speaker(&mut self, out: &mut [i16]) -> (usize, i64) {
        let total = ((self.now() - self.hw.frame_start) << 16) as i64;
        let (mut next, mut high, mut n) = (0, self.speaker_at_start, 0);
        let mut t = self.sample_fx;
        while t + SAMPLE_FX <= total && n < out.len() {
            // 표본 하나 안에서 막이 높았던 비율 → 진폭
            let end = t + SAMPLE_FX;
            let (mut sum, mut pos) = (0, t);
            while next < self.hw.ntoggles && (i64::from(self.hw.toggles[next]) << 16) < end {
                let at = i64::from(self.hw.toggles[next]) << 16;
                if at > pos {
                    if high {
                        sum += at - pos;
                    }
                    pos = at;
                }
                high = !high;
                next += 1;
            }
            if high {
                sum += end - pos;
            }
            out[n] = ((sum >> 8) as i32 * 12000 / (SAMPLE_FX >> 8) as i32 - 6000) as i16;
            n += 1;
            t = end;
        }
        self.sample_fx = t - total;
        self.hw.tape.mix(&mut out[..n]);
        if self.hw.slots.has(Card::Sam) {
            self.hw.cards.sam.mix(total, &mut out[..n]);
        }
        (n, total)
    }

    /// 상태가 어느 ROM 에서 만들어졌는지 (FNV-1a)
    pub(crate) fn rom_print(&self) -> u64 {
        let disk: &[u8] = if self.hw.real_disk_rom { &self.hw.disk_rom } else { &[] };
        // ][+ 는 예전 값 그대로, //e 는 내장 ROM 과 기종을 더함
        let tag = [self.hw.system as u8];
        let (cx, tag): (&[u8], &[u8]) = if self.hw.system.is_e() { (&self.hw.cxrom, &tag) } else { (&[], &[]) };
        let bank2: &[u8] = if self.hw.system.is_iic() || self.hw.system.is_laser() { &self.hw.iic.rom2 } else { &[] };
        self.hw.rom.iter().chain(disk).chain(cx).chain(bank2).chain(tag).fold(0xCBF2_9CE4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3))
    }

    pub(crate) fn write_body(&self, w: &mut Writer<'_>) {
        let (c, h) = (&self.cpu, &self.hw);
        w.bytes(&h.ram);
        w.bytes(&h.lc);
        w.u16(c.pc);
        for v in [c.a, c.x, c.y, c.s, c.p, c.irq] {
            w.u8(v);
        }
        w.flag(c.jammed);
        w.flag(c.nmi);
        for v in [h.lc_read, h.lc_bank2, h.lc_write, h.lc_prewrite, h.mode.text, h.mode.mixed, h.mode.page2, h.mode.hires, h.mode.flash, h.speaker] {
            w.flag(v);
        }
        for v in h.annunciator {
            w.flag(v);
        }
        w.u8(h.kbd);
        w.bytes(&h.paddles);
        // 남은 자리 (판을 올리지 않고 늘릴 때)
        w.u16(0);
        w.u64(c.cycles);
        w.u64(h.cycles);
        w.u64(h.paddle_start);
        w.u32(self.frames);
        w.u64(self.sample_fx as u64);
        h.disk.write_state(w);
        if h.slots.count(Card::DiskII) == 2 {
            h.disk_b.write_state(w);
        }
        if h.system.is_e() {
            w.bytes(&h.aux);
            w.bytes(&h.aux_lc);
            let m = h.mode;
            for v in [h.ramrd, h.ramwrt, h.intcxrom, h.altzp, h.slotc3rom, h.intc8rom, h.akd, m.s80store, m.col80, m.dhires, m.altchar] {
                w.flag(v);
            }
            w.bytes(&[0; 5]);
        }
        if h.system.is_iic() || h.system.is_laser() {
            let c = &h.iic;
            let s = c.sw;
            for v in [s.romsw, s.ioudis, s.vblmask, s.xymask, s.x0edge, s.y0edge, s.xirq, s.yirq, s.mx0, s.my0, s.mx1, s.my1] {
                w.flag(v);
            }
            for v in [c.irq, c.acia_cmd[0], c.acia_cmd[1], c.acia_ctl[0], c.acia_ctl[1], h.disk.iwm_mode] {
                w.u8(v);
            }
            w.u32(c.mcount_x as u32);
            w.u32(c.mcount_y as u32);
            w.bytes(&h.disk.port.ids());
            w.bytes(&[0; 4]);
        }
        if h.system == System::CPlus {
            let a = &h.iic.plus;
            for v in [a.unlocked, a.fast, a.no_delay, h.disk.int35, h.disk.sel35] {
                w.flag(v);
            }
            for v in [a.stage, a.slotspk, a.gameio, a.frac] {
                w.u8(v);
            }
            w.u64(a.slow_until);
            w.u16(a.mig_page);
            // 3.5 드라이브의 머리 (예전 상태에서는 모두 0)
            h.disk.d35[0].write_state(w);
            w.bytes(&[0; 10]);
            w.bytes(&a.mig_ram);
        }
        if h.system.is_laser() {
            h.laser.write_state(w);
        }
    }

    /// [`Self::write_body`] 의 반대. 길이는 부르는 쪽이 확인했다
    pub(crate) fn read_body(&mut self, r: &mut Reader<'_>) {
        let (c, h) = (&mut self.cpu, &mut self.hw);
        r.bytes(&mut h.ram);
        r.bytes(&mut h.lc);
        c.pc = r.u16();
        for v in [&mut c.a, &mut c.x, &mut c.y, &mut c.s, &mut c.p, &mut c.irq] {
            *v = r.u8();
        }
        c.jammed = r.flag();
        c.nmi = r.flag();
        for v in [&mut h.lc_read, &mut h.lc_bank2, &mut h.lc_write, &mut h.lc_prewrite, &mut h.mode.text, &mut h.mode.mixed, &mut h.mode.page2, &mut h.mode.hires, &mut h.mode.flash, &mut h.speaker] {
            *v = r.flag();
        }
        for v in &mut h.annunciator {
            *v = r.flag();
        }
        h.kbd = r.u8();
        r.bytes(&mut h.paddles);
        r.u16();
        c.cycles = r.u64();
        h.cycles = r.u64();
        h.paddle_start = r.u64().min(h.cycles);
        self.frames = r.u32();
        self.sample_fx = (r.u64() as i64).clamp(-(1 << 30), 1 << 30);
        h.disk.read_state(r);
        if h.slots.count(Card::DiskII) == 2 {
            h.disk_b.read_state(r);
        }
        if h.system.is_e() {
            r.bytes(&mut h.aux);
            r.bytes(&mut h.aux_lc);
            let m = &mut h.mode;
            for v in [&mut h.ramrd, &mut h.ramwrt, &mut h.intcxrom, &mut h.altzp, &mut h.slotc3rom, &mut h.intc8rom, &mut h.akd, &mut m.s80store, &mut m.col80, &mut m.dhires, &mut m.altchar] {
                *v = r.flag();
            }
            r.bytes(&mut [0; 5]);
        }
        if h.system.is_iic() || h.system.is_laser() {
            let c = &mut h.iic;
            let s = &mut c.sw;
            for v in [&mut s.romsw, &mut s.ioudis, &mut s.vblmask, &mut s.xymask, &mut s.x0edge, &mut s.y0edge, &mut s.xirq, &mut s.yirq, &mut s.mx0, &mut s.my0, &mut s.mx1, &mut s.my1] {
                *v = r.flag();
            }
            c.irq = r.u8();
            for v in c.acia_cmd.iter_mut().chain(&mut c.acia_ctl) {
                *v = r.u8();
            }
            h.disk.iwm_mode = r.u8();
            (c.mcount_x, c.mcount_y) = ((r.u32() as i32).clamp(-4096, 4096), (r.u32() as i32).clamp(-4096, 4096));
            (c.button, h.disk.iwm_mode) = (false, h.disk.iwm_mode & 0x1F);
            let mut ids = [0; hdd::UNITS];
            r.bytes(&mut ids);
            h.disk.port.set_ids(ids);
            r.bytes(&mut [0; 4]);
        }
        if h.system == System::CPlus {
            let a = &mut h.iic.plus;
            for v in [&mut a.unlocked, &mut a.fast, &mut a.no_delay, &mut h.disk.int35, &mut h.disk.sel35] {
                *v = r.flag();
            }
            for v in [&mut a.stage, &mut a.slotspk, &mut a.gameio, &mut a.frac] {
                *v = r.u8();
            }
            a.slow_until = r.u64();
            a.mig_page = r.u16() & 0x7E0;
            (a.stage, a.frac) = (a.stage.min(3), a.frac.min(3));
            h.disk.d35[0].read_state(r);
            r.bytes(&mut [0; 10]);
            r.bytes(&mut a.mig_ram);
        }
        if h.system.is_laser() {
            h.laser.read_state(r);
            h.disk.off525 = h.system == System::LaserEx2 && h.laser.udc & 4 != 0;
        }
        // 불러온 순간의 화면과 빈 입력
        h.queued = 0;
        h.buttons = [false; 3];
        h.ntoggles = 0;
        h.tape.rebase(h.cycles);
        h.frame_start = if h.system == System::CPlus || h.system.is_laser() { h.cycles } else { c.cycles };
        self.speaker_at_start = h.speaker;
        self.repaint();
    }

    /// 지금 메모리로 화면 전체를 다시 그림
    fn repaint(&mut self) {
        let h = &mut self.hw;
        let videx = h.videx_shown();
        let source = video::Source { ram: &h.ram, aux: &h.aux, charrom: &self.charrom, vidrom: &self.vidrom };
        for line in 0..HEIGHT {
            let out = &mut self.frame[line * WIDTH..(line + 1) * WIDTH];
            if videx {
                h.cards.vx.line(line, h.mode.flash, out);
            } else {
                video::line(&source, h.mode, line, out);
            }
        }
    }

    /// 디버거가 읽는 바이트. 읽으면 무언가 바뀌는 I/O 와 카드 ROM 자리는 `None`
    pub fn debug_read(&mut self, a: u16) -> Option<u8> {
        let h = &mut self.hw;
        let at = usize::from(a.wrapping_sub(0xC000));
        match a {
            0xC000..0xC100 => None,
            // 본체 ROM 이 보이는 때만
            0xC100..0xD000 if h.system.is_iic() => (!h.mig_window(a)).then(|| if h.iic.sw.romsw && h.iic.rom32 { h.iic.rom2[at] } else { h.cxrom[at] }),
            0xC100..0xD000 => {
                let own = h.system.is_e() && !h.system.is_laser() && (h.intcxrom || a >> 8 == 0xC3 && !h.slotc3rom || a >= 0xC800 && h.intc8rom);
                own.then(|| h.cxrom[at])
            }
            _ => {
                let cycles = h.cycles;
                let v = Bus::read(h, a);
                h.cycles = cycles;
                Some(v)
            }
        }
    }

    fn debug_one(&mut self, io: &mut dyn BlockIo) {
        if self.hw.system.is_iic() || self.hw.system.is_laser() {
            self.cpu.irq = self.hw.iic.irq;
            self.cpu.step(&mut self.hw);
            if self.hw.disk.pending() {
                self.hw.port_run(io);
            }
        } else {
            if self.hw.cards_live() {
                self.cpu.irq = self.hw.cards_irq();
            }
            let trap = !self.hw.real_disk_rom && self.hw.disk.d.iter().any(|d| d.loaded);
            if !(trap && bootrom::hook(&mut self.cpu, &mut self.hw)) {
                self.cpu.step(&mut self.hw);
            }
        }
        if self.hw.hdd.pending {
            self.hw.hdd_run(io);
        }
    }

    /// 디버거: 명령 하나
    pub fn debug_step(&mut self, io: &mut dyn BlockIo) {
        self.debug_one(io);
        self.repaint();
    }

    /// 디버거: `to` 에 올 때까지 (`most` 명령까지). 닿았으면 `true`
    pub fn debug_run_to(&mut self, to: u16, most: u32, io: &mut dyn BlockIo) -> bool {
        let there = (0..most).any(|_| {
            self.debug_one(io);
            self.cpu.pc == to
        });
        self.repaint();
        there
    }

    /// 본 메모리에 바로 쓰기 (시험용)
    pub fn poke(&mut self, at: u16, data: &[u8]) {
        for (i, &b) in data.iter().enumerate() {
            if let Some(d) = self.hw.ram.get_mut(usize::from(at) + i) {
                *d = b;
            }
        }
    }

    /// 본 메모리 읽기 (시험용)
    pub fn peek(&self, at: u16) -> u8 {
        self.hw.ram.get(usize::from(at)).copied().unwrap_or(0)
    }

    /// 다음에 실행할 곳 (시험용)
    pub fn set_pc(&mut self, pc: u16) {
        self.cpu.pc = pc;
    }

    /// 지금의 PC 와 ROM 둘째 뱅크인지 (시험용)
    pub fn pc(&self) -> (u16, bool) {
        (self.cpu.pc, self.hw.iic.sw.romsw)
    }

    /// 보조 메모리 읽기 (시험용)
    pub fn peek_aux(&self, at: u16) -> u8 {
        self.hw.aux.get(usize::from(at)).copied().unwrap_or(0)
    }

    /// 지금 글자 화면의 글. 그림만 있는 화면이면 0
    pub fn screen_text(&self, out: &mut [u8]) -> usize {
        let h = &self.hw;
        if h.videx_shown() {
            return h.cards.vx.text(out);
        }
        video::text(&video::Source { ram: &h.ram, aux: &h.aux, charrom: &self.charrom, vidrom: &self.vidrom }, h.mode, out)
    }

    /// 텍스트 화면 1쪽의 글자 (시험용)
    pub fn text_char(&self, row: usize, col: usize) -> char {
        let c = self.hw.ram[0x400 + (row & 7) * 0x80 + (row >> 3) * 0x28 + col] & 0x3F;
        char::from(if c < 0x20 { c + 0x40 } else { c })
    }
}

impl Default for Machine {
    fn default() -> Self {
        Self::new()
    }
}
