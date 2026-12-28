// made in Kim.T.W. 수정일 : 2026-12-28
//! X86MSX 의 MIDI 창들(F9 전면창·믹서·곡 고르기)을 그대로 옮긴 것. 색만 X86APPLEII 에 맞춘다.
#![cfg_attr(not(test), no_std)]
#![allow(clippy::too_many_arguments, dead_code)]

extern crate a2_midi as msx_core;

pub mod browse_ui;
pub mod damage;
pub mod font;
#[path = "../../a2-shell/src/gunzip.rs"]
pub mod gunzip;
pub mod inputwin;
pub mod joyin;
pub mod lang;
pub mod midifront;
pub mod midilist;
pub mod midimix;
pub mod miditype;
pub mod mousein;
pub mod netsaved;
pub mod netwin;
pub mod ui_net;
pub mod wifiwin;
pub mod overlay;
pub mod pngdec;
pub mod status;
pub mod toolwin;
pub mod ui_mix;
pub mod uifont;
pub mod ui;
pub mod propwin;
pub mod shim;
pub mod sndsw;
pub mod sndsel;
pub mod midiguard;
pub mod midistat;
pub use shim::fx;
pub mod browse;
pub mod hddraw;
pub mod hardwin;
pub mod menu;
pub mod gameinfo;
pub mod mixwin;
pub mod romsets;
mod sha1;
