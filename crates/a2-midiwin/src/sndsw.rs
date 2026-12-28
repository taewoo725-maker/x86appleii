// made in Kim.T.W. 수정일 : 2026-12-27
//! 설정 창 소리 탭의 음원 스위치 (9.0.23 `fe_extdev.inc` 의 `snd_sws`·`snd_sw_set_value`·`snd_fmt_set`·`snd_sw_apply` 와 `fe.c` 의 딥스위치 칸).
//!
//! 칸 값: MSX 포트 장치(MSX-MUSIC·MSX-AUDIO·MoonSound·Dual PSG·Joyrex·Makoto·FM Towns)는 0 따름(AUTO) · 1 끔 · 2 켬 (설정에 저장),
//! 나머지(카트리지·내장 음원·MIDI)는 믹서 음소거, 스테레오는 믹서의 스테레오. 메모리·롬이 필요한 일은 [`Host`] 가 한다 (장치 접근이 없어 호스트에서 시험).

/// 칸 번호 ([`View`] 의 차례)
pub const MUSIC: usize = 0;

pub const AUDIO: usize = 1;

/// X86 사운드팩 전체 (MSX-MUSIC 은 빼고 다섯)
pub const PACK: usize = 2;

pub const MOON: usize = 3;

pub const DUAL: usize = 4;

pub const JOY: usize = 5;

pub const MAKOTO: usize = 6;

pub const PSG2: usize = 7;

pub const SCC: usize = 8;

pub const SFG: usize = 9;

pub const MMX: usize = 10;

pub const PCM: usize = 11;

pub const FMT: usize = 12;

pub const MIDI: usize = 13;

pub const STEREO: usize = 14;

pub const N: usize = 15;

/// FM 음원 엔진 이름 (설정 `OpllEngine`·`AudioEngine` 의 번호, 0 = 기본)
pub const OPLL_ENGINES: [&str; 2] = ["emu2413", "Nuked OPLL"];

pub const AUDIO_ENGINES: [&str; 1] = ["emu8950"];

/// 칸 하나의 지금 모습
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellView {
    /// 0 따름(AUTO)·섞임 · 1 끔 · 2 켬
    pub st: u8,
    /// 지금 실제로 켜져 있는가
    pub on: bool,
    /// 이 기종에서 쓸 수 있는가 (아니면 흐림)
    pub present: bool,
}

pub type View = [CellView; N];

/// AUTO(따름)가 있는 칸인가
pub const fn can_follow(cell: usize) -> bool {
    matches!(cell, MUSIC | AUDIO | MOON | DUAL | JOY | MAKOTO | FMT)
}

/// 장치 칸 → 장치
pub const fn dev_of(cell: usize) -> Option<SndDev> {
    Some(match cell {
        MUSIC => SndDev::MsxMusic,
        AUDIO => SndDev::MsxAudio,
        MOON => SndDev::Moon,
        DUAL => SndDev::DualPsg,
        JOY => SndDev::Joyrex,
        MAKOTO => SndDev::Makoto,
        _ => return None,
    })
}

/// 설정의 스위치 자리 (`Settings::snd_sw` — [`SndDev::ALL`] 차례)
use crate::shim::msx::{Ch, SndDev};
use crate::lang::S;

const fn at(d: SndDev) -> usize {
    match d {
        SndDev::Moon => 0,
        SndDev::DualPsg => 1,
        SndDev::Joyrex => 2,
        SndDev::Makoto => 3,
        SndDev::MsxMusic => 4,
        SndDev::MsxAudio => 5,
    }
}

/// 믹서 음소거를 쓰는 칸의 채널
const fn mix_ch(cell: usize) -> Option<Ch> {
    Some(match cell {
        SCC => Ch::Scc,
        SFG => Ch::Sfg,
        MMX => Ch::Mmx,
        PCM => Ch::Pcm,
        MIDI => Ch::Midi,
        _ => return None,
    })
}

/// Enter: 켜져 있으면 끄고 아니면 켠다
pub fn flip_value(v: CellView) -> u8 {
    if v.on { 1 } else { 2 }
}

/// 특수 카트리지 종류가 가진 음원 장치 (`spcat` kind)
const fn cart_dev(kind: i32) -> Option<SndDev> {
    Some(match kind {
        34 => SndDev::Moon,
        14 => SndDev::Joyrex,
        75 => SndDev::DualPsg,
        76 => SndDev::Makoto,
        12 | 25 | 26 | 46 => SndDev::MsxAudio,
        _ => return None,
    })
}

/// 꺼 둔 음원에 프로그램이 소리를 내려 할 때의 알림 (9.0.23): 제목과 세부를 한 줄로
pub fn off_notice(w: &mut impl core::fmt::Write, ch: Ch) -> core::fmt::Result {
    let (a, b) = match crate::lang::get() {
        0 => (
            "프로그램이 이 음원을 쓰는데 꺼져 있습니다",
            "속성 → 사운드에서 켜 주세요",
        ),
        2 => (
            "プログラムがこの音源を使っていますがオフです",
            "プロパティ → サウンドでオンにしてください",
        ),
        _ => (
            "A program is using this sound source but it is off",
            "turn it on in Properties > Sound",
        ),
    };
    write!(w, "{a}: {} — {b}", ch.name())
}
