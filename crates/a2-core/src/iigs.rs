// made in Kim.T.W. 수정일 : 2026-12-27
//! Apple IIgs (ROM 01, ROM 03) 본체: 메모리 배치·섀도잉·I/O·디스크. 소리는 `ensoniq.rs`, 상태 저장은 `iigs_state.rs`.
//! 디스크: 5.25 는 슬롯 6 (IWM), 3.5·하드 이미지는 슬롯 7 의 ProDOS 블록 카드 (SmartPort 3.5 드라이브는 아직 없음).
//!
//! 동작 자료: MAME `apple2gs.cpp` (BSD-3-Clause) 의 설명. 코드는 새로 썼다.

#[path = "iigs_state.rs"]
pub mod state;

use crate::ensoniq::Sound;
use crate::machine::{System, builtin_vidrom};
use crate::video;
use crate::disk2::Disk2;
use crate::hdd::{self, BlockIo, NoBlocks};
use crate::iigs_dev::{Adb, Rtc, Scc};
use crate::slots::{Card, Slots};
use crate::nib::Order;
use crate::w65816::{Bus816, Cpu816, sig};

pub const ROM_SIZE: usize = 0x20000;
/// ROM 03 (뱅크 FC-FF)
pub const ROM3_SIZE: usize = 0x40000;
pub const SLOW_SIZE: usize = 0x20000;

/// 마스터 클럭(14.318 MHz) 단위
const FAST_TICKS: u32 = 5;
const SLOW_TICKS: u32 = 14;
const LINE_TICKS: u32 = 912;
const LINES: u32 = 262;

/// Super Hi-Res 의 줄 수와, 줄 제어 바이트·팔레트의 주소 (뱅크 E1)
pub const SHR_LINES: usize = 200;
/// [`Iigs::screen`] 의 크기
pub const SCREEN_W: usize = 640;
pub const SCREEN_H: usize = 400;
/// 글자·테두리·LoRes 의 16색
const COLORS: [u32; 16] = [
    0x00_00_00, 0xDD_00_33, 0x00_00_99, 0xDD_22_DD, 0x00_77_22, 0x55_55_55, 0x22_22_FF, 0x66_AA_FF, 0x88_55_00, 0xFF_66_00, 0xAA_AA_AA, 0xFF_99_88, 0x11_DD_00, 0xFF_FF_00,
    0x44_FF_99, 0xFF_FF_FF,
];
const SHR_SCB: u16 = 0x9D00;
const SHR_PALETTE: u16 = 0x9E00;

/// 연속 주소 `$2000-$9FFF` 가 실제로 놓이는 자리: 짝수는 `$2000-`, 홀수는 `$6000-`
fn interleaved(addr: u16) -> u16 {
    let at = addr - 0x2000;
    (at >> 1) + if at & 1 != 0 { 0x6000 } else { 0x2000 }
}

// 섀도 금지 비트 ($C035)
const SHADOW_TEXT: u8 = 0x01;
const SHADOW_HIRES1: u8 = 0x02;
const SHADOW_HIRES2: u8 = 0x04;
const SHADOW_SHR: u8 = 0x08;
const SHADOW_AUX_HIRES: u8 = 0x10;
/// ROM 03 만: 텍스트 2쪽
const SHADOW_TEXT2: u8 = 0x20;
const SHADOW_IOLC: u8 = 0x40;

/// CPU 를 뺀 나머지
pub struct Board<'a> {
    /// 뱅크 00 부터의 빠른 RAM
    fast: &'a mut [u8],
    /// 그중 달려 있는 크기 ([`Iigs::set_memory`])
    size: usize,
    /// 뱅크 E0·E1 (Mega II)
    pub slow: &'a mut [u8],
    rom: &'a [u8],
    /// 슬롯 6 의 5.25 드라이브 2대
    disk: Disk2,
    hdd: hdd::Card,
    /// 자동 시작 때 블록 디스크보다 5.25 드라이브 1 이 먼저 (처음 값 = 예)
    pub floppy_first: bool,
    /// 게임 단자: 패들 0~3 의 자리 (연결 안 됨 = `None`), 단추 0·1
    pub paddles: [Option<u8>; 4],
    pub buttons: [bool; 2],
    /// `$C070` 을 건드린 시각
    paddle_start: u64,
    /// 모터가 돌고 있는 슬롯 (비트 2 = 슬롯 6): 속도가 1 MHz 로 내려간다
    motors: u8,
    /// 전원을 켠 뒤의 시각 (마스터 클럭)
    time: u64,
    pub adb: Adb,
    pub rtc: Rtc,
    /// 직렬 칩: 0 = 채널 B, 1 = 채널 A
    scc: [Scc; 2],

    // 소프트 스위치
    store80: bool,
    ramrd: bool,
    ramwrt: bool,
    intcxrom: bool,
    altzp: bool,
    slotc3rom: bool,
    col80: bool,
    altchar: bool,
    text: bool,
    mixed: bool,
    page2: bool,
    hires: bool,
    intc8rom: bool,
    lcram: bool,
    lcram2: bool,
    lcprewrite: bool,
    lcwrite: bool,
    rombank: bool,

    shadow: u8,
    speed: u8,
    newvideo: u8,
    slotsel: u8,
    /// 붙박이 장치 대신 카드 쪽을 고른 슬롯 (제어판의 슬롯 고르기에 더해짐)
    slots: Slots,
    pub textcolor: u8,
    pub border: u8,
    lang: u8,
    mono: u8,
    diskreg: u8,
    clkdata: u8,
    clkctl: u8,
    /// $C023 (상태 + 허용)
    vgcint: u8,
    /// $C041
    inten: u8,
    /// $C046
    intflag: u8,
    an3: bool,
    pub sound: Sound,

    /// 지금 화면에서의 시각 (마스터 클럭)
    ticks: u32,
    frame: u32,

    /// 진단: 처리하지 않은 I/O 읽기·쓰기 (주소 아래 바이트별)
    pub unknown: [u8; 256],
}

impl<'a> Board<'a> {
    fn new(fast: &'a mut [u8], slow: &'a mut [u8], rom: &'a [u8]) -> Self {
        assert!((rom.len() == ROM_SIZE || rom.len() == ROM3_SIZE) && slow.len() == SLOW_SIZE && fast.len() >= 0x40000 && fast.len().is_multiple_of(0x10000));
        let mut b = Self {
            size: fast.len(),
            fast,
            slow,
            rom,
            disk: Disk2::new(),
            hdd: hdd::Card::new(),
            floppy_first: true,
            paddles: [None; 4],
            buttons: [false; 2],
            paddle_start: 0,
            motors: 0,
            time: 0,
            adb: Adb::new(),
            rtc: Rtc::new(),
            scc: [Scc::default(); 2],
            store80: false,
            ramrd: false,
            ramwrt: false,
            intcxrom: false,
            altzp: false,
            slotc3rom: false,
            col80: false,
            altchar: false,
            text: true,
            mixed: false,
            page2: false,
            hires: false,
            intc8rom: false,
            lcram: false,
            lcram2: true,
            lcprewrite: false,
            lcwrite: true,
            rombank: false,
            shadow: 0,
            speed: 0x80,
            newvideo: 0x01,
            slotsel: 0,
            slots: Slots::standard(System::Gs),
            textcolor: 0xF6,
            border: 0x06,
            lang: 0,
            mono: 0,
            diskreg: 0,
            clkdata: 0,
            clkctl: 0,
            vgcint: 0,
            inten: 0,
            intflag: 0,
            an3: true,
            sound: Sound::new(),
            ticks: 0,
            frame: 0,
            unknown: [0; 256],
        };
        b.adb.rom3 = b.rom3();
        (b.disk.iwm, b.disk.gs) = (true, true);
        for d in &mut b.disk.d35 {
            d.interleave = 2;
        }
        b.reset_switches();
        b
    }

    fn reset_switches(&mut self) {
        (self.store80, self.ramrd, self.ramwrt, self.intcxrom) = (false, false, false, false);
        (self.altzp, self.slotc3rom, self.intc8rom, self.rombank) = (false, false, false, false);
        (self.lcram, self.lcram2, self.lcprewrite, self.lcwrite) = (false, true, false, true);
        (self.col80, self.altchar, self.text, self.page2, self.hires) = (false, false, true, false, false);
        (self.shadow, self.speed, self.newvideo) = (0, 0x80, 0x01);
        (self.inten, self.intflag, self.vgcint, self.diskreg) = (0, 0, 0, 0);
        (self.motors, self.hdd.pending) = (0, false);
        (self.disk.sel35, self.disk.hdsel) = (false, false);
        self.disk.iwm_reset();
        self.sound.reset();
    }

    /// ROM 03 기계인지
    pub fn rom3(&self) -> bool {
        self.rom.len() == ROM3_SIZE
    }

    /// 뱅크 FE·FF 의 ROM (ROM 03 도 끝의 128 KB)
    fn top(&self, at: usize) -> u8 {
        self.rom[self.rom.len() - ROM_SIZE + at]
    }

    pub fn col80(&self) -> bool {
        self.col80
    }

    /// $C036: 비트 7 = 2.8 MHz (제어판의 System Speed)
    pub fn speed(&self) -> u8 {
        self.speed
    }

    pub fn text_mode(&self) -> bool {
        self.text
    }

    fn line(&self) -> u32 {
        self.ticks / LINE_TICKS
    }

    fn vbl(&self) -> bool {
        self.line() >= 192
    }

    /// 시간이 흐른다: 화면 위치와 그에 따른 인터럽트
    fn advance(&mut self, ticks: u32) {
        let before = self.line();
        self.ticks += ticks;
        self.time += u64::from(ticks);
        self.sound.advance(ticks);
        if before < 192 && self.line() >= 192 {
            self.intflag |= 0x08;
        }
        // Super Hi-Res: 줄 제어 바이트의 비트 6 이 선 줄에서 주사선 인터럽트
        let now = self.line();
        if now != before && now < SHR_LINES as u32 && self.newvideo & 0x80 != 0 && self.shr_byte(SHR_SCB + now as u16) & 0x40 != 0 {
            self.vgcint |= 0x20;
        }
        if self.ticks >= LINE_TICKS * LINES {
            self.ticks -= LINE_TICKS * LINES;
            self.frame = self.frame.wrapping_add(1);
            if self.frame.is_multiple_of(16) {
                self.intflag |= 0x10;
            }
            if self.frame.is_multiple_of(60) {
                self.vgcint |= 0x40;
                self.rtc.tick();
            }
        }
    }

    /// 진단: 지금 인터럽트를 요청하는 것들 (비트 0 VBL, 1 1/4초, 2 1초, 3 주사선, 4 ADB, 5 소리)
    pub fn irq_sources(&self) -> u8 {
        u8::from(self.intflag & self.inten & 0x08 != 0)
            | u8::from(self.intflag & self.inten & 0x10 != 0) << 1
            | u8::from(self.vgcint & 0x40 != 0 && self.vgcint & 0x04 != 0) << 2
            | u8::from(self.vgcint & 0x20 != 0 && self.vgcint & 0x02 != 0) << 3
            | u8::from(self.adb.irq()) << 4
            | u8::from(self.sound.irq()) << 5
    }

    /// 화면 칩이 Super Hi-Res 의 주소(`$2000-$9FFF`)에서 읽는 바이트: 언제나 갈린 배치
    fn shr_byte(&self, addr: u16) -> u8 {
        self.slow[0x10000 + usize::from(interleaved(addr))]
    }

    /// Super Hi-Res 를 보이는 중인지
    pub fn shr_mode(&self) -> bool {
        self.newvideo & 0x80 != 0
    }

    /// Super Hi-Res 한 줄(0..200)을 640 점의 `0x00RRGGBB` 로
    pub fn shr_line(&self, line: usize, out: &mut [u32; 640]) {
        let scb = self.shr_byte(SHR_SCB + line as u16);
        let palette = SHR_PALETTE + u16::from(scb & 15) * 32;
        let color = |i: u8| {
            let at = palette + u16::from(i) * 2;
            let c = u32::from(self.shr_byte(at)) | u32::from(self.shr_byte(at + 1)) << 8;
            ((c >> 8 & 15) << 16 | (c >> 4 & 15) << 8 | (c & 15)) * 17
        };
        let start = 0x2000 + (line * 160) as u16;
        let mut last = 0;
        for x in 0..160 {
            let b = self.shr_byte(start + x as u16);
            let at = &mut out[x * 4..x * 4 + 4];
            if scb & 0x80 != 0 {
                // 640 모드: 2비트 점 4개, 자리마다 팔레트의 다른 네 색
                for (n, base) in [8u8, 12, 0, 4].into_iter().enumerate() {
                    at[n] = color(base + (b >> (6 - 2 * n) & 3));
                }
            } else {
                // 320 모드. 채우기(비트 5)에서 색 0 은 앞 점의 색
                for (n, mut p) in [b >> 4, b & 15].into_iter().enumerate() {
                    if scb & 0x20 != 0 && p == 0 {
                        p = last;
                    }
                    last = p;
                    at[n * 2..n * 2 + 2].fill(color(p));
                }
            }
        }
    }

    fn irq(&self) -> bool {
        (self.intflag & 0x08 != 0 && self.inten & 0x08 != 0)
            || (self.intflag & 0x10 != 0 && self.inten & 0x10 != 0)
            || (self.vgcint & 0x40 != 0 && self.vgcint & 0x04 != 0)
            || (self.vgcint & 0x20 != 0 && self.vgcint & 0x02 != 0)
            || self.adb.irq()
            || self.sound.irq()
    }

    // ── 메모리 ──

    /// 뱅크 00 의 접근이 소프트 스위치에 따라 보조 뱅크로 가는지
    fn aux(&self, offset: u16, write: bool) -> bool {
        match offset {
            0x0000..=0x01FF | 0xC000.. => self.altzp,
            0x0400..=0x07FF if self.store80 => self.page2,
            0x2000..=0x3FFF if self.store80 && self.hires => self.page2,
            _ => {
                if write {
                    self.ramwrt
                } else {
                    self.ramrd
                }
            }
        }
    }

    /// 빠른 쪽에 쓴 값이 Mega II 쪽에도 가는지
    fn shadowed(&self, bank: usize, offset: u16) -> bool {
        let on = |bit| self.shadow & bit == 0;
        let aux_hires = bank == 0 || on(SHADOW_AUX_HIRES);
        (bank == 1 && on(SHADOW_SHR) && (0x2000..0xA000).contains(&offset))
            || match offset {
                0x0400..=0x07FF => on(SHADOW_TEXT),
                0x0800..=0x0BFF => self.rom3() && on(SHADOW_TEXT2),
                0x2000..=0x3FFF => on(SHADOW_HIRES1) && aux_hires,
                0x4000..=0x5FFF => on(SHADOW_HIRES2) && aux_hires,
                _ => false,
            }
    }

    /// 보조 뱅크의 $2000-$9FFF 를 홀짝으로 갈라 놓는 선형 배치 (뱅크 01 과 E1 모두)
    fn linear(&self, bank: usize, offset: u16) -> u16 {
        if bank == 1 && self.newvideo & 0xC0 != 0 && (0x2000..0xA000).contains(&offset) {
            interleaved(offset)
        } else {
            offset
        }
    }

    /// $D000-$FFFF 의 랭귀지 카드 RAM 안 자리 (뱅크 1 은 $C000 쪽에 둔다)
    fn lc_offset(&self, offset: u16) -> u16 {
        if offset < 0xE000 && self.lcram2 { offset - 0x1000 } else { offset }
    }

    fn rom_at(&self, offset: u16) -> u8 {
        let offset = if self.rombank { offset & !0x4000 } else { offset };
        self.top(0x10000 + usize::from(offset))
    }

    /// 슬롯에 붙박이 장치가 이어져 있는지
    fn builtin(&self, slot: u16) -> bool {
        self.slotsel & (1 << slot) == 0 && self.slots.card[usize::from(slot)] != Card::None
    }

    /// $C100-$CFFF
    fn slot_rom(&mut self, offset: u16) -> u8 {
        let internal = if offset < 0xC800 {
            let slot = (offset >> 8) & 7;
            if slot == 3 && !self.slotc3rom {
                self.intc8rom = true;
                true
            } else {
                // 블록 디스크가 들어 있으면 슬롯 7 은 늘 카드
                self.intcxrom || (self.builtin(slot) && !(slot == 7 && self.hdd.present()))
            }
        } else {
            let internal = self.intcxrom || self.intc8rom;
            if offset == 0xCFFF {
                self.intc8rom = false;
            }
            internal
        };
        if internal {
            self.rom_at(offset)
        } else if offset & 0xFF00 == 0xC700 && self.hdd.present() {
            self.hdd.rom[usize::from(offset & 0xFF)]
        } else {
            0xFF
        }
    }

    /// `bank` 00·01·E0·E1 의 $C000 이상이 I/O 와 랭귀지 카드로 보이는지
    fn has_io(&self, bank: u8) -> bool {
        bank >= 0xE0 || self.shadow & SHADOW_IOLC == 0
    }

    fn fast_index(&self, bank: usize, offset: u16) -> Option<usize> {
        let i = bank << 16 | usize::from(offset);
        (i < self.size).then_some(i)
    }

    fn peek(&mut self, addr: u32) -> u8 {
        let (bank, offset) = ((addr >> 16) as u8, addr as u16);
        match bank {
            0x00 | 0x01 | 0xE0 | 0xE1 => {
                let slow = bank >= 0xE0;
                let mut b = usize::from(bank & 1);
                if offset >= 0xC000 && self.has_io(bank) {
                    return match offset {
                        0xC000..=0xC0FF => self.io_read(offset as u8),
                        0xC100..=0xCFFF => self.slot_rom(offset),
                        _ if !self.lcram => self.rom_at(offset),
                        _ => {
                            if b == 0 && self.altzp {
                                b = 1;
                            }
                            let at = b << 16 | usize::from(self.lc_offset(offset));
                            if slow { self.slow[at] } else { self.fast[at] }
                        }
                    };
                }
                if b == 0 && !slow && self.aux(offset, false) {
                    b = 1;
                }
                let at = b << 16 | usize::from(self.linear(b, offset));
                if slow { self.slow[at] } else { self.fast[at] }
            }
            0xFE | 0xFF => self.top((addr & 0x1FFFF) as usize),
            0xFC | 0xFD if self.rom3() => self.rom[(addr & 0x1FFFF) as usize],
            _ => self.fast_index(bank.into(), offset).map_or(bank, |i| self.fast[i]),
        }
    }

    fn poke(&mut self, addr: u32, v: u8) {
        let (bank, offset) = ((addr >> 16) as u8, addr as u16);
        match bank {
            0x00 | 0x01 | 0xE0 | 0xE1 => {
                let slow = bank >= 0xE0;
                let mut b = usize::from(bank & 1);
                if offset >= 0xC000 && self.has_io(bank) {
                    match offset {
                        0xC000..=0xC0FF => self.io_write(offset as u8, v),
                        0xC100..=0xCFFF => {
                            // 쓰기도 $CFFF 는 확장 ROM 을 놓는다
                            if offset == 0xCFFF {
                                self.intc8rom = false;
                            }
                        }
                        _ if self.lcwrite => {
                            if b == 0 && self.altzp {
                                b = 1;
                            }
                            let at = b << 16 | usize::from(self.lc_offset(offset));
                            if slow {
                                self.slow[at] = v;
                            } else {
                                self.fast[at] = v;
                            }
                        }
                        _ => {}
                    }
                    return;
                }
                if b == 0 && !slow && self.aux(offset, true) {
                    b = 1;
                }
                let at = b << 16 | usize::from(self.linear(b, offset));
                if slow {
                    self.slow[at] = v;
                } else {
                    self.fast[at] = v;
                    if self.shadowed(b, offset) {
                        self.slow[at] = v;
                    }
                }
            }
            0xF0.. => {}
            _ => {
                if let Some(i) = self.fast_index(bank.into(), offset) {
                    self.fast[i] = v;
                }
            }
        }
    }

    /// 이 접근이 1 MHz 쪽인지
    fn is_slow(&self, addr: u32, write: bool) -> bool {
        let (bank, offset) = ((addr >> 16) as u8, addr as u16);
        match bank {
            0xE0 | 0xE1 => true,
            0x00 | 0x01 => {
                ((0xC000..0xD000).contains(&offset) && self.has_io(bank)) || (write && self.shadowed(usize::from(bank & 1), offset))
            }
            _ => false,
        }
    }

    fn fast_mode(&self) -> bool {
        self.speed & 0x80 != 0 && self.speed & self.motors == 0
    }

    fn clock(&mut self, addr: u32, write: bool) {
        let ticks = if !self.fast_mode() || self.is_slow(addr, write) {
            // 1 MHz 쪽은 느린 클럭의 경계를 기다렸다가 한 사이클
            let at = (self.ticks % LINE_TICKS) % SLOW_TICKS;
            (SLOW_TICKS - at) % SLOW_TICKS + SLOW_TICKS
        } else {
            FAST_TICKS
        };
        self.advance(ticks);
    }

    // ── I/O ──

    fn language_card(&mut self, n: u8, write: bool) {
        if n & 1 == 0 {
            (self.lcprewrite, self.lcwrite) = (false, false);
        }
        if write {
            self.lcprewrite = false;
        } else if n & 1 != 0 {
            if self.lcprewrite {
                self.lcwrite = true;
            } else {
                self.lcprewrite = true;
            }
        }
        self.lcram = matches!(n & 3, 0 | 3);
        self.lcram2 = n & 8 == 0;
    }

    fn state_reg(&self) -> u8 {
        u8::from(self.altzp) << 7
            | u8::from(self.page2) << 6
            | u8::from(self.ramrd) << 5
            | u8::from(self.ramwrt) << 4
            | u8::from(!self.lcram) << 3
            | u8::from(self.lcram2) << 2
            | u8::from(self.rombank) << 1
            | u8::from(self.intcxrom)
    }

    /// 화면 스위치 $C050-$C05F (읽기·쓰기 모두)
    fn video_switch(&mut self, n: u8) {
        let on = n & 1 != 0;
        match n & 0xFE {
            0x50 => self.text = on,
            0x52 => self.mixed = on,
            0x54 => self.page2 = on,
            0x56 => self.hires = on,
            0x5E => self.an3 = on,
            _ => {}
        }
    }

    /// `$C0E0-$C0EF`
    fn iwm_io(&mut self, n: u8, write: bool, v: u8) -> u8 {
        match n {
            8 => self.motors &= !0x04,
            9 => self.motors |= 0x04,
            _ => {}
        }
        self.disk.io(n, write, v, self.time / u64::from(SLOW_TICKS))
    }

    /// `$C0F0-$C0FF`: 슬롯 7 블록 카드
    fn hdd_io(&mut self, n: u8, write: bool) -> u8 {
        match n {
            0 => self.hdd.pending |= write,
            4 if write => {
                // ROM 이 슬롯을 내려가며 찾는 중이고 5.25 에 디스크가 있으면 플로피가 먼저 (고를 수 있음)
                if self.floppy_first && self.fast[0] == 0 && self.fast[1] == 0xC0 + hdd::SLOT && self.disk.d[0].loaded {
                    self.hdd.err = hdd::ERR_NO_DEVICE;
                } else {
                    self.hdd.pending = true;
                }
            }
            1 | 4 => {}
            2 => return self.hdd.x,
            3 => return self.hdd.y,
            _ => return 0xFF,
        }
        self.hdd.err
    }

    /// 기다리는 블록 명령을 처리한다 (DMA 처럼 한 번에)
    fn hdd_run(&mut self, io: &mut dyn BlockIo) {
        self.hdd.pending = false;
        let q = hdd::Request {
            command: self.peek(0x42),
            unit: self.peek(0x43),
            buffer: u16::from_le_bytes([self.peek(0x44), self.peek(0x45)]),
            block: u32::from(u16::from_le_bytes([self.peek(0x46), self.peek(0x47)])),
        };
        let mut card = core::mem::replace(&mut self.hdd, hdd::Card::new());
        card.run(&q, self.time / u64::from(SLOW_TICKS), self, io);
        self.hdd = card;
    }

    fn io_read(&mut self, n: u8) -> u8 {
        let status = |on: bool| u8::from(on) << 7;
        match n {
            0x00..=0x0F => self.adb.key(),
            0x10 => self.adb.clear_strobe(),
            0x11..=0x1F => {
                let on = match n {
                    0x11 => self.lcram2,
                    0x12 => self.lcram,
                    0x13 => self.ramrd,
                    0x14 => self.ramwrt,
                    0x15 => self.intcxrom,
                    0x16 => self.altzp,
                    0x17 => self.slotc3rom,
                    0x18 => self.store80,
                    0x19 => self.vbl(),
                    0x1A => self.text,
                    0x1B => self.mixed,
                    0x1C => self.page2,
                    0x1D => self.hires,
                    0x1E => self.altchar,
                    _ => self.col80,
                };
                status(on) | (self.adb.key() & 0x7F)
            }
            0x21 => self.mono,
            0x22 => self.textcolor,
            0x23 => (self.vgcint & 0x7F) | status(self.vgcint & (self.vgcint << 4) & 0x60 != 0),
            0x24 => self.adb.mouse(),
            0x25 => self.adb.modifiers,
            0x26 => self.adb.data(),
            0x27 => self.adb.status(),
            0x29 => self.newvideo,
            0x2B => self.lang,
            0x2D => self.slotsel,
            0x2E => {
                let line = self.line();
                let v = if line < 256 { 0x100 + line } else { 0xFA + line - 256 };
                (v >> 1) as u8
            }
            0x2F => {
                let line = self.line();
                let h = (self.ticks % LINE_TICKS) / SLOW_TICKS;
                let low = if h == 0 { 0 } else { 0x3F + h.min(64) };
                (((line & 1) << 7) | low) as u8
            }
            0x30 => {
                self.sound.click();
                0
            }
            0x31 => self.diskreg,
            0x33 => self.clkdata,
            0x34 => (self.clkctl & 0xF0) | self.border,
            0x35 => self.shadow,
            0x36 => self.speed,
            0x37 => 0,
            0x38 | 0x39 => self.scc[usize::from(n & 1)].control_read(),
            0x3A | 0x3B => self.scc[usize::from(n & 1)].data_read(),
            0x3C..=0x3F => self.sound.read(n),
            0x41 => self.inten,
            0x46 => (self.intflag & !0x21) | u8::from(self.an3) << 5 | u8::from(self.irq()),
            0x47 => {
                self.intflag &= !0x18;
                0
            }
            0x50..=0x5F => {
                self.video_switch(n);
                0
            }
            // 버튼 0·1 은 애플(Command)·옵션 키
            0x61 => self.adb.modifiers & 0x80 | status(self.buttons[0]),
            0x62 => (self.adb.modifiers & 0x40) << 1 | status(self.buttons[1]),
            0x60 | 0x63 => 0,
            // 패들: 자리 1 에 1 MHz 11 사이클. 연결되지 않으면 끝나지 않는다
            0x64..=0x67 => match self.paddles[usize::from(n) - 0x64] {
                Some(p) => status((self.time - self.paddle_start) / u64::from(SLOW_TICKS) < u64::from(p) * 11),
                None => 0x80,
            },
            0x68 => self.state_reg(),
            0x70 => {
                self.paddle_start = self.time;
                0
            }
            0x71..=0x7F => self.top(0x1C000 + usize::from(n)),
            0x80..=0x8F => {
                self.language_card(n & 0x0F, false);
                0
            }
            0xE0..=0xEF if self.builtin(6) => self.iwm_io(n & 0x0F, false, 0),
            0xF0..=0xFF if self.hdd.present() => self.hdd_io(n & 0x0F, false),
            0x20 | 0x28 | 0x2A | 0x2C | 0x32 => {
                if n == 0x28 {
                    self.rombank = !self.rombank;
                }
                0
            }
            _ => {
                self.unknown[usize::from(n)] |= 1;
                0
            }
        }
    }

    fn io_write(&mut self, n: u8, v: u8) {
        let on = n & 1 != 0;
        match n {
            0x00 | 0x01 => self.store80 = on,
            0x02 | 0x03 => self.ramrd = on,
            0x04 | 0x05 => self.ramwrt = on,
            0x06 | 0x07 => self.intcxrom = on,
            0x08 | 0x09 => self.altzp = on,
            0x0A | 0x0B => self.slotc3rom = on,
            0x0C | 0x0D => self.col80 = on,
            0x0E | 0x0F => self.altchar = on,
            0x10..=0x1F => {
                self.adb.clear_strobe();
            }
            0x21 => self.mono = v,
            0x22 => self.textcolor = v,
            0x23 => self.vgcint = (self.vgcint & 0x60) | (v & 0x07),
            0x26 => self.adb.command(v),
            0x27 => self.adb.set_status(v),
            0x29 => self.newvideo = v & 0xE1,
            0x2B => self.lang = v,
            0x2D => self.slotsel = v & 0xF6,
            0x28 => self.rombank = !self.rombank,
            0x30 => self.sound.click(),
            0x31 => {
                self.diskreg = v & 0xC0;
                (self.disk.sel35, self.disk.hdsel) = (v & 0x40 != 0, v & 0x80 != 0);
            }
            0x32 => self.vgcint &= !0x60 | (v & 0x60),
            0x33 => self.clkdata = v,
            0x34 => {
                self.clkctl = v & 0x6F;
                self.border = v & 0x0F;
                if v & 0x80 != 0 {
                    self.rtc.transfer(&mut self.clkdata, v & 0x40 != 0, v & 0x20 == 0);
                }
            }
            0x35 => self.shadow = v,
            0x36 => self.speed = v,
            0x37 => {}
            0x38 | 0x39 => self.scc[usize::from(n & 1)].control_write(v),
            0x3A | 0x3B => self.scc[usize::from(n & 1)].data_write(v),
            0x3C..=0x3F => self.sound.write(n, v),
            0x41 => self.inten = v & 0x1F,
            0x42 | 0x44 | 0x45 => {}
            0x47 => self.intflag &= !0x18,
            0x50..=0x5F => self.video_switch(n),
            0x68 => {
                self.altzp = v & 0x80 != 0;
                self.page2 = v & 0x40 != 0;
                self.ramrd = v & 0x20 != 0;
                self.ramwrt = v & 0x10 != 0;
                self.lcram = v & 0x08 == 0;
                self.lcram2 = v & 0x04 != 0;
                self.rombank = v & 0x02 != 0;
                self.intcxrom = v & 0x01 != 0;
            }
            0x70 => self.paddle_start = self.time,
            0x71..=0x7F => {}
            0x80..=0x8F => self.language_card(n & 0x0F, true),
            0xE0..=0xEF if self.builtin(6) => {
                self.iwm_io(n & 0x0F, true, v);
            }
            0xF0..=0xFF if self.hdd.present() => {
                self.hdd_io(n & 0x0F, true);
            }
            _ => self.unknown[usize::from(n)] |= 2,
        }
    }
}

/// 블록 카드의 DMA: CPU 가 보는 뱅크 00. I/O 자리는 읽으면 0, 쓰면 버림
impl hdd::Dma for Board<'_> {
    fn load(&mut self, a: u16) -> u8 {
        if (0xC000..0xD000).contains(&a) { 0 } else { self.peek(a.into()) }
    }
    fn store(&mut self, a: u16, v: u8) {
        if !(0xC000..0xD000).contains(&a) {
            self.poke(a.into(), v);
        }
    }
}

impl Bus816 for Board<'_> {
    fn read(&mut self, addr: u32, signals: u8) -> u8 {
        self.clock(addr, false);
        // 벡터 읽기는 언제나 ROM
        if signals & sig::VPB != 0 && self.shadow & SHADOW_IOLC == 0 {
            return self.top(0x10000 + (addr & 0xFFFF) as usize);
        }
        self.peek(addr)
    }

    fn write(&mut self, addr: u32, v: u8, _: u8) {
        self.clock(addr, true);
        self.poke(addr, v);
    }

    fn idle(&mut self, _: u32, _: u8) {
        let ticks = if self.fast_mode() { FAST_TICKS } else { SLOW_TICKS };
        self.advance(ticks);
    }
}

pub struct Iigs<'a> {
    pub cpu: Cpu816,
    pub board: Board<'a>,
    /// Apple II 글자 모드의 문자 ROM (//e 배치)
    vidrom: [u8; 4096],
}

impl<'a> Iigs<'a> {
    /// `fast` 는 64 KB 의 배수 (256 KB 이상), `slow` 128 KB, `rom` 은 ROM 01 128 KB 또는 ROM 03 256 KB
    pub fn new(fast: &'a mut [u8], slow: &'a mut [u8], rom: &'a [u8]) -> Self {
        let mut iigs = Self { cpu: Cpu816::new(), board: Board::new(fast, slow, rom), vidrom: builtin_vidrom(System::Enhanced) };
        iigs.reset();
        iigs
    }

    /// 전원 다시 켜기: RAM 을 지우고 처음 상태로. 넣은 디스크는 그대로
    pub fn power_on(&mut self) {
        self.board.fast.fill(0);
        self.board.slow.fill(0);
        (self.board.textcolor, self.board.border, self.board.lang, self.board.mono) = (0xF6, 0x06, 0, 0);
        (self.board.mixed, self.board.an3) = (false, true);
        self.board.sound.doc.ram.fill(0);
        self.reset();
    }

    /// 달려 있는 빠른 RAM 의 크기 (64 KB 의 배수, 256 KB 이상, 넘긴 메모리까지). 이어서 [`Self::power_on`]
    pub fn set_memory(&mut self, bytes: usize) {
        self.board.size = (bytes & !0xFFFF).clamp(0x40000, self.board.fast.len());
    }

    /// ROM 을 바꾼다 (ROM 01 또는 ROM 03, 크기가 다르면 그대로). 이어서 [`Self::power_on`]
    pub fn set_rom(&mut self, rom: &'a [u8]) {
        if rom.len() == ROM_SIZE || rom.len() == ROM3_SIZE {
            self.board.rom = rom;
            self.board.adb.rom3 = self.board.rom3();
        }
    }

    /// 문자 ROM 을 바꾼다 (//e 의 4 KB 배치)
    pub fn set_char_rom(&mut self, rom: &[u8; 4096]) {
        self.vidrom = *rom;
    }

    pub fn eject_hdd(&mut self, unit: usize) {
        if let Some(u) = self.board.hdd.units.get_mut(unit) {
            *u = None;
        }
    }

    pub fn set_hdd_protect(&mut self, unit: usize, protect: bool) {
        if let Some(Some(u)) = self.board.hdd.units.get_mut(unit) {
            u.protect = protect;
        }
    }

    /// 지금 화면을 [`SCREEN_W`]×[`SCREEN_H`] 의 `0x00RRGGBB` 로: Super Hi-Res, 아니면 Apple II 모드를 테두리 안에
    pub fn screen(&self, out: &mut [u32]) {
        let out = &mut out[..SCREEN_W * SCREEN_H];
        let b = &self.board;
        if b.shr_mode() {
            let mut line = [0; SCREEN_W];
            for (y, two) in out.as_chunks_mut::<{ SCREEN_W * 2 }>().0.iter_mut().enumerate() {
                b.shr_line(y, &mut line);
                two[..SCREEN_W].copy_from_slice(&line);
                two[SCREEN_W..].copy_from_slice(&line);
            }
            return;
        }
        out.fill(COLORS[usize::from(b.border & 15)]);
        let mode = video::Mode {
            text: b.text,
            mixed: b.mixed,
            page2: b.page2,
            hires: b.hires,
            mono: b.newvideo & 0x20 != 0,
            sharp: false,
            flash: (b.frame / 16) & 1 != 0,
            iie: true,
            col80: b.col80,
            dhires: !b.an3,
            altchar: b.altchar,
            s80store: b.store80,
        };
        let (ram, aux) = b.slow.split_at(0x10000);
        let charrom = [0; 2048];
        let source = video::Source { ram, aux, charrom: &charrom, vidrom: &self.vidrom };
        let text = [COLORS[usize::from(b.textcolor & 15)], COLORS[usize::from(b.textcolor >> 4)]];
        let mut dots = [0; video::WIDTH];
        for y in 0..video::HEIGHT {
            video::line(&source, mode, y, &mut dots);
            let letters = mode.text || (mode.mixed && y >= 160);
            let at = (8 + y * 2) * SCREEN_W + 40;
            for (p, &d) in out[at..at + video::WIDTH].iter_mut().zip(&dots) {
                *p = if letters { text[usize::from(d != video::BLACK)] } else { COLORS[usize::from(d & 15)] };
            }
            out.copy_within(at..at + video::WIDTH, at + SCREEN_W);
        }
    }

    /// 지금 글자 화면의 글. Super Hi-Res 나 그림만 있는 화면이면 0
    pub fn screen_text(&self, out: &mut [u8]) -> usize {
        let b = &self.board;
        if b.newvideo & 0x80 != 0 {
            return 0;
        }
        let mode = video::Mode { text: b.text, mixed: b.mixed, page2: b.page2, iie: true, col80: b.col80, altchar: b.altchar, s80store: b.store80, ..video::Mode::default() };
        let (ram, aux) = b.slow.split_at(0x10000);
        video::text(&video::Source { ram, aux, charrom: &[0; 2048], vidrom: &self.vidrom }, mode, out)
    }

    /// 지금 CPU 클록 (kHz): 속도 레지스터와 도는 모터에 따라 2.8 또는 1.02 MHz
    pub fn clock_khz(&self) -> u32 {
        if self.board.fast_mode() { 2864 } else { 1023 }
    }

    /// 블록 디스크가 방금 쓰였는지 (비트 0 = 1번)
    pub fn hdd_active(&self) -> u8 {
        (0..hdd::UNITS).filter(|&u| self.board.hdd.units[u].is_some() && self.board.time < self.board.hdd.busy_until[u]).fold(0, |b, u| b | 1 << u)
    }

    pub fn reset(&mut self) {
        self.board.reset_switches();
        self.board.adb.reset();
        self.cpu.reset(&mut self.board);
    }

    pub fn slots(&self) -> &Slots {
        &self.board.slots
    }

    /// 슬롯마다 붙박이 장치와 카드 가운데 고른다. 없어진 드라이브의 디스크는 뺀다. 이어서 [`Self::power_on`]
    pub fn set_slots(&mut self, slots: Slots) {
        let slots = slots.sane(System::Gs);
        self.board.slots = slots;
        for d in 0..2 {
            if !slots.has_drive(System::Gs, d) {
                self.eject_disk(d);
                self.board.disk.motor = false;
            }
        }
        if !slots.has(Card::HardDisk) {
            self.board.hdd = hdd::Card::new();
        }
    }

    pub fn step(&mut self) {
        self.step_with(&mut NoBlocks);
    }

    /// 명령 하나. 블록 디스크의 읽기·쓰기는 `io` 로
    pub fn step_with(&mut self, io: &mut dyn BlockIo) {
        self.cpu.irq = u8::from(self.board.irq());
        self.cpu.step(&mut self.board);
        if self.board.hdd.pending {
            self.board.hdd_run(io);
        }
        if self.board.disk.pending() {
            self.board.disk.service(&[None; hdd::UNITS], io);
        }
    }

    /// 3.5 드라이브(0·1)에 넣는다 (1600 또는 800 블록). 블록은 [`BlockIo`] 의 [`crate::sony::UNIT`] 부터. 먼저 [`Self::flush_35`]
    pub fn insert_35(&mut self, drive: usize, blocks: u32, protect: bool) -> bool {
        self.board.disk.d35[drive & 1].insert(blocks, protect)
    }

    pub fn eject_35(&mut self, drive: usize) {
        self.board.disk.d35[drive & 1].eject();
    }

    pub fn protect_35(&mut self, drive: usize, protect: bool) {
        self.board.disk.d35[drive & 1].wp = protect;
    }

    /// 아직 이미지에 옮기지 않은 것을 쓴다. 실패하면 `false`
    pub fn flush_35(&mut self, io: &mut dyn BlockIo) -> bool {
        self.board.disk.flush_35(io)
    }

    /// 펌웨어가 디스크를 꺼냈으면 한 번만 `true`
    pub fn take_ejected_35(&mut self, drive: usize) -> bool {
        self.board.disk.d35[drive & 1].take_ejected()
    }

    /// 방금 읽거나 쓴 3.5 드라이브 (비트 0 = 1번)
    pub fn active_35(&self) -> u8 {
        self.board.disk.active_35(self.board.time / u64::from(SLOW_TICKS))
    }

    /// 5.25 디스크 넣기 (`.dsk`·`.po`·`.nib`). 크기가 다르면 `false`
    pub fn insert_disk(&mut self, drive: usize, data: &[u8], order: Order, protect: bool) -> bool {
        self.board.slots.has_drive(System::Gs, drive) && self.board.disk.insert(drive, data, order, protect)
    }

    pub fn eject_disk(&mut self, drive: usize) {
        self.board.disk.eject(drive);
    }

    pub fn set_write_protect(&mut self, drive: usize, protect: bool) {
        self.board.disk.protect(drive, protect);
    }

    /// 넣은 뒤로 바뀐 내용이 있고 아직 저장하지 않았는지
    pub fn disk_dirty(&self, drive: usize) -> bool {
        self.board.disk.d[drive & 1].dirty
    }

    /// 넣을 때의 형식으로 이미지를 만든다. 섹터를 못 읽으면 `None`
    pub fn disk_image(&self, drive: usize, out: &mut [u8]) -> Option<usize> {
        self.board.disk.save(drive, out)
    }

    /// `.woz` 처럼 원래 파일에 덧써야 하는 디스크면 그 파일 길이
    pub fn disk_patch_len(&self, drive: usize) -> Option<usize> {
        self.board.disk.patch_len(drive)
    }

    pub fn disk_saved(&mut self, drive: usize) {
        self.board.disk.d[drive & 1].dirty = false;
    }

    /// 5.25 드라이브의 머리가 움직인 횟수
    pub fn disk_steps(&self) -> u32 {
        self.board.disk.steps
    }

    /// 모터가 도는 5.25 드라이브 (비트 0 = 드라이브 1)
    pub fn disk_active(&self) -> u8 {
        self.board.disk.active(self.board.time / u64::from(SLOW_TICKS))
    }

    /// 3.5·하드 이미지 넣기 (512 바이트 블록 `blocks` 개)
    pub fn insert_hdd(&mut self, unit: usize, blocks: u32, protect: bool) -> bool {
        let Some(u) = self.board.hdd.units.get_mut(unit).filter(|_| blocks > 0 && self.board.slots.has(Card::HardDisk)) else { return false };
        *u = Some(hdd::Unit { blocks: blocks.min(hdd::MAX_BLOCKS), protect });
        true
    }

    /// 한 화면 (1/60 초) 만큼 돌린다
    pub fn run_frame(&mut self) {
        self.run_frame_with(&mut NoBlocks);
    }

    pub fn run_frame_with(&mut self, io: &mut dyn BlockIo) {
        let frame = self.board.frame;
        self.board.sound.begin();
        while self.board.frame == frame {
            self.step_with(io);
        }
        self.board.disk.settle(self.board.time / u64::from(SLOW_TICKS), io);
    }

    /// 지난 [`Self::run_frame`] 의 소리 (48 kHz 모노). 쓴 표본 수
    pub fn audio(&mut self, out: &mut [i16]) -> usize {
        let s = self.board.sound.samples();
        let n = s.len().min(out.len());
        out[..n].copy_from_slice(&s[..n]);
        n
    }

    /// 부작용 없이 읽기 (I/O 영역은 0)
    pub fn peek(&mut self, addr: u32) -> u8 {
        // $C071-$C07F 는 읽어도 아무 일 없는 ROM (인터럽트 입구)
        let low = addr & 0xFFFF;
        let io = (0xC000..0xC100).contains(&low) && !(0xC071..0xC080).contains(&low);
        if io && matches!(addr >> 16, 0x00 | 0x01 | 0xE0 | 0xE1) { 0 } else { self.board.peek(addr) }
    }

    /// 텍스트 화면 한 줄을 ASCII 로. 채운 칸 수(40·80)를 돌려준다
    pub fn text_row(&self, row: usize, out: &mut [u8; 80]) -> usize {
        let base = 0x400 + ((row & 7) << 7) + (row >> 3) * 40 + if self.board.page2 && !self.board.store80 { 0x400 } else { 0 };
        let ascii = |c: u8| {
            let c = if c >= 0x80 { c & 0x7F } else { c & 0x3F };
            if c < 0x20 { c + 0x40 } else { c }
        };
        let slow = &self.board.slow;
        if self.board.col80 {
            for col in 0..40 {
                out[col * 2] = ascii(slow[0x10000 + base + col]);
                out[col * 2 + 1] = ascii(slow[base + col]);
            }
            80
        } else {
            for col in 0..40 {
                out[col] = ascii(slow[base + col]);
            }
            40
        }
    }
}

/// ROM 없이 (0 으로 채운 ROM) 메모리 배치를 본다. ROM 으로 하는 확인은 `examples/iigsrun.rs`
#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{vec, vec::Vec};

    fn memory() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        (vec![0; 0x40000], vec![0; SLOW_SIZE], vec![0; ROM_SIZE])
    }

    #[test]
    fn shadow_and_aux() {
        let (mut fast, mut slow, rom) = memory();
        let mut g = Iigs::new(&mut fast, &mut slow, &rom);
        let b = &mut g.board;
        b.poke(0x0400, 1);
        b.poke(0x1_0400, 2);
        assert_eq!((b.slow[0x400], b.slow[0x1_0400]), (1, 2));
        // 섀도를 막으면 Mega II 쪽은 그대로
        b.poke(0x00_C035, 0x01);
        b.poke(0x0400, 3);
        assert_eq!((b.peek(0x0400), b.slow[0x400]), (3, 1));
        // RAMWRT: 뱅크 00 쓰기가 뱅크 01 로
        b.poke(0x00_C005, 0);
        b.poke(0x0300, 4);
        assert_eq!((b.peek(0x0300), b.peek(0x1_0300)), (0, 4));
        // 뱅크 E1 은 Mega II RAM 그 자체
        b.poke(0xE1_2000, 5);
        assert_eq!(b.slow[0x1_2000], 5);
        // 없는 뱅크는 뱅크 번호가 읽힌다
        assert_eq!(b.peek(0x40_1234), 0x40);
    }

    #[test]
    fn language_card_and_io_inhibit() {
        let (mut fast, mut slow, rom) = memory();
        let mut g = Iigs::new(&mut fast, &mut slow, &rom);
        let b = &mut g.board;
        // 두 번 읽어 RAM 쓰기·읽기, 뱅크 2
        b.peek(0x00_C083);
        b.peek(0x00_C083);
        b.poke(0x00_D000, 7);
        assert_eq!(b.peek(0x00_D000), 7);
        // 뱅크 1 로 바꾸면 다른 자리
        b.peek(0x00_C08B);
        assert_eq!(b.peek(0x00_D000), 0);
        // IOLC 를 막으면 $C000 도 그냥 RAM
        b.poke(0x00_C035, SHADOW_IOLC);
        b.poke(0x00_C000, 9);
        assert_eq!(b.peek(0x00_C000), 9);
    }

    #[test]
    fn sound_interrupt_register_and_mouse() {
        let (mut fast, mut slow, rom) = memory();
        let mut g = Iigs::new(&mut fast, &mut slow, &rom);
        let b = &mut g.board;
        // 쉬는 소리 칩의 인터럽트 레지스터는 '요청 없음' (첫 읽기는 앞의 것)
        b.poke(0x00_C03E, 0xE0);
        b.peek(0x00_C03D);
        assert_eq!(b.peek(0x00_C03D) & 0x80, 0x80);
        b.adb.move_mouse(100, -2, true);
        assert_eq!(b.adb.status() & 0x80, 0x80);
        // X 는 한 번에 63 까지, 버튼을 누르면 Y 의 비트 7 이 내려감
        assert_eq!((b.adb.mouse(), b.adb.mouse()), (0x80 | 63, 0x7E));
        assert_eq!((b.adb.mouse(), b.adb.mouse()), (0x80 | 37, 0x00));
        assert_eq!(b.adb.status() & 0x80, 0);
        // 자판(2번)의 3번 레지스터: 머리글 0x81 + 두 바이트. 없는 장치는 자료 없음
        b.adb.command(0xF2);
        assert_eq!([b.adb.data(), b.adb.data(), b.adb.data()], [0x81, 0x62, 0x01]);
        b.adb.command(0xC7);
        assert_eq!((b.adb.data(), b.adb.status() & 0x20), (0x80, 0));
    }

    #[test]
    fn super_hires_layout_and_colors() {
        let (mut fast, mut slow, rom) = memory();
        let mut g = Iigs::new(&mut fast, &mut slow, &rom);
        let b = &mut g.board;
        b.poke(0x00_C029, 0xC1);
        // 팔레트 1 의 색 5 = $0F80, 첫 줄은 팔레트 1 의 320 모드
        b.poke(0xE1_9E2A, 0x80);
        b.poke(0xE1_9E2B, 0x0F);
        b.poke(0xE1_9D00, 0x01);
        b.poke(0xE1_2000, 0x50);
        let mut out = [0; 640];
        b.shr_line(0, &mut out);
        assert_eq!((out[0], out[1], out[2]), (0xFF8800, 0xFF8800, 0));
        // E1 에 쓴 것과 뱅크 01 에 쓴 것(섀도)이 같은 자리에 간다
        b.poke(0x01_2001, 0x55);
        assert_eq!(b.peek(0xE1_2001), 0x55);
    }

    #[test]
    fn clock_chip_and_adb() {
        let mut rtc = Rtc::new();
        // 확장 배터리 RAM 0x5A 에 쓰고 읽기
        let (hi, lo) = (0x38 | (0x5A >> 5), (0x5A & 0x1F) << 2);
        for v in [hi, lo, 0x77] {
            rtc.transfer(&mut { v }, false, false);
        }
        assert_eq!(rtc.ram[0x5A], 0x77);
        rtc.transfer(&mut { hi | 0x80 }, false, false);
        rtc.transfer(&mut { lo }, false, false);
        let mut got = 0;
        rtc.transfer(&mut got, true, true);
        assert_eq!(got, 0x77);
        let mut adb = Adb::new();
        adb.command(0x0D);
        assert_eq!((adb.status() & 0x20, adb.data(), adb.status() & 0x20), (0x20, 5, 0));
    }

    /// 게임 단자: `$C070` 뒤 자리 1 에 11 사이클 동안 비트 7, 연결 안 된 패들은 그대로. 단추는 ⌘·Option 과 함께
    #[test]
    fn joystick_port() {
        let (mut fast, mut slow, rom) = memory();
        let mut g = Iigs::new(&mut fast, &mut slow, &rom);
        let b = &mut g.board;
        b.advance(5000);
        (b.paddles, b.buttons) = ([Some(100), Some(0), None, None], [false, true]);
        b.poke(0x00_C070, 0);
        assert_eq!([0xC064, 0xC065, 0xC066].map(|a| b.peek(a) & 0x80), [0x80, 0, 0x80]);
        b.advance(1090 * SLOW_TICKS);
        assert_eq!(b.peek(0x00_C064) & 0x80, 0x80);
        b.advance(20 * SLOW_TICKS);
        assert_eq!([0xC064, 0xC066].map(|a| b.peek(a) & 0x80), [0, 0x80]);
        assert_eq!([0xC061, 0xC062].map(|a| b.peek(a) & 0x80), [0, 0x80]);
        b.adb.modifiers = 0x80;
        assert_eq!(b.peek(0x00_C061) & 0x80, 0x80);
    }

    #[test]
    fn floppy_first_is_a_choice() {
        let (mut fast, mut slow, rom) = memory();
        let mut g = Iigs::new(&mut fast, &mut slow, &rom);
        assert!(g.insert_hdd(0, 4, false) && g.insert_disk(0, &vec![0; crate::nib::DSK_SIZE], Order::Dos, false));
        let b = &mut g.board;
        (b.fast[0], b.fast[1]) = (0, 0xC0 + hdd::SLOT);
        b.poke(0x00_C0F4, 0);
        assert!(!b.hdd.pending && b.hdd.err == hdd::ERR_NO_DEVICE);
        b.floppy_first = false;
        b.poke(0x00_C0F4, 0);
        assert!(b.hdd.pending);
    }

    #[test]
    fn slots_choose_builtin_or_card() {
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(|| {
                let (mut fast, mut slow, mut rom) = (vec![0; 0x40000], vec![0; SLOW_SIZE], vec![0; ROM_SIZE]);
                for slot in 1..8 {
                    rom[0x1C000 + slot * 256] = 0x10 + slot as u8;
                }
                let mut g = Iigs::new(&mut fast, &mut slow, &rom);
                assert_eq!([1, 2, 5, 6, 7].map(|s: u32| g.peek(0xC000 + s * 256)), [0x11, 0x12, 0x15, 0x16, 0x17]);
                assert!(g.insert_hdd(0, 100, false) && g.insert_disk(0, &[0; 143_360], Order::Dos, false));
                assert_eq!(g.peek(0xC701), 0x20);
                let mut s = *g.slots();
                for (n, c) in [(1, Card::None), (6, Card::None), (7, Card::Builtin)] {
                    assert!(s.plug(System::Gs, crate::slots::Place::Slot(n), c));
                }
                g.set_slots(s);
                assert_eq!([1, 2, 5, 6, 7].map(|s: u32| g.peek(0xC000 + s * 256)), [0xFF, 0x12, 0x15, 0xFF, 0x17]);
                assert!(!g.insert_hdd(0, 100, false) && !g.insert_disk(0, &[0; 143_360], Order::Dos, false));
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
