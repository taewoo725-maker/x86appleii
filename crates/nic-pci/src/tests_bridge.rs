// made in Kim.T.W. 수정일 : 2026-12-19
//! 시험 공용: 가짜 칩(`Hw`+`Mem`)을 `drvabi::HostApi` 뒤에 세워 얼린 유선랜 블록을 부르는 다리, 그리고 내장 드라이버 쪽에서 같은 접근을 적는 기록 감싸개.
//! 블록과 내장 드라이버가 같은 가짜 칩에 **같은 순서로** 쓰는지(레지스터 쓰기·DMA 쓰기) 나란히 비교하는 데 쓴다 (`tests_block`).

use crate::{Hw, Mem};
use drvabi::{ABI_V1, Ctx, DrvFiles, FileRef, HOST_MAGIC, HostApi, MAX_FILES};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// 칩에 간 쓰기 하나 (읽기는 적지 않는다 — 기다림 반복 횟수가 시계 단위에 따라 달라질 수 있어서)
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    W8(usize, u8),
    W16(usize, u16),
    W32(usize, u32),
    Dma(usize, Vec<u8>),
}

pub type Log = Rc<RefCell<Vec<Op>>>;

pub fn new_log() -> Log {
    Rc::new(RefCell::new(Vec::new()))
}

/// 내장 드라이버용: 칩 쓰기를 적는 `Hw`
pub struct RecHw<H: Hw>(pub H, pub Log);
impl<H: Hw> Hw for RecHw<H> {
    fn r8(&self, o: usize) -> u8 {
        self.0.r8(o)
    }
    fn r16(&self, o: usize) -> u16 {
        self.0.r16(o)
    }
    fn r32(&self, o: usize) -> u32 {
        self.0.r32(o)
    }
    fn w8(&self, o: usize, v: u8) {
        self.1.borrow_mut().push(Op::W8(o, v));
        self.0.w8(o, v)
    }
    fn w16(&self, o: usize, v: u16) {
        self.1.borrow_mut().push(Op::W16(o, v));
        self.0.w16(o, v)
    }
    fn w32(&self, o: usize, v: u32) {
        self.1.borrow_mut().push(Op::W32(o, v));
        self.0.w32(o, v)
    }
    fn delay_us(&self, us: u32) {
        self.0.delay_us(us)
    }
    fn now_us(&self) -> u64 {
        self.0.now_us()
    }
}

/// 내장 드라이버용: DMA 쓰기를 적는 `Mem` (`w32` 는 4 바이트 쓰기로 적는다 — 블록은 `dma_write` 로 4 바이트를 쓰므로)
pub struct RecMem<M: Mem>(pub M, pub Log);
impl<M: Mem> Mem for RecMem<M> {
    fn dev_base(&self) -> u64 {
        self.0.dev_base()
    }
    fn size(&self) -> usize {
        self.0.size()
    }
    fn r32(&self, o: usize) -> u32 {
        self.0.r32(o)
    }
    fn w32(&self, o: usize, v: u32) {
        self.1.borrow_mut().push(Op::Dma(o, v.to_le_bytes().to_vec()));
        self.0.w32(o, v)
    }
    fn read(&self, o: usize, out: &mut [u8]) {
        self.0.read(o, out)
    }
    fn write(&self, o: usize, d: &[u8]) {
        self.1.borrow_mut().push(Op::Dma(o, d.to_vec()));
        self.0.write(o, d)
    }
}

/// 블록 쪽: 가짜 칩 + 기록 + 설정 공간 흉내
pub struct Bridge<H: Hw, M: Mem> {
    pub hw: H,
    pub mem: M,
    pub log: Log,
    /// `cfg_read` 가 돌려줄 값
    pub cfg_val: Cell<u32>,
    /// 블록이 쓴 설정 공간 (자리, 값)
    pub cfg_writes: RefCell<Vec<(u32, u32)>>,
    /// DMA 크기를 일부러 줄여 보이기
    pub dma_cap: Cell<Option<usize>>,
    pub base: u64,
}

fn br<'a, H: Hw, M: Mem>(c: Ctx) -> &'a Bridge<H, M> {
    // SAFETY: `host_api` 가 준 상자 주소 (시험이 살아 있는 동안만 불림)
    unsafe { &*(c as *const Bridge<H, M>) }
}

extern "efiapi" fn r8<H: Hw, M: Mem>(c: Ctx, o: u32) -> u8 {
    br::<H, M>(c).hw.r8(o as usize)
}
extern "efiapi" fn r16<H: Hw, M: Mem>(c: Ctx, o: u32) -> u16 {
    br::<H, M>(c).hw.r16(o as usize)
}
extern "efiapi" fn r32<H: Hw, M: Mem>(c: Ctx, o: u32) -> u32 {
    br::<H, M>(c).hw.r32(o as usize)
}
extern "efiapi" fn w8<H: Hw, M: Mem>(c: Ctx, o: u32, v: u8) {
    let b = br::<H, M>(c);
    b.log.borrow_mut().push(Op::W8(o as usize, v));
    b.hw.w8(o as usize, v)
}
extern "efiapi" fn w16<H: Hw, M: Mem>(c: Ctx, o: u32, v: u16) {
    let b = br::<H, M>(c);
    b.log.borrow_mut().push(Op::W16(o as usize, v));
    b.hw.w16(o as usize, v)
}
extern "efiapi" fn w32<H: Hw, M: Mem>(c: Ctx, o: u32, v: u32) {
    let b = br::<H, M>(c);
    b.log.borrow_mut().push(Op::W32(o as usize, v));
    b.hw.w32(o as usize, v)
}
extern "efiapi" fn dr<H: Hw, M: Mem>(c: Ctx, o: usize, p: *mut u8, n: usize) {
    // SAFETY: 블록이 준 `n` 바이트 칸
    br::<H, M>(c).mem.read(o, unsafe { core::slice::from_raw_parts_mut(p, n) })
}
extern "efiapi" fn dw<H: Hw, M: Mem>(c: Ctx, o: usize, p: *const u8, n: usize) {
    let b = br::<H, M>(c);
    // SAFETY: 블록이 준 `n` 바이트
    let d = unsafe { core::slice::from_raw_parts(p, n) };
    b.log.borrow_mut().push(Op::Dma(o, d.to_vec()));
    b.mem.write(o, d)
}
extern "efiapi" fn da<H: Hw, M: Mem>(c: Ctx, o: usize) -> u64 {
    br::<H, M>(c).base + o as u64
}
extern "efiapi" fn ds<H: Hw, M: Mem>(c: Ctx) -> usize {
    let b = br::<H, M>(c);
    b.dma_cap.get().unwrap_or_else(|| b.mem.size())
}
extern "efiapi" fn ms<H: Hw, M: Mem>(c: Ctx) -> u32 {
    (br::<H, M>(c).hw.now_us() / 1000) as u32
}
extern "efiapi" fn us<H: Hw, M: Mem>(c: Ctx, n: u32) {
    br::<H, M>(c).hw.delay_us(n)
}
extern "efiapi" fn fence(_: Ctx) {}
extern "efiapi" fn host_log(_: Ctx, _: *const u8, _: usize) {}
extern "efiapi" fn cfg_r<H: Hw, M: Mem>(c: Ctx, _o: u32) -> u32 {
    br::<H, M>(c).cfg_val.get()
}
extern "efiapi" fn cfg_w<H: Hw, M: Mem>(c: Ctx, o: u32, v: u32) {
    br::<H, M>(c).cfg_writes.borrow_mut().push((o, v));
}
extern "efiapi" fn fatal(_: Ctx, p: *const u8, n: usize) {
    // SAFETY: 블록이 준 글
    panic!("{}", core::str::from_utf8(unsafe { core::slice::from_raw_parts(p, n) }).unwrap_or("?"));
}

/// 호스트 표 + 그 뒤의 다리를 한 묶음으로 (표의 `ctx` 가 다리를 가리킨다)
pub struct Side<H: Hw, M: Mem> {
    pub bridge: Box<Bridge<H, M>>,
    pub api: Box<HostApi>,
    pub files: Box<DrvFiles>,
}

impl<H: Hw, M: Mem> Side<H, M> {
    pub fn new(hw: H, mem: M, base: u64, log: Log) -> Self {
        let bridge = Box::new(Bridge { hw, mem, log, cfg_val: Cell::new(0), cfg_writes: RefCell::new(Vec::new()), dma_cap: Cell::new(None), base });
        let ctx = (&*bridge as *const Bridge<H, M>) as *mut core::ffi::c_void;
        let api = Box::new(HostApi {
            magic: HOST_MAGIC,
            abi_version: ABI_V1,
            size: core::mem::size_of::<HostApi>() as u32,
            _pad: 0,
            ctx,
            r8: r8::<H, M>,
            r16: r16::<H, M>,
            r32: r32::<H, M>,
            w8: w8::<H, M>,
            w16: w16::<H, M>,
            w32: w32::<H, M>,
            dma_read: dr::<H, M>,
            dma_write: dw::<H, M>,
            dma_addr: da::<H, M>,
            dma_size: ds::<H, M>,
            ms: ms::<H, M>,
            delay_us: us::<H, M>,
            fence,
            log: host_log,
            cfg_read: cfg_r::<H, M>,
            cfg_write: cfg_w::<H, M>,
            fatal,
            reserved: [0; 16],
        });
        let files = Box::new(DrvFiles { count: 0, _pad: 0, files: [FileRef { ptr: core::ptr::null(), len: 0 }; MAX_FILES] });
        Self { bridge, api, files }
    }

    /// 블록에 건넬 표 주소 (이 묶음이 살아 있는 동안 유효)
    pub fn host(&self) -> *const HostApi {
        &*self.api as *const HostApi
    }
    pub fn files(&self) -> *const DrvFiles {
        &*self.files
    }
}

/// 진짜 `.DRV` 파일(`build_drv.ps1` 이 `무선랜에 관한 모든것\블록\LAN\<이름>\<이름>_v1.DRV` 에 만든 것)을 관리자의 PE 적재기(`drvmgr::lan::load_lan`)로
/// 실행 메모리에 올려 함수 표를 돌려준다. Windows 호스트에서만, 파일이 없으면 `None`(시험이 건너뜀). 환경 변수 `LAN_DRV_DIR` 로 폴더를 바꿀 수 있다.
#[cfg(windows)]
pub fn load_real(name: &str) -> Option<&'static drvabi::lan::LanApi> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualAlloc(addr: *mut core::ffi::c_void, size: usize, ty: u32, prot: u32) -> *mut core::ffi::c_void;
    }
    let dir = std::env::var("LAN_DRV_DIR").unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../../무선랜에 관한 모든것/블록/LAN").into());
    let path = format!("{dir}/{name}/{name}_v1.DRV");
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("{path} 가 없어 건너뜀");
        return None;
    };
    let img: &'static [u8] = Box::leak(bytes.into_boxed_slice());
    let info = drvmgr::pe::parse(img).expect("pe");
    // SAFETY: MEM_COMMIT|MEM_RESERVE, PAGE_EXECUTE_READWRITE — 시험 끝까지 둔다
    let p = unsafe { VirtualAlloc(core::ptr::null_mut(), info.image_size, 0x3000, 0x40) } as *mut u8;
    assert!(!p.is_null());
    // SAFETY: 방금 받은 `image_size` 바이트
    let mem: &'static mut [u8] = unsafe { core::slice::from_raw_parts_mut(p, info.image_size) };
    // SAFETY: 실행 메모리, 시험 끝까지 풀지 않는다. 파일은 우리가 빌드한 블록
    let l = unsafe { drvmgr::lan::load_lan(img, mem) }.expect("load_lan");
    assert!(l.name.len() > 4 && !l.ids.is_empty());
    Some(l.api)
}

#[cfg(not(windows))]
pub fn load_real(_name: &str) -> Option<&'static drvabi::lan::LanApi> {
    None
}
