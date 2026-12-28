// made in Kim.T.W. 수정일 : 2026-12-29
//! 하드 고르기: X86MSX 의 파일 고르기 창([`a2_midiwin::browse_ui`])으로 하드 이미지(`HARDDISK`)나 가상 하드 폴더(`VMFolder`)를 고른다.

use crate::files::Files;
use crate::keys::Key;
use a2_midiwin::browse::{self, Cell, Kind, View};
use a2_midiwin::browse_ui;
use a2_midiwin::overlay::Canvas;
use a2_shell::disklist::Name;
use a2_shell::folders;
use a2_shell::hdimage;
use core::fmt::Write;
use io_boot::Storage;

pub const ENTRIES: usize = 512;

#[derive(Clone, Copy)]
pub struct Ent {
    name: Name,
    dir: bool,
    size: u64,
    /// 가상 하드 폴더 안에 `PRODOS` 가 있다 (이 폴더로 부팅할 수 있다)
    system: bool,
}

/// 키 하나의 결과
pub enum Picked {
    Stay,
    Close,
    /// 하드 `0` 번에 넣을 이름 (가상 하드는 `/` 로 끝남)
    Chosen(usize, Name),
    Failed(&'static str),
    /// 하드 `0` 번의 마운트를 푼다
    Unmount(usize),
}

pub struct HdPick {
    /// (하드 번호, 가상 하드인가)
    open: Option<(usize, bool)>,
    ents: &'static mut [Ent],
    n: usize,
    /// 이미지 고르기에서 들어간 폴더 (`HARDDISK` 아래, 빈 것 = 맨 위)
    sub: crate::Line,
    sel: usize,
    top: usize,
    vis: usize,
    error: bool,
    /// Del 을 한 번 누른 줄 (같은 줄에서 다시 누르면 빈 폴더를 지운다)
    armed: Option<usize>,
}

impl Ent {
    pub const EMPTY: Self = Self { name: Name::EMPTY, dir: false, size: 0, system: false };
}

impl HdPick {
    pub fn new(ents: &'static mut [Ent]) -> Self {
        Self { open: None, ents, n: 0, sub: crate::Line::new(), sel: 0, top: 0, vis: 16, error: false, armed: None }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn open(&mut self, files: &mut Files, st: &mut Storage, unit: usize, virt: bool) {
        self.open = Some((unit, virt));
        (self.sel, self.top) = (0, 0);
        self.sub = crate::Line::new();
        files.mkdirs(st, folders::chain(if virt { folders::VIRT } else { folders::hard() }));
        self.scan(files, st);
    }

    fn virt(&self) -> bool {
        self.open.is_some_and(|(_, v)| v)
    }

    /// 지금 폴더의 경로
    fn dir(&self) -> crate::Line {
        let mut d = crate::Line::new();
        let root = if self.virt() { folders::VIRT } else { folders::hard() };
        let _ = write!(d, "{root}{}{}", if self.sub.as_str().is_empty() { "" } else { "/" }, self.sub.as_str());
        d
    }

    fn up(&self) -> usize {
        usize::from(!self.sub.as_str().is_empty())
    }

    fn rows(&self) -> usize {
        self.up() + self.n
    }

    fn scan(&mut self, files: &mut Files, st: &mut Storage) {
        let (dir, virt) = (self.dir(), self.virt());
        let (ents, n) = (&mut *self.ents, &mut self.n);
        *n = 0;
        self.error = files
            .list_all(st, dir.as_str(), |name, size, is_dir| {
                let shown = if virt { is_dir } else { is_dir || hdimage::usable(name, size) };
                if shown
                    && !name.starts_with('.')
                    && *n < ents.len()
                    && let Some(name) = Name::new(name)
                {
                    ents[*n] = Ent { name, dir: is_dir, size, system: false };
                    *n += 1;
                }
            })
            .is_err();
        ents[..*n].sort_unstable_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a2_shell::disklist::order(a.name.as_str(), b.name.as_str())));
        self.sel = self.sel.min(self.rows().saturating_sub(1));
        if !virt {
            return;
        }
        for i in 0..self.n {
            let mut path = crate::Line::new();
            let _ = write!(path, "{}/{}", dir.as_str(), self.ents[i].name.as_str());
            let mut system = false;
            let _ = files.list_all(st, path.as_str(), |name, _, is_dir| system |= !is_dir && name.eq_ignore_ascii_case("PRODOS"));
            self.ents[i].system = system;
        }
    }

    /// Del 두 번: 빈 가상 하드 폴더만 지운다
    fn delete(&mut self, i: usize, files: &mut Files, st: &mut Storage) -> Picked {
        if self.armed != Some(i) {
            self.armed = Some(i);
            return Picked::Failed("Del 을 한 번 더 누르면 이 폴더를 지웁니다");
        }
        self.armed = None;
        let mut path = crate::Line::new();
        let _ = write!(path, "{}/{}", folders::VIRT, self.ents[i].name.as_str());
        let mut empty = true;
        let listed = files.list_all(st, path.as_str(), |name, _, _| empty &= matches!(name, "." | "..")).is_ok();
        if !listed || !empty || !files.remove(st, path.as_str()) {
            return Picked::Failed("빈 폴더만 지울 수 있습니다");
        }
        self.scan(files, st);
        Picked::Failed("폴더를 지웠습니다")
    }

    /// 새 가상 하드 폴더(`NEWHARD`, `NEWHARD2` …)를 만들고 고른다
    fn new_folder(&mut self, unit: usize, files: &mut Files, st: &mut Storage) -> Picked {
        for k in 1..100 {
            let mut name = crate::Line::new();
            let _ = if k == 1 { write!(name, "NEWHARD") } else { write!(name, "NEWHARD{k}") };
            if self.ents[..self.n].iter().any(|e| e.name.as_str().eq_ignore_ascii_case(name.as_str())) {
                continue;
            }
            let mut path = crate::Line::new();
            let _ = write!(path, "{}/{}", folders::VIRT, name.as_str());
            let mut shown = crate::Line::new();
            let _ = write!(shown, "{}/", name.as_str());
            return match Name::new(shown.as_str()) {
                Some(n) if files.mkdirs(st, &[path.as_str()]) => Picked::Chosen(unit, n),
                _ => Picked::Failed("가상 하드 폴더를 만들지 못했습니다"),
            };
        }
        Picked::Failed("가상 하드 폴더가 너무 많습니다")
    }

    fn parent(&mut self) {
        let s = self.sub.as_str();
        let keep = s.rfind('/').unwrap_or(0);
        let mut to = crate::Line::new();
        let _ = to.write_str(&s[..keep]);
        self.sub = to;
        (self.sel, self.top) = (0, 0);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn key(&mut self, k: Key, insert: bool, delete: bool, backspace: bool, files: &mut Files, st: Option<&mut Storage>) -> Picked {
        let Some((unit, virt)) = self.open else { return Picked::Stay };
        let (rows, page) = (self.rows(), self.vis.max(1));
        let ent = self.sel.checked_sub(self.up()).filter(|&i| i < self.n);
        if delete && virt {
            // 창은 열어 둔 채로 알림만 돌려준다
            return match (ent, st) {
                (Some(i), Some(st)) => self.delete(i, files, st),
                _ => Picked::Stay,
            };
        }
        self.armed = None;
        let out = match k {
            Key::Fn(crate::keys::F4) if virt => Picked::Unmount(unit),
            Key::Ascii(0x1B) | Key::Fn(crate::keys::F10) => Picked::Close,
            Key::Ascii(0x0B) => {
                self.sel = self.sel.checked_sub(1).unwrap_or(rows.saturating_sub(1));
                Picked::Stay
            }
            Key::Ascii(0x0A) => {
                self.sel = if self.sel + 1 < rows { self.sel + 1 } else { 0 };
                Picked::Stay
            }
            Key::Ascii(0x08) if backspace => {
                if let Some(st) = st
                    && self.up() > 0
                {
                    self.parent();
                    self.scan(files, st);
                }
                Picked::Stay
            }
            Key::Ascii(0x08) => {
                self.sel = self.sel.saturating_sub(page);
                Picked::Stay
            }
            Key::Ascii(0x15) => {
                self.sel = (self.sel + page).min(rows.saturating_sub(1));
                Picked::Stay
            }
            _ if insert && virt => match st {
                Some(st) => self.new_folder(unit, files, st),
                None => Picked::Stay,
            },
            Key::Ascii(b'\r') => match (ent, st) {
                (None, Some(st)) if self.sel < self.up() => {
                    self.parent();
                    self.scan(files, st);
                    Picked::Stay
                }
                (Some(i), _) if virt => {
                    let mut name = crate::Line::new();
                    let _ = write!(name, "{}/", self.ents[i].name.as_str());
                    Name::new(name.as_str()).map_or(Picked::Failed("폴더 이름이 너무 깁니다"), |n| Picked::Chosen(unit, n))
                }
                (Some(i), Some(st)) => {
                    let e = self.ents[i];
                    let mut path = crate::Line::new();
                    let _ = write!(path, "{}{}{}", self.sub.as_str(), if self.up() > 0 { "/" } else { "" }, e.name.as_str());
                    if e.dir {
                        self.sub = path;
                        (self.sel, self.top) = (0, 0);
                        self.scan(files, st);
                        Picked::Stay
                    } else {
                        Name::new(path.as_str()).map_or(Picked::Failed("경로가 너무 깁니다"), |n| Picked::Chosen(unit, n))
                    }
                }
                _ => Picked::Stay,
            },
            // 글자를 누르면 그 글자로 시작하는 다음 줄
            Key::Ascii(c) if c.is_ascii_alphanumeric() => {
                let next = (1..=self.n).map(|d| (self.sel.saturating_sub(self.up()) + d) % self.n.max(1)).find(|&i| self.ents[i].name.as_str().bytes().next().is_some_and(|b| b.eq_ignore_ascii_case(&c)));
                if let Some(i) = next {
                    self.sel = self.up() + i;
                }
                Picked::Stay
            }
            _ => Picked::Stay,
        };
        if !matches!(out, Picked::Stay) {
            self.open = None;
        }
        out
    }

    pub fn draw(&mut self, c: &mut Canvas<'_>) {
        let Some((unit, virt)) = self.open else { return };
        let up = self.up();
        let rows = self.rows();
        let dir = self.dir();
        let mut path = crate::Line::new();
        for (i, part) in dir.as_str().split('/').filter(|p| !p.is_empty()).enumerate() {
            let _ = write!(path, "{}{part}", if i > 0 { " > " } else { "" });
        }
        self.top = browse::scroll(self.sel, self.top, self.vis.max(1), rows);
        let ent = self.sel.checked_sub(up).filter(|&i| i < self.n);
        let kind = if virt { Kind::Vhd(unit as u8) } else { Kind::Hard(unit == 1) };
        let view = View { kind, drive: "USB", path: path.as_str(), rows, count: self.n, sel: self.sel, top: self.top, in_arc: false, error: self.error, name: ent.map_or("", |i| self.ents[i].name.as_str()), cascade: true, loading: false, dim: false, side: None };
        let ents = &*self.ents;
        let geo = browse_ui::draw(c, &view, &|row| match row.checked_sub(up) {
            None => Cell { name: "..", dir: true, size: 0, kind: "", sys: "", cap: "" },
            Some(i) => {
                let e = &ents[i];
                if virt {
                    Cell { name: e.name.as_str(), dir: true, size: 0, kind: browse_ui::VHD_MARK, sys: if e.system { "ProDOS" } else { "-" }, cap: "32 MB" }
                } else {
                    Cell { name: e.name.as_str(), dir: e.dir, size: e.size, kind: "", sys: "", cap: "" }
                }
            }
        });
        (self.vis, self.top) = (geo.vis, geo.top);
    }
}
