// made in Kim.T.W. 수정일 : 2026-12-29
//! `SystemROMS` 의 ROM 을 USB 를 넘겨받기 전에 모두 읽어 두고, 기종을 고를 때 Apple 에 넣는다.

use crate::bootvol::BootVol;
use crate::{Line, diag_note};
use a2_core::machine::{Machine, System};
use a2_shell::disklist::{List, Name};
use a2_shell::machines;
use core::fmt::Write;
use hal::BspToken;
use io_boot::Storage;
use crate::files::Files;

/// 가장 큰 ROM 파일
pub const MAX: usize = 0x40000;

/// 고르기 창의 첫 줄: 정해진 파일 이름을 차례로 (고르지 않음)
pub const AUTO: &str = "(자동)";

fn path(folder: &str, name: &str) -> Line {
    let mut p = Line::new();
    let _ = write!(p, "SystemROMS/{folder}/{name}");
    p
}

/// `name` 이 이 기종의 ROM 이면 `buf` 에 읽고 길이를
fn fitting(files: &mut Files, st: &mut Storage, s: System, name: &str, buf: &mut [u8]) -> Option<usize> {
    [machines::info(s).rom_dir, COMMON].into_iter().find_map(|folder| files.read(st, path(folder, name).as_str(), buf).ok().filter(|&n| machines::rom_fits(s, &buf[..n])))
}

/// 고르기 창의 목록: 기종 폴더와 `Common` 에서 이 기종에 맞는 파일
pub fn scan(files: &mut Files, st: &mut Storage, s: System, list: &mut List, buf: &mut [u8]) {
    const MOST: usize = 48;
    let mut found = [None::<Name>; MOST];
    let mut n = 0;
    for folder in [machines::info(s).rom_dir, COMMON] {
        let mut dir = Line::new();
        let _ = write!(dir, "SystemROMS/{folder}");
        // 폴더가 없으면 넘어간다
        let _ = files.list_all(st, dir.as_str(), |name, size, is_dir| {
            if !is_dir && n < MOST && (0x3000..=MAX as u64).contains(&size) {
                found[n] = Name::new(name);
                n += usize::from(found[n].is_some());
            }
        });
    }
    list.clear();
    if let Some(auto) = Name::new(AUTO) {
        list.add(auto);
    }
    for name in found.into_iter().flatten() {
        if fitting(files, st, s, name.as_str(), buf).is_some() && list.index_of(name.as_str()).is_none() {
            list.add(name);
        }
    }
}

/// 골라 둔 ROM 을 Apple 에. 없거나 맞지 않으면 거짓 (들어 있던 것을 그대로 씀)
pub fn load_chosen(files: &mut Files, st: &mut Storage, s: System, name: &str, apple: &mut Machine, buf: &mut [u8]) -> bool {
    let ok = fitting(files, st, s, name, buf).is_some_and(|n| apple.load_rom(&buf[..n]));
    diag_note(format_args!("rom: chosen {name} {}", if ok { "loaded" } else { "not usable" }));
    ok
}

#[derive(Default, Clone, Copy)]
struct Set {
    rom: Option<&'static [u8]>,
    chars: Option<&'static [u8]>,
}

#[derive(Default)]
pub struct Roms {
    sets: [Set; machines::ALL.len()],
    disk: Option<&'static [u8]>,
    /// IIgs ROM 03
    gs3: Option<&'static [u8]>,
    /// ][+ 80칸 카드: 펌웨어, 글자
    videx: [Option<&'static [u8]>; 2],
}

fn index(s: System) -> usize {
    machines::ALL.iter().position(|&m| m == s).unwrap_or(0)
}

/// 여러 기종이 같이 쓰는 ROM 의 폴더
const COMMON: &str = "Common";

/// `name` 을 `buf` 에. `SystemROMS` 의 기종 폴더 `dir` → `Common` → 바로 아래 (옛 배치) 순서. 읽은 길이
fn read(t: &BspToken, v: &BootVol, dir: &str, name: &str, buf: &mut [u8]) -> Option<usize> {
    for folder in [dir, COMMON, ""] {
        let mut path = Line::new();
        let _ = if folder.is_empty() { write!(path, "SystemROMS\\{name}") } else { write!(path, "SystemROMS\\{folder}\\{name}") };
        if let Ok(n) = v.read(t, path.as_str(), buf) {
            return Some(n);
        }
    }
    None
}

/// 고른 내용만 남긴다
fn keep(t: &BspToken, data: &[u8]) -> Option<&'static [u8]> {
    let b = hal::uefi::alloc_pages(t, data.len(), false)?;
    b[..data.len()].copy_from_slice(data);
    Some(&b[..data.len()])
}

impl Roms {
    pub fn load(&mut self, t: &BspToken, v: &BootVol) {
        let Some(buf) = hal::uefi::alloc_pages(t, MAX, false) else { return };
        // 진짜 Disk II 부트 ROM (없으면 대체 ROM)
        const DISK: [&str; 5] = ["DISK2.ROM", "DISKII.ROM", "P5.ROM", "341-0027.ROM", "341-0027.bin"];
        for name in DISK {
            if read(t, v, COMMON, name, buf) == Some(256) {
                self.disk = keep(t, &buf[..256]);
                diag_note(format_args!("rom: disk SystemROMS\\{name}"));
                break;
            }
        }
        const VIDEX: [(&[&str], usize); 2] = [
            (&["VIDEX.ROM", "Videx Videoterm ROM 2.4.bin"], 1024),
            (&["VIDEXCHR.ROM", "Videx Videoterm Character ROM Normal.bin"], 2048),
        ];
        for (i, (names, size)) in VIDEX.into_iter().enumerate() {
            for name in names {
                if read(t, v, COMMON, name, buf) == Some(size) {
                    self.videx[i] = keep(t, &buf[..size]);
                    diag_note(format_args!("rom: videx SystemROMS\\{name}"));
                    break;
                }
            }
        }
        for name in machines::GS_ROM3 {
            if let Some(n) = read(t, v, machines::info(a2_core::machine::System::Gs).rom_dir, name, buf)
                && machines::rom3_fits(&buf[..n])
            {
                self.gs3 = keep(t, &buf[..n]);
                diag_note(format_args!("rom: Apple IIgs ROM 03 SystemROMS\\{name}"));
                break;
            }
        }
        for s in machines::ALL {
            let m = machines::info(s);
            let set = &mut self.sets[index(s)];
            for name in m.roms {
                if let Some(n) = read(t, v, m.rom_dir, name, buf)
                    && machines::rom_fits(s, &buf[..n])
                {
                    set.rom = keep(t, &buf[..n]);
                    diag_note(format_args!("rom: {} SystemROMS\\{name}", m.name));
                    break;
                }
            }
            // 칩 두 개를 이어 붙인 것
            if set.rom.is_none()
                && let Some((cd, ef)) = m.chips
                && read(t, v, m.rom_dir, cd, &mut buf[..0x2000]) == Some(0x2000)
                && read(t, v, m.rom_dir, ef, &mut buf[0x2000..0x4000]) == Some(0x2000)
                && machines::rom_fits(s, &buf[..0x4000])
            {
                set.rom = keep(t, &buf[..0x4000]);
                diag_note(format_args!("rom: {} SystemROMS chips {cd} {ef}", m.name));
            }
            if set.rom.is_none() {
                diag_note(format_args!("rom: no {} ROM in SystemROMS", m.name));
            }
            for name in m.chars {
                if let Some(n) = read(t, v, m.rom_dir, name, buf)
                    && machines::char_fits(s, n)
                {
                    set.chars = keep(t, &buf[..n]);
                    diag_note(format_args!("rom: char SystemROMS\\{name}"));
                    break;
                }
            }
        }
    }

    /// 정해진 이름으로 읽어 둔 ROM
    pub fn auto(&self, s: System) -> Option<&'static [u8]> {
        self.sets[index(s)].rom
    }

    /// 고를 수 있는지. ][+ 는 ROM 이 없어도 대체 ROM 으로 켠다
    pub fn has(&self, s: System) -> bool {
        s == System::Plus || s == System::Gs && self.gs3.is_some() || self.sets[index(s)].rom.is_some()
    }

    /// 그 기종의 ROM 파일이 USB 에 있는지
    pub fn has_file(&self, s: System) -> bool {
        self.sets[index(s)].rom.is_some()
    }

    /// IIgs 의 ROM 01·03 이 있는지
    pub fn gs_present(&self) -> [bool; 2] {
        [self.sets[index(System::Gs)].rom.is_some(), self.gs3.is_some()]
    }

    /// 고른 판의 IIgs ROM (없으면 있는 쪽), 그리고 글자 모드에 쓸 //e 문자 ROM (없으면 내장 글꼴)
    pub fn gs(&self, rom3: bool) -> Option<(&'static [u8], Option<&'static [u8; 4096]>)> {
        let chars = self.sets[index(System::Enhanced)].chars.and_then(|c| c.try_into().ok());
        let one = self.sets[index(System::Gs)].rom;
        Some((if rom3 { self.gs3.or(one) } else { one.or(self.gs3) }?, chars))
    }

    pub fn present(&self) -> [bool; machines::ALL.len()] {
        machines::ALL.map(|s| self.has(s))
    }

    /// 기종을 바꾸고 ROM 을 넣는다 (이어서 디스크를 넣고 `power_on`)
    pub fn apply(&self, s: System, apple: &mut Machine) {
        apple.set_system(s);
        let set = self.sets[index(s)];
        if let Some(rom) = set.rom {
            apple.load_rom(rom);
        }
        if let Some(chars) = set.chars {
            apple.load_char_rom(chars);
        }
        if let Some(disk) = self.disk {
            apple.load_disk_rom(disk);
        }
        if let Some(rom) = self.videx[0] {
            apple.load_videx_rom(rom);
        }
        if let Some(chars) = self.videx[1] {
            apple.load_videx_chars(chars);
        }
    }
}
