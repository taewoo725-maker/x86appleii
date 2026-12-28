// made in Kim.T.W. 수정일 : 2026-12-27
//! USB 의 저장 폴더. X86MSX 처럼 `Storage Device` 아래에 둔다. `Storage Device` 가 없고 옛 폴더만 있는 USB 는 옛 폴더를 쓴다.

use core::sync::atomic::{AtomicBool, Ordering};

pub const ROOT: &str = "Storage Device";
pub const DISK: &str = "Storage Device/DISK";
pub const HARD: &str = "Storage Device/HARDDISK";
pub const CAS: &str = "Storage Device/CAS";
/// 가상 하드로 쓰는 폴더들이 있는 곳 (X86MSX 와 같음)
pub const VIRT: &str = "Storage Device/VMFolder";

pub const OLD_DISK: &str = "DISKS";
pub const OLD_HARD: &str = "HARDDISK";
pub const OLD_CAS: &str = "TAPES";

static OLD: AtomicBool = AtomicBool::new(false);

/// 부팅 USB 를 살핀 결과. `true` = 옛 폴더
pub fn use_old(old: bool) {
    OLD.store(old, Ordering::Relaxed);
}

fn pick(new: &'static str, old: &'static str) -> &'static str {
    if OLD.load(Ordering::Relaxed) { old } else { new }
}

/// 5.25·3.5 디스크
pub fn disk() -> &'static str {
    pick(DISK, OLD_DISK)
}

/// 하드 디스크
pub fn hard() -> &'static str {
    pick(HARD, OLD_HARD)
}

/// 카세트 테이프
pub fn cas() -> &'static str {
    pick(CAS, OLD_CAS)
}

/// `dir` 을 만들 때 부모부터 차례로 ([`crate`] 의 폴더 만들기에 그대로 준다)
pub fn chain(dir: &'static str) -> &'static [&'static str] {
    match dir {
        DISK => &[ROOT, DISK],
        HARD => &[ROOT, HARD],
        VIRT => &[ROOT, VIRT],
        CAS => &[ROOT, CAS],
        OLD_DISK => &[OLD_DISK],
        OLD_HARD => &[OLD_HARD],
        _ => &[OLD_CAS],
    }
}
