// made in Kim.T.W. 수정일 : 2026-12-19
//! 연결부: 본체의 호스트 함수 표([`drvabi::HostApi`])로 칩 길([`crate::edu::Hw`])을 만들고, 드라이버 함수 표([`drvabi::DrvApi`])를 내준다.
//! 파일(`src/bin/v<N>.rs`)마다 [`table`] 로 자기 표(종류·ABI 판·블록 판)를 만들고 [`entry`] 에 동작([`Mode`])과 함께 건넨다.
//! 본체는 부팅 때 메인 코어에서 `open`·`start` 를, 그 뒤 IO 코어에서 나머지를 부른다(겹쳐 부르지 않는다 — drvabi 약속).

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicPtr, AtomicU8, Ordering};

use drvabi::{ABI_V1, ApC, DEV_FAILED, DEV_OFF, DEV_READY, DRV_MAGIC, DrvApi, DrvFiles, HOST_MAGIC, HostApi, KeyC, pack, unpack};

use crate::Mode;
use crate::ap::{self, Fake};
use crate::edu::{self, Hw};

/// 칩 이름
pub const NAME: &str = "QEMU edu test device (Wi-Fi test block)";
/// 맡는 장치
pub static IDS: [drvabi::PciId; 1] = [crate::EDU_ID];
/// 자료 파일 첫 줄이 이 글로 시작해야 한다 (BLOCK.INI `Data=` 가 건네졌는지 확인)
pub const DATA_TAG: &[u8] = b"X86MSX QEMUTEST DATA";

/// 호스트 표로 만든 칩 길
pub struct HostBus {
    h: *const HostApi,
}

impl HostBus {
    fn api(&self) -> &HostApi {
        // SAFETY: `t_open` 이 `host_ok` 로 확인한 표 (프로그램 끝까지 산다 — drvabi 약속)
        unsafe { &*self.h }
    }
}

/// 호스트 표가 v1 이상인가 (표지·판·크기)
///
/// # Safety
/// `h` 는 널이거나 읽을 수 있는 호스트 표여야 한다.
pub unsafe fn host_ok(h: *const HostApi) -> bool {
    if h.is_null() {
        return false;
    }
    // SAFETY: 널이 아닌 호스트 표 — 앞 세 칸만 먼저 읽는다
    let (m, v, s) = unsafe { ((*h).magic, (*h).abi_version, (*h).size) };
    m == HOST_MAGIC && v >= ABI_V1 && s as usize >= core::mem::size_of::<HostApi>()
}

struct Line {
    b: [u8; 160],
    n: usize,
}

impl core::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for &c in s.as_bytes() {
            if self.n < self.b.len() {
                self.b[self.n] = c;
                self.n += 1;
            }
        }
        Ok(())
    }
}

impl Hw for HostBus {
    fn r32(&mut self, off: u32) -> u32 {
        let h = self.api();
        (h.r32)(h.ctx, off)
    }
    fn w32(&mut self, off: u32, v: u32) {
        let h = self.api();
        (h.w32)(h.ctx, off, v)
    }
    fn dma_write(&mut self, off: usize, data: &[u8]) {
        let h = self.api();
        (h.dma_write)(h.ctx, off, data.as_ptr(), data.len())
    }
    fn dma_read(&mut self, off: usize, out: &mut [u8]) {
        let h = self.api();
        (h.dma_read)(h.ctx, off, out.as_mut_ptr(), out.len())
    }
    fn dma_addr(&mut self, off: usize) -> u64 {
        let h = self.api();
        (h.dma_addr)(h.ctx, off)
    }
    fn dma_size(&mut self) -> usize {
        let h = self.api();
        (h.dma_size)(h.ctx)
    }
    fn ms(&mut self) -> u32 {
        let h = self.api();
        (h.ms)(h.ctx)
    }
    fn delay_us(&mut self, us: u32) {
        let h = self.api();
        (h.delay_us)(h.ctx, us)
    }
    fn fence(&mut self) {
        let h = self.api();
        (h.fence)(h.ctx)
    }
    fn log(&mut self, a: core::fmt::Arguments<'_>) {
        let mut l = Line { b: [0; 160], n: 0 };
        let _ = core::fmt::Write::write_fmt(&mut l, a);
        let h = self.api();
        (h.log)(h.ctx, l.b.as_ptr(), l.n);
    }
}

// ---------------------------------------------------------------- 드라이버 하나 (정적 메모리)
struct State {
    bus: Option<HostBus>,
    dev: u64,
    ap: Fake,
    host_abi: u64,
}

struct Slot(UnsafeCell<State>);
// SAFETY: 본체는 한 번에 한 코어에서만 부른다 (부팅 때 메인 → 그 뒤 IO 코어, 겹치지 않음 — drvabi 약속)
unsafe impl Sync for Slot {}

static SLOT: Slot = Slot(UnsafeCell::new(State { bus: None, dev: pack(DEV_OFF, 0), ap: Fake::new(), host_abi: 0 }));
static MODE: AtomicU8 = AtomicU8::new(0);
/// 패닉 때 알릴 호스트 표
pub static HOST: AtomicPtr<HostApi> = AtomicPtr::new(core::ptr::null_mut());

fn st() -> &'static mut State {
    // SAFETY: 위 Sync 설명 — 부르는 쪽은 한 번에 하나다
    unsafe { &mut *SLOT.0.get() }
}

fn mode() -> Mode {
    match MODE.load(Ordering::Relaxed) {
        1 => Mode::FailStart,
        2 => Mode::HangStart,
        3 => Mode::OpenFail,
        _ => Mode::Ok,
    }
}

/// 진입점 몸통: 표지·판을 보고 표 주소를 돌려준다 (0 = 못 함)
pub fn entry(m: Mode, t: &'static Table, magic: u64, host_abi: u64) -> usize {
    if magic != drvabi::ENTRY_MAGIC || host_abi < u64::from(ABI_V1) {
        return 0;
    }
    MODE.store(m as u8, Ordering::Relaxed);
    st().host_abi = host_abi;
    &t.0 as *const DrvApi as usize
}

fn data_ok(f: &DrvFiles) -> bool {
    if f.count < 1 {
        return false;
    }
    let r = f.files[0];
    if r.ptr.is_null() || r.len < DATA_TAG.len() {
        return false;
    }
    // SAFETY: 본체는 자료 파일을 프로그램 끝까지 풀지 않는다 (drvabi 약속) — 주소·길이 그대로
    let d = unsafe { core::slice::from_raw_parts(r.ptr, r.len) };
    d.starts_with(DATA_TAG)
}

extern "efiapi" fn t_open(host: *const HostApi, files: *const DrvFiles) -> i32 {
    // SAFETY: 본체가 준 표 주소 (drvabi 약속)
    if !unsafe { host_ok(host) } || files.is_null() {
        return -1;
    }
    HOST.store(host.cast_mut(), Ordering::Release);
    let s = st();
    s.bus = Some(HostBus { h: host });
    s.ap = Fake::new();
    s.dev = pack(DEV_OFF, 0);
    let m = mode();
    // SAFETY: 널이 아닌 자료 묶음 (본체가 끝까지 둔다)
    let data = data_ok(unsafe { &*files });
    let Some(b) = s.bus.as_mut() else { return -1 };
    b.log(format_args!("QEMUTEST: open mode={} host_abi={} data_ok={}", m.word(), s.host_abi, u8::from(data)));
    if m == Mode::OpenFail {
        return -7;
    }
    if !data {
        return -2;
    }
    0
}

extern "efiapi" fn t_set_opt(_: u32, _: u32) -> u32 {
    0
}

extern "efiapi" fn t_begin() {}

extern "efiapi" fn t_start() -> u64 {
    let s = st();
    let Some(b) = s.bus.as_mut() else { return pack(DEV_FAILED, 1) };
    let m = mode();
    if m == Mode::HangStart {
        b.log(format_args!("QEMUTEST: start hangs on purpose (mode=hang-start) - the PC must be reset"));
        loop {
            core::hint::spin_loop();
        }
    }
    if let Err(e) = edu::probe(b) {
        b.log(format_args!("QEMUTEST: edu probe failed {e:?}"));
        s.dev = pack(DEV_FAILED, 10 + e as i32);
        return s.dev;
    }
    if m == Mode::FailStart {
        b.log(format_args!("QEMUTEST: start fails on purpose (mode=fail-start)"));
        s.dev = pack(DEV_FAILED, 77);
        return s.dev;
    }
    let t0 = b.ms();
    s.ap.prepare();
    let t1 = b.ms();
    b.log(format_args!("QEMUTEST: ready (pmk {} ms)", t1.wrapping_sub(t0)));
    s.dev = pack(DEV_READY, 0);
    s.dev
}

extern "efiapi" fn t_power_off() {
    let s = st();
    s.dev = pack(DEV_OFF, 0);
    s.ap.disassoc();
}

extern "efiapi" fn t_poll(now: u32) {
    st().ap.poll(now);
}

extern "efiapi" fn t_state() -> u64 {
    st().dev
}

extern "efiapi" fn t_mac(out: *mut u8) {
    if out.is_null() {
        return;
    }
    // SAFETY: 본체가 준 6 바이트 칸
    unsafe { core::ptr::copy_nonoverlapping(ap::MAC.as_ptr(), out, 6) };
}

fn now() -> u32 {
    st().bus.as_mut().map_or(0, |b| b.ms())
}

extern "efiapi" fn t_scan_start() -> u32 {
    let n = now();
    u32::from(st().ap.scan_start(n))
}

extern "efiapi" fn t_scanning() -> u32 {
    let n = now();
    u32::from(st().ap.scanning(n))
}

extern "efiapi" fn t_ap_count() -> u32 {
    u32::from(st().ap.visible)
}

extern "efiapi" fn t_ap_get(i: u32, out: *mut ApC) -> u32 {
    if i != 0 || out.is_null() || !st().ap.visible {
        return 0;
    }
    // SAFETY: 본체가 준 칸 하나
    unsafe { out.write(st().ap.ap()) };
    1
}

extern "efiapi" fn t_assoc_start(a: *const ApC, ssid: *const u8, len: usize) -> u32 {
    if a.is_null() || ssid.is_null() || len > 32 {
        return 0;
    }
    // SAFETY: 본체가 준 공유기 한 칸과 `len` 바이트 이름
    let (bssid, name) = unsafe { ((*a).bssid, core::slice::from_raw_parts(ssid, len)) };
    let s = st();
    let Some(b) = s.bus.as_mut() else { return 0 };
    u32::from(s.ap.assoc_start(b, &bssid, name))
}

extern "efiapi" fn t_assoc_state() -> u64 {
    pack(st().ap.assoc, 0)
}

extern "efiapi" fn t_install_key(k: *const KeyC) -> u32 {
    if k.is_null() {
        return 0;
    }
    let s = st();
    s.ap.keys += 1;
    // SAFETY: 본체가 준 키 한 칸
    let pairwise = unsafe { (*k).pairwise };
    if let Some(b) = s.bus.as_mut() {
        b.log(format_args!("QEMUTEST: install {} key", if pairwise != 0 { "pairwise" } else { "group" }));
    }
    1
}

extern "efiapi" fn t_port_open(open: u32) {
    if let Some(b) = st().bus.as_mut() {
        b.log(format_args!("QEMUTEST: port {}", if open != 0 { "open" } else { "closed" }));
    }
}

extern "efiapi" fn t_disassoc() {
    st().ap.disassoc();
}

extern "efiapi" fn t_tx_eth(p: *const u8, len: usize) -> u32 {
    if p.is_null() {
        return 0;
    }
    let s = st();
    let Some(b) = s.bus.as_mut() else { return 0 };
    // SAFETY: 본체가 준 `len` 바이트
    u32::from(s.ap.tx(b, unsafe { core::slice::from_raw_parts(p, len) }))
}

extern "efiapi" fn t_rx_eth(p: *mut u8, cap: usize) -> usize {
    if p.is_null() {
        return 0;
    }
    let s = st();
    let Some(b) = s.bus.as_mut() else { return 0 };
    // SAFETY: 본체가 준 `cap` 바이트 칸
    s.ap.rx(b, unsafe { core::slice::from_raw_parts_mut(p, cap) })
}

extern "efiapi" fn t_link_lost() -> u32 {
    0
}

extern "efiapi" fn t_link_note(v: u64, _: *const ApC) {
    let (k, c) = unpack(v);
    if let Some(b) = st().bus.as_mut() {
        b.log(format_args!("QEMUTEST: link state {k} code {c}"));
    }
}

/// 정적 표 감싸개 (`DrvApi` 는 포인터를 가져 그대로는 정적 값이 될 수 없다)
#[repr(transparent)]
pub struct Table(pub DrvApi);
// SAFETY: 표 안의 포인터는 이미지 안 상수(이름·장치 표)를 가리키고 바뀌지 않는다
unsafe impl Sync for Table {}

/// 파일 하나의 표: 종류(`drvabi::CLASS_*`)·알리는 ABI 판·블록 판
pub const fn table(class: u32, abi: u32, drv_version: u32) -> Table {
    Table(DrvApi {
        magic: DRV_MAGIC,
        abi_version: abi,
        size: core::mem::size_of::<DrvApi>() as u32,
        class,
        drv_version,
        _pad: 0,
        name: NAME.as_ptr(),
        name_len: NAME.len(),
        ids: IDS.as_ptr(),
        ids_len: IDS.len(),
        bar: 0,               // edu: 레지스터는 BAR0 (MMIO 1 MiB)
        dma_below_4g: 1,      // edu DMA 엔진은 32 비트 주소 칸에 쓴다
        bar_uc_bytes: 0x1000, // 레지스터 칸
        dma_bytes: 2 * 4096,  // 왕복 시험 칸
        open: t_open,
        set_opt: t_set_opt,
        begin: t_begin,
        start: t_start,
        power_off: t_power_off,
        poll: t_poll,
        state: t_state,
        mac: t_mac,
        scan_start: t_scan_start,
        scanning: t_scanning,
        ap_count: t_ap_count,
        ap_get: t_ap_get,
        assoc_start: t_assoc_start,
        assoc_state: t_assoc_state,
        install_key: t_install_key,
        port_open: t_port_open,
        disassoc: t_disassoc,
        tx_eth: t_tx_eth,
        rx_eth: t_rx_eth,
        link_lost: t_link_lost,
        link_note: t_link_note,
        reserved: [0; 16],
    })
}

/// 패닉: 본체에 글을 남긴다 (그 뒤 이 드라이버는 멈춘다)
pub fn panic_note(info: &core::panic::PanicInfo<'_>) {
    let h = HOST.load(Ordering::Acquire);
    // SAFETY: `t_open` 이 확인해 둔 호스트 표 (없으면 널)
    if unsafe { host_ok(h) } {
        let mut l = Line { b: [0; 160], n: 0 };
        let _ = core::fmt::Write::write_fmt(&mut l, format_args!("QEMUTEST panic: {}", info.message()));
        // SAFETY: `host_ok` 로 확인한 호스트 표
        let api = unsafe { &*h };
        (api.fatal)(api.ctx, l.b.as_ptr(), l.n);
    }
}

/// 진입점·패닉 처리를 만든다 (`src/bin/v<N>.rs` 에서 한 줄)
#[macro_export]
macro_rules! qemutest_block {
    ($mode:expr, $class:expr, $abi:expr, $ver:expr) => {
        #[cfg(target_os = "uefi")]
        mod pe {
            static TABLE: $crate::abi::Table = $crate::abi::table($class, $abi, $ver);

            /// 진입점 (링커가 이미지의 시작 주소로 쓰는 이름)
            #[unsafe(export_name = "efi_main")]
            pub extern "efiapi" fn efi_main(magic: u64, host_abi: u64) -> usize {
                $crate::abi::entry($mode, &TABLE, magic, host_abi)
            }

            #[panic_handler]
            fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
                $crate::abi::panic_note(info);
                loop {
                    core::hint::spin_loop();
                }
            }
        }

        #[cfg(not(target_os = "uefi"))]
        fn main() {
            // 호스트에서는 표만 만들어 본다 (빌드 확인용)
            let _ = $crate::abi::table($class, $abi, $ver);
        }
    };
}

#[cfg(test)]
pub(crate) fn test_entry(m: Mode, t: &'static Table) -> usize {
    entry(m, t, drvabi::ENTRY_MAGIC, u64::from(drvabi::ABI_MAX))
}
