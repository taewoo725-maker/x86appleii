// made in Kim.T.W. 수정일 : 2026-12-20
//! 칩 하나를 켜는 걸음 기계 ([`Rtw89`]). 리눅스 `rtw89_chip_info_setup` → `rtw89_mac_pwr_on` → `rtw89_mac_partial_init` → `rtw89_fw_download` → `rtw89_parse_efuse_map_ax` 의 길.
//! 걸음마다 시간 예산(수 ms) 안에서 하고 돌아온다 — MSX 와 소리를 멈추지 않는다 (CLAUDE.md 규칙 1·2). 호스트는 `poll` 을 IO 코어에서 자주 부른다.
//!
//! 1단계(펌웨어 "살아남" + efuse) 뒤에 3단계 앞부분이 이어진다: BB/RF 켜기 → MAC 설정(`mac_init`) → BB 표·이득 표·RF B·RF A 표 → NCTL 준비·표 → 채널 1 맞추기(`chan`, 끝에 상한을 씌운 송신 세기 `txpwr`) → 수동 스캔.
//! 전파 교정(RFK)·보내는 스캔·접속이 아직 없어 **끝은 늘 `Failed(STAGE1_DONE = 100)`** 이다: 칩은 켜졌지만 쓸 수 없고 호스트가 내장 드라이버로 되돌린다.
//! 중간에 어디서 막혀도 각 단계의 실패 번호(`FAIL_*`)로 끝나며, 전체 30초 감시가 마지막 안전망이다.

use crate::chan::{self, ChanJob};
use crate::efuse::{Efuse, EfuseErr};
use crate::fw::{self, FwErr, FwInfo};
use crate::io::Bus;
use crate::mac;
use crate::mac_init::{self, MacInit};
use crate::phy::{self, BbGain, TableKind, TableRun};
use crate::phy_tables;
use crate::rx::Rx;
use crate::scan::Scan;
use crate::pci::{self, Pci, PciErr};
use crate::pwr;
use crate::regs::*;

/// 칩 상태
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevState {
    Off,
    Starting,
    Ready,
    /// 실패 번호 (아래 `FAIL_*`; `STAGE1_DONE` 은 "1단계 끝, 살아남")
    Failed(i32),
}

pub const FAIL_NOFW: i32 = 1;
pub const FAIL_GONE: i32 = 2;
pub const FAIL_PWRON: i32 = 3;
pub const FAIL_SECREAD: i32 = 4;
pub const FAIL_SECURE_BOOT: i32 = 5;
pub const FAIL_DMAC: i32 = 6;
pub const FAIL_PCI: i32 = 7;
pub const FAIL_FWPARSE: i32 = 8;
pub const FAIL_CPU: i32 = 9;
pub const FAIL_H2C_PATH: i32 = 10;
pub const FAIL_HDR: i32 = 11;
pub const FAIL_FWDL_PATH: i32 = 12;
pub const FAIL_SECTION: i32 = 13;
pub const FAIL_FWSTATUS: i32 = 14;
pub const FAIL_ALIVE: i32 = 15;
pub const FAIL_EFUSE: i32 = 16;
pub const FAIL_WATCHDOG: i32 = 17;
pub const FAIL_BBRF: i32 = 18;
pub const FAIL_MACINIT: i32 = 19;
pub const FAIL_PHYTBL: i32 = 20;
pub const FAIL_NCTL: i32 = 21;
pub const FAIL_CHAN: i32 = 22;
pub const FAIL_SCAN: i32 = 23;
/// "1단계 끝, 살아남, 아직 쓸 수는 없음" (실패가 아니라 호스트가 내장 드라이버로 되돌리라는 신호)
pub const STAGE1_DONE: i32 = 100;

/// 한 번의 `poll` 이 쓰는 시간 예산 (ms)
const BUDGET_MS: u32 = 6;
/// 전체 감시 (ms)
const WATCHDOG_MS: u32 = 30_000;
/// 리눅스 `FWDL_WAIT_CNT` = 400000 µs
const FWDL_WAIT_MS: u32 = 400;
/// 펌웨어 올리기를 되풀이하는 최대 횟수 (리눅스 `rtw89_fw_download` 의 retry 5 를 줄임)
const FWDL_TRIES: u8 = 3;

/// 걸음
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Off,
    ChipVer,
    PwrOn,
    Secure,
    FwPick,
    DmacPre,
    PciPre,
    CpuEn,
    PathH2c,
    HdrSend,
    PathFwdl,
    Sections,
    Settle,
    WaitAlive,
    EfuseRead,
    BbRfOn,
    MacInit,
    BbRfReset,
    TblBb,
    /// `rtw89_chip_init_txpwr_unit` (BB 표 뒤, 이득 표 앞 — 원본 `rtw89_phy_init_bb_reg` 의 순서)
    TxInitA,
    TxInitB,
    TblGain,
    TblRfB,
    TblRfA,
    NctlPre,
    NctlWait,
    TblNctl,
    /// 켤 때 한 번 하는 전파 교정 (RCK → DACK → RX DCK)
    Rfk,
    ChanSet,
    /// 채널을 맞춘 뒤의 전파 교정 (RX DCK → IQK)
    RfkChan,
    ScanPassive,
    Done,
}

/// 호스트가 준 자료 파일 (0 = 펌웨어 묶음)
#[derive(Clone, Copy)]
pub struct Files<'a> {
    pub fw: &'a [u8],
}

pub struct Rtw89<'a, B: Bus> {
    pub bus: B,
    files: Files<'a>,
    state: DevState,
    stage: Stage,
    t0: u32,
    wake: u32,
    deadline: u32,
    pub cv: u8,
    pub acv: u8,
    secure_boot: bool,
    suit: &'a [u8],
    info: Option<FwInfo>,
    pub(crate) pci: Pci,
    efuse: Efuse,
    // 올리기 진행
    attempt: u8,
    sec_idx: usize,
    sec_off: u32,
    powered: bool,
    // 3단계 앞부분
    mi: MacInit,
    tbl: Option<TableRun>,
    gain: BbGain,
    nctl_tries: u32,
    job: Option<ChanJob>,
    rfk: crate::rfk::Rfk,
    /// `iqk_info->iqk_times` · `iqk_fail_cnt` (칩 정보 칸에 쓰는 값, 일이 끝나도 이어진다)
    iqk_times: u32,
    /// 채널 맞출 때 쓰는 송신 세기 계획 (채널 1 과 스캔이 같은 것을 쓴다)
    plan: crate::txpwr::TxPlan,
    iqk_fail_cnt: u32,
    rx: Rx,
    scan: Scan,
}

impl<'a, B: Bus> Rtw89<'a, B> {
    pub fn new(bus: B, files: Files<'a>) -> Self {
        Self {
            bus,
            files,
            state: DevState::Off,
            stage: Stage::Off,
            t0: 0,
            wake: 0,
            deadline: 0,
            cv: 0,
            acv: 0,
            secure_boot: false,
            suit: &[],
            info: None,
            pci: Pci::new(),
            efuse: Efuse::new(),
            attempt: 0,
            sec_idx: 0,
            sec_off: 0,
            powered: false,
            mi: MacInit::new(),
            tbl: None,
            gain: BbGain::new(),
            nctl_tries: 0,
            job: None,
            rfk: crate::rfk::Rfk::new(),
            iqk_times: 0,
            plan: crate::txpwr::TxPlan::SAFE,
            iqk_fail_cnt: 0,
            rx: Rx::new(),
            scan: Scan::new(),
        }
    }

    pub fn state(&self) -> DevState {
        self.state
    }
    pub fn stage(&self) -> Stage {
        self.stage
    }
    pub fn mac(&self) -> [u8; 6] {
        self.efuse.info.mac
    }

    /// 켜기를 시작한다 (상태 `Starting`). 진행은 `poll`.
    pub fn begin(&mut self) {
        if self.state == DevState::Off {
            self.state = DevState::Starting;
            self.stage = Stage::ChipVer;
            self.t0 = self.bus.ms();
            self.wake = self.t0;
        }
    }

    /// 막고 끝까지 (부팅 때 한 번에). 최대 30 초.
    pub fn start(&mut self) -> DevState {
        self.begin();
        while self.state == DevState::Starting {
            self.poll();
            self.bus.delay_us(200);
        }
        self.state
    }

    /// 칩을 멈춘다 (DMA 끊고 전원 끄기)
    pub fn power_off(&mut self) {
        if self.powered {
            let _ = self.rfk.abort_running(&mut self.bus);
            self.pci.ctrl_dma_all(&mut self.bus, false);
            mac::disable_cpu(&mut self.bus);
            let _ = pwr::pwr_off(&mut self.bus);
            self.powered = false;
        }
        self.state = DevState::Off;
        self.stage = Stage::Off;
    }

    /// 시험용: (교정이 도는 중인가, 그중 IQK 인가)
    #[cfg(test)]
    pub(crate) fn rfk_state(&self) -> (bool, bool) {
        (!self.rfk.pc_idle() && !self.rfk.done(), self.rfk.in_iqk())
    }

    /// 시험용: 채널·스캔이 쓰는 송신 세기 계획
    #[cfg(test)]
    pub(crate) fn plans(&self) -> (crate::txpwr::TxPlan, crate::txpwr::TxPlan) {
        (self.plan, self.scan.plan())
    }

    fn fail(&mut self, code: i32, why: core::fmt::Arguments<'_>) {
        crate::dnote!(self.bus, "RTW89.fail stage={:?} code={} why={}", self.stage, code, why);
        // 교정(RFK·IQK)이 도는 중이면 보내기 멈춤·AFE 강제 상태 등을 되돌린다 (모든 실패 길이 여기를 지난다)
        if self.rfk.abort_running(&mut self.bus) {
            crate::dnote!(self.bus, "RTW89.rfk aborted by device failure fail=0x{:X}", self.rfk.fail_mask);
        }
        self.state = DevState::Failed(code);
    }

    fn after_ms(&mut self, ms: u32) {
        self.wake = self.bus.ms().wrapping_add(ms);
    }

    /// 한 걸음 (시간 예산 안에서 여러 단계를 이어 갈 수 있다)
    pub fn poll(&mut self) {
        if self.state != DevState::Starting {
            return;
        }
        let start = self.bus.ms();
        if start.wrapping_sub(self.t0) > WATCHDOG_MS {
            self.fail(FAIL_WATCHDOG, format_args!("30s"));
            return;
        }
        if (start.wrapping_sub(self.wake) as i32) < 0 {
            return;
        }
        loop {
            self.step();
            if self.state != DevState::Starting {
                return;
            }
            let now = self.bus.ms();
            if now.wrapping_sub(start) >= BUDGET_MS || (now.wrapping_sub(self.wake) as i32) < 0 {
                return;
            }
        }
    }

    /// 펌웨어 올리기 되풀이 (CPU 켜기부터 다시) 또는 실패
    fn retry_or_fail(&mut self, code: i32, why: core::fmt::Arguments<'_>) {
        if self.attempt < FWDL_TRIES {
            crate::dnote!(self.bus, "RTW89.fwdl retry {} (code {} {})", self.attempt, code, why);
            self.stage = Stage::CpuEn;
        } else {
            self.fail(code, why);
        }
    }

    fn step(&mut self) {
        match self.stage {
            Stage::Off | Stage::Done => {}
            Stage::ChipVer => {
                let id = self.bus.r32(R_AX_SYS_CFG1);
                if id == 0xFFFF_FFFF || id == RTW89_R32_EA || id == RTW89_R32_DEAD {
                    self.fail(FAIL_GONE, format_args!("SYS_CFG1={:08X}", id));
                    return;
                }
                let (cv, acv) = pwr::read_chip_ver(&mut self.bus);
                self.cv = cv;
                self.acv = acv;
                crate::dnote!(self.bus, "RTW89.chip 10EC RTL8852C cv={} acv={:02X}", cv, acv);
                self.stage = Stage::PwrOn;
            }
            Stage::PwrOn => {
                self.pci.cv = self.cv;
                match pwr::pwr_on(&mut self.bus) {
                    Ok(()) => {
                        self.powered = true;
                        crate::dnote!(self.bus, "RTW89.pwr on ok");
                        self.stage = Stage::Secure;
                    }
                    Err(e) => self.fail(FAIL_PWRON, format_args!("{:?}", e)),
                }
            }
            Stage::Secure => match Efuse::read_secure_bytes(&mut self.bus, self.cv) {
                Ok((b1, b2)) => {
                    self.secure_boot = crate::efuse::secure_boot(b1, b2);
                    crate::dnote!(self.bus, "RTW89.efuse secure_boot={}", self.secure_boot as u8);
                    self.stage = Stage::FwPick;
                }
                Err(e) => self.fail(FAIL_SECREAD, format_args!("{:?}", e)),
            },
            Stage::FwPick => {
                if self.files.fw.is_empty() {
                    self.fail(FAIL_NOFW, format_args!("no firmware file"));
                    return;
                }
                let pick = fw::mfw_select(self.files.fw, fw::TYPE_NORMAL, self.cv); // 8852C 는 `try_ce_fw` 가 없다(NORMAL 만)
                let suit = match pick {
                    Ok(s) => s,
                    Err(e) => return self.fail(FAIL_FWPARSE, format_args!("pick {:?}", e)),
                };
                match fw::parse(suit, self.secure_boot) {
                    Ok(i) => {
                        crate::dnote!(self.bus, "RTW89.fw ver={}.{}.{}.{} cmd={} sections={} hdr={}", i.ver[0], i.ver[1], i.ver[2], i.ver[3], i.cmd_ver, i.section_num, i.hdr_len);
                        self.suit = suit;
                        self.info = Some(i);
                        self.stage = Stage::DmacPre;
                    }
                    Err(FwErr::SecureBoot) => self.fail(FAIL_SECURE_BOOT, format_args!("secure boot firmware not supported yet")),
                    Err(e) => self.fail(FAIL_FWPARSE, format_args!("{:?}", e)),
                }
            }
            Stage::DmacPre => {
                mac::ctrl_hci_dma_trx(&mut self.bus, true);
                match mac::dmac_pre_init(&mut self.bus) {
                    Ok(()) => {
                        crate::dnote!(self.bus, "RTW89.dmac pre-init ok");
                        self.stage = Stage::PciPre;
                    }
                    Err(e) => self.fail(FAIL_DMAC, format_args!("{:?}", e)),
                }
            }
            Stage::PciPre => match self.pci.mac_pre_init(&mut self.bus) {
                Ok(()) => {
                    crate::dnote!(self.bus, "RTW89.pci pre-init ok");
                    self.stage = Stage::CpuEn;
                }
                Err(e) => self.fail(FAIL_PCI, format_args!("{:?}", e)),
            },
            Stage::CpuEn => {
                self.attempt += 1;
                mac::disable_cpu(&mut self.bus);
                match mac::enable_cpu_dlfw(&mut self.bus) {
                    Ok(()) => {
                        self.sec_idx = 0;
                        self.sec_off = 0;
                        self.deadline = self.bus.ms().wrapping_add(FWDL_WAIT_MS);
                        self.stage = Stage::PathH2c;
                    }
                    Err(e) => self.fail(FAIL_CPU, format_args!("{:?}", e)),
                }
            }
            Stage::PathH2c => {
                if mac::fwdl_path_ready(&mut self.bus, true) {
                    self.stage = Stage::HdrSend;
                } else if (self.bus.ms().wrapping_sub(self.deadline) as i32) > 0 {
                    self.retry_or_fail(FAIL_H2C_PATH, format_args!("H2C path not ready"));
                } else {
                    self.after_ms(1);
                }
            }
            Stage::HdrSend => {
                let Some(i) = self.info else { return self.fail(FAIL_FWPARSE, format_args!("no info")) };
                let mut hdr = [0u8; 32 + fw::SEC_MAX * 16];
                let n = fw::tweak_hdr_v0(self.suit, &i, &mut hdr);
                let h = pci::fwhdr_dl_hdr(n as u32);
                match self.pci.fwcmd_submit(&mut self.bus, Some(h), &hdr[..n], false) {
                    Ok(()) => {
                        self.deadline = self.bus.ms().wrapping_add(FWDL_WAIT_MS);
                        self.stage = Stage::PathFwdl;
                    }
                    Err(PciErr::Full) => self.after_ms(1),
                    Err(e) => self.fail(FAIL_HDR, format_args!("{:?}", e)),
                }
            }
            Stage::PathFwdl => {
                if mac::fwdl_path_ready(&mut self.bus, false) {
                    self.bus.w32(R_AX_HALT_H2C_CTRL, 0);
                    self.bus.w32(R_AX_HALT_C2H_CTRL, 0);
                    crate::dnote!(self.bus, "RTW89.fwdl header ok");
                    self.stage = Stage::Sections;
                } else if (self.bus.ms().wrapping_sub(self.deadline) as i32) > 0 {
                    self.retry_or_fail(FAIL_FWDL_PATH, format_args!("FWDL path not ready"));
                } else {
                    self.after_ms(1);
                }
            }
            Stage::Sections => self.send_sections(),
            Stage::BbRfOn | Stage::MacInit | Stage::BbRfReset | Stage::TblBb | Stage::TxInitA | Stage::TxInitB | Stage::TblGain | Stage::TblRfB | Stage::TblRfA | Stage::NctlPre | Stage::NctlWait | Stage::TblNctl | Stage::Rfk | Stage::ChanSet | Stage::RfkChan | Stage::ScanPassive => self.step3(),
            Stage::Settle => {
                // 리눅스 `mdelay(5)`
                self.after_ms(5);
                self.deadline = self.wake.wrapping_add(FWDL_WAIT_MS);
                self.stage = Stage::WaitAlive;
            }
            Stage::WaitAlive => {
                let st = mac::fwdl_status(&mut self.bus);
                match st {
                    7 => {
                        crate::dnote!(self.bus, "RTW89.alive firmware ready (attempt {})", self.attempt);
                        self.stage = Stage::EfuseRead;
                    }
                    2..=4 => {
                        let why = ["", "", "checksum fail", "security fail", "cv not match"][st as usize];
                        self.retry_or_fail(FAIL_FWSTATUS, format_args!("{}", why));
                    }
                    _ if (self.bus.ms().wrapping_sub(self.deadline) as i32) > 0 => {
                        self.retry_or_fail(FAIL_ALIVE, format_args!("status={}", st));
                    }
                    _ => self.after_ms(1),
                }
            }
            Stage::EfuseRead => match self.efuse.step(&mut self.bus, self.cv, 48) {
                Ok(true) => {
                    let m = self.efuse.info.mac;
                    crate::dnote!(
                        self.bus,
                        "RTW89.efuse ok mac={:02X}:{:02X}:{:02X}:xx:xx:xx rfe={} xtal_k={} autoload={}",
                        m[0],
                        m[1],
                        m[2],
                        self.efuse.info.rfe_type,
                        self.efuse.info.xtal_k,
                        self.efuse.info.valid as u8
                    );
                    crate::dnote!(self.bus, "RTW89.stage1 done");
                    self.stage = Stage::BbRfOn;
                }
                Ok(false) => {}
                Err(e) => {
                    let _: EfuseErr = e;
                    self.fail(FAIL_EFUSE, format_args!("{:?}", e));
                }
            },
        }
    }

    /// 표 하나를 시작한다 (RF 는 `rf_table = {radiob, radioa}` 순서: B 경로 표가 먼저)
    fn begin_table(&mut self, st: Stage) {
        let (t, k): (&'static [[u32; 2]], TableKind) = match st {
            Stage::TblBb => (&phy_tables::BB[..], TableKind::Bb),
            Stage::TblGain => (&phy_tables::BB_GAIN[..], TableKind::BbGain),
            Stage::TblRfB => (&phy_tables::RADIO_B[..], TableKind::Rf(1)),
            Stage::TblRfA => (&phy_tables::RADIO_A[..], TableKind::Rf(0)),
            _ => (&phy_tables::NCTL[..], TableKind::Bb),
        };
        self.tbl = Some(TableRun::new(t, k));
        self.stage = st;
    }

    fn run_table(&mut self, next: Stage) {
        let (rfe, cv) = (self.efuse.info.rfe_type, self.cv);
        let Some(t) = self.tbl.as_mut() else { return self.fail(FAIL_PHYTBL, format_args!("no table")) };
        match t.step(&mut self.bus, rfe, cv, &mut self.gain, 64) {
            Ok(true) => {
                crate::dnote!(self.bus, "RTW89.table {:?} rows={}", self.stage, t.applied);
                self.tbl = None;
                match next {
                    Stage::NctlPre | Stage::Rfk | Stage::ChanSet | Stage::TxInitA => self.stage = next,
                    s => self.begin_table(s),
                }
            }
            Ok(false) => self.wake = t.wake(),
            Err(e) => {
                let st = self.stage;
                self.fail(FAIL_PHYTBL, format_args!("{:?} {:?}", st, e))
            }
        }
    }

    /// 3단계 앞부분 (리눅스 `rtw89_core_start` 의 순서에서 RFK·송신 세기 뺀 것)
    fn step3(&mut self) {
        match self.stage {
            Stage::BbRfOn => match chan::enable_bb_rf(&mut self.bus) {
                Ok(()) => {
                    self.mi = MacInit::new();
                    self.stage = Stage::MacInit;
                }
                Err(e) => self.fail(FAIL_BBRF, format_args!("on {:?}", e)),
            },
            Stage::MacInit => match self.mi.step(&mut self.bus) {
                Ok(mac_init::Flow::Next) => {
                    if self.mi.done() {
                        crate::dnote!(self.bus, "RTW89.macinit ok");
                        self.stage = Stage::BbRfReset;
                    }
                }
                Ok(mac_init::Flow::Again) => self.after_ms(1),
                Err(e) => self.fail(FAIL_MACINIT, format_args!("{:?}", e)),
            },
            Stage::BbRfReset => {
                chan::disable_bb_rf(&mut self.bus);
                match chan::enable_bb_rf(&mut self.bus) {
                    Ok(()) => self.begin_table(Stage::TblBb),
                    Err(e) => self.fail(FAIL_BBRF, format_args!("reset {:?}", e)),
                }
            }
            Stage::TblBb => self.run_table(Stage::TxInitA),
            Stage::TxInitA => {
                crate::txpwr::init_unit_a(&mut self.bus);
                self.stage = Stage::TxInitB;
            }
            Stage::TxInitB => {
                crate::txpwr::init_unit_b(&mut self.bus);
                crate::dnote!(self.bus, "RTW89.txpwr init_unit ok");
                self.begin_table(Stage::TblGain);
            }
            Stage::TblGain => self.run_table(Stage::TblRfB),
            Stage::TblRfB => self.run_table(Stage::TblRfA),
            Stage::TblRfA => self.run_table(Stage::NctlPre),
            Stage::NctlPre => {
                phy::nctl_preinit_start(&mut self.bus);
                self.nctl_tries = 0;
                self.stage = Stage::NctlWait;
            }
            Stage::NctlWait => {
                if phy::nctl_poll(&mut self.bus) == 4 {
                    self.begin_table(Stage::TblNctl);
                } else {
                    self.nctl_tries += 1;
                    if self.nctl_tries > 100 {
                        self.fail(FAIL_NCTL, format_args!("0x8080 never 4"));
                    } else {
                        self.after_ms(1);
                    }
                }
            }
            Stage::TblNctl => self.run_table(Stage::Rfk),
            Stage::Rfk => {
                if self.rfk.pc_idle() {
                    let now = self.bus.ms();
                    self.rfk.begin_init(now);
                }
                if self.rfk.step(&mut self.bus) {
                    // 교정이 실패해도 접속은 계속한다 (리눅스도 같다) — 로그만 남긴다
                    crate::dnote!(self.bus, "RTW89.rfk init (rck+dack+rxdck) fail=0x{:X}", self.rfk.fail_mask);
                    self.stage = Stage::ChanSet;
                }
            }
            Stage::ChanSet => {
                if self.job.is_none() {
                    // 칩 수정판 CAV 는 cv 0 으로 본다 (`rtwdev->hal.cv == CHIP_CAV`)
                    let plan = crate::txpwr::TxPlan::from_efuse(&self.efuse.info);
                    crate::dnote!(self.bus, "RTW89.txpwr plan level={:?} cap_half_db={} efuse_parsed={}", plan.level, plan.cap(), self.efuse.info.tx.parsed as u8);
                    self.plan = plan;
                    match ChanJob::with_plan(1, self.cv == 0, plan) {
                        Ok(j) => self.job = Some(j),
                        Err(e) => return self.fail(FAIL_CHAN, format_args!("{:?}", e)),
                    }
                }
                let Some(j) = self.job.as_mut() else { return };
                match j.step(&mut self.bus, &self.gain) {
                    Ok(chan::Flow::Next) => {}
                    Ok(chan::Flow::Done) => {
                        crate::dnote!(self.bus, "RTW89.chan ok ch=1 (txpower capped, rx_dck+iqk follow)");
                        self.job = None;
                        self.rfk = crate::rfk::Rfk::new();
                        self.stage = Stage::RfkChan;
                    }
                    Err(e) => self.fail(FAIL_CHAN, format_args!("{:?}", e)),
                }
            }
            Stage::RfkChan => {
                if self.rfk.pc_idle() {
                    let now = self.bus.ms();
                    self.rfk.begin_chan_iqk(now, 1, self.iqk_times, self.iqk_fail_cnt);
                }
                if self.rfk.step(&mut self.bus) {
                    // 실패해도 접속은 계속한다 — 로그만 남긴다
                    self.iqk_times = self.rfk.iqk.times;
                    self.iqk_fail_cnt = self.rfk.iqk.fail_cnt;
                    crate::dnote!(self.bus, "RTW89.rfk chan ch=1 (rxdck+iqk) fail=0x{:X}", self.rfk.fail_mask);
                    self.rx.reset();
                    let cav = self.cv == 0;
                    self.scan.begin_with_plan(&mut self.bus, cav, self.plan);
                    self.stage = Stage::ScanPassive;
                }
            }
            Stage::ScanPassive => {
                let now = self.bus.ms();
                match self.scan.step(&mut self.bus, &self.gain, &mut self.rx, now) {
                    Ok(()) => {
                        if self.scan.listening() {
                            self.after_ms(1);
                        }
                        if self.scan.done() {
                            // 이름은 적지 않는다 (개수만)
                            crate::dnote!(self.bus, "RTW89.scan passive res=ok aps={} beacons={} frames={} rx_bad={}", self.scan.aps.len(), self.scan.beacons, self.scan.frames, self.rx.bad);
                            crate::dnote!(self.bus, "RTW89.stage3a done (8852C: no tssi / dpk / connect)");
                            self.stage = Stage::Done;
                            self.state = DevState::Failed(STAGE1_DONE);
                        }
                    }
                    Err(e) => self.fail(FAIL_SCAN, format_args!("{:?}", e)),
                }
            }
            _ => {}
        }
    }

    /// 구역 조각 보내기: 한 걸음에 몇 개 (링이 차면 다음 걸음)
    fn send_sections(&mut self) {
        let Some(i) = self.info else { return self.fail(FAIL_FWPARSE, format_args!("no info")) };
        let mut sent = 0;
        while self.sec_idx < i.section_num {
            let s = i.sec[self.sec_idx];
            let total = if s.ignore {
                0
            } else if s.len_override != 0 && s.len_override <= s.len {
                s.len_override
            } else {
                s.len
            };
            if self.sec_off >= total {
                self.sec_idx += 1;
                self.sec_off = 0;
                continue;
            }
            let n = (total - self.sec_off).min(i.part_size);
            let a = (s.off + self.sec_off) as usize;
            let Some(chunk) = self.suit.get(a..a + n as usize) else { return self.fail(FAIL_SECTION, format_args!("range")) };
            match self.pci.fwcmd_submit(&mut self.bus, None, chunk, true) {
                Ok(()) => {
                    self.sec_off += n;
                    sent += 1;
                    if sent >= 8 {
                        return;
                    }
                }
                Err(PciErr::Full) => {
                    self.after_ms(1);
                    return;
                }
                Err(e) => return self.fail(FAIL_SECTION, format_args!("{:?}", e)),
            }
        }
        // 다 보냈다. 링이 비기를 기다린 뒤 5 ms 쉬고 상태를 본다.
        if self.pci.fwcmd_outstanding(&mut self.bus) == 0 {
            crate::dnote!(self.bus, "RTW89.fwdl sections sent");
            self.stage = Stage::Settle;
        } else {
            self.after_ms(1);
        }
    }
}
