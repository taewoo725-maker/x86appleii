// made in Kim.T.W. 수정일 : 2026-12-29
//! 슬롯에 꽂힌 카드와 버스를 잇는다: `$C080~$C0FF`(장치), `$C100~$C7FF`(펌웨어), 보조 메모리의 뱅크, Z80 이 버스를 쥔 동안.
//! 빈 슬롯은 떠 있는 버스로 읽힌다.

use super::{Hw, LINES, Machine};
use crate::cards::{Cards, IRQ_MB, IRQ_MIDI, IRQ_MOUSE};
use crate::cpu::Bus;
use crate::hdd::{self, BlockIo};
use crate::slots::{Card, Slots};
use crate::state::{Reader, Writer};
use crate::z80;

impl Hw {
    /// `$C080~$C0FF`
    pub(super) fn slot_io(&mut self, lo: u8, write: bool, v: u8) -> u8 {
        let slot = usize::from(lo >> 4 & 7);
        let got = match self.slots.card[slot] {
            // //e 의 16 KB 는 붙박이
            Card::LanguageCard | Card::Builtin if slot == 0 => {
                self.lc_switch(lo, write);
                Some(0)
            }
            Card::Saturn => {
                // 비트 2 가 서면 뱅크 고르기, 아니면 Language Card 와 같은 스위치
                if lo & 4 == 0 {
                    self.lc_switch(lo, write);
                } else {
                    self.cards.sat_bank = lo & 3 | lo >> 1 & 4;
                }
                Some(0)
            }
            Card::DiskII if self.slots.disk_slot() != Some(slot) => Some(self.disk_b.io(lo, write, v, self.cycles)),
            Card::DiskII => Some(self.disk.io(lo, write, v, self.cycles)),
            Card::Videx if self.cards.vx.ready() => self.cards.vx.io(lo & 15, write, v),
            // //c 의 내장 드라이브
            Card::Builtin if slot == 6 => Some(self.disk.io(lo, write, v, self.cycles)),
            Card::HardDisk if self.hdd.present() => Some(self.hdd_io(lo, write)),
            Card::Mouse => {
                let key = self.kbd & 0x80 != 0;
                self.cards.mouse_io(lo & 15, write, v, &mut self.ram, slot, key)
            }
            Card::Grappler if write && lo & 15 == 0 => {
                if let Some(c) = self.cards.grappler.put(v) {
                    self.cards.out[0].put(c);
                }
                Some(0)
            }
            Card::Sam if write => {
                self.cards.sam.write(v, self.cycles, self.frame_start);
                Some(0)
            }
            Card::Midi => self.cards.midi.io(lo & 15, write, v, self.cycles),
            // 읽어도 써도 모드가 바뀐다. 자료는 없다
            Card::Phasor => {
                let n = self.mb_board(slot);
                self.cards.mb[n].mode(lo, self.cycles, self.frame_start);
                None
            }
            Card::Uthernet if lo & 15 >= 4 && lo & 15 < 8 => self.cards.net.io(lo & 3, write, v),
            Card::Printer if write && lo & 15 == 0 => {
                self.cards.out[0].put(v);
                Some(0)
            }
            Card::SuperSerial => self.cards.serial_io(lo & 15, write, v),
            Card::Clock if write && lo & 15 == 0 => {
                self.cards.clock_read(&mut self.ram);
                Some(0)
            }
            _ => None,
        };
        got.unwrap_or_else(|| self.floating_bus())
    }

    /// `$C100~$C7FF` 읽기 (//e 의 내장 ROM 은 부르는 쪽이 먼저 가림)
    pub(super) fn slot_rom(&mut self, a: u16) -> u8 {
        let slot = usize::from(a >> 8 & 7);
        match self.slots.card[slot] {
            // 대체 ROM 은 드라이브 1 에 디스크가 있을 때만 보인다 (없으면 자동 시작 ROM 이 BASIC 으로 감)
            // 대체 ROM 은 첫 카드만 부팅한다
            Card::DiskII if self.real_disk_rom || self.slots.disk_slot() == Some(slot) && self.disk.d[0].loaded => self.disk_rom[usize::from(a & 0xFF)],
            Card::HardDisk if self.hdd.present() => self.hdd.rom[usize::from(a & 0xFF)],
            Card::Mockingboard | Card::Phasor => {
                let n = self.mb_board(slot);
                self.cards.mb[n].read(a as u8, self.cycles)
            }
            Card::Videx if self.cards.vx.ready() => self.cards.vx.slot_rom(a as u8),
            Card::Mouse | Card::Printer | Card::Grappler | Card::SuperSerial | Card::Clock => self.cards.rom[slot][usize::from(a & 0xFF)],
            _ => self.floating_bus(),
        }
    }

    /// 그 슬롯의 소리 판이 몇 째인지 (종류도 알려 둔다)
    fn mb_board(&mut self, slot: usize) -> usize {
        let n = self.slots.card[..slot].iter().filter(|&&c| matches!(c, Card::Mockingboard | Card::Phasor)).count().min(2);
        self.cards.mb[n].set_phasor(self.slots.card[slot] == Card::Phasor);
        n
    }

    /// 80칸 화면이 보이는 중
    pub(super) fn videx_shown(&self) -> bool {
        self.slots.card[3] == Card::Videx && self.cards.vx.ready() && self.annunciator[0] && self.mode.text
    }

    /// `$C800~$CFFF`: 확장 ROM 이 있는 카드의 것
    pub(super) fn c8_read(&mut self, a: u16) -> u8 {
        match self.cards.vx.read(a).filter(|_| self.slots.card[3] == Card::Videx) {
            Some(v) => v,
            None => self.floating_bus(),
        }
    }

    pub(super) fn c8_write(&mut self, a: u16, v: u8) {
        if self.slots.card[3] == Card::Videx {
            self.cards.vx.write(a, v);
        }
    }

    pub(super) fn slot_write(&mut self, a: u16, v: u8) {
        let slot = usize::from(a >> 8 & 7);
        match self.slots.card[slot] {
            Card::Mockingboard | Card::Phasor => {
                let n = self.mb_board(slot);
                self.cards.mb[n].write(a as u8, v, self.cycles, self.frame_start);
            }
            Card::Videx => self.cards.vx.select(),
            // 쓸 때마다 6502 와 Z80 이 버스를 주고받는다
            Card::Z80 => self.cards.z80_on = !self.cards.z80_on,
            _ => {}
        }
    }

    /// Language Card 자리의 RAM (`i` = [`Self::lc_index`])
    pub(super) fn lc_load(&self, i: usize) -> u8 {
        match usize::from(self.cards.sat_bank) {
            0 => self.lc[i],
            b => self.cards.sat[(b - 1) * 0x4000 + i],
        }
    }

    pub(super) fn lc_store(&mut self, i: usize, v: u8) {
        match usize::from(self.cards.sat_bank) {
            0 => self.lc[i] = v,
            b => self.cards.sat[(b - 1) * 0x4000 + i] = v,
        }
    }

    /// //e 보조 메모리의 칸. `i` = 주소, Language Card 는 `$C000` + [`Self::lc_index`]. 없는 메모리면 `None`
    fn aux_cell(&mut self, i: usize) -> Option<&mut u8> {
        match (self.slots.aux, usize::from(self.cards.rw_bank)) {
            (Card::None, _) => None,
            (_, 0) if i < 0xC000 => self.aux.get_mut(i),
            (_, 0) => self.aux_lc.get_mut(i - 0xC000),
            (_, b) => self.cards.rw.get_mut((b - 1) * 0x10000 + i),
        }
    }

    pub(super) fn aux_load(&mut self, i: usize) -> u8 {
        match self.aux_cell(i) {
            Some(&mut v) => v,
            None => self.floating_bus(),
        }
    }

    pub(super) fn aux_store(&mut self, i: usize, v: u8) {
        if let Some(c) = self.aux_cell(i) {
            *c = v;
        }
    }

    /// `$C071`·`$C073` 쓰기: RamWorks 의 뱅크
    pub(super) fn ramworks(&mut self, lo: u8, v: u8) {
        if matches!(lo, 0x71 | 0x73) && self.slots.aux == Card::RamWorks {
            self.cards.rw_bank = v;
        }
    }

    /// 자동 시작 ROM 이 하드 디스크 슬롯을 지나는 중이고 그 아래에 플로피가 기다리는지
    pub(super) fn floppy_waits(&self) -> bool {
        let slot = self.slots.find(Card::HardDisk).unwrap_or(0);
        // Laser 128 의 플로피는 카드가 아니라 슬롯 6 의 붙박이다
        let floppy = self.slots.disk_slot().or_else(|| (self.slots.card[6] == Card::Builtin).then_some(6));
        self.ram[0] == 0 && usize::from(self.ram[1]) == 0xC0 + slot && self.disk.d[0].loaded && floppy.is_some_and(|d| d < slot)
    }

    /// 시각에 따라 일하거나 버스를 가져가는 카드가 있는지 (명령마다 살펴야 함)
    pub(super) fn cards_live(&self) -> bool {
        self.slots.card.iter().any(|c| matches!(c, Card::Mockingboard | Card::Phasor | Card::Mouse | Card::Z80 | Card::Midi))
    }

    /// 카드들의 인터럽트 선
    pub(super) fn cards_irq(&mut self) -> u8 {
        let mut irq = 0;
        for n in 0..self.slots.sound_boards() {
            // 두 장 다 시각을 맞춰야 하므로 건너뛰지 않는다
            if self.cards.mb[n].irq(self.cycles) {
                irq |= IRQ_MB;
            }
        }
        if self.slots.has(Card::Midi) && self.cards.midi.irq(self.cycles) {
            irq |= IRQ_MIDI;
        }
        if self.cards.mouse.irq != 0 {
            irq |= IRQ_MOUSE;
        }
        irq
    }
}

/// Z80 이 보는 메모리 (SoftCard 의 주소 바꾸기): CP/M 이 `$0000` 부터 이어진 RAM 을 쓰게 한다
struct SoftCard<'a>(&'a mut Hw);

/// Z80 주소 → Apple 주소
const fn apple_address(a: u16) -> u16 {
    match a >> 12 {
        0x0..=0xA => a + 0x1000,
        0xB..=0xD => a + 0x2000,
        0xE => a - 0x2000,
        _ => a & 0x0FFF,
    }
}

impl z80::Bus for SoftCard<'_> {
    fn read(&mut self, a: u16) -> u8 {
        self.0.read(apple_address(a))
    }
    fn write(&mut self, a: u16, v: u8) {
        self.0.write(apple_address(a), v);
    }
    // 카드에 포트는 없다
    fn input(&mut self, _: u16) -> u8 {
        0xFF
    }
    fn output(&mut self, _: u16, _: u8) {}
}

impl Machine {
    pub fn slots(&self) -> &Slots {
        &self.hw.slots
    }

    /// 카드를 바꿔 꽂는다. 없어진 드라이브의 디스크는 뺀다 (저장은 부르는 쪽이 먼저). 이어서 [`Self::power_on`]
    pub fn set_slots(&mut self, slots: Slots) {
        let slots = slots.sane(self.hw.system);
        self.hw.slots = slots;
        self.hw.cards.build(&slots);
        self.hw.cards.reset(self.hw.cycles, false);
        self.hw.cards.sat_bank = 0;
        self.cpu.irq = 0;
        for d in 0..4 {
            if !slots.has_drive(self.hw.system, d) {
                self.eject_disk(d);
                // 돌던 모터는 드라이브와 함께 없어진다
                if d < 2 { &mut self.hw.disk } else { &mut self.hw.disk_b }.motor = false;
            }
        }
        match slots.find(Card::HardDisk) {
            Some(slot) => self.hw.hdd.plug(slot as u8),
            // //c 의 하드 디스크는 카드가 아니라 SmartPort 라서 구성을 바꿔도 남는다
            None if !self.hw.system.is_iic() => self.hw.hdd = hdd::Card::new(),
            None => {}
        }
        if matches!(self.hw.system, super::System::II | super::System::Plus) && !slots.has(Card::LanguageCard) && !slots.has(Card::Saturn) {
            self.hw.lc_read = false;
        }
    }

    /// 시계 카드가 알려 줄 시각: 해, 달, 날, 시, 분, 초
    pub fn set_time(&mut self, time: [i32; 6]) {
        self.hw.cards.time = time;
    }

    /// 카드가 내보낸 글자를 가져간다. `port` 0 = 프린터, 1 = 직렬. 옮긴 수를 돌려준다
    pub fn take_printed(&mut self, port: usize, out: &mut [u8]) -> usize {
        self.hw.cards.out[port & 1].take(out)
    }

    /// 표시 줄이 끝날 때 (마우스 카드의 수직 귀선 인터럽트)
    pub(super) fn cards_vbl(&mut self) {
        if self.hw.slots.has(Card::Mouse) {
            self.hw.cards.mouse.vbl();
        }
    }

    /// Z80 이 버스를 쥔 동안 `until` 까지. Z80 은 2 MHz 라 두 클럭이 한 사이클
    pub(super) fn run_z80(&mut self, until: u64, io: &mut dyn BlockIo) {
        let mut z = core::mem::take(&mut self.hw.cards.z80);
        while self.hw.cards.z80_on && self.hw.cycles < until {
            let (at, half) = (self.hw.cycles, z.cycles / 2);
            z.step(&mut SoftCard(&mut self.hw));
            self.hw.cycles = at + z.cycles / 2 - half;
            if self.hw.hdd.pending {
                self.hw.hdd_run(io);
            }
        }
        self.hw.cards.z80 = z;
        self.cpu.cycles = self.hw.cycles;
    }

    pub(crate) fn write_cards(&self, w: &mut Writer<'_>) {
        self.hw.cards.write_state(&self.hw.slots, w);
    }

    /// 카드 상태. 처음 구성이면 읽을 것이 없고 카드만 리셋한다
    pub(crate) fn read_cards(&mut self, r: &mut Reader<'_>) {
        let slots = self.hw.slots;
        self.hw.cards.sat_bank = 0;
        self.hw.cards.read_state(&slots, r, self.hw.cycles);
    }
}

const _: () = assert!(LINES > super::HEIGHT && core::mem::size_of::<Cards>() < 2 << 20);

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::machine::System;
    use crate::nib::Order;
    use crate::slots::Place;
    use crate::state::STATE_MAX;
    use std::boxed::Box;
    use std::vec;
    use std::vec::Vec;

    fn big(f: fn()) {
        std::thread::Builder::new().stack_size(16 << 20).spawn(f).unwrap().join().unwrap();
    }

    fn with(system: System, cards: &[(Place, Card)]) -> Box<Machine> {
        let mut m = Box::new(Machine::new());
        m.set_system(system);
        let mut s = *m.slots();
        for &(at, c) in cards {
            assert!(s.plug(system, at, c), "{at:?} {c:?}");
        }
        m.set_slots(s);
        m.power_on();
        m
    }

    /// 한 번도 접근하지 않은 Phasor 도, Phasor 를 뺀 자리의 Mockingboard 도 상태 크기가 맞는다
    #[test]
    fn sound_board_kind_is_set_when_plugged() {
        let mut m = with(System::Plus, &[(Place::Slot(4), Card::Phasor)]);
        for card in [Card::Phasor, Card::Mockingboard, Card::Phasor] {
            let mut s = *m.slots();
            s.card[4] = card;
            m.set_slots(s);
            m.power_on();
            let mut out = std::vec![0; m.state_size()];
            assert_eq!(m.save_state(&mut out), Some(out.len()), "{card:?}");
            assert!(m.load_state(&out).is_ok(), "{card:?}");
        }
    }

    /// 6502 프로그램을 `$0300` 에서 몇 프레임
    fn run(m: &mut Machine, code: &[u8], frames: usize) {
        m.poke(0x300, code);
        m.set_pc(0x300);
        for _ in 0..frames {
            m.run_frame();
        }
    }

    /// 화면에 찍는 `$FDF0` 과 키를 읽는 `$FD1B` 가 있는 시험 ROM
    fn test_rom(m: &mut Machine) {
        let mut rom = vec![0x60u8; 0x3000];
        rom[0x2D1B..0x2D1E].copy_from_slice(&[0xA9, 0xC1, 0x60]);
        // 자동 시작 ROM 처럼 슬롯 7 부터 디스크 카드의 서명을 찾아 부팅
        #[rustfmt::skip]
        let scan = [
            0xA9, 0x00, 0x85, 0x00, 0xA9, 0xC8, 0x85, 0x01,
            0xC6, 0x01, 0xA5, 0x01, 0xC9, 0xC0, 0xF0, 0xFE,
            0xA0, 0x01, 0xB1, 0x00, 0xC9, 0x20, 0xD0, 0xF0,
            0xA0, 0x03, 0xB1, 0x00, 0xC9, 0x00, 0xD0, 0xE8,
            0xA0, 0x05, 0xB1, 0x00, 0xC9, 0x03, 0xD0, 0xE0,
            0x6C, 0x00, 0x00,
        ];
        rom[0x2A62..][..scan.len()].copy_from_slice(&scan);
        rom[0x2FFA..].copy_from_slice(&[0x62, 0xFA, 0x62, 0xFA, 0x62, 0xFA]);
        assert!(m.load_rom(&rom));
        m.power_on();
    }

    /// 섹터 0 이 `$0350` 에 X 를 적고 멈추는 디스크
    fn disk() -> Vec<u8> {
        let mut d = vec![0; 143_360];
        d[..7].copy_from_slice(&[0x01, 0x8E, 0x50, 0x03, 0x4C, 0x04, 0x08]);
        d
    }

    #[test]
    fn unplugged_disk_card_neither_loads_nor_boots() {
        big(|| {
            let mut m = with(System::Plus, &[]);
            test_rom(&mut m);
            assert!(m.insert_disk(0, &disk(), Order::Dos, false));
            m.power_on();
            for _ in 0..200 {
                m.run_frame();
            }
            assert_eq!(m.peek(0x350), 0x60);

            let mut s = *m.slots();
            assert!(s.plug(System::Plus, Place::Slot(6), Card::None));
            m.set_slots(s);
            assert!(!m.disk_loaded(0) && m.disk_active() == 0);
            assert!(!m.insert_disk(0, &disk(), Order::Dos, false));
            m.power_on();
            for _ in 0..200 {
                m.run_frame();
            }
            assert_ne!(m.peek(0x350), 0x60);
            // 빈 슬롯은 떠 있는 버스: 화면이 읽는 바이트
            m.hw.ram[0x400..0x800].fill(0xA5);
            for a in [0xC600, 0xC0E0, 0xC0EC, 0xC100, 0xC090] {
                let bus = m.hw.floating_bus();
                assert_eq!(m.hw.read(a), bus, "{a:04X}");
            }
        });
    }

    #[test]
    fn disk_card_works_in_another_slot() {
        big(|| {
            let mut m = with(System::Plus, &[(Place::Slot(5), Card::DiskII), (Place::Slot(6), Card::None)]);
            test_rom(&mut m);
            assert_eq!(m.slots().card[6], Card::None);
            assert!(m.insert_disk(0, &disk(), Order::Dos, false));
            m.power_on();
            for _ in 0..200 {
                m.run_frame();
            }
            assert_eq!(m.peek(0x350), 0x50);
        });
    }

    #[test]
    fn hard_disk_needs_its_card() {
        big(|| {
            let mut m = with(System::Enhanced, &[(Place::Slot(7), Card::None)]);
            assert!(!m.insert_hdd(0, 100, false));
            let mut m = with(System::Enhanced, &[(Place::Slot(2), Card::HardDisk)]);
            assert!(m.insert_hdd(0, 100, false));
            // ProDOS 가 찾는 서명
            assert_eq!([1, 3, 5].map(|i| m.hw.read(0xC200 + i)), [0x20, 0x00, 0x03]);
            assert_ne!([1, 3, 5].map(|i| m.hw.read(0xC700 + i)), [0x20, 0x00, 0x03]);
        });
    }

    #[test]
    fn removed_drive_takes_no_disk() {
        big(|| {
            let mut m = with(System::Plus, &[]);
            assert!(m.insert_disk(1, &disk(), Order::Dos, false));
            let mut s = *m.slots();
            s.drive[1] = false;
            m.set_slots(s);
            assert!(!m.disk_loaded(1) && !m.insert_disk(1, &disk(), Order::Dos, false));
            assert!(m.insert_disk(0, &disk(), Order::Dos, false));
        });
    }

    #[test]
    fn language_card_saturn_and_empty_slot_0() {
        big(|| {
            let fill = |m: &mut Machine, v: u8| {
                m.hw.read(0xC08B);
                m.hw.read(0xC08B);
                m.hw.write(0xD000, v);
                m.hw.write(0xE000, v);
            };
            let mut m = with(System::Plus, &[]);
            fill(&mut m, 0x5A);
            assert_eq!((m.hw.read(0xD000), m.hw.read(0xE000)), (0x5A, 0x5A));

            let mut m = with(System::Plus, &[(Place::Slot(0), Card::None)]);
            let rom = m.hw.read(0xE000);
            fill(&mut m, !rom);
            assert_eq!(m.hw.read(0xE000), rom);

            let mut m = with(System::Plus, &[(Place::Slot(0), Card::Saturn)]);
            let select = [0x84, 0x85, 0x86, 0x87, 0x8C, 0x8D, 0x8E, 0x8F];
            for (i, s) in select.into_iter().enumerate() {
                m.hw.read(0xC000 + s);
                fill(&mut m, i as u8 + 1);
            }
            for (i, s) in select.into_iter().enumerate() {
                m.hw.read(0xC000 + s);
                assert_eq!((m.hw.read(0xD000), m.hw.read(0xE000)), (i as u8 + 1, i as u8 + 1));
            }
        });
    }

    #[test]
    fn auxiliary_memory_follows_the_aux_slot() {
        big(|| {
            // 보조 메모리 읽고 쓰기
            let aux = |m: &mut Machine, bank: u8, v: Option<u8>| {
                m.hw.write(0xC073, bank);
                m.hw.write(0xC005, 0);
                m.hw.write(0xC003, 0);
                if let Some(v) = v {
                    m.hw.write(0x2000, v);
                }
                let got = m.hw.read(0x2000);
                m.hw.write(0xC004, 0);
                m.hw.write(0xC002, 0);
                got
            };
            let mut m = with(System::Enhanced, &[(Place::Aux, Card::RamWorks)]);
            for b in 0..16 {
                aux(&mut m, b, Some(b + 1));
            }
            for b in 0..16 {
                assert_eq!(aux(&mut m, b, None), b + 1);
            }
            assert_eq!(m.peek_aux(0x2000), 1);
            // 기본 카드는 뱅크가 없다
            let mut m = with(System::Enhanced, &[]);
            aux(&mut m, 0, Some(7));
            assert_eq!(aux(&mut m, 3, None), 7);
            // 카드를 빼면 쓴 것이 남지 않는다
            let mut m = with(System::Enhanced, &[(Place::Aux, Card::None)]);
            m.hw.ram[0x400..0x800].fill(0xA5);
            assert_ne!(aux(&mut m, 0, Some(7)), 7);
            assert_ne!(m.hw.ram[0x2000], 7);
        });
    }

    #[test]
    fn printer_and_serial_hand_over_text() {
        big(|| {
            let mut m = with(System::Plus, &[(Place::Slot(1), Card::Printer), (Place::Slot(2), Card::SuperSerial)]);
            test_rom(&mut m);
            let mut got = [0; 16];
            for (slot, port) in [(1u8, 0), (2, 1)] {
                // CSW 를 카드로 돌리고 두 글자를 찍는다. A 는 그대로여야 한다
                #[rustfmt::skip]
                run(&mut m, &[
                    0xA9, 0x00, 0x85, 0x36, 0xA9, 0xC0 + slot, 0x85, 0x37,
                    0xA9, 0xC8, 0x20, 0x20, 0x03, 0xA9, 0xC9, 0x20, 0x20, 0x03, 0x8D, 0x50, 0x03, 0x4C, 0x15, 0x03,
                    0, 0, 0, 0, 0, 0, 0, 0,
                    0x6C, 0x36, 0x00,
                ], 2);
                let n = m.take_printed(port, &mut got);
                assert_eq!(&got[..n], b"\xC8\xC9", "슬롯 {slot}");
                assert_eq!(m.peek(0x350), 0xC9);
                assert_eq!(m.take_printed(port, &mut got), 0);
            }
            // IN#2: 받은 글자가 없으면 키보드
            #[rustfmt::skip]
            run(&mut m, &[
                0xA9, 0x00, 0x85, 0x38, 0xA9, 0xC2, 0x85, 0x39, 0xA9, 0x00, 0x85, 0x28, 0xA9, 0x04, 0x85, 0x29,
                0x20, 0x20, 0x03, 0x8D, 0x51, 0x03, 0x4C, 0x16, 0x03, 0, 0, 0, 0, 0, 0, 0,
                0x6C, 0x38, 0x00,
            ], 2);
            assert_eq!((m.peek(0x351), m.peek(0x38)), (0xC1, 0x05));
        });
    }

    #[test]
    fn mouse_card_screen_holes_basic_and_interrupt() {
        big(|| {
            let mut m = with(System::Enhanced, &[(Place::Slot(4), Card::Mouse)]);
            assert_eq!([0x05, 0x07, 0x0B, 0x0C, 0xFB].map(|i| m.hw.read(0xC400 + i)), [0x38, 0x18, 0x01, 0x20, 0xD6]);
            let entry = |m: &mut Machine, f: u16| m.hw.read(0xC412 + f);
            let (set, read, init) = (entry(&mut m, 0), entry(&mut m, 2), entry(&mut m, 7));
            // INITMOUSE, SETMOUSE 1 다음 READMOUSE 를 되풀이
            let code = [0x20, init, 0xC4, 0xA9, 0x01, 0x20, set, 0xC4, 0x20, read, 0xC4, 0x90, 0xFB, 0x00];
            run(&mut m, &code, 1);
            assert!(m.mouse(300, 40, true));
            m.run_frame();
            m.run_frame();
            assert_eq!([0x47C, 0x57C, 0x4FC, 0x5FC, 0x7FC].map(|a| m.peek(a)), [44, 1, 40, 0, 1]);
            assert_eq!(m.peek(0x77C) & 0xC0, 0xC0);
            // 경계 (0~1023)
            m.mouse(5000, -900, false);
            m.run_frame();
            m.run_frame();
            assert_eq!([0x47C, 0x57C, 0x4FC, 0x5FC].map(|a| m.peek(a)), [0xFF, 3, 0, 0]);

            // 수직 귀선 인터럽트: SETMOUSE 9. 처리기는 $0340, SERVEMOUSE 가 C = 0 이면 센다
            let mut m = with(System::Plus, &[(Place::Slot(4), Card::Mouse)]);
            let mut rom = vec![0x60u8; 0x3000];
            rom[0x2A62..0x2A65].copy_from_slice(&[0x4C, 0x62, 0xFA]);
            rom[0x2FFA..].copy_from_slice(&[0x62, 0xFA, 0x62, 0xFA, 0x40, 0x03]);
            assert!(m.load_rom(&rom));
            m.power_on();
            let serve = entry(&mut m, 1);
            m.poke(0x340, &[0x48, 0x20, serve, 0xC4, 0xB0, 0x03, 0xEE, 0x60, 0x03, 0x68, 0x40]);
            m.poke(0x360, &[0]);
            run(&mut m, &[0xA9, 0x09, 0x20, set, 0xC4, 0x58, 0x4C, 0x06, 0x03], 10);
            assert!((9..=10).contains(&m.peek(0x360)), "{}", m.peek(0x360));

            // BASIC: 한 줄 읽기
            m.hw.cards.mouse.reset();
            m.mouse(123, 45, false);
            let line: Vec<u8> = (0..17).map(|_| m.hw.read(0xC0C9) & 0x7F).collect();
            assert_eq!(line, b"+00123,+00045,+4\r");
        });
    }

    #[test]
    fn clock_card_writes_prodos_string() {
        big(|| {
            let mut m = with(System::Enhanced, &[(Place::Slot(2), Card::Clock)]);
            assert_eq!([0, 2, 4, 6].map(|i| m.hw.read(0xC200 + i)), [0x08, 0x28, 0x58, 0x70]);
            // 2026-12-27 은 일요일
            m.set_time([2026, 12, 27, 9, 5, 59]);
            run(&mut m, &[0xA9, 0xA3, 0x20, 0x0B, 0xC2, 0x20, 0x08, 0xC2, 0x4C, 0x08, 0x03], 1);
            let s: Vec<u8> = (0..18).map(|i| m.peek(0x200 + i) & 0x7F).collect();
            assert_eq!(s, b"12,00,27,09,05,59\r");
        });
    }

    #[test]
    fn two_mockingboards_are_separate() {
        big(|| {
            let mut m = with(System::Plus, &[(Place::Slot(4), Card::Mockingboard), (Place::Slot(5), Card::Mockingboard)]);
            assert_eq!((m.hw.slots.card[4], m.hw.slots.card[5]), (Card::Mockingboard, Card::Mockingboard));
            // VIA 의 DDRA: 두 장이 따로 기억한다
            m.hw.write(0xC403, 0x0F);
            m.hw.write(0xC503, 0xF0);
            assert_eq!((m.hw.read(0xC403), m.hw.read(0xC503)), (0x0F, 0xF0));
        });
    }

    /// 화면 메모리와 펌웨어가 `$C800~$CDFF` 에 보이고, AN0 을 켜면 80칸 화면이 된다
    #[test]
    fn videx_card_shows_80_columns() {
        big(|| {
            let mut m = with(System::Plus, &[(Place::Slot(3), Card::Videx)]);
            let mut rom = [0u8; 1024];
            (rom[0], rom[0x300]) = (0x11, 0x33);
            let mut chars = [0u8; 2048];
            // 'A' 의 첫 줄은 모두 켜짐
            chars[0x41 * 16] = 0xFE;
            assert!(m.load_videx_rom(&rom) && m.load_videx_chars(&chars));
            assert_eq!((m.hw.read(0xC300), m.hw.read(0xC800)), (0x33, 0x11));
            // 둘째 쪽의 첫 글자
            m.hw.read(0xC0B4);
            m.hw.write(0xCC00, b'A');
            assert_eq!(m.hw.read(0xCC00), b'A');
            m.hw.read(0xC0B0);
            assert_eq!(m.hw.read(0xCC00), 0);
            // 시작 주소 512 = 둘째 쪽, 커서는 끔
            for (r, v) in [(12, 2), (13, 0), (10, 0x20)] {
                m.hw.write(0xC0B0, r);
                m.hw.write(0xC0B1, v);
            }
            m.hw.write(0xC051, 0);
            m.hw.write(0xC059, 0);
            m.poke(0x300, &[0x4C, 0x00, 0x03]);
            m.set_pc(0x300);
            m.run_frame();
            assert!(m.frame()[..7].iter().all(|&p| p == 15) && m.frame()[7] == 0);
            // $CFFF 를 건드리면 확장 ROM 이 빠진다
            m.hw.read(0xCFFF);
            assert_ne!(m.hw.read(0xC800), 0x11);
        });
    }

    /// 둘째 Disk II 카드의 드라이브 3·4 는 첫 카드와 따로
    #[test]
    fn two_disk_cards_hold_four_drives() {
        big(|| {
            let mut m = with(System::Plus, &[(Place::Slot(5), Card::DiskII)]);
            assert_eq!(m.hw.slots.disk_slot(), Some(6));
            let image = disk();
            for d in 0..4 {
                assert!(m.insert_disk(d, &image, Order::Dos, false), "{d}");
            }
            // 슬롯 5 의 모터·드라이브 2 고르기 → 드라이브 4
            m.hw.read(0xC0D9);
            m.hw.read(0xC0DB);
            assert_eq!(m.disk_active(), 8);
            m.eject_disk(3);
            assert!(m.disk_loaded(1) && !m.disk_loaded(3));
        });
    }

    /// Phasor 와 Mockingboard 를 함께: `$C0C1` 로 모드를 바꾸고, 판마다 따로
    #[test]
    fn phasor_beside_mockingboard() {
        let mut m = with(System::Plus, &[(Place::Slot(4), Card::Phasor), (Place::Slot(5), Card::Mockingboard)]);
        assert_eq!(m.hw.slots.sound_boards(), 2);
        m.hw.slot_io(0xC1, false, 0);
        // Phasor 모드의 VIA 1 = $C410: 포트 A 방향을 쓰고 되읽기
        m.hw.slot_write(0xC413, 0x5A);
        assert_eq!(m.hw.slot_rom(0xC413), 0x5A);
        m.hw.slot_write(0xC503, 0x21);
        assert_eq!((m.hw.slot_rom(0xC503), m.hw.slot_rom(0xC413)), (0x21, 0x5A));
        let mut state = [0; 0x20000];
        let n = m.save_state(&mut state).expect("상태");
        assert!(m.load_state(&state[..n]).is_ok());
        assert_eq!(m.hw.slot_rom(0xC413), 0x5A);
    }

    #[test]
    fn mockingboard_sounds_and_interrupts() {
        big(|| {
            let mut m = with(System::Plus, &[(Place::Slot(4), Card::Mockingboard)]);
            // AY 레지스터 r = v (첫째 VIA)
            let ay = |m: &mut Machine, r: u8, v: u8| {
                for (a, d) in [(1, r), (0, 7), (0, 4), (1, v), (0, 6), (0, 4)] {
                    m.hw.write(0xC400 + a, d);
                }
            };
            m.hw.write(0xC403, 0xFF);
            m.hw.write(0xC402, 0x07);
            for (r, v) in [(0, 0xFE), (1, 0), (7, 0x3E), (8, 15)] {
                ay(&mut m, r, v);
            }
            let mut out = [0i16; 2048];
            let mut sound = Vec::new();
            m.poke(0x300, &[0x4C, 0x00, 0x03]);
            m.set_pc(0x300);
            for _ in 0..60 {
                m.run_frame();
                let n = m.audio(&mut out);
                sound.extend_from_slice(&out[..n]);
            }
            // 1020484 / 16 / 254 = 251 Hz
            let tail = &sound[4800..];
            let mean = tail.iter().map(|&v| i64::from(v)).sum::<i64>() / tail.len() as i64;
            let ups = tail.windows(2).filter(|w| i64::from(w[0]) <= mean && i64::from(w[1]) > mean).count();
            let hz = ups * 48_000 / tail.len();
            assert!((246..=256).contains(&hz), "{hz} Hz");

            // 타이머 1 자유 달리기: 인터럽트가 6502 까지 온다
            let mut rom = vec![0x60u8; 0x3000];
            rom[0x2A62..0x2A65].copy_from_slice(&[0x4C, 0x62, 0xFA]);
            rom[0x2FFA..].copy_from_slice(&[0x62, 0xFA, 0x62, 0xFA, 0x40, 0x03]);
            assert!(m.load_rom(&rom));
            m.power_on();
            m.poke(0x340, &[0x2C, 0x04, 0xC4, 0xEE, 0x60, 0x03, 0x40]);
            m.poke(0x360, &[0]);
            #[rustfmt::skip]
            run(&mut m, &[
                0xA9, 0x40, 0x8D, 0x0B, 0xC4, 0xA9, 0xC0, 0x8D, 0x0E, 0xC4,
                0xA9, 0xFE, 0x8D, 0x04, 0xC4, 0xA9, 0x0F, 0x8D, 0x05, 0xC4, 0x58, 0x4C, 0x15, 0x03,
            ], 24);
            // 24 × 17030 / 4096 = 99.8
            assert!((98..=100).contains(&m.peek(0x360)), "{}", m.peek(0x360));
        });
    }

    #[test]
    fn z80_card_takes_and_returns_the_bus() {
        big(|| {
            let mut m = with(System::Plus, &[(Place::Slot(4), Card::Z80)]);
            // Z80 $0000 = Apple $1000: LD A,$42 / LD ($0100),A / LD ($F351),A / LD ($E400),A / JR $
            m.poke(0x1000, &[0x3E, 0x42, 0x32, 0x00, 0x01, 0x32, 0x51, 0xF3, 0x32, 0x00, 0xE4, 0x18, 0xFE]);
            // 6502: $C400 에 쓰면 멈춰 있다가 돌아와서 $0352 를 적음
            run(&mut m, &[0x8D, 0x00, 0xC4, 0xA9, 0x77, 0x8D, 0x52, 0x03, 0x4C, 0x08, 0x03], 2);
            assert_eq!((m.peek(0x1100), m.peek(0x351), m.peek(0x352)), (0x42, 0x42, 0x77));
            assert!(!m.hw.cards.z80_on);
            assert_eq!([0x0000, 0xA000, 0xB000, 0xC000, 0xD000, 0xE000, 0xF000].map(apple_address), [0x1000, 0xB000, 0xD000, 0xE000, 0xF000, 0xC000, 0x0000]);
        });
    }

    #[test]
    fn state_carries_the_cards() {
        big(|| {
            let mut m = with(System::Enhanced, &[(Place::Aux, Card::RamWorks), (Place::Slot(4), Card::Mockingboard), (Place::Slot(5), Card::Z80), (Place::Slot(2), Card::Mouse), (Place::Slot(1), Card::SuperSerial)]);
            m.hw.cards.rw[12345] = 99;
            m.hw.cards.rw_bank = 3;
            m.hw.write(0xC403, 0xFF);
            m.hw.cards.z80_on = true;
            m.hw.cards.z80.pc = 0x1234;
            m.mouse(7, 0, false);
            let mut saved = vec![0; STATE_MAX];
            let n = m.save_state(&mut saved).unwrap();
            let slots = *m.slots();

            // 처음 구성의 기계에 넣으면 구성까지 돌아온다
            let mut b = with(System::Enhanced, &[]);
            let mut plain = vec![0; STATE_MAX];
            let p = b.save_state(&mut plain).unwrap();
            assert_eq!(p, crate::state::STATE_SIZE_E);
            assert_eq!(b.load_state(&saved[..n]), Ok(()));
            assert_eq!(*b.slots(), slots);
            assert_eq!((b.hw.cards.rw[12345], b.hw.cards.rw_bank, b.hw.cards.z80.pc, b.hw.cards.z80_on), (99, 3, 0x1234, true));
            let mut again = vec![0; STATE_MAX];
            assert_eq!(b.save_state(&mut again), Some(n));
            let differ: Vec<usize> = (0..n).filter(|&i| again[i] != saved[i]).collect();
            assert_eq!(differ, [], "{p} 부터 구성");
            assert_eq!(b.hw.read(0xC403), 0xFF);
            // 구성이 없는 예전 상태는 처음 구성으로
            assert_eq!(b.load_state(&plain[..p]), Ok(()));
            assert_eq!(*b.slots(), Slots::standard(System::Enhanced));
            // 잘렸거나 있을 수 없는 구성
            assert!(b.load_state(&saved[..n - 1]).is_err());
            saved[p + 4] = 200;
            assert!(b.load_state(&saved[..n]).is_err());
        });
    }

    #[test]
    fn iic_ports_switch_off() {
        big(|| {
            let mut m = with(System::C, &[(Place::Slot(4), Card::None)]);
            assert!(!m.mouse(1, 1, false));
            m.hw.write(0xC098, 0xC1);
            assert_eq!(m.take_printed(0, &mut [0; 4]), 0);
            let mut m = with(System::C, &[(Place::Slot(1), Card::Builtin)]);
            assert!(m.mouse(1, 1, false));
            m.hw.write(0xC098, 0xC1);
            assert_eq!(m.take_printed(0, &mut [0; 4]), 1);
        });
    }

    #[test]
    fn iic_hard_disk_survives_a_slot_change() {
        let mut m = Box::new(Machine::new());
        m.set_system(System::CPlus);
        assert!(m.insert_hdd(0, 280, false));
        let mut slots = *m.slots();
        assert!(slots.plug(System::CPlus, Place::Slot(1), Card::None));
        m.set_slots(slots);
        assert!(m.hw.hdd.units[0].is_some());
    }
}
