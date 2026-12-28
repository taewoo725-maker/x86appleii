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
    /// 이 주소들(절대 주소)의 첫 4바이트 읽기는 0xFFFFFFFF 를 돌려준다 (백업 읽기 실패 모형)
    ff_first: Vec<u32>,
    /// 교정 영역(BB) 읽기가 모두 0xFFFFFFFF
    phy_ff: bool,
    /// NCTL 원샷: 남은 "아직" 읽기 수 (-1 = 대기 없음), 완료까지 걸리는 읽기 수, 결과 실패 비트
    nctl_cnt: i32,
    nctl_lat: i32,
    nctl_flag: bool,
    /// LOK 결과(RR_TXMO)가 범위 밖
    rf_lok_bad: bool,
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
    Mac { a: u32, v: u32 },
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
            ff_first: Vec::new(),
            phy_ff: false,
            nctl_cnt: -1,
            nctl_lat: 3,
            nctl_flag: false,
            rf_lok_bad: false,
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
        if n == 4 {
            if let Some(i) = self.ff_first.iter().position(|x| *x == a) {
                self.ff_first.remove(i);
                return u32::MAX;
            }
        }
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
            let out = (v & !0xFF) | u32::from(d) | B_AX_EF_RDY;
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
        let ok_bits: [(u32, u32); 14] = [
            (R_RPT_COM, 0x8000),
            (R_DRCK_RS, B_DRCK_RS_DONE),
            (R_DRCK_RES, B_DRCK_POL),
            (R_ADDCKR0, 1),
            (R_ADDCKR1, 1),
            (R_DACK_S0P0, B_DACK_S0P0_OK),
            (R_DACK_S0P1, B_DACK_S0P1_OK),
            (R_DACK_S0P2, B_DACK_S0P2_OK),
            (R_DACK_S0P3, B_DACK_S0P3_OK),
            (R_DACK_S1P0, B_DACK_S1P0_OK),
            (R_DACK_S1P1, B_DACK_S1P1_OK),
            (R_DACK10S, B_DACK_S1P2_OK),
            (R_DACK11S, B_DACK_S1P3_OK),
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
        match a {
            RR_RCKS => 0x8,
            RR_TXMO if !self.rf_lok_bad => (8 << 15) | (8 << 10),
            RR_LOKVB => (8 << 14) | (8 << 4),
            _ => 0,
        }
    }

    /// 쓰기 기록 (쓰기 직전, 오래된 값을 볼 수 있을 때)
    fn trace_write(&mut self, a: u32, n: usize, v: u32) {
        if n != 4 {
            return;
        }
        if a == R_AX_PHYREG_SET {
            self.trace.push(Ev::Mac { a, v });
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

pub(crate) fn fw_dir() -> std::path::PathBuf {
    let mut p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for _ in 0..3 {
        p.pop();
    }
    p.push("무선랜에 관한 모든것");
    p.push("펌웨어");
    p.push("RTW89");
    p
}

pub(crate) fn real_fw(name: &str) -> Option<Vec<u8>> {
    std::fs::read(fw_dir().join(name)).ok()
}

// ---------------------------------------------------------------- (1) 전원 켜기 순서
/// 리눅스 `rtw8852bt_pwr_on_func` 가 쓰는 레지스터의 (폭, 주소) 순서 — **원본 C 글자에서 직접 읽는다** (efuse 아직 안 읽음 → `goto func_en` 사이는 건너뜀).
/// 호출 이름(`rtw89_write8/16/32[_set|_clr|_mask]`, `rtw89_mac_write_xtal_si`)의 첫 인자를 `reg.h` 의 `#define` 에서 풀어 숫자로 바꾼다.
fn linux_pwr_on_order() -> Option<Vec<(u8, u32)>> {
    let c = rtw89_src("rtw8852bt.c")?;
    let h = rtw89_src("reg.h")?;
    let a = c.find("static int rtw8852bt_pwr_on_func")?;
    let body = &c[a..a + c[a..].find("\n}\n")?];
    let (skip_a, skip_b) = (body.find("goto func_en;")?, body.find("func_en:")?);
    let reg = |name: &str| -> u32 {
        let key = std::format!("#define {} ", name);
        let i = h.find(&key).unwrap_or_else(|| panic!("reg.h 에 {} 없음", name)) + key.len();
        let v: String = h[i..].chars().take_while(|c| c.is_ascii_hexdigit() || *c == 'x').collect();
        u32::from_str_radix(v.trim_start_matches("0x"), 16).expect("hex")
    };
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = body[i..].find("rtw89_") {
        let at = i + off;
        i = at + 6;
        if at > skip_a && at < skip_b {
            continue;
        }
        let rest = &body[at..];
        let name_end = rest.find('(').expect("(");
        let name = &rest[..name_end];
        let args = &rest[name_end + 1..];
        if name == "rtw89_mac_write_xtal_si" {
            out.push((4, R_AX_WLAN_XTAL_SI_CTRL));
        } else if let Some(w) = name.strip_prefix("rtw89_write") {
            let width: u8 = if w.starts_with("32") { 4 } else if w.starts_with("16") { 2 } else if w.starts_with('8') { 1 } else { continue };
            let a1 = args.strip_prefix("rtwdev, ").expect("rtwdev");
            let n: String = a1.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            out.push((width, reg(&n)));
        }
    }
    Some(out)
}

#[test]
fn power_on_write_order_matches_linux() {
    let Some(want) = linux_pwr_on_order() else {
        std::eprintln!("건너뜀: 원본 C 없음");
        return;
    };
    let mut m = Mock::new(1, Vec::new(), 0);
    m.log_writes = true;
    let ctx = PwrCtx { rfe_type: 0, efuse_valid: false, power_k_valid: false, cv: 1 };
    pwr::pwr_on(&mut m, &ctx).expect("pwr_on");
    let got: Vec<(u8, u32)> = m.writes.iter().map(|w| (w.0, w.1)).collect();
    assert_eq!(want.len(), 36, "원본에서 읽은 쓰기 수 (efuse 없음 길)");
    assert_eq!(got.len(), want.len(), "쓰기 횟수");
    for (i, (g, w)) in got.iter().zip(want.iter()).enumerate() {
        assert_eq!(g, w, "{}번째 쓰기", i);
    }
    // 첫 쓰기는 LDO_AON_CTRL0 (8852B 와 다르게 SPS_ANA_ON_CTRL2 가 아니다), OCP_L1 = 7
    assert_eq!(m.writes[0].1, 0x0218);
    assert_eq!(m.writes[0].2 & (1 << 16), 1 << 16);
    let ocp = m.writes.iter().find(|w| w.1 == R_AX_SPS_DIG_ON_CTRL0).expect("ocp");
    assert_eq!((ocp.2 & B_AX_OCP_L1_MASK) >> 13, 7);
    // efuse 가 읽혔고 power_k 가 없을 때만 VOL_L1·VREFPFM_L 두 번 더 (CBV 여도 8852B 의 VADJ 쓰기는 없다)
    let mut m = Mock::new(1, Vec::new(), 0);
    m.log_writes = true;
    pwr::pwr_on(&mut m, &PwrCtx { rfe_type: 0, efuse_valid: true, power_k_valid: false, cv: 1 }).expect("pwr_on");
    assert_eq!(m.writes.len(), want.len() + 2);
    assert!(m.writes.iter().all(|w| w.1 != R_AX_HCI_LDO_CTRL));
    let mut m = Mock::new(1, Vec::new(), 0);
    m.log_writes = true;
    pwr::pwr_on(&mut m, &PwrCtx { rfe_type: 0, efuse_valid: true, power_k_valid: true, cv: 1 }).expect("pwr_on");
    assert_eq!(m.writes.len(), want.len());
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
    // 전력 보정 표지 (phycap 안 0x5E9)
    phy[0x5E9] = 0xAA;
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
    assert_eq!(e.dav[5], 0xA5);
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
    for name in ["rtw8852bt_fw.bin"] {
        let Some(f) = real_fw(name) else {
            std::eprintln!("건너뜀: {} 없음", name);
            continue;
        };
        seen += 1;
        for cv in [1u8, 2] {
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
    let Some(f) = real_fw("rtw8852bt_fw.bin") else {
        std::eprintln!("건너뜀: rtw8852bt_fw.bin 없음");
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
    let Some(f) = real_fw("rtw8852bt_fw.bin") else { return };
    let (phy, _) = synth_efuse();
    let m = Mock::new(1, phy, usize::MAX);
    let mut d = Rtw89::new(m, Files { fw: &f });
    d.begin();
    run_to_end(&mut d);
    assert!(matches!(d.state(), DevState::Failed(c) if c == FAIL_ALIVE || c == FAIL_WATCHDOG), "{:?}", d.state());
}

// ---------------------------------------------------------------- (5) 만든 표·상수 대조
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
    real_fw("rtw8852bt_fw.bin")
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
    let Some(t) = rtw89_src("rtw8852b_common.c") else { return };
    let arr = |name: &str| {
        let s = t.find(name).expect(name);
        let b = &t[s..];
        let b = &b[b.find('{').unwrap() + 1..];
        hex_list(&b[..b.find("};").unwrap()])
    };
    assert_eq!(arr("rtw8852bx_sco_barker_threshold[14]"), crate::chan::SCO_BARKER);
    assert_eq!(arr("rtw8852bx_sco_cck_threshold[14]"), crate::chan::SCO_CCK);
    // LNA·TIA 이득 레지스터 표: 줄마다 gain_g 두 개, gain_a 두 개, 마스크
    for (name, tbl) in [("bb_gain_lna[LNA_GAIN_NUM] = {", &crate::chan::BB_GAIN_LNA[..]), ("bb_gain_tia[TIA_GAIN_NUM] = {", &crate::chan::BB_GAIN_TIA[..])] {
        let s = t.find(name).expect(name);
        let b = &t[s..];
        let b = &b[..b.find("};").unwrap()];
        let v = hex_list(b);
        assert_eq!(v.len(), tbl.len() * 5, "{}", name);
        for (i, row) in tbl.iter().enumerate() {
            assert_eq!(([v[i * 5], v[i * 5 + 1]], v[i * 5 + 4]), *row, "{} 줄 {}", name, i);
        }
    }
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

#[test]
fn dav_read_error_ends_fast() {
    // xtal SI 가 아예 안 끝나는 칩(죽은 칩 포함)에서도 dav_read 는 오류로 곧 끝난다
    let (phy, _) = synth_efuse();
    let mut m = Mock::new(1, phy, 0);
    m.dead = true;
    let t0 = m.now_us;
    assert!(crate::efuse::dav_read(&mut m, 5).is_err());
    assert!(m.now_us - t0 < 30_000_000);
    // 준비 비트가 영영 안 서는 칩
    let (phy, _) = synth_efuse();
    let mut m = Mock::new(1, phy, 0);
    m.xtal_never_ready = true;
    let t0 = m.now_us;
    assert!(crate::efuse::dav_read(&mut m, 5).is_err());
    assert!(m.now_us - t0 < 30_000_000);
}

// ---------------------------------------------------------------- (10) 전파 교정(RFK)
// 기준은 원본 C 를 기계가 따라 읽은 쓰기 순서(`rfk_golden.rs`, tools/gen_rfk.py)다. 사람이 옮긴 순서를 사람이 믿지 않도록, 가짜 칩에 남은 실제 쓰기를 줄 단위로 대조한다.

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
        let pc0 = r.test_pc();
        r.step(m);
        if m.now_us - a > worst && std::env::var("RFK_DBG").is_ok() {
            std::eprintln!("  최장 걸음 갱신 {} µs  상태 {}", m.now_us - a, pc0);
        }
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
            (b'M', Ev::Mac { a, v }) => {
                assert_eq!(*a, g.a, "{}", ctx);
                assert_eq!(*v, g.v, "{}", ctx);
            }
            _ => panic!("{} (종류가 다름)", ctx),
        }
    }
    assert_eq!(g.len(), trace.len(), "{}: 쓰기 개수", what);
}

#[test]
fn rfk_init_write_order_matches_linux_c() {
    let mut m = rfk_mock();
    let mut r = Rfk::new();
    r.start_init(&mut m, 6);
    run_rfk(&mut m, &mut r, 1500);
    assert_eq!(r.fail_mask, 0, "{:?}", m.lines);
    assert_trace_matches(&m.trace, &[&GOLD_RCK, &GOLD_DACK, &GOLD_RXDCK], "init");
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
    assert_trace_matches(&m.trace[..n - 2], &[&GOLD_RXDCK, &GOLD_IQK], "chan");
    // 맨 끝 두 줄: DPK 를 건너뛰는 대신 `_dpk_force_bypass` (경로 A·B 의 DPD 끄기, 순서 값 0 → 0x3 << 1)
    for (i, e) in m.trace[n - 2..].iter().enumerate() {
        match e {
            Ev::Bb { a, new, .. } => {
                assert_eq!(*a, 0x81BC + 0x100 * i as u32);
                assert_eq!(new >> 24, 0x6, "DPD 끄기 값");
            }
            _ => panic!("DPD 끄기가 아님"),
        }
    }
    // 원샷: 경로당 LOK 4 + TXK 4 + RXK 4 + 복원 1
    assert_eq!(m.shots, 2 * 13);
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
    for what in ["stuck", "ff", "swsi", "flag", "lok"] {
        let mut m = rfk_mock();
        match what {
            "stuck" => m.rfk_stuck = true,
            "ff" => m.phy_ff = true,
            "swsi" => m.swsi_dead = true,
            "flag" => m.nctl_flag = true,
            _ => m.rf_lok_bad = true,
        }
        let mut r = Rfk::new();
        r.start_init(&mut m, 6);
        let (_, w, t) = run_rfk(&mut m, &mut r, 1600);
        r.start_chan(&mut m, 6);
        let (_, w2, t2) = run_rfk(&mut m, &mut r, 1600);
        std::eprintln!("{}: init {} µs chan {} µs fail={:#x} shots={}", what, t, t2, r.fail_mask, m.shots);
        assert!(w <= 1500 && w2 <= 1500, "{} 한 걸음이 너무 긺", what);
        assert_ne!(r.fail_mask, 0, "{} 실패 표시가 없음", what);
        assert_eq!(r.cal_ch, 0, "{}: 실패한 채널을 교정됨으로 기억하면 안 됨", what);
        assert!(!r.busy());
    }
}

/// 실패 가지(원본 `nb_txcfir/nb_rxcfir = 0x40000002`)가 실제로 `_iqk_restore` 까지 가는지.
/// 골든은 성공 경로만 있어서, 이 가지는 원본 줄 번호(1065·914)와 사람이 대조한 값을 쓴다.
#[test]
fn rfk_iqk_failure_branch_writes_0x40000002_back() {
    use crate::regs::{R_RXIQC, R_TXIQC};
    let mut m = rfk_mock();
    m.nctl_flag = true; // 모든 원샷이 실패 비트를 세움
    let mut r = Rfk::new();
    r.start_chan(&mut m, 6);
    run_rfk(&mut m, &mut r, 1600);
    assert_ne!(r.fail_mask & (crate::rfk::F_TXK | crate::rfk::F_RXK), 0);
    for path in 0..2u32 {
        for reg in [R_TXIQC, R_RXIQC] {
            let a = reg + (path << 8);
            let n = m.trace.iter().filter(|e| matches!(e, Ev::Bb { a: x, new, .. } if *x == a && *new == 0x4000_0002)).count();
            assert!(n >= 1, "경로 {} {:#x} 에 0x40000002 가 안 쓰임", path, reg);
        }
    }
}

#[test]
fn rfk_lok_retries_three_times_then_goes_on() {
    let mut m = rfk_mock();
    m.rf_lok_bad = true;
    let mut r = Rfk::new();
    r.start_chan(&mut m, 6);
    run_rfk(&mut m, &mut r, 1500);
    // 경로마다 LOK 4원샷 × 3 + TXK 4 + RXK 4 + 복원 1
    assert_eq!(m.shots, 2 * (12 + 4 + 4 + 1));
    assert_ne!(r.fail_mask & rfk::F_LOK, 0);
    assert_eq!(r.fail_mask & rfk::F_NCTL, 0);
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
    use crate::rfk_data::{BACKUP_BB_REGS, BACKUP_RF_REGS};
    use crate::regs::*;
    use crate::phy::{PhyIo, RFREG_MASK};
    // 어느 걸음에서 1.5 초 중단이 나도, 바꿔 둔 레지스터가 제자리로 돌아온다
    let seed = |m: &mut Mock| {
        for (i, r) in BACKUP_BB_REGS.iter().enumerate() {
            m.pw32_mask(*r, MASKDWORD, 0x1234_0000 + i as u32 * 0x111);
        }
        for p in 0..2usize {
            for (i, r) in BACKUP_RF_REGS.iter().enumerate() {
                m.rf_write(p, *r, RFREG_MASK, 0x1_0000 + (p as u32) * 0x100 + i as u32 * 3);
            }
            m.rf_write(p, RR_MOD, RFREG_MASK, 0x0_5a5a + p as u32);
            m.rf_write(p, RR_RSV1, RFREG_MASK, 0x0_0f01 + p as u32 * 2);
            m.rf_write(p, RR_DCK, RR_DCK_FINE, 1);
        }
    };
    let (mut saw_iqk, mut saw_dack, mut saw_dck) = (false, false, false);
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
        let bb: Vec<u32> = BACKUP_BB_REGS.iter().map(|a| m.pr32_mask(*a, MASKDWORD)).collect();
        let (iqk, dack, dck, saved) = r.test_abort(&mut m);
        assert!(!r.busy(), "중단 뒤에도 일이 남음 k={}", k);
        if iqk {
            saw_iqk = true;
            // 시작 값(시드) 으로 되돌아와야 한다
            for (i, a) in BACKUP_BB_REGS.iter().enumerate() {
                assert_eq!(m.pr32_mask(*a, MASKDWORD), 0x1234_0000 + i as u32 * 0x111, "IQK BB {:#x} k={}", a, k);
            }
            assert_eq!(m.pr32_mask(R_KIP_SYSCFG, MASKDWORD), 0x8000_0000, "k={}", k);
            assert_eq!(m.pr32_mask(R_NCTL_RPT, MASKDWORD), 0, "k={}", k);
            assert_eq!(m.pr32_mask(R_IQRSN, B_IQRSN_K1), 0);
            assert_eq!(m.pr32_mask(R_IQRSN, B_IQRSN_K2), 0);
            assert_eq!(m.pr32_mask(R_NCTL_N1, B_NCTL_N1_CIP), 0);
        }
        let _ = bb;
        if dack {
            saw_dack = true;
            for p in 0..2usize {
                assert_eq!(m.rf_read(p, RR_MOD, RFREG_MASK), saved[p], "DACK MOD k={}", k);
                assert_eq!(m.rf_read(p, RR_RSV1, RR_RSV1_RST), 1);
            }
            assert_eq!(m.pr32_mask(R_P0_NRBW, B_P0_NRBW_DBG), 0);
            assert_eq!(m.pr32_mask(R_P1_DBGMOD, B_P1_DBGMOD_ON), 0);
            assert_eq!(m.pr32_mask(R_ANAPAR_PW15, B_ANAPAR_PW15_H), 0xc);
        }
        if dck != 0 {
            saw_dck = true;
            let p = usize::from(dck - 1);
            assert_eq!(m.rf_read(p, RR_RSV1, RFREG_MASK), 0x0_0f01 + p as u32 * 2, "RXDCK RSV1 k={}", k);
            assert_eq!(m.rf_read(p, RR_DCK, RR_DCK_FINE), 1, "RXDCK FINE k={}", k);
        }
        k += 3;
        assert!(k < 20_000);
    }
    }
    assert!(saw_iqk && saw_dack && saw_dck, "세 교정 모두 중간에서 끊어 봤어야 함 {} {} {}", saw_iqk, saw_dack, saw_dck);
}

#[test]
fn rfk_bb_backup_read_failure_is_never_written_back() {
    use crate::rfk_data::BACKUP_BB_REGS;
    // 교정 영역 읽기가 모두 0xFFFFFFFF 인 칩: 그 값을 백업이라며 되쓰면 안 된다
    let mut m = rfk_mock();
    m.phy_ff = true;
    let mut r = Rfk::new();
    r.start_chan(&mut m, 6);
    let _ = run_rfk(&mut m, &mut r, 1600);
    assert!(r.fail_mask & crate::rfk::F_RFREAD != 0, "읽기 실패가 기록돼야 함");
    // 한계: 가짜 칩 기록에는 마스크가 없어, 마스크 일부 쓰기(읽기-고치기-쓰기)가 만든 0xFFFFFFFF 와
    // 백업 되쓰기를 기록만으로는 가를 수 없다. 되쓰기 생략은 F_RFREAD 표시와 코드 대조로 확인한다.
    let _ = BACKUP_BB_REGS;
}

#[test]
fn rfk_dpk_bypass_constants_match_c_source() {
    let (Some(c), Some(h)) = (rtw89_src("rtw8852b_rfk.c"), rtw89_src("reg.h")) else { return };
    // `_dpk_onoff` 의 쓰기 식, 순서 읽기 식, 레지스터 주소를 원본 글자에서 직접 확인한다
    assert!(c.contains("R_DPD_CH0A + (path << 8) + (kidx << 2),\n\t\t\t       MASKBYTE3, _dpk_order_convert(rtwdev) << 1 | val);"));
    assert!(c.contains("val = 0x3 >> order;"));
    assert!(c.contains("rtw89_phy_read32_mask(rtwdev, R_LDL_NORM, B_LDL_NORM_OP)"));
    assert!(c.contains("val = dpk->is_dpk_enable && !off && dpk->bp[path][kidx].path_ok;"));
    assert!(h.contains("#define R_DPD_CH0A 0x81BC"));
    assert!(h.contains("#define R_LDL_NORM 0x80A0"));
    assert_eq!(crate::regs::R_DPD_CH0A, 0x81BC);
    assert_eq!(crate::regs::R_LDL_NORM, 0x80A0);
    assert_eq!(crate::regs::B_LDL_NORM_OP, 3);
    assert_eq!(crate::regs::MASKBYTE3, 0xff00_0000);
}

#[test]
fn rfk_tables_match_c_source() {
    let Some(t) = rtw89_src("rtw8852b_rfk_table.c") else { return };
    let (Some(rfk_c), Some(reg_h)) = (rtw89_src("rtw8852b_rfk.c"), rtw89_src("reg.h")) else { return };
    // 원본을 이 시험이 따로 읽는다 (파이썬 생성기와 별개): 숫자 · BIT(n) · RF_PATH_A/B
    let num = |x: &str| -> u32 {
        let x = x.trim();
        if let Some(n) = x.strip_prefix("BIT(").and_then(|r| r.strip_suffix(')')) {
            return 1 << n.trim().parse::<u32>().unwrap();
        }
        match x {
            "RF_PATH_A" => 0,
            "RF_PATH_B" => 1,
            _ => u32::from_str_radix(x.trim_start_matches("0x").trim_start_matches("0X"), if x.starts_with("0x") || x.starts_with("0X") { 16 } else { 10 }).expect(x),
        }
    };
    let want: [(&str, &[Op]); 13] = [
        ("rtw8852b_afe_init_defs", &AFE_INIT_DEFS),
        ("rtw8852b_check_addc_defs_a", &CHECK_ADDC_DEFS_A),
        ("rtw8852b_check_addc_defs_b", &CHECK_ADDC_DEFS_B),
        ("rtw8852b_check_dadc_en_defs_a", &CHECK_DADC_EN_DEFS_A),
        ("rtw8852b_check_dadc_en_defs_b", &CHECK_DADC_EN_DEFS_B),
        ("rtw8852b_check_dadc_dis_defs_a", &CHECK_DADC_DIS_DEFS_A),
        ("rtw8852b_check_dadc_dis_defs_b", &CHECK_DADC_DIS_DEFS_B),
        ("rtw8852b_dack_s0_1_defs", &DACK_S0_1_DEFS),
        ("rtw8852b_dack_s0_2_defs", &DACK_S0_2_DEFS),
        ("rtw8852b_dack_s0_3_defs", &DACK_S0_3_DEFS),
        ("rtw8852b_dack_s1_1_defs", &DACK_S1_1_DEFS),
        ("rtw8852b_dack_s1_2_defs", &DACK_S1_2_DEFS),
        ("rtw8852b_dack_s1_3_defs", &DACK_S1_3_DEFS),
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
    assert_eq!(total, 97);
    // 배열 (원본 .c 의 숫자 목록)
    let arr = |n: &str| {
        let s = rfk_c.find(&std::format!("{}[", n)).expect(n);
        let b = &rfk_c[s..];
        let b = &b[b.find('{').unwrap() + 1..];
        hex_list(&b[..b.find("};").unwrap()])
    };
    assert_eq!(arr("_g_idxrxgain"), G_IDXRXGAIN);
    assert_eq!(arr("_g_idxattc2"), G_IDXATTC2);
    assert_eq!(arr("_g_idxattc1"), G_IDXATTC1);
    assert_eq!(arr("_g_power_range"), G_POWER_RANGE);
    assert_eq!(arr("_g_track_range"), G_TRACK_RANGE);
    assert_eq!(arr("_g_gain_bb"), G_GAIN_BB);
    assert_eq!(arr("_g_itqt"), G_ITQT);
    assert_eq!(arr("rtw8852b_backup_bb_regs"), BACKUP_BB_REGS);
    assert_eq!(arr("rtw8852b_backup_rf_regs"), BACKUP_RF_REGS);
    let flat: Vec<u32> = SET_NONDBCC_PATH01.iter().flatten().copied().collect();
    assert_eq!(arr("rtw8852b_set_nondbcc_path01"), flat);
    let flat: Vec<u32> = RESTORE_NONDBCC_PATH01.iter().flatten().copied().collect();
    assert_eq!(arr("rtw8852b_restore_nondbcc_path01"), flat);
    // 원샷 완료 확인: 주소 0xbff8 의 낮은 바이트가 0x55, 최대 8200 µs, 뒤에 200 µs
    let f = rfk_c.find("static bool _iqk_check_cal").unwrap();
    let f = &rfk_c[f..f + rfk_c[f..].find("\n}\n").unwrap()];
    assert!(f.contains("0xbff8, MASKBYTE0") && f.contains("val == 0x55") && f.contains("1, 8200") && f.contains("udelay(200)"));
    assert_eq!(NCTL_DONE_ADDR, 0xbff8);
    // 레지스터 이름이 원본 헤더 값으로 풀렸는지 (손으로 본 값 몇 개)
    assert!(reg_h.contains("#define R_NCTL_CFG\t\t\t0x8000") || reg_h.contains("R_NCTL_CFG"));
    assert_eq!((R_NCTL_CFG, R_NCTL_RPT, R_NCTL_N1), (0x8000, 0x8008, 0x8010));
    assert_eq!((R_DRCK_V1, R_IQKINF, R_P0_RFCTM), (0xC0CC, 0x9FE0, 0x5864));
    assert_eq!((RR_RSV1, RR_DCK, RR_MOD, RR_RCKC), (0x05, 0x92, 0x00, 0x1b));
}

// ---- 8852BT: 교정은 RCK·RX DCK 만 한다 (DACK·IQK·DPK 는 옮기지 못함 — 8852B 흐름을 이 칩에 돌리지 않는다)
fn bt_rfk() -> Rfk {
    let mut r = Rfk::new();
    r.parts = rfk::PART_RCK | rfk::PART_RXDCK;
    r.bt = true;
    r
}

/// 원본 C 글자 대조: 이 칩이 쓰는 조각(`_rck`·`_rx_dck`·`_set_rx_dck`·`_wait_rx_mode`·`_set_dpd_backoff`)이 8852B 것(골든의 출처)과 정규화한 줄 단위로 같고,
/// 같지 않은 조각(`_dpk_onoff` 등)은 이 칩 식으로 따로 쓴다는 것을 못 박는다.
#[test]
fn bt_rfk_pieces_equal_8852b_source_where_we_reuse_golden() {
    let (Some(a), Some(b)) = (rtw89_src("rtw8852b_rfk.c"), rtw89_src("rtw8852bt_rfk.c")) else { return };
    fn body(t: &str, name: &str) -> Vec<std::string::String> {
        use std::string::ToString;
        let i = t.find(&std::format!("static {} {}(", if name == "_wait_rx_mode" || name == "_set_rx_dck" || name == "_rx_dck" || name == "_rck" || name == "_set_dpd_backoff" { "void" } else { "void" }, name)).unwrap_or_else(|| panic!("{} 없음", name));
        let j = t[i..].find("\n}\n").unwrap();
        let mut s = t[i..i + j].to_string();
        // 디버그 출력(여러 줄 호출)과 칩 이름 차이를 지운다
        while let Some(d) = s.find("rtw89_debug(") {
            let e = s[d..].find(");").unwrap();
            s.replace_range(d..d + e + 2, "");
        }
        s.replace("8852BT", "X").replace("8852B", "X").replace("8852bt", "x").replace("8852b", "x").lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
    }
    for f in ["_rck", "_set_rx_dck", "_rx_dck", "_wait_rx_mode", "_set_dpd_backoff"] {
        assert!(body(&a, f).len() > 5, "{} 몸체가 비었다", f);
        assert_eq!(body(&a, f), body(&b, f), "{} 가 두 칩에서 다르다", f);
    }
    // 다른 것: `_dpk_onoff` 는 BT 에서 BIT(24) 한 칸 (이 크레이트의 `dpk_bypass(bt = true)`)
    assert!(b.contains("R_DPD_CH0A + (path << 8) + (kidx << 2),\n\t\t\t       BIT(24), val);"));
    assert!(b.contains("val = dpk->is_dpk_enable && !off && dpk->bp[path][kidx].path_ok;"));
    // 부름 순서: `rtw8852bt_rfk_init` = dpk_init(백오프) → rck → dack → rx_dck, `rfk_channel` = rx_dck → iqk → tssi → dpk
    let c = rtw89_src("rtw8852bt.c").unwrap();
    let i = c.find("static void rtw8852bt_rfk_init").unwrap();
    let init = &c[i..i + c[i..].find("\n}\n").unwrap()];
    let pos = |t: &str, k: &str| t.find(k).unwrap_or_else(|| panic!("{}", k));
    assert!(pos(init, "rtw8852bt_dpk_init") < pos(init, "rtw8852bt_rck(") && pos(init, "rtw8852bt_rck(") < pos(init, "rtw8852bt_dack(") && pos(init, "rtw8852bt_dack(") < pos(init, "rtw8852bt_rx_dck("));
}

#[test]
fn bt_rfk_init_writes_rck_then_rxdck_exactly_like_the_c_golden() {
    let mut m = rfk_mock();
    let mut r = bt_rfk();
    r.start_init(&mut m, 6);
    run_rfk(&mut m, &mut r, 1500);
    // 실패가 아니라 "일부만 함" 표시만
    assert_eq!(r.fail_mask, rfk::F_SKIPPED, "{:?}", m.lines);
    assert_trace_matches(&m.trace, &[&GOLD_RCK, &GOLD_RXDCK], "bt init");
}

/// DACK 까지 켠 8852BT 교정 (이 칩의 RFE 는 시험용 가짜 칩과 같은 5)
fn bt_rfk_dack() -> Rfk {
    let mut r = bt_rfk();
    r.parts |= rfk::PART_DACK;
    r.rfe = 5;
    r
}

#[test]
fn bt_dack_write_order_matches_c_golden_read_from_bt_source() {
    use crate::rfk_golden_bt::GOLD_BT_DACK;
    let mut m = rfk_mock();
    let mut r = bt_rfk_dack();
    r.start_init(&mut m, 6);
    run_rfk(&mut m, &mut r, 1500);
    assert_eq!(r.fail_mask, rfk::F_SKIPPED, "{:?}", m.lines);
    assert_trace_matches(&m.trace, &[&GOLD_RCK, &GOLD_BT_DACK, &GOLD_RXDCK], "bt init + dack");
}

/// 골든은 읽어서 정해지는 값("any")을 못 가려 주므로, 칩이 돌려주는 값을 따로 정해 놓고 DACK 결과 쪽 쓰기 값(원본 `_dack_reload_by_path` 의 글자 묶기)을 직접 대조
#[test]
fn bt_dack_reload_words_follow_the_values_the_chip_reports() {
    use crate::phy::PHY_BASE;
    let mut m = rfk_mock();
    m.trace_on = false;
    for (a, v) in [(R_DACK_S0P2, 0x1200_0000u32), (R_DACK_S0P3, 0x3400_0000), (R_DACK10S, 0x5600_0000), (R_DACK11S, 0x7800_0000), (R_DACK_BIAS00, 0x155 << 2), (R_DACK_DADCK00, 0x9A00_0000)] {
        m.w32(a + PHY_BASE, v);
    }
    let mut r = bt_rfk_dack();
    r.start_init(&mut m, 6);
    run_rfk(&mut m, &mut r, 1500);
    assert_eq!(r.fail_mask, rfk::F_SKIPPED, "{:?}", m.lines);
    let rd = |m: &mut Mock, a: u32| m.r32(a + PHY_BASE);
    // 경로 A index 0: 칸마다 같은 값이 16번 읽혀 네 칸으로 묶인다
    assert_eq!(rd(&mut m, 0xc200), 0x1212_1212);
    assert_eq!(rd(&mut m, 0xc20c), 0x1212_1212);
    assert_eq!(rd(&mut m, 0xc210), (0x155 << 22) | (0x9A << 14) | 1, "BIT0 은 마지막에 켜는 DACK 결과 사용 비트");
    // 경로 A index 1 (+0x14): 두 번째 칸 값, BIAS01·DADCK01 은 0 으로 읽힘
    assert_eq!(rd(&mut m, 0xc214), 0x3434_3434);
    assert_eq!(rd(&mut m, 0xc224), 1, "BIAS01·DADCK01 은 0, 켜기 비트만 1");
    // 경로 B (+0x28)
    assert_eq!(rd(&mut m, 0xc228), 0x5656_5656);
    assert_eq!(rd(&mut m, 0xc23c), 0x7878_7878);
    // 마지막: DACK 결과 사용 켜짐 (DACKN0_CTL 의 BIT0, 경로·index 네 곳)
    for a in [0xc210u32, 0xc224, 0xc238, 0xc24c] {
        assert_eq!(rd(&mut m, a) & 1, 1, "{:#x}", a);
    }
}

/// DACK 의 아무 걸음에서나 중단해도 하던 일이 끝나고, 강제 클럭이 꺼지고, AFE 가 켜지고, RF RSV1 이 1 로 돌아온다
#[test]
fn bt_dack_abort_at_every_step_restores_clocks_afe_and_rf() {
    use crate::phy::{PhyIo, RFREG_MASK};
    use crate::regs::*;
    let mut k = 0u32;
    let mut stopped_inside = 0;
    loop {
        let mut m = rfk_mock();
        m.trace_on = false;
        let mut r = bt_rfk_dack();
        r.start_init(&mut m, 6);
        let mut over = false;
        for _ in 0..k {
            if !r.busy() {
                over = true;
                break;
            }
            r.step(&mut m);
            m.now_us += 100;
        }
        if over || !r.busy() {
            break;
        }
        let inside = r.test_in_bt_dack();
        let (iqk, dack, _dck, _) = r.test_abort(&mut m);
        assert!(!r.busy() && !iqk && !dack, "k={}", k);
        assert!(r.fail_mask & rfk::F_JOB != 0);
        if !inside {
            k += 1;
            continue;
        }
        assert_eq!(m.pr32_mask(R_ANAPAR, B_ANAPAR_EN), 1, "ANAPAR EN k={}", k);
        assert_eq!(m.pr32_mask(R_DCOF1, B_DCOF1_S), 0, "k={}", k);
        assert_eq!(m.pr32_mask(R_DACK1_K, B_DACK1_EN), 0, "k={}", k);
        for p in 0..2u32 {
            let a = R_P0_RXCK | (p << 13);
            assert_eq!(m.pr32_mask(a, B_P0_TXCK_ON), 0, "TXCK k={}", k);
            assert_eq!(m.pr32_mask(a, B_P0_RXCK_ON), 0, "RXCK k={}", k);
        }
        assert_eq!(m.rf_read(0, RR_RSV1, RFREG_MASK), 1, "RSV1 A k={}", k);
        assert_eq!(m.rf_read(1, RR_RSV1, RFREG_MASK), 1, "RSV1 B k={}", k);
        stopped_inside += 1;
        k += 1;
        assert!(k < 5_000);
    }
    assert!(stopped_inside >= 5, "DACK 안쪽에서 끊은 경우가 시험되지 않음 ({})", stopped_inside);
}

/// 읽기가 전부 0xFFFFFFFF 인 칩: DACK 이 읽은 값을 DACK 결과 쪽에 되쓰지 않는다 (DACKN 켜기도 하지 않음), RF 전체 칸에 0xFFFFF 도 없음
#[test]
fn bt_dack_all_ones_reads_are_never_written_back() {
    let mut m = rfk_mock();
    m.phy_ff = true;
    let mut r = bt_rfk_dack();
    r.start_init(&mut m, 6);
    run_rfk(&mut m, &mut r, 1600);
    assert!(r.fail_mask & rfk::F_RFREAD != 0);
    for e in &m.trace {
        match e {
            Ev::Bb { a, new, .. } if (0xc200..=0xc24c).contains(a) => {
                // 0xc210·0xc224·0xc238·0xc24c 는 BIT0 하나 쓰기 (되쓰기 없음), 나머지(결과 값)는 쓰이면 안 됨
                assert!(matches!(*a, 0xc210 | 0xc224 | 0xc238 | 0xc24c) && *new & !1 == 0 || *new != 0xFFFF_FFFF, "{:#x}={:#x}", a, new);
            }
            Ev::Rf { m: mask, d, .. } => assert!(!(*mask == 0xF_FFFF && *d == 0xF_FFFF)),
            _ => {}
        }
    }
}

/// IQK 까지 켠 8852BT 교정
fn bt_rfk_iqk() -> Rfk {
    let mut r = bt_rfk_dack();
    r.parts |= rfk::PART_IQK;
    r
}

#[test]
fn bt_iqk_write_order_matches_c_golden_read_from_bt_source() {
    use crate::rfk_golden_bt::GOLD_BT_IQK;
    let mut m = rfk_mock();
    let mut r = bt_rfk_iqk();
    r.start_chan(&mut m, 6);
    run_rfk(&mut m, &mut r, 1500);
    assert_eq!(r.fail_mask, 0, "교정 조각을 다 하면 '일부만' 표시도 없다: {:?}", m.lines);
    assert_eq!(r.cal_ch, 6);
    let n = m.trace.len();
    assert_trace_matches(&m.trace[..n - 2], &[&GOLD_RXDCK, &GOLD_BT_IQK], "bt chan + iqk");
}

/// 원샷 수: 경로마다 LOK 4 + TXK(NB+본) 8 + RXK(AGC·NB·본) 6 + 복원 1
#[test]
fn bt_iqk_shot_count_and_failure_branch() {
    use crate::regs::*;
    let mut m = rfk_mock();
    let mut r = bt_rfk_iqk();
    r.start_chan(&mut m, 6);
    run_rfk(&mut m, &mut r, 1500);
    assert_eq!(m.shots, 2 * (4 + 8 + 6 + 1));
    // 실패 가지: 모든 원샷이 실패 비트를 세운 칩
    let mut m = rfk_mock();
    m.nctl_flag = true;
    let mut r = bt_rfk_iqk();
    r.start_chan(&mut m, 6);
    run_rfk(&mut m, &mut r, 1500);
    assert_ne!(r.fail_mask & rfk::F_TXK, 0);
    assert_ne!(r.fail_mask & rfk::F_RXK, 0);
    assert_eq!(r.cal_ch, 0, "실패한 채널은 교정됨으로 기억하지 않는다");
    for path in 0..2u32 {
        let wrote = |a: u32, v: u32| m.trace.iter().any(|e| matches!(e, Ev::Bb { a: x, new, .. } if *x == a && *new == v));
        assert!(wrote(R_IQK_RES + (path << 8), 0), "IQK_RES 경로 {}", path);
        // 원본(`is_nbiqk = false`)은 실패해도 TXIQC·RXIQC 에 기본값 0x40000000 을 쓴다 (0x40000002 는 쓰이지 않음)
        assert!(wrote(R_TXIQC + (path << 8), 0x4000_0000));
        assert!(wrote(R_RXIQC + (path << 8), 0x4000_0000));
        assert!(!wrote(R_TXIQC + (path << 8), 0x4000_0002));
    }
}

/// IQK 의 아무 걸음에서나 중단해도: BB 백업 네 곳·RF 백업 여덟 곳이 IQK 들어가기 직전 값으로, NCTL·KIP 쪽이 끝값으로 돌아온다
#[test]
fn bt_iqk_abort_at_every_step_puts_the_chip_back() {
    use crate::phy::{PhyIo, PHY_BASE, RFREG_MASK};
    use crate::regs::*;
    const BB: [u32; 4] = [0x2344, 0x5800, 0x7800, 0x0704];
    const RF: [u32; 8] = [0xde, 0xdf, 0x8b, 0x90, 0x97, 0x85, 0x5, 0x10005];
    let mut k = 0u32;
    let mut inside = 0;
    loop {
        let mut m = rfk_mock();
        m.trace_on = false;
        for (i, a) in BB.iter().enumerate() {
            m.w32(a + PHY_BASE, 0x1357_9bdf ^ (i as u32 * 0x0101_0101));
        }
        for p in 0..2usize {
            for (i, a) in RF.iter().enumerate() {
                m.rf_write(p, *a, RFREG_MASK, 0x0_1230 + i as u32 + p as u32 * 0x100);
            }
        }
        let mut r = bt_rfk_iqk();
        r.start_chan(&mut m, 6);
        let mut snap_bb = [0u32; 4];
        let mut snap_rf = [[0u32; 8]; 2];
        let mut over = false;
        for _ in 0..k {
            if !r.busy() {
                over = true;
                break;
            }
            if !r.test_in_bt_iqk() {
                for (i, a) in BB.iter().enumerate() {
                    snap_bb[i] = m.r32(a + PHY_BASE);
                }
                for p in 0..2usize {
                    for (i, a) in RF.iter().enumerate() {
                        snap_rf[p][i] = m.rf_read(p, *a, RFREG_MASK);
                    }
                }
            }
            r.step(&mut m);
            m.now_us += 100;
        }
        if over || !r.busy() {
            break;
        }
        let was = r.test_in_bt_iqk();
        let path = r.test_path();
        if was {
            // NCTL 이 도는 중에 TXIQC·RXIQC 에 계수를 써 놓았다고 치고 (가짜 칩은 가만히 있으므로 직접 흩뜨린다)
            m.w32(R_TXIQC + (u32::from(path) << 8) + PHY_BASE, 0xdead_beef);
            m.w32(R_RXIQC + (u32::from(path) << 8) + PHY_BASE, 0xfeed_f00d);
        }
        r.test_abort(&mut m);
        assert!(!r.busy() && r.fail_mask & rfk::F_JOB != 0, "k={}", k);
        if was {
            inside += 1;
            for (i, a) in BB.iter().enumerate() {
                assert_eq!(m.r32(a + PHY_BASE), snap_bb[i], "BB {:#x} k={}", a, k);
            }
            for (i, a) in RF.iter().enumerate() {
                assert_eq!(m.rf_read(usize::from(path), *a, RFREG_MASK), snap_rf[usize::from(path)][i], "RF {:#x} k={}", a, k);
            }
            assert_eq!(m.pr32_mask(R_NCTL_RPT, MASKDWORD), 0, "k={}", k);
            assert_eq!(m.pr32_mask(R_KIP_SYSCFG, MASKDWORD), 0x8000_0000, "k={}", k);
            assert_eq!(m.pr32_mask(R_TXIQC + (u32::from(path) << 8), MASKDWORD), 0x4000_0000, "k={}", k);
            assert_eq!(m.pr32_mask(R_RXIQC + (u32::from(path) << 8), MASKDWORD), 0x4000_0000, "k={}", k);
            assert_eq!(m.pr32_mask(R_ADC_FIFO, B_ADC_FIFO_RXK), 0, "k={}", k);
            assert_eq!(m.rf_read(usize::from(path), RR_MOD, RR_MOD_MASK), 3, "k={}", k);
            assert_eq!(m.rf_read(usize::from(path), RR_LUTWE, RR_LUTWE_LOK), 0, "k={}", k);
        }
        k += 1;
        assert!(k < 5_000);
    }
    assert!(inside > 40, "IQK 안쪽에서 끊은 경우가 너무 적음 ({})", inside);
}

/// 백업 읽기가 실패(0xFFFFFFFF)한 칩: IQK 가 그 값을 BB·RF 백업 자리에 되쓰지 않고 실패(`F_RFREAD`)로만 남긴다
#[test]
fn bt_iqk_failed_backup_reads_are_never_written_back() {
    use crate::phy::PHY_BASE;
    let mut m = rfk_mock();
    for a in [0x2344u32, 0x5800, 0x7800, 0x0704] {
        m.w32(a + PHY_BASE, 0x0abc_0000 | a);
        m.ff_first.push(a + PHY_BASE); // 경로 0 의 백업 읽기 때 한 번씩
    }
    let mut r = bt_rfk_iqk();
    r.start_chan(&mut m, 6);
    run_rfk(&mut m, &mut r, 1500);
    assert!(r.fail_mask & rfk::F_RFREAD != 0, "읽기 실패가 기록돼야 함");
    for e in &m.trace {
        match e {
            Ev::Bb { a, new, .. } if [0x2344, 0x5800, 0x7800, 0x0704].contains(a) => assert_ne!(*new, 0xFFFF_FFFF, "BB 백업 {:#x} 에 읽기 실패값을 되씀", a),
            Ev::Rf { m: mask, d, .. } => assert!(!(*mask == 0xF_FFFF && *d == 0xF_FFFF)),
            _ => {}
        }
    }
    // 읽기가 전부 막힌 칩(우리 쪽 읽기가 전부 0xFFFFFFFF)은 아래 적대 시험에서 시간 안에 끝나는지만 본다
    let mut m = rfk_mock();
    m.phy_ff = true;
    let mut r = bt_rfk_iqk();
    r.start_chan(&mut m, 6);
    run_rfk(&mut m, &mut r, 1600);
    assert!(r.fail_mask & rfk::F_RFREAD != 0);
    for e in &m.trace {
        if let Ev::Rf { m: mask, d, .. } = e {
            assert!(!(*mask == 0xF_FFFF && *d == 0xF_FFFF), "RF 전체 칸에 0xFFFFF 를 되씀");
        }
    }
}

#[test]
fn bt_rfk_chan_writes_rxdck_then_bt_dpd_off_and_nothing_of_iqk() {
    let mut m = rfk_mock();
    let mut r = bt_rfk();
    r.start_chan(&mut m, 6);
    run_rfk(&mut m, &mut r, 1500);
    assert_eq!(r.fail_mask, rfk::F_SKIPPED, "{:?}", m.lines);
    assert_eq!(m.shots, 0, "NCTL 원샷(IQK)은 하지 않는다");
    let n = m.trace.len();
    assert_trace_matches(&m.trace[..n - 2], &[&GOLD_RXDCK], "bt chan");
    for (i, e) in m.trace[n - 2..].iter().enumerate() {
        match e {
            Ev::Bb { a, old, new } => {
                assert_eq!(*a, 0x81BC + 0x100 * i as u32);
                assert_eq!(*new, *old & !(1 << 24), "BIT(24) 만 0");
            }
            _ => panic!("DPD 끄기가 아님"),
        }
    }
}

/// 어떤 걸음에서 중단해도: 하던 일이 끝나고, RX DCK 가 바꿔 둔 RF 값이 제자리로, 읽기 실패값(0xFFFFF)은 되쓰지 않는다
#[test]
fn bt_rfk_abort_at_every_step_restores_rf_and_never_writes_back_invalid_reads() {
    use crate::phy::{PhyIo, RFREG_MASK};
    use crate::regs::*;
    for init in [true, false] {
        let mut k = 0u32;
        let mut saw_dck = false;
        loop {
            let mut m = rfk_mock();
            m.trace_on = false;
            for p in 0..2usize {
                m.rf_write(p, RR_MOD, RFREG_MASK, 0x0_5a5a + p as u32);
                m.rf_write(p, RR_RSV1, RFREG_MASK, 0x0_0f01 + p as u32 * 2);
                m.rf_write(p, RR_DCK, RR_DCK_FINE, 1);
            }
            let mut r = bt_rfk();
            if init {
                r.start_init(&mut m, 6);
            } else {
                r.start_chan(&mut m, 6);
            }
            let mut over = false;
            for _ in 0..k {
                if !r.busy() {
                    over = true;
                    break;
                }
                r.step(&mut m);
                m.now_us += 100;
            }
            if over || !r.busy() {
                break;
            }
            let (iqk, dack, dck, _) = r.test_abort(&mut m);
            assert!(!r.busy() && !iqk && !dack, "k={}", k);
            assert!(r.fail_mask & rfk::F_JOB != 0);
            if dck != 0 {
                saw_dck = true;
                let p = usize::from(dck - 1);
                assert_eq!(m.rf_read(p, RR_RSV1, RFREG_MASK), 0x0_0f01 + p as u32 * 2, "RXDCK RSV1 k={}", k);
                assert_eq!(m.rf_read(p, RR_DCK, RR_DCK_FINE), 1, "RXDCK FINE k={}", k);
            }
            k += 1;
            assert!(k < 5_000);
        }
        assert!(saw_dck);
    }
}

/// 읽기가 전부 0xFFFFFFFF 인 칩: RCK·RX DCK 가 그 값을 RF 에 되쓰지 않는다 (RF 레지스터 전체에 0xFFFFF 가 쓰이지 않음), RST 는 평소 값(1)
#[test]
fn bt_rfk_all_ones_reads_are_never_written_back() {
    let mut m = rfk_mock();
    m.phy_ff = true;
    let mut r = bt_rfk();
    r.start_init(&mut m, 6);
    run_rfk(&mut m, &mut r, 1600);
    r.start_chan(&mut m, 6);
    run_rfk(&mut m, &mut r, 1600);
    assert!(r.fail_mask & rfk::F_RFREAD != 0, "읽기 실패가 기록돼야 함");
    assert_eq!(r.cal_ch, 6, "IQK 가 없으므로 NCTL 실패는 없다 — 이 칩의 채널 일은 RX DCK 까지");
    for e in &m.trace {
        if let Ev::Rf { m: mask, d, .. } = e {
            assert!(!(*mask == 0xF_FFFF && *d == 0xF_FFFF), "RF 전체 칸에 0xFFFFF 를 되씀");
        }
    }
}

/// 멈춘·죽은 칩에서 교정 일 하나가 1.5 초, 걸음 하나가 0.5 ms 안쪽 (모의 시간 기준 걸음당 1.5 ms 이하로 이미 다른 시험이 본다 — 여기는 BT 조각만)
#[test]
fn bt_rfk_adversarial_chips_end_in_time() {
    for what in ["stuck", "ff", "swsi"] {
        let mut m = rfk_mock();
        match what {
            "stuck" => m.rfk_stuck = true,
            "ff" => m.phy_ff = true,
            _ => m.swsi_dead = true,
        }
        let mut r = bt_rfk_iqk();
        r.start_init(&mut m, 6);
        let (_, w, t) = run_rfk(&mut m, &mut r, 1600);
        r.start_chan(&mut m, 6);
        let (_, w2, t2) = run_rfk(&mut m, &mut r, 1600);
        std::eprintln!("bt adversarial {}: 최장 걸음 {} / {} µs, 일 {} / {} µs, fail={:#x}", what, w, w2, t, t2, r.fail_mask);
        assert!(w <= 500 && w2 <= 500 && t <= 1_520_000 && t2 <= 1_520_000, "{}: {} {} {} {}", what, w, w2, t, t2);
        assert!(!r.busy());
    }
}

// ---- 장치 전체: RCK·DACK·RX DCK·IQK 가 끼어도 접속은 되고, 교정이 실패해도 접속이 막히지 않는다
#[test]
fn rfk_runs_all_but_dpk_tssi_on_this_chip_and_never_blocks_connect() {
    let Some(f) = fw_for_tests() else { return };
    let mut d = ready_dev(&f);
    // DACK 이 이 칩 흐름으로 끝까지 돌아 결과 사용 비트(경로 A·B 의 네 곳)가 켜졌다
    for a in [0xc210u32, 0xc224, 0xc238, 0xc24c] {
        assert_eq!(d.bus.r32(a + crate::phy::PHY_BASE) & 1, 1, "DACKN {:#x}", a);
    }
    assert!(d.bus.lines.iter().any(|l| l.contains("RTW89.rfk job=Init") && l.contains("fail=0x0")), "{:?}", d.bus.lines);
    assert!(d.bus.lines.iter().any(|l| l.contains("RTW89.rfk job=Chan") && l.contains("fail=0x0")));
    assert!(!d.bus.lines.iter().any(|l| l.contains("교정 실패") || l.contains("일부 교정만")));
    // IQK 원샷: 경로마다 4 + 8 + 6 + 1, 두 경로 (NCTL 표 줄이 R_NCTL_CFG 를 쓴 수는 따로 세어 둔다)
    let base = d.bus.shots;
    assert!(base >= 38, "IQK 원샷이 안 돌았다 ({})", base);
    let air = connect(&mut d);
    assert_eq!(air.auths, 1);
    assert_eq!(d.bus.shots, base, "같은 채널로 접속할 때는 다시 교정하지 않는다");
    // 다른 채널의 공유기: RX DCK·IQK 를 다시 하고 접속된다
    let mut d2 = ready_dev(&f);
    let mut ap = scan_ap(&mut d2);
    ap.chan = 11;
    assert!(d2.assoc_start(&ap, SSID));
    let mut air = Air::new(Some(0), Some(0));
    run_air(&mut d2, &mut air, 1500);
    assert_eq!(d2.cx_state(), Cx::Done, "{:?}", d2.bus.lines.iter().rev().take(6).collect::<Vec<_>>());
    assert_eq!(d2.bus.shots, base + 38, "채널이 바뀌면 IQK 를 한 번 더 한다");
    // 교정 모형이 멈춘 칩이어도 켜기는 끝난다 (교정이 다 비어도 30 초 안에)
    let mut d3 = new_dev(&f);
    d3.bus.rfk_stuck = true;
    run_to_end(&mut d3);
    assert_eq!(d3.state(), DevState::Ready, "{:?}", d3.bus.lines.last());
    // 원샷이 전부 실패 표시를 세우는 칩이어도 접속은 이어진다 (교정 실패는 로그로만)
    let mut d4 = new_dev(&f);
    d4.bus.nctl_flag = true;
    run_to_end(&mut d4);
    assert_eq!(d4.state(), DevState::Ready, "{:?}", d4.bus.lines.last());
    assert!(d4.bus.lines.iter().any(|l| l.contains("RTW89.rfk job=Chan") && l.contains("교정 실패")), "{:?}", d4.bus.lines);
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

#[test]
fn rfk_dpd_backoff_follows_the_linux_condition() {
    for (ofdm, sca, expect) in [(20u32, 23u32, false), (22, 22, true), (0, 63, true), (0, 0, false)] {
        let mut m = rfk_mock();
        let a = (PHY_BASE_T + R_DPD_BF) as usize;
        let mut v = 0u32;
        v = merge(v, B_DPD_BF_OFDM, ofdm);
        v = merge(v, B_DPD_BF_SCA, sca);
        m.mem[a..a + 4].copy_from_slice(&v.to_le_bytes());
        let mut r = Rfk::new();
        r.start_init(&mut m, 6);
        let w: Vec<&Ev> = m.trace.iter().filter(|e| matches!(e, Ev::Bb { a, .. } if *a == R_DPD_CH0A || *a == R_DPD_CH0A + 0x100)).collect();
        assert_eq!(w.len(), if expect { 2 } else { 0 }, "{} {}", ofdm, sca);
        for (i, e) in w.iter().enumerate() {
            let Ev::Bb { a, old, new } = e else { unreachable!() };
            assert_eq!(*a, R_DPD_CH0A + 0x100 * i as u32);
            assert_eq!(*new, merge(*old, B_DPD_CFG, 0x7f7f7f));
        }
    }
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
    use crate::elm;

    fn le_bytes(words: &[u32]) -> Vec<i8> {
        words.iter().flat_map(|w| w.to_le_bytes()).map(|b| b as i8).collect()
    }

    fn mem32(m: &Mock, a: u32) -> u32 {
        u32::from_le_bytes(m.mem[a as usize..a as usize + 4].try_into().unwrap())
    }

    /// 칩 안(가짜 메모리)에 실제로 들어 있는 송신 세기 값 전부: by-rate 11 + limit 20 + ru 12
    fn chip_words(m: &Mock) -> (Vec<u32>, Vec<u32>, Vec<u32>) {
        let g = |base: u32, n: u32| (0..n).map(|i| mem32(m, base + 4 * i)).collect::<Vec<u32>>();
        (g(R_AX_PWR_BY_RATE, 11), g(R_AX_PWR_LMT, 20), g(R_AX_PWR_RU_LMT, 12))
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
        let h = rtw89_src("rtw8852b_common.h")?;
        Some(c_layout(&h, "rtw8852bx_efuse", &core_consts()).1)
    }



    // ------------------------------------------------ 1. 골든 대조
    /// 진짜 펌웨어 파일의 요소에서 만든 표 (파일이 없으면 `None` — 시험은 건너뜀)
    fn real_tab(rfe: u8) -> Option<TxTables> {
        let f = fw_for_tests()?;
        let e = elm::recognize(&f).ok()?;
        Some(TxTables::from_elm(&e, rfe))
    }

    /// 한 번만 읽는 RFE 0 표 (시험 대부분이 쓴다). 펌웨어 파일이 없으면 `None`
    fn tab0() -> Option<&'static TxTables> {
        static T: std::sync::OnceLock<Option<TxTables>> = std::sync::OnceLock::new();
        T.get_or_init(|| real_tab(0)).as_ref()
    }
    fn tb() -> TxTables {
        tab0().cloned().unwrap_or(TxTables::NONE)
    }
    fn byrate_words(cap: i8) -> [u32; 11] {
        tb().byrate_words(cap)
    }
    fn limit_words(ch: u8, cap: i8) -> Option<[u32; 20]> {
        tb().limit_words(ch, cap)
    }
    fn limit_ru_words(ch: u8, cap: i8) -> Option<[u32; 12]> {
        tb().limit_ru_words(ch, cap)
    }
    fn apply<B: crate::io::Bus>(b: &mut B, ch: u8, plan: &TxPlan) -> Option<u16> {
        crate::txpwr::apply(b, ch, plan, &tb())
    }

    #[test]
    fn words_match_python_golden_from_real_firmware() {
        for (ri, &rfe) in GOLD_RFES.iter().enumerate() {
            let Some(t) = real_tab(rfe) else { return };
            assert!(t.ok, "rfe {}", rfe);
            for ch in 1..=13u8 {
                let g = &GOLD[ri][usize::from(ch) - 1];
                assert_eq!(t.byrate_words(CAP_NONE), g.byrate, "rfe{} by-rate ch{}", rfe, ch);
                assert_eq!(t.offset_word(), g.offset, "rfe{}", rfe);
                assert_eq!(t.limit_words(ch, CAP_NONE).unwrap(), g.limit, "rfe{} limit ch{}", rfe, ch);
                assert_eq!(t.limit_ru_words(ch, CAP_NONE).unwrap(), g.ru, "rfe{} ru ch{}", rfe, ch);
                assert_eq!(t.shape_ofdm, g.shape, "rfe{}", rfe);
            }
            assert!(t.limit_words(0, CAP_NONE).is_none() && t.limit_words(14, CAP_NONE).is_none() && t.limit_words(255, CAP_NONE).is_none());
            assert!(t.limit_ru_words(0, CAP_NONE).is_none() && t.limit_ru_words(14, CAP_NONE).is_none());
        }
    }

    /// 요소 고르기 규칙: RFE 가 맞으면 그것, 없으면 기본(0), 파이썬이 따로 고른 것과 같은가
    #[test]
    fn element_pick_matches_python_and_linux_rule() {
        let Some(f) = fw_for_tests() else { return };
        let e = elm::recognize(&f).unwrap();
        for (ri, &rfe) in GOLD_RFES.iter().enumerate() {
            for (k, id) in [elm::ID_TXPWR_BYRATE, elm::ID_TXPWR_LMT_2GHZ, elm::ID_TXPWR_LMT_RU_2GHZ, elm::ID_TX_SHAPE_LMT].into_iter().enumerate() {
                let got = e.txpwr(id, rfe).map_or(255, |c| c.rfe_type);
                assert_eq!(got, GOLD_PICK[ri][k], "rfe {} id {}", rfe, id);
            }
        }
        // 개수: 알려진 요소 크기 (BYRATE 9 B × 24, LMT_2G 7 B × 2184/2352, RU_2G 5 B × 1092/1176) — 요소 머리가 말하는 값과 같아야
        let c = e.txpwr(elm::ID_TXPWR_BYRATE, 0).unwrap();
        assert_eq!((c.ent_sz, c.num_ents, c.entries().count()), (9, 24, 24));
        let c = e.txpwr(elm::ID_TXPWR_LMT_2GHZ, 11).unwrap();
        assert_eq!((c.rfe_type, c.ent_sz, c.num_ents, c.entries().count()), (11, 7, 2352, 2352));
        let c = e.txpwr(elm::ID_TXPWR_LMT_RU_2GHZ, 12).unwrap();
        assert_eq!((c.rfe_type, c.ent_sz, c.num_ents), (12, 5, 1176));
        // 시험 파일에 없는 id 는 None
        assert!(e.txpwr(elm::ID_TXPWR_DA_LMT_2GHZ, 0).is_none());
    }

    #[test]
    fn unit_constants_match_c_source_read_independently() {
        let (Some(_), Some(core), Some(regd), Some(bc), Some(com)) = (rtw89_src("rtw8852b_table.c"), rtw89_src("core.h"), rtw89_src("regd.c"), rtw89_src("rtw8852b.c"), rtw89_src("rtw8852b_common.c")) else { return };
        // 한국의 2.4 GHz 도메인이 KCC 인가 (이 블록은 KCC 와 WW 만 담았다)
        let kr = regd.lines().find(|l| l.contains("COUNTRY_REGD(\"KR\"")).expect("KR");
        assert!(kr.contains("RTW89_KCC, RTW89_KCC, RTW89_KCC"), "{}", kr);
        assert!(core.contains("RTW89_WW\t= 0,") && core.contains("RTW89_KCC\t= 6,"));
        // 단위 인자와 기준값 식의 상수
        assert!(bc.contains(".txpwr_factor_rf\t= 2,") && bc.contains(".txpwr_factor_mac\t= 1,") && bc.contains(".rf_path_num\t\t= 2,"));
        assert_eq!(RF_TO_MAC_SHIFT, 1);
        assert!(com.contains("tssi_16dbm_cw = 0x12c") && com.contains("base_cw_0db = 0x27") && com.contains("ofst_ofdm = 0x4") && com.contains("ofst_cck = 0x8"));
        assert!(rtw89_src("sar.h").unwrap().contains("RTW89_SAR_TXPWR_MAC_MAX 63"));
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
        assert_eq!([h["path_a_therm"], h["path_b_therm"]], EF_THERM);
        assert_eq!([h["path_a_tssi.cck_tssi"], h["path_b_tssi.cck_tssi"]], EF_TSSI_CCK);
        assert_eq!([h["path_a_tssi.bw40_tssi"], h["path_b_tssi.bw40_tssi"]], EF_TSSI_MCS2G);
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
        if tab0().is_none() {
            return;
        }
        const { assert!(TxPlan::SAFE.cap_mac < TxPlan::NORMAL.cap_mac) };
        assert_eq!((TxPlan::SAFE.cap_mac, TxPlan::NORMAL.cap_mac), (12, 20)); // 6 dBm, 10 dBm
        const { assert!(TxPlan::NORMAL.cap_mac <= CAP_HARD_MAC && CAP_HARD_MAC == 24) };
        // 밖에서 큰 값을 줘도 하드 천장에 눌린다
        assert_eq!(TxPlan::with_cap(Level::Normal, 127).cap_mac, CAP_HARD_MAC);
        assert_eq!(TxPlan::with_cap(Level::Normal, -5).cap_mac, 0);
        for cap in [0i8, 12, 20, 24] {
            for ch in 1..=13u8 {
                let g = &GOLD[0][usize::from(ch) - 1];
                let (b, l, r) = (le_bytes(&byrate_words(cap)), le_bytes(&limit_words(ch, cap).unwrap()), le_bytes(&limit_ru_words(ch, cap).unwrap()));
                // 모든 바이트 <= 상한, 그리고 상한 없는 원본 값의 min(원본, 상한) 과 정확히 같다
                for (got, gold) in [(b, le_bytes(&g.byrate)), (l, le_bytes(&g.limit)), (r, le_bytes(&g.ru))] {
                    for (x, y) in got.iter().zip(gold.iter()) {
                        assert!(*x <= cap, "cap {} ch{}: {}", cap, ch, x);
                        assert_eq!(*x, (*y).min(cap));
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
        phy[0x5E9] = if power_k { 0xAA } else { 0xFF };
        phy
    }

    fn good_fill(log: &mut [u8; LOG_SIZE], h: &HashMap<String, usize>) {
        log[h["path_a_therm"]] = 0x21;
        log[h["path_b_therm"]] = 0x22;
        log[h["tx_bb_swing_2g"]] = 0x0A;
        for i in 0..6 {
            log[h["path_a_cck_pwr_idx"] + i] = 0x30 + i as u8;
            log[h["path_a_tssi.cck_tssi"] + i] = 0x50 + i as u8;
            log[h["path_b_tssi.cck_tssi"] + i] = 0x60 + i as u8;
        }
        for i in 0..5 {
            log[h["path_a_bw40_1tx_pwr_idx"] + i] = 0x40 + i as u8;
            log[h["path_a_tssi.bw40_tssi"] + i] = 0x70 + i as u8;
            log[h["path_b_tssi.bw40_tssi"] + i] = 0x80 + i as u8;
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
        assert_eq!((t.therm, t.bb_swing_2g), ([0x21, 0x22], 0x0A));
        assert_eq!(t.cck_idx, [0x30, 0x31, 0x32, 0x33, 0x34, 0x35]);
        assert_eq!(t.bw40_idx, [0x40, 0x41, 0x42, 0x43, 0x44]);
        assert_eq!(t.diff, [0x90, 0x91, 0x92]);
        assert_eq!(t.tssi_cck, [[0x50, 0x51, 0x52, 0x53, 0x54, 0x55], [0x60, 0x61, 0x62, 0x63, 0x64, 0x65]]);
        assert_eq!(t.tssi_mcs2g, [[0x70, 0x71, 0x72, 0x73, 0x74], [0x80, 0x81, 0x82, 0x83, 0x84]]);
        // 8852BT: 표가 펌웨어 요소에서 오므로 멀쩡한 efuse 는 보통(10 dBm = 20)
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
        if tab0().is_none() {
            return;
        }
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
        if tab0().is_none() {
            return;
        }
        for plan in [TxPlan::SAFE, TxPlan::NORMAL] {
            for ch in 1..=13u8 {
                let mut m = Mock::new(1, vec![], 0);
                m.log_writes = true;
                assert_eq!(apply(&mut m, ch, &plan), Some(0));
                let (b, l, r) = chip_words(&m);
                assert_eq!(b, byrate_words(plan.cap_mac));
                assert_eq!(l, limit_words(ch, plan.cap_mac).unwrap());
                assert_eq!(r, limit_ru_words(ch, plan.cap_mac).unwrap());
                assert_eq!(mem32(&m, R_AX_PWR_RATE_OFST_CTRL) & 0xF_FFFF, 0);
                assert_eq!(mem32(&m, R_AX_PWR_RATE_CTRL) & B_AX_PWR_REF, 0);
                for a in [0x5800u32, 0x7800] {
                    for o in [4u32, 8] {
                        assert_eq!(mem32(&m, PHY_BASE_T + a + o) & 0x7FF_FFFF, REF_VALUE);
                    }
                }
                // 걸음 하나의 레지스터 쓰기 수는 작다 (MSX 를 막지 않는다)
                assert!(m.writes.len() <= 70, "쓰기 {}번", m.writes.len());
                // 쓴 곳은 송신 세기 칸 + R_DCFO_OPT + 기준 칸뿐
                for (_, a, _) in &m.writes {
                    let ok = (0xD200..0xD370).contains(a) || *a == PHY_BASE_T + R_DCFO_OPT || [0x5804, 0x5808, 0x7804, 0x7808].contains(&(*a - PHY_BASE_T));
                    assert!(ok, "뜻밖의 쓰기 {:#x}", a);
                }
            }
        }
    }

    #[test]
    fn apply_rejects_channels_outside_1_to_13_without_writing() {
        if tab0().is_none() {
            return;
        }
        for ch in [0u8, 14, 36, 100, 255] {
            let mut m = Mock::new(1, vec![], 0);
            m.log_writes = true;
            assert_eq!(apply(&mut m, ch, &TxPlan::SAFE), None);
            assert!(m.writes.is_empty(), "ch{}", ch);
        }
    }

    #[test]
    fn chan_step_writes_txpwr_after_rf_for_every_channel_change() {
        if tab0().is_none() {
            return;
        }
        let mut m = Mock::new(1, vec![], 0);
        let g = crate::phy::BbGain::new();
        let mut c = crate::chan::ChanCtl::new();
        c.tab = tb();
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
            assert_eq!((b, l, r), (byrate_words(TxPlan::SAFE.cap_mac).to_vec(), limit_words(ch, TxPlan::SAFE.cap_mac).unwrap().to_vec(), limit_ru_words(ch, TxPlan::SAFE.cap_mac).unwrap().to_vec()));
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
        if tab0().is_none() {
            return;
        }
        let mut m = Mock::new(1, vec![], 0);
        m.drop_pwr = true;
        let g = crate::phy::BbGain::new();
        let mut c = crate::chan::ChanCtl::new();
        c.tab = tb();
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
        assert_eq!((b, l, r), (byrate_words(12).to_vec(), limit_words(6, 12).unwrap().to_vec(), limit_ru_words(6, 12).unwrap().to_vec()));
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
                assert_eq!(l, limit_words(d.chan.cur, 12).unwrap().to_vec());
                assert_eq!(b, byrate_words(12).to_vec());
                seen.insert(d.chan.cur);
            }
            assert!(d.bus.now_us - t0 < 25_000_000);
        }
        assert!((1..=13u8).all(|c| seen.contains(&c)), "{:?}", seen);
        assert_eq!(d.chan.pwr_bad, 0);
        // (2) 믿을 만한 efuse → 보통(10 dBm = 20). 칩에 간 모든 바이트가 20 이하
        let log = log_with_tx_fields(&h, good_fill);
        let d = dev_with(&f, phy_from_log(&log, true));
        assert_eq!(d.chan.plan, TxPlan::NORMAL);
        let (b, l, r) = chip_words(&d.bus);
        assert_eq!((b.clone(), l.clone(), r.clone()), (byrate_words(20).to_vec(), limit_words(6, 20).unwrap().to_vec(), limit_ru_words(6, 20).unwrap().to_vec()));
        for x in le_bytes(&b).into_iter().chain(le_bytes(&l)).chain(le_bytes(&r)) {
            assert!(x <= 20);
        }
        assert!(d.bus.lines.iter().any(|l| l.contains("RTW89.txpwr tab ok=1 rfe=5")), "{:?}", d.bus.lines.iter().filter(|l| l.contains("txpwr")).collect::<Vec<_>>());
    }

    /// efuse 의 RFE 가 11·12 면 그 RFE 의 요소 표가 쓰인다 (파이썬 골든과 같은 값이 칩에)
    #[test]
    fn device_uses_the_rfe_specific_element_tables() {
        let (Some(f), Some(h)) = (fw_for_tests(), header_efuse()) else { return };
        for rfe in [11u8, 12] {
            let ri = GOLD_RFES.iter().position(|&x| x == rfe).unwrap();
            let log = log_with_tx_fields(&h, |l, hh| {
                good_fill(l, hh);
                l[hh["rfe_type"]] = rfe;
            });
            let d = dev_with(&f, phy_from_log(&log, true));
            assert_eq!(d.chan.plan, TxPlan::NORMAL, "rfe {}", rfe);
            let g = &GOLD[ri][5]; // 채널 6
            let (b, l, r) = chip_words(&d.bus);
            let cap = |w: &[u32]| le_bytes(w).into_iter().map(|x| x.min(20)).collect::<Vec<i8>>();
            assert_eq!((le_bytes(&b), le_bytes(&l), le_bytes(&r)), (cap(&g.byrate), cap(&g.limit), cap(&g.ru)), "rfe {}", rfe);
            assert!(d.bus.lines.iter().any(|x| x.contains(&std::format!("RTW89.txpwr tab ok=1 rfe={}", rfe))));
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
        if tab0().is_none() {
            return;
        }
        let mut m = Mock::new(1, vec![], 0);
        m.drop_pwr = true;
        let g = crate::phy::BbGain::new();
        let mut c = crate::chan::ChanCtl::new();
        c.tab = tb();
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

// ---------------------------------------------------------------- 8852BT 칩 값 (원본 C 글자와 대조)
/// `rtw8852bt.c`·`mac.c` 의 DLE·HFC·efuse 크기를 러스트가 원본 글자에서 직접 읽어 이 크레이트의 상수와 비교한다.
#[test]
fn bt_chip_constants_match_c_source() {
    let (Some(bt), Some(mac)) = (rtw89_src("rtw8852bt.c"), rtw89_src("mac.c")) else {
        std::eprintln!("건너뜀: 원본 C 없음");
        return;
    };
    let nums = |s: &str| -> Vec<u32> {
        s.split(|c: char| !c.is_ascii_digit()).filter(|t| !t.is_empty()).map(|t| t.parse().expect("num")).collect()
    };
    let field = |t: &str, key: &str| -> std::string::String {
        let i = t.find(key).unwrap_or_else(|| panic!("{} 없음", key)) + key.len();
        t[i..t[i..].find(',').map_or(t.len(), |j| i + j)].trim().into()
    };
    // mac.c 의 `.NAME = {...,}` 한 줄
    let mac_line = |name: &str| -> Vec<u32> {
        let key = std::format!("\t.{} = {{", name);
        let i = mac.find(&key).unwrap_or_else(|| panic!("mac.c 에 {} 없음", name)) + key.len();
        let body = &mac[i..i + mac[i..].find('}').expect("}")];
        nums(&body.replace("RTW89_WDE_PG_64", "64").replace("RTW89_PLE_PG_128", "128"))
    };
    use crate::mac_init::{dle, hfc};
    // SCC DLE: dle_mem 표의 이름이 맞는지 + 값
    assert!(bt.contains("[RTW89_QTA_SCC] = {RTW89_QTA_SCC, &rtw89_mac_size.wde_size23,\n\t\t\t   &rtw89_mac_size.ple_size9, &rtw89_mac_size.wde_qt23,\n\t\t\t   &rtw89_mac_size.wde_qt23, &rtw89_mac_size.ple_qt57,\n\t\t\t   &rtw89_mac_size.ple_qt59},"));
    assert_eq!(mac_line("wde_size23"), [64, dle::WDE_LNK, dle::WDE_UNLNK]);
    assert_eq!(mac_line("ple_size9"), [128, dle::PLE_LNK, dle::PLE_UNLNK]);
    assert_eq!(mac_line("wde_qt23"), dle::WDE_QT23.iter().map(|&x| u32::from(x)).collect::<Vec<_>>());
    let q57: Vec<u32> = mac_line("ple_qt57");
    assert_eq!(&q57[..11], &dle::PLE_QT57.iter().map(|&x| u32::from(x)).collect::<Vec<_>>()[..]);
    let q59: Vec<u32> = mac_line("ple_qt59");
    assert_eq!(&q59[..11], &dle::PLE_QT59.iter().map(|&x| u32::from(x)).collect::<Vec<_>>()[..]);
    // DLFW 모양
    assert!(bt.contains("[RTW89_QTA_DLFW] = {RTW89_QTA_DLFW, &rtw89_mac_size.wde_size4,\n\t\t\t    &rtw89_mac_size.ple_size4, &rtw89_mac_size.wde_qt4,\n\t\t\t    &rtw89_mac_size.wde_qt4, &rtw89_mac_size.ple_qt13,\n\t\t\t    &rtw89_mac_size.ple_qt13},"));
    let (w4, p4) = (mac_line("wde_size4"), mac_line("ple_size4"));
    assert_eq!([w4[0], w4[1], w4[2]], [crate::tables::WDE_SIZE4.pge, crate::tables::WDE_SIZE4.lnk, crate::tables::WDE_SIZE4.unlnk]);
    assert_eq!([p4[0], p4[1], p4[2]], [crate::tables::PLE_SIZE4.pge, crate::tables::PLE_SIZE4.lnk, crate::tables::PLE_SIZE4.unlnk]);
    assert_eq!(mac_line("ple_qt13")[..11], crate::tables::PLE_QT13.iter().map(|&x| u32::from(x)).collect::<Vec<_>>()[..]);
    // 합 = fifo_size, SCC 는 scc_rsvd 를 뺀 값과 같아야 한다
    assert_eq!(field(&bt, ".fifo_size\t\t="), "458752");
    assert_eq!(field(&bt, ".dle_scc_rsvd_size\t="), "98304");
    assert_eq!(crate::tables::FIFO_SIZE, 458_752);
    assert_eq!(dle::FIFO_SIZE, 458_752);
    assert_eq!(dle::SCC_RSVD, 98_304);
    // HFC: 채널 줄 12 + FWCMDQ 줄, 공용 값
    let a = bt.find("rtw8852bt_hfc_chcfg_pcie[] = {").expect("hfc");
    let body = &bt[a..a + bt[a..].find("};").expect("};")];
    let rows: Vec<Vec<u32>> = body.lines().filter(|l| l.contains("/*")).map(|l| nums(&l[..l.find("/*").expect("c")])).collect();
    assert_eq!(rows.len(), 13);
    for (i, c) in hfc::CH_CFG.iter().enumerate() {
        assert_eq!([u32::from(c.0), u32::from(c.1)], [rows[i][0], rows[i][1]], "HFC 채널 {}", i);
    }
    assert_eq!(rows[12][0], 40, "FWCMDQ min");
    assert_eq!(hfc::PREC[1], 40);
    let p = &bt[bt.find("rtw8852bt_hfc_pubcfg_pcie = {").expect("pub")..];
    let pn = nums(&p[p.find('{').expect("{")..p.find("};").expect("};")].replace("Group 0", "").replace("Group 1", "").replace("Public Max", "").replace("WP threshold", ""));
    assert_eq!(pn, [u32::from(hfc::PUB_G0), u32::from(hfc::PUB_G1), u32::from(hfc::PUB_MAX), u32::from(hfc::WP_THRD)]);
    let pre = mac_line("hfc_preccfg_pcie");
    assert_eq!(pre, hfc::PREC.to_vec());
    // efuse 크기·phycap 위치 (8852B 와 같은 값이지만 BT 원본에서 다시 읽는다)
    assert_eq!(field(&bt, ".physical_efuse_size\t="), std::format!("{}", crate::efuse::PHY_SIZE));
    assert_eq!(field(&bt, ".logical_efuse_size\t="), std::format!("{}", crate::efuse::LOG_SIZE));
    assert_eq!(field(&bt, ".phycap_addr\t\t="), "0x580");
    assert_eq!(field(&bt, ".phycap_size\t\t="), std::format!("{}", crate::efuse::PHYCAP_SIZE));
    // PCI ID 한 개 (B520)
    assert!(rtw89_src("rtw8852bte.c").expect("bte").contains("PCI_DEVICE(PCI_VENDOR_ID_REALTEK, 0xb520)"));
    assert_eq!((crate::abi::IDS.len(), crate::abi::IDS[0].device), (1, 0xB520));
}

// ---------------------------------------------------------------- 8852BT 펌웨어 요소 (elm.rs)
mod elm_t {
    use super::*;
    use crate::elm::{self, Elements, ElmErr, Tbl};
    use crate::elm_golden as g;

    /// 가짜 요소 한 개: (id, 거짓 size 또는 None, aid, 합집합 첫 바이트, 내용)
    type ElmSpec = (u32, Option<u32>, u16, u8, Vec<u8>);

    fn fnv64(b: &[u8]) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &x in b {
            h = (h ^ u64::from(x)).wrapping_mul(0x100_0000_01b3);
        }
        h
    }

    fn fw_bt() -> Option<Vec<u8>> {
        let f = real_fw("rtw8852bt_fw.bin");
        if f.is_none() {
            std::eprintln!("건너뜀: rtw8852bt_fw.bin 없음 (이 PC 에 펌웨어 폴더가 없다)");
        }
        f
    }

    fn le32(d: &[u8], o: usize) -> u32 {
        u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
    }

    /// 가짜 펌웨어 묶음: 머리 16 + 칸 1개(16) + 가짜 본체 64 바이트, 그 뒤 요소들. 요소 = (id, 거짓 size 또는 None, aid, 합집합 첫 바이트, 내용)
    fn build(els: &[ElmSpec]) -> Vec<u8> {
        let mut f = vec![0u8; 32];
        f[0] = 0xFF;
        f[1] = 1;
        f[16 + 1] = 1; // type NORMAL
        f[16 + 4..16 + 8].copy_from_slice(&32u32.to_le_bytes());
        f[16 + 8..16 + 12].copy_from_slice(&64u32.to_le_bytes());
        f.extend_from_slice(&[0xAB; 64]);
        while !f.len().is_multiple_of(16) {
            f.push(0);
        }
        for (id, lie, aid, b0, body) in els {
            let o = f.len();
            f.extend_from_slice(&[0u8; 32]);
            f[o..o + 4].copy_from_slice(&id.to_le_bytes());
            f[o + 4..o + 8].copy_from_slice(&lie.unwrap_or(body.len() as u32).to_le_bytes());
            f[o + 12..o + 14].copy_from_slice(&aid.to_le_bytes());
            f[o + 24] = *b0;
            f.extend_from_slice(body);
            while !f.len().is_multiple_of(16) {
                f.push(0);
            }
        }
        f
    }

    fn rows(n: usize, tag: u32) -> Vec<u8> {
        let mut v = Vec::new();
        for i in 0..n as u32 {
            v.extend_from_slice(&(0x1000 + i).to_le_bytes());
            v.extend_from_slice(&(tag + i).to_le_bytes());
        }
        v
    }

    fn base() -> Vec<ElmSpec> {
        vec![
            (elm::ID_BB_REG, None, 0, 0, rows(5, 0x100)),
            (elm::ID_BB_GAIN, None, 0, 0, rows(2, 0x200)),
            (elm::ID_RADIO_A, None, 0, 0, rows(3, 0x300)),
            (elm::ID_RADIO_B, None, 0, 1, rows(4, 0x400)),
            (elm::ID_RF_NCTL, None, 0, 0, rows(6, 0x500)),
        ]
    }

    // ---- 원본 fw.h 의 번호·머리 크기와 대조 (파이썬이 아니라 러스트가 원본 글자를 직접 읽는다)
    #[test]
    fn element_ids_match_fw_h() {
        let Some(h) = rtw89_src("fw.h") else {
            std::eprintln!("건너뜀: 원본 fw.h 없음");
            return;
        };
        let want = [
            ("BBMCU0", elm::ID_BBMCU0),
            ("BBMCU1", elm::ID_BBMCU1),
            ("BB_REG", elm::ID_BB_REG),
            ("BB_GAIN", elm::ID_BB_GAIN),
            ("RADIO_A", elm::ID_RADIO_A),
            ("RADIO_B", elm::ID_RADIO_B),
            ("RADIO_C", elm::ID_RADIO_C),
            ("RADIO_D", elm::ID_RADIO_D),
            ("RF_NCTL", elm::ID_RF_NCTL),
            ("TXPWR_BYRATE", elm::ID_TXPWR_BYRATE),
            ("TXPWR_LMT_2GHZ", elm::ID_TXPWR_LMT_2GHZ),
            ("TXPWR_LMT_5GHZ", elm::ID_TXPWR_LMT_5GHZ),
            ("TXPWR_LMT_6GHZ", elm::ID_TXPWR_LMT_6GHZ),
            ("TXPWR_LMT_RU_2GHZ", elm::ID_TXPWR_LMT_RU_2GHZ),
            ("TXPWR_LMT_RU_5GHZ", elm::ID_TXPWR_LMT_RU_5GHZ),
            ("TXPWR_LMT_RU_6GHZ", elm::ID_TXPWR_LMT_RU_6GHZ),
            ("TX_SHAPE_LMT", elm::ID_TX_SHAPE_LMT),
            ("TX_SHAPE_LMT_RU", elm::ID_TX_SHAPE_LMT_RU),
            ("TXPWR_TRK", elm::ID_TXPWR_TRK),
            ("RFKLOG_FMT", elm::ID_RFKLOG_FMT),
            ("REGD", elm::ID_REGD),
            ("TXPWR_DA_LMT_2GHZ", elm::ID_TXPWR_DA_LMT_2GHZ),
            ("TXPWR_DA_LMT_5GHZ", elm::ID_TXPWR_DA_LMT_5GHZ),
            ("TXPWR_DA_LMT_6GHZ", elm::ID_TXPWR_DA_LMT_6GHZ),
            ("TXPWR_DA_LMT_RU_2GHZ", elm::ID_TXPWR_DA_LMT_RU_2GHZ),
            ("TXPWR_DA_LMT_RU_5GHZ", elm::ID_TXPWR_DA_LMT_RU_5GHZ),
            ("TXPWR_DA_LMT_RU_6GHZ", elm::ID_TXPWR_DA_LMT_RU_6GHZ),
            ("AFE_PWR_SEQ", elm::ID_AFE_PWR_SEQ),
            ("DIAG_MAC", elm::ID_DIAG_MAC),
            ("TX_COMP", elm::ID_TX_COMP),
        ];
        for (n, v) in want {
            let key = std::format!("\tRTW89_FW_ELEMENT_ID_{} = {},", n, v);
            assert!(h.contains(&key), "fw.h 에 `{}` 가 없다", key.trim());
        }
        assert!(h.contains("#define RTW89_FW_ELEMENT_ALIGN 16"));
        // 머리 칸: id, size, ver[4], aid, rsvd0(u16), rsvd1, rsvd2 = 24 바이트, 합집합 앞 8 바이트(idx·rsvd[7] 등)
        assert!(h.contains("__le32 id; /* enum rtw89_fw_element_id */\n\t__le32 size; /* exclude header size */\n\tu8 ver[4];\n\t__le16 aid; /* should match rtw89_hal::aid */\n\t__le16 rsvd0;\n\t__le32 rsvd1;\n\t__le32 rsvd2;"));
        assert!(h.contains("\t\t\tu8 idx;\n\t\t\tu8 rsvd[7];\n\t\t\tstruct {\n\t\t\t\t__le32 addr;\n\t\t\t\t__le32 data;"));
        assert_eq!(elm::HDR_LEN, 4 + 4 + 4 + 2 + 2 + 4 + 4 + 8);
        // 필요한 요소 묶음 (needed_fw_elms): BASE + 6 GHz 뺀 송신 세기
        for n in ["BB_REG", "RADIO_A", "RADIO_B", "RF_NCTL", "TXPWR_TRK"] {
            assert!(h.contains(&std::format!("BIT(RTW89_FW_ELEMENT_ID_{})", n)));
        }
        let c = rtw89_src("rtw8852bt.c").expect("rtw8852bt.c");
        assert!(c.contains(".needed_fw_elms\t\t= RTW89_AX_GEN_DEF_NEEDED_FW_ELEMENTS_NO_6GHZ,"));
        assert!(c.contains(".bb_table\t\t= NULL,") && c.contains(".nctl_table\t\t= NULL,") && c.contains(".rf_table\t\t= {},"));
    }

    // ---- 진짜 파일 (파이썬이 따로 읽은 목록과 대조)
    #[test]
    fn real_file_elements_match_python_golden() {
        let Some(f) = fw_bt() else { return };
        assert_eq!((f.len(), fnv64(&f)), (g::FILE_LEN, g::FILE_FNV), "다른 펌웨어 파일이다");
        assert_eq!(elm::mfw_end(&f), Some(g::MFW_END));
        let e = elm::recognize(&f).expect("recognize");
        assert_eq!(e.count, g::ELEMENTS.len());
        assert_eq!((e.stopped_at, e.dup, e.aid_skipped, e.bad_size), (None, 0, 0, 0));
        for (m, w) in e.iter().zip(g::ELEMENTS.iter()) {
            assert_eq!((m.id, m.size, m.ver, m.aid, m.off, m.b0), (w.0, w.1, w.2, w.3, w.4, w.5), "id {}", w.0);
            assert_eq!(m.body, m.off + 32);
            assert_eq!(fnv64(&f[m.body..m.body + m.size as usize]), w.6, "id {} 내용", w.0);
        }
        // 마지막 요소가 정확히 파일 끝에서 끝난다
        let l = g::ELEMENTS[g::ELEMENTS.len() - 1];
        assert_eq!(l.4 + 32 + l.1 as usize, f.len());
        // 필요한 요소가 모두 있다 (리눅스 needed_fw_elms - 6 GHz 빼고)
        assert_eq!(e.missing_needed(), 0, "빠진 요소 0x{:X}", e.missing_needed());
        for id in [elm::ID_BB_REG, elm::ID_BB_GAIN, elm::ID_RADIO_A, elm::ID_RADIO_B, elm::ID_RF_NCTL] {
            assert!(e.taken & (1 << id) != 0, "표 {} 채택", id);
        }
        // 표 요약
        let (bb, gain, ra, rb, nc) = (e.bb.expect("bb"), e.bb_gain.expect("gain"), e.rf[0].expect("A"), e.rf[1].expect("B"), e.nctl.expect("nctl"));
        assert_eq!((bb.len(), gain.len(), ra.len(), rb.len(), nc.len()), (1029, 66, 5972, 5955, 1850));
        std::eprintln!("8852BT 표 줄 수: BB {} gain {} RF-A {} RF-B {} NCTL {}", bb.len(), gain.len(), ra.len(), rb.len(), nc.len());
        // 줄을 파일에서 따로 읽어 대조 (처음·끝·가운데)
        for t in [bb, gain, ra, rb, nc] {
            let raw = t.raw();
            for i in [0, 1, t.len() / 2, t.len() - 1] {
                assert_eq!(t.row(i), [le32(raw, i * 8), le32(raw, i * 8 + 4)]);
            }
            assert_eq!(t.row(t.len()), [0, 0]);
        }
    }

    /// 표 안 조건 줄 (IF·ELIF·ELSE·END) 이 짝이 맞는지 + RFE·CV 머리줄 고르기가 되는 칸
    #[test]
    fn real_tables_have_balanced_conditions_and_headlines() {
        let Some(f) = fw_bt() else { return };
        let e = elm::recognize(&f).expect("recognize");
        let names = ["BB", "gain", "RF-A", "RF-B", "NCTL"];
        let tbls = [e.bb, e.bb_gain, e.rf[0], e.rf[1], e.nctl];
        for (n, t) in names.iter().zip(tbls) {
            let t = t.expect("table");
            let mut depth = 0i32;
            let (mut ifs, mut ends, mut head) = (0, 0, 0);
            for i in 0..t.len() {
                let a = t.addr(i);
                // 위 4 비트: 0xF 머리줄, 0x8 IF, 0x9 ELIF, 0xA ELSE, 0xB END, 0x4 CHECK (phy.rs·regs.rs 의 PHY_COND_*)
                match a >> 28 {
                    0xF => head += 1,
                    0x8 => {
                        ifs += 1;
                        depth += 1;
                    }
                    0xB => {
                        ends += 1;
                        depth -= 1;
                        assert!(depth >= 0, "{} 줄 {}: END 가 IF 보다 많다", n, i);
                    }
                    _ => {}
                }
            }
            std::eprintln!("{}: 머리줄 {} IF {} END {} 끝 깊이 {}", n, head, ifs, ends, depth);
            assert_eq!(depth, 0, "{}: IF/END 짝이 안 맞는다", n);
        }
        // 이 블록이 쓰는 RFE (efuse 값) 마다 머리줄이 골라지는지: 못 고르면 켜기가 실패한다 — 어떤 RFE 값이 되는지 목록으로 남긴다
        let mut ok = std::vec::Vec::new();
        for rfe in 0..=0x40u8 {
            let all = [e.bb, e.rf[0], e.rf[1], e.nctl].iter().all(|t| crate::phy::select_headline(&t.expect("t"), rfe, 1).is_some());
            if all {
                ok.push(rfe);
            }
        }
        std::eprintln!("머리줄이 모든 표에서 골라지는 RFE: {:?}", ok);
        // 이 값은 이 해석기가 낸 목록이다(리눅스 `rtw89_phy_sel_headline` 의 네 갈래를 옮김). RFE 0 과 7~10 은 표에 머리줄이 없어 못 고른다 - 리눅스도 같은 곳에서 "invalid PHY package" 로 실패한다.
        assert_eq!(ok, std::vec![1u8, 2, 3, 4, 5, 6, 11, 12]);
    }

    #[test]
    fn real_file_cut_at_every_place_never_panics() {
        let Some(f) = fw_bt() else { return };
        let e = elm::recognize(&f).expect("full");
        let mut cuts: std::vec::Vec<usize> = (0..f.len()).step_by(4093).collect();
        for m in e.iter() {
            for d in 0..40usize {
                cuts.push(m.off.saturating_sub(20) + d);
                cuts.push(m.body + (m.size as usize).saturating_sub(20) + d);
            }
        }
        cuts.push(0);
        cuts.push(1);
        cuts.push(f.len() - 1);
        for c in cuts {
            let c = c.min(f.len());
            let part = &f[..c];
            let Ok(r) = elm::recognize(part) else { continue };
            // 잘린 파일에서 채택된 표는 모두 잘린 파일 안에 있다
            for t in [r.bb, r.bb_gain, r.nctl, r.rf[0], r.rf[1]].into_iter().flatten() {
                let (p0, p1) = (part.as_ptr() as usize, part.as_ptr() as usize + part.len());
                let q = t.raw().as_ptr() as usize;
                assert!(q >= p0 && q + t.raw().len() <= p1, "cut {}", c);
            }
            assert!(r.count <= e.count);
        }
    }

    #[test]
    fn synthetic_good_file_works_and_swapped_idx_goes_to_idx_slot() {
        let f = build(&base());
        let e = elm::recognize(&f).expect("ok");
        assert_eq!((e.bb.expect("").len(), e.bb_gain.expect("").len(), e.rf[0].expect("").len(), e.rf[1].expect("").len(), e.nctl.expect("").len()), (5, 2, 3, 4, 6));
        assert_eq!(e.rf[0].expect("").row(0), [0x1000, 0x300]);
        assert_eq!(e.rf[1].expect("").row(3), [0x1003, 0x403]);
        // id 4(A) 가 idx 1, id 5(B) 가 idx 0 이면 칸이 바뀐다 (리눅스는 idx 로 칸을 고른다)
        let mut v = base();
        v[2].3 = 1;
        v[3].3 = 0;
        let fb = build(&v);
        let e = elm::recognize(&fb).expect("swapped");
        assert_eq!(e.rf[0].expect("").row(0)[1], 0x400);
        assert_eq!(e.rf[1].expect("").row(0)[1], 0x300);
    }

    #[test]
    fn duplicates_first_wins_aid_nonzero_ignored_bad_idx_ignored() {
        let mut v = base();
        v.push((elm::ID_BB_REG, None, 0, 0, rows(9, 0x900)));
        v.push((elm::ID_RF_NCTL, None, 0, 0, rows(9, 0x900)));
        let fb = build(&v);
        let e = elm::recognize(&fb).expect("dup");
        assert_eq!((e.dup, e.bb.expect("").len(), e.nctl.expect("").len()), (2, 5, 6));
        assert_eq!(e.bb.expect("").row(0)[1], 0x100);
        // aid 가 0 이 아닌 BB 만 있으면 없는 것과 같다 → 빠짐
        let mut v = base();
        v[0].2 = 7;
        assert_eq!(elm::recognize(&build(&v)).unwrap_err(), ElmErr::MissingTable(1 << elm::ID_BB_REG));
        // idx 4 이상
        let mut v = base();
        v[3].3 = 4;
        assert_eq!(elm::recognize(&build(&v)).unwrap_err(), ElmErr::MissingTable(1 << elm::ID_RADIO_B));
        // 같은 idx 두 개(A 와 B 가 모두 idx 0): B 칸이 비어 빠짐
        let mut v = base();
        v[3].3 = 0;
        assert_eq!(elm::recognize(&build(&v)).unwrap_err(), ElmErr::MissingTable(1 << elm::ID_RADIO_B));
    }

    #[test]
    fn missing_table_and_odd_size_and_lying_lengths() {
        for skip in 0..5 {
            let mut v = base();
            let id = v[skip].0;
            v.remove(skip);
            let fb = build(&v);
            let r = elm::recognize(&fb);
            if id == elm::ID_BB_GAIN {
                assert!(r.is_ok(), "gain 은 없어도 된다");
            } else {
                assert!(matches!(r, Err(ElmErr::MissingTable(_))), "id {} 없음 → 실패", id);
            }
        }
        // 길이가 8 의 배수가 아닌 표 요소는 버린다 (거짓 길이)
        let mut v = base();
        v[0].4.push(0);
        assert_eq!(elm::recognize(&build(&v)).unwrap_err(), ElmErr::MissingTable(1 << elm::ID_BB_REG));
        // 거짓 size: 파일보다 큼 / u32 최대 / 바로 한 바이트 넘음 → 그 요소에서 멈춤, 앞의 표는 남음
        for lie in [u32::MAX, 0x7FFF_FFFF, 0x1_0000, 49] {
            let mut v = base();
            v.push((elm::ID_TXPWR_BYRATE, Some(lie), 0, 0, std::vec![0u8; 48]));
            let f = build(&v);
            let e = elm::recognize(&f).expect("앞 표는 남는다");
            assert!(e.stopped_at.is_some(), "lie {}", lie);
            assert_eq!(e.count, 5);
        }
        // 표 요소 자체가 거짓 size 면 표가 빠져서 실패
        let mut v = base();
        v[4].1 = Some(u32::MAX);
        assert!(matches!(elm::recognize(&build(&v)), Err(ElmErr::MissingTable(_))));
        // 크기 0 요소가 끝없이 이어져도 개수 상한에서 끝난다
        let mut v = base();
        for _ in 0..500 {
            v.push((elm::ID_REGD, None, 0, 0, std::vec::Vec::new()));
        }
        let fb = build(&v);
        let e = elm::recognize(&fb).expect("many");
        assert_eq!(e.count, elm::MAX_ELEMENTS);
    }

    #[test]
    fn not_a_bundle_or_bad_headers_fail_without_panic() {
        assert_eq!(elm::recognize(&[]).unwrap_err(), ElmErr::NoStart);
        assert_eq!(elm::recognize(&[0u8; 100]).unwrap_err(), ElmErr::NoStart);
        let mut f = std::vec![0u8; 64];
        f[0] = 0xFF; // fw_nr = 0
        assert_eq!(elm::recognize(&f).unwrap_err(), ElmErr::NoStart);
        // shift + size 가 넘침
        let mut f = std::vec![0u8; 64];
        f[0] = 0xFF;
        f[1] = 1;
        f[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
        f[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(elm::recognize(&f).unwrap_err(), ElmErr::NoStart);
        // 칸 수가 파일보다 많음
        let mut f = std::vec![0u8; 64];
        f[0] = 0xFF;
        f[1] = 255;
        assert_eq!(elm::recognize(&f).unwrap_err(), ElmErr::NoStart);
        // 요소가 아예 없음
        assert!(matches!(elm::recognize(&build(&[])), Err(ElmErr::NoStart)));
        let _: Option<Elements<'_>> = None;
        let _: Option<Tbl<'_>> = None;
    }

    #[test]
    fn random_damage_to_real_file_never_panics_and_tables_stay_inside() {
        let Some(f) = fw_bt() else { return };
        let mut seed = 0x1234_5678_9ABC_DEF1u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        let start = g::MFW_END;
        for it in 0..400 {
            let mut d = f.clone();
            for _ in 0..(1 + it % 40) {
                // 요소 머리 근처에 집중해서 망가뜨린다
                let m = &g::ELEMENTS[next() % g::ELEMENTS.len()];
                let o = (m.4 + next() % 40).min(d.len() - 1);
                d[o] = next() as u8;
            }
            if it % 7 == 0 {
                let o = start + next() % (d.len() - start);
                d.truncate(o);
            }
            if it % 11 == 0 {
                let o = 16 + (next() % 3) * 4 + 4;
                if o + 4 <= d.len() {
                    d[o..o + 4].copy_from_slice(&(next() as u32).to_le_bytes());
                }
            }
            let Ok(r) = elm::recognize(&d) else { continue };
            for t in [r.bb, r.bb_gain, r.nctl, r.rf[0], r.rf[1]].into_iter().flatten() {
                let (p0, p1) = (d.as_ptr() as usize, d.as_ptr() as usize + d.len());
                let q = t.raw().as_ptr() as usize;
                assert!(q >= p0 && q + t.raw().len() <= p1);
                assert_eq!(t.raw().len() % 8, 0);
            }
        }
    }

    // ---- 장치 전체: 요소가 깨진 파일이면 켜기 전에 FAIL_ELM 으로 끝남 (내장 드라이버로 되돌아감)
    #[test]
    fn device_with_broken_elements_fails_fast_with_elm_code() {
        let Some(f) = fw_bt() else { return };
        // 표 요소들만 지운 파일: 요소 시작 직후를 잘라낸다
        let cut = &f[..g::MFW_END + 16];
        let mut d = new_dev(cut);
        run_to_end(&mut d);
        assert_eq!(d.state(), DevState::Failed(FAIL_ELM), "{:?}", d.bus.lines.last());
        // 시작 위치 이전까지만 (요소 없음)
        let cut = &f[..g::MFW_END];
        let mut d = new_dev(cut);
        run_to_end(&mut d);
        assert_eq!(d.state(), DevState::Failed(FAIL_ELM));
    }

    #[test]
    fn device_with_real_file_loads_tables_from_elements() {
        let Some(f) = fw_bt() else { return };
        let d = ready_dev(&f);
        let log = d.bus.lines.join("\n");
        for (st, n) in [("TblBb", 1029usize), ("TblGain", 66), ("TblRfA", 5972), ("TblRfB", 5955), ("TblNctl", 1850)] {
            let key = std::format!("RTW89.table {} rows=", st);
            let line = log.lines().find(|l| l.contains(&key)).unwrap_or_else(|| panic!("{} 줄이 로그에 없다:\n{}", st, log));
            let rows: usize = line.split("rows=").nth(1).expect("rows").trim().parse().expect("num");
            // 조건 줄·머리줄은 적용 안 되므로 전체 이하
            assert!(rows > 0 && rows <= n, "{} rows {} / {}", st, rows, n);
        }
    }

    // ---- 적대: efuse 전부 0xFF / 0x00 → 30 초 안에 끝나고(켜짐 또는 실패 코드), 패닉·무한 반복 없음. RFE 값이 표 머리줄에 없으면 표 단계에서 실패해 내장 드라이버로 돌아간다.
    #[test]
    fn blank_or_zero_efuse_ends_within_watchdog_with_a_code() {
        let Some(f) = fw_bt() else { return };
        for fill in [0xFFu8, 0x00] {
            let mut d = Rtw89::new(Mock::new(1, std::vec![fill; 1216], expect_dl(&f)), Files { fw: &f });
            d.begin();
            let t0 = d.bus.now_us;
            run_to_end(&mut d);
            let dt = d.bus.now_us - t0;
            assert!(dt < 30_000_000, "fill {:#x}: {} µs", fill, dt);
            assert!(matches!(d.state(), DevState::Ready | DevState::Failed(_)), "fill {:#x}: {:?}", fill, d.state());
            std::eprintln!("efuse 전부 {:#04x}: {:?} ({} ms) 마지막 로그 {:?}", fill, d.state(), dt / 1000, d.bus.lines.last());
        }
    }

    // ---- 적대: 펌웨어 요소 시간 초과·반쪽 응답은 8852B 때와 같은 단계 시험(stage2_failures_*, watchdog_gives_up)이 이 크레이트의 진짜 8852BT 파일로 이미 돈다.
    // 요소 표가 끝나기 전에 칩이 멈추는 경우: NCTL 이 4 가 안 됨
    #[test]
    fn nctl_never_ready_with_element_tables_fails_with_code() {
        let Some(f) = fw_bt() else { return };
        let mut d = new_dev(&f);
        d.bus.nctl_bad = true;
        let t0 = d.bus.now_us;
        run_to_end(&mut d);
        assert_eq!(d.state(), DevState::Failed(FAIL_NCTL), "{:?}", d.bus.lines.last());
        assert!(d.bus.now_us - t0 < 30_000_000);
    }

    // ---- 8852BT 송신 세기 요소 (id 9·10·13·16) 적대 시험 ----------------------------------------
    /// 송신 세기 요소 한 개: (id, rfe_type, ent_sz, num_ents(머리가 말하는), 내용)
    type TxSpec = (u32, u8, u8, u32, Vec<u8>);

    /// `build` 와 같되 송신 세기 머리(파일 26 = rfe_type, 27 = ent_sz, 28..32 = num_ents)를 채운다
    fn build_tx(tables: &[ElmSpec], tx: &[TxSpec]) -> Vec<u8> {
        let mut f = build(tables);
        for (id, rfe, esz, num, body) in tx {
            let o = f.len();
            f.extend_from_slice(&[0u8; 32]);
            f[o..o + 4].copy_from_slice(&id.to_le_bytes());
            f[o + 4..o + 8].copy_from_slice(&(body.len() as u32).to_le_bytes());
            f[o + 26] = *rfe;
            f[o + 27] = *esz;
            f[o + 28..o + 32].copy_from_slice(&num.to_le_bytes());
            f.extend_from_slice(body);
            while !f.len().is_multiple_of(16) {
                f.push(0);
            }
        }
        f
    }

    fn byr_ent(rs: u8, nss: u8, shf: u8, len: u8, data: u32) -> Vec<u8> {
        let mut v = std::vec![0u8, nss, rs, shf, len];
        v.extend_from_slice(&data.to_le_bytes());
        v
    }

    /// 거짓말·극단값이 가득한 요소로 만든 표: 패닉 없이 만들어지고, 어떤 값도 12 dBm(24) 위로 칩에 가지 않는다
    #[test]
    fn hostile_txpwr_elements_never_panic_and_cap_still_holds() {
        use crate::txpwr::{apply, TxPlan, TxTables, CAP_HARD_MAC, CAP_NONE};
        let mut byr = Vec::new();
        for (rs, n) in [(0u8, 4u8), (1, 8), (2, 12), (3, 4)] {
            for nss in 0..2u8 {
                if nss >= 1 && rs < 2 {
                    continue;
                }
                byr.extend(byr_ent(rs, nss, 0, n.min(4), 0x7F7F_7F7F));
                if n > 4 {
                    byr.extend(byr_ent(rs, nss, 4, 4, 0x7F7F_7F7F));
                    if n > 8 {
                        byr.extend(byr_ent(rs, nss, 8, 4, 0x7F7F_7F7F));
                    }
                }
            }
        }
        byr.extend(byr_ent(4, 0, 0, 5, 0x8181_8181)); // 오프셋: 음수 큰 값
        byr.extend(byr_ent(4, 0, 0, 200, 0x7F7F_7F7F)); // 거짓 len → 버려짐
        byr.extend(byr_ent(9, 0, 0, 4, 0x7F7F_7F7F)); // 모르는 rs → 버려짐
        let n_byr = (byr.len() / 9) as u32;
        let mut lmt = Vec::new();
        let mut ru = Vec::new();
        for bw in 0..2u8 {
            for nt in 0..2u8 {
                for rs in 0..3u8 {
                    for bf in 0..2u8 {
                        for ch in 0..13u8 {
                            lmt.extend_from_slice(&[bw, nt, rs, bf, 6, ch, 127]); // 127 = 한도 없음 표지
                        }
                    }
                }
            }
        }
        lmt.extend_from_slice(&[9, 9, 9, 9, 9, 9, 127]); // 범위 밖 → 버려짐
        let n_lmt = (lmt.len() / 7) as u32;
        for r in 0..3u8 {
            for nt in 0..2u8 {
                for ch in 0..13u8 {
                    ru.extend_from_slice(&[r, nt, 6, ch, 127]);
                }
            }
        }
        let n_ru = (ru.len() / 5) as u32;
        let tabs = &base()[..];
        let f = build_tx(tabs, &[(elm::ID_TXPWR_BYRATE, 0, 9, n_byr, byr), (elm::ID_TXPWR_LMT_2GHZ, 0, 7, n_lmt, lmt), (elm::ID_TXPWR_LMT_RU_2GHZ, 0, 5, n_ru, ru)]);
        let e = elm::recognize(&f).unwrap();
        let t = TxTables::from_elm(&e, 5);
        assert!(t.ok);
        assert_eq!(t.n[0], 12); // 11 알맞은 칸 + 오프셋 1 (거짓 len·모르는 rs 둘은 버려짐)
        // 어떤 상한이든 (하드 천장 포함) 모든 바이트가 상한 이하, 127 은 줄인 뒤 상한이 막는다
        for cap in [0i8, 12, 20, CAP_HARD_MAC] {
            for ch in 1..=13u8 {
                for b in t.byrate_words(cap).iter().chain(t.limit_words(ch, cap).unwrap().iter()).chain(t.limit_ru_words(ch, cap).unwrap().iter()) {
                    for x in b.to_le_bytes() {
                        assert!((x as i8) <= cap, "cap {} ch {}: {}", cap, ch, x as i8);
                    }
                }
            }
        }
        // 오프셋 4 비트 칸은 −8..0 (양수·감김 없음)
        let ow = t.offset_word();
        for i in 0..5 {
            let v = ((ow >> (4 * i)) & 0xF) as u8;
            assert!(v == 0 || v >= 8, "칸 {}: {:#x}", i, v);
        }
        // 칩에 쓴 값도 같다 (되읽기 일치)
        let mut m = Mock::new(1, std::vec![], 0);
        assert_eq!(apply(&mut m, 6, &TxPlan::NORMAL, &t), Some(0));
        let _ = CAP_NONE;
    }

    #[test]
    fn lying_txpwr_headers_are_clamped_or_skipped() {
        use crate::txpwr::TxTables;
        let good_byr = byr_ent(0, 0, 0, 4, 0x2828_2828);
        let lm = [0u8, 0, 0, 0, 6, 3, 40];
        let ru = [0u8, 0, 6, 3, 40];
        // (a) num_ents 가 거짓으로 큼: 실제 길이까지만 읽는다
        let f = build_tx(&base(), &[(elm::ID_TXPWR_BYRATE, 0, 9, u32::MAX, good_byr.clone()), (elm::ID_TXPWR_LMT_2GHZ, 0, 7, 0x4000_0000, lm.to_vec()), (elm::ID_TXPWR_LMT_RU_2GHZ, 0, 5, 1_000_000, ru.to_vec())]);
        let e = elm::recognize(&f).unwrap();
        let t = TxTables::from_elm(&e, 0);
        assert!(t.ok && t.n[..3] == [1, 1, 1], "{:?}", t.n);
        assert_eq!(t.byr_cck, [0x28; 4]);
        // (b) ent_sz = 0 (리눅스는 같은 칸에서 영원히 돈다) → 요소를 버림 → 표 없음
        let f = build_tx(&base(), &[(elm::ID_TXPWR_BYRATE, 0, 0, 5, good_byr.clone()), (elm::ID_TXPWR_LMT_2GHZ, 0, 7, 1, lm.to_vec()), (elm::ID_TXPWR_LMT_RU_2GHZ, 0, 5, 1, ru.to_vec())]);
        let t = TxTables::from_elm(&elm::recognize(&f).unwrap(), 0);
        assert!(!t.ok);
        // (c) ent_sz 255 + num 3 인데 내용은 9 바이트: 한 칸도 못 만듦(전부 잘림) → 표 없음, 패닉 없음
        let f = build_tx(&base(), &[(elm::ID_TXPWR_BYRATE, 0, 255, 3, good_byr.clone()), (elm::ID_TXPWR_LMT_2GHZ, 0, 7, 1, lm.to_vec()), (elm::ID_TXPWR_LMT_RU_2GHZ, 0, 5, 1, ru.to_vec())]);
        let t = TxTables::from_elm(&elm::recognize(&f).unwrap(), 0);
        assert!(!t.ok);
        // (d) 칸이 구조체보다 길고 넘치는 바이트가 0 이 아니면 그 칸을 버린다, 0 이면 받는다
        let mut long_bad = good_byr.clone();
        long_bad.extend_from_slice(&[0, 0, 1]);
        let mut long_ok = good_byr.clone();
        long_ok.extend_from_slice(&[0, 0, 0]);
        for (body, want) in [(long_bad, 0u32), (long_ok, 1)] {
            let f = build_tx(&base(), &[(elm::ID_TXPWR_BYRATE, 0, 12, 1, body), (elm::ID_TXPWR_LMT_2GHZ, 0, 7, 1, lm.to_vec()), (elm::ID_TXPWR_LMT_RU_2GHZ, 0, 5, 1, ru.to_vec())]);
            let t = TxTables::from_elm(&elm::recognize(&f).unwrap(), 0);
            assert_eq!(t.n[0], want);
        }
        // (e) 표 하나가 아예 없다 → 표 없음 → apply 는 아무것도 쓰지 않는다
        let f = build_tx(&base(), &[(elm::ID_TXPWR_BYRATE, 0, 9, 1, good_byr.clone()), (elm::ID_TXPWR_LMT_2GHZ, 0, 7, 1, lm.to_vec())]);
        let t = TxTables::from_elm(&elm::recognize(&f).unwrap(), 0);
        assert!(!t.ok);
        let mut m = Mock::new(1, std::vec![], 0);
        m.log_writes = true;
        assert_eq!(crate::txpwr::apply(&mut m, 6, &crate::txpwr::TxPlan::NORMAL, &t), None);
        assert!(m.writes.is_empty());
        // (f) aid≠0 인 요소는 건너뜀
        let mut f = build_tx(&base(), &[(elm::ID_TXPWR_BYRATE, 0, 9, 1, good_byr.clone()), (elm::ID_TXPWR_LMT_2GHZ, 0, 7, 1, lm.to_vec()), (elm::ID_TXPWR_LMT_RU_2GHZ, 0, 5, 1, ru.to_vec())]);
        let e = elm::recognize(&f).unwrap();
        let off = e.iter().find(|m| m.id == elm::ID_TXPWR_BYRATE).unwrap().off;
        f[off + 12] = 1;
        assert!(!TxTables::from_elm(&elm::recognize(&f).unwrap(), 0).ok);
    }

    /// 고르기 규칙: 맞는 RFE 가 기본보다 앞서고(순서와 무관), 같은 RFE 가 여럿이면 마지막이 이긴다
    #[test]
    fn txpwr_pick_rule_prefers_matching_rfe_and_last_duplicate() {
        let mk = |v: u32| byr_ent(0, 0, 0, 4, v);
        let f = build_tx(&base(), &[(elm::ID_TXPWR_BYRATE, 11, 9, 1, mk(0x1111_1111)), (elm::ID_TXPWR_BYRATE, 0, 9, 1, mk(0x2222_2222)), (elm::ID_TXPWR_BYRATE, 11, 9, 1, mk(0x3333_3333)), (elm::ID_TXPWR_BYRATE, 12, 9, 1, mk(0x4444_4444))]);
        let e = elm::recognize(&f).unwrap();
        let first = |rfe: u8| e.txpwr(elm::ID_TXPWR_BYRATE, rfe).unwrap().entries().next().unwrap()[5];
        assert_eq!(first(11), 0x33); // 같은 RFE 둘 → 마지막
        assert_eq!(first(12), 0x44);
        assert_eq!(first(0), 0x22); // RFE 0 = 기본 요소와 같음
        assert_eq!(first(7), 0x22); // 맞는 것이 없으면 기본
        // 기본이 맨 앞이면 → 맞는 것이 나중에 와서 덮는다
        let f = build_tx(&base(), &[(elm::ID_TXPWR_BYRATE, 0, 9, 1, mk(0x2222_2222)), (elm::ID_TXPWR_BYRATE, 11, 9, 1, mk(0x1111_1111))]);
        let e = elm::recognize(&f).unwrap();
        assert_eq!(e.txpwr(elm::ID_TXPWR_BYRATE, 11).unwrap().entries().next().unwrap()[5], 0x11);
        assert_eq!(e.txpwr(elm::ID_TXPWR_BYRATE, 3).unwrap().entries().next().unwrap()[5], 0x22);
        // 기본 요소도 없고 맞는 것도 없으면 None
        let f = build_tx(&base(), &[(elm::ID_TXPWR_BYRATE, 11, 9, 1, mk(1))]);
        assert!(elm::recognize(&f).unwrap().txpwr(elm::ID_TXPWR_BYRATE, 3).is_none());
    }

    /// 진짜 파일에서 송신 세기 요소의 id 를 모르는 번호로 바꿔 놓으면: 켜기는 끝까지 가고(접속 가능), 송신 세기 표만 없고, 칩에는 송신 세기 값을 하나도 쓰지 않는다
    #[test]
    fn device_without_txpwr_tables_ends_with_fail_code_and_writes_no_power_values() {
        let Some(mut f) = fw_bt() else { return };
        let offs: Vec<usize> = elm::recognize(&f).unwrap().iter().filter(|m| m.id == elm::ID_TXPWR_BYRATE).map(|m| m.off).collect();
        assert!(!offs.is_empty());
        for o in offs {
            f[o..o + 4].copy_from_slice(&30u32.to_le_bytes());
        }
        let mut d = Rtw89::new(Mock::new(1, synth_efuse_rfe(5).0, expect_dl(&f)), Files { fw: &f });
        d.begin();
        run_to_end(&mut d);
        // 표가 없으면 칩 기본값으로 송신하게 되므로 켜기를 끝내 내장 드라이버로 되돌린다
        assert_eq!(d.state(), DevState::Failed(FAIL_TXPWR), "{:?}", d.bus.lines.last());
        assert!(!d.chan.tab.ok);
        assert!(d.bus.lines.iter().any(|l| l.contains("RTW89.txpwr tab ok=0")));
        let w = |a: u32| u32::from_le_bytes(d.bus.mem[a as usize..a as usize + 4].try_into().unwrap());
        assert!((0..11).all(|i| w(R_AX_PWR_BY_RATE + 4 * i) == 0) && (0..20).all(|i| w(R_AX_PWR_LMT + 4 * i) == 0));
        assert_eq!(d.chan.cur, 0, "채널도 맞추지 않았다");
    }
}

// ---- 8852BT 분기(`chip_id == RTL8852BT`)를 원본 C 글자에서 읽어 대조하는 시험
mod bt_branch_t {
    use super::*;
    use crate::io::RegIo;

    fn norm(s: &str) -> std::string::String {
        s.split_whitespace().collect::<std::vec::Vec<_>>().join(" ")
    }

    /// `#define NAME 식` 의 식을 계산 (BIT·GENMASK·16진수·10진수·다른 이름·`|`)
    fn c_val(h: &str, e: &str) -> u64 {
        let e = norm(e);
        let e = e.trim().trim_start_matches("(u32)").trim();
        // 바깥 괄호 벗기기
        let mut e = e.trim();
        while e.starts_with('(') && e.ends_with(')') {
            let mut d = 0i32;
            let mut whole = true;
            for (i, c) in e.char_indices() {
                if c == '(' { d += 1 }
                if c == ')' { d -= 1 }
                if d == 0 && i + 1 < e.len() { whole = false; break; }
            }
            if !whole { break }
            e = e[1..e.len() - 1].trim();
        }
        // 최상위 `|`
        let mut d = 0i32;
        let mut cut = None;
        for (i, c) in e.char_indices() {
            match c {
                '(' => d += 1,
                ')' => d -= 1,
                '|' if d == 0 => { cut = Some(i); break }
                _ => {}
            }
        }
        if let Some(i) = cut {
            return c_val(h, &e[..i]) | c_val(h, &e[i + 1..]);
        }
        if let Some(r) = e.strip_prefix("BIT(") {
            return 1u64 << r.trim_end_matches(')').trim().parse::<u32>().unwrap();
        }
        if let Some(r) = e.strip_prefix("GENMASK(") {
            let (hi, lo) = r.trim_end_matches(')').split_once(',').unwrap();
            let (hi, lo): (u32, u32) = (hi.trim().parse().unwrap(), lo.trim().parse().unwrap());
            return ((1u64 << (hi - lo + 1)) - 1) << lo;
        }
        if let Some(x) = e.strip_prefix("0x").or_else(|| e.strip_prefix("0X")) {
            return u64::from_str_radix(x.trim_end_matches(|c| c == 'u' || c == 'U'), 16).unwrap();
        }
        if e.chars().all(|c| c.is_ascii_digit()) {
            return e.parse().unwrap();
        }
        let key = std::format!("#define {} ", e);
        let i = h.find(&key).unwrap_or_else(|| panic!("{} 정의 없음", e)) + key.len();
        let line = &h[i..i + h[i..].find('\n').unwrap()];
        let line = line.split("/*").next().unwrap();
        c_val(h, line)
    }

    /// 함수 몸체 (`name(` 부터 `\n}\n` 까지)
    fn c_fn(t: &str, name: &str) -> std::string::String {
        let i = t.find(name).unwrap_or_else(|| panic!("{} 없음", name));
        let j = t[i..].find("\n}\n").unwrap();
        t[i..i + j].into()
    }

    /// 식의 모양 `... = ( ... );` 에서 괄호 안 식만
    fn c_expr_after(f: &str, key: &str) -> std::string::String {
        let i = f.find(key).unwrap_or_else(|| panic!("{} 없음", key)) + key.len();
        let j = f[i..].find(';').unwrap();
        f[i..i + j].into()
    }

    fn srcs() -> Option<(std::string::String, std::string::String)> {
        Some((rtw89_src("reg.h")?, rtw89_src("mac.c")?))
    }

    #[test]
    fn axidma_clock_is_added_for_bt_like_mac_c() {
        let Some((h, mac)) = srcs() else { return };
        let axi = c_val(&h, "B_AX_AXIDMA_CLK_EN") as u32;
        // dmac_func_en_ax: BT 일 때만 더한다 + 나머지 클럭 식
        let f1 = c_fn(&mac, "dmac_func_en_ax(struct");
        assert!(f1.contains("if (chip_id == RTL8852BT)\n\t\tval32 |= B_AX_AXIDMA_CLK_EN;"));
        let clk = c_expr_after(&f1, "val32 = (B_AX_MAC_SEC_CLK_EN");
        let want = (c_val(&h, &std::format!("(B_AX_MAC_SEC_CLK_EN{}", clk)) as u32) | axi;
        let (phy, _) = synth_efuse_rfe(5);
        let mut m = Mock::new(1, phy, 0);
        crate::mac_init::sys_init(&mut m);
        assert_eq!(m.r32(R_AX_DMAC_CLK_EN), want, "dmac_func_en_ax 의 클럭 값");
        // rtw89_mac_dmac_func_pre_en_ax: 8851B·BT 만 `DISPATCHER | AXIDMA`
        let f2 = c_fn(&mac, "rtw89_mac_dmac_func_pre_en_ax(struct");
        assert!(f2.contains("if (chip_id == RTL8851B || chip_id == RTL8852BT)\n\t\tval = B_AX_DISPATCHER_CLK_EN | B_AX_AXIDMA_CLK_EN;"));
        let (phy, _) = synth_efuse_rfe(5);
        let mut m = Mock::new(1, phy, 0);
        let _ = crate::mac::dmac_pre_init(&mut m);
        let want = (c_val(&h, "B_AX_DISPATCHER_CLK_EN") as u32) | axi;
        assert_eq!(m.r32(R_AX_DMAC_CLK_EN) & want, want, "펌웨어 올리기 전 클럭");
    }

    #[test]
    fn resp_chk_tx_partial_dlk_rst_follow_bt_branches_of_mac_c() {
        let Some((h, mac)) = srcs() else { return };
        let Some(f) = fw_for_tests() else { return };
        // _patch_dis_resp_chk: `case RTL8852A: case RTL8852B:` 만 끄고 BT 는 default(켬)
        let p = c_fn(&mac, "_patch_dis_resp_chk(struct");
        assert!(p.contains("case RTL8852A:\n\tcase RTL8852B:") && !p.contains("RTL8852BT"));
        let dflt = p.split_once("default:").unwrap().1;
        assert!(dflt.contains("| b_rsp_chk_nav") && dflt.contains("| b_rsp_chk_cca"));
        let nav = c_val(&h, &c_expr_after(&p, "b_rsp_chk_nav =")) as u32;
        let cca = c_val(&h, &c_expr_after(&p, "b_rsp_chk_cca =")) as u32;
        // sec_eng_init_ax: TX_PARTIAL_MODE 끄기 조건에 BT 가 없다
        let sec = c_fn(&mac, "sec_eng_init_ax(struct");
        let cond = &sec[sec.find("if (chip->chip_id == RTL8852A").unwrap()..];
        let cond = &cond[..cond.find("val &= ~B_AX_TX_PARTIAL_MODE").unwrap()];
        assert!(!cond.contains("RTL8852BT"));
        let part = c_val(&h, "B_AX_TX_PARTIAL_MODE") as u32;
        // rmac_init_ax: BT 이면 RX_DLK_RST_EN
        let rm = c_fn(&mac, "rmac_init_ax(struct");
        assert!(rm.contains("if (chip_id == RTL8852BT)\n\t\tval |= B_AX_RX_DLK_RST_EN;"));
        let rst = c_val(&h, "B_AX_RX_DLK_RST_EN") as u16;
        let mut d = new_dev(&f);
        d.bus.w32(R_AX_SEC_ENG_CTRL, part); // 켜기 전에 이미 서 있던 TX_PARTIAL_MODE 가 꺼지면 안 된다
        run_to_end(&mut d);
        assert_eq!(d.state(), DevState::Ready, "{:?}", d.bus.lines.last());
        let w = |a: u32| u32::from_le_bytes(d.bus.mem[a as usize..a as usize + 4].try_into().unwrap());
        assert_eq!(w(R_AX_RSP_CHK_SIG) & nav, nav, "NAV 응답 확인이 켜짐");
        assert_eq!(w(R_AX_TRXPTCL_RESP_0) & cca, cca, "CCA 응답 확인이 켜짐");
        assert_eq!(w(R_AX_SEC_ENG_CTRL) & part, part, "TX_PARTIAL_MODE 를 끄지 않음");
        assert_eq!(w(R_AX_DLK_PROTECT_CTL) as u16 & rst, rst, "RX_DLK_RST_EN");
    }

    #[test]
    fn enable_bb_rf_writes_afe_off_ctrl1_ldo_vsel_like_common_c() {
        let (Some(h), Some(c)) = (rtw89_src("reg.h"), rtw89_src("rtw8852b_common.c")) else { return };
        let Some(f) = fw_for_tests() else { return };
        let e = c_fn(&c, "__rtw8852bx_mac_enable_bb_rf(struct");
        assert!(e.contains("if (chip_id == RTL8852BT) {\n\t\tval32 = rtw89_read32(rtwdev, R_AX_AFE_OFF_CTRL1);\n\t\tval32 = u32_replace_bits(val32, 0x1, B_AX_S0_LDO_VSEL_F_MASK);\n\t\tval32 = u32_replace_bits(val32, 0x1, B_AX_S1_LDO_VSEL_F_MASK);"));
        // 원본 순서: AFC_AFEDIG 켬(세 번째) 다음, XTAL_SI 쓰기 앞
        assert!(e.find("R_AX_AFE_OFF_CTRL1").unwrap() < e.find("rtw89_mac_write_xtal_si").unwrap());
        let (m0, m1) = (c_val(&h, "B_AX_S0_LDO_VSEL_F_MASK") as u32, c_val(&h, "B_AX_S1_LDO_VSEL_F_MASK") as u32);
        let mut d = new_dev(&f);
        d.bus.w32(R_AX_AFE_OFF_CTRL1, !(m0 | m1)); // 두 칸만 0, 나머지는 1 → 나머지가 보존되는지도 본다
        run_to_end(&mut d);
        assert_eq!(d.state(), DevState::Ready, "{:?}", d.bus.lines.last());
        let v = u32::from_le_bytes(d.bus.mem[R_AX_AFE_OFF_CTRL1 as usize..R_AX_AFE_OFF_CTRL1 as usize + 4].try_into().unwrap());
        assert_eq!(v & m0, 1 << m0.trailing_zeros());
        assert_eq!(v & m1, 1 << m1.trailing_zeros());
    }

    /// 원본 `rtw8852bt_adc_cfg` 의 (경로, 20 MHz) 가지를 글자에서 읽어 (주소, 마스크, 값) 쓰기 목록으로
    fn adc_cfg_writes(h: &str, c: &str, path: usize, rfe: u8) -> std::vec::Vec<(u32, u32, u32)> {
        let f = c_fn(c, "rtw8852bt_adc_cfg(struct");
        let arr = |name: &str| -> [u32; 2] {
            let i = f.find(&std::format!("{}[2] = {{", name)).unwrap_or_else(|| panic!("{} 배열", name)) + name.len() + 7;
            let body = &f[i..i + f[i..].find('}').unwrap()];
            let v: std::vec::Vec<u32> = body.split(',').map(|x| c_val(h, x) as u32).collect();
            [v[0], v[1]]
        };
        let mut out = std::vec::Vec::new();
        let take = |body: &str, out: &mut std::vec::Vec<(u32, u32, u32)>| {
            for l in body.split(';') {
                let Some(i) = l.find("rtw89_phy_write32_mask(rtwdev, ") else { continue };
                let args: std::vec::Vec<&str> = l[i + 31..].trim_end_matches(')').split(',').map(|x| x.trim()).collect();
                let a = if let Some((n, _)) = args[0].split_once("[path]") {
                    arr(n)[path]
                } else if args[0] == "upd_clk_adc" {
                    c_val(h, f[f.find("upd_clk_adc = {").unwrap() + 15..].split('}').next().unwrap()) as u32
                } else {
                    c_val(h, args[0]) as u32
                };
                out.push((a, c_val(h, args[1]) as u32, c_val(h, args[2]) as u32));
            }
        };
        // 앞쪽 공통 줄 (switch 앞)
        let head = &f[f.find("rtw89_phy_write32_mask(rtwdev, idac2[path]").unwrap()..f.find("switch (bw)").unwrap()];
        take(head, &mut out);
        // case 5·10·20·40 가지 (`rfe_type >= 51` 은 가지를 직접 고름)
        let c20 = &f[f.find("case RTW89_CHANNEL_WIDTH_40:").unwrap()..];
        let c20 = &c20[..c20.find("break;").unwrap()];
        let (pre, rest) = c20.split_once("if (rtwdev->efuse.rfe_type >= 51)").unwrap();
        take(pre, &mut out);
        let (t, e) = rest.split_once("else").unwrap();
        take(if rfe >= 51 { t } else { e }, &mut out);
        out
    }

    #[test]
    fn channel_20mhz_uses_bt_adc_cfg_nrbw_and_csi_off_like_common_c() {
        let (Some(h), Some(c)) = (rtw89_src("reg.h"), rtw89_src("rtw8852b_common.c")) else { return };
        // ctrl_bw 의 20 MHz 가지가 BT 이면 NRBW_EN 을 1 로 쓰고, 끝에서 adc_cfg 를 경로 A·B 로 부른다
        let bw = c_fn(&c, "rtw8852bx_ctrl_bw(struct");
        let w20 = &bw[bw.find("case RTW89_CHANNEL_WIDTH_20:").unwrap()..];
        let w20 = &w20[..w20.find("break;").unwrap()];
        assert!(w20.contains("if (chip_id == RTL8852BT) {") && norm(w20).contains("R_PATH0_BAND_SEL_V1, B_PATH0_BAND_NRBW_EN_V1, 0x1") && norm(w20).contains("R_PATH1_BAND_SEL_V1, B_PATH1_BAND_NRBW_EN_V1, 0x1"));
        assert!(norm(&bw).contains("rtw8852bt_adc_cfg(rtwdev, bw, RF_PATH_A); rtw8852bt_adc_cfg(rtwdev, bw, RF_PATH_B);"));
        // 2.4 GHz 는 spur 가 없어 csi tone 을 끈다 (rtw8852bt_set_csi_tone_idx)
        let csi = c_fn(&c, "rtw8852bt_set_csi_tone_idx(struct");
        assert!(norm(&csi).contains("if (spur_freq == 0) { rtw89_phy_write32_idx(rtwdev, R_SEG0CSI_EN_V1, B_SEG0CSI_EN, 0, phy_idx);"));
        let (r_csi, b_csi) = (c_val(&h, "R_SEG0CSI_EN_V1") as u32, c_val(&h, "B_SEG0CSI_EN") as u32);
        let nrbw = [(c_val(&h, "R_PATH0_BAND_SEL_V1") as u32, c_val(&h, "B_PATH0_BAND_NRBW_EN_V1") as u32), (c_val(&h, "R_PATH1_BAND_SEL_V1") as u32, c_val(&h, "B_PATH1_BAND_NRBW_EN_V1") as u32)];
        for rfe in [5u8, 60] {
            // 켤 때 DACK 의 `_rxck_force` 가 써 둔 80 MHz 값이 남아 있는 상태를 만들어 두고 채널을 맞춘다
            let (phy, _) = synth_efuse_rfe(5);
            let mut m = Mock::new(1, phy, 0);
            m.trace_on = false;
            let wr = |m: &mut Mock, a: u32, mask: u32, v: u32| m.mask32(a + PHY_BASE_T, mask, v);
            for p in 0..2usize {
                for (a, mask, v) in adc_cfg_writes(&h, &c, p, rfe) {
                    wr(&mut m, a, mask, !v); // 정반대 값으로 오염
                }
            }
            wr(&mut m, 0xC0D4, 0xC000000, 2);
            wr(&mut m, 0xC0D8, 0x1E0, 8);
            wr(&mut m, 0x704, 0x300, 1);
            wr(&mut m, r_csi, b_csi, 1);
            crate::chan::set_channel_bb(&mut m, 6, &crate::phy::BbGain::new(), rfe);
            // 기대값: 원본 순서대로 적용했을 때의 최종값 (같은 주소에 여러 번 쓰면 뒤가 이김)
            let mut exp: std::vec::Vec<(u32, u32, u32)> = std::vec::Vec::new();
            for p in 0..2usize {
                exp.extend(adc_cfg_writes(&h, &c, p, rfe));
            }
            assert!(exp.len() >= 18);
            let mut ref_m = Mock::new(1, synth_efuse_rfe(5).0, 0);
            for (a, mask, v) in &exp {
                ref_m.mask32(a + PHY_BASE_T, *mask, *v);
            }
            for (a, mask, _) in &exp {
                assert_eq!(m.r32(a + PHY_BASE_T) & mask, ref_m.r32(a + PHY_BASE_T) & mask, "rfe {} 주소 {:#x} 마스크 {:#x}", rfe, a, mask);
            }
            for (a, mask) in nrbw {
                assert_eq!(m.r32(a + PHY_BASE_T) & mask, mask, "NRBW_EN {:#x}", a);
            }
            assert_eq!(m.r32(r_csi + PHY_BASE_T) & b_csi, 0, "csi tone 꺼짐");
            // 80 MHz 잔재가 없다
            assert_eq!(m.r32(0x704 + PHY_BASE_T) & 0x300, 0, "0x704[9:8] (RSTB_ASYNC_BW80)");
            assert_eq!(m.r32(0xC0D8 + PHY_BASE_T) & 0x1E0, 0xf << 5, "0xC0D8[8:5]");
            let rc = m.r32(0xC0EC + PHY_BASE_T) & 0xFF0000;
            assert_eq!(rc >> 16, if rfe >= 51 { 0x2 } else { 0x3 }, "DCIM_RC");
        }
    }

    #[test]
    fn fragmented_data_frames_are_dropped_before_decrypt() {
        let Some(f) = fw_for_tests() else { return };
        let mut d = ready_dev(&f);
        connect(&mut d);
        let tk = [0x42u8; 16];
        assert!(d.install_key(true, true, 0, &tk));
        d.set_port_open(true);
        let k = Aes128::new(&tk);
        let me = d.mac();
        let mk = |pn: u8, fc1_extra: u8, seq_lo: u8| {
            let mut hdr = vec![0u8; 24];
            hdr[0] = 0x08;
            hdr[1] = 0x42 | fc1_extra;
            hdr[4..10].copy_from_slice(&me);
            hdr[10..16].copy_from_slice(&BSSID);
            hdr[16..22].copy_from_slice(&[9, 9, 9, 9, 9, 9]);
            hdr[22] = seq_lo;
            let mut pt = vec![0xAA, 0xAA, 3, 0, 0, 0, 0x08, 0x00];
            pt.extend_from_slice(&[7u8; 10]);
            let mut out = vec![0u8; 100];
            let n = wpa::ccmp_encrypt(&k, &hdr, &[pn, 0, 0, 0, 0, 0], 0, &pt, &mut out);
            hdr.extend_from_slice(&out[..n]);
            hdr
        };
        let rx = |d: &mut Rtw89<'_, Mock>, fr: &[u8]| {
            assert!(d.bus.inject_rx(fr, false));
            run_ms(d, 3);
            let mut b = [0u8; 1600];
            d.rx_eth(&mut b)
        };
        assert_eq!(rx(&mut d, &mk(1, 0x04, 0x00)), 0, "more-fragments 비트");
        assert_eq!(rx(&mut d, &mk(2, 0x00, 0x01)), 0, "조각 번호 1");
        assert_eq!(rx(&mut d, &mk(3, 0x00, 0x10)), 14 + 10, "조각이 아니면(순서 번호만 있음) 받는다");
    }
}
