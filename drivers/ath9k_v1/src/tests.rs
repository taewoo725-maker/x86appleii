// made in Kim.T.W. 수정일 : 2026-12-19
//! 호스트 시험 — 가짜 칩(레지스터 상자 + 전원 켜기 흉내 + OTP/EEPROM 흉내)으로 1단계 순서를 확인한다.
//! 기대 순서는 Linux v6.6.60 `hw.c` 를 읽고 손으로 옮겨 적은 것이다(리눅스를 실제로 돌려 얻은 기록이 아니다).

use std::collections::HashMap;
use std::string::String;
use std::vec::Vec;

use crate::bus::{Bus, Log};
use crate::hw::{Ath9k, Error};
use crate::ids;
use crate::otp::{self, Reader, Source};
use crate::regs::*;

/// AR9565 1.1 의 칩 판 레지스터 (새 방식: 아래 8 비트 0xFF, 판 0x2C0 은 18 비트 위, 고침 번호는 8~11 비트)
pub(crate) const SREV_9565_11: u32 = 0x002C_02FF;
const WA0: u32 = AR_WA_D3_L1_DISABLE | AR_WA_ASPM_TIMER_BASED_DISABLE;

pub(crate) struct Mock {
    pub(crate) regs: HashMap<u32, u32>,
    pub(crate) writes: Vec<(u32, u32)>,
    pub(crate) cfg: HashMap<u16, u32>,
    pub(crate) cfg_writes: Vec<(u16, u32)>,
    pub(crate) log: Vec<String>,
    pub(crate) delay: u64,
    pub(crate) srev: u32,
    pub(crate) rtc_on: bool,
    pub(crate) no_rtc: bool,
    pub(crate) bad_regtest: bool,
    /// 칩 안 EEPROM (바이트 주소로) — 없으면 읽기가 0 을 줌
    pub(crate) eeprom: Vec<u8>,
    pub(crate) otp: Vec<u8>,
    pub(crate) ee_latch: u32,
    pub(crate) otp_latch: u32,
    /// 적대 칩: EEPROM 상태가 늘 '바쁨'
    pub(crate) ee_busy: bool,
    /// 적대 칩: OTP 상태가 늘 '유효 아님'
    pub(crate) otp_bad: bool,
    /// AGC 교정 비트가 몇 번 읽은 뒤 꺼지는가 (`None` = 영영 안 꺼짐 — 적대 칩)
    pub(crate) agc_done_after: Option<u32>,
    pub(crate) agc_reads: u32,
    /// 소음 바닥 적재(`AGC_CONTROL.NF`) 비트가 몇 번 읽은 뒤 꺼지는가 (`None` = 영영 안 꺼짐 — 적대 칩)
    pub(crate) nf_done_after: Option<u32>,
    pub(crate) nf_reads: u32,
    /// DMA 영역 (칩 쪽에서 쓰는 것도 여기에 직접)
    pub(crate) dma: Vec<u8>,
    /// 지금까지 읽거나 쓴 가장 높은 레지스터 번호 (BAR 창 크기 감시)
    pub(crate) max_off: u32,
}

impl Mock {
    pub(crate) fn new(srev: u32) -> Self {
        let mut cfg = HashMap::new();
        cfg.insert(0x40, 0x0000_a500); // 재시도 시간이 켜져 있는 값
        Self {
            regs: HashMap::new(),
            writes: Vec::new(),
            cfg,
            cfg_writes: Vec::new(),
            log: Vec::new(),
            delay: 0,
            srev,
            rtc_on: false,
            no_rtc: false,
            bad_regtest: false,
            eeprom: Vec::new(),
            otp: std::vec![0; 4096],
            ee_latch: 0,
            otp_latch: 0,
            ee_busy: false,
            otp_bad: false,
            agc_done_after: Some(3),
            agc_reads: 0,
            nf_done_after: Some(2),
            nf_reads: 0,
            dma: std::vec![0; crate::dma::DMA_TOTAL],
            max_off: 0,
        }
    }
}

impl Log for Mock {
    fn line(&mut self, a: core::fmt::Arguments<'_>) {
        self.log.push(std::format!("{a}"));
    }
}

impl Bus for Mock {
    fn rd(&mut self, off: u32) -> u32 {
        self.max_off = self.max_off.max(off);
        match off {
            AR_SREV => self.srev,
            AR_RTC_STATUS => {
                if self.rtc_on {
                    AR_RTC_STATUS_ON
                } else {
                    AR_RTC_STATUS_SHUTDOWN
                }
            }
            AR_RTC_RC => 0,
            AR_EEPROM_STATUS_DATA if self.ee_busy => AR_EEPROM_STATUS_DATA_BUSY,
            AR9300_OTP_STATUS if self.otp_bad => 0,
            crate::regdefs::AR_PHY_AGC_CONTROL => {
                let v = self.regs.get(&off).copied().unwrap_or(0);
                if v & crate::regdefs::AR_PHY_AGC_CONTROL_CAL != 0 {
                    self.agc_reads += 1;
                    if self.agc_done_after.is_some_and(|n| self.agc_reads > n) {
                        let cleared = v & !crate::regdefs::AR_PHY_AGC_CONTROL_CAL;
                        self.regs.insert(off, cleared);
                        return cleared;
                    }
                }
                if v & crate::regdefs::AR_PHY_AGC_CONTROL_NF != 0 {
                    self.nf_reads += 1;
                    if self.nf_done_after.is_some_and(|n| self.nf_reads > n) {
                        let cleared = v & !crate::regdefs::AR_PHY_AGC_CONTROL_NF;
                        self.regs.insert(off, cleared);
                        return cleared;
                    }
                }
                v
            }
            AR_EEPROM_STATUS_DATA => {
                let a = (self.ee_latch * 2) as usize;
                let lo = self.eeprom.get(a).copied().unwrap_or(0) as u32;
                let hi = self.eeprom.get(a + 1).copied().unwrap_or(0) as u32;
                lo | (hi << 8)
            }
            AR9300_OTP_STATUS => AR9300_OTP_STATUS_VALID,
            AR9300_OTP_READ_DATA => {
                let a = (self.otp_latch * 4) as usize;
                (0..4).fold(0u32, |v, k| v | ((self.otp[a + k] as u32) << (8 * k)))
            }
            AR_STA_ID0 if self.bad_regtest => self.regs.get(&off).copied().unwrap_or(0) ^ 1,
            o if (AR5416_EEPROM_OFFSET..AR5416_EEPROM_OFFSET + 0x4000).contains(&o) => {
                self.ee_latch = (o - AR5416_EEPROM_OFFSET) >> AR5416_EEPROM_S;
                0
            }
            o if (AR9300_OTP_BASE..AR9300_OTP_BASE + 0x1000).contains(&o) => {
                self.otp_latch = (o - AR9300_OTP_BASE) / 4;
                0
            }
            _ => self.regs.get(&off).copied().unwrap_or(0),
        }
    }
    fn wr(&mut self, off: u32, v: u32) {
        self.max_off = self.max_off.max(off);
        self.writes.push((off, v));
        if off == AR_RTC_RESET && v == 1 && !self.no_rtc {
            self.rtc_on = true;
        }
        self.regs.insert(off, v);
    }
    fn cfg_rd8(&mut self, off: u16) -> u8 {
        (self.cfg.get(&(off & !3)).copied().unwrap_or(0) >> (8 * (off & 3))) as u8
    }
    fn cfg_wr8(&mut self, off: u16, v: u8) {
        self.cfg_writes.push((off, v as u32));
        let k = off & !3;
        let sh = 8 * (off & 3) as u32;
        let old = self.cfg.get(&k).copied().unwrap_or(0);
        self.cfg.insert(k, (old & !(0xff << sh)) | ((v as u32) << sh));
    }
    fn cfg_rd32(&mut self, off: u16) -> u32 {
        self.cfg.get(&off).copied().unwrap_or(0)
    }
    fn cfg_wr32(&mut self, off: u16, v: u32) {
        self.cfg_writes.push((off, v));
        self.cfg.insert(off, v);
    }
    fn delay_us(&mut self, us: u32) {
        self.delay += us as u64;
    }
    fn dma_wr(&mut self, off: usize, data: &[u8]) {
        self.dma[off..off + data.len()].copy_from_slice(data);
    }
    fn dma_rd(&mut self, off: usize, out: &mut [u8]) {
        out.copy_from_slice(&self.dma[off..off + out.len()]);
    }
    fn dma_addr(&self, off: usize) -> u32 {
        0x1000_0000 + off as u32
    }
    fn dma_len(&self) -> usize {
        self.dma.len()
    }
}

/// 설정 조각 하나 만들기: 머리 4 바이트 + 자료 + 검사합(작은 바이트 먼저)
pub(crate) fn block(code: u8, reference: u8, data: &[u8], bad_sum: bool) -> Vec<u8> {
    let len = data.len();
    let mut v = std::vec![
        (code << 5) | (reference & 0x1f),
        (((reference & 0x20) << 2) | ((len >> 4) as u8 & 0x7f)),
        (((len & 0xf) as u8) << 4) | 1,
        0,
    ];
    v.extend_from_slice(data);
    let mut s = otp::comp_cksum(data);
    if bad_sum {
        s ^= 0x55;
    }
    v.extend_from_slice(&s.to_le_bytes());
    v
}

/// 조각 모음을 주소가 줄어드는 순서로 (바이트 `i` 는 `base - i` 에) 놓는다
pub(crate) fn lay(buf: &mut [u8], base: usize, stream: &[u8]) {
    for (i, b) in stream.iter().enumerate() {
        buf[base - i] = *b;
    }
}

pub(crate) const MAC: [u8; 6] = [0x00, 0x03, 0x7f, 0xab, 0xcd, 0xef];

/// 기본 표 2 번을 참조하고 버전·MAC 을 덮는 조각 + 검사합이 틀린 조각 하나
fn good_stream() -> Vec<u8> {
    let mut d = std::vec![0, 2, 0x30, 2, 0, 6];
    d.extend_from_slice(&MAC);
    let mut s = block(3, 2, &d, false);
    s.extend(block(3, 0, &[0, 1, 9], true));
    s
}

fn chip_with_otp() -> Mock {
    let mut m = Mock::new(SREV_9565_11);
    lay(&mut m.otp, 0x3ff, &good_stream());
    m
}

#[test]
fn id_table() {
    assert_eq!(ids::CHIPS.len(), 15);
    assert!(ids::find_chip(0x168C, 0x0036).unwrap().stage1);
    assert!(!ids::find_chip(0x168C, 0x0030).unwrap().stage1);
    assert!(ids::find_chip(0x8086, 0x0036).is_none());
    assert!(ids::find_chip(0x168C, 0x003E).is_none());
    for (i, a) in ids::CHIPS.iter().enumerate() {
        assert!(ids::CHIPS[i + 1..].iter().all(|b| b.device != a.device));
    }
}

#[test]
fn revision_decode() {
    let mut d = Ath9k::new(Mock::new(SREV_9565_11), 0x0036);
    d.read_revisions().unwrap();
    assert_eq!((d.ver.mac_version, d.ver.mac_rev), (AR_SREV_VERSION_9565, AR_SREV_REVISION_9565_11));
    // 옛 방식(아래 8 비트가 0xFF 가 아님): 0xC0 = AR5416 PCIe 갈래 판 0xC, 고침 0
    let mut d = Ath9k::new(Mock::new(0xC0), 0x002A);
    d.read_revisions().unwrap();
    assert_eq!((d.ver.mac_version, d.ver.mac_rev), (0xC, 0));
    let mut d = Ath9k::new(Mock::new(0xffff_ffff), 0x0036);
    assert_eq!(d.read_revisions(), Err(Error::NoResponse));
}

#[test]
fn pci_setup_matches_linux() {
    let mut d = Ath9k::new(Mock::new(SREV_9565_11), 0x0036);
    d.pci_setup();
    // 캐시 줄 0 → 16, 지연 0xa8, 명령 레지스터에 메모리·마스터, 0x40 의 15~8 비트 지움
    assert_eq!(d.bus.cfg_writes, std::vec![(0x0c, 16), (0x0d, 0xa8), (0x04, 6), (0x40, 0x0000_a500 & 0xffff_00ff)]);
}

#[test]
fn power_on_write_order_matches_linux() {
    let mut d = Ath9k::new(chip_with_otp(), 0x0036);
    let r = d.bring_up().unwrap();
    let wa = WA0;
    let fw = AR_RTC_FORCE_WAKE_EN | AR_RTC_FORCE_WAKE_ON_INT;
    // set_reset_reg(POWER_ON) → set_reset_power_on → set_reset(warm) → (9565) WA 22 번 비트 → set_power_awake
    let expect: [(u32, u32); 17] = [
        (AR_WA, wa),
        (AR_RTC_FORCE_WAKE, fw),
        (AR_WA, wa),
        (AR_RTC_FORCE_WAKE, fw),
        (AR_RTC_RESET, 0),
        (AR_RTC_RESET, 1),
        (AR_WA, wa),
        (AR_RTC_FORCE_WAKE, fw),
        (AR_RTC_RC, AR_RTC_RC_MAC_WARM),
        (AR_RTC_RC, 0),
        (AR_RC, 0),
        (AR_WA, wa | AR_WA_BIT22),
        (AR_WA, wa | AR_WA_BIT22),
        (AR_RTC_FORCE_WAKE, fw),
        (AR_STA_ID1, 0),
        (AR_STA_ID0, 0),
        (AR_STA_ID0, 0x0001_0001),
    ];
    assert_eq!(&d.bus.writes[..expect.len()], &expect);
    // 레지스터 시험은 0x100 번 + 4 번 쓰고 처음 값을 되돌림
    assert_eq!(d.bus.writes.len(), 15 + 0x100 + 4 + 1);
    assert_eq!(d.bus.writes.last(), Some(&(AR_STA_ID0, 0)));
    assert_eq!(r.ver.mac_version, AR_SREV_VERSION_9565);
}

#[test]
fn otp_read_and_mac() {
    let mut d = Ath9k::new(chip_with_otp(), 0x0036);
    let r = d.bring_up().unwrap();
    assert_eq!(r.eep.source, Source::Otp);
    assert_eq!(r.eep.start, 0x3ff);
    assert_eq!((r.eep.blocks_ok, r.eep.blocks_bad, r.eep.blocks_unsupported), (1, 1, 0));
    assert!(r.eep.mac_written);
    assert_eq!(r.eep.mac, MAC);
    assert_eq!((r.eep.eep_version, r.eep.template_version, r.eep.template_ref), (0x30, 2, 2));
}

#[test]
fn eeprom_path_same_data() {
    let mut m = Mock::new(SREV_9565_11);
    m.eeprom = std::vec![0; 0x2000];
    lay(&mut m.eeprom, 0x3ff, &good_stream());
    let mut d = Ath9k::new(m, 0x0036);
    let r = d.bring_up().unwrap();
    assert_eq!(r.eep.source, Source::Eeprom);
    assert_eq!(r.eep.mac, MAC);
    assert_eq!(r.eep.blocks_ok, 1);
}

#[test]
fn even_address_reads() {
    // 짝수 주소에서 시작(첫 바이트는 단어의 아래쪽)·홀수 길이
    let mut m = Mock::new(SREV_9565_11);
    m.eeprom = std::vec![0; 0x2000];
    for i in 0..16usize {
        m.eeprom[0x100 - i] = 0xa0 + i as u8;
    }
    for (addr, n) in [(0x100i32, 5usize), (0x100, 4), (0x101, 5)] {
        let mut b = std::vec![0u8; n];
        assert!(Reader { bus: &mut m }.read_eeprom(addr, &mut b));
        for (i, v) in b.iter().enumerate() {
            let a = (addr - i as i32) as usize;
            assert_eq!(*v, m.eeprom[a], "addr {addr} i {i}");
        }
    }
}

#[test]
fn log_lines_are_masked_and_ordered() {
    let mut d = Ath9k::new(chip_with_otp(), 0x0036);
    d.bring_up().unwrap();
    let l = &d.bus.log;
    let tags: Vec<&str> = l.iter().map(|s| s.split(' ').next().unwrap()).collect();
    assert_eq!(tags, ["ATH9K.id", "ATH9K.rev", "ATH9K.reset", "ATH9K.wake", "ATH9K.regtest", "ATH9K.eeprom"]);
    let e = l.last().unwrap();
    assert!(e.contains("mac=00:03:7f:xx:xx:xx"), "{e}");
    assert!(!e.contains("ab:cd") && !e.contains("abcdef"));
}

#[test]
fn other_ar9003_chips_stop_at_stage1() {
    // AR9485 (0032) — 판 0x240
    let mut d = Ath9k::new(Mock::new(0x0024_02FF), 0x0032);
    assert_eq!(d.bring_up().unwrap_err(), Error::NotStage1 { version: AR_SREV_VERSION_9485 });
    // 칩을 건드리지 않았다 (레지스터 쓰기 없음, PCI 설정 쓰기는 한다)
    assert!(d.bus.writes.is_empty());
    let mut d = Ath9k::new(Mock::new(SREV_9565_11), 0x0099);
    assert_eq!(d.bring_up().unwrap_err(), Error::UnknownId);
    // PCI 번호는 9565 인데 판이 9485
    let mut d = Ath9k::new(Mock::new(0x0024_02FF), 0x0036);
    assert_eq!(d.bring_up().unwrap_err(), Error::IdMismatch { version: AR_SREV_VERSION_9485 });
}

#[test]
fn rtc_never_wakes_is_bounded() {
    let mut m = chip_with_otp();
    m.no_rtc = true;
    let mut d = Ath9k::new(m, 0x0036);
    assert_eq!(d.bring_up().unwrap_err(), Error::Reset);
    // 기다림은 한계(100 ms) 안: 10 µs 간격 × 10000 번
    assert!(d.bus.delay <= 100_000 + 100, "delay {}", d.bus.delay);
    assert!(d.bus.log.last().unwrap().starts_with("ATH9K.reset res=fail"));
}

#[test]
fn chip_test_failure_reported() {
    let mut m = chip_with_otp();
    m.bad_regtest = true;
    let mut d = Ath9k::new(m, 0x0036);
    assert!(matches!(d.bring_up().unwrap_err(), Error::ChipTest { addr: AR_STA_ID0, .. }));
}

#[test]
fn no_eeprom_no_otp() {
    let mut d = Ath9k::new(Mock::new(SREV_9565_11), 0x0036);
    assert_eq!(d.bring_up().unwrap_err(), Error::Eeprom);
}

/// 1단계까지 끝낸 가짜 칩 (OTP 에 MAC 한 줄)
pub(crate) fn ready_chip() -> Ath9k<Mock> {
    let mut m = Mock::new(SREV_9565_11);
    let mut d = std::vec![2, 6];
    d.extend_from_slice(&MAC);
    lay(&mut m.otp, 0x3ff, &block(3, 6, &d, false));
    let mut a = Ath9k::new(m, 0x0036);
    a.bring_up().unwrap();
    a
}

#[test]
fn block_header_unpack() {
    let b = block(3, 0x25, &[0u8; 0x123], false);
    let (code, reference, length, major, minor) = otp::comp_hdr_unpack(&b);
    assert_eq!((code, reference, length, major, minor), (3, 0x25, 0x123, 1, 0));
    assert!(!otp::check_header(&[0, 0, 0, 0]));
    assert!(!otp::check_header(&[0xff; 4]));
    assert!(otp::check_header(&[0, 0, 0, 1]));
}

// ---------------------------------------------------------------- 초기값 표 (2단계 중 표 쓰기)
use crate::ini::{self, Gains, Mode};
use crate::initvals as iv;

#[test]
fn initval_row_counts_match_linux_header() {
    // 리눅스 `ar9565_1p0_initvals.h` 의 `{0x` 행 수는 1083 (grep 으로 센 값)
    let sum = iv::AR9565_1P0_MAC_CORE.len()
        + iv::AR9565_1P0_BASEBAND_CORE.len()
        + iv::AR9565_1P0_BASEBAND_POSTAMBLE.len()
        + iv::AR9565_1P0_RADIO_CORE.len()
        + iv::AR9565_1P0_RADIO_POSTAMBLE.len()
        + iv::AR9565_1P0_SOC_PREAMBLE.len()
        + iv::AR9565_1P0_SOC_POSTAMBLE.len()
        + iv::AR9565_1P0_COMMON_RX_GAIN_TABLE.len()
        + iv::AR9565_1P0_PCIEPHY_CLKREQ_DISABLE_L1.len()
        + iv::AR9565_1P0_MODES_FAST_CLOCK.len()
        + iv::AR9565_1P0_COMMON_WO_XLNA_RX_GAIN_TABLE.len()
        + iv::AR9565_1P0_MODES_LOW_OB_DB_TX_GAIN_TABLE.len()
        + iv::AR9565_1P0_MODES_HIGH_OB_DB_TX_GAIN_TABLE.len()
        + iv::AR9565_1P0_MODES_HIGH_POWER_TX_GAIN_TABLE.len();
    assert_eq!(sum, 1083);
    // 줄 그대로 몇 개 (C 파일에서 눈으로 옮김)
    assert_eq!(iv::AR9565_1P0_MAC_CORE[0], [0x0000_0008, 0]);
    assert_eq!(iv::AR9565_1P0_MAC_CORE[1], [0x0000_0030, 0x000a_0085]);
    assert_eq!(iv::AR9565_1P0_PCIEPHY_CLKREQ_DISABLE_L1[0], [0x0001_8c00, 0x1821_2ede]);
    assert_eq!(iv::AR9565_1P0_BASEBAND_POSTAMBLE[0], [0x0000_9810, 0xd00a_8005, 0xd00a_8005, 0xd00a_8005, 0xd00a_8009]);
    assert_eq!(iv::AR9565_1P1_RADIO_POSTAMBLE[0], [0x0001_609c, 0x0b8e_e524, 0x0b8e_e524, 0x0b8e_e524, 0x0b8e_e524]);
    assert_eq!(iv::AR9565_1P0_MODES_FAST_CLOCK[0], [0x0000_1030, 0x268, 0x4d0]);
}

fn ini_writes(rev_11: bool, mode: Mode, g: Gains, fast: bool, jp: bool) -> Vec<(u32, u32)> {
    let mut m = Mock::new(SREV_9565_11);
    ini::program(&mut m, rev_11, mode, g, fast, jp).unwrap();
    m.writes
}

#[test]
fn ini_order_and_columns() {
    let g = Gains { tx: 0, rx: 0 };
    let w = ini_writes(true, Mode::G20, g, false, false);
    // 쓰기 수 = SOC(5+1) + MAC(158+5) … 합: pre 5, core 158+137+40, post 1+5(mac_post)+42+8(radio_post 1.1) , rx 259, tx 56
    let expect = iv::AR9565_1P0_SOC_PREAMBLE.len()
        + iv::AR9565_1P0_MAC_CORE.len()
        + iv::AR9565_1P0_BASEBAND_CORE.len()
        + iv::AR9565_1P0_RADIO_CORE.len()
        + iv::AR9565_1P0_SOC_POSTAMBLE.len()
        + iv::AR9331_1P1_MAC_POSTAMBLE.len()
        + iv::AR9565_1P0_BASEBAND_POSTAMBLE.len()
        + iv::AR9565_1P1_RADIO_POSTAMBLE.len()
        + iv::AR9565_1P0_COMMON_RX_GAIN_TABLE.len()
        + iv::AR9565_1P0_MODES_LOW_OB_DB_TX_GAIN_TABLE.len();
    assert_eq!(w.len(), expect);
    // 첫 쓰기는 SOC 앞 표의 첫 줄(2 열 표 → 열 1), 마지막은 송신 이득 표의 마지막 줄의 2G HT20 열(4)
    assert_eq!(w[0], (iv::AR9565_1P0_SOC_PREAMBLE[0][0], iv::AR9565_1P0_SOC_PREAMBLE[0][1]));
    let last = iv::AR9565_1P0_MODES_LOW_OB_DB_TX_GAIN_TABLE.last().unwrap();
    assert_eq!(*w.last().unwrap(), (last[0], last[4]));
    // 베이스밴드 뒤표 첫 줄은 열 4 = d00a8009
    let pos = w.iter().position(|x| *x == (0x9810, 0xd00a_8009)).unwrap();
    assert!(pos > iv::AR9565_1P0_SOC_PREAMBLE.len() + iv::AR9565_1P0_MAC_CORE.len());
    // 5G HT40 + 빠른 시계 + 일본 2484: 모드 표(열 2)가 이득 표 뒤, 일본 표는 맨 끝(열 1)
    let w = ini_writes(false, Mode::A40, Gains { tx: 1, rx: 1 }, true, true);
    let fc = iv::AR9565_1P0_MODES_FAST_CLOCK;
    let jp = iv::AR9300_2P2_BASEBAND_CORE_TXFIR_COEFF_JAPAN_2484;
    let n = w.len();
    assert_eq!(w[n - jp.len()], (jp[0][0], jp[0][1]));
    assert_eq!(w[n - jp.len() - fc.len()], (fc[0][0], fc[0][2]));
    // 1.0 판은 radio_postamble 이 다른 표
    let a = ini_writes(false, Mode::G20, g, false, false);
    let b = ini_writes(true, Mode::G20, g, false, false);
    assert_ne!(a, b);
    assert_eq!(a.len() - iv::AR9565_1P0_RADIO_POSTAMBLE.len(), b.len() - iv::AR9565_1P1_RADIO_POSTAMBLE.len());
}

#[test]
fn ini_unsupported_gain_index() {
    let mut m = Mock::new(SREV_9565_11);
    assert_eq!(ini::program(&mut m, true, Mode::G20, Gains { tx: 4, rx: 0 }, false, false), Err(ini::IniError::NoGainTable));
    assert_eq!(ini::program(&mut m, true, Mode::G20, Gains { tx: 0, rx: 2 }, false, false), Err(ini::IniError::NoGainTable));
    assert!(m.writes.is_empty());
}

// ---------------------------------------------------------------- 설정 값 기본 표 · 설정 그림 · 채널 시작
use crate::eep::{self, Eep};
use crate::eep_tmpl::{EEP_SIZE, TEMPLATES};

#[test]
fn templates_sanity_against_c_source_values() {
    assert_eq!(EEP_SIZE, 1088); // = 리눅스 `EEPROM_DATA_LEN_9485` = 변환기가 헤더 필드 폭 합으로 센 값
    let ids: Vec<u8> = TEMPLATES.iter().map(|t| t.1).collect();
    assert_eq!(ids, [2, 5, 4, 3, 6]); // default x112 h116 h112 x113 의 `templateVersion` (C 원문)
    for t in TEMPLATES.iter() {
        assert_eq!(t.2[0], 2); // eepromVersion = 2
        assert_eq!(t.2[1], t.1);
    }
    // x113 의 C 원문: macAddr {00 03 7f 00 00 00}, txrxMask 0x77, featureEnable 0x0d, txrxgain 0x21, rxBandSelectGpio 0xff, custData "x113-023-f0000"
    let x = Eep(*TEMPLATES[4].2);
    assert_eq!(x.mac(), [0, 3, 0x7f, 0, 0, 0]);
    assert_eq!((x.tx_mask(), x.rx_mask()), (7, 7));
    assert_eq!(x.0[eep::OFF_FEATURE_ENABLE], 0x0d);
    assert!(x.feature_fast_clock());
    assert_eq!((x.tx_gain_idx(), x.rx_gain_idx()), (2, 1));
    assert_eq!(x.0[47], 0xff);
    assert_eq!(&x.0[8..22], b"x113-023-f0000");
    assert_eq!(x.0[eep::OFF_DEVICE_TYPE], 5);
    assert_eq!(x.reg_dmn0(), 0);
    assert_eq!(x.op_flags(), 1); // AR5416_OPFLAGS_11A
    // 기본 표: macAddr {0,2,3,4,5,6}, 11G | 11A
    let d = Eep(*TEMPLATES[0].2);
    assert_eq!(d.mac(), [0, 2, 3, 4, 5, 6]);
    assert_eq!(d.op_flags(), 3);
}

#[test]
fn restore_uses_referenced_template() {
    // 조각 하나: 표 6(x113)을 깔고 MAC 만 덮는다
    let mut d = std::vec![2, 6];
    d.extend_from_slice(&MAC);
    let mut m = Mock::new(SREV_9565_11);
    lay(&mut m.otp, 0x3ff, &block(3, 6, &d, false));
    let mut a = Ath9k::new(m, 0x0036);
    a.bring_up().unwrap();
    let e = a.eep.as_ref().unwrap();
    assert_eq!(e.mac(), MAC);
    assert_eq!(e.tx_gain_idx(), 2); // x113 에서 옴
    assert_eq!(&e.0[8..22], b"x113-023-f0000");
    // 모르는 참조 번호 → 조각은 못 쓴 것으로 센다
    let mut m = Mock::new(SREV_9565_11);
    lay(&mut m.otp, 0x3ff, &block(3, 9, &d, false));
    let mut a = Ath9k::new(m, 0x0036);
    let r = a.bring_up().unwrap();
    assert_eq!((r.eep.blocks_ok, r.eep.blocks_unsupported), (0, 1));
}

#[test]
fn start_channel_writes_reset_then_ini() {
    let mut m = Mock::new(SREV_9565_11);
    let mut d = std::vec![2, 6];
    d.extend_from_slice(&MAC);
    lay(&mut m.otp, 0x3ff, &block(3, 6, &d, false));
    let mut a = Ath9k::new(m, 0x0036);
    assert_eq!(a.start_channel(ini::Mode::G20, 2412), Err(Error::NoEeprom));
    a.bring_up().unwrap();
    a.bus.writes.clear();
    a.start_channel(ini::Mode::G20, 2412).unwrap();
    // 차가운 리셋 아님: Q_TXE·CR 이 0
    let fw = AR_RTC_FORCE_WAKE_EN | AR_RTC_FORCE_WAKE_ON_INT;
    let w = &a.bus.writes;
    assert!(w.contains(&(AR_RTC_RC, AR_RTC_RC_MAC_WARM)) && !w.contains(&(AR_RTC_RC, AR_RTC_RC_MAC_WARM | AR_RTC_RC_MAC_COLD)));
    assert!(w.contains(&(AR_RTC_FORCE_WAKE, fw)));
    // 꼬리는 `ini::program` 과 똑같다 (x113: 이득 2/1, 칩 고침 1.1)
    let mut r = Mock::new(SREV_9565_11);
    ini::program(&mut r, true, ini::Mode::G20, ini::Gains { tx: 2, rx: 1 }, true, false).unwrap();
    let pos = w.iter().position(|x| *x == r.writes[0]).unwrap();
    assert_eq!(&w[pos..pos + r.writes.len()], &r.writes[..]);
    // 표 뒤: 합성기 쓰기(SYNTH7 두 번)가 있고, 마지막은 기저대역 켜기
    assert!(w.iter().filter(|x| x.0 == g::AR_PHY_65NM_CH0_SYNTH7).count() >= 2);
    // 합성기 쓰기 뒤에 기저대역 켜기, 그 뒤에 교정 (마지막 쓰기는 사슬 마스크 되돌리기)
    let last_synth = w.iter().rposition(|x| x.0 == g::AR_PHY_65NM_CH0_SYNTH7).unwrap();
    assert!(w[last_synth..].contains(&(g::AR_PHY_ACTIVE, g::AR_PHY_ACTIVE_EN)));
    // 교정 끝의 사슬 마스크 되돌리기 뒤에 MAC 꼬리가 이어지고, 수신 켜기(`startpcureceive`)가 마지막 쓰기
    assert!(w[last_synth..].contains(&(g::AR_SELFGEN_MASK, 1)));
    assert_eq!(w.last().unwrap().0, g::AR_DIAG_SW);
    assert!(a.bus.log.iter().any(|l| l.starts_with("ATH9K.chan res=ok mode=4 gaintx=2 gainrx=1 cold=0 stage=postcal")));
    // 켜져 있던 흔적(송신 큐 켜짐) → 차가운 리셋 (수신은 `stop_recv` 가 먼저 멈추므로 AR_CR 로는 못 흉내냄)
    a.bus.regs.insert(AR_Q_TXE, 1);
    a.bus.writes.clear();
    a.start_channel(ini::Mode::A20, 5180).unwrap();
    assert!(a.bus.writes.contains(&(AR_RTC_RC, AR_RTC_RC_MAC_WARM | AR_RTC_RC_MAC_COLD)));
}

#[test]
fn default_template_gain_is_supported() {
    let d = Eep(*TEMPLATES[0].2);
    assert!(d.tx_gain_idx() <= 3 && d.rx_gain_idx() <= 1, "tx {} rx {}", d.tx_gain_idx(), d.rx_gain_idx());
}

// ---------------------------------------------------------------- 보드 값 (set_board_values, AR9565 가지)
use crate::board::{self, BoardCfg, Chan};

fn x113() -> Eep {
    Eep(*TEMPLATES[4].2)
}

fn regs_after(e: &Eep, chan: Chan, cfg: BoardCfg) -> Mock {
    let mut m = Mock::new(SREV_9565_11);
    board::set_board_values(&mut m, e, chan, cfg);
    m
}

#[test]
fn board_offsets_match_c_source_values_of_x113() {
    let e = x113();
    // C 원문 (x113 modalHeader2G): antCtrlCommon 0x110, antCtrlCommon2 0x44444, antCtrlChain {0x150 ×3}, txClip 3, switchSettling 0x2c, thresh62 28
    let le32 = |o: usize| u32::from_le_bytes([e.0[o], e.0[o + 1], e.0[o + 2], e.0[o + 3]]);
    assert_eq!(le32(53), 0x110);
    assert_eq!(le32(57), 0x44444);
    assert_eq!(&e.0[53 + 8..53 + 10], &0x150u16.to_le_bytes());
    assert_eq!(e.0[53 + 14], 0); // xatten1DB
}

#[test]
fn board_values_x113_2g() {
    let e = x113();
    let m = regs_after(&e, Chan { freq: 2412, is_2g: true }, BoardCfg::from_eep(&e));
    let r = |a: u32| m.regs.get(&a).copied().unwrap_or(0);
    assert_eq!(r(0xa200 + 0x88), 0x110);
    assert_eq!(r(0xa200 + 0x8c), 0x44444);
    assert_eq!(r(0xa200 + 0x84), 0x150);
    assert_eq!(r(0x20000 + 0x44), 1); // SPDT 칸 0, 켜기 비트
    assert_eq!(r(0x9e00 + 0x28), 0x1200_0000); // 안테나 다양성: (0xc9 & 0x3f) << 25, LNA1 주 · LNA2 보조
    assert_eq!(r(0x9e00 + 0x1c0), 0x2000); // fast_div
    assert_eq!(r(0x16340), 1); // featureEnable 의 4 번 비트 꺼짐 → PMU1.PWD = 1
    assert_eq!(r(0x1a64), 0);
    // 하지 않는 가지 (AR9565 에서 리눅스도 안 함): 쿼드롭·XPA 타이밍·XLNA 편향·열 교정 → 이 레지스터들에는 쓰기 없음
    assert!(m.writes.iter().all(|(a, _)| *a != 0x9e00 && *a != 0x20 + 0x16c40));
}

#[test]
fn board_values_all_branches_with_edited_image() {
    let mut e = x113();
    // 모달 2G: xpaBiasLvl=2, txEndToXpaOff=0x12, switchcomspdt=0x0abc, noiseFloorThreshCh[0]=-5 ; 기본: miscConfiguration drive bit, feature 0x10|0x40, swreg, tuning caps
    e.0[53 + 42] = 2;
    e.0[53 + 49] = 0x12;
    e.0[53 + 61..53 + 63].copy_from_slice(&0x0abcu16.to_le_bytes());
    e.0[53 + 27] = (-5i8) as u8;
    e.0[43] = 0x01 | 0x02; // 드라이브 세기 + thermometer = 1 - 1 = 0
    e.0[42] = 0x0d | 0x10 | 0x40;
    e.0[49..53].copy_from_slice(&0x1234_5678u32.to_le_bytes());
    e.0[40] = 0xa5; // 하위 7 비트 0x25
    e.0[127] = 4; // minccapwr 2G
    e.0[53 + 14] = 7; // xatten1DB
    e.0[53 + 17] = 9; // margin
    let m = regs_after(&e, Chan { freq: 2437, is_2g: true }, BoardCfg { tx_chainmask: 1, bt_ant_diversity: false });
    let r = |a: u32| m.regs.get(&a).copied().unwrap_or(0);
    assert_eq!(r(0x1628c), 2 << 8);
    assert_eq!(r(0x20000 + 0x44), (0x0abc << 4) & 0xfff0 | 1);
    assert_eq!(r(0x16340), 0x1234_5678);
    assert_eq!(r(0x16298), (0x25 << 24) | (0x25 << 17));
    assert_eq!(r(0xa200 + 0x64), (0x12 << 24) | (0x12 << 16));
    assert_eq!(r(0x9e00 + 0x20), 0x1fb); // -5 → 9 비트 두 보수 (0x1ff & 0xfffffffb)
    assert_eq!(r(0x9e00 + 0x18), 7 | (9 << 12));
    assert_eq!(r(0x1610c), 0x2000_0000 | 0x1000_0000); // thermometer 0 → OVR=1, ON=1
    assert_eq!(r(0x160c0), 0x5 * (1 << 21 | 1 << 18 | 1 << 15 | 1 << 12 | 1 << 9 | 1 << 6));
    // 안테나 다양성을 켜면: 결합 보조 전환 · 강제 켜짐
    let m = regs_after(&e, Chan { freq: 2437, is_2g: true }, BoardCfg { tx_chainmask: 1, bt_ant_diversity: true });
    assert_eq!(m.regs.get(&0x1a64).copied().unwrap_or(0) & 0x8000, 0x8000);
    assert_eq!(m.regs.get(&(0x9e00 + 0x24)).copied().unwrap_or(0) & 0x0020_0000, 0x0020_0000);
    assert_eq!(m.regs.get(&(0x9e00 + 0x1c0)).copied().unwrap_or(0) & 0x2000, 0x2000);
}

#[test]
fn board_5g_atten_interpolation() {
    let mut e = x113();
    // 5G 모달: xatten1DB 자리 418 + 14, 아래(5180) 값은 확장 2 의 자리 491, 위(5785) 497
    e.0[418 + 14] = 10;
    e.0[491] = 4;
    e.0[497] = 16;
    let m = regs_after(&e, Chan { freq: 5340, is_2g: false }, BoardCfg { tx_chainmask: 1, bt_ant_diversity: false });
    // 5180→4, 5500→10 사이 5340: 4 + (6 × 160 / 320) = 7
    assert_eq!(m.regs.get(&(0x9e00 + 0x18)).copied().unwrap_or(0) & 0x3f, 7);
    // 아래 표가 0 이면 그냥 5G 모달 값
    e.0[491] = 0;
    let m = regs_after(&e, Chan { freq: 5340, is_2g: false }, BoardCfg { tx_chainmask: 1, bt_ant_diversity: false });
    assert_eq!(m.regs.get(&(0x9e00 + 0x18)).copied().unwrap_or(0) & 0x3f, 10);
}

// ---------------------------------------------------------------- 손으로 친 상수 = 헤더에서 뽑은 상수 (자동 생성)
#[test]
fn hand_typed_regs_equal_generated() {
    use crate::{regdefs as g, regs as h};
    assert_eq!(h::AR_CR, g::AR_CR, "AR_CR");
    assert_eq!(h::AR_CFG, g::AR_CFG, "AR_CFG");
    assert_eq!(h::AR_CFG_HALT_REQ, g::AR_CFG_HALT_REQ, "AR_CFG_HALT_REQ");
    assert_eq!(h::AR_CFG_HALT_ACK, g::AR_CFG_HALT_ACK, "AR_CFG_HALT_ACK");
    assert_eq!(h::AR_Q_TXE, g::AR_Q_TXE, "AR_Q_TXE");
    assert_eq!(h::AR_CR_RXE, g::AR_CR_RXE, "AR_CR_RXE");
    assert_eq!(h::AR_RC, g::AR_RC, "AR_RC");
    assert_eq!(h::AR_RC_HOSTIF, g::AR_RC_HOSTIF, "AR_RC_HOSTIF");
    assert_eq!(h::AR_WA, g::AR_WA, "AR_WA");
    assert_eq!(h::AR_WA_D3_L1_DISABLE, g::AR_WA_D3_L1_DISABLE, "AR_WA_D3_L1_DISABLE");
    assert_eq!(h::AR_WA_ASPM_TIMER_BASED_DISABLE, g::AR_WA_ASPM_TIMER_BASED_DISABLE, "AR_WA_ASPM_TIMER_BASED_DISABLE");
    assert_eq!(h::AR_WA_BIT22, g::AR_WA_BIT22, "AR_WA_BIT22");
    assert_eq!(h::AR_INTR_SYNC_CAUSE, g::AR_INTR_SYNC_CAUSE, "AR_INTR_SYNC_CAUSE");
    assert_eq!(h::AR_INTR_SYNC_ENABLE, g::AR_INTR_SYNC_ENABLE, "AR_INTR_SYNC_ENABLE");
    assert_eq!(h::AR_SREV, g::AR_SREV, "AR_SREV");
    assert_eq!(h::AR_SREV_ID, g::AR_SREV_ID, "AR_SREV_ID");
    assert_eq!(h::AR_SREV_VERSION, g::AR_SREV_VERSION, "AR_SREV_VERSION");
    assert_eq!(h::AR_SREV_VERSION_S, g::AR_SREV_VERSION_S, "AR_SREV_VERSION_S");
    assert_eq!(h::AR_SREV_REVISION, g::AR_SREV_REVISION, "AR_SREV_REVISION");
    assert_eq!(h::AR_SREV_VERSION2, g::AR_SREV_VERSION2, "AR_SREV_VERSION2");
    assert_eq!(h::AR_SREV_TYPE2_S, g::AR_SREV_TYPE2_S, "AR_SREV_TYPE2_S");
    assert_eq!(h::AR_SREV_REVISION2, g::AR_SREV_REVISION2, "AR_SREV_REVISION2");
    assert_eq!(h::AR_SREV_REVISION2_S, g::AR_SREV_REVISION2_S, "AR_SREV_REVISION2_S");
    assert_eq!(h::AR_SREV_VERSION_9300, g::AR_SREV_VERSION_9300, "AR_SREV_VERSION_9300");
    assert_eq!(h::AR_SREV_VERSION_9485, g::AR_SREV_VERSION_9485, "AR_SREV_VERSION_9485");
    assert_eq!(h::AR_SREV_VERSION_9462, g::AR_SREV_VERSION_9462, "AR_SREV_VERSION_9462");
    assert_eq!(h::AR_SREV_VERSION_9565, g::AR_SREV_VERSION_9565, "AR_SREV_VERSION_9565");
    assert_eq!(h::AR_SREV_VERSION_9580, g::AR_SREV_VERSION_9580, "AR_SREV_VERSION_9580");
    assert_eq!(h::AR_SREV_REVISION_9565_10, g::AR_SREV_REVISION_9565_10, "AR_SREV_REVISION_9565_10");
    assert_eq!(h::AR_SREV_REVISION_9565_101, g::AR_SREV_REVISION_9565_101, "AR_SREV_REVISION_9565_101");
    assert_eq!(h::AR_SREV_REVISION_9565_11, g::AR_SREV_REVISION_9565_11, "AR_SREV_REVISION_9565_11");
    assert_eq!(h::AR_EEPROM_STATUS_DATA, g::AR_EEPROM_STATUS_DATA, "AR_EEPROM_STATUS_DATA");
    assert_eq!(h::AR_EEPROM_STATUS_DATA_VAL, g::AR_EEPROM_STATUS_DATA_VAL, "AR_EEPROM_STATUS_DATA_VAL");
    assert_eq!(h::AR_EEPROM_STATUS_DATA_BUSY, g::AR_EEPROM_STATUS_DATA_BUSY, "AR_EEPROM_STATUS_DATA_BUSY");
    assert_eq!(h::AR_EEPROM_STATUS_DATA_PROT_ACCESS, g::AR_EEPROM_STATUS_DATA_PROT_ACCESS, "AR_EEPROM_STATUS_DATA_PROT_ACCESS");
    assert_eq!(h::AR5416_EEPROM_OFFSET, g::AR5416_EEPROM_OFFSET, "AR5416_EEPROM_OFFSET");
    assert_eq!(h::AR5416_EEPROM_S, g::AR5416_EEPROM_S, "AR5416_EEPROM_S");
    assert_eq!(h::AR_RTC_RC, g::AR_RTC_RC, "AR_RTC_RC");
    assert_eq!(h::AR_RTC_RC_M, g::AR_RTC_RC_M, "AR_RTC_RC_M");
    assert_eq!(h::AR_RTC_RC_MAC_WARM, g::AR_RTC_RC_MAC_WARM, "AR_RTC_RC_MAC_WARM");
    assert_eq!(h::AR_RTC_RC_MAC_COLD, g::AR_RTC_RC_MAC_COLD, "AR_RTC_RC_MAC_COLD");
    assert_eq!(h::AR_RTC_RESET, g::AR_RTC_RESET, "AR_RTC_RESET");
    assert_eq!(h::AR_RTC_RESET_EN, g::AR_RTC_RESET_EN, "AR_RTC_RESET_EN");
    assert_eq!(h::AR_RTC_STATUS, g::AR_RTC_STATUS, "AR_RTC_STATUS");
    assert_eq!(h::AR_RTC_STATUS_M, g::AR_RTC_STATUS_M, "AR_RTC_STATUS_M");
    assert_eq!(h::AR_RTC_STATUS_SHUTDOWN, g::AR_RTC_STATUS_SHUTDOWN, "AR_RTC_STATUS_SHUTDOWN");
    assert_eq!(h::AR_RTC_STATUS_ON, g::AR_RTC_STATUS_ON, "AR_RTC_STATUS_ON");
    assert_eq!(h::AR_RTC_FORCE_WAKE, g::AR_RTC_FORCE_WAKE, "AR_RTC_FORCE_WAKE");
    assert_eq!(h::AR_RTC_FORCE_WAKE_EN, g::AR_RTC_FORCE_WAKE_EN, "AR_RTC_FORCE_WAKE_EN");
    assert_eq!(h::AR_RTC_FORCE_WAKE_ON_INT, g::AR_RTC_FORCE_WAKE_ON_INT, "AR_RTC_FORCE_WAKE_ON_INT");
    assert_eq!(h::AR_PHY_CHIP_ID, g::AR_PHY_CHIP_ID, "AR_PHY_CHIP_ID");
    assert_eq!(h::AR_STA_ID0, g::AR_STA_ID0, "AR_STA_ID0");
    assert_eq!(h::AR_STA_ID1, g::AR_STA_ID1, "AR_STA_ID1");
    assert_eq!(h::AR_STA_ID1_PWR_SAV, g::AR_STA_ID1_PWR_SAV, "AR_STA_ID1_PWR_SAV");
    assert_eq!(h::AR9300_OTP_BASE, g::AR9300_OTP_BASE, "AR9300_OTP_BASE");
    assert_eq!(h::AR9300_OTP_STATUS, g::AR9300_OTP_STATUS, "AR9300_OTP_STATUS");
    assert_eq!(h::AR9300_OTP_STATUS_TYPE, g::AR9300_OTP_STATUS_TYPE, "AR9300_OTP_STATUS_TYPE");
    assert_eq!(h::AR9300_OTP_STATUS_VALID, g::AR9300_OTP_STATUS_VALID, "AR9300_OTP_STATUS_VALID");
    assert_eq!(h::AR9300_OTP_READ_DATA, g::AR9300_OTP_READ_DATA, "AR9300_OTP_READ_DATA");
    assert_eq!(h::AH_WAIT_TIMEOUT, g::AH_WAIT_TIMEOUT, "AH_WAIT_TIMEOUT");
    assert_eq!(h::AH_TIME_QUANTUM, g::AH_TIME_QUANTUM, "AH_TIME_QUANTUM");
    assert_eq!(h::POWER_UP_TIME, g::POWER_UP_TIME, "POWER_UP_TIME");
}

// ---------------------------------------------------------------- 기저대역·합성기 (phy.rs)
use crate::phy;
use crate::regdefs as g;

#[test]
fn synth_channel_values() {
    // 값은 C 식을 파이썬으로 따로 계산한 것 (2412: 4 * 2412 / 120 = 80, 나머지로 소수부)
    let mut m = Mock::new(SREV_9565_11);
    phy::set_channel(&mut m, 2412);
    assert_eq!(m.writes[0], (g::AR_PHY_SYNTH_CONTROL, 1 << 29));
    assert_eq!(m.writes[2], (g::AR_PHY_65NM_CH0_SYNTH7, 0x4283_3330));
    assert_eq!(m.writes[3], (g::AR_PHY_65NM_CH0_SYNTH7, 0xc283_3330));
    let mut m = Mock::new(SREV_9565_11);
    phy::set_channel(&mut m, 5180);
    assert_eq!(m.writes[0], (g::AR_PHY_SYNTH_CONTROL, 0));
    assert_eq!(m.writes[2].1, 0x4159_5554);
}

#[test]
fn delta_slope_values() {
    let mut m = Mock::new(SREV_9565_11);
    phy::set_delta_slope(&mut m, 2412);
    let r = |a: u32| m.regs.get(&a).copied().unwrap_or(0);
    assert_eq!(r(g::AR_PHY_TIMING3) >> g::AR_PHY_TIMING3_DSC_MAN.trailing_zeros() & 0xfffff, 21737 & 0xfffff);
    assert_eq!((r(g::AR_PHY_TIMING3) & g::AR_PHY_TIMING3_DSC_EXP) >> g::AR_PHY_TIMING3_DSC_EXP.trailing_zeros(), 3 & (g::AR_PHY_TIMING3_DSC_EXP >> g::AR_PHY_TIMING3_DSC_EXP.trailing_zeros()));
    assert_eq!((r(g::AR_PHY_SGI_DELTA) & g::AR_PHY_SGI_DSC_MAN) >> g::AR_PHY_SGI_DSC_MAN.trailing_zeros(), 19563 & (g::AR_PHY_SGI_DSC_MAN >> g::AR_PHY_SGI_DSC_MAN.trailing_zeros()));
}

#[test]
fn pll_chain_bb_and_override() {
    let mut m = Mock::new(SREV_9565_11);
    phy::init_pll(&mut m);
    // 마지막 두 쓰기: PLL 제어 = (5 << REFDIV) | (0x2c << DIV) | 0x40000, 그 뒤 절전 시계
    let n = m.writes.len();
    assert_eq!(m.writes[n - 2], (g::AR_RTC_PLL_CONTROL, (5 << g::AR_RTC_9300_PLL_REFDIV.trailing_zeros()) | (0x2c << g::AR_RTC_9300_PLL_DIV.trailing_zeros()) | 0x40000));
    assert_eq!(m.writes[n - 1], (g::AR_RTC_SLEEP_CLK, g::AR_RTC_FORCE_DERIVED_CLK));
    assert_eq!(m.delay, 1100);
    let mut m = Mock::new(SREV_9565_11);
    phy::set_chain_masks(&mut m, 1, 1);
    assert_eq!(m.writes, std::vec![(g::AR_PHY_RX_CHAINMASK, 1), (g::AR_PHY_CAL_CHAINMASK, 1), (g::AR_SELFGEN_MASK, 1)]);
    let mut m = Mock::new(SREV_9565_11);
    m.regs.insert(g::AR_PHY_RX_DELAY, 0x1234 & g::AR_PHY_RX_DELAY_DELAY);
    phy::init_bb(&mut m);
    assert_eq!(m.writes, std::vec![(g::AR_PHY_ACTIVE, g::AR_PHY_ACTIVE_EN)]);
    assert_eq!(m.delay, ((0x1234 & g::AR_PHY_RX_DELAY_DELAY) / 10 + 100) as u64);
    let mut m = Mock::new(SREV_9565_11);
    m.regs.insert(g::AR_PHY_CL_CAL_CTL, g::AR_PHY_CL_CAL_ENABLE);
    let c = phy::override_ini(&mut m);
    assert_eq!(c, phy::EnabledCals { tx_iq: false, tx_cl: true });
    assert_eq!(m.regs[&g::AR_DIAG_SW], g::AR_DIAG_RX_DIS | g::AR_DIAG_RX_ABORT);
    assert_eq!(m.regs[&g::AR_GLB_SWREG_DISCONT_MODE], g::AR_GLB_SWREG_DISCONT_EN_BT_WLAN);
    let mut m = Mock::new(SREV_9565_11);
    phy::set_channel_regs(&mut m);
    assert_eq!(m.regs[&g::AR_PHY_GEN_CTRL], g::AR_PHY_GC_HT_EN | g::AR_PHY_GC_SHORT_GI_40 | g::AR_PHY_GC_SINGLE_HT_LTF1);
    assert_eq!(m.regs[&g::AR_2040_MODE], 0);
    phy::set_rfmode(&mut m, true);
    assert_eq!(m.regs[&g::AR_PHY_MODE], g::AR_PHY_MODE_DYNAMIC);
    phy::set_rfmode(&mut m, false);
    assert_eq!(m.regs[&g::AR_PHY_MODE], g::AR_PHY_MODE_OFDM | g::AR_PHY_MODE_DYNAMIC | g::AR_PHY_MODE_DYN_CCK_DISABLE);
}

#[test]
fn spur_mitigation_paths() {
    let mut e = x113();
    // 스퍼 없음(칸 0 이 0) → 아무것도 안 씀. x113 의 2G 스퍼 칸 0 = FREQ2FBIN(2464,1)=164 이므로 먼저 지워서 확인
    e.0[53 + 22] = 0;
    let mut m = Mock::new(SREV_9565_11);
    phy::spur_mitigate(&mut m, &e, 2437, true);
    assert!(m.writes.is_empty());
    // 스퍼 2437 (fbin 137) + 다음 칸 2440 (140): 범위 안 → 정리 + 작업 + 9565 의 B 칸
    e.0[53 + 22] = 137;
    e.0[53 + 23] = 140;
    let mut m = Mock::new(SREV_9565_11);
    phy::spur_mitigate(&mut m, &e, 2437, true);
    let r = |a: u32| m.regs.get(&a).copied().unwrap_or(0);
    assert_eq!(r(g::AR_PHY_TIMING4) & g::AR_PHY_TIMING4_ENABLE_SPUR_FILTER, g::AR_PHY_TIMING4_ENABLE_SPUR_FILTER);
    // freq_offset = 0 → SELFCOR 는 (범위 10 · 2437) 예외로 꺼진 채
    assert_eq!(r(g::AR_PHY_TIMING11) & g::AR_PHY_TIMING11_USE_SPUR_FILTER_IN_SELFCOR, 0);
    assert_eq!(r(g::AR_PHY_TIMING11) & g::AR_PHY_TIMING11_USE_SPUR_FILTER_IN_AGC, g::AR_PHY_TIMING11_USE_SPUR_FILTER_IN_AGC);
    // B 칸: 오프셋 +3 → mask_index = (3 << 4) / 5 = 9
    let b = (r(g::AR_PHY_PILOT_SPUR_MASK) & g::AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_IDX_B) >> g::AR_PHY_PILOT_SPUR_MASK_CF_PILOT_MASK_IDX_B.trailing_zeros();
    assert_eq!(b, 9);
    assert_eq!(r(g::AR_PHY_SPUR_REG) & g::AR_PHY_SPUR_REG_MASK_RATE_CNTL, g::AR_PHY_SPUR_REG_MASK_RATE_CNTL);
    // 범위 밖이면 정리만
    let mut m = Mock::new(SREV_9565_11);
    phy::spur_mitigate(&mut m, &e, 2412, true);
    assert!(!m.writes.is_empty());
    assert_eq!(m.regs.get(&g::AR_PHY_TIMING4).copied().unwrap_or(0) & g::AR_PHY_TIMING4_ENABLE_SPUR_FILTER, 0);
}

// ---------------------------------------------------------------- 걸음: 한 걸음은 60 ms 이하
use crate::hw::{Step, STEP_LIMIT_US};

/// 걸음을 하나씩 돌리며 걸음마다 쓴 기다림의 최댓값(µs)과 걸음 수를 돌려준다
fn run_steps(a: &mut Ath9k<Mock>) -> (u64, u32, Result<(), Error>) {
    let (mut worst, mut n) = (0u64, 0u32);
    loop {
        let before = a.bus.delay;
        let r = a.step();
        worst = worst.max(a.bus.delay - before);
        n += 1;
        assert!(n < 100_000, "걸음이 끝나지 않는다");
        if let Step::Done(r) = r {
            return (worst, n, r);
        }
    }
}

#[test]
fn every_step_is_short_even_with_dead_chip() {
    // 정상
    let mut m = Mock::new(SREV_9565_11);
    let mut d = std::vec![2, 6];
    d.extend_from_slice(&MAC);
    lay(&mut m.otp, 0x3ff, &block(3, 6, &d, false));
    let mut a = Ath9k::new(m, 0x0036);
    a.begin_bring_up();
    let (w, n, r) = run_steps(&mut a);
    assert!(r.is_ok() && w <= STEP_LIMIT_US as u64, "worst {w}");
    assert!(n > 5);
    a.begin_start_channel(ini::Mode::G20, 2412);
    let (w, _, r) = run_steps(&mut a);
    assert!(r.is_ok() && w <= STEP_LIMIT_US as u64, "worst {w}");
    // RTC 가 안 켜짐: 기다림이 걸음 둘 이상으로 쪼개지고(100 ms 한계) 실패한다
    let mut m = Mock::new(SREV_9565_11);
    m.no_rtc = true;
    let mut a = Ath9k::new(m, 0x0036);
    a.begin_bring_up();
    let (w, n, r) = run_steps(&mut a);
    assert_eq!(r, Err(Error::Reset));
    assert!(w <= STEP_LIMIT_US as u64 && n >= 3, "worst {w} steps {n}");
    // 설정 값이 어디에도 없음(후보 5 곳을 걸음마다 하나씩, 각각 한 번 기다림도 50 ms 이하)
    let m = Mock::new(SREV_9565_11);
    let mut a = Ath9k::new(m, 0x0036);
    a.begin_bring_up();
    let (w, _, r) = run_steps(&mut a);
    assert_eq!(r, Err(Error::Eeprom));
    assert!(w <= STEP_LIMIT_US as u64, "worst {w}");
}

// ---------------------------------------------------------------- 손으로 친 바이트 번호 = 헤더에서 기계로 뽑은 번호
#[test]
fn hand_typed_offsets_equal_generated_layout() {
    use crate::eep_layout as l;
    use crate::{board as b, eep as e, phy as p};
    assert_eq!(e::OFF_MAC, l::L_macAddr);
    assert_eq!(e::OFF_REG_DMN, l::L_baseEepHeader_regDmn);
    assert_eq!(e::OFF_TXRX_MASK, l::L_baseEepHeader_txrxMask);
    assert_eq!(e::OFF_OP_FLAGS, l::L_baseEepHeader_opCapFlags);
    assert_eq!(e::OFF_EEP_MISC, l::L_baseEepHeader_opCapFlags + 1);
    assert_eq!(e::OFF_DEVICE_TYPE, l::L_baseEepHeader_deviceType);
    assert_eq!(e::OFF_FEATURE_ENABLE, l::L_baseEepHeader_featureEnable);
    assert_eq!(e::OFF_MISC_CONFIG, l::L_baseEepHeader_miscConfiguration);
    assert_eq!(e::OFF_TXRXGAIN, l::L_baseEepHeader_txrxgain);
    assert_eq!(b::OFF_TUNING_CAPS, l::L_baseEepHeader_params_for_tuning_caps);
    assert_eq!(b::OFF_FEATURE, l::L_baseEepHeader_featureEnable);
    assert_eq!(b::OFF_MISC_CONFIG, l::L_baseEepHeader_miscConfiguration);
    assert_eq!(b::OFF_SWREG, l::L_baseEepHeader_swreg);
    assert_eq!(b::OFF_MODAL_2G, l::L_modalHeader2G);
    assert_eq!(b::OFF_MODAL_5G, l::L_modalHeader5G);
    assert_eq!(p::OFF_MODAL_2G, l::L_modalHeader2G);
    assert_eq!(p::OFF_MODAL_5G, l::L_modalHeader5G);
    assert_eq!(b::OFF_EXT1_MISC_ENABLE, l::L_base_ext1_misc_enable);
    assert_eq!(b::OFF_EXT2_XATTEN, l::L_base_ext2_xatten1DBLow);
    assert_eq!(b::M_ANT_COMMON, l::MODAL_antCtrlCommon);
    assert_eq!(b::M_ANT_COMMON2, l::MODAL_antCtrlCommon2);
    assert_eq!(b::M_ANT_CHAIN, l::MODAL_antCtrlChain);
    assert_eq!(b::M_XATTEN_DB, l::MODAL_xatten1DB);
    assert_eq!(b::M_XATTEN_MARGIN, l::MODAL_xatten1Margin);
    assert_eq!(b::M_NOISE_THRESH, l::MODAL_noiseFloorThreshCh);
    assert_eq!(b::M_XPA_BIAS, l::MODAL_xpaBiasLvl);
    assert_eq!(b::M_TX_END_XPA_OFF, l::MODAL_txEndToXpaOff);
    assert_eq!(b::M_SWITCHCOM_SPDT, l::MODAL_switchcomspdt);
    assert_eq!(p::M_SPUR_CHANS, l::MODAL_spurChans);
    // 그림 크기·모달 안 크기도 대조
    assert_eq!(crate::eep_tmpl::EEP_SIZE, l::L_ctlPowerData_5G + l::L_ctlPowerData_5G_LEN);
    assert_eq!(l::MODAL_SIZE, 71);
}

// ---------------------------------------------------------------- 적대 칩: 깨끗이 실패하고 걸음은 60 ms 이하
#[test]
fn hostile_chip_eeprom_and_otp_stuck() {
    // EEPROM 이 늘 바쁨 + OTP 가 늘 유효 아님 → 후보 5 곳 모두 실패, 오류는 Eeprom, 걸음당 ≤ 60 ms
    let mut m = Mock::new(SREV_9565_11);
    m.ee_busy = true;
    m.otp_bad = true;
    let mut a = Ath9k::new(m, 0x0036);
    a.begin_bring_up();
    let (w, n, r) = run_steps(&mut a);
    assert_eq!(r, Err(Error::Eeprom));
    assert!(w <= STEP_LIMIT_US as u64, "worst {w}");
    assert!(a.bus.log.iter().any(|l| l == "ATH9K.eeprom res=fail why=nodata"));
    // 후보 5 곳이 각각 걸음 하나씩 (이 걸음 수 아래로는 못 끝난다)
    assert!(n >= 5, "steps {n}");
    // 실패한 뒤에는 설정 값이 없다고 해야 하고 채널 시작은 거부
    assert_eq!(a.start_channel(ini::Mode::G20, 2412), Err(Error::NoEeprom));
}

#[test]
fn hostile_chip_no_response_and_wrong_id() {
    // 칩이 모두 1 을 줌 (빠진 카드)
    let mut m = Mock::new(0xffff_ffff);
    m.cfg.insert(0x40, 0);
    let mut a = Ath9k::new(m, 0x0036);
    a.begin_bring_up();
    let (w, _, r) = run_steps(&mut a);
    assert_eq!(r, Err(Error::NoResponse));
    assert!(w <= STEP_LIMIT_US as u64);
    // 쓰기는 PCI 설정뿐 (레지스터는 하나도 안 씀)
    assert!(a.bus.writes.is_empty());
}

// ---------------------------------------------------------------- 송신 전력 (txpower.rs)
use crate::txpower;

/// 기대값은 `rust/tools/ath9k_txpower_ref.py` (따로 짠 파이썬 — C 를 돌린 값이 아니라 C 를 읽고 다시 쓴 것) 가 x113 표로 계산
const TX_GOLDEN: &[(u16, &[(u32, u32)])] = &[
    (2412, &[(0xa458, 0x0), (0xa3c0, 0x22222222), (0xa3c4, 0x20202222), (0xa3c8, 0x22220022), (0xa3cc, 0x22222222), (0xa3e0, 0x22222222), (0xa3d0, 0x20202020), (0xa3d4, 0x20201c20), (0xa3e4, 0x1c1e), (0xa3e8, 0x0), (0xa3d8, 0x0), (0xa3dc, 0x0), (0xa3ec, 0x0), (0xa420, 0x0), (0xa40c, 0x3000000), (0xa440, 0x19), (0xa43c, 0x0), (0x80e8, 0x3f3f2222), (0xa3f0, 0x0)]),
    (2437, &[(0xa458, 0x0), (0xa3c0, 0x22222222), (0xa3c4, 0x20202222), (0xa3c8, 0x22220022), (0xa3cc, 0x22222222), (0xa3e0, 0x22222222), (0xa3d0, 0x20202020), (0xa3d4, 0x20201c20), (0xa3e4, 0x1c1e), (0xa3e8, 0x0), (0xa3d8, 0x0), (0xa3dc, 0x0), (0xa3ec, 0x0), (0xa420, 0x0), (0xa40c, 0x3000000), (0xa440, 0x19), (0xa43c, 0x0), (0x80e8, 0x3f3f2222), (0xa3f0, 0x0)]),
    (2484, &[(0xa458, 0x0), (0xa3c0, 0x22222222), (0xa3c4, 0x20202222), (0xa3c8, 0x22220022), (0xa3cc, 0x22222222), (0xa3e0, 0x22222222), (0xa3d0, 0x20202020), (0xa3d4, 0x20201c20), (0xa3e4, 0x1c1e), (0xa3e8, 0x0), (0xa3d8, 0x0), (0xa3dc, 0x0), (0xa3ec, 0x0), (0xa420, 0x0), (0xa40c, 0x3000000), (0xa440, 0x19), (0xa43c, 0x0), (0x80e8, 0x3f3f2222), (0xa3f0, 0x0)]),
    (5180, &[(0xa458, 0x0), (0xa3c0, 0x28282828), (0xa3c4, 0x22282828), (0xa3c8, 0x0), (0xa3cc, 0x0), (0xa3e0, 0x28002800), (0xa3d0, 0x28282828), (0xa3d4, 0x28281c20), (0xa3e4, 0x28281c20), (0xa3e8, 0x1420), (0xa3d8, 0x0), (0xa3dc, 0x0), (0xa3ec, 0x0), (0xa420, 0x0), (0xa40c, 0x3000000), (0xa440, 0x48), (0xa43c, 0x0), (0x80e8, 0x3f3f2828), (0xa3f0, 0x0)]),
    (5500, &[(0xa458, 0x0), (0xa3c0, 0x28282828), (0xa3c4, 0x22282828), (0xa3c8, 0x0), (0xa3cc, 0x0), (0xa3e0, 0x28002800), (0xa3d0, 0x28282828), (0xa3d4, 0x28281c20), (0xa3e4, 0x28281c20), (0xa3e8, 0x1420), (0xa3d8, 0x0), (0xa3dc, 0x0), (0xa3ec, 0x0), (0xa420, 0x0), (0xa40c, 0x3000000), (0xa440, 0x44), (0xa43c, 0x0), (0x80e8, 0x3f3f2828), (0xa3f0, 0x0)]),
    (5745, &[(0xa458, 0x0), (0xa3c0, 0x28282828), (0xa3c4, 0x22282828), (0xa3c8, 0x0), (0xa3cc, 0x0), (0xa3e0, 0x28002800), (0xa3d0, 0x26262626), (0xa3d4, 0x26261c20), (0xa3e4, 0x26261c20), (0xa3e8, 0x1a20), (0xa3d8, 0x0), (0xa3dc, 0x0), (0xa3ec, 0x0), (0xa420, 0x0), (0xa40c, 0x3000000), (0xa440, 0x64), (0xa43c, 0x0), (0x80e8, 0x3f3f2828), (0xa3f0, 0x0)]),
];

#[test]
fn txpower_golden_x113() {
    for (freq, want) in TX_GOLDEN {
        let mut m = Mock::new(SREV_9565_11);
        let info = txpower::apply_txpower(&mut m, &x113(), *freq, *freq < 4000);
        assert_eq!(&m.writes[..], *want, "freq {freq}");
        assert!(info.max_power_level <= 63);
    }
}

#[test]
fn txpower_interpolation_cases() {
    use crate::txpower::power_interpolate as pi;
    // C 의 interpolate: bf = 2*(yb-ya)*(x-xa)/(xb-xa) (0 쪽으로 자름), ya + bf/2 + bf%2
    assert_eq!(pi(2412, &[2412, 2442, 2472], &[10, 20, 30]), 10);
    assert_eq!(pi(2427, &[2412, 2442, 2472], &[10, 20, 30]), 15); // bf = 300/30 = 10
    assert_eq!(pi(2430, &[2412, 2442, 2472], &[10, 20, 30]), 16); // bf = 360/30 = 12
    assert_eq!(pi(2400, &[2412, 2442], &[10, 20]), 10);
    assert_eq!(pi(2500, &[2412, 2442], &[10, 20]), 20);
    assert_eq!(pi(2412, &[], &[]), -(1 << 30));
    // 내리막: bf = -100/30 = -3 → 30 + (-1) + (-1)
    assert_eq!(pi(2417, &[2412, 2442], &[30, 20]), 28);
}

#[test]
fn txpower_zero_limit_zeroes_all_rates() {
    let mut m = Mock::new(SREV_9565_11);
    let info = txpower::set_txpower(&mut m, &x113(), 2412, true, txpower::CFG_CTL, 0, 0);
    assert_eq!(info.max_power_level, 0);
    assert_eq!(m.writes[1], (g::AR_PHY_POWER_TX_RATE_P0, 0));
}

#[test]
fn txpower_regulatory_defaults_are_conservative() {
    assert_eq!(txpower::CFG_CTL, 0xe0);
    assert_eq!(txpower::TX_POWER_LIMIT_HALF_DBM, 40);
    for (f, _) in TX_GOLDEN {
        let mut m = Mock::new(SREV_9565_11);
        let info = txpower::apply_txpower(&mut m, &x113(), *f, *f < 4000);
        assert!(info.max_power_level <= 40, "{f}");
    }
}

#[test]
fn power_tx_rate_macro_stride_is_4() {
    assert_eq!(g::AR_PHY_POWER_TX_RATE_P1 - g::AR_PHY_POWER_TX_RATE_P0, 4);
}

// ---------------------------------------------------------------- 초기 교정 (cal.rs)
use crate::cal;

#[test]
fn cal_start_writes_in_linux_order() {
    // 교정 켜짐(IQ·CL) + 새 채널 → 리눅스 `ar9003_hw_init_cal_pcoem` 앞부분의 쓰기 순서
    let mut m = Mock::new(SREV_9565_11);
    let mut cd = cal::CalData::default();
    let cals = cal::Enabled { tx_iq: true, tx_cl: true, tx_iq_on_agc: true };
    let plan = cal::start(&mut m, cals, &mut cd);
    assert_eq!(plan, cal::Plan { run_agc_cal: true, txiqcal_done: true, rx_delay: Some(0) });
    let w = &m.writes;
    // 사슬 마스크 3 개 → CL 켜기 → DELPT → IQ 켜기 → (CL 켜짐이라) 기저대역 껐다 켜기 → AGC 교정 비트
    assert_eq!(w[0], (g::AR_PHY_RX_CHAINMASK, 1));
    assert_eq!(w[3].0, g::AR_PHY_CL_CAL_CTL);
    assert_eq!(w[3].1 & g::AR_PHY_CL_CAL_ENABLE, g::AR_PHY_CL_CAL_ENABLE);
    assert_eq!(w[4].0, g::AR_PHY_TX_IQCAL_CONTROL_1);
    assert_eq!((w[4].1 & g::AR_PHY_TX_IQCAL_CONTROL_1_IQCORR_I_Q_COFF_DELPT) >> g::AR_PHY_TX_IQCAL_CONTROL_1_IQCORR_I_Q_COFF_DELPT.trailing_zeros(), 32);
    assert_eq!(w[5], (g::AR_PHY_TX_IQCAL_CONTROL_0, g::AR_PHY_TX_IQCAL_CONTROL_0_ENABLE_TXIQ_CAL));
    assert_eq!(w[6], (g::AR_PHY_ACTIVE, g::AR_PHY_ACTIVE_DIS));
    assert_eq!(w[7], (g::AR_PHY_RX_DELAY, g::AR_PHY_RX_DELAY_DELAY));
    assert_eq!(w[8], (g::AR_PHY_ACTIVE, g::AR_PHY_ACTIVE_EN));
    assert_eq!(w[9], (g::AR_PHY_AGC_CONTROL, g::AR_PHY_AGC_CONTROL_CAL));
    assert_eq!(w.len(), 10);
    assert_eq!(m.delay, 5);
}

#[test]
fn cal_peak_cal_is_six_bit_successive_approximation() {
    // AGC_OUT 이 늘 0 → 매번 비트를 채택 → total = 0b111111 = 63
    let mut m = Mock::new(SREV_9565_11);
    cal::manual_peak_cal(&mut m, 0, true);
    let agc = g::AR_PHY_65NM_RXRF_AGC_P0;
    let caldac_writes: Vec<u32> = m.writes.iter().filter(|x| x.0 == agc).map(|x| (x.1 & g::AR_PHY_65NM_RXRF_AGC_AGC2G_CALDAC_OVR) >> g::AR_PHY_65NM_RXRF_AGC_AGC2G_CALDAC_OVR.trailing_zeros()).collect();
    // 시도 값: 32, 48(=32+16), 56, 60, 62, 63 → 마지막 확정 63
    assert!(caldac_writes.windows(1).any(|w| w[0] == 32));
    assert_eq!(*caldac_writes.last().unwrap(), 63, "마지막 쓰기(AGC_CAL_OVR 해제)에도 확정한 CALDAC 63 이 유지");
    assert_eq!(m.delay, 600);
}

/// 기대값: `rust/tools/ath9k_cal_ref.py` (따로 짠 파이썬 — C 를 돌린 값이 아니라 C 를 읽고 다시 쓴 것)
const IQ_GOLDEN: &[([u32; 6], Option<[i32; 2]>)] = &[
    ([0x325dc064, 0x00000780, 0x5a03c578, 0x00005140, 0xb006e028, 0x000001e4], Some([127, -904])),
    ([0x0a44c014, 0x000001e0, 0x1900f5dc, 0x00003e80, 0x6c02300c, 0x00000127], Some([0, -2])),
    ([0xe27d0fd8, 0x000003cf, 0x32fec708, 0x00006a40, 0x40ff6046, 0x00000056], Some([137, 903])),
];

#[test]
fn cal_iq_corr_golden() {
    for (iq, want) in IQ_GOLDEN {
        let v = [iq[0] as i32, iq[1] as i32, iq[2] as i32, iq[3] as i32, iq[4] as i32, iq[5] as i32];
        assert_eq!(cal::calc_iq_corr(&v), *want, "{iq:x?}");
    }
    // 거절 갈래: 분모 0, 범위 밖 (a0_d0 의 I²+Q² 가 1024 미만)
    assert_eq!(cal::calc_iq_corr(&[0; 6]), None);
    let mut low = IQ_GOLDEN[0].0;
    low[0] = (low[0] & !(0xfff << 12)) | (1000 << 12);
    assert_eq!(cal::calc_iq_corr(&[low[0] as i32, low[1] as i32, low[2] as i32, low[3] as i32, low[4] as i32, low[5] as i32]), None);
}

#[test]
fn cal_outlier_detection_cases() {
    // 평균 계산에서 최대·최소 절대값보다 작은 것만 센다. 편차가 한계 이내면 안 고침
    // (C 의 버릇: 최소값은 '최대가 아닐 때'만 갱신돼 오름차순 입력이면 min 이 초기값 63 에 남는다 → 편차 58 > 11 → 최소쪽(0 번)을 평균 4 로 바꿈. 포팅이 이 버릇까지 따라간다)
    let mut v = [3, 4, 5, 0, 0, 0, 0, 0];
    cal::detect_outlier(&mut v, 3, 11);
    assert_eq!(&v[..3], &[4, 4, 5]);
    // 한계 초과 → 평균에서 더 먼 쪽(최대 20) 을 평균으로 바꿈: 최대 20·최소 1, 평균은 |v|<20 또는 <1 인 것만 → (1 + 2)/2 = 1
    let mut v = [1, 20, 2, 0, 0, 0, 0, 0];
    cal::detect_outlier(&mut v, 3, 11);
    assert_eq!(v[1], 1);
}

#[test]
fn hostile_agc_never_finishes() {
    // AGC 교정 비트가 안 꺼지는 칩: 50 ms 씩 두 걸음 기다린 뒤 `Cal` 오류 (걸음당 ≤ 60 ms)
    let mut m = Mock::new(SREV_9565_11);
    let mut d = std::vec![2, 6];
    d.extend_from_slice(&MAC);
    lay(&mut m.otp, 0x3ff, &block(3, 6, &d, false));
    let mut a = Ath9k::new(m, 0x0036);
    a.begin_bring_up();
    assert!(run_steps(&mut a).2.is_ok());
    a.bus.agc_done_after = None;
    a.begin_start_channel(ini::Mode::G20, 2412);
    let (w, _, r) = run_steps(&mut a);
    assert_eq!(r, Err(Error::Cal));
    assert!(w <= STEP_LIMIT_US as u64, "worst {w}");
    assert!(a.bus.log.iter().any(|l| l == "ATH9K.cal res=fail why=agc_timeout"));
    // 리눅스처럼 실패해도 최고점 교정까지 하고 사슬 마스크를 되돌리지는 않는다 (실패 갈래에서 return)
}

#[test]
fn start_channel_finishes_with_calibration_log() {
    let mut m = Mock::new(SREV_9565_11);
    let mut d = std::vec![2, 6];
    d.extend_from_slice(&MAC);
    lay(&mut m.otp, 0x3ff, &block(3, 6, &d, false));
    let mut a = Ath9k::new(m, 0x0036);
    a.bring_up().unwrap();
    a.start_channel(ini::Mode::A20, 5180).unwrap();
    let last = a.bus.log.iter().rev().find(|l| l.contains("stage=postcal")).unwrap();
    assert!(last.contains("res=ok"), "{last}");
    assert!(a.bus.log.last().unwrap().starts_with("ATH9K.mac res=ok"));
}
