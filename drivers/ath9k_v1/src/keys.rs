// made in Kim.T.W. 수정일 : 2026-12-19
//! 키 캐시 — `ath/key.c` (`ath_hw_keyreset`·`ath_hw_keysetmac`·`ath_hw_set_keycache_entry` 의 AES-CCM 갈래·`ath_key_config` 의 STA 갈래·`ath_reserve_key_cache_slot`)
//! 와 `ath9k/common.c` (`ath9k_cmn_init_crypto`). Copyright (c) 2009 Atheros Communications Inc. · (c) 2010 Bruno Randolf — ISC 허가 (Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies).
//!
//! CCMP 만 지원한다 (TKIP·WEP 는 접속 계층이 CCMP 만 요구). 키 캐시 쓰기는 "두 번 쓰기 쌍" 이라 순서·쌍을 바꾸지 않는다(원본 주석).

use crate::bus::Bus;
use crate::regdefs::*;

fn kt(n: u32, off: u32) -> u32 {
    AR_KEYTABLE_0 + n * 32 + off
}

/// `ath_hw_keyreset` (TKIP 칸이 아닌 보통 칸: 쓰기 8 번; 앞에서 `TYPE` 을 읽어 TKIP 이면 MIC 칸도 지움)
pub fn keyreset(bus: &mut impl Bus, entry: u32) -> bool {
    if entry >= AR_KEYTABLE_SIZE {
        return false;
    }
    let ty = bus.rd(kt(entry, 20));
    for o in [0, 4, 8, 12, 16] {
        bus.wr(kt(entry, o), 0);
    }
    bus.wr(kt(entry, 20), AR_KEYTABLE_TYPE_CLR);
    bus.wr(kt(entry, 24), 0);
    bus.wr(kt(entry, 28), 0);
    if ty == AR_KEYTABLE_TYPE_TKIP {
        let m = entry + 64;
        for o in [0, 4, 8, 12] {
            bus.wr(kt(m, o), 0);
        }
        // (MIC_COMBINED 아님 — `misc_mode` 0)
    }
    true
}

/// `ath9k_cmn_init_crypto`: 키 캐시 128 칸 전부 지움 (칸마다 읽기 1 번 + 쓰기 8 번)
pub fn init_crypto(bus: &mut impl Bus) {
    for e in 0..AR_KEYTABLE_SIZE {
        keyreset(bus, e);
    }
}

/// `ath_hw_keysetmac`: 주소 없음(`None`) 이면 0 과 VALID 비트, 있으면 한 칸 오른쪽으로 민 값 (`macLo >>= 1` …)
pub fn keysetmac(bus: &mut impl Bus, entry: u32, mac: Option<&[u8; 6]>) -> bool {
    if entry >= AR_KEYTABLE_SIZE {
        return false;
    }
    let mut unicast = AR_KEYTABLE_VALID;
    let (lo, hi) = match mac {
        Some(m) => {
            if m[0] & 1 != 0 {
                unicast = 0;
            }
            let mut lo = u32::from_le_bytes([m[0], m[1], m[2], m[3]]);
            let mut hi = u32::from(u16::from_le_bytes([m[4], m[5]]));
            lo >>= 1;
            lo |= (hi & 1) << 31;
            hi >>= 1;
            (lo, hi)
        }
        None => (0, 0),
    };
    bus.wr(kt(entry, 24), lo);
    bus.wr(kt(entry, 28), hi | unicast);
    true
}

/// `ath_hw_set_keycache_entry` — AES-CCM, 키 16 바이트. 쓰기 순서: KEY0 · KEY1 · KEY2 · KEY3 · KEY4 · TYPE → MAC0 · MAC1
pub fn set_ccmp(bus: &mut impl Bus, entry: u32, key: &[u8; 16], mac: Option<&[u8; 6]>) -> bool {
    if entry >= AR_KEYTABLE_SIZE {
        return false;
    }
    let k0 = u32::from_le_bytes([key[0], key[1], key[2], key[3]]);
    let k1 = u32::from(u16::from_le_bytes([key[4], key[5]]));
    let k2 = u32::from_le_bytes([key[6], key[7], key[8], key[9]]);
    let k3 = u32::from(u16::from_le_bytes([key[10], key[11]]));
    let k4 = u32::from_le_bytes([key[12], key[13], key[14], key[15]]);
    // (`kv_len` 16 > WEP104 이므로 `key4 &= 0xff` 는 안 함)
    bus.wr(kt(entry, 0), k0);
    bus.wr(kt(entry, 4), k1);
    bus.wr(kt(entry, 8), k2);
    bus.wr(kt(entry, 12), k3);
    bus.wr(kt(entry, 16), k4);
    bus.wr(kt(entry, 20), AR_KEYTABLE_TYPE_CCM);
    keysetmac(bus, entry, mac)
}

/// 사용 중 칸 표 (`common->keymap`, 128 비트)
#[derive(Clone, Copy, Default)]
pub struct KeyMap(pub [u32; 4]);

impl KeyMap {
    pub fn test(&self, i: u32) -> bool {
        self.0[(i / 32) as usize] & (1 << (i % 32)) != 0
    }
    pub fn set(&mut self, i: u32) {
        self.0[(i / 32) as usize] |= 1 << (i % 32);
    }
    pub fn clear_all(&mut self) {
        self.0 = [0; 4];
    }
}

/// `ath_reserve_key_cache_slot` (CCMP). 이 칩은 `ah->misc_mode` 에 `AR_PCU_MIC_NEW_LOC_ENA` 가 켜져 있어 `ATH_CRYPT_CAP_MIC_COMBINED` 갈래다
/// (`common.c` `ath9k_cmn_init_crypto`, 감사 12/19: 처음엔 갈래 반대쪽(32 칸 짝)으로 옮겨 있었다). `IEEE80211_WEP_NKID` = 4.
pub fn reserve_slot(map: &KeyMap) -> Option<u32> {
    // 1) 부분만 쓰인 TKIP 짝(i, i + 64) 의 남는 칸
    for i in 4..AR_KEYTABLE_SIZE / 2 {
        if !map.test(i) && map.test(i + 64) {
            return Some(i);
        }
        if map.test(i) && !map.test(i + 64) {
            return Some(i + 64);
        }
    }
    // 2) 아무 빈 칸 (TKIP 그룹 키가 쓸 64~67 은 제외)
    for i in 4..AR_KEYTABLE_SIZE {
        if (64..68).contains(&i) {
            continue;
        }
        if !map.test(i) {
            return Some(i);
        }
    }
    None
}

/// `ath_key_config` (STA·CCMP): 쌍 키(번호 0) → 빈 칸 + 공유기 MAC, 그룹 키 → 칸 = 키 번호, MAC 없음. 칸 번호를 돌려준다.
pub fn key_config(bus: &mut impl Bus, map: &mut KeyMap, pairwise: bool, keyidx: u8, key: &[u8; 16], peer: &[u8; 6]) -> Option<u32> {
    let (idx, mac) = if pairwise {
        // 리눅스는 쌍 키가 `keyidx != 0` 이면 그 번호를 쓴다(STA) — 이 접속 계층은 늘 0
        let i = if keyidx != 0 { u32::from(keyidx) } else { reserve_slot(map)? };
        (i, Some(peer))
    } else {
        (u32::from(keyidx), None)
    };
    if !set_ccmp(bus, idx, key, mac) {
        return None;
    }
    map.set(idx);
    Some(idx)
}
