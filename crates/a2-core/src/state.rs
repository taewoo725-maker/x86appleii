// made in Kim.T.W. 수정일 : 2026-12-28
//! 상태 저장·불러오기: CPU, RAM, Language Card, 소프트 스위치, Disk II 컨트롤러를 바이트 묶음 하나로.
//! 디스크 **내용** 은 넣지 않는다 (X86APPLEII C 판과 같음: 파일 경로만 남기고 파일에서 다시 넣는다).
//! 그러므로 불러오기 전에 그때의 디스크를 먼저 넣고, 그다음 [`Machine::load_state`] 를 부른다.

use crate::laser;
use crate::cards::{self, Cards};
use crate::machine::{Machine, System};
use crate::slots::Slots;

const MAGIC: &[u8; 8] = b"A2CORE01";

/// ][+ 의 상태 크기
pub const STATE_SIZE: usize = 8 + 8 + 0xC000 + 0x4000 + 31 + 8 * 3 + 4 + 8 + 17 + 2 * 24;
/// //e 의 상태 크기 (보조 메모리와 스위치가 더해짐)
pub const STATE_SIZE_E: usize = STATE_SIZE + 0xC000 + 0x4000 + 16;
/// //c 의 상태 크기 (//e 에 스위치·마우스·직렬이 더해짐)
pub const STATE_SIZE_C: usize = STATE_SIZE_E + 32;
/// //c+ 의 상태 크기 (//c 에 가속기와 MIG RAM 이 더해짐)
pub const STATE_SIZE_CP: usize = STATE_SIZE_C + 32 + 0x800;
/// Laser 128 초기판의 상태 크기 (//c 의 것에 슬롯 자리와 속도가 더해짐)
pub const STATE_SIZE_LASER_ORIG: usize = STATE_SIZE_C + laser::STATE;
/// 그 밖의 Laser 128 (확장 RAM 1 MB 까지)
pub const STATE_SIZE_LASER: usize = STATE_SIZE_LASER_ORIG + laser::RAM;
/// 처음 구성이 아니면 뒤에 붙는 것: 표시, 슬롯 구성, 꽂힌 카드의 상태
const SLOT_MAGIC: &[u8; 4] = b"SLT1";
const SLOT_HEAD: usize = 4 + Slots::BYTES;
/// 둘째 Disk II 카드의 상태 크기 (두 장을 꽂았을 때만 본체 상태에 더해짐)
const DISK_B: usize = 17 + 2 * 24;
/// 있을 수 있는 가장 큰 상태
pub const STATE_MAX: usize = (if STATE_SIZE_LASER > STATE_SIZE_CP { STATE_SIZE_LASER } else { STATE_SIZE_CP }) + DISK_B + SLOT_HEAD + cards::STATE_MAX;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StateError {
    /// 상태가 아니거나 잘렸거나 다른 판
    Bad,
    /// 저장할 때와 ROM 이 다름
    OtherRom,
    /// 저장할 때와 메모리 크기가 다름 (IIgs)
    OtherMemory,
}

/// 차례로 쓰기 (크기는 부르는 쪽이 미리 확인)
pub(crate) struct Writer<'a> {
    pub(crate) out: &'a mut [u8],
    pub(crate) n: usize,
}

impl<'a> Writer<'a> {
    pub(crate) fn new(out: &'a mut [u8]) -> Self {
        Self { out, n: 0 }
    }
    pub(crate) fn bytes(&mut self, b: &[u8]) {
        self.out[self.n..self.n + b.len()].copy_from_slice(b);
        self.n += b.len();
    }
    pub(crate) fn u8(&mut self, v: u8) {
        self.bytes(&[v]);
    }
    pub(crate) fn flag(&mut self, v: bool) {
        self.u8(u8::from(v));
    }
    pub(crate) fn u16(&mut self, v: u16) {
        self.bytes(&v.to_le_bytes());
    }
    pub(crate) fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }
    pub(crate) fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }
}

pub(crate) struct Reader<'a> {
    pub(crate) data: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self { data }
    }
    pub(crate) fn bytes(&mut self, out: &mut [u8]) {
        let (a, b) = self.data.split_at(out.len());
        out.copy_from_slice(a);
        self.data = b;
    }
    fn array<const N: usize>(&mut self) -> [u8; N] {
        let mut a = [0; N];
        self.bytes(&mut a);
        a
    }
    pub(crate) fn u8(&mut self) -> u8 {
        self.array::<1>()[0]
    }
    pub(crate) fn flag(&mut self) -> bool {
        self.u8() != 0
    }
    pub(crate) fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.array())
    }
    pub(crate) fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.array())
    }
    pub(crate) fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.array())
    }
}

/// 필드마다 한 번만 적어 저장과 불러오기를 함께 하는 것 (IIgs). 짧은 자료를 불러오면 모자란 필드는 0
pub(crate) struct Fields<'a> {
    pub(crate) data: &'a mut [u8],
    pub(crate) n: usize,
    pub(crate) load: bool,
}

impl Fields<'_> {
    pub(crate) fn bytes(&mut self, b: &mut [u8]) {
        let at = &mut self.data[self.n..self.n + b.len()];
        if self.load { b.copy_from_slice(at) } else { at.copy_from_slice(b) }
        self.n += b.len();
    }
    pub(crate) fn u8(&mut self, v: &mut u8) {
        self.bytes(core::slice::from_mut(v));
    }
    pub(crate) fn flag(&mut self, v: &mut bool) {
        let mut b = u8::from(*v);
        self.u8(&mut b);
        *v = b != 0;
    }
    pub(crate) fn u16(&mut self, v: &mut u16) {
        let mut b = v.to_le_bytes();
        self.bytes(&mut b);
        *v = u16::from_le_bytes(b);
    }
    pub(crate) fn u32(&mut self, v: &mut u32) {
        let mut b = v.to_le_bytes();
        self.bytes(&mut b);
        *v = u32::from_le_bytes(b);
    }
    pub(crate) fn u64(&mut self, v: &mut u64) {
        let mut b = v.to_le_bytes();
        self.bytes(&mut b);
        *v = u64::from_le_bytes(b);
    }
    /// 이미 있는 [`Writer`]·[`Reader`] 짝을 쓰는 부속
    pub(crate) fn part<T>(&mut self, of: &mut T, size: usize, write: impl Fn(&T, &mut Writer<'_>), read: impl Fn(&mut T, &mut Reader<'_>)) {
        let at = &mut self.data[self.n..self.n + size];
        if self.load { read(of, &mut Reader { data: at }) } else { write(of, &mut Writer { out: at, n: 0 }) }
        self.n += size;
    }
}

impl Machine {
    /// 지금 기종·구성의 상태 크기
    pub fn state_size(&self) -> usize {
        self.base_size() + self.slots_size(self.slots())
    }

    /// 슬롯 구성이 차지하는 크기. 처음 구성이면 예전 상태와 똑같은 모양이다
    fn slots_size(&self, slots: &Slots) -> usize {
        if *slots == Slots::standard(self.system()) { 0 } else { Self::second_disk(slots) + SLOT_HEAD + Cards::state_size(slots) }
    }

    /// 상태가 만들어진 때의 슬롯 구성 (구성이 없는 예전 상태는 처음 구성). 크기가 안 맞으면 `None`
    pub fn state_slots(&self, data: &[u8]) -> Option<Slots> {
        if data.len() == self.base_size() {
            return Some(Slots::standard(self.system()));
        }
        // 둘째 Disk II 카드가 있으면 구성 표시가 그 상태만큼 뒤에 있다
        [0, DISK_B].into_iter().find_map(|extra| {
            let tail = data.get(self.base_size() + extra..)?;
            let (magic, rest) = tail.split_first_chunk::<4>()?;
            let slots = Slots::from_bytes(rest.first_chunk()?, self.system())?;
            // MIDI 카드의 상태를 넣기 전에 저장한 파일은 그만큼 짧다
            let old = if slots.has(crate::slots::Card::Midi) { crate::addon::Midi::STATE } else { 0 };
            let (size, len) = (self.slots_size(&slots), extra + tail.len());
            (magic == SLOT_MAGIC && Self::second_disk(&slots) == extra && (len == size || len + old == size)).then_some(slots)
        })
    }

    fn second_disk(slots: &Slots) -> usize {
        if slots.count(crate::slots::Card::DiskII) == 2 { DISK_B } else { 0 }
    }

    /// 구성에 매이지 않는 부분의 크기
    fn base_size(&self) -> usize {
        match self.system() {
            System::II | System::Plus => STATE_SIZE,
            System::C => STATE_SIZE_C,
            System::CPlus => STATE_SIZE_CP,
            System::Gs => STATE_SIZE,
            s if s.is_laser() => if self.laser_orig() { STATE_SIZE_LASER_ORIG } else { STATE_SIZE_LASER },
            _ => STATE_SIZE_E,
        }
    }

    /// 지금 상태를 `out` 에 쓰고 길이를 돌려준다. `out` 이 [`Self::state_size`] 보다 작으면 `None`
    pub fn save_state(&self, out: &mut [u8]) -> Option<usize> {
        let out = out.get_mut(..self.state_size())?;
        let mut w = Writer::new(out);
        w.bytes(MAGIC);
        w.u64(self.rom_print());
        self.write_body(&mut w);
        if self.slots_size(self.slots()) != 0 {
            w.bytes(SLOT_MAGIC);
            w.bytes(&self.slots().to_bytes());
            self.write_cards(&mut w);
        }
        debug_assert_eq!(w.n, self.state_size());
        Some(w.n)
    }

    /// 이 기계에 넣을 수 있는 상태인지 (디스크를 바꾸기 전에 확인)
    pub fn check_state(&self, data: &[u8]) -> Result<(), StateError> {
        if data.len() < 16 || &data[..8] != MAGIC {
            return Err(StateError::Bad);
        }
        if data[8..16] != self.rom_print().to_le_bytes() {
            return Err(StateError::OtherRom);
        }
        self.state_slots(data).map(|_| ()).ok_or(StateError::Bad)
    }

    /// 상태를 넣는다. 슬롯 구성도 그때의 것이 된다. 실패하면 기계는 그대로다
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), StateError> {
        self.check_state(data)?;
        let mut r = Reader::new(&data[16..]);
        let slots = self.state_slots(data).ok_or(StateError::Bad)?;
        if slots != *self.slots() {
            self.set_slots(slots);
        }
        self.read_body(&mut r);
        if data.len() > self.base_size() {
            r.bytes(&mut [0; SLOT_HEAD]);
        }
        self.read_cards(&mut r);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::machine::System;
    use std::boxed::Box;
    use std::vec;

    fn booted() -> Box<Machine> {
        let mut m = Box::new(Machine::new());
        m.power_on();
        for _ in 0..60 {
            m.run_frame();
        }
        m
    }

    fn typed(m: &mut Machine, s: &str) {
        for c in s.bytes() {
            m.key(c);
        }
        for _ in 0..150 {
            m.run_frame();
        }
    }

    /// 저장 → 다른 일 → 불러오기 뒤에 같은 입력을 주면 같은 화면·소리·상태가 나온다
    #[test]
    fn save_and_load_replay() {
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(|| {
                let mut m = booted();
                typed(&mut m, "10 PRINT 1234\r");
                let mut saved = vec![0; STATE_SIZE];
                assert_eq!(m.save_state(&mut saved), Some(STATE_SIZE));
                typed(&mut m, "RUN\r");
                let mut first = vec![0; STATE_SIZE];
                m.save_state(&mut first);
                let frame = *m.frame();

                typed(&mut m, "NEW\rHGR\r");
                assert_eq!(m.load_state(&saved), Ok(()));
                typed(&mut m, "RUN\r");
                let mut second = vec![0; STATE_SIZE];
                m.save_state(&mut second);
                assert!(first == second);
                assert!(frame == *m.frame());

                // 새로 켠 기계에 넣어도 같다
                let mut n = booted();
                n.load_state(&saved).unwrap();
                typed(&mut n, "RUN\r");
                assert!(frame == *n.frame());
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// //e: 보조 메모리까지 되돌아오고 ][+ 상태는 넣지 않는다
    #[test]
    fn iie_state_holds_aux_memory() {
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(|| {
                let mut m = booted();
                let mut plus = vec![0; STATE_SIZE];
                m.save_state(&mut plus);
                m.set_system(System::Enhanced);
                m.power_on();
                // 80STORE 켜고 PAGE2 로 보조 메모리의 $400 에 쓰기
                let code = [0x8D, 0x01, 0xC0, 0xAD, 0x55, 0xC0, 0xA9, 0xC1, 0x8D, 0x00, 0x04, 0x4C, 0x0B, 0x03];
                m.poke(0x300, &code);
                m.cpu.pc = 0x300;
                m.run_frame();
                assert_eq!(m.peek_aux(0x400), 0xC1);
                let mut saved = vec![0; STATE_SIZE_E];
                assert_eq!(m.save_state(&mut saved), Some(STATE_SIZE_E));
                m.power_on();
                assert_ne!(m.peek_aux(0x400), 0xC1);
                assert_eq!(m.load_state(&saved), Ok(()));
                assert_eq!(m.peek_aux(0x400), 0xC1);
                assert_eq!(m.load_state(&plus), Err(StateError::OtherRom));
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn rejects_bad_and_other_rom() {
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(|| {
                let mut m = booted();
                let mut saved = vec![0; STATE_SIZE];
                m.save_state(&mut saved);
                assert_eq!(m.save_state(&mut [0; 16]), None);
                assert_eq!(m.load_state(&saved[..STATE_SIZE - 1]), Err(StateError::Bad));
                assert!(m.load_disk_rom(&[0; 256]));
                assert_eq!(m.load_state(&saved), Err(StateError::OtherRom));
                saved[0] = 0;
                assert_eq!(m.load_state(&saved), Err(StateError::Bad));
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn two_disk_cards_save_and_load() {
        use crate::slots::{Card, Place, Slots};
        let mut m = booted();
        m.set_system(System::E);
        let mut slots = Slots::standard(System::E);
        assert!(slots.plug(System::E, Place::Slot(5), Card::DiskII));
        assert_eq!(slots.count(Card::DiskII), 2);
        m.set_slots(slots);
        let mut a = vec![0; STATE_MAX];
        let n = m.save_state(&mut a).expect("저장");
        assert_eq!(n, m.state_size());
        m.set_slots(Slots::standard(System::E));
        m.load_state(&a[..n]).expect("불러오기");
        assert_eq!(*m.slots(), slots);
        let mut b = vec![0; STATE_MAX];
        assert_eq!(m.save_state(&mut b), Some(n));
    }

    #[test]
    fn midi_card_state_round_trip_and_old_files() {
        let mut m = booted();
        let mut slots = *m.slots();
        slots.card[2] = crate::slots::Card::Midi;
        m.set_slots(slots);
        assert!(m.slots().has(crate::slots::Card::Midi));
        let mut a = vec![0; STATE_MAX];
        let n = m.save_state(&mut a).unwrap();
        assert_eq!(m.load_state(&a[..n]), Ok(()));
        // 옛 파일: MIDI 칸이 없다
        assert_eq!(m.load_state(&a[..n - crate::addon::Midi::STATE]), Ok(()));
        assert_eq!(m.load_state(&a[..n - 1]), Err(StateError::Bad));
    }
}
