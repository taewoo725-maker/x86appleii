// made in Kim.T.W. 수정일 : 2026-12-19
//! 송신·키·접속 시험 (가짜 칩 + 흉내 공유기). 기대 값: 설명자는 헤더 글에서 따로 읽는 `tools/ath9k_txdesc_ref.py` 의 출력, 키 캐시는 `ath/key.c` 를 손으로 계산.
//! **가짜 칩이 실제보다 너그러운 점**은 설계 문서 15 장에 적었다.

use std::vec::Vec;

use crate::dev::{AssocState, DevState, KeyInfo, WifiDev};
use crate::dma::{self, TS_ENTRY};
use crate::regdefs as g;
use crate::tests::{ready_chip, Mock, MAC, SREV_9565_11};
use crate::tx::{self, Poll, TxRing};
use crate::wdev::*;

const AUTH_1M: [u32; 32] = [0x168cc018, 0x00000000, 0x1000c800, 0x001e0000, 0, 0, 0, 0, 0, 0, 0x0000aec3, 0x013f0022, 0, 0x00048000, 0x0000001b, 0x000001da, 0, 0, 0x00000004, 0x20000000, 0x3f000000, 0x3f000000, 0x3f000000, 0, 0, 0, 0, 0, 0, 0, 0, 0];
const DATA_CCMP_6M: [u32; 32] = [0x168cc018, 0, 0x1000d000, 0x00640000, 0, 0, 0, 0, 0, 0, 0x0000b709, 0x413f0070, 0x00008000, 0x00048000, 0x0000000b, 0x000000c0, 0, 0x08000000, 0x00000004, 0x20000000, 0x3f000000, 0x3f000000, 0x3f000000, 0, 0, 0, 0, 0, 0, 0, 0, 0];

fn desc_words(m: &Mock, slot: usize) -> [u32; 32] {
    let off = dma::TXD_OFF + slot * dma::TXD_SIZE;
    let mut w = [0u32; 32];
    for (i, v) in w.iter_mut().enumerate() {
        *v = u32::from_le_bytes(m.dma[off + i * 4..off + i * 4 + 4].try_into().unwrap());
    }
    w
}

#[test]
fn tx_descriptor_equals_independent_reference() {
    let mut m = Mock::new(SREV_9565_11);
    let mut r = TxRing::new();
    assert!(r.submit(&mut m, &[0xb0; 30], tx::RATE_1M, 4, tx::NO_KEY, tx::KEYTYPE_CLEAR, 0, false));
    assert!(r.submit(&mut m, &[0x08; 100], tx::RATE_6M, 4, 4, tx::KEYTYPE_AES, 8, false));
    assert_eq!(desc_words(&m, 0), AUTH_1M);
    assert_eq!(desc_words(&m, 1), DATA_CCMP_6M);
}

#[test]
fn tx_edma_writes_txdp_never_txe_and_fifo_has_depth_8() {
    let mut m = Mock::new(SREV_9565_11);
    let mut r = TxRing::new();
    for i in 0..8 {
        assert!(r.submit(&mut m, &[i; 40], tx::RATE_6M, 4, tx::NO_KEY, 0, 0, false));
    }
    assert!(!r.submit(&mut m, &[9; 40], tx::RATE_6M, 4, tx::NO_KEY, 0, 0, false), "9 번째는 거절");
    assert!(!m.writes.iter().any(|w| w.0 == g::AR_Q_TXE), "EDMA 는 txstart 를 안 부름");
    let dp: Vec<u32> = m.writes.iter().filter(|w| w.0 == g::AR_Q0_TXDP).map(|w| w.1).collect();
    assert_eq!(dp.len(), 8);
    assert_eq!(dp[1] - dp[0], dma::TXD_SIZE as u32);
    assert!(!r.submit(&mut m, &[0; dma::TXB_SLOT + 1], tx::RATE_6M, 4, tx::NO_KEY, 0, 0, false));
}

fn put_ts(m: &mut Mock, idx: usize, ds_info: u32, s3: u32, s8: u32) {
    let mut e = [0u8; TS_ENTRY];
    e[0..4].copy_from_slice(&ds_info.to_le_bytes());
    e[12..16].copy_from_slice(&s3.to_le_bytes());
    e[32..36].copy_from_slice(&s8.to_le_bytes());
    let off = dma::TS_OFF + idx * TS_ENTRY;
    m.dma[off..off + TS_ENTRY].copy_from_slice(&e);
}

const TS_OK: u32 = (0x168c << 16) | 0x8000; // DescId · TxRxDesc

#[test]
fn tx_status_hostile_cases() {
    let mut m = Mock::new(SREV_9565_11);
    let mut r = TxRing::new();
    r.submit(&mut m, &[1; 30], tx::RATE_6M, 4, tx::NO_KEY, 0, 0, false);
    r.submit(&mut m, &[2; 30], tx::RATE_6M, 4, tx::NO_KEY, 0, 0, false);
    r.submit(&mut m, &[3; 30], tx::RATE_6M, 4, tx::NO_KEY, 0, 0, false);
    // 아직 안 끝남 → None 을 몇 번을 물어도 줄은 그대로
    for _ in 0..50 {
        assert_eq!(r.poll(&mut m), Poll::None);
    }
    assert_eq!(r.in_flight(), 3);
    // 성공 한 개 (AR_TxDone = status8 bit 0)
    put_ts(&mut m, 0, TS_OK, 0, 1);
    assert!(matches!(r.poll(&mut m), Poll::Done(d) if d.ok));
    assert_eq!(r.in_flight(), 2);
    // 같은 칸을 칩이 다시 완료로 쓰지 않는 한 두 번 읽히지 않음 (칸을 지움)
    assert_eq!(r.poll(&mut m), Poll::None);
    // 표지가 틀린 상태 → Bad (칸은 소비, 줄 칸 수는 그대로: 어느 프레임인지 알 수 없다)
    put_ts(&mut m, 1, 0x1234_0000, 0, 1);
    assert_eq!(r.poll(&mut m), Poll::Bad);
    assert_eq!(r.bad_status, 1);
    // 재시도 초과 → 실패로 끝남 (칸은 반납)
    put_ts(&mut m, 2, TS_OK, g::AR_ExcessiveRetries, 1);
    assert!(matches!(r.poll(&mut m), Poll::Done(d) if !d.ok && d.excessive_retries));
    assert_eq!(r.failed, 1);
    assert_eq!(r.in_flight(), 1);
}

#[test]
fn keycache_golden_values_and_order() {
    let mut m = Mock::new(SREV_9565_11);
    let key: [u8; 16] = core::array::from_fn(|i| i as u8);
    let mac = [0x00, 0x11, 0x22, 0x33, 0x44, 0x55];
    assert!(crate::keys::set_ccmp(&mut m, 4, &key, Some(&mac)));
    let base = 0x8800 + 4 * 32; // ath_reg.h: AR_KEYTABLE_0 + 32 * n
    let want = [
        (base, 0x0302_0100),
        (base + 4, 0x0504),
        (base + 8, 0x0908_0706),
        (base + 12, 0x0b0a),
        (base + 16, 0x0f0e_0d0c),
        (base + 20, 6),                   // AR_KEYTABLE_TYPE_CCM
        (base + 24, 0x1991_0880),         // MAC 아래 32 비트를 한 칸 오른쪽으로
        (base + 28, 0x2aa2 | 0x8000),     // 위 16 비트 >> 1, UNICAST(VALID)
    ];
    assert_eq!(m.writes, want);
    // 방송 주소면 VALID 비트가 없다 / 주소 없음이면 0 과 VALID
    let mut m = Mock::new(SREV_9565_11);
    crate::keys::keysetmac(&mut m, 1, Some(&[0xff; 6]));
    assert_eq!(m.writes[1].1 & 0x8000, 0);
    let mut m = Mock::new(SREV_9565_11);
    crate::keys::keysetmac(&mut m, 1, None);
    assert_eq!(m.writes, [(0x8800 + 32 + 24, 0), (0x8800 + 32 + 28, 0x8000)]);
    // 칸 번호가 범위 밖이면 거절 (쓰기 없음)
    let mut m = Mock::new(SREV_9565_11);
    assert!(!crate::keys::set_ccmp(&mut m, 128, &key, None) && m.writes.is_empty());
}

#[test]
fn keycache_slot_choice_follows_linux() {
    let mut m = Mock::new(SREV_9565_11);
    let mut map = crate::keys::KeyMap::default();
    let key = [7u8; 16];
    let peer = [2, 0, 0, 0, 0, 1];
    // 첫 쌍 키는 칸 4, 그룹 키는 키 번호 그대로
    assert_eq!(crate::keys::key_config(&mut m, &mut map, true, 0, &key, &peer), Some(4));
    assert_eq!(crate::keys::key_config(&mut m, &mut map, false, 1, &key, &[0xff; 6]), Some(1));
    // 두 번째 쌍 키: 이 칩은 MIC_COMBINED (`misc_mode` 에 AR_PCU_MIC_NEW_LOC_ENA) 라 리눅스 `ath_reserve_key_cache_slot` 의 둘째 갈래 — (4 사용, 68 비어 있음) 이면 68
    assert_eq!(crate::keys::key_config(&mut m, &mut map, true, 0, &key, &peer), Some(68));
    // 가득 차면 None: 쓰기 없이 거절
    for i in 0..128 {
        map.set(i);
    }
    let n = m.writes.len();
    assert_eq!(crate::keys::key_config(&mut m, &mut map, true, 0, &key, &peer), None);
    assert_eq!(m.writes.len(), n);
}

#[test]
fn init_crypto_clears_all_128_entries_with_bounded_mmio() {
    let mut m = Mock::new(SREV_9565_11);
    crate::keys::init_crypto(&mut m);
    assert_eq!(m.writes.len(), 128 * 8);
    assert_eq!(m.regs[&(0x8800 + 127 * 32 + 20)], 7); // TYPE = CLR
}

// ---- 흉내 공유기와 접속 ----

const BSSID: [u8; 6] = [2, 0xaa, 0xbb, 0xcc, 0xdd, 0x01];

struct Ap {
    seen: usize,
    ts: usize,
    pub tx_frames: Vec<(Vec<u8>, [u32; 32])>,
    /// 인증 요청에 답하나 / 결합 요청에 답하나 / 인증 상태 값
    pub answer_auth: bool,
    pub answer_assoc: bool,
    pub auth_status: u16,
    pub assoc_status: u16,
    pub dup_replies: bool,
}

impl Ap {
    fn new() -> Self {
        Self { seen: 0, ts: 0, tx_frames: Vec::new(), answer_auth: true, answer_assoc: true, auth_status: 0, assoc_status: 0, dup_replies: false }
    }
}

fn inject(d: &mut Ath9kDev<Mock>, f: &[u8], keyix: Option<u8>) {
    let slot = d.hw.rx.head_slot(dma::Q::Hp).or_else(|| d.hw.rx.head_slot(dma::Q::Lp)).unwrap();
    let off = dma::RX_OFF + slot * dma::RX_SLOT;
    let mut s11 = 0x1u32 | 0x2;
    if let Some(k) = keyix {
        s11 |= 0x100 | (u32::from(k) << 9);
    }
    let mut hdr = [0u8; 48];
    for (i, v) in [(0usize, 0x168cu32 << 16), (2, f.len() as u32), (5, 40 << 24), (11, s11)] {
        hdr[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    d.hw.bus.dma[off..off + 48].copy_from_slice(&hdr);
    d.hw.bus.dma[off + 48..off + 48 + f.len()].copy_from_slice(f);
}

fn mgmt_reply(sub: u8, body: &[u8]) -> Vec<u8> {
    let mut f = std::vec![sub, 0, 0, 0];
    f.extend_from_slice(&MAC); // addr1 = 우리
    f.extend_from_slice(&BSSID);
    f.extend_from_slice(&BSSID);
    f.extend_from_slice(&[0, 0]);
    f.extend_from_slice(body);
    f
}

impl Ap {
    /// 칩이 보낸 프레임을 읽고(= 설명자를 따라감) 완료를 알리고, 필요하면 답을 넣는다.
    fn run(&mut self, d: &mut Ath9kDev<Mock>) {
        while self.seen < d.hw.bus.writes.len() {
            let (reg, v) = d.hw.bus.writes[self.seen];
            self.seen += 1;
            if reg != g::AR_Q0_TXDP {
                continue;
            }
            let doff = (v - 0x1000_0000) as usize;
            let slot = (doff - dma::TXD_OFF) / dma::TXD_SIZE;
            let w = desc_words(&d.hw.bus, slot);
            let boff = (w[2] - 0x1000_0000) as usize;
            let len = ((w[3] & 0x0fff_0000) >> 16) as usize;
            let f = d.hw.bus.dma[boff..boff + len].to_vec();
            // 완료 알림
            put_ts(&mut d.hw.bus, self.ts % dma::TS_N, TS_OK, 0, 1);
            self.ts += 1;
            let sub = f[0] & 0xfc;
            self.tx_frames.push((f.clone(), w));
            if sub == 0xb0 && self.answer_auth {
                let mut b = std::vec![0, 0, 2, 0];
                b.extend_from_slice(&self.auth_status.to_le_bytes());
                inject(d, &mgmt_reply(0xb0, &b), None);
                if self.dup_replies {
                    // 같은 답을 한 번 더 (칩이 중복을 줄 수 있다는 가정)
                    self.pending_dup(d, &mgmt_reply(0xb0, &b));
                }
            } else if sub == 0x00 && self.answer_assoc {
                let mut b = std::vec![0x01, 0x04];
                b.extend_from_slice(&self.assoc_status.to_le_bytes());
                b.extend_from_slice(&(0xc000u16 | 5).to_le_bytes());
                inject(d, &mgmt_reply(0x10, &b), None);
            }
        }
    }
    fn pending_dup(&mut self, _d: &mut Ath9kDev<Mock>, _f: &[u8]) {}
}

fn ap_info() -> crate::dot11::Ap {
    let mut a = crate::dot11::Ap::EMPTY;
    a.bssid = BSSID;
    a.freq = 2437;
    a.chan = 6;
    a.cap = 0x0411;
    a.ssid[..4].copy_from_slice(b"test");
    a.ssid_len = 4;
    a.sec = crate::dot11::SEC_WPA2;
    a
}

fn ready_dev() -> Ath9kDev<Mock> {
    let m = ready_chip().bus;
    let mut d = Ath9kDev::new(m, 0x0036);
    let mut now = 0;
    for _ in 0..200 {
        d.poll(now);
        now += 10;
    }
    assert_eq!(d.state(), DevState::Ready);
    d
}

/// 접속 끝날 때까지(또는 `ms` 가 다 갈 때까지) 10 ms 걸음으로 돌린다
fn drive(d: &mut Ath9kDev<Mock>, ap: &mut Ap, now: &mut u32, ms: u32) -> u64 {
    let mut worst = 0u64;
    let end = *now + ms;
    while *now < end && d.assoc_state() == AssocState::Working {
        let b = d.hw.bus.delay;
        d.poll(*now);
        worst = worst.max(d.hw.bus.delay - b);
        ap.run(d);
        *now += 10;
    }
    worst
}

fn join(d: &mut Ath9kDev<Mock>, ap: &mut Ap, now: &mut u32) {
    assert!(d.assoc_start(&ap_info(), b"test"));
    assert_eq!(d.assoc_state(), AssocState::Working);
    let w = drive(d, ap, now, 5000);
    assert!(w <= crate::hw::STEP_LIMIT_US as u64, "worst {w}");
}

#[test]
fn join_succeeds_with_auth_then_assoc_and_writes_bssid() {
    let mut d = ready_dev();
    let mut ap = Ap::new();
    let mut now = 10_000;
    join(&mut d, &mut ap, &mut now);
    assert_eq!(d.assoc_state(), AssocState::Done);
    // 보낸 것: 인증(0xb0) → 결합(0x00), 둘 다 평문 · 1 Mbps · 키 없음
    let subs: Vec<u8> = ap.tx_frames.iter().map(|f| f.0[0]).collect();
    assert_eq!(subs, [0xb0, 0x00]);
    for (_, w) in &ap.tx_frames {
        assert_eq!(w[14], 0x1b);
        assert_eq!(w[11] & g::AR_DestIdxValid, 0);
        assert_eq!(w[17], 0);
    }
    // 인증 프레임 몸통 (알고리즘 0 · 순번 1 · 상태 0) 과 주소
    let a = &ap.tx_frames[0].0;
    assert_eq!(&a[24..30], &[0, 0, 1, 0, 0, 0]);
    assert_eq!(&a[4..10], &BSSID);
    assert_eq!(&a[10..16], &MAC);
    // 쪽번호는 0 부터 올라간다 (칩이 `PRESERVE_SEQNUM`)
    assert_eq!(u16::from_le_bytes([a[22], a[23]]) >> 4, 0);
    assert_eq!(u16::from_le_bytes([ap.tx_frames[1].0[22], ap.tx_frames[1].0[23]]) >> 4, 1);
    // 결합 뒤 BSSID/AID 레지스터 (`ath9k_hw_write_associd`): BSS_ID1 = 위 16 비트 | AID << 16
    let last_id1 = d.hw.bus.writes.iter().rev().find(|w| w.0 == g::AR_BSS_ID1).unwrap().1;
    assert_eq!(last_id1, u32::from(u16::from_le_bytes([BSSID[4], BSSID[5]])) | (5 << g::AR_BSS_ID1_AID_S));
}

/// 감사 12/19: 드라이버가 건드리는 가장 높은 레지스터가 "캐시 안 함" 으로 표시한 BAR 앞부분 안인가 (처음엔 64 KiB 였고 0x15f1c·0x16xxx·0x2xxxx 를 놓쳤다).
#[test]
fn bar_window_covers_every_touched_register() {
    let mut d = ready_dev();
    let mut ap = Ap::new();
    let mut now = 10_000;
    join(&mut d, &mut ap, &mut now);
    let hi = d.hw.bus.max_off;
    assert!(hi >= 0x20000, "시험이 높은 레지스터까지 닿지 못함: {hi:#x}");
    assert!(u64::from(hi) + 4 <= crate::abi::BAR_BYTES, "레지스터 {hi:#x} 가 캐시 안 함 창({:#x}) 밖", crate::abi::BAR_BYTES);
}

#[test]
fn join_hostile_ap_cases() {
    // 인증 응답이 영영 없음 → 600 ms × 3 뒤 Failed(1), 그 사이 인증 요청 3 번
    let mut d = ready_dev();
    let mut ap = Ap::new();
    ap.answer_auth = false;
    let mut now = 10_000;
    let t0 = now;
    join(&mut d, &mut ap, &mut now);
    assert_eq!(d.assoc_state(), AssocState::Failed(F_AUTH_TIMEOUT));
    assert_eq!(ap.tx_frames.len(), 3);
    assert!(now - t0 >= 1800 && now - t0 < 2200, "{}", now - t0);
    // 인증은 되고 결합 응답이 없음 → Failed(2), 결합 요청 3 번
    let mut d = ready_dev();
    let mut ap = Ap::new();
    ap.answer_assoc = false;
    let mut now = 10_000;
    join(&mut d, &mut ap, &mut now);
    assert_eq!(d.assoc_state(), AssocState::Failed(F_ASSOC_TIMEOUT));
    assert_eq!(ap.tx_frames.iter().filter(|f| f.0[0] == 0).count(), 3);
    // 인증 거부 (상태 ≠ 0) → 바로 Failed(3), 재시도 없음
    let mut d = ready_dev();
    let mut ap = Ap::new();
    ap.auth_status = 13;
    let mut now = 10_000;
    join(&mut d, &mut ap, &mut now);
    assert_eq!(d.assoc_state(), AssocState::Failed(F_AUTH_REFUSED));
    assert_eq!(ap.tx_frames.len(), 1);
    // 결합 거부 → Failed(4)
    let mut d = ready_dev();
    let mut ap = Ap::new();
    ap.assoc_status = 17;
    let mut now = 10_000;
    join(&mut d, &mut ap, &mut now);
    assert_eq!(d.assoc_state(), AssocState::Failed(F_ASSOC_REFUSED));
}

#[test]
fn join_ignores_wrong_and_late_replies() {
    let mut d = ready_dev();
    let mut ap = Ap::new();
    ap.answer_auth = false;
    let mut now = 10_000;
    assert!(d.assoc_start(&ap_info(), b"test"));
    while !d.hw.rx_running() {
        d.poll(now);
        now += 10;
    }
    drive(&mut d, &mut ap, &mut now, 100);
    // 엉뚱한 순번(1)의 인증 응답 → 무시
    inject(&mut d, &mgmt_reply(0xb0, &[0, 0, 1, 0, 0, 0]), None);
    // 다른 공유기(주소 2)가 보낸 응답 → 무시
    let mut other = mgmt_reply(0xb0, &[0, 0, 2, 0, 0, 0]);
    other[10..16].copy_from_slice(&[9, 9, 9, 9, 9, 9]);
    d.poll(now);
    inject(&mut d, &other, None);
    d.poll(now + 10);
    assert_eq!(d.assoc_state(), AssocState::Working);
    // 결합 응답이 인증 전에 와도 무시
    inject(&mut d, &mgmt_reply(0x10, &[1, 4, 0, 0, 5, 0xc0]), None);
    d.poll(now + 20);
    assert_eq!(d.assoc_state(), AssocState::Working);
    // 시간 초과로 실패한 뒤에 늦은 응답이 와도 상태는 그대로 실패
    let mut t = now + 30;
    drive(&mut d, &mut ap, &mut t, 3000);
    assert_eq!(d.assoc_state(), AssocState::Failed(F_AUTH_TIMEOUT));
    inject(&mut d, &mgmt_reply(0xb0, &[0, 0, 2, 0, 0, 0]), None);
    d.poll(t);
    assert_eq!(d.assoc_state(), AssocState::Failed(F_AUTH_TIMEOUT));
}

#[test]
fn join_channel_switch_failure_is_reported() {
    let mut d = ready_dev();
    d.hw.bus.agc_done_after = None;
    let mut ap = Ap::new();
    let mut now = 10_000;
    assert!(d.assoc_start(&ap_info(), b"test")); // 채널이 달라서 전체 리셋이 필요
    drive(&mut d, &mut ap, &mut now, 5000);
    assert_eq!(d.assoc_state(), AssocState::Failed(F_CHANNEL));
}

fn pairwise() -> KeyInfo {
    KeyInfo { pairwise: true, idx: 0, key: [0x42; 32], len: 16, peer: BSSID, cipher_ccmp: true }
}

fn eth(ethertype: [u8; 2], n: usize) -> Vec<u8> {
    let mut e = std::vec![0x11; 6];
    e.extend_from_slice(&MAC);
    e.extend_from_slice(&ethertype);
    e.extend((0..n).map(|i| i as u8));
    e
}

#[test]
fn data_path_encrypts_after_key_and_eapol_stays_plain() {
    let mut d = ready_dev();
    let mut ap = Ap::new();
    let mut now = 10_000;
    join(&mut d, &mut ap, &mut now);
    ap.tx_frames.clear();
    // 키 설치 전: 모두 평문
    assert!(d.tx_eth(&eth([0x88, 0x8e], 20)));
    assert!(d.tx_eth(&eth([0x08, 0x00], 20)));
    ap.run(&mut d);
    assert!(ap.tx_frames.iter().all(|f| f.1[17] == 0 && f.0[1] & 0x40 == 0));
    // 쌍 키 설치: 칸 4 에 CCM
    assert!(d.install_key(&pairwise()));
    assert_eq!(d.hw.bus.regs[&(0x8800 + 4 * 32 + 20)], 6);
    ap.tx_frames.clear();
    // EAPOL 은 키가 있어도 평문
    assert!(d.tx_eth(&eth([0x88, 0x8e], 20)));
    // 일반 데이터는 CCMP: 머리 24 + CCMP 머리 8 + LLC 8 + 자료 20, 키 번호 4, 종류 AES, 길이에 FCS 4 + MIC 8
    assert!(d.tx_eth(&eth([0x08, 0x00], 20)));
    assert!(d.tx_eth(&eth([0x08, 0x00], 20)));
    ap.run(&mut d);
    let (e, p1, p2) = (&ap.tx_frames[0], &ap.tx_frames[1], &ap.tx_frames[2]);
    assert_eq!(e.1[17], 0);
    assert_eq!(p1.0.len(), 24 + 8 + 8 + 20);
    assert_ne!(p1.0[1] & 0x40, 0, "보호 비트");
    assert_eq!((p1.1[17] & g::AR_EncrType) >> g::AR_EncrType.trailing_zeros(), 2, "AR_EncrType = AES");
    assert_ne!(p1.1[11] & g::AR_DestIdxValid, 0);
    assert_eq!((p1.1[12] & g::AR_DestIdx) >> g::AR_DestIdx.trailing_zeros(), 4);
    assert_eq!(p1.1[11] & g::AR_FrameLen, p1.0.len() as u32 + 4 + 8);
    // CCMP 머리: PN 1, 2 (PN0 = 가장 낮은 바이트), 셋째 바이트 0, 넷째 = 0x20 (키 번호 0)
    assert_eq!(&p1.0[24..32], &[1, 0, 0, 0x20, 0, 0, 0, 0]);
    assert_eq!(&p2.0[24..32], &[2, 0, 0, 0x20, 0, 0, 0, 0]);
    // LLC 는 머리 암호 머리 뒤 그대로
    assert_eq!(&p1.0[32..38], &[0xaa, 0xaa, 3, 0, 0, 0]);
}

/// 흉내 공유기가 보내는 보호된 데이터 (칩이 복호했다고 치고, CCMP 머리와 MIC 는 남아 있음)
fn rx_data(pn: u64, eth_type: [u8; 2], payload: &[u8], protected: bool, pad: bool) -> Vec<u8> {
    let mut f = std::vec![0x08, 0x02 | if protected { 0x40 } else { 0 }, 0, 0];
    f.extend_from_slice(&MAC); // A1
    f.extend_from_slice(&BSSID); // A2
    f.extend_from_slice(&[0x33; 6]); // A3 = 출발지
    f.extend_from_slice(&[0, 0]);
    if protected {
        f.extend_from_slice(&[pn as u8, (pn >> 8) as u8, 0, 0x20, (pn >> 16) as u8, (pn >> 24) as u8, (pn >> 32) as u8, (pn >> 40) as u8]);
    }
    f.extend_from_slice(&[0xaa, 0xaa, 3, 0, 0, 0]);
    f.extend_from_slice(&eth_type);
    f.extend_from_slice(payload);
    if protected {
        f.extend_from_slice(&[0xee; 8]);
    }
    let _ = pad;
    f
}

#[test]
fn rx_decrypted_frames_are_unwrapped_replays_and_plain_data_dropped() {
    let mut d = ready_dev();
    let mut ap = Ap::new();
    let mut now = 10_000;
    join(&mut d, &mut ap, &mut now);
    assert!(d.install_key(&pairwise()));
    d.port_open(true);
    let mut out = [0u8; 2000];
    let pay: Vec<u8> = (0..30).collect();
    // 정상: 이더넷 = 목적지(우리) 출발지(A3) 종류 자료
    inject(&mut d, &rx_data(5, [0x08, 0x00], &pay, true, false), Some(4));
    d.poll(now);
    let n = d.rx_eth(&mut out);
    assert_eq!(n, 14 + 30);
    assert_eq!(&out[..6], &MAC);
    assert_eq!(&out[6..12], &[0x33; 6]);
    assert_eq!(&out[12..14], &[0x08, 0x00]);
    assert_eq!(&out[14..n], &pay[..]);
    // 같은 PN(반복)·더 낮은 PN 은 버림
    for pn in [5u64, 3] {
        inject(&mut d, &rx_data(pn, [0x08, 0x00], &pay, true, false), Some(4));
        d.poll(now + 10);
        assert_eq!(d.rx_eth(&mut out), 0, "pn {pn}");
    }
    assert_eq!(d.rx_replay, 2);
    // 보호됐는데 칩이 복호했다는 표시(키 번호)가 없음 → 버림
    inject(&mut d, &rx_data(9, [0x08, 0x00], &pay, true, false), None);
    d.poll(now + 20);
    assert_eq!(d.rx_eth(&mut out), 0);
    // 접속 뒤 평문 데이터는 EAPOL 만 통과
    inject(&mut d, &rx_data(0, [0x08, 0x00], &pay, false, false), None);
    d.poll(now + 30);
    assert_eq!(d.rx_eth(&mut out), 0);
    inject(&mut d, &rx_data(0, [0x88, 0x8e], &pay, false, false), None);
    d.poll(now + 40);
    assert_eq!(d.rx_eth(&mut out), 14 + 30);
    // 해제 프레임 → 끊김 표시
    assert!(!d.link_lost());
    inject(&mut d, &mgmt_reply(0xc0, &[3, 0]), None);
    d.poll(now + 50);
    assert!(d.link_lost());
}

#[test]
fn rx_queue_backpressure_does_not_lose_or_overflow() {
    let mut d = ready_dev();
    let mut ap = Ap::new();
    let mut now = 10_000;
    join(&mut d, &mut ap, &mut now);
    let pay = [1u8; 10];
    // 5 개를 칩 줄에 넣어 두고 한 번 poll → 받은 데이터 칸(4)이 차면 더 안 꺼낸다
    let s0 = d.hw.rx.head_slot(dma::Q::Hp).unwrap();
    for i in 0..5usize {
        let off = dma::RX_OFF + ((s0 + i) % dma::HP_N) * dma::RX_SLOT;
        let f = rx_data(0, [0x08, 0x00], &pay, false, false);
        let mut hdr = [0u8; 48];
        for (k, v) in [(0usize, 0x168cu32 << 16), (2, f.len() as u32), (5, 40 << 24), (11, 3)] {
            hdr[k * 4..k * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        d.hw.bus.dma[off..off + 48].copy_from_slice(&hdr);
        d.hw.bus.dma[off + 48..off + 48 + f.len()].copy_from_slice(&f);
    }
    d.poll(now);
    d.poll(now + 10);
    let mut out = [0u8; 2000];
    let mut got = 0;
    while d.rx_eth(&mut out) > 0 {
        got += 1;
    }
    assert_eq!(got, 4);
    d.poll(now + 20);
    assert!(d.rx_eth(&mut out) > 0, "비운 뒤 5 번째가 나온다");
}

#[test]
fn disassoc_clears_keys_bssid_and_beacon_loss_is_detected() {
    let mut d = ready_dev();
    let mut ap = Ap::new();
    let mut now = 10_000;
    join(&mut d, &mut ap, &mut now);
    assert!(d.install_key(&pairwise()));
    assert!(d.install_key(&KeyInfo { pairwise: false, idx: 1, key: [9; 32], len: 16, peer: [0xff; 6], cipher_ccmp: true }));
    assert_eq!(d.hw.bus.regs[&(0x8800 + 32 + 20)], 6);
    // 비콘이 8 초 넘게 없으면 끊김
    d.poll(now + BEACON_LOST_MS + 100);
    assert!(d.link_lost());
    d.disassoc();
    assert_eq!(d.hw.bus.regs[&(0x8800 + 4 * 32 + 20)], 7);
    assert_eq!(d.hw.bus.regs[&(0x8800 + 32 + 20)], 7);
    assert_eq!(d.hw.bus.regs[&g::AR_BSS_ID0], 0);
    assert!(!d.link_lost());
    assert!(!d.tx_eth(&eth([0x08, 0x00], 10)));
    // TKIP·16 바이트 아닌 키·번호 4 이상은 거절
    d.assoc_start(&ap_info(), b"test");
    let mut now = now + 10_000;
    drive(&mut d, &mut ap, &mut now, 5000);
    assert!(!d.install_key(&KeyInfo { cipher_ccmp: false, ..pairwise() }));
    assert!(!d.install_key(&KeyInfo { len: 32, ..pairwise() }));
    assert!(!d.install_key(&KeyInfo { pairwise: false, idx: 4, ..pairwise() }));
}

#[test]
fn tx_ring_full_makes_tx_eth_refuse_instead_of_blocking() {
    let mut d = ready_dev();
    let mut ap = Ap::new();
    let mut now = 10_000;
    join(&mut d, &mut ap, &mut now);
    // 칩이 완료를 안 알리는 상태: 8 개까지 받고 9 번째부터 거절
    let mut ok = 0;
    for _ in 0..20 {
        if d.tx_eth(&eth([0x08, 0x00], 10)) {
            ok += 1;
        }
    }
    assert!((6..=8).contains(&ok), "{ok}");
}

#[test]
fn pn_replay_per_tid() {
    // 처음 0 수락 → 같은 0 버림 → 1 수락 → 1 버림 → 건너뛴 번호 수락 → 낮은 번호 버림
    let mut n = [0u64; 17];
    assert!(pn_accept(&mut n[1], 0));
    assert!(!pn_accept(&mut n[1], 0));
    assert!(pn_accept(&mut n[1], 1));
    assert!(!pn_accept(&mut n[1], 1));
    assert!(pn_accept(&mut n[1], 10));
    assert!(!pn_accept(&mut n[1], 9));
    // TID 1 의 기억이 TID 2 에 영향 없음
    assert!(pn_accept(&mut n[2], 0));
    assert!(pn_accept(&mut n[16], 5));
    // 개별·그룹 표는 서로 따로
    let mut g = [[0u64; 17]; 4];
    assert!(pn_accept(&mut g[0][0], 0));
    assert!(!pn_accept(&mut g[0][0], 0));
    assert!(pn_accept(&mut g[1][0], 0));
    // 키를 다시 맺으면 0 으로 되돌아가 PN 0 을 다시 받는다
    g[0] = [0; 17];
    assert!(pn_accept(&mut g[0][0], 0));
    // 48비트 끝
    let mut m = 0u64;
    assert!(pn_accept(&mut m, (1 << 48) - 1));
    assert!(!pn_accept(&mut m, 0));
    assert!(!pn_accept(&mut m, (1 << 48) - 1));
}

#[test]
fn rx_tid_pick() {
    let mut f = [0u8; 40];
    assert_eq!(rx_tid(&f), 16);
    f[0] = 0x88;
    f[24] = 0x03;
    assert_eq!(rx_tid(&f), 3);
    f[1] = 3;
    f[30] = 0x0f;
    assert_eq!(rx_tid(&f), 15);
}
