// made in Kim.T.W. 수정일 : 2026-12-27
//! 파일 고르기가 쓰는 키 번호와 확장자 판단 (X86MSX `menu`)

/// HID 사용 번호.
pub const K_B: u8 = 0x05;

pub const K_T: u8 = 0x17;

pub const K_ENTER: u8 = 0x28;

pub const K_ESC: u8 = 0x29;

pub const K_BACKSPACE: u8 = 0x2A;

pub const K_RIGHT: u8 = 0x4F;

pub const K_LEFT: u8 = 0x50;

pub const K_DOWN: u8 = 0x51;

pub const K_UP: u8 = 0x52;

fn ext_in(name: &str, list: &[&str]) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| list.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

/// 롬 파일로 볼 확장자(대소문자 무시): 9.0.23 `rom mx1 mx2 ri` + 덧붙임 `bin`·`col`.
pub fn is_rom(name: &str) -> bool {
    ext_in(name, &["rom", "mx1", "mx2", "ri", "bin", "col"])
}

/// 묶음 파일(대소문자 무시): `.zip`·`.arj`·`.pma`·`.lzh`·`.lha`·`.lzs`·`.7z` (9.0.23 `fe.c` `is_zip`) — 안을 폴더처럼 보거나 안의 파일을 연다 (`msx_core::arcx`)
pub fn is_zip(name: &str) -> bool {
    ext_in(name, &["zip", "arj", "pma", "lzh", "lha", "lzs", "7z"])
}

/// 디스크 이미지로 볼 확장자(대소문자 무시): `.dsk`·`.di1`·`.di2`·`.360`·`.720` (9.0.23 `media.c` MK_DISK — 모두 날 이미지, 변환 없음).
pub fn is_disk(name: &str) -> bool {
    ext_in(name, &["dsk", "di1", "di2", "360", "720"])
}

/// 카세트 테이프 이미지로 볼 확장자(`.cas`, 대소문자 무시).
pub fn is_tape(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("cas"))
}

/// MIDI 파일로 볼 확장자 (`.mid`·`.midi`·`.rmi`·`.kar`, 대소문자 무시) — MIDI 전면창의 파일 연주
pub fn is_midi(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| ["mid", "midi", "rmi", "kar"].iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

/// 하드디스크 이미지로 볼 확장자(`.hdd`·`.hdi`·`.ide`, 대소문자 무시, 9.0.23 MK_HD) — IDE 로 쓴다. (`.img` 는 9.0.23 처럼 묶음 안에서만 — [`ARC_HARD`])
pub fn is_hard(name: &str) -> bool {
    ext_in(name, &["hdv", "po", "2mg", "2img"])
}

/// 하드 이미지로 쓰는 `.dsk` (디스켓보다 큰 것만 — 플로피는 1.44 MB 까지). 하드 고르기 창에서만 보임
pub fn is_hard_dsk(name: &str, size: u64) -> bool {
    size > 1_500_000 && ext_in(name, &["dsk"])
}
