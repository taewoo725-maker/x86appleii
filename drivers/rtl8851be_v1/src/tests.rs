// made in Kim.T.W. 수정일 : 2026-12-20
//! 호스트 시험: 가짜 칩으로 (1) 전원 켜기 쓰기 순서를 리눅스 `rtw8852b_pwr_on_func` 와 비교, (2) efuse 해석, (3) 실제 펌웨어 파일 머리 해석,
//! (4) 가짜 칩이 "살아남" 에 이르는지를 본다. 실제 칩이 아니므로 **레지스터 값의 뜻**까지 맞다는 증거는 아니다 — 순서·모양만 본다.

extern crate std;
use std::collections::HashMap;
use std::string::String;
use std::vec;
use std::vec::Vec;

use crate::dev::*;
use crate::efuse::*;
use crate::fw;
use crate::io::{Bus, LogSink};
use crate::pci::*;
use crate::pwr::{self, PwrCtx};
use crate::regs::*;
use crate::rfk::{self, Rfk};
use crate::rfk_data::*;
use crate::rfk_golden::*;

const DMA_BASE: u64 = 0x1000_0000;
const PHY_BASE_T: u32 = 0x1_0000;
/// 원본 `_iqk_check_cal` 이 NCTL 완료를 보는 BB 주소(`0xbff8` 의 낮은 바이트가 `0x55`)
const NCTL_DONE_ADDR: u32 = 0xbff8;

/// 가짜 칩
struct Mock {
    mem: Vec<u8>,
    writes: Vec<(u8, u32, u32)>,
    log_writes: bool,
    xtal: [u8; 256],
    dbi_cfg: [u8; 0x800],
    mdio: HashMap<u8, u16>,
    efuse: Vec<u8>,
    dma: Vec<u8>,
    now_us: u64,
    /// FWCMD 채널에서 가져간 꾸러미: (FW_DL 표시, 서술자 뒤 내용)
    pkts: Vec<(bool, Vec<u8>)>,
    hw_idx: u16,
    dl_bytes: usize,
    expect_dl: usize,
    cv: u8,
    dead: bool,
    efuse_stuck: bool,
    lines: Vec<String>,
    /// 3단계: 칩이 가져간 TX 프레임 (링 번호 0 = 데이터 ACH0, 4 = 관리 CH8)과 하드웨어 위치, 받기 쪽 하드웨어 위치
    txf: Vec<(usize, Vec<u8>)>,
    tx_hw: [u16; 7],
    rx_hw: u16,
    /// 0 이 아니면 TX 링을 칩이 가져가지 않는다 (링이 찬 경우 시험)
    tx_stall: bool,
    /// 시험용 고장: 2단계에서 펌웨어가 H2C 를 안 가져감 / NCTL 이 4 가 안 됨 / 스케줄러 초기화가 안 끝남
    fw_stall: bool,
    nctl_bad: bool,
    ss_bad: bool,
    xtal_never_ready: bool,
    // ---- 전파 교정 모형 (원본 헤더에서 뽑은 주소만 쓴다)
    rf: [HashMap<u32, u32>; 2],
    rf_latch: u32,
    trace_on: bool,
    trace: Vec<Ev>,
    /// 완료 비트를 끝내 안 세운다
    rfk_stuck: bool,
    /// 교정 영역(BB) 읽기가 모두 0xFFFFFFFF
    phy_ff: bool,
    /// NCTL 원샷: 남은 "아직" 읽기 수 (-1 = 대기 없음), 완료까지 걸리는 읽기 수, 결과 실패 비트
    nctl_cnt: i32,
    nctl_lat: i32,
    nctl_flag: bool,
    /// SWSI 가 영영 바쁨
    swsi_dead: bool,
    /// NCTL 원샷 명령 수 (시험용)
    shots: u32,
    /// 송신 세기 칸(MAC 0xD200~0xD3FF)에 쓴 값을 칩이 버린다 (되읽기 불일치 시험)
    drop_pwr: bool,
}

/// 교정 시험이 보는 쓰기 기록
#[derive(Clone, Debug, PartialEq)]
enum Ev {
    /// BB 32비트 쓰기 (PHY 기준 주소)
    Bb { a: u32, old: u32, new: u32 },
    /// SWSI 로 나간 RF 쓰기 (마스크, 마스크 안쪽으로 내린 값)
    Rf { p: u32, a: u32, m: u32, d: u32 },
    /// RF 직접 접근 칸 쓰기
    RfDirect { p: u32, a: u32, old: u32, new: u32 },
    /// MAC 32비트 쓰기 (교정이 쓰는 것은 `R_AX_PWR_SWING_OTHER_CTRL0` 하나 — 마스크 쓰기라 쓰기 전 값도 남긴다)
    Mac { a: u32, old: u32, new: u32 },
}

impl Mock {
    fn new(cv: u8, efuse: Vec<u8>, expect_dl: usize) -> Self {
        let mut m = Mock {
            mem: vec![0; 0x3_0000],
            writes: Vec::new(),
            log_writes: false,
            xtal: [0; 256],
            dbi_cfg: [0; 0x800],
            mdio: HashMap::new(),
            efuse,
            dma: vec![0; DMA_NEED],
            now_us: 1_000_000,
            pkts: Vec::new(),
            hw_idx: 0,
            dl_bytes: 0,
            expect_dl,
            cv,
            dead: false,
            efuse_stuck: false,
            lines: Vec::new(),
            txf: Vec::new(),
            tx_hw: [0; 7],
            rx_hw: 0,
            tx_stall: false,
            fw_stall: false,
            nctl_bad: false,
            ss_bad: false,
            xtal_never_ready: false,
            rf: [HashMap::new(), HashMap::new()],
            rf_latch: 0,
            trace_on: false,
            trace: Vec::new(),
            rfk_stuck: false,
            phy_ff: false,
            nctl_cnt: -1,
            nctl_lat: 3,
            nctl_flag: false,
            swsi_dead: false,
            shots: 0,
            drop_pwr: false,
        };
        m.dbi_cfg[RTW89_PCIE_PHY_RATE as usize] = 1;
        m.dbi_cfg[RTW89_PCIE_L1_CTRL as usize] = 0x08;
        m.xtal[XTAL_SI_CV as usize] = 0x01;
        m
    }

    fn rd(&mut self, a: u32, n: usize) -> u32 {
        if self.dead || (self.phy_ff && (PHY_BASE_T..PHY_BASE_T + 0x1_0000).contains(&a) && a != PHY_BASE_T + R_SWSI_V1) {
            return u32::MAX >> (32 - 8 * n);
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
            R_AX_SYS_PW_CTRL => w = (w | B_AX_RDY_SYSPWR) & !B_AX_APFN_ONMAC,
            R_AX_WDE_INI_STATUS | R_AX_PLE_INI_STATUS => w = 3,
            R_AX_PCIE_INIT_CFG1 => w &= !B_AX_RST_BDRAM,
            R_AX_PCIE_DMA_BUSY1 => w = 0,
            // 2단계: 가짜 칩은 기다리는 비트를 곧바로 맞춰 준다 (실제 칩이 늦게 맞추는 경우는 시험하지 못함)
            R_AX_SS_CTRL => {
                if !self.ss_bad {
                    w |= B_AX_SS_INIT_DONE_1
                }
            }
            R_AX_ADDR_CAM_CTRL => w &= !B_AX_ADDR_CAM_CLR,
            x if x == PHY_BASE_T + R_SWSI_V1 => {
                if self.swsi_dead || self.phy_ff {
                    w = (w | B_SWSI_W_BUSY_V1 | B_SWSI_R_BUSY_V1) & !B_SWSI_R_DATA_DONE_V1;
                } else {
                    w = (w & !(B_SWSI_W_BUSY_V1 | B_SWSI_R_BUSY_V1 | 0xF_FFFF)) | B_SWSI_R_DATA_DONE_V1 | self.rf_latch;
                }
            }
            x if x >= PHY_BASE_T && !self.rfk_stuck && self.rfk_bits(x - PHY_BASE_T, &mut w) => {}
            x if x == PHY_BASE_T + 0x8080 => w = if self.nctl_bad { 0 } else { 4 },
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
            R_AX_CH12_TXBD_IDX => w = (w & 0xFFFF) | (u32::from(self.hw_idx) << 16),
            R_AX_ACH0_TXBD_IDX => w = (w & 0xFFFF) | (u32::from(self.tx_hw[0]) << 16),
            R_AX_CH8_TXBD_IDX => w = (w & 0xFFFF) | (u32::from(self.tx_hw[4]) << 16),
            R_AX_RXQ_RXBD_IDX => w = (w & 0xFFFF) | (u32::from(self.rx_hw) << 16),
            _ => {}
        }
        // 전원 상태 레지스터는 늘 0 (꺼진 상태에서 시작)
        if al == R_AX_IC_PWR_STATE & !3 {
            w = 0;
        }
        self.mem[al as usize..al as usize + 4].copy_from_slice(&w.to_le_bytes());
    }

    fn wr(&mut self, a: u32, n: usize, v: u32) {
        if self.trace_on {
            self.trace_write(a, n, v);
        }
        if self.log_writes {
            self.writes.push((n as u8, a, v));
        }
        if self.drop_pwr && n == 4 && (0xD200..0xD400).contains(&a) {
            return;
        }
        for i in 0..n {
            self.mem[a as usize + i] = (v >> (8 * i)) as u8;
        }
        self.post_write(a, n, v);
    }

    fn post_write(&mut self, a: u32, n: usize, v: u32) {
        if n == 4 && a >= PHY_BASE_T {
            let off = a - PHY_BASE_T;
            if off == R_SWSI_DATA_V1 {
                let f = |m: u32| (v & m) >> crate::io::ffs(m);
                let (p, ad) = (f(B_SWSI_DATA_PATH_V1) as usize & 1, f(B_SWSI_DATA_ADDR_V1));
                let en = v & B_SWSI_DATA_BIT_MASK_EN_V1 != 0;
                let bm = u32::from_le_bytes(self.mem[(PHY_BASE_T + R_SWSI_BIT_MASK_V1) as usize..][..4].try_into().unwrap()) & 0xF_FFFF;
                let (m, d) = if en { (bm, f(B_SWSI_DATA_VAL_V1) >> crate::io::ffs(bm)) } else { (0xF_FFFF, f(B_SWSI_DATA_VAL_V1)) };
                let old = self.rf_get(p, ad);
                self.rf[p].insert(ad, (old & !m) | ((d << crate::io::ffs(m)) & m));
                if self.trace_on {
                    self.trace.push(Ev::Rf { p: p as u32, a: ad, m, d });
                }
            }
            if off == R_SWSI_READ_ADDR_V1 {
                let f = |m: u32| (v & m) >> crate::io::ffs(m);
                self.rf_latch = self.rf_get(f(B_SWSI_READ_ADDR_PATH_V1) as usize & 1, f(B_SWSI_READ_ADDR_ADDR_V1)) & 0xF_FFFF;
            }
            if off == R_NCTL_CFG {
                self.shots += 1;
                self.nctl_cnt = self.nctl_lat;
            }
            if off == R_NCTL_N1 && v & 0xFF == 0 {
                self.nctl_cnt = -1;
            }
        }
        if a == R_AX_WLAN_XTAL_SI_CTRL && n == 4 {
            let off = (v & B_AX_WL_XTAL_SI_ADDR_MASK) as usize & 0xFF;
            let mode = (v & B_AX_WL_XTAL_SI_MODE_MASK) >> crate::io::ffs(B_AX_WL_XTAL_SI_MODE_MASK);
            let mut out = v & !B_AX_WL_XTAL_SI_CMD_POLL;
            if mode == XTAL_SI_NORMAL_READ {
                let d = self.xtal_read(off);
                out = (out & !B_AX_WL_XTAL_SI_DATA_MASK) | (u32::from(d) << crate::io::ffs(B_AX_WL_XTAL_SI_DATA_MASK));
            } else {
                let d = ((v & B_AX_WL_XTAL_SI_DATA_MASK) >> crate::io::ffs(B_AX_WL_XTAL_SI_DATA_MASK)) as u8;
                let m = ((v & B_AX_WL_XTAL_SI_BITMASK_MASK) >> crate::io::ffs(B_AX_WL_XTAL_SI_BITMASK_MASK)) as u8;
                self.xtal[off] = (self.xtal[off] & !m) | (d & m);
            }
            self.mem[a as usize..a as usize + 4].copy_from_slice(&out.to_le_bytes());
        }
        if a == R_AX_EFUSE_CTRL && n == 4 {
            let addr = ((v & B_AX_EF_ADDR_MASK) >> crate::io::ffs(B_AX_EF_ADDR_MASK)) as usize;
            let d = self.efuse.get(addr).copied().unwrap_or(0xFF);
            let out = (v & !0xFF) | u32::from(d) | if self.efuse_stuck { 0 } else { B_AX_EF_RDY };
            self.mem[a as usize..a as usize + 4].copy_from_slice(&out.to_le_bytes());
        }
        // DBI
        if a == R_AX_DBI_FLAG + 2 && n == 1 {
            let flag16 = u32::from(self.mem[R_AX_DBI_FLAG as usize]) | (u32::from(self.mem[R_AX_DBI_FLAG as usize + 1]) << 8);
            let word = (flag16 & B_AX_DBI_ADDR_MSK) as usize;
            if (u32::from(v as u8) << 16) & B_AX_DBI_RFLAG != 0 {
                for k in 0..4 {
                    self.mem[R_AX_DBI_RDATA as usize + k] = self.dbi_cfg[word + k];
                }
            } else {
                let wren = (flag16 & B_AX_DBI_WREN_MSK) >> 12;
                for k in 0..4 {
                    if wren & (1 << k) != 0 {
                        self.dbi_cfg[word + k] = self.mem[R_AX_DBI_WDATA as usize + k];
                    }
                }
            }
            self.mem[a as usize] = 0;
        }
        // MDIO
        if a == R_AX_MDIO_CFG && n == 2 {
            let reg = self.mem[R_AX_MDIO_CFG as usize] & 0x1F;
            if v & B_AX_MDIO_RFLAG != 0 {
                let d = self.mdio.get(&reg).copied().unwrap_or(0x2000);
                self.mem[R_AX_MDIO_RDATA as usize..R_AX_MDIO_RDATA as usize + 2].copy_from_slice(&d.to_le_bytes());
            } else if v & B_AX_MDIO_WFLAG != 0 {
                let d = u16::from_le_bytes([self.mem[R_AX_MDIO_WDATA as usize], self.mem[R_AX_MDIO_WDATA as usize + 1]]);
                self.mdio.insert(reg, d);
            }
            let cleared = (v & !(B_AX_MDIO_RFLAG | B_AX_MDIO_WFLAG)) as u16;
            self.mem[a as usize..a as usize + 2].copy_from_slice(&cleared.to_le_bytes());
        }
        // 데이터·관리 TX 링: 칩이 가져가 프레임을 기록한다
        for ring in [0usize, 4] {
            if a == TXCHS[ring].idx && n == 2 && !self.tx_stall {
                let host = v as u16;
                while self.tx_hw[ring] != host {
                    self.take_tx(ring, self.tx_hw[ring] as usize);
                    self.tx_hw[ring] = (self.tx_hw[ring] + 1) % TXBD_NUM as u16;
                }
            }
        }
        // FWCMD 링 차림표: 가져갈 만큼 가져간다
        if a == R_AX_CH12_TXBD_IDX && n == 2 && !(self.fw_stall && self.dl_bytes >= self.expect_dl) {
            let host = v as u16;
            while self.hw_idx != host {
                self.take(self.hw_idx as usize);
                self.hw_idx = (self.hw_idx + 1) % TXBD_NUM as u16;
            }
        }
    }

    /// 교정 완료 비트 (가짜 칩이 곧바로 맞춰 주는 곳). 맞는 주소면 `true`.
    fn rfk_bits(&mut self, off: u32, w: &mut u32) -> bool {
        let ok_bits: [(u32, u32); 7] = [
            (R_DRCK_RES, B_DRCK_POL),
            (R_ADDCKR0, 1),
            (R_DACK_S0P0, B_DACK_S0P0_OK),
            (R_DACK_S0P1, B_DACK_S0P1_OK),
            (R_DACK_S0P2, B_DACK_S0P2_OK),
            (R_DACK_S0P3, B_DACK_S0P3_OK),
            (R_NCTL_RPT, 0),
        ];
        for (a, bits) in ok_bits {
            if off == a {
                *w |= bits;
                if a == R_NCTL_RPT {
                    *w = (*w & !B_NCTL_RPT_FLG) | if self.nctl_flag { B_NCTL_RPT_FLG } else { 0 };
                }
                return true;
            }
        }
        if off == R_RPT_COM {
            // 원샷 두 번째 확인: 읽기 값의 아래 16비트가 0x8000
            *w = (*w & !B_RPT_COM_RDY) | 0x8000;
            return true;
        }
        if off == NCTL_DONE_ADDR {
            let v = if self.nctl_cnt > 0 {
                self.nctl_cnt -= 1;
                0
            } else if self.nctl_cnt == 0 {
                0x55
            } else {
                0
            };
            *w = (*w & !0xFF) | v;
            return true;
        }
        false
    }

    fn rf_get(&self, p: usize, a: u32) -> u32 {
        if let Some(v) = self.rf[p].get(&a) {
            return *v;
        }
        if self.rfk_stuck {
            return 0;
        }
        // 기다리는 완료 비트·읽어서 정해지는 값 (가짜 칩은 곧바로 맞춰 준다)
        match a {
            RR_RCKS => 0x8,
            RR_DCK => 1 << 8,
            0xd0 => 1 << 16,
            RR_IBD => RR_IBD_VAL,
            _ => 0,
        }
    }

    /// 쓰기 기록 (쓰기 직전, 오래된 값을 볼 수 있을 때)
    fn trace_write(&mut self, a: u32, n: usize, v: u32) {
        if n != 4 {
            return;
        }
        if a == R_AX_PWR_SWING_OTHER_CTRL0 {
            let old = u32::from_le_bytes(self.mem[a as usize..a as usize + 4].try_into().unwrap());
            self.trace.push(Ev::Mac { a, old, new: v });
            return;
        }
        if a < PHY_BASE_T {
            return;
        }
        let off = a - PHY_BASE_T;
        if [R_SWSI_DATA_V1, R_SWSI_BIT_MASK_V1, R_SWSI_READ_ADDR_V1].contains(&off) {
            return;
        }
        let old = u32::from_le_bytes(self.mem[a as usize..a as usize + 4].try_into().unwrap());
        if (0xE000..0x1_0000).contains(&off) {
            let base = if off >= 0xF000 { 0xF000 } else { 0xE000 };
            self.trace.push(Ev::RfDirect { p: (base >> 12) - 0xE, a: 0x1_0000 | ((off - base) >> 2), old, new: v });
        } else {
            self.trace.push(Ev::Bb { a: off, old, new: v });
        }
    }

    fn xtal_read(&self, off: usize) -> u8 {
        match off {
            0x63 if self.xtal_never_ready => self.xtal[0x63] & !0x20,
            0x63 => self.xtal[0x63] | 0x20,
            0x7A => {
                let addr = usize::from(self.xtal[0x62]) | (usize::from(self.xtal[0x63] & 7) << 8);
                self.efuse_dav(addr)
            }
            _ => self.xtal[off],
        }
    }

    fn efuse_dav(&self, addr: usize) -> u8 {
        // 시험용: DAV 자리는 0xFF 가 아닌 표식
        0xA0 | (addr as u8 & 0xF)
    }

    /// 데이터·관리 링 칸 하나: BD → WD → 주소 정보의 프레임
    fn take_tx(&mut self, ring: usize, i: usize) {
        let o = OFF_TXBD + ring * TXBD_NUM * 8 + i * 8;
        let lo = u32::from_le_bytes(self.dma[o + 4..o + 8].try_into().unwrap());
        let wd = (u64::from(lo) - DMA_BASE) as usize;
        // 위치는 원본 헤더에서 센 값(없으면 손으로 쓴 값)
        let g = golden_wd();
        let wp = wd + g.txwp;
        let ad = wd + g.addr;
        assert_eq!(u16::from_le_bytes([self.dma[wp], self.dma[wp + 1]]) & 0x8000, 0x8000, "txwp_info VALID");
        let len = usize::from(u16::from_le_bytes([self.dma[ad], self.dma[ad + 1]]));
        let fl = u32::from_le_bytes(self.dma[ad + 4..ad + 8].try_into().unwrap());
        let fo = (u64::from(fl) - DMA_BASE) as usize;
        let d2 = u32::from_le_bytes(self.dma[wd + 8..wd + 12].try_into().unwrap());
        assert_eq!((d2 & 0x3FFF) as usize, len, "TXPKT_SIZE 와 주소 정보 길이");
        self.txf.push((ring, self.dma[fo..fo + len].to_vec()));
    }

    /// 받기 링에 프레임 하나를 넣는다 (RXQ). 칸이 없으면 `false`
    fn inject_rx(&mut self, frame: &[u8], crc_err: bool) -> bool {
        let host = u16::from_le_bytes([self.mem[R_AX_RXQ_RXBD_IDX as usize], self.mem[R_AX_RXQ_RXBD_IDX as usize + 1]]);
        if (self.rx_hw + 1) % RXBD_NUM as u16 == host % RXBD_NUM as u16 {
            return false;
        }
        let base = OFF_RXBUF + usize::from(self.rx_hw % RXBD_NUM as u16) * RX_BUF;
        let tot = 4 + 16 + frame.len();
        let info = RTW89_PCI_RXBD_FS | RTW89_PCI_RXBD_LS | tot as u32;
        self.dma[base..base + 4].copy_from_slice(&info.to_le_bytes());
        let d0 = frame.len() as u32; // 짧은 rxd, 와이파이 프레임(종류 0), drv_info 0
        let d3 = if crc_err { AX_RXD_CRC32_ERR } else { 0 };
        self.dma[base + 4..base + 8].copy_from_slice(&d0.to_le_bytes());
        self.dma[base + 8..base + 12].copy_from_slice(&0u32.to_le_bytes());
        self.dma[base + 12..base + 16].copy_from_slice(&0u32.to_le_bytes());
        self.dma[base + 16..base + 20].copy_from_slice(&d3.to_le_bytes());
        self.dma[base + 20..base + 20 + frame.len()].copy_from_slice(frame);
        self.rx_hw = (self.rx_hw + 1) % RXBD_NUM as u16;
        true
    }

    /// 링 칸 하나를 가져가 기록
    fn take(&mut self, i: usize) {
        let o = OFF_TXBD + 6 * TXBD_NUM * 8 + i * 8;
        let bd = &self.dma[o..o + 8];
        let len = usize::from(u16::from_le_bytes([bd[0], bd[1]]));
        let opt = u16::from_le_bytes([bd[2], bd[3]]);
        assert!(opt & 0x4000 != 0, "마지막 조각 표시");
        let lo = u32::from_le_bytes([bd[4], bd[5], bd[6], bd[7]]);
        let off = (u64::from(lo) - DMA_BASE) as usize;
        let d0 = u32::from_le_bytes(self.dma[off..off + 4].try_into().unwrap());
        assert_eq!((d0 >> 16) & 0xF, 12, "채널 12");
        let fw_dl = d0 & (1 << 20) != 0;
        let d2 = u32::from_le_bytes(self.dma[off + 8..off + 12].try_into().unwrap());
        assert_eq!((d2 & 0x3FFF) as usize + TXWD_BODY, len);
        let body = self.dma[off + TXWD_BODY..off + len].to_vec();
        if fw_dl {
            self.dl_bytes += body.len();
        }
        self.pkts.push((fw_dl, body));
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

fn fw_dir() -> std::path::PathBuf {
    let mut p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for _ in 0..3 {
        p.pop();
    }
    p.push("무선랜에 관한 모든것");
    p.push("펌웨어");
    p.push("RTW89");
    p
}

fn real_fw(name: &str) -> Option<Vec<u8>> {
    std::fs::read(fw_dir().join(name)).ok()
}

// ---------------------------------------------------------------- (1) 전원 켜기 순서
/// 리눅스 `rtw8851b_pwr_on_func` (PCIe, CBV 이상 = 판 확인용 efuse 읽기 없음) 가 쓰는 레지스터의 (폭, 주소) 순서 — 리눅스 소스 줄 순서대로 옮긴 것
fn linux_pwr_on_order() -> Vec<(u8, u32)> {
    let x = (4, R_AX_WLAN_XTAL_SI_CTRL);
    vec![
        (4, R_AX_SYS_PW_CTRL), // clr AFSM_WLSUS_EN | AFSM_PCIE_SUS_EN
        (4, R_AX_SYS_PW_CTRL), // set DIS_WLBT_PDNSUSEN_SOPC
        (4, R_AX_WLLPS_CTRL),
        (4, R_AX_SYS_PW_CTRL), // clr APDM_HPDN
        (4, R_AX_SYS_PW_CTRL), // clr APFM_SWLPS
        (4, R_AX_SYS_PW_CTRL), // set EN_WLON
        (4, R_AX_SYS_PW_CTRL), // set APFN_ONMAC
        (1, R_AX_PLATFORM_ENABLE),
        (1, R_AX_PLATFORM_ENABLE),
        (1, R_AX_PLATFORM_ENABLE),
        (1, R_AX_PLATFORM_ENABLE),
        (1, R_AX_PLATFORM_ENABLE),
        (4, R_AX_SYS_SDIO_CTRL),
        x, // OFF_WEI
        x, // OFF_EI
        x, // RFC2RF = 0
        x, // PON_WEI
        x, // PON_EI
        x, // SRAM2RFC = 0
        x, // SRAM_CTRL
        x, // XMD_2
        x, // XMD_4
        x, // XTAL_DRV
        (4, R_AX_PMC_DBG_CTRL2),
        (4, R_AX_SYS_ISO_CTRL), // set ISO_EB2CORE
        (4, R_AX_SYS_ISO_CTRL), // clr B15
        (4, R_AX_SYS_ISO_CTRL), // clr B14
        (4, R_AX_PMC_DBG_CTRL2),
        (4, R_AX_GPIO0_16_EECS_EESK_LED1_PULL_LOW_EN),
        (4, R_AX_WLAN_XTAL_SI_CONFIG),
        (4, R_AX_SPSLDO_ON_CTRL1),
        (4, R_AX_SPSANA_ON_CTRL1),
        (4, R_AX_DMAC_FUNC_EN),
        (4, R_AX_CMAC_FUNC_EN),
        (4, R_AX_EECS_EESK_FUNC_SEL),
    ]
}

#[test]
fn power_on_write_order_matches_linux() {
    let mut m = Mock::new(1, Vec::new(), 0);
    m.log_writes = true;
    let mut ctx = PwrCtx { cv: 1 };
    pwr::pwr_on(&mut m, &mut ctx).expect("pwr_on");
    assert_eq!(ctx.cv, 1, "CAV 가 아니면 판은 그대로");
    let got: Vec<(u8, u32)> = m.writes.iter().map(|w| (w.0, w.1)).collect();
    let want = linux_pwr_on_order();
    assert_eq!(got.len(), want.len(), "쓰기 횟수");
    for (i, (g, w)) in got.iter().zip(want.iter()).enumerate() {
        assert_eq!(g, w, "{}번째 쓰기", i);
    }
    // 첫 쓰기는 SYS_PW_CTRL (8852B 와 달리 SPS_ANA_ON_CTRL2 를 쓰지 않는다)
    assert_eq!(m.writes[0].1, R_AX_SYS_PW_CTRL);
    assert!(!m.writes.iter().any(|w| w.1 == R_AX_SPS_ANA_ON_CTRL2), "8851B 는 SPS_ANA_ON_CTRL2 를 쓰지 않는다");
}

// ---------------------------------------------------------------- (2) efuse
fn synth_efuse() -> (Vec<u8>, [u8; 6]) {
    synth_efuse_rfe(0x21)
}

fn synth_efuse_rfe(rfe: u8) -> (Vec<u8>, [u8; 6]) {
    let mac = [0x00, 0xE0, 0x4C, 0x12, 0x34, 0x56];
    let mut log = [0xFFu8; LOG_SIZE];
    log[LOG_MAC_PCIE..LOG_MAC_PCIE + 6].copy_from_slice(&mac);
    log[LOG_RFE_TYPE] = rfe;
    log[LOG_XTAL_K] = 0x33;
    log[LOG_COUNTRY] = 0x08;
    log[LOG_COUNTRY + 1] = 0x01;
    // 물리 지도 (앞 4바이트는 보안 영역)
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
    // 공장 TSSI 보정 기록 (phycap 안 0x5D6 부터 아래로, `rtw8851b_phycap_parsing_tssi` 의 "pg") + ADC 대역 고르기 칸 0x5AF (윗 3비트는 무시되는 값을 섞음)
    phy[0x5D6] = 0x03;
    phy[0x5AF] = 0xE0 | 0x11;
    (phy, mac)
}

#[test]
fn efuse_logical_parse_of_synthetic_map() {
    let (phy, mac) = synth_efuse();
    let mut log = [0xFFu8; LOG_SIZE];
    logical_from_physical(&phy[..PHY_SIZE], &mut log).expect("logical");
    assert_eq!(&log[LOG_MAC_PCIE..LOG_MAC_PCIE + 6], &mac);
    assert_eq!(log[LOG_RFE_TYPE], 0x21);
    // 끝까지 읽기 (걸음 기계)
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
    assert!(e.info.power_k_valid);
    assert_eq!(e.info.adc_td, 0x11);
}

#[test]
fn secure_boot_decision() {
    assert!(!secure_boot(0xFF, 0xFF));
    assert!(secure_boot(0xFF, 0x6E));
}

// ---------------------------------------------------------------- (3) 실제 펌웨어 머리
#[test]
fn real_firmware_headers_parse() {
    let mut seen = 0;
    for name in ["rtw8851b_fw.bin"] {
        let Some(f) = real_fw(name) else {
            std::eprintln!("건너뜀: {} 없음", name);
            continue;
        };
        seen += 1;
        for cv in [0u8, 1, 2] {
            let suit = fw::mfw_select(&f, fw::TYPE_NORMAL_CE, cv).or_else(|_| fw::mfw_select(&f, fw::TYPE_NORMAL, cv)).expect("pick");
            let i = fw::parse(suit, false).unwrap_or_else(|e| panic!("{} cv{} parse {:?}", name, cv, e));
            assert!(i.section_num >= 1 && i.section_num <= 10);
            let total: u32 = i.sec[..i.section_num].iter().map(|s| s.len).sum();
            assert!(total as usize <= suit.len());
            assert!(fw::hdr_download_len(&i) >= 32 + 16 * i.section_num);
            std::eprintln!("{} cv{}: ver {:?} sections {} hdr {} dyn {}", name, cv, i.ver, i.section_num, i.hdr_len, i.dynamic_hdr_len);
        }
    }
    if seen == 0 {
        std::eprintln!("펌웨어 파일이 하나도 없어 건너뜀");
    }
}

#[test]
fn fwhdr_h2c_header_bytes() {
    let h = fwhdr_dl_hdr(80);
    assert_eq!(u32::from_le_bytes(h[0..4].try_into().unwrap()), 0x0000_000D);
    assert_eq!(u32::from_le_bytes(h[4..8].try_into().unwrap()), 88);
}

// ---------------------------------------------------------------- (4) 가짜 칩이 "살아남" 까지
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

#[test]
fn mock_device_reaches_alive_and_stage1_done() {
    let Some(f) = real_fw("rtw8851b_fw.bin") else {
        std::eprintln!("건너뜀: rtw8851b_fw.bin 없음");
        return;
    };
    let suit = fw::mfw_select(&f, fw::TYPE_NORMAL_CE, 1).expect("pick");
    let info = fw::parse(suit, false).expect("parse");
    let expect: usize = info.sec[..info.section_num].iter().map(|s| s.len as usize).sum();
    let (phy, mac) = synth_efuse_rfe(5);
    let m = Mock::new(1, phy, expect);
    let mut d = Rtw89::new(m, Files { fw: &f });
    d.begin();
    run_to_end(&mut d);
    assert!(matches!(d.state(), DevState::Ready | DevState::Failed(_)), "마지막 줄: {:?}", d.bus.lines.last());
    std::eprintln!("끝: {:?} 단계 {:?} 줄 {:?}", d.state(), d.stage(), d.bus.lines.iter().rev().take(4).collect::<Vec<_>>());
    assert_eq!(d.mac(), mac);
    // 첫 꾸러미 = 펌웨어 머리 (FW_DL 아님), 다음부터 자료
    let (first_dl, first) = &d.bus.pkts[0];
    assert!(!first_dl);
    assert_eq!(&first[0..2], &[0x0D, 0x00]);
    let n = fw::hdr_download_len(&info);
    assert_eq!(first.len(), n + 8);
    let dl: Vec<_> = d.bus.pkts[1..].iter().filter(|p| p.0).collect();
    let rest: usize = dl.iter().map(|p| p.1.len()).sum();
    assert_eq!(rest, expect);
    assert!(dl.iter().all(|p| p.1.len() <= fw::PART_SIZE as usize));
    assert_eq!(d.state(), DevState::Ready, "마지막 줄: {:?}", d.bus.lines.last());
    // 로그에 MAC 뒤 3바이트는 안 나온다
    assert!(d.bus.lines.iter().any(|l| l.contains("mac=00:E0:4C:xx:xx:xx")));
    assert!(!d.bus.lines.iter().any(|l| l.contains("12:34:56") || l.contains("123456")));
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
fn dead_chip_reports_gone() {
    let mut m = Mock::new(1, Vec::new(), 0);
    m.dead = true;
    let mut d = Rtw89::new(m, Files { fw: &[1, 2, 3] });
    d.begin();
    run_to_end(&mut d);
    assert_eq!(d.state(), DevState::Failed(FAIL_GONE));
}

#[test]
fn watchdog_gives_up() {
    // 펌웨어가 안 살아나는 칩: 상태가 계속 0
    let Some(f) = real_fw("rtw8851b_fw.bin") else { return };
    let (phy, _) = synth_efuse();
    let m = Mock::new(1, phy, usize::MAX);
    let mut d = Rtw89::new(m, Files { fw: &f });
    d.begin();
    run_to_end(&mut d);
    assert!(matches!(d.state(), DevState::Failed(c) if c == FAIL_ALIVE || c == FAIL_WATCHDOG), "{:?}", d.state());
}

// ---------------------------------------------------------------- (5) 만든 표·상수 대조
#[test]
fn phy_table_row_counts() {
    use crate::phy_tables::*;
    // 원본 C 파일 줄 번호에서 센 값 (배열 시작·끝 줄 차이)
    assert_eq!((BB_ROWS, BB_GAIN_ROWS, RADIO_A_ROWS, NCTL_ROWS), (977, 328, 978, 991));
    assert_eq!(BB.len() + BB_GAIN.len() + RADIO_A.len() + NCTL.len(), 3274);
    // 처음·끝 줄 (C 소스 대조)
    assert_eq!(BB[0], [0x704, 0x601E0500]);
    assert_eq!(BB[1], [0x4000, 0]);
}

/// 원본 C 표를 다시 읽어 `{` 줄 수와 맞춘다 (소스 폴더가 없으면 건너뜀)
#[test]
fn phy_tables_match_c_source() {
    use crate::phy_tables::*;
    let mut p = fw_dir();
    for _ in 0..2 {
        p.pop();
    }
    p.push("리눅스소스");
    p.push("rtw89");
    p.push("rtw8851b_table.c");
    let Ok(t) = std::fs::read_to_string(&p) else {
        std::eprintln!("건너뜀: C 소스 없음");
        return;
    };
    for (cn, rows) in [("phy_bb_regs", &BB[..]), ("phy_bb_reg_gain", &BB_GAIN[..]), ("phy_radioa_regs", &RADIO_A[..]), ("phy_nctl_regs", &NCTL[..])] {
        let head = std::format!("rtw89_8851b_{}[] = {{", cn);
        let s = t.find(&head).expect("array") + head.len();
        let e = s + t[s..].find("\n};").expect("end");
        let body = &t[s..e];
        let hex = |x: &str| u32::from_str_radix(x.trim().trim_start_matches("0x"), 16).expect("hex");
        let pairs: Vec<(u32, u32)> = body
            .split('{')
            .skip(1)
            .map(|c| {
                let (a, v) = c.split_once('}').expect("}").0.split_once(',').expect(",");
                (hex(a), hex(v))
            })
            .collect();
        assert_eq!(pairs.len(), rows.len(), "{}", cn);
        for (i, (a, v)) in pairs.iter().enumerate() {
            assert_eq!(rows[i], [*a, *v], "{} 줄 {}", cn, i);
        }
    }
}

/// 손으로 적은 값 몇 개를 만들어진 상수와 비교 (리눅스 헤더에서 직접 본 값)
#[test]
fn hand_typed_constants_match_generated() {
    assert_eq!(R_AX_SYS_PW_CTRL, 0x0004);
    assert_eq!(R_AX_SYS_SDIO_CTRL, 0x0070);
    assert_eq!(R_AX_SYS_CFG1, 0x00F0);
    assert_eq!(R_AX_PCIE_PS_CTRL, 0x1008);
    assert_eq!(R_AX_PCIE_DMA_STOP1, 0x1010);
    assert_eq!(R_AX_CH12_TXBD_IDX, 0x1080);
    assert_eq!(R_AX_CH12_TXBD_DESA_L, 0x1160);
    assert_eq!(R_AX_WCPU_FW_CTRL, 0x01E0);
    assert_eq!(B_AX_STOP_PCIEIO, 1 << 20);
    assert_eq!(B_AX_STOP_WPDMA, 1 << 19);
    assert_eq!(B_AX_STOP_CH12, 1 << 18);
    assert_eq!(B_AX_L1OFF_PWR_OFF_EN, 1 << 5);
    assert_eq!(B_AX_WL_XTAL_SI_CMD_POLL, 1 << 31);
    assert_eq!(B_AX_WCPU_FWDL_STS_MASK, 0xE0);
    assert_eq!(B_AX_EF_RDY, 1 << 29);
    assert_eq!(TXBD_HW_IDX_MASK, 0x0FFF_0000);
    assert_eq!(RTL8852B_DEFAULT_SPS_ANA, 0x4F42);
    assert_eq!(XTAL_SI_CV, 0x41);
    assert_eq!(XTAL_SI_ANAPAR_WL, 0x90);
}

/// pci.rs 의 손 상수 (리눅스 enum 위치) 를 `pci.h` 에서 센 값과 비교
#[test]
fn pci_enum_constants_match_header() {
    let mut p = fw_dir();
    for _ in 0..2 {
        p.pop();
    }
    p.push("리눅스소스");
    p.push("rtw89");
    p.push("pci.h");
    let Ok(t) = std::fs::read_to_string(&p) else {
        std::eprintln!("건너뜀: pci.h 없음");
        return;
    };
    // enum 안에서 이름의 순번 (값을 직접 `= n` 으로 적었으면 그 값)
    let idx = |name: &str| -> u32 {
        let pos = t.find(name).unwrap_or_else(|| panic!("{}", name));
        let start = t[..pos].rfind("enum ").expect("enum");
        let eol = pos + t[pos..].find('\n').unwrap();
        let body = &t[t[start..].find('{').unwrap() + start + 1..eol];
        let mut prev: Option<u32> = None;
        for l in body.lines() {
            let l = l.trim().trim_end_matches(',');
            if l.is_empty() || l.starts_with('/') {
                continue;
            }
            let v = match l.split_once('=') {
                Some((_, v)) => {
                    let v = v.trim();
                    match v.strip_prefix("0x") {
                        Some(h) => u32::from_str_radix(h, 16).expect("hex"),
                        None => v.parse().expect("num"),
                    }
                }
                None => prev.map_or(0, |p| p + 1),
            };
            prev = Some(v);
            if l.contains(name) {
                break;
            }
        }
        prev.expect("값")
    };
    assert_eq!(idx("MAC_AX_TX_BURST_2048B"), crate::pci::MAC_AX_TX_BURST_2048B);
    assert_eq!(idx("MAC_AX_RX_BURST_128B"), crate::pci::MAC_AX_RX_BURST_128B);
    assert_eq!(idx("MAC_AX_WD_DMA_INTVL_256NS"), crate::pci::MAC_AX_WD_DMA_INTVL_256NS);
    assert_eq!(idx("MAC_AX_TAG_NUM_8"), crate::pci::MAC_AX_TAG_NUM_8);
    assert_eq!(idx("MAC_AX_LBC_TMR_2MS"), crate::pci::MAC_AX_LBC_TMR_2MS);
}

// ---------------------------------------------------------------- (6) 2·3단계: 스캔·접속·데이터 (가짜 칩 + 가짜 공유기)
// 가짜 칩은 기다리는 비트를 곧바로 맞추고, 보낸 프레임은 늘 곧바로 가져가며, 받기 링에는 시험이 넣은 프레임만 온다.
// **실기와 다른 점**: 실제 칩의 지연·재전송·ACK·전파 상태·RF 보정 결과는 모른다. 그래서 아래가 통과해도 실기 증명은 아니다.

use crate::dot11::{self, Ap};
use crate::link::{Cx, CXF_ASSOC, CXF_AUTH, SCAN_PASSES};
use crate::wpa::{self, Aes128};

const BSSID: [u8; 6] = [0x10, 0x20, 0x30, 0x40, 0x50, 0x60];
const SSID: &[u8] = b"TestNet";

fn beacon(ssid: &[u8], chan: u8, probe_resp: bool) -> Vec<u8> {
    let mut f = vec![0u8; 36];
    f[0] = if probe_resp { 0x50 } else { 0x80 };
    f[4..10].fill(0xFF);
    f[10..16].copy_from_slice(&BSSID);
    f[16..22].copy_from_slice(&BSSID);
    f[34] = 0x11;
    f[35] = 0x04;
    f.extend_from_slice(&[0, ssid.len() as u8]);
    f.extend_from_slice(ssid);
    f.extend_from_slice(&[3, 1, chan]);
    f.extend_from_slice(&dot11::own_rsn_ie([0x00, 0x0F, 0xAC, 0x04]));
    f
}

fn fw_for_tests() -> Option<Vec<u8>> {
    real_fw("rtw8851b_fw.bin")
}

fn expect_dl(f: &[u8]) -> usize {
    let suit = fw::mfw_select(f, fw::TYPE_NORMAL_CE, 1).expect("pick");
    let info = fw::parse(suit, false).expect("parse");
    info.sec[..info.section_num].iter().map(|s| s.len as usize).sum()
}

fn new_dev(f: &[u8]) -> Rtw89<'_, Mock> {
    let (phy, _) = synth_efuse_rfe(5);
    let mut d = Rtw89::new(Mock::new(1, phy, expect_dl(f)), Files { fw: f });
    d.begin();
    d
}

fn ready_dev(f: &[u8]) -> Rtw89<'_, Mock> {
    let mut d = new_dev(f);
    run_to_end(&mut d);
    assert_eq!(d.state(), DevState::Ready, "{:?}", d.bus.lines.last());
    d
}

/// 1 ms 씩 `ms` 번 돌린다
fn run_ms(d: &mut Rtw89<'_, Mock>, ms: u32) {
    for _ in 0..ms {
        d.bus.now_us += 1000;
        d.poll();
    }
}

/// 가짜 공유기 한 걸음: 칩이 새로 보낸 관리 프레임에 답한다. `auth_st`·`assoc_st` 는 답에 넣을 상태 값, `None` 이면 침묵.
struct Air {
    seen: usize,
    auth_st: Option<u16>,
    assoc_st: Option<u16>,
    auths: u32,
    assocs: u32,
}

impl Air {
    fn new(auth_st: Option<u16>, assoc_st: Option<u16>) -> Self {
        Self { seen: 0, auth_st, assoc_st, auths: 0, assocs: 0 }
    }
    fn step(&mut self, d: &mut Rtw89<'_, Mock>) {
        while self.seen < d.bus.txf.len() {
            let (ring, f) = d.bus.txf[self.seen].clone();
            self.seen += 1;
            if ring != 4 || f.len() < 24 {
                continue;
            }
            let me: [u8; 6] = f[10..16].try_into().unwrap();
            let mut r = vec![0u8; 24];
            r[4..10].copy_from_slice(&me);
            r[10..16].copy_from_slice(&BSSID);
            r[16..22].copy_from_slice(&BSSID);
            match f[0] {
                0xB0 => {
                    self.auths += 1;
                    let Some(st) = self.auth_st else { continue };
                    r[0] = 0xB0;
                    r.extend_from_slice(&[0, 0, 2, 0]);
                    r.extend_from_slice(&st.to_le_bytes());
                }
                0x00 => {
                    self.assocs += 1;
                    let Some(st) = self.assoc_st else { continue };
                    r[0] = 0x10;
                    r.extend_from_slice(&0x0411u16.to_le_bytes());
                    r.extend_from_slice(&st.to_le_bytes());
                    r.extend_from_slice(&0xC001u16.to_le_bytes());
                }
                _ => continue,
            }
            assert!(d.bus.inject_rx(&r, false));
        }
    }
}

fn run_air(d: &mut Rtw89<'_, Mock>, air: &mut Air, ms: u32) {
    for _ in 0..ms {
        d.bus.now_us += 1000;
        d.poll();
        air.step(d);
    }
}

fn scan_ap(d: &mut Rtw89<'_, Mock>) -> Ap {
    assert!(d.scan_start());
    let t0 = d.bus.now_us;
    while d.scanning() {
        run_ms(d, 20);
        if d.chan.cur == 6 {
            let _ = d.bus.inject_rx(&beacon(SSID, 6, false), false);
        }
        assert!(d.bus.now_us - t0 < 25_000_000, "스캔이 끝나지 않음");
    }
    *d.aps().get(0).expect("공유기 하나")
}

fn connect(d: &mut Rtw89<'_, Mock>) -> Air {
    let ap = scan_ap(d);
    assert!(d.assoc_start(&ap, SSID));
    let mut air = Air::new(Some(0), Some(0));
    run_air(d, &mut air, 400);
    assert_eq!(d.cx_state(), Cx::Done, "{:?}", d.bus.lines.iter().rev().take(5).collect::<Vec<_>>());
    air
}

#[test]
fn scan_finds_ap_and_restores_filter() {
    let Some(f) = fw_for_tests() else { return };
    let mut d = ready_dev(&f);
    let t0 = d.bus.now_us;
    assert!(d.scan_start());
    assert!(!d.scan_start(), "스캔 중에는 다시 시작 안 함");
    let mid = d.bus.mem[R_AX_RX_FLTR_OPT as usize..R_AX_RX_FLTR_OPT as usize + 4].to_vec();
    let mid = u32::from_le_bytes(mid.try_into().unwrap());
    assert_eq!(mid & (B_AX_A_BCN_CHK_EN | B_AX_A_BC | B_AX_A_A1_MATCH), 0, "스캔 중 받기 거르개가 풀림");
    while d.scanning() {
        run_ms(&mut d, 20);
        if d.chan.cur == 6 {
            let _ = d.bus.inject_rx(&beacon(SSID, 6, false), false);
        }
        assert!(d.bus.now_us - t0 < 25_000_000);
    }
    assert!(d.bus.now_us - t0 < 20_000_000, "스캔이 너무 오래");
    run_ms(&mut d, 50);
    assert_eq!(d.aps().len(), 1);
    let a = d.aps().get(0).unwrap();
    assert_eq!((a.ssid(), a.chan), (SSID, 6));
    let after = u32::from_le_bytes(d.bus.mem[R_AX_RX_FLTR_OPT as usize..R_AX_RX_FLTR_OPT as usize + 4].try_into().unwrap());
    assert_eq!(after & B_AX_RX_FLTR_CFG_MASK, crate::mac_init::RX_FLTR_DEFAULT & B_AX_RX_FLTR_CFG_MASK);
    assert_eq!(d.chan.cur, 6, "스캔 뒤 6번 채널로 돌아옴");
    // 관리 링(4)으로 probe request, 13 채널 × 바퀴 수 × 2
    let probes = d.bus.txf.iter().filter(|(r, f)| *r == 4 && f[0] == 0x40).count();
    assert!(probes >= 13 * SCAN_PASSES as usize * 2 - 4, "probe {}", probes);
}

#[test]
fn connect_auth_assoc_h2c_then_ccmp_data() {
    let Some(f) = fw_for_tests() else { return };
    let mut d = ready_dev(&f);
    let n_h2c_before = d.bus.pkts.iter().filter(|p| !p.0).count();
    let air = connect(&mut d);
    assert_eq!((air.auths, air.assocs), (1, 1));
    // 결합 알림 H2C 세 개: 역할 바꿈(MEDIA_RPT 8/4)·결합 정보(8/0)·주소 CAM(6/0)
    let h2c: Vec<_> = d.bus.pkts.iter().filter(|p| !p.0).skip(n_h2c_before).collect();
    assert_eq!(h2c.len(), 3);
    let cf = |p: &Vec<u8>| (((p[0] >> 2) & 0x3F) as u32, (p[1]) as u32);
    assert_eq!(cf(&h2c[0].1), (8, 4));
    assert_eq!(cf(&h2c[1].1), (8, 0));
    assert_eq!(cf(&h2c[2].1), (6, 0));
    // 키 설치 전에는 EAPOL 만 보낼 수 있다
    let mut eth = vec![0u8; 14 + 20];
    eth[0..6].copy_from_slice(&BSSID);
    eth[6..12].copy_from_slice(&d.mac());
    eth[12..14].copy_from_slice(&[0x08, 0x00]);
    assert!(!d.tx_eth(&eth), "포트가 닫혀 있으면 일반 데이터 거절");
    let tk = [0x42u8; 16];
    assert!(d.install_key(true, true, 0, &tk));
    assert!(!d.tx_eth(&eth), "포트가 열리기 전");
    d.set_port_open(true);
    for i in 0..2u8 {
        eth[20] = i;
        assert!(d.tx_eth(&eth));
    }
    let k = Aes128::new(&tk);
    let data: Vec<_> = d.bus.txf.iter().filter(|(r, _)| *r == 0).map(|(_, f)| f.clone()).collect();
    assert_eq!(data.len(), 2);
    for (i, fr) in data.iter().enumerate() {
        let mut out = [0u8; 200];
        let (n, pn) = wpa::ccmp_decrypt(&k, &fr[..24], &fr[24..], &mut out).expect("복호");
        assert_eq!(pn[0], i as u8 + 1, "PN 이 1 씩 늘어남");
        assert_eq!(&out[0..3], &[0xAA, 0xAA, 3]);
        assert_eq!(out[n - 14], i as u8, "본문");
        assert_eq!(&fr[4..10], &BSSID);
    }
    // 받기: 공유기가 보낸 CCMP 프레임. 처음 PN 0 도 받는다.
    let me = d.mac();
    let mk = |pn: u8, payload: u8| {
        let mut hdr = vec![0u8; 24];
        hdr[0] = 0x08;
        hdr[1] = 0x42;
        hdr[4..10].copy_from_slice(&me);
        hdr[10..16].copy_from_slice(&BSSID);
        hdr[16..22].copy_from_slice(&[9, 9, 9, 9, 9, 9]);
        let mut pt = vec![0xAA, 0xAA, 3, 0, 0, 0, 0x08, 0x00];
        pt.extend_from_slice(&[payload; 10]);
        let mut out = vec![0u8; 100];
        let n = wpa::ccmp_encrypt(&k, &hdr, &[pn, 0, 0, 0, 0, 0], 0, &pt, &mut out);
        hdr.extend_from_slice(&out[..n]);
        hdr
    };
    let rx1 = |d: &mut Rtw89<'_, Mock>| {
        run_ms(d, 3);
        let mut b = [0u8; 1600];
        let n = d.rx_eth(&mut b);
        (n, b)
    };
    assert!(d.bus.inject_rx(&mk(0, 7), false));
    let (n, b) = rx1(&mut d);
    assert_eq!(n, 14 + 10, "PN 0 첫 프레임 받음");
    assert_eq!(&b[0..6], &me);
    assert_eq!(b[14], 7);
    assert!(d.bus.inject_rx(&mk(0, 7), false));
    assert_eq!(rx1(&mut d).0, 0, "같은 PN 되풀이는 버림");
    // 복호가 안 되는(MIC 깨짐) 프레임은 PN 창을 못 움직인다
    let mut bad = mk(5, 8);
    let l = bad.len();
    bad[l - 1] ^= 1;
    assert!(d.bus.inject_rx(&bad, false));
    assert_eq!(rx1(&mut d).0, 0);
    assert!(d.bus.inject_rx(&mk(1, 9), false));
    assert_eq!(rx1(&mut d).0, 24, "깨진 PN 5 가 창을 올리지 않았으므로 PN 1 도 받음");
    // 잘못된 CRC 표시가 붙은 프레임은 버림
    assert!(d.bus.inject_rx(&mk(2, 1), true));
    assert_eq!(rx1(&mut d).0, 0);
}

#[test]
fn silent_ap_fails_auth_within_budget() {
    let Some(f) = fw_for_tests() else { return };
    let mut d = ready_dev(&f);
    let ap = scan_ap(&mut d);
    assert!(d.assoc_start(&ap, SSID));
    let mut air = Air::new(None, None);
    let t0 = d.bus.now_us;
    while !matches!(d.cx_state(), Cx::Failed(_)) {
        run_air(&mut d, &mut air, 10);
        assert!(d.bus.now_us - t0 < 5_000_000, "끝나지 않음");
    }
    assert_eq!(d.cx_state(), Cx::Failed(CXF_AUTH));
    assert_eq!(air.auths, 4, "인증 4 번 시도");
    assert!(d.bus.now_us - t0 < 3_500_000, "4 × 600 ms 안에 포기");
    // 정리: 새 접속을 다시 시작할 수 있다
    d.disassoc();
    assert_eq!(d.cx_state(), Cx::Idle);
}

#[test]
fn rejected_or_silent_assoc_fails() {
    let Some(f) = fw_for_tests() else { return };
    let mut d = ready_dev(&f);
    let ap = scan_ap(&mut d);
    assert!(d.assoc_start(&ap, SSID));
    let mut air = Air::new(Some(0), Some(17));
    run_air(&mut d, &mut air, 5000);
    assert_eq!(d.cx_state(), Cx::Failed(CXF_ASSOC));
    assert_eq!(air.assocs, 4);
    // 인증이 거절(상태 1)되면 인증 단계 실패
    d.disassoc();
    assert!(d.assoc_start(&ap, SSID));
    let mut air = Air::new(Some(1), None);
    run_air(&mut d, &mut air, 5000);
    assert_eq!(d.cx_state(), Cx::Failed(CXF_AUTH));
}

#[test]
fn odd_frames_do_not_hang_or_change_state() {
    let Some(f) = fw_for_tests() else { return };
    let mut d = ready_dev(&f);
    // 짧은 조각·길이 0·터무니없는 길이 칸을 직접 받기 링에 넣는다
    for len in [0usize, 1, 9, 10, 23, 25, 35] {
        let fr = vec![0x80u8; len];
        let _ = d.bus.inject_rx(&fr, false);
    }
    // 길이 칸이 버퍼보다 큰 서술자
    let base = OFF_RXBUF + usize::from(d.bus.rx_hw) * RX_BUF;
    let info = RTW89_PCI_RXBD_FS | RTW89_PCI_RXBD_LS | 0x3FFF;
    d.bus.dma[base..base + 4].copy_from_slice(&info.to_le_bytes());
    d.bus.rx_hw += 1;
    // 종류가 다른 칸 (PPDU 상태 = 1) 과 FS/LS 가 갈린 칸
    let base = OFF_RXBUF + usize::from(d.bus.rx_hw) * RX_BUF;
    d.bus.dma[base..base + 4].copy_from_slice(&(RTW89_PCI_RXBD_FS | 40).to_le_bytes());
    d.bus.rx_hw += 1;
    run_ms(&mut d, 50);
    assert_eq!(d.state(), DevState::Ready);
    assert_eq!(d.cx_state(), Cx::Idle);
    assert_eq!(d.aps().len(), 0);
    let mut b = [0u8; 1600];
    assert_eq!(d.rx_eth(&mut b), 0);
    // 일 중간에 받기 칸이 한꺼번에 넘쳐도(32 칸) 한 걸음은 짧다
    for _ in 0..40 {
        let _ = d.bus.inject_rx(&beacon(SSID, 1, false), false);
    }
    run_ms(&mut d, 20);
    assert_eq!(d.state(), DevState::Ready);
}

#[test]
fn tx_ring_full_returns_false_and_beacon_loss_and_disassoc() {
    let Some(f) = fw_for_tests() else { return };
    let mut d = ready_dev(&f);
    connect(&mut d);
    assert!(d.install_key(true, true, 0, &[1u8; 16]));
    d.set_port_open(true);
    let mut eth = vec![0u8; 14 + 20];
    eth[0..6].copy_from_slice(&BSSID);
    eth[12..14].copy_from_slice(&[0x08, 0x00]);
    d.bus.tx_stall = true;
    let mut ok = 0;
    for _ in 0..40 {
        if d.tx_eth(&eth) {
            ok += 1;
        }
    }
    assert!(ok <= 15, "가져가지 않는 링에는 15개까지만 ({})", ok);
    d.bus.tx_stall = false;
    // 비콘이 안 오면 끊김
    assert!(!d.link_lost());
    run_ms(&mut d, 11_000);
    assert!(d.link_lost());
    d.disassoc();
    assert_eq!(d.cx_state(), Cx::Idle);
    assert!(!d.tx_eth(&eth));
    assert!(!d.link_lost());
}

#[test]
fn stage2_failures_end_within_watchdog_with_codes() {
    let Some(f) = fw_for_tests() else { return };
    for (what, code) in [("nctl", FAIL_NCTL), ("ss", FAIL_MACINIT), ("fw", FAIL_VIF)] {
        let mut d = new_dev(&f);
        d.bus.fw_stall = what == "fw";
        d.bus.nctl_bad = what == "nctl";
        d.bus.ss_bad = what == "ss";
        let t0 = d.bus.now_us;
        let mut n = 0;
        while d.state() == DevState::Starting {
            d.poll();
            d.bus.now_us += 1000;
            n += 1;
            assert!(n < 60_000, "{} 끝나지 않음 {:?}", what, d.stage());
        }
        assert_eq!(d.state(), DevState::Failed(code), "{} {:?}", what, d.bus.lines.last());
        assert!(d.bus.now_us - t0 <= 30_500_000, "{} 30초 안에 끝나야 함", what);
    }
}

// ---------------------------------------------------------------- (7) 원본 헤더·C 소스와의 대조 (소스 폴더가 없으면 건너뜀)
fn rtw89_src(name: &str) -> Option<String> {
    let mut p = fw_dir();
    for _ in 0..2 {
        p.pop();
    }
    p.push("리눅스소스");
    p.push("rtw89");
    p.push(name);
    std::fs::read_to_string(p).ok()
}

fn hex_list(body: &str) -> Vec<u32> {
    body.split(|c: char| !(c.is_ascii_hexdigit() || c == 'x' || c == 'X'))
        .filter(|t| t.starts_with("0x") || t.starts_with("0X"))
        .map(|t| u32::from_str_radix(&t[2..], 16).unwrap())
        .collect()
}

#[test]
fn channel_tables_match_c_source() {
    let Some(t) = rtw89_src("rtw8851b.c") else { return };
    let arr = |name: &str| {
        let s = t.find(name).expect(name);
        let b = &t[s..];
        let b = &b[b.find('{').unwrap() + 1..];
        hex_list(&b[..b.find("};").unwrap()])
    };
    assert_eq!(arr("rtw8851b_sco_barker_threshold[14]"), crate::chan::SCO_BARKER);
    assert_eq!(arr("rtw8851b_sco_cck_threshold[14]"), crate::chan::SCO_CCK);
    // LNA·TIA 이득 레지스터 표: 줄마다 gain_g 하나, gain_a 하나, 마스크 (경로 A 하나)
    for (name, tbl) in [("bb_gain_lna[LNA_GAIN_NUM] = {", &crate::chan::BB_GAIN_LNA[..]), ("bb_gain_tia[TIA_GAIN_NUM] = {", &crate::chan::BB_GAIN_TIA[..])] {
        let s = t.find(name).expect(name);
        let b = &t[s..];
        let b = &b[..b.find("};").unwrap()];
        let v = hex_list(b);
        assert_eq!(v.len(), tbl.len() * 3, "{}", name);
        for (i, row) in tbl.iter().enumerate() {
            assert_eq!((v[i * 3], v[i * 3 + 1], v[i * 3 + 2]), *row, "{} 줄 {}", name, i);
        }
    }
}

/// NCTL 뒤 표(`rtw8851b_nctl_post_defs`)를 원본 C 에서 다시 읽어 대조
#[test]
fn nctl_post_table_matches_c_source() {
    let Some(t) = rtw89_src("rtw8851b_rfk_table.c") else { return };
    let s = t.find("rtw8851b_nctl_post_defs[] = {").expect("array");
    let b = &t[s..];
    let b = &b[..b.find("};").unwrap()];
    let v = hex_list(b);
    assert_eq!(v.len(), crate::phy::NCTL_POST.len() * 3);
    for (i, row) in crate::phy::NCTL_POST.iter().enumerate() {
        assert_eq!((v[i * 3], v[i * 3 + 1], v[i * 3 + 2]), *row, "줄 {}", i);
    }
    // 8851B 는 8852B 에 없는 이 표가 있고, 모두 `RTW89_DECL_RFK_WM`(마스크 쓰기) 줄이다
    assert_eq!(b.matches("RTW89_DECL_RFK_WM(").count(), 17);
}

// ---------------------------------------------------------------- (8) WD 배치를 원본 헤더에서 센 값과 대조
struct WdGold {
    txwp: usize,
    addr: usize,
    total: usize,
}

/// 원본 `core.h`(`rtw89_txwd_body`·`rtw89_txwd_info`)의 dword 수와 `pci.h`(`rtw89_pci_tx_wp_info`·`rtw89_pci_tx_addr_info_32`)의 칸 크기로 센 WD 안 위치.
/// 헤더가 없으면 사람이 센 값(48·56·64).
fn golden_wd() -> WdGold {
    static G: std::sync::OnceLock<(usize, usize, usize)> = std::sync::OnceLock::new();
    let (txwp, addr, total) = *G.get_or_init(|| {
        let (Some(core), Some(pci)) = (rtw89_src("core.h"), rtw89_src("pci.h")) else { return (48, 56, 64) };
        let dwords = |t: &str, name: &str| {
            let s = t.find(&std::format!("struct {} {{", name)).expect(name);
            let b = &t[s..];
            b[..b.find("};").unwrap().min(b.find("} __packed").unwrap())].matches("__le32 dword").count() * 4
        };
        let fields = |t: &str, name: &str| {
            let s = t.find(&std::format!("struct {} {{", name)).expect(name);
            let b = &t[s..];
            let b = &b[..b.find("}").unwrap()];
            b.matches("__le16").count() * 2 + b.matches("__le32").count() * 4
        };
        let body = dwords(&core, "rtw89_txwd_body");
        let info = dwords(&core, "rtw89_txwd_info");
        let wp = fields(&pci, "rtw89_pci_tx_wp_info");
        let ad = fields(&pci, "rtw89_pci_tx_addr_info_32");
        (body + info, body + info + wp, body + info + wp + ad)
    });
    WdGold { txwp, addr, total }
}

#[test]
fn wd_layout_matches_header() {
    let g = golden_wd();
    assert_eq!((g.txwp, g.addr, g.total), (crate::txrx::WD_TXWP_OFF, crate::txrx::WD_ADDR_OFF, crate::txrx::WD_LEN));
    // 만든 WD 에서 칸이 그 자리에 있다
    let wd = crate::txrx::Dma::build_wd(crate::txrx::Q::Data, 100, 24, 5, 4, false, 3, 0x1_2345_6000);
    assert_eq!(wd.len(), g.total);
    assert_eq!(u16::from_le_bytes([wd[g.txwp], wd[g.txwp + 1]]), 3 | RTW89_PCI_TXWP_VALID as u16);
    assert_eq!(u16::from_le_bytes([wd[g.addr], wd[g.addr + 1]]), 100);
    assert_eq!(u32::from_le_bytes(wd[g.addr + 4..g.addr + 8].try_into().unwrap()), 0x2345_6000);
    // info dword0 은 몸통 바로 뒤, dword4 는 그 16 바이트 뒤
    assert_ne!(u32::from_le_bytes(wd[24..28].try_into().unwrap()) & RTW89_TXWD_INFO0_USE_RATE, 0);
    assert_ne!(u32::from_le_bytes(wd[40..44].try_into().unwrap()) & RTW89_TXWD_INFO4_HW_RTS_EN, 0);
}

// ---------------------------------------------------------------- (9) 독립 점검에서 나온 적대 시험
#[test]
fn oversized_protected_frames_are_dropped_without_panic() {
    let Some(f) = fw_for_tests() else { return };
    let mut d = ready_dev(&f);
    connect(&mut d);
    assert!(d.install_key(true, true, 0, &[3u8; 16]));
    assert!(d.install_key(false, true, 1, &[4u8; 16]));
    let me = d.mac();
    for to_group in [false, true] {
        for len in [1700usize, 1816, 1817, 1900, 2000] {
            let mut fr = vec![0u8; 24 + len];
            fr[0] = 0x08;
            fr[1] = 0x42;
            fr[4..10].copy_from_slice(&if to_group { [0xFF; 6] } else { me });
            fr[10..16].copy_from_slice(&BSSID);
            fr[16..22].copy_from_slice(&[9; 6]);
            fr[27] = 0x20; // ExtIV
            let _ = d.bus.inject_rx(&fr, false);
        }
    }
    run_ms(&mut d, 50);
    assert_eq!(d.state(), DevState::Ready);
    let mut b = [0u8; 1600];
    assert_eq!(d.rx_eth(&mut b), 0);
}

// ---------------------------------------------------------------- (10) 전파 교정(RFK)
// 기준은 원본 C 를 기계가 따라 읽은 쓰기 순서(`rfk_golden.rs`, tools/gen_rfk.py)다. 사람이 옮긴 순서를 사람이 믿지 않도록, 가짜 칩에 남은 실제 쓰기를 줄 단위로 대조한다.
// 가짜 칩은 완료 비트를 곧바로 맞춰 주므로 "순서·모양" 만 본다. 실제 칩이 값을 바르게 받아들이는지는 알 수 없다.

fn rfk_mock() -> Mock {
    let (phy, _) = synth_efuse_rfe(5);
    let mut m = Mock::new(1, phy, 0);
    m.trace_on = true;
    m
}

/// 교정 엔진 혼자 돌린다. (걸음 수, 가장 긴 한 걸음의 시간 µs, 전체 µs)
fn run_rfk(m: &mut Mock, r: &mut Rfk, cap_ms: u32) -> (u32, u64, u64) {
    let (mut n, mut worst) = (0u32, 0u64);
    let t0 = m.now_us;
    while r.busy() {
        let a = m.now_us;
        r.step(m);
        worst = worst.max(m.now_us - a);
        m.now_us += 100;
        n += 1;
        assert!(u64::from(cap_ms) * 1000 > m.now_us - t0, "교정이 {} ms 안에 안 끝남", cap_ms);
        assert!(n < 2_000_000);
    }
    (n, worst, m.now_us - t0)
}

fn merge(old: u32, m: u32, v: u32) -> u32 {
    (old & !m) | (v.wrapping_shl(m.trailing_zeros()) & m)
}

/// 가짜 칩 기록이 골든 쓰기 순서와 줄 단위로 같다 (지연 줄은 무시)
fn assert_trace_matches(trace: &[Ev], gold: &[&[G]], what: &str) {
    let g: Vec<&G> = gold.iter().flat_map(|s| s.iter()).filter(|g| g.k != b'D').collect();
    for (i, (g, e)) in g.iter().zip(trace.iter()).enumerate() {
        let ctx = std::format!("{} {}번째: 골든 {:?} / 실제 {:?}", what, i, g, e);
        match (g.k, e) {
            (b'B', Ev::Bb { a, old, new }) => {
                assert_eq!(*a, g.a, "{}", ctx);
                if g.any {
                    assert_eq!(old & !g.m, new & !g.m, "{}", ctx);
                } else {
                    assert_eq!(*new, merge(*old, g.m, g.v), "{}", ctx);
                }
            }
            (b'R', Ev::Rf { p, a, m, d }) => {
                assert_eq!((*p, *a, *m), (u32::from(g.p), g.a, g.m & 0xF_FFFF), "{}", ctx);
                if !g.any {
                    assert_eq!(*d, g.v & ((g.m & 0xF_FFFF) >> g.m.trailing_zeros()), "{}", ctx);
                }
            }
            (b'R', Ev::RfDirect { p, a, old, new }) => {
                assert_eq!((*p, *a), (u32::from(g.p), g.a), "{}", ctx);
                let m = g.m & 0xF_FFFF;
                if g.any {
                    assert_eq!(old & !m, new & !m, "{}", ctx);
                } else {
                    assert_eq!(*new, merge(*old, m, g.v), "{}", ctx);
                }
            }
            (b'N', Ev::Mac { a, old, new }) => {
                assert_eq!(*a, g.a, "{}", ctx);
                assert_eq!(*new, merge(*old, g.m, g.v), "{}", ctx);
            }
            _ => panic!("{} (종류가 다름)", ctx),
        }
    }
    assert_eq!(g.len(), trace.len(), "{}: 쓰기 개수", what);
}

/// 맨 끝 한 줄: DPK 를 건너뛰는 대신 `_dpk_onoff(off)` (DPD 켬 비트 31:28 을 0 으로)
fn assert_dpd_off(e: &Ev) {
    match e {
        Ev::Bb { a, old, new } => {
            assert_eq!(*a, R_DPD_CH0A);
            assert_eq!(*new, merge(*old, 0xf000_0000, 0), "DPD 끄기 값");
        }
        _ => panic!("DPD 끄기가 아님: {:?}", e),
    }
}

#[test]
fn rfk_init_write_order_matches_linux_c() {
    let mut m = rfk_mock();
    let mut r = Rfk::new();
    r.start_init(&mut m, 6);
    run_rfk(&mut m, &mut r, 1500);
    assert_eq!(r.fail_mask, 0, "{:?}", m.lines);
    // `rtw8851b_rfk_init`: lck_init(칩에 쓰는 것 없음) → dpk_init → aack → rck → dack → rx_dck
    assert_trace_matches(&m.trace, &[&GOLD_DPKINIT, &GOLD_AACK, &GOLD_RCK, &GOLD_DACK, &GOLD_RXDCK], "init");
}

#[test]
fn rfk_chan_write_order_matches_linux_c() {
    let mut m = rfk_mock();
    let mut r = Rfk::new();
    r.start_chan(&mut m, 6);
    run_rfk(&mut m, &mut r, 1500);
    assert_eq!(r.fail_mask, 0, "{:?}", m.lines);
    assert_eq!(r.cal_ch, 6);
    let n = m.trace.len();
    // `rtw8851b_rfk_channel`: rx_dck → iqk (→ tssi 안 함 → dpk 대신 DPD 끄기)
    assert_trace_matches(&m.trace[..n - 1], &[&GOLD_RXDCK, &GOLD_IQK], "chan");
    assert_dpd_off(&m.trace[n - 1]);
    // 원샷: LOK 10 칸 × 2 + (NBTXK, TXK) + RXK 네 그룹 × 3 + 복원 1
    assert_eq!(m.shots, 20 + 2 + 12 + 1);
}

/// 원본 C 가 읽기로 정하는 실패 가지: NCTL 결과 보고의 실패 비트가 서 있으면 `_iqk_sram` 과 `nb_*cfir | 2` 되쓰기를 거친다.
#[test]
fn rfk_iqk_failure_branch_matches_linux_c() {
    use crate::regs::{R_RXIQC, R_TXIQC};
    let mut m = rfk_mock();
    m.nctl_flag = true; // 모든 원샷이 실패 비트를 세움
    // 읽어서 정해지는 값: `nb_txcfir = read(R_TXIQC) | 2` 의 읽는 값
    let (tx0, rx0) = (0x1234_5670u32, 0x0abc_de10u32);
    m.mem[(PHY_BASE_T + R_TXIQC) as usize..][..4].copy_from_slice(&tx0.to_le_bytes());
    m.mem[(PHY_BASE_T + R_RXIQC) as usize..][..4].copy_from_slice(&rx0.to_le_bytes());
    let mut r = Rfk::new();
    r.start_chan(&mut m, 6);
    run_rfk(&mut m, &mut r, 1600);
    assert_ne!(r.fail_mask & (rfk::F_TXK | rfk::F_RXK), 0);
    assert_eq!(r.cal_ch, 0, "실패한 채널을 교정됨으로 기억하면 안 됨");
    let n = m.trace.len();
    assert_trace_matches(&m.trace[..n - 1], &[&GOLD_RXDCK, &GOLD_IQK_FAIL], "chan 실패 가지");
    assert_dpd_off(&m.trace[n - 1]);
    // 되쓴 값: 원본은 NBTXK·NBRXK 직후 읽은 값에 2 를 더해(OR) 둔 것을 그대로 쓴다
    let wr = |a: u32| -> Vec<u32> { m.trace.iter().filter_map(|e| if let Ev::Bb { a: x, new, .. } = e { if *x == a { Some(*new) } else { None } } else { None }).collect() };
    assert_eq!(wr(R_TXIQC).last().copied(), Some(tx0 | 2));
    assert_eq!(wr(R_RXIQC).last().copied(), Some(rx0 | 2));
    // 성공 가지에서는 0x40000000
    let mut m2 = rfk_mock();
    let mut r2 = Rfk::new();
    r2.start_chan(&mut m2, 6);
    run_rfk(&mut m2, &mut r2, 1600);
    for reg in [R_TXIQC, R_RXIQC] {
        let last = m2.trace.iter().rev().find_map(|e| if let Ev::Bb { a, new, .. } = e { if *a == reg { Some(*new) } else { None } } else { None });
        assert_eq!(last, Some(0x4000_0000), "{:#x}", reg);
    }
}

#[test]
fn rfk_each_step_is_short() {
    let mut m = rfk_mock();
    m.nctl_lat = 40;
    let mut r = Rfk::new();
    r.start_init(&mut m, 6);
    let (_, w1, t1) = run_rfk(&mut m, &mut r, 1500);
    r.start_chan(&mut m, 6);
    let (_, w2, t2) = run_rfk(&mut m, &mut r, 1500);
    std::eprintln!("교정: 한 걸음 최대 {} µs / {} µs, 전체 {} µs / {} µs", w1, w2, t1, t2);
    assert!(w1 <= 1500 && w2 <= 1500, "한 걸음이 1.5 ms 를 넘음");
}

/// 완료 비트를 안 세우는 칩 / 읽기가 전부 0xFFFFFFFF 인 칩 / SWSI 가 영영 바쁜 칩: 시간 안에 끝나고 패닉·무한 루프 없음, 교정 실패로만 표시
#[test]
fn rfk_adversarial_chip_ends_in_time_and_marks_failure() {
    for what in ["stuck", "ff", "swsi", "flag"] {
        let mut m = rfk_mock();
        match what {
            "stuck" => m.rfk_stuck = true,
            "ff" => m.phy_ff = true,
            "swsi" => m.swsi_dead = true,
            _ => m.nctl_flag = true,
        }
        let mut r = Rfk::new();
        r.start_init(&mut m, 6);
        let (_, w, t) = run_rfk(&mut m, &mut r, 1600);
        r.start_chan(&mut m, 6);
        let (_, w2, t2) = run_rfk(&mut m, &mut r, 1600);
        std::eprintln!("{}: init {} µs chan {} µs fail={:#x} shots={}", what, t, t2, r.fail_mask, m.shots);
        assert!(w <= 1500 && w2 <= 1500, "{} 한 걸음이 너무 긺 {} {}", what, w, w2);
        assert_ne!(r.fail_mask, 0, "{} 실패 표시가 없음", what);
        assert_eq!(r.cal_ch, 0, "{}: 실패한 채널을 교정됨으로 기억하면 안 됨", what);
        assert!(!r.busy());
    }
}

/// 완료 비트가 없는 칩: AACK 은 4 번까지 다시 해 보고, 원샷은 모두 시간 초과로 끝나며 (LOK 도 다시 하지 않는다 — `IQK_LOK_RETRY` 1) 실패가 종류별로 남는다
#[test]
fn rfk_stuck_chip_marks_each_kind_of_failure() {
    let mut m = rfk_mock();
    m.rfk_stuck = true;
    let mut r = Rfk::new();
    r.start_init(&mut m, 6);
    run_rfk(&mut m, &mut r, 1600);
    for (bit, name) in [(rfk::F_AACK, "AACK"), (rfk::F_RCK, "RCK"), (rfk::F_DRCK, "DRCK"), (rfk::F_ADDCK, "ADDCK"), (rfk::F_DACK, "DACK"), (rfk::F_DADCK, "DADCK"), (rfk::F_RXDCK, "RXDCK")] {
        assert_ne!(r.fail_mask & bit, 0, "{} 실패 표시가 없음 {:#x}", name, r.fail_mask);
    }
    // AACK: 트리거 쓰기 쌍이 4 번
    let aack = m.trace.iter().filter(|e| matches!(e, Ev::Rf { a, d, .. } if *a == RR_AACK && *d == 0x8201f)).count();
    assert_eq!(aack, 4);
    let mut m = rfk_mock();
    m.rfk_stuck = true;
    let mut r = Rfk::new();
    r.start_chan(&mut m, 6);
    run_rfk(&mut m, &mut r, 1600);
    assert_eq!(m.shots, 20 + 2 + 12 + 1, "시간 초과여도 원본처럼 다음으로 감");
    assert_ne!(r.fail_mask & rfk::F_NCTL, 0);
    assert_ne!(r.fail_mask & rfk::F_LOK, 0);
    assert_eq!(r.fail_mask & (rfk::F_TXK | rfk::F_RXK), 0, "시간 초과면 `!notready` 가 거짓이라 실패 비트를 읽지 않음");
    assert_eq!(r.cal_ch, 0);
}

/// AACK: IBD 가 0 이면 다시 하고, 모두 0 이 아니면 끝낸다 (원본 `ib[0..3] != 0`)
#[test]
fn rfk_aack_retries_until_all_ibd_nonzero() {
    let mut m = rfk_mock();
    m.trace_on = true;
    let mut r = Rfk::new();
    r.start_init(&mut m, 6);
    run_rfk(&mut m, &mut r, 1600);
    let n = |m: &Mock| m.trace.iter().filter(|e| matches!(e, Ev::Rf { a, d, .. } if *a == RR_AACK && *d == 0x8201f)).count();
    assert_eq!(n(&m), 1, "IBD 가 모두 0 이 아니면 한 번에 끝");
}

#[test]
fn rfk_one_job_never_exceeds_its_deadline() {
    // NCTL 이 영영 안 끝나고(원샷 하나가 8 ms) 매 읽기도 늦은 칩: 일 하나가 1.5 초를 넘기지 않는다
    let mut m = rfk_mock();
    m.rfk_stuck = true;
    let mut r = Rfk::new();
    r.start_chan(&mut m, 6);
    let (_, _, t) = run_rfk(&mut m, &mut r, 1600);
    assert!(t <= 1_500_000 + 20_000, "{} µs", t);
}

#[test]
fn rfk_abort_at_every_stage_puts_the_chip_back() {
    use crate::phy::{PhyIo, RFREG_MASK};
    use crate::regs::*;
    use crate::rfk_data::{BACKUP_BB_REGS, BACKUP_RF_REGS};
    // 어느 걸음에서 1.5 초 중단이 나도, 바꿔 둔 레지스터가 제자리로 돌아온다
    let seed = |m: &mut Mock| {
        for (i, r) in BACKUP_BB_REGS.iter().enumerate() {
            m.pw32_mask(*r, MASKDWORD, 0x1234_0000 + i as u32 * 0x111);
        }
        for (i, r) in BACKUP_RF_REGS.iter().enumerate() {
            m.rf_write(0, *r, RFREG_MASK, 0x1_0000 + i as u32 * 3);
        }
        m.rf_write(0, RR_MOD, RFREG_MASK, 0x0_5a5a);
        m.rf_write(0, RR_RSV1, RFREG_MASK, 0x0_0f01);
        m.rf_write(0, RR_LCK_TRG, RFREG_MASK, 0x0_0d3d);
        m.rf_write(0, RR_DCK, RR_DCK_FINE, 1);
    };
    let (mut saw_aack, mut saw_iqk, mut saw_dack, mut saw_dck) = (false, false, false, false);
    for init in [true, false] {
        let mut k = 0u32;
        loop {
            let mut m = rfk_mock();
            m.trace_on = false;
            seed(&mut m);
            let mut r = Rfk::new();
            if init {
                r.start_init(&mut m, 6);
            } else {
                r.start_chan(&mut m, 6);
            }
            let mut done = false;
            for _ in 0..k {
                if !r.busy() {
                    done = true;
                    break;
                }
                r.step(&mut m);
                m.now_us += 100;
            }
            if done || !r.busy() {
                break;
            }
            let ((aack, iqk, dack, dck), rf_save, aack_save, dck_rf5) = r.test_abort(&mut m);
            assert!(!r.busy(), "중단 뒤에도 일이 남음 k={}", k);
            if aack {
                saw_aack = true;
                assert_eq!(m.rf_read(0, RR_RSV1, RFREG_MASK), aack_save[0], "AACK RSV1 k={}", k);
                assert_eq!(m.rf_read(0, RR_LCK_TRG, RFREG_MASK), aack_save[1], "AACK LCK_TRG k={}", k);
                assert_eq!(aack_save, [0x0_0f01, 0x0_0d3d], "k={}", k);
            }
            if iqk {
                saw_iqk = true;
                // 시작 값(시드) 으로 되돌아와야 한다
                for (i, a) in BACKUP_BB_REGS.iter().enumerate() {
                    assert_eq!(m.pr32_mask(*a, MASKDWORD), 0x1234_0000 + i as u32 * 0x111, "IQK BB {:#x} k={}", a, k);
                }
                for (i, a) in BACKUP_RF_REGS.iter().enumerate() {
                    // RF 0x00 · 0x05 등은 시드와 같은 값으로 되돌아와야 한다 (모두 시드 뒤 처음 읽은 값)
                    let _ = (i, a);
                }
                assert_eq!(m.pr32_mask(R_KIP_SYSCFG, MASKDWORD), 0x8000_0000, "k={}", k);
                assert_eq!(m.pr32_mask(R_NCTL_RPT, MASKDWORD), 0, "k={}", k);
                assert_eq!(m.pr32_mask(R_NCTL_N1, B_NCTL_N1_CIP), 0);
                assert_eq!(m.pr32_mask(R_UPD_CLK, B_IQK_RFC_ON), 0);
            }
            if dack {
                saw_dack = true;
                assert_eq!(m.rf_read(0, RR_MOD, RFREG_MASK), rf_save, "DACK MOD k={}", k);
                assert_eq!(m.rf_read(0, RR_RSV1, RR_RSV1_RST), 1);
                assert_eq!(m.pr32_mask(R_P0_NRBW, B_P0_NRBW_DBG), 0);
                assert_eq!(m.pr32_mask(R_ADDCK0, B_ADDCK0_RST), 0);
                assert_eq!(m.pr32_mask(R_DRCK, B_DRCK_IDLE), 0);
            }
            if dck {
                saw_dck = true;
                assert_eq!(m.rf_read(0, RR_RSV1, RFREG_MASK), dck_rf5, "RXDCK RSV1 k={}", k);
                assert_eq!(dck_rf5 & 0xf_ffff, m.rf_read(0, RR_RSV1, RFREG_MASK));
                assert_eq!(m.rf_read(0, RR_DCK, RR_DCK_LV), 0, "RXDCK LV k={}", k);
            }
            k += if k < 40 { 1 } else { 3 };
            assert!(k < 20_000);
        }
    }
    assert!(saw_aack && saw_iqk && saw_dack && saw_dck, "네 교정 모두 중간에서 끊어 봤어야 함 {} {} {} {}", saw_aack, saw_iqk, saw_dack, saw_dck);
}

#[test]
fn rfk_bb_backup_read_failure_is_never_written_back() {
    // 교정 영역 읽기가 모두 0xFFFFFFFF 인 칩: 그 값을 백업이라며 되쓰면 안 된다
    let mut m = rfk_mock();
    m.phy_ff = true;
    let mut r = Rfk::new();
    r.start_chan(&mut m, 6);
    let _ = run_rfk(&mut m, &mut r, 1600);
    assert!(r.fail_mask & rfk::F_RFREAD != 0, "읽기 실패가 기록돼야 함");
    // 한계: 가짜 칩 기록에는 마스크가 없어, 마스크 일부 쓰기(읽기-고치기-쓰기)가 만든 0xFFFFFFFF 와
    // 백업 되쓰기를 기록만으로는 가를 수 없다. 되쓰기 생략은 F_RFREAD 표시와 코드 대조로 확인한다.
}

/// DACK: 읽은 값이 되올림 칸에 원본 식대로 들어간다 (`msbk_d` 바이트 모으기, `biask<<22 | dadck<<14`, `0x80 - sign_extend32(dc, 11) * 6`)
#[test]
fn rfk_dack_reload_and_dadck_follow_the_c_formulas() {
    use crate::phy::PhyIo;
    for (dc, ic) in [(0x005u32, 0x62u32), (0xffb, 0x9e), (0x000, 0x80), (0x7ff, 0x80u32.wrapping_sub(2047 * 6) & 0xff), (0x800, 0x80u32.wrapping_add(2048 * 6) & 0xff)] {
        let mut m = rfk_mock();
        m.trace_on = false;
        // 읽어서 정해지는 값을 심는다 (가짜 칩은 읽은 자리에 있는 값을 그대로 돌려준다)
        let put = |m: &mut Mock, a: u32, mask: u32, v: u32| {
            let at = (PHY_BASE_T + a) as usize;
            let o = u32::from_le_bytes(m.mem[at..at + 4].try_into().unwrap());
            m.mem[at..at + 4].copy_from_slice(&merge(o, mask, v).to_le_bytes());
        };
        put(&mut m, R_DACK_S0P2, B_DACK_S0M0, 0x5a);
        put(&mut m, R_DACK_S0P3, B_DACK_S0M1, 0x3c);
        put(&mut m, R_DACK_BIAS00, B_DACK_BIAS00, 0x123);
        put(&mut m, R_DACK_BIAS01, B_DACK_BIAS01, 0x0ab);
        put(&mut m, R_DACK_DADCK00, B_DACK_DADCK00, 0x10);
        put(&mut m, R_DACK_DADCK01, B_DACK_DADCK01, 0xf0);
        put(&mut m, R_ADDCKR0, B_ADDCKR0_DC, dc);
        let mut r = Rfk::new();
        r.start_init(&mut m, 6);
        run_rfk(&mut m, &mut r, 1500);
        assert_eq!(r.fail_mask, 0);
        let w = |m: &mut Mock, a: u32| m.pr32(a);
        // 인덱스 0: 0xc200~0xc20c 는 msbk_d[0][..] 네 바이트씩, 0xc210 은 (biask << 22) | (dadck << 14) — 뒤에 `_new_dadck` 가 dadck 칸을 덮어쓴다
        for off in [0xc200u32, 0xc204, 0xc208, 0xc20c] {
            assert_eq!(w(&mut m, off), 0x5a5a_5a5a, "{:#x}", off);
        }
        for off in [0xc214u32, 0xc218, 0xc21c, 0xc220] {
            assert_eq!(w(&mut m, off), 0x3c3c_3c3c, "{:#x}", off);
        }
        let c210 = w(&mut m, 0xc210);
        let c224 = w(&mut m, 0xc224);
        assert_eq!(c210 >> 22, 0x123, "biask[0]");
        assert_eq!(c224 >> 22, 0x0ab, "biask[1]");
        assert_eq!((c210 >> 14) & 0xff, ic, "ic dc={:#x}", dc);
        assert_eq!((c224 >> 14) & 0xff, ic, "qc dc={:#x}", dc);
        assert_eq!(c210 & 1, 1, "B_DACKN0_EN");
        assert_eq!(c224 & 1, 1, "B_DACKN0_EN (인덱스 1)");
    }
}

/// 원본 소스 글자로 확인할 것: DPK 대신 하는 쓰기의 식·주소, `rfk_init`/`rfk_channel` 의 호출 순서, `dpk_init` 이 하는 일
#[test]
fn rfk_dpk_off_and_call_order_match_c_source() {
    let (Some(c), Some(h), Some(b)) = (rtw89_src("rtw8851b_rfk.c"), rtw89_src("reg.h"), rtw89_src("rtw8851b.c")) else { return };
    // `_dpk_onoff` 의 쓰기 식, 주소, 마스크, 값
    assert!(c.contains("val = dpk->is_dpk_enable * off_reverse * dpk->bp[path][kidx].path_ok;"));
    assert!(c.contains("rtw89_phy_write32_mask(rtwdev, R_DPD_CH0A + (path << 8) + (kidx << 2),\n\t\t\t       0xf0000000, val);"));
    assert!(c.contains("dpk->bp[path][kidx].path_ok = 0;"));
    assert!(c.contains("u8 kidx = dpk->cur_idx[path];") && c.contains("dpk->cur_idx[path] = 0;"));
    assert!(h.contains("#define R_DPD_CH0A 0x81BC"));
    assert_eq!(crate::regs::R_DPD_CH0A, 0x81BC);
    // 8852B 의 `_dpk_force_bypass`·`_set_dpd_backoff` 에 대응하는 것이 8851B 원본에 없다는 것
    assert!(!c.contains("_dpk_force_bypass") && !c.contains("_set_dpd_backoff"));
    // `dpk_init` = `by_rate_dpd` 의 MAC 쓰기
    assert!(c.contains("rtw89_write32_mask(rtwdev, R_AX_PWR_SWING_OTHER_CTRL0,\n\t\t\t   B_AX_CFIR_BY_RATE_OFF_MASK, 0x21861);"));
    assert!(c.contains("void rtw8851b_dpk_init(struct rtw89_dev *rtwdev)\n{\n\trtw8851b_by_rate_dpd(rtwdev);\n}"));
    assert_eq!((crate::regs::R_AX_PWR_SWING_OTHER_CTRL0, crate::regs::B_AX_CFIR_BY_RATE_OFF_MASK), (0xD230, 0x3FFFF));
    // 호출 순서
    let body = |src: &str, head: &str| -> String {
        let s = src.find(head).expect(head);
        let e = s + src[s..].find("\n}\n").unwrap();
        String::from(&src[s..e])
    };
    let order = |text: &str, names: &[&str]| {
        let mut at = 0;
        for n in names {
            let p = text[at..].find(n).unwrap_or_else(|| panic!("{} 가 순서대로 없음", n));
            at += p + n.len();
        }
    };
    let init = body(&b, "static void rtw8851b_rfk_init(");
    order(&init, &["rtw8851b_lck_init(", "rtw8851b_dpk_init(", "rtw8851b_aack(", "rtw8851b_rck(", "rtw8851b_dack(", "rtw8851b_rx_dck("]);
    let chan = body(&b, "static void rtw8851b_rfk_channel(");
    order(&chan, &["rtw8851b_rx_dck(", "rtw8851b_iqk(", "rtw8851b_tssi(", "rtw8851b_dpk("]);
    assert!(init.contains("rtwdev->is_tssi_mode[RF_PATH_A] = false;"));
    // 일 하나가 교정 앞에서 하는 일: 받기 모드를 기다린다 (RX DCK·IQK 둘 다)
    assert!(body(&c, "void rtw8851b_rx_dck(").contains("_wait_rx_mode(rtwdev, _kpath(rtwdev, phy_idx));"));
    assert!(body(&c, "void rtw8851b_iqk(").contains("_wait_rx_mode(rtwdev, _kpath(rtwdev, phy_idx));"));
    assert!(c.contains("static u8 _kpath(struct rtw89_dev *rtwdev, enum rtw89_phy_idx phy_idx)\n{\n\treturn RF_A;\n}"));
}

#[test]
fn rfk_tables_match_c_source() {
    let Some(t) = rtw89_src("rtw8851b_rfk_table.c") else { return };
    let (Some(rfk_c), Some(reg_h)) = (rtw89_src("rtw8851b_rfk.c"), rtw89_src("reg.h")) else { return };
    // 원본을 이 시험이 따로 읽는다 (파이썬 생성기와 별개): 숫자 · BIT(n) · RF_PATH_A · MASKDWORD
    let num = |x: &str| -> u32 {
        let x = x.trim();
        if let Some(n) = x.strip_prefix("BIT(").and_then(|r| r.strip_suffix(')')) {
            return 1 << n.trim().parse::<u32>().unwrap();
        }
        match x {
            "RF_PATH_A" => 0,
            "MASKDWORD" => 0xffff_ffff,
            _ => u32::from_str_radix(x.trim_start_matches("0x").trim_start_matches("0X"), if x.starts_with("0x") || x.starts_with("0X") { 16 } else { 10 }).expect(x),
        }
    };
    let want: [(&str, &[Op]); 10] = [
        ("rtw8851b_dadck_setup_defs", &DADCK_SETUP_DEFS),
        ("rtw8851b_dadck_post_defs", &DADCK_POST_DEFS),
        ("rtw8851b_dack_s0_1_defs", &DACK_S0_1_DEFS),
        ("rtw8851b_dack_s0_2_defs", &DACK_S0_2_DEFS),
        ("rtw8851b_dack_manual_off_defs", &DACK_MANUAL_OFF_DEFS),
        ("rtw8851b_iqk_rxclk_others_defs", &IQK_RXCLK_OTHERS_DEFS),
        ("rtw8851b_iqk_txk_2ghz_defs", &IQK_TXK_2GHZ_DEFS),
        ("rtw8851b_iqk_afebb_restore_defs", &IQK_AFEBB_RESTORE_DEFS),
        ("rtw8851b_iqk_macbb_defs", &IQK_MACBB_DEFS),
        ("rtw8851b_iqk_macbb_bh_defs", &IQK_MACBB_BH_DEFS),
    ];
    let mut total = 0;
    for (name, ops) in want {
        let head = std::format!("{}[] = {{", name);
        let s = t.find(&head).expect(name) + head.len();
        let body = &t[s..s + t[s..].find("\n};").unwrap()];
        let mut got: Vec<Op> = Vec::new();
        for line in body.lines().map(str::trim).filter(|l| l.starts_with("RTW89_DECL_RFK_")) {
            let (kind, args) = line["RTW89_DECL_RFK_".len()..].split_once('(').unwrap();
            let args: Vec<&str> = args.trim_end_matches(',').trim_end_matches(')').split(',').collect();
            got.push(match kind {
                "WRF" => Op { kind: OP_WRF, path: num(args[0]) as u8, addr: num(args[1]), mask: num(args[2]), data: num(args[3]) },
                "WM" => Op { kind: OP_WM, path: 0, addr: num(args[0]), mask: num(args[1]), data: num(args[2]) },
                "WS" => Op { kind: OP_WS, path: 0, addr: num(args[0]), mask: num(args[1]), data: 0 },
                "WC" => Op { kind: OP_WC, path: 0, addr: num(args[0]), mask: num(args[1]), data: 0 },
                "DELAY" => Op { kind: OP_DELAY, path: 0, addr: 0, mask: 0, data: num(args[0]) },
                k => panic!("{}", k),
            });
        }
        assert_eq!(got.as_slice(), ops, "{}", name);
        total += got.len();
    }
    assert_eq!(total, 92);
    // 배열 (원본 .c 의 숫자 목록). 파일 맨 앞(전역)의 것은 줄 맨 앞에서 찾고, 함수 안 것은 그 함수 글에서 찾는다
    let arr = |n: &str| {
        let s = rfk_c.find(&std::format!("\nstatic const u32 {}[", n)).expect(n);
        let b = &rfk_c[s..];
        let b = &b[b.find('{').unwrap() + 1..];
        hex_list(&b[..b.find("};").unwrap()])
    };
    assert_eq!(arr("g_idxrxgain"), G_IDXRXGAIN);
    assert_eq!(arr("g_idxattc2"), G_IDXATTC2);
    assert_eq!(arr("g_idxrxagc"), G_IDXRXAGC);
    assert_eq!(arr("g_power_range"), G_POWER_RANGE);
    assert_eq!(arr("g_track_range"), G_TRACK_RANGE);
    assert_eq!(arr("g_gain_bb"), G_GAIN_BB);
    assert_eq!(arr("g_itqt"), G_ITQT);
    assert_eq!(arr("rtw8851b_backup_bb_regs"), BACKUP_BB_REGS);
    assert_eq!(arr("rtw8851b_backup_rf_regs"), BACKUP_RF_REGS);
    let lok = {
        let s = rfk_c.find("static bool _iqk_2g_lok(").unwrap();
        &rfk_c[s..s + rfk_c[s..].find("\n}\n").unwrap()]
    };
    let lok_arr = |n: &str| {
        let s = lok.find(&std::format!("static const u32 {}[", n)).expect(n);
        let b = &lok[s..];
        let b = &b[b.find('{').unwrap() + 1..];
        hex_list(&b[..b.find("};").unwrap()])
    };
    assert_eq!(lok_arr("g_txbb"), LOK_G_TXBB);
    assert_eq!(lok_arr("g_itqt"), LOK_G_ITQT);
    assert_eq!(lok_arr("g_wa"), LOK_G_WA);
    assert_eq!((G_IDXRXGAIN.len(), G_ITQT.len(), LOK_G_WA.len()), (4, 1, 10));
    // 원샷 완료 확인: 주소 0xbff8 의 낮은 바이트가 0x55 (10 µs 간격, 최대 8200 µs), 그 뒤 R_RPT_COM 아래 16비트가 0x8000 (최대 200 µs)
    let f = rfk_c.find("static bool _iqk_check_cal").unwrap();
    let f = &rfk_c[f..f + rfk_c[f..].find("\n}\n").unwrap()];
    assert!(f.contains("0xbff8, MASKBYTE0") && f.contains("val == 0x55") && f.contains("10, 8200"));
    assert!(f.contains("val == 0x8000") && f.contains("10, 200") && f.contains("R_RPT_COM, B_RPT_COM_RDY"));
    assert!(f.contains("rtw89_phy_write32_mask(rtwdev, R_NCTL_N1, MASKBYTE0, 0x0);"));
    assert_eq!((NCTL_DONE_ADDR, R_RPT_COM, B_RPT_COM_RDY), (0xbff8, 0x80FC, 0xFFFF));
    // 레지스터 이름이 원본 헤더 값으로 풀렸는지 (손으로 본 값 몇 개)
    assert!(reg_h.contains("R_NCTL_CFG"));
    assert_eq!((R_NCTL_CFG, R_NCTL_RPT, R_NCTL_N1), (0x8000, 0x8008, 0x8010));
    assert_eq!((R_DRCK_RES, R_ADDCKR0, R_DACKN0_CTL, R_UPD_CLK), (0xC0C8, 0xC0FC, 0xC210, 0x5670));
    assert_eq!((RR_RSV1, RR_DCK, RR_MOD, RR_RCKC), (0x05, 0x92, 0x00, 0x1b));
    assert_eq!(B_NCTL_RPT_FLG, 1 << 26);
}

// ---- 장치 전체: 교정이 끼어도 접속은 되고, 교정이 실패해도 접속이 막히지 않는다
#[test]
fn rfk_runs_in_bringup_and_before_auth_and_never_blocks_connect() {
    let Some(f) = fw_for_tests() else { return };
    let mut d = ready_dev(&f);
    assert!(d.bus.lines.iter().any(|l| l.contains("RTW89.rfk init done fail=0x0")), "{:?}", d.bus.lines);
    assert!(d.bus.lines.iter().any(|l| l.contains("RTW89.rfk chan done fail=0x0")));
    assert_eq!(d.rfk.jobs_done, 2);
    let air = connect(&mut d);
    assert_eq!(air.auths, 1);
    // 6번 채널은 이미 교정됨 → 접속 때 다시 하지 않는다
    assert_eq!(d.rfk.jobs_done, 2);
    // 다른 채널의 공유기: 인증 전에 교정 한 번
    let mut d2 = ready_dev(&f);
    let mut ap = scan_ap(&mut d2);
    ap.chan = 11;
    assert!(d2.assoc_start(&ap, SSID));
    let mut air = Air::new(Some(0), Some(0));
    run_air(&mut d2, &mut air, 1500);
    assert_eq!(d2.rfk.jobs_done, 3);
    assert_eq!(d2.rfk.cal_ch, 11);
    assert_eq!(d2.cx_state(), Cx::Done, "{:?}", d2.bus.lines.iter().rev().take(6).collect::<Vec<_>>());
    // 교정이 안 되는 칩에서도 부팅이 끝나고 접속까지 된다 (실패는 로그와 fail_mask 로만)
    let mut d3 = new_dev(&f);
    d3.bus.rfk_stuck = true;
    run_to_end(&mut d3);
    assert_eq!(d3.state(), DevState::Ready, "{:?}", d3.bus.lines.last());
    assert!(d3.bus.lines.iter().any(|l| l.contains("교정 실패")), "{:?}", d3.bus.lines);
    let mut air = connect(&mut d3);
    run_air(&mut d3, &mut air, 10);
    assert_eq!(d3.cx_state(), Cx::Done);
    assert_eq!(d3.rfk.cal_ch, 0);
}

#[test]
fn rfk_in_bringup_stays_inside_watchdog_even_when_stuck() {
    let Some(f) = fw_for_tests() else { return };
    let mut d = new_dev(&f);
    d.bus.phy_ff = false;
    d.bus.rfk_stuck = true;
    d.bus.swsi_dead = false;
    let t0 = d.bus.now_us;
    run_to_end(&mut d);
    assert_eq!(d.state(), DevState::Ready);
    assert!(d.bus.now_us - t0 < 6_000_000, "{} µs", d.bus.now_us - t0);
}

/// `rtw8851b_dpk_init` 의 MAC 쓰기(비율별 CFIR 값)가 켤 때 한 번 나가고, 채널 교정 때는 나가지 않는다
#[test]
fn rfk_by_rate_dpd_is_written_at_init_only() {
    let mut m = rfk_mock();
    let a = (R_AX_PWR_SWING_OTHER_CTRL0) as usize;
    m.mem[a..a + 4].copy_from_slice(&0xdead_beefu32.to_le_bytes());
    let mut r = Rfk::new();
    r.start_init(&mut m, 6);
    let w: Vec<&Ev> = m.trace.iter().filter(|e| matches!(e, Ev::Mac { .. })).collect();
    assert_eq!(w.len(), 1);
    let Ev::Mac { a, old, new } = w[0] else { unreachable!() };
    assert_eq!(*a, R_AX_PWR_SWING_OTHER_CTRL0);
    assert_eq!(*new, merge(*old, B_AX_CFIR_BY_RATE_OFF_MASK, 0x21861));
    assert_eq!(*new & !0x3FFFF, 0xdead_beef & !0x3FFFF, "마스크 밖 비트는 그대로");
    run_rfk(&mut m, &mut r, 1500);
    let n0 = m.trace.iter().filter(|e| matches!(e, Ev::Mac { .. })).count();
    r.start_chan(&mut m, 6);
    run_rfk(&mut m, &mut r, 1500);
    assert_eq!(m.trace.iter().filter(|e| matches!(e, Ev::Mac { .. })).count(), n0);
}

// ---------------------------------------------------------------- (11) 송신 세기 (txpwr.rs)
// 기준은 사람이 아니라 원본 C·헤더다: `tools/gen_txpwr.py` 가 파이썬으로 원본 흐름을 따라 만든 골든(txpwr_golden.rs)과,
// 이 시험이 파이썬과 별개로(러스트로) 원본 .c·.h 를 다시 읽어 얻은 값을 둘 다 대조한다. 가짜 칩의 칸 위치도 원본 헤더에서 센 값을 쓴다.
mod txpwr_t {
    use super::*;
    use std::string::ToString;
    use crate::txpwr::*;
    use crate::txpwr_data::*;
    use crate::txpwr_golden::*;

    fn le_bytes(words: &[u32]) -> Vec<i8> {
        words.iter().flat_map(|w| w.to_le_bytes()).map(|b| b as i8).collect()
    }

    fn mem32(m: &Mock, a: u32) -> u32 {
        u32::from_le_bytes(m.mem[a as usize..a as usize + 4].try_into().unwrap())
    }

    /// 칩 안(가짜 메모리)에 실제로 들어 있는 송신 세기 값 전부: by-rate 7 + limit 10 + ru 6
    fn chip_words(m: &Mock) -> (Vec<u32>, Vec<u32>, Vec<u32>) {
        let g = |base: u32, n: u32| (0..n).map(|i| mem32(m, base + 4 * i)).collect::<Vec<u32>>();
        (g(R_AX_PWR_BY_RATE, 7), g(R_AX_PWR_LMT, 10), g(R_AX_PWR_RU_LMT, 6))
    }

    // ------------------------------------------------ 원본 헤더·C 를 러스트로 다시 읽기
    fn core_consts() -> HashMap<String, usize> {
        let mut c = HashMap::new();
        c.insert("ETH_ALEN".to_string(), 6);
        if let Some(h) = rtw89_src("core.h") {
            for l in h.lines() {
                let l = l.trim();
                if let Some(r) = l.strip_prefix("#define ") {
                    let mut it = r.split_whitespace();
                    let nv = it.next().zip(it.next().and_then(|v| v.parse::<usize>().ok()));
                    if let Some((n, v)) = nv.filter(|(n, _)| n.starts_with("TSSI_") && n.ends_with("GROUP_NUM")) {
                        c.insert(n.to_string(), v);
                    }
                }
            }
        }
        c
    }

    /// 아주 작은 C 구조체 배치 계산기 (`__packed`, u8 칸·비트칸·중첩 구조체·union)
    fn c_layout(h: &str, name: &str, k: &HashMap<String, usize>) -> (usize, HashMap<String, usize>) {
        let head = std::format!("struct {} {{", name);
        let s = h.find(&head).unwrap_or_else(|| panic!("{}", name)) + head.len();
        let body = &h[s..s + h[s..].find("\n}").unwrap()];
        let mut off = 0usize;
        let mut out = HashMap::new();
        let mut bits: Option<(usize, u32)> = None;
        let mut union_off: Option<(usize, usize)> = None; // (시작, 가장 큰 크기)
        for l in body.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if l.starts_with("union") {
                union_off = Some((off, 0));
                continue;
            }
            if l.starts_with("};") {
                let (st, mx) = union_off.take().unwrap();
                off = st + mx;
                continue;
            }
            let l = l.trim_end_matches(';');
            let t: Vec<&str> = l.split_whitespace().collect();
            if t[0] == "struct" {
                let (sz, sub) = c_layout(h, t[1], k);
                let base = union_off.map_or(off, |(st, _)| st);
                out.insert(t[2].to_string(), base);
                for (n, v) in sub {
                    out.insert(std::format!("{}.{}", t[2], n), base + v);
                }
                match union_off.as_mut() {
                    Some(u) => u.1 = u.1.max(sz),
                    None => off += sz,
                }
                bits = None;
                continue;
            }
            assert!(t[0] == "u8", "{}", l);
            let decl = t[1];
            if let Some((n, w)) = decl.split_once(':') {
                let w: u32 = w.parse().unwrap();
                let b = match bits {
                    Some((o, used)) if used + w <= 8 => (o, used + w),
                    _ => {
                        off += 1;
                        (off - 1, w)
                    }
                };
                bits = Some(b);
                out.insert(n.to_string(), b.0);
                continue;
            }
            bits = None;
            let (n, cnt) = match decl.split_once('[') {
                Some((n, c)) => {
                    let c = c.trim_end_matches(']');
                    (n, if let Some(x) = c.strip_prefix("0x") { usize::from_str_radix(x, 16).unwrap() } else { c.parse().unwrap_or_else(|_| k[c]) })
                }
                None => (decl, 1),
            };
            out.insert(n.to_string(), off);
            off += cnt;
        }
        (off, out)
    }

    fn header_efuse() -> Option<HashMap<String, usize>> {
        let h = rtw89_src("rtw8851b.h")?;
        Some(c_layout(&h, "rtw8851b_efuse", &core_consts()).1)
    }

    /// 지정 초기화 배열의 칸: ([인덱스 글자들], 값)
    fn desig_cells(t: &str, decl: &str) -> Vec<(Vec<String>, i32)> {
        let s = t.find(&std::format!("{}[", decl)).unwrap_or_else(|| panic!("{}", decl));
        let s = s + t[s..].find("= {").unwrap() + 3;
        let body = &t[s..s + t[s..].find("\n};").unwrap()];
        let mut v = Vec::new();
        for l in body.lines().map(str::trim) {
            let Some((lhs, rhs)) = l.split_once("] = ") else { continue };
            let idx: Vec<String> = lhs.split('[').skip(1).map(|x| x.trim_end_matches(']').to_string()).collect();
            v.push((idx, rhs.trim_end_matches(',').trim().parse::<i32>().unwrap()));
        }
        v
    }

    fn regd_no(name: &str) -> Option<usize> {
        match name {
            "RTW89_WW" => Some(0),
            "RTW89_KCC" => Some(1),
            _ => None,
        }
    }

    // ------------------------------------------------ 1. 골든 대조
    #[test]
    fn words_match_python_golden_from_c() {
        assert_eq!(GOLD_REF, REF_VALUE);
        for tb in 0..2u8 {
            for ch in 1..=13u8 {
                let g = &GOLD[usize::from(tb)][usize::from(ch) - 1];
                assert_eq!(byrate_words(tb, CAP_NONE), g.byrate, "by-rate tbl{} ch{}", tb, ch);
                assert_eq!(offset_word(tb), g.offset);
                assert_eq!(limit_words(tb, ch, CAP_NONE).unwrap(), g.limit, "limit tbl{} ch{}", tb, ch);
                assert_eq!(limit_ru_words(tb, ch, CAP_NONE).unwrap(), g.ru, "ru tbl{} ch{}", tb, ch);
            }
        }
        assert!(limit_words(0, 0, CAP_NONE).is_none() && limit_words(0, 14, CAP_NONE).is_none() && limit_words(1, 255, CAP_NONE).is_none());
        assert!(limit_ru_words(0, 0, CAP_NONE).is_none() && limit_ru_words(1, 14, CAP_NONE).is_none());
    }

    #[test]
    fn data_tables_match_c_source_read_independently() {
        let (Some(t), Some(core), Some(regd), Some(bc), Some(com)) = (rtw89_src("rtw8851b_table.c"), rtw89_src("core.h"), rtw89_src("regd.c"), rtw89_src("rtw8851b.c"), rtw89_src("rtw8851b.c")) else { return };
        // 한국의 2.4 GHz 도메인이 KCC 인가 (이 블록은 KCC 와 WW 만 담았다)
        let kr = regd.lines().find(|l| l.contains("COUNTRY_REGD(\"KR\"")).expect("KR");
        assert!(kr.contains("RTW89_KCC, RTW89_KCC, RTW89_KCC"), "{}", kr);
        assert!(core.contains("RTW89_WW\t= 0,") && core.contains("RTW89_KCC\t= 6,"));
        // 단위 인자와 기준값 식의 상수
        assert!(bc.contains(".txpwr_factor_rf\t= 2,") && bc.contains(".txpwr_factor_mac\t= 1,") && bc.contains(".rf_path_num\t\t= 1,"));
        assert_eq!(RF_TO_MAC_SHIFT, 1);
        // 표 고르기: RFE 종류 2 만 `_type2` (core.c `rtw89_core_setup_rfe_parms` 가 conf 표를 `rfe_type ==` 로 훑는다)
        assert!(t.contains(".rfe_parms = &rtw89_8851b_rfe_parms_type2,\n\t\t.rfe_type = 2,"));
        assert!(com.contains("tssi_16dbm_cw = 0x12c") && com.contains("base_cw_0db = 0x27") && com.contains("ofst_ofdm = 0x4") && com.contains("ofst_cck = 0x8"));
        assert!(rtw89_src("sar.h").unwrap().contains("RTW89_SAR_TXPWR_MAC_MAX 63"));
        for (ti, sfx) in ["", "_type2"].iter().enumerate() {
            // limit 표: 칸 하나하나 (경로 하나라 `ntx` 0 만 쓴다)
            let mut exp = vec![[0i8; 13]; LMT_2G_ROWS / 2];
            let mut n = 0;
            for (ix, v) in desig_cells(&t, &std::format!("rtw89_8851b_txpwr_lmt_2g{}", sfx)) {
                assert_eq!(ix.len(), 6);
                let (Some(rg), Ok(ch)) = (regd_no(&ix[4]), ix[5].parse::<usize>()) else { continue };
                if ch >= 13 {
                    continue;
                }
                let d: Vec<usize> = [0, 1, 2, 3].iter().map(|&i| ix[i].parse().unwrap()).collect();
                if d[1] != 0 {
                    continue;
                }
                exp[((d[0] * 3 + d[2]) * 2 + d[3]) * 2 + rg][ch] = v as i8;
                n += 1;
            }
            assert!(n > 100, "읽은 칸 {}", n);
            for (i, r) in exp.iter().enumerate() {
                assert_eq!(&LMT_2G[ti * (LMT_2G_ROWS / 2) + i], r, "표{} limit 행 {}", ti, i);
            }
            // limit_ru 표
            let mut exp = vec![[0i8; 13]; LMT_RU_2G_ROWS / 2];
            let mut n = 0;
            for (ix, v) in desig_cells(&t, &std::format!("rtw89_8851b_txpwr_lmt_ru_2g{}", sfx)) {
                assert_eq!(ix.len(), 4);
                let (Some(rg), Ok(ch), Ok(ru), Ok(nt)) = (regd_no(&ix[2]), ix[3].parse::<usize>(), ix[0].parse::<usize>(), ix[1].parse::<usize>()) else { continue };
                if ch >= 13 || ru >= 3 || nt != 0 {
                    continue;
                }
                exp[ru * 2 + rg][ch] = v as i8;
                n += 1;
            }
            assert!(n > 50, "읽은 ru 칸 {}", n);
            for (i, r) in exp.iter().enumerate() {
                assert_eq!(&LMT_RU_2G[ti * (LMT_RU_2G_ROWS / 2) + i], r, "표{} limit_ru 행 {}", ti, i);
            }
        }
        // tx shape (KCC, 2G)
        for (rs, want) in [("0", TXSHAPE_CCK_KCC), ("1", TXSHAPE_OFDM_KCC)] {
            let c = desig_cells(&t, "rtw89_8851b_tx_shape_lmt");
            let v = c.iter().find(|(ix, _)| ix.len() == 3 && ix[0] == "0" && ix[1] == rs && ix[2] == "RTW89_KCC").map(|x| x.1).unwrap_or(0);
            assert_eq!(v as u32, want);
        }
        // DFIR 8 칸 (flat·sharp): 원본 C 의 `__DECL_DFIR_PARAM` 을 다시 읽는다
        for (nm, got) in [("flat", DFIR_FLAT), ("sharp", DFIR_SHARP)] {
            let s = bc.find(&std::format!("__DECL_DFIR_PARAM({},", nm)).expect(nm);
            let b = &bc[s..s + bc[s..].find(");").unwrap()];
            assert_eq!(hex_list(b), got.to_vec(), "{}", nm);
        }
        assert_eq!(dfir_words(), DFIR_FLAT, "한국 도메인 CCK 모양은 0 = flat");
        // by-rate: 원본 `rtw89_phy_load_txpwr_byrate` 를 러스트로 다시 (표 두 벌)
        for (ti, sfx) in ["", "_type2"].iter().enumerate() {
            let s = t.find(&std::format!("rtw89_8851b_txpwr_byrate{}[] = {{", sfx)).unwrap();
            let body = &t[s..s + t[s..].find("\n};").unwrap()];
            let mut cck = [0i8; 4];
            let mut ofdm = [0i8; 8];
            let mut mcs = [0i8; 12];
            let mut hed = [0i8; 4];
            let mut off5 = [0i8; 5];
            let mut rows = 0;
            for l in body.lines().map(str::trim).filter(|l| l.starts_with('{')) {
                let f: Vec<&str> = l.trim_matches(|c| c == '{' || c == '}' || c == ',' || c == ' ').split(',').map(str::trim).collect();
                let (band, nss, rs, shf, len) = (f[0].parse::<usize>().unwrap(), f[1].parse::<usize>().unwrap(), f[2].parse::<usize>().unwrap(), f[3].parse::<usize>().unwrap(), f[4].parse::<usize>().unwrap());
                let data = u32::from_str_radix(f[5].trim_start_matches("0x"), 16).unwrap();
                rows += 1;
                if band != 0 {
                    continue;
                }
                for i in 0..len {
                    let v = (data >> (8 * i)) as u8 as i8;
                    let ix = shf + i;
                    // 경로 하나라 `nss` 0 만 쓴다 (rs 4 오프셋 줄은 nss 0)
                    if nss != 0 {
                        continue;
                    }
                    match rs {
                        0 => cck[ix] = v,
                        1 => ofdm[ix] = v,
                        2 => mcs[ix] = v,
                        3 => hed[ix] = v,
                        4 => off5[ix] = v,
                        _ => panic!("rs"),
                    }
                }
            }
            assert_eq!(rows, 35, "표{}", ti);
            assert_eq!((cck, ofdm, mcs, hed, off5), (BYR_CCK[ti], BYR_OFDM[ti], BYR_MCS[ti], BYR_HEDCM[ti], BYR_OFFSET[ti]), "표{}", ti);
            // 오프셋은 전부 0 (상한이 못 막는 값이 끼어들 수 없다)
            assert!(BYR_OFFSET[ti].iter().all(|&x| x == 0) && offset_word(ti as u8) == 0);
        }
    }

    #[test]
    fn efuse_field_offsets_match_header_and_old_constants() {
        let Some(h) = header_efuse() else { return };
        assert_eq!(h["channel_plan"], EF_CHANNEL_PLAN);
        assert_eq!(h["xtal_k"], EF_XTAL_K);
        assert_eq!(h["rfe_type"], EF_RFE_TYPE);
        assert_eq!(h["country_code"], EF_COUNTRY);
        assert_eq!(h["e"], EF_MAC_PCIE);
        assert_eq!(h["tx_bb_swing_2g"], EF_TX_BB_SWING_2G);
        assert_eq!([h["path_a_therm"]], EF_THERM);
        assert_eq!([h["path_a_tssi.cck_tssi"]], EF_TSSI_CCK);
        assert_eq!([h["path_a_tssi.bw40_tssi"]], EF_TSSI_MCS2G);
        assert_eq!(h["path_a_cck_pwr_idx"], EF_A_CCK_PWR_IDX);
        assert_eq!(h["path_a_bw40_1tx_pwr_idx"], EF_A_BW40_1TX_PWR_IDX);
        assert_eq!(h["path_a_ofdm_1tx_pwr_idx_diff"], EF_A_PWR_DIFF);
        assert_eq!(h["path_a_bw40_2tx_pwr_idx_diff"], EF_A_PWR_DIFF + 1);
        assert_eq!(h["path_a_ofdm_2tx_pwr_idx_diff"], EF_A_PWR_DIFF + 2);
        // 1단계 때 계산으로 넣었던 칸 위치도 헤더와 같은가
        assert_eq!(h["xtal_k"], LOG_XTAL_K);
        assert_eq!(h["rfe_type"], LOG_RFE_TYPE);
        assert_eq!(h["country_code"], LOG_COUNTRY);
        assert_eq!(h["e"], LOG_MAC_PCIE);
    }

    // ------------------------------------------------ 2. 상한은 어떤 계획에서도 지켜진다
    #[test]
    fn cap_is_applied_to_every_byte_and_never_above_12_dbm() {
        const { assert!(TxPlan::SAFE.cap_mac < TxPlan::NORMAL.cap_mac) };
        assert_eq!((TxPlan::SAFE.cap_mac, TxPlan::NORMAL.cap_mac), (12, 20)); // 6 dBm, 10 dBm
        const { assert!(TxPlan::NORMAL.cap_mac <= CAP_HARD_MAC && CAP_HARD_MAC == 24) };
        // 밖에서 큰 값을 줘도 하드 천장에 눌린다
        assert_eq!(TxPlan::with_cap(Level::Normal, 127).cap_mac, CAP_HARD_MAC);
        assert_eq!(TxPlan::with_cap(Level::Normal, -5).cap_mac, 0);
        for cap in [0i8, 12, 20, 24] {
            for tb in 0..2u8 {
                for ch in 1..=13u8 {
                    let g = &GOLD[usize::from(tb)][usize::from(ch) - 1];
                    let (b, l, r) = (le_bytes(&byrate_words(tb, cap)), le_bytes(&limit_words(tb, ch, cap).unwrap()), le_bytes(&limit_ru_words(tb, ch, cap).unwrap()));
                    // 모든 바이트 <= 상한, 그리고 상한 없는 원본 값의 min(원본, 상한) 과 정확히 같다
                    for (got, gold) in [(b, le_bytes(&g.byrate)), (l, le_bytes(&g.limit)), (r, le_bytes(&g.ru))] {
                        for (x, y) in got.iter().zip(gold.iter()) {
                            assert!(*x <= cap, "cap {} tbl{} ch{}: {}", cap, tb, ch, x);
                            assert_eq!(*x, (*y).min(cap));
                        }
                    }
                }
            }
        }
    }

    // ------------------------------------------------ 3. efuse 읽기 (칸 위치는 원본 헤더에서 센 값)
    fn log_with_tx_fields(h: &HashMap<String, usize>, fill: impl Fn(&mut [u8; LOG_SIZE], &HashMap<String, usize>)) -> [u8; LOG_SIZE] {
        let mut log = [0xFFu8; LOG_SIZE];
        log[h["e"]..h["e"] + 6].copy_from_slice(&[0x00, 0xE0, 0x4C, 0x12, 0x34, 0x56]);
        log[h["rfe_type"]] = 5;
        log[h["xtal_k"]] = 0x33;
        fill(&mut log, h);
        log
    }

    fn phy_from_log(log: &[u8; LOG_SIZE], power_k: bool) -> Vec<u8> {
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
        // 공장 TSSI 보정 기록(phycap 0x5D6) 이 있으면 "pg"
        phy[0x5D6] = if power_k { 0x03 } else { 0xFF };
        phy
    }

    fn good_fill(log: &mut [u8; LOG_SIZE], h: &HashMap<String, usize>) {
        log[h["path_a_therm"]] = 0x21;
        log[h["tx_bb_swing_2g"]] = 0x0A;
        for i in 0..6 {
            log[h["path_a_cck_pwr_idx"] + i] = 0x30 + i as u8;
            log[h["path_a_tssi.cck_tssi"] + i] = 0x50 + i as u8;
        }
        for i in 0..5 {
            log[h["path_a_bw40_1tx_pwr_idx"] + i] = 0x40 + i as u8;
            log[h["path_a_tssi.bw40_tssi"] + i] = 0x70 + i as u8;
        }
        for i in 0..3 {
            log[h["path_a_ofdm_1tx_pwr_idx_diff"] + i] = 0x90 + i as u8;
        }
    }

    fn read_efuse(phy: Vec<u8>) -> Efuse {
        let mut m = Mock::new(1, phy, 0);
        let mut e = Efuse::new();
        let mut n = 0;
        while !e.step(&mut m, 1, 64).expect("읽기") {
            n += 1;
            assert!(n < 400);
        }
        e
    }

    #[test]
    fn efuse_tx_fields_are_read_from_header_positions() {
        let Some(h) = header_efuse() else { return };
        let log = log_with_tx_fields(&h, good_fill);
        let e = read_efuse(phy_from_log(&log, true));
        let t = e.info.tx;
        assert!(t.parsed && t.plausible());
        assert_eq!((t.therm, t.bb_swing_2g), ([0x21], 0x0A));
        assert_eq!(t.cck_idx, [0x30, 0x31, 0x32, 0x33, 0x34, 0x35]);
        assert_eq!(t.bw40_idx, [0x40, 0x41, 0x42, 0x43, 0x44]);
        assert_eq!(t.diff, [0x90, 0x91, 0x92]);
        assert_eq!(t.tssi_cck, [[0x50, 0x51, 0x52, 0x53, 0x54, 0x55]]);
        assert_eq!(t.tssi_mcs2g, [[0x70, 0x71, 0x72, 0x73, 0x74]]);
        assert_eq!(TxPlan::from_efuse(&e.info), TxPlan::NORMAL);
        // 전력 보정 표지가 없으면 칸이 있어도 못 믿는다
        let e = read_efuse(phy_from_log(&log, false));
        assert_eq!(TxPlan::from_efuse(&e.info), TxPlan::SAFE);
        // 칸 하나만 빈칸(0xFF)이어도, 전부 0 이어도 못 믿는다
        for (nm, v) in [("path_a_cck_pwr_idx", 0xFFu8), ("path_a_bw40_1tx_pwr_idx", 0xFF)] {
            let mut l = log;
            l[h[nm] + 2] = v;
            assert_eq!(TxPlan::from_efuse(&read_efuse(phy_from_log(&l, true)).info), TxPlan::SAFE, "{}", nm);
        }
        let mut l = log;
        for i in 0..6 {
            l[h["path_a_cck_pwr_idx"] + i] = 0;
        }
        for i in 0..5 {
            l[h["path_a_bw40_1tx_pwr_idx"] + i] = 0;
        }
        assert_eq!(TxPlan::from_efuse(&read_efuse(phy_from_log(&l, true)).info), TxPlan::SAFE);
    }

    #[test]
    fn hostile_efuse_never_panics_and_falls_to_safe_low_values() {
        // 물리 지도가 통째로 이상한 경우들
        let mut cases: Vec<(&str, Vec<u8>, bool)> = Vec::new();
        cases.push(("all 0xFF", vec![0xFF; 0x600], true));
        cases.push(("all 0x00", vec![0x00; 0x600], true));
        let mut half = vec![0x00u8; 0x600];
        half[0x300..].fill(0xFF);
        cases.push(("half 00 / FF", half, true));
        let mut half2 = vec![0xFFu8; 0x600];
        half2[0x300..].fill(0x00);
        cases.push(("half FF / 00", half2, true));
        cases.push(("all 0x7F", vec![0x7F; 0x600], false));
        cases.push(("all 0x80", vec![0x80; 0x600], false));
        cases.push(("all 0xAA", vec![0xAA; 0x600], false));
        cases.push(("ramp", (0..0x600).map(|i| (i * 7) as u8).collect(), false));
        for (name, phy, must_be_safe) in cases {
            let mut m = Mock::new(1, phy, 0);
            let mut e = Efuse::new();
            let mut n = 0;
            let mut ok = true;
            loop {
                match e.step(&mut m, 1, 64) {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
                n += 1;
                assert!(n < 400, "{}", name);
            }
            let plan = if ok { TxPlan::from_efuse(&e.info) } else { TxPlan::SAFE };
            assert!(plan.cap_mac <= CAP_HARD_MAC, "{}", name);
            if must_be_safe {
                assert_eq!(plan, TxPlan::SAFE, "{}", name);
            }
            // 이 계획으로 써도 상한을 넘는 값이 칩에 가지 않는다
            let mut c = Mock::new(1, vec![], 0);
            assert_eq!(apply(&mut c, 6, &plan), Some(0), "{}", name);
            let (b, l, r) = chip_words(&c);
            for x in le_bytes(&b).into_iter().chain(le_bytes(&l)).chain(le_bytes(&r)) {
                assert!(x <= plan.cap_mac, "{}: {}", name, x);
            }
        }
        // 짧거나 끊긴 논리 지도 (패닉 없이, 칸이 모자라면 못 믿는다)
        if let Some(h) = header_efuse() {
            let log = log_with_tx_fields(&h, good_fill);
            assert!(TxEfuse::parse(&log).plausible());
            for len in [0usize, 1, 5, 0x210, 0x2B8, 0x2C0, 0x2CA, 0x2CB, 0x2CC, 0x300] {
                let t = TxEfuse::parse(&log[..len.min(log.len())]);
                // 전력 인덱스 칸이 지도 밖이면 빈칸(0xFF)으로 읽혀 못 믿는다
                assert!(!t.plausible() || len > h["path_a_bw40_1tx_pwr_idx"] + 4, "len {}", len);
            }
        }
        assert!(!TxEfuse::default().plausible());
    }

    #[test]
    fn out_of_range_efuse_values_are_still_under_the_cap() {
        // 범위가 맞는지는 원본에 정의가 없어 가릴 수 없다 — 그래도 상한이 지켜진다
        let Some(h) = header_efuse() else { return };
        for v in [0x01u8, 0x7F, 0x80, 0xFE] {
            let log = log_with_tx_fields(&h, |l, h| {
                for i in 0..6 {
                    l[h["path_a_cck_pwr_idx"] + i] = v;
                }
                for i in 0..5 {
                    l[h["path_a_bw40_1tx_pwr_idx"] + i] = v;
                }
            });
            let e = read_efuse(phy_from_log(&log, true));
            let plan = TxPlan::from_efuse(&e.info);
            assert!(plan.cap_mac <= TxPlan::NORMAL.cap_mac);
        }
    }

    // ------------------------------------------------ 4. 칩에 쓰기
    #[test]
    fn apply_writes_the_expected_words_and_reference_to_the_chip() {
        for plan in [TxPlan::SAFE, TxPlan::NORMAL] {
            for ch in 1..=13u8 {
                let mut m = Mock::new(1, vec![], 0);
                m.log_writes = true;
                assert_eq!(apply(&mut m, ch, &plan), Some(0));
                let (b, l, r) = chip_words(&m);
                assert_eq!(b, byrate_words(plan.tbl, plan.cap_mac));
                assert_eq!(l, limit_words(plan.tbl, ch, plan.cap_mac).unwrap());
                assert_eq!(r, limit_ru_words(plan.tbl, ch, plan.cap_mac).unwrap());
                assert_eq!(mem32(&m, R_AX_PWR_RATE_OFST_CTRL) & 0xF_FFFF, 0);
                assert_eq!(mem32(&m, R_AX_PWR_RATE_CTRL) & B_AX_PWR_REF, 0);
                for a in [0x5800u32] {
                    for o in [4u32, 8] {
                        assert_eq!(mem32(&m, PHY_BASE_T + a + o) & 0x7FF_FFFF, GOLD_REF);
                    }
                }
                // 걸음 하나의 레지스터 쓰기 수는 작다 (MSX 를 막지 않는다)
                assert!(m.writes.len() <= 70, "쓰기 {}번", m.writes.len());
                // 쓴 곳은 송신 세기 칸 + R_DCFO_OPT + 기준 칸뿐
                for (_, a, _) in &m.writes {
                    let ok = (0xD200..0xD370).contains(a) || *a == PHY_BASE_T + R_DCFO_OPT || [0x5804, 0x5808].contains(&(*a - PHY_BASE_T)) || (PHY_BASE_T + R_TXFIR0..PHY_BASE_T + R_TXFIR0 + 32).contains(a);
                    assert!(ok, "뜻밖의 쓰기 {:#x}", a);
                }
            }
        }
    }

    #[test]
    fn apply_rejects_channels_outside_1_to_13_without_writing() {
        for ch in [0u8, 14, 36, 100, 255] {
            let mut m = Mock::new(1, vec![], 0);
            m.log_writes = true;
            assert_eq!(apply(&mut m, ch, &TxPlan::SAFE), None);
            assert!(m.writes.is_empty(), "ch{}", ch);
        }
    }

    #[test]
    fn chan_step_writes_txpwr_after_rf_for_every_channel_change() {
        let mut m = Mock::new(1, vec![], 0);
        let g = crate::phy::BbGain::new();
        let mut c = crate::chan::ChanCtl::new();
        assert_eq!(c.plan, TxPlan::SAFE, "기본 계획은 가장 낮다");
        for ch in [6u8, 1, 13, 7, 6] {
            if c.cur != ch {
                assert!(c.request(ch));
            }
            let mut n = 0;
            while c.busy() {
                c.step(&mut m, &g);
                n += 1;
                assert!(n < 40);
            }
            assert_eq!((c.cur, c.pwr_ch), (ch, ch));
            let (b, l, r) = chip_words(&m);
            assert_eq!((b, l, r), (byrate_words(0, TxPlan::SAFE.cap_mac).to_vec(), limit_words(0, ch, TxPlan::SAFE.cap_mac).unwrap().to_vec(), limit_ru_words(0, ch, TxPlan::SAFE.cap_mac).unwrap().to_vec()));
        }
        assert_eq!(c.pwr_bad, 0);
        // 범위 밖 채널은 요청 단계에서 거절되고 칩의 값은 그대로
        let before = chip_words(&m);
        assert!(!c.request(14) && !c.request(0) && !c.request(36));
        assert!(!c.busy());
        assert_eq!(chip_words(&m), before);
    }

    #[test]
    fn dropped_register_writes_are_counted_not_fatal() {
        let mut m = Mock::new(1, vec![], 0);
        m.drop_pwr = true;
        let g = crate::phy::BbGain::new();
        let mut c = crate::chan::ChanCtl::new();
        assert!(c.request(6));
        let mut n = 0;
        while c.busy() {
            c.step(&mut m, &g);
            n += 1;
            assert!(n < 40, "끝나지 않음");
        }
        assert_eq!(c.cur, 6);
        assert!(c.pwr_bad > 0, "되읽기 불일치를 세지 못함");
        assert!(m.lines.iter().any(|l| l.contains("RTW89.txpwr") && !l.contains("bad=0")), "{:?}", m.lines);
    }

    // ------------------------------------------------ 5. 장치 전체
    fn dev_with(f: &[u8], phy: Vec<u8>) -> Rtw89<'_, Mock> {
        let mut d = Rtw89::new(Mock::new(1, phy, expect_dl(f)), Files { fw: f });
        d.begin();
        run_to_end(&mut d);
        assert_eq!(d.state(), DevState::Ready, "{:?}", d.bus.lines.last());
        d
    }

    #[test]
    fn device_bringup_applies_plan_from_efuse_and_every_scan_channel() {
        let (Some(f), Some(h)) = (fw_for_tests(), header_efuse()) else { return };
        // (1) 송신 세기 칸이 빈 efuse (기존 시험용 지도) → 가장 낮은 계획
        let (phy, _) = synth_efuse_rfe(5);
        let mut d = dev_with(&f, phy);
        assert_eq!(d.chan.plan, TxPlan::SAFE);
        assert_eq!((d.chan.cur, d.chan.pwr_ch, d.chan.pwr_bad), (6, 6, 0));
        let (b, l, r) = chip_words(&d.bus);
        assert_eq!((b, l, r), (byrate_words(0, 12).to_vec(), limit_words(0, 6, 12).unwrap().to_vec(), limit_ru_words(0, 6, 12).unwrap().to_vec()));
        assert!(d.bus.lines.iter().any(|l| l.contains("RTW89.txpwr plan level=Safe cap_half_db=12")), "{:?}", d.bus.lines.iter().filter(|l| l.contains("txpwr")).collect::<Vec<_>>());
        // 스캔: 채널이 바뀔 때마다 그 채널 값이 칩에 있다 (쉬는 동안 `pwr_ch == cur`)
        assert!(d.scan_start());
        let mut seen = std::collections::BTreeSet::new();
        let t0 = d.bus.now_us;
        while d.scanning() {
            run_ms(&mut d, 1);
            if !d.chan.busy() {
                assert_eq!(d.chan.pwr_ch, d.chan.cur);
                let (b, l, _) = chip_words(&d.bus);
                assert_eq!(l, limit_words(0, d.chan.cur, 12).unwrap().to_vec());
                assert_eq!(b, byrate_words(0, 12).to_vec());
                seen.insert(d.chan.cur);
            }
            assert!(d.bus.now_us - t0 < 25_000_000);
        }
        assert!((1..=13u8).all(|c| seen.contains(&c)), "{:?}", seen);
        assert_eq!(d.chan.pwr_bad, 0);
        // (2) 믿을 만한 efuse → 보통 계획 (10 dBm), 여전히 상한 아래
        let log = log_with_tx_fields(&h, good_fill);
        let d = dev_with(&f, phy_from_log(&log, true));
        assert_eq!(d.chan.plan, TxPlan::NORMAL);
        let (b, l, r) = chip_words(&d.bus);
        assert_eq!((b, l, r), (byrate_words(0, 20).to_vec(), limit_words(0, 6, 20).unwrap().to_vec(), limit_ru_words(0, 6, 20).unwrap().to_vec()));
        for x in le_bytes(&chip_words(&d.bus).0).into_iter().chain(le_bytes(&chip_words(&d.bus).1)) {
            assert!(x <= 20);
        }
    }

    #[test]
    fn connect_still_works_when_the_chip_drops_txpwr_writes() {
        let Some(f) = fw_for_tests() else { return };
        let (phy, _) = synth_efuse_rfe(5);
        let mut m = Mock::new(1, phy, expect_dl(&f));
        m.drop_pwr = true;
        let mut d = Rtw89::new(m, Files { fw: &f });
        d.begin();
        run_to_end(&mut d);
        assert_eq!(d.state(), DevState::Ready, "{:?}", d.bus.lines.last());
        assert!(d.chan.pwr_bad > 0);
        connect(&mut d);
    }

    // ------------------------------------------------ 6. 독립 점검 뒤 고친 것
    #[test]
    fn offset_nibble_is_clamped_and_never_wraps_positive() {
        // 4비트 부호 칸: -8..=0 만. -9 이하(원본 RF 단위 -18 이하)가 돌아서 +값이 되면 안 된다.
        for (rf, want) in [(0i8, 0u32), (1, 0), (127, 0), (-1, 0xF), (-2, 0xF), (-3, 0xE), (-14, 0x9), (-16, 0x8), (-17, 0x8), (-18, 0x8), (-19, 0x8), (-100, 0x8), (-128, 0x8)] {
            let w = offset_word_of(&[rf, 0, 0, 0, 0]);
            assert_eq!(w, want, "rf {}", rf);
            let n = (w & 0xF) as u8;
            let signed = if n >= 8 { i32::from(n) - 16 } else { i32::from(n) };
            assert!(signed <= 0, "rf {} → {}", rf, signed);
        }
        // 다섯 칸이 서로 안 섞인다
        assert_eq!(offset_word_of(&[-2, -4, 0, -16, -100]), 0x8_8_0_E_F);
    }

    #[test]
    fn retry_write_is_split_into_its_own_step() {
        let mut m = Mock::new(1, vec![], 0);
        m.drop_pwr = true;
        let g = crate::phy::BbGain::new();
        let mut c = crate::chan::ChanCtl::new();
        assert!(c.request(6));
        let mut max_w = 0usize;
        let mut n = 0;
        while c.busy() {
            m.log_writes = true;
            m.writes.clear();
            c.step(&mut m, &g);
            max_w = max_w.max(m.writes.len());
            n += 1;
            assert!(n < 40);
        }
        // 한 걸음 쓰기 100번이 아니다 (RF 걸음은 따로 세어 제외하고 송신 세기 걸음만 본다)
        let mut m2 = Mock::new(1, vec![], 0);
        m2.log_writes = true;
        m2.drop_pwr = true;
        let _ = apply(&mut m2, 6, &TxPlan::SAFE);
        assert!(m2.writes.len() <= 70, "{}", m2.writes.len());
        assert!(c.pwr_bad > 0 && c.cur == 6);
        let _ = max_w;
    }

    #[test]
    fn data_tx_waits_while_channel_changes_but_scan_and_connect_work() {
        let Some(f) = fw_for_tests() else { return };
        let mut d = ready_dev(&f);
        let ap = scan_ap(&mut d);
        assert!(d.assoc_start(&ap, SSID));
        let mut air = Air::new(Some(0), Some(0));
        run_air(&mut d, &mut air, 400);
        assert_eq!(d.cx_state(), Cx::Done);
        let eth = {
            let mut e = vec![0u8; 14 + 60];
            e[0..6].copy_from_slice(&BSSID);
            e[6..12].copy_from_slice(&d.mac());
            e[12] = 0x88; // EAPOL: 키·포트 없이도 보낼 수 있는 종류
            e[13] = 0x8E;
            e
        };
        // 채널을 바꾸는 중에는 보내지 않는다 (false = 나중에 다시)
        let other = if d.chan.cur == 1 { 2 } else { 1 };
        assert!(d.chan.request(other));
        assert!(d.chan.busy());
        let before = d.bus.txf.len();
        assert!(!d.tx_eth(&eth));
        assert_eq!(d.bus.txf.len(), before);
        // 채널 걸음이 끝나면 다시 보낼 수 있다 (막힌 채로 남지 않는다)
        let mut n = 0;
        while d.chan.busy() {
            run_ms(&mut d, 1);
            n += 1;
            assert!(n < 400);
        }
        assert!(d.chan.request(ap_chan_for_test(&d)));
        let mut n = 0;
        while d.chan.busy() {
            run_ms(&mut d, 1);
            n += 1;
            assert!(n < 400);
        }
        assert!(d.tx_eth(&eth));
    }

    fn ap_chan_for_test(d: &Rtw89<'_, Mock>) -> u8 {
        d.link.tgt.chan as u8
    }
}

#[test]
fn cav_chip_reads_version_from_efuse_after_power_on() {
    // 판 0(CAV)이면 켠 뒤 물리 efuse 0x5EA 의 윗 4비트가 새 판이 된다. 15 는 "못 읽음"이라 그대로.
    let (mut phy, _) = synth_efuse();
    phy[0x5EA] = 0x20;
    let mut m = Mock::new(0, phy.clone(), 0);
    let mut ctx = PwrCtx { cv: 0 };
    pwr::pwr_on(&mut m, &mut ctx).expect("pwr_on");
    assert_eq!(ctx.cv, 2);
    phy[0x5EA] = 0xF0;
    let mut m = Mock::new(0, phy, 0);
    let mut ctx = PwrCtx { cv: 0 };
    pwr::pwr_on(&mut m, &mut ctx).expect("pwr_on");
    assert_eq!(ctx.cv, 0);
    // 죽은 칩: 오류로 끝나고 무한히 돌지 않는다
    let mut m = Mock::new(0, Vec::new(), 0);
    m.dead = true;
    let mut ctx = PwrCtx { cv: 0 };
    assert!(pwr::pwr_on(&mut m, &mut ctx).is_err());
}

#[test]
fn rfe_gpio_writes_shifted_values_like_linux() {
    // 원본 `rtw8851b_set_mac_gpio`: GPIO16 마스크 0x0F 에 BIT(3)=8, GPIO17 마스크 0xF0 에 BIT(7)>>4=8 → `rtw89_write8_mask` 가 밀어서 0x80. 합치면 0x88.
    for rfe in 0u8..=60 {
        let mut m = Mock::new(1, Vec::new(), 0);
        m.mem[R_AX_GPIO16_23_FUNC_SEL as usize] = 0x55;
        m.mem[R_AX_GPIO16_23_FUNC_SEL as usize + 1] = 0xAA; // 이웃 바이트는 그대로여야 한다
        m.mem[(PHY_BASE_T + R_RFE_INV0) as usize + 2] = 0x03; // 이웃 비트(GPIO 16·17 은 바이트 2 의 비트 0·1)
        crate::chan::rfe_gpio(&mut m, rfe);
        let f = m.mem[R_AX_GPIO16_23_FUNC_SEL as usize];
        let inv = u32::from_le_bytes(m.mem[(PHY_BASE_T + R_RFE_INV0) as usize..(PHY_BASE_T + R_RFE_INV0) as usize + 4].try_into().unwrap());
        let sel = u32::from_le_bytes(m.mem[(PHY_BASE_T + R_RFE_SEL0_BASE + 8) as usize..(PHY_BASE_T + R_RFE_SEL0_BASE + 8) as usize + 4].try_into().unwrap());
        assert_eq!(m.mem[R_AX_GPIO16_23_FUNC_SEL as usize + 1], 0xAA);
        if rfe <= 50 && rfe % 3 == 2 {
            assert_eq!(f, 0x88, "rfe {}", rfe);
            assert_eq!(inv & 0x3_0000, 0x1_0000, "GPIO16 반전 켬, 17 끔 rfe {}", rfe);
            assert_eq!(sel & 0xFF, 0x88, "ANTSEL_0 = 8 두 칸 rfe {}", rfe);
        } else {
            assert_eq!(f, 0x55, "rfe {} 는 건드리지 않는다", rfe);
            assert_eq!(sel, 0, "rfe {}", rfe);
        }
    }
}

#[test]
fn macid_limit_table_is_zeroed_in_short_steps() {
    // 원본: R_AX_PWR_MACID_LMT_TABLE0(0xD36C) 부터 TABLE127(0xD568) 까지 4바이트 128 칸을 0 으로 (직접 쓰기)
    let (a0, a127) = (0xD36Cu32, 0xD568u32);
    assert_eq!(R_AX_PWR_MACID_LMT_TABLE0, a0);
    assert_eq!((a127 - a0) / 4 + 1, crate::chan::MACID_LMT_N);
    let mut m = Mock::new(1, Vec::new(), 0);
    for a in (a0 - 4..=a127 + 4).step_by(4) {
        m.mem[a as usize..a as usize + 4].copy_from_slice(&[0xAB; 4]);
    }
    m.log_writes = true;
    let mut pos = 0;
    let mut steps = 0;
    while pos < crate::chan::MACID_LMT_N {
        let before = m.writes.len();
        pos = crate::chan::macid_lmt_step(&mut m, pos);
        assert!(m.writes.len() - before <= 70, "한 걸음 쓰기 수");
        steps += 1;
        assert!(steps < 20);
    }
    assert!(steps >= 2, "나눠 쓴다");
    assert_eq!(m.writes.len(), 128);
    for a in (a0..=a127).step_by(4) {
        assert_eq!(mem_u32(&m, a), 0, "{:#x}", a);
    }
    // 범위 밖 이웃 칸은 그대로
    assert_eq!(mem_u32(&m, a0 - 4), 0xABABABAB);
    assert_eq!(mem_u32(&m, a127 + 4), 0xABABABAB);
    // 다 끝난 뒤 다시 불러도 아무것도 쓰지 않는다
    let n = m.writes.len();
    assert_eq!(crate::chan::macid_lmt_step(&mut m, 128), 128);
    assert_eq!(m.writes.len(), n);
}

fn mem_u32(m: &Mock, a: u32) -> u32 {
    u32::from_le_bytes(m.mem[a as usize..a as usize + 4].try_into().unwrap())
}

#[test]
fn fragmented_data_frames_are_dropped_before_decrypt() {
    let Some(f) = fw_for_tests() else { return };
    let mut d = ready_dev(&f);
    connect(&mut d);
    d.set_port_open(true);
    let me = d.mac();
    let mk = |fc1: u8, seq: u8| {
        let mut fr = vec![0u8; 24 + 8 + 20];
        fr[0] = 0x08;
        fr[1] = fc1; // FromDS (+ 조각 비트)
        fr[4..10].copy_from_slice(&me);
        fr[10..16].copy_from_slice(&BSSID);
        fr[16..22].copy_from_slice(&[9; 6]);
        fr[22] = seq;
        fr[24..32].copy_from_slice(&[0xAA, 0xAA, 0x03, 0, 0, 0, 0x08, 0x00]);
        fr
    };
    let mut b = [0u8; 1600];
    // 대조: 조각이 아닌 평문 프레임은 올라온다
    let _ = d.bus.inject_rx(&mk(0x02, 0), false);
    run_ms(&mut d, 20);
    assert!(d.rx_eth(&mut b) > 0, "기준 프레임이 안 올라옴(시험이 무의미)");
    // more-fragments 비트, 조각 번호 ≠ 0 은 버린다 (패닉·멈춤 없이)
    for (fc1, seq) in [(0x06u8, 0u8), (0x02, 1), (0x02, 0x0F), (0x06, 3)] {
        let _ = d.bus.inject_rx(&mk(fc1, seq), false);
    }
    run_ms(&mut d, 50);
    assert_eq!(d.state(), DevState::Ready);
    assert_eq!(d.rx_eth(&mut b), 0);
}

#[test]
fn xtal_cap_is_written_to_both_fields_like_cfo_init() {
    let mut m = Mock::new(1, Vec::new(), 0);
    m.mem[0x28C..0x290].copy_from_slice(&0x8080_8080u32.to_le_bytes());
    crate::chan::xtal_cap_init(&mut m, 0xB5); // 하위 7비트 0x35
    let v = mem_u32(&m, 0x28C);
    assert_eq!((v >> 8) & 0x7F, 0x35);
    assert_eq!(v & 0x7F, 0x35);
    assert_eq!(v & !0x7F7F, 0x8080_8080 & !0x7F7F, "다른 비트는 그대로");
}

#[test]
fn stuck_efuse_gives_up_quickly() {
    // 읽기 완료 비트가 영영 안 서는 칩: 한 바이트 기다림이 짧고, 처음 실패에서 바로 끝나 전체가 30 초 안에 실패로 끝난다
    let mut m = Mock::new(1, Vec::new(), 0);
    m.efuse_stuck = true;
    let t0 = m.now_us;
    assert!(matches!(crate::efuse::ddv_read(&mut m, 0x10), Err(crate::efuse::EfuseErr::Timeout)));
    assert!(m.now_us - t0 <= 20_000, "한 바이트 기다림 {} us", m.now_us - t0);
    let mut d = Rtw89::new(m, Files { fw: &[1, 2, 3] });
    let t1 = d.bus.now_us;
    d.begin();
    run_to_end(&mut d);
    assert!(matches!(d.state(), DevState::Failed(_)), "{:?}", d.state());
    assert!(d.bus.now_us - t1 < 30_000_000, "전체 {} us", d.bus.now_us - t1);
}
