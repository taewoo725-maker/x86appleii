// made in Kim.T.W. 수정일 : 2026-12-19
//! 보내기·받기 서술자 (3단계): TXINFO · TXWI(보낼 때 프레임 앞에 붙임) · RXINFO · RXWI(받은 프레임 앞에 붙어 옴).
//!
//! 비트 칸은 MediaTek 원본 헤더(`ral_nmac.h`·`rtmp_mac.h`, 작은 끝 구조체)와 같고, 시험이 `golden/layouts.txt`
//! (스크립트 `tools/gen_golden_mt7610u_v4.ps1` 가 원본 헤더에서 뽑음)와 한 칸씩 맞춰 본다. 받기 꾸러미의 짜임(RXINFO 가 RXWI 앞,
//! 낱말 4 바이트 길이 머리, 모아 오기)은 리눅스 `mt76x02_mac.h`·`mt76x02_mac.c`(ISC)를 따른다 — 원본 소스에는 USB 받기 쪽 파일이 없다.
//!
//! 보내기 한 번 = 논리 끝점 하나로 벌크 OUT 한 번:
//!   `| TXINFO 4 | TXWI 20 | 802.11 프레임 (머리 24 의 배수가 4 가 아니면 2 바이트 빈칸) | 4 바이트 맞춤 | 0 넷 |`
//! 받기 한 번 = 벌크 IN 한 번 (모아 오면 여러 개): `| 길이 머리 4 | RXINFO 4 | RXWI 28 | 프레임 | (L2 빈칸 2) | 끝 4 |` × n, 한 개의 크기 = 4 + 머리의 길이.

/// TXINFO 의 보낼 곳·큐 (원본 `d_port`: WLAN 포트 0; `QSEL`: 0 관리·1 HCCA·2 EDCA)
pub const WLAN_PORT: u32 = 0;
pub const QSEL_MGMT: u8 = 0;
pub const QSEL_EDCA: u8 = 2;

pub const TXINFO_LEN: usize = 4;
pub const TXWI_LEN: usize = 20;
pub const RXINFO_LEN: usize = 4;
pub const RXWI_LEN: usize = 28;
/// 받기 꾸러미 머리(길이 4) 뒤 RXINFO + RXWI
pub const RX_DESC_LEN: usize = 4 + RXINFO_LEN + RXWI_LEN;

/// TXINFO (원본 `TXINFO_NMAC_PKT`)
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TxInfo {
    /// 4 바이트 맞춘 TXWI + 프레임 길이
    pub pkt_len: u16,
    pub next_vld: bool,
    pub tx_burst: bool,
    pub pkt_80211: bool,
    pub wiv: bool,
    pub qsel: u8,
    pub d_port: u8,
    pub info_type: u8,
}

impl TxInfo {
    pub fn word(&self) -> u32 {
        u32::from(self.pkt_len)
            | u32::from(self.next_vld) << 16
            | u32::from(self.tx_burst) << 17
            | u32::from(self.pkt_80211) << 19
            | u32::from(self.wiv) << 24
            | u32::from(self.qsel & 3) << 25
            | u32::from(self.d_port & 7) << 27
            | u32::from(self.info_type & 3) << 30
    }
}

/// TXWI (원본 `TXWI_NMAC`), 20 바이트
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Txwi {
    pub frag: bool,
    pub mimo_ps: bool,
    pub cfack: bool,
    pub ts: bool,
    pub ampdu: bool,
    pub mpdu_density: u8,
    pub txop: u8,
    pub ndp_snd_rate: u8,
    pub ndp_snd_bw: bool,
    pub sounding: bool,
    pub lut_en: bool,
    pub mcs: u8,
    pub ldpc: bool,
    pub bw: u8,
    pub short_gi: bool,
    pub stbc: bool,
    pub etxbf: bool,
    pub itxbf: bool,
    pub phymode: u8,
    pub ack: bool,
    pub nseq: bool,
    pub ba_win_size: u8,
    pub wcid: u8,
    pub mpdu_len: u16,
    pub txbf_pt_sca: bool,
    pub tim: bool,
    pub iv: u32,
    pub eiv: u32,
    pub tx_eap_id: u8,
    pub tx_stream_mode: u8,
    pub tx_pwr_adj: u8,
    pub rsv4: u8,
    pub tx_pkt_id: u8,
}

impl Txwi {
    pub fn to_bytes(&self) -> [u8; TXWI_LEN] {
        let w0 = u32::from(self.frag)
            | u32::from(self.mimo_ps) << 1
            | u32::from(self.cfack) << 2
            | u32::from(self.ts) << 3
            | u32::from(self.ampdu) << 4
            | u32::from(self.mpdu_density & 7) << 5
            | u32::from(self.txop & 3) << 8
            | u32::from(self.ndp_snd_rate & 3) << 10
            | u32::from(self.ndp_snd_bw) << 12
            | u32::from(self.sounding) << 13
            | u32::from(self.lut_en) << 15
            | u32::from(self.mcs & 0x3F) << 16
            | u32::from(self.ldpc) << 22
            | u32::from(self.bw & 3) << 23
            | u32::from(self.short_gi) << 25
            | u32::from(self.stbc) << 26
            | u32::from(self.etxbf) << 27
            | u32::from(self.itxbf) << 28
            | u32::from(self.phymode & 7) << 29;
        let w1 = u32::from(self.ack)
            | u32::from(self.nseq) << 1
            | u32::from(self.ba_win_size & 0x3F) << 2
            | u32::from(self.wcid) << 8
            | u32::from(self.mpdu_len & 0x3FFF) << 16
            | u32::from(self.txbf_pt_sca) << 30
            | u32::from(self.tim) << 31;
        let w4 = u32::from(self.tx_eap_id) | u32::from(self.tx_stream_mode) << 8 | u32::from(self.tx_pwr_adj & 0xF) << 16 | u32::from(self.rsv4 & 0xF) << 20 | u32::from(self.tx_pkt_id) << 24;
        let mut b = [0u8; TXWI_LEN];
        for (i, w) in [w0, w1, self.iv, self.eiv, w4].iter().enumerate() {
            b[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }
        b
    }
}

/// 전송 속도 (TXWI 낱말 0 의 위 16 비트): 방식(0 CCK·1 OFDM) + 번호
pub fn rate_word(phy: u8, idx: u8) -> (u8, u8) {
    (phy & 7, idx & 0x3F)
}

/// 관리 프레임 속도 — 2.4 GHz CCK 1 Mbps
pub const MGMT_RATE: (u8, u8) = (0, 0);
/// 데이터 프레임 속도 번호 (OFDM: 0 = 6 Mbps · 1 = 9 · 2 = 12 · 3 = 18 · 4 = 24 · 5 = 36 · 6 = 48 · 7 = 54)
pub const OFDM_6M: u8 = 0;

/// 쓸 프레임 한 개를 서술자와 함께 `out` 에 담는다. 담은 길이(0 = 칸이 모자람·프레임 너무 큼).
/// `pad2` = 802.11 머리 길이가 4 의 배수가 아니면 머리 뒤에 빈칸 2 바이트 (이 블록의 프레임은 머리 24 라 늘 0)
#[allow(clippy::too_many_arguments)]
pub fn pack_tx(out: &mut [u8], frame: &[u8], qsel: u8, wiv: bool, rate: (u8, u8), wcid: u8, ack: bool) -> usize {
    pack_tx_pid(out, frame, qsel, wiv, rate, wcid, ack, 0)
}

/// [`pack_tx`] + TXWI 패킷 번호(PID, 낱말 4 의 위 바이트). 0 이 아니면 칩이 보낸 결과를 TX_STAT_FIFO 에 번호와 함께 올려 준다 (리눅스 `mt76x02_mac_write_txwi` 의 pktid)
#[allow(clippy::too_many_arguments)]
pub fn pack_tx_pid(out: &mut [u8], frame: &[u8], qsel: u8, wiv: bool, rate: (u8, u8), wcid: u8, ack: bool, pid: u8) -> usize {
    if frame.len() < 10 || frame.len() > 2304 {
        return 0;
    }
    let body = TXWI_LEN + frame.len();
    let padded = body.next_multiple_of(4);
    let total = TXINFO_LEN + padded + 4;
    if out.len() < total || padded > 0xFFFF {
        return 0;
    }
    let ti = TxInfo { pkt_len: padded as u16, pkt_80211: true, wiv, qsel, d_port: WLAN_PORT as u8, ..Default::default() };
    let tw = Txwi { phymode: rate.0, mcs: rate.1, ack, nseq: true, wcid, mpdu_len: frame.len() as u16, tx_pkt_id: pid, ..Default::default() };
    out[..total].fill(0);
    out[..4].copy_from_slice(&ti.word().to_le_bytes());
    out[4..4 + TXWI_LEN].copy_from_slice(&tw.to_bytes());
    out[4 + TXWI_LEN..4 + body].copy_from_slice(frame);
    total
}

/// 받은 프레임 하나의 서술 (받기 꾸러미 안에서 찾은 것)
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RxDesc {
    pub rxinfo: u32,
    pub wcid: u8,
    pub mpdu_len: u16,
    pub rssi0: u8,
    /// 꾸러미 안에서 프레임이 시작하는 자리
    pub start: usize,
}

pub const RXINFO_CRC: u32 = 1 << 8;
pub const RXINFO_CIPHER_ERR: u32 = 3 << 9;
pub const RXINFO_L2PAD: u32 = 1 << 14;
pub const RXINFO_DECRYPTED: u32 = 1 << 16;
pub const RXINFO_PN_LEN_SHIFT: u32 = 19;

impl RxDesc {
    pub fn l2pad(&self) -> bool {
        self.rxinfo & RXINFO_L2PAD != 0
    }
}

/// 받기 꾸러미의 형식이 틀림
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RxBad;

/// 받기 꾸러미 `buf` 의 `*off` 에서 다음 프레임을 꺼낸다. `Ok(None)` = 끝, `Err(RxBad)` = 형식이 틀림(나머지를 버린다)
pub fn rx_next(buf: &[u8], off: &mut usize) -> Result<Option<RxDesc>, RxBad> {
    let o = *off;
    if o >= buf.len() {
        return Ok(None);
    }
    if buf.len() - o < 4 {
        return Err(RxBad);
    }
    let dma_len = usize::from(u16::from_le_bytes([buf[o], buf[o + 1]]));
    // 길이는 4 의 배수, 서술자 + 끝 4 바이트는 있어야 하고 꾸러미를 넘지 않는다
    if dma_len == 0 || dma_len & 3 != 0 || dma_len < RXINFO_LEN + RXWI_LEN + 4 || o + 4 + dma_len > buf.len() {
        return Err(RxBad);
    }
    let d = &buf[o + 4..o + 4 + dma_len];
    let rxinfo = u32::from_le_bytes([d[0], d[1], d[2], d[3]]);
    let w0 = u32::from_le_bytes([d[4], d[5], d[6], d[7]]);
    let mpdu = ((w0 >> 16) & 0x3FFF) as usize;
    let pad = if rxinfo & RXINFO_L2PAD != 0 { 2 } else { 0 };
    // 프레임 + (L2 빈칸) 은 서술자 뒤 끝 4 바이트 앞에 다 들어 있어야 한다
    if mpdu == 0 || RXINFO_LEN + RXWI_LEN + mpdu + pad > dma_len {
        return Err(RxBad);
    }
    *off = o + 4 + dma_len;
    Ok(Some(RxDesc { rxinfo, wcid: (w0 & 0xFF) as u8, mpdu_len: mpdu as u16, rssi0: d[RXINFO_LEN + 8], start: o + 4 + RXINFO_LEN + RXWI_LEN }))
}

/// 시험·가짜 공유기가 받기 꾸러미를 만든다 (RXWI 는 길이·RSSI 만 채움). `rxinfo` 에 L2PAD 가 있으면 칩처럼 802.11 머리(비 QoS 24 ·
/// QoS 26 …) 바로 뒤에 빈칸 2 바이트를 끼운다 — MPDU 길이에는 넣지 않는다. 담은 길이
pub fn pack_rx(out: &mut [u8], frame: &[u8], rssi0: u8, rxinfo: u32) -> usize {
    let pad = if rxinfo & RXINFO_L2PAD != 0 { 2 } else { 0 };
    let dma = (RXINFO_LEN + RXWI_LEN + frame.len() + pad + 4).next_multiple_of(4);
    if out.len() < 4 + dma {
        return 0;
    }
    out[..4 + dma].fill(0);
    out[..2].copy_from_slice(&(dma as u16).to_le_bytes());
    out[4..8].copy_from_slice(&rxinfo.to_le_bytes());
    let w0 = (frame.len() as u32 & 0x3FFF) << 16;
    out[8..12].copy_from_slice(&w0.to_le_bytes());
    out[16] = rssi0;
    let base = 4 + RXINFO_LEN + RXWI_LEN;
    if pad != 0 && frame.len() >= 10 {
        let hl = if frame[0] & 0x0C == 0x08 { 24 + if frame[0] & 0x80 != 0 { 2 } else { 0 } + if frame[1] & 3 == 3 { 6 } else { 0 } } else { 24 }.min(frame.len());
        out[base..base + hl].copy_from_slice(&frame[..hl]);
        out[base + hl + 2..base + 2 + frame.len()].copy_from_slice(&frame[hl..]);
    } else {
        out[base..base + frame.len()].copy_from_slice(frame);
    }
    4 + dma
}
