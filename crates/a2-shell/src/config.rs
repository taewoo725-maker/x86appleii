// made in Kim.T.W. 수정일 : 2026-12-29
//! 설정 파일 — X86APPLEII C 판과 같은 이름과 형식: 공통 `X86APPLE.INI`, 기종별 `INI/<기종>/settings.ini`.
//! 모르는 항목(C 판의 단축키·마우스 등)은 다시 쓸 때 그대로 남긴다.

use crate::disklist::Name;
use crate::folders;
use crate::hotkeys::Hotkeys;
use crate::joy::Joy;
use crate::machines;
use crate::screen::Monitor;
use a2_core::machine::System;
use a2_core::slots::{Card, Slots};
use a2_midiwin::netsaved::SavedNets;
use core::fmt::Write;

pub const COMMON_PATH: &str = "X86APPLE.INI";
/// 설정 파일 크기 한도 (C 판과 같음)
pub const MAX: usize = 8192;

/// IIgs 에서 고를 수 있는 메모리 (KB). GS/OS 6 은 1.25 MB 이상
pub const GS_MEMORY: [u16; 4] = [1280, 2048, 4096, 8192];

/// Apple IIgs 의 구성 (`INI/APPLE2GS/settings.ini` 의 `Memory=`, `Rom=`)
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct GsSetup {
    /// 빠른 RAM (KB, [`GS_MEMORY`] 중 하나)
    pub memory: u16,
    /// ROM 03 으로 (파일이 있을 때)
    pub rom3: bool,
}

impl Default for GsSetup {
    fn default() -> Self {
        Self { memory: 4096, rom3: false }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Config {
    /// 기종 (`Machine=`)
    pub system: System,
    pub monitor: Monitor,
    pub scanlines: bool,
    /// 섀도 마스크
    pub mask: bool,
    /// 1·2·4 배, 0 = 최대
    pub speed: u8,
    pub volume: u8,
    pub muted: bool,
    /// 5.25 드라이브의 모터·딸깍 소리
    pub drive_sound: bool,
    /// 다음에 켤 때 디스크를 다시 넣음
    pub remember: bool,
    pub protect: [bool; 4],
    pub disk: [Option<Name>; 4],
    pub hdd_protect: [bool; 2],
    /// MIDI 음원·믹서와 고른 SoundFont
    pub midi: a2_midi::rack::Setup,
    pub soundfont: Option<Name>,
    /// MIDI 설정에서 고른 MT-32 롬 (제어·소리, 비면 자동)
    pub mt_rom: [Option<Name>; 2],
    /// 믹서: 스피커·Mockingboard·MIDI 의 음량(0~100)·끄기·좌우(-100~100)
    pub mix_vol: [u8; 3],
    pub mix_mute: [bool; 3],
    pub mix_pan: [i8; 3],
    /// 노트북 스피커 보정 (0 끔 · 1 약 · 2 강)
    pub spk_fix: u8,
    /// MIDI 카드 없이 전면창으로 곡을 들을 때의 [음원 번호, 음량]
    pub player: [u8; 2],
    /// 전면창 재생기의 MT-32 롬 (카드 쪽 `mt_rom` 과 따로)
    pub player_mt: [Option<Name>; 2],
    /// 전면창 재생기에서 CM-64 를 골랐나 (CM-32L + CM-32P)
    pub player_cm64: bool,
    pub hdd: [Option<Name>; 2],
    /// 3.5 드라이브 (//c+, IIgs)
    pub d35_protect: [bool; 2],
    pub d35: [Option<Name>; 2],
    pub gs: GsSetup,
    pub joystick: Joy,
    /// 둘째 조이스틱 (패들 2·3)
    pub joy2: Joy,
    pub joy_keys: [[u8; 6]; 2],
    /// 마우스 감도 % 와 좌우·상하 뒤집기
    pub mouse_sens: u16,
    pub mouse_inv: [bool; 2],
    /// USB 마우스 쓰기
    pub usb_mouse: bool,
    /// USB 마우스를 Apple 의 마우스로
    pub apple_mouse: bool,
    /// 하드 디스크가 있어도 드라이브 1 의 디스크로 먼저 부팅
    pub floppy_first: bool,
    /// 이 기종의 상태 저장: 끌 때 상태를 남기고 다음에 그 상태로 켠다
    pub keep_state: bool,
    /// 이 기종에 골라 둔 ROM 파일 (없으면 정해진 이름 순서)
    pub rom_file: Option<Name>,
    pub hotkeys: Hotkeys,
    /// 꽂힌 카드 (기종마다)
    pub slots: Slots,
    /// 무선랜 켜기 (`NetWifiOn=`, X86MSX 와 같은 이름). 드라이버는 켤 때만 서므로 다음 시작부터 반영
    pub wifi_on: bool,
    /// 저장한 무선 네트워크 (`NetSv0S`…). 맨 앞이 지금 쓰는 곳 (`NetSSID`·`NetPass`)
    pub wifi: SavedNets,
}

impl Default for Config {
    fn default() -> Self {
        Self { system: System::Plus, monitor: Monitor::Color, scanlines: false, mask: false, speed: 1, volume: 70, muted: false, drive_sound: false, remember: true, protect: [false; 4], disk: [None; 4], hdd_protect: [false; 2], midi: a2_midi::rack::Setup::default(), soundfont: None, mt_rom: [None; 2], mix_vol: [100; 3], mix_mute: [false; 3], mix_pan: [0; 3], spk_fix: 0, player: [a2_midi::rack::GM_FM, 100], player_mt: [None; 2], player_cm64: false, hdd: [None; 2], gs: GsSetup::default(), d35_protect: [false; 2], d35: [None; 2], joystick: Joy::None, joy2: Joy::None, joy_keys: [crate::joy::DEFAULT_KEYS; 2], mouse_sens: 100, mouse_inv: [false; 2], usb_mouse: true, apple_mouse: true, floppy_first: true, keep_state: false, rom_file: None, hotkeys: Hotkeys::default(), slots: Slots::recommended(System::Plus), wifi_on: false, wifi: SavedNets::new() }
    }
}

const SPEEDS: [u8; 4] = [1, 2, 4, 0];
const MONITORS: [Monitor; 5] = [Monitor::Color, Monitor::Gray, Monitor::Green, Monitor::Amber, Monitor::Sharp];
/// `Joystick`·`MouseUSB` 는 C 판과 같은 이름과 값
const COMMON_KEYS: [&str; 47] = ["Machine", "Monitor", "Scanlines", "Speed", "Volume", "Mute", "RememberDisks", "Joystick", "MouseUSB", "AppleMouse", "FloppyFirst", "HotkeysR", "Joy2", "Joy1Keys", "Joy2Keys", "MouseSens", "MouseInvX", "MouseInvY", "MixVol", "MixMute", "MixPan", "SpkFix", "Player", "PlayerMtCtl", "PlayerMtPcm", "PlayerCm64", "NetWifiOn", "NetSSID", "NetPass", "NetSv0S", "NetSv0P", "NetSv1S", "NetSv1P", "NetSv2S", "NetSv2P", "NetSv3S", "NetSv3P", "NetSv4S", "NetSv4P", "NetSv5S", "NetSv5P", "NetSv6S", "NetSv6P", "NetSv7S", "NetSv7P", "DriveSound", "ShadowMask"];
const MACHINE_KEYS: [&str; 41] = ["WP1", "WP2", "Disk1", "Disk2", "HWP1", "HWP2", "HDD1", "HDD2", "WP35_1", "WP35_2", "Disk35_1", "Disk35_2", "Memory", "Rom", "Slot0", "Slot1", "Slot2", "Slot3", "Slot4", "Slot5", "Slot6", "Slot7", "Aux", "Drive1", "Drive2", "WP3", "WP4", "Disk3", "Disk4", "Midi1", "Midi2", "Midi3", "Midi4", "SoundFont", "MtRomCtl", "MtRomPcm", "PlayerMtCtl", "PlayerMtPcm", "PlayerCm64", "KeepState", "RomFile"];
const SLOT_KEYS: usize = 14;

/// `NetSv3P` → (3, 암호 줄)
fn saved_key(k: &str) -> Option<(usize, bool)> {
    match k.strip_prefix("NetSv")?.as_bytes() {
        &[n @ b'0'..=b'7', f @ (b'S' | b'P')] => Some((usize::from(n - b'0'), f == b'P')),
        _ => None,
    }
}

/// `키=값` 줄들. 글이 깨진 줄은 건너뜀
pub(crate) fn lines(data: &[u8]) -> impl Iterator<Item = &str> {
    data.split(|&b| b == b'\n' || b == b'\r').filter_map(|l| core::str::from_utf8(l).ok()).filter(|l| !l.is_empty())
}

fn number(v: &str) -> u32 {
    v.bytes().take_while(u8::is_ascii_digit).fold(0, |n, c| (n * 10 + u32::from(c - b'0')).min(1_000_000))
}

/// `종류,음량,좌우,끄기`
/// `Joy<n>Keys` — 키 6 개의 세트 1 번호를 16진 2 자리씩
fn keys_line(keys: &mut [u8; 6], v: &str) {
    for (i, k) in keys.iter_mut().enumerate() {
        if let Some(x) = v.get(2 * i..2 * i + 2).and_then(|s| u8::from_str_radix(s, 16).ok()) {
            *k = x;
        }
    }
}

/// `a,b,c`
fn three<T>(out: &mut [T; 3], v: &str, f: impl Fn(i32) -> T) {
    for (o, x) in out.iter_mut().zip(v.split(',')) {
        if let Ok(x) = x.trim().parse() {
            *o = f(x);
        }
    }
}

fn midi_line(d: &mut a2_midi::rack::Dev, v: &str) {
    let mut f = v.split(',').map(|x| x.trim().parse::<i32>().ok());
    let mut next = || f.next().flatten();
    if let Some(x) = next().filter(|&x| (0..a2_midi::rack::SOUNDS.len() as i32).contains(&x)) {
        d.sound = x as u8;
    }
    if let Some(x) = next() {
        d.vol = x.clamp(0, 100) as u8;
    }
    if let Some(x) = next() {
        d.pan = x.clamp(-100, 100) as i8;
    }
    if let Some(x) = next() {
        d.mute = x != 0;
    }
    if let Some(x) = next() {
        d.rx = x as u16;
    }
}

/// C 판의 경로 `0:\폴더\하위\이름` → `하위/이름`. 다른 폴더의 것은 쓰지 않음
pub(crate) fn file_name(v: &str, folder: &str) -> Option<Name> {
    let v = v.strip_prefix("0:").unwrap_or(v).trim_start_matches(['\\', '/']);
    // 폴더는 두 마디일 수 있다 (`Storage Device/DISK`)
    let mut name = v;
    for part in folder.split('/') {
        let (dir, rest) = name.split_once(['\\', '/'])?;
        if !dir.eq_ignore_ascii_case(part) {
            return None;
        }
        name = rest;
    }
    if name.split(['\\', '/']).any(|p| matches!(p, "" | "." | "..")) {
        return None;
    }
    let mut n = Name::EMPTY;
    for c in name.chars() {
        n.write_char(if c == '\\' { '/' } else { c }).ok()?;
    }
    Some(n)
}

/// 지금 폴더와 옛 폴더 어느 쪽으로 적혀 있어도 읽는다
fn stored(v: &str, new: &str, old: &str) -> Option<Name> {
    file_name(v, new).or_else(|| file_name(v, old))
}

/// 하드: 끝의 `\` 하나는 가상 하드(폴더)의 표시
fn hard_name(v: &str) -> Option<Name> {
    let (path, virt) = v.strip_suffix(['\\', '/']).map_or((v, false), |p| (p, true));
    let mut n = stored(path, folders::HARD, folders::OLD_HARD)?;
    if virt {
        n.write_char('/').ok()?;
    }
    Some(n)
}

/// 파일에 쓸 때의 경로 (`/` → `\`)
pub(crate) struct Back<'a>(pub &'a str);

impl core::fmt::Display for Back<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0.chars().try_for_each(|c| f.write_char(if c == '/' { '\\' } else { c }))
    }
}

impl Config {
    /// 파일 하나의 값을 덮어 읽는다 (공통·기종별 어느 것이든)
    pub fn parse(&mut self, data: &[u8]) {
        let (mut ssid, mut pass) = (None, None);
        let mut saved: Option<SavedNets> = None;
        for line in lines(data) {
            let Some((k, v)) = line.split_once('=') else { continue };
            let on = number(v) != 0;
            match k {
                // 아직 없는 기종(//c 등)은 그대로 둠
                "Machine" => self.system = machines::of_id(v).unwrap_or(self.system),
                "Monitor" => self.monitor = MONITORS.get(number(v) as usize).copied().unwrap_or_default(),
                "Scanlines" => self.scanlines = on,
                "Speed" => self.speed = SPEEDS[number(v) as usize & 3],
                "Volume" => self.volume = number(v).min(100) as u8,
                "Mute" => self.muted = on,
                "RememberDisks" => self.remember = on,
                "Joystick" => self.joystick = Joy::ALL.get(number(v) as usize).copied().unwrap_or(Joy::None),
                "Joy2" => self.joy2 = Joy::ALL.get(number(v) as usize).copied().unwrap_or(Joy::None),
                "Joy1Keys" => keys_line(&mut self.joy_keys[0], v),
                "Joy2Keys" => keys_line(&mut self.joy_keys[1], v),
                "MouseSens" => self.mouse_sens = (number(v) as u16).clamp(25, 400),
                "MouseInvX" => self.mouse_inv[0] = on,
                "MouseInvY" => self.mouse_inv[1] = on,
                "MouseUSB" => self.usb_mouse = on,
                "AppleMouse" => self.apple_mouse = on,
                "FloppyFirst" => self.floppy_first = on,
                "HotkeysR" => self.hotkeys = Hotkeys::parse(v),
                "NetWifiOn" => self.wifi_on = on,
                "DriveSound" => self.drive_sound = on,
                "ShadowMask" => self.mask = on,
                "NetSSID" => ssid = Some(v),
                "NetPass" => pass = Some(v),
                _ if let Some((n, secret)) = saved_key(k) => saved.get_or_insert_with(SavedNets::new).set_field(n, secret, v),
                "WP1" => self.protect[0] = on,
                "WP2" => self.protect[1] = on,
                "WP3" => self.protect[2] = on,
                "WP4" => self.protect[3] = on,
                "Disk3" => self.disk[2] = stored(v, folders::DISK, folders::OLD_DISK),
                "Disk4" => self.disk[3] = stored(v, folders::DISK, folders::OLD_DISK),
                "Disk1" => self.disk[0] = stored(v, folders::DISK, folders::OLD_DISK),
                "Disk2" => self.disk[1] = stored(v, folders::DISK, folders::OLD_DISK),
                "MixVol" => three(&mut self.mix_vol, v, |x| x.clamp(0, 100) as u8),
                "MixMute" => three(&mut self.mix_mute, v, |x| x != 0),
                "MixPan" => three(&mut self.mix_pan, v, |x| x.clamp(-100, 100) as i8),
                "SpkFix" => self.spk_fix = number(v).min(2) as u8,
                "Player" => {
                    if let Some((a, b)) = v.split_once(',') {
                        self.player = [number(a).min(a2_midi::rack::SOUNDS.len() as u32 - 1) as u8, number(b).min(200) as u8];
                    }
                }
                "SoundFont" => self.soundfont = Name::new(v),
                "PlayerMtCtl" => self.player_mt[0] = Name::new(v),
                "PlayerMtPcm" => self.player_mt[1] = Name::new(v),
                "PlayerCm64" => self.player_cm64 = on,
                "MtRomCtl" => self.mt_rom[0] = Name::new(v),
                "MtRomPcm" => self.mt_rom[1] = Name::new(v),
                "Midi1" => midi_line(&mut self.midi.dev[0], v),
                "Midi2" => midi_line(&mut self.midi.dev[1], v),
                "Midi3" => midi_line(&mut self.midi.dev[2], v),
                "Midi4" => midi_line(&mut self.midi.dev[3], v),
                "HWP1" => self.hdd_protect[0] = on,
                "HWP2" => self.hdd_protect[1] = on,
                "HDD1" => self.hdd[0] = hard_name(v),
                "HDD2" => self.hdd[1] = hard_name(v),
                "Memory" => self.gs.memory = GS_MEMORY.into_iter().find(|&m| u32::from(m) == number(v)).unwrap_or(self.gs.memory),
                "Rom" => self.gs.rom3 = number(v) == 3,
                "WP35_1" => self.d35_protect[0] = on,
                "WP35_2" => self.d35_protect[1] = on,
                "Disk35_1" => self.d35[0] = stored(v, folders::DISK, folders::OLD_DISK),
                "Disk35_2" => self.d35[1] = stored(v, folders::DISK, folders::OLD_DISK),
                // 모르는 카드 이름은 그 기종의 처음 값대로
                "Aux" => self.slots.aux = Card::of_id(v).unwrap_or(self.slots.aux),
                "Drive1" => self.slots.drive[0] = on,
                "Drive2" => self.slots.drive[1] = on,
                "KeepState" => self.keep_state = on,
                "RomFile" => self.rom_file = Name::new(v),
                _ => {
                    if let Some(n) = MACHINE_KEYS[SLOT_KEYS..SLOT_KEYS + 8].iter().position(|&s| s == k) {
                        self.slots.card[n] = Card::of_id(v).unwrap_or(self.slots.card[n]);
                    }
                }
            }
        }
        if let Some(list) = saved {
            self.wifi = list;
        }
        // 손으로 `NetSSID`·`NetPass` 만 적은 설정도 목록에 넣는다
        if let (Some(ssid), Some(pass)) = (ssid, pass)
            && self.wifi.pass_of(ssid) != Some(pass)
        {
            self.wifi.add(ssid, pass);
        }
    }

    /// 공통 파일 내용을 `out` 에. `old` 는 지금 파일 내용 (모르는 줄을 남김). 길이를 돌려준다
    pub fn write_common(&self, old: &[u8], out: &mut [u8]) -> usize {
        let mut t = Text { out, n: 0 };
        let _ = write!(t, "; X86APPLEII settings (written automatically)\r\n; 만든이: KimTaeWoo\r\n; 도와준이: Lee.J.H\r\n");
        let monitor = MONITORS.iter().position(|&m| m == self.monitor).unwrap_or(0);
        let speed = SPEEDS.iter().position(|&s| s == self.speed).unwrap_or(0);
        let values = [monitor, usize::from(self.scanlines), speed, usize::from(self.volume), usize::from(self.muted), usize::from(self.remember), self.joystick as usize, usize::from(self.usb_mouse), usize::from(self.apple_mouse), usize::from(self.floppy_first)];
        let _ = write!(t, "Machine={}\r\n", machines::info(self.system).id);
        for (k, v) in COMMON_KEYS[1..].iter().zip(values) {
            let _ = write!(t, "{k}={v}\r\n");
        }
        let _ = write!(t, "Joy2={}\r\nMouseSens={}\r\nMouseInvX={}\r\nMouseInvY={}\r\n", self.joy2 as usize, self.mouse_sens, u8::from(self.mouse_inv[0]), u8::from(self.mouse_inv[1]));
        for (i, keys) in self.joy_keys.iter().enumerate() {
            let _ = write!(t, "Joy{}Keys=", i + 1);
            for k in keys {
                let _ = write!(t, "{k:02X}");
            }
            let _ = write!(t, "\r\n");
        }
        let (v, m, p) = (self.mix_vol, self.mix_mute.map(u8::from), self.mix_pan);
        let _ = write!(t, "MixVol={},{},{}\r\nMixMute={},{},{}\r\nMixPan={},{},{}\r\nSpkFix={}\r\n", v[0], v[1], v[2], m[0], m[1], m[2], p[0], p[1], p[2], self.spk_fix);
        let _ = write!(t, "Player={},{}\r\n", self.player[0], self.player[1]);
        for (k, n) in ["PlayerMtCtl", "PlayerMtPcm"].iter().zip(&self.player_mt) {
            let _ = write!(t, "{k}={}\r\n", n.as_ref().map_or("", Name::as_str));
        }
        let _ = write!(t, "PlayerCm64={}\r\n", u8::from(self.player_cm64));
        let _ = write!(t, "HotkeysR=");
        let _ = self.hotkeys.write(&mut t);
        let _ = write!(t, "\r\n");
        let _ = write!(t, "NetWifiOn={}\r\n", u8::from(self.wifi_on));
        let _ = write!(t, "DriveSound={}\r\nShadowMask={}\r\n", u8::from(self.drive_sound), u8::from(self.mask));
        if let Some(now) = self.wifi.get(0) {
            let _ = write!(t, "NetSSID={}\r\nNetPass={}\r\n", now.ssid(), now.pass());
        }
        for (i, e) in self.wifi.iter().enumerate() {
            let _ = write!(t, "NetSv{i}S={}\r\nNetSv{i}P={}\r\n", e.ssid(), e.pass());
        }
        t.keep(old, &COMMON_KEYS);
        t.n
    }

    /// 기종별 파일 내용
    pub fn write_machine(&self, old: &[u8], out: &mut [u8]) -> usize {
        let mut t = Text { out, n: 0 };
        let _ = write!(t, "; X86APPLEII {} drives (written automatically)\r\n; 만든이: KimTaeWoo\r\n; 도와준이: Lee.J.H\r\n", machines::info(self.system).name);
        for (d, &wp) in self.protect.iter().enumerate() {
            let _ = write!(t, "WP{}={}\r\n", d + 1, u8::from(wp));
        }
        for (d, disk) in self.disk.iter().enumerate() {
            let _ = write!(t, "Disk{}=", d + 1);
            if let Some(n) = disk.filter(|_| self.remember) {
                let _ = write!(t, "0:\\{}\\{}", Back(folders::disk()), Back(n.as_str()));
            }
            let _ = write!(t, "\r\n");
        }
        for (d, m) in self.midi.dev.iter().enumerate() {
            let _ = write!(t, "Midi{}={},{},{},{},{}\r\n", d + 1, m.sound, m.vol, m.pan, u8::from(m.mute), m.rx);
        }
        let _ = write!(t, "SoundFont={}\r\n", self.soundfont.as_ref().map_or("", Name::as_str));
        for (k, n) in ["MtRomCtl", "MtRomPcm"].iter().zip(&self.mt_rom) {
            let _ = write!(t, "{k}={}\r\n", n.as_ref().map_or("", Name::as_str));
        }
        for (u, &wp) in self.hdd_protect.iter().enumerate() {
            let _ = write!(t, "HWP{}={}\r\n", u + 1, u8::from(wp));
        }
        for (u, image) in self.hdd.iter().enumerate() {
            let _ = write!(t, "HDD{}=", u + 1);
            if let Some(n) = image.filter(|_| self.remember) {
                let _ = write!(t, "0:\\{}\\{}", Back(folders::hard()), Back(n.as_str()));
            }
            let _ = write!(t, "\r\n");
        }
        if self.system == System::Gs {
            let _ = write!(t, "Memory={}\r\nRom={}\r\n", self.gs.memory, if self.gs.rom3 { 3 } else { 1 });
        }
        for (u, &wp) in self.d35_protect.iter().enumerate() {
            let _ = write!(t, "WP35_{}={}\r\n", u + 1, u8::from(wp));
        }
        for (u, image) in self.d35.iter().enumerate() {
            let _ = write!(t, "Disk35_{}=", u + 1);
            if let Some(n) = image.filter(|_| self.remember) {
                let _ = write!(t, "0:\\{}\\{}", Back(folders::disk()), Back(n.as_str()));
            }
            let _ = write!(t, "\r\n");
        }
        for (k, card) in MACHINE_KEYS[SLOT_KEYS..].iter().zip(self.slots.card.iter().chain([&self.slots.aux])) {
            let _ = write!(t, "{k}={}\r\n", card.id());
        }
        for (d, &there) in self.slots.drive.iter().enumerate() {
            let _ = write!(t, "Drive{}={}\r\n", d + 1, u8::from(there));
        }
        let _ = write!(t, "KeepState={}\r\n", u8::from(self.keep_state));
        let _ = write!(t, "RomFile={}\r\n", self.rom_file.as_ref().map_or("", |n| n.as_str()));
        t.keep(old, &MACHINE_KEYS);
        t.n
    }
}

/// 넘치면 그 조각을 버리는 글 버퍼
pub(crate) struct Text<'a> {
    pub out: &'a mut [u8],
    pub n: usize,
}

impl Text<'_> {
    fn keep(&mut self, old: &[u8], ours: &[&str]) {
        for line in lines(old) {
            if !line.starts_with(';') && line.split_once('=').is_none_or(|(k, _)| !ours.contains(&k)) {
                let _ = write!(self, "{line}\r\n");
            }
        }
    }
}

impl Write for Text<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = self.n + s.len();
        self.out.get_mut(self.n..end).ok_or(core::fmt::Error)?.copy_from_slice(s.as_bytes());
        self.n = end;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_over_old_file_keeps_new_values() {
        let mut c = Config::default();
        c.midi.dev[0].sound = 4;
        c.disk[2] = Name::new("old.dsk");
        c.protect[3] = true;
        let mut old = [0; MAX];
        let n = c.write_machine(b"", &mut old);
        c.midi.dev[0].sound = 3;
        c.disk[2] = Name::new("new.dsk");
        c.protect[3] = false;
        let mut new = [0; MAX];
        let m = c.write_machine(&old[..n], &mut new);
        let mut got = Config::default();
        got.parse(&new[..m]);
        assert_eq!((got.midi.dev[0].sound, got.protect[3]), (3, false));
        assert!(got.disk[2] == Name::new("new.dsk"));
    }

    #[test]
    fn round_trip() {
        let hotkeys = Hotkeys::parse("5700");
        assert!(hotkeys != Hotkeys::default());
        let c = Config { wifi_on: false, drive_sound: true, mask: true, wifi: SavedNets::new(), gs: GsSetup::default(), system: System::Enhanced, monitor: Monitor::Amber, scanlines: true, speed: 0, volume: 30, muted: true, remember: true, protect: [false, true, false, true], disk: [Name::new("게임/모험 1.dsk"), None, None, Name::new("d4.po")], hdd_protect: [true, false], midi: a2_midi::rack::Setup { dev: [a2_midi::rack::Dev { sound: 4, vol: 85, pan: -30, mute: true, rx: 0x7FFF }, a2_midi::rack::Dev::new(3), a2_midi::rack::Dev::new(0), a2_midi::rack::Dev::new(1)] }, soundfont: Name::new("a b.sf2"), mt_rom: [Name::new("MT32_CONTROL.ROM"), Name::new("MT32_PCM.ROM")], mix_vol: [90, 55, 0], mix_mute: [false, true, false], mix_pan: [0, -40, 100], spk_fix: 2, player: [5, 80], player_mt: [Name::new("CM32L_CONTROL.ROM"), Name::new("CM32L_PCM.ROM")], player_cm64: true, hdd: [None, Name::new("big.hdv")], d35_protect: [false, true], d35: [Name::new("sys.po"), None], joystick: Joy::Pad, joy2: Joy::Pad2, joy_keys: [[0x11, 0x1F, 0x1E, 0x20, 0x39, 0x1C], crate::joy::DEFAULT_KEYS], mouse_sens: 175, mouse_inv: [true, false], usb_mouse: false, apple_mouse: false, floppy_first: false, keep_state: true, rom_file: Name::new("APPLE2E.ROM"), hotkeys, slots: Slots { card: [Card::Builtin, Card::Printer, Card::SuperSerial, Card::Builtin, Card::Mockingboard, Card::Z80, Card::DiskII, Card::None], aux: Card::RamWorks, drive: [true, false] } };
        let (mut a, mut b) = ([0; MAX], [0; MAX]);
        let (na, nb) = (c.write_common(b"", &mut a), c.write_machine(b"", &mut b));
        let mut got = Config::default();
        got.parse(&a[..na]);
        got.parse(&b[..nb]);
        assert_eq!(got, c);
        // IIgs 의 메모리와 ROM 판
        let c = Config { system: System::Gs, gs: GsSetup { memory: 2048, rom3: true }, slots: Slots::standard(System::Gs), ..c };
        let (mut a, mut b) = ([0; MAX], [0; MAX]);
        let (na, nb) = (c.write_common(b"", &mut a), c.write_machine(b"", &mut b));
        let mut got = Config { slots: Slots::standard(System::Gs), ..Config::default() };
        got.parse(&a[..na]);
        got.parse(&b[..nb]);
        assert_eq!(got, c);
    }

    #[test]
    fn keeps_unknown_lines_and_survives_junk() {
        let old = b"; old\r\nHotkeys=00AB\r\nMonitor=2\r\nVolume=999999999999\r\n\xFF\xFE\r\nnoise\r\n";
        let mut c = Config::default();
        c.parse(old);
        assert_eq!((c.monitor, c.volume), (Monitor::Green, 100));
        let mut out = [0; MAX];
        let n = c.write_common(old, &mut out);
        let text = core::str::from_utf8(&out[..n]).unwrap();
        assert!(text.contains("Hotkeys=00AB\r\n") && text.contains("noise\r\n"));
        assert_eq!(text.matches("Monitor=").count(), 1);
    }

    #[test]
    fn disk_paths_only_from_disks_folder() {
        assert_eq!(file_name("0:\\DISKS\\a.dsk", "DISKS"), Name::new("a.dsk"));
        assert_eq!(file_name("DISKS/a.dsk", "DISKS"), Name::new("a.dsk"));
        assert_eq!(hard_name("0:\\Storage Device\\HARDDISK\\TEST\\"), Name::new("TEST/"));
        assert_eq!(file_name("0:\\GAMES\\a.dsk", "DISKS"), None);
        // 하위 폴더는 되고(2026-12-27 부터), 폴더 밖으로 나가는 것은 안 됨
        assert_eq!(file_name("0:\\DISKS\\sub\\a.dsk", "DISKS"), Name::new("sub/a.dsk"));
        assert_eq!(file_name("0:\\DISKS\\..\\a.dsk", "DISKS"), None);
        assert_eq!(file_name("0:\\DISKS\\sub\\", "DISKS"), None);
        assert_eq!(file_name("", "DISKS"), None);
    }

    #[test]
    fn wireless_settings_round_trip() {
        let mut c = Config::default();
        c.parse(b"NetWifiOn=1\r\nNetSSID=home ap\r\nNetPass=password-1\r\n");
        assert!(c.wifi_on && c.wifi.pass_of("home ap") == Some("password-1"));
        assert!(c.wifi.add("cafe", "password-2"));
        let mut out = [0; MAX];
        let n = c.write_common(b"", &mut out);
        let mut d = Config::default();
        d.parse(&out[..n]);
        assert_eq!((d.wifi_on, d.wifi), (true, c.wifi));
    }
}
