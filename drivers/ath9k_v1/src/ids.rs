// made in Kim.T.W. 수정일 : 2026-12-19
//! PCI 번호 표 — Linux `ath9k/pci.c` 의 `ath_pci_id_table` (v6.6.60) 에서 제조사 168C 의 장치 번호만 모은 것.
//! 리눅스는 AR9565(0036) 를 부분 장치(subsystem) 번호까지 맞춰 고른다(약 70 줄). 여기서는 장치 번호만 본다 — 부분 번호는 안테나 설정(2ANT·BT 안테나 나눔 …)에만 쓰이며 뒤 단계 몫.
//! Copyright (c) 2008-2011 Atheros Communications Inc. — ISC 허가 (Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies).

/// Atheros PCI 제조사 번호
pub const VENDOR: u16 = 0x168C;

/// 칩 집안
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// AR5416 · AR5008 · AR9001 · AR9002 (AR9280·AR9285·AR9287 …) — 이 크레이트는 아직 안 다룸
    Ar9002,
    /// AR9003 집안 (AR9300·AR9380·AR9485·AR9462·AR9565·AR9580) — 같은 `ar9003_*` 코드
    Ar9003,
}

/// 칩 표 한 줄
#[derive(Clone, Copy, Debug)]
pub struct Chip {
    pub device: u16,
    pub name: &'static str,
    pub family: Family,
    /// 이 크레이트가 1단계로 다루는 칩 (지금은 AR9565 뿐)
    pub stage1: bool,
}

/// 장치 번호 표 (리눅스 주석의 이름을 따름. 0023·0024·0027·0029·002A·002B·002E 는 칩 이름 주석이 없는 AR5416 ~ AR9285 줄)
pub const CHIPS: [Chip; 15] = [
    Chip { device: 0x0023, name: "AR5416 PCI", family: Family::Ar9002, stage1: false },
    Chip { device: 0x0024, name: "AR5416 PCI-E", family: Family::Ar9002, stage1: false },
    Chip { device: 0x0027, name: "AR5416 PCI", family: Family::Ar9002, stage1: false },
    Chip { device: 0x0029, name: "AR9160 PCI", family: Family::Ar9002, stage1: false },
    Chip { device: 0x002A, name: "AR9280 PCI-E", family: Family::Ar9002, stage1: false },
    Chip { device: 0x002B, name: "AR9285 PCI-E", family: Family::Ar9002, stage1: false },
    Chip { device: 0x002C, name: "AR2427 PCI-E", family: Family::Ar9002, stage1: false },
    Chip { device: 0x002D, name: "AR9287 PCI", family: Family::Ar9002, stage1: false },
    Chip { device: 0x002E, name: "AR9287 PCI-E", family: Family::Ar9002, stage1: false },
    Chip { device: 0x0030, name: "AR9300 PCI-E", family: Family::Ar9003, stage1: false },
    Chip { device: 0x0032, name: "AR9485 PCI-E", family: Family::Ar9003, stage1: false },
    Chip { device: 0x0033, name: "AR9580 PCI-E", family: Family::Ar9003, stage1: false },
    Chip { device: 0x0034, name: "AR9462 PCI-E", family: Family::Ar9003, stage1: false },
    Chip { device: 0x0036, name: "AR9565 PCI-E", family: Family::Ar9003, stage1: true },
    Chip { device: 0x0037, name: "AR1111/AR9485 PCI-E", family: Family::Ar9003, stage1: false },
];

/// 장치 번호로 표 줄 찾기
pub fn find_chip(vendor: u16, device: u16) -> Option<&'static Chip> {
    if vendor != VENDOR {
        return None;
    }
    CHIPS.iter().find(|c| c.device == device)
}
