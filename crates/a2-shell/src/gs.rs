// made in Kim.T.W. 수정일 : 2026-12-27
//! Apple IIgs: 메모리를 잡아 코어를 만들고, 화면 버퍼와 키 상태를 잇는다.

use crate::files::Files;
use crate::harddisk::Drives;
use a2_core::iigs::{Iigs, state, SCREEN_H, SCREEN_W, SLOW_SIZE};
use a2_core::machine::Machine;
use crate::roms::Roms;
use a2_shell::config::GsSetup;
use a2_shell::gsfile;
use a2_shell::gsnv::{self, Nv};
use a2_shell::keys::Keyboard;
use hal::BspToken;
use io_boot::Storage;

/// 잡아 두는 빠른 RAM (고를 수 있는 가장 큰 크기)
const FAST: usize = 8 << 20;
/// 설정이 이만큼(프레임) 그대로면 쓴다
const SETTLE: u32 = 60;

/// PC 시계: 켤 때 한 번 읽고 그 뒤는 TSC 로 (1904-01-01 부터의 초)
pub struct Clock {
    base: i64,
    from: u64,
    hz: u64,
}

impl Clock {
    pub fn start(t: &BspToken, tsc_hz: u64) -> Self {
        let base = hal::uefi::get_time(t).map_or(0, gsnv::mac_seconds);
        Self { base, from: hal::time::tsc(), hz: tsc_hz }
    }

    pub fn now(&self) -> i64 {
        self.base + ((hal::time::tsc() - self.from) / self.hz.max(1)) as i64
    }
}

pub struct Gs {
    pub iigs: Iigs<'static>,
    pub screen: &'static mut [u32],
    /// 상태 파일과 화면 저장의 버퍼
    pub state: &'static mut [u8],
    clock: Clock,
    /// 파일에 있는 것, 아직 안 쓴 것과 그것을 처음 본 프레임
    saved: Nv,
    pending: Option<(Nv, u32)>,
    offset: i64,
}

impl Gs {
    pub fn new(t: &BspToken, rom: &'static [u8], chars: Option<&[u8; 4096]>, tsc_hz: u64) -> Option<Self> {
        let fast = crate::zeroed_slice::<u8>(t, FAST)?;
        let slow = crate::zeroed_slice::<u8>(t, SLOW_SIZE)?;
        let screen = hal::uefi::alloc_u32(t, SCREEN_W * SCREEN_H, false)?;
        let state = hal::uefi::alloc_pages(t, gsfile::HEAD + state::max_size(FAST), false)?;
        let mut iigs = Iigs::new(fast, slow, rom);
        if let Some(c) = chars {
            iigs.set_char_rom(c);
        }
        let clock = Clock::start(t, tsc_hz);
        iigs.board.rtc.seconds = clock.base as u32;
        Some(Self { iigs, screen, state, clock, saved: Nv::default(), pending: None, offset: 0 })
    }

    /// 고른 메모리 크기와 ROM 을 단다 (이어서 전원을 켠다)
    pub fn configure(&mut self, cfg: &GsSetup, roms: &Roms) {
        if let Some((rom, _)) = roms.gs(cfg.rom3) {
            self.iigs.set_rom(rom);
        }
        self.iigs.set_memory(usize::from(cfg.memory) * 1024);
    }

    /// 지난번의 제어판 설정과 시계 (켜기 전에 한 번)
    pub fn load(&mut self, files: &mut Files, st: &mut Storage) {
        let mut data = [0; gsnv::SIZE + 1];
        let Ok(n) = files.read(st, gsnv::PATH, &mut data) else { return };
        let Some(nv) = Nv::decode(&data[..n]) else {
            crate::diag_note(format_args!("iigs: {} is not ours, not used", gsnv::PATH));
            return;
        };
        self.iigs.board.rtc.ram = nv.ram;
        self.offset = nv.offset;
        self.saved = nv;
        self.sync_clock();
        crate::diag_note(format_args!("iigs: settings and clock loaded"));
    }

    /// 프레임마다: 시계를 PC 시계에 맞추되, 제어판에서 새로 맞춘 값은 차이로 기억한다
    pub fn sync_clock(&mut self) {
        let now = self.clock.now();
        let rtc = &mut self.iigs.board.rtc;
        if rtc.take_set() {
            self.offset = i64::from(rtc.seconds) - now;
        } else {
            rtc.seconds = (now + self.offset) as u32;
        }
    }

    fn nv(&self) -> Nv {
        Nv { ram: self.iigs.board.rtc.ram, offset: self.offset }
    }

    fn write(&mut self, files: &mut Files, st: &mut Storage) -> bool {
        let nv = self.nv();
        let ok = files.mkdirs(st, &gsnv::DIRS) && files.write(st, gsnv::PATH, &nv.encode());
        // 실패해도 같은 것을 프레임마다 다시 쓰지는 않는다
        (self.saved, self.pending) = (nv, None);
        crate::diag_note(format_args!("iigs: settings save {}", if ok { "OK" } else { "FAILED" }));
        ok
    }

    /// 바뀐 설정이 잠시 그대로면 쓴다
    pub fn autosave(&mut self, files: &mut Files, st: &mut Storage, frame: u32) -> bool {
        let nv = self.nv();
        if nv == self.saved {
            self.pending = None;
            return true;
        }
        match self.pending {
            Some((p, since)) if p == nv => frame.wrapping_sub(since) < SETTLE || self.write(files, st),
            _ => {
                self.pending = Some((nv, frame));
                true
            }
        }
    }

    /// 끄거나 기종을 바꾸기 전: 안 쓴 것이 있으면 바로
    pub fn flush(&mut self, files: &mut Files, st: &mut Storage) {
        if self.nv() != self.saved {
            self.write(files, st);
        }
    }

    /// Alt(왼쪽 = ⌘, 오른쪽 = Option)·Shift·Ctrl·Caps 를 ADB 수식 키로
    pub fn modifiers(&mut self, kb: &Keyboard, live: bool) {
        let [command, option] = kb.apple_keys();
        let bits = [(command, 0x80), (option, 0x40), (kb.caps, 0x04), (kb.ctrl_down(), 0x02), (kb.shift_down(), 0x01)];
        self.iigs.board.adb.modifiers = bits.into_iter().filter(|&(on, _)| on && live).fold(0, |m, (_, bit)| m | bit);
    }
}

/// 지금 기종의 블록 디스크를 다는 곳
pub fn drives<'a>(apple: &'a mut Machine, gs: &'a mut Option<Gs>, on: bool) -> &'a mut dyn Drives {
    match gs {
        Some(g) if on => &mut g.iigs,
        _ => apple,
    }
}
