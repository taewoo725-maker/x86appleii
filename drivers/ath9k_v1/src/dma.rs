// made in Kim.T.W. 수정일 : 2026-12-19
//! DMA 영역 배치와 수신(RX) 줄 — AR9003 EDMA (`ar9003_mac.c` · `recv.c` · `mac.h` · `ar9003_mac.h`).
//! Copyright (c) 2008-2011 Atheros Communications Inc. — ISC 허가 (Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies).
//!
//! **기억 비용** (호스트가 한 번에 잡아 주는 DMA 영역 한 덩이, 4 KiB 칸 17 개 = 69632 바이트 = 68 KiB):
//! 송신 상태 줄 1 KiB(16 칸 × 36 바이트) + 송신 설명자 8 개 × 128 바이트(1 KiB) + 수신 칸 24 개 × 2048 바이트(48 KiB) + 송신 자료 칸 8 개 × 2048 바이트(16 KiB).
//! 리눅스는 수신 칸 512 개·송신 상태 줄 512 칸을 쓰지만(`ATH_RXBUF`, `ATH_TXSTATUS_RING_SIZE`), 이 블록은 STA 한 대·MSX 속도라 줄였다.
//! 줄인 값의 근거: 칩 쪽 수신 줄 깊이는 HP 16·LP 128(`hw.h`)이 *최대*이므로 더 적게 올려도 되고(`ath_rx_edma_buf_link` 가 깊이에서 멈춤),
//! 송신 상태 줄은 걸어 둔 송신 칸 수(8)보다 커야만 넘치지 않는다 (16 > 8).

use crate::bus::Bus;
use crate::regdefs::*;

/// `sizeof(struct ar9003_rxs)` — 수신 칸 맨 앞의 상태 머리
pub const RX_STATUS_LEN: usize = 48;
/// 수신 칸 하나 (상태 머리 + 자료) — `common->rx_bufsize`
pub const RX_SLOT: usize = 2048;
/// 칩에 알리는 자료 크기 (`AR_DATABUF_SIZE` = `rx_bufsize - rx_status_len`)
pub const RX_DATABUF: usize = RX_SLOT - RX_STATUS_LEN;
/// 높은 우선(HP)·낮은 우선(LP) 줄에 올려 둘 칸 수 (칩 최대 16 · 128 보다 작음)
pub const HP_N: usize = 8;
pub const LP_N: usize = 16;
pub const RX_N: usize = HP_N + LP_N;
/// `sizeof(struct ar9003_txs)` = 9 × u32
pub const TS_ENTRY: usize = 36;
pub const TS_N: usize = 16;
pub const TS_OFF: usize = 0;
/// `sizeof(struct ar9003_txc)` = 32 × u32
pub const TXD_SIZE: usize = 128;
pub const TXD_N: usize = 8;
pub const TXD_OFF: usize = 1024;
pub const RX_OFF: usize = 2048;
pub const TXB_SLOT: usize = 2048;
pub const TXB_N: usize = 8;
pub const TXB_OFF: usize = RX_OFF + RX_N * RX_SLOT;
/// 영역 전체 (4 KiB 칸 17 개)
pub const DMA_TOTAL: usize = 17 * 4096;

const _: () = assert!(TS_OFF + TS_N * TS_ENTRY <= TXD_OFF);
const _: () = assert!(TXD_OFF + TXD_N * TXD_SIZE <= RX_OFF);
const _: () = assert!(TXB_OFF + TXB_N * TXB_SLOT <= DMA_TOTAL);
const _: () = assert!(HP_N <= 16 && LP_N <= 128);
const _: () = assert!(RX_SLOT.is_multiple_of(128) && TXB_SLOT.is_multiple_of(128));

/// `MS(v, mask)`
pub fn ms(v: u32, mask: u32) -> u32 {
    (v & mask) >> mask.trailing_zeros()
}

/// 수신 줄 종류 (`enum ath9k_rx_qtype`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Q {
    Hp,
    Lp,
}

/// `struct ath_rx_status` 중 쓰는 것 (`ath9k_hw_process_rxdesc_edma` 가 채우는 값)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RxStatus {
    /// 프레임 길이 (`status2 & AR_DataLen`)
    pub datalen: u32,
    pub tstamp: u32,
    pub rssi: u8,
    pub rate: u8,
    /// 키 번호 (없으면 `0xff` = `ATH9K_RXKEYIX_INVALID`)
    pub keyix: u8,
    pub more: bool,
    pub isaggr: bool,
    /// `ATH9K_RXERR_*` 모음
    pub status: u32,
    pub flags: u32,
    pub phyerr: u32,
}

/// 상태 머리 해석 결과
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parsed {
    /// 아직 칩이 안 채움 (`-EINPROGRESS`)
    InProgress,
    /// 머리가 망가짐 (`-EINVAL`: 표지가 0x168c 가 아님)
    Invalid,
    Ok(RxStatus),
}

fn le(b: &[u8; RX_STATUS_LEN], i: usize) -> u32 {
    u32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]])
}

/// `ath9k_hw_process_rxdesc_edma` 한 번 옮김. 단어 번호: `ds_info`=0, `status1`=1 … `status11`=11
pub fn process_rxdesc(b: &[u8; RX_STATUS_LEN]) -> Parsed {
    let (ds_info, s1, s2, s3, s4, s5, s11) = (le(b, 0), le(b, 1), le(b, 2), le(b, 3), le(b, 4), le(b, 5), le(b, 11));
    if s11 & AR_RxDone == 0 {
        return Parsed::InProgress;
    }
    if ms(ds_info, AR_DescId) != 0x168c {
        return Parsed::Invalid;
    }
    if ds_info & (AR_TxRxDesc | AR_CtrlStat) != 0 {
        return Parsed::InProgress;
    }
    let mut r = RxStatus {
        datalen: s2 & AR_DataLen,
        tstamp: s3,
        rssi: ms(s5, AR_RxRSSICombined) as u8,
        rate: ms(s1, AR_RxRate) as u8,
        keyix: 0xff,
        more: s2 & AR_RxMore != 0,
        isaggr: s11 & AR_RxAggr != 0,
        ..RxStatus::default()
    };
    let _ = s4;
    if s11 & AR_RxKeyIdxValid != 0 {
        r.keyix = ms(s11, AR_KeyIdx) as u8;
    }
    if s11 & AR_PreDelimCRCErr != 0 {
        r.flags |= ATH9K_RX_DELIM_CRC_PRE;
    }
    if s11 & AR_PostDelimCRCErr != 0 {
        r.flags |= ATH9K_RX_DELIM_CRC_POST;
    }
    if s11 & AR_DecryptBusyErr != 0 {
        r.flags |= ATH9K_RX_DECRYPT_BUSY;
    }
    if s11 & AR_RxFrameOK == 0 {
        if s11 & AR_CRCErr != 0 {
            r.status |= ATH9K_RXERR_CRC;
        } else if s11 & AR_DecryptCRCErr != 0 {
            r.status |= ATH9K_RXERR_DECRYPT;
        } else if s11 & AR_MichaelErr != 0 {
            r.status |= ATH9K_RXERR_MIC;
        }
        if s11 & AR_PHYErr != 0 {
            let pe = ms(s11, AR_PHYErrCode);
            if pe == ATH9K_PHYERR_OFDM_RESTART && s11 & AR_PostDelimCRCErr != 0 {
                r.phyerr = 0;
            } else {
                r.status |= ATH9K_RXERR_PHY;
                r.phyerr = pe;
            }
        }
    }
    if s11 & AR_KeyMiss != 0 {
        r.status |= ATH9K_RXERR_KEYMISS;
    }
    Parsed::Ok(r)
}

/// 한 줄에 올려 둔 칸 번호들 (먼저 올린 것이 앞 — `rx_fifo`)
#[derive(Clone, Copy)]
struct Fifo {
    slots: [u8; LP_N],
    head: u8,
    len: u8,
}

impl Fifo {
    const fn new() -> Self {
        Self { slots: [0; LP_N], head: 0, len: 0 }
    }
    fn push(&mut self, s: u8) {
        let i = (self.head as usize + self.len as usize) % LP_N;
        self.slots[i] = s;
        self.len += 1;
    }
    fn peek(&self) -> Option<u8> {
        (self.len > 0).then(|| self.slots[self.head as usize])
    }
    fn pop(&mut self) -> Option<u8> {
        let s = self.peek()?;
        self.head = ((self.head as usize + 1) % LP_N) as u8;
        self.len -= 1;
        Some(s)
    }
}

/// 가져온 결과
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Take {
    /// 줄이 비었거나 칩이 아직 안 채움
    None,
    /// 프레임 하나 (`len` 바이트가 `out` 앞에 복사됨; 오류 있는 프레임도 상태와 함께 알림)
    Frame(RxStatus, usize),
    /// 망가진/잘린 칸을 버렸다
    Dropped,
}

/// 수신 줄 (HP·LP) 과 빈 칸 목록 — `struct ath_rx` 의 `rxbuf` · `rx_edma[]`
pub struct RxRing {
    free: u32,
    hp: Fifo,
    lp: Fifo,
    /// 이어서 오는 칸 하나를 버려야 한다 (`discard_next` = 앞 칸이 `rs_more`)
    discard_next: bool,
    pub dropped: u32,
}

impl Default for RxRing {
    fn default() -> Self {
        Self::new()
    }
}

impl RxRing {
    pub const fn new() -> Self {
        Self { free: (1u32 << RX_N) - 1, hp: Fifo::new(), lp: Fifo::new(), discard_next: false, dropped: 0 }
    }
    pub fn posted(&self) -> usize {
        (self.hp.len + self.lp.len) as usize
    }
    fn fifo(&mut self, q: Q) -> &mut Fifo {
        match q {
            Q::Hp => &mut self.hp,
            Q::Lp => &mut self.lp,
        }
    }
    /// 줄 맨 앞 칸 번호 (시험에서 칩 흉내가 거기에 프레임을 넣는다)
    pub fn head_slot(&self, q: Q) -> Option<usize> {
        match q {
            Q::Hp => self.hp.peek(),
            Q::Lp => self.lp.peek(),
        }
        .map(usize::from)
    }
    /// 칸 하나를 칩에 올린다 (`ath_rx_edma_buf_link`): 상태 머리를 0 으로 지우고 `RXDP` 에 주소를 쓴다.
    fn link<B: Bus>(&mut self, bus: &mut B, q: Q) -> bool {
        let depth = match q {
            Q::Hp => HP_N,
            Q::Lp => LP_N,
        };
        if self.fifo(q).len as usize >= depth || self.free == 0 {
            return false;
        }
        let s = self.free.trailing_zeros() as usize;
        self.free &= !(1 << s);
        let off = RX_OFF + s * RX_SLOT;
        bus.dma_wr(off, &[0u8; RX_STATUS_LEN]);
        let addr = bus.dma_addr(off);
        bus.wr(if q == Q::Hp { AR_HP_RXDP } else { AR_LP_RXDP }, addr);
        self.fifo(q).push(s as u8);
        true
    }
    /// 두 줄을 가득 채운다 (`ath_rx_addbuffer_edma` HP → LP)
    pub fn fill<B: Bus>(&mut self, bus: &mut B) {
        while self.link(bus, Q::Hp) {}
        while self.link(bus, Q::Lp) {}
    }
    /// 칸을 돌려주고 같은 줄에 다시 올린다
    fn recycle<B: Bus>(&mut self, bus: &mut B, s: u8, q: Q) {
        self.free |= 1 << s;
        self.link(bus, q);
    }
    /// 한 줄에서 맨 앞 칸을 살펴 가져온다 (`ath_edma_get_buffers` + `ath_rx_tasklet` 의 길이 검사)
    fn take_q<B: Bus>(&mut self, bus: &mut B, q: Q, out: &mut [u8]) -> Take {
        let Some(s) = self.fifo(q).peek() else {
            return Take::None;
        };
        let off = RX_OFF + s as usize * RX_SLOT;
        let mut hdr = [0u8; RX_STATUS_LEN];
        bus.dma_rd(off, &mut hdr);
        match process_rxdesc(&hdr) {
            Parsed::InProgress => Take::None,
            Parsed::Invalid => {
                // 리눅스: 이 칸과 다음 칸을 함께 버리고 다시 올린다
                self.fifo(q).pop();
                self.recycle(bus, s, q);
                if let Some(n) = self.fifo(q).pop() {
                    self.recycle(bus, n, q);
                }
                self.dropped += 1;
                Take::Dropped
            }
            Parsed::Ok(st) => {
                self.fifo(q).pop();
                let prev_more = core::mem::replace(&mut self.discard_next, st.more);
                // `ath9k_rx_skb_preprocess` 앞머리: 길이 0 · 10 미만(PHY 오류 제외) · 자료 칸보다 큼 · 이어진 조각은 버림
                let phyerr = st.status & ATH9K_RXERR_PHY != 0;
                let bad = st.datalen == 0 || (st.datalen < 10 && !phyerr) || st.datalen as usize > RX_DATABUF || st.more || prev_more;
                let n = st.datalen as usize;
                if bad || st.status != 0 || n > out.len() {
                    self.recycle(bus, s, q);
                    self.dropped += 1;
                    return Take::Dropped;
                }
                bus.dma_rd(off + RX_STATUS_LEN, &mut out[..n]);
                self.recycle(bus, s, q);
                Take::Frame(st, n)
            }
        }
    }
    /// 프레임 하나를 `out` 에 가져온다. HP 를 먼저, 그다음 LP (`ath_rx_tasklet(hp=true)` 뒤 `hp=false`)
    pub fn take<B: Bus>(&mut self, bus: &mut B, out: &mut [u8]) -> Take {
        match self.take_q(bus, Q::Hp, out) {
            Take::None => self.take_q(bus, Q::Lp, out),
            t => t,
        }
    }
}
