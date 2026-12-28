// made in Kim.T.W. 수정일 : 2026-12-27
//! X86APPLEII R 의 호스트에서 시험할 수 있는 부분: 키 바꾸기, 소리 쓰기, 소리 장치 고르기, 메뉴와 그리기.
//! `audio`·`spkfx`·`sndsel` 은 NEWmsx `shell` 에서 옮긴 것(하드웨어에 닿지 않는 계산).
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod vprodos;
pub mod audio;
pub mod cardio;
pub mod config;
pub mod disklist;
pub mod disktype;
pub mod gfx;
pub mod folders;
pub mod gsfile;
pub mod growview;
pub mod gsnv;
pub mod gunzip;
pub mod helpwin;
pub mod hdimage;
pub mod debugwin;
pub mod drivesound;
pub mod hotkeys;
pub mod jpegw;
pub mod joy;
pub mod keyedit;
pub mod keys;
pub mod machines;
pub mod menu;
pub mod newdisk;
pub mod paste;
pub mod png;
pub mod pngdec;
pub mod recent;
pub mod screen;
pub mod sndsel;
pub mod spkfx;
pub mod statefile;
pub mod tapelist;
pub mod tapewin;
pub mod sysview;
pub mod textbuf;
pub mod title;
pub mod uifont;
pub mod vidrec;
