// made in Kim.T.W. 수정일 : 2026-12-27
//! 디스크 고르기 화면 (`docs/메뉴안.md` 의 화면안 1): 이름·종류·크기 칸, 종류 거르기, 이름 일부로 찾기, 폴더 드나들기.
//!
//! 파일을 읽는 일은 밖(앱의 `scan`)이 한다: [`Picker::need`] 가 다음에 읽을 것을 하나씩 말하고, 답을 넣어 준다.
//! 종류는 보이는 줄부터 하나씩 채워지고, 한 번 안 것은 기억해 다시 읽지 않는다.

use super::{ACC, CHIP, Draw, FAINT, HARDS, LINE, MUTED, ON_ACC, PANEL, Rect, Scale, TEXT};
use crate::disklist::{self, Name, Path};
use crate::disktype::{Kind, Probe};
use crate::folders;
use crate::gfx::Canvas;
use crate::hdimage;
use crate::keys::{self, Key};
use crate::uifont::{Face, Fonts};
use core::cmp::Ordering;
use core::fmt::Write;

/// 한 폴더에서 보이는 항목 수 한도
pub const MAX: usize = 2000;
/// 한 번에 보이는 줄
const ROWS: usize = 14;
const QUERY: usize = 32;
/// 기억하는 종류 수 = 묶음 × 칸
const SETS: usize = 512;
const WAYS: usize = 8;
const FOLDER_ICON: super::Segs = &[[3, 6, 9, 6], [9, 6, 11, 8], [11, 8, 21, 8], [21, 8, 21, 19], [21, 19, 3, 19], [3, 19, 3, 6]];
/// 5.25 인치 디스크
const FLOPPY_ICON: super::Segs = &[[4, 4, 20, 4], [20, 4, 20, 20], [20, 20, 4, 20], [4, 20, 4, 4], [10, 11, 12, 10], [12, 10, 14, 11], [14, 11, 14, 13], [14, 13, 12, 14], [12, 14, 10, 13], [10, 13, 10, 11], [12, 17, 12, 18]];

#[derive(Clone, Copy)]
struct Item {
    name: Name,
    size: u64,
    stamp: u32,
    dir: bool,
    /// 파일의 종류 (`None` = 아직 안 읽음)
    kind: Option<Kind>,
}

const NO_ITEM: Item = Item { name: Name::EMPTY, size: 0, stamp: 0, dir: false, kind: None };

/// 지금 할 읽기
#[derive(Debug, PartialEq)]
pub enum Need {
    Nothing,
    /// 폴더 목록을 `.1` 개 건너뛰고
    List(PathText, u32),
    /// 파일의 `at` 부터 `len` 바이트
    Read(PathText, u64, usize),
}

/// 비교할 수 있는 경로
pub struct PathText(pub Path);

impl PartialEq for PathText {
    fn eq(&self, o: &Self) -> bool {
        self.0.as_str() == o.0.as_str()
    }
}

impl core::fmt::Debug for PathText {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0.as_str().fmt(f)
    }
}

/// 키를 처리한 뒤 할 일
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Stay,
    Close,
    /// 넣을 파일과, 넣고 나서 부팅할지
    Insert(Name, bool),
}

/// 이미 읽은 파일의 종류. 열쇠 = 경로, 표 = 크기와 고친 때
struct Cache {
    slot: [[(u64, u64, u8); WAYS]; SETS],
    turn: u8,
}

fn hash(s: &str) -> u64 {
    // 0 은 빈 칸
    s.bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3)) | 1
}

impl Cache {
    fn find(&self, path: &str, tag: u64) -> Option<Kind> {
        let h = hash(path);
        let hit = self.slot[(h >> 20) as usize % SETS].iter().find(|x| x.0 == h && x.1 == tag)?;
        Some(Kind::ALL[usize::from(hit.2)])
    }

    fn put(&mut self, path: &str, tag: u64, k: Kind) {
        let h = hash(path);
        let set = &mut self.slot[(h >> 20) as usize % SETS];
        let at = set.iter().position(|x| x.0 == h).or_else(|| set.iter().position(|x| x.0 == 0)).unwrap_or_else(|| {
            self.turn = self.turn.wrapping_add(1);
            usize::from(self.turn) % WAYS
        });
        set[at] = (h, tag, k.index() as u8);
    }

    fn forget(&mut self, path: &str) {
        let h = hash(path);
        for x in &mut self.slot[(h >> 20) as usize % SETS] {
            if x.0 == h {
                *x = (0, 0, 0);
            }
        }
    }
}

pub struct Picker {
    open: bool,
    /// 드라이브 0·1 또는 [`HARDS`]
    target: u8,
    /// 마지막으로 본 폴더 (플로피, 하드)
    last: [Name; 2],
    cwd: Name,
    items: [Item; MAX],
    n: usize,
    /// 이름 차례, 그 가운데 거르고 남은 것
    order: [u16; MAX],
    shown: [u16; MAX],
    m: usize,
    /// `shown` 안의 자리
    sel: usize,
    /// 보일 종류 ([`Kind::ALL`] 차례)
    kinds: [bool; 5],
    /// 종류 줄에 있으면 고른 칸
    on_kinds: Option<usize>,
    query: [u8; QUERY],
    qn: usize,
    /// 목록을 읽는 중: 지금까지 받은 항목 수
    listing: Option<u32>,
    failed: bool,
    /// 이름이 길거나 한도를 넘어 못 보이는 파일 수
    dropped: usize,
    /// 목록을 다 읽으면 고를 이름
    want: Name,
    probe: Option<(u16, Probe)>,
    cache: Cache,
}

impl Default for Picker {
    fn default() -> Self {
        Self::new()
    }
}

impl Picker {
    pub const fn new() -> Self {
        Self {
            open: false,
            target: 0,
            last: [Name::EMPTY; 2],
            cwd: Name::EMPTY,
            items: [NO_ITEM; MAX],
            n: 0,
            order: [0; MAX],
            shown: [0; MAX],
            m: 0,
            sel: 0,
            kinds: [true; 5],
            on_kinds: None,
            query: [0; QUERY],
            qn: 0,
            listing: None,
            failed: false,
            dropped: 0,
            want: Name::EMPTY,
            probe: None,
            cache: Cache { slot: [[(0, 0, 0); WAYS]; SETS], turn: 0 },
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn target(&self) -> u8 {
        self.target
    }

    fn hard(&self) -> bool {
        HARDS.contains(&self.target)
    }

    fn root(&self) -> &'static str {
        if self.hard() { folders::hard() } else { folders::disk() }
    }

    /// `target` 에 넣을 파일을 고른다. `now` = 지금 든 파일 (그 폴더에서 그 줄부터)
    pub fn open(&mut self, target: u8, now: Option<Name>) {
        (self.open, self.target, self.on_kinds, self.qn) = (true, target, None, 0);
        if let Some(n) = now {
            // 들어 있던 동안 속이 바뀌었을 수 있다
            self.forget(target, n);
        }
        let folder = now.map_or(self.last[usize::from(self.hard())], |n| Name::new(n.folder()).unwrap_or(Name::EMPTY));
        self.enter(folder, now.as_ref().map_or("", Name::leaf));
    }

    /// 파일의 내용이 바뀌었다: 종류를 다시 읽게 한다
    pub fn forget(&mut self, target: u8, name: Name) {
        let root = if HARDS.contains(&target) { folders::hard() } else { folders::disk() };
        self.cache.forget(Path::new(root, name.as_str()).as_str());
    }

    pub fn close(&mut self) {
        (self.open, self.listing, self.probe) = (false, None, None);
    }

    fn enter(&mut self, folder: Name, select: &str) {
        self.want = Name::new(select).unwrap_or(Name::EMPTY);
        (self.cwd, self.last[usize::from(self.hard())]) = (folder, folder);
        (self.n, self.m, self.sel, self.qn, self.dropped) = (0, 0, 0, 0, 0);
        (self.listing, self.failed, self.probe) = (Some(0), false, None);
        if !folder.as_str().is_empty() {
            self.push(Item { name: Name::new("..").unwrap_or(Name::EMPTY), dir: true, ..NO_ITEM });
        }
    }

    fn up(&mut self) {
        let from = self.cwd;
        if !from.as_str().is_empty() {
            self.enter(Name::new(from.folder()).unwrap_or(Name::EMPTY), from.leaf());
        }
    }

    fn push(&mut self, it: Item) {
        if self.n == MAX {
            self.dropped += 1;
            return;
        }
        self.items[self.n] = it;
        self.n += 1;
    }

    // ───── 읽기 ─────

    /// 다음에 읽을 것 (같은 답을 받기 전에는 같은 것을 말한다)
    pub fn need(&mut self) -> Need {
        if !self.open {
            return Need::Nothing;
        }
        if let Some(skip) = self.listing {
            return Need::List(PathText(Path::new(self.root(), self.cwd.as_str())), skip);
        }
        if self.probe.is_none() {
            // 보이는 줄부터, 그다음 나머지
            let top = self.sel / ROWS * ROWS;
            let unknown = |&i: &u16| !self.items[usize::from(i)].dir && self.items[usize::from(i)].kind.is_none();
            let Some(i) = self.shown[top.min(self.m)..self.m].iter().take(ROWS).copied().find(unknown).or_else(|| self.order[..self.n].iter().copied().find(unknown)) else { return Need::Nothing };
            let it = &self.items[usize::from(i)];
            self.probe = Some((i, Probe::new(it.name.as_str(), it.size)));
        }
        let Some((i, want)) = self.probe.as_ref().map(|(i, p)| (*i, p.want())) else { return Need::Nothing };
        match want {
            Some((at, len)) => Need::Read(PathText(self.path(i)), at, len),
            None => {
                // 크기만 보고 안 것
                self.settle();
                self.need()
            }
        }
    }

    fn path(&self, i: u16) -> Path {
        let full = Name::join(self.cwd.as_str(), self.items[usize::from(i)].name.as_str()).unwrap_or(Name::EMPTY);
        Path::new(self.root(), full.as_str())
    }

    /// 목록의 항목 하나 (넣을 수 있는 파일과 폴더만 남긴다)
    pub fn add(&mut self, name: &str, size: u64, stamp: u32, dir: bool) {
        let fits = if dir {
            !name.starts_with('.') && !name.eq_ignore_ascii_case("System Volume Information")
        } else if self.hard() {
            hdimage::usable(name, size)
        } else {
            disklist::usable(name, size)
        };
        if !fits {
            return;
        }
        if Name::join(self.cwd.as_str(), name).is_none() {
            self.dropped += 1;
            return;
        }
        let Some(name) = Name::new(name) else { return };
        self.push(Item { name, size, stamp, dir, kind: None });
    }

    /// 목록 조각 하나가 끝남: 받은 항목 수와 더 있는지
    pub fn listed(&mut self, count: u32, more: bool) {
        if more && count > 0 {
            self.listing = Some(self.listing.unwrap_or(0) + count);
            return;
        }
        self.listing = None;
        for i in 0..self.n {
            self.order[i] = i as u16;
            if !self.items[i].dir {
                self.items[i].kind = self.cache.find(self.path(i as u16).as_str(), self.tag(i));
            }
        }
        let items = &self.items;
        self.order[..self.n].sort_unstable_by(|&a, &b| {
            let (a, b) = (&items[usize::from(a)], &items[usize::from(b)]);
            // `..` 은 맨 위, 폴더가 먼저
            let rank = |x: &Item| (x.name.as_str() != "..", !x.dir);
            rank(a).cmp(&rank(b)).then_with(|| disklist::order(a.name.as_str(), b.name.as_str())).then(Ordering::Equal)
        });
        self.filter();
        let want = self.want;
        if let Some(at) = self.shown[..self.m].iter().position(|&i| self.items[usize::from(i)].name.as_str().eq_ignore_ascii_case(want.as_str())) {
            self.sel = at;
        }
    }

    /// 읽은 자료 (모자라면 짧게)
    pub fn got(&mut self, data: &[u8]) {
        if let Some((_, p)) = &mut self.probe {
            p.feed(data);
            if p.kind().is_some() {
                self.settle();
            }
        }
    }

    /// 읽지 못함
    pub fn failed(&mut self) {
        if self.listing.take().is_some() {
            self.failed = true;
            self.listed(0, false);
        } else {
            self.got(&[]);
        }
    }

    fn tag(&self, i: usize) -> u64 {
        self.items[i].size ^ u64::from(self.items[i].stamp) << 32
    }

    fn settle(&mut self) {
        let Some((i, p)) = self.probe.take() else { return };
        let k = p.kind().unwrap_or(Kind::Unknown);
        self.items[usize::from(i)].kind = Some(k);
        let path = self.path(i);
        self.cache.put(path.as_str(), self.tag(usize::from(i)), k);
        if !self.kinds[k.index()] {
            self.filter();
        }
    }

    fn unread(&self) -> usize {
        self.items[..self.n].iter().filter(|x| !x.dir && x.kind.is_none()).count()
    }

    // ───── 거르기와 키 ─────

    fn query(&self) -> &str {
        core::str::from_utf8(&self.query[..self.qn]).unwrap_or("")
    }

    /// 고른 줄은 남아 있으면 그대로 둔다
    fn filter(&mut self) {
        let keep = self.shown[..self.m].get(self.sel).copied();
        let mut m = 0;
        for &i in &self.order[..self.n] {
            let it = &self.items[usize::from(i)];
            let named = contains(it.name.as_str(), self.query());
            // 아직 모르는 것은 알 때까지 보인다
            let kind = it.dir || it.kind.is_none_or(|k| self.kinds[k.index()]);
            if named && kind {
                self.shown[m] = i;
                m += 1;
            }
        }
        self.m = m;
        self.sel = keep.and_then(|k| self.shown[..m].iter().position(|&i| i == k)).unwrap_or(self.sel.min(m.saturating_sub(1)));
    }

    /// 찾는 글이 바뀜: 맞는 첫 파일로
    fn searched(&mut self) {
        self.filter();
        if self.qn > 0 {
            self.sel = self.shown[..self.m].iter().position(|&i| !self.items[usize::from(i)].dir).unwrap_or(0);
        }
    }

    /// 키 하나. `ctrl` = Ctrl 을 누른 채, `rub` = 왼쪽 화살표가 아니라 Backspace
    pub fn key(&mut self, k: Key, ctrl: bool, rub: bool) -> Out {
        let a = match k {
            // 창을 연 키를 다시 누르거나 F10 이면 닫힘
            Key::Fn(c) => {
                let mine = match self.target {
                    0 | 1 => keys::F3 + self.target,
                    t if HARDS.contains(&t) => keys::F3 + t - HARDS[0],
                    _ => keys::F10,
                };
                if c == keys::F10 || c == mine {
                    self.close();
                    return Out::Close;
                }
                return Out::Stay;
            }
            Key::Ascii(a) => a,
            Key::Other(_) => return Out::Stay,
        };
        if let Some(f) = self.on_kinds {
            match a {
                0x15 => self.on_kinds = Some((f + 1) % 5),
                0x08 => self.on_kinds = Some((f + 4) % 5),
                b' ' | b'\r' => {
                    self.kinds[f] = !self.kinds[f];
                    self.filter();
                }
                b'\t' | 0x1B | 0x0A => self.on_kinds = None,
                _ => {}
            }
            return Out::Stay;
        }
        let m = self.m;
        match a {
            0x1B => {
                self.close();
                return Out::Close;
            }
            b'\t' => self.on_kinds = Some(0),
            b'\r' => {
                let Some(&i) = self.shown[..m].get(self.sel) else { return Out::Stay };
                let it = self.items[usize::from(i)];
                let Some(name) = Name::join(self.cwd.as_str(), it.name.as_str()) else { return Out::Stay };
                if !it.dir {
                    self.close();
                    return Out::Insert(name, ctrl);
                }
                if it.name.as_str() == ".." { self.up() } else { self.enter(name, "") }
            }
            0x0B if m > 0 => self.sel = (self.sel + m - 1) % m,
            0x0A if m > 0 => self.sel = (self.sel + 1) % m,
            0x08 | 0x7F if rub || a == 0x7F => {
                if self.qn == 0 {
                    self.up();
                } else {
                    self.qn -= 1;
                    self.searched();
                }
            }
            0x08 => self.sel = self.sel.saturating_sub(ROWS),
            0x15 => self.sel = (self.sel + ROWS).min(m.saturating_sub(1)),
            // 맨 앞의 빈칸은 글로 치지 않는다
            0x20..0x7F if self.qn < QUERY && !(a == b' ' && self.qn == 0) => {
                self.query[self.qn] = a;
                self.qn += 1;
                self.searched();
            }
            _ => {}
        }
        Out::Stay
    }

    // ───── 그리기 ─────

    /// 그리고 창의 자리 (x, y, 폭, 높이)를 돌려준다
    pub fn draw(&self, c: &mut Canvas<'_>, f: &Fonts<'_>) -> (usize, usize, usize, usize) {
        let k = Scale::of(c.w, c.h);
        let mut d = Draw { c, f, k };
        let (w, rh) = (d.p(720), d.p(29));
        let head = d.p(56) + d.p(34) + d.p(34) + d.p(30);
        let h = head + ROWS * rh + d.p(46);
        let r = Rect { x: d.c.w.saturating_sub(w) / 2, y: d.c.h.saturating_sub(h) / 2, w, h };
        d.card(r, 16, PANEL);
        let (lx, lw) = (r.x + d.p(22), w - d.p(44));
        // 제목과 지금 폴더
        let title = match self.target {
            0 => "드라이브 1에 넣을 디스크",
            1 => "드라이브 2에 넣을 디스크",
            t if t == super::DRIVE_CODES[2] => "드라이브 3에 넣을 디스크",
            t if t == super::DRIVE_CODES[3] => "드라이브 4에 넣을 디스크",
            t if t == HARDS[0] => "하드 디스크 1에 넣을 이미지",
            _ => "하드 디스크 2에 넣을 이미지",
        };
        let tw = d.text(Face::Bold, lx, r.y + d.p(12), d.p(30), title, 17, ACC, lw);
        let path = Path::new(self.root(), self.cwd.as_str());
        let room = lw.saturating_sub(tw + d.p(24));
        let pw = d.width(Face::Regular, path.as_str(), 12).min(room);
        d.text(Face::Regular, lx + lw - pw, r.y + d.p(12), d.p(30), path.as_str(), 12, FAINT, pw + 1);
        let line = d.line();
        d.c.rect(r.x + d.p(16), r.y + d.p(48), w - d.p(32), line, LINE);
        // 종류
        let mut y = r.y + d.p(56);
        let mut x = lx + d.p(56);
        d.text(Face::Regular, lx, y, d.p(28), "종류", 13, MUTED, d.p(50));
        for (i, kind) in Kind::ALL.into_iter().enumerate() {
            let label = if kind == Kind::Unknown { "그 밖" } else { kind.label() };
            let lw = d.width(Face::Semi, label, 13);
            let cw = lw + d.p(42);
            let on = self.on_kinds == Some(i);
            let (fg, bg) = if on { (ON_ACC, ACC) } else { (if self.kinds[i] { TEXT } else { FAINT }, CHIP) };
            d.c.rrect(x, y + d.p(1), cw, d.p(26), d.p(8), bg);
            // 체크 칸
            let (b, bx, by) = (d.p(14), x + d.p(9), y + d.p(7));
            d.c.boxed(bx, by, b, b, d.p(4), line, fg, bg);
            if self.kinds[i] {
                d.c.icon(bx, by, b, &[[5, 12, 10, 17], [10, 17, 19, 7]], if on { ON_ACC } else { ACC });
            }
            d.text(Face::Semi, x + d.p(30), y + d.p(1), d.p(26), label, 13, fg, lw + d.p(2));
            x += cw + d.p(8);
        }
        // 이름으로 찾기와 개수
        y += d.p(34);
        d.text(Face::Regular, lx, y, d.p(28), "이름", 13, MUTED, d.p(50));
        let (qx, qw) = (lx + d.p(56), d.p(300));
        d.c.boxed(qx, y + d.p(1), qw, d.p(26), d.p(8), line, if self.qn > 0 { ACC } else { LINE }, CHIP);
        let used = d.text(Face::Regular, qx + d.p(10), y + d.p(1), d.p(26), self.query(), 13, TEXT, qw - d.p(24));
        if self.on_kinds.is_none() {
            d.c.rect(qx + d.p(11) + used, y + d.p(7), d.p(2).max(1), d.p(14), ACC);
        }
        if self.qn == 0 {
            d.text(Face::Regular, qx + d.p(18), y + d.p(1), d.p(26), "이름 일부를 치면 찾습니다", 12, FAINT, qw - d.p(24));
        }
        let mut count = Name::EMPTY;
        let files = self.shown[..self.m].iter().filter(|&&i| !self.items[usize::from(i)].dir).count();
        if self.listing.is_none() {
            let _ = write!(count, "{files}개");
            let left = self.unread();
            if left > 0 {
                let _ = write!(count, " · 종류 확인 중 {left}");
            }
            if self.dropped > 0 {
                let _ = write!(count, " · 못 보인 것 {}", self.dropped);
            }
        }
        let cw = d.width(Face::Regular, count.as_str(), 13);
        d.text(Face::Regular, (lx + lw).saturating_sub(cw), y, d.p(28), count.as_str(), 13, MUTED, cw + d.p(2));
        // 칸 이름
        y += d.p(34);
        let (kx, sr) = (r.x + w - d.p(190), r.x + w - d.p(34));
        d.c.rect(r.x + d.p(16), y, w - d.p(32), line, LINE);
        d.text(Face::Semi, lx + d.p(24), y, d.p(28), if self.hard() { "하드 디스크 이미지" } else { "디스크 이미지" }, 12, MUTED, d.p(300));
        d.text(Face::Semi, kx, y, d.p(28), "종류", 12, MUTED, d.p(80));
        let hw = d.width(Face::Semi, "크기", 12);
        d.text(Face::Semi, sr - hw, y, d.p(28), "크기", 12, MUTED, hw + d.p(2));
        d.c.rect(r.x + d.p(16), y + d.p(28), w - d.p(32), line, LINE);
        // 줄
        y = r.y + head;
        let empty = if self.listing.is_some() {
            "폴더를 읽는 중…"
        } else if self.failed {
            "폴더를 읽지 못했습니다"
        } else if files == 0 && (self.qn > 0 || self.kinds.contains(&false)) {
            "조건에 맞는 파일이 없습니다"
        } else if files == 0 && self.hard() {
            "이 폴더에 .HDV .PO .2MG 파일이 없습니다 (USB 의 Storage Device\\HARDDISK 폴더)"
        } else if files == 0 {
            "이 폴더에 디스크 이미지가 없습니다 (USB 의 Storage Device\\DISK 폴더)"
        } else {
            ""
        };
        let top = self.sel / ROWS * ROWS;
        let mut row = y;
        for (at, &i) in self.shown[..self.m].iter().enumerate().skip(top).take(ROWS) {
            let it = &self.items[usize::from(i)];
            let on = at == self.sel && self.on_kinds.is_none();
            if on {
                d.c.rrect(r.x + d.p(12), row, w - d.p(32), rh, d.p(8), ACC);
            } else if at == self.sel {
                d.c.rrect(r.x + d.p(12), row, w - d.p(32), rh, d.p(8), CHIP);
            }
            let (face, fg, sub) = if on { (Face::Semi, ON_ACC, ON_ACC) } else { (Face::Regular, TEXT, MUTED) };
            let s = d.p(16);
            let icon = if it.dir {
                FOLDER_ICON
            } else if self.hard() {
                super::HARD_ICON
            } else {
                FLOPPY_ICON
            };
            d.c.icon(lx, row + (rh - s) / 2, s, icon, if on { ON_ACC } else if it.dir { ACC } else { MUTED });
            d.text(face, lx + d.p(24), row, rh, it.name.as_str(), 14, fg, kx.saturating_sub(lx + d.p(34)));
            let kind = if it.dir { "폴더" } else { it.kind.map_or("…", Kind::label) };
            d.text(Face::Regular, kx, row, rh, kind, 13, sub, d.p(80));
            if !it.dir {
                let mut size = Name::EMPTY;
                let kb = it.size.div_ceil(1024);
                let _ = if kb < 10_240 { write!(size, "{kb} K") } else { write!(size, "{} M", kb / 1024) };
                let zw = d.width(Face::Regular, size.as_str(), 13);
                d.text(Face::Regular, sr.saturating_sub(zw), row, rh, size.as_str(), 13, sub, zw + d.p(2));
            }
            row += rh;
        }
        if !empty.is_empty() {
            d.text(Face::Regular, lx + d.p(24), row, rh, empty, 14, MUTED, lw - d.p(24));
        }
        // 어디쯤인지
        if self.m > ROWS {
            let (bh, bx) = (ROWS * rh, r.x + w - d.p(14));
            d.c.rrect(bx, y, d.p(5), bh, d.p(2), CHIP);
            let th = (bh * ROWS / self.m).max(d.p(16));
            d.c.rrect(bx, y + (bh - th) * self.sel / (self.m - 1), d.p(5), th, d.p(2), FAINT);
        }
        let foot = r.y + h - d.p(38);
        d.c.rect(r.x + d.p(16), foot, w - d.p(32), line, LINE);
        let keys = if self.on_kinds.is_some() {
            "← → 고르기 · Space 켜고 끄기 · Tab 목록으로"
        } else if self.target == 0 || self.target == HARDS[0] {
            "Enter 넣기 · Ctrl+Enter 넣고 부팅 · Tab 종류 · ← → 쪽 넘기기 · Backspace 위 폴더 · Esc 닫기"
        } else {
            "Enter 넣기 · Ctrl+Enter 넣고 다시 켜기 · Tab 종류 · ← → 쪽 넘기기 · Backspace 위 폴더 · Esc 닫기"
        };
        d.text(Face::Regular, lx, foot + d.p(6), d.p(24), keys, 12, FAINT, lw);
        (r.x, r.y, w, h)
    }
}

/// 영문 대소문자를 가리지 않고 `part` 가 들어 있는지
fn contains(s: &str, part: &str) -> bool {
    part.is_empty() || s.as_bytes().windows(part.len()).any(|w| w.eq_ignore_ascii_case(part.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disktype::tests::samples;

    const UP: u8 = 0x0B;
    const DOWN: u8 = 0x0A;
    const RIGHT: u8 = 0x15;
    const ENTER: u8 = b'\r';

    /// USB 흉내: 경로 → 내용
    struct Usb(Vec<(String, Vec<u8>)>, usize);

    impl Usb {
        fn new() -> Self {
            let mut v = Vec::new();
            for (k, (_, order, img)) in samples().into_iter().enumerate() {
                let ext = if order == a2_core::nib::Order::Dos { "dsk" } else { "po" };
                v.push((format!("Storage Device/DISK/{}.{ext}", ["Mystery House", "prodos", "pascal", "cpm"][k]), img.clone()));
                v.push((format!("Storage Device/DISK/GAMES/mad{k}.{ext}"), img));
            }
            v.push(("Storage Device/DISK/blank.dsk".into(), vec![0; 143_360]));
            v.push(("Storage Device/DISK/readme.txt".into(), vec![0; 10]));
            v.push(("Storage Device/DISK/GAMES/OLD/one.dsk".into(), vec![0; 143_360]));
            Self(v, 0)
        }

        /// 읽을 것이 없을 때까지. 목록은 한 번에 두 개씩 준다
        fn serve(&mut self, p: &mut Picker) {
            loop {
                match p.need() {
                    Need::Nothing => return,
                    Need::List(dir, skip) => {
                        let mut seen: Vec<(String, u64, bool)> = Vec::new();
                        for (path, data) in &self.0 {
                            let Some(rest) = path.strip_prefix(dir.0.as_str()).and_then(|r| r.strip_prefix('/')) else { continue };
                            let e = rest.split_once('/').map_or((rest.to_string(), data.len() as u64, false), |(d, _)| (d.to_string(), 0, true));
                            if !seen.contains(&e) {
                                seen.push(e);
                            }
                        }
                        let part: Vec<_> = seen.iter().skip(skip as usize).take(2).collect();
                        part.iter().for_each(|(n, s, d)| p.add(n, *s, 7, *d));
                        p.listed(part.len() as u32, skip as usize + part.len() < seen.len());
                    }
                    Need::Read(path, at, len) => {
                        self.1 += 1;
                        let d = &self.0.iter().find(|x| x.0 == path.0.as_str()).unwrap().1;
                        p.got(&d[at as usize..(at as usize + len).min(d.len())]);
                    }
                }
            }
        }
    }

    fn names(p: &Picker) -> Vec<&str> {
        p.shown[..p.m].iter().map(|&i| p.items[usize::from(i)].name.as_str()).collect()
    }

    fn keys(p: &mut Picker, s: &[u8]) -> Out {
        s.iter().fold(Out::Stay, |_, &a| p.key(Key::Ascii(a), false, false))
    }

    fn picker() -> Box<Picker> {
        Box::new(Picker::new())
    }

    #[test]
    fn lists_kinds_and_remembers() {
        let (mut p, mut u) = (picker(), Usb::new());
        p.open(0, None);
        u.serve(&mut p);
        assert_eq!(names(&p), ["GAMES", "blank.dsk", "cpm.dsk", "Mystery House.dsk", "pascal.po", "prodos.po"]);
        let kinds: Vec<_> = p.shown[1..p.m].iter().map(|&i| p.items[usize::from(i)].kind.unwrap()).collect();
        assert_eq!(kinds, [Kind::Unknown, Kind::Cpm, Kind::Dos, Kind::Pascal, Kind::Prodos]);
        let reads = u.1;
        p.close();
        p.open(0, None);
        u.serve(&mut p);
        assert_eq!(u.1, reads, "두 번째에는 안 읽음");
        // 드라이브에 들어 있던 것만 다시 읽는다
        p.open(0, Name::new("prodos.po"));
        u.serve(&mut p);
        assert_eq!((u.1, names(&p)[p.sel]), (reads + 1, "prodos.po"));
    }

    #[test]
    fn folders_search_and_filter() {
        let (mut p, mut u) = (picker(), Usb::new());
        p.open(1, None);
        u.serve(&mut p);
        assert_eq!(keys(&mut p, &[ENTER]), Out::Stay);
        u.serve(&mut p);
        assert_eq!(names(&p), ["..", "OLD", "mad0.dsk", "mad1.po", "mad2.po", "mad3.dsk"]);
        // 이름 일부, 대소문자 무시. 고른 줄은 첫 파일
        keys(&mut p, b"AD2");
        assert_eq!((names(&p), p.sel), (vec!["mad2.po"], 0));
        p.key(Key::Ascii(8), false, true);
        assert_eq!((names(&p).len(), p.sel), (4, 0));
        for _ in 0..2 {
            p.key(Key::Ascii(8), false, true);
        }
        // 종류: DOS 끄기
        keys(&mut p, &[b'\t', b' ', b'\t']);
        assert_eq!(names(&p), ["..", "OLD", "mad1.po", "mad2.po", "mad3.dsk"]);
        // ProDOS 도 끄고 Ctrl+Enter 로 넣는다
        keys(&mut p, &[b'\t', RIGHT, b' ', b'\t']);
        while names(&p)[p.sel] != "mad2.po" {
            keys(&mut p, &[DOWN]);
        }
        assert_eq!(p.key(Key::Ascii(ENTER), true, false), Out::Insert(Name::new("GAMES/mad2.po").unwrap(), true));
        assert!(!p.is_open());
        // 다음에는 그 폴더에서, Backspace 로 위 폴더의 그 줄로
        p.open(0, None);
        u.serve(&mut p);
        assert_eq!(p.cwd.as_str(), "GAMES");
        p.key(Key::Ascii(8), false, true);
        u.serve(&mut p);
        assert_eq!((p.cwd.as_str(), names(&p)[p.sel]), ("", "GAMES"));
        assert_eq!(keys(&mut p, &[UP, 0x1B]), Out::Close);
    }

    #[test]
    fn same_key_closes_and_failures_end() {
        let mut p = picker();
        p.open(HARDS[1], None);
        assert_eq!(p.need(), Need::List(PathText(Path::new("Storage Device/HARDDISK", "")), 0));
        p.add("a.hdv", 4096, 0, false);
        p.add("b.dsk", 143_360, 0, false);
        p.add("._a.hdv", 4096, 0, false);
        p.listed(3, false);
        assert_eq!(names(&p), ["a.hdv"]);
        assert!(matches!(p.need(), Need::Read(_, 1024, 512)));
        p.failed();
        assert_eq!((p.need(), p.items[0].kind), (Need::Nothing, Some(Kind::Unknown)));
        assert_eq!(p.key(Key::Fn(keys::F3), false, false), Out::Stay);
        assert_eq!(p.key(Key::Fn(keys::F4), false, false), Out::Close);
        p.open(0, None);
        p.failed();
        assert!(p.failed && p.need() == Need::Nothing);
        assert_eq!(keys(&mut p, &[ENTER, DOWN, UP, RIGHT]), Out::Stay);
    }

    #[test]
    fn full_folder_is_counted() {
        let mut p = picker();
        p.open(0, None);
        for i in 0..MAX + 5 {
            p.add(&format!("{i:05}.dsk"), 143_360, 0, false);
        }
        p.add(&format!("{}.dsk", "x".repeat(130)), 143_360, 0, false);
        p.listed(1, false);
        assert_eq!((p.m, p.dropped), (MAX, 6));
    }

    /// `A2_MENU_PPM=폴더` 를 주면 그림으로 남긴다
    #[test]
    fn draws_at_all_sizes() {
        let mut store = vec![0u8; crate::uifont::need()];
        let f = Fonts::unpack(&mut store).expect("글꼴");
        let (mut p, mut u) = (picker(), Usb::new());
        for i in 0..30 {
            u.0.push((format!("Storage Device/DISK/disk {i}.dsk"), samples()[0].2.clone()));
        }
        p.open(0, None);
        for (w, h) in [(640usize, 480usize), (1024, 768), (1920, 1080)] {
            let mut px = vec![0x00_20_40u32; w * h];
            let (x, y, pw, ph) = p.draw(&mut Canvas { px: &mut px, w, h }, &f);
            assert!(x + pw <= w && y + ph <= h && px.contains(&ACC));
            u.serve(&mut p);
            keys(&mut p, &[DOWN, DOWN]);
            crate::menu::diskanim::ppm("picker", &px, w, h);
        }
    }
}
