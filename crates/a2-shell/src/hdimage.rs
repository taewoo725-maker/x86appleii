// made in Kim.T.W. 수정일 : 2026-12-27
//! 하드 디스크 이미지 파일 (.HDV .PO .2MG) — 이름과 머리로 블록이 어디부터 몇 개인지 정한다. C판 `hdd_insert_path` 를 옮김.

use a2_core::hdd::MAX_BLOCKS;
use a2_core::sony::{BLOCKS_400K, BLOCKS_800K};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Layout {
    /// 블록 0 의 파일 안 자리
    pub offset: u64,
    pub blocks: u32,
    /// 이미지에 쓰기 금지 표시가 있음 (.2MG)
    pub locked: bool,
}

fn ends(name: &str, any: &[&str]) -> bool {
    !name.starts_with("._") && any.iter().any(|e| name.len() > e.len() && name.as_bytes()[name.len() - e.len()..].eq_ignore_ascii_case(e.as_bytes()))
}

pub fn usable(name: &str, size: u64) -> bool {
    size >= 512 && ends(name, &[".hdv", ".po", ".2mg", ".2img"])
}

/// 3.5 디스크 파일인가: 800 KB·400 KB 그대로이거나 그만한 `.2mg` (머리 64 바이트와 뒤의 설명)
pub fn usable_35(name: &str, size: u64) -> bool {
    const FULL: u64 = BLOCKS_800K as u64 * 512;
    const HALF: u64 = BLOCKS_400K as u64 * 512;
    match size {
        FULL | HALF => ends(name, &[".po", ".dsk", ".hdv"]),
        _ => (HALF + 64..=FULL + 64 + 4096).contains(&size) && ends(name, &[".2mg", ".2img"]),
    }
}

/// [`layout`] 중에서 3.5 드라이브에 맞는 크기만
pub fn layout_35(head: &[u8], size: u64) -> Result<Layout, &'static str> {
    layout(head, size).and_then(|l| if matches!(l.blocks, BLOCKS_800K | BLOCKS_400K) { Ok(l) } else { Err("800 KB·400 KB 디스크가 아닙니다") })
}

/// `head` = 파일의 앞 64 바이트 이상, `size` = 파일 크기. 넣을 수 없으면 까닭
pub fn layout(head: &[u8], size: u64) -> Result<Layout, &'static str> {
    let mut l = Layout { offset: 0, blocks: (size / 512).min(u64::from(MAX_BLOCKS)) as u32, locked: false };
    if head.len() >= 64 && &head[..4] == b"2IMG" {
        let word = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        if word(0x0C) & 0xFFFF != 1 {
            return Err(".2mg 가 ProDOS 순서가 아닙니다");
        }
        let (flags, offset, len) = (word(0x10), u64::from(word(0x18)), word(0x1C));
        let mut blocks = len / 512;
        if len == 0 && flags & 0x100 != 0 {
            blocks = word(0x14) & 0xFFFF;
        }
        // 파일보다 길게 적힌 것은 있는 만큼만
        let room = (size.saturating_sub(offset) / 512).min(u64::from(MAX_BLOCKS)) as u32;
        l = Layout { offset, blocks: blocks.min(room), locked: flags & 0x8000_0000 != 0 };
    }
    if l.blocks == 0 { Err("빈 파일입니다") } else { Ok(l) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_headers() {
        assert!(usable("A.HDV", 1024) && usable("b.2mg", 1024) && !usable("._a.hdv", 1024) && !usable("a.dsk", 1024) && !usable("a.hdv", 511));
        assert_eq!(layout(&[0; 64], 20 << 20), Ok(Layout { offset: 0, blocks: 40960, locked: false }));
        assert_eq!(layout(&[0; 64], 64 << 20).map(|l| l.blocks), Ok(MAX_BLOCKS));
        let mut h = [0u8; 64];
        h[..4].copy_from_slice(b"2IMG");
        (h[0x0C], h[0x13], h[0x18]) = (1, 0x80, 64);
        h[0x1C..0x20].copy_from_slice(&4096u32.to_le_bytes());
        assert_eq!(layout(&h, 64 + 4096), Ok(Layout { offset: 64, blocks: 8, locked: true }));
        assert_eq!(layout(&h, 64 + 1024).map(|l| l.blocks), Ok(2));
        // 3.5
        assert!(usable_35("a.po", 819_200) && usable_35("a.DSK", 409_600) && usable_35("a.2mg", 819_264) && !usable_35("a.po", 143_360) && !usable_35("a.2mg", 20 << 20));
        assert!(layout_35(&h, 64 + 4096).is_err() && layout_35(&[0; 64], 819_200).is_ok());
        h[0x0C] = 0;
        assert!(layout(&h, 64 + 4096).is_err());
    }
}
