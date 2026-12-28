// made in Kim.T.W. 수정일 : 2026-12-19
//! USB 무선 표 시험: 표 확인(옛 PCIe 적재기는 거절), 예산·허락, 진짜 `MT7610U_v1.DRV` 를 가짜 동글 뒤에서 켜기 (1·2단계 끝까지).

use super::*;
use drvabi::usbwifi::{USB_DEV_BASE, UsbWifiIo};
use drvabi::{FileRef, MAX_FILES};
use std::collections::HashMap;
use std::string::{String, ToString};
use std::sync::Mutex;
use std::vec::Vec;

static SERIAL: Mutex<()> = Mutex::new(());

fn put32(m: &mut [u8], o: usize, v: u32) {
    m[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn put64(m: &mut [u8], o: usize, v: u64) {
    m[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

/// 바른 USB 무선 표 하나를 품은 가짜 이미지
fn synth() -> (Vec<u8>, u64, usize) {
    let base = 0x40_0000u64;
    let off = 512usize;
    let mut img = vec![0u8; 4096];
    put32(&mut img, off, DRV_MAGIC);
    put32(&mut img, off + 4, ABI_V1);
    put32(&mut img, off + 8, core::mem::size_of::<UsbWifiApi>() as u32);
    put32(&mut img, off + 12, CLASS_WIFI);
    img[1024..1031].copy_from_slice(b"MT7610U");
    put64(&mut img, off + 24, base + 1024);
    put64(&mut img, off + 32, 7);
    put64(&mut img, off + 40, base + 1100);
    put64(&mut img, off + 48, 1);
    put32(&mut img, off + HEADER, VARIANT_USB_WIFI);
    for i in 0..USB_WIFI_FNS {
        put64(&mut img, off + USB_WIFI_FN_OFF + 8 * i, base + 2048 + i as u64);
    }
    (img, base, off)
}

#[test]
fn table_check_and_old_loader_refuses() {
    let (img, base, off) = synth();
    assert_eq!(check_usb_wifi_table(&img, base, off), Ok(1));
    // 옛 X86MSX 의 PCIe 무선 검사(그대로인 load::check_table)는 이 표를 깨끗이 거절한다
    assert_eq!(crate::load::check_table(&img, base, off, CLASS_WIFI), Err(LoadErr::Table("size")));
    // USB 오디오 검사도 거절 (종류가 다름)
    assert!(matches!(crate::usbsound::check_usb_sound_table(&img, base, off), Err(LoadErr::Class { .. })));
    let mut bad = img.clone();
    put32(&mut bad, off + HEADER, drvabi::usbsound::VARIANT_USB_AUDIO);
    assert_eq!(check_usb_wifi_table(&bad, base, off), Err(LoadErr::Table("variant")));
    // PCIe 무선 표(80 자리에 함수 주소)는 USB 검사를 통과하지 못한다
    let mut pci = img.clone();
    put64(&mut pci, off + HEADER, base + 2048);
    assert_eq!(check_usb_wifi_table(&pci, base, off), Err(LoadErr::Table("variant")));
    let mut bad = img.clone();
    put64(&mut bad, off + USB_WIFI_FN_OFF + 8 * 20, 0);
    assert_eq!(check_usb_wifi_table(&bad, base, off), Err(LoadErr::Table("fn")));
    let mut bad = img.clone();
    put32(&mut bad, off + 56, 2);
    assert_eq!(check_usb_wifi_table(&bad, base, off), Err(LoadErr::Table("bar")), "MMIO 요구가 있으면 거절");
    let mut bad = img.clone();
    put64(&mut bad, off + 48, 0);
    assert_eq!(check_usb_wifi_table(&bad, base, off), Err(LoadErr::Table("ids")));
    let mut bad = img;
    put32(&mut bad, off + 8, core::mem::size_of::<drvabi::DrvApi>() as u32);
    assert_eq!(check_usb_wifi_table(&bad, base, off), Err(LoadErr::Table("size")));
}

#[test]
fn only_vendor_requests_pass() {
    assert!(ctl_allowed(0x40, 4) && ctl_allowed(0xC0, 64));
    assert!(!ctl_allowed(0xC0, 65), "64 바이트 넘음");
    assert!(!ctl_allowed(0x00, 0), "SET_ADDRESS·SET_CONFIGURATION 같은 표준 요청");
    assert!(!ctl_allowed(0x80, 18), "GET_DESCRIPTOR");
    assert!(!ctl_allowed(0x21, 0) && !ctl_allowed(0x41, 4), "클래스 요청·인터페이스 대상 제조사 요청");
}

// ---------------------------------------------------------------- 가짜 MT7610U (호스트 쪽 USB 길 뒤)

struct Dongle {
    regs: HashMap<u32, u32>,
    efuse: [u8; 64],
    fw_running: bool,
    resp: Vec<Vec<u8>>,
    rf: HashMap<(u8, u8), u8>,
    now: u32,
    /// 부를 때마다 시계가 가는 양 (느린 PC 흉내)
    tick: u32,
    ctl_n: usize,
    bulk_n: usize,
    gone: bool,
    /// 펌웨어 리셋 요청(DEV_MODE 1)에 답하지 않음 — 100 ms 뒤 시간 다 됨 (1219h 시험 PC 1번 흉내)
    reset_hangs: bool,
    /// 리셋 요청이 끝난 뒤 이 ms 동안 모든 제어 요청이 시간 초과 (1219j 흉내: MCU 가 깨어나는 중)
    after_reset_ms: u32,
    reset_at: Option<u32>,
}

impl Dongle {
    fn new() -> Self {
        let mut efuse = [0xFFu8; 64];
        efuse[4..10].copy_from_slice(&[0x00, 0x0E, 0x8E, 1, 2, 3]);
        Self { regs: HashMap::new(), efuse, fw_running: false, resp: Vec::new(), rf: HashMap::new(), now: 5000, tick: 0, ctl_n: 0, bulk_n: 0, gone: false, reset_hangs: false, after_reset_ms: 0, reset_at: None }
    }
    fn read(&mut self, a: u32) -> u32 {
        match a {
            0x0000 => 0x7610_0002,
            0x1000 => 0x7610_0500,
            0x0020 => {
                if self.regs.get(&0x80).copied().unwrap_or(0) & 1 != 0 {
                    (1 << 22) | (1 << 23)
                } else {
                    0
                }
            }
            0x0730 => u32::from(self.fw_running),
            0x0024 => {
                let v = self.regs.get(&0x24).copied().unwrap_or(1 << 31);
                self.regs.insert(0x24, v & !(1 << 30));
                v
            }
            0x0028..=0x0037 => {
                let blk = (((self.regs.get(&0x24).copied().unwrap_or(0) >> 16) & 0x3FF) & !0xF) as usize;
                let i = blk + (a - 0x28) as usize;
                u32::from_le_bytes(self.efuse[i..i + 4].try_into().unwrap())
            }
            0x0208 | 0x1200 => 0,
            0x2000 => 0x0101_0000,
            a => self.regs.get(&a).copied().unwrap_or(0),
        }
    }
}

impl UsbWifiIo for Dongle {
    fn ctl(&mut self, req_type: u8, req: u8, value: u16, index: u16, buf: &mut [u8], t: u32) -> i32 {
        self.now += self.tick;
        if self.reset_at.is_some_and(|r| self.now < r + self.after_reset_ms) {
            self.now += t.min(100); // 호스트가 시간 한도까지 기다린다
            return USB_DEV_BASE - 0xFF;
        }
        if self.gone {
            return USB_DEV_BASE - 0xFF;
        }
        self.ctl_n += 1;
        let addr = (u32::from(value) << 16) | u32::from(index);
        match (req_type, req) {
            (0xC0, 0x07) => {
                let v = self.read(addr);
                buf[..4].copy_from_slice(&v.to_le_bytes());
                4
            }
            (0x40, 0x06) => {
                for (k, c) in buf.chunks(4).enumerate() {
                    self.regs.insert(addr + 4 * k as u32, u32::from_le_bytes(c.try_into().unwrap()));
                }
                buf.len() as i32
            }
            (0x40, 0x42) => 0,
            (0x40, 0x01) if value == 0x01 && self.reset_hangs => {
                self.now += 100;
                USB_DEV_BASE - 0xFF
            }
            (0x40, 0x01) => {
                if value == 0x01 {
                    self.reset_at = Some(self.now);
                }
                if value == 0x12 {
                    self.fw_running = true;
                }
                buf.len() as i32
            }
            _ => USB_DEV_BASE - 6,
        }
    }
    fn bulk_out(&mut self, ep: u32, data: &[u8], _t: u32) -> i32 {
        self.bulk_n += 1;
        if ep != 0 || data.len() < 4 {
            return 0;
        }
        let w = u32::from_le_bytes(data[..4].try_into().unwrap());
        let (seq, cmd, len) = ((w >> 16) & 0xF, (w >> 20) & 0x7F, (w & 0xFFFF) as usize);
        if seq == 0 {
            return 0;
        }
        let mut r = (seq << 16).to_le_bytes().to_vec();
        for p in data[4..4 + len].chunks(8) {
            let a = u32::from_le_bytes(p[..4].try_into().unwrap());
            let v = u32::from_le_bytes(p[4..8].try_into().unwrap());
            let rf = (a & (1 << 31) != 0).then_some((((a >> 16) & 0xFF) as u8, a as u8));
            match (cmd, rf) {
                (12, Some(k)) => {
                    self.rf.insert(k, v as u8);
                }
                (12, None) => {
                    self.regs.insert(a - 0x41_0000, v);
                }
                (10, Some(k)) => {
                    r.extend(a.to_le_bytes());
                    r.extend(u32::from(self.rf.get(&k).copied().unwrap_or(0)).to_le_bytes());
                }
                _ => {}
            }
        }
        self.resp.insert(0, r);
        0
    }
    fn bulk_in(&mut self, ep: u32, buf: &mut [u8]) -> i64 {
        if ep != 1 {
            return 0;
        }
        match self.resp.pop() {
            Some(r) => {
                buf[..r.len()].copy_from_slice(&r);
                r.len() as i64
            }
            None => 0,
        }
    }
    fn ms(&mut self) -> u32 {
        self.now
    }
    fn delay_us(&mut self, _us: u32) {}
}

/// 가짜 펌웨어 (IVB 64 + ILM + DLM)
fn fake_fw() -> Vec<u8> {
    let (ilm, dlm) = (64 + 20_000, 3_000);
    let mut f = vec![0u8; 32];
    f[0..4].copy_from_slice(&(ilm as u32).to_le_bytes());
    f[4..8].copy_from_slice(&(dlm as u32).to_le_bytes());
    f[8..10].copy_from_slice(&0x7640u16.to_le_bytes());
    f[10..12].copy_from_slice(&0x0100u16.to_le_bytes());
    f.extend((0..ilm + dlm).map(|i| (i * 5 + 1) as u8));
    f
}

static LOGS: Mutex<Vec<String>> = Mutex::new(Vec::new());
fn sink(b: &[u8]) {
    LOGS.lock().unwrap().push(String::from_utf8_lossy(b).to_string());
}

#[cfg(windows)]
fn exec_mem(n: usize) -> &'static mut [u8] {
    unsafe extern "system" {
        fn VirtualAlloc(addr: *mut core::ffi::c_void, size: usize, ty: u32, prot: u32) -> *mut core::ffi::c_void;
    }
    // SAFETY: 새 실행 가능 페이지 (풀지 않음)
    let p = unsafe { VirtualAlloc(core::ptr::null_mut(), n, 0x3000, 0x40) } as *mut u8;
    assert!(!p.is_null());
    // SAFETY: 방금 받은 `n` 바이트
    unsafe { core::slice::from_raw_parts_mut(p, n) }
}

/// 진짜 .DRV: 환경 변수 `USBWIFI_DRV_FILE` → 블록 폴더 → build_drv 빌드 폴더 (없으면 건너뜀)
#[cfg(windows)]
fn real_drv() -> Option<&'static [u8]> {
    let cands = [
        std::env::var("USBWIFI_DRV_FILE").unwrap_or_default(),
        "H:\\msx\\NEWmsx\\무선랜에 관한 모든것\\블록\\WIFI\\MT7610U\\MT7610U_v1.DRV".into(),
        concat!(env!("CARGO_MANIFEST_DIR"), "\\..\\..\\target_drv\\x86_64-unknown-uefi\\release\\MT7610U_v1.efi").into(),
    ];
    for c in cands.iter().filter(|c| !c.is_empty()) {
        if let Ok(b) = std::fs::read(c) {
            return Some(std::boxed::Box::leak(b.into_boxed_slice()));
        }
    }
    std::eprintln!("(건너뜀: MT7610U_v1.DRV 없음)");
    None
}

#[cfg(windows)]
fn open_real(img: &'static [u8], fw: &'static [u8]) -> UsbWifiDev {
    let info = pe::parse(img).expect("pe");
    let l = unsafe { load_usb_wifi(img, exec_mem(info.image_size)) }.expect("load_usb_wifi");
    let b: &'static mut UsbWifiBlock = std::boxed::Box::leak(std::boxed::Box::new(UsbWifiBlock::new(l.api, Some(sink))));
    let mut files = DrvFiles { count: 1, _pad: 0, files: [FileRef { ptr: core::ptr::null(), len: 0 }; MAX_FILES] };
    files.files[0] = FileRef { ptr: fw.as_ptr(), len: fw.len() };
    let files: &'static DrvFiles = std::boxed::Box::leak(std::boxed::Box::new(files));
    UsbWifiDev::new(b.open(files).expect("open"), l.name)
}

#[cfg(windows)]
#[test]
fn real_drv_refused_by_pci_loader_and_runs_stage1_and_2() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let Some(img) = real_drv() else { return };
    let info = pe::parse(img).expect("pe");
    // 옛·지금의 PCIe 무선 적재기는 이 파일을 깨끗이 거절한다
    let e = unsafe { crate::load::load(img, exec_mem(info.image_size), CLASS_WIFI) };
    assert!(matches!(e, Err(LoadErr::Table("size"))), "PCIe 무선 표 검사");
    let l = unsafe { load_usb_wifi(img, exec_mem(info.image_size)) }.expect("load");
    assert_eq!((l.api.class, l.api.drv_version, l.ids.len()), (CLASS_WIFI, 1, 25));
    assert!(l.ids.contains(&PciId { vendor: 0x0E8D, device: 0x7610 }));
    assert!(l.name.contains("MT7610U"));
    let fw = std::fs::read("H:\\msx\\NEWmsx\\무선랜에 관한 모든것\\펌웨어\\MT7610U\\mt7610u.bin").unwrap_or_else(|_| fake_fw());
    let fw: &'static [u8] = std::boxed::Box::leak(fw.into_boxed_slice());
    let mut d = open_real(img, fw);
    let mut dg = Dongle::new();
    // 손잡이가 없으면 블록을 부르지 않는다 (USB 를 안 만짐)
    assert!(!d.begin());
    d.poll(1);
    assert_eq!(dg.ctl_n, 0);
    assert_eq!(d.state(), DevState::Off);
    assert!(d.with_io(&mut dg, |d| d.begin()));
    let (mut most_c, mut most_b, mut steps) = (0, 0, 0);
    while d.state() != DevState::Ready && steps < 5000 {
        d.with_io(&mut dg, |d| d.poll(0));
        let t = d.block().last();
        assert!(!t.over && t.denied == 0, "{t:?}");
        (most_c, most_b) = (most_c.max(t.ctl), most_b.max(t.bulk));
        dg.now += 1;
        steps += 1;
        assert!(!matches!(d.state(), DevState::Failed(_)), "{:?} {:?}", d.state(), LOGS.lock().unwrap());
    }
    assert_eq!(d.state(), DevState::Ready, "{steps} {:?}", LOGS.lock().unwrap());
    assert!(most_c <= MAX_CTL && most_b <= MAX_BULK, "{most_c} {most_b}");
    assert_eq!(d.mac(), [0x00, 0x0E, 0x8E, 1, 2, 3]);
    // 원본 값이 칩에 들어갔다 (MCU 로 쓴 MT76x0 MAC 표의 AMPDU 값, WCID 표)
    assert!(dg.regs.values().any(|&v| v == 0xBAA9_9887));
    assert_eq!(dg.regs.get(&0x1800), Some(&0xFFFF_FFFF));
    let logs = LOGS.lock().unwrap().join("\n");
    assert!(logs.contains("MT76U.stage1 res=ok") && logs.contains("MT76U.stage2 res=ok"), "{logs}");
    assert!(!logs.contains("01:02:03"), "MAC 뒤 셋은 가림");
    // 스캔은 아직 없다 — "못 함" 으로 깨끗이
    assert!(!d.with_io(&mut dg, |d| d.scan_start()));
    assert!(d.aps().is_empty());
}

#[cfg(windows)]
#[test]
fn real_drv_budget_and_unplug_fail_cleanly() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let Some(img) = real_drv() else { return };
    let fw: &'static [u8] = std::boxed::Box::leak(fake_fw().into_boxed_slice());
    // 아주 느린 PC: 제어 요청 하나에 시계가 70 ms 간다 → 벽시계 예산(60 ms)을 넘으면 블록은 USB_BUDGET 을 받고 실패로 끝난다 (패닉·멈춤 없음)
    let mut d = open_real(img, fw);
    let mut dg = Dongle::new();
    dg.tick = 70;
    d.with_io(&mut dg, |d| d.begin());
    for _ in 0..2000 {
        d.with_io(&mut dg, |d| d.poll(0));
        if matches!(d.state(), DevState::Failed(_)) {
            break;
        }
    }
    assert!(matches!(d.state(), DevState::Failed(_)), "{:?}", d.state());
    assert!(d.over_n > 0);
    assert!(!d.block().is_dead(), "패닉이 아니라 실패");
    // 켜는 중에 빠짐 → 실패 (기다림 없이)
    let mut d = open_real(img, fw);
    let mut dg = Dongle::new();
    d.with_io(&mut dg, |d| d.begin());
    for i in 0..3000 {
        if i == 40 {
            dg.gone = true;
        }
        d.with_io(&mut dg, |d| d.poll(0));
        dg.now += 1;
        if matches!(d.state(), DevState::Failed(_)) {
            break;
        }
    }
    assert!(matches!(d.state(), DevState::Failed(_)), "{:?}", d.state());
}

/// IO 코어의 `UsbChip` 과 같은 꼴: 걸음마다 USB 손잡이를 걸고 부른다
#[cfg(windows)]
struct Chip {
    d: UsbWifiDev,
    dg: Dongle,
}

#[cfg(windows)]
impl WifiDev for Chip {
    fn name(&self) -> &'static str {
        self.d.name()
    }
    fn mac(&self) -> [u8; 6] {
        self.d.mac()
    }
    fn poll(&mut self, now: u32) {
        let Self { d, dg } = self;
        dg.now += 1;
        if d.state() == DevState::Off {
            d.with_io(dg, |d| d.begin());
        }
        d.with_io(dg, |d| d.poll(now));
    }
    fn state(&self) -> DevState {
        self.d.state()
    }
    fn scan_start(&mut self) -> bool {
        let Self { d, dg } = self;
        d.with_io(dg, |d| d.scan_start())
    }
    fn scanning(&self) -> bool {
        self.d.scanning()
    }
    fn aps(&self) -> &wifi::dot11::ApList {
        self.d.aps()
    }
    fn assoc_start(&mut self, ap: &wifi::dot11::Ap, ssid: &[u8]) -> bool {
        let Self { d, dg } = self;
        d.with_io(dg, |d| d.assoc_start(ap, ssid))
    }
    fn assoc_state(&self) -> wifi::dev::AssocState {
        self.d.assoc_state()
    }
    fn install_key(&mut self, k: &wifi::dev::KeyInfo) -> bool {
        let Self { d, dg } = self;
        d.with_io(dg, |d| d.install_key(k))
    }
    fn port_open(&mut self, open: bool) {
        let Self { d, dg } = self;
        d.with_io(dg, |d| d.port_open(open));
    }
    fn disassoc(&mut self) {
        let Self { d, dg } = self;
        d.with_io(dg, |d| d.disassoc());
    }
    fn tx_eth(&mut self, eth: &[u8]) -> bool {
        let Self { d, dg } = self;
        d.with_io(dg, |d| d.tx_eth(eth))
    }
    fn rx_eth(&mut self, buf: &mut [u8]) -> usize {
        let Self { d, dg } = self;
        d.with_io(dg, |d| d.rx_eth(buf))
    }
}

/// 1219h 이음새: 접속 계층(`WifiLink`)이 USB 블록을 걸음으로 켜고(1·2 단계), 찾기를 못 하는 v1 블록에서는 "못 찾음" 으로 깨끗이 끝난다 (멈추지 않음)
#[cfg(windows)]
#[test]
fn real_drv_under_wifi_link() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let Some(img) = real_drv() else { return };
    let fw = std::fs::read("H:\\msx\\NEWmsx\\무선랜에 관한 모든것\\펌웨어\\MT7610U\\mt7610u.bin").unwrap_or_else(|_| fake_fw());
    let fw: &'static [u8] = std::boxed::Box::leak(fw.into_boxed_slice());
    let mut link = wifi::dev::WifiLink::new(Chip { d: open_real(img, fw), dg: Dongle::new() }, 7);
    let mut now = 0u32;
    while link.dev.state() != DevState::Ready && now < 5000 {
        link.step(now);
        let t = link.dev.d.block().last();
        assert!(!t.over && t.denied == 0, "{t:?}");
        now += 1;
    }
    assert_eq!(link.dev.state(), DevState::Ready, "{:?}", LOGS.lock().unwrap());
    assert!(link.connect(b"test-net", b"12345678"));
    let mut w = crate::wifi::Watch::default();
    let mut verdict = None;
    for _ in 0..200_000 {
        link.step(now);
        verdict = verdict.or(w.step(now, link.dev.state(), link.state(), link.dev.scanning(), link.dev.aps().len(), false));
        now += 10;
        if !matches!(link.state(), wifi::dev::LinkState::Scanning) && verdict.is_some() {
            break;
        }
    }
    assert!(matches!(link.state(), wifi::dev::LinkState::NotFound | wifi::dev::LinkState::Failed(_)), "{:?}", link.state());
    assert_ne!(link.state(), wifi::dev::LinkState::Connected);
    assert!(link.dev.aps().is_empty());
}

#[test]
fn block_ini_usb_ids() {
    let ini = b"[Block]\r\nName=MT7610U\r\nClass=WIFI\r\nIds=USB:0E8D:7610,USB:148F:7610, usb:2357:0105 ,PCI:10EC:C822,USBCLASS:01\r\n";
    assert_eq!(ini_usb_ids(ini), 3);
    assert!(ini_serves_usb(ini, 0x0E8D, 0x7610));
    assert!(ini_serves_usb(ini, 0x2357, 0x0105));
    assert!(!ini_serves_usb(ini, 0x10EC, 0xC822));
    assert_eq!(ini_usb_ids(b"[Block]\nIds=PCI:10EC:C822\n"), 0);
    // 실제 블록 폴더의 BLOCK.INI (있으면) — 25 칸 모두
    let p = "H:\\msx\\NEWmsx\\무선랜에 관한 모든것\\블록\\WIFI\\MT7610U\\BLOCK.INI";
    if let Ok(b) = std::fs::read(p) {
        assert_eq!(ini_usb_ids(&b), 25);
        assert!(ini_serves_usb(&b, 0x0E8D, 0x7650));
    }
}

/// 새로 만든 v3 (환경 변수 `USBWIFI_V3_FILE` → build_drv 빌드 폴더). 블록 폴더에 있어도 일부러 안 쓴다 (v2 는 이미 USB 에 나간 것이라 일부러 쓰지 않는다
#[cfg(windows)]
fn fresh_v3() -> Option<&'static [u8]> {
    let c = [std::env::var("USBWIFI_V3_FILE").unwrap_or_default(), concat!(env!("CARGO_MANIFEST_DIR"), "\\..\\..\\target_drv\\x86_64-unknown-uefi\\release\\MT7610U_v3.efi").into()];
    c.iter().find_map(|p| std::fs::read(p).ok()).map(|b| &*std::boxed::Box::leak(b.into_boxed_slice()))
}

#[cfg(windows)]
fn block_file(name: &str) -> Option<&'static [u8]> {
    let p = std::format!("H:\\msx\\NEWmsx\\무선랜에 관한 모든것\\블록\\WIFI\\MT7610U\\{name}");
    std::fs::read(p).ok().map(|b| &*std::boxed::Box::leak(b.into_boxed_slice()))
}

/// 1219h 실기(시험 PC 1번) 재현: 펌웨어 리셋 요청이 시간이 다 되면 v1 은 같은 걸음의 다음 요청이 예산 초과(-1)로 막혀 code 70 `Usb(-1)` 로 멈춘다.
/// v2 는 원본처럼 그 결과를 보지 않아 끝까지 켜지고, 호스트가 실패 요청을 자세히 적는다.
#[cfg(windows)]
#[test]
fn fw_reset_timeout_v1_fails_v2_survives() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (Some(v1), Some(v2)) = (block_file("MT7610U_v1.DRV"), block_file("MT7610U_v2.DRV")) else { return };
    let fw = std::fs::read("H:\\msx\\NEWmsx\\무선랜에 관한 모든것\\펌웨어\\MT7610U\\mt7610u.bin").unwrap_or_else(|_| fake_fw());
    let fw: &'static [u8] = std::boxed::Box::leak(fw.into_boxed_slice());
    let mut out = std::vec::Vec::new();
    for img in [v1, v2] {
        LOGS.lock().unwrap().clear();
        let mut d = open_real(img, fw);
        let mut dg = Dongle::new();
        dg.reset_hangs = true;
        assert!(d.with_io(&mut dg, |d| d.begin()));
        for _ in 0..5000 {
            d.with_io(&mut dg, |d| d.poll(0));
            dg.now += 1;
            if matches!(d.state(), DevState::Ready | DevState::Failed(_)) {
                break;
            }
        }
        out.push((d.state(), LOGS.lock().unwrap().join("\n")));
    }
    assert_eq!(out[0].0, DevState::Failed(70), "v1: {}", out[0].1);
    assert!(out[0].1.contains("MT76U.fail code=70 why=Usb(-1)"), "{}", out[0].1);
    assert!(out[0].1.contains("ctl FAIL 40/01/0001/0000/0 cc=255 timeout"), "{}", out[0].1);
    assert!(out[0].1.contains("usbwifi.host budget over"), "{}", out[0].1);
    assert_eq!(out[1].0, DevState::Ready, "v2: {}", out[1].1);
    assert!(out[1].1.contains("MT76U.fw reset request err=-511 (timeout) - ignored"), "{}", out[1].1);
    assert!(out[1].1.contains("MT76U.stage2 res=ok"), "{}", out[1].1);
}

/// 1219j 실기 재현: 리셋 요청은 되는데 그 뒤 MCU 가 깨어나는 동안(여기서는 400 ms) 모든 제어 요청이 시간 초과.
/// 새 v3 는 걸음마다 한 번씩 다시 해 보며 기다려 끝까지 켜진다 (v2 는 첫 쓰기가 시간 초과 → 같은 부름의 나머지가 예산 초과(-1) → code 70).
/// 한 부름은 60 ms 예산 안이고 LOG 줄은 모두 110 바이트 이하여야 한다 (로그가 110 바이트에서 잘린다).
#[cfg(windows)]
#[test]
fn real_v3_survives_slow_wakeup_1219j() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let Some(img) = fresh_v3() else {
        std::eprintln!("(건너뜀: 새 MT7610U_v3.efi 없음)");
        return;
    };
    let fw = std::fs::read("H:\\msx\\NEWmsx\\무선랜에 관한 모든것\\펌웨어\\MT7610U\\mt7610u.bin").unwrap_or_else(|_| fake_fw());
    let fw: &'static [u8] = std::boxed::Box::leak(fw.into_boxed_slice());
    for (after, want_ready) in [(400u32, true), (0, true), (10_000, false)] {
        LOGS.lock().unwrap().clear();
        let mut d = open_real(img, fw);
        let mut dg = Dongle::new();
        dg.after_reset_ms = after;
        assert!(d.with_io(&mut dg, |d| d.begin()));
        let mut worst_call_ms = 0;
        for _ in 0..20_000 {
            let t0 = dg.now;
            d.with_io(&mut dg, |d| d.poll(0));
            worst_call_ms = worst_call_ms.max(dg.now - t0);
            dg.now += 1;
            if matches!(d.state(), DevState::Ready | DevState::Failed(_)) {
                break;
            }
        }
        let l = LOGS.lock().unwrap().join("\n");
        assert!(LOGS.lock().unwrap().iter().all(|x| x.len() <= 108), "LOG 줄이 길다: {l}");
        assert!(worst_call_ms <= 100, "한 부름 {worst_call_ms} ms: {l}");
        if want_ready {
            assert_eq!(d.state(), DevState::Ready, "after={after}: {l}");
            assert!(after == 0 || l.contains("MT76U.fw woke after"), "{l}");
        } else {
            assert_eq!(d.state(), DevState::Failed(33), "{l}");
            assert!(l.contains("usbwifi.host #") && l.contains("ctl FAIL 40/06/0000/0800/4 cc=255 timeout"), "{l}");
            assert!(l.contains("usbwifi.host ok #") && l.contains("MT76U.fw no answer after reset"), "{l}");
        }
    }
}
