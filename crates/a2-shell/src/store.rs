// made in Kim.T.W. 수정일 : 2026-12-29
//! 설정 파일과 상태 파일을 USB 에 쓰고 읽는다. 형식은 라이브러리의 `config`·`statefile`.

use crate::disks::{Disks, Note};
use crate::files::Files;
use crate::harddisk::HardDisks;
use a2_core::machine::{Machine, System};
use a2_core::slots::{Card, Slots};
use a2_core::state::StateError;
use a2_shell::config::{self, Config};
use a2_shell::disklist::Name;
use a2_shell::gsnv;
use a2_shell::machines;
use a2_shell::png;
use a2_shell::recent::{self, Recent};
use a2_shell::screen::Monitor;
use a2_shell::statefile::{self, Head};
use a2_shell::tapelist;
use core::fmt::Write;
use hal::BspToken;
use io_boot::Storage;
use io_svc::status;

/// 설정이 바뀐 뒤 이만큼(프레임) 그대로면 쓴다
const SETTLE: u32 = 120;

/// 이름 붙인 내 구성이 있는 폴더
pub const SET_DIR: &str = "Storage Device/MYSET";

fn set_path(name: &str) -> a2_shell::disklist::Path {
    let mut file = crate::Line::new();
    let _ = write!(file, "{name}.ini");
    a2_shell::disklist::Path::new(SET_DIR, file.as_str())
}

pub struct Store {
    state: &'static mut [u8],
    old: &'static mut [u8],
    new: &'static mut [u8],
    /// 파일에 있는 설정
    saved: Config,
    /// 아직 안 쓴 설정과 그것을 처음 본 프레임
    pending: Option<(Config, u32)>,
    /// 최근 파일 목록과, 안 쓴 것이 바뀐 프레임
    pub recent: Recent,
    recent_at: Option<u32>,
}

/// 상태 파일의 이름: 빠른 저장이면 `QUICK.STA`, 아니면 `dir` 에서 다음 번호. 폴더를 못 읽으면 `None`
pub fn state_name(files: &mut Files, st: &mut Storage, dir: &str, fixed: Option<&str>) -> Option<crate::Line> {
    let mut name = crate::Line::new();
    if let Some(fixed) = fixed {
        let _ = name.write_str(fixed);
    } else {
        let mut next = 1;
        if files.list(st, dir, |n, _| next = next.max(statefile::next_number(core::iter::once(n)))).is_err() || next > 9999 {
            return None;
        }
        let _ = write!(name, "STATE{next:04}.STA");
    }
    Some(name)
}

impl Store {
    pub fn new(t: &BspToken) -> Option<Self> {
        Some(Self {
            state: hal::uefi::alloc_pages(t, (statefile::SIZE + 1).max(png::SIZE), false)?,
            old: hal::uefi::alloc_pages(t, config::MAX, false)?,
            new: hal::uefi::alloc_pages(t, config::MAX, false)?,
            saved: Config::default(),
            pending: None,
            recent: Recent::new(),
            recent_at: None,
        })
    }

    pub fn load_recent(&mut self, files: &mut Files, st: &mut Storage) {
        if let Ok(n) = files.read(st, recent::PATH, self.old) {
            self.recent.parse(&self.old[..n]);
        }
    }

    /// 방금 넣은 파일을 적는다 (자리 0~3 = 드라이브 1·2, 하드 1·2)
    pub fn used(&mut self, place: usize, name: Name, frame: u32) {
        if self.recent.add(place, name) {
            self.recent_at = Some(frame);
        }
    }

    /// 넣지 못한 최근 파일을 뺀다
    pub fn gone(&mut self, place: usize, name: Name, frame: u32) {
        self.recent.remove(place, name);
        self.recent_at = Some(frame);
    }

    /// 바뀐 최근 파일 목록을 쓴다. `frame` 이 있으면 잠시 그대로일 때만. 실패해도 되풀이하지 않는다
    pub fn save_recent(&mut self, files: &mut Files, st: &mut Storage, frame: Option<u32>) -> Note {
        let Some(at) = self.recent_at else { return "" };
        if frame.is_some_and(|f| f.wrapping_sub(at) < SETTLE) {
            return "";
        }
        self.recent_at = None;
        let n = self.recent.write(self.new);
        let ok = files.mkdirs(st, &["SystemROMS", "SystemROMS/Common"]) && files.write(st, recent::PATH, &self.new[..n]);
        crate::diag_note(format_args!("recent: save {}", if ok { "OK" } else { "FAILED" }));
        if ok { "" } else { "최근 파일 목록 저장 실패" }
    }

    /// 예전 `INI` 폴더의 파일을 `SystemROMS` 의 기종 폴더로 (켤 때 한 번). 새 파일이 이미 있으면 손대지 않고, 예전 파일은 남는다
    pub fn migrate(&mut self, files: &mut Files, st: &mut Storage) {
        let mut moved = 0;
        for system in machines::ALL {
            let m = machines::info(system);
            let mut old = crate::Line::new();
            let _ = write!(old, "{}/settings.ini", m.old_dir);
            moved += self.copy_once(files, st, m.ini_dir, old.as_str(), m.settings);
        }
        moved += self.copy_once(files, st, "SystemROMS/Common", recent::OLD_PATH, recent::PATH);
        moved += self.copy_once(files, st, "SystemROMS/Common", tapelist::OLD_PATH, tapelist::PATH);
        moved += self.copy_once(files, st, gsnv::DIRS[1], gsnv::OLD_PATH, gsnv::PATH);
        if moved != 0 {
            crate::diag_note(format_args!("config: {moved} files moved from INI to SystemROMS"));
        }
    }

    fn copy_once(&mut self, files: &mut Files, st: &mut Storage, dir: &str, old: &str, new: &str) -> u32 {
        if files.read(st, new, self.state) != Err(status::NOT_FOUND) {
            return 0;
        }
        let Ok(n) = files.read(st, old, self.state) else { return 0 };
        u32::from(files.mkdirs(st, &["SystemROMS", dir]) && files.write(st, new, &self.state[..n]))
    }

    /// 공통 설정, 그다음 그 기종의 설정 (없는 파일은 처음 값). ROM 이 없는 기종이면 ][+
    pub fn load_config(&mut self, files: &mut Files, st: &mut Storage, has: impl Fn(System) -> bool) -> Config {
        let mut c = Config::default();
        self.parse_file(files, st, config::COMMON_PATH, &mut c);
        if !has(c.system) {
            crate::diag_note(format_args!("config: no ROM for {} - Apple ][+", machines::info(c.system).name));
            c.system = System::Plus;
        }
        self.load_machine(files, st, &mut c);
        c
    }

    /// 지금 구성(기종·카드·디스크·ROM)을 `name` 으로
    pub fn save_set(&mut self, files: &mut Files, st: &mut Storage, c: Config, name: &str) -> Note {
        let mut head = crate::Line::new();
        let _ = write!(head, "Machine={}\r\n", machines::info(c.system).id);
        let h = head.as_str().len();
        self.new[..h].copy_from_slice(head.as_str().as_bytes());
        let n = h + c.write_machine(&[], &mut self.new[h..]);
        if files.mkdirs(st, &["Storage Device", SET_DIR]) && files.write(st, set_path(name).as_str(), &self.new[..n]) { "내 구성을 저장했습니다" } else { "내 구성 저장 실패" }
    }

    /// 저장해 둔 내 구성의 이름들 (확장자 없이)
    pub fn scan_sets(files: &mut Files, st: &mut Storage, list: &mut a2_shell::disklist::List) {
        list.clear();
        // 폴더가 없으면 빈 목록
        let _ = files.list(st, SET_DIR, |n, _| {
            if n.len() > 4
                && let Some(stem) = n.get(..n.len() - 4)
                && n[stem.len()..].eq_ignore_ascii_case(".ini")
                && let Some(name) = Name::new(stem)
            {
                list.add(name);
            }
        });
    }

    /// 내 구성의 기종
    pub fn set_system(&mut self, files: &mut Files, st: &mut Storage, name: &str) -> Option<System> {
        let n = files.read(st, set_path(name).as_str(), self.old).ok()?;
        core::str::from_utf8(&self.old[..n]).ok()?.lines().find_map(|l| l.trim().strip_prefix("Machine=")).and_then(machines::of_id)
    }

    /// 내 구성을 그 기종의 설정 파일로 옮겨 적는다 (이어서 [`Self::load_machine`])
    pub fn use_set(&mut self, files: &mut Files, st: &mut Storage, name: &str, system: System) -> bool {
        let m = machines::info(system);
        let Ok(n) = files.read(st, set_path(name).as_str(), self.state) else { return false };
        files.mkdirs(st, &["SystemROMS", m.ini_dir]) && files.write(st, m.settings, &self.state[..n])
    }

    /// `c.system` 의 드라이브 설정을 읽는다
    pub fn load_machine(&mut self, files: &mut Files, st: &mut Storage, c: &mut Config) {
        (c.protect, c.disk) = ([false; 4], [None; 4]);
        (c.hdd_protect, c.hdd) = ([false; 2], [None; 2]);
        c.gs = Default::default();
        // MIDI 구성도 기종마다: 파일이 없는 기종에 앞 기종의 값이 넘어가지 않게
        (c.midi, c.soundfont, c.mt_rom) = (Default::default(), None, [None; 2]);
        (c.d35_protect, c.d35) = ([false; 2], [None; 2]);
        c.slots = Slots::recommended(c.system);
        c.keep_state = false;
        c.rom_file = None;
        self.parse_file(files, st, machines::info(c.system).settings, c);
        c.slots = c.slots.sane(c.system);
    }

    fn parse_file(&mut self, files: &mut Files, st: &mut Storage, path: &str, c: &mut Config) {
        match files.read(st, path, self.old) {
            Ok(n) => c.parse(&self.old[..n]),
            Err(status::NOT_FOUND) => {}
            Err(s) => crate::diag_note(format_args!("config: {path} not read (status {s})")),
        }
    }

    /// 지금 상태를 "파일에 있는 것" 으로 (켠 직후: 바꾸기 전에는 쓰지 않음)
    pub fn keep(&mut self, c: Config) {
        self.saved = c;
        self.pending = None;
    }

    /// 프레임마다: 바뀐 설정이 잠시 그대로면 쓴다
    pub fn tick(&mut self, files: &mut Files, st: &mut Storage, c: Config, frame: u32) -> Note {
        if c == self.saved {
            self.pending = None;
            return "";
        }
        match self.pending {
            Some((p, since)) if p == c => {
                if frame.wrapping_sub(since) >= SETTLE && !self.save_config(files, st, c) {
                    return "설정 저장 실패";
                }
            }
            _ => self.pending = Some((c, frame)),
        }
        ""
    }

    /// 바뀌었으면 두 파일을 쓴다. 실패해도 같은 내용을 되풀이해 쓰지 않는다
    pub fn save_config(&mut self, files: &mut Files, st: &mut Storage, c: Config) -> bool {
        if c == self.saved {
            return true;
        }
        self.keep(c);
        let m = machines::info(c.system);
        let mut ok = files.mkdirs(st, &["SystemROMS", m.ini_dir]);
        for (path, common) in [(config::COMMON_PATH, true), (m.settings, false)] {
            let old = match files.read(st, path, self.old) {
                Ok(n) => n,
                Err(status::NOT_FOUND) => 0,
                // 있는데 못 읽으면 덮어쓰지 않음
                Err(_) => {
                    ok = false;
                    continue;
                }
            };
            let n = if common { c.write_common(&self.old[..old], self.new) } else { c.write_machine(&self.old[..old], self.new) };
            ok &= files.write(st, path, &self.new[..n]);
        }
        crate::diag_note(format_args!("config: save {}", if ok { "OK" } else { "FAILED" }));
        ok
    }

    fn path(apple: &Machine, name: &str) -> crate::Line {
        let mut p = crate::Line::new();
        let _ = write!(p, "{}/{name}", machines::info(apple.system()).states);
        p
    }

    /// 화면을 `SCREENSHOTS/X86APPLEII_nnnn.PNG` 로
    pub fn screenshot(&mut self, files: &mut Files, st: &mut Storage, frame: &[u8], monitor: Monitor) -> Note {
        // 상태 파일 버퍼를 같이 씀 (PNG 가 더 크면 켤 때 그만큼 잡음)
        let out = &mut *self.state;
        Self::save_picture(files, st, |files, st, path| png::encode(frame, monitor, out).is_some_and(|n| files.write(st, path, &out[..n])))
    }

    /// 화면의 글을 `TEXT/SCREENnnn.TXT` 로 (텍스트 붙여넣기 목록에 그대로 보인다)
    pub fn save_text(&mut self, files: &mut Files, st: &mut Storage, text: &[u8]) -> Note {
        let dir = a2_shell::paste::DIR;
        let mut next = 1;
        if !files.mkdirs(st, &[dir]) || files.list(st, dir, |n, _| next = next.max(a2_shell::paste::next_screen(n))).is_err() || next > 9999 {
            return "화면 글자 저장 실패";
        }
        let mut path = crate::Line::new();
        let _ = write!(path, "{dir}/SCREEN{next:04}.TXT");
        if files.write(st, path.as_str(), text) { "화면의 글을 TEXT 폴더에 저장했습니다" } else { "화면 글자 저장 실패" }
    }

    /// 다음 번호의 이름을 정해 `write` 로 쓴다
    pub fn save_picture(files: &mut Files, st: &mut Storage, write: impl FnOnce(&mut Files, &mut Storage, &str) -> bool) -> Note {
        if !files.mkdirs(st, &[png::DIR]) {
            return "화면 저장 실패";
        }
        let mut next = 1;
        if files.list(st, png::DIR, |n, _| next = next.max(png::next_number(n))).is_err() || next > 9999 {
            return "화면 저장 실패";
        }
        let mut path = crate::Line::new();
        let _ = write!(path, "{}/X86APPLEII_{next:04}.PNG", png::DIR);
        let ok = write(files, st, path.as_str());
        crate::diag_note(format_args!("screenshot: {} {}", path.as_str(), if ok { "OK" } else { "FAILED" }));
        if ok { "화면을 SCREENSHOTS 폴더에 저장했습니다" } else { "화면 저장 실패" }
    }

    /// 상태 저장. `fixed` 가 있으면 그 이름, 없으면 다음 번호의 새 파일
    pub fn save_state(&mut self, files: &mut Files, st: &mut Storage, disks: &mut Disks, hard: &HardDisks, apple: &mut Machine, speed: u8, fixed: Option<&str>) -> Note {
        // 상태에는 디스크 이름만 남으므로 바뀐 내용을 먼저 파일에
        if !disks.save_all(files, st, apple) {
            return "디스크를 저장하지 못해 상태를 저장하지 않았습니다";
        }
        let dir = machines::info(apple.system()).states;
        if !files.mkdirs(st, &[statefile::DIR, dir]) {
            return "상태 저장 실패";
        }
        let Some(name) = state_name(files, st, dir, fixed) else { return "상태 저장 실패" };
        let head = Head { speed, protect: [disks.protect[0], disks.protect[1]], disk: [disks.names[0], disks.names[1]] };
        let Some(body) = statefile::write_head(&head, self.state) else { return "상태 저장 실패" };
        let Some(n) = apple.save_state(body) else { return "상태 저장 실패" };
        if !files.write(st, Self::path(apple, name.as_str()).as_str(), &self.state[..statefile::file_size(n)]) {
            return "상태 저장 실패";
        }
        hard.save_marks(files, st, Self::path(apple, name.as_str()).as_str());
        crate::diag_note(format_args!("state: saved {}", name.as_str()));
        if fixed.is_some() { "빠른 저장했습니다 (F7 로 불러오기)" } else { "새 파일에 상태를 저장했습니다 (Alt+F7 목록)" }
    }

    /// 켤 때 이어 쓴 상태 파일은 비운다: 전원이 갑자기 끊긴 다음에 옛 상태로 켜지지 않게
    pub fn spend_state(files: &mut Files, st: &mut Storage, system: System) {
        let mut path = crate::Line::new();
        let _ = write!(path, "{}/{}", machines::info(system).states, statefile::AUTO);
        if !files.write(st, path.as_str(), &[]) {
            crate::diag_note(format_args!("state: {} not cleared", path.as_str()));
        }
    }

    /// 상태 파일 목록을 고르기 창의 목록에
    pub fn scan_states(files: &mut Files, st: &mut Storage, disks: &mut Disks, apple: &Machine) {
        disks.list.clear();
        let list = &mut disks.list;
        // 폴더가 없으면 빈 목록
        let _ = files.list(st, machines::info(apple.system()).states, |name, size| {
            if usize::try_from(size).is_ok_and(statefile::fits)
                && let Some(n) = Name::new(name)
            {
                list.add(n);
            }
        });
    }

    /// 상태 불러오기. 성공하면 속도를 함께 돌려준다
    pub fn load_state(&mut self, files: &mut Files, st: &mut Storage, disks: &mut Disks, hard: &mut HardDisks, apple: &mut Machine, name: &str) -> (Note, Option<u8>) {
        // 크기가 다른 파일은 한 바이트 더 읽히거나 모자라 걸러진다
        let n = match files.read(st, Self::path(apple, name).as_str(), &mut self.state[..statefile::SIZE + 1]) {
            Ok(n) => n,
            Err(status::NOT_FOUND) => return ("저장한 상태가 없습니다 (F8 = 빠른 저장)", None),
            Err(_) => return ("상태 파일을 읽을 수 없습니다", None),
        };
        let Some((head, body)) = statefile::read(&self.state[..n.min(self.state.len())]) else { return ("상태 파일이 아니거나 다른 판입니다", None) };
        // 디스크를 바꾸기 전에: 넣을 수 있는 상태인지, 지금 디스크의 바뀐 내용이 저장되는지
        match apple.check_state(body) {
            Ok(()) => {}
            Err(StateError::OtherRom) => return ("다른 ROM 에서 저장한 상태입니다", None),
            Err(StateError::Bad | StateError::OtherMemory) => return ("상태 파일이 아니거나 다른 판입니다", None),
        }
        if !disks.save_all(files, st, apple) {
            return ("디스크를 저장하지 못해 불러오지 않았습니다", None);
        }
        // 그때의 카드를 먼저 꽂아야 디스크가 들어간다
        if let Some(s) = apple.state_slots(body)
            && s != *apple.slots()
        {
            apple.set_slots(s);
            if !apple.system().is_iic() && !s.has(Card::HardDisk) {
                if !hard.flush_all(files, st) {
                    return ("가상 하드를 USB 에 쓰지 못해 불러오지 않았습니다", None);
                }
                (0..2).for_each(|u| hard.eject(apple, u));
            }
        }
        // 그때 구성에 없는 드라이브 3·4 의 디스크는 꺼낸다 (위에서 저장함)
        for d in 2..4 {
            if !apple.slots().has_drive(apple.system(), d) {
                disks.eject(files, Some(st), apple, d);
            }
        }
        let mut missing = false;
        // 1번과 2번을 맞바꾼 상태도 되게 먼저 모두 꺼낸다 (위에서 저장함)
        for d in 0..2 {
            disks.eject(files, Some(st), apple, d);
        }
        for d in 0..2 {
            disks.protect[d] = head.protect[d];
            if let Some(name) = head.disk[d] {
                missing |= !disks.insert(files, st, apple, d, name).is_empty();
            }
        }
        if apple.load_state(body).is_err() {
            return ("상태 파일이 아니거나 다른 판입니다", None);
        }
        let at = Self::path(apple, name);
        if !hard.check_marks(files, st, apple, at.as_str()) {
            crate::diag_note(format_args!("state: loaded {name}, vhd protected"));
            return ("상태를 불러왔지만 가상 하드 내용이 저장 때와 달라 쓰기 금지로 했습니다", Some(head.speed));
        }
        crate::diag_note(format_args!("state: loaded {name}"));
        (if missing { "상태를 불러왔지만 디스크 파일을 찾지 못했습니다" } else { "상태를 불러왔습니다" }, Some(head.speed))
    }
}
