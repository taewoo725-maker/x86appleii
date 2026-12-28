// made in Kim.T.W. 수정일 : 2026-12-19
//! USB 무선 블록 MT7610U_v6 의 칩 부분 — MediaTek MT76x0U (MT7610U USB 0E8D:7610 …, 802.11ac 1x1).
//!
//! **1단계** (이 크레이트가 지금 하는 일): 알아보기(칩 끄기 → MAC 기다림 → 칩 번호) → 켜기(리셋·PLL) → MCU 펌웨어 올리기(명령 끝점 벌크 OUT,
//! FCE DMA 주소·길이는 제조사 제어 요청) → 펌웨어 시작 확인 → USB DMA 설정 → CSR·BBP 리셋 → MCU 명령(Q_SELECT) → eFuse 에서 MAC.
//! **2단계** ([`init::MacInit`]): MAC·BBP·RF 처음 설정 — 표 값은 MediaTek 원본 드라이버(GPL-2.0-or-later)에서 ([`tables`]), 리눅스 mt76x0 표(GPL-2.0-only)는 옮기지 않고 견주어 보기만 함.
//! **3단계** ([`link::Link`]): MAC 주소·받기 거름·MAC 켜기 → MCU 보정([`radio`]) → 2.4 GHz 채널 바꾸기(원본 `chips/mt76x0.c`, 채널 표는 스크립트가 만든 [`chan_tab`]) → 수동·능동 훑기 → 열린 인증·결합 → 소프트웨어 CCMP 로 데이터 송수신(TXINFO·TXWI·RXINFO·RXWI 서술자는 [`frame`], 802.11·WPA 는 [`dot11`]·[`wpa`]). WPA2 4-way·IP 는 호스트 공통 계층(`wifi::dev::WifiLink`)이 한다. 5 GHz·칩 키 표·전송 전력·속도 자동 조절은 아직 없다 — 설계 문서 "3단계" 에 빠진 것과 가짜 동글이 너그러운 곳의 목록.
//!
//! 칩은 [`bus::UsbBus`] 뒤에 있다(제조사 제어 요청·벌크 OUT/IN·시계·기록) — 호스트 시험은 가짜 동글([`tests`])로 하고,
//! 실제 PC 에서는 X86MSX 의 IO 코어가 xHCI 로 구현하고 drvabi `usbwifi` 표로 잇는다 ([`abi`], `docs/드라이버 설계방안/USB무선_MT7610U.md`).
//!
//! **오래 막지 않는다** (마스터님 규칙: MSX 와 소리가 멈추면 안 된다 — USB 소리도 같은 IO 코어에서 돈다):
//! 켜는 일은 [`chip::Bringup::step`] 이 조금씩 한다. 리눅스의 `msleep`·`mt76_poll` 은 모두 마감 시각으로 바꿔, 한 걸음은 제어 요청 몇 개
//! (펌웨어 조각이면 벌크 하나 + 제어 6개)만 하고 돌아온다. 20 µs·2 µs 같은 아주 짧은 간격만 그 자리에서 기다린다.
//!
//! 출처 (원문은 넣지 않고 순서·값만 참고해 새로 쓴 것):
//! - 리눅스 mt76 (v6.12.60): `mt76x02_usb_mcu.c`·`mt76x0/usb_mcu.c`·`usb.c`·`mt76x02_eeprom.c`·`mt76x02_regs.h` (ISC, Copyright Lorenzo Bianconi · Felix Fietkau · Stanislaw Gruszka).
//! - MediaTek 원본 MT7610U 드라이버 `mt7610u_wifi_sta_v3002_dpo_20130916` (GPL-2.0-or-later, Copyright Ralink/MediaTek) 의 `mcu/mcu_and.c`·`chips/rt65xx.c` 로 대조.
//! - 리눅스 `mt76x0/init.c` 는 GPL-2.0-only 라 이 저장소(GPL-3.0-or-later)에 옮길 수 없다 — 칩 켜기 순서는 원본(`RT65xx_WLAN_ChipOnOff`)과 같은 내용으로 적었다.
#![no_std]
#![deny(unsafe_code)]

#[cfg(test)]
extern crate std;

#[allow(unsafe_code)]
pub mod abi;
pub mod bus;
pub mod chan_tab;
pub mod chip;
pub mod dot11;
pub mod frame;
pub mod fw;
pub mod init;
pub mod link;
pub mod mcu;
pub mod radio;
pub mod regs;
pub mod tables;
pub mod wpa;

#[cfg(test)]
mod tests;
