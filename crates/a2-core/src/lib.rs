// made in Kim.T.W. 수정일 : 2026-12-27
//! X86APPLEII R 의 Apple II 본체. 하드웨어(PC)에 닿지 않는 계산만 있어 호스트에서 시험한다.
#![no_std]
#![forbid(unsafe_code)]

mod bootrom;
mod cards;
pub mod cpu;
pub mod disasm;
pub mod disk2;
pub mod ensoniq;
pub mod font;
pub mod hdd;
pub mod iigs;
pub mod iigs_dev;
mod iic;
pub mod laser;
pub mod machine;
mod mockingboard;
pub mod nib;
mod smartport;
pub mod sony;
pub mod slots;
pub mod state;
pub mod tape;
pub mod video;
mod videx;
mod addon;
pub mod uthernet;
pub mod w65816;
pub mod woz;
pub mod z80;
