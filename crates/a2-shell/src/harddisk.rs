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
use a2_shell::newdisk;
use a2_shell::vprodos::{self, Volume};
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
    fn disk_patch_len(&self, drive: usize) -> Option<usize>;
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
            fn disk_patch_len(&self, drive: usize) -> Option<usize> {
                <$t>::disk_patch_len(self, drive)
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

/// 가상 하드의 이름은 `/` 로 끝난다 (FAT 의 파일 이름에는 `/` 가 없어 겹치지 않음)
pub fn is_virtual(name: &Name) -> bool {
    name.as_str().ends_with('/')
}

/// 가상 하드 폴더의 경로
fn folder(name: &Name) -> Path {
    Path::new(folders::VIRT, name.as_str().trim_end_matches('/'))
}

/// 가상 하드 한 대: 메모리의 볼륨 (한 번 잡으면 계속 씀)
struct Virt {
    vol: Volume<'static>,
    label: ([u8; 15], usize),
    /// 되돌려 쓰지 않은 것이 있으면 마지막으로 쓴 때
    wrote: Option<u64>,
    /// 지난번에 다 쓰지 못함: `wait` 화면 뒤에 다시
    unsaved: bool,
    wait: u32,
}

/// USB 를 [`vprodos::Host`] 로
struct Usb<'a> {
    files: &'a mut Files,
    st: &'a mut Storage,
}

impl vprodos::Host for Usb<'_> {
    fn list(&mut self, dir: &str, each: &mut dyn FnMut(&str, u64, bool)) -> bool {
        self.files.list_all(self.st, dir, |n, s, d| each(n, s, d)).is_ok()
    }
    fn read(&mut self, path: &str, buf: &mut [u8]) -> Option<usize> {
        self.files.read(self.st, path, buf).ok()
    }
    fn write(&mut self, path: &str, data: &[u8]) -> bool {
        self.files.write(self.st, path, data)
    }
    fn mkdir(&mut self, path: &str) -> bool {
        self.files.mkdirs(self.st, &[path])
    }
    fn remove(&mut self, path: &str) -> bool {
        self.files.remove(self.st, path)
    }
}

/// 이미지를 어디에 다는가. 둘 다 블록을 제자리에 읽고 쓴다
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Hard,
    /// //c+ 와 IIgs 의 3.5 드라이브
    Disk35,
}

/// 되돌려 쓰기에 실패한 뒤 다시 해 보기까지의 화면 수 (약 30초)
const RETRY_FRAMES: u32 = 1800;

pub struct HardDisks {
    kind: Kind,
    /// 쓰기에 실패함 (3.5 는 펌웨어가 모르므로 화면에 알린다)
    failed: bool,
    units: [Option<Unit>; UNITS],
    pub protect: [bool; UNITS],
    cache: &'static mut [u8],
    /// 미리 읽어 둔 것: (드라이브, 파일 안 자리, 길이)
    cached: Option<(usize, u64, usize)>,
    virt: [Option<Virt>; UNITS],
    /// 되돌려 쓴 결과에서 알릴 것
    said: Note,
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
        Some(Self { kind, failed: false, units: [None, None], protect: [false; UNITS], cache: hal::uefi::alloc_pages(t, CH, false)?, cached: None, virt: [None, None], said: "" })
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

    pub fn insert(&mut self, t: &BspToken, files: &mut Files, st: &mut Storage, apple: &mut dyn Drives, unit: usize, name: Name) -> Note {
        // X86MSX 처럼: 이미지 하드와 가상 하드는 함께 쓰지 않는다
        let virt = self.kind == Kind::Hard && is_virtual(&name);
        if self.units.iter().enumerate().any(|(u, x)| u != unit && x.as_ref().is_some_and(|x| is_virtual(&x.name) != virt)) {
            return if virt { "하드 이미지가 있어 가상 하드는 쓸 수 없습니다" } else { "가상 하드가 마운트돼 있어 하드 이미지는 쓸 수 없습니다" };
        }
        if self.units.iter().enumerate().any(|(u, x)| u != unit && x.as_ref().is_some_and(|x| x.name == name)) {
            return "다른 드라이브에 든 파일입니다";
        }
        if !self.flush(files, st, unit) {
            return "가상 하드를 USB 에 쓰지 못해 바꾸지 않았습니다";
        }
        if virt {
            return self.mount(t, files, st, apple, unit, name);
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

    /// 폴더를 가상 하드로
    fn mount(&mut self, t: &BspToken, files: &mut Files, st: &mut Storage, apple: &mut dyn Drives, unit: usize, name: Name) -> Note {
        const NO_MEMORY: Note = "가상 하드를 만들 메모리가 모자랍니다";
        if self.virt[unit].is_none() {
            let get = |n| hal::uefi::alloc_pages(t, n, false);
            let (Some(img), Some(rec), Some(scratch)) = (get(vprodos::IMAGE), get(vprodos::RECORDS), get(vprodos::SCRATCH)) else { return NO_MEMORY };
            self.virt[unit] = Some(Virt { vol: Volume::new(img, rec, scratch), label: ([0; 15], 0), wrote: None, unsaved: false, wait: 0 });
        }
        let Some(v) = self.virt[unit].as_mut() else { return NO_MEMORY };
        let dir = folder(&name);
        if files.list_all(st, dir.as_str(), |_, _, _| {}).is_err() {
            return "가상 하드 폴더가 없습니다";
        }
        // 다시 만들 것이므로 이 칸에 있던 것은 먼저 뺀다
        apple.eject_hdd(unit);
        self.units[unit] = None;
        self.cached = None;
        (v.wrote, v.unsaved) = (None, false);
        let label = name.as_str().trim_end_matches('/');
        if let Err(why) = v.vol.build(&mut Usb { files, st }, dir.as_str(), label) {
            return why;
        }
        v.label = v.vol.name();
        if !apple.insert_hdd(unit, vprodos::BLOCKS as u32, self.protect[unit]) {
            return "이 기종에는 하드 디스크를 넣을 수 없습니다";
        }
        self.units[unit] = Some(Unit { name, at: Layout { offset: 0, blocks: vprodos::BLOCKS as u32, locked: false } });
        crate::diag_note(format_args!("vhd: unit {} = {}", unit + 1, dir.as_str()));
        ""
    }

    /// 가상 하드에 쓴 것을 폴더에 되돌린다. 다 쓰지 못했으면 `false` (남은 것은 다음에 다시)
    pub fn flush(&mut self, files: &mut Files, st: &mut Storage, unit: usize) -> bool {
        let (Some(x), Some(v)) = (&self.units[unit], self.virt[unit].as_mut()) else { return true };
        if !is_virtual(&x.name) || (v.wrote.take().is_none() && !v.unsaved) {
            return true;
        }
        let dir = folder(&x.name);
        let r = v.vol.sync(&mut Usb { files, st }, dir.as_str(), v.label);
        crate::diag_note(format_args!("vhd: unit {} written {} removed {} failed {} kept {}", unit + 1, r.written, r.removed, r.failed, r.kept));
        (v.unsaved, v.wait) = (r.failed, RETRY_FRAMES);
        if r.failed {
            self.said = "가상 하드를 USB 에 다 쓰지 못했습니다";
        } else if r.kept {
            self.said = "볼륨이 새로 포맷되었거나 비어, 폴더의 파일은 지우지 않았습니다";
        }
        !r.failed
    }

    pub fn flush_all(&mut self, files: &mut Files, st: &mut Storage) -> bool {
        (0..UNITS).fold(true, |ok, u| self.flush(files, st, u) & ok)
    }

    /// 쌓인 알림을 버린다 (부른 쪽이 따로 알릴 때)
    pub fn hush(&mut self) {
        self.said = "";
    }

    /// 화면마다: 2초 동안 더 쓰지 않았으면 되돌려 쓰고, 실패한 것은 잠시 뒤 다시. 알릴 것이 있으면 돌려줌
    pub fn step(&mut self, files: &mut Files, st: &mut Storage, idle: u64) -> Note {
        let now = hal::time::tsc();
        for u in 0..UNITS {
            let Some(v) = self.virt[u].as_mut() else { continue };
            v.wait = v.wait.saturating_sub(1);
            let due = v.wrote.map_or(v.unsaved && v.wait == 0, |w| now.saturating_sub(w) > idle);
            if due {
                self.flush(files, st, u);
            }
        }
        core::mem::take(&mut self.said)
    }

    /// 지금 가상 하드 내용의 지문 (가상 하드가 아니면 0)
    fn fingerprint(&self, unit: usize) -> u64 {
        match (&self.units[unit], &self.virt[unit]) {
            (Some(x), Some(v)) if is_virtual(&x.name) => v.vol.fingerprint(),
            _ => 0,
        }
    }

    /// 상태 저장 때: 가상 하드의 지문을 상태 파일 곁에 적는다
    pub fn save_marks(&self, files: &mut Files, st: &mut Storage, state: &str) {
        let marks = [0, 1].map(|u| self.fingerprint(u));
        if marks != [0; UNITS] {
            let mut data = [0u8; 8 * UNITS];
            for (to, m) in data.as_chunks_mut::<8>().0.iter_mut().zip(marks) {
                *to = m.to_le_bytes();
            }
            let mut p = crate::Line::new();
            let _ = core::fmt::Write::write_fmt(&mut p, format_args!("{state}.VHD"));
            if !files.write(st, p.as_str(), &data) {
                crate::diag_note(format_args!("vhd: {} not written", p.as_str()));
            }
        }
    }

    /// 상태를 불러온 뒤: 가상 하드가 저장할 때와 다르면 (Apple 이 기억하는 배치와 어긋나 파일이 깨질 수 있으므로) 쓰기 금지. 모두 같으면 `true`
    pub fn check_marks(&mut self, files: &mut Files, st: &mut Storage, apple: &mut dyn Drives, state: &str) -> bool {
        let now = [0, 1].map(|u| self.fingerprint(u));
        if now == [0; UNITS] {
            return true;
        }
        let mut data = [0u8; 8 * UNITS];
        let mut p = crate::Line::new();
        let _ = core::fmt::Write::write_fmt(&mut p, format_args!("{state}.VHD"));
        let read = files.read(st, p.as_str(), &mut data) == Ok(data.len());
        let mut same = true;
        for (u, (now, was)) in now.into_iter().zip(data.as_chunks::<8>().0).enumerate() {
            if now != 0 && !(read && u64::from_le_bytes(*was) == now) {
                apple.set_hdd_protect(u, true);
                same = false;
            }
        }
        same
    }

    pub fn eject(&mut self, apple: &mut dyn Drives, unit: usize) {
        match self.kind {
            Kind::Hard => apple.eject_hdd(unit),
            Kind::Disk35 => apple.eject_35(unit),
        }
        self.units[unit] = None;
        self.cached = None;
    }

    /// `HARDDISK` 에 빈 10 MB 이미지를 만든다. 있는 파일은 덮어쓰지 않는다. 만든 이름을 돌려준다
    pub fn create_image(files: &mut Files, st: &mut Storage) -> Result<Name, Note> {
        use core::fmt::Write as _;
        const FAIL: Note = "새 하드를 만들지 못했습니다";
        if !files.mkdirs(st, a2_shell::folders::chain(a2_shell::folders::HARD)) {
            return Err(FAIL);
        }
        for k in 1..100 {
            let mut stem = crate::Line::new();
            let _ = if k == 1 { write!(stem, "NEWHARD") } else { write!(stem, "NEWHARD{k}") };
            let mut file = crate::Line::new();
            let _ = write!(file, "{}.HDV", stem.as_str());
            let name = Name::new(file.as_str()).ok_or(FAIL)?;
            let at = path(&name);
            if files.size(st, at.as_str()) != Err(io_svc::status::NOT_FOUND) {
                continue;
            }
            let mut head = [0u8; 16 * 1024];
            if !newdisk::hard_head(stem.as_str(), &mut head) || !files.write_sparse(st, at.as_str(), &head, newdisk::HARD_BLOCKS as u64 * 512) {
                return Err("새 하드를 만들지 못했습니다 (USB 빈 곳을 보세요)");
            }
            crate::diag_note(format_args!("hdd: made {}", name.as_str()));
            return Ok(name);
        }
        Err(FAIL)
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
    pub fn restore(&mut self, t: &BspToken, files: &mut Files, st: &mut Storage, apple: &mut dyn Drives, cfg: &Config) -> bool {
        let names = if self.kind == Kind::Hard { cfg.hdd } else { cfg.d35 };
        self.protect = if self.kind == Kind::Hard { cfg.hdd_protect } else { cfg.d35_protect };
        let mut all = true;
        for (u, name) in names.iter().enumerate() {
            if let Some(name) = name.filter(|_| cfg.remember)
                && !self.insert(t, files, st, apple, u, name).is_empty()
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
        if is_virtual(&x.name) {
            let Some(v) = &self.virt[unit] else { return false };
            let Some(from) = v.vol.img.get(block as usize * 512..).and_then(|d| d.get(..512)) else { return false };
            data.copy_from_slice(from);
            return true;
        }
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
        if is_virtual(&x.name) {
            let Some(v) = self.virt[unit].as_mut() else { return false };
            let Some(to) = v.vol.img.get_mut(block as usize * 512..).and_then(|d| d.get_mut(..512)) else { return false };
            to.copy_from_slice(data);
            v.wrote = Some(hal::time::tsc());
            return true;
        }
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
