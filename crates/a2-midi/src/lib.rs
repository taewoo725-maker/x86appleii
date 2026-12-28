// made in Kim.T.W. 수정일 : 2026-12-27
//! Apple II 의 MIDI 카드에 꽂는 음원: X86MSX 의 음원(`msx-synth`)과 읽기 진행자(`midiload`).
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub use msx_synth::{cm32p, cm64, gmsynth, gs, jv1080, la, level, mt32, mv30, sc55, sc88, sc8820, sc8850, sha256, xv3080};
pub mod midiload;
pub mod msx;
pub mod rack;
pub mod mididev;
pub mod smf;
