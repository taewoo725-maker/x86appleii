// made in Kim.T.W. 수정일 : 2026-12-27
//! 디스크 이미지 속을 읽어 파일 시스템 종류(DOS 3.3 · ProDOS · UCSD Pascal · CP/M)를 가린다. 하드웨어에 닿지 않음.
//!
//! 파일을 통째로 읽지 않는다: [`Probe::want`] 가 다음에 읽을 자리를 말하고 [`Probe::feed`] 로 받는다 (1~4번).
//! 140 KB 이미지는 확장자의 섹터 순서로 먼저 보고, 아니면 다른 순서로도 본다 (이름과 속이 다른 파일이 흔함).

use a2_core::nib::{self, DOS_SKEW, DSK_SIZE, NIB_SIZE, Order, PRODOS_SKEW, TRACK_LEN};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Dos,
    Prodos,
    Pascal,
    Cpm,
    /// 알 수 없음 (화면에는 `-`)
    Unknown,
}

impl Kind {
    pub const ALL: [Self; 5] = [Self::Dos, Self::Prodos, Self::Pascal, Self::Cpm, Self::Unknown];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dos => "DOS",
            Self::Prodos => "ProDOS",
            Self::Pascal => "Pascal",
            Self::Cpm => "CP/M",
            Self::Unknown => "-",
        }
    }

    /// [`Kind::ALL`] 안의 차례
    pub fn index(self) -> usize {
        self as usize
    }
}

/// 섹터 이미지의 한 트랙
const TRACK: usize = 4096;
/// 읽어 두는 트랙: 부트·볼륨 목록, CP/M 목록, DOS 목록
const TRACKS: [usize; 3] = [0, 3, 17];
/// 한 번에 읽는 가장 긴 길이
pub const READ_MAX: usize = TRACK_LEN;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Form {
    /// `.2mg` 머리를 아직 안 읽음
    Header,
    /// 섹터 이미지 140 KB
    Sectors(Order),
    /// 니블 트랙
    Nibbles,
    /// 블록 차례의 이미지 (하드 디스크·800 KB)
    Blocks,
}

/// 파일 하나를 가리는 일
pub struct Probe {
    form: Form,
    /// 자료가 시작하는 자리
    base: u64,
    size: u64,
    step: usize,
    /// [`TRACKS`] 의 트랙들 (니블은 DOS 순서로 풀어 둠, 못 읽은 섹터는 0)
    buf: [[u8; TRACK]; 3],
    done: Option<(Kind, Order)>,
}

fn ends(name: &str, ext: &str) -> bool {
    let (n, e) = (name.as_bytes(), ext.as_bytes());
    n.len() > e.len() && n[n.len() - e.len()..].eq_ignore_ascii_case(e)
}

fn word(d: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([d[at], d[at + 1]])
}

fn long(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

impl Probe {
    pub fn new(name: &str, size: u64) -> Self {
        let form = if ends(name, ".2mg") || ends(name, ".2img") {
            Form::Header
        } else if size == NIB_SIZE as u64 && ends(name, ".nib") {
            Form::Nibbles
        } else if size == DSK_SIZE as u64 {
            Form::Sectors(if ends(name, ".dsk") || ends(name, ".do") { Order::Dos } else { Order::Prodos })
        } else {
            Form::Blocks
        };
        let mut p = Self { form, base: 0, size, step: 0, buf: [[0; TRACK]; 3], done: None };
        // `.woz` 는 비트 줄이라 속을 가리지 않는다
        if ends(name, ".woz") {
            p.unknown();
        }
        p.check_size();
        p
    }

    fn unknown(&mut self) {
        self.done = Some((Kind::Unknown, self.order()));
    }

    fn order(&self) -> Order {
        if let Form::Sectors(o) = self.form { o } else { Order::Dos }
    }

    /// 읽을 자리가 파일 밖이면 모르는 것으로
    fn check_size(&mut self) {
        if self.want().is_some_and(|(at, len)| at + len as u64 > self.size) {
            self.unknown();
        }
    }

    /// 다음에 읽을 (자리, 길이). 다 가렸으면 `None`
    pub fn want(&self) -> Option<(u64, usize)> {
        if self.done.is_some() {
            return None;
        }
        Some(match self.form {
            Form::Header => (0, 64),
            Form::Blocks => (self.base + 1024, 512),
            Form::Sectors(_) => (self.base + (TRACKS[self.step] * TRACK) as u64, TRACK),
            Form::Nibbles => (self.base + (TRACKS[self.step] * TRACK_LEN) as u64, TRACK_LEN),
        })
    }

    /// [`Probe::want`] 가 말한 자료. 모자라면 모르는 것으로 끝낸다
    pub fn feed(&mut self, d: &[u8]) {
        let Some((_, len)) = self.want() else { return };
        if d.len() < len {
            self.unknown();
            return;
        }
        match self.form {
            Form::Header => {
                if &d[..4] != b"2IMG" {
                    self.unknown();
                    return;
                }
                let (format, at, length) = (long(d, 0x0C), long(d, 0x18), long(d, 0x1C));
                self.base = u64::from(at);
                let floppy = length as usize == DSK_SIZE || self.size.saturating_sub(self.base) == DSK_SIZE as u64;
                self.form = match format {
                    0 if floppy => Form::Sectors(Order::Dos),
                    1 if floppy => Form::Sectors(Order::Prodos),
                    1 => Form::Blocks,
                    2 => Form::Nibbles,
                    _ => {
                        self.unknown();
                        return;
                    }
                };
                self.check_size();
            }
            Form::Blocks => {
                let kind = if prodos(&d[..512]) {
                    Kind::Prodos
                } else if pascal(&d[..512]) {
                    Kind::Pascal
                } else {
                    Kind::Unknown
                };
                self.done = Some((kind, Order::Prodos));
            }
            Form::Sectors(_) => {
                self.buf[self.step].copy_from_slice(&d[..TRACK]);
                self.next();
            }
            Form::Nibbles => {
                let mut trk = [0; TRACK_LEN];
                trk.copy_from_slice(&d[..TRACK_LEN]);
                for (s, &at) in DOS_SKEW.iter().enumerate() {
                    if let Some((data, _)) = nib::read_phys(&trk, Some(TRACKS[self.step] as u8), s as u8) {
                        self.buf[self.step][usize::from(at) * 256..][..256].copy_from_slice(&data);
                    }
                }
                self.next();
            }
        }
    }

    pub fn kind(&self) -> Option<Kind> {
        self.done.map(|d| d.0)
    }

    fn next(&mut self) {
        self.step += 1;
        let own = self.order();
        let orders = [own, if own == Order::Dos { Order::Prodos } else { Order::Dos }];
        let orders = if self.form == Form::Nibbles { &orders[..1] } else { &orders[..] };
        if self.step == 1 {
            for &o in orders {
                let b = self.block2(o);
                if prodos(&b) {
                    self.done = Some((Kind::Prodos, o));
                    return;
                }
                if pascal(&b) {
                    self.done = Some((Kind::Pascal, o));
                    return;
                }
            }
        }
        if self.step < TRACKS.len() {
            return;
        }
        // VTOC(섹터 0)는 두 순서에서 같은 자리다. 순서는 목록 섹터가 이어지는 모양으로 안다
        if vtoc(&self.buf[2][..256]) {
            let o = orders.iter().copied().find(|&o| self.catalog_chain(o)).unwrap_or(own);
            self.done = Some((Kind::Dos, o));
            return;
        }
        for &o in orders {
            if self.cpm(o) {
                self.done = Some((Kind::Cpm, o));
                return;
            }
        }
        self.unknown();
    }

    /// 물리 섹터 `p` (트랙은 [`TRACKS`] 의 차례)
    fn phys(&self, t: usize, p: usize, o: Order) -> &[u8] {
        let skew = if o == Order::Dos { &DOS_SKEW } else { &PRODOS_SKEW };
        &self.buf[t][usize::from(skew[p]) * 256..][..256]
    }

    /// ProDOS·Pascal 의 볼륨 목록이 있는 블록 2
    fn block2(&self, o: Order) -> [u8; 512] {
        let mut b = [0; 512];
        for half in 0..2 {
            let p = PRODOS_SKEW.iter().position(|&s| s == 4 + half as u8).unwrap_or(0);
            b[half * 256..][..256].copy_from_slice(self.phys(0, p, o));
        }
        b
    }

    /// 목록 섹터 15 → 14 → 13 으로 이어지는지
    fn catalog_chain(&self, o: Order) -> bool {
        [15u8, 14, 13].iter().all(|&s| {
            let p = DOS_SKEW.iter().position(|&x| x == s).unwrap_or(0);
            self.phys(2, p, o)[1..3] == [17, s - 1]
        })
    }

    /// CP/M 목록 2 KB (트랙 3): 항목이 모두 말이 되고 하나는 쓰였거나, 전부 빈 표시
    fn cpm(&self, o: Order) -> bool {
        let (mut used, mut blank) = (0, true);
        for s in 0..8 {
            for e in self.phys(1, s * 3 % 16, o).chunks(32) {
                blank &= e.iter().all(|&b| b == 0xE5);
                if e[0] == 0xE5 {
                    continue;
                }
                let name = |b: &u8| (0x21..0x7F).contains(&(b & 0x7F)) || b & 0x7F == b' ';
                // 사용자 번호 0~15, CP/AM 은 31 에 시스템 파일을 둔다
                if e[0] > 31 || !e[1..12].iter().all(name) || e[1] & 0x7F == b' ' || e[12] > 31 || e[15] > 0x80 {
                    return false;
                }
                used += 1;
            }
        }
        used > 0 || blank
    }
}

/// ProDOS 볼륨 목록 블록: 앞 블록 없음, 볼륨 머리(F), 항목 39 바이트 × 13
fn prodos(b: &[u8]) -> bool {
    let n = usize::from(b[4] & 15);
    word(b, 0) == 0 && b[4] >> 4 == 0xF && n > 0 && (b[5] & 0x7F).is_ascii_alphabetic() && b[5..5 + n].iter().all(|c| c.is_ascii_alphanumeric() || *c == b'.') && b[0x23] == 0x27 && b[0x24] == 0x0D
}

/// UCSD Pascal 목록 블록: 블록 0~6 이 볼륨 자리, 이름 1~7자, 파일 77개까지
fn pascal(b: &[u8]) -> bool {
    let n = usize::from(b[6]);
    word(b, 0) == 0 && word(b, 2) == 6 && b[4] & 15 == 0 && (1..=7).contains(&n) && b[7..7 + n].iter().all(|c| (0x21..0x7F).contains(c)) && word(b, 14) > 6 && word(b, 16) <= 77
}

/// DOS 3.3 의 VTOC (트랙 17 섹터 0)
fn vtoc(v: &[u8]) -> bool {
    (1..50).contains(&v[1]) && v[2] < 16 && (1..=4).contains(&v[3]) && (35..=50).contains(&v[0x34]) && matches!(v[0x35], 13 | 16) && word(v, 0x36) == 256
}

/// 메모리에 있는 이미지를 바로 가린다: (종류, 섹터 순서)
pub fn identify(name: &str, image: &[u8]) -> (Kind, Order) {
    let mut p = Probe::new(name, image.len() as u64);
    while let Some((at, len)) = p.want() {
        p.feed(image.get(at as usize..at as usize + len).unwrap_or(&[]));
    }
    p.done.unwrap_or((Kind::Unknown, Order::Dos))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::newdisk;

    /// 한 순서의 140 KB 이미지를 다른 순서로
    pub fn reorder(img: &[u8], from: Order, to: Order) -> Vec<u8> {
        let skew = |o| if o == Order::Dos { &DOS_SKEW } else { &PRODOS_SKEW };
        let mut out = vec![0; DSK_SIZE];
        for t in 0..35 {
            for p in 0..16 {
                let (a, b) = ((t * 16 + usize::from(skew(from)[p])) * 256, (t * 16 + usize::from(skew(to)[p])) * 256);
                out[b..b + 256].copy_from_slice(&img[a..a + 256]);
            }
        }
        out
    }

    /// 종류마다 자기 순서의 이미지 하나씩
    pub fn samples() -> Vec<(Kind, Order, Vec<u8>)> {
        let mut dos = vec![0; DSK_SIZE];
        newdisk::make(newdisk::Kind::Dos, "A", &mut dos);
        let mut pro = vec![0; DSK_SIZE];
        newdisk::make(newdisk::Kind::Prodos, "A", &mut pro);
        let mut pas = vec![0; DSK_SIZE];
        let d = &mut pas[1024..];
        (d[2], d[6], d[14], d[15], d[16]) = (6, 6, 280u16 as u8, 1, 3);
        d[7..13].copy_from_slice(b"APPLE1");
        // CP/M: 파일 하나, 나머지는 빈 항목 (DOS 순서로 놓음)
        let mut cpm = vec![0; DSK_SIZE];
        for (s, p) in (0..8).map(|s| (s, s * 3 % 16)) {
            let at = (3 * 16 + usize::from(DOS_SKEW[p])) * 256;
            cpm[at..at + 256].fill(0xE5);
            if s == 0 {
                cpm[at..at + 32].fill(0);
                cpm[at + 1..at + 12].copy_from_slice(b"PIP     COM");
                cpm[at + 15] = 58;
            }
        }
        vec![(Kind::Dos, Order::Dos, dos), (Kind::Prodos, Order::Prodos, pro), (Kind::Pascal, Order::Prodos, pas), (Kind::Cpm, Order::Dos, cpm)]
    }

    #[test]
    fn four_kinds_in_both_orders_and_nib() {
        for (kind, order, img) in samples() {
            for (to, name) in [(Order::Dos, "a.dsk"), (Order::Prodos, "a.PO"), (Order::Dos, "a.do")] {
                let img = reorder(&img, order, to);
                assert_eq!(identify(name, &img), (kind, to), "{name}");
                // 이름과 속의 순서가 다른 파일도 종류와 순서를 안다
                let other = if to == Order::Dos { "b.po" } else { "b.dsk" };
                assert_eq!(identify(other, &img), (kind, to), "{other} {kind:?}");
            }
            let mut nibs = vec![0; NIB_SIZE];
            for (t, out) in nibs.as_chunks_mut::<TRACK_LEN>().0.iter_mut().enumerate() {
                nib::encode_image_track(&img, order, t, out);
            }
            assert_eq!(identify("a.nib", &nibs).0, kind);
        }
    }

    #[test]
    fn containers() {
        let head = |format: u32, len: usize| {
            let mut h = vec![0u8; 64];
            h[..4].copy_from_slice(b"2IMG");
            h[0x0C..0x10].copy_from_slice(&format.to_le_bytes());
            h[0x18] = 64;
            h[0x1C..0x20].copy_from_slice(&(len as u32).to_le_bytes());
            h
        };
        for (kind, order, img) in samples() {
            let mut f = head(u32::from(order == Order::Prodos), img.len());
            f.extend(&img);
            assert_eq!(identify("a.2MG", &f).0, kind);
        }
        // 큰 볼륨: 블록 2 가 1024 부터
        let mut big = vec![0; 819_200];
        big[..DSK_SIZE].copy_from_slice(&samples()[1].2);
        assert_eq!(identify("a.hdv", &big).0, Kind::Prodos);
        let mut f = head(1, big.len());
        f.extend(&big);
        assert_eq!(identify("a.2mg", &f).0, Kind::Prodos);
        assert_eq!(identify("a.2mg", &big).0, Kind::Unknown);
    }

    #[test]
    fn junk_is_unknown() {
        assert_eq!(identify("a.dsk", &vec![0; DSK_SIZE]).0, Kind::Unknown);
        assert_eq!(identify("a.dsk", &vec![0xFF; DSK_SIZE]).0, Kind::Unknown);
        let noise: Vec<u8> = (0..NIB_SIZE as u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        for (name, len) in [("a.dsk", DSK_SIZE), ("a.nib", NIB_SIZE), ("a.hdv", 2048), ("a.hdv", 512), ("a.2mg", 100), ("a.2mg", 10)] {
            assert_eq!(identify(name, &noise[..len]).0, Kind::Unknown, "{name} {len}");
        }
    }

    /// `A2_PROBE=폴더` 를 주면 그 폴더의 진짜 이미지를 가려 본다
    #[test]
    fn real_images() {
        let Ok(dir) = std::env::var("A2_PROBE") else { return };
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if let Ok(d) = std::fs::read(e.path()) {
                let name = e.file_name().into_string().unwrap();
                println!("{name}: {:?}", identify(&name, &d));
            }
        }
    }
}
