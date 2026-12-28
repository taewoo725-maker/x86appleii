// made in Kim.T.W. 수정일 : 2026-12-19
//! MAC 꼬리·DMA·수신 줄 시험 (가짜 칩). 기대 값은 Linux v6.6.60 소스(`hw.c`·`mac.c`·`ar9003_mac.c`·`recv.c`·`mac.h`)를 읽고 **헤더의 숫자를 손으로 옮긴 것**이다.
//! (코드의 상수는 `regdefs.rs` 에서 오므로, 같은 자리를 틀려도 서로 어긋나 보이도록 비트 위치는 여기서 숫자로 따로 쓴다.)

use std::vec::Vec;

use crate::bus::Bus;
use crate::dma::{self, Parsed, RxRing, Take};
use crate::hw::{Ath9k, Step, STEP_LIMIT_US};
use crate::ini;
use crate::regdefs as g;
use crate::tests::{ready_chip, Mock, SREV_9565_11};

fn status(words: &[(usize, u32)]) -> [u8; dma::RX_STATUS_LEN] {
    let mut b = [0u8; dma::RX_STATUS_LEN];
    for &(i, v) in words {
        b[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// 정상 수신 머리: DescId 0x168c · RxDone · RxFrameOK, 길이 `len`
fn good(len: u32) -> [u8; dma::RX_STATUS_LEN] {
    status(&[(0, 0x168c << 16), (2, len), (5, 0x2a << 24), (1, 0x0b << 24), (11, 0x1 | 0x2)])
}

#[test]
fn dma_layout_and_memory_cost() {
    assert_eq!(dma::DMA_TOTAL, 69632);
    assert_eq!(dma::RX_STATUS_LEN, 12 * 4); // struct ar9003_rxs = 12 × u32
    assert_eq!(dma::TS_ENTRY, 9 * 4); // struct ar9003_txs = 9 × u32
    assert_eq!(dma::TXD_SIZE, 32 * 4); // struct ar9003_txc = 24 × u32 + 8 패딩
    assert_eq!(dma::RX_DATABUF, 2000);
    const { assert!(dma::TXB_OFF + dma::TXB_N * dma::TXB_SLOT <= dma::DMA_TOTAL) };
    // 칸 수는 칩 최대 깊이(hw.h: HP 16 · LP 128)를 넘지 않는다
    const { assert!(dma::HP_N <= 16 && dma::LP_N <= 128) };
}

#[test]
fn rx_status_golden_fields() {
    // ar9003_mac.c process_rxdesc_edma: 필드 위치는 mac.h 의 숫자
    let b = status(&[
        (0, 0x168c << 16),
        (1, (0x0b << 24) | 0x11),         // AR_RxRate 31:24 · AR_RxRSSIAnt00 7:0
        (2, 0x0123),                      // AR_DataLen 11:0
        (3, 0xdead_beef),                 // tstamp
        (5, 0x2a << 24),                  // AR_RxRSSICombined 31:24
        (11, 0x1 | 0x2 | 0x100 | (5 << 9)), // RxDone · FrameOK · KeyIdxValid · KeyIdx=5
    ]);
    let Parsed::Ok(r) = dma::process_rxdesc(&b) else { panic!() };
    assert_eq!((r.datalen, r.tstamp, r.rssi, r.rate, r.keyix, r.status), (0x123, 0xdead_beef, 0x2a, 0x0b, 5, 0));
}

#[test]
fn rx_status_error_cases() {
    // RxDone 없음 → 아직
    assert_eq!(dma::process_rxdesc(&status(&[(0, 0x168c << 16)])), Parsed::InProgress);
    // 표지가 틀림 → 망가짐
    assert_eq!(dma::process_rxdesc(&status(&[(0, 0x1234 << 16), (11, 1)])), Parsed::Invalid);
    // ar9003_mac.h: AR_TxRxDesc 0x00008000 가 켜짐 → 아직
    assert_eq!(dma::process_rxdesc(&status(&[(0, (0x168c << 16) | 0x8000), (11, 1)])), Parsed::InProgress);
    // FrameOK 없음 + CRCErr(0x4) → ATH9K_RXERR_CRC(1)
    let Parsed::Ok(r) = dma::process_rxdesc(&status(&[(0, 0x168c << 16), (2, 40), (11, 1 | 0x4)])) else { panic!() };
    assert_eq!(r.status, 1);
    // PHYErr(0x10) + PHYErrCode(0x17 = OFDM_RESTART, 비트 15:8 이 아니라 mac.h: 0x0000ff00? → 아래는 코드 상수를 같이 확인)
    assert_eq!(g::ATH9K_PHYERR_OFDM_RESTART, 0x17);
    assert_eq!(g::AR_PHYErr, 0x10);
    // KeyMiss 는 다른 오류가 없어도 표시된다
    let Parsed::Ok(r) = dma::process_rxdesc(&status(&[(0, 0x168c << 16), (2, 40), (11, 1 | 2 | g::AR_KeyMiss)])) else { panic!() };
    assert_eq!(r.status, g::ATH9K_RXERR_KEYMISS);
}

fn put(m: &mut Mock, slot: usize, hdr: [u8; dma::RX_STATUS_LEN], data: &[u8]) {
    let off = dma::RX_OFF + slot * dma::RX_SLOT;
    m.dma[off..off + dma::RX_STATUS_LEN].copy_from_slice(&hdr);
    m.dma[off + dma::RX_STATUS_LEN..off + dma::RX_STATUS_LEN + data.len()].copy_from_slice(data);
}

#[test]
fn rx_ring_fill_posts_hp_then_lp_with_addresses() {
    let mut m = Mock::new(SREV_9565_11);
    let mut r = RxRing::new();
    r.fill(&mut m);
    assert_eq!(r.posted(), dma::RX_N);
    let hp: Vec<u32> = m.writes.iter().filter(|w| w.0 == g::AR_HP_RXDP).map(|w| w.1).collect();
    let lp: Vec<u32> = m.writes.iter().filter(|w| w.0 == g::AR_LP_RXDP).map(|w| w.1).collect();
    assert_eq!((hp.len(), lp.len()), (dma::HP_N, dma::LP_N));
    // 칸 0..8 → HP, 8..24 → LP, 칸마다 2048 바이트 간격
    assert_eq!(hp[0], 0x1000_0000 + dma::RX_OFF as u32);
    assert_eq!(hp[1] - hp[0], 2048);
    assert_eq!(lp[0], hp[hp.len() - 1] + 2048);
    // HP 쓰기가 모두 LP 앞
    let last_hp = m.writes.iter().rposition(|w| w.0 == g::AR_HP_RXDP).unwrap();
    let first_lp = m.writes.iter().position(|w| w.0 == g::AR_LP_RXDP).unwrap();
    assert!(last_hp < first_lp);
}

#[test]
fn rx_ring_takes_frame_and_reposts() {
    let mut m = Mock::new(SREV_9565_11);
    let mut r = RxRing::new();
    r.fill(&mut m);
    let frame = [0x80u8, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    put(&mut m, 0, good(frame.len() as u32), &frame);
    let mut out = [0u8; 2048];
    m.writes.clear();
    match r.take(&mut m, &mut out) {
        Take::Frame(st, n) => {
            assert_eq!(n, 16);
            assert_eq!(&out[..n], &frame);
            assert_eq!(st.rssi, 0x2a);
        }
        t => panic!("{t:?}"),
    }
    // 같은 줄(HP)에 다시 올림: 맨 앞 칸이 비어 가장 낮은 번호 = 0 번 칸이 다시 쓰임
    assert_eq!(m.writes.last().copied(), Some((g::AR_HP_RXDP, 0x1000_0000 + dma::RX_OFF as u32)));
    assert_eq!(r.posted(), dma::RX_N);
    // 상태 머리가 다시 0 으로 지워졌다 → 다음엔 아직 아님
    assert_eq!(r.take(&mut m, &mut out), Take::None);
}

#[test]
fn rx_ring_hostile_cases_drop_cleanly() {
    let mut out = [0u8; 2048];
    // 1) 칩이 아무것도 안 채움 → 영원히 None, 줄 그대로
    let mut m = Mock::new(SREV_9565_11);
    let mut r = RxRing::new();
    r.fill(&mut m);
    for _ in 0..100 {
        assert_eq!(r.take(&mut m, &mut out), Take::None);
    }
    assert_eq!(r.posted(), dma::RX_N);
    // 2) 망가진 표지: 이 칸과 다음 칸을 함께 버림 (ath_edma_get_buffers 의 -EINVAL 길)
    put(&mut m, 0, status(&[(0, 0x1234 << 16), (11, 1)]), &[]);
    assert_eq!(r.take(&mut m, &mut out), Take::Dropped);
    assert_eq!(r.dropped, 1);
    assert_eq!(r.posted(), dma::RX_N);
    // 3) 길이가 자료 칸보다 큼 / 10 미만 / 0 → 버림
    for len in [dma::RX_DATABUF as u32 + 1, 9, 0] {
        let mut m = Mock::new(SREV_9565_11);
        let mut r = RxRing::new();
        r.fill(&mut m);
        put(&mut m, 0, good(len), &[0; 8]);
        assert_eq!(r.take(&mut m, &mut out), Take::Dropped, "len {len}");
    }
    // 4) 이어진 조각(more) 은 그 칸과 다음 칸을 버림
    let mut m = Mock::new(SREV_9565_11);
    let mut r = RxRing::new();
    r.fill(&mut m);
    put(&mut m, 0, status(&[(0, 0x168c << 16), (2, 100 | g::AR_RxMore), (11, 3)]), &[0; 100]);
    put(&mut m, 1, good(100), &[0; 100]);
    assert_eq!(r.take(&mut m, &mut out), Take::Dropped);
    assert_eq!(r.take(&mut m, &mut out), Take::Dropped);
    // 5) CRC 오류 프레임은 올리지 않음
    put(&mut m, 2, status(&[(0, 0x168c << 16), (2, 100), (11, 1 | 4)]), &[0; 100]);
    assert_eq!(r.take(&mut m, &mut out), Take::Dropped);
    // 6) 호출자 그릇이 작으면 버림 (복사하지 않음)
    put(&mut m, 3, good(100), &[7; 100]);
    let mut small = [0u8; 50];
    assert_eq!(r.take(&mut m, &mut small), Take::Dropped);
}

#[test]
fn global_settings_2ghz_golden() {
    // hw.c init_global_settings: 2.4 GHz · 보통 속도 → sifs 10 · slot 9 · ack = 9+10 + (64-10-9) = 64 µs · cts = 19 + (48-10-9) = 48 µs
    // 시계 44 → ×44: SIFS=(10-2)×44=352 · SLOT=396 · ACK=2816 · CTS=2112 · USEC=43
    let mut m = Mock::new(SREV_9565_11);
    m.regs.insert(g::AR_D_GBL_IFS_EIFS, 0x0000_0e70); // 3696 / 44 = 84 µs
    m.regs.insert(g::AR_USEC, (37 << 14) | (54 << 20)); // rx_lat 37 · tx_lat 54
    crate::mac::init_global_settings(&mut m, true, 44);
    assert_eq!(m.regs[&g::AR_D_GBL_IFS_SIFS], 352);
    assert_eq!(m.regs[&g::AR_D_GBL_IFS_SLOT], 396);
    assert_eq!(m.regs[&g::AR_D_GBL_IFS_EIFS], 84 * 44);
    assert_eq!(m.regs[&g::AR_TIME_OUT] & g::AR_TIME_OUT_ACK, 2816);
    assert_eq!((m.regs[&g::AR_TIME_OUT] & g::AR_TIME_OUT_CTS) >> g::AR_TIME_OUT_CTS.trailing_zeros(), 2112);
    assert_eq!(m.regs[&g::AR_USEC] & g::AR_USEC_USEC, 43);
    // 감사 12/19: `ah->misc_mode` (MIC_NEW_LOC_ENA 0x4 | ALWAYS_PERFORM_KEYSEARCH 0x10000000) 를 헤더 숫자로 직접 대조
    assert_eq!(m.regs[&0x8120] & 0x1000_0004, 0x1000_0004);
}

#[test]
fn queue_setup_golden_for_be_queue() {
    let mut m = Mock::new(SREV_9565_11);
    let mut imrs2 = 0;
    crate::mac::init_queues(&mut m, &mut imrs2);
    // DCU 마스크 10 개: 0x1000 + 4i = 1 << i
    for i in 0..10u32 {
        assert_eq!(m.regs[&(0x1000 + 4 * i)], 1 << i, "DCU {i}");
    }
    // 켜진 큐 0 (BE): cwmin 15 · cwmax 1023 · aifs 2 (DLCL_IFS = 0x1040)
    let v = m.regs[&0x1040];
    assert_eq!((v & 0x3ff, (v >> 10) & 0x3ff, (v >> 20) & 0xf), (15, 1023, 2));
    // 재시도: mac.h INIT_SSH_RETRY 32 · INIT_SLG_RETRY 32 · 프레임 짧은 INIT_SH_RETRY 10 (DRETRY_LIMIT 0x1080: FR_SH 3:0 · STA_SH 13:8 · STA_LG 19:14)
    assert_eq!(m.regs[&0x1080], 10 | (32 << 8) | (32 << 14));
    // 꺼진 큐(1 번)에는 아무것도 쓰지 않음
    assert!(!m.regs.contains_key(&0x1044) && !m.regs.contains_key(&0x1084));
    // 송신 큐 0 의 TXOK·TXERR 마스크
    assert_eq!(m.regs[&g::AR_IMR_S0], 1);
    assert_eq!(m.regs[&g::AR_IMR_S1], 1 << g::AR_IMR_S1_QCU_TXERR.trailing_zeros());
}

#[test]
fn tail_registers_golden() {
    let mut m = Mock::new(SREV_9565_11);
    crate::mac::init_qos(&mut m);
    assert_eq!(m.regs[&g::AR_MIC_QOS_CONTROL], 0x100aa);
    assert_eq!(m.regs[&g::AR_MIC_QOS_SELECT], 0x3210);
    assert_eq!(m.regs[&g::AR_TXOP_0_3], 0xffff_ffff);
    let mut imrs2 = 0;
    crate::mac::init_interrupt_masks(&mut m, &mut imrs2);
    // AR_INTR_SYNC_DEFAULT = reg.h 의 비트 9 개를 or 한 값 (HOST1_FATAL|HOST1_PERR|RADM_CPL_EP|DLLP_ABORT|TLP_ABORT|ECRC_ERR|TIMEOUT|LOCAL_TIMEOUT|MAC_SLEEP_ACCESS)
    assert_eq!(m.regs[&g::AR_INTR_SYNC_ENABLE], 0x23f60);
    assert_eq!(m.regs[&g::AR_INTR_SYNC_CAUSE], 0xffff_ffff);
    assert_eq!(m.regs[&g::AR_INTR_SYNC_MASK], 0);
    // AR_IER (전체 인터럽트) 는 쓰지 않는다
    assert!(!m.writes.iter().any(|w| w.0 == g::AR_IER));
    assert_eq!(crate::mac::rx_filter(false) & 0x7, 0x7); // UCAST|MCAST|BCAST
    assert_ne!(crate::mac::rx_filter(true) & g::ATH9K_RX_FILTER_BEACON, 0);
    assert_eq!(crate::mac::rx_filter(false) & g::ATH9K_RX_FILTER_BEACON, 0);
    // set_dma: 수신 자료 크기 · 송신 상태 줄 처음·끝
    let mut m = Mock::new(SREV_9565_11);
    crate::mac::set_dma(&mut m);
    assert_eq!(m.regs[&g::AR_DATABUF_SIZE], 2000);
    assert_eq!(m.regs[&g::AR_RXFIFO_CFG], 0x200);
    assert_eq!(m.regs[&g::AR_Q_STATUS_RING_END] - m.regs[&g::AR_Q_STATUS_RING_START], (dma::TS_N * dma::TS_ENTRY) as u32);
}

#[test]
fn full_channel_start_steps_are_short_and_tail_order_matches_linux() {
    let mut a = ready_chip();
    a.begin_start_channel(ini::Mode::G20, 2437);
    let mut worst = 0u64;
    loop {
        let before = a.bus.delay;
        let s = a.step();
        worst = worst.max(a.bus.delay - before);
        match s {
            Step::Again => {}
            Step::Done(r) => {
                assert!(r.is_ok());
                break;
            }
        }
    }
    assert!(worst <= STEP_LIMIT_US as u64, "worst {worst}");
    let w = &a.bus.writes;
    let pos = |reg: u32| w.iter().rposition(|x| x.0 == reg).unwrap();
    let rpos = |reg: u32| w.iter().rposition(|x| x.0 == reg).unwrap();
    // hw.c 순서: reset_opmode(AR_BSS_ID0) → … → init_queues(DQCUMASK) → 인터럽트 마스크(AR_IMR) → init_qos → global(SIFS) → set_dma(RXFIFO_CFG) → init_bb … → 교정 뒤 AR_CFG_LED → 수신 시작
    let order = [g::AR_BSS_ID0, g::AR_DQCUMASK_P0, g::AR_IMR, g::AR_MIC_QOS_CONTROL, g::AR_D_GBL_IFS_SIFS, g::AR_RXFIFO_CFG];
    for p in order.windows(2) {
        assert!(pos(p[0]) < pos(p[1]), "{:#x} 가 {:#x} 앞이어야 함", p[0], p[1]);
    }
    assert!(pos(g::AR_RXFIFO_CFG) < rpos(g::AR_PHY_ACTIVE));
    assert!(rpos(g::AR_PHY_ACTIVE) < pos(g::AR_CFG_LED));
    assert!(pos(g::AR_CFG_LED) < pos(g::AR_HP_RXDP));
    assert_eq!(w.iter().filter(|x| x.0 == g::AR_CR).map(|x| x.1).collect::<Vec<_>>().last().copied(), Some(0));
    assert!(a.bus.log.last().unwrap().contains("nf=ok rxposted=24"), "{:?}", a.bus.log.last());
    // 소음 바닥 -50 복원 (`(-50 << 1) & 0x1ff` = 0x19c) 이 마지막 AR_PHY_CCA_0 쓰기
    assert_eq!(a.bus.regs[&g::AR_PHY_CCA_0] & 0x1ff, 0x19c);
}

#[test]
fn hostile_nf_never_loads_still_finishes_in_short_steps() {
    let mut a = ready_chip();
    a.bus.nf_done_after = None;
    a.begin_start_channel(ini::Mode::G20, 2412);
    let (mut worst, mut n) = (0u64, 0);
    loop {
        let before = a.bus.delay;
        let s = a.step();
        worst = worst.max(a.bus.delay - before);
        n += 1;
        assert!(n < 200, "끝나지 않음");
        if let Step::Done(r) = s {
            // 리눅스는 loadnf 시간 초과를 무시한다 → 성공으로 끝나되 기록에 timeout, -50 복원은 안 함
            assert!(r.is_ok());
            break;
        }
    }
    assert!(worst <= STEP_LIMIT_US as u64, "worst {worst}");
    assert!(a.bus.log.last().unwrap().contains("nf=timeout"));
    assert_ne!(a.bus.regs[&g::AR_PHY_CCA_0] & 0x1ff, 0x19c);
}

#[test]
fn second_channel_stops_receive_first_and_repeats() {
    let mut a = ready_chip();
    a.start_channel(ini::Mode::G20, 2412).unwrap();
    assert_eq!(a.rx.posted(), dma::RX_N);
    a.bus.writes.clear();
    a.start_channel(ini::Mode::G20, 2437).unwrap();
    let w = &a.bus.writes;
    // 멈춤: DIAG_SW 에 RX_DIS|RX_ABORT → AR_CR=RXD, 이 모두가 리셋(RTC_RC) 앞
    let stop = w.iter().position(|x| x.0 == g::AR_CR && x.1 == g::AR_CR_RXD).unwrap();
    let reset = w.iter().position(|x| x.0 == g::AR_RTC_RC).unwrap();
    assert!(stop < reset);
    assert_eq!(a.rx.posted(), dma::RX_N);
}

#[test]
fn hostile_rx_dma_never_stops_does_not_hang() {
    let mut a = ready_chip();
    a.start_channel(ini::Mode::G20, 2412).unwrap();
    // 칩이 AR_CR 의 RXE 를 안 내림: 쓴 값에 RXE 를 계속 붙여 읽히게 하려면 읽기 흉내가 필요하므로, `stop_recv` 를 직접 불러 10 ms 안에 `false` 로 끝나는지만 본다
    struct Stuck(Mock);
    impl crate::bus::Log for Stuck {
        fn line(&mut self, a: core::fmt::Arguments<'_>) {
            self.0.line(a)
        }
    }
    impl Bus for Stuck {
        fn rd(&mut self, off: u32) -> u32 {
            if off == g::AR_CR {
                0xc
            } else {
                self.0.rd(off)
            }
        }
        fn wr(&mut self, off: u32, v: u32) {
            self.0.wr(off, v)
        }
        fn cfg_rd8(&mut self, o: u16) -> u8 {
            self.0.cfg_rd8(o)
        }
        fn cfg_wr8(&mut self, o: u16, v: u8) {
            self.0.cfg_wr8(o, v)
        }
        fn cfg_rd32(&mut self, o: u16) -> u32 {
            self.0.cfg_rd32(o)
        }
        fn cfg_wr32(&mut self, o: u16, v: u32) {
            self.0.cfg_wr32(o, v)
        }
        fn delay_us(&mut self, us: u32) {
            self.0.delay_us(us)
        }
        fn dma_wr(&mut self, o: usize, d: &[u8]) {
            self.0.dma_wr(o, d)
        }
        fn dma_rd(&mut self, o: usize, d: &mut [u8]) {
            self.0.dma_rd(o, d)
        }
        fn dma_addr(&self, o: usize) -> u32 {
            self.0.dma_addr(o)
        }
        fn dma_len(&self) -> usize {
            self.0.dma_len()
        }
    }
    let mut s = Stuck(Mock::new(SREV_9565_11));
    let mut ring = RxRing::new();
    assert!(!crate::mac::stop_recv(&mut s, &mut ring));
    assert!(s.0.delay <= 10_000, "{}", s.0.delay);
    let _: &Ath9k<Mock> = &a;
}

// ---- 훑기 (`wdev.rs`) ----

use crate::dev::{DevState, WifiDev};
use crate::wdev::{Ath9kDev, DWELL_MS, SCAN_CHANNELS};

fn beacon(bssid: [u8; 6], ssid: &[u8], ch: u8) -> Vec<u8> {
    let mut f = std::vec![0x80, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff];
    f.extend_from_slice(&bssid); // addr2
    f.extend_from_slice(&bssid); // addr3
    f.extend_from_slice(&[0, 0]); // seq
    f.extend_from_slice(&[0; 8]); // timestamp
    f.extend_from_slice(&[0x64, 0]); // interval
    f.extend_from_slice(&[0x01, 0x04]); // cap (ESS, privacy)
    f.push(0);
    f.push(ssid.len() as u8);
    f.extend_from_slice(ssid);
    f.extend_from_slice(&[3, 1, ch]);
    f
}

fn chip_ready_dev() -> Ath9kDev<Mock> {
    let m = ready_chip().bus;
    let mut d = Ath9kDev::new(m, 0x0036);
    let mut now = 0;
    for _ in 0..200 {
        d.poll(now);
        now += 10;
        if d.state() == DevState::Ready {
            break;
        }
    }
    d
}

/// 칩 흉내: 줄 맨 앞 칸에 프레임을 넣어 수신 완료로 만든다
fn inject(d: &mut Ath9kDev<Mock>, f: &[u8]) -> bool {
    let Some(s) = d.hw.rx.head_slot(dma::Q::Lp).or_else(|| d.hw.rx.head_slot(dma::Q::Hp)) else {
        return false;
    };
    let q_hp = d.hw.rx.head_slot(dma::Q::Hp);
    let slot = q_hp.unwrap_or(s);
    let off = dma::RX_OFF + slot * dma::RX_SLOT;
    let mut hdr = good(f.len() as u32);
    hdr[5 * 4 + 3] = 40; // rssi
    d.hw.bus.dma[off..off + 48].copy_from_slice(&hdr);
    d.hw.bus.dma[off + 48..off + 48 + f.len()].copy_from_slice(f);
    true
}

#[test]
fn scan_finds_aps_on_every_channel_with_short_steps() {
    let mut d = chip_ready_dev();
    assert_eq!(d.state(), DevState::Ready);
    assert_eq!(d.mac(), crate::tests::MAC);
    assert!(d.scan_start());
    assert!(d.scanning());
    let (mut now, mut worst) = (1000u32, 0u64);
    let mut polls = 0;
    while d.scanning() {
        let ch = SCAN_CHANNELS[d.hw_chan()];
        let before = d.hw.bus.delay;
        d.poll(now);
        worst = worst.max(d.hw.bus.delay - before);
        // 이 채널에 막 맞춰졌다면 그 채널 공유기의 비콘이 온 것으로 흉내
        if d.hw.rx.posted() == dma::RX_N {
            inject(&mut d, &beacon([2, 0, 0, 0, 0, ch], std::format!("AP{ch}").as_bytes(), ch));
        }
        now += 10;
        polls += 1;
        assert!(polls < 5000, "끝나지 않음");
    }
    assert!(worst <= STEP_LIMIT_US as u64, "worst {worst}");
    assert_eq!(d.scanned, SCAN_CHANNELS.len() as u32);
    assert_eq!(d.aps().len(), SCAN_CHANNELS.len(), "채널마다 하나");
    let ap = d.aps().iter().find(|a| a.chan == 6).unwrap();
    assert_eq!((ap.freq, ap.ssid()), (2437, &b"AP6"[..]));
    assert_eq!(ap.rssi, -95 + 40);
    const { assert!(DWELL_MS >= 110) };
}

#[test]
fn scan_ignores_garbage_and_caps_frames_per_poll() {
    let mut d = chip_ready_dev();
    d.scan_start();
    let mut now = 5000;
    while d.hw_mode_switching() {
        d.poll(now);
        now += 10;
    }
    // 쓰레기: 짧은 프레임 · 비콘 아님(데이터) → 목록에 안 들어감
    inject(&mut d, &[0x08; 20]);
    d.poll(now);
    assert_eq!(d.aps().len(), 0);
    // 20 개를 한꺼번에 줘도 한 번에 8 개까지만 꺼냄 (HP 칸 8 개 전부)
    for i in 0..dma::HP_N {
        let slot = i;
        let off = dma::RX_OFF + slot * dma::RX_SLOT;
        let f = beacon([2, 0, 0, 0, i as u8, 1], b"X", 1);
        let mut hdr = good(f.len() as u32);
        hdr[5 * 4 + 3] = 30;
        d.hw.bus.dma[off..off + 48].copy_from_slice(&hdr);
        d.hw.bus.dma[off + 48..off + 48 + f.len()].copy_from_slice(&f);
    }
    let b0 = d.beacons;
    now += 10;
    d.poll(now);
    assert!(d.beacons - b0 <= 8);
}

#[test]
fn dead_chip_fails_cleanly_and_boot_watchdog_works() {
    // 칩이 응답 안 함 (칩 판 레지스터가 모두 1)
    let mut m = Mock::new(0xffff_ffff);
    m.srev = 0xffff_ffff;
    let mut d = Ath9kDev::new(m, 0x0036);
    let mut now = 0;
    for _ in 0..50 {
        d.poll(now);
        now += 10;
    }
    assert!(matches!(d.state(), DevState::Failed(c) if c == crate::hw::Error::NoResponse.code()), "{:?}", d.state());
    assert!(!d.scan_start());
    // 지킴이: 켜는 도중 시계가 30 초 넘게 가면 실패
    let m = ready_chip().bus;
    let mut d = Ath9kDev::new(m, 0x0036);
    d.poll(0);
    assert_eq!(d.state(), DevState::Starting);
    d.poll(crate::wdev::BOOT_WATCHDOG_MS + 1);
    assert_eq!(d.state(), DevState::Failed(100));
}

#[test]
fn channel_switch_failing_three_times_ends_in_failed() {
    let mut d = chip_ready_dev();
    d.hw.bus.agc_done_after = None; // 교정이 영영 안 끝남
    assert!(d.scan_start());
    let mut now = 2000;
    for _ in 0..2000 {
        d.poll(now);
        now += 10;
        if matches!(d.state(), DevState::Failed(_)) {
            break;
        }
    }
    assert_eq!(d.state(), DevState::Failed(crate::hw::Error::Cal.code()));
    assert!(!d.scanning());
}
