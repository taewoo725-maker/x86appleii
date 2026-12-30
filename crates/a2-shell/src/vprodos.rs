// made in Kim.T.W. 수정일 : 2026-12-30
//! 가상 하드: USB 폴더를 ProDOS 볼륨(65535 블록)으로 메모리에 만들고, 쓴 것을 폴더에 되돌린다.
//! 방식은 X86MSX 의 가상 하드(`msx-core/vfat.rs`)와 같다: 새 폴더는 만들고, 바뀐 파일은 통째로 다시 쓰고, 없어진 파일은 **맨 끝에** 지운다.
//! 폴더는 지우지 않는다. 읽다가 이상하거나 쓰기에 실패하면, 또 볼륨을 새로 포맷했으면 아무 파일도 지우지 않는다.

use a2_core::hdd::MAX_BLOCKS;

/// 볼륨 블록 수와 바이트 수
pub const BLOCKS: usize = MAX_BLOCKS as usize;
pub const IMAGE: usize = BLOCKS * 512;
/// 파일·폴더 최대 수
pub const ENTRIES: usize = 2048;
const REC: usize = 160;
/// 항목 표의 크기
pub const RECORDS: usize = ENTRIES * REC;
/// 파일 하나의 최대 크기 (ProDOS 한도 16 MB). 작업 자리도 이만큼
pub const SCRATCH: usize = 0xFF_FFFF;
/// 폴더를 가상 하드로 표시하는 파일 (Apple 에는 안 보임)
pub const MARKER: &str = "X86APPLE.VHD";

const PATH: usize = 256;
/// 호스트 이름의 최대 바이트
const HOST: usize = 120;
const PER_BLOCK: usize = 13;
const ENTRY: usize = 39;
const BITMAP_BLOCKS: usize = BLOCKS.div_ceil(4096);
/// 폴더마다 Apple 이 새로 만들 여유 (볼륨 폴더는 늘릴 수 없다)
const SPARE: usize = 26;

/// 우리 부팅 블록 (Apple 코드 아님): 볼륨 폴더에서 `PRODOS` 를 찾아 `$2000` 에 읽고 넘긴다
#[rustfmt::skip]
const BOOT: [u8; 255] = [
    0x01, 0x86, 0x43, 0x8A, 0x4A, 0x4A, 0x4A, 0x4A, 0x09, 0xC0, 0x85, 0x49, 0xA9, 0xFF, 0x85, 0x48, 0xA0, 0x00, 0xB1, 0x48, 0x85, 0x48, 0xA9, 0x01, 0x85, 0x42, 0xA9, 0x02, 0x85, 0x46, 0xA9, 0x00, 0x85, 0x47, 0xA9, 0x00, 0x85, 0x44, 0xA9, 0x0A, 0x85, 0x45, 0x20, 0xE7, 0x08, 0xB0, 0x4C, 0xA9, 0x04, 0x85, 0x4A, 0xA9, 0x0A, 0x85, 0x4B, 0xA9, 0x0D, 0x85, 0x4C, 0xA0, 0x00, 0xB1, 0x4A, 0x29, 0xF0, 0xF0, 0x1B, 0xC9, 0xE0, 0xB0, 0x17, 0xB1, 0x4A, 0x29, 0x0F, 0xC9, 0x06, 0xD0, 0x0F, 0xA0, 0x06, 0xB1, 0x4A, 0xD9, 0xE9, 0x08, 0xD0, 0x06, 0x88, 0xD0, 0xF6, 0x4C, 0x8B, 0x08, 0xA5, 0x4A, 0x18, 0x69, 0x27, 0x85, 0x4A, 0x90, 0x02, 0xE6, 0x4B, 0xC6, 0x4C, 0xD0, 0xCE, 0xAD, 0x02, 0x0A, 0x85, 0x46, 0xAD, 0x03, 0x0A, 0x85, 0x47, 0x05, 0x46, 0xD0, 0xA7, 0xA0, 0x00, 0xB9, 0xF0, 0x08, 0xF0, 0x06, 0x99, 0xD0, 0x07, 0xC8, 0xD0, 0xF5, 0x4C, 0x88, 0x08, 0xA0, 0x00, 0xB1, 0x4A, 0x29, 0xF0, 0x85, 0x4D, 0xA0, 0x11, 0xB1, 0x4A, 0x85, 0x46, 0xC8, 0xB1, 0x4A, 0x85, 0x47, 0xA9, 0x00, 0x85, 0x44, 0xA5, 0x4D, 0xC9, 0x10, 0xD0, 0x0C, 0xA9, 0x20, 0x85, 0x45, 0x20, 0xE7, 0x08, 0xB0, 0xCA, 0x4C, 0xE2, 0x08, 0xA9, 0x0C, 0x85, 0x45, 0x20, 0xE7, 0x08, 0xB0, 0xBE, 0xA9, 0x20, 0x85, 0x45, 0xA9, 0x00, 0x85, 0x4C, 0xA4, 0x4C, 0xB9, 0x00, 0x0C, 0x85, 0x46, 0xB9, 0x00, 0x0D, 0x85, 0x47, 0x05, 0x46, 0xF0, 0x0D, 0x20, 0xE7, 0x08, 0xB0, 0xA1, 0xE6, 0x45, 0xE6, 0x45, 0xE6, 0x4C, 0xD0, 0xE3, 0xA6, 0x43, 0x4C, 0x00, 0x20, 0x6C, 0x48, 0x00, 0x50, 0x52, 0x4F, 0x44, 0x4F, 0x53, 0xCE, 0xCF, 0xA0, 0xD0, 0xD2, 0xCF, 0xC4, 0xCF, 0xD3, 0xA0, 0xC6, 0xC9, 0xCC, 0xC5, 0x00,
];

/// 폴더를 읽고 쓰는 쪽 (USB)
pub trait Host {
    /// 항목마다 (이름, 크기, 폴더인가)
    fn list(&mut self, dir: &str, each: &mut dyn FnMut(&str, u64, bool)) -> bool;
    /// 파일 전체를 `buf` 에
    fn read(&mut self, path: &str, buf: &mut [u8]) -> Option<usize>;
    fn write(&mut self, path: &str, data: &[u8]) -> bool;
    fn mkdir(&mut self, path: &str) -> bool;
    fn remove(&mut self, path: &str) -> bool;
}

/// 되돌려 쓰기의 결과
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Sync {
    pub written: u32,
    pub removed: u32,
    /// 무언가 실패했거나 읽지 못함 (이때는 지우지 않음)
    pub failed: bool,
    /// 지울 것이 있었지만 안전을 위해 지우지 않음
    pub kept: bool,
}

/// 쓸 자리: 이미지(`IMAGE`), 항목 표(`RECORDS`), 작업 자리(`SCRATCH`)
pub struct Volume<'a> {
    pub img: &'a mut [u8],
    rec: &'a mut [u8],
    scratch: &'a mut [u8],
    /// 항목 표에서 쓴 칸의 끝
    top: usize,
    /// 다음에 줄 블록
    free: usize,
}

/// 길이가 정해진 경로
#[derive(Clone, Copy)]
struct Text {
    b: [u8; PATH],
    n: usize,
}

impl Text {
    fn new(s: &str) -> Option<Self> {
        let mut t = Self { b: [0; PATH], n: 0 };
        t.push(s).then_some(t)
    }
    fn push(&mut self, s: &str) -> bool {
        let ok = self.n + s.len() <= PATH;
        if ok {
            self.b[self.n..self.n + s.len()].copy_from_slice(s.as_bytes());
            self.n += s.len();
        }
        ok
    }
    fn join(&self, name: &str) -> Option<Self> {
        let mut t = *self;
        (t.push("/") && t.push(name)).then_some(t)
    }
    fn get(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
    }
}

/// ProDOS 이름 (15자)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Pname {
    b: [u8; 15],
    n: usize,
}

impl Pname {
    /// 쓸 수 없는 글자는 `.`, 글자로 시작하지 않으면 앞에 `X`
    fn from(host: &str) -> Self {
        let mut p = Self { b: [0; 15], n: 0 };
        for c in host.chars() {
            if p.n == 0 && !c.is_ascii_alphabetic() {
                p.b[0] = b'X';
                p.n = 1;
            }
            if p.n == 15 {
                break;
            }
            p.b[p.n] = if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() as u8 } else { b'.' };
            p.n += 1;
        }
        if p.n == 0 {
            (p.b[0], p.n) = (b'X', 1);
        }
        p
    }
    /// 겹치면 뒤에 `.2`, `.3` …
    fn numbered(mut self, k: usize) -> Self {
        let mut digits = [0u8; 4];
        let (mut v, mut len) = (k, 0);
        while v > 0 && len < 4 {
            digits[len] = b'0' + (v % 10) as u8;
            (v, len) = (v / 10, len + 1);
        }
        let at = self.n.min(15 - len - 1);
        self.b[at] = b'.';
        for i in 0..len {
            self.b[at + 1 + i] = digits[len - 1 - i];
        }
        self.n = at + 1 + len;
        self
    }
    fn get(&self) -> &[u8] {
        &self.b[..self.n]
    }
    fn str(&self) -> &str {
        core::str::from_utf8(self.get()).unwrap_or("")
    }
}

fn ends(s: &str, e: &str) -> bool {
    s.len() >= e.len() && s.as_bytes()[s.len() - e.len()..].eq_ignore_ascii_case(e.as_bytes())
}

/// 이름으로 정하는 (종류, 보조 값)
fn guess(name: &str) -> (u8, u16) {
    if name.eq_ignore_ascii_case("PRODOS") || ends(name, ".SYSTEM") {
        (0xFF, 0x2000)
    } else if ends(name, ".SYS16") {
        (0xB3, 0)
    } else if ends(name, ".TXT") {
        (0x04, 0)
    } else if ends(name, ".BAS") {
        (0xFC, 0x0801)
    } else {
        (0x06, 0x2000)
    }
}

/// `이름#TTAAAA` (CiderPress 가 쓰는 표시) → (이름, 종류, 보조 값)
fn tagged(host: &str) -> (&str, u8, u16) {
    let b = host.as_bytes();
    if b.len() > 7 && b[b.len() - 7] == b'#' && b[b.len() - 6..].iter().all(u8::is_ascii_hexdigit) {
        let at = b.len() - 7;
        let kind = u8::from_str_radix(&host[at + 1..at + 3], 16).unwrap_or(6);
        let aux = u16::from_str_radix(&host[at + 3..], 16).unwrap_or(0);
        (&host[..at], kind, aux)
    } else {
        let (kind, aux) = guess(host);
        (host, kind, aux)
    }
}

/// Apple 이 만든(종류가 바뀐) 파일의 USB 이름
fn host_name(name: &str, kind: u8, aux: u16) -> Text {
    let mut t = Text { b: [0; PATH], n: 0 };
    t.push(name);
    if guess(name) != (kind, aux) {
        const HEX: &[u8] = b"0123456789ABCDEF";
        let tag = [b'#', HEX[usize::from(kind >> 4)], HEX[usize::from(kind & 15)], HEX[usize::from(aux >> 12)], HEX[usize::from(aux >> 8 & 15)], HEX[usize::from(aux >> 4 & 15)], HEX[usize::from(aux & 15)]];
        t.push(core::str::from_utf8(&tag).unwrap_or(""));
    }
    t
}

fn hash(d: &[u8]) -> u64 {
    d.iter().fold(0xCBF2_9CE4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3))
}

/// 항목 표의 한 칸
#[derive(Clone, Copy)]
struct Rec {
    used: bool,
    dir: bool,
    /// 이번 되돌려 쓰기에서 봄
    seen: bool,
    kind: u8,
    aux: u16,
    /// 윗 폴더의 칸 + 1 (0 = 볼륨)
    parent: u16,
    len: u32,
    hash: u64,
    name: Pname,
    host: [u8; HOST],
    host_n: usize,
}

impl Rec {
    fn host(&self) -> &str {
        core::str::from_utf8(&self.host[..self.host_n]).unwrap_or("")
    }
    fn set_host(&mut self, s: &str) -> bool {
        let ok = s.len() <= HOST;
        if ok {
            self.host[..s.len()].copy_from_slice(s.as_bytes());
            self.host_n = s.len();
        }
        ok
    }
    fn blank() -> Self {
        Self { used: true, dir: false, seen: false, kind: 0, aux: 0, parent: 0, len: 0, hash: 0, name: Pname::from(""), host: [0; HOST], host_n: 0 }
    }
}

impl<'a> Volume<'a> {
    pub fn new(img: &'a mut [u8], rec: &'a mut [u8], scratch: &'a mut [u8]) -> Self {
        Self { img, rec, scratch, top: 0, free: 0 }
    }

    fn get(&self, i: usize) -> Rec {
        let b = &self.rec[i * REC..][..REC];
        let mut r = Rec::blank();
        (r.used, r.dir, r.seen, r.kind) = (b[0] & 1 != 0, b[0] & 2 != 0, b[0] & 4 != 0, b[1]);
        r.aux = u16::from_le_bytes([b[2], b[3]]);
        r.parent = u16::from_le_bytes([b[4], b[5]]);
        r.len = u32::from_le_bytes([b[6], b[7], b[8], b[9]]);
        r.hash = u64::from_le_bytes([b[10], b[11], b[12], b[13], b[14], b[15], b[16], b[17]]);
        r.name.n = usize::from(b[18]).min(15);
        r.name.b.copy_from_slice(&b[19..34]);
        r.host_n = usize::from(b[34]).min(HOST);
        r.host.copy_from_slice(&b[35..35 + HOST]);
        r
    }

    fn put(&mut self, i: usize, r: &Rec) {
        let b = &mut self.rec[i * REC..][..REC];
        b[0] = u8::from(r.used) | u8::from(r.dir) << 1 | u8::from(r.seen) << 2;
        b[1] = r.kind;
        b[2..4].copy_from_slice(&r.aux.to_le_bytes());
        b[4..6].copy_from_slice(&r.parent.to_le_bytes());
        b[6..10].copy_from_slice(&r.len.to_le_bytes());
        b[10..18].copy_from_slice(&r.hash.to_le_bytes());
        b[18] = r.name.n as u8;
        b[19..34].copy_from_slice(&r.name.b);
        b[34] = r.host_n as u8;
        b[35..35 + HOST].copy_from_slice(&r.host);
        self.top = self.top.max(i + 1);
    }

    fn find(&self, parent: u16, name: &Pname) -> Option<usize> {
        (0..self.top).find(|&i| {
            let r = self.get(i);
            r.used && r.parent == parent && r.name == *name
        })
    }

    /// 칸 `i` 의 USB 경로 (`root` 부터)
    fn path(&self, root: &str, i: usize) -> Option<Text> {
        let mut chain = [0usize; 24];
        let (mut n, mut at) = (0, i + 1);
        while at != 0 {
            *chain.get_mut(n)? = at - 1;
            (n, at) = (n + 1, usize::from(self.get(at - 1).parent));
        }
        let mut t = Text::new(root)?;
        for &j in chain[..n].iter().rev() {
            t = t.join(self.get(j).host())?;
        }
        Some(t)
    }

    fn alloc(&mut self, n: usize) -> Option<usize> {
        let at = self.free;
        (at + n <= BLOCKS).then(|| {
            self.free += n;
            at
        })
    }

    fn word(&self, at: usize) -> usize {
        usize::from(u16::from_le_bytes([self.img[at], self.img[at + 1]]))
    }

    fn set_word(&mut self, at: usize, v: usize) {
        self.img[at..at + 2].copy_from_slice(&(v as u16).to_le_bytes());
    }

    fn children(&self, parent: u16) -> usize {
        (0..self.top).filter(|&i| self.get(i).used && self.get(i).parent == parent).count()
    }

    /// 폴더 `root` 로 볼륨을 만든다. `name` = 볼륨 이름
    pub fn build(&mut self, host: &mut dyn Host, root: &str, name: &str) -> Result<(), &'static str> {
        self.img.fill(0);
        self.rec.fill(0);
        self.top = 0;
        self.scan(host, root)?;
        self.img[..BOOT.len()].copy_from_slice(&BOOT);
        let root_blocks = (self.children(0) + 1 + SPARE).div_ceil(PER_BLOCK).max(4);
        let bitmap = 2 + root_blocks;
        self.free = bitmap + BITMAP_BLOCKS;
        self.directory(host, root, 0, 2, root_blocks)?;
        // 볼륨 머리
        let vol = Pname::from(name);
        let at = 2 * 512 + 4;
        self.img[at] = 0xF0 | vol.n as u8;
        self.img[at + 1..at + 1 + vol.n].copy_from_slice(vol.get());
        (self.img[at + 30], self.img[at + 31], self.img[at + 32]) = (0xC3, ENTRY as u8, PER_BLOCK as u8);
        self.set_word(at + 33, self.children(0));
        self.set_word(at + 35, bitmap);
        self.set_word(at + 37, BLOCKS);
        for b in self.free..BLOCKS {
            self.img[bitmap * 512 + b / 8] |= 0x80 >> (b % 8);
        }
        Ok(())
    }

    /// 폴더를 넓이 먼저 훑어 항목 표를 채운다
    fn scan(&mut self, host: &mut dyn Host, root: &str) -> Result<(), &'static str> {
        let mut next = 0;
        let mut dir = 0u16;
        loop {
            let path = if dir == 0 { Text::new(root) } else { self.path(root, usize::from(dir) - 1) }.ok_or("폴더 경로가 너무 깁니다")?;
            let mut full = false;
            // 이 폴더에서 겹친 이름마다 다음에 붙일 번호
            let mut numbers: [Option<(Pname, usize)>; 8] = [None; 8];
            let mut turn = 0;
            let ok = host.list(path.get(), &mut |n, size, is_dir| {
                if n.starts_with('.') || n.eq_ignore_ascii_case(MARKER) || n.eq_ignore_ascii_case("X86MSX.VHD") {
                    return;
                }
                let mut r = Rec::blank();
                // 너무 큰 파일·너무 긴 이름은 손대지 않는다
                if !r.set_host(n) || (!is_dir && size > SCRATCH as u64) {
                    return;
                }
                if self.top == ENTRIES {
                    full = true;
                    return;
                }
                let (stem, kind, aux) = if is_dir { (n, 0x0F, 0) } else { tagged(n) };
                (r.dir, r.kind, r.aux, r.parent, r.len) = (is_dir, kind, aux, dir, if is_dir { 0 } else { size as u32 });
                let base = Pname::from(stem);
                r.name = base;
                // 같은 꼴의 이름이 많으면(한글은 모두 `.`) 지난 번호부터: 2 부터 다시 세면 파일 수의 세제곱이 된다
                let slot = numbers.iter().position(|x| x.is_some_and(|(n, _)| n == base));
                let mut k = slot.and_then(|i| numbers[i]).map_or(2, |(_, k)| k);
                let taken = self.find(dir, &r.name).is_some();
                if taken {
                    r.name = base.numbered(k);
                    while self.find(dir, &r.name).is_some() {
                        k += 1;
                        r.name = base.numbered(k);
                    }
                    let i = slot.unwrap_or_else(|| {
                        turn = (turn + 1) % numbers.len();
                        turn
                    });
                    numbers[i] = Some((base, k + 1));
                }
                self.put(self.top, &r);
            });
            if !ok {
                return Err("폴더를 읽지 못했습니다");
            }
            if full {
                return Err("파일이 너무 많습니다 (2048개까지)");
            }
            while next < self.top && !self.get(next).dir {
                next += 1;
            }
            if next == self.top {
                return Ok(());
            }
            dir = next as u16 + 1;
            next += 1;
        }
    }

    /// 폴더 하나의 항목과 파일 내용을 블록에 놓는다. `key` 부터 `blocks` 블록이 이 폴더
    fn directory(&mut self, host: &mut dyn Host, root: &str, parent: u16, key: usize, blocks: usize) -> Result<(), &'static str> {
        const FULL: &str = "가상 하드 용량(32 MB)이 모자랍니다";
        for i in 0..blocks {
            let at = (key + i) * 512;
            self.set_word(at, if i == 0 { 0 } else { key + i - 1 });
            self.set_word(at + 2, if i + 1 == blocks { 0 } else { key + i + 1 });
        }
        let mut slot = 1;
        for i in 0..self.top {
            let mut r = self.get(i);
            if !r.used || r.parent != parent {
                continue;
            }
            let (storage, first, used);
            if r.dir {
                let count = self.children(i as u16 + 1);
                let n = (count + 1 + SPARE).div_ceil(PER_BLOCK);
                first = self.alloc(n).ok_or(FULL)?;
                (storage, used) = (0xD, n);
                r.len = (n * 512) as u32;
                let at = first * 512 + 4;
                self.img[at] = 0xE0 | r.name.n as u8;
                self.img[at + 1..at + 1 + r.name.n].copy_from_slice(r.name.get());
                self.img[at + 16] = 0x75;
                (self.img[at + 30], self.img[at + 31], self.img[at + 32]) = (0xC3, ENTRY as u8, PER_BLOCK as u8);
                self.set_word(at + 33, count);
                self.set_word(at + 35, key + slot / PER_BLOCK);
                (self.img[at + 37], self.img[at + 38]) = ((slot % PER_BLOCK + 1) as u8, ENTRY as u8);
                self.directory(host, root, i as u16 + 1, first, n)?;
            } else {
                let len = r.len as usize;
                let data = len.div_ceil(512).max(1);
                let indexes = if data == 1 { 0 } else { data.div_ceil(256) };
                let master = usize::from(data > 256);
                first = self.alloc(master + indexes + data).ok_or(FULL)?;
                let start = first + master + indexes;
                let path = self.path(root, i).ok_or("폴더 경로가 너무 깁니다")?;
                if len > 0 && host.read(path.get(), &mut self.img[start * 512..][..len]) != Some(len) {
                    return Err("파일을 읽지 못했습니다");
                }
                r.hash = hash(&self.img[start * 512..][..len]);
                for b in 0..if indexes == 0 { 0 } else { data } {
                    let at = (first + master + b / 256) * 512 + b % 256;
                    (self.img[at], self.img[at + 256]) = ((start + b) as u8, ((start + b) >> 8) as u8);
                }
                for x in 0..if master == 1 { indexes } else { 0 } {
                    let at = first * 512 + x;
                    (self.img[at], self.img[at + 256]) = ((first + 1 + x) as u8, ((first + 1 + x) >> 8) as u8);
                }
                storage = 1 + usize::from(indexes > 0) + master;
                used = master + indexes + data;
            }
            self.put(i, &r);
            let at = (key + slot / PER_BLOCK) * 512 + 4 + slot % PER_BLOCK * ENTRY;
            self.img[at] = (storage << 4) as u8 | r.name.n as u8;
            self.img[at + 1..at + 1 + r.name.n].copy_from_slice(r.name.get());
            self.img[at + 16] = r.kind;
            self.set_word(at + 17, first);
            self.set_word(at + 19, used);
            self.img[at + 21..at + 24].copy_from_slice(&r.len.to_le_bytes()[..3]);
            self.img[at + 30] = 0xC3;
            self.set_word(at + 31, usize::from(r.aux));
            self.set_word(at + 37, key);
            slot += 1;
        }
        Ok(())
    }

    /// 볼륨 이름 (되돌려 쓰기 전에 다시 포맷했는지 보는 데 씀)
    pub fn name(&self) -> ([u8; 15], usize) {
        let at = 2 * 512 + 4;
        let n = usize::from(self.img[at] & 15);
        let mut b = [0; 15];
        b[..n].copy_from_slice(&self.img[at + 1..at + 1 + n]);
        (b, if self.img[at] >> 4 == 0xF { n } else { 0 })
    }

    /// 색인을 따라 파일 내용을 작업 자리에 모은다
    fn gather(&mut self, storage: u8, key: usize, len: usize) -> bool {
        if !(1..=3).contains(&storage) || len > SCRATCH || key >= BLOCKS {
            return false;
        }
        for b in 0..len.div_ceil(512) {
            let mut index = if storage == 1 { 0 } else { key };
            if storage == 3 {
                index = usize::from(self.img[key * 512 + b / 256]) | usize::from(self.img[key * 512 + 256 + b / 256]) << 8;
            }
            let block = match storage {
                1 if b == 0 => key,
                1 => return false,
                2 if b >= 256 => return false,
                _ if index == 0 => 0, // 빈 자리(sparse)
                _ if index >= BLOCKS => return false,
                _ => usize::from(self.img[index * 512 + b % 256]) | usize::from(self.img[index * 512 + 256 + b % 256]) << 8,
            };
            if block >= BLOCKS {
                return false;
            }
            let n = (len - b * 512).min(512);
            if block == 0 {
                self.scratch[b * 512..][..n].fill(0);
            } else {
                self.scratch[b * 512..][..n].copy_from_slice(&self.img[block * 512..][..n]);
            }
        }
        true
    }

    /// 볼륨 전체의 지문 (FNV-1a). 상태 저장 때와 같은 볼륨인지 본다. 0 은 "없음"이라 내지 않는다
    pub fn fingerprint(&self) -> u64 {
        let h = self.img.as_chunks::<8>().0.iter().fold(0xCBF2_9CE4_8422_2325u64, |h, w| (h ^ u64::from_le_bytes(*w)).wrapping_mul(0x0100_0000_01B3));
        h.max(1)
    }

    /// Apple 이 쓴 것을 폴더에 되돌린다. `name` = [`Volume::build`] 직후의 [`Volume::name`]
    pub fn sync(&mut self, host: &mut dyn Host, root: &str, name: ([u8; 15], usize)) -> Sync {
        let mut s = Sync::default();
        if self.name() != name || name.1 == 0 {
            // 다른 볼륨(포맷·덮어쓰기): 폴더를 건드리지 않는다
            s.kept = true;
            return s;
        }
        for i in 0..self.top {
            let mut r = self.get(i);
            r.seen = false;
            self.put(i, &r);
        }
        let files_before = (0..self.top).filter(|&i| self.get(i).used && !self.get(i).dir).count();
        let mut budget = ENTRIES * 2;
        self.walk(host, root, 2, 0, 0, &mut budget, &mut s);
        let gone = |v: &Self, i: usize| {
            let r = v.get(i);
            r.used && !r.seen
        };
        let lost = (0..self.top).filter(|&i| gone(self, i) && !self.get(i).dir).count();
        // 지우기는 맨 끝에. 실패가 있었거나 파일이 통째로 사라졌으면 지우지 않는다
        if s.failed || (lost >= 2 && lost == files_before) {
            s.kept |= lost > 0;
            return s;
        }
        for i in 0..self.top {
            if gone(self, i) && !self.get(i).dir {
                match self.path(root, i) {
                    Some(p) if host.remove(p.get()) => s.removed += 1,
                    _ => s.failed = true,
                }
            }
        }
        if !s.failed {
            for i in 0..self.top {
                if gone(self, i) {
                    let mut r = self.get(i);
                    r.used = false;
                    self.put(i, &r);
                }
            }
        }
        s
    }

    #[allow(clippy::too_many_arguments)]
    fn walk(&mut self, host: &mut dyn Host, root: &str, key: usize, parent: u16, depth: usize, budget: &mut usize, s: &mut Sync) {
        let mut block = key;
        let mut first = true;
        while block != 0 {
            if block >= BLOCKS || *budget == 0 || depth > 20 {
                s.failed = true;
                return;
            }
            *budget -= 1;
            for slot in usize::from(first)..PER_BLOCK {
                let at = block * 512 + 4 + slot * ENTRY;
                let (storage, len) = (self.img[at] >> 4, usize::from(self.img[at] & 15));
                if storage == 0 {
                    continue;
                }
                let mut name = Pname { b: [0; 15], n: len };
                name.b[..len].copy_from_slice(&self.img[at + 1..at + 1 + len]);
                let ok_name = len > 0 && name.get()[0].is_ascii_alphabetic() && name.get().iter().all(|c| c.is_ascii_alphanumeric() || *c == b'.');
                if !ok_name {
                    s.failed = true;
                    continue;
                }
                name.b[..len].make_ascii_uppercase();
                let kind = self.img[at + 16];
                let start = self.word(at + 17);
                let eof = usize::from(self.img[at + 21]) | usize::from(self.img[at + 22]) << 8 | usize::from(self.img[at + 23]) << 16;
                let aux = self.word(at + 31) as u16;
                let is_dir = storage == 0xD;
                let found = self.find(parent, &name).filter(|&i| self.get(i).dir == is_dir);
                let new = found.is_none();
                let Some(i) = found.or_else(|| (0..ENTRIES).find(|&i| i >= self.top || !self.get(i).used)) else {
                    s.failed = true;
                    return;
                };
                let old = (!new).then(|| self.path(root, i)).flatten();
                let mut r = if new { Rec::blank() } else { self.get(i) };
                (r.seen, r.dir, r.parent, r.name) = (true, is_dir, parent, name);
                if is_dir {
                    if new {
                        (r.kind, r.aux) = (0x0F, 0);
                        r.set_host(name.str());
                    }
                    self.put(i, &r);
                    let Some(p) = self.path(root, i) else {
                        s.failed = true;
                        continue;
                    };
                    if new && !host.mkdir(p.get()) {
                        s.failed = true;
                        continue;
                    }
                    self.walk(host, root, start, i as u16 + 1, depth + 1, budget, s);
                    continue;
                }
                // 확장 파일(GS/OS 의 리소스 갈래)처럼 모르는 것은 그대로 둔다
                if !self.gather(storage, start, eof) {
                    if !new {
                        self.put(i, &r);
                    }
                    s.failed |= storage != 5;
                    continue;
                }
                let h = hash(&self.scratch[..eof]);
                let retyped = !new && (r.kind, r.aux) != (kind, aux);
                if new || retyped || h != r.hash || eof != r.len as usize {
                    if new || retyped {
                        r.set_host(host_name(name.str(), kind, aux).get());
                    }
                    (r.kind, r.aux) = (kind, aux);
                    self.put(i, &r);
                    let data = core::mem::take(&mut self.scratch);
                    let p = self.path(root, i);
                    let done = p.is_some_and(|p| host.write(p.get(), &data[..eof]));
                    self.scratch = data;
                    if done {
                        (r.len, r.hash) = (eof as u32, h);
                        s.written += 1;
                        // 종류가 바뀌어 이름이 달라졌으면 옛 이름을 지운다
                        if let (Some(old), Some(p)) = (old, p)
                            && !old.get().eq_ignore_ascii_case(p.get())
                            && !host.remove(old.get())
                        {
                            s.failed = true;
                        }
                    } else {
                        s.failed = true;
                        // 다음에 다시 쓴다
                        r.hash = !h;
                    }
                }
                self.put(i, &r);
            }
            first = false;
            block = self.word(block * 512 + 2);
        }
    }
}

#[cfg(test)]
mod tests;
