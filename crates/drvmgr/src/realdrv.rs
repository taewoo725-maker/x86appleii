// made in Kim.T.W. 수정일 : 2026-12-19
//! 진짜 .DRV 파일 시험 (호스트, Windows): 빌드한 `RTL8822CE_v1.DRV` 바이트를 이 관리자의 PE 적재기로 실행 메모리에 올리고,
//! 진입점·함수 표(판·종류·크기)를 확인한 뒤 c7f71f17 시험의 가짜 칩(같은 흉내 코드)을 호스트 함수 표 뒤에 두고 칩을 켠다.
//! 켜는 동안의 버스 기록(레지스터 읽기·쓰기, DMA, 시계, 기다림, 기록 줄)을 c7f71f17 원본 시험이 남긴 기록과 줄마다 비교한다.
//!
//! 파일 위치: 환경 변수 `DRV_FILE` (없으면 건너뜀). 비교 기준: `RTW_TRACE_REF` 폴더(없으면 비교만 건너뜀). 실제 펌웨어: `RTW_FW_DIR`.

use crate::load;
use drvabi::{ABI_V1, CLASS_WIFI, Ctx, DrvFiles, FileRef, HOST_MAGIC, HostApi, OPT_RFK_STRICT};
use std::collections::HashMap;
use std::string::String;
use std::vec::Vec;

const DMA_BASE: u32 = 0x1000_0000;
/// c7f71f17 `rtw::DMA_NEED`
const DMA_NEED: usize = 12288 + 128 * 4096 + 4096 + 8 * 2048 + 8 * 2048;

/// c7f71f17 `rtw_tests.rs` 의 가짜 칩 (켜기에 쓰는 부분만, 같은 답)
struct Fake {
    mem: HashMap<u32, u8>,
    dma: Vec<u8>,
    us: u64,
    efuse: [u8; 512],
    fw_done: bool,
    tr: Vec<String>,
    log: Vec<String>,
}

impl Fake {
    fn rb(&self, a: u32) -> u8 {
        let nat = self.mem.get(&a).copied().unwrap_or(0);
        match a {
            0xF0..=0xF3 => (0x0800_3000u32 >> (8 * (a - 0xF0))) as u8,
            0x06 => nat | 0x02,
            0x80 | 0x81 if self.fw_done => [0x78, 0xC0][(a - 0x80) as usize],
            0x3B6 | 0x3B7 | 0x3B2 | 0x3B3 | 0x3AA | 0x3AB => 0,
            _ => nat,
        }
    }
    fn rd(&self, a: u32, n: u32) -> u32 {
        (0..n).fold(0, |acc, i| acc | u32::from(self.rb(a + i)) << (8 * i))
    }
    fn wr(&mut self, a: u32, v: u32, n: u32) {
        for i in 0..n {
            self.mem.insert(a + i, (v >> (8 * i)) as u8);
        }
    }
}

fn f<'a>(c: Ctx) -> &'a mut Fake {
    // SAFETY: 시험이 만든 상자 주소
    unsafe { &mut *(c as *mut Fake) }
}
extern "efiapi" fn r8(c: Ctx, o: u32) -> u8 {
    let b = f(c);
    let v = b.rd(o, 1) as u8;
    b.tr.push(std::format!("r8 {o:x} {v:x}"));
    v
}
extern "efiapi" fn r16(c: Ctx, o: u32) -> u16 {
    let b = f(c);
    let v = b.rd(o, 2) as u16;
    b.tr.push(std::format!("r16 {o:x} {v:x}"));
    v
}
extern "efiapi" fn r32(c: Ctx, o: u32) -> u32 {
    let b = f(c);
    let v = b.rd(o, 4);
    b.tr.push(std::format!("r32 {o:x} {v:x}"));
    v
}
extern "efiapi" fn w8(c: Ctx, o: u32, v: u8) {
    let b = f(c);
    b.tr.push(std::format!("w8 {o:x} {v:x}"));
    let v = if o == 0x05 || o == 0x208 { v & !1 } else { v };
    b.mem.insert(o, v);
}
extern "efiapi" fn w16(c: Ctx, o: u32, v: u16) {
    let b = f(c);
    b.tr.push(std::format!("w16 {o:x} {v:x}"));
    b.wr(o, u32::from(v), 2);
}
extern "efiapi" fn w32(c: Ctx, o: u32, v: u32) {
    let b = f(c);
    b.tr.push(std::format!("w32 {o:x} {v:x}"));
    match o {
        0x30 if v & (1 << 31) == 0 => {
            let a = ((v >> 8) & 0x3FF) as usize;
            let d = b.efuse.get(a).copied().unwrap_or(0xFF);
            b.wr(o, (v & !0xFF) | 1 << 31 | u32::from(d), 4);
        }
        0x1208 => b.wr(o, v & !(1 << 31) & !(1 << 27), 4),
        0x210 if v & 4 != 0 => {
            b.fw_done = true;
            b.wr(o, v, 4);
        }
        _ => b.wr(o, v, 4),
    }
}
extern "efiapi" fn dr(c: Ctx, o: usize, p: *mut u8, n: usize) {
    let b = f(c);
    b.tr.push(std::format!("dr {o:x} {n}"));
    // SAFETY: 드라이버가 준 칸
    unsafe { core::ptr::copy_nonoverlapping(b.dma[o..o + n].as_ptr(), p, n) };
}
extern "efiapi" fn dw(c: Ctx, o: usize, p: *const u8, n: usize) {
    let b = f(c);
    // SAFETY: 드라이버가 준 바이트
    let d = unsafe { core::slice::from_raw_parts(p, n) };
    let h = d.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &x| (h ^ u64::from(x)).wrapping_mul(0x100_0000_01b3));
    b.tr.push(std::format!("dw {o:x} {n} {h:016x}"));
    b.dma[o..o + n].copy_from_slice(d);
}
extern "efiapi" fn da(_: Ctx, o: usize) -> u64 {
    u64::from(DMA_BASE) + o as u64
}
extern "efiapi" fn ds(c: Ctx) -> usize {
    f(c).dma.len()
}
extern "efiapi" fn ms(c: Ctx) -> u32 {
    let b = f(c);
    let v = (b.us / 1000) as u32;
    b.tr.push(std::format!("ms {v}"));
    v
}
extern "efiapi" fn us(c: Ctx, n: u32) {
    let b = f(c);
    b.tr.push(std::format!("us {n}"));
    b.us += u64::from(n);
}
extern "efiapi" fn fence(_: Ctx) {}
extern "efiapi" fn log(c: Ctx, p: *const u8, n: usize) {
    // SAFETY: 드라이버가 준 글
    let s = String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(p, n) }).into_owned();
    let b = f(c);
    b.tr.push(std::format!("log {s}"));
    b.log.push(s);
}
extern "efiapi" fn cfg_r(_: Ctx, _: u32) -> u32 {
    0
}
extern "efiapi" fn cfg_w(_: Ctx, _: u32, _: u32) {}
extern "efiapi" fn fatal(_: Ctx, p: *const u8, n: usize) {
    // SAFETY: 드라이버가 준 글
    panic!("driver fatal: {}", String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(p, n) }));
}

// ---- c7f71f17 시험 자료 (같은 값)
fn make_efuse(logical: &[(usize, u8)]) -> [u8; 512] {
    let mut lg = [0u8; 768];
    let mut used = [false; 96];
    for &(a, v) in logical {
        lg[a] = v;
        used[a / 8] = true;
    }
    let mut ph = [0xFFu8; 512];
    let mut p = 0;
    for blk in 0..96 {
        if !used[blk] {
            continue;
        }
        if blk < 15 {
            ph[p] = (blk as u8) << 4;
            p += 1;
        } else {
            ph[p] = ((blk & 7) as u8) << 5 | 0x0F;
            ph[p + 1] = ((blk >> 3) as u8) << 4;
            p += 2;
        }
        ph[p..p + 8].copy_from_slice(&lg[blk * 8..blk * 8 + 8]);
        p += 8;
    }
    ph
}
const MAC: [u8; 6] = [0x02, 0x55, 0x66, 0x77, 0x88, 0x99];
fn std_efuse() -> [u8; 512] {
    let mut l: Vec<(usize, u8)> = Vec::new();
    for (i, b) in MAC.iter().enumerate() {
        l.push((0x120 + i, *b));
    }
    l.push((0xB9, 0x2D));
    l.push((0xCA, 0x01));
    for i in 0..12 {
        l.push((0x10 + i, 0x40 + i as u8));
        l.push((0x10 + 42 + i, 0x50 + i as u8));
    }
    make_efuse(&l)
}
fn synth_fw() -> Vec<u8> {
    let mut f = std::vec![0u8; 64 + 16 + 8 + 8 + 8];
    f[0] = 0x22;
    f[1] = 0x88;
    f[4] = 24;
    f[0x20..0x24].copy_from_slice(&0x8020_0000u32.to_le_bytes());
    f[0x24..0x28].copy_from_slice(&16u32.to_le_bytes());
    f[0x30..0x34].copy_from_slice(&8u32.to_le_bytes());
    f[0x3C..0x40].copy_from_slice(&0x8003_0000u32.to_le_bytes());
    for (i, b) in f.iter_mut().enumerate().skip(64) {
        *b = i as u8;
    }
    f
}
fn std_phy() -> Vec<u8> {
    let secs: [&[(u32, u32)]; 6] = [
        &[],
        &[(0x0000_0808, 0x1111_2222), (0x1000_0123, 0x55)],
        &[(0x0000_0C50, 0xAABB_CCDD)],
        &[(0x0000_0D00, 0x1)],
        &[(0x2000_0018, 0x000A_BCDE), (0x2000_0000, 0x0012_3456), (0x3000_0064, 100), (0x3000_0000, 50_000)],
        &[(0x2000_0020, 0x0000_0777), (0x2000_0000, 0x0000_0321)],
    ];
    let mut b = Vec::new();
    b.extend_from_slice(b"RTWP");
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&6u32.to_le_bytes());
    for s in &secs {
        b.extend_from_slice(&(s.len() as u32).to_le_bytes());
    }
    for s in &secs {
        for &(a, d) in *s {
            b.extend_from_slice(&a.to_le_bytes());
            b.extend_from_slice(&d.to_le_bytes());
        }
    }
    b
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(addr: *mut core::ffi::c_void, size: usize, ty: u32, prot: u32) -> *mut core::ffi::c_void;
}

/// 실행할 수 있는 메모리 (시험 끝까지 풀지 않음)
fn exec_mem(n: usize) -> &'static mut [u8] {
    // SAFETY: MEM_COMMIT|MEM_RESERVE, PAGE_EXECUTE_READWRITE
    let p = unsafe { VirtualAlloc(core::ptr::null_mut(), n, 0x3000, 0x40) } as *mut u8;
    assert!(!p.is_null());
    // SAFETY: 방금 받은 n 바이트
    unsafe { core::slice::from_raw_parts_mut(p, n) }
}

/// 가짜 칩을 붙여 켜고 버스 기록을 돌려준다
fn run(l: &load::Loaded, fw: &'static [u8], phy: &'static [u8]) -> (u64, Vec<String>, [u8; 6]) {
    let fake = Box::into_raw(Box::new(Fake { mem: HashMap::new(), dma: std::vec![0; DMA_NEED + 4096], us: 0, efuse: std_efuse(), fw_done: false, tr: Vec::new(), log: Vec::new() }));
    let host: &'static HostApi = Box::leak(Box::new(HostApi {
        magic: HOST_MAGIC,
        abi_version: ABI_V1,
        size: core::mem::size_of::<HostApi>() as u32,
        _pad: 0,
        ctx: fake.cast(),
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
        cfg_read: cfg_r,
        cfg_write: cfg_w,
        fatal,
        reserved: [0; 16],
    }));
    let mut files = DrvFiles { count: 2, _pad: 0, files: [FileRef { ptr: core::ptr::null(), len: 0 }; drvabi::MAX_FILES] };
    files.files[0] = FileRef { ptr: fw.as_ptr(), len: fw.len() };
    files.files[1] = FileRef { ptr: phy.as_ptr(), len: phy.len() };
    let files: &'static DrvFiles = Box::leak(Box::new(files));
    let mut dev = crate::wifi::BlockDev::new(l.api, l.name);
    assert_eq!(dev.open(host, files), 0);
    assert_eq!(dev.set_opt(OPT_RFK_STRICT, 0), 1, "가짜 칩은 보정 준비 비트를 못 냄 (c7f71f17 시험과 같이)");
    let st = (l.api.start)();
    let mac = wifi::dev::WifiDev::mac(&dev);
    // SAFETY: 시험이 만든 상자, 드라이버는 더 부르지 않는다
    let fk = unsafe { Box::from_raw(fake) };
    (st, fk.tr, mac)
}

fn reference(name: &str) -> Option<Vec<String>> {
    let dir = std::env::var("RTW_TRACE_REF").ok()?;
    let t = std::fs::read_to_string(std::format!("{dir}/rtw__tests__{name}.txt")).ok()?;
    Some(t.lines().skip(1).map(String::from).collect())
}

#[test]
fn real_drv_file_loads_and_drives_the_fake_chip_like_c7f71f17() {
    let Ok(path) = std::env::var("DRV_FILE") else {
        std::eprintln!("DRV_FILE 이 없어 건너뜀");
        return;
    };
    let img: &'static [u8] = Box::leak(std::fs::read(&path).unwrap().into_boxed_slice());
    let info = crate::pe::parse(img).unwrap();
    // 다른 종류로 올리려 하면 거절 (이미지는 새 메모리에)
    // SAFETY: 실행 메모리, 시험 끝까지 둔다
    let e = unsafe { load::load(img, exec_mem(info.image_size), drvabi::CLASS_LAN) };
    assert!(matches!(e, Err(load::LoadErr::Class { want: 4, got: 1 })), "종류 검사");
    // SAFETY: 위와 같음
    let l = unsafe { load::load(img, exec_mem(info.image_size), CLASS_WIFI) }.unwrap();
    assert_eq!((l.abi, l.class, l.name), (1, CLASS_WIFI, "Realtek RTL8822CE (Wi-Fi)"));
    assert_eq!(l.ids, [drvabi::PciId { vendor: 0x10EC, device: 0xC822 }]);
    assert_eq!((l.api.bar, l.api.dma_below_4g, l.api.bar_uc_bytes, l.api.dma_bytes, l.api.drv_version), (2, 1, 0x1_0000, 512 * 4096, 1));
    std::eprintln!("loaded: image {} bytes, {} relocations, abi {}", l.image_size, l.relocs, l.abi);

    // 1) 합성 펌웨어 (c7f71f17 `power_on_then_full_init_with_synthetic_files` 와 같은 켜기)
    let (fw, phy): (&'static [u8], &'static [u8]) = (Box::leak(synth_fw().into_boxed_slice()), Box::leak(std_phy().into_boxed_slice()));
    let (st, tr, mac) = run(&l, fw, phy);
    assert_eq!(crate::wifi::dev_state(st), wifi::dev::DevState::Ready);
    assert_eq!(mac, MAC);
    std::eprintln!("synthetic start: {} bus events", tr.len());
    if let Some(r) = reference("power_on_then_full_init_with_synthetic_files") {
        // 원본 시험은 켠 뒤 확인 읽기 14 번(r32·r16)을 더 했다 — 그 앞까지가 같아야 한다
        for (i, (a, b)) in tr.iter().zip(&r).enumerate() {
            assert_eq!(a, b, "줄 {i} 이 다름");
        }
        assert_eq!(r.len(), tr.len() + 14, "기록 길이 (끝: {:?})", &r[tr.len()..]);
        assert!(r[tr.len()..].iter().all(|l| l.starts_with("r32 ") || l.starts_with("r16 ")));
        std::eprintln!("synthetic trace == c7f71f17 ({} lines)", tr.len());
    }
    // 2) 실제 펌웨어 (c7f71f17 `real_firmware_and_phy_files_load_like_c` — 켠 뒤 버스를 안 만지므로 통째로 같아야 한다)
    if let Ok(dir) = std::env::var("RTW_FW_DIR") {
        let fw: &'static [u8] = Box::leak(std::fs::read(std::format!("{dir}/rtw8822c_fw.bin")).unwrap().into_boxed_slice());
        let phy: &'static [u8] = Box::leak(std::fs::read(std::format!("{dir}/rtw8822c_phy.bin")).unwrap().into_boxed_slice());
        let (st, tr, _) = run(&l, fw, phy);
        assert_eq!(crate::wifi::dev_state(st), wifi::dev::DevState::Ready);
        if let Some(r) = reference("real_firmware_and_phy_files_load_like_c") {
            for (i, (a, b)) in tr.iter().zip(&r).enumerate() {
                assert_eq!(a, b, "줄 {i} 이 다름");
            }
            assert_eq!(r.len(), tr.len(), "기록 길이");
            std::eprintln!("real firmware trace == c7f71f17 ({} lines)", tr.len());
        }
    }
}

use std::boxed::Box;
