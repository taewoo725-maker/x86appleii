// made in Kim.T.W. 수정일 : 2026-12-19
//! AR9003 집안 깨우기 1단계 — Linux v6.6.60 `ath9k/hw.c` (`__ath9k_hw_init`·`ath9k_hw_read_revisions`·`ath9k_hw_set_reset_reg`·`ath9k_hw_set_reset`·
//! `ath9k_hw_set_reset_power_on`·`ath9k_hw_set_power_awake`·`ath9k_hw_chip_test`)와 `ath9k/pci.c` 의 `ath_pci_probe` 앞부분(PCI 설정)을 옮긴 것.
//! Copyright (c) 2008-2011 Atheros Communications Inc. — ISC 허가 (Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies).
//!
//! 대상은 AR9565 (맥 판 0x2C0) 뿐이다. 다른 AR9003 칩은 판만 읽고 [`Error::NotStage1`] 로 멈춘다 — 칩마다 다른 곁가지(AR9300·AR9580 의 DMA 멈춤 …)를 아직 안 옮겼기 때문.
//! 가정(리눅스 소스 읽고 한 것, 실물 확인 못 함): AR9565 는 `ath9k_hw_mci_is_enabled` 가 거짓(MCI 는 AR9462 몫)이라 MCI 곁가지를 뺐다.
//! 모든 기다림은 **걸음(`step`)** 으로 쪼갰다: 한 걸음은 60 ms 를 넘지 않고(레지스터 기다림은 50 ms 씩 끊어 100 ms 한계까지 여러 걸음), 걸음 사이에 MSX 를 돌릴 수 있다 (IO 코어, 30 초 감시).
//! `bring_up()` · `start_channel()` 은 걸음을 끝까지 돌리는 묶음 함수(시험·단순 호출용).

use crate::bus::Bus;
use crate::ids;
use crate::otp::{EepInfo, Reader};
use crate::regs::*;

/// 칩 판 (`hw_version`)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HwVersion {
    pub mac_version: u32,
    pub mac_rev: u32,
    pub phy_rev: u32,
}

/// 실패 이유
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// PCI 번호가 표에 없다
    UnknownId,
    /// 칩 판 레지스터가 모두 1 (칩이 응답 안 함)
    NoResponse,
    /// 리눅스가 모르는 맥 판
    UnsupportedRev { version: u32, rev: u32 },
    /// 리눅스는 아는 칩이지만 이 단계는 AR9565 만 다룬다
    NotStage1 { version: u32 },
    /// PCI 표 칩과 칩 판이 어긋남
    IdMismatch { version: u32 },
    /// 전원 켜기·초기화가 안 됨 (`RTC stuck in MAC reset` · `RTC not waking up`)
    Reset,
    /// 깨우기가 안 됨 (`Failed to wakeup`)
    Wake,
    /// 초기 교정이 끝나지 않음 (`offset calibration failed to complete`)
    Cal,
    /// 레지스터 쓰기·읽기 시험 실패
    ChipTest { addr: u32, wrote: u32, read: u32 },
    /// EEPROM·OTP 어디서도 설정 값을 못 찾음
    Eeprom,
    /// 설정 값이 아직 없다 (`bring_up` 먼저)
    NoEeprom,
    /// 설정 값이 고른 이득표 번호가 AR9565 에 표가 없다
    GainIndex { tx: u8, rx: u8 },
}

impl Error {
    /// 접속 계층에 알리는 실패 단계 번호 (1 부터, 0 은 성공 아님)
    pub fn code(self) -> i32 {
        match self {
            Error::UnknownId => 1,
            Error::NoResponse => 2,
            Error::UnsupportedRev { .. } => 3,
            Error::NotStage1 { .. } => 4,
            Error::IdMismatch { .. } => 5,
            Error::Reset => 6,
            Error::Wake => 7,
            Error::Cal => 8,
            Error::ChipTest { .. } => 9,
            Error::Eeprom => 10,
            Error::NoEeprom => 11,
            Error::GainIndex { .. } => 12,
        }
    }
}

/// 1단계 결과
#[derive(Clone, Copy, Debug)]
pub struct Stage1 {
    pub ver: HwVersion,
    pub eep: EepInfo,
}

/// 드라이버 상태
pub struct Ath9k<B: Bus> {
    pub bus: B,
    /// 설정 값 그림 (`bring_up` 뒤)
    pub eep: Option<crate::eep::Eep>,
    pub device: u16,
    pub ver: HwVersion,
    wa: u32,
    reset_power_on: bool,
    /// 걸음 기계 (`step`)
    phase: Phase,
    /// 기다리는 중이면 이미 쓴 시간(µs)
    spent_us: u32,
    job: Job,
    /// 찾는 중인 설정 값 자리 번호
    cand: usize,
    found: Option<(crate::otp::Source, i32)>,
    /// 깨우기가 끝나면 갈 곳 (실패 기록도 이걸로 가른다)
    awake_ret: Ret,
    /// 교정 중간 상태
    cals: crate::cal::Enabled,
    caldata: crate::cal::CalData,
    plan: crate::cal::Plan,
    is_2g: bool,
    /// 끝 기록에 쓸 값: 모드·이득(송신, 수신)·송신 최대
    fin: (u8, u8, u8, u8),
    from_power_on: bool,
    cold: bool,
    result: Option<Stage1>,
    /// 리셋 앞에서 저장한 값 · 인터럽트 마스크 2 · 수신 줄 · 소음 바닥 적재 진행
    saved: crate::mac::Saved,
    imrs2: u32,
    pub rx: crate::dma::RxRing,
    pub tx: crate::tx::TxRing,
    rx_on: bool,
    nf_done: u32,
    nf_bb: u32,
    /// 훑는 중이면 수신 필터에 `BEACON` 을 켠다
    pub scanning: bool,
}

/// 걸음 하나의 결과
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// 아직 안 끝남 — 다음에 또 `step()` (사이에 MSX 를 돌려도 된다)
    Again,
    /// 끝남
    Done(Result<(), Error>),
}

/// 걸음 하나에서 쓰는 시간의 상한 (µs) — 규칙: 60 ms 이하
pub const STEP_LIMIT_US: u32 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    Bring,
    Start { mode: crate::ini::Mode, freq: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    B0,
    B1,
    B2,
    BFind,
    BBlocks,
    S0,
    S2,
    S4,
    S5,
    CalWait,
    /// `loadnf` 적재 기다림 (50 ms 씩)
    NfWait,
    PowerOn(Ret),
    PowerOnWait(Ret),
    Reset(bool, Ret),
    ResetWait(Ret),
    ResetEnd(Ret),
    Awake(Ret),
    Awake2,
}

/// 하위 일이 끝난 뒤 돌아갈 곳
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ret {
    B1,
    B2,
    S2,
    S4,
    S5,
    /// 깨우기 안에서 전원을 켠 뒤 → 깨우기 이어가기
    Awake2,
}

impl Ret {
    fn phase(self) -> Phase {
        match self {
            Ret::B1 => Phase::B1,
            Ret::B2 => Phase::B2,
            Ret::S2 => Phase::S2,
            Ret::S4 => Phase::S4,
            Ret::S5 => Phase::S5,
            Ret::Awake2 => Phase::Awake2,
        }
    }
}

/// MAC 의 뒤 3 바이트를 가린 글자 (기록용)
pub struct MaskedMac(pub [u8; 6]);

impl core::fmt::Display for MaskedMac {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:02x}:{:02x}:{:02x}:xx:xx:xx", self.0[0], self.0[1], self.0[2])
    }
}

impl<B: Bus> Ath9k<B> {
    pub fn new(bus: B, device: u16) -> Self {
        Self {
            bus,
            eep: None,
            device,
            ver: HwVersion::default(),
            wa: 0,
            reset_power_on: false,
            phase: Phase::Idle,
            spent_us: 0,
            job: Job::Bring,
            cand: 0,
            found: None,
            awake_ret: Ret::B2,
            cals: crate::cal::Enabled { tx_iq: false, tx_cl: false, tx_iq_on_agc: true },
            caldata: crate::cal::CalData::default(),
            plan: crate::cal::Plan { run_agc_cal: false, txiqcal_done: false, rx_delay: None },
            is_2g: false,
            fin: (0, 0, 0, 0),
            from_power_on: false,
            cold: false,
            result: None,
            saved: crate::mac::Saved::default(),
            imrs2: 0,
            rx: crate::dma::RxRing::new(),
            tx: crate::tx::TxRing::new(),
            rx_on: false,
            nf_done: 0,
            nf_bb: 0,
            scanning: false,
        }
    }

    fn set_bit(&mut self, reg: u32, bit: u32) {
        let v = self.bus.rd(reg);
        self.bus.wr(reg, v | bit);
    }

    fn clr_bit(&mut self, reg: u32, bit: u32) {
        let v = self.bus.rd(reg);
        self.bus.wr(reg, v & !bit);
    }

    /// `ath_pci_probe` 의 PCI 설정: 캐시 줄 크기(0 이면 16 단어)·지연 타이머 0xa8·메모리/버스 마스터 켜기·0x41 의 재시도 시간 끄기
    pub fn pci_setup(&mut self) {
        let csz = self.bus.cfg_rd8(0x0c);
        if csz == 0 {
            // L1_CACHE_BYTES(64) / sizeof(u32)
            self.bus.cfg_wr8(0x0c, 16);
        }
        self.bus.cfg_wr8(0x0d, 0xa8);
        let cmd = self.bus.cfg_rd8(0x04);
        self.bus.cfg_wr8(0x04, cmd | 0x06);
        let val = self.bus.cfg_rd32(0x40);
        if val & 0x0000_ff00 != 0 {
            self.bus.cfg_wr32(0x40, val & 0xffff_00ff);
        }
    }

    /// `ath9k_hw_read_revisions` (PCI 장치용 — AR9330·AR9340 등 SoC 번호는 PCI 에 없다)
    pub fn read_revisions(&mut self) -> Result<(), Error> {
        let srev = self.bus.rd(AR_SREV);
        if srev == 0xffff_ffff {
            return Err(Error::NoResponse);
        }
        let val = srev & AR_SREV_ID;
        if val == 0xFF {
            self.ver.mac_version = (srev & AR_SREV_VERSION2) >> AR_SREV_TYPE2_S;
            self.ver.mac_rev = (srev & AR_SREV_REVISION2) >> AR_SREV_REVISION2_S;
        } else {
            self.ver.mac_version = (val & AR_SREV_VERSION) >> AR_SREV_VERSION_S;
            self.ver.mac_rev = val & AR_SREV_REVISION;
        }
        Ok(())
    }

    /// `ath9k_hw_chip_test` (AR9003: 주소 하나 — `AR_STA_ID0`)
    fn chip_test(&mut self) -> Result<(), Error> {
        const PATTERN: [u32; 4] = [0x5555_5555, 0xaaaa_aaaa, 0x6666_6666, 0x9999_9999];
        let addr = AR_STA_ID0;
        let hold = self.bus.rd(addr);
        for j in 0..0x100u32 {
            let wr = (j << 16) | j;
            self.bus.wr(addr, wr);
            let rd = self.bus.rd(addr);
            if rd != wr {
                return Err(Error::ChipTest { addr, wrote: wr, read: rd });
            }
        }
        for wr in PATTERN {
            self.bus.wr(addr, wr);
            let rd = self.bus.rd(addr);
            if rd != wr {
                return Err(Error::ChipTest { addr, wrote: wr, read: rd });
            }
        }
        self.bus.wr(addr, hold);
        self.bus.delay_us(100);
        Ok(())
    }

    fn wait_step(&mut self, reg: u32, mask: u32, val: u32) -> Option<bool> {
        let mut t = 0;
        while t < crate::bus::STEP_WAIT_US / AH_TIME_QUANTUM {
            if self.bus.rd(reg) & mask == val {
                self.spent_us = 0;
                return Some(true);
            }
            self.bus.delay_us(AH_TIME_QUANTUM);
            t += 1;
        }
        self.spent_us += crate::bus::STEP_WAIT_US;
        if self.spent_us >= AH_WAIT_TIMEOUT {
            self.spent_us = 0;
            return Some(false);
        }
        None
    }

    fn fail_wake(&mut self) -> Step {
        match (self.job, self.awake_ret) {
            (Job::Bring, _) => self.bus.line(format_args!("ATH9K.wake res=fail why=timeout")),
            (_, Ret::S2) => self.bus.line(format_args!("ATH9K.chan res=fail why=wake")),
            _ => self.bus.line(format_args!("ATH9K.chan res=fail why=wake2")),
        }
        Step::Done(Err(Error::Wake))
    }

    fn fail_reset(&mut self, ret: Ret) -> Step {
        if ret == Ret::Awake2 {
            return self.fail_wake();
        }
        match self.job {
            Job::Bring => self.bus.line(format_args!("ATH9K.reset res=fail why=rtc")),
            Job::Start { .. } => self.bus.line(format_args!("ATH9K.chan res=fail why=reset")),
        }
        Step::Done(Err(Error::Reset))
    }

    /// 1단계(`bring_up`)를 걸음으로 시작
    pub fn begin_bring_up(&mut self) {
        self.job = Job::Bring;
        self.phase = Phase::B0;
        self.spent_us = 0;
        self.result = None;
    }

    /// 채널 시작(`start_channel`)을 걸음으로 시작 (`freq` MHz, 20 MHz 폭)
    pub fn begin_start_channel(&mut self, mode: crate::ini::Mode, freq: u16) {
        self.job = Job::Start { mode, freq };
        self.phase = Phase::S0;
        self.spent_us = 0;
    }

    /// 걸음 하나 — 걸음 하나가 쓰는 기다림은 `STEP_LIMIT_US`(60 ms) 이하
    pub fn step(&mut self) -> Step {
        let ph = self.phase;
        match ph {
            Phase::Idle => Step::Done(Ok(())),
            Phase::B0 => self.step_b0(),
            Phase::B1 => {
                self.wa |= AR_WA_BIT22;
                self.bus.wr(AR_WA, self.wa);
                self.bus.line(format_args!("ATH9K.reset res=ok"));
                self.phase = Phase::Awake(Ret::B2);
                Step::Again
            }
            Phase::B2 => self.step_b2(),
            Phase::BFind => {
                let c = self.cand;
                let r = Reader { bus: &mut self.bus }.candidate(c);
                if let Some(f) = r {
                    self.found = Some(f);
                    self.phase = Phase::BBlocks;
                } else {
                    self.cand += 1;
                    if self.cand >= Reader::<B>::CANDIDATES {
                        self.bus.line(format_args!("ATH9K.eeprom res=fail why=nodata"));
                        self.phase = Phase::Idle;
                        return Step::Done(Err(Error::Eeprom));
                    }
                }
                Step::Again
            }
            Phase::BBlocks => self.step_blocks(),
            Phase::S0 => self.step_s0(),
            Phase::NfWait => self.step_nf_wait(),
            Phase::S2 => {
                // 새 채널 앞: 수신을 멈추고(`ath_stoprecv`) 리셋 앞에서 저장할 값을 읽는다
                if self.rx_on {
                    let ok = crate::mac::stop_recv(&mut self.bus, &mut self.rx);
                    self.rx_on = false;
                    if !ok {
                        self.bus.line(format_args!("ATH9K.rx res=warn why=dma_stop_timeout"));
                    }
                }
                self.tx = crate::tx::TxRing::new(); // 리셋이 큐를 지우므로 올려 둔 송신은 사라진다
                self.saved = crate::mac::save_before_reset(&mut self.bus);
                // `ath9k_hw_mark_phy_inactive` (hw.c 1927): 칩 리셋 앞에서 기저대역을 끈다 (감사 12/19: 빠져 있었음)
                crate::phy::mark_phy_inactive(&mut self.bus);
                // `ath9k_hw_chip_reset`: 송신 큐가 켜져 있거나 수신이 켜져 있으면 차가운 리셋
                self.cold = self.bus.rd(AR_Q_TXE) != 0 || self.bus.rd(AR_CR) & AR_CR_RXE != 0;
                self.bus.wr(AR_WA, self.wa);
                self.bus.delay_us(10);
                self.bus.wr(AR_RTC_FORCE_WAKE, AR_RTC_FORCE_WAKE_EN | AR_RTC_FORCE_WAKE_ON_INT);
                self.phase = Phase::Reset(self.cold, Ret::S4);
                Step::Again
            }
            Phase::S4 => {
                self.phase = Phase::Awake(Ret::S5);
                Step::Again
            }
            Phase::S5 => self.step_s5(),
            Phase::CalWait => self.step_cal_wait(),
            Phase::PowerOn(ret) => {
                // `ath9k_hw_set_reset_reg(POWER_ON)` → `set_reset_power_on`
                self.bus.wr(AR_WA, self.wa);
                self.bus.delay_us(10);
                self.bus.wr(AR_RTC_FORCE_WAKE, AR_RTC_FORCE_WAKE_EN | AR_RTC_FORCE_WAKE_ON_INT);
                self.bus.wr(AR_WA, self.wa);
                self.bus.delay_us(10);
                self.bus.wr(AR_RTC_FORCE_WAKE, AR_RTC_FORCE_WAKE_EN | AR_RTC_FORCE_WAKE_ON_INT);
                self.bus.wr(AR_RTC_RESET, 0);
                self.bus.delay_us(2);
                self.bus.wr(AR_RTC_RESET, 1);
                self.from_power_on = true;
                self.phase = Phase::PowerOnWait(ret);
                Step::Again
            }
            Phase::PowerOnWait(ret) => match self.wait_step(AR_RTC_STATUS, AR_RTC_STATUS_M, AR_RTC_STATUS_ON) {
                Some(true) => {
                    self.phase = Phase::Reset(false, ret);
                    Step::Again
                }
                Some(false) => self.fail_reset(ret),
                None => Step::Again,
            },
            Phase::Reset(cold, ret) => {
                self.bus.wr(AR_WA, self.wa);
                self.bus.delay_us(10);
                self.bus.wr(AR_RTC_FORCE_WAKE, AR_RTC_FORCE_WAKE_EN | AR_RTC_FORCE_WAKE_ON_INT);
                let tmp = self.bus.rd(AR_INTR_SYNC_CAUSE) & (AR_INTR_SYNC_LOCAL_TIMEOUT | AR_INTR_SYNC_RADM_CPL_TIMEOUT);
                if tmp != 0 {
                    self.bus.wr(AR_INTR_SYNC_ENABLE, 0);
                    self.bus.wr(AR_RC, AR_RC_HOSTIF);
                }
                let rst = if cold { AR_RTC_RC_MAC_WARM | AR_RTC_RC_MAC_COLD } else { AR_RTC_RC_MAC_WARM };
                self.bus.wr(AR_RTC_RC, rst);
                self.bus.delay_us(50);
                self.bus.wr(AR_RTC_RC, 0);
                self.phase = Phase::ResetWait(ret);
                Step::Again
            }
            Phase::ResetWait(ret) => match self.wait_step(AR_RTC_RC, AR_RTC_RC_M, 0) {
                Some(true) => {
                    self.phase = Phase::ResetEnd(ret);
                    Step::Again
                }
                Some(false) => self.fail_reset(ret),
                None => Step::Again,
            },
            Phase::ResetEnd(ret) => {
                self.bus.wr(AR_RC, 0);
                if self.from_power_on {
                    self.from_power_on = false;
                    self.reset_power_on = true;
                }
                self.phase = ret.phase();
                Step::Again
            }
            Phase::Awake(ret) => {
                // `ath9k_hw_set_power_awake`
                self.awake_ret = ret;
                self.bus.wr(AR_WA, self.wa);
                self.bus.delay_us(10);
                if self.bus.rd(AR_RTC_STATUS) & AR_RTC_STATUS_M == AR_RTC_STATUS_SHUTDOWN {
                    self.phase = Phase::PowerOn(Ret::Awake2);
                } else {
                    self.phase = Phase::Awake2;
                }
                Step::Again
            }
            Phase::Awake2 => {
                self.set_bit(AR_RTC_FORCE_WAKE, AR_RTC_FORCE_WAKE_EN);
                self.bus.delay_us(50);
                let mut up = false;
                for _ in 0..POWER_UP_TIME / 50 {
                    if self.bus.rd(AR_RTC_STATUS) & AR_RTC_STATUS_M == AR_RTC_STATUS_ON {
                        up = true;
                        break;
                    }
                    self.bus.delay_us(50);
                    self.set_bit(AR_RTC_FORCE_WAKE, AR_RTC_FORCE_WAKE_EN);
                }
                if !up {
                    return self.fail_wake();
                }
                self.clr_bit(AR_STA_ID1, AR_STA_ID1_PWR_SAV);
                self.phase = self.awake_ret.phase();
                Step::Again
            }
        }
    }

    fn step_b0(&mut self) -> Step {
        let Some(chip) = ids::find_chip(ids::VENDOR, self.device) else {
            self.bus.line(format_args!("ATH9K.id res=fail why=unknown dev={:04x}", self.device));
            return Step::Done(Err(Error::UnknownId));
        };
        self.bus.line(format_args!("ATH9K.id res=ok dev={:04x} chip={}", self.device, chip.name));
        self.pci_setup();
        if let Err(e) = self.read_revisions() {
            self.bus.line(format_args!("ATH9K.rev res=fail why=noresp"));
            return Step::Done(Err(e));
        }
        let HwVersion { mac_version: v, mac_rev: r, .. } = self.ver;
        self.bus.line(format_args!("ATH9K.rev res=ok macver={:03x} macrev={}", v, r));
        if !chip.stage1 {
            self.bus.line(format_args!("ATH9K.stage res=fail why=stage1_ar9565_only macver={:03x}", v));
            return Step::Done(Err(Error::NotStage1 { version: v }));
        }
        if v != AR_SREV_VERSION_9565 {
            self.bus.line(format_args!("ATH9K.stage res=fail why=id_rev_mismatch macver={:03x}", v));
            return Step::Done(Err(Error::IdMismatch { version: v }));
        }
        if r > AR_SREV_REVISION_9565_11 {
            self.bus.line(format_args!("ATH9K.rev res=fail why=unknown_rev rev={}", r));
            return Step::Done(Err(Error::UnsupportedRev { version: v, rev: r }));
        }
        // AR_WA 의 현재 값을 한 번 읽어 두고 14·17 번 비트를 켠다 (칩이 잠들면 읽을 수 없어서 — 리눅스 주석)
        self.wa = self.bus.rd(AR_WA) | AR_WA_D3_L1_DISABLE | AR_WA_ASPM_TIMER_BASED_DISABLE;
        self.phase = Phase::PowerOn(Ret::B1);
        Step::Again
    }

    fn step_b2(&mut self) -> Step {
        self.ver.phy_rev = self.bus.rd(AR_PHY_CHIP_ID);
        self.bus.line(format_args!("ATH9K.wake res=ok phyrev={:x}", self.ver.phy_rev));
        if let Err(e) = self.chip_test() {
            self.bus.line(format_args!("ATH9K.regtest res=fail"));
            return Step::Done(Err(e));
        }
        self.bus.line(format_args!("ATH9K.regtest res=ok"));
        self.cand = 0;
        self.phase = Phase::BFind;
        Step::Again
    }

    fn step_blocks(&mut self) -> Step {
        let Some((src0, cptr)) = self.found else {
            return Step::Done(Err(Error::Eeprom));
        };
        let Some((eep, img)) = Reader { bus: &mut self.bus }.read_blocks(src0, cptr) else {
            self.bus.line(format_args!("ATH9K.eeprom res=fail why=nodata"));
            self.phase = Phase::Idle;
            return Step::Done(Err(Error::Eeprom));
        };
        let src = match eep.source {
            crate::otp::Source::Eeprom => "eeprom",
            crate::otp::Source::Otp => "otp",
        };
        self.bus.line(format_args!(
            "ATH9K.eeprom res=ok src={} ok={} bad={} unsup={} tmplref={} mac={}",
            src,
            eep.blocks_ok,
            eep.blocks_bad,
            eep.blocks_unsupported,
            eep.template_ref,
            if eep.mac_written { MaskedMac(eep.mac) } else { MaskedMac([0; 6]) }
        ));
        self.eep = Some(crate::eep::Eep(img));
        self.result = Some(Stage1 { ver: self.ver, eep });
        self.phase = Phase::Idle;
        Step::Done(Ok(()))
    }

    fn step_s0(&mut self) -> Step {
        let Some(eep) = self.eep.as_ref() else {
            self.phase = Phase::Idle;
            return Step::Done(Err(Error::NoEeprom));
        };
        let (tx, rx) = (eep.tx_gain_idx(), eep.rx_gain_idx());
        if tx > 3 || rx > 1 {
            self.bus.line(format_args!("ATH9K.chan res=fail why=gain_idx tx={} rx={}", tx, rx));
            self.phase = Phase::Idle;
            return Step::Done(Err(Error::GainIndex { tx, rx }));
        }
        self.phase = Phase::Awake(Ret::S2);
        Step::Again
    }

    /// 리셋·깨우기 뒤: PLL → 초기값 표 → `override_ini`·채널·사슬 → 모드·기울기·스퍼·보드 값·합성기·`init_bb`
    /// (이어서 `init_cal`: AGC 교정 시작 → 기다림 걸음 → 최고점 교정·IQ 후처리 — 기록에 `stage=postcal`)
    fn step_s5(&mut self) -> Step {
        let Job::Start { mode, freq } = self.job else {
            return Step::Done(Ok(()));
        };
        self.phase = Phase::Idle;
        let Some(eep) = self.eep.clone() else {
            return Step::Done(Err(Error::NoEeprom));
        };
        let gains = crate::ini::Gains { tx: eep.tx_gain_idx(), rx: eep.rx_gain_idx() };
        let rev_11 = self.ver.mac_rev >= AR_SREV_REVISION_9565_11;
        crate::phy::init_pll(&mut self.bus);
        // `ath9k_hw_reset` (hw.c 1966): `AR_SREV_9280_20_OR_LATER` → JTAG 핀 기능을 끈다 (감사 12/19: 빠져 있었음). 칩 리셋(PLL 포함) 뒤, `process_ini` 앞
        self.set_bit(crate::regdefs::AR_GPIO_INPUT_EN_VAL, crate::regdefs::AR_GPIO_JTAG_DISABLE);
        if crate::ini::program(&mut self.bus, rev_11, mode, gains, true, freq == 2484).is_err() {
            return Step::Done(Err(Error::GainIndex { tx: gains.tx, rx: gains.rx }));
        }
        let cfg = crate::board::BoardCfg::from_eep(&eep);
        let is_2g = matches!(mode, crate::ini::Mode::G20 | crate::ini::Mode::G40);
        let _cals = crate::phy::override_ini(&mut self.bus);
        crate::phy::set_channel_regs(&mut self.bus);
        crate::phy::set_chain_masks(&mut self.bus, cfg.tx_chainmask, cfg.tx_chainmask);
        // `ath9k_hw_process_ini` 끝: `ath9k_hw_apply_txpower` (규제 입력은 `txpower.rs` 의 고정값)
        let tx = crate::txpower::apply_txpower(&mut self.bus, &eep, freq, is_2g);
        crate::phy::set_rfmode(&mut self.bus, is_2g);
        crate::mac::init_mfp(&mut self.bus);
        crate::phy::set_delta_slope(&mut self.bus, freq as u32);
        crate::phy::spur_mitigate(&mut self.bus, &eep, freq as i32, is_2g);
        crate::board::set_board_values(&mut self.bus, &eep, crate::board::Chan { freq, is_2g }, cfg);
        let mac = eep.mac();
        crate::mac::reset_opmode(&mut self.bus, &mac, self.saved);
        crate::phy::set_channel(&mut self.bus, freq as u32);
        let clk = crate::mac::clockrate(is_2g);
        crate::mac::init_queues(&mut self.bus, &mut self.imrs2);
        crate::mac::init_interrupt_masks(&mut self.bus, &mut self.imrs2);
        crate::mac::init_qos(&mut self.bus);
        crate::mac::init_global_settings(&mut self.bus, is_2g, clk);
        crate::mac::reset_mid(&mut self.bus);
        crate::phy::init_bb(&mut self.bus);
        // `ath9k_hw_init_cal` (PCOEM): 켜진 교정은 `override_ini` 가 읽은 값 + AR9485 이후의 `TX_IQ_ON_AGC_CAL`
        self.cals = crate::cal::Enabled { tx_iq: _cals.tx_iq, tx_cl: _cals.tx_cl, tx_iq_on_agc: true };
        self.caldata = crate::cal::CalData::default(); // 새 채널: 완료 표시 없음
        self.is_2g = is_2g;
        self.fin = (mode as u8, gains.tx, gains.rx, tx.max_power_level);
        self.plan = crate::cal::start(&mut self.bus, self.cals, &mut self.caldata);
        self.spent_us = 0;
        self.phase = Phase::CalWait;
        Step::Again
    }

    /// AGC 교정이 끝나길 기다림 (50 ms 씩 끊어 100 ms 한계) → 최고점 교정·후처리
    fn step_cal_wait(&mut self) -> Step {
        let ok = match self.wait_step(crate::regdefs::AR_PHY_AGC_CONTROL, crate::regdefs::AR_PHY_AGC_CONTROL_CAL, 0) {
            None => return Step::Again,
            Some(ok) => ok,
        };
        self.phase = Phase::Idle;
        let (cals, plan, is_2g) = (self.cals, self.plan, self.is_2g);
        let done = crate::cal::finish(&mut self.bus, cals, plan, ok, is_2g, &mut self.caldata);
        if !done {
            self.bus.line(format_args!("ATH9K.cal res=fail why=agc_timeout"));
            return Step::Done(Err(Error::Cal));
        }
        let (m, gt, gr, tm) = self.fin;
        self.bus.line(format_args!(
            "ATH9K.chan res=ok mode={} gaintx={} gainrx={} cold={} stage=postcal txmax={} txiq={}",
            m, gt, gr, self.cold as u8, tm, self.caldata.txiq_done as u8
        ));
        // `ath9k_hw_reset` 꼬리: `restore_chainmask`(AR9003 은 없음) · `AR_CFG_LED` → `loadnf` → `start_nfcal` → `bb_watchdog_config`
        crate::mac::after_cal(&mut self.bus, self.saved);
        self.nf_bb = crate::mac::loadnf_begin(&mut self.bus);
        self.nf_done = 0;
        self.phase = Phase::NfWait;
        Step::Again
    }

    /// `loadnf` 적재 기다림 (한 걸음 5000 번 × 10 µs = 50 ms) → 끝나면 꼬리 마무리 + 수신 시작
    fn step_nf_wait(&mut self) -> Step {
        let r = crate::mac::loadnf_wait(&mut self.bus, &mut self.nf_done);
        let Some(ok) = r else {
            return Step::Again;
        };
        // 리눅스는 `ath9k_hw_loadnf` 의 실패(`-ETIMEDOUT`)를 무시하고 이어간다
        let nf_ok = crate::mac::loadnf_end(&mut self.bus, self.nf_bb, ok);
        crate::mac::start_nfcal(&mut self.bus);
        crate::mac::bb_watchdog_config(&mut self.bus);
        let mac = self.eep.as_ref().map(|e| e.mac()).unwrap_or([0; 6]);
        crate::mac::start_recv(&mut self.bus, &mut self.rx, &mac, self.scanning);
        self.rx_on = true;
        self.phase = Phase::Idle;
        self.bus.line(format_args!("ATH9K.mac res=ok nf={} rxposted={}", if nf_ok { "ok" } else { "timeout" }, self.rx.posted()));
        Step::Done(Ok(()))
    }

    /// 수신이 켜져 있는가 (채널 시작이 끝난 뒤)
    pub fn rx_running(&self) -> bool {
        self.rx_on
    }

    /// 1단계 전체를 끝까지 돌린다 (걸음 묶음) — 단계마다 한 줄씩 기록 (`ATH9K.…` 줄; MAC 은 뒤 3 바이트 가림)
    pub fn bring_up(&mut self) -> Result<Stage1, Error> {
        self.begin_bring_up();
        loop {
            match self.step() {
                Step::Again => {}
                Step::Done(Err(e)) => return Err(e),
                Step::Done(Ok(())) => return self.result.ok_or(Error::Eeprom),
            }
        }
    }

    /// 채널 시작을 끝까지 돌린다 (걸음 묶음)
    pub fn start_channel(&mut self, mode: crate::ini::Mode, freq: u16) -> Result<(), Error> {
        self.begin_start_channel(mode, freq);
        loop {
            match self.step() {
                Step::Again => {}
                Step::Done(r) => return r,
            }
        }
    }
}
