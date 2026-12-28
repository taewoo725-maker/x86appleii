// made in Kim.T.W. 수정일 : 2026-12-20
//! (8852C) 받기 길: RXQ 링에서 한 칸씩 꺼내 서술자를 풀고 프레임 위치를 돌려준다. 보낸-뒤 알림 링(RPQ)은 비우기만 한다.
//! 원본: 리눅스 rtw89 `pci.c`(`rtw89_pci_rxbd_deliver_skbs`, RX BD 정보 4 바이트 = `struct rtw89_pci_rxbd_info`), `core.c`(`rtw89_core_query_rxdesc`, AX 세대: 짧은 서술자 16 바이트, `LONG_RXD` 이면 32 바이트),
//! `txrx.h`(`AX_RXD_*`), `pci.h`(`RTW89_PCI_RXBD_*`). 8852C 는 RX 링 번호·인덱스 레지스터가 `_V1` 이지만 인덱스 칸(하드웨어 위치 27:16)은 같다.
//! 단순하게 한 것(실기 확인 전): 받기 버퍼 2 KiB(리눅스 11 KiB)라 큰 프레임(FS/LS 가 갈라진 것)은 버린다. AX 세대는 `desc_info->shift` 를 쓰지 않는다(BE 세대만).
//! 받은 PHY 상태(`drv_info`)에서 신호 세기를 읽지 않는다 (RSSI 는 −70 dBm 으로 적음).

use crate::io::{ffs, Bus};
use crate::layout::*;
use crate::pci::{self, OFF_RXBUF, RXBD_NUM, RX_BUF};
use crate::regs::*;

/// 받은 프레임 설명
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RxInfo {
    pub pkt_type: u8,
    /// 프레임이 스크래치 안에서 시작하는 곳과 길이
    pub off: usize,
    pub len: usize,
    pub hw_dec: bool,
    pub icv_err: bool,
    pub crc_err: bool,
    pub a1_match: bool,
    pub rate: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RxStep {
    /// 더 없음
    None,
    /// 와이파이가 아니거나 쓸 수 없는 칸(버렸다)
    Skipped,
    Frame(RxInfo),
}

/// RX 링 호스트 위치와 셈
pub struct Rx {
    /// RXQ, RPQ 의 호스트 위치
    wp: [u16; 2],
    pub bad: u32,
    pub other: u32,
}

impl Default for Rx {
    fn default() -> Self {
        Self::new()
    }
}

fn le32(p: &[u8]) -> u32 {
    u32::from_le_bytes([p[0], p[1], p[2], p[3]])
}

impl Rx {
    pub const fn new() -> Self {
        Self { wp: [0; 2], bad: 0, other: 0 }
    }

    /// `Pci::reset_rings` 가 하드웨어 위치를 0 으로 한 뒤에 부른다
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    fn advance<B: Bus>(&mut self, b: &mut B, ring: usize) {
        let (_, idx, _) = pci::RXCHS[ring];
        self.wp[ring] = ((usize::from(self.wp[ring]) + 1) % RXBD_NUM) as u16;
        b.w16(idx, self.wp[ring]);
    }

    /// 하드웨어가 채운 위치 (`TXBD_HW_IDX_MASK` = 27:16 을 받기 쪽도 같이 쓴다)
    fn hw_idx<B: Bus>(b: &mut B, ring: usize) -> usize {
        let (_, idx, _) = pci::RXCHS[ring];
        (b.r32(idx) >> 16) as usize & 0xFFF
    }

    /// RXQ 에서 한 칸 꺼낸다. 프레임은 `scr` 안에 복사해 준다. 한 번에 한 칸만 처리한다 (걸음을 짧게).
    pub fn next<B: Bus>(&mut self, b: &mut B, scr: &mut [u8]) -> RxStep {
        let hw = Self::hw_idx(b, 0);
        let wp = usize::from(self.wp[0]);
        // 하드웨어 위치가 링 크기를 넘으면 (죽은 칩·엉뚱한 값) 읽지 않는다
        if hw >= RXBD_NUM || hw == wp {
            return RxStep::None;
        }
        let base = OFF_RXBUF + wp * RX_BUF;
        let mut hdr = [0u8; 4];
        b.dma_read(base, &mut hdr);
        let info = le32(&hdr);
        let (fs, ls) = (info & RTW89_PCI_RXBD_FS != 0, info & RTW89_PCI_RXBD_LS != 0);
        let tot = (info & RTW89_PCI_RXBD_WRITE_SIZE) as usize;
        let min = 4 + RXDESC_SHORT_BYTES;
        if !(fs && ls) || tot < min || tot > RX_BUF || tot > scr.len() {
            self.bad += 1;
            self.advance(b, 0);
            return RxStep::Skipped;
        }
        // 복사를 끝낸 뒤에 칸을 하드웨어에 돌려준다
        b.dma_read(base, &mut scr[..tot]);
        self.advance(b, 0);
        Self::parse(&scr[..tot], &mut self.other, &mut self.bad)
    }

    /// 받은 칸 해석: [rxbd 정보 4][rxd 짧게 16 / 길게 32][drv_info][프레임]
    pub fn parse(buf: &[u8], other: &mut u32, bad: &mut u32) -> RxStep {
        if buf.len() < 4 + RXDESC_SHORT_BYTES {
            *bad += 1;
            return RxStep::Skipped;
        }
        let d0 = le32(&buf[4..]);
        let pkt_size = (d0 & AX_RXD_RPKT_LEN_MASK) as usize;
        let drv = (((d0 & AX_RXD_DRV_INFO_SIZE_MASK) >> ffs(AX_RXD_DRV_INFO_SIZE_MASK)) as usize) << 3;
        let long = d0 & AX_RXD_LONG_RXD != 0;
        let pkt_type = ((d0 & AX_RXD_RPKT_TYPE_MASK) >> ffs(AX_RXD_RPKT_TYPE_MASK)) as u8;
        let rxd_len = if long { RXDESC_LONG_BYTES } else { RXDESC_SHORT_BYTES };
        let start = 4 + rxd_len + drv;
        if pkt_type != 0 {
            *other += 1;
            return RxStep::Skipped;
        }
        if start + pkt_size > buf.len() || pkt_size < 10 {
            *bad += 1;
            return RxStep::Skipped;
        }
        let d1 = le32(&buf[8..]);
        let d3 = le32(&buf[16..]);
        RxStep::Frame(RxInfo {
            pkt_type,
            off: start,
            len: pkt_size,
            hw_dec: d3 & AX_RXD_HW_DEC != 0,
            icv_err: d3 & AX_RXD_ICV_ERR != 0,
            crc_err: d3 & AX_RXD_CRC32_ERR != 0,
            a1_match: d3 & AX_RXD_A1_MATCH != 0,
            rate: ((d1 & AX_RXD_RX_DATARATE_MASK) >> ffs(AX_RXD_RX_DATARATE_MASK)) as u16,
        })
    }

    /// RPQ (보낸 뒤 알림) 비우기: 칸 몇 개를 버린다 (최대 `max`)
    pub fn rpq_drain<B: Bus>(&mut self, b: &mut B, max: usize) -> usize {
        let mut n = 0;
        while n < max {
            let hw = Self::hw_idx(b, 1);
            if hw >= RXBD_NUM || hw == usize::from(self.wp[1]) {
                break;
            }
            self.advance(b, 1);
            n += 1;
        }
        n
    }
}
