// made in Kim.T.W. 수정일 : 2026-12-28
//! MIDI 곡 고르기: X86MSX 의 두 칸 화면(왼쪽 연주 목록 [`a2_midiwin::midilist`] · 오른쪽 파일 [`a2_midiwin::browse_ui`])과 그 키 동작(`usbmenu.rs`)을 옮긴 것.

use crate::files::Files;
use crate::keys::Key;
use a2_midiwin::browse::{self, Cell, Kind, View};
use a2_midiwin::browse_ui;
use a2_midiwin::midilist::{self, Playlist};
use a2_midiwin::overlay::Canvas;
use core::fmt::Write;
use io_boot::Storage;

/// 처음 여는 폴더
const HOME: &str = "Storage Device/MIDI";
const ENTRIES: usize = 512;
// 한글 80자까지 (길이를 1바이트에 적으므로 255 아래)
const NAME: usize = 240;

#[derive(Clone, Copy)]
pub struct Ent {
    name: [u8; NAME],
    len: u8,
    dir: bool,
    size: u32,
}

impl Ent {
    pub const EMPTY: Self = Self { name: [0; NAME], len: 0, dir: false, size: 0 };

    fn new(name: &str, dir: bool, size: u64) -> Option<Self> {
        let mut e = Self { name: [0; NAME], len: name.len() as u8, dir, size: size.min(u64::from(u32::MAX)) as u32 };
        e.name.get_mut(..name.len())?.copy_from_slice(name.as_bytes());
        Some(e)
    }

    fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..usize::from(self.len)]).unwrap_or("")
    }
}

/// 키 하나의 결과
pub enum Picked {
    Stay,
    Close,
    /// 연주 목록의 이 곡부터 연주
    Play(usize),
}

pub struct SongPick {
    pub open: bool,
    pub list: Playlist,
    ents: &'static mut [Ent],
    n: usize,
    dir: [u8; 200],
    dir_len: usize,
    sel: usize,
    top: usize,
    /// 키가 왼쪽(연주 목록)에 있다
    left: bool,
    marks: [bool; ENTRIES],
    vis: usize,
    error: bool,
}

impl SongPick {
    pub fn new(list_buf: &'static mut [u8], ents: &'static mut [Ent]) -> Self {
        let mut dir = [0; 200];
        dir[..HOME.len()].copy_from_slice(HOME.as_bytes());
        Self { open: false, list: Playlist::new(list_buf), ents, n: 0, dir, dir_len: HOME.len(), sel: 0, top: 0, left: false, marks: [false; ENTRIES], vis: 16, error: false }
    }

    fn dir(&self) -> &str {
        core::str::from_utf8(&self.dir[..self.dir_len]).unwrap_or("")
    }

    /// `..` 줄이 있는가
    fn up(&self) -> usize {
        usize::from(self.dir_len > 0)
    }

    fn rows(&self) -> usize {
        self.up() + self.n
    }

    pub fn open(&mut self, files: &mut Files, st: &mut Storage) {
        self.open = true;
        self.left = false;
        self.scan(files, st);
    }

    /// 지금 폴더를 읽는다: 폴더 먼저, 이름 차례, 파일은 MIDI 만
    fn scan(&mut self, files: &mut Files, st: &mut Storage) {
        let dir = self.dir;
        let dir = core::str::from_utf8(&dir[..self.dir_len]).unwrap_or("");
        let (ents, n) = (&mut *self.ents, &mut self.n);
        *n = 0;
        self.error = files
            .list_all(st, dir, |name, size, is_dir| {
                if (is_dir || a2_midiwin::menu::is_midi(name)) && !name.starts_with('.') && *n < ents.len() {
                    if let Some(e) = Ent::new(name, is_dir, size) {
                        ents[*n] = e;
                        *n += 1;
                    }
                }
            })
            .is_err();
        ents[..*n].sort_unstable_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name().bytes().map(|c| c.to_ascii_lowercase()).cmp(b.name().bytes().map(|c| c.to_ascii_lowercase()))));
        self.marks = [false; ENTRIES];
        self.sel = self.sel.min(self.rows().saturating_sub(1));
    }

    fn enter_dir(&mut self, name: &str) {
        let add = usize::from(self.dir_len > 0) + name.len();
        if self.dir_len + add <= self.dir.len() {
            if self.dir_len > 0 {
                self.dir[self.dir_len] = b'/';
                self.dir_len += 1;
            }
            self.dir[self.dir_len..self.dir_len + name.len()].copy_from_slice(name.as_bytes());
            self.dir_len += name.len();
        }
        (self.sel, self.top) = (0, 0);
    }

    fn parent(&mut self) {
        self.dir_len = self.dir().rfind('/').unwrap_or(0);
        (self.sel, self.top) = (0, 0);
    }

    /// 파일 하나를 읽어 연주 목록 끝에
    fn add(&mut self, i: usize, files: &mut Files, st: &mut Storage) -> bool {
        let e = self.ents[i];
        let mut path = crate::Line::new();
        let _ = write!(path, "{}{}{}", self.dir(), if self.dir_len > 0 { "/" } else { "" }, e.name());
        self.list.add(e.name(), e.size as usize, |b| files.read(st, path.as_str(), b) == Ok(b.len()))
    }

    /// 키 하나 (`playing` = 지금 곡 번호, 목록에서 빼면 맞춘다)
    pub fn key(&mut self, k: Key, backspace: bool, playing: &mut Option<usize>, files: &mut Files, st: Option<&mut Storage>) -> Picked {
        let (up, down) = (k == Key::Ascii(0x0B), k == Key::Ascii(0x0A));
        let page = self.vis.max(1);
        if k == Key::Ascii(0x1B) {
            return Picked::Close;
        }
        if self.left {
            let l = &mut self.list;
            match k {
                _ if up => l.sel = l.sel.saturating_sub(1),
                _ if down && l.sel + 1 < l.len() => l.sel += 1,
                Key::Ascii(b'\r') if !l.is_empty() => return Picked::Play(l.sel),
                Key::Ascii(b' ') if !l.is_empty() => {
                    l.toggle(l.sel);
                    if l.sel + 1 < l.len() {
                        l.sel += 1;
                    }
                }
                Key::Ascii(0x7F) if !l.is_empty() => {
                    if l.marks() == 0 {
                        l.toggle(l.sel);
                    }
                    *playing = l.remove_marked(*playing);
                }
                Key::Ascii(b'\t' | 0x15) => self.left = false,
                _ => {}
            }
            return Picked::Stay;
        }
        let rows = self.rows();
        let ent = self.sel.checked_sub(self.up()).filter(|&i| i < self.n);
        match k {
            Key::Ascii(b'\t') => self.left = true,
            _ if up => self.sel = self.sel.checked_sub(1).unwrap_or(rows.saturating_sub(1)),
            _ if down => self.sel = if self.sel + 1 < rows { self.sel + 1 } else { 0 },
            Key::Ascii(0x08) if backspace => {
                if let Some(st) = st
                    && self.dir_len > 0
                {
                    self.parent();
                    self.scan(files, st);
                }
            }
            Key::Ascii(0x08) => self.sel = self.sel.saturating_sub(page),
            Key::Ascii(0x15) => self.sel = (self.sel + page).min(rows.saturating_sub(1)),
            Key::Ascii(b' ') => {
                if let Some(i) = ent.filter(|&i| !self.ents[i].dir) {
                    self.marks[i] = !self.marks[i];
                    self.sel = (self.sel + 1).min(rows.saturating_sub(1));
                }
            }
            Key::Ascii(b'\r') => {
                let marked = self.marks[..self.n].iter().any(|&m| m);
                if !marked && self.sel < self.up() {
                    if let Some(st) = st {
                        self.parent();
                        self.scan(files, st);
                    }
                } else if !marked && ent.is_some_and(|i| self.ents[i].dir) {
                    if let (Some(st), Some(i)) = (st, ent) {
                        let e = self.ents[i];
                        self.enter_dir(e.name());
                        self.scan(files, st);
                    }
                } else if let Some(st) = st {
                    // 표시 없이 파일 하나에서 Enter = 넣고 바로 연주
                    let first = self.list.len();
                    if marked {
                        for i in 0..self.n {
                            if core::mem::take(&mut self.marks[i]) {
                                self.add(i, files, st);
                            }
                        }
                    } else if let Some(i) = ent {
                        self.add(i, files, st);
                    }
                    if self.list.len() > first {
                        self.list.sel = first;
                        if !marked {
                            return Picked::Play(first);
                        }
                        self.left = true;
                    }
                }
            }
            _ => {}
        }
        Picked::Stay
    }

    pub fn draw(&mut self, c: &mut Canvas<'_>, playing: Option<usize>) {
        let up = self.up();
        let rows = self.rows();
        let mut path = crate::Line::new();
        for (i, part) in self.dir().split('/').filter(|p| !p.is_empty()).enumerate() {
            let _ = write!(path, "{}{part}", if i > 0 { " > " } else { "" });
        }
        self.top = browse::scroll(self.sel, self.top, self.vis.max(1), rows);
        let ent = self.sel.checked_sub(up).filter(|&i| i < self.n);
        let view = View { kind: Kind::Mid, drive: "USB", path: path.as_str(), rows, count: self.n, sel: self.sel, top: self.top, in_arc: false, error: self.error, name: ent.map_or("", |i| self.ents[i].name()), cascade: true, loading: false, dim: self.left, side: None };
        let (ents, marks) = (&*self.ents, &self.marks);
        let geo = browse_ui::draw(c, &view, &|row| match row.checked_sub(up) {
            None => Cell { name: "..", dir: true, size: 0, kind: "", sys: "", cap: "" },
            Some(i) => {
                let e = &ents[i];
                Cell { name: e.name(), dir: e.dir, size: u64::from(e.size), kind: if marks[i] { browse_ui::MID_MARK } else { "" }, sys: "", cap: "" }
            }
        });
        (self.vis, self.top) = (geo.vis, geo.top);
        let win = browse_ui::mid_win(c.w, c.h);
        midilist::draw(c, &self.list, win, self.left, playing);
    }
}
