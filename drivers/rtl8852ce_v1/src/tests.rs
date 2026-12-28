// made in Kim.T.W. 수정일 : 2026-12-20
//! 호스트 시험 (RTL8852CE 1단계): 가짜 칩으로 (1) 전원 켜기·끄기 쓰기 순서를 리눅스 `rtw8852c.c` **글자에서 다시 읽어** 비교, (2) 레지스터 주소·마스크를 헤더에서 따로 읽어 비교,
//! (3) H2C 서술자(16 바이트) 모양, (4) efuse 해석, (5) 실제 펌웨어 `rtw8852c_fw.bin` 머리 해석, (6) 가짜 칩이 "살아남" 까지 가는지, (7) 고장 난 칩에서 30초 안에 정리되는지.
//! **가짜 칩이므로 레지스터 값의 뜻·시간·실제 응답까지 맞다는 증거가 아니다.** 느슨한 곳: 가짜 칩은 기다리는 비트를 곧바로 맞춰 주고, 펌웨어 쪽 동작(H2C 해석)은 흉내 내지 않고 "받은 바이트 수" 만 센다.

extern crate std;
use std::collections::HashMap;
use std::string::{String, ToString};
use std::vec;
use std::vec::Vec;

use crate::dev::*;
use crate::efuse::*;
use crate::fw;
use crate::io::{ffs, Bus, LogSink};
use crate::pci::*;
use crate::pwr;
use crate::regs::*;

const DMA_BASE: u64 = 0x1000_0000;

/// 시험용 고장 종류
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Fault {
    None,
    /// 모든 읽기가 0xFFFFFFFF
    Dead,
    /// 전원 준비 비트(`RDY_SYSPWR`)가 안 섬
    NoSysPwr,
    /// DMA 가 안 놀아옴 (`HAXI_DMA_BUSY1` 이 늘 바쁨)
    DmaBusy,
    /// BD RAM 초기화 비트가 안 꺼짐
    BdramStuck,
    /// 펌웨어가 H2C 를 안 가져감 (`HW_IDX` 안 움직임)
    RingStall,
    /// 읽기마다 엉뚱한 값 (시작 값에 따른 의사 난수)
    Noise(u64),
}

/// 가짜 칩
pub(crate) struct Mock {
    pub(crate) mem: Vec<u8>,
    pub(crate) writes: Vec<(u8, u32, u32)>,
    pub(crate) log_writes: bool,
    pub(crate) xtal: [u8; 256],
    pub(crate) efuse: Vec<u8>,
    pub(crate) dma: Vec<u8>,
    pub(crate) now_us: u64,
    /// FWCMD 채널에서 가져간 꾸러미: (FW_DL 표시, 서술자 뒤 내용, 서술자 첫 dword)
    pub(crate) pkts: Vec<(bool, Vec<u8>, u32)>,
    pub(crate) hw_idx: u16,
    pub(crate) dl_bytes: usize,
    pub(crate) expect_dl: usize,
    pub(crate) cv: u8,
    pub(crate) fault: Fault,
    pub(crate) lines: Vec<String>,
    pub(crate) xtal_never_ready: bool,
    pub(crate) rng: u64,
    /// 전원 상태 레지스터를 "켜짐" 으로 돌려준다
    pub(crate) already_on: bool,
}

impl Mock {
    pub(crate) fn new(cv: u8, efuse: Vec<u8>, expect_dl: usize) -> Self {
        let mut m = Mock {
            mem: vec![0; 0x4_1000],
            writes: Vec::new(),
            log_writes: false,
            xtal: [0; 256],
            efuse,
            dma: vec![0; DMA_NEED],
            now_us: 1_000_000,
            pkts: Vec::new(),
            hw_idx: 0,
            dl_bytes: 0,
            expect_dl,
            cv,
            fault: Fault::None,
            lines: Vec::new(),
            xtal_never_ready: false,
            rng: 1,
            already_on: false,
        };
        m.xtal[XTAL_SI_CV as usize] = 0x01;
        m
    }

    fn next_rand(&mut self) -> u32 {
        self.rng = self.rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.rng >> 32) as u32
    }

    fn rd(&mut self, a: u32, n: usize) -> u32 {
        match self.fault {
            Fault::Dead => return u32::MAX >> (32 - 8 * n),
            Fault::Noise(seed) => {
                if self.rng == 1 {
                    self.rng = seed | 1;
                }
                let r = self.next_rand();
                return if n == 4 { r } else { r & ((1 << (8 * n)) - 1) };
            }
            _ => {}
        }
        self.pre_read(a);
        let mut v = 0u32;
        for i in 0..n {
            v |= u32::from(self.mem[a as usize + i]) << (8 * i);
        }
        v
    }

    fn pre_read(&mut self, a: u32) {
        let al = a & !3;
        let mut w = u32::from_le_bytes(self.mem[al as usize..al as usize + 4].try_into().unwrap());
        match al {
            R_AX_SYS_CFG1 => w = (w & !B_AX_CHIP_VER_MASK) | (u32::from(self.cv) << 12),
            R_AX_SYS_PW_CTRL => {
                if self.fault != Fault::NoSysPwr {
                    w |= B_AX_RDY_SYSPWR;
                }
                w &= !(B_AX_APFN_ONMAC | B_AX_APFM_OFFMAC);
            }
            R_AX_WDE_INI_STATUS | R_AX_PLE_INI_STATUS => w = 3,
            R_AX_PCIE_INIT_CFG1 => {
                if self.fault != Fault::BdramStuck {
                    w &= !B_AX_RST_BDRAM
                }
            }
            R_AX_HAXI_DMA_BUSY1 => w = if self.fault == Fault::DmaBusy { DMA_BUSY1_CHECK } else { 0 },
            R_AX_HAXI_DMA_BUSY2 | R_AX_HAXI_DMA_BUSY3 => w = 0,
            R_AX_WCPU_FW_CTRL => {
                if w & B_AX_WCPU_FWDL_EN != 0 {
                    w |= B_AX_H2C_PATH_RDY | B_AX_FWDL_PATH_RDY;
                    let sts = if self.dl_bytes >= self.expect_dl && self.expect_dl > 0 {
                        7
                    } else if self.dl_bytes > 0 {
                        1
                    } else {
                        0
                    };
                    w = (w & !B_AX_WCPU_FWDL_STS_MASK) | (sts << 5);
                }
            }
            // 3단계 앞부분이 기다리는 비트들 (가짜 칩은 곧바로 맞춰 준다)
            R_AX_SS_CTRL => w |= B_AX_SS_INIT_DONE_1,
            R_AX_ADDR_CAM_CTRL => w &= !B_AX_ADDR_CAM_CLR,
            x if x == R_SWSI_V1 + crate::phy::PHY_BASE => w = (w | B_SWSI_R_DATA_DONE_V1) & !(B_SWSI_W_BUSY_V1 | B_SWSI_R_BUSY_V1),
            x if x == TXCHS[FWCMD_RING].idx => w = (w & 0xFFFF) | (u32::from(self.hw_idx) << 16),
            _ => {}
        }
        // 전원 상태 레지스터: 보통 0 (꺼진 상태에서 시작), `already_on` 이면 "켜짐"
        if al == R_AX_IC_PWR_STATE & !3 {
            w = if self.already_on { MAC_AX_MAC_ON << ffs(B_AX_WLMAC_PWR_STE_MASK) } else { 0 };
        }
        self.mem[al as usize..al as usize + 4].copy_from_slice(&w.to_le_bytes());
    }

    fn wr(&mut self, a: u32, n: usize, v: u32) {
        if self.log_writes {
            self.writes.push((n as u8, a, v));
        }
        for i in 0..n {
            self.mem[a as usize + i] = (v >> (8 * i)) as u8;
        }
        self.post_write(a, n, v);
    }

    fn post_write(&mut self, a: u32, n: usize, v: u32) {
        if a == R_AX_WLAN_XTAL_SI_CTRL && n == 4 {
            let off = ((v & B_AX_WL_XTAL_SI_ADDR_MASK) >> ffs(B_AX_WL_XTAL_SI_ADDR_MASK)) as usize & 0xFF;
            let mode = (v & B_AX_WL_XTAL_SI_MODE_MASK) >> ffs(B_AX_WL_XTAL_SI_MODE_MASK);
            let mut out = v & !B_AX_WL_XTAL_SI_CMD_POLL;
            if mode == XTAL_SI_NORMAL_READ {
                let d = self.xtal_read(off);
                out = (out & !B_AX_WL_XTAL_SI_DATA_MASK) | (u32::from(d) << ffs(B_AX_WL_XTAL_SI_DATA_MASK));
            } else {
                let d = ((v & B_AX_WL_XTAL_SI_DATA_MASK) >> ffs(B_AX_WL_XTAL_SI_DATA_MASK)) as u8;
                let m = ((v & B_AX_WL_XTAL_SI_BITMASK_MASK) >> ffs(B_AX_WL_XTAL_SI_BITMASK_MASK)) as u8;
                self.xtal[off] = (self.xtal[off] & !m) | (d & m);
            }
            self.mem[a as usize..a as usize + 4].copy_from_slice(&out.to_le_bytes());
        }
        if a == R_AX_EFUSE_CTRL && n == 4 {
            let addr = ((v & B_AX_EF_ADDR_MASK) >> ffs(B_AX_EF_ADDR_MASK)) as usize;
            let d = self.efuse.get(addr).copied().unwrap_or(0xFF);
            let out = (v & !0xFF) | u32::from(d) | B_AX_EF_RDY;
            self.mem[a as usize..a as usize + 4].copy_from_slice(&out.to_le_bytes());
        }
        // FWCMD 링: 가져갈 만큼 가져간다
        if a == TXCHS[FWCMD_RING].idx && n == 2 && self.fault != Fault::RingStall {
            let host = v as u16;
            while self.hw_idx != host {
                self.take(self.hw_idx as usize);
                self.hw_idx = (self.hw_idx + 1) % TXBD_NUM as u16;
            }
        }
    }

    fn xtal_read(&self, off: usize) -> u8 {
        match off {
            0x63 if self.xtal_never_ready => self.xtal[0x63] & !0x20,
            0x63 => self.xtal[0x63] | 0x20,
            0x7A => {
                let addr = usize::from(self.xtal[0x62]) | (usize::from(self.xtal[0x63] & 7) << 8);
                0xA0 | (addr as u8 & 0xF)
            }
            _ => self.xtal[off],
        }
    }

    /// 링 칸 하나를 가져가 기록: BD 길이 = 서술자 16 + 꾸러미, 서술자 dword0 = 길이(13:0) | 종류(27:24)
    fn take(&mut self, i: usize) {
        let o = OFF_TXBD + FWCMD_RING * TXBD_NUM * 8 + i * 8;
        let bd = &self.dma[o..o + 8];
        let len = usize::from(u16::from_le_bytes([bd[0], bd[1]]));
        let opt = u16::from_le_bytes([bd[2], bd[3]]);
        assert!(opt & 0x4000 != 0, "마지막 조각 표시");
        let lo = u32::from_le_bytes([bd[4], bd[5], bd[6], bd[7]]);
        let off = (u64::from(lo) - DMA_BASE) as usize;
        let d0 = u32::from_le_bytes(self.dma[off..off + 4].try_into().unwrap());
        // 서술자의 나머지 3 dword 는 0
        assert!(self.dma[off + 4..off + H2C_DESC].iter().all(|&b| b == 0), "서술자 dword1~3 은 0");
        let ty = (d0 >> 24) & 0xF;
        assert!(ty == 13 || ty == 14, "종류는 H2C(13) 아니면 FWDL(14): {}", ty);
        assert_eq!((d0 & 0x3FFF) as usize + H2C_DESC, len, "RPKT_LEN + 서술자 = BD 길이");
        let body = self.dma[off + H2C_DESC..off + len].to_vec();
        let fw_dl = ty == 14;
        if fw_dl {
            self.dl_bytes += body.len();
        } else {
            // 펌웨어 머리를 다시 받으면 올리기를 처음부터 센다 (되풀이 때 누적되어 "살아남" 이 되는 것을 막음)
            self.dl_bytes = 0;
        }
        self.pkts.push((fw_dl, body, d0));
    }
}

impl LogSink for Mock {
    fn line(&mut self, a: core::fmt::Arguments<'_>) {
        self.lines.push(std::format!("{}", a));
    }
}

impl Bus for Mock {
    fn r8(&mut self, o: u32) -> u8 {
        self.rd(o, 1) as u8
    }
    fn r16(&mut self, o: u32) -> u16 {
        self.rd(o, 2) as u16
    }
    fn r32(&mut self, o: u32) -> u32 {
        self.rd(o, 4)
    }
    fn w8(&mut self, o: u32, v: u8) {
        self.wr(o, 1, u32::from(v));
    }
    fn w16(&mut self, o: u32, v: u16) {
        self.wr(o, 2, u32::from(v));
    }
    fn w32(&mut self, o: u32, v: u32) {
        self.wr(o, 4, v);
    }
    fn dma_read(&mut self, off: usize, out: &mut [u8]) {
        out.copy_from_slice(&self.dma[off..off + out.len()]);
    }
    fn dma_write(&mut self, off: usize, data: &[u8]) {
        self.dma[off..off + data.len()].copy_from_slice(data);
    }
    fn dma_addr(&self, off: usize) -> u64 {
        DMA_BASE + off as u64
    }
    fn dma_size(&self) -> usize {
        self.dma.len()
    }
    fn ms(&mut self) -> u32 {
        self.now_us += 10;
        (self.now_us / 1000) as u32
    }
    fn delay_us(&mut self, us: u32) {
        self.now_us += u64::from(us);
    }
}

pub(crate) fn rtw89_dir() -> std::path::PathBuf {
    let mut p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for _ in 0..3 {
        p.pop();
    }
    p.push("무선랜에 관한 모든것");
    p
}

fn fw_dir() -> std::path::PathBuf {
    rtw89_dir().join("펌웨어").join("RTW89")
}

pub(crate) fn real_fw(name: &str) -> Option<Vec<u8>> {
    std::fs::read(fw_dir().join(name)).ok()
}

pub(crate) fn rtw89_src(name: &str) -> Option<String> {
    std::fs::read_to_string(rtw89_dir().join("리눅스소스").join("rtw89").join(name)).ok()
}

const HDRS: [&str; 7] = ["reg.h", "pci.h", "mac.h", "txrx.h", "core.h", "fw.h", "efuse.h"];

// ---------------------------------------------------------------- 헤더에서 따로 읽은 #define (이 크레이트의 regs.rs 를 거치지 않는다)
pub(crate) fn header_defs() -> HashMap<String, u64> {
    let mut m = HashMap::new();
    for f in HDRS {
        let Some(t) = rtw89_src(f) else { continue };
        for l in t.lines() {
            let l = l.trim();
            let Some(r) = l.strip_prefix("#define") else { continue };
            let mut it = r.split_whitespace();
            let (Some(n), Some(v)) = (it.next(), it.next()) else { continue };
            let v = v.trim_end_matches(['u', 'U', 'l', 'L']);
            let val = if let Some(h) = v.strip_prefix("0x") { u64::from_str_radix(h, 16).ok() } else { v.parse().ok() };
            if let Some(val) = val {
                m.entry(n.to_string()).or_insert(val);
            }
        }
    }
    m
}

/// `GENMASK(h, l)`·`BIT(n)`·숫자 한 줄 정의 읽기 (헤더 글자 그대로)
pub(crate) fn header_mask(name: &str) -> Option<u32> {
    for f in HDRS {
        let Some(t) = rtw89_src(f) else { continue };
        for l in t.lines() {
            let l = l.trim();
            let Some(r) = l.strip_prefix("#define") else { continue };
            let r = r.trim_start();
            let Some(rest) = r.strip_prefix(name) else { continue };
            if !rest.starts_with([' ', '\t']) {
                continue;
            }
            let e = rest.trim();
            let e = e.split("/*").next().unwrap().trim();
            if let Some(a) = e.strip_prefix("GENMASK(") {
                let (h, l) = a.split_once(')')?.0.split_once(',')?;
                let (h, l): (u32, u32) = (h.trim().parse().ok()?, l.trim().parse().ok()?);
                return Some((((1u64 << (h - l + 1)) - 1) << l) as u32);
            }
            if let Some(a) = e.strip_prefix("BIT(") {
                return Some(1u32 << a.split_once(')')?.0.trim().parse::<u32>().ok()?);
            }
            let e = e.trim_end_matches(['u', 'U']);
            return if let Some(h) = e.strip_prefix("0x") { u32::from_str_radix(h, 16).ok() } else { e.parse().ok() };
        }
    }
    None
}

// ---------------------------------------------------------------- (1) 전원 켜기·끄기: 리눅스 글자에서 쓰기 순서를 다시 뽑는다
/// 함수 본문에서 (폭, 레지스터 이름) 쓰기 순서를 뽑는다. xtal SI 쓰기는 (4, `R_AX_WLAN_XTAL_SI_CTRL`).
/// `skip` 에 든 글자를 담은 줄은 건너뛴다 (이 시험이 가짜 칩 조건으로 안 타는 갈래).
fn source_write_order(src: &str, func: &str, skip: &[&str]) -> Vec<(u8, String)> {
    let s = src.find(&std::format!("static int {}(", func)).unwrap_or_else(|| panic!("{} 없음", func));
    let e = s + src[s..].find("\n}\n").expect("끝");
    let mut out = Vec::new();
    for l in src[s..e].lines() {
        let l = l.trim();
        if skip.iter().any(|k| l.contains(k)) {
            continue;
        }
        if l.starts_with("ret = rtw89_mac_write_xtal_si(") || l.starts_with("rtw89_mac_write_xtal_si(") {
            out.push((4, "R_AX_WLAN_XTAL_SI_CTRL".to_string()));
            continue;
        }
        let Some(p) = l.find("rtw89_write") else { continue };
        let r = &l[p + "rtw89_write".len()..];
        let w: u8 = if r.starts_with("32") {
            4
        } else if r.starts_with("16") {
            2
        } else if r.starts_with('8') {
            1
        } else {
            continue;
        };
        let args = &r[r.find("(rtwdev,").expect("(rtwdev,") + "(rtwdev,".len()..];
        let name = args.split([',', ')']).next().unwrap().trim();
        if name.starts_with("R_AX_") {
            out.push((w, name.to_string()));
        }
    }
    out
}

fn assert_order_matches(got: &[(u8, u32)], func: &str, skip: &[&str]) {
    let Some(src) = rtw89_src("rtw8852c.c") else {
        std::eprintln!("건너뜀: rtw8852c.c 없음");
        return;
    };
    let defs = header_defs();
    let want = source_write_order(&src, func, skip);
    assert!(want.len() > 15, "원본에서 쓰기를 못 뽑음 ({})", want.len());
    assert_eq!(got.len(), want.len(), "{} 쓰기 횟수", func);
    for (i, (g, w)) in got.iter().zip(want.iter()).enumerate() {
        let a = *defs.get(&w.1).unwrap_or_else(|| panic!("헤더에 {} 없음", w.1)) as u32;
        assert_eq!((g.0, g.1), (w.0, a), "{} {}번째 쓰기 ({})", func, i, w.1);
    }
}

#[test]
fn power_on_write_order_matches_linux_source() {
    let mut m = Mock::new(1, Vec::new(), 0);
    m.log_writes = true;
    pwr::pwr_on(&mut m).expect("pwr_on");
    let got: Vec<(u8, u32)> = m.writes.iter().map(|w| (w.0, w.1)).collect();
    // PAD_HCI_SEL 이 PCIE_USB 가 아니니 `PD_REGU_L` 줄은 안 탄다 (가짜 칩의 SYS_STATUS1 = 0)
    assert_order_matches(&got, "rtw8852c_pwr_on_func", &["R_AX_LDO_AON_CTRL0"]);
}

#[test]
fn power_on_values_match_linux_source() {
    let mut m = Mock::new(1, Vec::new(), 0);
    pwr::pwr_on(&mut m).expect("pwr_on");
    let led = m.r32(R_AX_LED1_FUNC_SEL);
    assert_eq!((led & B_AX_PINMUX_EESK_FUNC_SEL_V1_MASK) >> ffs(B_AX_PINMUX_EESK_FUNC_SEL_V1_MASK), PINMUX_EESK_FUNC_SEL_BT_LOG);
    assert_eq!(m.r32(R_AX_SPS_DIG_ON_CTRL0) & B_AX_OCP_L1_MASK, 7 << ffs(B_AX_OCP_L1_MASK));
    // DMAC 켜기 비트에 8852C 만의 `MAC_UN_EN`·`H_AXIDMA_EN` 가 있다
    let d = m.r32(R_AX_DMAC_FUNC_EN);
    assert!(d & B_AX_MAC_UN_EN != 0 && d & B_AX_H_AXIDMA_EN != 0);
    // CMAC1 은 꺼진다
    assert_eq!(m.r32(R_AX_SYS_ISO_CTRL_EXTEND) & B_AX_CMAC1_FEN, 0);
}

#[test]
fn already_on_chip_is_refused() {
    let mut m = Mock::new(1, Vec::new(), 0);
    m.already_on = true;
    m.log_writes = true;
    assert_eq!(pwr::pwr_on(&mut m), Err(pwr::PwrErr::AlreadyOn));
    assert_eq!(m.writes.len(), 0, "이미 켜진 칩에는 아무것도 쓰지 않는다");
}

#[test]
fn power_off_write_order_matches_linux_source() {
    let mut m = Mock::new(1, Vec::new(), 0);
    pwr::pwr_on(&mut m).expect("on");
    m.log_writes = true;
    pwr::pwr_off(&mut m).expect("off");
    let got: Vec<(u8, u32)> = m.writes.iter().map(|w| (w.0, w.1)).collect();
    // USB 갈래(SOP_EDSWR, 읽어 고쳐 쓰는 줄)는 안 탄다
    assert_order_matches(&got, "rtw8852c_pwr_off_func", &["B_AX_SOP_EDSWR", "R_AX_SYS_PW_CTRL, val32"]);
}

// ---------------------------------------------------------------- (2) 헤더와 대조
#[test]
fn v1_registers_match_headers() {
    let Some(_) = rtw89_src("reg.h") else {
        std::eprintln!("건너뜀: 헤더 없음");
        return;
    };
    let d = header_defs();
    let want: &[(&str, u32)] = &[
        ("R_AX_HAXI_INIT_CFG1", R_AX_HAXI_INIT_CFG1),
        ("R_AX_HAXI_DMA_STOP1", R_AX_HAXI_DMA_STOP1),
        ("R_AX_HAXI_DMA_STOP2", R_AX_HAXI_DMA_STOP2),
        ("R_AX_HAXI_DMA_BUSY1", R_AX_HAXI_DMA_BUSY1),
        ("R_AX_HAXI_DMA_BUSY2", R_AX_HAXI_DMA_BUSY2),
        ("R_AX_HAXI_DMA_BUSY3", R_AX_HAXI_DMA_BUSY3),
        ("R_AX_HAXI_EXP_CTRL", R_AX_HAXI_EXP_CTRL),
        ("R_AX_HCI_FUNC_EN_V1", R_AX_HCI_FUNC_EN_V1),
        ("R_AX_HCI_FC_CTRL_V1", R_AX_HCI_FC_CTRL_V1),
        ("R_AX_CH_PAGE_CTRL_V1", R_AX_CH_PAGE_CTRL_V1),
        ("R_AX_TXBD_RWPTR_CLR2_V1", R_AX_TXBD_RWPTR_CLR2_V1),
        ("R_AX_RXBD_RWPTR_CLR_V1", R_AX_RXBD_RWPTR_CLR_V1),
        ("R_AX_CH12_TXBD_DESA_L_V1", R_AX_CH12_TXBD_DESA_L_V1),
        ("R_AX_CH10_TXBD_DESA_L_V1", R_AX_CH10_TXBD_DESA_L_V1),
        ("R_AX_CH10_TXBD_NUM_V1", R_AX_CH10_TXBD_NUM_V1),
        ("R_AX_CH12_BDRAM_CTRL_V1", R_AX_CH12_BDRAM_CTRL_V1),
        ("R_AX_RXQ_RXBD_DESA_L_V1", R_AX_RXQ_RXBD_DESA_L_V1),
        ("R_AX_RPQ_RXBD_NUM_V1", R_AX_RPQ_RXBD_NUM_V1),
        ("R_AX_WP_ADDR_H_SEL0_3", R_AX_WP_ADDR_H_SEL0_3),
        ("R_AX_FILTER_MODEL_ADDR", R_AX_FILTER_MODEL_ADDR),
        ("R_AX_INDIR_ACCESS_ENTRY", R_AX_INDIR_ACCESS_ENTRY),
        ("R_AX_WDT_CTRL", R_AX_WDT_CTRL),
        ("R_AX_WDT_STATUS", R_AX_WDT_STATUS),
    ];
    for (n, v) in want {
        assert_eq!(u64::from(*v), *d.get(*n).unwrap_or_else(|| panic!("{} 헤더에 없음", n)), "{}", n);
    }
    for (n, v) in [
        ("B_AX_TXHCI_EN_V1", B_AX_TXHCI_EN_V1),
        ("B_AX_RXHCI_EN_V1", B_AX_RXHCI_EN_V1),
        ("B_AX_RXBD_MODE_V1", B_AX_RXBD_MODE_V1),
        ("B_AX_STOP_AXI_MST", B_AX_STOP_AXI_MST),
        ("B_AX_HAXI_MAX_TXDMA_MASK", B_AX_HAXI_MAX_TXDMA_MASK),
        ("B_AX_HAXI_MAX_RXDMA_MASK", B_AX_HAXI_MAX_RXDMA_MASK),
        ("B_AX_WD_ITVL_IDLE_V1_MASK", B_AX_WD_ITVL_IDLE_V1_MASK),
        ("B_AX_WD_ITVL_ACT_V1_MASK", B_AX_WD_ITVL_ACT_V1_MASK),
        ("B_AX_DMA_MODE_MASK", B_AX_DMA_MODE_MASK),
        ("B_AX_MAX_TAG_NUM_V1_MASK", B_AX_MAX_TAG_NUM_V1_MASK),
        ("B_AX_H_AXIDMA_EN", B_AX_H_AXIDMA_EN),
        ("B_AX_MAC_UN_EN", B_AX_MAC_UN_EN),
        ("B_AX_FS_WDT_INT", B_AX_FS_WDT_INT),
        ("B_AX_FS_WDT_INT_MSK", B_AX_FS_WDT_INT_MSK),
        ("B_AX_PCIE_CALIB_EN_V1", B_AX_PCIE_CALIB_EN_V1),
        ("B_AX_PINMUX_EESK_FUNC_SEL_V1_MASK", B_AX_PINMUX_EESK_FUNC_SEL_V1_MASK),
        ("B_AX_OCP_L1_MASK", B_AX_OCP_L1_MASK),
        ("B_AX_STOP_CH12", B_AX_STOP_CH12),
        ("B_AX_CLR_CH10_IDX", B_AX_CLR_CH10_IDX),
    ] {
        assert_eq!(header_mask(n), Some(v), "{}", n);
    }
}

#[test]
fn ring_table_matches_header_names() {
    let Some(_) = rtw89_src("pci.h") else { return };
    let d = header_defs();
    let names = ["ACH0", "ACH1", "ACH2", "ACH3", "ACH4", "ACH5", "ACH6", "ACH7", "CH8", "CH9", "CH10", "CH11", "CH12"];
    assert_eq!(TXCHS.len(), names.len());
    for (k, n) in names.iter().enumerate() {
        let get = |s: &str| *d.get(&std::format!("R_AX_{}_{}", n, s)).unwrap_or_else(|| panic!("{} {}", n, s)) as u32;
        assert_eq!(TXCHS[k].desa_l, get("TXBD_DESA_L_V1"), "{} desa", n);
        assert_eq!(TXCHS[k].bdram, get("BDRAM_CTRL_V1"), "{} bdram", n);
        let v1 = |s: &str| if *n == "CH10" || *n == "CH11" { std::format!("{}_V1", s) } else { s.to_string() };
        assert_eq!(TXCHS[k].num, get(&v1("TXBD_NUM")), "{} num", n);
        assert_eq!(TXCHS[k].idx, get(&v1("TXBD_IDX")), "{} idx", n);
    }
    assert_eq!(FWCMD_RING, 12);
    for (r, n) in [(0usize, "RXQ"), (1, "RPQ")] {
        let get = |s: &str| *d.get(&std::format!("R_AX_{}_RXBD_{}_V1", n, s)).unwrap() as u32;
        assert_eq!(RXCHS[r], (get("NUM"), get("IDX"), get("DESA_L")), "{}", n);
    }
    // BD RAM 표 (`rtw89_bd_ram_table_dual`) 는 소스 글자에서 다시 읽는다: [RTW89_TXCH_xxx] = {.start_idx, .max_num, .min_num}
    let src = rtw89_src("pci.c").expect("pci.c");
    let s = src.find("rtw89_bd_ram_table_dual[").expect("표");
    let e = s + src[s..].find("};").unwrap();
    let rows: Vec<(String, [u32; 3])> = src[s..e]
        .lines()
        .filter(|l| l.contains(".start_idx"))
        .map(|l| {
            let name = l.split(['[', ']']).nth(1).unwrap().trim_start_matches("RTW89_TXCH_").to_string();
            let num = |k: &str| -> u32 { l.split(k).nth(1).unwrap().trim_start_matches([' ', '=']).split([',', '}']).next().unwrap().trim().parse().unwrap() };
            (name, [num(".start_idx"), num(".max_num"), num(".min_num")])
        })
        .collect();
    assert_eq!(rows.len(), 13);
    for k in 0..13 {
        assert_eq!(rows[k].0, names[k], "링 순서");
        assert_eq!([TXCHS[k].ram_start(), TXCHS[k].ram_max(), TXCHS[k].ram_min()], rows[k].1, "BD RAM {}", names[k]);
    }
}

#[test]
fn h2c_descriptor_layout_matches_source() {
    let Some(core) = rtw89_src("core.h") else { return };
    let s = core.find("struct rtw89_rxdesc_short {").unwrap();
    let e = s + core[s..].find("} __packed;").unwrap();
    let dwords = core[s..e].matches("__le32 dword").count();
    assert_eq!(dwords * 4, H2C_DESC);
    assert_eq!(H2C_DESC, 16);
    let c = rtw89_src("rtw8852c.c").unwrap();
    assert!(c.contains(".h2c_desc_size\t\t= sizeof(struct rtw89_rxdesc_short)"));
    assert!(c.contains(".fill_txdesc_fwcmd\t= rtw89_core_fill_txdesc_fwcmd_v1"));
    assert_eq!(header_mask("AX_RXD_RPKT_LEN_MASK"), Some(AX_RXD_RPKT_LEN_MASK));
    assert_eq!(header_mask("AX_RXD_RPKT_TYPE_MASK"), Some(AX_RXD_RPKT_TYPE_MASK));
    assert_eq!((RTW89_CORE_RX_TYPE_H2C, RTW89_CORE_RX_TYPE_FWDL), (13, 14));
    let line = |n: &str| core.lines().find(|l| l.contains(n)).unwrap().to_string();
    assert!(line("RTW89_CORE_RX_TYPE_H2C").contains("= 13"));
    assert!(line("RTW89_CORE_RX_TYPE_FWDL").contains("= 14"));
    let cc = rtw89_src("core.c").unwrap();
    let s = cc.find("rtw89_build_txwd_fwcmd0_v1(").unwrap();
    let body = &cc[s..s + cc[s..].find("\n}\n").unwrap()];
    assert!(body.contains("AX_RXD_RPKT_LEN_MASK") && body.contains("AX_RXD_RPKT_TYPE_MASK") && body.contains("RTW89_CORE_RX_TYPE_FWDL") && body.contains("RTW89_CORE_RX_TYPE_H2C"));
}

#[test]
fn dle_tables_match_c_source() {
    use crate::tables::*;
    let Some(m) = rtw89_src("mac.c") else { return };
    let defs = header_defs();
    // `.이름 = {숫자 또는 매크로, ...},` 한 줄을 숫자로
    let row = |name: &str| -> Vec<u32> {
        let pat = std::format!("\t.{} = {{", name);
        let l = m.lines().find(|l| l.starts_with(&pat)).unwrap_or_else(|| panic!("{} 줄 없음", name));
        l[pat.len()..].split('}').next().unwrap().split(',').map(|x| x.trim()).filter(|x| !x.is_empty()).map(|x| x.parse::<u32>().unwrap_or_else(|_| defs[x] as u32)).collect()
    };
    assert_eq!(row("wde_size18"), [WDE_SIZE18.pge, WDE_SIZE18.lnk, WDE_SIZE18.unlnk]);
    assert_eq!(row("ple_size18"), [PLE_SIZE18.pge, PLE_SIZE18.lnk, PLE_SIZE18.unlnk]);
    assert_eq!(WDE_SIZE18.pge * (WDE_SIZE18.lnk + WDE_SIZE18.unlnk) + PLE_SIZE18.pge * (PLE_SIZE18.lnk + PLE_SIZE18.unlnk), FIFO_SIZE);
    assert_eq!(row("wde_qt17"), [0, 0, 0, 0]);
    assert_eq!(row("ple_qt44"), PLE_QT44.iter().map(|&x| u32::from(x)).collect::<Vec<_>>());
    assert_eq!(row("ple_qt45"), PLE_QT45.iter().map(|&x| u32::from(x)).collect::<Vec<_>>());
    assert_eq!(row("wde_qt18")[1], u32::from(WDE_QT18_WCPU));
    let c = rtw89_src("rtw8852c.c").unwrap();
    let s = c.find("rtw8852c_dle_mem_pcie[").unwrap();
    let body = &c[s..s + c[s..].find("};").unwrap()];
    let dl = body.lines().position(|l| l.contains("RTW89_QTA_DLFW")).expect("DLFW 줄");
    let all = body.lines().skip(dl).take(8).collect::<Vec<_>>().join(" ");
    for n in ["wde_size18", "ple_size18", "wde_qt17", "ple_qt44", "ple_qt45"] {
        assert!(all.contains(n), "DLFW 줄에 {} 가 있어야 함: {}", n, all);
    }
    assert!(c.contains(".fifo_size\t\t= 458752,"));
    assert_eq!(FIFO_SIZE, 458_752);
}

// ---------------------------------------------------------------- (3) efuse
pub(crate) fn synth_efuse_rfe(rfe: u8) -> (Vec<u8>, [u8; 6]) {
    let mac = [0x00, 0xE0, 0x4C, 0x12, 0x34, 0x56];
    let mut log = [0xFFu8; LOG_SIZE];
    log[LOG_MAC_PCIE..LOG_MAC_PCIE + 6].copy_from_slice(&mac);
    log[LOG_RFE_TYPE] = rfe;
    log[LOG_XTAL_K] = 0x33;
    log[LOG_COUNTRY] = 0x08;
    log[LOG_COUNTRY + 1] = 0x01;
    let mut phy = vec![0xFFu8; 0x600];
    let mut p = 4;
    for blk in 0..(LOG_SIZE / 8) {
        let s = &log[blk * 8..blk * 8 + 8];
        if s.iter().all(|&b| b == 0xFF) {
            continue;
        }
        phy[p] = (blk >> 4) as u8 & 0x0F;
        phy[p + 1] = ((blk & 0xF) as u8) << 4;
        p += 2;
        phy[p..p + 8].copy_from_slice(s);
        p += 8;
    }
    (phy, mac)
}

/// 논리 지도의 위치를 `struct rtw8852c_efuse` 글자에서 다시 센다
#[test]
fn efuse_layout_matches_header_struct() {
    let Some(h) = rtw89_src("rtw8852c.h") else { return };
    let s = h.find("struct rtw8852c_efuse {").unwrap();
    let body = &h[s..s + h[s..].find("\n} __packed;").unwrap()];
    let core = rtw89_src("core.h").unwrap();
    for (n, v) in [("TSSI_CCK_CH_GROUP_NUM", 6), ("TSSI_MCS_2G_CH_GROUP_NUM", 5), ("TSSI_MCS_5G_CH_GROUP_NUM", 14), ("TSSI_MCS_6G_CH_GROUP_NUM", 32)] {
        assert!(core.contains(&std::format!("#define {} {}", n, v)), "{}", n);
    }
    let tssi = 6 + 5 + 7 + 14; // `rtw8852c_tssi_offset`: cck 6, 2G 5, rsvd 7, 5G 14
    let mut off = 0usize;
    let mut bits = 0u32;
    let mut at: HashMap<String, usize> = HashMap::new();
    for l in body.lines().skip(1) {
        let l = l.trim().trim_end_matches(';');
        if l.starts_with("union") {
            at.insert("union".to_string(), off);
            break;
        }
        if let Some(rest) = l.strip_prefix("struct rtw8852c_tssi_offset ") {
            at.insert(rest.to_string(), off);
            off += tssi;
            continue;
        }
        let Some(rest) = l.strip_prefix("u8 ") else { continue };
        if let Some((_, w)) = rest.split_once(':') {
            bits += w.trim().parse::<u32>().unwrap();
            if bits % 8 == 0 {
                off += (bits / 8) as usize;
                bits = 0;
            }
            continue;
        }
        let (name, n) = match rest.split_once('[') {
            Some((nm, r)) => {
                let t = r.trim_end_matches(']');
                let n = t.strip_prefix("0x").and_then(|h| usize::from_str_radix(h, 16).ok()).or_else(|| t.parse::<usize>().ok()).unwrap_or_else(|| match t {
                    "TSSI_MCS_6G_CH_GROUP_NUM" => 32,
                    x => panic!("모르는 크기 {}", x),
                });
                (nm, n)
            }
            None => (rest, 1),
        };
        at.insert(name.to_string(), off);
        off += n;
    }
    assert_eq!(at["xtal_k"], LOG_XTAL_K);
    assert_eq!(at["rfe_type"], LOG_RFE_TYPE);
    assert_eq!(at["country_code"], LOG_COUNTRY);
    assert_eq!(at["union"], LOG_MAC_PCIE, "PCIe MAC 은 union 맨 앞(`e.mac_addr`)");
}

#[test]
fn efuse_phycap_constants_match_source() {
    let Some(c) = rtw89_src("rtw8852c.c") else { return };
    let s = c.find("const struct rtw89_chip_info rtw8852c_chip_info").unwrap();
    let body = &c[s..];
    assert!(body.contains(&std::format!(".phycap_addr\t\t= 0x{:X},", PHYCAP_ADDR)), "phycap_addr");
    assert!(body.contains(&std::format!(".phycap_size\t\t= 0x{:X},", PHYCAP_SIZE)), "phycap_size");
}

#[test]
fn efuse_logical_parse_of_synthetic_map() {
    let (phy, mac) = synth_efuse_rfe(0x21);
    let mut log = [0xFFu8; LOG_SIZE];
    logical_from_physical(&phy[..PHY_SIZE], &mut log).expect("logical");
    assert_eq!(&log[LOG_MAC_PCIE..LOG_MAC_PCIE + 6], &mac);
    assert_eq!(log[LOG_RFE_TYPE], 0x21);
    let mut m = Mock::new(1, phy, 0);
    let mut e = Efuse::new();
    let mut steps = 0;
    while !e.step(&mut m, 1, 48).expect("step") {
        steps += 1;
        assert!(steps < 100, "너무 오래");
    }
    assert!(steps >= 10, "한 걸음에 다 읽지 않는다 (걸음 {})", steps);
    assert_eq!(e.info.mac, mac);
    assert_eq!(e.info.rfe_type, 0x21);
    assert_eq!(e.info.xtal_k, 0x33);
    assert_eq!(e.info.country, [0x08, 0x01]);
    assert!(e.info.parsed);
    assert_eq!(e.dav[5], 0xA5);
}

/// efuse 가 전부 0xFF / 0x00 / 쓰레기여도 패닉·무한 반복 없이 30 초 안에 끝난다
#[test]
fn efuse_all_ff_all_00_and_garbage_end_cleanly() {
    for fill in [0xFFu8, 0x00, 0xA5, 0x5A] {
        let mut m = Mock::new(1, vec![fill; 0x600], 0);
        let mut e = Efuse::new();
        let t0 = m.now_us;
        let mut steps = 0;
        loop {
            match e.step(&mut m, 1, 48) {
                Ok(false) => {}
                _ => break,
            }
            steps += 1;
            assert!(steps < 2000, "fill {:02X}: 끝나지 않음", fill);
        }
        assert!(m.now_us - t0 < 30_000_000, "fill {:02X}: 30초 넘음", fill);
    }
    for seed in 1..20u64 {
        let mut m = Mock::new(1, Vec::new(), 0);
        let mut x = seed;
        let mut v = vec![0u8; 0x600];
        for b in v.iter_mut() {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            *b = (x >> 56) as u8;
        }
        m.efuse = v;
        let mut e = Efuse::new();
        for _ in 0..2000 {
            match e.step(&mut m, 1, 48) {
                Ok(true) | Err(_) => break,
                Ok(false) => {}
            }
        }
    }
}

#[test]
fn secure_boot_decision() {
    assert!(!secure_boot(0xFF, 0xFF));
    assert!(secure_boot(0xFF, 0x6E));
}

#[test]
fn dav_read_error_ends_fast() {
    let (phy, _) = synth_efuse_rfe(5);
    let mut m = Mock::new(1, phy.clone(), 0);
    m.fault = Fault::Dead;
    let t0 = m.now_us;
    assert!(dav_read(&mut m, 5).is_err());
    assert!(m.now_us - t0 < 30_000_000);
    let mut m = Mock::new(1, phy, 0);
    m.xtal_never_ready = true;
    let t0 = m.now_us;
    assert!(dav_read(&mut m, 5).is_err());
    assert!(m.now_us - t0 < 30_000_000);
}

// ---------------------------------------------------------------- (4) 실제 펌웨어 머리 (rtw8852c_fw.bin 하나뿐 — fw-1 은 2 MiB 한도를 넘어 못 씀)
#[test]
fn real_firmware_headers_parse() {
    let Some(f) = real_fw("rtw8852c_fw.bin") else {
        std::eprintln!("건너뜀: rtw8852c_fw.bin 없음");
        return;
    };
    assert!(f.len() < 2 * 1024 * 1024, "관리자 한도(2 MiB) 안");
    for cv in [0u8, 1, 2] {
        let suit = fw::mfw_select(&f, fw::TYPE_NORMAL, cv).unwrap_or_else(|e| panic!("cv{} pick {:?}", cv, e));
        let i = fw::parse(suit, false).unwrap_or_else(|e| panic!("cv{} parse {:?}", cv, e));
        assert!(i.section_num >= 1 && i.section_num <= 10);
        let total: u32 = i.sec[..i.section_num].iter().map(|s| s.len).sum();
        assert!(total as usize <= suit.len());
        assert!(fw::hdr_download_len(&i) >= 32 + 16 * i.section_num);
        std::eprintln!("cv{}: ver {:?} sections {} hdr {} cmd_ver {}", cv, i.ver, i.section_num, i.hdr_len, i.cmd_ver);
        assert_eq!(i.ver, [0, 27, 56, 14], "이 파일 안의 모든 이미지는 0.27.56.14 (조사 결과)");
    }
}

#[test]
fn fwhdr_h2c_header_bytes() {
    let h = fwhdr_dl_hdr(80);
    assert_eq!(u32::from_le_bytes(h[0..4].try_into().unwrap()), 0x0000_000D);
    assert_eq!(u32::from_le_bytes(h[4..8].try_into().unwrap()), 88);
}

// ---------------------------------------------------------------- (5) 가짜 칩이 "살아남" 까지
fn run_to_end(d: &mut Rtw89<'_, Mock>) -> usize {
    let mut n = 0;
    while d.state() == DevState::Starting {
        d.poll();
        d.bus.now_us += 1000;
        n += 1;
        assert!(n < 40_000, "끝나지 않음 stage {:?}", d.stage());
    }
    n
}

pub(crate) fn fw_expect(f: &[u8]) -> usize {
    let suit = fw::mfw_select(f, fw::TYPE_NORMAL, 1).expect("pick");
    let info = fw::parse(suit, false).expect("parse");
    info.sec[..info.section_num].iter().map(|s| s.len as usize).sum()
}

#[test]
fn mock_device_reaches_alive_and_stage1_done() {
    let Some(f) = real_fw("rtw8852c_fw.bin") else {
        std::eprintln!("건너뜀: rtw8852c_fw.bin 없음");
        return;
    };
    let expect = fw_expect(&f);
    let suit = fw::mfw_select(&f, fw::TYPE_NORMAL, 1).unwrap();
    let info = fw::parse(suit, false).unwrap();
    let (phy, mac) = synth_efuse_rfe(5);
    let mut d = Rtw89::new(Mock::new(1, phy, expect), Files { fw: &f });
    d.begin();
    run_to_end(&mut d);
    assert_eq!(d.state(), DevState::Failed(STAGE1_DONE), "마지막 줄: {:?}", d.bus.lines.last());
    assert!(d.bus.lines.iter().any(|l| l.contains("RTW89.alive")), "살아남 로그");
    assert!(d.bus.lines.iter().any(|l| l.contains("RTL8852C")), "칩 이름 로그");
    assert_eq!(d.mac(), mac);
    let (first_dl, first, d0) = &d.bus.pkts[0];
    assert!(!first_dl);
    assert_eq!((d0 >> 24) & 0xF, 13);
    assert_eq!(&first[0..2], &[0x0D, 0x00]);
    let n = fw::hdr_download_len(&info);
    assert_eq!(first.len(), n + 8);
    assert_eq!(*d0 & 0x3FFF, (n + 8) as u32);
    let dl: Vec<_> = d.bus.pkts[1..].iter().filter(|p| p.0).collect();
    let rest: usize = dl.iter().map(|p| p.1.len()).sum();
    assert_eq!(rest, expect);
    assert!(dl.iter().all(|p| p.1.len() <= fw::PART_SIZE as usize && (p.2 >> 24) & 0xF == 14));
    assert!(d.bus.lines.iter().any(|l| l.contains("mac=00:E0:4C:xx:xx:xx")));
    assert!(!d.bus.lines.iter().any(|l| l.contains("12:34:56") || l.contains("123456")));
    for ch in TXCHS.iter() {
        assert_eq!(d.bus.r16(ch.num), TXBD_NUM as u16);
    }
    assert_eq!(d.bus.r32(R_AX_HAXI_DMA_STOP1) & B_AX_STOP_CH12, 0);
    assert_ne!(d.bus.r32(R_AX_HAXI_DMA_STOP1) & B_AX_STOP_ACH0, 0);
    assert_eq!(d.bus.r32(R_AX_HAXI_DMA_STOP2) & B_AX_TX_STOP2_ALL, B_AX_TX_STOP2_ALL);
}

#[test]
fn no_firmware_fails_cleanly() {
    let m = Mock::new(1, Vec::new(), 0);
    let mut d = Rtw89::new(m, Files { fw: &[] });
    d.begin();
    run_to_end(&mut d);
    assert_eq!(d.state(), DevState::Failed(FAIL_NOFW));
}

#[test]
fn bad_firmware_bytes_fail_cleanly() {
    for fwb in [vec![0u8; 8], vec![0xFFu8; 4096], vec![0x55u8; 100_000]] {
        let m = Mock::new(1, Vec::new(), 0);
        let mut d = Rtw89::new(m, Files { fw: &fwb });
        d.begin();
        run_to_end(&mut d);
        assert!(matches!(d.state(), DevState::Failed(c) if c != STAGE1_DONE), "{:?}", d.state());
    }
}

// ---------------------------------------------------------------- (6) 고장 난 칩: 30 초 안에 정리 (호스트는 내장 드라이버로 되돌림)
fn with_fault(fault: Fault, f: &[u8]) -> (DevState, u64) {
    let (phy, _) = synth_efuse_rfe(5);
    let expect = if f.len() > 1000 { fw_expect(f) } else { 0 };
    let mut m = Mock::new(1, phy, expect);
    m.fault = fault;
    let t0 = m.now_us;
    let mut d = Rtw89::new(m, Files { fw: f });
    d.begin();
    run_to_end(&mut d);
    (d.state(), d.bus.now_us - t0)
}

#[test]
fn faults_end_within_30s_with_failure_codes() {
    let f = real_fw("rtw8852c_fw.bin").unwrap_or_else(|| vec![1, 2, 3]);
    for fault in [Fault::Dead, Fault::NoSysPwr, Fault::DmaBusy, Fault::BdramStuck, Fault::RingStall] {
        let (st, el) = with_fault(fault, &f);
        assert!(el <= 31_000_000, "{:?}: {} us", fault, el);
        assert!(matches!(st, DevState::Failed(c) if c != STAGE1_DONE), "{:?} → {:?}", fault, st);
    }
    let (st, _) = with_fault(Fault::Dead, &f);
    assert_eq!(st, DevState::Failed(FAIL_GONE));
}

/// 읽는 값이 모두 엉뚱한(의사 난수) 칩 — 패닉·무한 반복 없이, 30 초 안에 끝난다
#[test]
fn noisy_chip_never_panics_or_hangs() {
    let f = real_fw("rtw8852c_fw.bin").unwrap_or_else(|| vec![0u8; 64]);
    for seed in 1..40u64 {
        let mut m = Mock::new(1, vec![0xA5; 0x600], 0);
        m.fault = Fault::Noise(seed * 7919);
        let t0 = m.now_us;
        let mut d = Rtw89::new(m, Files { fw: &f });
        d.begin();
        run_to_end(&mut d);
        assert!(d.bus.now_us - t0 <= 31_000_000, "seed {}: {} us", seed, d.bus.now_us - t0);
        assert!(matches!(d.state(), DevState::Failed(_)), "seed {}", seed);
    }
}

#[test]
fn watchdog_gives_up() {
    let Some(f) = real_fw("rtw8852c_fw.bin") else { return };
    let (phy, _) = synth_efuse_rfe(5);
    let mut d = Rtw89::new(Mock::new(1, phy, usize::MAX), Files { fw: &f });
    d.begin();
    run_to_end(&mut d);
    assert!(matches!(d.state(), DevState::Failed(c) if c == FAIL_ALIVE || c == FAIL_WATCHDOG), "{:?}", d.state());
}

/// 반쪽 응답: 자료를 한 바이트 모자라게 받았다고 여기는 칩 (살아남이 안 옴)
#[test]
fn half_download_ends_in_failure_not_hang() {
    let Some(f) = real_fw("rtw8852c_fw.bin") else { return };
    let want = fw_expect(&f);
    let (phy, _) = synth_efuse_rfe(5);
    let mut d = Rtw89::new(Mock::new(1, phy, want + 1), Files { fw: &f });
    d.begin();
    let t0 = d.bus.now_us;
    run_to_end(&mut d);
    assert!(d.bus.now_us - t0 <= 31_000_000);
    assert!(matches!(d.state(), DevState::Failed(c) if c != STAGE1_DONE), "{:?}", d.state());
}

#[test]
fn power_off_after_stage1_is_safe_and_repeatable() {
    let f = real_fw("rtw8852c_fw.bin").unwrap_or_default();
    let (phy, _) = synth_efuse_rfe(5);
    let expect = if f.is_empty() { 0 } else { fw_expect(&f) };
    let mut d = Rtw89::new(Mock::new(1, phy, expect), Files { fw: &f });
    d.begin();
    run_to_end(&mut d);
    d.power_off();
    d.power_off();
    assert_eq!(d.state(), DevState::Off);
}
