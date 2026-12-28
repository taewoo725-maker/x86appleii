// made in Kim.T.W. 수정일 : 2026-12-29
//! `DISKS` 폴더의 디스크 이름 목록 (하드웨어에 닿지 않음). 하위 폴더의 파일은 `폴더/이름` 으로 적는다.

use a2_core::nib::{DSK_SIZE, NIB_SIZE, Order};
use a2_core::woz::WOZ_MAX;
use core::cmp::Ordering;
use core::fmt::Write;

pub const NAME_MAX: usize = 120;
pub const LIST_MAX: usize = 256;

#[derive(Clone, Copy)]
pub struct Name {
    b: [u8; NAME_MAX],
    n: u8,
}

impl PartialEq for Name {
    fn eq(&self, o: &Self) -> bool {
        self.as_str() == o.as_str()
    }
}

impl Eq for Name {}

impl core::fmt::Debug for Name {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.as_str().fmt(f)
    }
}

impl Name {
    pub const EMPTY: Self = Self { b: [0; NAME_MAX], n: 0 };

    pub fn new(s: &str) -> Option<Self> {
        let mut x = Self::EMPTY;
        x.b.get_mut(..s.len())?.copy_from_slice(s.as_bytes());
        x.n = s.len() as u8;
        Some(x)
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.b[..usize::from(self.n)]).unwrap_or("")
    }

    /// 폴더를 뺀 파일 이름
    pub fn leaf(&self) -> &str {
        let s = self.as_str();
        s.rsplit_once('/').map_or(s, |x| x.1)
    }

    /// 든 폴더 (맨 위면 빈 글)
    pub fn folder(&self) -> &str {
        self.as_str().rsplit_once('/').map_or("", |x| x.0)
    }

    /// `folder/leaf`. 너무 길면 `None`
    pub fn join(folder: &str, leaf: &str) -> Option<Self> {
        let mut x = Self::new(folder)?;
        if !folder.is_empty() {
            x.write_char('/').ok()?;
        }
        x.write_str(leaf).ok()?;
        Some(x)
    }
}

/// 뒤에 붙인다. 넘치면 오류
impl Write for Name {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let at = usize::from(self.n);
        self.b.get_mut(at..at + s.len()).ok_or(core::fmt::Error)?.copy_from_slice(s.as_bytes());
        self.n += s.len() as u8;
        Ok(())
    }
}

/// USB 안의 경로 (맨 위 폴더 + [`Name`])
pub struct Path {
    b: [u8; NAME_MAX + 32],
    n: usize,
}

impl Path {
    pub fn new(dir: &str, name: &str) -> Self {
        let mut p = Self { b: [0; NAME_MAX + 32], n: 0 };
        for s in [dir, if name.is_empty() { "" } else { "/" }, name] {
            if let Some(d) = p.b.get_mut(p.n..p.n + s.len()) {
                d.copy_from_slice(s.as_bytes());
                p.n += s.len();
            }
        }
        p
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
    }
}

/// 이름 순서 (대소문자 무시)
pub fn order(a: &str, b: &str) -> Ordering {
    a.bytes().map(|c| c.to_ascii_lowercase()).cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
}

fn ends(name: &str, ext: &str) -> bool {
    let (n, e) = (name.as_bytes(), ext.as_bytes());
    n.len() > e.len() && n[n.len() - e.len()..].eq_ignore_ascii_case(e)
}

/// `이름.dsk.gz` 처럼 압축한 디스크면 속 이름 (`이름.dsk`). 읽기 전용
pub fn gz_inner(name: &str) -> Option<&str> {
    let inner = name.get(..name.len().checked_sub(3)?)?;
    (ends(name, ".gz") && [".dsk", ".do", ".po", ".nib", ".woz"].iter().any(|e| ends(inner, e))).then_some(inner)
}

/// 넣을 수 있는 디스크 파일인가 (이름과 크기). `._` 로 시작하는 것은 맥의 곁파일
pub fn usable(name: &str, size: u64) -> bool {
    !name.starts_with("._")
        && (gz_inner(name).is_some() && (18..=WOZ_MAX as u64 / 2).contains(&size) || ends(name, ".woz") && (1536..=WOZ_MAX as u64).contains(&size) || match size {
            s if s == DSK_SIZE as u64 => [".dsk", ".do", ".po"].iter().any(|e| ends(name, e)),
            s if s == NIB_SIZE as u64 => ends(name, ".nib"),
            _ => false,
        })
}

pub fn order_of(name: &str) -> Order {
    if ends(gz_inner(name).unwrap_or(name), ".po") { Order::Prodos } else { Order::Dos }
}

pub struct List {
    names: [Name; LIST_MAX],
    n: usize,
}

impl Default for List {
    fn default() -> Self {
        Self::new()
    }
}

impl List {
    pub const fn new() -> Self {
        Self { names: [Name::EMPTY; LIST_MAX], n: 0 }
    }

    pub fn clear(&mut self) {
        self.n = 0;
    }

    /// 이름 순(대소문자 무시)으로 끼워 넣는다. 가득 차면 버린다
    pub fn add(&mut self, name: Name) {
        if self.n == LIST_MAX {
            return;
        }
        fn key(x: &Name) -> impl Iterator<Item = u8> + '_ {
            x.as_str().bytes().map(|b| b.to_ascii_lowercase())
        }
        let at = self.names[..self.n].iter().position(|x| key(x).gt(key(&name))).unwrap_or(self.n);
        self.names.copy_within(at..self.n, at + 1);
        self.names[at] = name;
        self.n += 1;
    }

    pub fn names(&self) -> &[Name] {
        &self.names[..self.n]
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.names().iter().position(|x| x.as_str() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_images() {
        assert_eq!(gz_inner("Game.DSK.gz"), Some("Game.DSK"));
        assert_eq!(gz_inner("notes.txt.gz"), None);
        assert!(usable("a.po.gz", 5000) && !usable("a.gz", 5000) && !usable("a.dsk.gz", 600_000));
        assert!(order_of("a.po.gz") == order_of("a.po"));
    }

    #[test]
    fn filters_by_name_and_size() {
        assert!(usable("A.DSK", 143_360) && usable("b.po", 143_360) && usable("c.Nib", 232_960));
        assert!(!usable("A.DSK", 143_361) && !usable("._A.dsk", 143_360) && !usable("a.woz", 100) && usable("a.woz", 234_496) && !usable(".dsk", 143_360));
        assert_eq!(order_of("X.PO"), Order::Prodos);
        assert_eq!(order_of("X.do"), Order::Dos);
    }

    #[test]
    fn folders_in_names() {
        let n = Name::join("GAMES/RPG", "a.dsk").unwrap();
        assert_eq!((n.leaf(), n.folder(), n.as_str()), ("a.dsk", "GAMES/RPG", "GAMES/RPG/a.dsk"));
        assert_eq!(Name::join("", "a.dsk"), Name::new("a.dsk"));
        assert_eq!(Name::join(&"x".repeat(115), "a.dsk"), None);
        assert_eq!(Path::new("HARDDISK", &"y".repeat(NAME_MAX)).as_str().len(), 9 + NAME_MAX);
        assert_eq!(Path::new("DISKS", "").as_str(), "DISKS");
    }

    #[test]
    fn sorted_without_case() {
        let mut l = List::new();
        for s in ["b.dsk", "C.dsk", "A.dsk"] {
            l.add(Name::new(s).unwrap());
        }
        let got: [&str; 3] = [l.names()[0].as_str(), l.names()[1].as_str(), l.names()[2].as_str()];
        assert_eq!(got, ["A.dsk", "b.dsk", "C.dsk"]);
        assert_eq!(l.index_of("C.dsk"), Some(2));
    }
}
