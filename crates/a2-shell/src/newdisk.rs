// made in Kim.T.W. 수정일 : 2026-12-29
//! 새 5.25인치 디스크 이미지 (140 KB). X86APPLEII 2.9.11 `kernel/fe_state.inc` 의 `nd_make_dos`·`nd_make_prodos` 를 옮김.

use a2_core::nib::DSK_SIZE;

/// 파일 이름(확장자 앞)의 글자 수 한도
pub const NAME_MAX: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    /// DOS 3.3 데이터 디스크 (VTOC·목록만, 부팅 안 됨)
    #[default]
    Dos,
    /// ProDOS 빈 볼륨
    Prodos,
    /// 포맷 안 된 빈 디스크
    Blank,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Dos, Self::Prodos, Self::Blank];

    pub fn ext(self) -> &'static str {
        if self == Self::Prodos { ".po" } else { ".dsk" }
    }
}

/// 부팅하면 "부팅 디스크가 아님" 을 찍고 멈춤 ($0800)
const BOOT: [u8; 20] = [0x01, 0x20, 0x58, 0xFC, 0xA0, 0x00, 0xB9, 0x14, 0x08, 0xF0, 0x06, 0x20, 0xED, 0xFD, 0xC8, 0xD0, 0xF5, 0x4C, 0x11, 0x08];
const MESSAGE: &[u8] = b"\rTHIS IS A DATA DISK, NOT A BOOT DISK.\r(MADE BY X86APPLEII)\r";

fn put_boot(img: &mut [u8]) {
    img[..BOOT.len()].copy_from_slice(&BOOT);
    for (d, &c) in img[BOOT.len()..].iter_mut().zip(MESSAGE) {
        *d = c | 0x80;
    }
}

/// DOS 순서: T17 S0 VTOC, T17 S15~S1 목록
fn dos(img: &mut [u8]) {
    put_boot(img);
    let v = &mut img[17 * 16 * 256..];
    for (at, b) in [(1, 17), (2, 15), (3, 3), (6, 254), (0x27, 122), (0x30, 17), (0x31, 1), (0x34, 35), (0x35, 16), (0x37, 1)] {
        v[at] = b;
    }
    // 트랙 0~2(DOS 자리)·17(목록)은 씀
    for t in (3..35).filter(|&t| t != 17) {
        v[0x38 + t * 4] = 0xFF;
        v[0x39 + t * 4] = 0xFF;
    }
    for s in 2..16 {
        let at = (17 * 16 + s) * 256;
        img[at + 1] = 17;
        img[at + 2] = s as u8 - 1;
    }
}

/// 파일 이름 → ProDOS 볼륨 이름 (영문으로 시작, 영문·숫자·점, 15자)
fn volume_name(name: &str) -> ([u8; 15], usize) {
    let (mut v, mut n) = ([0; 15], 0);
    for c in name.bytes() {
        if n == v.len() {
            break;
        }
        let c = c.to_ascii_uppercase();
        let c = if c.is_ascii_alphanumeric() { c } else { b'.' };
        if n == 0 && !c.is_ascii_uppercase() {
            v[n] = b'V';
            n += 1;
        }
        v[n] = c;
        n += 1;
    }
    (v, n)
}

/// ProDOS 280 블록: 0~1 부트, 2~5 볼륨 목록, 6 비트맵
fn prodos(img: &mut [u8], name: &str) {
    const BLOCKS: usize = DSK_SIZE / 512;
    put_boot(img);
    for bl in 2..=5 {
        let d = &mut img[bl * 512..];
        d[0] = if bl > 2 { bl as u8 - 1 } else { 0 };
        d[2] = if bl < 5 { bl as u8 + 1 } else { 0 };
    }
    let (vol, n) = volume_name(name);
    let e = &mut img[2 * 512 + 4..];
    e[0] = 0xF0 | n as u8;
    e[1..1 + n].copy_from_slice(&vol[..n]);
    // 접근, 항목 길이, 블록당 항목, 비트맵 블록, 전체 블록
    (e[0x1E], e[0x1F], e[0x20], e[0x23]) = (0xC3, 0x27, 0x0D, 6);
    e[0x25..0x27].copy_from_slice(&(BLOCKS as u16).to_le_bytes());
    for bl in 7..BLOCKS {
        img[6 * 512 + (bl >> 3)] |= 0x80 >> (bl & 7);
    }
}

/// 새 하드 이미지의 블록 수 (10 MB)
pub const HARD_BLOCKS: usize = 20480;

/// 빈 ProDOS 하드의 앞부분을 `img` 에 만든다 (나머지 블록은 모두 0 으로 쓴다). `img` 는 16 KB 이상
pub fn hard_head(name: &str, img: &mut [u8]) -> bool {
    const MAPS: usize = HARD_BLOCKS.div_ceil(4096);
    if img.len() < (6 + MAPS) * 512 {
        return false;
    }
    img.fill(0);
    put_boot(img);
    for bl in 2..=5 {
        let d = &mut img[bl * 512..];
        d[0] = if bl > 2 { bl as u8 - 1 } else { 0 };
        d[2] = if bl < 5 { bl as u8 + 1 } else { 0 };
    }
    let (vol, n) = volume_name(name);
    let e = &mut img[2 * 512 + 4..];
    e[0] = 0xF0 | n as u8;
    e[1..1 + n].copy_from_slice(&vol[..n]);
    (e[0x1E], e[0x1F], e[0x20], e[0x23]) = (0xC3, 0x27, 0x0D, 6);
    e[0x25..0x27].copy_from_slice(&(HARD_BLOCKS as u16).to_le_bytes());
    for bl in 6 + MAPS..HARD_BLOCKS {
        img[6 * 512 + (bl >> 3)] |= 0x80 >> (bl & 7);
    }
    true
}

/// `img`(140 KB) 에 만든다. `name` 은 확장자 없는 이름. 크기가 다르면 `false`
pub fn make(kind: Kind, name: &str, img: &mut [u8]) -> bool {
    if img.len() != DSK_SIZE {
        return false;
    }
    img.fill(0);
    match kind {
        Kind::Dos => dos(img),
        Kind::Prodos => prodos(img, name),
        Kind::Blank => {}
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `A2_NEWDISK=폴더` 를 주면 이미지를 파일로 남긴다 (C 판과 대조용)
    #[test]
    fn blank_hard_volume() {
        let mut img = vec![0xAA; 16 * 1024];
        assert!(hard_head("newhard", &mut img));
        assert_eq!(&img[1028..1028 + 8], b"\xF7NEWHARD");
        assert_eq!(u16::from_le_bytes([img[1028 + 0x25], img[1028 + 0x26]]), 20480);
        // 블록 0~10 은 씀, 11 부터 빔
        assert_eq!((img[3072], img[3073]), (0x00, 0x1F));
        // 비트맵의 마지막 블록 끝: 20480 블록까지만
        assert_eq!((img[3072 + 2559], img[3072 + 2560]), (0xFF, 0));
        assert!(!hard_head("x", &mut img[..3000]));
    }

    #[test]
    fn three_kinds() {
        let mut img = vec![0xAA; DSK_SIZE];
        assert!(!make(Kind::Dos, "A", &mut img[1..]));
        for (kind, file) in Kind::ALL.into_iter().zip(["dos.dsk", "prodos.po", "blank.dsk"]) {
            assert!(make(kind, "1my-disk", &mut img));
            match kind {
                Kind::Dos => assert_eq!((img[17 * 4096 + 1], img[17 * 4096 + 0x34]), (17, 35)),
                Kind::Prodos => assert_eq!(&img[1028..1028 + 10], b"\xF9V1MY.DISK"),
                Kind::Blank => assert!(img.iter().all(|&b| b == 0)),
            }
            if let Ok(dir) = std::env::var("A2_NEWDISK") {
                std::fs::write(format!("{dir}/{file}"), &img).unwrap();
            }
        }
    }
}
