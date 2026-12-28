// made in Kim.T.W. 수정일 : 2026-12-20
//! 호스트 시험: 가짜 칩으로 (1) 전원 켜기 표(`rtw8852a_pwron`)를 원본 .c 에서 따로 다시 읽어 쓰기 순서·값을 비교, (2) efuse 해석, (3) 실제 펌웨어 파일 머리 해석,
//! (4) 가짜 칩이 "살아남" 에 이르는지를 본다. 실제 칩이 아니므로 **레지스터 값의 뜻**까지 맞다는 증거는 아니다 — 순서·모양만 본다.

extern crate std;
use std::collections::HashMap;
use std::string::{String, ToString};
use std::vec;
use std::vec::Vec;

use crate::dev::*;
use crate::efuse::*;
use crate::fw;
use crate::io::{Bus, LogSink};
use crate::pci::*;
use crate::pwr::{self, PwrCtx};
use crate::regs::*;
use crate::rfk::Rfk;
use crate::rfk_golden::*;

const DMA_BASE: u64 = 0x1000_0000;
const PHY_BASE_T: u32 = 0x1_0000;

/// 교정 시험이 보는 쓰기 기록 (PHY 기준 주소)
#[derive(Clone, Debug, PartialEq)]
enum Ev {
    /// BB 32비트 쓰기
    Bb { a: u32, old: u32, new: u32 },
    /// RF 직접 접근 칸 쓰기 (경로, RF 주소)
    Rf { p: u32, a: u32, old: u32, new: u32 },
}

/// 가짜 칩. **모든 필드·모형의 칸 위치는 원본 헤더에서 센 상수(regs.rs)를 쓴다.**
/// 관대한 곳(실제 칩과 다른 점): 기다리는 비트를 곧바로 맞춰 준다, 보낸 프레임은 늘 곧바로 가져간다, RF·BB 레지스터는 그냥 기억 칸이다(쓰고 읽으면 같은 값),
/// 간접 접근 창(`R_AX_INDIR_ACCESS_ENTRY`)도 기억 칸이다, 전력 켜기 표의 "기다림" 줄은 표를 읽은 시험이 알려 준 주소·비트를 곧바로 맞춰 준다.
struct Mock {
    mem: Vec<u8>,
    writes: Vec<(u8, u32, u32)>,
    log_writes: bool,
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
    /// 3단계: 칩이 가져간 TX 프레임 (링 번호 0 = 데이터 ACH0, 8 = 관리 CH8)과 하드웨어 위치, 받기 쪽 하드웨어 위치
    txf: Vec<(usize, Vec<u8>)>,
    tx_hw: [u16; 13],
    rx_hw: u16,
    /// 참이면 TX 링을 칩이 가져가지 않는다 (링이 찬 경우 시험)
    tx_stall: bool,
    /// 시험용 고장: 2단계에서 펌웨어가 H2C 를 안 가져감 / NCTL 이 4 가 안 됨 / 스케줄러 초기화가 안 끝남
    fw_stall: bool,
    nctl_bad: bool,
    ss_bad: bool,
    /// 송신 세기 칸(MAC 0xD200~0xD3FF)에 쓴 값을 칩이 버린다 (되읽기 불일치 시험)
    drop_pwr: bool,
    /// 전력 켜기 표의 기다림 줄: (주소, 마스크, 값) — 읽을 때 곧바로 맞춰 준다. 비어 있으면 맞추지 않는다 (시간 초과 시험)
    poll_fix: Vec<(u32, u8, u8)>,
    /// 참이면 "시스템 전원 준비" 비트를 칩이 안 세운다 (전원 켜기 기다림 시간 초과 시험)
    pwr_stuck: bool,
    /// 이 시각(µs) 전에는 전원 준비 비트를 세워 주지 않는 느린 칩
    pwr_delay_us: u64,
    trace_on: bool,
    trace: Vec<Ev>,
    /// 참이면 교정 완료 비트를 끝내 안 세운다
    rfk_stuck: bool,
    /// 참이면 PHY 영역(0x1_0000 이상) 읽기가 전부 0xFFFFFFFF
    phy_ff: bool,
    /// 모든 1바이트 읽기가 0xFF (기다림이 영영 안 끝나는 칩 흉내가 아니라 "빈 칸" 흉내)
    ff_bytes: bool,
}

impl Mock {
    fn new(cv: u8, efuse: Vec<u8>, expect_dl: usize) -> Self {
        Mock {
            mem: vec![0; 0x5_0000],
            writes: Vec::new(),
            log_writes: false,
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
            tx_hw: [0; 13],
            rx_hw: 0,
            tx_stall: false,
            fw_stall: false,
            nctl_bad: false,
            ss_bad: false,
            drop_pwr: false,
            poll_fix: Vec::new(),
            ff_bytes: false,
            pwr_stuck: false,
            pwr_delay_us: 0,
            trace_on: false,
            trace: Vec::new(),
            rfk_stuck: false,
            phy_ff: false,
        }
    }

    fn rd(&mut self, a: u32, n: usize) -> u32 {
        if self.dead || (self.phy_ff && a >= PHY_BASE_T && a < PHY_BASE_T + 0x1_0000) {
            return u32::MAX >> (32 - 8 * n);
        }
        if n == 1 {
            if self.ff_bytes {
                return 0xFF;
            }
            for k in 0..self.poll_fix.len() {
                let (pa, m, v) = self.poll_fix[k];
                if pa == a {
                    let o = &mut self.mem[a as usize];
                    *o = (*o & !m) | (v & m);
                }
            }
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
            // 8852A: cv <= CBV 이면 이 레지스터로 CAV/CBV 를 가른다 (CAV = 0xDEADBEEF)
            R_AX_GPIO0_7_FUNC_SEL => w = if self.cv == 0 { RTW89_R32_DEAD } else { 0 },
            R_AX_SYS_PW_CTRL => w = if self.pwr_stuck || self.now_us < self.pwr_delay_us { w & !(B_AX_RDY_SYSPWR | B_AX_APFN_ONMAC) } else { (w | B_AX_RDY_SYSPWR) & !B_AX_APFN_ONMAC },
            R_AX_WDE_INI_STATUS | R_AX_PLE_INI_STATUS => w = 3,
            R_AX_PCIE_INIT_CFG1 => w &= !B_AX_RST_BDRAM,
            R_AX_PCIE_DMA_BUSY1 | R_AX_PCIE_DMA_BUSY2 => w = 0,
            // 2단계: 가짜 칩은 기다리는 비트를 곧바로 맞춰 준다 (실제 칩이 늦게 맞추는 경우는 시험하지 못함)
            R_AX_SS_CTRL => {
                if !self.ss_bad {
                    w |= B_AX_SS_INIT_DONE_1
                }
            }
            R_AX_ADDR_CAM_CTRL => w &= !B_AX_ADDR_CAM_CLR,
            x if x == PHY_BASE_T + 0x8080 => w = if self.nctl_bad { 0 } else { 4 },
            x if x >= PHY_BASE_T && !self.rfk_stuck => {
                // 교정 완료 비트: 원본이 기다리는 주소(`rtw8852a_rfk.c` 의 `read_poll_timeout_atomic`)를 곧바로 맞춰 준다. 실제 칩이 언제 세우는지는 모른다.
                let off = x - PHY_BASE_T;
                let bits = match off {
                    0x1e00 | 0x3e00 => 1,
                    0x5e28 | 0x5e78 | 0x7e28 | 0x7e78 => 1 << 15,
                    0x5e48 | 0x5e98 | 0x7e48 | 0x7e98 => 1 << 17,
                    // NCTL 원샷 완료: 0xbff8 의 낮은 바이트 = 0x55
                    0xbff8 => 0x55,
                    // RCK 완료: RF 0x1c 의 BIT(3) (직접 접근 칸 = 기준 + 주소 × 4)
                    o if o == 0xc000 + (0x1c << 2) || o == 0xd000 + (0x1c << 2) => 1 << 3,
                    // LOK 결과: 코어 I·Q 가 범위(2..=0x1d) 안인 값 (RR_TXMO = RF 0x58)
                    o if o == 0xc000 + (0x58 << 2) || o == 0xd000 + (0x58 << 2) => (0x10 << 15) | (0x10 << 10),
                    _ => 0,
                };
                w = if off == 0xbff8 { (w & !0xFF) | 0x55 } else { w | bits };
            }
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
            R_AX_CH8_TXBD_IDX => w = (w & 0xFFFF) | (u32::from(self.tx_hw[8]) << 16),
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
        if self.trace_on && n == 4 && a >= PHY_BASE_T {
            let old = u32::from_le_bytes(self.mem[a as usize..a as usize + 4].try_into().unwrap());
            let off = a - PHY_BASE_T;
            if (0xc000..0xe000).contains(&off) {
                let base = if off >= 0xd000 { 0xd000 } else { 0xc000 };
                self.trace.push(Ev::Rf { p: (base - 0xc000) >> 12, a: (off - base) >> 2, old, new: v });
            } else {
                self.trace.push(Ev::Bb { a: off, old, new: v });
            }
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
        if a == R_AX_EFUSE_CTRL && n == 4 {
            let addr = ((v & B_AX_EF_ADDR_MASK) >> crate::io::ffs(B_AX_EF_ADDR_MASK)) as usize;
            let d = self.efuse.get(addr).copied().unwrap_or(0xFF);
            let out = (v & !0xFF) | u32::from(d) | B_AX_EF_RDY;
            self.mem[a as usize..a as usize + 4].copy_from_slice(&out.to_le_bytes());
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
        for ring in [0usize, 8] {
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
        let o = OFF_TXBD + FWCMD_RING * TXBD_NUM * 8 + i * 8;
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
// 기준은 원본 `rtw8852a.c` 의 표 `rtw8852a_pwron`·`rtw8852a_pwroff` 와 `mac.h` 의 정의다. 만드는 쪽(`tools/gen_pwr.py`)과 **따로**, 이 시험이 러스트로 원본 텍스트를 다시 읽는다.
#[derive(Clone, Copy, Debug)]
struct PwrRow {
    addr: u32,
    cv: u8,
    intf: u8,
    cmd: u8,
    msk: u8,
    val: u8,
}

/// `#define 이름 값` 을 모은다 (한 줄짜리만)
fn c_defines(h: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for l in h.lines() {
        let l = l.trim_start();
        if let Some(r) = l.strip_prefix("#define") {
            let r = r.trim_start();
            let (n, v) = r.split_once(|c: char| c.is_whitespace()).unwrap_or((r, ""));
            let v = v.split("/*").next().unwrap().trim();
            if !n.contains('(') && !v.is_empty() {
                m.entry(n.to_string()).or_insert_with(|| v.to_string());
            }
        }
    }
    m
}

/// 아주 작은 C 식 계산기: `|` 로 이은 `BIT(n)`·숫자·이름
fn c_eval(e: &str, d: &HashMap<String, String>) -> u32 {
    let mut acc = 0u32;
    for part in e.split('|') {
        let p = part.trim();
        let v = if let Some(n) = p.strip_prefix("BIT(").and_then(|x| x.strip_suffix(')')) {
            1u32 << n.trim().parse::<u32>().expect("BIT 번호")
        } else if let Some(h) = p.strip_prefix("0x") {
            u32::from_str_radix(h, 16).expect("hex")
        } else if p.chars().all(|c| c.is_ascii_digit()) {
            p.parse().expect("숫자")
        } else {
            c_eval(d.get(p).unwrap_or_else(|| panic!("정의 없음: {}", p)), d)
        };
        acc |= v;
    }
    acc
}

/// 원본 표 하나를 읽는다. 쉼표는 괄호 밖에서만 자른다. 일곱 칸: 주소, cv, 연결, 기준, 명령, 마스크, 값
fn parse_pwr_table(src: &str, defs: &HashMap<String, String>, name: &str) -> Vec<PwrRow> {
    let head = std::format!("{}[] = {{", name);
    let s = src.find(&head).unwrap_or_else(|| panic!("{} 없음", name)) + head.len();
    let e = s + src[s..].find("\n};").expect("끝");
    let mut rows = Vec::new();
    for ent in src[s..e].split('{').skip(1) {
        let body = ent.split('}').next().unwrap();
        let mut f: Vec<String> = Vec::new();
        let (mut depth, mut cur) = (0i32, String::new());
        for c in body.chars() {
            match c {
                '(' => {
                    depth += 1;
                    cur.push(c)
                }
                ')' => {
                    depth -= 1;
                    cur.push(c)
                }
                ',' if depth == 0 => {
                    f.push(cur.trim().to_string());
                    cur.clear()
                }
                _ => cur.push(c),
            }
        }
        if !cur.trim().is_empty() {
            f.push(cur.trim().to_string());
        }
        assert_eq!(f.len(), 7, "{:?}", f);
        rows.push(PwrRow {
            addr: c_eval(&f[0], defs),
            cv: c_eval(&f[1], defs) as u8,
            intf: c_eval(&f[2], defs) as u8,
            cmd: c_eval(&f[4], defs) as u8,
            msk: c_eval(&f[5], defs) as u8,
            val: c_eval(&f[6], defs) as u8,
        });
    }
    rows
}

fn pwr_src() -> Option<(String, HashMap<String, String>)> {
    let c = rtw89_src("rtw8852a.c")?;
    let h = rtw89_src("mac.h")?;
    Some((c, c_defines(&h)))
}

/// 가짜 칩에 "기다림 줄을 곧바로 맞춰 줘" 를 알리고, 기대하는 (폭, 주소) 쓰기 순서·값을 만든다
fn expect_seq(rows: &[PwrRow], cv: u8) -> (Vec<(u8, u32)>, Vec<(u32, u8, u8)>, Vec<Option<u8>>) {
    let mut order = Vec::new();
    let mut fix = Vec::new();
    let mut vals = Vec::new();
    let mut sim: HashMap<u32, u8> = HashMap::new();
    for r in rows {
        if r.cmd == 3 {
            break;
        }
        if r.intf & 0x04 == 0 || r.cv & (1u8 << cv) == 0 {
            continue;
        }
        match r.cmd {
            0 => {
                let old = *sim.get(&r.addr).unwrap_or(&0);
                let nv = (old & !r.msk) | (r.val & r.msk);
                sim.insert(r.addr, nv);
                order.push((1u8, r.addr));
                // SYS_PW_CTRL 낱말(0x4~0x7)은 가짜 칩이 읽을 때마다 고쳐 주므로 값은 비교하지 않는다
                vals.push(if r.addr & !3 == R_AX_SYS_PW_CTRL { None } else { Some(nv) });
            }
            1 => {
                fix.push((r.addr, r.msk, r.val));
                let old = *sim.get(&r.addr).unwrap_or(&0);
                sim.insert(r.addr, (old & !r.msk) | (r.val & r.msk));
            }
            c => panic!("표에 없던 명령 {}", c),
        }
    }
    (order, fix, vals)
}

fn pwr_on_for(cv: u8) -> (Mock, Vec<(u8, u32)>, Vec<Option<u8>>) {
    let (c, d) = pwr_src().expect("원본 .c·mac.h 가 있어야 한다");
    let rows = parse_pwr_table(&c, &d, "rtw8852a_pwron");
    let (order, fix, vals) = expect_seq(&rows, cv);
    let mut m = Mock::new(cv, Vec::new(), 0);
    m.log_writes = true;
    m.poll_fix = fix;
    pwr::pwr_on(&mut m, &PwrCtx { cv }).expect("pwr_on");
    (m, order, vals)
}

#[test]
fn power_on_write_order_matches_linux_table_for_every_chip_version() {
    if pwr_src().is_none() {
        std::eprintln!("건너뜀: 원본 소스 없음");
        return;
    }
    for cv in [0u8, 1, 2] {
        let (m, want, vals) = pwr_on_for(cv);
        let got: Vec<(u8, u32)> = m.writes.iter().map(|w| (w.0, w.1)).collect();
        assert_eq!(got.len(), want.len(), "cv {} 쓰기 횟수", cv);
        for (i, (g, w)) in got.iter().zip(want.iter()).enumerate() {
            assert_eq!(g, w, "cv {} {}번째 쓰기", cv, i);
            if let Some(v) = vals[i] {
                assert_eq!(m.writes[i].2 as u8, v, "cv {} {}번째 쓰기 값", cv, i);
            }
        }
    }
}

#[test]
fn power_table_has_no_delay_rows_and_pcie_rows_exist() {
    let Some((c, d)) = pwr_src() else { return };
    for name in ["rtw8852a_pwron", "rtw8852a_pwroff"] {
        let rows = parse_pwr_table(&c, &d, name);
        assert!(rows.iter().all(|r| r.cmd != 2), "{} 에 기다림(DELAY) 줄이 생겼다 — pwr.rs 가 못 한다", name);
        assert!(rows.iter().any(|r| r.intf & 4 != 0));
        assert_eq!(rows.last().unwrap().cmd, 3, "{} 끝 표시", name);
    }
}

#[test]
fn generated_power_tables_equal_independent_reread() {
    use crate::pwr_tables::*;
    let Some((c, d)) = pwr_src() else { return };
    for (name, tbl) in [("rtw8852a_pwron", &PWR_ON[..]), ("rtw8852a_pwroff", &PWR_OFF[..])] {
        let rows = parse_pwr_table(&c, &d, name);
        assert_eq!(rows.len(), tbl.len(), "{} 줄 수", name);
        for (i, (r, g)) in rows.iter().zip(tbl.iter()).enumerate() {
            assert_eq!((u32::from(g.0), g.1, g.2, g.3, g.4, g.5), (r.addr, r.cv, r.intf, r.cmd, r.msk, r.val), "{} {}번째 줄", name, i);
        }
    }
    assert_eq!((PWR_ON_ROWS, PWR_OFF_ROWS), (25, 18));
}

#[test]
fn power_off_runs_its_table() {
    let Some((c, d)) = pwr_src() else { return };
    let rows = parse_pwr_table(&c, &d, "rtw8852a_pwroff");
    let (order, fix, _) = expect_seq(&rows, 1);
    let mut m = Mock::new(1, Vec::new(), 0);
    m.log_writes = true;
    m.poll_fix = fix;
    pwr::pwr_off(&mut m, 1).expect("pwr_off");
    let got: Vec<(u8, u32)> = m.writes.iter().map(|w| (w.0, w.1)).collect();
    assert_eq!(got, order);
}

/// 적대 시험: 기다림이 영영 안 끝나는 칩·죽은 칩·빈 칸(0xFF) 칩에서도 30 초 안에 오류로 끝난다 (패닉·무한 반복 없음)
#[test]
fn power_on_adversarial_chips_end_in_time_with_error() {
    if pwr_src().is_none() {
        return;
    }
    // 기다림을 맞춰 주지 않는 칩 (poll_fix 없음, 전원 준비 비트도 안 섬)
    let mut m = Mock::new(1, Vec::new(), 0);
    m.pwr_stuck = true;
    let t0 = m.now_us;
    let r = pwr::pwr_on(&mut m, &PwrCtx { cv: 1 });
    assert!(matches!(r, Err(pwr::PwrErr::Timeout(_))), "{:?}", r);
    assert!(m.now_us - t0 < 30_000_000, "{} µs", m.now_us - t0);
    // 죽은 칩 (모든 읽기 0xFF)
    let mut m = Mock::new(1, Vec::new(), 0);
    m.dead = true;
    let t0 = m.now_us;
    assert!(pwr::pwr_on(&mut m, &PwrCtx { cv: 1 }).is_err());
    assert!(m.now_us - t0 < 30_000_000);
    // 바이트 읽기만 0xFF
    let mut m = Mock::new(1, Vec::new(), 0);
    m.ff_bytes = true;
    let t0 = m.now_us;
    let _ = pwr::pwr_on(&mut m, &PwrCtx { cv: 1 });
    assert!(m.now_us - t0 < 30_000_000);
    // 알 수 없는 칩 판(7 을 넘는 값)에도 패닉 없이 (표의 cv 칸에 안 걸려 아무것도 안 쓰고 끝)
    let mut m = Mock::new(1, Vec::new(), 0);
    m.log_writes = true;
    assert!(pwr::pwr_on(&mut m, &PwrCtx { cv: 200 }).is_ok());
    assert!(m.writes.is_empty());
}

/// 느린 칩(전원 준비가 1.5 초 뒤에 서는 칩): 20 ms 로는 실패했을 일이 리눅스처럼 2 초 기다려 성공하고, 걸음마다 짧게 끝난다
#[test]
fn power_on_waits_up_to_two_seconds_in_short_steps() {
    if pwr_src().is_none() {
        return;
    }
    let mut m = Mock::new(1, Vec::new(), 0);
    m.pwr_delay_us = 1_500_000;
    let ctx = PwrCtx { cv: 1 };
    let mut st = pwr::PwrSeq::default();
    let mut steps = 0u32;
    let mut worst = 0u64;
    loop {
        let t = m.now_us;
        let r = pwr::pwr_on_step(&mut m, &ctx, &mut st);
        worst = worst.max(m.now_us - t);
        match r {
            Ok(true) => break,
            Ok(false) => m.delay_us(1000),
            Err(e) => panic!("느린 칩인데 실패 {:?} (steps {})", e, steps),
        }
        steps += 1;
        assert!(steps < 5000);
    }
    assert!(worst <= 500, "한 걸음이 {} µs", worst);
    assert!(m.now_us >= 1_500_000, "기다림이 20 ms 로 끝나면 안 된다");
}

/// 전원이 영영 안 서는 칩: 장치 전체에서 2 초 근처에 `FAIL_PWRON` 으로 끝나고(내장 복귀), 한 번의 poll 은 짧고, 30 초 감시 안이다
#[test]
fn power_on_stuck_chip_falls_back_within_watchdog() {
    if pwr_src().is_none() {
        return;
    }
    let mut m = Mock::new(1, Vec::new(), 0);
    m.pwr_stuck = true;
    let mut d = Rtw89::new(m, Files { fw: &[1, 2, 3] });
    d.begin();
    let t0 = d.bus.now_us;
    let mut worst = 0u64;
    let mut n = 0;
    while d.state() == DevState::Starting {
        let t = d.bus.now_us;
        d.poll();
        worst = worst.max(d.bus.now_us - t);
        d.bus.now_us += 1000;
        n += 1;
        assert!(n < 20_000, "끝나지 않음");
    }
    assert_eq!(d.state(), DevState::Failed(FAIL_PWRON));
    let spent = d.bus.now_us - t0;
    assert!((1_900_000..6_000_000).contains(&spent), "{} µs", spent);
    assert!(worst <= 6_500, "poll 한 번이 {} µs", worst);
}

#[test]
fn chip_version_split_between_cav_and_cbv_follows_gpio_register() {
    let mut m = Mock::new(0, Vec::new(), 0);
    assert_eq!(pwr::read_chip_ver(&mut m).0, pwr::CV_CAV);
    let mut m = Mock::new(1, Vec::new(), 0);
    assert_eq!(pwr::read_chip_ver(&mut m).0, pwr::CV_CBV);
    // CCV(2) 는 그대로
    let mut m = Mock::new(2, Vec::new(), 0);
    assert_eq!(pwr::read_chip_ver(&mut m).0, 2);
}

/// 적대 시험: 표에 없는 RFE 번호의 칩은 표 단계에서 오류 코드로 끝나(내장 드라이버로 되돌림) 패닉·무한 반복이 없다
#[test]
fn unknown_rfe_type_falls_back_without_hanging() {
    let Some(f) = fw_for_tests() else { return };
    for rfe in [0x77u8, 0x00, 0xFF] {
        let (phy, _) = synth_efuse_rfe(rfe);
        let m = Mock::new(1, phy, expect_dl(&f));
        let mut d = Rtw89::new(m, Files { fw: &f });
        d.begin();
        let t0 = d.bus.now_us;
        run_to_end(&mut d);
        assert!(d.bus.now_us - t0 < 30_000_000, "rfe {:#x}: {} µs", rfe, d.bus.now_us - t0);
        assert!(matches!(d.state(), DevState::Failed(_) | DevState::Ready), "rfe {:#x}", rfe);
    }
}

/// 8852A 의 CAV(cv 0) 칩은 담은 펌웨어 묶음에 맞는 항목이 없다 → 깨끗하게 실패(내장 드라이버로 되돌림)
#[test]
fn cav_chip_without_matching_firmware_fails_cleanly() {
    let Some(f) = fw_for_tests() else { return };
    let (phy, _) = synth_efuse_rfe(1);
    let m = Mock::new(0, phy, 0);
    let mut d = Rtw89::new(m, Files { fw: &f });
    d.begin();
    run_to_end(&mut d);
    assert!(matches!(d.state(), DevState::Failed(_)), "{:?} {:?}", d.state(), d.bus.lines.last());
}

/// 적대 시험: efuse 가 전부 0xFF·전부 0x00·반반·잡음인 칩으로 장치를 끝까지 돌려도 30 초 안에 Ready 나 오류 코드로 끝난다 (패닉·넘침·무한 반복 없음)
#[test]
fn hostile_efuse_devices_end_in_time_without_panic() {
    let Some(f) = fw_for_tests() else { return };
    let mut half = vec![0x00u8; 0x600];
    half[0x300..].fill(0xFF);
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("ff", vec![0xFF; 0x600]),
        ("00", vec![0x00; 0x600]),
        ("half", half),
        ("짧음", vec![0xFF; 3]),
        ("없음", Vec::new()),
        ("잡음", (0..0x600).map(|i| (i * 31 + 7) as u8).collect()),
    ];
    for (name, phy) in cases {
        let m = Mock::new(1, phy, expect_dl(&f));
        let mut d = Rtw89::new(m, Files { fw: &f });
        d.begin();
        let t0 = d.bus.now_us;
        run_to_end(&mut d);
        assert!(d.bus.now_us - t0 < 30_000_000, "{}: {} µs", name, d.bus.now_us - t0);
        assert!(matches!(d.state(), DevState::Failed(_) | DevState::Ready), "{}", name);
        // 어떤 efuse 든 송신 세기 계획은 12 dBm(MAC 단위 24) 이하
        assert!(d.chan.plan.cap_mac <= 24, "{}", name);
    }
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
    // 8852A 는 DAV 단계도 전력 보정 표지도 없다: 열·PA 바이어스 보정 칸은 phycap 에서 그대로 온다
    assert_eq!(e.info.thermal_trim, [0xFF, 0xFF]);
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
    for name in ["rtw8852a_fw.bin"] {
        let Some(f) = real_fw(name) else {
            std::eprintln!("건너뜀: {} 없음", name);
            continue;
        };
        seen += 1;
        for cv in [1u8, 2] {
            let suit = fw::mfw_select(&f, fw::TYPE_NORMAL, cv).expect("pick");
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
    let Some(f) = real_fw("rtw8852a_fw.bin") else {
        std::eprintln!("건너뜀: rtw8852a_fw.bin 없음");
        return;
    };
    let suit = fw::mfw_select(&f, fw::TYPE_NORMAL, 1).expect("pick");
    let info = fw::parse(suit, false).expect("parse");
    let expect: usize = info.sec[..info.section_num].iter().map(|s| s.len as usize).sum();
    let (phy, mac) = synth_efuse_rfe(1);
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
    let Some(f) = real_fw("rtw8852a_fw.bin") else { return };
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
    assert_eq!((BB_ROWS, RADIO_A_ROWS, RADIO_B_ROWS, NCTL_ROWS), (1267, 28869, 29126, 1036));
    assert_eq!(BB.len() + RADIO_A.len() + RADIO_B.len() + NCTL.len(), 1267 + 28869 + 29126 + 1036);
    // 처음·끝 줄 (C 소스 대조)
    assert_eq!(BB[0], [0xF0FF0001, 0]);
    assert_eq!(BB[1], [0xF03300FF, 1]);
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
    p.push("rtw8852a_table.c");
    let Ok(t) = std::fs::read_to_string(&p) else {
        std::eprintln!("건너뜀: C 소스 없음");
        return;
    };
    for (cn, rows) in [("phy_bb_regs", &BB[..]), ("phy_radioa_regs", &RADIO_A[..]), ("phy_radiob_regs", &RADIO_B[..]), ("phy_nctl_regs", &NCTL[..])] {
        let head = std::format!("rtw89_8852a_{}[] = {{", cn);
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
    real_fw("rtw8852a_fw.bin")
}

fn expect_dl(f: &[u8]) -> usize {
    let suit = fw::mfw_select(f, fw::TYPE_NORMAL, 1).expect("pick");
    let info = fw::parse(suit, false).expect("parse");
    info.sec[..info.section_num].iter().map(|s| s.len as usize).sum()
}

fn new_dev(f: &[u8]) -> Rtw89<'_, Mock> {
    let (phy, _) = synth_efuse_rfe(1);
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
            if ring != 8 || f.len() < 24 {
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
    let probes = d.bus.txf.iter().filter(|(r, f)| *r == 8 && f[0] == 0x40).count();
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
    // 조각 프레임: 복호가 맞는(MIC 정상) 첫 조각(more-fragments)·둘째 조각(조각 번호 1)은 위로 올리지 않고, PN 창도 움직이지 않는다
    let mkf = |pn: u8, fc1: u8, sc0: u8| {
        let mut hdr = vec![0u8; 24];
        hdr[0] = 0x08;
        hdr[1] = fc1;
        hdr[4..10].copy_from_slice(&me);
        hdr[10..16].copy_from_slice(&BSSID);
        hdr[16..22].copy_from_slice(&[9, 9, 9, 9, 9, 9]);
        hdr[22] = sc0;
        let mut pt = vec![0xAA, 0xAA, 3, 0, 0, 0, 0x08, 0x00];
        pt.extend_from_slice(&[0x55; 10]);
        let mut out = vec![0u8; 100];
        let n = wpa::ccmp_encrypt(&k, &hdr, &[pn, 0, 0, 0, 0, 0], 0, &pt, &mut out);
        hdr.extend_from_slice(&out[..n]);
        hdr
    };
    assert!(d.bus.inject_rx(&mkf(6, 0x42 | 0x04, 0x00), false));
    assert_eq!(rx1(&mut d).0, 0, "more-fragments 첫 조각은 버림");
    assert!(d.bus.inject_rx(&mkf(7, 0x42, 0x01), false));
    assert_eq!(rx1(&mut d).0, 0, "조각 번호 1 은 버림");
    // 같은 형식의 조각이 아닌 프레임(PN 6)은 받는다 — 위 조각이 PN 창을 올리지 않았다
    assert!(d.bus.inject_rx(&mkf(6, 0x42, 0x00), false));
    assert_eq!(rx1(&mut d).0, 24, "조각이 아닌 프레임은 정상으로 받음");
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

/// 암호 → PMK: IEEE 802.11i 부록의 공개 시험값("password"/"IEEE")과, 시험용 이름·암호(`TestNet`/`TestPass12345`)를 파이썬 표준 라이브러리로 따로 계산한 값
#[test]
fn pmk_matches_published_and_independently_computed_values() {
    let hex = |b: &[u8]| b.iter().map(|x| std::format!("{:02x}", x)).collect::<String>();
    assert_eq!(hex(&wpa::pmk(b"password", b"IEEE")), "f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e");
    assert_eq!(hex(&wpa::pmk(b"TestPass12345", b"TestNet")), "8c102e832f9d8e80b96374bf3b12f7f133d410892f7791e8e3670c81355a981f");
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
    let Some(t) = rtw89_src("rtw8852a.c") else { return };
    let arr = |name: &str| {
        let s = t.find(name).expect(name);
        let b = &t[s..];
        let b = &b[b.find('{').unwrap() + 1..];
        hex_list(&b[..b.find("};").unwrap()])
    };
    assert_eq!(arr("rtw8852a_sco_barker_threshold[14]"), crate::chan::SCO_BARKER);
    assert_eq!(arr("rtw8852a_sco_cck_threshold[14]"), crate::chan::SCO_CCK);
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

// ---------------------------------------------------------------- (10) 전파 교정(RFK): RCK·DACK·RX DCK (IQK·DPK·TSSI 는 없음)
// 기준은 원본 C 를 기계가 따라 읽은 쓰기 순서(`rfk_golden.rs`, tools/gen_rfk.py 의 해석기)다. 사람이 옮긴 순서를 사람이 믿지 않도록 가짜 칩에 남은 실제 쓰기를 줄 단위로 대조한다.
// 못 하는 것: 해석기가 못 따라가는 읽기 값(ANY)은 "쓰기 줄의 마스크 밖 비트가 안 바뀌었다"까지만 본다. IQK 는 이 크레이트에 없으니 대조 대상도 없다.

fn rfk_mock() -> Mock {
    let (phy, _) = synth_efuse_rfe(1);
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
            (b'R', Ev::Rf { p, a, old, new }) => {
                assert_eq!((*p, *a), (u32::from(g.p), g.a), "{}", ctx);
                let m = g.m & 0xF_FFFF;
                if g.any {
                    assert_eq!(old & !m, new & !m, "{}", ctx);
                } else {
                    assert_eq!(*new, merge(*old, m, g.v), "{}", ctx);
                }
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
    assert_eq!(r.fail_mask, crate::rfk::F_NO_IQK, "{:?}", m.lines);
    assert_trace_matches(&m.trace, &[&GOLD_RCK, &GOLD_DACK, &GOLD_RXDCK], "init");
}

#[test]
fn rfk_chan_write_order_matches_linux_c() {
    let mut m = rfk_mock();
    let mut r = Rfk::new();
    r.start_chan(&mut m, 6);
    run_rfk(&mut m, &mut r, 1500);
    assert_eq!(r.fail_mask, crate::rfk::F_NO_IQK, "{:?}", m.lines);
    assert_eq!(r.cal_ch, 6);
    assert_trace_matches(&m.trace, &[&GOLD_RXDCK, &GOLD_IQK], "chan");
}

#[test]
fn rfk_golden_is_not_trivially_empty() {
    assert_eq!((GOLD_RCK.len(), GOLD_DACK.len(), GOLD_RXDCK.len(), GOLD_IQK.len()), (16, 288, 46, 555));
    assert!(GOLD_DACK.iter().any(|g| g.any), "읽어서 정해지는 값 줄이 있어야 한다");
}

#[test]
fn rfk_each_step_is_short() {
    let mut m = rfk_mock();
    let mut r = Rfk::new();
    r.start_init(&mut m, 6);
    let (_, w1, t1) = run_rfk(&mut m, &mut r, 1500);
    r.start_chan(&mut m, 6);
    let (_, w2, t2) = run_rfk(&mut m, &mut r, 1500);
    // 한 걸음은 약 0.5 ms 안 (확인 반복 20 회 × 25 µs + 가짜 시계 눈금)
    assert!(w1 <= 700 && w2 <= 700, "가장 긴 걸음 {} / {} µs", w1, w2);
    assert!(t1 < 200_000 && t2 < 60_000, "{} / {} µs", t1, t2);
}

/// 적대 시험: 완료 비트가 영영 안 서는 칩 — 1.5 초 안에 끝나고, 실패가 기록되고, 패닉이 없다
#[test]
fn rfk_stuck_chip_ends_in_time_and_marks_failure() {
    let mut m = rfk_mock();
    m.rfk_stuck = true;
    let mut r = Rfk::new();
    r.start_init(&mut m, 6);
    let (_, _, t) = run_rfk(&mut m, &mut r, 1600);
    assert!(t < 1_500_000, "{} µs", t);
    let f = r.fail_mask;
    assert!(f & (crate::rfk::F_RCK | crate::rfk::F_ADDCK0 | crate::rfk::F_ADDCK1 | crate::rfk::F_DACK) != 0, "{:#x}", f);
    assert_eq!(f & crate::rfk::F_NO_IQK, crate::rfk::F_NO_IQK);
    // 채널 교정(RX DCK)은 완료 비트를 기다리지 않으므로 이 칩에서도 끝난다
    r.start_chan(&mut m, 6);
    let (_, _, t2) = run_rfk(&mut m, &mut r, 1600);
    assert!(t2 < 1_500_000, "{} µs", t2);
    // IQK 의 원샷이 끝나지 않으므로 실패로 표시되고, 이 채널은 "교정 끝"으로 기록하지 않는다
    assert!(r.fail_mask & crate::rfk::F_NCTL != 0, "{:#x}", r.fail_mask);
    assert_eq!(r.cal_ch, 0);
}

/// 적대 시험: PHY 읽기가 전부 0xFFFFFFFF(칩이 응답 안 함)여도 읽은 값을 칩에 되쓰지 않는다
#[test]
fn rfk_read_failure_is_never_written_back() {
    let mut m = rfk_mock();
    m.phy_ff = true;
    let mut r = Rfk::new();
    r.start_init(&mut m, 6);
    run_rfk(&mut m, &mut r, 1600);
    // RX DCK 의 R_P0_RXCK 되쓰기·DACK 백업값 되쓰기·RF 0x5/MOD 되쓰기가 쓰레기(전부 1)로 나가지 않았다
    for e in &m.trace {
        match e {
            Ev::Bb { a, .. } => {
                assert!(!(0x5e14..=0x5e24).contains(a) && !(0x7e14..=0x7e24).contains(a) && !(0x5e64..=0x5e74).contains(a) && !(0x7e64..=0x7e74).contains(a), "DACK 되쓰기 {:?}", e);
            }
            Ev::Rf { .. } => {}
        }
    }
    // RF 0x5(RSV1): 경로마다 정상이면 6 번(RCK 2·DACK 2·RX DCK 2) 쓴다 — 읽기 실패로 원래 값 되쓰기(RCK·RX DCK 의 한 번씩)를 건너뛰어 4 번
    for p in 0..2u32 {
        let n = m.trace.iter().filter(|e| matches!(e, Ev::Rf { p: pp, a: 5, .. } if *pp == p)).count();
        assert_eq!(n, 4, "경로 {} RSV1 쓰기 횟수", p);
    }
    // RXCK: ADDCK·DACK 표가 4 번 + RX DCK 가 정상일 때 3 번(켬·값·되쓰기) = 7 번 — 원래 값 읽기가 실패였으면 되쓰기를 건너뛰어 6 번
    for off in [0u32, 0x2000] {
        let n = m.trace.iter().filter(|e| matches!(e, Ev::Bb { a, .. } if *a == R_P0_RXCK + off)).count();
        assert_eq!(n, 6, "RXCK(+{:#x}) 쓰기 횟수", off);
    }
    assert!(r.fail_mask & crate::rfk::F_RFREAD != 0, "읽기 실패가 기록돼야 한다 {:#x}", r.fail_mask);
}

/// RCK: RCKC 읽기가 전부 1(칩 응답 없음)이면 RCKC 에 아무것도 되쓰지 않는다
#[test]
fn rck_read_failure_writes_nothing_back() {
    let mut m = rfk_mock();
    m.phy_ff = true;
    m.trace_on = true;
    let mut r = Rfk::new();
    r.start_init(&mut m, 6);
    run_rfk(&mut m, &mut r, 1600);
    // 경로마다 RCKC 쓰기는 시작할 때 0x00240 한 번뿐 (되쓰기 없음)
    for p in 0..2u32 {
        let n = m.trace.iter().filter(|e| matches!(e, Ev::Rf { p: pp, a, .. } if *pp == p && *a == RR_RCKC)).count();
        assert_eq!(n, 1, "경로 {} RCKC 쓰기", p);
    }
    assert!(r.fail_mask & crate::rfk::F_RCK != 0);
}

/// IQK: 칩이 응답하지 않아 읽기가 전부 0xFFFFFFFF 여도 백업 자리에 쓰레기를 되쓰지 않고, 시간 안에 끝나며 실패가 기록된다
#[test]
fn rfk_iqk_read_failure_never_writes_garbage_back() {
    let mut m = rfk_mock();
    m.phy_ff = true;
    m.trace_on = true;
    let mut r = Rfk::new();
    r.start_chan(&mut m, 6);
    let (_, _, t) = run_rfk(&mut m, &mut r, 3000);
    assert!(t < 1_500_000, "{} µs", t);
    assert!(r.fail_mask & crate::rfk::F_RFREAD != 0, "{:#x}", r.fail_mask);
    assert_eq!(r.cal_ch, 0);
    for e in &m.trace {
        match e {
            Ev::Bb { a, new, .. } => {
                if crate::rfk_data::BACKUP_BB_REGS.contains(a) {
                    assert_ne!(*new, 0xFFFF_FFFF, "BB 백업 되쓰기 {:?}", e);
                }
            }
            Ev::Rf { a, new, .. } => {
                if crate::rfk_data::BACKUP_RF_REGS.contains(a) {
                    assert_ne!(*new, 0xF_FFFF, "RF 백업 되쓰기 {:?}", e);
                }
            }
        }
    }
}

/// 어느 걸음에서 중단해도(시간 초과 되돌리기) 교정이 바꿔 둔 레지스터가 원래 값으로 돌아온다
#[test]
fn rfk_abort_at_every_step_puts_the_chip_back() {
    // 교정 도중 어디서 끊겨도 RF MOD(0x00)·RSV1(0x05)·RXCK·NRBW_DBG·DBGMOD 가 시작 값으로
    let mut base = rfk_mock();
    let rf = |p: u32, a: u32| (PHY_BASE_T + 0xc000 + (p << 12) + (a << 2)) as usize;
    let init: [(usize, u32); 6] = [(rf(0, 0x0), 0x12345), (rf(1, 0x0), 0x23456), (rf(0, 0x5), 0x34567), (rf(1, 0x5), 0x45678), (rf(0, 0x92), 0x1), (rf(1, 0x92), 0x1)];
    for (a, v) in init {
        base.mem[a..a + 4].copy_from_slice(&v.to_le_bytes());
    }
    let rxck0 = (PHY_BASE_T + R_P0_RXCK) as usize;
    base.mem[rxck0..rxck0 + 4].copy_from_slice(&0x1357_9BDFu32.to_le_bytes());
    let rxck1 = (PHY_BASE_T + R_P0_RXCK + 0x2000) as usize;
    base.mem[rxck1..rxck1 + 4].copy_from_slice(&0x2468_ACE0u32.to_le_bytes());
    let snap = base.mem.clone();
    // 끝까지 돌린 뒤의 RXCK: ADDCK·DACK 표가 RXCK 의 비트 몇 개(0x8000·0x7000)를 원본대로 바꿔 두고 끝나므로 "시작 값" 과 "정상 끝 값" 둘 다 맞는 상태다
    let (total, fin0, fin1) = {
        let mut m = rfk_mock();
        m.mem = snap.clone();
        let mut r = Rfk::new();
        r.start_init(&mut m, 6);
        let n = run_rfk(&mut m, &mut r, 1500).0;
        let g = |m: &Mock, a: usize| u32::from_le_bytes(m.mem[a..a + 4].try_into().unwrap());
        (n, g(&m, rxck0), g(&m, rxck1))
    };
    for k in 1..=total {
        let mut m = rfk_mock();
        m.mem = snap.clone();
        let mut r = Rfk::new();
        r.start_init(&mut m, 6);
        for _ in 0..k {
            if !r.busy() {
                break;
            }
            r.step(&mut m);
            m.now_us += 100;
        }
        if r.busy() {
            r.test_abort(&mut m);
        }
        assert!(!r.busy());
        let rd32 = |m: &Mock, a: usize| u32::from_le_bytes(m.mem[a..a + 4].try_into().unwrap());
        // RXCK 는 시작 값 아니면 정상 끝 값 (RX DCK 가 임시로 바꾼 비트는 꼭 돌아와 있다)
        assert!([0x1357_9BDFu32, fin0].contains(&rd32(&m, rxck0)), "k={} {:#x}", k, rd32(&m, rxck0));
        assert!([0x2468_ACE0u32, fin1].contains(&rd32(&m, rxck1)), "k={} {:#x}", k, rd32(&m, rxck1));
        // NRBW_DBG·DBGMOD 가 꺼져 있다
        assert_eq!(rd32(&m, (PHY_BASE_T + R_P0_NRBW) as usize) & B_P0_NRBW_DBG, 0, "k={}", k);
        assert_eq!(rd32(&m, (PHY_BASE_T + R_P1_DBGMOD) as usize) & B_P1_DBGMOD_ON, 0, "k={}", k);
        // RF MOD·RSV1 이 시작 값 (RCK 가 이미 마친 뒤 RSV1 은 원래 값으로 돌아와 있다)
        // RCK 가 MOD 의 모드 칸(마스크 0xF0000)을 받기(3) 로 바꿔 두고 그대로 둔다(원본도 그렇다). 그 밖의 비트는 시작 값
        for (a, v) in [(rf(0, 0x0), 0x12345u32), (rf(1, 0x0), 0x23456)] {
            assert_eq!(rd32(&m, a) & 0xF_FFFF, merge(v, 0xF_0000, 3), "k={} MOD", k);
        }
    }
}

/// IQK 가 도는 채널 일을 어느 걸음에서 끊어도, IQK 가 백업해 둔 BB·RF 레지스터가 시작 값으로 돌아오고 CFIR 칸에 틀린 값이 남지 않는다
#[test]
fn rfk_iqk_abort_at_every_step_restores_backups() {
    let mut base = rfk_mock();
    let rf = |p: u32, a: u32| (PHY_BASE_T + 0xc000 + (p << 12) + (a << 2)) as usize;
    let mut want: Vec<(usize, u32)> = Vec::new();
    for (i, r) in crate::rfk_data::BACKUP_BB_REGS.into_iter().enumerate() {
        want.push(((PHY_BASE_T + r) as usize, 0x1111_0001 * (i as u32 + 1)));
    }
    for p in 0..2u32 {
        for (i, r) in crate::rfk_data::BACKUP_RF_REGS.into_iter().enumerate() {
            // RF 레지스터는 20 비트
            want.push((rf(p, r), 0x1_0001 * (i as u32 + 1) + p));
        }
    }
    for (a, v) in &want {
        base.mem[*a..*a + 4].copy_from_slice(&v.to_le_bytes());
    }
    let snap = base.mem.clone();
    let total = {
        let mut m = rfk_mock();
        m.mem = snap.clone();
        let mut r = Rfk::new();
        r.start_chan(&mut m, 6);
        run_rfk(&mut m, &mut r, 3000).0
    };
    assert!(total > 50, "IQK 걸음이 너무 적다 {}", total);
    let rd32 = |m: &Mock, a: usize| u32::from_le_bytes(m.mem[a..a + 4].try_into().unwrap());
    let mut checked = 0;
    let mut started = 0;
    for k in 1..=total {
        let mut m = rfk_mock();
        m.trace_on = true;
        m.mem = snap.clone();
        let mut r = Rfk::new();
        r.start_chan(&mut m, 6);
        for _ in 0..k {
            if !r.busy() {
                break;
            }
            r.step(&mut m);
            m.now_us += 100;
        }
        if !r.busy() {
            continue;
        }
        r.test_abort(&mut m);
        assert!(!r.busy());
        checked += 1;
        // IQK 가 시작되기 전(받기 모드 기다리는 중 등)에 끊긴 경우 RF 0x0·0x5 는 RX DCK 몫이라 건너뛴다. IQK 가 시작된 뒤에는 모든 백업이 되돌아와야 한다
        let iqk_started = m.trace.iter().any(|e| matches!(e, Ev::Bb { a, .. } if *a == R_KIP_SYSCFG));
        if iqk_started {
            started += 1;
            for (a, v) in &want {
                assert_eq!(rd32(&m, *a), *v, "k={} addr={:#x}", k, a);
            }
        }
    }
    assert!(checked > 50);
    assert!(started > 30, "IQK 가 시작된 뒤 끊은 경우가 너무 적다 {}", started);
}

/// 일 하나가 1.5 초를 넘기면 되돌리고 끝낸다 (`F_JOB`)
#[test]
fn rfk_job_over_deadline_is_aborted_and_marked() {
    let mut m = rfk_mock();
    let mut r = Rfk::new();
    r.start_init(&mut m, 6);
    r.step(&mut m);
    m.now_us += 2_000_000;
    assert!(r.step(&mut m));
    assert!(!r.busy());
    assert!(r.fail_mask & crate::rfk::F_JOB != 0);
}

// ---- 장치 전체: 교정이 끼어도 접속은 되고, 교정이 실패해도 접속이 막히지 않는다
#[test]
fn bringup_runs_rfk_and_connect_still_works_even_if_rfk_is_stuck() {
    let Some(f) = fw_for_tests() else { return };
    let mut d = ready_dev(&f);
    assert!(d.bus.lines.iter().any(|l| l.contains("RTW89.rfk init done fail=0x80000000")), "{:?}", d.bus.lines);
    assert!(d.bus.lines.iter().any(|l| l.contains("RTW89.rfk chan done fail=0x80000000")));
    assert_eq!(d.rfk.cal_ch, 6);
    let air = connect(&mut d);
    assert_eq!(air.auths, 1);
    // 교정이 안 되는 칩에서도 부팅이 끝나고 접속까지 된다 (실패는 로그와 fail_mask 로만)
    let mut d3 = new_dev(&f);
    d3.bus.rfk_stuck = true;
    let t0 = d3.bus.now_us;
    run_to_end(&mut d3);
    assert_eq!(d3.state(), DevState::Ready, "{:?}", d3.bus.lines.last());
    assert!(d3.bus.now_us - t0 < 6_000_000, "{} µs", d3.bus.now_us - t0);
    assert!(d3.bus.lines.iter().any(|l| l.contains("교정 실패")), "{:?}", d3.bus.lines);
    let mut air = connect(&mut d3);
    run_air(&mut d3, &mut air, 10);
    assert_eq!(d3.cx_state(), Cx::Done);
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
        let h = rtw89_src("rtw8852a.h")?;
        Some(c_layout(&h, "rtw8852a_efuse", &core_consts()).1)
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
        for ch in 1..=13u8 {
            let g = &GOLD[usize::from(ch) - 1];
            assert_eq!(byrate_words(CAP_NONE), g.byrate, "by-rate ch{}", ch);
            assert_eq!(offset_word(), g.offset);
            assert_eq!(limit_words(ch, CAP_NONE).unwrap(), g.limit, "limit ch{}", ch);
            assert_eq!(limit_ru_words(ch, CAP_NONE).unwrap(), g.ru, "ru ch{}", ch);
        }
        assert!(limit_words(0, CAP_NONE).is_none() && limit_words(14, CAP_NONE).is_none() && limit_words(255, CAP_NONE).is_none());
        assert!(limit_ru_words(0, CAP_NONE).is_none() && limit_ru_words(14, CAP_NONE).is_none());
    }

    #[test]
    fn data_tables_match_c_source_read_independently() {
        let (Some(t), Some(core), Some(regd), Some(bc), Some(com)) = (rtw89_src("rtw8852a_table.c"), rtw89_src("core.h"), rtw89_src("regd.c"), rtw89_src("rtw8852a.c"), rtw89_src("rtw8852a.c")) else { return };
        // 한국의 2.4 GHz 도메인이 KCC 인가 (이 블록은 KCC 와 WW 만 담았다)
        let kr = regd.lines().find(|l| l.contains("COUNTRY_REGD(\"KR\"")).expect("KR");
        assert!(kr.contains("RTW89_KCC, RTW89_KCC, RTW89_KCC"), "{}", kr);
        assert!(core.contains("RTW89_WW\t= 0,") && core.contains("RTW89_KCC\t= 6,"));
        // 단위 인자와 기준값 식의 상수
        assert!(bc.contains(".txpwr_factor_rf\t= 2,") && bc.contains(".txpwr_factor_mac\t= 1,") && bc.contains(".rf_path_num\t\t= 2,"));
        assert_eq!(RF_TO_MAC_SHIFT, 1);
        assert!(com.contains("tssi_16dbm_cw = 0x12c") && com.contains("base_cw_0db = 0x27") && com.contains("ofst_ofdm = 0x4") && com.contains("ofst_cck = 0x8"));
        assert!(rtw89_src("sar.h").unwrap().contains("RTW89_SAR_TXPWR_MAC_MAX 63"));
        // limit 표: 칸 하나하나
        let mut exp = vec![[0i8; 13]; LMT_2G_ROWS];
        let mut n = 0;
        for (ix, v) in desig_cells(&t, "rtw89_8852a_txpwr_lmt_2g") {
            assert_eq!(ix.len(), 6);
            let (Some(rg), Ok(ch)) = (regd_no(&ix[4]), ix[5].parse::<usize>()) else { continue };
            if ch >= 13 {
                continue;
            }
            let d: Vec<usize> = [0, 1, 2, 3].iter().map(|&i| ix[i].parse().unwrap()).collect();
            exp[(((d[0] * 2 + d[1]) * 3 + d[2]) * 2 + d[3]) * 2 + rg][ch] = v as i8;
            n += 1;
        }
        assert!(n > 200, "읽은 칸 {}", n);
        for (i, r) in exp.iter().enumerate() {
            assert_eq!(&LMT_2G[i], r, "limit 행 {}", i);
        }
        // limit_ru 표
        let mut exp = [[0i8; 13]; LMT_RU_2G_ROWS];
        let mut n = 0;
        for (ix, v) in desig_cells(&t, "rtw89_8852a_txpwr_lmt_ru_2g") {
            assert_eq!(ix.len(), 4);
            let (Some(rg), Ok(ch), Ok(ru), Ok(nt)) = (regd_no(&ix[2]), ix[3].parse::<usize>(), ix[0].parse::<usize>(), ix[1].parse::<usize>()) else { continue };
            if ch >= 13 || ru >= 3 {
                continue;
            }
            exp[(ru * 2 + nt) * 2 + rg][ch] = v as i8;
            n += 1;
        }
        assert!(n > 100, "읽은 ru 칸 {}", n);
        for (i, r) in exp.iter().enumerate() {
            assert_eq!(&LMT_RU_2G[i], r, "limit_ru 행 {}", i);
        }
        // 8852A 는 tx_shape 표가 없다 (원본에 `tx_shape_lmt` 가 없음)
        assert!(!t.contains("tx_shape_lmt"));
        // by-rate: 원본 `rtw89_phy_load_txpwr_byrate` 를 러스트로 다시
        let s = t.find("rtw89_8852a_txpwr_byrate[] = {").unwrap();
        let body = &t[s..s + t[s..].find("\n};").unwrap()];
        let mut cck = [0i8; 4];
        let mut ofdm = [0i8; 8];
        let mut mcs = [[0i8; 12]; 2];
        let mut hed = [[0i8; 4]; 2];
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
                match rs {
                    0 => cck[ix] = v,
                    1 => ofdm[ix] = v,
                    2 => mcs[nss][ix] = v,
                    3 => hed[nss][ix] = v,
                    4 => off5[ix] = v,
                    _ => panic!("rs"),
                }
            }
        }
        assert_eq!(rows, 24);
        assert_eq!((cck, ofdm, mcs, hed, off5), (BYR_CCK, BYR_OFDM, BYR_MCS, BYR_HEDCM, BYR_OFFSET));
        // 오프셋은 전부 0 (상한이 못 막는 값이 끼어들 수 없다)
        assert!(BYR_OFFSET.iter().all(|&x| x == 0) && offset_word() == 0);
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
        const { assert!(TxPlan::SAFE.cap_mac < TxPlan::NORMAL.cap_mac) };
        assert_eq!((TxPlan::SAFE.cap_mac, TxPlan::NORMAL.cap_mac), (12, 20)); // 6 dBm, 10 dBm
        const { assert!(TxPlan::NORMAL.cap_mac <= CAP_HARD_MAC && CAP_HARD_MAC == 24) };
        // 밖에서 큰 값을 줘도 하드 천장에 눌린다
        assert_eq!(TxPlan::with_cap(Level::Normal, 127).cap_mac, CAP_HARD_MAC);
        assert_eq!(TxPlan::with_cap(Level::Normal, -5).cap_mac, 0);
        for cap in [0i8, 12, 20, 24] {
            for ch in 1..=13u8 {
                let g = &GOLD[usize::from(ch) - 1];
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
        log[h["rfe_type"]] = 1;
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
        let _ = power_k;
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
        assert_eq!(TxPlan::from_efuse(&e.info), TxPlan::NORMAL);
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
                assert_eq!(b, byrate_words(plan.cap_mac));
                assert_eq!(l, limit_words(ch, plan.cap_mac).unwrap());
                assert_eq!(r, limit_ru_words(ch, plan.cap_mac).unwrap());
                assert_eq!(mem32(&m, R_AX_PWR_RATE_OFST_CTRL) & 0xF_FFFF, 0);
                assert_eq!(mem32(&m, R_AX_PWR_RATE_CTRL) & B_AX_PWR_REF, 0);
                for a in [0x5800u32, 0x7800] {
                    for o in [4u32, 8] {
                        assert_eq!(mem32(&m, PHY_BASE_T + a + o) & 0x7FF_FFFF, GOLD_REF);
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
        let mut c = crate::chan::ChanCtl::new();
        assert_eq!(c.plan, TxPlan::SAFE, "기본 계획은 가장 낮다");
        for ch in [6u8, 1, 13, 7, 6] {
            if c.cur != ch {
                assert!(c.request(ch));
            }
            let mut n = 0;
            while c.busy() {
                c.step(&mut m);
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
        let mut m = Mock::new(1, vec![], 0);
        m.drop_pwr = true;
        let mut c = crate::chan::ChanCtl::new();
        assert!(c.request(6));
        let mut n = 0;
        while c.busy() {
            c.step(&mut m);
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
        let (phy, _) = synth_efuse_rfe(1);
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
        // (2) 믿을 만한 efuse → 보통 계획 (10 dBm), 여전히 상한 아래
        let log = log_with_tx_fields(&h, good_fill);
        let d = dev_with(&f, phy_from_log(&log, true));
        assert_eq!(d.chan.plan, TxPlan::NORMAL);
        let (b, l, r) = chip_words(&d.bus);
        assert_eq!((b, l, r), (byrate_words(20).to_vec(), limit_words(6, 20).unwrap().to_vec(), limit_ru_words(6, 20).unwrap().to_vec()));
        for x in le_bytes(&chip_words(&d.bus).0).into_iter().chain(le_bytes(&chip_words(&d.bus).1)) {
            assert!(x <= 20);
        }
    }

    #[test]
    fn connect_still_works_when_the_chip_drops_txpwr_writes() {
        let Some(f) = fw_for_tests() else { return };
        let (phy, _) = synth_efuse_rfe(1);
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
        let mut c = crate::chan::ChanCtl::new();
        assert!(c.request(6));
        let mut max_w = 0usize;
        let mut n = 0;
        while c.busy() {
            m.log_writes = true;
            m.writes.clear();
            c.step(&mut m);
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
