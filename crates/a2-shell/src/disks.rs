// made in Kim.T.W. 수정일 : 2026-12-29
//! 디스크 파일 — USB 의 `DISKS` 폴더에서 읽고, 바뀐 내용을 원래 형식으로 되돌려 쓴다.

use crate::files::Files;
use crate::harddisk::Drives;
use a2_shell::folders;
use a2_shell::config::Config;
use a2_core::nib::DSK_SIZE;
use a2_core::woz::WOZ_MAX;
use core::cmp::Ordering;
use a2_shell::disklist::{self, List, Name, Path};
use a2_shell::disktype;
use a2_shell::newdisk::{self, Kind};
use hal::BspToken;
use io_boot::Storage;


/// `DISKS` 안의 파일 경로
pub fn path(name: &Name) -> Path {
    Path::new(folders::disk(), name.as_str())
}

pub struct Disks {
    /// 고르기 창의 목록 (상태 파일 또는 붙여넣을 글)
    pub list: List,
    /// 드라이브에 든 파일 이름
    pub names: [Option<Name>; 4],
    pub protect: [bool; 4],
    /// 모터가 마지막으로 돈 프레임
    last_active: [u32; 4],
    /// 저장에 실패했으면 드라이브를 다시 쓸 때까지 다시 하지 않음
    failed: [bool; 4],
    image: &'static mut [u8],
}

/// 사용자에게 알릴 말
pub type Note = &'static str;

impl Disks {
    pub fn new(t: &BspToken) -> Option<Self> {
        let image = hal::uefi::alloc_pages(t, WOZ_MAX, false)?;
        Some(Self { list: List::new(), names: [None; 4], protect: [false; 4], last_active: [0; 4], failed: [false; 4], image })
    }

    /// 파일을 드라이브에 넣는다. 먼저 있던 디스크의 바뀐 내용은 저장한다
    pub fn insert(&mut self, files: &mut Files, st: &mut Storage, apple: &mut dyn Drives, drive: usize, name: Name) -> Note {
        // 같은 파일이 두 드라이브에 들면 저장할 때 서로 덮어쓴다
        if self.names.iter().enumerate().any(|(d, n)| d != drive && n.is_some_and(|n| n.as_str().eq_ignore_ascii_case(name.as_str()))) {
            return "다른 드라이브에 든 파일입니다";
        }
        if apple.disk_dirty(drive) && !self.save(files, st, apple, drive) {
            return "저장하지 못한 내용이 있어 바꾸지 않았습니다";
        }
        let inner = disklist::gz_inner(name.as_str());
        let n = if inner.is_some() {
            // 뒤쪽 절반에 읽어 앞쪽 절반에 푼다
            let (out, packed) = self.image.split_at_mut(WOZ_MAX / 2);
            let Ok(n) = files.read(st, path(&name).as_str(), packed) else { return "디스크 읽기 실패" };
            let Ok(n) = a2_shell::gunzip::gunzip(&packed[..n], out) else { return "압축을 풀지 못했습니다" };
            n
        } else {
            let Ok(n) = files.read(st, path(&name).as_str(), self.image) else { return "디스크 읽기 실패" };
            n
        };
        let shown = inner.unwrap_or(name.as_str());
        // 이름의 순서와 속의 순서가 다른 파일은 속을 따른다 (모르는 디스크는 이름대로)
        let order = match disktype::identify(shown, &self.image[..n]) {
            (disktype::Kind::Unknown, _) => disklist::order_of(name.as_str()),
            (_, order) => order,
        };
        if !apple.insert_disk(drive, &self.image[..n], order, self.protect[drive] || inner.is_some()) {
            return "모르는 형식이나 크기의 디스크";
        }
        self.names[drive] = Some(name);
        self.failed[drive] = false;
        crate::diag_note(format_args!("disk: drive {} = {}", drive + 1, name.as_str()));
        ""
    }

    /// 새 디스크 이미지를 만들어 `DISKS` 에 쓴다. 같은 이름이 있으면 쓰지 않는다. 만든 파일 이름을 돌려준다
    pub fn create(&mut self, files: &mut Files, st: &mut Storage, kind: Kind, stem: &str) -> Result<Name, Note> {
        use core::fmt::Write;
        let mut file = crate::Line::new();
        let _ = write!(file, "{stem}{}", kind.ext());
        let Some(name) = Name::new(file.as_str()) else { return Err("이름이 너무 깁니다") };
        if !files.mkdirs(st, folders::chain(folders::disk())) {
            return Err("USB 에 쓸 수 없습니다");
        }
        let mut exists = false;
        if files.list(st, folders::disk(), |n, _| exists |= n.eq_ignore_ascii_case(file.as_str())).is_err() {
            return Err("디스크 폴더를 읽지 못했습니다");
        }
        if exists {
            return Err("같은 이름의 파일이 이미 있습니다");
        }
        let img = &mut self.image[..DSK_SIZE];
        if !newdisk::make(kind, stem, img) || !files.write(st, path(&name).as_str(), img) {
            return Err("USB 에 쓸 수 없습니다");
        }
        crate::diag_note(format_args!("disk: made {}", name.as_str()));
        Ok(name)
    }

    /// 같은 폴더의 다음 파일 (끝이면 처음)
    pub fn next(&mut self, files: &mut Files, st: &mut Storage, apple: &mut dyn Drives, drive: usize) -> Note {
        let now = self.names[drive];
        let folder = now.as_ref().map_or("", Name::folder);
        // 이름 차례로 가장 앞의 것과, 지금 것 바로 뒤의 것
        let (mut first, mut after) = (None::<Name>, None::<Name>);
        let sooner = |a: &Name, b: Option<Name>| b.is_none_or(|b| disklist::order(a.leaf(), b.leaf()) == Ordering::Less);
        let _ = files.list(st, Path::new(folders::disk(), folder).as_str(), |name, size| {
            if disklist::usable(name, size)
                && let Some(n) = Name::join(folder, name)
            {
                if sooner(&n, first) {
                    first = Some(n);
                }
                if now.is_some_and(|now| disklist::order(n.leaf(), now.leaf()) == Ordering::Greater) && sooner(&n, after) {
                    after = Some(n);
                }
            }
        });
        match after.or(first) {
            Some(name) => self.insert(files, st, apple, drive, name),
            None => "이 폴더에 디스크 이미지가 없습니다",
        }
    }

    /// 드라이브 1·2 의 디스크를 서로 바꾼다 (쓰기 금지 설정은 드라이브에 남는다)
    pub fn swap(&mut self, files: &mut Files, st: &mut Storage, apple: &mut dyn Drives) -> Note {
        let (a, b) = (self.names[0], self.names[1]);
        if a.is_none() && b.is_none() {
            return "바꿀 디스크가 없습니다";
        }
        for d in 0..2 {
            let said = self.eject(files, Some(st), apple, d);
            if !said.is_empty() {
                return said;
            }
        }
        for (d, name) in [(0, b), (1, a)] {
            if let Some(name) = name {
                let said = self.insert(files, st, apple, d, name);
                if !said.is_empty() {
                    return said;
                }
            }
        }
        "드라이브 1·2 의 디스크를 맞바꿨습니다"
    }

    /// 압축한 디스크는 늘 쓰기 금지
    pub fn locked(&self, drive: usize) -> bool {
        self.names[drive].is_some_and(|n| disklist::gz_inner(n.as_str()).is_some())
    }

    /// 바뀐 내용을 파일에 쓴다. 성공(또는 쓸 것 없음)이면 `true`
    pub fn save(&mut self, files: &mut Files, st: &mut Storage, apple: &mut dyn Drives, drive: usize) -> bool {
        let Some(name) = self.names[drive] else { return true };
        if !apple.disk_dirty(drive) {
            return true;
        }
        // 압축 파일을 풀린 내용으로 덮어쓰지 않는다
        if self.locked(drive) {
            return false;
        }
        // `.woz` 는 원래 파일을 다시 읽어 트랙만 바꾼다
        let base = apple.disk_patch_len(drive).is_none_or(|len| files.read(st, path(&name).as_str(), self.image).is_ok_and(|n| n == len));
        let ok = base && apple.disk_image(drive, self.image).is_some_and(|n| files.write(st, path(&name).as_str(), &self.image[..n]));
        if ok {
            apple.disk_saved(drive);
        }
        self.failed[drive] = !ok;
        crate::diag_note(format_args!("disk: save {} {}", name.as_str(), if ok { "OK" } else { "FAILED" }));
        ok
    }

    pub fn eject(&mut self, files: &mut Files, st: Option<&mut Storage>, apple: &mut dyn Drives, drive: usize) -> Note {
        if apple.disk_dirty(drive) && !st.is_some_and(|st| self.save(files, st, apple, drive)) {
            return "저장하지 못한 내용이 있어 꺼내지 않았습니다";
        }
        apple.eject_disk(drive);
        self.names[drive] = None;
        ""
    }

    /// 두 드라이브를 저장 (끄기 전, 상태 저장·불러오기 전)
    /// 설정의 쓰기 금지와 (기억하기가 켜져 있으면) 디스크를 다시 넣는다. 못 넣은 것이 있으면 `false`
    pub fn restore(&mut self, files: &mut Files, st: &mut Storage, apple: &mut dyn Drives, cfg: &Config) -> bool {
        self.protect = cfg.protect;
        let mut all = true;
        for d in 0..4 {
            apple.set_write_protect(d, cfg.protect[d]);
            if let Some(name) = cfg.disk[d].filter(|_| cfg.remember)
                && !self.insert(files, st, apple, d, name).is_empty()
            {
                crate::diag_note(format_args!("config: drive {} disk not inserted: {}", d + 1, name.as_str()));
                all = false;
            }
        }
        all
    }

    pub fn save_all(&mut self, files: &mut Files, st: &mut Storage, apple: &mut dyn Drives) -> bool {
        // 하나가 실패해도 나머지는 저장한다
        (0..4).fold(true, |ok, d| self.save(files, st, apple, d) & ok)
    }

    /// 프레임마다: 바뀐 디스크의 드라이브가 2 초 동안 안 돌면 저장
    pub fn autosave(&mut self, files: &mut Files, st: &mut Storage, apple: &mut dyn Drives, frame: u32) -> Note {
        let active = apple.disk_active();
        for d in 0..4 {
            if active & (1 << d) != 0 {
                (self.last_active[d], self.failed[d]) = (frame, false);
            } else if apple.disk_dirty(d) && !self.failed[d] && frame.wrapping_sub(self.last_active[d]) > 120 && !self.save(files, st, apple, d) {
                return "디스크 저장 실패";
            }
        }
        ""
    }
}
