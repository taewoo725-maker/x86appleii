// made in Kim.T.W. 수정일 : 2026-12-29
extern crate std;
use super::*;
use a2_core::hdd::BlockIo;
use a2_core::machine::{Machine, System};
use std::boxed::Box;
use std::collections::BTreeMap;
use std::string::{String, ToString};
use std::{format, vec, vec::Vec};

/// 메모리에 있는 폴더 (값 `None` = 폴더)
#[derive(Default)]
struct Mem {
    files: BTreeMap<String, Option<Vec<u8>>>,
    fail_write: bool,
}

impl Host for Mem {
    fn list(&mut self, dir: &str, each: &mut dyn FnMut(&str, u64, bool)) -> bool {
        let prefix = format!("{dir}/");
        for (k, v) in &self.files {
            if let Some(n) = k.strip_prefix(&prefix)
                && !n.contains('/')
            {
                each(n, v.as_ref().map_or(0, |d| d.len() as u64), v.is_none());
            }
        }
        true
    }
    fn read(&mut self, path: &str, buf: &mut [u8]) -> Option<usize> {
        let d = self.files.get(path)?.as_ref()?;
        let n = d.len().min(buf.len());
        buf[..n].copy_from_slice(&d[..n]);
        Some(n)
    }
    fn write(&mut self, path: &str, data: &[u8]) -> bool {
        if !self.fail_write {
            self.files.insert(path.to_string(), Some(data.to_vec()));
        }
        !self.fail_write
    }
    fn mkdir(&mut self, path: &str) -> bool {
        self.files.insert(path.to_string(), None);
        true
    }
    fn remove(&mut self, path: &str) -> bool {
        self.files.remove(path).is_some()
    }
}

struct Buf(Vec<u8>, Vec<u8>, Vec<u8>);

impl Buf {
    fn new() -> Self {
        Self(vec![0; IMAGE], vec![0; RECORDS], vec![0; SCRATCH])
    }
    fn volume(&mut self) -> Volume<'_> {
        Volume::new(&mut self.0, &mut self.1, &mut self.2)
    }
}

fn pattern(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8 ^ seed).collect()
}

fn folder() -> Mem {
    let mut m = Mem::default();
    m.files.insert("V/PRODOS".into(), Some(pattern(17_000, 1)));
    m.files.insert("V/small.txt".into(), Some(b"HELLO".to_vec()));
    m.files.insert("V/big#062000".into(), Some(pattern(200_000, 2)));
    m.files.insert("V/한글 게임.bin".into(), Some(pattern(600, 3)));
    m.files.insert("V/SUB".into(), None);
    m.files.insert("V/SUB/EMPTY".into(), Some(Vec::new()));
    m.files.insert("V/.hidden".into(), Some(vec![1]));
    m
}

/// 볼륨 폴더(블록 2)에서 이름의 항목 자리
fn entry(img: &[u8], key: usize, name: &str) -> Option<usize> {
    let mut block = key;
    while block != 0 {
        for slot in 0..PER_BLOCK {
            let at = block * 512 + 4 + slot * ENTRY;
            let n = usize::from(img[at] & 15);
            if (1..=0xD).contains(&(img[at] >> 4)) && &img[at + 1..at + 1 + n] == name.as_bytes() {
                return Some(at);
            }
        }
        block = usize::from(img[block * 512 + 2]) | usize::from(img[block * 512 + 3]) << 8;
    }
    None
}

#[test]
fn unchanged_volume_writes_nothing() {
    let (mut m, mut b) = (folder(), Buf::new());
    let before = m.files.clone();
    let mut v = b.volume();
    v.build(&mut m, "V", "My Disk").unwrap();
    let name = v.name();
    assert_eq!(&name.0[..name.1], b"MY.DISK");
    for n in ["PRODOS", "SMALL.TXT", "BIG", "SUB", "X......BIN"] {
        assert!(entry(v.img, 2, n).is_some(), "{n}");
    }
    assert!(entry(v.img, 2, "X.HIDDEN").is_none());
    assert_eq!(v.sync(&mut m, "V", name), Sync::default());
    assert_eq!(m.files, before);
}

#[test]
fn changes_go_back_to_the_folder() {
    let (mut m, mut b) = (folder(), Buf::new());
    let mut v = b.volume();
    v.build(&mut m, "V", "D").unwrap();
    let name = v.name();
    // 고치기
    let at = entry(v.img, 2, "SMALL.TXT").unwrap();
    let key = v.word(at + 17);
    v.img[key * 512] = b'J';
    // 지우기
    let at = entry(v.img, 2, "X......BIN").unwrap();
    v.img[at] = 0;
    // 이름 바꾸기: 새로 쓰고 옛것을 지운다. 한글이 아닌 이름만 ProDOS 이름이 된다
    let at = entry(v.img, 2, "BIG").unwrap();
    v.img[at + 1..at + 4].copy_from_slice(b"BOG");
    let s = v.sync(&mut m, "V", name);
    assert_eq!(s, Sync { written: 2, removed: 2, failed: false, kept: false });
    assert_eq!(m.files["V/small.txt"].as_deref(), Some(&b"JELLO"[..]));
    assert!(!m.files.contains_key("V/한글 게임.bin") && !m.files.contains_key("V/big#062000"));
    assert_eq!(m.files["V/BOG"], Some(pattern(200_000, 2)));
    assert_eq!(v.sync(&mut m, "V", name), Sync::default());
}

#[test]
fn nothing_is_deleted_when_unsure() {
    let (mut m, mut b) = (folder(), Buf::new());
    let mut v = b.volume();
    v.build(&mut m, "V", "D").unwrap();
    let name = v.name();
    // 쓰기가 실패하면 지우지 않는다
    let at = entry(v.img, 2, "BIG").unwrap();
    v.img[at + 1..at + 4].copy_from_slice(b"BOG");
    m.fail_write = true;
    let s = v.sync(&mut m, "V", name);
    assert!(s.failed && s.removed == 0 && m.files.contains_key("V/big#062000"));
    // 다시 되면 마저 한다
    m.fail_write = false;
    let s = v.sync(&mut m, "V", name);
    assert!(!s.failed && m.files.contains_key("V/BOG") && !m.files.contains_key("V/big#062000"), "{s:?}");
    // 포맷(빈 폴더, 같은 이름)해도 폴더의 파일은 남는다
    let count = m.files.len();
    for block in 2..6 {
        v.img[block * 512 + 4 + usize::from(block == 2) * ENTRY..(block + 1) * 512].fill(0);
    }
    let s = v.sync(&mut m, "V", name);
    assert!(s.kept && s.removed == 0 && m.files.len() == count, "{s:?}");
}

struct Ram<'a>(&'a mut [u8]);

impl BlockIo for Ram<'_> {
    fn read(&mut self, _: usize, b: u32, d: &mut [u8; 512]) -> bool {
        d.copy_from_slice(&self.0[b as usize * 512..][..512]);
        true
    }
    fn write(&mut self, _: usize, b: u32, d: &[u8; 512]) -> bool {
        self.0[b as usize * 512..][..512].copy_from_slice(d);
        true
    }
}

/// 우리 부팅 블록이 `PRODOS`(여기서는 시험용 코드)를 $2000 에 읽어 넘긴다. 없으면 알린다
#[test]
fn boot_block_loads_prodos() {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            for size in [300usize, 17_000, 0] {
                let mut m = Mem::default();
                if size > 0 {
                    // $2000: 마지막 바이트를 $06 에 두고 멈춤
                    let last = (0x2000 + size - 1) as u16;
                    let mut code = vec![0u8; size];
                    code[..8].copy_from_slice(&[0xAD, last as u8, (last >> 8) as u8, 0x85, 0x06, 0x4C, 0x05, 0x20]);
                    code[size - 1] = 0x5A;
                    m.files.insert("V/AAA".into(), Some(vec![7; 100]));
                    m.files.insert("V/PRODOS".into(), Some(code));
                }
                let mut b = Buf::new();
                let mut v = b.volume();
                v.build(&mut m, "V", "BOOT").unwrap();
                let mut apple = Box::new(Machine::new());
                apple.set_system(System::Plus);
                assert!(apple.insert_hdd(0, BLOCKS as u32, false));
                apple.power_on();
                apple.set_pc(0xC700);
                let mut io = Ram(v.img);
                for _ in 0..60 {
                    apple.run_frame_with(&mut io);
                }
                if size > 0 {
                    assert_eq!(apple.peek(0x06), 0x5A, "{size}");
                } else {
                    assert_eq!(apple.peek(0x07D0), b'N' | 0x80);
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
