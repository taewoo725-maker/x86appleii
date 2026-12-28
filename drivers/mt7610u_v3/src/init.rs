// made in Kim.T.W. 수정일 : 2026-12-19
//! 칩 켜기 **2단계** — MAC·BBP·RF 처음 설정 ([`MacInit::step`], 1단계 [`crate::chip::Bringup`] 이 끝난 뒤).
//!
//! 차례와 값은 **MediaTek 원본 드라이버**(GPL-2.0-or-later, `mt7610u_wifi_sta_v3002_dpo_20130916`)를 따른다:
//! `NICInitializeAsic` (rtmp_init.c) → `NICInitMT76x0MacRegisters`·`NICInitBBP`·`NICInitMT76x0BbpRegisters`·`NICInitMT76x0RFRegisters` (mt76x0.c).
//! 리눅스 mt76x0 (`init.c`·`phy.c`·`initvals*.h`, GPL-2.0-only) 의 코드·표는 옮기지 않았다 — 값 확인에만 견주었다.
//!
//! 할 일은 [`PROGRAM`] 표 한 줄씩 한다. 한 걸음 = 레지스터 몇 개 또는 MCU 꾸러미 하나(+응답 보기)라 오래 막지 않는다.
//! MCU 명령(표 쓰기·RF 읽기)은 1단계의 Q_SELECT 뒤라 원본처럼 "MCU 로 보내기" 방식을 쓴다.
//!
//! 원본과 다른 곳: 2.4 GHz·20 MHz 로만 처음 설정한다(원본도 처음은 같음 — 채널을 고를 때 대역을 다시 쓴다, 다음 단계).
//! `AsicSendCommandToMcu(0x72)` 는 원본에서도 RT65xx 이면 아무것도 안 하므로 뺐다.

use crate::bus::{Regs, UsbBus};
use crate::mcu::{self, Pending, Seq};
use crate::regs::*;
use crate::tables::{self, RegPair, RfPair, RfSwitch};

/// 한 줄 할 일
#[derive(Debug, Clone, Copy)]
pub enum Op {
    /// eFuse 16 바이트 (주소는 16 의 배수) → 기억
    Efuse(u32),
    Clear(u32, u32),
    Set(u32, u32),
    /// (주소, 지울 비트, 넣을 값)
    Rmw(u32, u32, u32),
    Wr(u32, u32),
    /// 읽기만 (셈틀 지우기)
    Rd(u32),
    /// (주소 & 가림) 이 0 이 될 때까지 (한도 ms)
    PollZero(u32, u32, u32),
    /// BBP 가 살아났나 (CORE_R0 가 0·!0 아님, 원본 20 번)
    BbpReady,
    /// MCU 로 MAC·BBP 표 쓰기
    Mcu(&'static [RegPair]),
    /// MCU 로 RF 표 쓰기
    Rf(&'static [RfPair]),
    /// BBP 바꿈 표에서 2.4 GHz·20 MHz 줄만 바로 쓰기
    BbpSwitchG20,
    /// RF 바꿈 표 (폭 표 = true: 원본 조건 "아래 8 비트 = BW_20 이고 G 대역", 대역 표 = false: "G 대역")
    RfSwitch(&'static [RfSwitch], bool),
    /// TR 스위치 방식이면 TX_SW_CFG1 고침 (eFuse 0x24 비트 5..4 = 3)
    Trsw,
    /// (주소, 두 낱말 무늬, 낱말 수) — 여러 낱말 쓰기 (원본 BURST_WRITE)
    Fill(u32, [u32; 2], u16),
    Wait(u32),
    /// RF B0.R22 = 수정 발진 보정 (eFuse 0x3A, 0xFF 면 0, 최대 0xBF)
    RfFreq,
    /// RF B0.R73 비트 7 을 켜기·끄기·켜기 (DAC 리셋)
    RfDac,
    /// RF B0.R04 비트 7 켜기 (VCO 보정 시작 — RF 설정 맨 끝)
    RfVco,
}

use Op::*;

/// BBP CORE_R0 (원본 rlt_phy.h `BBP_CORE + 0`)
const BBP_CORE_R0: u32 = 0x2000;
const BCN_OFFSET0: u32 = 0x041C;

/// 2단계 할 일 표 (원본 순서)
pub const PROGRAM: &[Op] = &[
    Efuse(0x20),
    Efuse(0x30),
    // NICInitializeAsic (USB): PBF_SYS_CTRL 비트 13 지움 → 공통 MAC 표
    Clear(PBF_SYS_CTRL, 0x2000),
    Mcu(&tables::MAC_COMMON),
    // AsicInitBcnBuf (RLT): 비콘 자리 4개
    Wr(BCN_OFFSET0, 0x1810_0800),
    Wr(BCN_OFFSET0 + 4, 0x3830_2820),
    Wr(BCN_OFFSET0 + 8, 0x5850_4840),
    Wr(BCN_OFFSET0 + 12, 0x7870_6860),
    // NICInitMT76x0MacRegisters
    Mcu(&tables::MAC_MT76X0),
    Trsw,
    Clear(MAC_SYS_CTRL, MAC_SYS_RESET_CSR | MAC_SYS_RESET_BBP),
    Set(EXT_CCA_CFG, 0x0000_F000),
    Clear(FCE_L2_STUFF, FCE_L2_WR_MPDU_LEN_EN),
    Rmw(WMM_CTRL, 0x3FF, 0x201),
    // BB·RF 안정 기다림 (원본 100 × 1 ms)
    PollZero(MAC_STATUS_CFG, 0x3, 100),
    Wr(H2M_BBP_AGENT, 0),
    Wr(H2M_MAILBOX_CSR, 0),
    Wr(H2M_INT_SRC, 0),
    Wait(1),
    // NICInitBBP → NICInitMT76x0BbpRegisters
    BbpReady,
    Mcu(&tables::BBP_INIT),
    BbpSwitchG20,
    Mcu(&tables::DCOC),
    Set(MAX_LEN_CFG, 0x3FFF),
    // WCID 표 (254 × 8 바이트: ff..ff / 00ffffff)
    Fill(MAC_WCID_BASE, [0xFFFF_FFFF, 0x00FF_FFFF], 254 * 2),
    // NicResetRawCounters
    Rd(RX_STA_CNT0),
    Rd(RX_STA_CNT0 + 4),
    Rd(RX_STA_CNT0 + 8),
    Rd(RX_STA_CNT0 + 12),
    Rd(RX_STA_CNT0 + 16),
    Rd(RX_STA_CNT0 + 20),
    // 굳은 리셋: 공유 키 방식·WCID 속성
    Fill(SHARED_KEY_MODE_BASE, [0, 0], 4),
    Fill(MAC_WCID_ATTRIBUTE_BASE, [1, 1], 256),
    // AsicDisableSync
    Clear(BCN_TIME_CFG, BCN_TIME_SYNC_BITS),
    Rd(RX_STA_CNT0),
    Rd(RX_STA_CNT0 + 4),
    Rd(RX_STA_CNT0 + 8),
    Rd(RX_STA_CNT0 + 12),
    Rd(RX_STA_CNT0 + 16),
    Rd(RX_STA_CNT0 + 20),
    Rmw(USB_CYC_CFG, 0xFF, 0x1E),
    Wr(TXOP_CTRL_CFG, 0x583F),
    // NICInitMT76x0RFRegisters
    Rf(&tables::RF_CENTRAL),
    Rf(&tables::RF_2G_CH0),
    Rf(&tables::RF_5G_CH0),
    Rf(&tables::RF_VGA_CH0),
    RfSwitch(&tables::RF_BW_SWITCH, true),
    RfSwitch(&tables::RF_BAND_SWITCH, false),
    RfFreq,
    RfDac,
    RfVco,
];

/// 실패 까닭 (기록 번호 80..)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitFail {
    Efuse,
    /// BB·RF 가 안 섬
    MacStatus,
    BbpDead,
    /// MCU 명령 실패 (할 일 번호, 오류)
    Mcu(u8, i32),
    Usb(i32),
}

impl InitFail {
    pub fn code(&self) -> i32 {
        match self {
            Self::Efuse => 80,
            Self::MacStatus => 81,
            Self::BbpDead => 82,
            Self::Mcu(..) => 83,
            Self::Usb(_) => 84,
        }
    }
}

/// 2단계가 알게 된 것
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InitInfo {
    /// eFuse 0x20..0x3F
    pub ee: [u8; 32],
    /// MCU 꾸러미 수
    pub mcu_msgs: u16,
    pub rf_r22: u8,
    pub ms: u32,
}

/// Fill 한 번의 제어 요청 크기 (호스트 한도 64 바이트)
const FILL_CHUNK: usize = 64;
/// Fill 한 걸음의 제어 요청 수
const FILL_PER_STEP: usize = 8;
const EFUSE_MS: u32 = 1000;

/// 2단계 걸음 결과
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitStatus {
    Busy,
    Ready,
    Failed(InitFail),
}

pub struct MacInit {
    pc: usize,
    /// 한 줄 안의 진행 (표 줄 번호·낱말 번호·작은 단계)
    sub: usize,
    pending: Option<Pending>,
    due: u32,
    deadline: u32,
    t0: u32,
    started: bool,
    /// RF 읽은 값
    rf_val: u8,
    pub info: InitInfo,
    fail: Option<InitFail>,
}

impl Default for MacInit {
    fn default() -> Self {
        Self::new()
    }
}

fn past(now: u32, t: u32) -> bool {
    now.wrapping_sub(t) as i32 >= 0
}

/// 폭 표 조건 (원본: BBPCurrentBW(=BW_20) 와 같거나, 아래 8 비트가 BW_20 이고 G 대역)
pub fn rf_switch_pick(bw_band: u32, bw_table: bool) -> bool {
    if bw_table {
        bw_band == tables::BW_20 || ((bw_band & 0xFF) == tables::BW_20 && bw_band & tables::RF_G_BAND != 0)
    } else {
        bw_band & tables::RF_G_BAND != 0
    }
}

impl MacInit {
    pub const fn new() -> Self {
        Self { pc: 0, sub: 0, pending: None, due: 0, deadline: 0, t0: 0, started: false, rf_val: 0, info: InitInfo { ee: [0xFF; 32], mcu_msgs: 0, rf_r22: 0, ms: 0 }, fail: None }
    }

    pub fn status(&self) -> InitStatus {
        match (self.fail, self.pc >= PROGRAM.len()) {
            (Some(f), _) => InitStatus::Failed(f),
            (None, true) => InitStatus::Ready,
            _ => InitStatus::Busy,
        }
    }

    /// 지금 하는 할 일 번호 (기록용)
    pub fn pc(&self) -> usize {
        self.pc
    }

    fn ee(&self, off: usize) -> u16 {
        let i = off - 0x20;
        u16::from_le_bytes([self.info.ee[i], self.info.ee[i + 1]])
    }

    fn next(&mut self) {
        self.pc += 1;
        self.sub = 0;
        self.pending = None;
    }

    /// 한 걸음
    pub fn step<B: UsbBus + ?Sized>(&mut self, bus: &mut B, seq: &mut Seq) -> InitStatus {
        if self.status() != InitStatus::Busy {
            return self.status();
        }
        let now = bus.ms();
        if !self.started {
            self.started = true;
            self.t0 = now;
        }
        if !past(now, self.due) {
            return InitStatus::Busy;
        }
        let mut r = Regs::new(bus);
        let res = self.run(&mut r, seq, now);
        let errs = r.errs;
        let last = r.last_err;
        if let Err(f) = res {
            self.fail = Some(f);
        } else if errs > 0 {
            self.fail = Some(InitFail::Usb(last));
        }
        if self.pc >= PROGRAM.len() && self.fail.is_none() {
            self.info.ms = bus.ms().wrapping_sub(self.t0);
        }
        self.status()
    }

    /// MCU 꾸러미를 보냈으면 응답을 본다: Ok(true) = 끝
    fn mcu_wait<B: UsbBus + ?Sized>(&mut self, bus: &mut B) -> Result<bool, InitFail> {
        let Some(p) = self.pending else { return Ok(true) };
        match mcu::poll_resp(bus, &p) {
            Some(Ok(())) => {
                self.pending = None;
                Ok(true)
            }
            Some(Err(e)) => Err(InitFail::Mcu(self.pc as u8, e)),
            None => Ok(false),
        }
    }

    fn run<B: UsbBus + ?Sized>(&mut self, r: &mut Regs<'_, B>, seq: &mut Seq, now: u32) -> Result<(), InitFail> {
        let pc = self.pc as u8;
        match PROGRAM[self.pc] {
            Efuse(addr) => {
                if self.sub == 0 {
                    let v = (r.rr(EFUSE_CTRL) & !(EFUSE_CTRL_AIN | EFUSE_CTRL_MODE)) | ((addr & !0xF) << 16) | EFUSE_CTRL_KICK;
                    r.wr(EFUSE_CTRL, v);
                    self.sub = 1;
                    self.deadline = now.wrapping_add(EFUSE_MS);
                    self.due = now.wrapping_add(1);
                    return Ok(());
                }
                if r.rr(EFUSE_CTRL) & EFUSE_CTRL_KICK != 0 {
                    if past(now, self.deadline) {
                        return Err(InitFail::Efuse);
                    }
                    self.due = now.wrapping_add(1);
                    return Ok(());
                }
                r.bus.delay_us(2);
                let base = (addr as usize).saturating_sub(0x20);
                // 비었으면(AOUT 모두 1) 0xFF 그대로
                if r.rr(EFUSE_CTRL) & EFUSE_CTRL_AOUT != EFUSE_CTRL_AOUT && base + 16 <= self.info.ee.len() {
                    for i in 0..4 {
                        let w = r.rr(EFUSE_DATA_BASE + 4 * i as u32).to_le_bytes();
                        self.info.ee[base + i * 4..base + i * 4 + 4].copy_from_slice(&w);
                    }
                }
                self.next();
            }
            Clear(a, m) => {
                r.clear(a, m);
                self.next();
            }
            Set(a, m) => {
                r.set(a, m);
                self.next();
            }
            Rmw(a, m, v) => {
                r.rmw(a, m, v);
                self.next();
            }
            Wr(a, v) => {
                r.wr(a, v);
                self.next();
            }
            Rd(a) => {
                let _ = r.rr(a);
                self.next();
            }
            PollZero(a, m, ms) => {
                if self.sub == 0 {
                    self.sub = 1;
                    self.deadline = now.wrapping_add(ms);
                }
                if r.rr(a) & m == 0 {
                    self.next();
                } else if past(now, self.deadline) {
                    return Err(InitFail::MacStatus);
                } else {
                    self.due = now.wrapping_add(1);
                }
            }
            BbpReady => {
                let v = r.rr(BBP_CORE_R0);
                if v != 0 && v != !0 {
                    self.next();
                } else {
                    self.sub += 1;
                    if self.sub >= 20 {
                        return Err(InitFail::BbpDead);
                    }
                    self.due = now.wrapping_add(1);
                }
            }
            Mcu(tab) => {
                if !self.mcu_wait(r.bus)? {
                    return Ok(());
                }
                if self.sub >= tab.len() {
                    self.next();
                    return Ok(());
                }
                let end = (self.sub + mcu::PAIRS_PER_MSG).min(tab.len());
                self.pending = mcu::random_write(r.bus, seq, &tab[self.sub..end], true).map_err(|e| InitFail::Mcu(pc, e))?;
                self.info.mcu_msgs += 1;
                self.sub = end;
            }
            Rf(tab) => {
                if !self.mcu_wait(r.bus)? {
                    return Ok(());
                }
                if self.sub >= tab.len() {
                    self.next();
                    return Ok(());
                }
                let end = (self.sub + mcu::PAIRS_PER_MSG).min(tab.len());
                self.pending = mcu::rf_random_write(r.bus, seq, &tab[self.sub..end], true).map_err(|e| InitFail::Mcu(pc, e))?;
                self.info.mcu_msgs += 1;
                self.sub = end;
            }
            BbpSwitchG20 => {
                let want = tables::RF_G_BAND | tables::RF_BW_20;
                for &(bw, a, v) in tables::BBP_SWITCH.iter() {
                    if bw & want == want {
                        r.wr(a, v);
                    }
                }
                self.next();
            }
            RfSwitch(tab, bw_table) => {
                if !self.mcu_wait(r.bus)? {
                    return Ok(());
                }
                if self.sub == 1 {
                    self.next();
                    return Ok(());
                }
                // 고른 줄을 원본 차례 그대로 한 꾸러미에 (원본은 한 줄씩 rlt_rf_write — 쓰는 차례는 같음)
                let mut pick = [(0u8, 0u8, 0u8); mcu::PAIRS_PER_MSG];
                let mut n = 0;
                for &(b, reg, bw, v) in tab.iter() {
                    if rf_switch_pick(bw, bw_table) && n < pick.len() {
                        pick[n] = (b, reg, v);
                        n += 1;
                    }
                }
                self.sub = 1;
                if n > 0 {
                    self.pending = mcu::rf_random_write(r.bus, seq, &pick[..n], true).map_err(|e| InitFail::Mcu(pc, e))?;
                    self.info.mcu_msgs += 1;
                }
            }
            Trsw => {
                if (self.ee(EE_TRSW) & 0x0030) >> 4 == 0x3 {
                    r.wr(TX_SW_CFG1, 0x0004_0200);
                }
                self.next();
            }
            Fill(base, pat, words) => {
                let total = usize::from(words) * 4;
                for _ in 0..FILL_PER_STEP {
                    if self.sub >= total {
                        break;
                    }
                    let n = (total - self.sub).min(FILL_CHUNK);
                    let mut b = [0u8; FILL_CHUNK];
                    for (k, c) in b[..n].chunks_mut(4).enumerate() {
                        let word = (self.sub / 4) + k;
                        c.copy_from_slice(&pat[word % 2].to_le_bytes());
                    }
                    let a = base + self.sub as u32;
                    let _ = r.vendor(RT_OUT, VEND_MULTI_WRITE, (a >> 16) as u16, a as u16, &mut b[..n]);
                    self.sub += n;
                }
                if self.sub >= total {
                    self.next();
                }
            }
            Wait(ms) => {
                if self.sub == 0 {
                    self.sub = 1;
                    self.due = now.wrapping_add(ms);
                } else {
                    self.next();
                }
            }
            RfFreq => {
                if !self.mcu_wait(r.bus)? {
                    return Ok(());
                }
                if self.sub == 1 {
                    self.next();
                    return Ok(());
                }
                let raw = (self.ee(EE_FREQ_OFFSET) & 0xFF) as u8;
                let v = if raw == 0xFF { 0 } else { raw.min(0xBF) };
                self.info.rf_r22 = v;
                self.pending = mcu::rf_random_write(r.bus, seq, &[(0, 22, v)], true).map_err(|e| InitFail::Mcu(pc, e))?;
                self.info.mcu_msgs += 1;
                self.sub = 1;
            }
            RfDac | RfVco => {
                let reg = if matches!(PROGRAM[self.pc], RfDac) { 73 } else { 4 };
                self.rf_rmw(r.bus, seq, reg, pc)?;
            }
        }
        Ok(())
    }

    /// RF 읽고 비트 7 을 쓰는 작은 단계: 0 읽기 요청 → 1 값 받음·쓰기(켬) → (R73 만) 2 끔 → 3 켬 → 끝
    fn rf_rmw<B: UsbBus + ?Sized>(&mut self, bus: &mut B, seq: &mut Seq, reg: u8, pc: u8) -> Result<(), InitFail> {
        match self.sub {
            0 => {
                self.pending = mcu::rf_read_req(bus, seq, 0, reg).map_err(|e| InitFail::Mcu(pc, e))?;
                self.info.mcu_msgs += 1;
                self.sub = 1;
            }
            1 => {
                let Some(p) = self.pending else { return Err(InitFail::Mcu(pc, -3)) };
                let mut d = [0u8; 8];
                match mcu::poll_resp_data(bus, &p, &mut d) {
                    Some(Ok(n)) if n >= 5 => {
                        self.rf_val = d[4];
                        self.pending = None;
                        self.sub = 2;
                    }
                    Some(Ok(_)) => return Err(InitFail::Mcu(pc, -4)),
                    Some(Err(e)) => return Err(InitFail::Mcu(pc, e)),
                    None => {}
                }
            }
            s => {
                if !self.mcu_wait(bus)? {
                    return Ok(());
                }
                // R73: 켬·끔·켬 (s = 2·3·4), R04: 켬 (s = 2)
                let last = if reg == 73 { 4 } else { 2 };
                if s > last {
                    self.next();
                    return Ok(());
                }
                let v = if s == 3 { self.rf_val & !0x80 } else { self.rf_val | 0x80 };
                self.pending = mcu::rf_random_write(bus, seq, &[(0, reg, v)], true).map_err(|e| InitFail::Mcu(pc, e))?;
                self.info.mcu_msgs += 1;
                self.sub = s + 1;
            }
        }
        Ok(())
    }
}
