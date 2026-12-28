// made in Kim.T.W. 수정일 : 2026-12-19
//! 송신(TX) — AR9003 EDMA: 설명자 만들기(`ar9003_set_txdesc`), 줄에 올리기(`ath_tx_txqaddbuf` 의 EDMA 갈래), 완료 읽기(`ar9003_hw_proc_txdesc`), 속도 코드와 방송 시간(`ath9k_hw_computetxtime`).
//! Copyright (c) 2008-2011 Atheros Communications Inc. 등 — ISC 허가 (Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies).
//!
//! 이 블록의 송신: 큐 0(BE) 하나, 프레임 하나 = 설명자 하나(`is_first = is_last`), 속도 시리즈 한 개, 합치기(A-MPDU)·RTS/CTS·TPC 없음.
//! **EDMA 에서는 `ath9k_hw_txstart`(`AR_Q_TXE`)를 부르지 않는다** — `ath_tx_txqaddbuf` 가 `!edma` 일 때만 부른다. `AR_QTXDP(q)` 에 설명자 주소를 쓰는 것이 곧 큐 넣기다.

use crate::bus::Bus;
use crate::dma::{ms, TS_ENTRY, TS_N, TS_OFF, TXB_N, TXB_OFF, TXB_SLOT, TXD_N, TXD_OFF, TXD_SIZE};
use crate::regdefs::*;

/// `ath9k_legacy_rates` 의 하드웨어 속도 코드 (`common-init.c`) — 이름은 Mbps
pub const RATE_1M: u8 = 0x1b;
pub const RATE_6M: u8 = 0x0b;
pub const RATE_24M: u8 = 0x09;

/// 속도 코드 → kbps (`rate->bitrate * 100`). 모르는 코드는 0 (→ 방송 시간 0)
pub fn kbps(code: u8) -> u32 {
    match code {
        0x1b => 1000,
        0x1a => 2000,
        0x19 => 5500,
        0x18 => 11000,
        0x0b => 6000,
        0x0f => 9000,
        0x0a => 12000,
        0x0e => 18000,
        0x09 => 24000,
        0x0d => 36000,
        0x08 => 48000,
        0x0c => 54000,
        _ => 0,
    }
}

/// 11b(CCK) 속도인가 (`IS_CCK_RATE`: 코드 0x18..0x1b)
pub fn is_cck(code: u8) -> bool {
    (0x18..=0x1b).contains(&code)
}

/// `ath9k_hw_computetxtime` (보통 속도 · 긴 프리앰블 · 서문 없음). `frame_len` 은 FCS·MIC 까지 센 길이.
pub fn compute_txtime(code: u8, frame_len: u32, short_preamble: bool) -> u32 {
    let k = kbps(code);
    if k == 0 {
        return 0;
    }
    if is_cck(code) {
        let mut phy = CCK_PREAMBLE_BITS + CCK_PLCP_BITS;
        if short_preamble {
            phy >>= 1;
        }
        let bits = frame_len << 3;
        CCK_SIFS_TIME + phy + (bits * 1000) / k
    } else {
        let per_sym = (k * OFDM_SYMBOL_TIME) / 1000;
        let bits = OFDM_PLCP_BITS + (frame_len << 3);
        let syms = bits.div_ceil(per_sym);
        OFDM_SIFS_TIME + OFDM_PREAMBLE_TIME + syms * OFDM_SYMBOL_TIME
    }
}

/// 암호 종류 (`ATH9K_KEY_TYPE_*`)
pub const KEYTYPE_CLEAR: u32 = 0;
pub const KEYTYPE_AES: u32 = 2;
/// 설명자에서 "키 없음" (`ATH9K_TXKEYIX_INVALID`)
pub const NO_KEY: u8 = 0xff;
/// `MAX_RATE_POWER` (TPC 꺼짐)
const MAX_RATE_POWER: u32 = 63;

/// 한 프레임을 보내는 값 (`struct ath_tx_info` 중 쓰는 것)
#[derive(Clone, Copy, Debug)]
pub struct TxInfo {
    pub qcu: u32,
    /// 설명자 `AR_FrameLen`: 머리 + 자료 + (CCMP 머리) + FCS 4 + MIC 8(암호면)
    pub pkt_len: u32,
    /// 칩이 읽어 갈 길이 (FCS·MIC 제외; CCMP 머리 포함)
    pub buf_len: u32,
    pub buf_addr: u32,
    pub keyix: u8,
    pub keytype: u32,
    pub rate: u8,
    pub tries: u32,
    pub no_ack: bool,
    pub clr_dmask: bool,
}

fn sm(v: u32, mask: u32) -> u32 {
    (v << mask.trailing_zeros()) & mask
}

/// `ar9003_set_txdesc` (한 프레임 = 첫 설명자이자 마지막). 단어 번호 = 구조체 칸 번호(`ctlN` = 단어 N).
pub fn build_desc(i: &TxInfo) -> [u32; TXD_SIZE / 4] {
    let mut w = [0u32; TXD_SIZE / 4];
    let desc_len = 0x18u32; // AR9462·AR9565
    let val = (ATHEROS_VENDOR_ID << AR_DescId_S) | (1 << AR_TxRxDesc_S) | (1 << AR_CtrlStat_S) | (i.qcu << AR_TxQcuNum_S) | desc_len;
    let mut sum = val;
    w[0] = val;
    sum = sum.wrapping_add(0); // link
    w[1] = 0;
    sum = sum.wrapping_add(i.buf_addr);
    w[2] = i.buf_addr; // data0
    // data1..3 = 0
    let l0 = (i.buf_len << AR_BufLen_S) & AR_BufLen;
    sum = sum.wrapping_add(l0);
    w[3] = l0; // ctl3
    w[10] = ((sum & 0xffff).wrapping_add(sum >> 16)) & 0xffff; // ctl10 (검사합)
    // 속도 시리즈 0 만
    w[13] = sm(i.tries, AR_XmitDataTries0) | AR_DurUpdateEna | sm(0, AR_BurstDur);
    w[14] = sm(u32::from(i.rate), AR_XmitRate0);
    let keyed = i.keyix != NO_KEY;
    w[11] = (i.pkt_len & AR_FrameLen)
        | sm(MAX_RATE_POWER, AR_XmitPower0)
        | if keyed { AR_DestIdxValid } else { 0 }
        | if i.clr_dmask { AR_ClrDestMask } else { 0 };
    w[12] = (if keyed { sm(u32::from(i.keyix), AR_DestIdx) } else { 0 }) | sm(0, AR_FrameType) | if i.no_ack { AR_NoAck } else { 0 };
    w[17] = sm(i.keytype, AR_EncrType);
    w[15] = sm(compute_txtime(i.rate, i.pkt_len, false), AR_PacketDur0) | sm(0, AR_PacketDur1);
    w[16] = 0;
    w[18] = sm(1, AR_ChainSel0) | sm(0, AR_RTSCTSRate);
    w[19] = AR_Not_Sounding;
    w[20] = sm(MAX_RATE_POWER, AR_XmitPower1);
    w[21] = sm(MAX_RATE_POWER, AR_XmitPower2);
    w[22] = sm(MAX_RATE_POWER, AR_XmitPower3);
    w
}

/// 완료 상태 (`ath_tx_status` 중 쓰는 것)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TxDone {
    pub ok: bool,
    pub qid: u32,
    pub desc_id: u32,
    /// `ATH9K_TXERR_*` 에 해당하는 상태 비트 (XRETRY·FILT·FIFO·TIMER)
    pub excessive_retries: bool,
    pub filtered: bool,
    pub fifo_underrun: bool,
    pub timer_expired: bool,
    pub short_retry: u32,
    pub long_retry: u32,
}

/// 송신 상태 읽기 결과
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Poll {
    /// 끝난 것이 없다 (`-EINPROGRESS`)
    None,
    /// 상태 칸의 표지가 틀림 (`-EIO`) — 칸은 지우고 넘어감
    Bad,
    Done(TxDone),
}

fn le(b: &[u8; TS_ENTRY], i: usize) -> u32 {
    u32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]])
}

/// 송신 줄: 칸 8 개(설명자 + 자료 칸) · 먼저 넣은 것부터 끝난다(EDMA 는 순서대로)
pub struct TxRing {
    busy: u8,
    /// 보낸 순서의 칸 번호
    fifo: [u8; TXD_N],
    head: u8,
    len: u8,
    ts_tail: usize,
    pub bad_status: u32,
    /// 실패(상태 오류)로 끝난 프레임 수
    pub failed: u32,
    pub sent: u32,
}

impl Default for TxRing {
    fn default() -> Self {
        Self::new()
    }
}

impl TxRing {
    pub const fn new() -> Self {
        const _: () = assert!(TXD_N == TXB_N && TXD_N <= 8);
        Self { busy: 0, fifo: [0; TXD_N], head: 0, len: 0, ts_tail: 0, bad_status: 0, failed: 0, sent: 0 }
    }
    pub fn in_flight(&self) -> usize {
        self.len as usize
    }
    pub fn full(&self) -> bool {
        self.len as usize >= TXD_N
    }
    /// 프레임 한 개를 올린다. 자료 칸에 복사 → 설명자 쓰기 → `AR_QTXDP(q)` 에 주소. 칸이 없거나 너무 크면 `false`.
    /// `frame` = 머리부터(FCS 제외, 암호면 CCMP 머리 포함), `payload_icv` = 칩이 덧붙이는 MIC 길이(CCMP 8, 아니면 0).
    #[allow(clippy::too_many_arguments)] // 설명자 한 개를 만드는 값이 이만큼 (리눅스 `ath_tx_info` 의 칸들)
    pub fn submit<B: Bus>(&mut self, bus: &mut B, frame: &[u8], rate: u8, tries: u32, keyix: u8, keytype: u32, icv: u32, no_ack: bool) -> bool {
        if self.full() || frame.len() > TXB_SLOT {
            return false;
        }
        let slot = (0..TXD_N as u8).find(|s| self.busy & (1 << s) == 0).unwrap_or(0);
        let boff = TXB_OFF + slot as usize * TXB_SLOT;
        let doff = TXD_OFF + slot as usize * TXD_SIZE;
        bus.dma_wr(boff, frame);
        let info = TxInfo {
            qcu: crate::mac::QBE,
            pkt_len: frame.len() as u32 + 4 + icv,
            buf_len: frame.len() as u32,
            buf_addr: bus.dma_addr(boff),
            keyix,
            keytype,
            rate,
            tries,
            no_ack,
            clr_dmask: true,
        };
        let w = build_desc(&info);
        let mut bytes = [0u8; TXD_SIZE];
        for (k, v) in w.iter().enumerate() {
            bytes[k * 4..k * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        bus.dma_wr(doff, &bytes);
        let daddr = bus.dma_addr(doff);
        // EDMA: `ath9k_hw_puttxbuf` 만 (txstart 없음)
        bus.wr(AR_Q0_TXDP + 4 * crate::mac::QBE, daddr);
        self.busy |= 1 << slot;
        let t = (self.head as usize + self.len as usize) % TXD_N;
        self.fifo[t] = slot;
        self.len += 1;
        self.sent += 1;
        true
    }
    /// `ar9003_hw_proc_txdesc` 한 번 + 가장 오래된 칸 반납
    pub fn poll<B: Bus>(&mut self, bus: &mut B) -> Poll {
        let off = TS_OFF + self.ts_tail * TS_ENTRY;
        let mut e = [0u8; TS_ENTRY];
        bus.dma_rd(off, &mut e);
        let s8 = le(&e, 8);
        if s8 & AR_TxDone == 0 {
            return Poll::None;
        }
        self.ts_tail = (self.ts_tail + 1) % TS_N;
        let ds = le(&e, 0);
        // 칸을 지운다 (`memset(ads, 0, ...)`)
        bus.dma_wr(off, &[0u8; TS_ENTRY]);
        if ms(ds, AR_DescId) != ATHEROS_VENDOR_ID || ms(ds, AR_TxRxDesc) != 1 {
            self.bad_status += 1;
            return Poll::Bad;
        }
        let s3 = le(&e, 3);
        let d = TxDone {
            ok: false,
            qid: ms(ds, AR_TxQcuNum),
            desc_id: ms(le(&e, 1), AR_TxDescId),
            excessive_retries: s3 & AR_ExcessiveRetries != 0,
            filtered: s3 & AR_Filtered != 0,
            fifo_underrun: s3 & AR_FIFOUnderrun != 0,
            timer_expired: s3 & AR_TxTimerExpired != 0,
            short_retry: ms(s3, AR_RTSFailCnt),
            long_retry: ms(s3, AR_DataFailCnt),
        };
        let bad = d.excessive_retries || d.filtered || d.fifo_underrun || d.timer_expired || s8 & AR_TxOpExceeded != 0;
        // 가장 오래된 올린 칸을 돌려준다 (`ath_tx_edma_tasklet`: 줄 맨 앞)
        if self.len > 0 {
            let s = self.fifo[self.head as usize];
            self.head = ((self.head as usize + 1) % TXD_N) as u8;
            self.len -= 1;
            self.busy &= !(1 << s);
        }
        if bad {
            self.failed += 1;
        }
        Poll::Done(TxDone { ok: !bad, ..d })
    }
}
