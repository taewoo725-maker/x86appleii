// made in Kim.T.W. 수정일 : 2026-12-19
//! 호스트 시험: 가짜 edu(레지스터·DMA 엔진) 를 호스트 함수 표 뒤에 두고, 진짜 관리자 연결부(`drvmgr::wifi::BlockDev`)와
//! 진짜 접속 계층(`wifi::dev::WifiLink` — 찾기·결합·WPA2 4-way)으로 이 블록을 끝까지(연결됨) 돌린다. QEMU 에 넣기 전 확인.

use std::boxed::Box;
use std::vec::Vec;

use drvabi::{CLASS_WIFI, Ctx, DrvApi, DrvFiles, FileRef, HOST_MAGIC, HostApi, MAX_FILES};
use drvmgr::wifi::BlockDev;
use wifi::dev::{DevState, LinkState, WifiDev, WifiLink};

use crate::Mode;
use crate::abi::{self, DATA_TAG, Table};
use crate::ap;

/// 가짜 edu + DMA 영역 + 시계
struct Edu {
    live: u32,
    irq: u32,
    src: u64,
    dst: u64,
    cnt: u64,
    buf: [u8; 4096],
    dma: Vec<u8>,
    now: u32,
    log: Vec<std::string::String>,
}

const DMA_BASE: u64 = 0x1000_0000;

impl Edu {
    fn mem(&mut self, a: u64) -> Option<&mut u8> {
        if (0x40000..0x41000).contains(&a) {
            return self.buf.get_mut((a - 0x40000) as usize);
        }
        self.dma.get_mut(a.checked_sub(DMA_BASE)? as usize)
    }
}

fn e<'a>(c: Ctx) -> &'a mut Edu {
    // SAFETY: 시험이 만든 상자 주소
    unsafe { &mut *c.cast::<Edu>() }
}
extern "efiapi" fn r8(_: Ctx, _: u32) -> u8 {
    0
}
extern "efiapi" fn r16(_: Ctx, _: u32) -> u16 {
    0
}
extern "efiapi" fn r32(c: Ctx, o: u32) -> u32 {
    let d = e(c);
    match o {
        0x00 => 0x0100_00ED,
        0x04 => !d.live,
        0x24 => d.irq,
        _ => 0,
    }
}
extern "efiapi" fn w8(_: Ctx, _: u32, _: u8) {}
extern "efiapi" fn w16(_: Ctx, _: u32, _: u16) {}
extern "efiapi" fn w32(c: Ctx, o: u32, v: u32) {
    let d = e(c);
    match o {
        0x04 => d.live = v,
        0x64 => d.irq &= !v,
        0x80 => d.src = u64::from(v),
        0x88 => d.dst = u64::from(v),
        0x90 => d.cnt = u64::from(v),
        0x98 if v & 1 != 0 => {
            for i in 0..d.cnt {
                let b = d.mem(d.src + i).map_or(0, |b| *b);
                if let Some(t) = d.mem(d.dst + i) {
                    *t = b;
                }
            }
            if v & 4 != 0 {
                d.irq |= 0x100;
            }
        }
        _ => {}
    }
}
extern "efiapi" fn dma_read(c: Ctx, off: usize, p: *mut u8, n: usize) {
    // SAFETY: 블록이 준 칸
    let out = unsafe { core::slice::from_raw_parts_mut(p, n) };
    out.copy_from_slice(&e(c).dma[off..off + n]);
}
extern "efiapi" fn dma_write(c: Ctx, off: usize, p: *const u8, n: usize) {
    // SAFETY: 블록이 준 바이트
    let inp = unsafe { core::slice::from_raw_parts(p, n) };
    e(c).dma[off..off + n].copy_from_slice(inp);
}
extern "efiapi" fn dma_addr(_: Ctx, off: usize) -> u64 {
    DMA_BASE + off as u64
}
extern "efiapi" fn dma_size(c: Ctx) -> usize {
    e(c).dma.len()
}
extern "efiapi" fn ms(c: Ctx) -> u32 {
    e(c).now
}
extern "efiapi" fn delay_us(c: Ctx, us: u32) {
    let d = e(c);
    d.now = d.now.wrapping_add(us.div_ceil(1000));
}
extern "efiapi" fn fence(_: Ctx) {}
extern "efiapi" fn log(c: Ctx, p: *const u8, n: usize) {
    // SAFETY: 블록이 준 글
    let s = core::str::from_utf8(unsafe { core::slice::from_raw_parts(p, n) }).unwrap_or("?");
    e(c).log.push(s.into());
}
extern "efiapi" fn cfg_read(_: Ctx, _: u32) -> u32 {
    0
}
extern "efiapi" fn cfg_write(_: Ctx, _: u32, _: u32) {}

fn host(edu: *mut Edu) -> HostApi {
    HostApi {
        magic: HOST_MAGIC,
        abi_version: 1,
        size: core::mem::size_of::<HostApi>() as u32,
        _pad: 0,
        ctx: edu.cast(),
        r8,
        r16,
        r32,
        w8,
        w16,
        w32,
        dma_read,
        dma_write,
        dma_addr,
        dma_size,
        ms,
        delay_us,
        fence,
        log,
        cfg_read,
        cfg_write,
        fatal: log,
        reserved: [0; 16],
    }
}

static T_OK: Table = abi::table(CLASS_WIFI, 1, 1);
static T_FAIL: Table = abi::table(CLASS_WIFI, 1, 2);

fn api(m: Mode, t: &'static Table) -> &'static DrvApi {
    let p = abi::test_entry(m, t);
    assert_ne!(p, 0);
    // SAFETY: 진입점이 준 정적 표
    unsafe { &*(p as *const DrvApi) }
}

#[test]
fn block_runs_to_connected_behind_real_link() {
    let edu = Box::into_raw(Box::new(Edu { live: 0, irq: 0, src: 0, dst: 0, cnt: 0, buf: [0; 4096], dma: std::vec![0; 8192], now: 1, log: Vec::new() }));
    let h = Box::leak(Box::new(host(edu)));
    let data: &'static [u8] = Box::leak(Box::from(&b"X86MSX QEMUTEST DATA\r\n"[..]));
    assert!(data.starts_with(DATA_TAG));
    let files = Box::leak(Box::new(DrvFiles { count: 1, _pad: 0, files: [FileRef { ptr: core::ptr::null(), len: 0 }; MAX_FILES] }));
    files.files[0] = FileRef { ptr: data.as_ptr(), len: data.len() };
    // SAFETY: 상자는 시험 끝까지 산다
    let edu = unsafe { &mut *edu };

    // 진입점: 표지가 틀리면 0, 호스트가 v2 를 알아도 받는다
    assert_eq!(abi::entry(Mode::Ok, &T_OK, 1234, 1), 0);
    assert_ne!(abi::entry(Mode::Ok, &T_OK, drvabi::ENTRY_MAGIC, 2), 0);

    // 켜기 실패 판
    let mut d = BlockDev::new(api(Mode::FailStart, &T_FAIL), "fail");
    assert_eq!(d.open(h, files), 0);
    assert_eq!(d.start(), DevState::Failed(77));
    // open 실패 판
    let mut d = BlockDev::new(api(Mode::OpenFail, &T_FAIL), "openfail");
    assert_eq!(d.open(h, files), -7);
    // 자료 파일이 없으면 open 실패
    let mut d = BlockDev::new(api(Mode::Ok, &T_OK), "nodata");
    let none = DrvFiles { count: 0, _pad: 0, files: [FileRef { ptr: core::ptr::null(), len: 0 }; MAX_FILES] };
    assert_eq!(d.open(h, &none), -2);

    // 됨 판: edu 확인(DMA 왕복) → 연결
    let mut d = BlockDev::new(api(Mode::Ok, &T_OK), "ok");
    assert_eq!(d.open(h, files), 0);
    assert_eq!(d.start(), DevState::Ready);
    assert!(edu.log.iter().any(|l| l.contains("edu dma 64 bytes") && l.contains("same=1")), "{:?}", edu.log);
    assert_eq!(d.mac(), ap::MAC);
    let mut link = WifiLink::new(d, 7);
    assert!(link.connect(ap::SSID, ap::PSK_TEXT));
    let mut t = 10u32;
    while t < 30_000 && link.state() != LinkState::Connected {
        edu.now = t;
        link.step(t);
        t += 1;
    }
    assert_eq!(link.state(), LinkState::Connected, "{:?}", edu.log);
    assert!(edu.log.iter().any(|l| l.contains("4-way handshake done")));
    assert!(edu.log.iter().any(|l| l.contains("install group key")));

    // 암호가 틀리면 메시지 2 의 MIC 가 안 맞아 연결되지 않는다
    let mut link = WifiLink::new(link.into_dev(), 9);
    assert!(link.connect(ap::SSID, b"wrong-password-00"));
    let before = edu.log.len();
    while t < 60_000 && !matches!(link.state(), LinkState::Failed(_) | LinkState::Connected) {
        edu.now = t;
        link.step(t);
        t += 1;
    }
    assert_ne!(link.state(), LinkState::Connected);
    assert!(edu.log[before..].iter().any(|l| l.contains("mic_ok=0")));
}
