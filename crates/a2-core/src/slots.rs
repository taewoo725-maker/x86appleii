// made in Kim.T.W. 수정일 : 2026-12-29
//! 슬롯 구성: 어느 슬롯에 무슨 카드가 꽂혀 있는지와 기종마다 고를 수 있는 카드. 꽂힌 카드만 동작한다.
//! //c·//c+ 는 슬롯이 없어 붙박이 장치를 켜고 끄는 데, IIgs 는 붙박이 장치와 꽂은 카드 고르기에 같은 표를 쓴다.

use crate::machine::System;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum Card {
    #[default]
    None,
    /// 본체에 든 장치 (//e 의 80열 펌웨어, //c 의 마우스, IIgs 의 슬롯 장치)
    Builtin,
    LanguageCard,
    /// Saturn 128K (][+ 의 슬롯 0)
    Saturn,
    DiskII,
    HardDisk,
    Mockingboard,
    Mouse,
    Printer,
    SuperSerial,
    Clock,
    Z80,
    /// //e 보조 슬롯: 80열 + 64 KB
    Ext80,
    /// //e 보조 슬롯: 80열 + 1 MB
    RamWorks,
    /// ][+ 의 80칸 카드 (Videx Videoterm, 슬롯 3)
    Videx,
    /// S.A.M. 음성 DAC
    Sam,
    /// 그림도 찍는 프린터 카드
    Grappler,
    /// Passport 방식 MIDI
    Midi,
    /// Uthernet II
    Uthernet,
    /// Applied Engineering Phasor: 열두 음, Mockingboard 호환
    Phasor,
}

impl Card {
    pub const ALL: [Self; 20] = [
        Self::None,
        Self::Builtin,
        Self::LanguageCard,
        Self::Saturn,
        Self::DiskII,
        Self::HardDisk,
        Self::Mockingboard,
        Self::Mouse,
        Self::Printer,
        Self::SuperSerial,
        Self::Clock,
        Self::Z80,
        Self::Ext80,
        Self::RamWorks,
        Self::Videx,
        Self::Sam,
        Self::Grappler,
        Self::Midi,
        Self::Uthernet,
        Self::Phasor,
    ];

    /// 설정 파일의 이름 (C 판 `machine.ini` 의 이름을 따름)
    pub fn id(self) -> &'static str {
        match self {
            Self::None => "Empty",
            Self::Builtin => "Builtin",
            Self::LanguageCard => "LanguageCard",
            Self::Saturn => "Saturn128",
            Self::DiskII => "DiskII",
            Self::HardDisk => "HardDisk",
            Self::Mockingboard => "Mockingboard",
            Self::Mouse => "Mouse",
            Self::Printer => "Printer",
            Self::SuperSerial => "SuperSerial",
            Self::Clock => "Clock",
            Self::Z80 => "Z80",
            Self::Ext80 => "Ext80Col",
            Self::RamWorks => "RamWorks",
            Self::Videx => "Videx80",
            Self::Sam => "SAM",
            Self::Grappler => "Grappler",
            Self::Midi => "MIDI",
            Self::Uthernet => "Uthernet",
            Self::Phasor => "Phasor",
        }
    }

    pub fn of_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id().eq_ignore_ascii_case(id.trim()))
    }

    fn of_byte(b: u8) -> Option<Self> {
        Self::ALL.get(usize::from(b)).copied()
    }
}

/// 구성의 한 자리
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Slot(usize),
    /// //e 의 보조 슬롯
    Aux,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Slots {
    pub card: [Card; 8],
    pub aux: Card,
    /// 5.25 드라이브 1·2 가 이어져 있음
    pub drive: [bool; 2],
}

impl Default for Slots {
    fn default() -> Self {
        Self::standard(System::Plus)
    }
}

/// 보통 슬롯(1~7)에 꽂을 수 있는 것
const CARDS: &[Card] = &[Card::None, Card::DiskII, Card::HardDisk, Card::Mockingboard, Card::Phasor, Card::Mouse, Card::Printer, Card::SuperSerial, Card::Clock, Card::Z80, Card::Grappler, Card::Sam, Card::Midi, Card::Uthernet];

/// ][+ 의 슬롯 3: 80칸 카드도
const PLUS_SLOT3: &[Card] = &[Card::None, Card::Videx, Card::DiskII, Card::HardDisk, Card::Mockingboard, Card::Phasor, Card::Mouse, Card::Printer, Card::SuperSerial, Card::Clock, Card::Z80, Card::Grappler, Card::Sam, Card::Midi, Card::Uthernet];

/// //e 의 슬롯 3
const E_SLOT3: &[Card] = &[Card::Builtin, Card::DiskII, Card::HardDisk, Card::Mockingboard, Card::Phasor, Card::Mouse, Card::Printer, Card::SuperSerial, Card::Clock, Card::Z80, Card::Grappler, Card::Sam, Card::Midi, Card::Uthernet];

impl Slots {
    /// 같은 카드를 몇 장까지 꽂는지
    pub fn limit(card: Card) -> usize {
        if matches!(card, Card::Mockingboard | Card::DiskII) { 2 } else { 1 }
    }

    /// Disk II 가 둘이면 번호가 높은 슬롯이 드라이브 1·2 (자동 시작 ROM 이 먼저 부팅하는 쪽)
    pub fn disk_slot(&self) -> Option<usize> {
        self.card.iter().rposition(|&c| c == Card::DiskII)
    }

    pub fn count(&self, card: Card) -> usize {
        self.card.iter().filter(|&&c| c == card).count()
    }

    /// `card` 를 `at` 에 꽂으면 빼 와야 하는 슬롯 (장수가 다 찼을 때)
    pub fn moves_from(&self, at: Place, card: Card) -> Option<usize> {
        if matches!(card, Card::None | Card::Builtin) || self.at(at) == card || self.count(card) < Self::limit(card) {
            return None;
        }
        self.find(card)
    }

    /// 그 슬롯에서 카드를 빼면 남는 값
    fn empty(system: System, slot: usize) -> Card {
        if slot == 3 && matches!(system, System::E | System::Enhanced) { Card::Builtin } else { Card::None }
    }

    /// 상태 파일에 들어가는 크기
    pub(crate) const BYTES: usize = 12;

    /// 처음 값: 슬롯 화면이 생기기 전과 같은 구성
    pub fn standard(system: System) -> Self {
        use Card::{Builtin as B, DiskII, Ext80, HardDisk, LanguageCard, None as X};
        let (card, aux) = match system {
            System::II | System::Plus => ([LanguageCard, X, X, X, X, X, DiskII, HardDisk], X),
            System::E | System::Enhanced => ([B, X, X, B, X, X, DiskII, HardDisk], Ext80),
            System::C | System::CPlus => ([B, X, B, B, B, B, B, B], B),
            System::Gs => ([B, B, B, B, B, B, B, HardDisk], B),
            // Laser 128 은 //c 처럼 붙박이. 128·128EX 만 슬롯 7 에 하드 디스크를 단다
            System::Laser | System::LaserEx => ([B, B, B, B, B, B, B, HardDisk], B),
            System::LaserEx2 => ([B; 8], B),
        };
        Self { card, aux, drive: [true; 2] }
    }

    /// 앱의 처음 설정: 그 기종의 표준 배치 (마스터님 표). ][+·//e 는 1 프린터, 2 Super Serial Card, 4 Mockingboard, 5 Z80 을 더 꽂는다.
    /// 나머지 기종은 붙박이라 [`Self::standard`] 그대로
    pub fn recommended(system: System) -> Self {
        let mut s = Self::standard(system);
        if matches!(system, System::II | System::Plus | System::E | System::Enhanced) {
            (s.card[1], s.card[2], s.card[4], s.card[5]) = (Card::Printer, Card::SuperSerial, Card::Mockingboard, Card::Z80);
        }
        if matches!(system, System::II | System::Plus) {
            s.card[3] = Card::Videx;
        }
        s
    }

    /// 그 자리에 고를 수 있는 것. 하나뿐이면 바꿀 수 없는 자리
    pub fn choices(system: System, at: Place) -> &'static [Card] {
        const FIXED: &[Card] = &[Card::Builtin];
        const PORT: &[Card] = &[Card::Builtin, Card::None];
        match (system, at) {
            (System::E | System::Enhanced, Place::Aux) => &[Card::Ext80, Card::RamWorks, Card::None],
            (System::II | System::Plus, Place::Aux) => &[Card::None],
            (_, Place::Aux) => FIXED,
            (System::II | System::Plus, Place::Slot(3)) => PLUS_SLOT3,
            (System::II | System::Plus, Place::Slot(0)) => &[Card::LanguageCard, Card::Saturn, Card::None],
            (System::E | System::Enhanced, Place::Slot(0)) => FIXED,
            // 3번의 `Builtin` = 빈 슬롯 (80칸 화면은 보조 슬롯의 것). 카드도 꽂을 수 있다
            (System::E | System::Enhanced, Place::Slot(3)) => E_SLOT3,
            (System::II | System::Plus | System::E | System::Enhanced, Place::Slot(_)) => CARDS,
            // 직렬 포트 1(프린터)과 마우스
            (System::C | System::CPlus, Place::Slot(1 | 4)) => PORT,
            (System::Gs, Place::Slot(1 | 2 | 4 | 5 | 6)) => PORT,
            (System::Gs, Place::Slot(7)) => &[Card::Builtin, Card::HardDisk, Card::None],
            (System::Laser | System::LaserEx, Place::Slot(7)) => &[Card::HardDisk, Card::None],
            _ => FIXED,
        }
    }

    pub fn at(&self, at: Place) -> Card {
        match at {
            Place::Slot(n) => self.card[n & 7],
            Place::Aux => self.aux,
        }
    }

    /// 카드를 꽂는다. 다른 슬롯에 같은 카드가 있으면 옮겨 온다. 그 자리에 못 꽂으면 `false`
    pub fn plug(&mut self, system: System, at: Place, card: Card) -> bool {
        if !Self::choices(system, at).contains(&card) {
            return false;
        }
        if let Some(old) = self.moves_from(at, card) {
            self.card[old] = Self::empty(system, old);
        }
        match at {
            Place::Slot(n) => self.card[n & 7] = card,
            Place::Aux => self.aux = card,
        }
        true
    }

    /// 카드가 꽂힌 슬롯
    pub fn find(&self, card: Card) -> Option<usize> {
        self.card.iter().position(|&c| c == card)
    }

    pub fn has(&self, card: Card) -> bool {
        self.aux == card || self.find(card).is_some()
    }

    /// 소리 판(Mockingboard·Phasor)의 장수
    pub fn sound_boards(&self) -> usize {
        self.count(Card::Mockingboard) + self.count(Card::Phasor)
    }

    /// 플로피 드라이브 `d` 를 쓸 수 있는지
    pub fn has_drive(&self, system: System, d: usize) -> bool {
        // 드라이브 3·4: 둘째 Disk II 카드의 것
        if d >= 2 {
            return matches!(system, System::II | System::Plus | System::E | System::Enhanced) && d < 4 && self.count(Card::DiskII) == 2;
        }
        let controller = match system {
            System::II | System::Plus | System::E | System::Enhanced => self.has(Card::DiskII),
            _ => self.card[6] != Card::None,
        };
        controller && self.drive[d & 1]
    }

    /// 그 기종에 없는 것과 두 번 꽂힌 것을 바로잡는다 (손으로 고친 설정 파일)
    pub fn sane(self, system: System) -> Self {
        let std = Self::standard(system);
        let mut out = Self { card: [Card::None; 8], aux: std.aux, drive: self.drive };
        for at in (0..8).map(Place::Slot).chain([Place::Aux]) {
            let want = self.at(at);
            let twice = !matches!(want, Card::None | Card::Builtin) && out.count(want) >= Self::limit(want) && at != Place::Aux;
            let ok = Self::choices(system, at).contains(&want) && !twice;
            let slot = match at {
                Place::Slot(n) => n,
                Place::Aux => 0,
            };
            let card = if ok { want } else if twice { Self::empty(system, slot) } else { std.at(at) };
            match at {
                Place::Slot(n) => out.card[n] = if out.count(card) >= Self::limit(card) && !matches!(card, Card::None | Card::Builtin) { Self::empty(system, n) } else { card },
                Place::Aux => out.aux = card,
            }
        }
        out
    }

    pub(crate) fn to_bytes(self) -> [u8; Self::BYTES] {
        let mut b = [0; Self::BYTES];
        for (d, c) in b.iter_mut().zip(self.card) {
            *d = c as u8;
        }
        b[8] = self.aux as u8;
        b[9] = u8::from(self.drive[0]) | u8::from(self.drive[1]) << 1;
        b
    }

    /// 그 기종에 있을 수 없는 구성이면 `None`
    pub(crate) fn from_bytes(b: &[u8; Self::BYTES], system: System) -> Option<Self> {
        let mut card = [Card::None; 8];
        for (c, &v) in card.iter_mut().zip(b) {
            *c = Card::of_byte(v)?;
        }
        let s = Self { card, aux: Card::of_byte(b[8])?, drive: [b[9] & 1 != 0, b[9] & 2 != 0] };
        (s.sane(system) == s).then_some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYSTEMS: [System; 9] = [System::Plus, System::E, System::Enhanced, System::C, System::CPlus, System::Gs, System::Laser, System::LaserEx, System::LaserEx2];

    #[test]
    fn standard_is_sane_and_survives_bytes() {
        for s in SYSTEMS {
            let std = Slots::standard(s);
            assert_eq!(std.sane(s), std, "{s:?}");
            assert_eq!(Slots::from_bytes(&std.to_bytes(), s), Some(std));
            assert!(std.has_drive(s, 0) && std.has_drive(s, 1));
        }
        for (i, c) in Card::ALL.into_iter().enumerate() {
            assert_eq!((c as usize, Card::of_id(c.id())), (i, Some(c)));
        }
    }

    #[test]
    fn recommended_layout_is_valid() {
        for s in SYSTEMS {
            let r = Slots::recommended(s);
            assert_eq!(r.sane(s), r, "{s:?}");
        }
        let e = Slots::recommended(System::Enhanced);
        assert_eq!([1, 2, 4, 5, 6, 7].map(|n| e.card[n]), [Card::Printer, Card::SuperSerial, Card::Mockingboard, Card::Z80, Card::DiskII, Card::HardDisk]);
    }

    #[test]
    fn plugging_moves_a_card() {
        let mut s = Slots::standard(System::Enhanced);
        // Disk II 는 두 장까지, 셋째를 꽂으면 옮겨 간다
        assert!(s.plug(System::Enhanced, Place::Slot(5), Card::DiskII));
        assert_eq!((s.card[5], s.card[6]), (Card::DiskII, Card::DiskII));
        assert!(s.has_drive(System::Enhanced, 3) && s.disk_slot() == Some(6));
        assert!(s.plug(System::Enhanced, Place::Slot(4), Card::DiskII));
        assert_eq!(s.count(Card::DiskII), 2);
        // 붙박이 자리와 다른 기종의 카드는 안 됨
        assert!(!s.plug(System::Enhanced, Place::Slot(0), Card::Mouse));
        assert!(!s.plug(System::Enhanced, Place::Slot(4), Card::Saturn));
        assert!(!s.plug(System::C, Place::Slot(6), Card::None));
    }

    #[test]
    fn iie_slot_3_takes_a_card() {
        let e = System::Enhanced;
        let mut s = Slots::standard(e);
        assert!(s.plug(e, Place::Slot(3), Card::Clock));
        assert!(s.plug(e, Place::Slot(1), Card::Clock));
        // 빼 간 자리는 다시 80칸 내장만
        assert_eq!((s.card[3], s.card[1]), (Card::Builtin, Card::Clock));
        assert_eq!(Slots::from_bytes(&s.to_bytes(), e), Some(s));
    }

    #[test]
    fn bad_settings_are_repaired() {
        let mut s = Slots::standard(System::Plus);
        (s.card[0], s.card[4], s.card[5]) = (Card::Mouse, Card::Printer, Card::Printer);
        (s.card[1], s.card[2], s.card[3]) = (Card::Mockingboard, Card::Mockingboard, Card::Mockingboard);
        let s = s.sane(System::Plus);
        assert_eq!((s.card[0], s.card[4], s.card[5]), (Card::LanguageCard, Card::Printer, Card::None));
        // Mockingboard 는 두 장까지
        assert_eq!((s.card[1], s.card[2], s.card[3]), (Card::Mockingboard, Card::Mockingboard, Card::None));
        // 처음 값의 카드를 다른 슬롯에 꽂은 것도 한 장
        let mut t = Slots::standard(System::Plus);
        (t.card[2], t.card[7]) = (Card::HardDisk, Card::RamWorks);
        let t = t.sane(System::Plus);
        assert_eq!((t.card[2], t.card[7]), (Card::HardDisk, Card::None));
    }
}
