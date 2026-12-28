// made in Kim.T.W. 수정일 : 2026-12-19
//! 드라이버 함수 표(drvabi v1) 시험: 표 모양 · 열기 · 켜기 → 준비됨 · 끄기 · 호스트 함수가 가짜 칩에 그대로 닿는지.

use core::ffi::c_void;
use std::boxed::Box;
use std::sync::Mutex;

use drvabi::{ABI_V1, CLASS_WIFI, Ctx, DEV_OFF, DEV_READY, DEV_STARTING, DRV_MAGIC, DrvApi, DrvFiles, ENTRY_MAGIC, FileRef, HOST_MAGIC, HostApi, MAX_FILES, unpack};

use crate::abi::{self, HostBus};
use crate::bus::Bus;
use crate::tests::{lay, block, Mock, MAC, SREV_9565_11};

static ONE: Mutex<()> = Mutex::new(());

fn m(c: Ctx) -> &'static mut Mock {
    // SAFETY: 시험이 `Box` 로 만든 Mock 을 끝까지 둔다.
    unsafe { &mut *c.cast::<Mock>() }
}
extern "efiapi" fn r8(_: Ctx, _: u32) -> u8 {
    0
}
extern "efiapi" fn r16(_: Ctx, _: u32) -> u16 {
    0
}
extern "efiapi" fn r32(c: Ctx, o: u32) -> u32 {
    m(c).rd(o)
}
extern "efiapi" fn w8(_: Ctx, _: u32, _: u8) {}
extern "efiapi" fn w16(_: Ctx, _: u32, _: u16) {}
extern "efiapi" fn w32(c: Ctx, o: u32, v: u32) {
    m(c).wr(o, v)
}
extern "efiapi" fn dr(c: Ctx, o: usize, out: *mut u8, n: usize) {
    // SAFETY: 드라이버가 준 칸.
    m(c).dma_rd(o, unsafe { core::slice::from_raw_parts_mut(out, n) })
}
extern "efiapi" fn dw(c: Ctx, o: usize, d: *const u8, n: usize) {
    // SAFETY: 드라이버가 준 칸.
    m(c).dma_wr(o, unsafe { core::slice::from_raw_parts(d, n) })
}
extern "efiapi" fn da(c: Ctx, o: usize) -> u64 {
    u64::from(m(c).dma_addr(o))
}
extern "efiapi" fn ds(c: Ctx) -> usize {
    m(c).dma_len()
}
extern "efiapi" fn ms(c: Ctx) -> u32 {
    m(c).delay as u32 / 1000
}
extern "efiapi" fn us(c: Ctx, u: u32) {
    m(c).delay_us(u)
}
extern "efiapi" fn fence(_: Ctx) {}
extern "efiapi" fn log(_: Ctx, _: *const u8, _: usize) {}
extern "efiapi" fn cr(c: Ctx, o: u32) -> u32 {
    m(c).cfg_rd32(o as u16)
}
extern "efiapi" fn cw(c: Ctx, o: u32, v: u32) {
    m(c).cfg_wr32(o as u16, v)
}
extern "efiapi" fn fatal(_: Ctx, _: *const u8, _: usize) {}

fn host(c: *mut Mock) -> HostApi {
    HostApi {
        magic: HOST_MAGIC,
        abi_version: ABI_V1,
        size: core::mem::size_of::<HostApi>() as u32,
        _pad: 0,
        ctx: c.cast::<c_void>(),
        r8,
        r16,
        r32,
        w8,
        w16,
        w32,
        dma_read: dr,
        dma_write: dw,
        dma_addr: da,
        dma_size: ds,
        ms,
        delay_us: us,
        fence,
        log,
        cfg_read: cr,
        cfg_write: cw,
        fatal,
        reserved: [0; 16],
    }
}

fn chip() -> Box<Mock> {
    let mut mk = Mock::new(SREV_9565_11);
    let mut d = std::vec![2, 6];
    d.extend_from_slice(&MAC);
    lay(&mut mk.otp, 0x3ff, &block(3, 6, &d, false));
    Box::new(mk)
}

fn no_files() -> DrvFiles {
    DrvFiles { count: 0, _pad: 0, files: [FileRef { ptr: core::ptr::null(), len: 0 }; MAX_FILES] }
}

#[test]
fn table_shape_and_entry_checks() {
    assert_eq!(abi::entry(0, 1), 0);
    assert_eq!(abi::entry(ENTRY_MAGIC, 0), 0);
    let p = abi::entry(ENTRY_MAGIC, u64::from(ABI_V1));
    assert_ne!(p, 0);
    // SAFETY: `entry` 가 돌려준 정적 표.
    let t = unsafe { &*(p as *const DrvApi) };
    assert_eq!((t.magic, t.abi_version, t.class), (DRV_MAGIC, ABI_V1, CLASS_WIFI));
    assert_eq!(t.size as usize, core::mem::size_of::<DrvApi>());
    assert_eq!((t.ids_len, t.bar, t.dma_below_4g, t.dma_bytes), (1, 0, 1, crate::dma::DMA_TOTAL as u64));
    // SAFETY: 정적 표 안의 장치 목록.
    let id = unsafe { *t.ids };
    assert_eq!((id.vendor, id.device), (0x168c, 0x0036));
    assert!(t.bar_uc_bytes >= 0x9800, "키 캐시 끝(0x9800)까지 덮어야");
}

#[test]
fn open_refuses_small_dma_and_bad_host_then_boots_and_powers_off() {
    let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let t = &abi::TABLE.0;
    let files = no_files();
    // 호스트 표가 틀림
    assert_eq!((t.open)(core::ptr::null(), &files), -1);
    // DMA 가 모자람
    let mut c = chip();
    c.dma.truncate(4096);
    let h = host(&mut *c);
    assert_eq!((t.open)(&h, &files), -3);
    // 정상
    let mut c = chip();
    let h = host(&mut *c);
    assert_eq!((t.open)(&h, &files), 0);
    assert_eq!(unpack((t.state)()).0, DEV_OFF);
    assert_eq!(unpack((t.start)()).0, DEV_STARTING);
    let mut now = 0;
    for _ in 0..400 {
        (t.poll)(now);
        now += 10;
        if unpack((t.state)()).0 == DEV_READY {
            break;
        }
    }
    assert_eq!(unpack((t.state)()).0, DEV_READY);
    let mut mac = [0u8; 6];
    (t.mac)(mac.as_mut_ptr());
    assert_eq!(mac, MAC);
    // 끄면 Off 이고 그 뒤 poll 이 다시 켜지 않는다
    (t.power_off)();
    assert_eq!(unpack((t.state)()).0, DEV_OFF);
    let n = c.writes.len();
    (t.poll)(now + 10_000);
    assert_eq!(unpack((t.state)()).0, DEV_OFF);
    assert_eq!(c.writes.len(), n);
    // 훑기·접속은 안 켜진 채로는 거절
    assert_eq!((t.scan_start)(), 0);
}

#[test]
fn host_bus_byte_config_access_does_not_rewrite_status_bits() {
    let _g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut c = chip();
    c.cfg.insert(0x04, 0xffff_0000); // 상태 칸에 1 이 서 있음
    let h = host(&mut *c);
    let mut b = HostBus::new(&h as *const HostApi);
    b.cfg_wr8(0x04, 0x06);
    assert_eq!(c.cfg_writes.last().copied(), Some((0x04, 0x0000_0006)));
}
