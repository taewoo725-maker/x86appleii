// made in Kim.T.W. 수정일 : 2026-12-27
//! 하드 디스크 — USB 의 `HARDDISK` 폴더의 이미지를 통째로 올리지 않고 블록씩 읽고 제자리에 덮어쓴다.
//! 읽기는 64 KiB 씩 미리 읽어 둔다. 쓰기는 바로 USB 에 (끝날 때 따로 저장할 것이 없음).

use crate::disks::Note;
use crate::files::Files;
use a2_core::hdd::{BlockIo, UNITS};
use a2_core::iigs::Iigs;
use a2_core::machine::Machine;
use a2_core::nib::Order;
use a2_core::sony;
use a2_shell::config::Config;
use a2_shell::disklist::{List, Name, Path};
use a2_shell::folders;
use a2_shell::hdimage::{self, Layout};
use hal::BspToken;
use io_boot::{CH, Storage};

/// 디스크를 다는 기계 (8비트 Apple II 와 IIgs): 블록 디스크와 5.25·3.5 드라이브
pub trait Drives {
    fn insert_hdd(&mut self, unit: usize, blocks: u32, protect: bool) -> bool;
    fn eject_hdd(&mut self, unit: usize);
    fn set_hdd_protect(&mut self, unit: usize, protect: bool);
    fn insert_disk(&mut self, drive: usize, image: &[u8], order: Order, protect: bool) -> bool;
    fn eject_disk(&mut self, drive: usize);
    fn set_write_protect(&mut self, drive: usize, protect: bool);
    fn disk_dirty(&self, drive: usize) -> bool;
    fn disk_image(&self, drive: usize, out: &mut [u8]) -> Option<usize>;
    fn disk_saved(&mut self, drive: usize);
    fn disk_active(&self) -> u8;
    fn insert_35(&mut self, drive: usize, blocks: u32, protect: bool) -> bool;
    fn eject_35(&mut self, drive: usize);
    fn protect_35(&mut self, drive: usize, protect: bool);
    fn flush_35(&mut self, io: &mut dyn BlockIo) -> bool;
    fn take_ejected_35(&mut self, drive: usize) -> bool;
}

macro_rules! drives {
    ($t:ty) => {
        impl Drives for $t {
            fn insert_hdd(&mut self, unit: usize, blocks: u32, protect: bool) -> bool {
                <$t>::insert_hdd(self, unit, blocks, protect)
            }
            fn eject_hdd(&mut self, unit: usize) {
                <$t>::eject_hdd(self, unit)
            }
            fn set_hdd_protect(&mut self, unit: usize, protect: bool) {
                <$t>::set_hdd_protect(self, unit, protect)
            }
            fn insert_disk(&mut self, drive: usize, image: &[u8], order: Order, protect: bool) -> bool {
                <$t>::insert_disk(self, drive, image, order, protect)
            }
            fn eject_disk(&mut self, drive: usize) {
                <$t>::eject_disk(self, drive)
            }
            fn set_write_protect(&mut self, drive: usize, protect: bool) {
                <$t>::set_write_protect(self, drive, protect)
            }
            fn disk_dirty(&self, drive: usize) -> bool {
                <$t>::disk_dirty(self, drive)
            }
            fn disk_image(&self, drive: usize, out: &mut [u8]) -> Option<usize> {
                <$t>::disk_image(self, drive, out)
            }
            fn disk_saved(&mut self, drive: usize) {
                <$t>::disk_saved(self, drive)
            }
            fn disk_active(&self) -> u8 {
                <$t>::disk_active(self)
            }
            fn insert_35(&mut self, drive: usize, blocks: u32, protect: bool) -> bool {
                <$t>::insert_35(self, drive, blocks, protect)
            }
            fn eject_35(&mut self, drive: usize) {
                <$t>::eject_35(self, drive)
            }
            fn protect_35(&mut self, drive: usize, protect: bool) {
                <$t>::protect_35(self, drive, protect)
            }
            fn flush_35(&mut self, io: &mut dyn BlockIo) -> bool {
                <$t>::flush_35(self, io)
            }
            fn take_ejected_35(&mut self, drive: usize) -> bool {
                <$t>::take_ejected_35(self, drive)
            }
        }
    };
}
drives!(Machine);
drives!(Iigs<'_>);

struct Unit {
    name: Name,
    at: Layout,
}

/// 이미지를 어디에 다는가. 둘 다 블록을 제자리에 읽고 쓴다
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Hard,
    /// //c+ 와 IIgs 의 3.5 드라이브
    Disk35,
}

pub struct HardDisks {
    kind: Kind,
    /// 쓰기에 실패함 (3.5 는 펌웨어가 모르므로 화면에 알린다)
    failed: bool,
    units: [Option<Unit>; UNITS],
    pub protect: [bool; UNITS],
    cache: &'static mut [u8],
    /// 미리 읽어 둔 것: (드라이브, 파일 안 자리, 길이)
    cached: Option<(usize, u64, usize)>,
}

pub fn path(name: &Name) -> Path {
    Path::new(folders::hard(), name.as_str())
}
impl Kind {
    fn tag(self) -> &'static str {
        if self == Self::Hard { "hdd" } else { "disk35" }
    }

    fn dir(self) -> &'static str {
        if self == Self::Hard { folders::hard() } else { folders::disk() }
    }

    fn path(self, name: &Name) -> Path {
        Path::new(self.dir(), name.as_str())
    }

    /// 이미지 목록을 `list` 에
    pub fn scan(self, files: &mut Files, st: &mut Storage, list: &mut List) {
        list.clear();
        let usable = if self == Self::Hard { hdimage::usable } else { hdimage::usable_35 };
        // 폴더가 없으면 빈 목록
        let _ = files.list(st, self.dir(), |name, size| {
            if usable(name, size)
                && let Some(n) = Name::new(name)
            {
                list.add(n);
            }
        });
    }
}

impl HardDisks {
    pub fn new(t: &BspToken, kind: Kind) -> Option<Self> {
        Some(Self { kind, failed: false, units: [None, None], protect: [false; UNITS], cache: hal::uefi::alloc_pages(t, CH, false)?, cached: None })
    }

    pub fn names(&self) -> [Option<Name>; UNITS] {
        [0, 1].map(|u| self.units[u].as_ref().map(|x| x.name))
    }

    /// 쓰기에 실패했으면 한 번만 `true`
    pub fn take_failed(&mut self) -> bool {
        core::mem::take(&mut self.failed)
    }

    /// 펌웨어가 꺼낸 3.5 디스크의 파일을 놓는다
    pub fn follow_eject(&mut self, apple: &mut dyn Drives) {
        for u in 0..UNITS {
            if apple.take_ejected_35(u) {
                self.units[u] = None;
                self.cached = None;
            }
        }
    }

    pub fn insert(&mut self, files: &mut Files, st: &mut Storage, apple: &mut dyn Drives, unit: usize, name: Name) -> Note {
        if self.units.iter().enumerate().any(|(u, x)| u != unit && x.as_ref().is_some_and(|x| x.name == name)) {
            return "다른 드라이브에 든 파일입니다";
        }
        let size = match files.size(st, self.kind.path(&name).as_str()) {
            Ok(s) => s,
            Err(io_svc::status::NOT_FOUND) => return "이미지 파일이 없습니다",
            Err(_) => return "이미지를 읽지 못했습니다",
        };
        let mut head = [0u8; 64];
        if files.read_at(st, self.kind.path(&name).as_str(), 0, &mut head).is_err() {
            return "이미지를 읽지 못했습니다";
        }
        let at = match if self.kind == Kind::Hard { hdimage::layout(&head, size) } else { hdimage::layout_35(&head, size) } {
            Ok(at) => at,
            Err(why) => return why,
        };
        self.cached = None;
        let protect = self.protect[unit] || at.locked;
        match self.kind {
            Kind::Hard if !apple.insert_hdd(unit, at.blocks, protect) => return "이 기종에는 하드 디스크를 넣을 수 없습니다",
            Kind::Disk35 if !apple.insert_35(unit, at.blocks, protect) => return "이 기종의 3.5 드라이브는 800 KB 디스크만 읽습니다",
            _ => {}
        }
        self.units[unit] = Some(Unit { name, at });
        crate::diag_note(format_args!("{}: unit {} = {} ({} blocks)", self.kind.tag(), unit + 1, name.as_str(), at.blocks));
        ""
    }

    pub fn eject(&mut self, apple: &mut dyn Drives, unit: usize) {
        match self.kind {
            Kind::Hard => apple.eject_hdd(unit),
            Kind::Disk35 => apple.eject_35(unit),
        }
        self.units[unit] = None;
        self.cached = None;
    }

    pub fn set_protect(&mut self, apple: &mut dyn Drives, unit: usize, protect: bool) {
        self.protect[unit] = protect;
        let locked = self.units[unit].as_ref().is_some_and(|x| x.at.locked);
        match self.kind {
            Kind::Hard => apple.set_hdd_protect(unit, protect || locked),
            Kind::Disk35 => apple.protect_35(unit, protect || locked),
        }
    }

    /// 설정의 쓰기 금지와 (기억하기가 켜져 있으면) 이미지를 다시 넣는다. 못 넣은 것이 있으면 `false`
    pub fn restore(&mut self, files: &mut Files, st: &mut Storage, apple: &mut dyn Drives, cfg: &Config) -> bool {
        let names = if self.kind == Kind::Hard { cfg.hdd } else { cfg.d35 };
        self.protect = if self.kind == Kind::Hard { cfg.hdd_protect } else { cfg.d35_protect };
        let mut all = true;
        for (u, name) in names.iter().enumerate() {
            if let Some(name) = name.filter(|_| cfg.remember)
                && !self.insert(files, st, apple, u, name).is_empty()
            {
                crate::diag_note(format_args!("config: {} {} not inserted: {}", self.kind.tag(), u + 1, name.as_str()));
                all = false;
            }
        }
        all
    }
}

/// 코어가 블록을 읽고 쓰는 길 (넘겨받은 USB 가 없으면 모두 실패)
pub struct Io<'a> {
    pub hd: &'a mut HardDisks,
    pub d35: &'a mut HardDisks,
    pub files: &'a mut Files,
    pub st: Option<&'a mut Storage>,
}

impl BlockIo for Io<'_> {
    fn read(&mut self, unit: usize, block: u32, data: &mut [u8; 512]) -> bool {
        match unit.checked_sub(sony::UNIT) {
            Some(d) => self.d35.read(self.files, self.st.as_deref_mut(), d, block, data),
            None => self.hd.read(self.files, self.st.as_deref_mut(), unit, block, data),
        }
    }

    fn write(&mut self, unit: usize, block: u32, data: &[u8; 512]) -> bool {
        match unit.checked_sub(sony::UNIT) {
            Some(d) => self.d35.write(self.files, self.st.as_deref_mut(), d, block, data),
            None => self.hd.write(self.files, self.st.as_deref_mut(), unit, block, data),
        }
    }
}

impl HardDisks {
    fn read(&mut self, files: &mut Files, st: Option<&mut Storage>, unit: usize, block: u32, data: &mut [u8; 512]) -> bool {
        let Some(x) = &self.units[unit] else { return false };
        let at = x.at.offset + u64::from(block) * 512;
        let hit = self.cached.is_some_and(|(u, from, len)| u == unit && at >= from && at + 512 <= from + len as u64);
        if !hit {
            let Some(st) = st else { return false };
            self.cached = None;
            let Ok(n) = files.read_at(st, self.kind.path(&x.name).as_str(), at, self.cache) else { return false };
            if n < 512 {
                return false;
            }
            self.cached = Some((unit, at, n));
        }
        let from = self.cached.map_or(0, |(_, from, _)| (at - from) as usize);
        data.copy_from_slice(&self.cache[from..from + 512]);
        true
    }

    fn write(&mut self, files: &mut Files, st: Option<&mut Storage>, unit: usize, block: u32, data: &[u8; 512]) -> bool {
        let Some(x) = &self.units[unit] else { return false };
        let at = x.at.offset + u64::from(block) * 512;
        let Some(st) = st else { return false };
        let ok = files.write_at(st, self.kind.path(&x.name).as_str(), at, data);
        // 읽어 둔 것과 겹치면 맞춰 두고, 실패했으면 버림
        if let Some((u, from, len)) = self.cached
            && u == unit
            && at + 512 > from
            && at < from + len as u64
        {
            if ok && at >= from && at + 512 <= from + len as u64 {
                self.cache[(at - from) as usize..][..512].copy_from_slice(data);
            } else {
                self.cached = None;
            }
        }
        if !ok {
            self.failed = true;
            crate::diag_note(format_args!("{}: write failed, unit {} block {block}", self.kind.tag(), unit + 1));
        }
        ok
    }
}
