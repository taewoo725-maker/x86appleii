// made in Kim.T.W. 수정일 : 2026-12-29
//! X86APPLEII R — Apple ][+ / //e / //c / IIgs. 드라이버 블록을 올리고 USB·키보드·소리·코어를 켠 뒤 Apple 을 돌린다.
//! F10 = 메뉴, F12 = Ctrl+Reset. ROM 은 USB 의 `SystemROMS` 에서 읽고, 없으면 대체 ROM.
#![no_std]
#![no_main]
#![deny(unsafe_code)]

mod bootvol;
// [오류 기록]
#[cfg(feature = "diag")]
mod devlog;
mod disks;
mod wifiboot;
mod wlan;
mod drv;
mod files;
mod growio;
mod gs;
mod gsstate;
mod harddisk;
mod log;
mod front;
mod inwin;
mod rec;
mod mixctl;
mod pick_hd;
mod pick_song;
mod midi;
mod midialloc;
mod netport;
mod printer;
mod roms;
mod scan;
mod sound;
mod store;
mod tapes;
#[allow(dead_code)]
mod titleboot;
mod sysstat;

use core::ffi::c_void;
use core::fmt::Write;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use a2_core::iigs::{SCREEN_H, SCREEN_W};
use a2_core::machine::{CLOCK_HZ_X100, CYCLES_FRAME, Machine, System};
use a2_core::slots::{Card, Slots};
use a2_shell::folders;
use a2_shell::{cardio, gsnv};
use a2_shell::config::Config;
use a2_shell::disklist::Name;
use a2_shell::gfx::Canvas;
use a2_shell::hotkeys::{Hot, Hotkeys};
use a2_shell::joy::{self, Joy};
use a2_shell::keys::{self, Key, Keyboard, UsbKbd};
use a2_shell::machines;
use a2_shell::paste::{self, Paste};
use a2_shell::menu::diskanim::{DiskAnim, Step};
use a2_shell::menu::mediawin::{self, Ev, Kind, MediaWin};
use a2_shell::menu::picker::{Out, Picker};
use a2_shell::menu::{self, Act};
use a2_shell::screen::{self, Monitor};
use a2_shell::statefile;
use a2_shell::sysview;
use a2_shell::debugwin;
use a2_shell::uifont::{self, Fonts};
use hal::BspToken;
use hal::uefi::{SystemTable, gop::Gop};
use log::{Line, diag_note};

static POOL: rt_sched::Pool = rt_sched::Pool::new();

const BLACK: u32 = 0x00_00_00;
const GREEN: u32 = 0x33_FF_66;
const WHITE: u32 = 0xEE_EE_EE;
const GREY: u32 = 0x99_99_99;
/// 파일 서비스 요청 표시 (드라이버 기억·기록 저장)
const DRVM_TAG: u32 = 0xC000_0D5E;
/// 위에 긋는 여섯 색 줄
const STRIPES: [u32; 6] = [0x61_BB_46, 0xFD_B8_27, 0xF5_82_1F, 0xE0_3A_3E, 0x96_3D_97, 0x00_9D_DC];

/// MIDI 카드가 슬롯에 꽂혀 있는가
fn midi_slot(on_gs: bool, cfg: &Config) -> bool {
    !on_gs && !cfg.system.is_iic() && cfg.slots.has(Card::Midi)
}

/// Apple 을 다시 켤 때 MIDI 음원과 USB MIDI 악기의 울리던 음을 끈다. 전면창이 연주하는 곡은 건드리지 않는다
fn hush_midi(synth: &mut midi::Midi, cfg: &Config, playing: bool, on_gs: bool, usb: Option<&mut io_boot::Storage>) {
    if !midi_slot(on_gs, cfg) || playing {
        return;
    }
    synth.hush();
    if let Some(u) = usb.filter(|_| cfg.midi.dev.iter().any(|d| d.sound == a2_midi::rack::USB)) {
        for ch in 0..16 {
            u.midi_send(&[0xB0 | ch, 123, 0]);
            u.midi_send(&[0xB0 | ch, 121, 0]);
        }
    }
}

/// 카드 없이 연 전면창·믹서·설정에서 바꾼 것을 재생기의 설정에 담는다 (음원은 한 대: 마지막에 고른 것)
fn keep_player(cfg: &mut Config, mix: &mut a2_midi::rack::Dev, s: &a2_midi::rack::Setup) {
    let dev = s.dev.iter().rev().find(|d| d.sound != a2_midi::rack::NONE).unwrap_or(&s.dev[0]);
    if dev.sound != cfg.player[0] {
        (cfg.player[0], cfg.player_cm64) = (dev.sound, false);
    }
    cfg.player[1] = dev.vol;
    *mix = *dev;
}

/// 일을 나눠 1..=N 을 더한다. 답이 맞고, 몇 개의 코어가 참여했는지 돌려준다.
fn share_work(t: &BspToken) -> (bool, u32) {
    const ITEMS: usize = 4096;
    let sum = AtomicU64::new(0);
    let cores = [const { AtomicU32::new(0) }; 8];
    POOL.par_for(t, ITEMS, 16, &|i| {
        let id = hal::cpu::apic_id() as usize;
        cores[(id / 32) % 8].fetch_or(1 << (id % 32), Ordering::Relaxed);
        let mut v = 0u64;
        for k in 0..2000u64 {
            v = core::hint::black_box(v + k);
        }
        core::hint::black_box(v);
        sum.fetch_add(i as u64 + 1, Ordering::Relaxed);
    });
    let n = ITEMS as u64;
    (sum.load(Ordering::Relaxed) == n * (n + 1) / 2, cores.iter().map(|c| c.load(Ordering::Relaxed).count_ones()).sum())
}

/// 0 으로 채운 새 메모리를 `T` 의 조각 `n` 개로
pub fn zeroed_slice<T: hal::place::Zeroable>(t: &BspToken, n: usize) -> Option<&'static mut [T]> {
    let b = hal::uefi::alloc_pages(t, (n * core::mem::size_of::<T>()).max(1), false)?;
    hal::place::zeroed_slice(b, n)
}

/// 드라이버 블록과 ROM 을 읽는다. USB 를 넘겨받기 전(펌웨어로 읽을 수 있을 때) 한 번만.
fn load_blocks(t: &BspToken, tsc_hz: u64, roms: &mut roms::Roms) -> wifiboot::Boot {
    match hal::uefi::file::BootVolume::open(t) {
        Ok(v) => {
            let v = bootvol::BootVol(v);
            roms.load(t, &v);
            drv::boot_blocks(t, &v, tsc_hz);
            // 지난 실행이 남긴 기록이 있으면 알린다 (이번에 끝낼 때 덮어씀)
            if let Some(n) = v.size(t, "X86APPLE.LOG") {
                diag_note(format_args!("log: last run left X86APPLE.LOG, {n} bytes"));
            }
            wifiboot::prepare(t, &v, tsc_hz)
        }
        Err(e) => {
            diag_note(format_args!("drv: boot volume not readable ({e:?}) - built-in drivers only"));
            wifiboot::Boot::default()
        }
    }
}

/// 부팅 USB 컨트롤러를 넘겨받아 예약 코어에서 돌린다 (파일·USB 키보드·USB 소리·유선랜). 못 하면 펌웨어 USB 그대로.
fn take_usb(t: &BspToken, tsc_hz: u64, wifi: Option<io_boot::WifiSetup>) -> Option<io_boot::Storage> {
    io_boot::set_diag_sink(|stage, s| if stage { log::diag_stage(s) } else { diag_note(format_args!("{s}")) });
    let net = io_boot::NetSetup { manual: None, wifi_manual: None, last: None, wifi_last: None, boot_wait_ms: 0, wifi };
    let started = io_boot::Storage::start_boot_net(t, io_boot::clock_from_hz(tsc_hz), net);
    drv::usb_sound_boot_done();
    match started {
        Ok(st) => {
            diag_note(format_args!("usbio: taken over (core {}, {}, kbd {}, mouse {})", st.cpu(), if st.is_exfat() { "exFAT" } else { "FAT" }, st.has_keyboard(), st.has_mouse()));
            Some(st)
        }
        Err(e) => {
            diag_note(format_args!("usbio: not used ({e:?}) - firmware USB continues"));
            None
        }
    }
}

/// 화면에 보이는 장치 상태
struct Status {
    screen: (usize, usize),
    cpus: (usize, usize),
    workers: usize,
    shared: (bool, u32),
    ps2: bool,
    usb_fw_kbd: usize,
}

/// 친 글자 줄
struct Typed {
    b: [u8; 48],
    n: usize,
}

impl Typed {
    fn key(&mut self, c: u8) {
        match c {
            0x08 | 0x7F => self.n = self.n.saturating_sub(1),
            b'\r' | 0x1B => self.n = 0,
            0x20..0x7F => {
                if self.n == self.b.len() {
                    self.n = 0;
                }
                self.b[self.n] = c;
                self.n += 1;
            }
            _ => {}
        }
    }
}

fn draw(c: &mut Canvas<'_>, st: &Status, sound: &Line, usb: Option<&io_boot::Storage>, typed: &Typed, last_key: u8, keys: &Hotkeys) {
    c.rect(0, 0, c.w, c.h, BLACK);
    let scale = (c.w / 640).max(1);
    let x = c.w / 20;
    let mut y = c.h / 20;
    for (i, rgb) in STRIPES.iter().enumerate() {
        c.rect(x, y + i * scale, 40 * scale, scale, *rgb);
    }
    y += 10 * scale;
    c.text(x, y, scale * 2, WHITE, concat!("X86APPLE II  R", env!("CARGO_PKG_VERSION")));
    y += 22 * scale;
    let mut row = |c: &mut Canvas<'_>, rgb: u32, args: core::fmt::Arguments<'_>| {
        let mut l = Line::new();
        let _ = l.write_fmt(args);
        c.text(x, y, scale, rgb, l.as_str());
        y += 10 * scale;
    };
    row(c, GREEN, format_args!("SCREEN  {} X {}   CPU {}/{}   WORKERS {}   SHARED {} ON {}", st.screen.0, st.screen.1, st.cpus.1, st.cpus.0, st.workers, if st.shared.0 { "OK" } else { "FAIL" }, st.shared.1));
    row(c, GREEN, format_args!("SOUND   {}", sound.as_str()));
    match usb {
        Some(u) => {
            row(c, GREEN, format_args!("USB     TAKEN OVER, CORE {}, {}, STICK {}", u.cpu(), if u.is_exfat() { "EXFAT" } else { "FAT" }, if u.stick_present() { "IN" } else { "OUT" }));
            let net = match (u.has_net(), u.net_is_pci()) {
                (true, true) => "PCI LAN STARTED",
                (true, false) => "USB LAN STARTED",
                (false, _) => "NO WIRED LAN",
            };
            row(c, GREEN, format_args!("NET     {net}"));
        }
        None => row(c, GREEN, format_args!("USB     FIRMWARE (NOT TAKEN OVER)")),
    }
    row(c, GREEN, format_args!("KEYS    PS/2 {}, FIRMWARE USB {}, OWN USB {}", if st.ps2 { "YES" } else { "NO" }, st.usb_fw_kbd, if usb.is_some_and(|u| u.keyboard_now()) { "YES" } else { "NO" }));
    row(c, GREEN, format_args!(""));
    row(c, WHITE, format_args!("]{}_", core::str::from_utf8(&typed.b[..typed.n]).unwrap_or("")));
    row(c, GREEN, format_args!("LAST KEY ${last_key:02X}     {} MENU   {} APPLE SCREEN", keys.text_of(Hot::Menu).as_str(), keys.text_of(Hot::Do(Act::StatusScreen)).as_str()));
    row(c, GREEN, format_args!(""));
    // 기록의 끝 몇 줄
    let shown = (c.h.saturating_sub(y) / (10 * scale)).saturating_sub(1).min(log::LINES);
    let end = log::count();
    let mut buf = [0u8; log::WIDTH];
    for i in end.saturating_sub(shown)..end {
        if let Some(l) = log::line(i, &mut buf) {
            c.text(x, y, scale, GREY, l);
            y += 10 * scale;
        }
    }
}

/// 기록을 USB 의 `X86APPLE.LOG` 에 (넘겨받은 USB 일 때만)
fn save_log(t: &BspToken, st: &mut io_boot::Storage, tsc_hz: u64) {
    const LOG_TAG: u32 = DRVM_TAG + 1;
    let Some(out) = hal::uefi::alloc_pages(t, log::LINES * (log::WIDTH + 2), false) else { return };
    let mut n = 0;
    let mut buf = [0u8; log::WIDTH];
    for i in log::count().saturating_sub(log::LINES)..log::count() {
        if let Some(l) = log::line(i, &mut buf) {
            out[n..n + l.len()].copy_from_slice(l.as_bytes());
            out[n + l.len()..n + l.len() + 2].copy_from_slice(b"\r\n");
            n += l.len() + 2;
        }
    }
    io_boot::allow_writes();
    if st.client().save(LOG_TAG, "X86APPLE.LOG", &out[..n]).is_err() {
        diag_note(format_args!("log: save request failed"));
        return;
    }
    // 끝났다는 답을 받고 나서 서비스를 멈춘다 (최대 5 초)
    let end = hal::time::tsc() + tsc_hz * 5;
    while hal::time::tsc() < end {
        if let Some(d) = st.client().poll(out)
            && d.tag == LOG_TAG
        {
            if d.status != io_svc::status::OK {
                diag_note(format_args!("log: save failed (status {})", d.status));
            }
            return;
        }
        core::hint::spin_loop();
    }
}

const NO_USB: &str = "USB 를 넘겨받지 못해 디스크를 쓸 수 없습니다";
const NO_USB_SAVE: &str = "USB 를 넘겨받지 못해 저장할 수 없습니다";
/// 넣는 움직임이 끝난 뒤의 부팅을 키처럼 넣는 번호
const BOOT_NOW: Key = Key::Fn(0xFF);
/// "상태 저장"을 켠 기종을 켠 뒤의 불러오기를 키처럼 넣는 번호
const RESUME: Key = Key::Fn(0xFE);
const UNSAVED: &str = "저장 실패 (디스크·테이프·가상 하드·녹화·상태) - 한 번 더 고르면 그냥 끝냅니다";
const NO_DRIVE: &str = "드라이브가 빠져 있습니다 (기종 - 슬롯 구성에서 꽂습니다)";

/// 슬롯 구성을 지금 기종의 기계에
fn set_slots(apple: &mut Machine, gs: &mut Option<gs::Gs>, on_gs: bool, slots: Slots) {
    match gs {
        Some(g) if on_gs => g.iigs.set_slots(slots),
        _ => apple.set_slots(slots),
    }
}

fn run(t: &BspToken) -> Option<()> {
    let (tsc_hz, _) = hal::uefi::tsc_calibrate(t);
    let gop = Gop::locate(t)?;
    gop.set_mode(t, gop.pick_mode());
    let m = gop.now();
    let (w, h) = (m.w as usize, m.h as usize);
    let px = hal::uefi::alloc_u32(t, w * h, false)?;
    let mut c = Canvas { px, w, h };
    // 부팅 단계를 한 줄씩 보인다 — 실기에서 멈추면 마지막 줄이 멈춘 단계다
    let scale = (w / 640).max(1);
    let mut step_y = h / 20;
    let mut step = |c: &mut Canvas<'_>, s: &str| {
        // 부팅 타이틀이 떠 있으면 글은 기록에만 남기고 방을 조금 밝힌다
        if titleboot::quiet() {
            (0..8).for_each(|_| titleboot::stage());
        } else {
            c.text(w / 20, step_y, scale, GREEN, s);
            step_y += 10 * scale;
            gop.blt(t, c.px, m.w, (0, 0, m.w, m.h));
        }
        log::diag_stage(s);
    };

    // 메뉴 글꼴 (앱에 들어 있음, 켤 때 한 번 풂)
    let fonts = zeroed_slice::<u8>(t, uifont::need()).and_then(Fonts::unpack);
    if fonts.is_none() {
        diag_note(format_args!("menu: font not ready - menu is off"));
    }

    // USB 를 넓히라고 확인받고 다시 시작했으면 여기서 (USB 를 넘겨받기 전에만 펌웨어로 쓸 수 있다)
    if let Some(f) = &fonts {
        growio::run_if_asked(t, &mut c, f, &gop, tsc_hz);
    }
    let found = growio::peek(t);
    // 부팅 타이틀: 켜자마자 올리고, 준비는 그 뒤에서 한다
    titleboot::arm();
    titleboot::start(t);
    titleboot::set_tsc_hz(tsc_hz);

    let mut apple = Machine::new(); // 약 1.8 MB (스택은 16 MiB)
    let mut roms = roms::Roms::default();

    // 순서가 중요: 드라이버 블록(펌웨어로 읽기) → USB 넘겨받기 → 키보드 → 소리 → 일꾼 코어
    step(&mut c, "1/5 DRIVER BLOCKS");
    let wifi = load_blocks(t, tsc_hz, &mut roms);
    step(&mut c, "2/5 USB");
    titleboot::hold(); // 화면 장치가 바뀔 수 있는 구간
    hal::uefi::connect_all(t);
    titleboot::screen_changed(t, gop, gop.now());
    let mut usb = take_usb(t, tsc_hz, wifi.setup);
    step(&mut c, "3/5 KEYBOARD");
    let ps2 = hal::uefi::ps2::start(t);
    let usb_fw_kbd = hal::uefi::usbkbd::scan(t);
    step(&mut c, "4/5 SOUND");
    let (mut sound, mut writer) = sound::open(t, usb.as_ref(), tsc_hz);
    drv::sound_result(sound.codec());
    step(&mut c, "5/5 CPU CORES");
    let info = rt_sched::uefi::start(t, &POOL, rt_sched::uefi::StartConfig { reserve: usize::from(usb.is_some()), ..Default::default() });
    let status = Status {
        screen: (w, h),
        cpus: (info.cpus_total, info.cpus_enabled),
        workers: POOL.workers_started(),
        shared: share_work(t),
        ps2: ps2.present,
        usb_fw_kbd,
    };
    diag_note(format_args!("boot: screen {w}x{h}, cpu {}/{}, workers {}, shared {} on {}", info.cpus_enabled, info.cpus_total, status.workers, if status.shared.0 { "ok" } else { "FAIL" }, status.shared.1));
    diag_note(format_args!("boot: sound {}", sound.line().as_str()));
    diag_note(format_args!("boot: ps2 {}, firmware usb keyboards {}, own usb keyboard {}", ps2.present, usb_fw_kbd, usb.as_ref().is_some_and(|u| u.has_keyboard())));
    diag_note(format_args!("boot: wired lan {}", usb.as_ref().is_some_and(|u| u.has_net())));
    // 끝내기 전에 멈추거나 전원을 꺼도 남게, 부팅이 끝나면 바로 한 번 적는다
    if let Some(u) = usb.as_mut() {
        save_log(t, u, tsc_hz);
    }

    let mut kb = Keyboard::new();
    let mut usb_kbds = [UsbKbd::default(); 8];
    // 가상 하드를 못 써서 한 번 막은 칸
    let mut vhd_warned: Option<u8> = None;
    let mut own_kbds = [UsbKbd::default(); 2]; // 넘겨받은 USB 의 키보드마다
    let mut typed = Typed { b: [0; 48], n: 0 };
    let mut last_key = 0u8;
    let mut typed_count = 0u32;
    let mut beep = 0u32; // 음량을 바꿨을 때 들려 줄 삑 (남은 프레임)
    let mut phase = 0u32;
    let mut sound_buf = [0i16; 2048];
    let mut mb_buf = [0i16; 2048];
    let mut bus = mixctl::Bus::new();
    let mut mixer_win = mixctl::MixCtl::new();
    // Apple 한 프레임의 실제 길이 (17,030 사이클)
    let frame = (u128::from(tsc_hz) * u128::from(CYCLES_FRAME) * 100 / u128::from(CLOCK_HZ_X100)) as u64;
    let mut next = hal::time::tsc() + frame;
    let mut n = 0u32;
    let mut menus = menu::State::new();
    let (mut paused, mut status_screen) = (false, false);
    // CPU 상태 보기, 조이스틱으로 갈 입력
    let mut stats = sysstat::Stats::new(t, tsc_hz, frame, (info.cpus_enabled, info.cpus_total));
    let mut pads = joy::Input::new();
    // 화면 전체를 다시 그려야 하는지, 마지막으로 그린 Apple 화면의 지문
    let mut redraw = true;
    // MIDI 창의 값이 바뀌어 다시 그려야 함
    let mut panel_dirty = false;
    // F9 로 연 MIDI 창이 Apple 을 세움 (그때 Apple 이 MIDI 를 보내고 있지 않았으면). 마지막으로 보낸 장
    let (mut panel_hold, mut midi_seen) = (false, None);
    let mut shown = 0u64;
    let mut files = files::Files::new(t, tsc_hz)?;
    let mut disks = disks::Disks::new(t)?;
    let mut drive_sound = a2_shell::drivesound::DriveSound::new();
    let mut debug = debugwin::DebugWin::new();
    let mut debug_was_paused = false;
    let mut help: Option<a2_shell::helpwin::Topic> = None;
    // 디버거의 "주소까지"가 포기하는 명령 수 (약 3 초 분량)
    const DEBUG_MOST: u32 = 1_000_000;
    let mut hard = harddisk::HardDisks::new(t, harddisk::Kind::Hard)?;
    let mut d35 = harddisk::HardDisks::new(t, harddisk::Kind::Disk35)?;
    let mut store = store::Store::new(t)?;
    // 디스크 고르기 화면과 넣고 빼는 움직임. `boot_floppy` = 이번 부팅만 드라이브 1(참)·하드(거짓) 먼저
    let mut pick = Picker::new();
    let mut anim = DiskAnim::new();
    // [오류 기록 시작]
    #[cfg(feature = "diag")]
    if let Some(u) = usb.as_mut() {
        devlog::boot(t, &mut files, u);
    }
    // [오류 기록 끝]
    let mut media = MediaWin::new();
    // 하드 이미지·가상 하드 폴더 고르기 (X86MSX 의 파일 고르기 창)
    let mut hd_pick = {
        let bytes = hal::uefi::alloc_pages(t, pick_hd::ENTRIES * size_of::<pick_hd::Ent>(), false)?;
        pick_hd::HdPick::new(hal::place::place_filled(bytes, pick_hd::ENTRIES, pick_hd::Ent::EMPTY)?)
    };
    // 테이프 창을 메뉴에서 열었는가 (Esc 로 그 메뉴에 돌아감)
    let mut tape_menu = false;
    let mut media_menu = false;
    let mut boot_floppy = None::<bool>;
    // 그 부팅 동안 설정 대신 따르는 차례 (다음 전원 켜기까지)
    let mut boot_order = None::<bool>;
    // 다시 그릴 것이 있음, 다음 바퀴에 부팅
    let (mut pick_new, mut pick_key, mut boot_now) = (false, false, false);
    let mut tapes = tapes::Tapes::new(t)?;
    let paste_text = hal::uefi::alloc_pages(t, paste::MAX, false)?;
    // 골라 둔 ROM 파일을 읽는 자리
    let rom_buf = hal::uefi::alloc_pages(t, roms::MAX, false)?;
    let mut pasting = Paste::default();
    // 불러올 내 구성 (기종을 바꾸는 길에서 씀)
    let mut pending_set = None;
    let mut printer = printer::Printer::new(t)?;
    // MIDI 카드의 음원. 합성은 일꾼 코어에서 (큰 스택)
    let mut synth = midi::Midi::new(t)?;
    let mut panel = front::Front::new(t)?;
    // 하드 창·고르기 창(X86MSX 것)이 쓰는 글꼴도 켤 때 풀어 둔다
    panel.load_fonts(t);
    let mut input = inwin::InWin::new();
    let mut mouse_scale = inwin::Scale::default();
    let mut rec = rec::Rec::new();
    let mut rec_stop = false;
    rt_sched::set_join_stack(0, hal::uefi::alloc_pages(t, 4 << 20, false)?);
    if let Some(u) = usb.as_mut() {
        synth.scan(&mut files, u);
    }
    // 지난 프레임의 표본 수
    let mut synth_n = 800;
    // 카드 없는 재생기의 좌우·끄기·받는 채널 (켠 동안만)
    let mut player_mix = a2_midi::rack::Dev::new(a2_midi::rack::NONE);
    // Uthernet 카드의 통신 (랜·무선랜이 켜졌을 때만)
    let mut lan = usb.as_mut().and_then(|u| u.take_net());
    // 시계 카드: 켤 때 읽은 PC 시각에 TSC 를 더한다
    let (clock_base, clock_from) = (hal::uefi::get_time(t).map_or(0, gsnv::mac_seconds), hal::time::tsc());
    // 화면 아래 알림과 남은 프레임
    let (mut note, mut note_left) = ("", 0u32);
    // 지난 설정을 읽고 그때의 디스크를 넣은 뒤에 켠다 (드라이브 1 에 디스크가 있으면 그것으로 부팅)
    let mut cfg = Config::default();
    if let Some(u) = usb.as_mut() {
        // 새 폴더가 없고 옛 폴더만 있는 것은 옛 폴더를 쓴다 (디스크·하드·테이프 따로)
        let mut has = |d: &str| files.list(u, d, |_, _| {}).is_ok();
        folders::use_old(
            !has(folders::DISK) && has(folders::OLD_DISK),
            !has(folders::HARD) && has(folders::OLD_HARD),
            !has(folders::CAS) && has(folders::OLD_CAS),
        );
        make_folders(&mut files, u);
        store.migrate(&mut files, u);
        cfg = store.load_config(&mut files, u, |s| roms.has(s));
        store.load_recent(&mut files, u);
        tapes.load(&mut files, u);
    }
    // IIgs 는 ROM 이 있을 때만 (메모리 8 MB 를 한 번 잡아 계속 씀)
    let mut gs = roms.gs(cfg.gs.rom3).and_then(|(rom, chars)| gs::Gs::new(t, rom, chars, tsc_hz));
    if let (Some(g), Some(u)) = (gs.as_mut(), usb.as_mut()) {
        g.load(&mut files, u);
    }
    if cfg.system == System::Gs && gs.is_none() {
        cfg.system = System::Plus;
        cfg.slots = Slots::recommended(System::Plus);
        // IIgs 때 읽은 설정(속도·모니터·디스크 따위)이 ][+ 에 섞이지 않게 ][+ 의 것을 읽는다
        if let Some(u) = usb.as_mut() {
            store.load_machine(&mut files, u, &mut cfg);
        }
    }
    let mut on_gs = cfg.system == System::Gs;
    // Laser 128EX/2 의 시계 칩에 줄 PC 시계
    let pc_clock = gs::Clock::start(t, tsc_hz);
    if !on_gs {
        roms.apply(cfg.system, &mut apple);
    }
    set_slots(&mut apple, &mut gs, on_gs, cfg.slots);
    if let Some(u) = usb.as_mut() {
        if let Some(name) = cfg.rom_file.filter(|_| !on_gs) {
            roms::load_chosen(&mut files, u, cfg.system, name.as_str(), &mut apple, rom_buf);
        }
        if !disks.restore(&mut files, u, gs::drives(&mut apple, &mut gs, on_gs), &cfg) | !hard.restore(t, &mut files, u, gs::drives(&mut apple, &mut gs, on_gs), &cfg) | !d35.restore(t, &mut files, u, gs::drives(&mut apple, &mut gs, on_gs), &cfg) {
            (note, note_left) = ("지난번 디스크를 넣지 못했습니다", 240);
        }
        store.keep(Config { disk: disks.names, hdd: hard.names(), d35: d35.names(), ..cfg });
    }
    apple.set_mono(cfg.monitor.is_mono());
    apple.set_sharp(cfg.monitor == Monitor::Sharp);
    apple.power_on();
    if let Some(g) = gs.as_mut() {
        g.configure(&cfg.gs, &roms);
        g.iigs.power_on();
    }
    // 지난번에 "최대"로 두었으면 CPU 를 많이 쓰는 까닭을 알린다
    if cfg.speed == 0 && note.is_empty() {
        (note, note_left) = ("속도가 최대라 CPU 를 많이 씁니다 (설정 - 시스템에서 바꿈)", 480);
    }
    // //c+ 펌웨어는 리셋 뒤 2초쯤에야 사과 키를 본다: 짧게 눌러도 되게 그동안 누른 것으로 둔다 (남은 바퀴 수, 키)
    let mut apple_hold = (0u32, [false; 2]);
    // 준비 끝: 방이 환해지고 모니터 속으로 들어간다
    titleboot::set_name(machines::info(cfg.system).name);
    // 부팅에서 생긴 문제는 타이틀 아래에 적는다
    if usb.is_none() {
        titleboot::problem(NO_USB);
    } else if !on_gs && !roms.has_file(cfg.system) {
        titleboot::problem("Apple ROM 이 없어 대체 ROM 으로 켭니다");
    }
    match titleboot::finish(t) {
        Some((ready, end)) => diag_note(format_args!("title: the boot was ready {ready} ms after the title came up, the Apple starts at {end} ms")),
        None => diag_note(format_args!("title: off (no memory or no picture)")),
    }
    // 무선랜 창·자동 접속. IO 코어는 켜라고 알리기 전에는 랜을 꺼 두므로 여기서 스위치도 알린다 (무선은 설정대로)
    let mut wlan = wlan::Wlan::new(t, lan.as_ref(), wifi.off, cfg.wifi_on);
    let mut wlan_save = false;
    // "상태 저장"을 켠 기종: 켜고(기종을 바꾸고) 나서 지난번 상태를 불러온다
    let mut resume = cfg.keep_state;
    let restart = loop {
        let mut keys = [None; 16];
        let mut nk = 0;
        let mut put = |k| {
            if nk < keys.len() {
                keys[nk] = Some(k);
                nk += 1;
            }
        };
        // 넣고 빼는 움직임이 끝나면 메뉴 자리를 돌려주고, 부탁받았으면 부팅
        let moving = anim.step(hal::time::tsc() / (tsc_hz / 1000).max(1));
        if let Step::Done(boot) = moving {
            // 디스크 창에서 넣었으면 창에 남는다
            menus.done();
            if boot {
                menus.forget();
                media.close();
            } else if media.is_open() {
                menus.lend();
            }
            redraw = true;
            boot_now = boot;
        }
        if core::mem::take(&mut boot_now) {
            put(BOOT_NOW);
        }
        if core::mem::take(&mut resume) {
            put(RESUME);
        }
        hal::uefi::ps2::poll(t, |b| {
            if let Some(k) = kb.ps2(b) {
                put(k);
            }
        });
        hal::uefi::usbkbd::poll(t, |i, r| usb_kbds[i & 7].report(r, &mut kb, &mut put));
        // USB 키보드는 누르고 있어도 보고가 한 번뿐이라 반복은 여기서
        if let Some(k) = kb.repeat(hal::time::tsc() / (tsc_hz / 1000).max(1)) {
            put(k);
        }
        let mut clicks: [Option<(i32, i32, u8)>; 16] = [None; 16];
        if let Some(u) = usb.as_mut() {
            // 글자가 하나 나오면 나머지 보고는 다음 바퀴에: 화면이 밀려도 그 글자를 누른 때의 Ctrl·Shift 로 본다
            let mut got = false;
            while !got && let Some((i, r)) = u.poll_key_report() {
                own_kbds[usize::from(i) & 1].report(&r, &mut kb, &mut |k| {
                    got = true;
                    put(k);
                });
            }
            while let Some((_, p)) = u.poll_pad() {
                match p.idx {
                    0 => pads.pad(p.joy, [p.axes[0], p.axes[1]]),
                    1 => pads.pad2(p.joy, [p.axes[0], p.axes[1]]),
                    _ => {}
                }
            }
            if u.pad_mask() & 1 == 0 {
                pads.pad_gone();
            }
            if u.pad_mask() & 2 == 0 {
                pads.pad2_gone();
            }
            // //c 내장 마우스 = USB 마우스. 조이스틱으로 쓰면 그쪽만
            while let Some(m) = u.poll_mouse() {
                if input.is_open() {
                    input.moved(i32::from(m.dx), i32::from(m.dy), m.buttons);
                } else if panel.is_open() && !menus.open && !midi_slot(on_gs, &cfg) && cfg.usb_mouse {
                    // 카드 없이 연 전면창: 마우스는 창이 받는다 (USB 를 놓은 뒤에)
                    if let Some(e) = clicks.iter_mut().find(|e| e.is_none()) {
                        *e = Some((i32::from(m.dx), i32::from(m.dy), m.buttons));
                    }
                } else if !menus.open && cfg.usb_mouse {
                    let (dx, dy) = mouse_scale.apply(&cfg, [i32::from(m.dx), i32::from(m.dy)]);
                    let down = m.buttons & 1 != 0;
                    match gs.as_mut() {
                        _ if cfg.joystick == Joy::Mouse || cfg.joy2 == Joy::Mouse => pads.mouse(dx, dy, m.buttons),
                        _ if !cfg.apple_mouse => {}
                        Some(g) if on_gs => g.iigs.board.adb.move_mouse(dx, dy, down),
                        _ => {
                            apple.mouse(dx, dy, down);
                        }
                    }
                }
            }
        }
        for (dx, dy, buttons) in clicks.into_iter().flatten() {
            let got = panel.mouse(dx, dy, buttons, &mut synth, &mut files, usb.as_mut());
            if let Some(sound) = got.player {
                cfg.player[0] = sound;
            }
            if let Some(on) = got.cm64 {
                cfg.player_cm64 = on;
            }
            if let Some(rom) = got.mt_rom {
                cfg.player_mt = rom;
            }
            redraw |= got.redraw;
        }
        apple_hold.0 = apple_hold.0.saturating_sub(u32::from(!menus.open));
        // 입력 장치 창이 떠 있는 동안 조이스틱 값은 Apple 에 가지 않는다
        let sticks = [inwin::stick(&pads, cfg.joystick, &cfg.joy_keys[0], &kb), inwin::stick(&pads, cfg.joy2, &cfg.joy_keys[1], &kb)];
        let stick = sticks[0].filter(|_| !input.is_open() && !wlan.is_open());
        let second = sticks[1].filter(|_| !input.is_open());
        for (n, v) in [stick.map(|s| s.x), stick.map(|s| s.y), second.map(|s| s.x), second.map(|s| s.y)].into_iter().enumerate() {
            apple.set_paddle(n, v.unwrap_or(255));
        }
        apple.set_floppy_first(boot_order.unwrap_or(cfg.floppy_first));
        for (b, down) in kb.apple_keys().into_iter().enumerate() {
            apple.set_button(b, (down || stick.is_some_and(|s| s.buttons[b]) || apple_hold.0 > 0 && apple_hold.1[b]) && !menus.open && !wlan.is_open());
        }
        apple.set_button(2, second.is_some_and(|s| s.buttons[0]) && !menus.open);
        if let Some(g) = gs.as_mut() {
            g.modifiers(&kb, !menus.open);
            let b = &mut g.iigs.board;
            b.paddles = [stick.map(|s| s.x), stick.map(|s| s.y), second.map(|s| s.x), second.map(|s| s.y)];
            b.buttons = stick.filter(|_| !menus.open).map_or([false; 2], |s| s.buttons);
            b.floppy_first = boot_order.unwrap_or(cfg.floppy_first);
        }
        redraw |= menus.animate();
        let (again, said) = wlan.tick(kb.down[0xB8], &mut cfg, (hal::time::tsc() / (tsc_hz / 1000).max(1)) as u32);
        redraw |= again;
        if let Some(said) = said {
            (note, note_left, redraw) = (said, 240, true);
        }
        // 가상 하드에 쓴 것은 2초 쉬면 폴더에 되돌린다
        if let Some(u) = usb.as_mut() {
            let said = hard.step(&mut files, u, tsc_hz * 2);
            if !said.is_empty() {
                (note, note_left, redraw) = (said, 600, true);
            }
        }
        // 디스크·하드 창: 든 것과 최근 파일을 맞추고 움직임을 나아가게 한다
        let mut media_moving = false;
        if let Some(kind) = media.kind() {
            redraw |= media.sync(match kind {
                Kind::Disk => mediawin::Units { names: [disks.names[0], disks.names[1]], protect: [disks.protect[0], disks.protect[1]] },
                Kind::Hard => mediawin::Units { names: hard.names(), protect: hard.protect },
            });
            let place = media.sel() + if kind == Kind::Hard { 2 } else { 0 };
            media.set_recent(core::array::from_fn(|i| store.recent.get(place, i)));
            media_moving = media.step(hal::time::tsc() / (tsc_hz / 1000).max(1));
        }
        apple.set_time(cardio::civil(clock_base + ((hal::time::tsc() - clock_from) / tsc_hz.max(1)) as i64));
        if core::mem::take(&mut wlan_save)
            && let Some(u) = usb.as_mut()
        {
            (cfg.protect, cfg.disk) = (disks.protect, disks.names);
            (cfg.hdd_protect, cfg.hdd) = (hard.protect, hard.names());
            (cfg.d35_protect, cfg.d35) = (d35.protect, d35.names());
            if !store.save_config(&mut files, u, cfg) {
                (note, note_left, redraw) = ("무선 설정을 저장하지 못했습니다", 600, true);
            }
        }
        let mut exit = None;
        // 키가 없어도 창의 움직임이 끝나 할 일이 생기면 한 번 돈다
        let wake = media.has_pending().then_some(Key::Other(0));
        for k in keys.iter().flatten().chain(wake.iter()) {
            // 앱이 키처럼 넣은 것(부팅·불러오기·창 깨우기)은 눌린 키가 아니다: 어느 창도 가져가지 않는다
            let order = matches!(*k, BOOT_NOW | RESUME);
            let (code, mods) = if order || *k == Key::Other(0) { (0, 0) } else { kb.press_info() };
            if let Some(e) = menus.key_edit.as_mut().filter(|_| !order) {
                if e.press(code, mods, &mut cfg.hotkeys) {
                    menus.key_edit = None;
                }
                redraw = true;
                continue;
            }
            // 바꾼 단축키: 메뉴는 늘 F10 으로 받으므로 메뉴 키를 F10 으로 옮긴다
            let hot = cfg.hotkeys.find(code, mods);
            let k = &match *k {
                _ if hot == Some(Hot::Menu) => Key::Fn(keys::F10),
                Key::Fn(keys::F10) => Key::Other(keys::F10),
                k => k,
            };
            // Win+H: 지금 화면의 도움말. 떠 있는 동안 키는 아무 데도 가지 않는다
            if !order {
                let win = kb.down[0xDB] || kb.down[0xDC];
                if help.is_some() {
                    if matches!(*k, Key::Ascii(0x1B) | Key::Fn(keys::F10)) || win && code == 0x23 {
                        help = None;
                        redraw = true;
                    }
                    continue;
                }
                if win && code == 0x23 {
                    use a2_shell::helpwin::Topic;
                    use menu::mediawin::Kind;
                    help = Some(match () {
                        () if debug.is_open() => Topic::Debugger,
                        () if pick.is_open() => Topic::DiskPick,
                        () if hd_pick.is_open() => Topic::HardPick,
                        () if media.kind() == Some(Kind::Hard) => Topic::HardWin,
                        () if media.is_open() => Topic::DiskWin,
                        () if wlan.is_open() => Topic::Wifi,
                        () if input.is_open() => Topic::Input,
                        () if mixer_win.is_open() => Topic::Mixer,
                        () if panel.is_open() => Topic::Midi,
                        () if tapes.is_open() => Topic::Tape,
                        () => menus.help_topic().unwrap_or(Topic::Apple),
                    });
                    redraw = true;
                    continue;
                }
            }
            // 디버거: F10 말고는 창이 받는다
            if debug.is_open() && !menus.open && !order {
                redraw = true;
                if *k == Key::Fn(keys::F10) {
                    debug.close();
                    paused = debug_was_paused;
                } else {
                    let Key::Ascii(a) = *k else { continue };
                    let mut io = harddisk::Io { hd: &mut hard, d35: &mut d35, files: &mut files, st: usb.as_mut() };
                    match debug.key(a, &mut apple) {
                        debugwin::Cmd::Stay => continue,
                        debugwin::Cmd::Close => {
                            debug.close();
                            paused = debug_was_paused;
                            continue;
                        }
                        debugwin::Cmd::Step => apple.debug_step(&mut io),
                        debugwin::Cmd::Over => match debug.after_call() {
                            Some(to) if !apple.debug_run_to(to, DEBUG_MOST, &mut io) => debug.say("돌아오지 않아 멈췄습니다"),
                            Some(_) => {}
                            None => apple.debug_step(&mut io),
                        },
                        debugwin::Cmd::Frame => apple.run_frame_with(&mut io),
                        debugwin::Cmd::RunTo(to) => {
                            if !apple.debug_run_to(to, DEBUG_MOST, &mut io) {
                                debug.say("그 주소에 닿지 않아 멈췄습니다");
                            }
                        }
                    }
                    debug.look(&mut apple);
                    continue;
                }
            }
            // 무선랜 창: 글자를 쓰는 창이라 F10(메뉴) 말고는 모두 창이 받는다
            if wlan.is_open() && !menus.open && !order {
                if *k == Key::Fn(keys::F10) {
                    wlan_save |= wlan.close(&mut cfg);
                    redraw = true;
                } else {
                    if wlan.key(code, mods & a2_shell::hotkeys::SHIFT != 0, &mut cfg) {
                        wlan_save |= wlan.close(&mut cfg);
                    }
                    redraw = true;
                    continue;
                }
            }
            let names = disks.names;
            let (images, small) = (hard.names(), d35.names());
            let view = menu::View {
                can_save: usb.is_some(),
                volume: cfg.volume,
                muted: cfg.muted,
                drive_sound: cfg.drive_sound,
                level: 0,
                paused,
                speed: cfg.speed,
                monitor: cfg.monitor,
                scanlines: cfg.scanlines,
                mask: cfg.mask,
                remember: cfg.remember,
                pasting: pasting.active(),
                system: cfg.system,
                slots: cfg.slots,
                midi_card: cfg.slots.has(Card::Midi),
                roms: roms.present(),
                gs: cfg.gs,
                gs_roms: roms.gs_present(),
                caps: kb.caps,
                status_screen,
                drive: names.each_ref().map(|n| n.as_ref().map(|n| n.leaf())),
                protect: disks.protect,
                hard: [images[0].as_ref().map(|n| n.leaf()), images[1].as_ref().map(|n| n.leaf())],
                hard_protect: hard.protect,
                hard_active: 0,
                no_hard: !on_gs && !apple.takes_hdd(),
                disk35: small.each_ref().map(|n| n.as_ref().map(|n| n.as_str())),
                protect35: d35.protect,
                active35: 0,
                active: 0,
                files: disks.list.names(),
                floppy_first: cfg.floppy_first,
                keep_state: cfg.keep_state,
                joystick: cfg.joystick,
                usb_mouse: cfg.usb_mouse,
                apple_mouse: cfg.apple_mouse,
                recording: rec.on(),
                hotkeys: cfg.hotkeys,
                room: found.room,
            };
            let mut act = None;
            // 하드 창에서 튀어나오는 움직임이 끝났으면 이제 뺀다
            if let Some(Ev::Act(a)) = media.take_pending() {
                (act, redraw) = (Some(a), true);
            }
            // 이 일을 메뉴에서 골랐는가 (디스크·테이프 창의 Esc 가 그 메뉴로 돌아감)
            let mut from_menu = false;
            if order {
                act = Some(if *k == BOOT_NOW { Act::PowerCycle } else { Act::Resume });
            } else if anim.active() {
                anim.skip();
            } else if pick.is_open() {
                pick_key = true;
                match pick.key(*k, kb.ctrl_down(), kb.backspace()) {
                    Out::Stay => {}
                    Out::Close => {
                        menus.done();
                        if media.is_open() {
                            menus.lend();
                        }
                        redraw = true;
                    }
                    Out::Insert(name, boot) => {
                        menus.done();
                        if boot {
                            menus.forget();
                            media.close();
                        } else if media.is_open() {
                            menus.lend();
                        }
                        act = Some(Act::Insert(pick.target(), name, boot));
                    }
                }
            } else if hd_pick.is_open() {
                match hd_pick.key(*k, code == 0xD2, code == 0xD3, kb.backspace(), &mut files, usb.as_mut()) {
                    pick_hd::Picked::Stay | pick_hd::Picked::Close => {}
                    pick_hd::Picked::Chosen(unit, name) => act = Some(Act::Insert(menu::HARDS[unit], name, false)),
                    pick_hd::Picked::Unmount(unit) => act = Some(Act::EjectHard(unit as u8)),
                    pick_hd::Picked::Failed(why) => (note, note_left) = (why, 240),
                }
                redraw = true;
                next = next.max(hal::time::tsc());
            } else if media.is_open() {
                // Shift·Ctrl 과 함께 누른 F3·F4 는 창의 "다음 디스크"·"꺼내기"가 아니다
                let modified = mods & (a2_shell::hotkeys::SHIFT | a2_shell::hotkeys::CTRL) != 0 && matches!(*k, Key::Fn(keys::F3 | keys::F4));
                match if modified { Ev::None } else { media.key_with(*k, mods & a2_shell::hotkeys::SHIFT != 0) } {
                    Ev::None => {}
                    Ev::Close => {
                        media.close();
                        if media_menu {
                            menus.resume();
                        } else {
                            menus.done();
                        }
                    }
                    Ev::Act(a) => act = Some(a),
                    Ev::Run(floppy) => {
                        media.close();
                        menus.done();
                        menus.forget();
                        (boot_floppy, boot_now) = (Some(floppy), true);
                    }
                }
                redraw = true;
            } else if tapes.is_open() {
                let said;
                (act, said) = tapes.key(*k, &mut files, usb.as_mut(), &mut apple);
                if tapes.take_back() && tape_menu {
                    tape_menu = false;
                    menus.resume();
                }
                if !said.is_empty() {
                    (note, note_left) = (said, 240);
                }
                redraw = true;
                // 파일 작업으로 밀린 시간은 따라잡지 않음
                next = next.max(hal::time::tsc());
            } else if mixer_win.is_open() && !menus.open && *k != Key::Fn(keys::F10) {
                if let mixctl::Done::Save = mixer_win.key(*k, &mut cfg) {
                    let ok = usb.as_mut().is_some_and(|u| {
                        (cfg.protect, cfg.disk) = (disks.protect, disks.names);
                        (cfg.hdd_protect, cfg.hdd) = (hard.protect, hard.names());
                        (cfg.d35_protect, cfg.d35) = (d35.protect, d35.names());
                        store.save_config(&mut files, u, cfg)
                    });
                    mixer_win.saved(ok);
                }
                redraw = true;
            } else if input.is_open() && !menus.open && *k != Key::Fn(keys::F10) {
                let dev = inwin::Devices { mouse: usb.as_ref().is_some_and(|u| u.has_mouse()), pads: usb.as_ref().map_or(0, |u| u.pad_mask()) };
                input.key(*k, code, &mut cfg, &dev);
                redraw = true;
            } else if panel.is_open() && !menus.open && *k != Key::Fn(keys::F10) && !matches!(hot.and_then(|h| h.act(cfg.speed, cfg.monitor)), Some(Act::VidRec | Act::Screenshot)) {
                // MIDI 창: F9 는 닫기, 나머지는 창이 받는다 (Apple 은 그대로 돈다)
                if hot.and_then(|h| h.act(cfg.speed, cfg.monitor)) == Some(Act::MidiFront) {
                    panel.close();
                } else {
                    let got = panel.key(*k, kb.backspace(), &mut synth, &mut files, usb.as_mut());
                    if let Some(sound) = got.player {
                        cfg.player[0] = sound;
                    }
                    if let Some(on) = got.cm64 {
                        cfg.player_cm64 = on;
                    }
                    if let Some(s) = got.setup {
                        // 카드 없이 열었으면 전면창의 음량만 기억하고 카드의 음원 구성은 그대로 둔다
                        match midi_slot(on_gs, &cfg) {
                            true => cfg.midi = s,
                            false => keep_player(&mut cfg, &mut player_mix, &s),
                        }
                    }
                    if got.soundfont.is_some() {
                        cfg.soundfont = got.soundfont;
                    }
                    if let Some(rom) = got.mt_rom {
                        match midi_slot(on_gs, &cfg) {
                            true => cfg.mt_rom = rom,
                            false => cfg.player_mt = rom,
                        }
                    }
                }
                redraw = true;
            } else if menus.open || *k == Key::Fn(keys::F10) {
                if fonts.is_some() {
                    // 고르기 창을 연 단축키를 다시 누르면 닫힘
                    if let (Some((d, _)), Some(Hot::Do(Act::Browse(h)))) = (menus.picker, hot)
                        && d == h
                    {
                        menus.done();
                    } else {
                        act = menus.key(*k, &view);
                        from_menu = act.is_some();
                    }
                    redraw = true;
                }
            } else {
                match *k {
                    _ if hot.is_some() => act = hot.and_then(|h| h.act(cfg.speed, cfg.monitor)),
                    Key::Ascii(a) => {
                        typed.key(a);
                        typed_count += 1;
                        last_key = a;
                        if !status_screen {
                            match gs.as_mut() {
                                // Control+⌘+Esc = 제어판
                                Some(g) if on_gs && a == 0x1B && kb.ctrl_down() && kb.apple_keys()[0] => g.iigs.board.adb.desk_manager(),
                                Some(g) if on_gs => g.iigs.board.adb.press(a),
                                _ => apple.key(a),
                            }
                        }
                    }
                    Key::Fn(_) | Key::Other(_) => {}
                }
            }
            // 단축키로 온 것도 IIgs 에서 안 되는 것은 막는다
            if on_gs && act.is_some_and(menu::gs_lacks) {
                (note, note_left, act, redraw) = ("Apple IIgs 에서는 아직 안 됩니다", 240, None, true);
            }
            // 3.5 에 쓰던 것을 먼저 파일로. 못 쓰면 디스크를 잃을 일은 하지 않는다 (끄기는 다시 고르면 됨)
            if act.is_some() {
                let kept = gs::drives(&mut apple, &mut gs, on_gs).flush_35(&mut harddisk::Io { hd: &mut hard, d35: &mut d35, files: &mut files, st: usb.as_mut() });
                let quit = matches!(act, Some(Act::Restart | Act::PowerOff)) && note == UNSAVED;
                let loses = matches!(act, Some(Act::Restart | Act::PowerOff | Act::GrowUsb | Act::Machine(_) | Act::QuickLoad | Act::Eject35(_) | Act::Pick(..)));
                if !kept && loses && !quit {
                    (note, note_left, act, redraw) = (UNSAVED, 600, None, true);
                }
            }
            // 내 구성 불러오기는 슬롯 구성 창에서 고른 것과 같은 길로
            // 내 구성 불러오기: 그 기종으로 바꾸는 길을 그대로 탄다
            if let Some(Act::Pick(menu::MYSETS, i)) = act {
                act = None;
                match (usb.as_mut(), disks.list.names().get(usize::from(i)).copied()) {
                    (Some(u), Some(name)) => match store.set_system(&mut files, u, name.as_str()) {
                        Some(s) if roms.has(s) => (pending_set, act) = (Some(name), Some(Act::Machine(s))),
                        Some(_) => (note, note_left) = ("이 구성의 기종 ROM 이 없습니다", 240),
                        None => (note, note_left) = ("내 구성을 읽지 못했습니다", 240),
                    },
                    (None, _) => (note, note_left) = (NO_USB, 240),
                    _ => {}
                }
            }
            // 새 하드: 만든 뒤에는 고른 것과 같은 길로 넣는다
            if let Some(Act::NewHard(u)) = act {
                act = None;
                if !on_gs && !apple.takes_hdd() || !cfg.system.is_iic() && !cfg.slots.has(Card::HardDisk) {
                    (note, note_left) = (NO_DRIVE, 240);
                } else if let Some(st) = usb.as_mut() {
                    sound.quiet();
                    // 메뉴 줄은 하나: 1번이 차 있으면 2번에 (부팅하는 1번을 바꾸지 않게)
                    let u = if u == 0 && hard.names()[0].is_some() { 1 } else { u };
                    match harddisk::HardDisks::create_image(&mut files, st) {
                        Ok(name) => act = Some(Act::Insert(menu::HARDS[usize::from(u)], name, false)),
                        Err(said) => (note, note_left) = (said, 240),
                    }
                    next = hal::time::tsc() + frame;
                } else {
                    (note, note_left) = (NO_USB_SAVE, 240);
                }
            }
            match act {
                Some(Act::GrowUsb) => {
                    // 저장이 다 되고 표를 남겼을 때만 다시 시작한다
                    let saved = usb.as_mut().is_some_and(|u| disks.save_all(&mut files, u, gs::drives(&mut apple, &mut gs, on_gs))) & tapes.save(&mut files, usb.as_mut(), &mut apple);
                    if !saved {
                        (note, note_left) = ("디스크나 테이프를 저장하지 못해 USB 를 넓히지 않습니다", 600);
                    } else if growio::request(t, &found) {
                        exit = Some(true);
                    } else {
                        (note, note_left) = ("다시 시작할 때 넓히라는 표시를 남기지 못했습니다 (바뀐 것 없음)", 600);
                    }
                }
                Some(a @ (Act::Restart | Act::PowerOff)) => {
                    // 저장하지 못했으면 한 번은 막는다
                    let mut saved = usb.as_mut().is_none_or(|u| disks.save_all(&mut files, u, gs::drives(&mut apple, &mut gs, on_gs))) & tapes.save(&mut files, usb.as_mut(), &mut apple);
                    if let Some(u) = usb.as_mut() {
                        saved &= hard.flush_all(&mut files, u);
                        hard.hush();
                        if rec.on() || rec.pending() {
                            let _ = rec.save(&mut files, u);
                            saved &= !rec.pending();
                        }
                        saved &= printer.flush(&mut files, u);
                        // 상태는 나머지가 다 됐을 때만: 남긴 채 계속 쓰면 다음에 옛 상태로 켜진다
                        if saved && cfg.keep_state {
                            let said = match gs.as_mut() {
                                Some(g) if on_gs => gsstate::save(&mut files, u, &mut disks, &hard, g, cfg.speed, Some(statefile::AUTO)),
                                _ => store.save_state(&mut files, u, &mut disks, &hard, &mut apple, cfg.speed, Some(statefile::AUTO)),
                            };
                            saved = said.starts_with("빠른 저장");
                        }
                    }
                    if saved || note == UNSAVED {
                        exit = Some(a == Act::Restart);
                    } else {
                        (note, note_left) = (UNSAVED, 600);
                    }
                }
                // 빠진 드라이브·카드에 "최근 파일"을 고름
                Some(Act::Recent(p, _)) if p < 2 && !cfg.slots.has_drive(cfg.system, usize::from(p)) => (note, note_left) = (NO_DRIVE, 240),
                Some(Act::Recent(p, _)) if p >= 2 && !cfg.system.is_iic() && !cfg.slots.has(Card::HardDisk) => (note, note_left) = (NO_DRIVE, 240),
                // SmartPort 가 없는 //c 첫 판 따위는 하드를 못 쓴다
                Some(Act::Browse(d)) if (menu::HARDS.contains(&d) || menu::VHDS.contains(&d)) && !on_gs && !apple.takes_hdd() => (note, note_left) = ("이 기종은 하드 디스크를 쓸 수 없습니다", 240),
                // 단축키로 왔지만 카드나 드라이브가 없음
                Some(Act::Browse(d)) if menu::drive_of(d).is_some_and(|d| !cfg.slots.has_drive(cfg.system, d)) => (note, note_left) = (NO_DRIVE, 240),
                Some(Act::NextDisk(d)) if !cfg.slots.has_drive(cfg.system, usize::from(d)) => (note, note_left) = (NO_DRIVE, 240),
                Some(Act::Browse(d)) if menu::HARDS.contains(&d) && !cfg.system.is_iic() && !cfg.slots.has(Card::HardDisk) => (note, note_left) = (NO_DRIVE, 240),
                // X86MSX 순서: 넣기는 먼저 창을 열고, 창에서 Enter 를 눌러야 파일 고르기로 간다
                Some(Act::Browse(d)) if fonts.is_some() && !media.is_open() && (menu::drive_of(d).is_some_and(|n| n < 2) || menu::HARDS.contains(&d)) => {
                    let (kind, sel) = match menu::drive_of(d) {
                        Some(n) => (Kind::Disk, n),
                        None => (Kind::Hard, usize::from(d - menu::HARDS[0])),
                    };
                    menus.lend();
                    media_menu = from_menu;
                    media.open(kind, sel, match kind {
                        Kind::Disk => mediawin::Units { names: [disks.names[0], disks.names[1]], protect: [disks.protect[0], disks.protect[1]] },
                        Kind::Hard => mediawin::Units { names: hard.names(), protect: hard.protect },
                    });
                    if !from_menu {
                        media.opened_by(keys::F3 + sel as u8);
                    }
                }
                Some(Act::Browse(d)) if fonts.is_some() && (menu::HARDS.contains(&d) || menu::VHDS.contains(&d)) => match usb.as_mut() {
                    Some(u) => {
                        let virt = menu::VHDS.contains(&d);
                        let unit = usize::from(d - if virt { menu::VHDS[0] } else { menu::HARDS[0] });
                        hd_pick.open(&mut files, u, unit, virt);
                    }
                    None => (note, note_left) = (NO_USB, 240),
                },
                Some(Act::Browse(d)) => match usb.as_mut() {
                    Some(u) if fonts.is_some() => {
                        if let Some(unit) = menu::DISKS_35.iter().position(|&x| x == d) {
                            harddisk::Kind::Disk35.scan(&mut files, u, &mut disks.list);
                            let at = d35.names()[unit].and_then(|n| disks.list.index_of(n.as_str()));
                            menus.browse(d, at.unwrap_or(0));
                        } else if d == menu::MYSETS {
                            store::Store::scan_sets(&mut files, u, &mut disks.list);
                            menus.browse(d, 0);
                        } else if d == menu::ROMS {
                            roms::scan(&mut files, u, cfg.system, &mut disks.list, rom_buf);
                            let at = cfg.rom_file.and_then(|n| disks.list.index_of(n.as_str()));
                            menus.browse(d, at.unwrap_or(0));
                        } else if d == menu::TEXTS {
                            disks.list.clear();
                            let list = &mut disks.list;
                            // 폴더가 없으면 빈 목록
                            let _ = files.list(u, paste::DIR, |n, _| {
                                if paste::usable(n)
                                    && let Some(n) = Name::new(n)
                                {
                                    list.add(n);
                                }
                            });
                            menus.browse(d, 0);
                        } else if d == menu::TAPES {
                            tapes::scan(&mut files, u, &mut disks.list);
                            menus.browse(d, 0);
                        } else if d == menu::STATES {
                            if on_gs {
                                gsstate::scan(&mut files, u, &mut disks);
                            } else {
                                store::Store::scan_states(&mut files, u, &mut disks, &apple);
                            }
                            menus.browse(d, 0);
                        } else {
                            // 디스크: 목록과 종류는 화면을 띄운 채 조금씩 읽는다
                            let now = match menu::drive_of(d) {
                                Some(n) => disks.names[n],
                                None => hard.names()[usize::from(d - menu::HARDS[0])],
                            };
                            menus.lend();
                            // 드라이브에 든 것은 그동안 속이 바뀌었을 수 있다
                            disks.names.iter().zip(menu::DRIVE_CODES).for_each(|(x, code)| x.iter().for_each(|&x| pick.forget(code, x)));
                            pick.open(d, now);
                        }
                    }
                    _ => (note, note_left) = (NO_USB, 240),
                },
                Some(a @ (Act::Pick(..) | Act::Insert(..) | Act::Recent(..) | Act::NextDisk(_) | Act::QuickSave | Act::SaveState | Act::QuickLoad | Act::Resume)) => {
                    let said = match usb.as_mut() {
                        None => NO_USB_SAVE,
                        Some(u) => {
                            // 불러올 상태 파일 이름
                            let mut load = None;
                            let said = match a {
                                Act::Pick(d, i) => match disks.list.names().get(usize::from(i)).copied() {
                                    Some(name) if d == menu::STATES => {
                                        load = Some(name);
                                        ""
                                    }
                                    Some(name) if d == menu::ROMS => {
                                        let chosen = (name.as_str() != roms::AUTO).then_some(name);
                                        let ok = match chosen {
                                            Some(n) => roms::load_chosen(&mut files, u, cfg.system, n.as_str(), &mut apple, rom_buf),
                                            None => roms.auto(cfg.system).is_some_and(|r| apple.load_rom(r)),
                                        };
                                        if ok || chosen.is_none() {
                                            cfg.rom_file = chosen;
                                            store.save_config(&mut files, u, cfg);
                                        }
                                        if ok {
                                            apple.power_on();
                                            pasting.stop();
                                            (paused, status_screen) = (false, false);
                                            "ROM 을 바꾸고 전원을 다시 켰습니다"
                                        } else if chosen.is_none() {
                                            "다음에 켤 때부터 적용합니다"
                                        } else {
                                            "이 ROM 은 쓸 수 없습니다"
                                        }
                                    }
                                    Some(name) if d == menu::TAPES => tapes.insert(&mut files, Some(u), &mut apple, name),
                                    Some(name) if d == menu::TEXTS => {
                                        let mut path = Line::new();
                                        let _ = write!(path, "{}/{}", paste::DIR, name.as_str());
                                        match files.read(u, path.as_str(), paste_text) {
                                            Ok(len) => {
                                                pasting.start(len);
                                                (paused, status_screen) = (false, false);
                                                "붙여넣습니다 (파일 메뉴에서 멈출 수 있음)"
                                            }
                                            Err(_) => "붙여넣기: 파일을 읽지 못했습니다",
                                        }
                                    }
                                    Some(name) if menu::DISKS_35.contains(&d) => d35.insert(t, &mut files, u, gs::drives(&mut apple, &mut gs, on_gs), usize::from(d - menu::DISKS_35[0]), name),
                                    _ => "",
                                },
                                Act::Insert(..) | Act::Recent(..) | Act::NextDisk(_) => {
                                    // 넣을 곳: 하드 디스크인지와 그 번호 (드라이브 0~3, 하드 0·1). 최근 파일의 자리는 드라이브 1·2, 하드 1·2
                                    let (is_hard, at, name, boot) = match a {
                                        Act::Insert(d, name, boot) => match menu::drive_of(d) {
                                            Some(n) => (false, n, Some(name), boot),
                                            None => (true, usize::from(d - menu::HARDS[0]), Some(name), boot),
                                        },
                                        Act::Recent(p, i) => (p >= 2, usize::from(p % 2), store.recent.get(usize::from(p), usize::from(i)), false),
                                        Act::NextDisk(d) => (false, usize::from(d), None, false),
                                        _ => (false, 0, None, false),
                                    };
                                    // 드라이브 3·4 는 최근 파일에 남기지 않는다
                                    let place = if is_hard { Some(at + 2) } else { (at < 2).then_some(at) };
                                    let on = gs::drives(&mut apple, &mut gs, on_gs);
                                    let old = disks.names;
                                    let said = match name {
                                        Some(name) if is_hard => hard.insert(t, &mut files, u, on, at, name),
                                        Some(name) => disks.insert(&mut files, u, on, at, name),
                                        None => disks.next(&mut files, u, on, at),
                                    };
                                    let now = if is_hard { hard.names()[at] } else { disks.names[at] };
                                    if !said.is_empty() {
                                        // 없어진 최근 파일은 목록에서 뺀다
                                        if let (Act::Recent(..), Some(name), Some(place)) = (a, name, place)
                                            && files.size(u, if is_hard { harddisk::path(&name) } else { disks::path(&name) }.as_str()) == Err(io_svc::status::NOT_FOUND)
                                        {
                                            store.gone(place, name, n);
                                        }
                                        said
                                    } else {
                                        if let (Some(name), Some(place)) = (now, place) {
                                            store.used(place, name, n);
                                        }
                                        boot_floppy = boot.then_some(!is_hard);
                                        if !is_hard && at < 2 && anim.play(at, [old[0], old[1]][at], [disks.names[0], disks.names[1]], [disks.protect[0], disks.protect[1]], boot) {
                                            menus.lend();
                                            ""
                                        } else if boot {
                                            boot_now = true;
                                            ""
                                        } else if is_hard {
                                            "하드 디스크를 넣었습니다 (콜드 부팅하면 켜짐)"
                                        } else {
                                            "디스크를 넣었습니다"
                                        }
                                    }
                                }
                                Act::QuickLoad | Act::Resume => {
                                    load = Name::new(if a == Act::Resume { statefile::AUTO } else { statefile::QUICK });
                                    ""
                                }
                                _ => match gs.as_mut() {
                                    Some(g) if on_gs => {
                                        sound.quiet();
                                        gsstate::save(&mut files, u, &mut disks, &hard, g, cfg.speed, (a == Act::QuickSave).then_some(statefile::QUICK))
                                    }
                                    _ => store.save_state(&mut files, u, &mut disks, &hard, &mut apple, cfg.speed, (a == Act::QuickSave).then_some(statefile::QUICK)),
                                },
                            };
                            match load {
                                Some(name) => {
                                    let (said, speed) = match gs.as_mut() {
                                        Some(g) if on_gs => {
                                            sound.quiet();
                                            gsstate::load(t, &mut files, u, &mut disks, &mut hard, g, name.as_str())
                                        }
                                        _ => store.load_state(&mut files, u, &mut disks, &mut hard, &mut apple, name.as_str()),
                                    };
                                    if !on_gs {
                                        cfg.slots = *apple.slots();
                                    }
                                    // 이어 켜기: 남긴 것이 없으면 조용히, 썼으면 비운다
                                    let said = match (a, speed) {
                                        (Act::Resume, None) => "",
                                        (Act::Resume, Some(_)) => {
                                            store::Store::spend_state(&mut files, u, cfg.system);
                                            "지난번 상태로 켰습니다"
                                        }
                                        _ => said,
                                    };
                                    if let Some(s) = speed {
                                        hush_midi(&mut synth, &cfg, panel.playing(), on_gs, Some(&mut *u));
                                        pasting.stop();
                                        (cfg.speed, paused, status_screen) = (s, false, false);
                                    }
                                    said
                                }
                                None => said,
                            }
                        }
                    };
                    if !said.is_empty() {
                        (note, note_left) = (said, 240);
                    }
                    // 파일 작업으로 밀린 시간은 따라잡지 않음
                    next = hal::time::tsc() + frame;
                }
                Some(Act::Eject(d)) => {
                    let d = usize::from(d);
                    let old = disks.names[d];
                    let said = disks.eject(&mut files, usb.as_mut(), gs::drives(&mut apple, &mut gs, on_gs), d);
                    if !said.is_empty() {
                        (note, note_left) = (said, 240);
                    } else if let Some(name) = old {
                        // 쓰던 디스크는 종류가 바뀌었을 수 있다
                        pick.forget(d as u8, name);
                        if fonts.is_some() && d < 2 && anim.play(d, old, [disks.names[0], disks.names[1]], [disks.protect[0], disks.protect[1]], false) {
                            menus.lend();
                        }
                    }
                }
                Some(Act::Protect(d)) => {
                    let d = usize::from(d);
                    disks.protect[d] = !disks.protect[d];
                    gs::drives(&mut apple, &mut gs, on_gs).set_write_protect(d, disks.protect[d] || disks.locked(d));
                }
                Some(Act::EjectHard(u)) => {
                    // 가상 하드에 쓴 것을 USB 에 못 쓰면 한 번은 빼지 않는다
                    let wrote = usb.as_mut().is_none_or(|s| hard.flush(&mut files, s, usize::from(u)));
                    if wrote || vhd_warned == Some(u) {
                        hard.eject(gs::drives(&mut apple, &mut gs, on_gs), usize::from(u));
                        vhd_warned = None;
                    } else {
                        hard.hush();
                        vhd_warned = Some(u);
                        (note, note_left) = ("가상 하드를 USB 에 쓰지 못했습니다 - 한 번 더 빼면 버리고 뺍니다", 600);
                    }
                }
                Some(Act::ProtectHard(u)) => {
                    let u = usize::from(u);
                    hard.set_protect(gs::drives(&mut apple, &mut gs, on_gs), u, !hard.protect[u]);
                }
                Some(Act::Tape) => {
                    tape_menu = from_menu;
                    let said = tapes.open(t, &mut apple);
                    if !said.is_empty() {
                        (note, note_left) = (said, 240);
                    }
                    (paused, status_screen) = (false, false);
                }
                Some(Act::Eject35(u)) => d35.eject(gs::drives(&mut apple, &mut gs, on_gs), usize::from(u)),
                Some(Act::Protect35(u)) => {
                    let u = usize::from(u);
                    d35.set_protect(gs::drives(&mut apple, &mut gs, on_gs), u, !d35.protect[u]);
                }
                Some(Act::Remember) => cfg.remember = !cfg.remember,
                Some(Act::CapsLock) => kb.caps = !kb.caps,
                Some(Act::Machine(s)) if (s != cfg.system || pending_set.is_some()) && roms.has(s) => {
                    let set = pending_set.take();
                    // [오류 기록] 기종 바꾸기의 어느 단계에서 멈췄는지
                    // [오류 기록] 단계마다 걸린 시간
                    #[cfg(feature = "diag")]
                    let began = hal::time::tsc();
                    #[cfg(feature = "diag")]
                    devlog::stage(&mut files, usb.as_mut(), format_args!("machine: {} -> {}, saving", machines::info(cfg.system).name, machines::info(s).name));
                    // 지금 기종의 디스크와 설정을 먼저 적는다
                    let mut saved = usb.as_mut().is_none_or(|u| disks.save_all(&mut files, u, gs::drives(&mut apple, &mut gs, on_gs))) & tapes.save(&mut files, usb.as_mut(), &mut apple);
                    if let Some(u) = usb.as_mut() {
                        saved &= hard.flush_all(&mut files, u);
                        hard.hush();
                        saved &= printer.flush(&mut files, u);
                        if saved && cfg.keep_state {
                            sound.quiet();
                            let said = match gs.as_mut() {
                                Some(g) if on_gs => gsstate::save(&mut files, u, &mut disks, &hard, g, cfg.speed, Some(statefile::AUTO)),
                                _ => store.save_state(&mut files, u, &mut disks, &hard, &mut apple, cfg.speed, Some(statefile::AUTO)),
                            };
                            saved = said.starts_with("빠른 저장");
                        }
                    }
                    if saved {
                        if let (Some(g), Some(u)) = (gs.as_mut(), usb.as_mut()) {
                            g.flush(&mut files, u);
                        }
                        if let Some(u) = usb.as_mut() {
                            (cfg.protect, cfg.disk) = (disks.protect, disks.names);
                            (cfg.hdd_protect, cfg.hdd) = (hard.protect, hard.names());
                            (cfg.d35_protect, cfg.d35) = (d35.protect, d35.names());
                            store.save_config(&mut files, u, cfg);
                            for d in 0..4 {
                                disks.eject(&mut files, Some(&mut *u), gs::drives(&mut apple, &mut gs, on_gs), d);
                                // 플로피는 4대, 하드와 3.5 는 2대
                                if d < 2 {
                                    hard.eject(gs::drives(&mut apple, &mut gs, on_gs), d);
                                    d35.eject(gs::drives(&mut apple, &mut gs, on_gs), d);
                                }
                            }
                        }
                        hush_midi(&mut synth, &cfg, panel.playing(), on_gs, usb.as_mut());
                        // [오류 기록]
                        #[cfg(feature = "diag")]
                        devlog::stage(&mut files, usb.as_mut(), format_args!("machine: saved and ejected, applying rom (+{} ms)", (hal::time::tsc() - began) * 1000 / tsc_hz.max(1)));
                        cfg.system = s;
                        cfg.slots = Slots::recommended(s);
                        // 앞 기종에서 고른 "이번만 먼저 부팅"과 믹서 채널은 버린다
                        boot_order = None;
                        mixer_win.close();
                        on_gs = s == System::Gs && gs.is_some();
                        if !on_gs {
                            roms.apply(s, &mut apple);
                        }
                        if let Some(u) = usb.as_mut() {
                            if let Some(name) = set
                                && !store.use_set(&mut files, u, name.as_str(), s)
                            {
                                (note, note_left) = ("내 구성을 적용하지 못했습니다", 240);
                            }
                            store.load_machine(&mut files, u, &mut cfg);
                            if let Some(name) = cfg.rom_file.filter(|_| !on_gs) {
                                roms::load_chosen(&mut files, u, s, name.as_str(), &mut apple, rom_buf);
                            }
                            set_slots(&mut apple, &mut gs, on_gs, cfg.slots);
                            if !disks.restore(&mut files, u, gs::drives(&mut apple, &mut gs, on_gs), &cfg) | !hard.restore(t, &mut files, u, gs::drives(&mut apple, &mut gs, on_gs), &cfg) | !d35.restore(t, &mut files, u, gs::drives(&mut apple, &mut gs, on_gs), &cfg) {
                                (note, note_left) = ("지난번 디스크를 넣지 못했습니다", 240);
                            }
                            (cfg.protect, cfg.disk) = (disks.protect, disks.names);
                            (cfg.hdd_protect, cfg.hdd) = (hard.protect, hard.names());
                            (cfg.d35_protect, cfg.d35) = (d35.protect, d35.names());
                            store.save_config(&mut files, u, cfg);
                        }
                        // [오류 기록]
                        #[cfg(feature = "diag")]
                        devlog::stage(&mut files, usb.as_mut(), format_args!("machine: settings loaded, power on (+{} ms)", (hal::time::tsc() - began) * 1000 / tsc_hz.max(1)));
                        apple.set_mono(cfg.monitor.is_mono());
                        apple.set_sharp(cfg.monitor == Monitor::Sharp);
                        match gs.as_mut() {
                            Some(g) if on_gs => {
                                g.configure(&cfg.gs, &roms);
                                g.iigs.power_on();
                            }
                            _ => apple.power_on(),
                        }
                        pasting.stop();
                        (paused, status_screen) = (false, false);
                        // 내 구성은 처음부터 부팅한다
                        resume = cfg.keep_state && set.is_none();
                        diag_note(format_args!("menu: machine {}", machines::info(s).name));
                        // [오류 기록]
                        #[cfg(feature = "diag")]
                        devlog::stage(&mut files, usb.as_mut(), format_args!("machine: done (+{} ms)", (hal::time::tsc() - began) * 1000 / tsc_hz.max(1)));
                        next = hal::time::tsc() + frame;
                    } else {
                        (note, note_left) = ("저장하지 못해 기종을 바꾸지 않았습니다 (디스크·테이프·가상 하드·상태)", 240);
                    }
                }
                Some(Act::Machine(_)) => {}
                Some(Act::Plug(slots)) => {
                    // 뺀 드라이브의 디스크는 저장하고 꺼낸다
                    let mut kept = "";
                    let drops_hard = !cfg.system.is_iic() && !slots.has(Card::HardDisk);
                    if let Some(u) = usb.as_mut() {
                        if !hard.flush_all(&mut files, u) && drops_hard {
                            kept = "가상 하드를 USB 에 쓰지 못해 구성을 바꾸지 않았습니다";
                        }
                        hard.hush();
                    }
                    for d in 0..4 {
                        if !slots.has_drive(cfg.system, d) && kept.is_empty() {
                            kept = disks.eject(&mut files, usb.as_mut(), gs::drives(&mut apple, &mut gs, on_gs), d);
                        }
                    }
                    if kept.is_empty() {
                        if drops_hard {
                            (0..2).for_each(|d| hard.eject(gs::drives(&mut apple, &mut gs, on_gs), d));
                        }
                        hush_midi(&mut synth, &cfg, panel.playing(), on_gs, usb.as_mut());
                        cfg.slots = slots;
                        mixer_win.close();
                        set_slots(&mut apple, &mut gs, on_gs, slots);
                        match gs.as_mut() {
                            Some(g) if on_gs => g.iigs.power_on(),
                            _ => apple.power_on(),
                        }
                        pasting.stop();
                        (paused, status_screen) = (false, false);
                        (note, note_left) = ("구성을 바꾸고 전원을 다시 켰습니다", 240);
                        diag_note(format_args!("menu: slots {:?} aux {:?} drives {:?}", slots.card, slots.aux, slots.drive));
                        next = hal::time::tsc() + frame;
                    } else {
                        (note, note_left) = (kept, 240);
                    }
                }
                Some(Act::MidiFront) => {
                    input.close();
                    panel.toggle(t, &mut synth, &mut files, usb.as_mut());
                    // 3초 안에 보낸 것이 있으면 Apple 은 계속 돈다
                    panel_hold = !midi_seen.is_some_and(|at| n.wrapping_sub(at) < 180);
                    redraw = true;
                }
                Some(Act::Mixer) => {
                    panel.close();
                    input.close();
                    panel.load_fonts(t);
                    // 그 기기에 있는 것만: Mockingboard·MIDI 는 슬롯에 꽂았을 때
                    let slot = |card| !on_gs && cfg.slots.has(card);
                    mixer_win.open(t, [true, slot(Card::Mockingboard) || slot(Card::Phasor), slot(Card::Midi)], on_gs);
                    redraw = true;
                }
                Some(Act::NetWifi) => {
                    mixer_win.close();
                    panel.close();
                    input.close();
                    panel.load_fonts(t);
                    wlan.open(&cfg);
                    redraw = true;
                }
                Some(Act::InputWin(joy)) => {
                    wlan_save |= wlan.close(&mut cfg);
                    mixer_win.close();
                    panel.close();
                    panel.load_fonts(t);
                    input.open(joy);
                    redraw = true;
                }
                Some(Act::MidiMixer) if cfg.slots.has(Card::Midi) => {
                    wlan_save |= wlan.close(&mut cfg);
                    panel.open_mixer(t, &mut synth, &mut files, usb.as_mut());
                    panel_hold = false;
                    redraw = true;
                }
                Some(Act::MidiSelect) if !on_gs && !cfg.system.is_iic() => {
                    wlan_save |= wlan.close(&mut cfg);
                    input.close();
                    panel.close();
                    if cfg.slots.has(Card::Midi) {
                        panel.open_settings(t, &mut synth);
                        panel_hold = false;
                    }
                    redraw = true;
                }
                Some(Act::MidiFront | Act::MidiSelect | Act::MidiMixer) => {}
                Some(Act::PasteStop) => {
                    pasting.stop();
                    (note, note_left) = ("붙여넣기를 멈췄습니다", 240);
                }
                Some(Act::Debugger) if on_gs => (note, note_left) = ("디버거는 IIgs 를 아직 지원하지 않습니다", 240),
                Some(Act::Debugger) => {
                    debug_was_paused = paused;
                    (paused, status_screen) = (true, false);
                    debug.open(&mut apple);
                }
                Some(Act::SaveSet) => {}
                Some(Act::MakeSet) => {
                    if let (Some(u), Some(set)) = (usb.as_mut(), menus.set_name) {
                        sound.quiet();
                        (cfg.protect, cfg.disk) = (disks.protect, disks.names);
                        (cfg.hdd_protect, cfg.hdd) = (hard.protect, hard.names());
                        (cfg.d35_protect, cfg.d35) = (d35.protect, d35.names());
                        (note, note_left) = (store.save_set(&mut files, u, cfg, set.name()), 240);
                        menus.done();
                        next = hal::time::tsc() + frame;
                    }
                }
                // 위에서 넣기로 바꿨거나 안내를 냄
                Some(Act::NewHard(_)) => {}
                Some(Act::SwapDisks) => {
                    let said = match usb.as_mut() {
                        None => NO_USB_SAVE,
                        Some(u) => {
                            let said = disks.swap(&mut files, u, gs::drives(&mut apple, &mut gs, on_gs));
                            for name in disks.names.into_iter().flatten() {
                                pick.forget(0, name);
                            }
                            said
                        }
                    };
                    (note, note_left) = (said, 240);
                    next = hal::time::tsc() + frame;
                }
                Some(Act::SaveText) => {
                    let mut text = [0; 2048];
                    let n = match gs.as_ref() {
                        Some(g) if on_gs => g.iigs.screen_text(&mut text),
                        _ => apple.screen_text(&mut text),
                    };
                    let said = match usb.as_mut() {
                        _ if n == 0 => "글자 화면이 아닙니다",
                        Some(u) => store.save_text(&mut files, u, &text[..n]),
                        None => NO_USB_SAVE,
                    };
                    (note, note_left) = (said, 240);
                    next = hal::time::tsc() + frame;
                }
                Some(Act::Screenshot) => {
                    let said = match (usb.as_mut(), gs.as_mut()) {
                        (Some(u), Some(g)) if on_gs => {
                            sound.quiet();
                            gsstate::screenshot(&mut files, u, g, cfg.monitor)
                        }
                        (Some(u), _) => store.screenshot(&mut files, u, apple.frame(), cfg.monitor),
                        (None, _) => NO_USB_SAVE,
                    };
                    (note, note_left) = (said, 240);
                    next = hal::time::tsc() + frame;
                }
                Some(Act::VidRec) => {
                    if rec.on() || rec.pending() {
                        rec_stop = true;
                        (note, note_left) = ("녹화를 저장하는 중...", 240);
                    } else if usb.is_none() {
                        (note, note_left) = (NO_USB_SAVE, 240);
                    } else if rec.start(t, c.w, c.h) {
                        (note, note_left) = ("녹화를 시작했습니다 (멈춤: Shift+PrtSc)", 180);
                    } else {
                        (note, note_left) = ("녹화를 시작할 메모리가 없습니다", 240);
                    }
                }
                Some(Act::MakeDisk) => {
                    if let (Some(u), Some(nd)) = (usb.as_mut(), menus.new_disk) {
                        match disks.create(&mut files, u, nd.kind, nd.name()) {
                            Ok(name) => {
                                menus.done();
                                let old = disks.names;
                                let said = if nd.after == 0 { "" } else { disks.insert(&mut files, u, gs::drives(&mut apple, &mut gs, on_gs), usize::from(nd.after - 1), name) };
                                if nd.after > 0 && said.is_empty() {
                                    let d = usize::from(nd.after - 1);
                                    store.used(d, name, n);
                                    if d < 2 && anim.play(d, old[d], [disks.names[0], disks.names[1]], [disks.protect[0], disks.protect[1]], false) {
                                        menus.lend();
                                    }
                                }
                                (note, note_left) = (if !said.is_empty() { said } else if nd.after == 0 { "새 디스크를 만들었습니다" } else { "새 디스크를 만들어 넣었습니다" }, 240);
                            }
                            Err(why) => {
                                if let Some(open) = menus.new_disk.as_mut() {
                                    open.note = why;
                                }
                            }
                        }
                        next = hal::time::tsc() + frame;
                    }
                }
                Some(Act::VolUp) => (cfg.volume, cfg.muted, beep) = ((cfg.volume + 10).min(100), false, 4),
                Some(Act::VolDown) => (cfg.volume, cfg.muted, beep) = (cfg.volume.saturating_sub(10), false, 4),
                Some(Act::Mute) => cfg.muted = !cfg.muted,
                Some(Act::DriveSound) => cfg.drive_sound = !cfg.drive_sound,
                Some(Act::Pause) => paused = !paused,
                Some(a @ (Act::Reset | Act::PowerCycle)) => {
                    if a == Act::PowerCycle {
                        // 넣고 부팅이면 그 디스크가 먼저, 아니면 설정의 차례
                        boot_order = boot_floppy.take();
                        let floppy = boot_order.unwrap_or(cfg.floppy_first);
                        apple.set_floppy_first(floppy);
                        if let Some(g) = gs.as_mut() {
                            g.iigs.board.floppy_first = floppy;
                        }
                    }
                    match gs.as_mut() {
                        Some(g) if on_gs && a == Act::Reset => g.iigs.reset(),
                        Some(g) if on_gs => g.iigs.power_on(),
                        _ if a == Act::Reset => {
                            let wait = if apple.system() == System::CPlus { 240 } else { 0 };
                            apple_hold = (wait, kb.apple_keys());
                            apple.reset();
                        }
                        _ => apple.power_on(),
                    }
                    hush_midi(&mut synth, &cfg, panel.playing(), on_gs, usb.as_mut());
                    pasting.stop();
                    (paused, status_screen) = (false, false);
                }
                // 구성을 바꾸면 전원을 다시 켠다
                Some(a @ (Act::GsMemory(_) | Act::GsRom3(_))) => {
                    let mut want = cfg.gs;
                    match a {
                        Act::GsMemory(kb) => want.memory = kb,
                        Act::GsRom3(on) => want.rom3 = on,
                        _ => {}
                    }
                    if let Some(g) = gs.as_mut()
                        && on_gs
                        && want != cfg.gs
                    {
                        cfg.gs = want;
                        g.configure(&cfg.gs, &roms);
                        g.iigs.power_on();
                        pasting.stop();
                        (paused, status_screen) = (false, false);
                    }
                }
                Some(Act::Speed(s)) => cfg.speed = s,
                Some(Act::Monitor(m)) => {
                    cfg.monitor = m;
                    apple.set_mono(m.is_mono());
                    apple.set_sharp(m == Monitor::Sharp);
                }
                Some(Act::Scanlines) => cfg.scanlines = !cfg.scanlines,
                Some(Act::Mask) => cfg.mask = !cfg.mask,
                Some(Act::StatusScreen) => status_screen = !status_screen,
                Some(Act::CpuView) if fonts.is_some() => (status_screen, redraw) = { menus.toggle_cpu(); (false, true) },
                Some(Act::KeepState) => {
                    cfg.keep_state = !cfg.keep_state;
                    (note, note_left) = (if cfg.keep_state { "끄거나 다시 시작할 때 상태를 저장합니다" } else { "상태 저장을 껐습니다" }, 180);
                }
                Some(Act::FloppyFirst) => (cfg.floppy_first, boot_order) = (!cfg.floppy_first, None),
                Some(Act::Joystick(j)) => cfg.joystick = j,
                Some(a @ (Act::UsbMouse | Act::AppleMouse(_))) => {
                    match a {
                        Act::AppleMouse(on) => cfg.apple_mouse = on,
                        _ => cfg.usb_mouse = !cfg.usb_mouse,
                    }
                    // 누른 채로 끊기지 않게 단추를 뗀 것으로
                    pads.mouse(0, 0, 0);
                    match gs.as_mut() {
                        Some(g) if on_gs => g.iigs.board.adb.move_mouse(0, 0, false),
                        _ => {
                            apple.mouse(0, 0, false);
                        }
                    }
                }
                Some(Act::SaveDiag) => {
                    if let Some(u) = usb.as_mut() {
                        diag_note(format_args!("menu: saving X86APPLE.LOG"));
                        save_log(t, u, tsc_hz);
                    }
                }
                Some(Act::KeyHelp | Act::About | Act::NewDisk(_) | Act::EditKeys | Act::UsbSize | Act::Configure | Act::System | Act::CpuView) | None => {}
            }
            if act.is_some() {
                redraw = true;
            }
        }
        kb.presses_done();
        if let Some(r) = exit {
            break r;
        }
        // 글자 키를 모두 뗐으면 (//e 의 $C010)
        if !kb.key_down() && !pasting.active() {
            apple.key_up();
        }
        // Apple 을 돌린다. 메뉴가 열려 있거나 멈춤이면 선다. 소리는 마지막 프레임 것
        // 메뉴나 창이 떠 있어도 Apple 은 계속 돈다 (키는 메뉴가 받음). 멈춤은 부팅 - 멈춤으로
        let running = !paused && !(panel_hold && panel.is_open());
        let mut samples = 800;
        // MIDI 음원: 카드를 꽂았거나 믹서가 열려 있을 때. 합성(일꾼)과 Apple(이 코어)을 함께 돌린다
        let midi_card = midi_slot(on_gs, &cfg);
        panel.card = midi_card;
        if midi_card || panel.busy() {
            synth.mt_rom = if midi_card { cfg.mt_rom } else { cfg.player_mt };
            // CM-64 는 전면창 재생기에서 고른 때만 (카드의 MT-32 는 MT-32 그대로)
            synth.rack.set_cm(!midi_card && cfg.player_cm64);
            // 카드가 없으면 전면창에서 고른 음원 한 대로
            let setup = if midi_card {
                cfg.midi
            } else {
                let none = a2_midi::rack::Dev::new(a2_midi::rack::NONE);
                let one = a2_midi::rack::Dev { vol: cfg.player[1], sound: cfg.player[0], ..player_mix };
                a2_midi::rack::Setup { dev: [one, none, none, none] }
            };
            synth.configure(t, setup, cfg.soundfont.as_ref());
            if let Some(u) = usb.as_mut() {
                synth.step(t, &mut files, u, hal::time::tsc() + frame / 4);
            }
        }
        let synth_on = (midi_card && !paused) || panel.busy();
        let mut midi_bytes = [0u8; 1024];
        let mut midi_len = 0;
        let card_off = synth.card_off;
        let mut job = || {
            if synth_on {
                synth.render(synth_n);
            }
        };
        POOL.join(t, 0, &mut job, || {
            if running {
                // 테이프를 읽고 쓰는 동안 최대 속도 (테이프 창에서 켬)
                let speed = if !on_gs && tapes.hurry(&apple) { 0 } else { cfg.speed };
                let mut left = u32::from(speed);
                loop {
                    let mut io = harddisk::Io { hd: &mut hard, d35: &mut d35, files: &mut files, st: usb.as_mut() };
                    match gs.as_mut() {
                        Some(g) if on_gs => {
                            // 앞 글자를 가져간 뒤에 다음 글자
                            let room = usize::from(!g.iigs.board.adb.waiting());
                            pasting.feed(paste_text, room, |c| g.iigs.board.adb.press(c));
                            let from = g.iigs.cpu.cycles;
                            g.iigs.run_frame_with(&mut io);
                            samples = g.iigs.audio(&mut sound_buf);
                            mb_buf[..samples].fill(0);
                            stats.ran(g.iigs.cpu.cycles.wrapping_sub(from));
                        }
                        _ => {
                            let room = apple.key_room();
                            pasting.feed(paste_text, room, |c| apple.key(c));
                            let from = apple.cpu.cycles;
                            apple.set_clock(pc_clock.now());
                            apple.run_frame_with(&mut io);
                            stats.ran(apple.cpu.cycles.wrapping_sub(from));
                            samples = apple.audio_split(&mut sound_buf, &mut mb_buf);
                            printer.take(&mut apple, n);
                            {
                                // MIDI 카드가 보낸 것은 음원과 USB MIDI 장치로
                                let got = apple.take_midi(&mut midi_bytes[midi_len..]);
                                if let Some(u) = usb.as_mut() {
                                    if got > 0 && !card_off && cfg.midi.dev.iter().any(|d| d.sound == a2_midi::rack::USB && !d.mute) {
                                        u.midi_send(&midi_bytes[midi_len..midi_len + got]);
                                    }
                                    while let Some(b) = u.midi_recv() {
                                        apple.midi_in(b);
                                    }
                                }
                                midi_len += got;
                            }
                            if let Some(net) = lan.as_mut() {
                                apple.service_net(&mut netport::Host(net));
                            }
                        }
                    }
                    left = left.saturating_sub(1);
                    // 최대: 이번 프레임 시간의 3/4 까지
                    if (speed != 0 && left == 0) || (speed == 0 && hal::time::tsc() + frame / 4 >= next) {
                        break;
                    }
                }
            } else {
                sound_buf[..samples].fill(0);
                mb_buf[..samples].fill(0);
            }
        });
        if midi_len > 0 {
            midi_seen = Some(n);
        }
        if !synth.card_off {
            synth.push(&midi_bytes[..midi_len]);
        }
        {
            let got = panel.tick(t, &mut synth, &mut files, usb.as_mut(), samples);
            if let Some(s) = got.setup {
                match midi_slot(on_gs, &cfg) {
                    true => cfg.midi = s,
                    false => keep_player(&mut cfg, &mut player_mix, &s),
                }
            }
            panel_dirty |= got.redraw;
        }
        synth_n = samples;
        if cfg.drive_sound && running {
            let (on, steps) = match gs.as_ref() {
                Some(g) if on_gs => (g.iigs.disk_active() != 0, g.iigs.disk_steps()),
                _ => (apple.disk_active() != 0, apple.disk_steps()),
            };
            drive_sound.add(on, steps, &mut sound_buf[..samples]);
        }
        if beep > 0 {
            beep -= 1;
            for s in &mut sound_buf[..samples] {
                phase = (phase + 1) % 48;
                *s = if phase < 24 { 5000 } else { -5000 };
            }
        }
        let volume = if cfg.muted { 0 } else { i32::from(cfg.volume) };
        let none: (&[i32], &[i32]) = (&[], &[]);
        bus.blend(&cfg, midi_card, &sound_buf[..samples], &mb_buf[..samples], if synth_on { synth.made() } else { none });
        let (l, r) = bus.out();
        writer.speaker_fix = cfg.spk_fix;
        sound.write_stereo(&mut writer, l, r, volume);
        // 영상 녹화: 소리는 전체 음량·무음과 상관없이 믹서를 거친 것, 화면은 지금 보이는 것
        if rec.on() && !rec_stop && (running || panel.busy()) {
            let full = !rec.feed(l.iter().zip(r).map(|(&a, &b)| ((i32::from(a) + i32::from(b)) / 2) as i16), c.px, c.w, c.h);
            if full {
                rec_stop = true;
                (note, note_left, redraw) = ("녹화 버퍼가 가득 차 저장합니다...", 240, true);
            }
        }
        if let Some(u) = usb.as_mut() {
            drv::tick(u);
        }
        if let Some(g) = gs.as_mut() {
            g.sync_clock();
            if on_gs
                && let Some(u) = usb.as_mut()
                && !g.autosave(&mut files, u, n)
            {
                (note, note_left, redraw) = ("IIgs 설정 저장 실패", 240, true);
            }
        }
        d35.follow_eject(gs::drives(&mut apple, &mut gs, on_gs));
        if d35.take_failed() {
            (note, note_left, redraw) = ("3.5 디스크 저장 실패", 240, true);
        }
        if let Some(u) = usb.as_mut() {
            let said = disks.autosave(&mut files, u, gs::drives(&mut apple, &mut gs, on_gs), n);
            if !said.is_empty() {
                (note, note_left, redraw) = (said, 240, true);
            }
            (cfg.protect, cfg.disk) = (disks.protect, disks.names);
            (cfg.hdd_protect, cfg.hdd) = (hard.protect, hard.names());
            (cfg.d35_protect, cfg.d35) = (d35.protect, d35.names());
            let said = printer.tick(&mut files, u, n);
            if !said.is_empty() {
                (note, note_left, redraw) = (said, 240, true);
            }
            let said = printer.picture(&mut files, u, &mut apple);
            if !said.is_empty() {
                (note, note_left, redraw) = (said, 240, true);
            }
            let said = store.tick(&mut files, u, cfg, n);
            if !said.is_empty() {
                (note, note_left, redraw) = (said, 240, true);
            }
            let said = store.save_recent(&mut files, u, Some(n));
            if !said.is_empty() {
                (note, note_left, redraw) = (said, 240, true);
            }
            pick_new |= scan::step(&mut pick, &mut files, u);
        }
        let (moved, said) = tapes.tick(&mut files, usb.as_mut(), &mut apple, menus.open, !menus.open && !status_screen, n);
        redraw |= moved;
        if !said.is_empty() {
            (note, note_left, redraw) = (said, 240, true);
        }
        if note_left > 0 {
            note_left -= 1;
            if note_left == 0 {
                (note, redraw) = ("", true);
            }
        }
        if n % 60 == 59 {
            hal::uefi::usbkbd::scan(t); // 새로 꽂힌 USB 키보드
        }
        let cpu_view = menus.showing_cpu();
        let fresh = stats.tick(t, cpu_view, usb.is_some());
        // 그리기: 진단 화면은 1초에 10번, CPU 상태 보기는 1초에 한 번, Apple 화면은 바뀌었을 때만 그 자리를
        // 메뉴에서 연 창이 모두 닫혔으면 그 메뉴 자리로
        let popup = media.is_open() || pick.is_open() || hd_pick.is_open() || tapes.is_open() || mixer_win.is_open() || input.is_open() || wlan.is_open() || panel.is_open() || debug.is_open() || anim.active() || menus.popup();
        if menus.going_back() && !popup {
            menus.resume();
            redraw = true;
        }
        let mix = |h: u64, v: u64| (h ^ v).wrapping_mul(0x100_0000_01B3);
        let print = match gs.as_mut() {
            Some(g) if on_gs => {
                g.iigs.screen(g.screen);
                g.screen.as_chunks::<2>().0.iter().fold(0, |h, &[a, b]| mix(h, u64::from(a) | u64::from(b) << 32))
            }
            _ => apple.frame().as_chunks::<8>().0.iter().fold(0, |h, b| mix(h, u64::from_le_bytes(*b))),
        };
        // MIDI 창: 바뀐 것이 있을 때만, 1초에 20번까지. 화면 전체를 내보내는 일이라 장마다 하면 코어 하나를 다 쓴다
        let panel_due = panel.is_open() && n.is_multiple_of(3) && (panel_dirty || panel.animating() || print != shown);
        panel_dirty &= !panel_due && panel.is_open();
        let full = redraw || wlan.is_open() || debug.is_open() || help.is_some() || panel_due || input.is_open() || mixer_win.is_open() || (cpu_view && fresh) || (status_screen && n.is_multiple_of(6)) || ((note_left > 0 || tapes.visible() || (menus.open && !status_screen)) && print != shown);
        if full || (!status_screen && !menus.open && !panel.is_open() && print != shown) {
            if status_screen {
                draw(&mut c, &status, &sound.line(), usb.as_ref(), &typed, last_key, &cfg.hotkeys);
            } else {
                if full {
                    c.rect(0, 0, c.w, c.h, BLACK);
                }
                match gs.as_ref() {
                    Some(g) if on_gs => screen::draw_rgb(&mut c, g.screen, SCREEN_W, SCREEN_H, cfg.monitor, cfg.scanlines, cfg.mask),
                    _ => screen::draw(&mut c, apple.frame(), cfg.monitor, cfg.scanlines, cfg.mask),
                }
                shown = print;
            }
            if full {
                if let Some(f) = &fonts {
                    let level = if beep > 0 && !cfg.muted { cfg.volume.div_ceil(20).min(6) } else { 0 };
                    let (images, small) = (hard.names(), d35.names());
                    let view = menu::View {
                        no_hard: !on_gs && !apple.takes_hdd(),
                        disk35: small.each_ref().map(|n| n.as_ref().map(|n| n.leaf())),
                        protect35: d35.protect,
                        active35: match gs.as_ref() {
                            Some(g) if on_gs => g.iigs.active_35(),
                            _ => apple.active_35(),
                        },
                        hard: [images[0].as_ref().map(|n| n.leaf()), images[1].as_ref().map(|n| n.leaf())],
                        hard_protect: hard.protect,
                        hard_active: match gs.as_ref() {
                            Some(g) if on_gs => g.iigs.hdd_active(),
                            _ => apple.hdd_active(),
                        },
                        can_save: usb.is_some(),
                        volume: cfg.volume,
                        muted: cfg.muted,
                        drive_sound: cfg.drive_sound,
                        level,
                        paused,
                        speed: cfg.speed,
                        monitor: cfg.monitor,
                        scanlines: cfg.scanlines,
                        mask: cfg.mask,
                        remember: cfg.remember,
                        pasting: pasting.active(),
                        system: cfg.system,
                        midi_card: cfg.slots.has(Card::Midi),
                        slots: cfg.slots,
                        roms: roms.present(),
                gs: cfg.gs,
                gs_roms: roms.gs_present(),
                        caps: kb.caps,
                        status_screen,
                        drive: disks.names.each_ref().map(|n| n.as_ref().map(|n| n.leaf())),
                        protect: disks.protect,
                        active: match gs.as_ref() {
                            Some(g) if on_gs => g.iigs.disk_active(),
                            _ => apple.disk_active(),
                        },
                        files: disks.list.names(),
                        floppy_first: cfg.floppy_first,
                        keep_state: cfg.keep_state,
                        joystick: cfg.joystick,
                        usb_mouse: cfg.usb_mouse,
                        apple_mouse: cfg.apple_mouse,
                        recording: rec.on(),
                        hotkeys: cfg.hotkeys,
                        room: found.room,
                    };
                    if panel.is_open() {
                        let (w, h) = (c.w, c.h);
                        panel.draw(&mut c.px[..], w, h, &mut synth, machines::info(cfg.system).name);
                    }
                    if mixer_win.is_open() {
                        let (w, h) = (c.w, c.h);
                        mixer_win.draw(&mut c.px[..], w, h, &cfg, &bus);
                    }
                    if input.is_open() {
                        let dev = inwin::Devices { mouse: usb.as_ref().is_some_and(|u| u.has_mouse()), pads: usb.as_ref().map_or(0, |u| u.pad_mask()) };
                        let (w, h) = (c.w, c.h);
                        let ms = (hal::time::tsc() / (tsc_hz / 1000).max(1)) as u32;
                        input.draw(&mut c.px[..], w, h, &cfg, &dev, sticks, ms);
                    }
                    if wlan.is_open() {
                        let (w, h) = (c.w, c.h);
                        wlan.draw(&mut c.px[..], w, h);
                    }
                    menu::draw(&mut c, f, &menus, &view);
                    if debug.is_open() {
                        debug.draw(&mut c, f);
                    }
                    if cpu_view {
                        sysview::draw(&mut c, f, &stats.info(&apple, gs.as_ref().filter(|_| on_gs).map(|g| &g.iigs), paused, usb.is_some()));
                    }
                    if media.is_open() && !pick.is_open() {
                        media.set_behind(hd_pick.is_open());
                        media.draw(&mut c, f, &anim);
                        if hd_pick.is_open() {
                            let (w, h) = (c.w as u32, c.h as u32);
                            hd_pick.draw(&mut a2_midiwin::overlay::Canvas { buf: &mut c.px[..], w, h, bgr: true });
                        }
                    } else if anim.active() {
                        anim.draw(&mut c, f);
                    } else if pick.is_open() {
                        pick.draw(&mut c, f);
                        (pick_new, pick_key) = (false, false);
                    }
                    if !menus.open {
                        tapes.draw(&mut c, f, &apple);
                    }
                    if note_left > 0 {
                        menu::toast(&mut c, f, note);
                    }
                    if let Some(topic) = help {
                        a2_shell::helpwin::draw(&mut c, f, topic);
                    }
                    // 녹화 중 표시 (파일에는 안 담김)
                    if rec.on() && !rec_stop {
                        let (w, at) = (c.w, rec::MARK);
                        c.rect(w.saturating_sub(at), at / 2, at / 2, at / 2, 0x00E0_3838);
                    }
                }
                gop.blt(t, c.px, m.w, (0, 0, m.w, m.h));
            } else {
                let (x, y, sw, sh) = screen::place(c.w, c.h);
                gop.blt(t, c.px, m.w, (x as u32, y as u32, (x + sw) as u32, (y + sh) as u32));
            }
            redraw = false;
        } else if let Some(f) = &fonts
            && help.is_none()
        {
            // 떠 있는 창만 그 자리에 다시 (뒤의 Apple 화면이 그대로일 때)
            let area = if media.is_open() && !pick.is_open() && !hd_pick.is_open() && media_moving {
                Some(media.draw(&mut c, f, &anim))
            } else if anim.active() {
                Some(anim.draw(&mut c, f))
            } else if pick.is_open() && (pick_key || pick_new && n.is_multiple_of(4)) {
                (pick_new, pick_key) = (false, false);
                Some(pick.draw(&mut c, f))
            } else {
                None
            };
            if let Some((x, y, w, h)) = area {
                gop.blt(t, c.px, m.w, (x as u32, y as u32, (x + w) as u32, (y + h) as u32));
            }
        }
        if core::mem::take(&mut rec_stop)
            && let Some(u) = usb.as_mut()
        {
            sound.quiet();
            (note, note_left, redraw) = (rec.save(&mut files, u), 240, true);
            next = hal::time::tsc() + frame;
        }
        n = n.wrapping_add(1);
        let rest = hal::time::tsc();
        loop {
            let left = next.saturating_sub(hal::time::tsc());
            if left == 0 {
                break;
            }
            // 남는 시간에 고르기 화면이 읽을 것을 받는다
            let mut slice = tsc_hz / 1000;
            if pick.is_open()
                && let Some(u) = usb.as_mut()
            {
                pick_new |= scan::step(&mut pick, &mut files, u);
                slice /= 10;
            }
            // 다음 장까지 코어를 재운다 (헛돌면 최고 클럭으로 돌아 팬이 돈다). 못 재우는 CPU 는 PAUSE
            hal::cpu::nap(u32::try_from(left.min(slice)).unwrap_or(u32::MAX));
        }
        stats.idle(hal::time::tsc() - rest);
        next = (next + frame).max(hal::time::tsc());
    };

    // 끝내기: 키 타이머·드라이버를 켠 뒤라 펌웨어로 돌아가지 않고 끄거나 다시 시작한다
    diag_note(format_args!("exit: {}, {typed_count} keys typed", if restart { "restart" } else { "power off" }));
    if let Some(u) = usb.as_mut() {
        (cfg.protect, cfg.disk) = (disks.protect, disks.names);
        (cfg.hdd_protect, cfg.hdd) = (hard.protect, hard.names());
        (cfg.d35_protect, cfg.d35) = (d35.protect, d35.names());
        if rec.on() || rec.pending() {
            let _ = rec.save(&mut files, u);
        }
        if cfg.keep_state {
            let said = match gs.as_mut() {
                Some(g) if on_gs => gsstate::save(&mut files, u, &mut disks, &hard, g, cfg.speed, Some(statefile::AUTO)),
                _ => store.save_state(&mut files, u, &mut disks, &hard, &mut apple, cfg.speed, Some(statefile::AUTO)),
            };
            diag_note(format_args!("state: keep at exit - {said}"));
        }
        store.save_config(&mut files, u, cfg);
        hard.flush_all(&mut files, u);
        store.save_recent(&mut files, u, None);
        tapes.close(&mut files, u);
        printer.flush(&mut files, u);
        if let Some(g) = gs.as_mut() {
            g.flush(&mut files, u);
        }
    }
    sound.shutdown(t);
    POOL.stop(t, 100_000_000);
    if let Some(mut u) = usb.take() {
        save_log(t, &mut u, tsc_hz);
        let _ = u.stop(t);
    }
    if restart {
        hal::uefi::reset_cold(t);
    } else {
        hal::uefi::power_off(t);
    }
    Some(())
}

/// 메인 코어 스택. 펌웨어 스택(약 128 KiB)은 드라이버 블록 읽기의 큰 지역 변수에 넘쳐 재부팅된다.
const STACK: usize = 16 << 20;

#[allow(unsafe_code)] // `call_on_stack` 이 넘기는 날 포인터 하나를 토큰으로 되돌림 (진입점 짝)
extern "efiapi" fn run_on_stack(arg: *mut c_void) {
    // SAFETY: efi_main 이 넘긴 `BspToken` (같은 코어, 호출 동안 유효).
    let t = unsafe { &*arg.cast::<BspToken>() };
    let _ = run(t);
    titleboot::stop(t); // 첫 화면 전에 실패해 나왔으면 타이틀을 내린다
}

#[allow(unsafe_code)] // UEFI 진입점: 이름 고정·SystemTable 받기·큰 스택으로 옮겨 타기
#[unsafe(no_mangle)]
extern "efiapi" fn efi_main(image: *mut c_void, st: *mut SystemTable) -> hal::uefi::Status {
    // SAFETY: UEFI 진입점, 한 번.
    let mut t = unsafe { hal::uefi::init_with_image(st, image) };
    hal::uefi::watchdog_off(&t);
    hal::uefi::clear_screen(&t);
    let Some(stack) = hal::uefi::alloc_pages(&t, STACK, false) else { return 0 };
    // SAFETY: `stack` 은 방금 받은 전용 메모리, `run_on_stack` 은 돌아오는 함수, `t` 는 호출 동안 살아 있음.
    unsafe { hal::cpu::call_on_stack(stack, run_on_stack, (&mut t as *mut BspToken).cast()) };
    0
}

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo<'_>) -> ! {
    titleboot::cover(); // 부팅 타이틀이 멈춘 화면을 덮지 않게
    // [오류 기록] 개발자용: 어디서 왜 멈췄는지 화면과 UEFI 변수에
    #[cfg(feature = "diag")]
    hal::devlog::panic_report(_info);
    loop {
        core::hint::spin_loop();
    }
}

/// 파일이 없어도 쓰는 폴더는 모두 만들어 둔다 (있는 것은 건드리지 않음)
fn make_folders(files: &mut files::Files, st: &mut io_boot::Storage) {
    let fixed = [
        "SystemROMS",
        "SystemROMS/Common",
        folders::ROOT,
        folders::disk(),
        folders::hard(),
        folders::cas(),
        folders::VIRT,
        store::SET_DIR,
        statefile::DIR,
        paste::DIR,
        a2_shell::png::DIR,
        a2_shell::vidrec::DIR,
        cardio::DIR,
        "MidiSound",
        "MidiSound/SoundFont",
        "LOG",
    ];
    let each = machines::ALL.iter().flat_map(|&s| [machines::info(s).ini_dir, machines::info(s).states]);
    for d in fixed.into_iter().chain(each) {
        if files.list(st, d, |_, _| {}).is_err() {
            files.mkdirs(st, &[d]);
        }
    }
}
