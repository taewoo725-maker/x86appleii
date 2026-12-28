// made in Kim.T.W. 수정일 : 2026-12-19
//! 채널 바꾸기·보정 (3단계). 할 일을 [`Op`] 표([`Prog`])로 적어 두고 [`Runner`] 가 한 걸음에 하나(또는 MCU 꾸러미 하나)씩 한다 — 오래 막지 않는다.
//!
//! 차례와 값은 MediaTek 원본 `chips/mt76x0.c` (GPL-2.0-or-later): `MT76x0_ChipSwitchChannel` → `SelectBandMT76x0`·`SetRfChFreqParametersMT76x0`·
//! `MT76x0_VCO_CalibrationMode3`·`MT76x0_Calibration`. 채널 표는 스크립트가 원본에서 뽑아 만든다 ([`crate::chan_tab`]).
//!
//! 원본과 다른 곳 (설계 문서 "3단계" 에 같은 표): ① 5 GHz 는 하지 않는다 (원본 `rtmp_mac_set_band` 소스가 없고 리눅스 `phy.c` 는 GPL-2.0-only).
//! ② 같은 대역 안에서 채널만 바꿀 때는 대역 표(RF 표·BW·대역 줄)를 다시 쓰지 않는다 (값이 채널과 상관없는 상수 — 리눅스도 대역이 바뀔 때만 쓴다).
//! ③ 안테나·PA 는 내부 PA·20 MHz 로 가정, TX 전력·TSSI 는 건드리지 않는다 (MAC 표의 처음 값). ④ `rtmp_mac_set_band` 는 리눅스 `mt76x02_phy_set_band` 와 같게 적었다.

use crate::bus::{Regs, UsbBus};
use crate::chan_tab::{FREQ_2G, Freq};
use crate::init::rf_switch_pick;
use crate::mcu::{self, Pending, Seq};
use crate::regs::*;
use crate::tables;

/// 한 줄 할 일
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Wr(u32, u32),
    /// (주소, 지울 비트, 넣을 값)
    Rmw(u32, u32, u32),
    /// RF 쓰기 (뱅크, 번호, 값) — 이어진 것은 한 MCU 꾸러미로
    Rf(u8, u8, u8),
    /// RF 표 통째로
    RfTab(&'static [tables::RfPair]),
    /// RF 바꿈 표에서 이 대역·폭 줄만 (`true` = 폭 표)
    RfSw(&'static [tables::RfSwitch], bool),
    /// RF 읽고 쓰기 (뱅크, 번호, 지울 비트, 넣을 값)
    RfRmw(u8, u8, u8, u8),
    /// RF 를 읽어 (값 & 가림) 이 같지 않으면 다음 `skip` 줄을 건너뜀 (뱅크, 번호, 가림, 같아야 할 값, 건너뛸 줄 수)
    RfGuard(u8, u8, u8, u8, u8),
    /// 보정 (번호, 값) — 펌웨어 응답을 기다림
    Cal(u32, u32),
    /// 기다림 (ms, 1 이상)
    Delay(u32),
    /// 레지스터를 읽어 칸(0·1)에 기억 / 기억해 둔 것을 되씀
    Save(u32, u8),
    Rest(u32, u8),
    /// WPDMA 가 쉴 때까지 (한도 ms)
    PollIdle(u32),
}

pub const PROG_MAX: usize = 160;

/// 할 일 표
pub struct Prog {
    pub ops: [Op; PROG_MAX],
    pub len: usize,
}

impl Prog {
    pub const fn new() -> Self {
        Self { ops: [Op::Delay(1); PROG_MAX], len: 0 }
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }

    pub fn push(&mut self, o: Op) {
        // 표는 이 파일의 짜임으로만 채워 한도를 넘지 않는다 (시험이 가장 긴 표를 잼). 넘으면 맨 끝 줄을 덮어쓰지 않고 버린다.
        if self.len < PROG_MAX {
            self.ops[self.len] = o;
            self.len += 1;
        }
    }

    pub fn as_slice(&self) -> &[Op] {
        &self.ops[..self.len]
    }
}

impl Default for Prog {
    fn default() -> Self {
        Self::new()
    }
}

/// 2.4 GHz 채널 표 줄 (1..=14)
pub fn freq_of(ch: u8) -> Option<&'static Freq> {
    FREQ_2G.iter().find(|f| f.ch == ch)
}

/// 원본 `SetRfChFreqParametersMT76x0` 의 RF 쓰기 차례 (PLL)
pub fn pll_ops(p: &mut Prog, f: &Freq) {
    use Op::*;
    p.push(Rf(0, 37, f.r37));
    p.push(Rf(0, 36, f.r36));
    p.push(Rf(0, 35, f.r35));
    p.push(Rf(0, 34, f.r34));
    p.push(Rf(0, 33, f.r33));
    p.push(RfRmw(0, 32, 0xE0, f.r32_b7b5));
    p.push(RfRmw(0, 32, 0x1F, f.r32_b4b0));
    p.push(RfRmw(0, 31, 0xE0, f.r31_b7b5));
    p.push(RfRmw(0, 31, 0x1F, f.r31_b4b0));
    // SDM 채널이 아닌 줄 (2.4 GHz 는 모두 이쪽)
    p.push(RfRmw(0, 30, 0x80, f.r30_b7));
    p.push(RfRmw(0, 30, 0x7C, f.r30_b6b2));
    p.push(RfRmw(0, 30, 0x02, f.r30_b1 << 1));
    p.push(Rf(0, 29, (f.pll_n & 0xFF) as u8));
    p.push(RfRmw(0, 30, 0x01, ((f.pll_n >> 8) & 1) as u8));
    p.push(RfRmw(0, 28, 0xC0, f.r28_b7b6));
    p.push(RfRmw(0, 28, 0x30, f.r28_b5b4));
    p.push(RfRmw(0, 28, 0x0C, f.r28_b3b2));
    p.push(Rf(0, 26, (f.sdm_k & 0xFF) as u8));
    p.push(Rf(0, 27, ((f.sdm_k >> 8) & 0xFF) as u8));
    p.push(RfRmw(0, 28, 0x03, ((f.sdm_k >> 16) & 3) as u8));
    p.push(RfRmw(0, 24, 0x03, f.r24_b1b0));
}

/// 원본 `MT76x0_VCO_CalibrationMode3` (R04 의 방식 칸이 0x30 일 때만)
pub fn vco3_ops(p: &mut Prog, ch: u8) {
    use Op::*;
    let r03 = match ch {
        1 | 7 | 9 | 13.. => 0x63,
        3 | 4 | 10 => 0x53,
        _ => 0x43,
    };
    p.push(RfGuard(0, 4, 0x70, 0x30, 6));
    p.push(RfRmw(0, 6, 0x0F, 0x09));
    p.push(Rf(0, 5, 0)); // 원본: 0 이 아니면 0 을 씀 — 0 이면 쓰나 마나
    p.push(RfRmw(0, 4, 0x07, 0));
    p.push(RfRmw(0, 3, 0x77, r03));
    p.push(RfRmw(0, 4, 0x80, 0x80));
    p.push(Delay(3)); // 원본 2.2 ms
}

/// 채널 바꾸기를 `p` 뒤에 더한다 (원본 `MT76x0_ChipSwitchChannel`, 20 MHz·2.4 GHz). `full` = 대역 표까지 다 씀(처음·대역 바뀜), `scan` = 훑는 중(끝에 RXDC 보정)
pub fn set_channel(p: &mut Prog, ch: u8, full: bool, scan: bool) -> bool {
    use Op::*;
    let Some(f) = freq_of(ch) else { return false };
    if full {
        // EXT_CCA_CFG (20 MHz): 아래 12 비트 = 0x1E4
        p.push(Rmw(EXT_CCA_CFG, 0xFFF, 0x1E4));
        // SelectBandMT76x0 (2.4 GHz)
        p.push(RfTab(&tables::RF_2G_CH0));
        p.push(Rf(5, 0, 0x45));
        p.push(Rf(6, 0, 0x44));
        // rtmp_mac_set_band(BAND_24G) = 리눅스 mt76x02_phy_set_band: 2G 비트 켜고 5G 비트 끄고 위쪽 40 MHz 끔
        p.push(Rmw(TX_BAND_CFG, 0x7, 0x4));
        p.push(Wr(TX_ALC_VGA3, 0x0005_0007));
        p.push(Wr(TX0_RF_GAIN_CORR, 0x003E_0002));
    }
    pll_ops(p, f);
    if full {
        p.push(RfSw(&tables::RF_BW_SWITCH, true));
        p.push(RfSw(&tables::RF_BAND_SWITCH, false));
        // 내부 PA: RF_MISC 의 바깥 PA 비트 둘을 끈 채 둠 (바깥 PA 방식이면 원본은 0x8 을 켬 — 이 블록은 내부 PA 가정)
        p.push(Rmw(RF_MISC, 0xC, 0));
        p.push(Wr(TX0_RF_GAIN_ATTEN, 0x6370_7400));
        p.push(Rmw(TX_ALC_CFG_1, !0x8964_00FFu32, 0));
    }
    // 14 번 채널은 일본 TX 거름
    p.push(Rmw(BBP_CORE_R1, 0x20, if ch == 14 { 0x20 } else { 0 }));
    vco3_ops(p, ch);
    if scan {
        p.push(Cal(CAL_RXDCOC, 1));
    }
    p.push(Delay(1));
    p.push(Wr(XIFS_TIME_CFG, 0x33A4_100A));
    p.len < PROG_MAX
}

/// 켠 뒤 한 번 하는 보정 (원본 `MT76x0_Calibration` 의 R 보정 + 전체 보정 차례)
pub fn full_cal(p: &mut Prog) {
    use Op::*;
    p.push(Save(TX_ALC_CFG_0, 0));
    p.push(Wr(TX_ALC_CFG_0, 0));
    p.push(Delay(1));
    p.push(Save(BBP_REG_2124, 1));
    p.push(Wr(BBP_REG_2124, 0xFFFF_FF7E));
    p.push(Cal(CAL_RXDCOC, 0));
    p.push(Cal(CAL_LC, 0));
    p.push(Cal(CAL_LOFT, 0));
    p.push(Cal(CAL_TXIQ, 0));
    p.push(Cal(CAL_TX_GROUP_DELAY, 0));
    p.push(Cal(CAL_RXIQ, 0));
    p.push(Cal(CAL_RX_GROUP_DELAY, 0));
    p.push(Rest(BBP_REG_2124, 1));
    p.push(Rest(TX_ALC_CFG_0, 0));
    p.push(Delay(100));
    p.push(Cal(CAL_RXDCOC, 1));
}

/// 실패 까닭 (기록 번호 90..)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadioFail {
    /// MCU 명령 실패 (할 일 번호, 오류: -2 응답 없음, 그 밖에는 USB 오류)
    Mcu(u8, i32),
    Usb(i32),
    /// WPDMA 가 안 쉼
    Busy,
    /// 보정이 답하지 않음 (할 일 번호) — 접속은 계속할 수 있어 치명적이지 않다
    CalTimeout(u8),
}

impl RadioFail {
    pub fn code(&self) -> i32 {
        match self {
            Self::Mcu(..) => 91,
            Self::Usb(_) => 92,
            Self::Busy => 93,
            Self::CalTimeout(_) => 94,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Busy,
    Done,
    Failed(RadioFail),
}

fn past(now: u32, t: u32) -> bool {
    now.wrapping_sub(t) as i32 >= 0
}

/// 한 걸음이 최대로 보내는 보정 응답 기다림 (ms) — 보정은 몇십~몇백 ms 걸린다
pub const CAL_WAIT_MS: u32 = 1500;

/// 표를 한 줄씩 한다
pub struct Runner {
    pc: usize,
    sub: usize,
    pending: Option<Pending>,
    due: u32,
    deadline: u32,
    val: u8,
    saved: [u32; 2],
    skip: u8,
    /// 보낸 MCU 꾸러미 수
    pub msgs: u16,
}

impl Runner {
    pub const fn new() -> Self {
        Self { pc: 0, sub: 0, pending: None, due: 0, deadline: 0, val: 0, saved: [0; 2], skip: 0, msgs: 0 }
    }

    pub fn restart(&mut self) {
        *self = Self::new();
    }

    /// 보정이 답하지 않았을 때 그 줄을 넘어 이어 간다
    pub fn resume_after_cal(&mut self) {
        self.next(1);
    }

    pub fn pc(&self) -> usize {
        self.pc
    }

    fn next(&mut self, n: usize) {
        self.pc += n;
        self.sub = 0;
        self.pending = None;
    }

    fn mcu_wait<B: UsbBus + ?Sized>(&mut self, bus: &mut B) -> Result<bool, RadioFail> {
        let Some(p) = self.pending else { return Ok(true) };
        match mcu::poll_resp(bus, &p) {
            Some(Ok(())) => {
                self.pending = None;
                Ok(true)
            }
            Some(Err(e)) => Err(RadioFail::Mcu(self.pc as u8, e)),
            None => Ok(false),
        }
    }

    /// 한 걸음. 표 `p` 를 끝까지 하면 `Done`
    pub fn step<B: UsbBus + ?Sized>(&mut self, r: &mut Regs<'_, B>, seq: &mut Seq, p: &Prog) -> RunStatus {
        let now = r.bus.ms();
        if self.pc >= p.len {
            return RunStatus::Done;
        }
        if !past(now, self.due) {
            return RunStatus::Busy;
        }
        match self.run(r, seq, p, now) {
            Ok(()) if self.pc >= p.len => RunStatus::Done,
            Ok(()) => RunStatus::Busy,
            Err(f) => RunStatus::Failed(f),
        }
    }

    fn run<B: UsbBus + ?Sized>(&mut self, r: &mut Regs<'_, B>, seq: &mut Seq, p: &Prog, now: u32) -> Result<(), RadioFail> {
        let pc = self.pc as u8;
        if self.skip > 0 && self.sub == 0 {
            let n = usize::from(self.skip).min(p.len - self.pc);
            self.skip = 0;
            self.next(n);
            return Ok(());
        }
        match p.ops[self.pc] {
            Op::Wr(a, v) => {
                r.wr(a, v);
                self.next(1);
            }
            Op::Rmw(a, m, v) => {
                r.rmw(a, m, v);
                self.next(1);
            }
            Op::Save(a, slot) => {
                self.saved[usize::from(slot & 1)] = r.rr(a);
                self.next(1);
            }
            Op::Rest(a, slot) => {
                r.wr(a, self.saved[usize::from(slot & 1)]);
                self.next(1);
            }
            Op::Delay(ms) => {
                if self.sub == 0 {
                    self.sub = 1;
                    self.due = now.wrapping_add(ms);
                } else {
                    self.next(1);
                }
            }
            Op::PollIdle(ms) => {
                if self.sub == 0 {
                    self.sub = 1;
                    self.deadline = now.wrapping_add(ms);
                }
                let v = r.rr(WPDMA_GLO_CFG);
                if v != !0 && v & (WPDMA_TX_BUSY | WPDMA_RX_BUSY) == 0 {
                    self.next(1);
                } else if past(now, self.deadline) {
                    return Err(RadioFail::Busy);
                } else {
                    self.due = now.wrapping_add(1);
                }
            }
            Op::Rf(..) => {
                if !self.mcu_wait(r.bus)? {
                    return Ok(());
                }
                if self.sub == 1 {
                    self.next(self.skip as usize);
                    self.skip = 0;
                    return Ok(());
                }
                let mut regs = [(0u8, 0u8, 0u8); mcu::PAIRS_PER_MSG];
                let mut n = 0;
                while n < regs.len() && self.pc + n < p.len {
                    let Op::Rf(b, rg, v) = p.ops[self.pc + n] else { break };
                    regs[n] = (b, rg, v);
                    n += 1;
                }
                self.pending = mcu::rf_random_write(r.bus, seq, &regs[..n], true).map_err(|e| RadioFail::Mcu(pc, e))?;
                self.msgs += 1;
                self.sub = 1;
                self.skip = n as u8;
            }
            Op::RfTab(tab) => {
                if !self.mcu_wait(r.bus)? {
                    return Ok(());
                }
                if self.sub >= tab.len() {
                    self.next(1);
                    return Ok(());
                }
                let end = (self.sub + mcu::PAIRS_PER_MSG).min(tab.len());
                self.pending = mcu::rf_random_write(r.bus, seq, &tab[self.sub..end], true).map_err(|e| RadioFail::Mcu(pc, e))?;
                self.msgs += 1;
                self.sub = end;
            }
            Op::RfSw(tab, bw_table) => {
                if !self.mcu_wait(r.bus)? {
                    return Ok(());
                }
                if self.sub == 1 {
                    self.next(1);
                    return Ok(());
                }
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
                    self.pending = mcu::rf_random_write(r.bus, seq, &pick[..n], true).map_err(|e| RadioFail::Mcu(pc, e))?;
                    self.msgs += 1;
                }
            }
            Op::RfRmw(bank, reg, clear, set) => self.rf_rmw(r.bus, seq, bank, reg, Some((clear, set)), pc)?,
            Op::RfGuard(bank, reg, mask, eq, skip) => {
                self.rf_rmw(r.bus, seq, bank, reg, None, pc)?;
                if self.sub == 99 {
                    self.skip = if self.val & mask == eq { 0 } else { skip };
                    self.next(1);
                }
            }
            Op::Cal(id, param) => {
                if self.sub == 0 {
                    let mut d = [0u8; 8];
                    d[..4].copy_from_slice(&id.to_le_bytes());
                    d[4..].copy_from_slice(&param.to_le_bytes());
                    self.pending = mcu::send(r.bus, seq, CMD_CALIBRATION_OP, &d, true, CAL_WAIT_MS).map_err(|e| RadioFail::Mcu(pc, e))?;
                    self.msgs += 1;
                    self.sub = 1;
                    self.due = now.wrapping_add(1);
                    return Ok(());
                }
                match self.mcu_wait(r.bus) {
                    Ok(true) => self.next(1),
                    Ok(false) => self.due = now.wrapping_add(1),
                    // 보정이 답하지 않으면 접속은 되도록 이어 간다 (부른 쪽이 알림만 남김)
                    Err(RadioFail::Mcu(_, -2)) => return Err(RadioFail::CalTimeout(pc)),
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    }

    /// RF 읽기(+쓰기) 작은 단계. `w = None` 이면 읽기만 하고 `sub = 99` 로 끝을 알린다
    fn rf_rmw<B: UsbBus + ?Sized>(&mut self, bus: &mut B, seq: &mut Seq, bank: u8, reg: u8, w: Option<(u8, u8)>, pc: u8) -> Result<(), RadioFail> {
        match self.sub {
            0 => {
                self.pending = mcu::rf_read_req(bus, seq, bank, reg).map_err(|e| RadioFail::Mcu(pc, e))?;
                self.msgs += 1;
                self.sub = 1;
            }
            1 => {
                let Some(p) = self.pending else { return Err(RadioFail::Mcu(pc, -3)) };
                let mut d = [0u8; 8];
                match mcu::poll_resp_data(bus, &p, &mut d) {
                    Some(Ok(n)) if n >= 5 => {
                        self.val = d[4];
                        self.pending = None;
                        self.sub = if w.is_some() { 2 } else { 99 };
                    }
                    Some(Ok(_)) => return Err(RadioFail::Mcu(pc, -4)),
                    Some(Err(e)) => return Err(RadioFail::Mcu(pc, e)),
                    None => {}
                }
            }
            2 => {
                let (clear, set) = w.unwrap_or((0, 0));
                let v = (self.val & !clear) | set;
                self.pending = mcu::rf_random_write(bus, seq, &[(bank, reg, v)], true).map_err(|e| RadioFail::Mcu(pc, e))?;
                self.msgs += 1;
                self.sub = 3;
            }
            _ => {
                if self.mcu_wait(bus)? {
                    self.next(1);
                }
            }
        }
        Ok(())
    }
}

impl Default for Runner {
    fn default() -> Self {
        Self::new()
    }
}
