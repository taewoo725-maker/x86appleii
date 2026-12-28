// made in Kim.T.W. 수정일 : 2026-12-20
//! (8852C) **수동 스캔** — 채널 1~13 을 차례로 맞추고 비콘만 듣는다. **아무것도 보내지 않는다** (프로브 요청·인증·결합 없음).
//! 송신 세기(`txpwr`)·전파 교정(RCK·DACK·RX DCK·IQK)은 이제 있지만 TSSI·DPK 와 보내는 길이 없어 여전히 **보내지 않는다** (RTW89.md §9). 채널은 장치 흐름이 채널 1 에 쓴 것과 **같은 송신 세기 계획**으로 맞춘다. 스캔 때는 받기 거르개에서 주소·비콘 확인을 풀어 주변 모든 공유기 프레임을 받는다
//! (리눅스 `FIF_BCN_PRBRESP_PROMISC`), 끝나면 기본값으로 되돌린다. 한 채널에 `DWELL_MS` 동안 머문다 (비콘 주기 100 ms 보다 길게).

use crate::chan::{ChanErr, ChanJob, Flow};
use crate::dot11::{self, ApList};
use crate::io::{Bus, RegIo};
use crate::phy::BbGain;
use crate::regs::*;
use crate::rx::{Rx, RxStep};
use crate::txpwr::TxPlan;

pub const DWELL_MS: u32 = 120;
/// 한 걸음에 처리하는 받기 칸 수
const RX_PER_STEP: usize = 4;
pub const SCRATCH: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanErr {
    Chan(ChanErr),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Tune,
    Listen,
    Done,
}

pub struct Scan {
    phase: Phase,
    ch: u8,
    cav: bool,
    /// 채널 맞출 때 쓰는 송신 세기 계획 (장치 흐름이 채널 1 에 쓴 것과 같은 계획)
    plan: TxPlan,
    wake: u32,
    job: Option<ChanJob>,
    pub aps: ApList,
    pub frames: u32,
    pub beacons: u32,
}

impl Scan {
    pub const fn new() -> Self {
        Self { phase: Phase::Idle, ch: crate::chan::CH_MIN, cav: false, plan: TxPlan::SAFE, wake: 0, job: None, aps: ApList::new(), frames: 0, beacons: 0 }
    }

    /// 시험용: 채널 맞출 때 쓰는 계획
    #[cfg(test)]
    pub(crate) fn plan(&self) -> TxPlan {
        self.plan
    }

    pub fn done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// 듣는 중이면 다음 걸음까지 1 ms 쉰다 (헛돌지 않게)
    pub fn listening(&self) -> bool {
        self.phase == Phase::Listen
    }

    pub fn channel(&self) -> u8 {
        self.ch
    }

    /// 시작: 받기 거르개를 풀고 첫 채널부터
    pub fn begin<B: Bus>(&mut self, b: &mut B, cav: bool) {
        self.begin_with_plan(b, cav, TxPlan::SAFE);
    }

    /// 시작 (송신 세기 계획을 정해서): 장치 흐름이 채널 1 에 쓴 계획과 같은 것을 넘긴다
    pub fn begin_with_plan<B: Bus>(&mut self, b: &mut B, cav: bool, plan: TxPlan) {
        *self = Self::new();
        self.cav = cav;
        self.plan = plan;
        set_filter(b, true);
        self.phase = Phase::Tune;
    }

    /// 한 걸음. 어디서 실패해도 거르개는 기본값으로 되돌린다.
    pub fn step<B: Bus>(&mut self, b: &mut B, gain: &BbGain, rx: &mut Rx, now: u32) -> Result<(), ScanErr> {
        match self.phase {
            Phase::Idle | Phase::Done => Ok(()),
            Phase::Tune => {
                if self.job.is_none() {
                    match ChanJob::with_plan(self.ch, self.cav, self.plan) {
                        Ok(j) => self.job = Some(j),
                        Err(e) => return self.fail(b, e),
                    }
                }
                let Some(j) = self.job.as_mut() else { return Ok(()) };
                match j.step(b, gain) {
                    Ok(Flow::Next) => Ok(()),
                    Ok(Flow::Done) => {
                        self.job = None;
                        self.wake = now.wrapping_add(DWELL_MS);
                        self.phase = Phase::Listen;
                        Ok(())
                    }
                    Err(e) => self.fail(b, e),
                }
            }
            Phase::Listen => {
                let mut scr = [0u8; SCRATCH];
                for _ in 0..RX_PER_STEP {
                    match rx.next(b, &mut scr) {
                        RxStep::None => break,
                        RxStep::Skipped => {}
                        RxStep::Frame(i) => {
                            self.frames += 1;
                            if i.crc_err || i.icv_err {
                                continue;
                            }
                            let f = &scr[i.off..i.off + i.len];
                            if let Some(ap) = dot11::parse_beacon(f, dot11::chan_freq(u32::from(self.ch)), -70) {
                                self.beacons += 1;
                                self.aps.add(&ap);
                            }
                        }
                    }
                }
                let _ = rx.rpq_drain(b, RX_PER_STEP);
                if (now.wrapping_sub(self.wake) as i32) >= 0 {
                    if self.ch >= crate::chan::CH_MAX {
                        set_filter(b, false);
                        self.phase = Phase::Done;
                    } else {
                        self.ch += 1;
                        self.phase = Phase::Tune;
                    }
                }
                Ok(())
            }
        }
    }

    fn fail<B: Bus>(&mut self, b: &mut B, e: ChanErr) -> Result<(), ScanErr> {
        set_filter(b, false);
        self.job = None;
        self.phase = Phase::Done;
        Err(ScanErr::Chan(e))
    }
}

impl Default for Scan {
    fn default() -> Self {
        Self::new()
    }
}

/// 받기 거르개: 스캔 중에는 비콘·방송·A1 비교를 푼다
pub fn set_filter<B: Bus>(b: &mut B, promisc: bool) {
    let mut v = crate::mac_init::RX_FLTR_DEFAULT;
    if promisc {
        v &= !(B_AX_A_BCN_CHK_EN | B_AX_A_BC | B_AX_A_A1_MATCH);
    }
    b.mask32(R_AX_RX_FLTR_OPT, B_AX_RX_FLTR_CFG_MASK, v);
}
