// made in Kim.T.W. 수정일 : 2026-12-29
//! 기종 ▸ 슬롯 구성: 왼쪽은 슬롯과 드라이브의 나무 목록, 오른쪽은 고른 자리의 설정. 확인하면 기계를 다시 켠다.
//! 카드가 꽂히고 빠지는 움직임은 X86MSX `shell/src/slotwin.rs` 에서 옮김 (카트리지 대신 Apple II 카드).
//! //c·//c+ 는 슬롯이 없어 켜고 끄는 목록, IIgs 는 슬롯마다 붙박이 장치와 카드 고르기.

use super::{ACC, CHIP, Draw, FAINT, LINE, MUTED, OFF, ON_ACC, PANEL, Rect, STRIPES, TEXT, View};
use crate::screen::Monitor;
use crate::joy::Joy;
use crate::gfx::Shape::{self, Box, Dot, Line, Tri};
use crate::machines;
use crate::uifont::Face;
use a2_core::machine::System;
use a2_core::slots::{Card, Place, Slots};

/// 꽂히고 빠지는 데 걸리는 화면 수 (X86MSX 의 0.7 초)
const ANIM: u32 = 42;
/// 카드 기판과 칩, 슬롯 구멍
const BOARD: u32 = 0x1F_6B_3A;
const CHIPS: u32 = 0x12_16_1C;
const GOLD: u32 = 0xE0_B0_40;
const PAPER: u32 = 0xF4_F6_FF;
const HOLE: u32 = 0x0B_0E_24;

/// 고른 줄의 바탕 (왼쪽 끝에는 밝은 막대)
const SEL: u32 = 0x2C_6E_3E;

/// 24×24 채운 아이콘의 색: 흰 몸통, 금속, 어두운 곳, 초록, 짙은 초록, 금, 파랑
const W: u32 = 0xEE_F1_FA;
const M: u32 = 0x9A_A6_C4;
const D: u32 = 0x1A_20_34;
const G: u32 = 0x4F_E3_74;
const DG: u32 = 0x1F_7A_45;
const Y: u32 = 0xF2_C1_4E;
const B: u32 = 0x4A_7B_E0;

type Icon = &'static [Shape];
/// 키보드가 붙은 본체와 화면
const I_MACHINE: Icon = &[Box(4, 1, 16, 13, 2, W), Box(6, 3, 12, 9, 1, D), Box(8, 5, 6, 2, 0, G), Box(8, 8, 3, 2, 0, G), Box(1, 15, 22, 8, 2, W), Box(4, 17, 2, 2, 0, D), Box(8, 17, 2, 2, 0, D), Box(12, 17, 2, 2, 0, D), Box(16, 17, 4, 2, 0, D), Box(6, 20, 12, 2, 0, M)];
/// 메모리 카드: 초록 기판, 칩 셋, 금 단자
const I_MEMORY: Icon = &[Box(1, 5, 22, 13, 2, DG), Box(3, 8, 5, 7, 1, D), Box(10, 8, 5, 7, 1, D), Box(17, 8, 4, 7, 1, D), Box(4, 18, 2, 3, 0, Y), Box(8, 18, 2, 3, 0, Y), Box(12, 18, 2, 3, 0, Y), Box(16, 18, 2, 3, 0, Y)];
/// 5.25 드라이브 앞모습
const I_DISK: Icon = &[Box(1, 4, 22, 16, 3, W), Box(4, 8, 16, 3, 1, D), Box(10, 7, 4, 7, 1, D), Box(4, 15, 3, 3, 1, G), Box(14, 15, 6, 1, 0, M), Box(14, 17, 6, 1, 0, M)];
/// 플로피 디스크
const I_DRIVE: Icon = &[Box(2, 2, 20, 20, 2, B), Box(6, 3, 12, 8, 1, W), Box(8, 5, 8, 1, 0, M), Box(8, 8, 8, 1, 0, M), Dot(12, 16, 4, W), Dot(12, 16, 1, D), Box(18, 14, 2, 4, 1, D)];
/// 하드 디스크: 원판과 팔
const I_HARD: Icon = &[Box(3, 1, 18, 22, 3, M), Dot(12, 10, 7, W), Dot(12, 10, 2, D), Line(17, 19, 13, 12, 4, DG), Dot(17, 19, 2, D), Box(5, 19, 6, 2, 1, G)];
/// 스피커와 소리
const I_SOUND: Icon = &[Box(2, 8, 6, 8, 1, W), Tri([6, 8, 13, 2, 13, 22], W), Tri([6, 8, 6, 16, 13, 22], W), Line(16, 9, 17, 12, 4, G), Line(17, 12, 16, 15, 4, G), Line(18, 5, 22, 12, 4, G), Line(22, 12, 18, 19, 4, G)];
const I_CLOCK: Icon = &[Dot(12, 12, 11, W), Dot(12, 12, 8, D), Line(12, 6, 12, 12, 4, W), Line(12, 12, 16, 14, 4, G), Dot(12, 12, 2, G)];
const I_MOUSE: Icon = &[Box(5, 2, 14, 21, 7, W), Box(11, 2, 2, 9, 0, D), Box(5, 10, 14, 2, 0, D), Box(7, 5, 4, 5, 1, G)];
const I_PRINTER: Icon = &[Box(6, 1, 12, 10, 1, W), Box(8, 3, 8, 1, 0, M), Box(8, 6, 8, 1, 0, M), Box(1, 9, 22, 10, 2, M), Box(18, 11, 3, 2, 1, G), Box(6, 15, 12, 8, 1, W), Box(8, 18, 8, 1, 0, D), Box(8, 20, 6, 1, 0, D)];
/// 직렬 단자 (D 형)
const I_SERIAL: Icon = &[Box(1, 6, 22, 12, 3, M), Box(4, 8, 16, 8, 3, D), Dot(7, 10, 1, Y), Dot(10, 10, 1, Y), Dot(14, 10, 1, Y), Dot(17, 10, 1, Y), Dot(9, 14, 1, Y), Dot(12, 14, 1, Y), Dot(15, 14, 1, Y)];
/// 다리 달린 CPU
const I_CPU: Icon = &[Box(7, 1, 2, 22, 0, M), Box(11, 1, 2, 22, 0, M), Box(15, 1, 2, 22, 0, M), Box(1, 7, 22, 2, 0, M), Box(1, 11, 22, 2, 0, M), Box(1, 15, 22, 2, 0, M), Box(4, 4, 16, 16, 2, D), Box(8, 8, 8, 8, 1, G)];
const I_MONITOR: Icon = &[Box(1, 2, 22, 17, 2, W), Box(3, 4, 18, 13, 1, D), Box(5, 6, 12, 2, 0, G), Box(5, 10, 8, 2, 0, G), Box(5, 13, 3, 2, 0, G), Box(10, 19, 4, 3, 0, M), Box(6, 21, 12, 2, 1, M)];
const I_GAME: Icon = &[Box(1, 7, 22, 11, 5, W), Box(5, 9, 2, 7, 0, D), Box(3, 11, 6, 2, 0, D), Dot(16, 14, 2, G), Dot(19, 10, 2, G)];

/// //e 3번의 `Builtin` 은 빈 슬롯이라 아이콘도 없고 흐리게
fn vacant(system: System, at: Place, c: Card) -> bool {
    c == Card::None || c == Card::Builtin && at == Place::Slot(3) && matches!(system, System::E | System::Enhanced)
}

/// 카드의 아이콘 (빈 자리는 없음)
fn icon_of(c: Card) -> Option<Icon> {
    Some(match c {
        Card::None => return None,
        Card::Builtin => I_MACHINE,
        Card::LanguageCard | Card::Saturn | Card::Ext80 | Card::RamWorks => I_MEMORY,
        Card::DiskII => I_DISK,
        Card::HardDisk => I_HARD,
        Card::Mockingboard | Card::Phasor | Card::Sam | Card::Midi => I_SOUND,
        Card::Grappler => I_PRINTER,
        Card::Uthernet => I_SERIAL,
        Card::Mouse => I_MOUSE,
        Card::Printer => I_PRINTER,
        Card::SuperSerial => I_SERIAL,
        Card::Clock => I_CLOCK,
        Card::Z80 => I_CPU,
        Card::Videx => I_MONITOR,
    })
}

const UP: u8 = 0x0B;
const DOWN: u8 = 0x0A;
const LEFT: u8 = 0x08;
const RIGHT: u8 = 0x15;
const ENTER: u8 = b'\r';
const ESC: u8 = 0x1B;

/// 왼쪽 목록의 한 줄
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Row {
    At(Place),
    /// 5.25 드라이브
    Drive(usize),
    Apply,
    Cancel,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    None,
    Close,
    /// 이 구성으로 다시 켜기
    Apply(Slots),
    /// 드라이브의 쓰기 금지를 바꿈 (창은 그대로)
    Protect(u8),
}

/// 움직이는 카드. `out` 이 먼저 다 빠지면 `card` 가 들어간다
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Anim {
    out: Option<Card>,
    card: Card,
    t: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Win {
    system: System,
    slots: Slots,
    was: Slots,
    row: usize,
    /// 오른쪽 목록에서 고르는 중이면 그 줄
    pick: Option<usize>,
    anim: Option<Anim>,
    /// 디스크가 든 곳 (드라이브 1~4, 하드 1·2)과 드라이브의 쓰기 금지
    inside: [bool; 6],
    protect: [bool; 4],
    /// 디스크가 든 드라이브가 빠져 한 번 더 묻는 중
    ask: bool,
}

/// 천천히 출발해 천천히 멈춤 (0~1000)
fn ease(t: u32) -> usize {
    let f = u64::from(t * 1000 / ANIM).min(1000);
    (f * f * (3000 - 2 * f) / 1_000_000) as usize
}

fn name(system: System, at: Place, c: Card) -> &'static str {
    match (c, at) {
        (Card::None, _) if system == System::Gs => "카드 (비어 있음)",
        (Card::None, _) => "비어 있음",
        (Card::Builtin, Place::Slot(n)) if system == System::Gs || system.is_iic() => ["", "프린터 포트", "모뎀 포트", "80칸 화면", "마우스", "SmartPort (3.5 디스크)", "5.25 디스크", "AppleTalk"][n & 7],
        (Card::Builtin, Place::Slot(0)) => "16 KB RAM (붙박이)",
        (Card::Builtin, Place::Slot(3)) if matches!(system, System::E | System::Enhanced) => "비어 있음 (80칸 내장)",
        (Card::Builtin, _) => "80칸 (붙박이)",
        (Card::LanguageCard, _) => "16K RAM 카드",
        (Card::Saturn, _) => "Saturn 128K RAM",
        (Card::DiskII, _) => "Disk II",
        (Card::HardDisk, _) => "하드 디스크 · SCSI · 3.5",
        (Card::Mockingboard, _) => "Mockingboard",
        (Card::Phasor, _) => "Phasor 사운드 카드",
        (Card::Mouse, _) => "마우스 카드",
        (Card::Printer, _) => "프린터 카드",
        (Card::SuperSerial, _) => "Super Serial Card",
        (Card::Clock, _) => "시계 카드",
        (Card::Z80, _) => "Z80 카드",
        (Card::Videx, _) => "80칸 카드 (Videx)",
        (Card::Sam, _) => "S.A.M. 음성 카드",
        (Card::Grappler, _) => "Grappler+",
        (Card::Midi, _) => "MIDI 카드",
        (Card::Uthernet, _) => "Uthernet II",
        (Card::Ext80, _) => "80칸 · 64 KB",
        (Card::RamWorks, _) => "80칸 · 1 MB (RamWorks)",
    }
}

/// 무엇을 하는 카드인지 한 줄
fn about(system: System, c: Card) -> &'static str {
    match c {
        Card::None if system == System::Gs => "붙박이 장치를 끊고 카드 쪽을 고릅니다",
        Card::None => "아무것도 꽂지 않습니다",
        Card::Builtin => "본체에 들어 있는 장치입니다",
        Card::LanguageCard => "메모리를 64 KB 로 늘립니다",
        Card::Saturn => "메모리를 16 KB 뱅크 여덟 개만큼 늘립니다",
        Card::DiskII => "5.25 플로피 드라이브 두 대를 잇습니다",
        Card::HardDisk => "ProDOS 볼륨 둘 (800 KB 3.5 ~ 32 MB)",
        Card::Mockingboard => "여섯 음 소리 카드입니다",
        Card::Phasor => "열두 음 소리 카드 (Mockingboard 호환)",
        Card::Mouse => "USB 마우스를 Apple 마우스로 씁니다",
        Card::Printer | Card::SuperSerial => "보낸 글자를 USB 의 PRINTER 폴더에 모읍니다",
        Card::Clock => "PC 의 날짜와 시각을 ProDOS 에 알려 줍니다",
        Card::Z80 => "CP/M 프로그램을 돌리는 Z80 CPU 입니다",
        Card::Videx => "][+ 에서 80칸 글자 화면 (PR#3, VIDEX ROM 필요)",
        Card::Sam => "말하는 프로그램의 8 비트 소리 출력",
        Card::Grappler => "글은 PRINTER 폴더에, Ctrl-I G 는 그림(PNG)으로",
        Card::Midi => "Passport 방식. USB MIDI 장치로 주고받습니다",
        Card::Uthernet => "유선·무선랜으로 TCP·UDP (MACRAW 는 안 됨)",
        Card::Ext80 => "80칸 화면과 보조 메모리 64 KB",
        Card::RamWorks => "80칸 화면과 보조 메모리 1 MB",
    }
}

/// 고르는 목록: 그 자리의 표준 카드(권장)가 맨 위, 표의 다음 후보, 나머지, 비우기 순
#[derive(Clone, Copy)]
struct Picks {
    c: [Card; Card::ALL.len()],
    n: usize,
}

impl core::ops::Deref for Picks {
    type Target = [Card];

    fn deref(&self) -> &[Card] {
        &self.c[..self.n]
    }
}

fn picks(system: System, at: Place) -> Picks {
    let all = Slots::choices(system, at);
    let best = Slots::recommended(system).at(at);
    let next = match (system, at) {
        (System::II | System::Plus, Place::Slot(0)) => Card::Saturn,
        (System::II | System::Plus | System::E | System::Enhanced, Place::Slot(1)) => Card::SuperSerial,
        (System::II | System::Plus | System::E | System::Enhanced, Place::Slot(4)) => Card::Mouse,
        _ => best,
    };
    let order = |c: Card| if c == best { 0 } else if c == next { 1 } else if matches!(c, Card::None | Card::Builtin) { 3 } else { 2 };
    let mut out = Picks { c: [Card::None; Card::ALL.len()], n: 0 };
    for rank in 0..4 {
        for &c in all.iter().filter(|&&c| order(c) == rank) {
            out.c[out.n] = c;
            out.n += 1;
        }
    }
    out
}

impl Win {
    pub fn new(system: System, slots: Slots) -> Self {
        Self { system, slots, was: slots, row: 0, pick: None, anim: None, inside: [false; 6], protect: [false; 4], ask: false }
    }

    /// 지금 디스크가 든 곳과 쓰기 금지
    pub fn holding(mut self, inside: [bool; 6], protect: [bool; 4]) -> Self {
        (self.inside, self.protect) = (inside, protect);
        self
    }

    /// 이 구성으로 바꾸면 디스크가 든 것이 빠지는가
    fn loses(&self) -> bool {
        (0..4).any(|d| self.inside[d] && !self.slots.has_drive(self.system, d)) || (self.inside[4] || self.inside[5]) && !self.system.is_iic() && !self.slots.has(Card::HardDisk)
    }

    fn rows(&self) -> impl Iterator<Item = Row> + use<> {
        let iic = self.system.is_iic();
        let e = matches!(self.system, System::E | System::Enhanced);
        let (slots, system) = (self.slots, self.system);
        let from = usize::from(system != System::Plus);
        // //c 는 마우스와 프린터 포트만 켜고 끈다
        // Laser 는 붙박이라 고를 것이 있는 슬롯(하드 디스크)만
        let laser = system.is_laser();
        let places = (from..8).filter(move |&n| if laser { Slots::choices(system, Place::Slot(n)).len() > 1 } else { !iic || matches!(n, 1 | 4) }).map(Place::Slot);
        let drives = move |at: Place| {
            let here = matches!(slots.at(at), Card::DiskII) || system == System::Gs && at == Place::Slot(6) && slots.card[6] == Card::Builtin;
            // Disk II 가 둘이면 번호가 낮은 슬롯의 것이 드라이브 3·4
            let first = match slots.disk_slot() {
                Some(n) if slots.count(Card::DiskII) == 2 && at != Place::Slot(n) => 2,
                _ => 0,
            };
            (first..first + 2).filter(move |_| here).map(Row::Drive)
        };
        // //c 의 드라이브 1 은 본체에 있어 빼지 못한다
        e.then_some(Row::At(Place::Aux)).into_iter().chain(places.flat_map(move |at| [Row::At(at)].into_iter().chain(drives(at)))).chain((iic || laser).then_some(Row::Drive(1))).chain([Row::Apply, Row::Cancel])
    }

    fn at_row(&self) -> Row {
        self.rows().nth(self.row).unwrap_or(Row::Cancel)
    }

    /// 그 자리에서 고를 것이 둘 이상이면 그 목록
    fn choices(&self) -> Picks {
        match self.at_row() {
            Row::At(at) if !self.system.is_iic() => picks(self.system, at),
            _ => Picks { c: [Card::None; Card::ALL.len()], n: 0 },
        }
    }

    pub fn moving(&self) -> bool {
        self.anim.is_some()
    }

    /// 화면마다: 카드를 움직인다
    pub fn step(&mut self) {
        let Some(a) = &mut self.anim else { return };
        a.t += 1;
        if a.t >= ANIM {
            a.t = 0;
            if a.out.take().is_none() || a.card == Card::None {
                self.anim = None;
            }
        }
    }

    fn plug(&mut self, at: Place, card: Card) {
        let old = self.slots.at(at);
        if card == old || !self.slots.plug(self.system, at, card) {
            return;
        }
        let real = |c: Card| !matches!(c, Card::None | Card::Builtin);
        self.anim = (real(old) || real(card)).then_some(Anim { out: real(old).then_some(old), card: if real(card) { card } else { Card::None }, t: 0 });
        // 옮겨 온 카드의 드라이브 줄이 위에서 사라지면 고른 줄도 따라간다
        self.row = self.rows().position(|r| r == Row::At(at)).unwrap_or(0);
    }

    /// 켜고 끄는 줄이면 바꾼다
    fn toggle(&mut self) -> bool {
        match self.at_row() {
            // 둘째 카드의 드라이브는 늘 둘 다 있다
            Row::Drive(d) if d < 2 => self.slots.drive[d] = !self.slots.drive[d],
            Row::At(at) if self.system.is_iic() => {
                let to = if self.slots.at(at) == Card::None { Card::Builtin } else { Card::None };
                self.slots.plug(self.system, at, to);
            }
            _ => return false,
        }
        true
    }

    pub fn key(&mut self, a: u8) -> Event {
        // 다 움직인 자리로 건너뜀
        self.anim = None;
        let asked = core::mem::take(&mut self.ask);
        if let (Some(p), Row::At(at)) = (self.pick, self.at_row()) {
            let list = self.choices();
            match a {
                UP => self.pick = Some((p + list.len() - 1) % list.len()),
                DOWN => self.pick = Some((p + 1) % list.len()),
                ENTER | b' ' => {
                    self.pick = None;
                    self.plug(at, list[p]);
                }
                LEFT | ESC => self.pick = None,
                _ => {}
            }
            return Event::None;
        }
        let n = self.rows().count();
        match a {
            UP => self.row = (self.row + n - 1) % n,
            DOWN => self.row = (self.row + 1) % n,
            ESC => return Event::Close,
            b'w' | b'W' => {
                if let Row::Drive(d) = self.at_row()
                    && self.slots.has_drive(self.system, d)
                {
                    self.protect[d] = !self.protect[d];
                    return Event::Protect(d as u8);
                }
            }
            ENTER | RIGHT | b' ' => match self.at_row() {
                Row::Cancel if a == ENTER => return Event::Close,
                Row::Apply if a == ENTER => {
                    self.ask = !asked && self.loses();
                    return if self.ask { Event::None } else if self.slots == self.was { Event::Close } else { Event::Apply(self.slots) };
                }
                // 꽂힌 카드에서 시작. 비어 있으면 맨 위(권장)에서
                Row::At(at) if self.choices().len() > 1 => {
                    let now = self.slots.at(at);
                    self.pick = self.choices().iter().position(|&c| c == now && !matches!(c, Card::None | Card::Builtin)).or(Some(0));
                }
                _ if a != RIGHT => {
                    self.toggle();
                }
                _ => {}
            },
            _ => {}
        }
        Event::None
    }
}

impl Draw<'_, '_, '_> {
    /// 줄 앞의 아이콘 (`h` 줄의 가운데)
    fn mark(&mut self, x: usize, y: usize, h: usize, ic: Icon) {
        let size = self.p(21);
        self.c.art(x, y + h.saturating_sub(size) / 2, size, ic);
    }

    /// 고른 줄의 바탕
    fn highlight(&mut self, x: usize, y: usize, w: usize, h: usize) {
        self.c.rrect(x, y, w, h, self.p(5), SEL);
        self.c.rect(x, y + self.p(3), self.p(4), h.saturating_sub(self.p(6)), ACC);
    }

    /// 슬롯과 카드. `card` 는 (카드 이름, 들어간 정도 0~1000)
    fn slot_picture(&mut self, r: Rect, card: Option<(&str, usize)>, label: &str) {
        let t = self.line();
        let mid = r.x + r.w / 2;
        let (bw, bh) = (self.p(250).min(r.w), self.p(26));
        let base = r.y + r.h - bh - self.p(20);
        if let Some((name, pos)) = card {
            let (cw, ch) = (bw * 84 / 100, self.p(74));
            let (top_out, top_in) = (r.y, base + self.p(8) - ch);
            let top = top_out + top_in.saturating_sub(top_out) * pos / 1000;
            let x = mid - cw / 2;
            // 금 단자가 슬롯 안으로 들어간다: 아래 끝은 슬롯이 가린다
            let fw = cw * 60 / 100;
            for i in 0..14 {
                self.c.rect(mid - fw / 2 + i * fw / 14, top + ch, (fw / 14).saturating_sub(self.p(2)).max(1), self.p(8), GOLD);
            }
            self.c.boxed(x, top, cw, ch, self.p(5), t, LINE, BOARD);
            for i in 0..5 {
                self.c.rrect(x + self.p(12) + i * (cw - self.p(24)) / 5, top + self.p(46), self.p(26), self.p(14), self.p(2), CHIPS);
            }
            let (lx, lw) = (x + self.p(10), cw - self.p(20));
            self.c.rrect(lx, top + self.p(8), lw, self.p(28), self.p(4), PAPER);
            for (i, &col) in STRIPES.iter().enumerate() {
                self.c.rect(lx + self.p(6) + i * self.p(3), top + self.p(13), self.p(3), self.p(18), col);
            }
            self.text(Face::Bold, lx + self.p(32), top + self.p(8), self.p(28), name, 12, ON_ACC, lw - self.p(36));
        }
        self.c.boxed(mid - bw / 2, base, bw, bh, self.p(7), t, LINE, CHIP);
        self.c.rrect(mid - bw * 36 / 100, base + t, bw * 72 / 100, self.p(8), self.p(3), HOLE);
        let led = if card.is_some_and(|c| c.1 >= 1000) { ACC } else { OFF };
        self.c.rrect(mid - bw / 2 + self.p(8), base + bh - self.p(13), self.p(7), self.p(7), self.p(3), led);
        let lw = self.width(Face::Regular, label, 12);
        self.text(Face::Regular, mid.saturating_sub(lw / 2), base + bh + self.p(2), self.p(18), label, 12, MUTED, lw + self.p(2));
    }

    pub(super) fn slot_window(&mut self, win: &Win, v: &View) {
        let (w, h) = (self.p(860), self.p(600));
        let r = Rect { x: self.c.w.saturating_sub(w) / 2, y: self.c.h.saturating_sub(h) / 2, w, h };
        self.card(r, 16, PANEL);
        let title = machines::info(win.system).name;
        let tw = self.text(Face::Bold, r.x + self.p(22), r.y + self.p(12), self.p(30), title, 17, ACC, w / 2);
        self.text(Face::Bold, r.x + self.p(28) + tw, r.y + self.p(12), self.p(30), "슬롯 구성", 17, ACC, w / 3);
        let split = r.x + self.p(410);
        self.c.rect(r.x + self.p(16), r.y + self.p(48), w - self.p(32), self.line(), LINE);
        self.c.rect(split, r.y + self.p(58), self.line(), h - self.p(102), LINE);
        self.slot_tree(win, v, r);
        let side = Rect { x: split + self.p(18), y: r.y + self.p(58), w: r.x + w - split - self.p(36), h: h - self.p(102) };
        self.slot_side(win, side);
        let foot = if win.ask { "디스크가 든 드라이브가 빠집니다 · 그래도 바꾸려면 Enter 한 번 더" } else if win.pick.is_some() { "↑↓ 고르기 · Enter 꽂기 · ← Esc 돌아가기" } else { "↑↓ 자리 · → Enter 바꾸기 · Space 켜기/끄기 · Esc 취소" };
        self.text(if win.ask { Face::Semi } else { Face::Regular }, r.x + self.p(22), r.y + h - self.p(34), self.p(24), foot, 12, if win.ask { ACC } else { FAINT }, w - self.p(44));
    }

    fn slot_tree(&mut self, win: &Win, v: &View, r: Rect) {
        let (x, w, rh) = (r.x + self.p(14), self.p(384), self.p(27));
        let mut y = r.y + self.p(54);
        // 뿌리: 기종
        self.mark(x + self.p(6), y, rh, I_MACHINE);
        self.text(Face::Semi, x + self.p(32), y, rh, machines::info(win.system).name, 15, TEXT, w - self.p(36));
        y += rh;
        let head = if win.system.is_iic() { "구성 옵션" } else { "확장 슬롯" };
        self.text(Face::Semi, x + self.p(20), y, self.p(22), head, 13, ACC, w);
        y += self.p(22);
        for (i, row) in win.rows().enumerate() {
            if row == Row::Apply {
                y = self.ports(win, v, x, y, w);
                self.c.rect(x, y + self.p(4), w, self.line(), LINE);
                y += self.p(9);
            }
            let on = i == win.row;
            // 오른쪽에서 고르는 동안에는 테두리만
            let lit = on && win.pick.is_none();
            if lit {
                self.highlight(x, y, w, rh);
            } else if on {
                self.c.boxed(x, y, w, rh, self.p(5), self.line(), SEL, PANEL);
            }
            let face = if lit { Face::Semi } else { Face::Regular };
            let off = if lit { TEXT } else { FAINT };
            // 아이콘 자리와 글 자리
            let (ix, tx) = (x + self.p(36), x + self.p(62));
            match row {
                Row::At(at) if win.system.is_iic() => {
                    let has = win.slots.at(at) != Card::None;
                    let (ic, label) = if at == Place::Slot(4) { (I_MOUSE, ["마우스: 끔", "마우스: USB 마우스"]) } else { (I_PRINTER, ["프린터 포트: 끔", "프린터 포트: USB 의 글 파일"]) };
                    let fg = if has { TEXT } else { off };
                    self.mark(ix, y, rh, ic);
                    self.text(face, tx, y, rh, label[usize::from(has)], 14, fg, w - self.p(66));
                }
                Row::At(at) => {
                    let card = win.slots.at(at);
                    let n = match at {
                        Place::Aux => "보조 슬롯: ",
                        Place::Slot(n) => ["슬롯 0: ", "슬롯 1: ", "슬롯 2: ", "슬롯 3: ", "슬롯 4: ", "슬롯 5: ", "슬롯 6: ", "슬롯 7: "][n & 7],
                    };
                    let empty = vacant(win.system, at, card);
                    let fg = if empty { off } else { TEXT };
                    if let Some(ic) = icon_of(card).filter(|_| !empty) {
                        self.mark(ix, y, rh, ic);
                    }
                    let used = self.text(face, tx, y, rh, n, 14, fg, self.p(100));
                    self.text(face, tx + used, y, rh, name(win.system, at, card), 14, fg, w.saturating_sub(self.p(80) + used));
                    if Slots::choices(win.system, at).len() > 1 {
                        self.text(Face::Bold, x + w - self.p(18), y, rh, "›", 16, fg, self.p(12));
                    }
                }
                Row::Drive(d) => {
                    let has = d >= 2 || win.slots.drive[d];
                    let fg = if has { TEXT } else { off };
                    let step = if win.system.is_iic() { 0 } else { 24 };
                    let (ix, tx) = (ix + self.p(step), tx + self.p(step));
                    self.mark(ix, y, rh, I_DRIVE);
                    let label = if win.system.is_iic() { "바깥 5.25 드라이브" } else { ["드라이브 1", "드라이브 2", "드라이브 3", "드라이브 4"][d] };
                    let lw = self.text(face, tx, y, rh, label, 14, fg, self.p(170));
                    let at = tx + lw + self.p(12);
                    let file = if has { v.drive[d].unwrap_or("비어 있음") } else { "뺌" };
                    self.text(Face::Regular, at, y, rh, file, 12, if lit { TEXT } else { MUTED }, (x + w).saturating_sub(at + self.p(8)));
                }
                Row::Apply | Row::Cancel => {
                    let label = if row == Row::Apply { "확인 (전원 다시 켜기)" } else { "취소" };
                    self.text(face, x + self.p(12), y, rh, label, 14, TEXT, w - self.p(20));
                }
            }
            y += rh;
        }
    }

    /// 슬롯이 아닌 것들: 보여 주기만 한다 (바꾸는 곳은 설정 메뉴)
    fn ports(&mut self, win: &Win, v: &View, x: usize, mut y: usize, w: usize) -> usize {
        let rh = self.p(24);
        self.text(Face::Semi, x + self.p(20), y, self.p(22), "주변기기", 13, ACC, w);
        y += self.p(22);
        let monitor = match v.monitor {
            Monitor::Color => "화면 포트: 컬러 모니터",
            Monitor::Sharp => "화면 포트: 선명 컬러 모니터",
            Monitor::Gray => "화면 포트: 흑백 모니터",
            Monitor::Green => "화면 포트: 녹색 모니터",
            Monitor::Amber => "화면 포트: 호박색 모니터",
        };
        let game = match v.joystick {
            Joy::None => "게임 포트: 비어 있음",
            Joy::Pad => "게임 포트: USB 게임패드",
            Joy::Pad2 => "게임 포트: USB 게임패드 2",
            Joy::Mouse => "게임 포트: 마우스",
            Joy::Keypad => "게임 포트: 키패드",
        };
        let game_on = v.joystick != Joy::None && win.system != System::Gs;
        for (ic, label, on) in [(I_MONITOR, monitor, true), (I_GAME, game, game_on)] {
            let fg = if on { MUTED } else { FAINT };
            self.mark(x + self.p(36), y, rh, ic);
            self.text(Face::Regular, x + self.p(62), y, rh, label, 13, fg, w - self.p(66));
            y += rh;
        }
        y
    }

    fn slot_side(&mut self, win: &Win, r: Rect) {
        let row = win.at_row();
        let Row::At(at) = row else {
            let lines: &[&str] = match row {
                Row::Drive(d) if win.protect[d] => &["Space: 드라이브를 잇거나 뺍니다.", "뺀 드라이브에는 디스크를 넣을 수 없습니다.", "", "쓰기 금지: 켬  (W 로 바꿈)"],
                Row::Drive(_) => &["Space: 드라이브를 잇거나 뺍니다.", "뺀 드라이브에는 디스크를 넣을 수 없습니다.", "", "쓰기 금지: 끔  (W 로 바꿈)"],
                Row::Apply => &["바뀐 구성으로 전원을 다시 켭니다.", "뺀 드라이브의 디스크는 저장하고 꺼냅니다."],
                _ => &["구성을 바꾸지 않고 닫습니다."],
            };
            self.paragraph(r, lines);
            return;
        };
        if win.system.is_iic() {
            self.paragraph(r, if at == Place::Slot(4) { &["USB 마우스를 내장 마우스로 씁니다."] } else { &["프린터 포트(포트 1)로 보낸 글자를", "USB 의 PRINTER 폴더에 모읍니다."] });
            return;
        }
        let card = win.slots.at(at);
        let label = match at {
            Place::Aux => "보조 슬롯",
            Place::Slot(n) => ["슬롯 0", "슬롯 1", "슬롯 2", "슬롯 3", "슬롯 4", "슬롯 5", "슬롯 6", "슬롯 7"][n & 7],
        };
        let shown = match win.anim {
            Some(Anim { out: Some(c), t, .. }) => Some((c, 1000 - ease(t))),
            Some(a) => Some((a.card, ease(a.t))),
            None => (!matches!(card, Card::None | Card::Builtin)).then_some((card, 1000)),
        };
        let picture = Rect { h: self.p(150), ..r };
        self.slot_picture(picture, shown.map(|(c, pos)| (name(win.system, at, c), pos)), label);
        let choices = win.choices();
        let marked = win.pick.and_then(|p| choices.get(p)).copied().unwrap_or(card);
        self.text(Face::Regular, r.x + self.p(4), r.y + self.p(154), self.p(22), about(win.system, marked), 13, MUTED, r.w);
        let (mut y, rh) = (r.y + self.p(180), self.p(24));
        for (i, &c) in choices.iter().enumerate() {
            let lit = win.pick == Some(i);
            if lit {
                self.highlight(r.x, y, r.w, rh);
            }
            if c == card {
                let d = self.p(7);
                self.c.rrect(r.x + self.p(10), y + (rh - d) / 2, d, d, d / 2, ACC);
            }
            if let Some(ic) = icon_of(c).filter(|_| !vacant(win.system, at, c)) {
                self.mark(r.x + self.p(23), y, rh, ic);
            }
            let face = if lit { Face::Semi } else { Face::Regular };
            let fg = if vacant(win.system, at, c) && !lit { FAINT } else { TEXT };
            let mut used = self.p(50) + self.text(face, r.x + self.p(50), y, rh, name(win.system, at, c), 14, fg, r.w - self.p(130));
            if c == Slots::recommended(win.system).at(at) {
                used += self.p(10);
                used += self.text(Face::Semi, r.x + used, y, rh, "권장", 12, ACC, self.p(50));
            }
            // 다른 슬롯에 꽂혀 있으면 옮겨 온다
            if let Some(from) = win.slots.moves_from(at, c) {
                let note = ["슬롯 0에서", "슬롯 1에서", "슬롯 2에서", "슬롯 3에서", "슬롯 4에서", "슬롯 5에서", "슬롯 6에서", "슬롯 7에서"][from];
                self.text(Face::Regular, r.x + used + self.p(12), y, rh, note, 12, if lit { TEXT } else { FAINT }, r.w.saturating_sub(used + self.p(16)));
            }
            y += rh;
        }
    }

    fn paragraph(&mut self, r: Rect, lines: &[&str]) {
        for (i, l) in lines.iter().enumerate() {
            self.text(Face::Regular, r.x + self.p(4), r.y + self.p(24 + 26 * i), self.p(26), l, 14, MUTED, r.w);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::Canvas;
    use crate::menu::{self, Act, State};
    use crate::keys::{self, Key};
    use crate::uifont::Fonts;

    fn press(w: &mut Win, keys: &[u8]) -> Event {
        keys.iter().fold(Event::None, |_, &k| w.key(k))
    }

    fn go(w: &mut Win, row: Row) {
        w.row = w.rows().position(|r| r == row).unwrap_or_else(|| panic!("{row:?}"));
    }

    #[test]
    fn rows_follow_the_machine() {
        let rows = |s: System| Win::new(s, Slots::standard(s)).rows().collect::<Vec<_>>();
        let plus = rows(System::Plus);
        assert_eq!(plus.len(), 8 + 2 + 2);
        assert_eq!(plus[7..10], [Row::Drive(0), Row::Drive(1), Row::At(Place::Slot(7))]);
        assert_eq!(rows(System::Enhanced)[0], Row::At(Place::Aux));
        assert_eq!(rows(System::C), [Row::At(Place::Slot(1)), Row::At(Place::Slot(4)), Row::Drive(1), Row::Apply, Row::Cancel]);
        assert_eq!(rows(System::Gs).len(), 7 + 2 + 2);
        assert_eq!(rows(System::Laser), [Row::At(Place::Slot(7)), Row::Drive(1), Row::Apply, Row::Cancel]);
        assert_eq!(rows(System::LaserEx2), [Row::Drive(1), Row::Apply, Row::Cancel]);
        assert_eq!(name(System::C, Place::Slot(4), Card::Builtin), "마우스");
    }

    #[test]
    fn asks_before_losing_a_disk() {
        let std = Slots::standard(System::Plus);
        let mut w = Win::new(System::Plus, std).holding([true, false, false, false, false, false], [false; 4]);
        go(&mut w, Row::Drive(0));
        assert_eq!(w.key(b'w'), Event::Protect(0));
        assert_eq!(press(&mut w, &[b' ']), Event::None);
        go(&mut w, Row::Apply);
        assert_eq!(w.key(ENTER), Event::None);
        assert!(w.ask);
        assert!(matches!(w.key(ENTER), Event::Apply(_)));
    }

    #[test]
    fn standard_card_comes_first() {
        let p = |s, n| picks(s, Place::Slot(n)).to_vec();
        assert_eq!(p(System::Plus, 4)[..2], [Card::Mockingboard, Card::Mouse]);
        assert_eq!(p(System::Enhanced, 6)[0], Card::DiskII);
        assert_eq!(p(System::Enhanced, 3)[0], Card::Builtin);
        assert_eq!(p(System::Plus, 6).last(), Some(&Card::None));
        assert_eq!(p(System::Plus, 2).len(), Slots::choices(System::Plus, Place::Slot(2)).len());
    }

    #[test]
    fn plug_move_and_apply() {
        let std = Slots::standard(System::Plus);
        let mut w = Win::new(System::Plus, std);
        go(&mut w, Row::At(Place::Slot(4)));
        // 빈 자리에서 열면 맨 위가 권장 카드
        assert_eq!(press(&mut w, &[RIGHT, ENTER]), Event::None);
        assert_eq!(w.slots.card[4], Card::Mockingboard);
        assert_eq!(w.anim, Some(Anim { out: None, card: Card::Mockingboard, t: 0 }));
        // Mockingboard 는 두 장까지. 셋째를 꽂으면 앞의 것이 옮겨 간다
        for n in [5, 2] {
            go(&mut w, Row::At(Place::Slot(n)));
            press(&mut w, &[ENTER]);
            let at = w.pick.unwrap_or(0);
            let to = picks(System::Plus, Place::Slot(n)).iter().position(|&c| c == Card::Mockingboard).unwrap();
            for _ in at..to {
                press(&mut w, &[DOWN]);
            }
            for _ in to..at {
                press(&mut w, &[UP]);
            }
            press(&mut w, &[ENTER]);
        }
        assert_eq!((w.slots.card[2], w.slots.card[4], w.slots.card[5]), (Card::Mockingboard, Card::None, Card::Mockingboard));
        // Disk II 를 빼면 드라이브 줄도 사라진다
        go(&mut w, Row::At(Place::Slot(6)));
        press(&mut w, &[ENTER, UP, ENTER]);
        assert!(w.slots.card[6] == Card::None && !w.rows().any(|r| matches!(r, Row::Drive(_))));
        go(&mut w, Row::Apply);
        let Event::Apply(s) = w.key(ENTER) else { panic!() };
        assert_eq!(s.card[5], Card::Mockingboard);
    }

    #[test]
    fn unchanged_or_cancelled_keeps_the_machine() {
        let mut w = Win::new(System::Enhanced, Slots::standard(System::Enhanced));
        go(&mut w, Row::Apply);
        assert_eq!(w.key(ENTER), Event::Close);
        go(&mut w, Row::Drive(1));
        assert_eq!(w.key(b' '), Event::None);
        assert!(!w.slots.drive[1]);
        assert_eq!(w.key(ESC), Event::Close);
        // 붙박이 슬롯은 바꿀 것이 없다
        let mut w = Win::new(System::Gs, Slots::standard(System::Gs));
        go(&mut w, Row::At(Place::Slot(3)));
        press(&mut w, &[ENTER]);
        assert!(w.pick.is_none());
    }

    #[test]
    fn card_slides_out_then_in() {
        let mut w = Win::new(System::Enhanced, Slots::standard(System::Enhanced));
        // 보조 슬롯: 64K → 1 MB
        press(&mut w, &[ENTER, DOWN, ENTER]);
        assert_eq!(w.anim, Some(Anim { out: Some(Card::Ext80), card: Card::RamWorks, t: 0 }));
        (0..ANIM).for_each(|_| w.step());
        assert_eq!(w.anim, Some(Anim { out: None, card: Card::RamWorks, t: 0 }));
        (0..ANIM).for_each(|_| w.step());
        assert!(!w.moving());
        assert_eq!((ease(0), ease(ANIM / 2), ease(ANIM)), (0, 500, 1000));
    }

    #[test]
    fn iic_and_iigs_choose_what_the_core_can() {
        let mut w = Win::new(System::C, Slots::standard(System::C));
        press(&mut w, &[ENTER, DOWN, b' ', DOWN, b' ', DOWN]);
        let Event::Apply(s) = w.key(ENTER) else { panic!() };
        assert_eq!((s.card[1], s.card[4], s.drive), (Card::Builtin, Card::None, [true, false]));
        let mut w = Win::new(System::Gs, Slots::standard(System::Gs));
        go(&mut w, Row::At(Place::Slot(7)));
        press(&mut w, &[ENTER, DOWN, ENTER]);
        assert_eq!(w.slots.card[7], Card::Builtin);
    }

    /// 메뉴에서 열고, 확인하면 [`Act::Plug`]
    #[test]
    fn opens_from_the_model_menu() {
        let v = View { can_save: true, ..View::default() };
        let mut s = State::new();
        s.key(Key::Fn(keys::F10), &v);
        for k in [ESC, DOWN, ENTER, DOWN, ENTER] {
            assert_eq!(s.key(Key::Ascii(k), &v), None);
        }
        assert!(s.slot_win.is_some());
        // 슬롯 0 을 비우고 확인
        for k in [ENTER, UP, ENTER, UP, UP] {
            s.key(Key::Ascii(k), &v);
        }
        let Some(Act::Plug(slots)) = s.key(Key::Ascii(ENTER), &v) else { panic!() };
        assert_eq!(slots.card[0], Card::None);
        assert!(!s.open);
    }

    /// 여러 화면 크기와 기종에서 창 안에 그려진다. `A2_MENU_PPM=폴더` 를 주면 그림으로 남긴다.
    #[test]
    fn draws_at_all_sizes() {
        let mut store = vec![0u8; crate::uifont::need()];
        let f = Fonts::unpack(&mut store).expect("글꼴");
        for (tag, system, w, h) in [("p", System::Plus, 640usize, 480usize), ("p", System::Plus, 1280, 800), ("e", System::Enhanced, 1920, 1080), ("c", System::C, 1024, 768), ("gs", System::Gs, 1280, 800)] {
            let mut slots = Slots::standard(system);
            slots.plug(system, Place::Slot(4), Card::Mockingboard);
            let v = View { system, slots, drive: [Some("PRODOS.po"), None, None, None], ..View::default() };
            let mut s = State::new();
            s.open = true;
            let mut win = Win::new(system, slots);
            go(&mut win, Row::At(Place::Slot(if system.is_iic() { 4 } else { 6 })));
            if system == System::Enhanced {
                press(&mut win, &[ENTER, DOWN, DOWN, ENTER]);
                (0..ANIM + ANIM / 2).for_each(|_| win.step());
                assert!(win.moving());
            } else {
                win.key(RIGHT);
            }
            s.slot_win = Some(win);
            let mut px = vec![0x00_20_40u32; w * h];
            menu::draw(&mut Canvas { px: &mut px, w, h }, &f, &s, &v);
            assert!(px.contains(&ACC), "{w}x{h}");
            // 창 밖(네 귀퉁이)은 그대로
            assert!([0, w - 1, (h - 1) * w, h * w - 1].iter().all(|&i| px[i] == 0x00_20_40));
            if let Ok(dir) = std::env::var("A2_MENU_PPM") {
                let mut out = format!("P6 {w} {h} 255\n").into_bytes();
                out.extend(px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
                std::fs::write(format!("{dir}/slots_{tag}_{w}x{h}.ppm"), out).unwrap();
            }
        }
    }
}
