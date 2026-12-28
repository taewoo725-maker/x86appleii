// made in Kim.T.W. 수정일 : 2026-12-19
//! 유선랜(LAN, 종류 번호 4) 전용 부분: 올리기([`load_lan`] — 소리판 `load_sound` 처럼 공유 `load.rs` 를 건드리지 않는 자기 적재기)·함수 표 확인([`check_fns`])·
//! 장치 번호 맞추기([`pci_match`])·IO 코어가 부르는 `tx`·`rx`·`link` 가 너무 오래 걸리는지 지켜보는 [`Watch`]. 이 종류를 맡은 일꾼만 이 파일을 고친다 (2026-12-18 나눔).
//!
//! 블록을 `net::Nic` 로 잇고 "블록 먼저, 안 되면 내장" 으로 넘어가는 순서는 `nic-pci` 의 `block` 모듈에 있다.
//!
//! 공유 파일 `load.rs` 는 건드리지 않아도 된다: `load::check_table` 은 공통 머리를 확인한 뒤 LAN 이면 `ClassUnsupported` 로 끝내는데,
//! [`load_lan`] 은 그 결과를 "머리는 맞음" 으로 받아 유선랜 규칙(`check_fns`)을 이어서 확인한다. (나중에 `load.rs` 가 LAN 을 직접 받게 되면 `Ok` 로 와도 같은 길로 간다.)

use drvabi::lan::{LAN_BUS_PCI, LAN_BUS_USB, LAN_FN_OFF, LAN_V1_FNS, LanApi};
use drvabi::{ABI_MAX, ABI_V1, CLASS_LAN, ENTRY_MAGIC, EntryFn, PciId, V1_FN_OFF};

use crate::load::{LoadErr, check_table};
use crate::pe;

fn rd32(m: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(m.get(o..o + 4)?.try_into().ok()?))
}
fn rd64(m: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(m.get(o..o + 8)?.try_into().ok()?))
}

/// 유선랜 표 확인 (`load::check_table` 이 공통 머리를 확인한 뒤 종류가 LAN 이면 부른다): 표 크기·버스 종류·함수 칸 8 개가 모두 이미지 안인가.
/// `abi` 는 표가 알리는 판 — v1 은 크기가 정확히 같아야 하고, 더 새 판은 v1 보다 작지 않으면 앞부분만 쓴다 (무선랜 규칙과 같음).
pub fn check_fns(m: &[u8], base: u64, off: usize, abi: u32) -> Result<(), LoadErr> {
    let in_img = |a: u64, len: u64| a >= base && a.checked_add(len).is_some_and(|e| e <= base + m.len() as u64);
    let size = rd32(m, off + 8).unwrap_or(0) as usize;
    let v1 = core::mem::size_of::<LanApi>();
    if (abi == ABI_V1 && size != v1) || size < v1 || off + size > m.len() {
        return Err(LoadErr::Table("size"));
    }
    match rd32(m, off + V1_FN_OFF) {
        Some(LAN_BUS_PCI | LAN_BUS_USB) => {}
        _ => return Err(LoadErr::Table("bus")),
    }
    for i in 0..LAN_V1_FNS {
        let f = rd64(m, off + LAN_FN_OFF + 8 * i).unwrap_or(0);
        if !in_img(f, 1) {
            return Err(LoadErr::Table("fn"));
        }
    }
    Ok(())
}

/// 올린 유선랜 블록
#[derive(Clone, Copy)]
pub struct LoadedLan {
    pub api: &'static LanApi,
    pub base: usize,
    pub image_size: usize,
    pub abi: u32,
    pub name: &'static str,
    pub ids: &'static [PciId],
    pub relocs: usize,
}

/// .DRV 바이트 `img` 를 `mem` 에 펼쳐 진입점을 부르고 유선랜 표를 확인한다 ([`crate::load::load`] 의 유선랜판).
///
/// # Safety
/// `mem` 은 실행할 수 있는 메모리여야 하고(UEFI 는 LoaderCode 쪽), 이 함수가 받은 뒤로 아무도 만지지 않고 풀지 않아야 한다.
/// 진입점을 부르므로 `img` 는 지문을 확인한 드라이버여야 한다.
pub unsafe fn load_lan(img: &[u8], mem: &'static mut [u8]) -> Result<LoadedLan, LoadErr> {
    let info = pe::parse(img).map_err(LoadErr::Pe)?;
    let base = mem.as_ptr() as u64;
    let relocs = pe::map(img, mem, base).map_err(LoadErr::Pe)?;
    // SAFETY: 진입점은 방금 펼치고 재배치한 이미지 안의 `efi_main` (drvabi 모양). 부르는 쪽이 실행 가능한 메모리를 줬다.
    let entry: EntryFn = unsafe { core::mem::transmute::<usize, EntryFn>(base as usize + info.entry) };
    let t = entry(ENTRY_MAGIC, u64::from(ABI_MAX));
    if t == 0 {
        return Err(LoadErr::NoTable);
    }
    let off = (t as u64).checked_sub(base).filter(|&o| o < info.image_size as u64).ok_or(LoadErr::Table("place"))? as usize;
    // SAFETY: 이미지 메모리 (`mem` 과 같은 곳) — 드라이버가 정적 값을 바꿨을 수 있어 새로 본다.
    let now: &[u8] = unsafe { core::slice::from_raw_parts(base as usize as *const u8, info.image_size) };
    // 공통 머리(표지·판·크기·종류·이름·장치 표 자리)는 공유 확인에 맡긴다. 아직 LAN 을 받지 않는 `load.rs` 는 머리가 맞으면 `ClassUnsupported(LAN)` 을 돌려준다.
    let abi = match check_table(now, base, off, CLASS_LAN) {
        Ok((abi, _)) => abi,
        Err(LoadErr::ClassUnsupported(CLASS_LAN)) => rd32(now, off + 4).unwrap_or(0),
        Err(e) => return Err(e),
    };
    check_fns(now, base, off, abi)?;
    // SAFETY: 위에서 자리·크기·모든 함수 칸이 이미지 안인 것을 확인한 표 (이미지는 풀지 않는다).
    let api: &'static LanApi = unsafe { &*(t as *const LanApi) };
    // SAFETY: 이름·장치 표는 이미지 안이고 이름은 UTF-8 인 것을 `check_table` 이 확인했다.
    let (name, ids) = unsafe { (core::str::from_utf8_unchecked(core::slice::from_raw_parts(api.name, api.name_len)), core::slice::from_raw_parts(api.ids, api.ids_len)) };
    Ok(LoadedLan { api, base: base as usize, image_size: info.image_size, abi, name, ids, relocs })
}

/// 블록의 장치 번호 표가 이 PCI 장치(제조사:장치)를 맡는가 (`BLOCK.INI` 의 `Ids=` 와 별개로 파일 안 표를 다시 확인)
pub fn pci_match(ids: &[PciId], vendor: u16, device: u16) -> bool {
    ids.iter().any(|i| i.vendor == vendor && i.device == device)
}

/// `start` 실패 번호(`drvabi::lan::LAN_ERR_*`) → 기록용 낱말
pub fn err_word(code: i32) -> &'static str {
    use drvabi::lan::*;
    match code {
        LAN_ERR_UNSUPPORTED => "unsupported",
        LAN_ERR_NO_RESPONSE => "no_response",
        LAN_ERR_RESET_TIMEOUT => "reset_timeout",
        LAN_ERR_UNKNOWN_CHIP => "unknown_chip",
        LAN_ERR_BAD_MAC => "bad_mac",
        LAN_ERR_MEM_TOO_SMALL => "mem_small",
        LAN_ERR_BAD_MEM => "bad_mem",
        LAN_ERR_PHY_TIMEOUT => "phy_timeout",
        LAN_ERR_NOT_OPEN => "not_open",
        _ => "other",
    }
}

/// 지켜보는 부름 종류
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    Tx,
    Rx,
    Link,
}

/// 부름 한 번의 시간 한도 (µs, PCI 블록 — 설계방안 3-3): tx·rx 100, link 50
pub const fn limit_us(c: Call) -> u32 {
    match c {
        Call::Tx | Call::Rx => 100,
        Call::Link => 50,
    }
}

/// 한도의 몇 배를 넘으면 "느린 부름" 으로 세나
pub const SLOW_FACTOR: u32 = 5;
/// 느린 부름을 세는 창 (ms)
pub const WINDOW_MS: u32 = 10_000;
/// 창 안에서 이만큼 넘으면 블록을 멈춘다
pub const SLOW_MAX: u32 = 20;

/// 지킴이: IO 코어가 `tx`·`rx`·`link` 한 번 시간을 (TSC 로) 재서 [`Watch::note`] 에 알린다. 한도 5 배를 10 초에 20 번 넘으면 `true`(= 이 부팅 동안 블록을 멈춘다 —
/// `stop` 을 부르고 링크 없음으로 보이게, 끝낼 때 `PCMEM.INI` 에 `fail … slow`). 한 번 멈추기로 하면 계속 `true`. 재는 일 자체는 IO 코어 몫이라 여기는 순수 계산이다.
#[derive(Clone, Copy, Debug, Default)]
pub struct Watch {
    start_ms: u32,
    slow: u32,
    tripped: bool,
    /// 지금까지 본 가장 긴 부름 (µs, 기록용)
    pub worst_us: u32,
    /// 한도에 더하는 여유 (µs): 레지스터 한 번 읽는 시간이 긴 PC(가상 머신 등)에서 느린 부름으로 잘못 세지 않게. 맨몸 PC 는 거의 0
    pub slack_us: u32,
}

impl Watch {
    pub const fn new() -> Self {
        Self { start_ms: 0, slow: 0, tripped: false, worst_us: 0, slack_us: 0 }
    }

    /// 부름 하나를 알린다. 블록을 멈춰야 하면 `true`.
    pub fn note(&mut self, now_ms: u32, c: Call, took_us: u32) -> bool {
        self.worst_us = self.worst_us.max(took_us);
        if self.tripped {
            return true;
        }
        if now_ms.wrapping_sub(self.start_ms) >= WINDOW_MS {
            self.start_ms = now_ms;
            self.slow = 0;
        }
        if took_us > limit_us(c).saturating_add(self.slack_us).saturating_mul(SLOW_FACTOR) {
            self.slow += 1;
            if self.slow >= SLOW_MAX {
                self.tripped = true;
            }
        }
        self.tripped
    }

    /// 멈추기로 했나
    pub fn tripped(&self) -> bool {
        self.tripped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use drvabi::DRV_MAGIC;
    use drvabi::lan::LAN_ERR_BAD_MAC;

    const BASE: u64 = 0x10_0000;

    /// 가짜 이미지: 표를 0x100 에 두고 함수 칸은 모두 0x10 을 가리킴
    fn image(abi: u32, size: u32, bus: u32) -> Vec<u8> {
        let mut m = vec![0u8; 0x600];
        let t = 0x100;
        m[t..t + 4].copy_from_slice(&DRV_MAGIC.to_le_bytes());
        m[t + 4..t + 8].copy_from_slice(&abi.to_le_bytes());
        m[t + 8..t + 12].copy_from_slice(&size.to_le_bytes());
        m[t + 12..t + 16].copy_from_slice(&CLASS_LAN.to_le_bytes());
        m[t + V1_FN_OFF..t + V1_FN_OFF + 4].copy_from_slice(&bus.to_le_bytes());
        for i in 0..LAN_V1_FNS {
            let o = t + LAN_FN_OFF + 8 * i;
            m[o..o + 8].copy_from_slice(&(BASE + 0x10).to_le_bytes());
        }
        m
    }

    #[test]
    fn table_rules() {
        let sz = core::mem::size_of::<LanApi>() as u32;
        assert_eq!(check_fns(&image(1, sz, LAN_BUS_PCI), BASE, 0x100, 1), Ok(()));
        assert_eq!(check_fns(&image(1, sz, LAN_BUS_USB), BASE, 0x100, 1), Ok(()));
        // 크기가 틀림 (v1 은 정확히)
        assert_eq!(check_fns(&image(1, sz - 8, LAN_BUS_PCI), BASE, 0x100, 1), Err(LoadErr::Table("size")));
        assert_eq!(check_fns(&image(1, sz + 8, LAN_BUS_PCI), BASE, 0x100, 1), Err(LoadErr::Table("size")));
        // 더 새 판은 v1 보다 작지 않으면 받는다
        assert_eq!(check_fns(&image(2, sz + 64, LAN_BUS_PCI), BASE, 0x100, 2), Ok(()));
        assert_eq!(check_fns(&image(2, sz - 8, LAN_BUS_PCI), BASE, 0x100, 2), Err(LoadErr::Table("size")));
        // 모르는 버스
        assert_eq!(check_fns(&image(1, sz, 0), BASE, 0x100, 1), Err(LoadErr::Table("bus")));
        assert_eq!(check_fns(&image(1, sz, 9), BASE, 0x100, 1), Err(LoadErr::Table("bus")));
        // 함수 칸이 이미지 밖 / 표가 이미지 끝에 걸림
        let mut m = image(1, sz, LAN_BUS_PCI);
        m[0x100 + LAN_FN_OFF + 8 * 3..0x100 + LAN_FN_OFF + 8 * 3 + 8].copy_from_slice(&0xDEADu64.to_le_bytes());
        assert_eq!(check_fns(&m, BASE, 0x100, 1), Err(LoadErr::Table("fn")));
        let m = image(1, sz, LAN_BUS_PCI);
        assert_eq!(check_fns(&m[..0x110], BASE, 0x100, 1), Err(LoadErr::Table("size")));
    }

    #[test]
    fn lan_table_is_a_lan_class_header_for_the_shared_loader() {
        // 공유 `load::check_table` 이 공통 머리를 읽는 자리(표지·판·크기·종류·이름·장치 표)가 `LanApi` 에도 같은 자리에 있다
        assert_eq!(core::mem::offset_of!(LanApi, class), 12);
        assert_eq!(core::mem::offset_of!(LanApi, ids), 40);
        assert!(crate::load::HEADER <= core::mem::offset_of!(LanApi, bus));
    }

    #[test]
    fn pci_ids() {
        let ids = [PciId { vendor: 0x10EC, device: 0x8168 }, PciId { vendor: 0x10EC, device: 0x8136 }];
        assert!(pci_match(&ids, 0x10EC, 0x8136));
        assert!(!pci_match(&ids, 0x10EC, 0x8125));
        assert!(!pci_match(&ids, 0x8086, 0x8168));
        assert!(!pci_match(&[], 0x10EC, 0x8168));
    }

    #[test]
    fn err_words() {
        assert_eq!(err_word(LAN_ERR_BAD_MAC), "bad_mac");
        assert_eq!(err_word(999), "other");
    }

    #[test]
    fn watch_trips_only_on_many_slow_calls_in_a_window() {
        let mut w = Watch::new();
        // 한도 안은 아무리 많아도 괜찮다
        for t in 0..1000 {
            assert!(!w.note(t, Call::Rx, 100));
        }
        // 한도 5 배를 넘는 것이 19 번까지는 괜찮다 (link 한도 50 → 250 µs)
        for i in 0..19 {
            assert!(!w.note(2000 + i, Call::Link, 251), "{i}");
        }
        assert!(w.note(2100, Call::Link, 251), "스무 번째");
        assert!(w.tripped());
        assert!(w.note(60_000, Call::Rx, 1), "한 번 멈추면 계속");
        assert_eq!(w.worst_us, 251);
    }

    #[test]
    fn watch_slack_raises_the_limit() {
        let mut w = Watch::new();
        w.slack_us = 2000; // 가상 머신: 레지스터 읽기 한 번이 100 µs 쯤
        for i in 0..100 {
            assert!(!w.note(i, Call::Rx, 5000), "{i}");
        }
        for i in 0..19 {
            assert!(!w.note(200 + i, Call::Tx, 11_000));
        }
        assert!(w.note(300, Call::Tx, 11_000), "여유를 넘는 것이 스무 번이면 멈춤");
    }

    #[test]
    fn watch_window_forgets_old_slow_calls() {
        let mut w = Watch::new();
        for i in 0..19 {
            assert!(!w.note(100 + i, Call::Tx, 600));
        }
        // 10 초가 지나면 센 것을 잊는다
        assert!(!w.note(100 + WINDOW_MS, Call::Tx, 600));
        for i in 0..18 {
            assert!(!w.note(100 + WINDOW_MS + 1 + i, Call::Tx, 600));
        }
        assert!(w.note(100 + WINDOW_MS + 50, Call::Tx, 600));
        // 시계가 한 바퀴 돌아도 (u32 ms) 망가지지 않는다
        let mut w = Watch::new();
        assert!(!w.note(u32::MAX - 5, Call::Rx, 600));
        assert!(!w.note(10, Call::Rx, 600));
    }
}
