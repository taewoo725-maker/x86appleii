// made in Kim.T.W. 수정일 : 2026-12-12
//! SC-8820 을 GS 음원 자리([`GsSynth`])에 꽂는 껍데기: 32 kHz 로 도는 보드를 48 kHz 로 바꿔 주고(거르는 변환, [`crate::resample`]) 24비트 소리를 16비트로 줄인다.
//! gearmulator `88emu` 의 `boards/sc8820.cpp` 이식(GPL-3.0)을 감싼다.
//! 롬(CPU 64 KiB · 프로그램 2 MiB · 웨이브 16 MiB + 8 MiB)은 호출 쪽이 끝까지 들고 있다가 빌려 준다 (`'static`).

use super::board::{BoardRoms, Button, Sc8820, SAMPLE_RATE};
use crate::gs::GsSynth;
use crate::sc8850::par::ParRun;

/// 32 kHz → 48 kHz 한 표본이 32 kHz 표본을 얼마나 먹나 (16.16 고정소수점)
const STEP: u32 = ((SAMPLE_RATE as u64) << 16) as u32 / 48_000;
const GS_RESET: [u8; 11] = [0xF0, 0x41, 0x10, 0x42, 0x12, 0x40, 0x00, 0x7F, 0x00, 0x41, 0xF7];

/// 롬으로 도는 SC-8820
pub struct Sc8820Synth {
    board: Sc8820,
    cpu: &'static [u8],
    program: &'static [u8],
    wave0: &'static [u8],
    wave1: &'static [u8],
    ready: bool,
    frac: u32,
    prev: [i32; 2],
    cur: [i32; 2],
    steps: u32,
    /// 48 kHz 변환기 (2026-12-12 선형 보간 → 거르는 변환, [`crate::resample`])
    rs: crate::resample::Resampler,
    /// 앞 단추 판 (바뀐 단추만 핀에 넣으려고)
    btn: u32,
    /// 앞 표본의 LSP 와 이번 표본의 XP 목소리 준비를 두 코어에 나눌 길 (`None` 이면 혼자 차례로 — 소리는 같다)
    par: Option<&'static (dyn ParRun + Sync)>,
}

/// 전면창 단추 판의 SC-8820 단추 비트 (88emu `sc8820.cpp` 와 같음): 0 = INST MAP (PE6), 1 = VOLUME 누르기 = PREVIEW (PE7) — 2026-12-12
pub const BTN_INST_MAP: u8 = 0;
/// VOLUME 손잡이 누르기 (견본 음)
pub const BTN_VOLUME_PUSH: u8 = 1;

impl Default for Sc8820Synth {
    fn default() -> Self {
        Self::new()
    }
}

impl Sc8820Synth {
    /// 꺼진 상태
    pub const fn new() -> Self {
        Self {
            board: Sc8820::new(),
            cpu: &[],
            program: &[],
            wave0: &[],
            wave1: &[],
            ready: false,
            frac: 0,
            prev: [0; 2],
            cur: [0; 2],
            steps: 0,
            rs: crate::resample::Resampler::new(),
            btn: 0,
            par: None,
        }
    }

    /// LSP 와 XP 목소리 준비를 나란히 돌릴 길을 끼운다 (`None` 이면 혼자). 소리는 비트까지 같다. 껍데기가 일꾼 풀로 만든 [`ParRun`] 을 준다.
    pub fn set_par(&mut self, par: Option<&'static (dyn ParRun + Sync)>) {
        self.par = par;
    }

    /// 롬을 물리고 전원을 켠다. 크기가 틀리면 `false` (CPU 64 KiB · 프로그램 2 MiB · 웨이브0 16 MiB · 웨이브1 8 MiB).
    pub fn start(
        &mut self,
        cpu: &'static [u8],
        program: &'static [u8],
        wave0: &'static [u8],
        wave1: &'static [u8],
    ) -> bool {
        let roms = BoardRoms::new(cpu, program, wave0, wave1);
        if !roms.sizes_ok() {
            return false;
        }
        self.cpu = cpu;
        self.program = program;
        self.wave0 = wave0;
        self.wave1 = wave1;
        if !self.board.setup(&roms) {
            return false;
        }
        self.ready = true;
        self.frac = 0;
        self.prev = [0; 2];
        self.cur = [0; 2];
        self.steps = 0;
        self.rs.design(SAMPLE_RATE);
        true
    }

    fn pull(&mut self) {
        let roms = BoardRoms::new(self.cpu, self.program, self.wave0, self.wave1);
        let (l, r) = match self.par {
            Some(p) => self.board.render_sample_par(&roms, p),
            None => self.board.render_sample(&roms),
        };
        self.steps = self.steps.wrapping_add(1);
        self.prev = self.cur;
        self.cur = [(l >> 8).clamp(-32767, 32767), (r >> 8).clamp(-32767, 32767)];
        self.rs.push(self.cur[0], self.cur[1]);
    }

    /// 앞면 램프 16비트 (원본 `leds()`)
    pub fn leds(&self) -> u16 {
        self.board.leds()
    }
}

impl GsSynth for Sc8820Synth {
    fn ready(&self) -> bool {
        self.ready
    }

    fn midi(&mut self, b: u8) {
        if self.ready {
            self.board.usb_midi_in0(&[b]);
        }
    }

    fn reset(&mut self) {
        for b in GS_RESET {
            self.midi(b);
        }
    }

    fn render(&mut self, l: &mut [i32], r: &mut [i32]) {
        let n = l.len().min(r.len());
        for i in 0..n {
            if !self.ready {
                l[i] = 0;
                r[i] = 0;
                continue;
            }
            self.frac = self.frac.wrapping_add(STEP);
            while self.frac >= 0x10000 {
                self.frac -= 0x10000;
                self.pull();
            }
            (l[i], r[i]) = self.rs.out(self.frac);
        }
    }

    fn model_name(&self) -> &'static str {
        "SC-8820"
    }

    fn close(&mut self) {
        self.ready = false;
    }

    fn steps(&self) -> u32 {
        self.steps
    }

    fn voices(&self) -> Option<u8> {
        Some(self.board.active_voices())
    }

    fn par(&self) -> Option<&'static (dyn ParRun + Sync)> {
        self.par
    }

    fn set_buttons(&mut self, mask: u32) {
        // 0 번은 전원이 아니라 INST MAP (이 기종에는 전원 단추 입력이 없음)
        let changed = (mask ^ self.btn) & 3;
        self.btn = mask & 3;
        if !self.ready || changed == 0 {
            return;
        }
        for (bit, b) in [(BTN_INST_MAP, Button::InstMap), (BTN_VOLUME_PUSH, Button::VolumePush)] {
            if changed & (1 << bit) != 0 {
                self.board.set_button(b, mask & (1 << bit) != 0);
            }
        }
    }
}

impl core::fmt::Debug for Sc8820Synth {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Sc8820Synth").field("ready", &self.ready).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// 진짜 롬으로 48 kHz 껍데기가 켜지고 노트에 소리가 나는지 (롬이 없으면 건너뜀)
    #[test]
    fn synth_48k_boot_and_note() {
        let d = Path::new("H:/msx/NEWmsx/MIDI관련 ROM,패널/sc8820");
        let (Ok(cpu), Ok(prog), Ok(w0), Ok(w1)) = (
            std::fs::read(d.join("sc8820_internal.bin")),
            std::fs::read(d.join("sc8820_program_2000-11-28.bin")),
            std::fs::read(d.join("sc8820_wave0.bin")),
            std::fs::read(d.join("sc8820_wave1.bin")),
        ) else {
            return;
        };
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                let cpu: &'static [u8] = std::vec::Vec::leak(cpu);
                let prog: &'static [u8] = std::vec::Vec::leak(prog);
                let w0: &'static [u8] = std::vec::Vec::leak(w0);
                let w1: &'static [u8] = std::vec::Vec::leak(w1);
                let mut s = std::boxed::Box::new(Sc8820Synth::new());
                assert!(!s.start(&cpu[1..], prog, w0, w1));
                assert!(s.start(cpu, prog, w0, w1));
                assert_eq!(s.model_name(), "SC-8820");
                let (mut l, mut r) = ([0i32; 512], [0i32; 512]);
                for _ in 0..300 {
                    s.render(&mut l, &mut r);
                }
                s.reset();
                for _ in 0..130 {
                    s.render(&mut l, &mut r);
                }
                for &x in &[0x90u8, 0x3c, 0x7f] {
                    s.midi(x);
                }
                let mut peak = 0i32;
                for _ in 0..200 {
                    s.render(&mut l, &mut r);
                    peak = l.iter().chain(r.iter()).fold(peak, |p, &x| p.max(x.abs()));
                }
                std::println!("8820 synth peak {peak}");
                assert!(peak > 300 && peak <= 32767, "peak {peak}");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// INST MAP 단추를 누르면 맵 램프가 바뀌고, VOLUME 누르기(PREVIEW)는 MIDI 없이 견본 음을 낸다 (진짜 롬, 없으면 건너뜀, 2026-12-12)
    #[test]
    fn inst_map_and_volume_push_buttons() {
        let d = Path::new("H:/msx/NEWmsx/MIDI관련 ROM,패널/sc8820");
        let (Ok(cpu), Ok(prog), Ok(w0), Ok(w1)) = (
            std::fs::read(d.join("sc8820_internal.bin")),
            std::fs::read(d.join("sc8820_program_2000-11-28.bin")),
            std::fs::read(d.join("sc8820_wave0.bin")),
            std::fs::read(d.join("sc8820_wave1.bin")),
        ) else {
            return;
        };
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                let cpu: &'static [u8] = std::vec::Vec::leak(cpu);
                let prog: &'static [u8] = std::vec::Vec::leak(prog);
                let w0: &'static [u8] = std::vec::Vec::leak(w0);
                let w1: &'static [u8] = std::vec::Vec::leak(w1);
                let mut s = std::boxed::Box::new(Sc8820Synth::new());
                assert!(s.start(cpu, prog, w0, w1));
                let (mut l, mut r) = ([0i32; 480], [0i32; 480]);
                let mut run = |s: &mut Sc8820Synth, blocks: u32| {
                    let mut peak = 0i32;
                    for _ in 0..blocks {
                        s.render(&mut l, &mut r);
                        peak = l.iter().chain(r.iter()).fold(peak, |p, &x| p.max(x.abs()));
                    }
                    peak
                };
                run(&mut s, 500);
                let quiet = run(&mut s, 50);
                // PREVIEW: 0.15 초 누르고 떼면 견본 음
                s.set_buttons(1 << BTN_VOLUME_PUSH);
                let a = run(&mut s, 15);
                s.set_buttons(0);
                let peak = a.max(run(&mut s, 100));
                std::println!("8820 조용 {quiet} → PREVIEW {peak}");
                assert!(peak > 300 && peak > quiet * 4, "PREVIEW 소리 {peak} (조용 {quiet})");
                run(&mut s, 200);
                // INST MAP: 누르면 램프가 바뀜
                let before = s.leds();
                s.set_buttons(1 << BTN_INST_MAP);
                run(&mut s, 15);
                s.set_buttons(0);
                run(&mut s, 40);
                std::println!("8820 램프 {before:#06x} → {:#06x}", s.leds());
                assert_ne!(s.leds(), before, "INST MAP 램프 그대로");
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
