// made in Kim.T.W. 수정일 : 2026-12-19
//! 연결부: X86MSX(호스트)의 [`UsbWifiHost`] (USB 길: 제조사 제어 요청·벌크 OUT·벌크 IN 하나 꺼내기) 를 [`UsbBus`] 로 감싸고,
//! [`UsbWifiApi`] 함수 표(WIFI 종류의 USB 변형, drvabi `usbwifi`)를 내준다.
//!
//! - 호스트는 IO 코어에서만, 한 번에 하나씩 부른다. 부를 때마다 예산(제어 64·벌크 16·60 ms)을 새로 매긴다 — 이 블록의 걸음은 그보다 작다.
//! - 켜기는 `begin` 뒤 `poll` 걸음으로만 (1단계 [`Bringup`] → 2단계 [`MacInit`]). `start`(막고 켜기)는 쓰지 않는다 — 늘 `DEV_FAILED`.
//! - 스캔·결합·송수신은 아직 없다 (3단계): `scan_start`·`assoc_start` 는 0(못 함)을 돌려주고, 호스트는 이 장치를 "켜졌지만 연결 못 함" 으로 둔다.
//! - 블록이 호스트 표가 없거나 모자라면(`open` 음수) 아무것도 하지 않는다 — 옛 호스트는 이 표를 처음부터 거절한다 (drvabi `usbwifi` 머리말).

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

use drvabi::usbwifi::{MAX_CTL_LEN, USB_WIFI_FNS, UsbWifiApi, UsbWifiHost, VARIANT_USB_WIFI};
use drvabi::{ABI_V1, AS_FAILED, ApC, CLASS_WIFI, DEV_FAILED, DEV_OFF, DEV_READY, DEV_STARTING, DRV_MAGIC, DrvFiles, HOST_MAGIC, KeyC, PciId, pack};

use crate::bus::UsbBus;
use crate::dot11::Ap;
use crate::chip::{Bringup, Status};
use crate::init::{InitStatus, MacInit};
use crate::link::Link;
use crate::mcu::Seq;

/// 이 블록의 판 (`MT7610U_v7`)
pub const DRV_VERSION: u32 = 7;
/// 블록 이름 (이미지 안)
pub const NAME: &str = "MediaTek MT7610U (MT76x0U) USB 802.11ac 1x1";

/// 맡는 USB `vid:pid` (usb-host `usbwifi::IDS` 와 같은 25 개 — 리눅스 mt76x0u 표, 원본 드라이버 표의 8 개를 모두 품음)
pub static IDS: [PciId; 25] = {
    const fn id(vendor: u16, device: u16) -> PciId {
        PciId { vendor, device }
    }
    [
        id(0x0E8D, 0x7610),
        id(0x148F, 0x7610),
        id(0x13B1, 0x003E),
        id(0x7392, 0xA711),
        id(0x7392, 0xB711),
        id(0x7392, 0xC711),
        id(0x148F, 0x761A),
        id(0x148F, 0x760A),
        id(0x0B05, 0x17D1),
        id(0x0B05, 0x17DB),
        id(0x0DF6, 0x0075),
        id(0x0DF6, 0x0079),
        id(0x2019, 0xAB31),
        id(0x2001, 0x3D02),
        id(0x0586, 0x3425),
        id(0x07B8, 0x7610),
        id(0x04BB, 0x0951),
        id(0x057C, 0x8502),
        id(0x293C, 0x5702),
        id(0x20F4, 0x806B),
        id(0x2357, 0x0123),
        id(0x2357, 0x010B),
        id(0x2357, 0x0105),
        id(0x0E8D, 0x7630),
        id(0x0E8D, 0x7650),
    ]
};

/// `open` 이 받아 둔 호스트 표 (없으면 널)
pub static HOST: AtomicPtr<UsbWifiHost> = AtomicPtr::new(core::ptr::null_mut());

/// 호스트 표가 v1 이상인가 (표지·판·크기)
///
/// # Safety
/// `h` 는 널이거나 읽을 수 있는 호스트 표(앞 12 바이트 이상)여야 한다.
pub unsafe fn host_ok(h: *const UsbWifiHost) -> bool {
    if h.is_null() {
        return false;
    }
    // SAFETY: 널이 아닌 호스트 표 — 앞 세 칸(표지·판·크기)만 먼저 읽는다.
    let (m, v, s) = unsafe { ((*h).magic, (*h).abi_version, (*h).size) };
    m == HOST_MAGIC && v >= ABI_V1 && s as usize >= core::mem::size_of::<UsbWifiHost>()
}

fn host<'a>() -> Option<&'a UsbWifiHost> {
    let h = HOST.load(Ordering::Acquire);
    // SAFETY: `t_open` 이 `host_ok` 로 확인해 둔 표 (호스트가 끝까지 산다)
    if unsafe { host_ok(h) } { Some(unsafe { &*h }) } else { None }
}

/// 호스트 USB 길 → [`UsbBus`]
pub struct HostBus<'a>(pub &'a UsbWifiHost);

impl UsbBus for HostBus<'_> {
    fn ctl(&mut self, req_type: u8, req: u8, value: u16, index: u16, buf: &mut [u8], timeout_ms: u32) -> Result<usize, i32> {
        let n = buf.len().min(MAX_CTL_LEN);
        let r = (self.0.ctl)(self.0.ctx, req_type, req, value, index, buf.as_mut_ptr(), n as u16, timeout_ms);
        if r >= 0 { Ok(r as usize) } else { Err(r) }
    }
    fn bulk_out(&mut self, ep: u8, data: &[u8], timeout_ms: u32) -> Result<(), i32> {
        let r = (self.0.bulk_out)(self.0.ctx, u32::from(ep), data.as_ptr(), data.len(), timeout_ms);
        if r == 0 { Ok(()) } else { Err(r) }
    }
    fn bulk_in(&mut self, ep: u8, buf: &mut [u8]) -> Result<usize, i32> {
        let r = (self.0.bulk_in)(self.0.ctx, u32::from(ep), buf.as_mut_ptr(), buf.len());
        if r >= 0 { Ok((r as usize).min(buf.len())) } else { Err(r as i32) }
    }
    fn ms(&mut self) -> u32 {
        (self.0.ms)(self.0.ctx)
    }
    fn delay_us(&mut self, us: u32) {
        (self.0.delay_us)(self.0.ctx, us)
    }
    fn log(&mut self, line: &str) {
        (self.0.log)(self.0.ctx, line.as_ptr(), line.len())
    }
}

/// 동글 하나의 상태 (블록 하나에 하나)
pub struct Dev {
    pub up: Bringup,
    pub init: MacInit,
    pub seq: Seq,
    pub begun: bool,
    /// 2단계 결과를 한 번만 적는다
    pub noted: bool,
    pub fw: &'static [u8],
    pub link: Link,
    pub scan_passive: bool,
}

impl Dev {
    pub const fn new() -> Self {
        Self { up: Bringup::new(), init: MacInit::new(), seq: Seq(8), begun: false, noted: false, fw: &[], link: Link::new(), scan_passive: false }
    }

    /// 한 걸음 (1단계 → 2단계)
    pub fn step<B: UsbBus + ?Sized>(&mut self, bus: &mut B) {
        if !self.begun {
            return;
        }
        match self.up.step(bus, self.fw) {
            Status::Ready => {}
            _ => return,
        }
        let s = self.init.step(bus, &mut self.seq);
        if s == InitStatus::Ready {
            let now = bus.ms();
            self.link.start(self.up.info.mac, now);
            self.link.step(bus);
        }
        if s == InitStatus::Busy || self.noted {
            return;
        }
        self.noted = true;
        let mut l = Line { b: [0; 120], n: 0 };
        let i = self.init.info;
        let _ = match s {
            InitStatus::Ready => core::fmt::Write::write_fmt(&mut l, format_args!("MT76U.stage2 res=ok ms={} mcu={} r22={:02x} (stage 3 = MAC on, channel, calibration next)", i.ms, i.mcu_msgs, i.rf_r22)),
            InitStatus::Failed(f) => core::fmt::Write::write_fmt(&mut l, format_args!("MT76U.fail code={} pc={} why={:?}", f.code(), self.init.pc(), f)),
            InitStatus::Busy => Ok(()),
        };
        if let Ok(t) = core::str::from_utf8(&l.b[..l.n]) {
            bus.log(t);
        }
    }

    /// 상태 ([`pack`], 종류 `DEV_*`)
    pub fn state(&self) -> u64 {
        if !self.begun {
            return pack(DEV_OFF, 0);
        }
        match (self.up.status(), self.init.status()) {
            (Status::Failed(f), _) => pack(DEV_FAILED, f.code()),
            (Status::Ready, InitStatus::Ready) => match (self.link.failed(), self.link.booted()) {
                (Some(c), _) => pack(DEV_FAILED, c),
                (None, true) => pack(DEV_READY, 0),
                _ => pack(DEV_STARTING, 0),
            },
            (Status::Ready, InitStatus::Failed(f)) => pack(DEV_FAILED, f.code()),
            _ => pack(DEV_STARTING, 0),
        }
    }
}

impl Dev {
    /// 처음 상태로 (큰 배열이 든 [`Link`] 를 스택에 새로 만들지 않고 제자리에서)
    pub fn reset(&mut self, fw: &'static [u8]) {
        self.up = Bringup::new();
        self.init = MacInit::new();
        self.seq = Seq(8);
        self.begun = false;
        self.noted = false;
        self.fw = fw;
        self.link.reinit();
        self.scan_passive = false;
    }
}

impl Default for Dev {
    fn default() -> Self {
        Self::new()
    }
}

struct Line {
    b: [u8; 120],
    n: usize,
}

impl core::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let k = s.len().min(self.b.len() - self.n);
        self.b[self.n..self.n + k].copy_from_slice(&s.as_bytes()[..k]);
        self.n += k;
        Ok(())
    }
}

struct Slot {
    d: UnsafeCell<Dev>,
    live: AtomicBool,
}
// SAFETY: 호스트는 한 번에 한 코어(IO 코어)에서만, 겹치지 않게 부른다 (drvabi 약속).
unsafe impl Sync for Slot {}

static SLOT: Slot = Slot { d: UnsafeCell::new(Dev::new()), live: AtomicBool::new(false) };

fn dev() -> Option<&'static mut Dev> {
    // SAFETY: 위 약속 — 동시에 두 번 빌리지 않는다 (블록 함수 하나 안에서만 쓰고 돌아간다).
    SLOT.live.load(Ordering::Acquire).then(|| unsafe { &mut *SLOT.d.get() })
}

extern "efiapi" fn t_open(h: *const UsbWifiHost, files: *const DrvFiles) -> i32 {
    // SAFETY: 호스트가 준 표 — `host_ok` 가 앞 칸만 먼저 본다
    if !unsafe { host_ok(h) } {
        return -1;
    }
    if files.is_null() {
        return -2;
    }
    // SAFETY: 널이 아닌 자료 파일 묶음 (호스트가 끝까지 풀지 않는다)
    let f = unsafe { &*files };
    if f.count < 1 || f.files[0].ptr.is_null() || f.files[0].len == 0 {
        return -3;
    }
    // SAFETY: 호스트가 끝까지 들고 있는 펌웨어 바이트 (읽기만)
    let fw: &'static [u8] = unsafe { core::slice::from_raw_parts(f.files[0].ptr, f.files[0].len) };
    HOST.store(h as *mut UsbWifiHost, Ordering::Release);
    // SAFETY: 아직 아무도 빌리지 않았다 (live 거짓)
    let d = unsafe { &mut *SLOT.d.get() };
    d.reset(fw);
    SLOT.live.store(true, Ordering::Release);
    0
}

extern "efiapi" fn t_set_opt(id: u32, val: u32) -> u32 {
    // 1 = 훑기 방식 (0 능동 · 1 수동), 2 = 데이터 속도 (OFDM 번호 0..7)
    let Some(d) = dev() else { return 0 };
    match id {
        1 => {
            d.scan_passive = val != 0;
            1
        }
        2 if val < 8 => {
            d.link.data_rate = val as u8;
            1
        }
        _ => 0,
    }
}

extern "efiapi" fn t_begin() {
    if let Some(d) = dev() {
        let fw = d.fw;
        d.reset(fw);
        d.begun = true;
    }
}

extern "efiapi" fn t_start() -> u64 {
    pack(DEV_FAILED, -1)
}

extern "efiapi" fn t_power_off() {
    if let Some(d) = dev() {
        d.begun = false;
    }
}

extern "efiapi" fn t_poll(_now: u32) {
    if let (Some(d), Some(h)) = (dev(), host()) {
        d.step(&mut HostBus(h));
    }
}

extern "efiapi" fn t_state() -> u64 {
    dev().map_or(pack(DEV_OFF, 0), |d| d.state())
}

extern "efiapi" fn t_mac(out: *mut u8) {
    if out.is_null() {
        return;
    }
    let m = dev().map_or([0; 6], |d| d.up.info.mac);
    // SAFETY: 호스트가 준 6 바이트 칸
    unsafe { core::ptr::copy_nonoverlapping(m.as_ptr(), out, 6) };
}

extern "efiapi" fn t_scan_start() -> u32 {
    dev().map_or(0, |d| u32::from(d.link.scan_start(d.scan_passive)))
}

extern "efiapi" fn t_scanning() -> u32 {
    dev().map_or(0, |d| u32::from(d.link.scanning()))
}

extern "efiapi" fn t_ap_count() -> u32 {
    dev().map_or(0, |d| d.link.aps().len() as u32)
}

fn ap_to_c(a: &Ap) -> ApC {
    ApC { ssid: a.ssid, ssid_len: a.ssid_len, bssid: a.bssid, chan: a.chan, freq: a.freq, rssi: a.rssi, cap: a.cap, sec: a.sec, rsn_len: a.rsn_len, rsn: a.rsn }
}

fn ap_from_c(c: &ApC) -> Ap {
    Ap { ssid: c.ssid, ssid_len: c.ssid_len.min(32), bssid: c.bssid, chan: c.chan, freq: c.freq, rssi: c.rssi, sec: c.sec, cap: c.cap, rsn: c.rsn, rsn_len: c.rsn_len.min(48) }
}

extern "efiapi" fn t_ap_get(i: u32, out: *mut ApC) -> u32 {
    if out.is_null() {
        return 0;
    }
    let Some(d) = dev() else { return 0 };
    let Some(a) = d.link.aps().get(i as usize) else { return 0 };
    // SAFETY: 호스트가 준 쓸 수 있는 `ApC` 한 칸
    unsafe { out.write(ap_to_c(a)) };
    1
}

extern "efiapi" fn t_assoc_start(ap: *const ApC, ssid: *const u8, len: usize) -> u32 {
    if ap.is_null() || ssid.is_null() || len == 0 || len > 32 {
        return 0;
    }
    let Some(d) = dev() else { return 0 };
    // SAFETY: 호스트가 준 읽을 수 있는 `ApC` 와 SSID 바이트
    let (a, s) = unsafe { (ap_from_c(&*ap), core::slice::from_raw_parts(ssid, len)) };
    u32::from(d.link.assoc_start(&a, s))
}

extern "efiapi" fn t_assoc_state() -> u64 {
    let Some(d) = dev() else { return pack(AS_FAILED, -1) };
    let (k, c) = d.link.assoc_state();
    pack(k, c)
}

extern "efiapi" fn t_install_key(k: *const KeyC) -> u32 {
    if k.is_null() {
        return 0;
    }
    // SAFETY: 호스트가 준 읽을 수 있는 키 한 칸
    dev().map_or(0, |d| u32::from(d.link.install_key(unsafe { &*k })))
}

extern "efiapi" fn t_port_open(open: u32) {
    if let Some(d) = dev() {
        d.link.port_open(open != 0);
    }
}

extern "efiapi" fn t_disassoc() {
    if let (Some(d), Some(h)) = (dev(), host()) {
        d.link.disassoc(&mut HostBus(h));
    }
}

extern "efiapi" fn t_tx_eth(p: *const u8, len: usize) -> u32 {
    if p.is_null() || len == 0 || len > 1514 {
        return 0;
    }
    let (Some(d), Some(h)) = (dev(), host()) else { return 0 };
    // SAFETY: 호스트가 준 읽을 수 있는 `len` 바이트
    let eth = unsafe { core::slice::from_raw_parts(p, len) };
    u32::from(d.link.tx_eth(&mut HostBus(h), eth))
}

extern "efiapi" fn t_rx_eth(p: *mut u8, cap: usize) -> usize {
    if p.is_null() || cap == 0 {
        return 0;
    }
    let Some(d) = dev() else { return 0 };
    // SAFETY: 호스트가 준 쓸 수 있는 `cap` 바이트
    let buf = unsafe { core::slice::from_raw_parts_mut(p, cap) };
    d.link.rx_eth(buf)
}

extern "efiapi" fn t_link_lost() -> u32 {
    dev().map_or(0, |d| u32::from(d.link.link_lost()))
}

extern "efiapi" fn t_link_note(_st: u64, _ap: *const ApC) {}

/// 정적 표 감싸개
#[repr(transparent)]
pub struct Table(pub UsbWifiApi);
// SAFETY: 표 안의 포인터는 이미지 안 상수(이름·장치 표)를 가리키고 바뀌지 않는다.
unsafe impl Sync for Table {}

/// USB 무선 블록 함수 표 v1
pub static TABLE: Table = Table(UsbWifiApi {
    magic: DRV_MAGIC,
    abi_version: ABI_V1,
    size: core::mem::size_of::<UsbWifiApi>() as u32,
    class: CLASS_WIFI,
    drv_version: DRV_VERSION,
    _pad: 0,
    name: NAME.as_ptr(),
    name_len: NAME.len(),
    ids: IDS.as_ptr(),
    ids_len: IDS.len(),
    bar: 0,
    dma_below_4g: 0,
    bar_uc_bytes: 0,
    dma_bytes: 0,
    variant: VARIANT_USB_WIFI,
    _vpad: 0,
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
});

const _: () = assert!(USB_WIFI_FNS == 21);

/// 진입점 몸통: 표지·판을 보고 표 주소를 돌려준다 (0 = 못 함)
pub fn entry(magic: u64, host_abi: u64) -> usize {
    if magic != drvabi::ENTRY_MAGIC || host_abi < u64::from(ABI_V1) {
        return 0;
    }
    &TABLE.0 as *const UsbWifiApi as usize
}
