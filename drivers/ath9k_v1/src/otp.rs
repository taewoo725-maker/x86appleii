// made in Kim.T.W. 수정일 : 2026-12-19
//! AR9003 집안의 설정 값(EEPROM·OTP) 읽기 — Linux v6.6.60 `ath9k/ar9003_eeprom.c` 의 `ar9300_eeprom_read_*`·`ar9300_read_otp`·`ar9300_otp_read_word`·
//! `ar9300_check_header`·`ar9300_comp_hdr_unpack`·`ar9300_comp_cksum`·`ar9300_uncompress_block`·`ar9300_compress_decision`·`ar9300_eeprom_restore_internal` 를 옮긴 것.
//! Copyright (c) 2008-2011 Atheros Communications Inc. — ISC 허가 (Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies).
//!
//! 리눅스처럼 `ar9300_default` 를 먼저 깔고(`memcpy(mptr, &ar9300_default, …)`) 그 위에 압축 조각을 덮는다. 조각이 기본 표를 참조하면(`reference != 0`) 그 표(`eep_tmpl`)를 먼저 깐다.
//! 기본 표 5 개는 `rust/tools/ath9k_eep_gen.py` 가 C 초기화 문장에서 뽑았다 (크기 1088 바이트 = `EEPROM_DATA_LEN_9485` 와 같음).

use crate::bus::Bus;
use crate::regs::*;

/// 읽는 곳
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Eeprom,
    Otp,
}

/// 리눅스 `AR9300_EEPROM_SIZE` (16 KiB) — 읽기 범위 검사용
pub const AR9300_EEPROM_SIZE: i32 = 16 * 1024;
pub const AR9300_BASE_ADDR_4K: i32 = 0xfff;
pub const AR9300_BASE_ADDR: i32 = 0x3ff;
pub const AR9300_BASE_ADDR_512: i32 = 0x1ff;
const COMP_HDR_LEN: usize = 4;
const COMP_CKSUM_LEN: usize = 2;
/// 설정 그림 칸 크기 (`struct ar9300_eeprom` 은 이보다 작다 — 모자라는 조각은 거부)
pub use crate::eep_tmpl::EEP_SIZE;
const IMG_MAX: usize = EEP_SIZE;
/// 조각 머리를 읽는 횟수 한계 (`MSTATE`)
const MSTATE: usize = 100;
/// 맥 주소가 들어 있는 자리 (`macAddr` — `eepromVersion`, `templateVersion` 다음)
pub const MAC_OFF: usize = 2;

/// 읽기 결과
#[derive(Clone, Copy, Debug)]
pub struct EepInfo {
    pub source: Source,
    /// 처음 머리를 찾은 주소
    pub start: i32,
    /// 검사합이 맞아 덮어 쓴 조각 수
    pub blocks_ok: u8,
    /// 검사합이 틀려 건너뛴 조각 수
    pub blocks_bad: u8,
    /// 모르는 압축 방식·크기 틀림 등으로 못 쓴 조각 수
    pub blocks_unsupported: u8,
    /// 그림에 쓰인 `eepromVersion`·`templateVersion` (쓰인 적 없으면 0)
    pub eep_version: u8,
    pub template_version: u8,
    /// 조각이 참조한 기본 표 번호(마지막 것), 없으면 0
    pub template_ref: u8,
    /// 조각이 맥 주소 6 바이트를 모두 썼는가
    pub mac_written: bool,
    pub mac: [u8; 6],
}

/// 읽기 도구 (가짜 칩 시험도 같은 코드를 쓴다)
pub struct Reader<'a, B: Bus> {
    pub bus: &'a mut B,
}

impl<B: Bus> Reader<'_, B> {
    /// `ath9k_hw_wait` — 한계(µs) 안에 `(reg & mask) == val` 이 되길 기다린다
    pub fn wait(&mut self, reg: u32, mask: u32, val: u32, timeout_us: u32) -> bool {
        // 한 번의 기다림은 한 걸음(50 ms) 안에서 끝낸다 — MSX 가 멈추면 안 된다. 실제 칩의 EEPROM 읽기는 수 µs 라 영향 없음
        let timeout_us = timeout_us.min(crate::bus::STEP_WAIT_US);
        let mut i = 0;
        while i < timeout_us / AH_TIME_QUANTUM {
            if self.bus.rd(reg) & mask == val {
                return true;
            }
            self.bus.delay_us(AH_TIME_QUANTUM);
            i += 1;
        }
        false
    }

    /// `ath_pci_eeprom_read` — 칩 안 EEPROM 창에서 16 비트 한 단어
    fn nvram_read(&mut self, off: u32) -> Option<u16> {
        self.bus.rd(AR5416_EEPROM_OFFSET + (off << AR5416_EEPROM_S));
        if !self.wait(AR_EEPROM_STATUS_DATA, AR_EEPROM_STATUS_DATA_BUSY | AR_EEPROM_STATUS_DATA_PROT_ACCESS, 0, AH_WAIT_TIMEOUT) {
            return None;
        }
        Some((self.bus.rd(AR_EEPROM_STATUS_DATA) & AR_EEPROM_STATUS_DATA_VAL) as u16)
    }

    fn eeprom_read_byte(&mut self, address: i32) -> Option<u8> {
        let v = self.nvram_read((address / 2) as u32)?;
        Some(((v >> (8 * (address % 2))) & 0xff) as u8)
    }

    fn eeprom_read_word(&mut self, address: i32) -> Option<[u8; 2]> {
        let v = self.nvram_read((address / 2) as u32)?;
        Some([(v >> 8) as u8, (v & 0xff) as u8])
    }

    /// `ar9300_read_eeprom` — 주소가 줄어드는 쪽으로 `buf.len()` 바이트
    pub fn read_eeprom(&mut self, mut address: i32, buf: &mut [u8]) -> bool {
        let mut count = buf.len() as i32;
        if address < 0 || (address + count) / 2 > AR9300_EEPROM_SIZE - 1 {
            return false;
        }
        let mut p = 0usize;
        if address % 2 == 0 {
            match self.eeprom_read_byte(address) {
                Some(b) => buf[p] = b,
                None => return false,
            }
            address -= 1;
            p += 1;
            count -= 1;
        }
        for _ in 0..count / 2 {
            match self.eeprom_read_word(address) {
                Some(w) => {
                    buf[p] = w[0];
                    buf[p + 1] = w[1];
                }
                None => return false,
            }
            address -= 2;
            p += 2;
        }
        if count % 2 != 0 {
            match self.eeprom_read_byte(address) {
                Some(b) => buf[p] = b,
                None => return false,
            }
        }
        true
    }

    /// `ar9300_otp_read_word`
    fn otp_read_word(&mut self, addr: i32) -> Option<u32> {
        self.bus.rd(AR9300_OTP_BASE.wrapping_add((4 * addr) as u32));
        if !self.wait(AR9300_OTP_STATUS, AR9300_OTP_STATUS_TYPE, AR9300_OTP_STATUS_VALID, 1000) {
            return None;
        }
        Some(self.bus.rd(AR9300_OTP_READ_DATA))
    }

    /// `ar9300_read_otp` — 주소가 줄어드는 쪽으로 `buf.len()` 바이트 (리눅스는 음수 주소를 검사하지 않는다; 여기서는 거부)
    pub fn read_otp(&mut self, address: i32, buf: &mut [u8]) -> bool {
        for (i, out) in buf.iter_mut().enumerate() {
            let a = address - i as i32;
            if a < 0 {
                return false;
            }
            let offset = 8 * (a % 4);
            match self.otp_read_word(a / 4) {
                Some(d) => *out = ((d >> offset) & 0xff) as u8,
                None => return false,
            }
        }
        true
    }

    fn read(&mut self, src: Source, address: i32, buf: &mut [u8]) -> bool {
        match src {
            Source::Eeprom => self.read_eeprom(address, buf),
            Source::Otp => self.read_otp(address, buf),
        }
    }

    fn check_eeprom_header(&mut self, src: Source, base: i32) -> bool {
        let mut h = [0u8; 4];
        self.read(src, base, &mut h) && check_header(&h)
    }

    /// 설정 값이 있을 만한 자리 후보 수 (`ar9300_eeprom_restore_internal` 의 차례)
    pub const CANDIDATES: usize = 5;

    /// 후보 `idx` 의 머리를 읽어 본다. 걸음 하나에 후보 하나만 — 못 읽으면 한 번 기다림(≤50 ms)뿐이다.
    pub fn candidate(&mut self, idx: usize) -> Option<(Source, i32)> {
        let (src, cptr) = match idx {
            0 => (Source::Eeprom, AR9300_BASE_ADDR),
            1 => (Source::Eeprom, AR9300_BASE_ADDR_4K),
            2 => (Source::Eeprom, AR9300_BASE_ADDR_512),
            3 => (Source::Otp, AR9300_BASE_ADDR),
            _ => (Source::Otp, AR9300_BASE_ADDR_512),
        };
        if self.check_eeprom_header(src, cptr) {
            Some((src, cptr))
        } else {
            None
        }
    }

    /// `ar9300_eeprom_restore_internal` — 모든 후보를 차례로 (한 번에)
    pub fn restore(&mut self) -> Option<(EepInfo, [u8; EEP_SIZE])> {
        for i in 0..Self::CANDIDATES {
            if let Some((src, cptr)) = self.candidate(i) {
                return self.read_blocks(src, cptr);
            }
        }
        None
    }

    /// 찾은 자리에서 조각들을 읽어 그림을 만든다 (읽기가 막히면 즉시 포기 — 죽은 칩에서 기다림을 되풀이하지 않으려고)
    pub fn read_blocks(&mut self, src: Source, mut cptr: i32) -> Option<(EepInfo, [u8; EEP_SIZE])> {
        let mut info = EepInfo {
            source: src,
            start: cptr,
            blocks_ok: 0,
            blocks_bad: 0,
            blocks_unsupported: 0,
            eep_version: 0,
            template_version: 0,
            template_ref: 0,
            mac_written: false,
            mac: [0; 6],
        };
        let mut img = *crate::eep_tmpl::TEMPLATES[0].2;
        let mut written = [false; IMG_MAX];
        let mut word = [0u8; 1100];
        for _ in 0..MSTATE {
            if !self.read(src, cptr, &mut word[..COMP_HDR_LEN]) {
                return None;
            }
            if !check_header(&word[..4]) {
                break;
            }
            let (code, reference, length, _major, _minor) = comp_hdr_unpack(&word);
            if length >= 1024 || length as i32 > cptr {
                cptr -= COMP_HDR_LEN as i32;
                continue;
            }
            let total = COMP_HDR_LEN + length + COMP_CKSUM_LEN;
            // 읽기에 실패하면 리눅스는 모른 척 검사합을 비교한다 — 여기서는 칩이 막혔다고 보고 포기한다
            let read_ok = self.read(src, cptr, &mut word[..total]);
            if !read_ok {
                return None;
            }
            let sum = comp_cksum(&word[COMP_HDR_LEN..COMP_HDR_LEN + length]);
            let msum = u16::from_le_bytes([word[COMP_HDR_LEN + length], word[COMP_HDR_LEN + length + 1]]);
            if read_ok && sum == msum {
                if compress_decision(code, reference, &word[COMP_HDR_LEN..COMP_HDR_LEN + length], &mut img, &mut written, &mut info) {
                    info.blocks_ok = info.blocks_ok.saturating_add(1);
                } else {
                    info.blocks_unsupported = info.blocks_unsupported.saturating_add(1);
                }
            } else {
                info.blocks_bad = info.blocks_bad.saturating_add(1);
            }
            cptr -= total as i32;
        }
        info.eep_version = img[0];
        info.template_version = img[1];
        if written[MAC_OFF..MAC_OFF + 6].iter().all(|w| *w) {
            info.mac_written = true;
            info.mac.copy_from_slice(&img[MAC_OFF..MAC_OFF + 6]);
        }
        Some((info, img))
    }
}

/// `ar9300_check_header` — 4 바이트가 모두 0 이거나 모두 0xff 면 비었다
pub fn check_header(h: &[u8]) -> bool {
    let w = u32::from_le_bytes([h[0], h[1], h[2], h[3]]);
    !(w == 0 || w == !0)
}

/// `ar9300_comp_hdr_unpack` → (code, reference, length, major, minor)
pub fn comp_hdr_unpack(b: &[u8]) -> (u8, u8, usize, u8, u8) {
    let v0 = b[0] as u32;
    let v1 = b[1] as u32;
    let v2 = b[2] as u32;
    let v3 = b[3] as u32;
    let code = ((v0 >> 5) & 0x7) as u8;
    let reference = ((v0 & 0x1f) | ((v1 >> 2) & 0x20)) as u8;
    let length = (((v1 << 4) & 0x7f0) | ((v2 >> 4) & 0xf)) as usize;
    (code, reference, length, (v2 & 0xf) as u8, (v3 & 0xff) as u8)
}

/// `ar9300_comp_cksum`
pub fn comp_cksum(d: &[u8]) -> u16 {
    let mut s: u32 = 0;
    for b in d {
        s = (s + *b as u32) & 0xffff;
    }
    s as u16
}

/// `ar9300_uncompress_block` — (건너뛸 칸, 길이, 자료) 묶음을 그림에 덮는다
fn uncompress_block(img: &mut [u8], written: &mut [bool], block: &[u8]) -> bool {
    let mut spot: usize = 0;
    let mut it = 0usize;
    while it < block.len() {
        spot += block[it] as usize;
        let length = *block.get(it + 1).unwrap_or(&0) as usize;
        if length > 0 && spot + length <= img.len() && it + 2 + length <= block.len() {
            img[spot..spot + length].copy_from_slice(&block[it + 2..it + 2 + length]);
            for w in &mut written[spot..spot + length] {
                *w = true;
            }
            spot += length;
        } else if length > 0 {
            return false;
        }
        it += length + 2;
    }
    true
}

/// `ar9300_compress_decision` (0 = 그대로, 3 = 조각; 나머지는 리눅스도 못 씀). 성공이면 `true`
fn compress_decision(code: u8, reference: u8, data: &[u8], img: &mut [u8], written: &mut [bool], info: &mut EepInfo) -> bool {
    match code {
        0 => {
            // 리눅스: 길이가 `sizeof(struct ar9300_eeprom)` 와 같아야 함
            if data.len() != img.len() {
                return false;
            }
            img[..data.len()].copy_from_slice(data);
            for w in &mut written[..data.len()] {
                *w = true;
            }
            true
        }
        3 => {
            if reference != 0 {
                let Some(t) = crate::eep_tmpl::TEMPLATES.iter().find(|t| t.1 == reference) else {
                    return false;
                };
                img.copy_from_slice(t.2);
                info.template_ref = reference;
            }
            uncompress_block(img, written, data)
        }
        _ => false,
    }
}
