// made in Kim.T.W. 수정일 : 2026-12-27
//! MIDI 음원 엔진의 자리 잡기 (X86MSX `shell` 의 `MidiAlloc` 을 옮김).

use hal::BspToken;

pub struct MidiAlloc<'a>(pub &'a BspToken);

impl a2_midi::midiload::Alloc for MidiAlloc<'_> {
    fn bytes(&mut self, n: usize) -> Option<&'static mut [u8]> {
        hal::uefi::alloc_pages(self.0, n, false)
    }

    /// 큰 `Synth`(약 1.4 MiB)를 새 자리에 만든다 — 값이 스택을 한 번 지나가므로 이 함수만 큰 틀을 쓰게 따로 둠 (스택 8 MiB)
    #[inline(never)]
    fn mt32(&mut self) -> Option<&'static mut a2_midi::mt32::Synth> {
        let mem = hal::uefi::alloc_pages(
            self.0,
            core::mem::size_of::<a2_midi::mt32::Synth>() + 4096,
            false,
        )?;
        hal::place::place(mem, a2_midi::mt32::Synth::new()).ok()
    }

    /// LA 실기 보드(약 2 MiB)를 새 자리에 만든다 — 값이 스택을 한 번 지나가므로 따로 둠
    #[inline(never)]
    fn la(&mut self) -> Option<&'static mut a2_midi::la::unit::LaUnit> {
        let mem = hal::uefi::alloc_pages(
            self.0,
            core::mem::size_of::<a2_midi::la::unit::LaUnit>() + 4096,
            false,
        )?;
        hal::place::place(mem, a2_midi::la::unit::LaUnit::new()).ok()
    }

    /// CM-32P 보드(약 1.2 MiB)를 새 자리에 만든다 — `new` 가 `const` 라도 값이 스택을 한 번 지나가므로 이 함수만 큰 틀을 쓰게 따로 둠
    #[inline(never)]
    fn cm32p(&mut self) -> Option<&'static mut a2_midi::cm32p::board::Cm32p> {
        let mem = hal::uefi::alloc_pages(
            self.0,
            core::mem::size_of::<a2_midi::cm32p::board::Cm32p>() + 4096,
            false,
        )?;
        hal::place::place(mem, a2_midi::cm32p::board::Cm32p::new()).ok()
    }

    /// SC-8820 엔진(약 1.4 MiB)을 새 자리에 만든다 — SC-8850 과 같은 길
    #[inline(never)]
    fn sc8820(&mut self) -> Option<&'static mut a2_midi::sc8820::synth::Sc8820Synth> {
        let mem = hal::uefi::alloc_pages(
            self.0,
            core::mem::size_of::<a2_midi::sc8820::synth::Sc8820Synth>() + 4096,
            false,
        )?;
        hal::place::place(mem, a2_midi::sc8820::synth::Sc8820Synth::new()).ok()
    }

    /// JV-1080 엔진을 새 자리에 만든다 — SC-8850 과 같은 길 (XP 하나라 나눌 길은 없음)
    #[inline(never)]
    fn jv1080(&mut self) -> Option<&'static mut a2_midi::jv1080::synth::Jv1080Synth> {
        let mem = hal::uefi::alloc_pages(
            self.0,
            core::mem::size_of::<a2_midi::jv1080::synth::Jv1080Synth>() + 4096,
            false,
        )?;
        hal::place::place(mem, a2_midi::jv1080::synth::Jv1080Synth::new()).ok()
    }

    /// XV-3080 엔진을 새 자리에 만든다 — SC-8850 과 같은 길 (XP 두 칩의 목소리 준비를 짝 도우미와 나눌 길을 끼움, 일꾼이 남을 때만 실제로 나뉨 — 소리는 같음)
    #[inline(never)]
    fn xv3080(&mut self) -> Option<&'static mut a2_midi::xv3080::synth::Xv3080Synth> {
        let mem = hal::uefi::alloc_pages(
            self.0,
            core::mem::size_of::<a2_midi::xv3080::synth::Xv3080Synth>() + 4096,
            false,
        )?;
        hal::place::place(mem, a2_midi::xv3080::synth::Xv3080Synth::new()).ok()
    }

    /// XV-3080 을 일꾼에서 켜는 일 자리 (맡긴 동안 움직이지 않게 따로 잡음 — 작음)
    fn xv_boot(&mut self) -> Option<&'static mut a2_midi::midiload::XvBoot> {
        let mem = hal::uefi::alloc_pages(self.0, core::mem::size_of::<a2_midi::midiload::XvBoot>() + 4096, false)?;
        hal::place::place(mem, a2_midi::midiload::XvBoot::new()).ok()
    }

    /// MV-30 엔진을 새 자리에 만든다 (가벼움 — 나눌 길 없음)
    #[inline(never)]
    fn mv30(&mut self) -> Option<&'static mut a2_midi::mv30::synth::Mv30Synth> {
        let mem = hal::uefi::alloc_pages(
            self.0,
            core::mem::size_of::<a2_midi::mv30::synth::Mv30Synth>() + 4096,
            false,
        )?;
        hal::place::place(mem, a2_midi::mv30::synth::Mv30Synth::new()).ok()
    }

    /// SC-8850 엔진(약 3 MiB)을 새 자리에 만든다 — 값이 스택을 한 번 지나가므로(최대 몇 장) 스택은 40 MiB (`STACK`)
    #[inline(never)]
    fn sc8850(&mut self) -> Option<&'static mut a2_midi::sc8850::synth::Sc8850Synth> {
        let mem = hal::uefi::alloc_pages(
            self.0,
            core::mem::size_of::<a2_midi::sc8850::synth::Sc8850Synth>() + 4096,
            false,
        )?;
        hal::place::place(mem, a2_midi::sc8850::synth::Sc8850Synth::new()).ok()
    }

    /// SC-88Pro 엔진(약 2 MiB)을 새 자리에 만든다 — SC-88 과 같은 길
    #[inline(never)]
    fn sc88pro(&mut self) -> Option<&'static mut a2_midi::sc88::synth::Sc88ProSynth> {
        let mem = hal::uefi::alloc_pages(
            self.0,
            core::mem::size_of::<a2_midi::sc88::synth::Sc88ProSynth>() + 4096,
            false,
        )?;
        hal::place::place(mem, a2_midi::sc88::synth::Sc88ProSynth::new()).ok()
    }

    /// SC-88 엔진(약 2 MiB)을 새 자리에 만든다 — CM-32P 와 같은 길 (값이 스택을 한 번 지나가므로 이 함수만 큰 틀을 쓰게 따로 둠)
    #[inline(never)]
    fn sc88(&mut self) -> Option<&'static mut a2_midi::sc88::synth::Sc88Synth> {
        let mem = hal::uefi::alloc_pages(
            self.0,
            core::mem::size_of::<a2_midi::sc88::synth::Sc88Synth>() + 4096,
            false,
        )?;
        hal::place::place(mem, a2_midi::sc88::synth::Sc88Synth::new()).ok()
    }

    #[allow(unsafe_code)] // 4.7 MiB `Sc55` 를 스택에 만들지 않으려고 0 으로 채운 페이지를 그대로 그 값으로 봄 (0 바이트가 유효한 바깥 크레이트 구조체)
    fn sc55(&mut self) -> Option<&'static mut a2_midi::sc55::Sc55> {
        let mem = hal::uefi::alloc_pages(
            self.0,
            core::mem::size_of::<a2_midi::sc55::Sc55>() + 4096,
            false,
        );
        let Some(mem) = mem else {
            crate::diag_note(format_args!("midi: cannot allocate the SC-55 memory"));
            return None;
        };
        // SAFETY: alloc_pages 는 4 KiB 정렬·0 으로 채운 새 영역(크기 충분)을 준다 — 0 바이트는 `Sc55` 의 모든 필드에 유효한 값이고, 나머지 두 필드는 `init_zeroed` 가 맞춘다.
        // (`Sc55::new()` 를 값으로 넘기면 4.7 MiB 가 스택을 지나가므로 이 길로.) 끝까지 안 돌려준다.
        let e = unsafe { &mut *mem.as_mut_ptr().cast::<a2_midi::sc55::Sc55>() };
        e.init_zeroed();
        Some(e)
    }
}
