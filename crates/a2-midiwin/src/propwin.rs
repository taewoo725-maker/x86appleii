// made in Kim.T.W. 수정일 : 2026-12-27
//! 속성 창 (F10 → 옵션 → 에뮬레이션·비디오·소리·출력 장치·MIDI, 도구 → 입력 장치, 옵션 → 네트워크) — 9.0.23 `kernel/fe.c` 의 `open_props`·`props_items`·
//! `props_change` 와 설정 표 `fe_opts[]` 의 속성 창 줄(`prop` 번호) 가운데 R 에 기능이 있는 것만, 9.0.23 탭·줄 차례대로.
//!
//! 탭(9.0.23 `props_tab`): 0 에뮬레이션 · 1 비디오 · 2 효과 · 3 소리 · 4 출력 장치 · 5 MIDI · 입력(7~9) · 네트워크(창이 따로).
//! 9.0.23 은 탭을 마우스로 고르는 그림 창이지만 R 은 파일 고르기 창과 같은 목록(`overlay::FileView`) — 맨 윗줄 "탭" 에서 ←/→ 로 탭을 바꾼다.
//! 다른 창이 이미 있는 것(입력 장치 = `inputwin`, 믹서, MIDI 믹서, 네트워크)은 "열기 >" 줄로 그 창을 부른다([`PropEvent::Open`]).
//! 바꾼 값은 [`Props`] 에 바로 들어가고(`Changed`), 부르는 쪽이 기계·설정에 넣는다. 다시 시작해야 쓰이는 값(슬롯 확장·프런트 스위치·FM Towns·
//! 화면·소리 출력 장치·MIDI 음원)은 값 뒤에 "(다시 시작한 뒤)" 를 붙인다. 저장은 자동(부르는 쪽 — 9.0.23 `settings_changed`).
//! 이 파일은 모델과 그리기만 — 장치 접근은 없어 호스트에서 시험한다.
//!
//! 기종 상태 저장 1·2(`Resume`·`Resume2`, 하나만 켜짐)도 실행 중에 바꾼다.
//! MIDI 탭은 소프트웨어 음원 방식(`MidiSynth`)과 꽂힌 기계 줄(최대 4)을 실행 중에 바꾼다 — 빈 줄에서 Enter = 고른 종류를 꽂기, 꽂힌 줄에서 Enter = 빼기
//! ([`PropEvent::MidiPlug`]·[`PropEvent::MidiUnplug`]; 부르는 쪽이 기계 틀에 반영하고 `x86midi_check` 를 부른다).
//! 꽂힌 기계 줄 밑에는 그 기계의 줄이 붙는다(9.0.23 MIDI 탭의 기계 카드): 롬 · 음원 풀다운(`MidiRom` — Enter 로 고르기 목록 [`Pick`] 을 열어 부르는 쪽이 채워 줌),
//! 받는 채널(Enter = 모두 ↔ 기본값, MT-32 기본 = 2~10), 단자(MIDI 단자가 둘 이상일 때만 — ←/→·Enter 로 모든 단자 ↔ 단자별), 시험음 듣기.
//! 기계 순서는 기계 줄에서 ←/→(9.0.23 은 Shift+↑/↓ — 이 창은 ↑/↓ 가 줄 이동이라 ←/→ 로) 위로·아래로.
//!
//! 9.0.23 에 있고 R 에 기능이 없어 뺀 줄: 에뮬레이션 — 자동 CTRL·부팅 CTRL·FDD 가속·R800 배수·플래시 자동 인식,
//! 비디오 — 화면 소스·주사 주파수·전체 화면 스크린샷.
//!
//! 소리 탭은 9.0.23 딥스위치의 모든 칸([`crate::sndsw`])을 보이는 자리대로 옮겨 다니며(↑↓←→) Enter·Space = 뒤집기, A = AUTO, 마우스는 스위치 단을 바로 누름.
//! MSX-MUSIC 줄에는 엔진 풀다운이 붙는다. 바꾸기는 부르는 쪽 일 ([`PropEvent::SndSet`]).

use crate::shim::Act;
use crate::font::Font;
use crate::lang::{self, S, tr};
use crate::midistat::Level;
use crate::overlay::{Canvas, Key};
use crate::sndsw::{self, AUDIO_ENGINES, OPLL_ENGINES};
use crate::toolwin::Ptr;
use crate::ui::Kind;
use msx_core::mididev::{
    MDK_FILE, MDK_GM, MDK_GS, MDK_MT32, MDK_NONE, MDK_USB, MDP_ANY, MIDI_DEV_MAX, MIDI_PLUG_MAX,
};
use crate::shim::msx::MidiFx;

/// 새 인터페이스(시안) 그리기
#[path = "ui_prop.rs"]
mod ui_prop;
pub(crate) use ui_prop::slot_map_new;

/// 탭 (9.0.23 `props_tab` 차례)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Emu,
    Video,
    Effects,
    Sound,
    Output,
    Midi,
    Input,
    Network,
}

pub const TABS: [Tab; 8] = [
    Tab::Emu,
    Tab::Video,
    Tab::Effects,
    Tab::Sound,
    Tab::Output,
    Tab::Midi,
    Tab::Input,
    Tab::Network,
];

impl Tab {
    /// 메뉴 동작 → 처음 탭 (9.0.23 `A_PROPS_EMU` → `open_props(0)` …)
    pub fn of_act(a: Act) -> Option<Tab> {
        Some(match a {
            Act::PropsEmu => Tab::Emu,
            Act::PropsVideo => Tab::Video,
            Act::PropsEffects => Tab::Effects,
            Act::PropsSound => Tab::Sound,
            Act::PropsOutput => Tab::Output,
            Act::PropsMidi => Tab::Midi,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        if self == Tab::Emu {
            return l3("속성", "Properties", "プロパティ");
        }
        tr(match self {
            Tab::Emu => S::MbEmulation,
            Tab::Video => S::MbVideo,
            Tab::Effects => S::MbEffects,
            Tab::Sound => S::MbSound,
            Tab::Output => S::MbOutput,
            Tab::Midi => S::MbMidi,
            Tab::Input => S::MbInputDev,
            Tab::Network => S::MbMNetwork,
        })
    }
}

/// 슬롯 확장 스위치의 자리: 0 = ON(확장 카트리지 꽂음), 1 = OFF(안에 꽂은 카트리지는 그대로 둔 채 확장 카트리지만 뺌).
/// RESET 단추는 스위치와 따로 (마스터님 2026-12-16): 누르면 확장 카트리지 안의 카트리지를 모두 뺀다 — [`slot_reset`]. `bit` = 슬롯 1 이면 1, 슬롯 2 면 2
pub fn slot_pos(p: &Props, bit: u8) -> u8 {
    u8::from(p.slot_expand & bit == 0)
}

/// RESET 을 눌러 둠 (창을 닫을 때 그 슬롯의 확장 카트리지 안 카트리지를 모두 뺌·기억도 지움)
pub fn slot_reset(p: &Props, bit: u8) -> bool {
    p.slot_keep & bit == 0
}

/// `pos` 0 = ON, 1 = OFF (RESET 표시는 그대로), 2 = RESET 누름 (스위치는 그대로)
fn slot_set(p: &mut Props, bit: u8, pos: u8) {
    match pos {
        0 => p.slot_expand |= bit,
        1 => p.slot_expand &= !bit,
        _ => p.slot_keep &= !bit,
    }
}

pub(crate) fn slot_label(pos: u8) -> &'static str {
    match pos {
        0 => "ON",
        1 => "OFF",
        _ => "RESET",
    }
}

/// 창이 바꾸는 값 (부르는 쪽이 지금 상태로 채워 넘기고, `Changed` 면 다시 읽어 기계·설정에 넣는다)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Props {
    /// 속도 % (9.0.23 `speed`, 10~1000, 5 씩 — `A_SPEED_UP`)
    pub speed: u64,
    pub speed_max: bool,
    /// 카트리지 슬롯 확장 (9.0.23 `SlotExpand` 0 없음 · 1 슬롯 1 · 2 슬롯 2 · 3 둘 다) — 다시 시작한 뒤
    pub slot_expand: u8,
    /// 비트 k = 슬롯 k+1 을 끌 때 확장기 안의 것을 기억 (끔(Keep), 아니면 끔(Remove))
    pub slot_keep: u8,
    /// 슬롯 1·2 확장 카트리지의 서브슬롯 0~3 중 카트리지가 든 자리 (비트 = 서브슬롯). 지금 확장이면 꽂힌 것, 아니면 기억해 둔 것
    pub slot_cells: [u8; 2],
    /// 기종 내장 장치가 들어 있어 켤 수 없는 슬롯 (비트 0 = 슬롯 1, 비트 1 = 슬롯 2) — 창이 흐리게 보이고 키·마우스가 건너뜀
    pub slot_lock: u8,
    /// 펌웨어(프런트) 스위치 (`FirmwareSwitch`) — 다시 시작한 뒤
    pub fw_switch: bool,
    /// `AutoCtrl`·`BootCtrl`·`DiskAccel` 스위치
    pub auto_ctrl: bool,
    pub boot_ctrl: bool,
    pub disk_accel: bool,
    /// 상태 아이콘 방식 (일이 있을 때만 · 계속 · 숨김 — F6 과 같음)
    pub icons: crate::status::IconsMode,
    /// turbo R(S1990) 기종인가 — 그러면 R800 속도 줄이 보임
    pub r800: bool,
    /// R800 속도 % (Z80 과 따로 — 9.0.23 `M->r800_pct`, 10~500)
    pub r800_pct: u64,
    /// VDP 명령 시간 흉내 (`VdpCmdTiming`)
    pub vdp_timing: bool,
    /// 화면 저장·녹화에 보이는 화면 전체를 담음 (끔 = MSX 화면만)
    pub shot_full: bool,
    /// 스프라이트 숨기기 (`SpriteHide` — 줄은 "스프라이트 보이기"로 뒤집어 보임, 9.0.23 `OF_INV`)
    pub spr_hide: bool,
    pub spr_nolimit: bool,
    /// 화면 설정 값 (화면 비율·화면 소스·모니터·조정·효과) — 바꾸면 바로 화면에 반영
    pub vid: crate::fx::Video,
    /// 지금 기계에 꽂힌 Gfx9000(V9990) — 화면 소스에는 꽂힌 것만 보임
    pub v9990: bool,
    /// VDP 종류 설정 (`VdpKind`: 0 자동 · 1 V9968 · 2 기종 VDP) — 바꾸면 기종을 다시 시작
    pub vdp_kind: u8,
    /// V9968 고속 스위치 (`V9968Fast`, 기본 켬) — 실제 VDP 가 V9968 일 때만 줄이 보임, 다시 시작 없이 바로
    pub v9968_fast: bool,
    /// 동영상: 화질 보정
    pub vid_sharp: bool,
    /// 기종 원래 VDP (0 TMS9918 · 1 V9938 · 2 V9958 · 3 V9968) — "기종 VDP" 칩에 이름을 보임
    pub vdp_own: u8,
    /// 소리 탭의 칸들 (부르는 쪽이 [`sndsw::view`] 로 채움)
    pub snd: sndsw::View,
    /// FM 음원 엔진 [MSX-MUSIC, MSX-AUDIO] ([`OPLL_ENGINES`]·[`AUDIO_ENGINES`] 번호)
    pub engine: [u8; 2],
    /// 화면 출력 장치 번호 (`VideoOut`)·장치 수 — 다시 시작한 뒤
    pub video_out: u8,
    pub video_outs: u8,
    /// 소리 출력 장치 (`AudioOut` 0 자동 · 1 스피커 · 2 HDMI, 9.0.23 창처럼 3(이어폰)은 1 로 보임) — 다시 시작한 뒤
    pub audio_out: u8,
    /// 마스터 음량 0~100
    pub volume: u8,
    pub stereo: bool,
    /// 소프트웨어 MIDI 음원 (`MidiSynth` 0 끔 · 1 FM · 2 SoundFont · 3 MT-32 · 4 SC-55) — 실행 중에 바꿈
    pub midi_synth: u8,
    /// 기종 상태 저장 1·2 (`Resume`·`Resume2` — 하나만 켜짐, 켜는 것은 다음 부팅부터)
    pub resume1: bool,
    pub resume2: bool,
    /// 꽂힌 MIDI 기계의 종류 (`mididev::MDK_*`, 빈 자리 = 0)
    pub midi_devs: [u8; MIDI_DEV_MAX],
    /// 꽂을 기계 종류 고르기 ([`PLUG_KINDS`] 의 차례)
    pub midi_plug: u8,
    /// 꽂힌 기계마다 받는 채널 비트 (비트 n = 채널 n+1, 0xFFFF = 모두)
    pub midi_rx: [u16; MIDI_DEV_MAX],
    /// 꽂힌 기계마다 꽂힌 단자 (`mididev::MDP_*`, `MDP_ANY` = 모든 단자)
    pub midi_port: [u8; MIDI_DEV_MAX],
    /// 지금 있는 MIDI OUT 단자 (비트 n = `MDP_n` — MSX-MIDI·SFG·Music Module). 둘 이상이면 기계 밑에 단자 줄이 보임
    pub midi_jacks: u8,
    /// MSX-MIDI 단자가 기종 내장(GT 의 표준 인터페이스)인가 — 아니면 인터페이스팩 카트리지. 단자 이름만 다름
    pub midi_hw: bool,
    /// X86 MIDI·MSX-MIDI 인터페이스팩 카트리지가 꽂혀 있나 — 있으면 단자 이름이 "인터페이스팩"
    pub midi_pack: bool,
    /// 단자 스위치의 켜짐 (비트 n = `MDP_n`, 1 = 켬 — `midi_jacks` 에 있는 단자만 뜻이 있음). 바꾸기는 [`PropEvent::MidiJackSet`]
    pub midi_jack_on: u8,
    /// 기계마다 롬 · 음원 줄의 값 글 (부르는 쪽이 지금 고른 것으로 채움)
    pub midi_rom: [Buf; MIDI_DEV_MAX],
    /// 기계마다 줄 오른쪽의 짧은 상태 ("롬 확인됨"·"롬 없음"·"읽는 중" … — 9.0.23 `mt_short_status`, 부르는 쪽이 채움)
    pub midi_stat: [Txt<40>; MIDI_DEV_MAX],
    /// 짧은 상태가 "확인 필요" 인 기계 수 (9.0.23 탭 이름의 "롬 확인 필요")
    pub midi_bad: u8,
    /// 꽂힌 기계의 종류별 설정 (`MidiDev::opt`)·음량·좌우·꺼짐(비트)·소리 정도(`lvl`)·상태 단계 (랙 그림용)
    pub midi_opt: [u8; MIDI_DEV_MAX],
    /// 남는 일꾼 코어 수와 GS 기종(`Sc55Set`) — 꽂기 목록에서 이 PC 가 못 돌릴 음원을 흐리게 ([`crate::midiguard`], 2026-12-12)
    pub midi_workers: u8,
    pub midi_gs_set: u8,
    pub midi_vol: [u8; MIDI_DEV_MAX],
    pub midi_pan: [i8; MIDI_DEV_MAX],
    pub midi_mute: u8,
    pub midi_lvl: [u16; MIDI_DEV_MAX],
    pub midi_lv: [Level; MIDI_DEV_MAX],
    /// MIDI 탭 하위 탭 (9.0.23 `mt_sub`): 0 음원 · 1 공간 음향
    pub midi_sub: u8,
    /// 공간 음향·MT-32 소리 설정 (9.0.23 `fx_on`·`fx_rev`·`fx_cho`·`fx_len`·`mt_real`·`mt_rev`)
    pub fx: MidiFx,
    /// USB MIDI 장치 → MIDI IN 단자 받기 (9.0.23 `midi_in`)와 받을 단자 (`midi_in_port`, `MDP_*`), 지금 USB MIDI 장치가 있나 (`midi_in_dev >= 0`)
    pub midi_in: bool,
    pub midi_in_port: u8,
    pub midi_in_dev: bool,
    /// 이 PC 에 지금 있는 소리 출력 ([`crate::sndsel::Present::bits`] — 1 스피커 · 2 HDMI · 4 USB · 8 virtio). 없는 줄은 목록에 안 보임
    pub audio_has: u8,
    /// 지금 소리가 나는 줄의 값 ([`crate::sndsel::Entry::value`], [`AUDIO_NOW_NONE`] = 없음) — "자동"일 때 실제로 나는 곳에 "소리 남"
    pub audio_now: u8,
    /// USB 소리 장치 이름 (제품 이름, 없으면 `USB VVVV:PPPP`)
    pub audio_usb: Txt<40>,
}

/// [`Props::audio_now`]: 소리가 나는 곳이 목록에 없음
pub const AUDIO_NOW_NONE: u8 = 0xFF;

/// MIDI 탭에서 꽂을 수 있는 기계 종류 (9.0.23 `mt_dd_plug` 차례)
pub const PLUG_KINDS: [u8; 5] = [MDK_MT32, MDK_GM, MDK_GS, MDK_USB, MDK_FILE];

/// 꽂기 목록에 따로 보이는 GS 기종 (이름, `Sc55Set` 값) — 롬 고르기 목록의 기종과 같은 번호
pub const GS_MODELS: [(&str, u8); 14] = [
    ("SC-88", 3),
    ("SC-88Pro", 4),
    ("SC-8850", 5),
    ("SC-8820", 6),
    ("SC-880", 7),
    ("SK-88Pro", 8),
    ("XPGS", 9),
    ("SC-155", 10),
    ("SC-55ST", 11),
    ("SC-B55", 12),
    ("SCC-1A", 13),
    ("JV-1080", 14),
    ("XV-3080", 15),
    ("MV-30", 16),
];

/// 키 하나의 결과
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropEvent {
    None,
    /// 값이 바뀌었다
    Changed,
    /// 다른 창·동작을 연다 (부르는 쪽이 이 창을 닫고 그 동작을 한다)
    Open(Act),
    /// MIDI 기계를 끝에 꽂는다 (`mididev::MDK_*`) — 부르는 쪽이 기계 틀에 반영하고 `Props::midi_devs` 를 다시 채운다
    MidiPlug(u8),
    /// GS 기종(`Sc55Set` 3..=16)을 골라 꽂는다 — 부르는 쪽이 GS 기계를 꽂고 그 기종으로 정한다
    MidiPlugModel(u8),
    /// `i` 번째 MIDI 기계를 뺀다
    MidiUnplug(usize),
    /// `i` 번째 기계를 위(`-1`)·아래(`1`)와 맞바꾼다 (이 창은 줄을 따라가고, 부르는 쪽이 기계 틀·소리 쪽을 맞춤)
    MidiMove(usize, i8),
    /// `i` 번째 기계의 받는 채널·단자가 `Props::midi_rx`·`midi_port` 로 바뀌었다 — 부르는 쪽이 기계에 넣음
    MidiDevSet(usize),
    /// `i` 번째 기계로 시험음 (9.0.23 `mt_test`)
    MidiTest(usize),
    /// `i` 번째 기계의 롬 · 음원 고르기 목록을 연다 — 부르는 쪽이 [`PropWin::open_pick`] 으로 채움
    MidiRomOpen(usize),
    /// 롬 · 음원 고르기에서 하나 골랐다 (`i` 번째 기계) — 부르는 쪽이 [`PropWin::take_chosen`] 으로 받음
    MidiRomPicked(usize),
    /// 이 PC 의 코어로는 못 돌리는 음원 줄을 골랐다 ([`crate::midiguard::Block::code`]) — 목록은 열린 채, 부르는 쪽이 [`PropWin::take_chosen`] 의 이름으로 까닭을 알림
    MidiBlocked(u8),
    /// 공간 음향·MT-32 소리 설정이 `Props::fx` 로 바뀌었다 (9.0.23 `fx_apply` + `settings_changed`)
    MidiFx,
    /// MIDI 입력 장치·받을 단자가 `Props::midi_in`·`midi_in_port` 로 바뀌었다 (9.0.23 `mt_dd_apply` 5104)
    MidiIn,
    Close,
    /// 기종 내장 장치가 든 슬롯을 켜려 했다 — 부르는 쪽이 이유를 알림으로 알림
    Locked,
    /// 소리 탭 칸(`sndsw` 번호)에 값(0 따름 · 1 끔 · 2 켬)을 — 부르는 쪽이 [`sndsw::set`] 하고 `Props::snd`·`stereo` 를 다시 채움
    SndSet(u8, u8),
    /// MIDI OUT 단자(`MDP_*`)를 켜거나(true) 끈다 — 부르는 쪽이 `Msx::set_midi_jack` 하고 `Props::midi_jack_on` 을 다시 채움
    MidiJackSet(u8, bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Tab,
    Machine,
    SlotExpand,
    /// 슬롯 2 확장 스위치 (`SlotExpand` = 슬롯 1) — 둘은 서로 다른 스위치
    SlotExpand2,
    Speed,
    /// turbo R 만: R800 속도
    R800,
    SpeedMax,
    /// 품질 (저·고 — FM 엔진·공간 음향·MT-32 실기 소리를 한 번에)
    Quality,
    /// 상태 아이콘 방식 (옛 화면 효과 창의 줄)
    Icons,
    FwSwitch,
    AutoCtrl,
    BootCtrl,
    DiskAccel,
    /// 화면 탭: 화면 비율 · 화면 소스 (x::Video)
    VAspect,
    /// VDP 종류: 자동 · V9968 · 기종 VDP (바꾸면 기종 다시 시작)
    VVdp,
    /// V9968 고속 on/off (VDP 종류 바로 옆, [`fast_shown`] 일 때만)
    VFast,
    /// 동영상 칸: 화질 보정
    VSharp,
    VdpTiming,
    /// 화면 저장·녹화에 담을 것
    ShotArea,
    /// 효과 탭: 모니터 · 조정 · 효과 (x::Video)
    VMonitor,
    VMonEmu,
    VGamma,
    VBright,
    VContrast,
    VSatur,
    VReset,
    VScan,
    VBlur,
    VGlow,
    VNoise,
    SprShow,
    SprNoLimit,
    /// 소리 탭의 스위치 칸 (`sndsw` 번호)
    Dip(u8),
    /// FM 음원 엔진 (0 MSX-MUSIC, 1 MSX-AUDIO)
    Engine(u8),
    /// MIDI 창 상단 도식의 MIDI OUT 단자 스위치 (`MDP_*`: 0 MSX-MIDI · 1 SFG OUT · 2 Music Module) — 단자마다 따로 켜고 끔
    OutJack(u8),
    Mixer,
    VideoOut,
    AudioOut,
    Volume,
    Stereo,
    /// `i` 번째 MIDI 기계 줄
    MidiDev(u8),
    /// 그 기계의 롬 · 음원 (MT-32·GM·GS 만)
    MidiRom(u8),
    /// 그 기계가 받는 채널
    MidiCh(u8),
    /// 그 기계가 꽂힌 단자 (MIDI OUT 단자가 둘 이상일 때만)
    MidiJack(u8),
    /// 음원 줄의 소리·좌우 손잡이 — `[`·`]` 로 값을 바꿈 (←/→ 는 이동)
    MidiVol(u8),
    MidiPan(u8),
    /// 그 기계로 시험음
    MidiTest(u8),
    MidiPlugKind,
    MidiMixer,
    /// MIDI 입력 장치 (USB MIDI 장치 → MIDI IN 단자)
    MidiIn,
    /// MIDI 탭 하위 탭 바꾸기 (음원 ↔ 공간 음향)
    MidiSub,
    /// 공간 음향 하위 탭의 줄들
    FxOn,
    FxRev,
    FxLen,
    FxCho,
    FxDefault,
    FxTest,
    FxMtReal,
    FxMtRev,
    Resume1,
    Resume2,
    InputDev,
    NetWifi,
    NetWired,
    Close,
}

/// 한 탭의 줄 모음 (줄 수가 지금 값에 따라 달라짐)
struct Rows {
    a: [Row; MAX_ROWS],
    n: usize,
}

const MAX_ROWS: usize = 48; // MIDI 음원 4대 × 7칸 + 위쪽 줄들

impl Rows {
    fn as_slice(&self) -> &[Row] {
        &self.a[..self.n]
    }
}

/// 9.0.23 미디 랙 색 (`fe.c` 팔레트 51~62)
const RACK: [u8; 3] = [35, 40, 50];
const RACKHI: [u8; 3] = [66, 72, 86];
const RACKEAR: [u8; 3] = [27, 31, 40];
const RACKIN: [u8; 3] = [10, 13, 20];
const LCD: [u8; 3] = [10, 30, 22];
const LCDTX: [u8; 3] = [140, 255, 192];
const LCDSUB: [u8; 3] = [79, 191, 138];
const KNOB: [u8; 3] = [74, 80, 93];
const KNOBIN: [u8; 3] = [46, 52, 64];
const SCREW: [u8; 3] = [140, 148, 165];
const RACKBTN: [u8; 3] = [58, 64, 76];
const RACKNUM: [u8; 3] = [13, 16, 23];

/// sin(deg) x 1000 (-180~360도, 9.0.23 `mt_sin` 의 5도 표)
fn sin1000(deg: i32) -> i32 {
    const T: [i32; 19] = [
        0, 87, 174, 259, 342, 423, 500, 574, 643, 707, 766, 819, 866, 906, 940, 966, 985, 996, 1000,
    ];
    let mut d = deg;
    while d > 180 {
        d -= 360;
    }
    while d < -180 {
        d += 360;
    }
    let neg = d < 0;
    if neg {
        d = -d;
    }
    if d > 90 {
        d = 180 - d;
    }
    let (i, f) = ((d / 5) as usize, d % 5);
    let v = if i >= 18 {
        1000
    } else {
        T[i] + (T[i + 1] - T[i]) * f / 5
    };
    if neg { -v } else { v }
}

/// 소리 탭 "FM 음원" 카드: 줄마다 (스위치, 엔진). MSX-AUDIO 는 엔진이 하나라 고르는 칸이 없다(`Row::Tab` = 빈 칸)
const SOUND_CARD: [[Row; 2]; 2] = [
    [Row::Dip(sndsw::MUSIC as u8), Row::Engine(0)],
    [Row::Dip(sndsw::AUDIO as u8), Row::Tab],
];
/// 왼쪽 열: X86 사운드팩 다섯 줄 + 기타 두 줄 (MIDI 는 MIDI 창의 스위치로 옮김 — 사용자 2026-12-07)
const SOUND_LEFT: [usize; 7] = [
    sndsw::PACK,
    sndsw::MOON,
    sndsw::DUAL,
    sndsw::JOY,
    sndsw::MAKOTO,
    sndsw::FMT,
    sndsw::STEREO,
];
/// 오른쪽 열: 카트리지·내장 음원
const SOUND_RIGHT: [usize; 5] = [sndsw::PSG2, sndsw::SCC, sndsw::SFG, sndsw::MMX, sndsw::PCM];

/// 세 언어 글 (ko, en, ja)
fn l3(ko: &'static str, en: &'static str, ja: &'static str) -> &'static str {
    match lang::get() {
        0 => ko,
        2 => ja,
        _ => en,
    }
}

/// 소리 탭 칸 이름
fn cell_name(c: usize) -> &'static str {
    match c {
        sndsw::MUSIC => "MSX-MUSIC",
        sndsw::AUDIO => "MSX-AUDIO",
        sndsw::PACK => l3("전체", "ALL", "全部"),
        sndsw::MOON => "MoonSound",
        sndsw::DUAL => "Dual PSG",
        sndsw::JOY => "Joyrex",
        sndsw::MAKOTO => "Makoto",
        sndsw::PSG2 => "AY PSG2",
        sndsw::SCC => "SCC",
        sndsw::SFG => "SFG",
        sndsw::MMX => "X86 MultiMedia",
        sndsw::PCM => "PCM",
        sndsw::FMT => "FM Towns",
        sndsw::MIDI => "MIDI",
        _ => l3("스테레오", "Stereo", "ステレオ"),
    }
}

/// 칸의 지금 상태 글 (9.0.23 `snd_dip_draw`)
fn cell_state(c: usize, v: sndsw::CellView) -> &'static str {
    let on = if v.on { "ON" } else { "OFF" };
    match c {
        sndsw::PACK => match v.st {
            2 => l3("모두 켬", "ALL ON", "全てON"),
            1 => l3("모두 끔", "ALL OFF", "全てOFF"),
            _ => l3("섞임", "MIXED", "混在"),
        },
        _ if !v.present => l3("없음", "N/A", "なし"),
        sndsw::STEREO => {
            if v.on {
                l3("스테레오", "Stereo", "ステレオ")
            } else {
                l3("모노", "Mono", "モノ")
            }
        }
        _ if sndsw::can_follow(c) && v.st == 0 => {
            if v.on {
                "AUTO·ON"
            } else {
                "AUTO"
            }
        }
        _ => on,
    }
}

/// 엔진 줄의 이름 목록
fn engines(dev: u8) -> &'static [&'static str] {
    if dev == 0 {
        &OPLL_ENGINES
    } else {
        &AUDIO_ENGINES
    }
}

/// 소리 탭에서 갈 수 있는 줄인가 (흐린 칸은 건너뜀)
fn snd_usable(r: Row, p: &Props) -> bool {
    !matches!(r, Row::Dip(c) if !p.snd[usize::from(c)].present)
}

/// 소리 탭의 화살표: 보이는 배치대로. `from` 줄에서 갈 줄
fn snd_move(from: Row, k: Key, p: &Props) -> Row {
    let column = |col: usize| {
        let mut a = [Row::Tab; 12];
        let mut n = 1;
        let card = SOUND_CARD.map(|r| r[col]);
        let list: &[usize] = if col == 0 { &SOUND_LEFT } else { &SOUND_RIGHT };
        for r in card
            .into_iter()
            .chain(list.iter().map(|&c| Row::Dip(c as u8)))
        {
            if r != Row::Tab && snd_usable(r, p) {
                a[n] = r;
                n += 1;
            }
        }
        (a, n)
    };
    let (left, ln) = column(0);
    let (right, rn) = column(1);
    let in_right = right[1..rn].contains(&from);
    // 세로 사슬: 탭 → 그 열 → 믹서 → 돌아가기 (탭·믹서·돌아가기는 왼쪽 열에 속함)
    let (col, n) = if in_right { (right, rn) } else { (left, ln) };
    let mut chain = [Row::Close; 14];
    chain[..n].copy_from_slice(&col[..n]);
    chain[n] = Row::Mixer;
    chain[n + 1] = Row::Close;
    let n = n + 2;
    let at = chain[..n].iter().position(|&r| r == from).unwrap_or(0);
    match k {
        Key::Up => chain[(at + n - 1) % n],
        Key::Down => chain[(at + 1) % n],
        Key::Left | Key::Right => {
            let to_right = k == Key::Right;
            if to_right == in_right {
                return from;
            }
            // 카드 안: 스위치 ↔ 엔진
            if let Some(r) = SOUND_CARD.iter().find(|r| r.contains(&from)) {
                let t = r[usize::from(to_right)];
                return if t != Row::Tab && snd_usable(t, p) {
                    t
                } else {
                    from
                };
            }
            // 아래 두 열: 같은 높이 (왼쪽 열은 소제목 때문에 6번째 줄부터 한 칸 아래)
            let list: &[usize] = if in_right { &SOUND_RIGHT } else { &SOUND_LEFT };
            let Some(k) = list.iter().position(|&c| Row::Dip(c as u8) == from) else {
                return from;
            };
            let other: &[usize] = if to_right { &SOUND_RIGHT } else { &SOUND_LEFT };
            // 가까운 쓸 수 있는 칸
            (0..other.len())
                .filter(|&j| p.snd[other[j]].present)
                .min_by_key(|&j| j.abs_diff(k))
                .map_or(from, |j| Row::Dip(other[j] as u8))
        }
        _ => from,
    }
}

/// 지금 값이 어느 품질인가: 1 저품질 · 2 고품질 · 0 사용자 설정 (FM 엔진·공간 음향·MT-32 실기 소리 셋이 모두 맞을 때만)
fn quality_of(p: &Props) -> u8 {
    match (p.engine[0], p.fx.on, p.fx.real) {
        (1, true, true) => 2,
        (0, false, false) => 1,
        _ => 0,
    }
}

/// 품질을 한 번에 맞춤 (고품질 = Nuked OPLL · 공간 음향 켬 · 실기 소리 켬, 저품질 = emu2413 · 끔 · 끔)
fn set_quality(p: &mut Props, high: bool) {
    p.engine[0] = u8::from(high);
    p.fx.on = high;
    p.fx.real = high;
}

/// 켜고 끄는 스위치 줄인가 — Enter 가 뒤집고, ←/→·↑/↓ 는 이동 키
fn is_switch(r: Row) -> bool {
    matches!(
        r,
        Row::SlotExpand
            | Row::SlotExpand2
            | Row::SpeedMax
            | Row::Resume1
            | Row::Resume2
            | Row::AutoCtrl
            | Row::BootCtrl
            | Row::DiskAccel
            | Row::FwSwitch
            | Row::VFast
            | Row::VSharp
            | Row::SprShow
            | Row::SprNoLimit
            | Row::Stereo
            | Row::FxOn
            | Row::FxMtReal
    )
}

/// MIDI 설정(음원 창)에서 화살표가 가는 곳 — 화면 배치대로:
/// 위쪽 탭 줄 →(오른쪽) MIDI IN · ↓ 단자 스위치(위에서 아래) · →(옆) MIDI 믹서 · ↓ 음원 줄(칸은 ←/→, 음원 사이는 ↑/↓)
fn midi_move(cur: Row, k: Key, rs: &[Row]) -> Row {
    let is_jack = |r: Row| matches!(r, Row::OutJack(_) | Row::Dip(_));
    let has = |r: Row| rs.contains(&r);
    let first_jack = rs.iter().copied().find(|&r| is_jack(r));
    let last_jack = rs.iter().rev().copied().find(|&r| is_jack(r));
    // 단자도 믹서도 없으면 음원 첫 줄로
    let below_top = first_jack.unwrap_or(if has(Row::MidiMixer) {
        Row::MidiMixer
    } else {
        Row::MidiDev(0)
    });
    let cell = |d: u8, c: usize| match c {
        0 => Row::MidiDev(d),
        1 => Row::MidiRom(d),
        2 => Row::MidiCh(d),
        3 => Row::MidiVol(d),
        4 => Row::MidiPan(d),
        5 => Row::MidiJack(d),
        _ => Row::MidiTest(d),
    };
    let col_of = |r: Row| -> Option<(u8, usize)> {
        match r {
            Row::MidiDev(d) => Some((d, 0)),
            Row::MidiRom(d) => Some((d, 1)),
            Row::MidiCh(d) => Some((d, 2)),
            Row::MidiVol(d) => Some((d, 3)),
            Row::MidiPan(d) => Some((d, 4)),
            Row::MidiJack(d) => Some((d, 5)),
            Row::MidiTest(d) => Some((d, 6)),
            _ => None,
        }
    };
    if let Some((d, c)) = col_of(cur) {
        // 한 음원 줄 안의 칸: 이름 · 롬 · 채널 · 단자 · 시험음
        let near = |d: u8, c: usize| {
            (0..7usize)
                .map(|x| cell(d, x))
                .filter(|&r| has(r))
                .min_by_key(|&r| col_of(r).map_or(9usize, |(_, x)| x.abs_diff(c)))
        };
        return match k {
            Key::Left => (0..c)
                .rev()
                .map(|x| cell(d, x))
                .find(|&r| has(r))
                .unwrap_or(cur),
            Key::Right => (c + 1..7)
                .map(|x| cell(d, x))
                .find(|&r| has(r))
                .unwrap_or(cur),
            Key::Up if d == 0 => last_jack.unwrap_or(if has(Row::MidiMixer) {
                Row::MidiMixer
            } else {
                Row::MidiSub
            }),
            Key::Up => near(d - 1, c).unwrap_or(cur),
            Key::Down => near(d + 1, c).unwrap_or(cur),
            _ => cur,
        };
    }
    match (cur, k) {
        (Row::MidiSub, Key::Right) if has(Row::MidiIn) => Row::MidiIn,
        (Row::MidiSub, Key::Down) => below_top,
        (Row::MidiIn, Key::Left) => Row::MidiSub,
        (Row::MidiIn, Key::Down) => below_top,
        (Row::MidiMixer, Key::Left) => first_jack.unwrap_or(cur),
        (Row::MidiMixer, Key::Up) => Row::MidiSub,
        (Row::MidiMixer, Key::Down) => Row::MidiDev(0),
        (r, Key::Right) if is_jack(r) && has(Row::MidiMixer) => Row::MidiMixer,
        (r, Key::Up) if is_jack(r) => {
            let at = rs.iter().position(|&x| x == r).unwrap_or(0);
            rs[..at]
                .iter()
                .rev()
                .copied()
                .find(|&x| is_jack(x))
                .unwrap_or(Row::MidiSub)
        }
        (r, Key::Down) if is_jack(r) => {
            let at = rs.iter().position(|&x| x == r).unwrap_or(0);
            rs[at + 1..]
                .iter()
                .copied()
                .find(|&x| is_jack(x))
                .unwrap_or(Row::MidiDev(0))
        }
        _ => cur,
    }
}

/// 소리 탭의 키 안내
fn snd_help() -> &'static str {
    l3(
        "↑↓←→ 이동  Enter 뒤집기  Esc 닫기",
        "↑↓←→ move  Enter flip  Esc close",
        "↑↓←→ 移動  Enter 反転  Esc 閉じる",
    )
}

/// 화면·효과 탭의 키 안내 (Tab 으로 두 탭을 오감)
fn grp_help() -> &'static str {
    l3(
        "←→ 바꾸기  Tab 화면/효과  Esc 닫기",
        "←→ change  Tab Screen/Effects  Esc close",
        "←→ 変更  Tab 画面/効果  Esc 閉じる",
    )
}

/// "기종 VDP" 칩의 글: 기종이 쓰는 VDP 이름을 괄호로
/// VDP 종류 칸: "자동" · "기종 VDP" · "V9968" (2026-12-22 마스터님 "현재 기종의 vdp, v9968", 뒤에 자동 칸은 "있는것이 더 이뻐").
/// 기종 원래 VDP 가 V9968 이면 "기종 VDP" 칸은 "V9968" 과 같아 숨김. 돌려주는 것: (이름, 설정 값, 칸 수)
pub(crate) fn vdp_chips(own: u8) -> ([&'static str; 3], [u8; 3], usize) {
    let auto = tr(S::VsrcAuto);
    if own == 3 {
        ([auto, "V9968", ""], [0, 1, 0], 2)
    } else {
        ([auto, vdp_machine_label(own), "V9968"], [0, 2, 1], 3)
    }
}

/// 켜져 보일 칸 번호
pub(crate) fn vdp_shown(p: &Props) -> u8 {
    let (_, vals, n) = vdp_chips(p.vdp_own);
    let kind = if p.vdp_own == 3 && p.vdp_kind == 2 { 1 } else { p.vdp_kind };
    vals[..n].iter().position(|&v| v == kind).unwrap_or(0) as u8
}

/// 칸 `k` 의 설정 값
pub(crate) fn vdp_pick(p: &Props, k: u8) -> u8 {
    let (_, vals, n) = vdp_chips(p.vdp_own);
    vals[usize::from(k).min(n - 1)]
}

/// 고른 VDP 종류가 실제로 V9968 인가 (자동 = 기종 VDP 가 TMS 계열이 아니면 V9968)
pub(crate) fn fast_shown(p: &Props) -> bool {
    match p.vdp_kind {
        1 => true,
        0 => p.vdp_own != 0,
        _ => p.vdp_own == 3,
    }
}

pub(crate) fn vdp_machine_label(own: u8) -> &'static str {
    let o = usize::from(own.min(3));
    [
        l3("기종 VDP (TMS9918)", "Machine VDP (TMS9918)", "機種のVDP (TMS9918)"),
        l3("기종 VDP (V9938)", "Machine VDP (V9938)", "機種のVDP (V9938)"),
        l3("기종 VDP (V9958)", "Machine VDP (V9958)", "機種のVDP (V9958)"),
        l3("기종 VDP (V9968)", "Machine VDP (V9968)", "機種のVDP (V9968)"),
    ][o]
}

/// 탭의 줄들 (9.0.23 `props_items` 차례, R 에 없는 줄은 뺌)
/// 저장 범위 두 가지의 이름
pub(crate) fn shot_area_label(full: bool) -> &'static str {
    if full {
        l3("보이는 화면 전체 (창·메뉴까지)", "Whole screen (with windows)", "画面全体 (ウィンドウ込み)")
    } else {
        l3("MSX 화면만", "MSX screen only", "MSX画面のみ")
    }
}

fn rows(t: Tab, p: &Props) -> Rows {
    use Row::*;
    const T: Row = Row::Tab;
    let mut r = Rows {
        a: [Close; MAX_ROWS],
        n: 0,
    };
    let mut add = |x: Row| {
        r.a[r.n] = x;
        r.n += 1;
    };
    match t {
        self::Tab::Emu => {
            // 그림 차례: 왼쪽 열(기종 · 슬롯 확장 · 상태 아이콘) 다음 오른쪽 열(속도 · 상태 저장 · 기능)
            [T, SlotExpand, SlotExpand2, Icons, Speed]
                .into_iter()
                .for_each(&mut add);
            if p.r800 {
                add(R800);
            }
            [
                SpeedMax, Resume1, Resume2, AutoCtrl, BootCtrl, DiskAccel, FwSwitch,
            ]
            .into_iter()
            .for_each(&mut add);
        }
        // 화면에 해당하는 것은 화면 묶음에: 화면 탭 = 화면 출력·조정·VDP, 효과 탭 = 효과·스프라이트
        self::Tab::Video => [T, VAspect, VVdp, VFast, VSharp, VdpTiming, ShotArea]
            .into_iter()
            .filter(|&r| r != VFast || fast_shown(p))
            .for_each(&mut add),
        self::Tab::Effects => [
            T, VMonitor, VMonEmu, VGamma, VBright, VContrast, VSatur, VReset, VScan, VBlur, VGlow,
            VNoise, SprShow, SprNoLimit,
        ]
        .into_iter()
        .for_each(&mut add),
        self::Tab::Sound => {
            add(T);
            SOUND_CARD
                .into_iter()
                .flatten()
                .filter(|&r| r != T)
                .chain(SOUND_LEFT.map(|c| Dip(c as u8)))
                .chain(SOUND_RIGHT.map(|c| Dip(c as u8)))
                .for_each(&mut add);
            add(Mixer);
        }
        self::Tab::Output => [T, VideoOut, AudioOut].into_iter().for_each(&mut add),
        self::Tab::Midi if p.midi_sub == 1 => [
            T, MidiSub, Quality, FxOn, FxRev, FxLen, FxCho, FxDefault, FxTest, FxMtReal, FxMtRev,
        ]
        .into_iter()
        .for_each(&mut add),
        self::Tab::Midi => {
            // 위에서 아래 그림 차례: 탭 · MIDI IN · 단자 ON/OFF 스위치 · MIDI 믹서 · 꽂힌 음원 줄
            [T, MidiSub].into_iter().for_each(&mut add);
            if p.midi_jacks != 0 {
                add(MidiIn); // MIDI IN 단자가 있을 때만 (9.0.23 `mt_ports`)
            }
            // 도식 상자 차례: MSX-MIDI 표준 인터페이스 · SFG OUT · Music Module (꽂힌 것만)
            if p.midi_jacks & 1 != 0 {
                add(OutJack(0));
            }
            for j in 1..3u8 {
                if p.midi_jacks >> j & 1 != 0 {
                    add(OutJack(j));
                }
            }
            add(MidiMixer);
            // 꽂힌 기계마다 기계 줄 + 그 기계의 줄들, 자리가 남으면 빈 줄 하나 (Enter = 꽂기)
            let plugged = p.midi_devs.iter().take_while(|&&k| k != MDK_NONE).count();
            for i in 0..plugged as u8 {
                add(MidiDev(i));
                if matches!(p.midi_devs[usize::from(i)], MDK_MT32 | MDK_GM | MDK_GS) {
                    add(MidiRom(i));
                }
                add(MidiCh(i));
                add(MidiVol(i));
                add(MidiPan(i));
                if p.midi_jacks.count_ones() >= 2 {
                    add(MidiJack(i));
                }
                add(MidiTest(i));
            }
            if plugged < MIDI_PLUG_MAX {
                add(MidiDev(plugged as u8));
            }
        }
        self::Tab::Input => [T, InputDev].into_iter().for_each(&mut add),
        self::Tab::Network => [T, NetWifi, NetWired].into_iter().for_each(&mut add),
    }
    add(Close);
    r
}

/// 새 모양에서 그리지 않는 줄: 모든 창의 "탭" 줄 (탭 개념 없음 — ←/→·Tab 으로 창이 바뀌지 않음), 에뮬레이터·화면·효과·소리·출력·MIDI 탭의 "돌아가기" 줄 (Esc 로 닫음)
fn hidden(t: Tab, r: Row) -> bool {
    r == Row::Tab
        || (matches!(
            t,
            Tab::Emu | Tab::Video | Tab::Effects | Tab::Sound | Tab::Output | Tab::Midi
        ) && r == Row::Close)
}

/// 글을 담을 작은 칸 (칸이 차면 뒤를 버림)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Txt<const N: usize> {
    b: [u8; N],
    n: usize,
}

/// 값 글 칸
pub type Buf = Txt<160>;

impl<const N: usize> core::fmt::Write for Txt<N> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for &c in s.as_bytes() {
            if self.n < self.b.len() {
                self.b[self.n] = c;
                self.n += 1;
            }
        }
        Ok(())
    }
}

impl<const N: usize> Default for Txt<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Txt<N> {
    pub const fn new() -> Self {
        Self { b: [0; N], n: 0 }
    }

    /// 글을 통째로 바꾼다
    pub fn set(&mut self, s: &str) {
        self.n = 0;
        let _ = core::fmt::Write::write_str(self, s);
    }

    pub fn as_str(&self) -> &str {
        // 칸 끝에서 잘린 글자는 버린다
        let mut n = self.n;
        while n > 0 && core::str::from_utf8(&self.b[..n]).is_err() {
            n -= 1;
        }
        core::str::from_utf8(&self.b[..n]).unwrap_or("")
    }
}

/// 마우스로 누를 수 있는 자리의 뜻 (9.0.23 `hit_add`). `i` = 줄 번호
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HitAct {
    /// 가리키면 그 줄을 고르기만
    Hover(u8),
    /// 가리키면 고르고 누르면 Enter
    Enter(u8),
    /// 값 줄: `vx` 부터 `end` 까지의 왼쪽 절반 = ←, 오른쪽 절반 = →, 그 앞은 Enter (9.0.23 `hc_val`)
    Value { i: u8, vx: u32, end: u32 },
    /// 속도·음량 막대 누르기·끌기: 막대 왼쪽 `x`, 너비 `w`
    Slider { i: u8, x: u32, w: u32 },
    /// MIDI 랙의 소리·좌우 손잡이 누르기·끌기
    Knob {
        i: u8,
        dev: u8,
        pan: bool,
        x: u32,
        w: u32,
    },
    /// 슬롯 확장 스위치 한 칸 또는 RESET 단추 (`bit` 1 = 슬롯 1, 2 = 슬롯 2, `pos` = [`slot_pos`])
    Slot { i: u8, bit: u8, pos: u8 },
    /// 화면 출력 카드
    Video { i: u8, k: u8 },
    /// 소리 출력 카드
    Audio { i: u8, k: u8 },
    /// 품질 카드 (k: 0 저품질 · 1 고품질)
    Quality { i: u8, k: u8 },
    /// 출력 묶음의 탭
    Group(Tab),
    /// MIDI 하위 탭
    Sub(u8),
    /// "+ 음원 꽂기" 단추 (Ins 키와 같은 일)
    Ins,
    /// 받는 채널(·단자) 풀다운 열기 (9.0.23 `mt_open_chan`)
    Chan { i: u8, dev: u8 },
    /// 소리 탭 스위치의 한 단: 칸에 이 값을 바로
    Seg { i: u8, cell: u8, v: u8 },
}

const MAX_HITS: usize = 96;

/// 마지막으로 그린 화면의 누를 수 있는 자리들 (뒤에 넣은 것이 위)
struct Hits {
    a: [((u32, u32, u32, u32), HitAct); MAX_HITS],
    n: usize,
}

impl Hits {
    const fn new() -> Self {
        Self {
            a: [((0, 0, 0, 0), HitAct::Hover(0)); MAX_HITS],
            n: 0,
        }
    }

    fn add(&mut self, x: u32, y: u32, w: u32, h: u32, act: HitAct) {
        if self.n < MAX_HITS {
            self.a[self.n] = ((x, y, w, h), act);
            self.n += 1;
        }
    }

    fn at(&self, x: u32, y: u32) -> Option<HitAct> {
        self.a[..self.n]
            .iter()
            .rev()
            .find(|((hx, hy, w, h), _)| x >= *hx && x < hx + w && y >= *hy && y < hy + h)
            .map(|&(_, a)| a)
    }
}

pub struct PropWin {
    hits: Hits,
    /// 누른 채 끄는 중인 막대·손잡이
    drag: Option<HitAct>,
    pub tab: Tab,
    pub sel: usize,
    top: usize,
    /// 롬 · 음원 고르기 목록이 떠 있으면 그것 (떠 있는 동안 키는 이 목록이 받음)
    pick: Option<Pick>,
    /// 풀다운이 열릴 자리 (x, 칸 아래 y, 폭, 목록 아래 끝) — MIDI 랙을 그릴 때 그 기계의 롬 칸에서 잡음 (9.0.23 `mt_rom_x/y/w`)
    dd_at: Option<(u32, u32, u32, u32)>,
    /// 방금 고른 항목 (`MidiRomPicked` 뒤 [`PropWin::take_chosen`] 으로 받아 감)
    chosen: Option<PickItem>,
    /// 기계를 맞바꾼 뒤 선택을 그 기계 줄로 따라가게 (다음 그리기·키 때)
    follow: Option<usize>,
    /// 마지막으로 그린 기종 칸의 아래 왼쪽 (기종 고르기 팝업이 뜰 자리)
    pub mach_at: (u32, u32),
    /// 에뮬레이션 탭 아래 슬롯 배치표 (부르는 쪽이 그리기 전에 채움)
    pub slots: SlotMap,
    /// 슬롯 확장 줄에서 RESET 단추에 있음 (→ 키 차례: SLOT 1 · RESET · SLOT 2 · RESET · 상태 아이콘, 마스터님 2026-12-16)
    slot_rst: bool,
    /// 출력 장치 탭의 초점 카드 (열 0 = 왼쪽 화면 · 1 = 오른쪽 소리, 그 열에서 보이는 차례). `None` = 아직 안 움직임 → 고른 카드
    out_at: Option<(u8, u8)>,
}

/// 롬 · 음원 고르기 항목의 뜻 (부르는 쪽이 `PickItem` 의 파일 이름과 함께 적용)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickAct {
    /// 아무 일 없음 (안내 줄)
    Info,
    /// GM: 내장 FM
    Fm,
    /// GM: SoundFont 파일 (`PickItem::a` = 파일 이름)
    Sf,
    /// GS: GM 음원과 같은 SoundFont
    GsSame,
    /// GS: 이 기계만의 SoundFont 파일 (`PickItem::a` = 파일 이름, 9.0.23 `GsSoundFont`)
    GsSf,
    /// GS: SC-55 롬 묶음 (0 자동 · 1 mkII · 2 원판)
    Sc55Set(u8),
    /// MT-32: 자동으로 찾음
    MtAuto,
    /// MT-32: 롬 묶음 (`a` = 제어 롬, `b` = 소리 롬 파일 이름)
    MtSet,
    /// 기계 꽂기 (9.0.23 풀다운 5100): `MDK_*`
    Plug(u8),
    /// 기계 꽂기: GS 기종 하나 (`Sc55Set` 3..=16)
    PlugModel(u8),
    /// 기계가 꽂힌 단자 (5101)
    Jack(u8),
    /// 받는 채널: 모두 (5101)
    ChAll,
    /// 받는 채널: 기본값 (5101)
    ChDefault,
    /// MIDI 입력: 받지 않음 (5104)
    InOff,
    /// MIDI 입력: 이 IN 단자로 받기 (5104)
    In(u8),
    /// FM 음원 엔진 (`Pick::dev` = 0 MSX-MUSIC, 1 MSX-AUDIO)
    Engine(u8),
}

/// 풀다운이 열리는 자리의 종류
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickAt {
    /// 그 기계의 롬 칸 밑 (5103)
    Rom,
    /// 꽂기: 빈 자리 카드나 "꽂을 기계 종류" 줄 밑 (5100)
    Plug,
    /// 그 기계의 받는 채널 칸 밑 (5101)
    Chan,
    /// "MIDI 입력 장치" 줄 밑 (5104)
    In,
    /// 소리 탭의 엔진 칸 밑
    Engine,
}

/// 롬 · 음원 고르기 목록의 한 줄
#[derive(Clone, Copy, Debug)]
pub struct PickItem {
    pub label: Txt<96>,
    pub a: Txt<64>,
    pub b: Txt<64>,
    pub act: PickAct,
    /// 고를 수 있나 (롬이 모자라면 못 고름 — 줄은 보임)
    pub ok: bool,
    /// 지금 고른 것
    pub cur: bool,
    /// 고르면 기계의 종류별 설정(`MidiDev::opt`)으로 넣을 값 — MT-32 롬 묶음에서만 뜻이 있음 (0 MT-32 · 1 CM-32L)
    pub opt: u8,
    /// 이 PC 의 코어로는 못 돌림 ([`crate::midiguard::Block::code`], 0 = 됨) — 흐리게 그리고, 고르면 까닭을 알림
    pub block: u8,
}

impl PickItem {
    pub const fn new() -> Self {
        Self {
            label: Txt::new(),
            a: Txt::new(),
            b: Txt::new(),
            act: PickAct::Info,
            ok: true,
            cur: false,
            opt: 0,
            block: 0,
        }
    }
}

impl Default for PickItem {
    fn default() -> Self {
        Self::new()
    }
}

/// 한 번에 보일 고르기 줄 수 (SoundFont 목록은 이만큼까지)
pub const PICK_MAX: usize = 24;

/// 롬 · 음원 고르기 목록 (9.0.23 MIDI 탭 `mt_dd_sel` 의 풀다운)
pub struct Pick {
    /// 어느 기계의 목록인가
    pub dev: usize,
    /// 어디에 여는 목록인가
    pub at: PickAt,
    /// 마지막으로 그린 목록의 줄 자리 `(x, 첫 줄 y, 폭, 줄 높이, 보이는 줄 수)` — 마우스 맞춤용
    geo: (u32, u32, u32, u32, usize),
    pub title: Txt<64>,
    pub items: [PickItem; PICK_MAX],
    pub n: usize,
    sel: usize,
    top: usize,
}

impl Pick {
    pub fn new(dev: usize) -> Self {
        Self {
            dev,
            at: PickAt::Rom,
            geo: (0, 0, 0, 0, 0),
            title: Txt::new(),
            items: [PickItem::new(); PICK_MAX],
            n: 0,
            sel: 0,
            top: 0,
        }
    }

    /// 줄을 더한다 (가득 차면 버림). 지금 고른 줄이면 처음 선택이 거기로
    pub fn push(&mut self, it: PickItem) {
        if self.n < PICK_MAX {
            if it.cur {
                self.sel = self.n;
            }
            self.items[self.n] = it;
            self.n += 1;
        }
    }

    pub fn selected(&self) -> usize {
        self.sel
    }
}

const fn on_off(b: bool) -> S {
    if b { S::PrOn } else { S::Off }
}

/// 슬롯 배치표의 칸 하나 (9.0.23 `slot_label` 의 결과): `kind` 0 비어 있음 · 1 무엇이 있음 · 2 카트리지 자리(비어 있음) · 3 카트리지가 꽂힘 · 4 모르는 장치
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotCell {
    pub kind: u8,
    pub label: [u8; 40],
    pub n: usize,
    /// 카트리지 자리면 그 번호(0~7), 아니면 −1
    pub cart: i8,
}

impl SlotCell {
    pub const EMPTY: Self = Self {
        kind: 0,
        label: [0; 40],
        n: 0,
        cart: -1,
    };

    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.label[..self.n]).unwrap_or("")
    }

    /// 글을 덧붙인다 (칸이 차면 버림)
    pub fn push(&mut self, s: &str) {
        for &b in s.as_bytes() {
            if self.n < self.label.len() {
                self.label[self.n] = b;
                self.n += 1;
            }
        }
    }
}

/// 슬롯 배치표 (9.0.23 `draw_slot_map`): 기본 슬롯 0~3 마다 나뉘었나와 칸 4개
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotMap {
    pub sub: [bool; 4],
    pub cell: [[SlotCell; 4]; 4],
}

impl SlotMap {
    pub const fn new() -> Self {
        Self {
            sub: [false; 4],
            cell: [[SlotCell::EMPTY; 4]; 4],
        }
    }
}

impl Default for SlotMap {
    fn default() -> Self {
        Self::new()
    }
}





impl PropWin {
    pub const fn new(tab: Tab) -> Self {
        Self {
            hits: Hits::new(),
            drag: None,
            tab,
            sel: 0,
            top: 0,
            pick: None,
            dd_at: None,
            chosen: None,
            follow: None,
            mach_at: (0, 0),
            slots: SlotMap::new(),
            slot_rst: false,
            out_at: None,
        }
    }

    /// 롬 · 음원 고르기 목록을 띄운다 (`MidiRomOpen` 에 답해서)
    pub fn open_pick(&mut self, p: Pick) {
        self.pick = Some(p);
    }

    /// 기계 꽂기 풀다운 (9.0.23 `mt_dd_plug`, 5100). 처음 고른 줄 = "꽂을 기계 종류" 줄의 종류
    fn open_plug(&mut self, p: &Props) {
        use crate::midiguard::{check, load_of};
        let mut pk = Pick::new(0);
        pk.at = PickAt::Plug;
        let n = p.midi_devs.iter().take_while(|&&k| k != 0).count();
        let (w, gs) = (usize::from(p.midi_workers), p.midi_gs_set);
        let block = |kind: u8, set: u8| {
            let others = (0..n).map(|i| load_of(p.midi_devs[i], p.midi_opt[i], gs));
            check(w, others, load_of(kind, 0, set)).map_or(0, |b| b.code())
        };
        for &kind in &PLUG_KINDS {
            let mut it = PickItem::new();
            it.label.set(tr(Self::kind_name(kind)));
            it.act = PickAct::Plug(kind);
            it.block = block(kind, gs);
            pk.push(it);
        }
        // GS 기종 (마스터님 2026-12-11: MIDI 설정에서 만들어 둔 기종을 바로 꽂을 수 있게)
        for &(name, set) in &GS_MODELS {
            let mut it = PickItem::new();
            it.label.set(name);
            it.act = PickAct::PlugModel(set);
            it.block = block(MDK_GS, set);
            pk.push(it);
        }
        pk.sel = usize::from(p.midi_plug).min(PLUG_KINDS.len() - 1);
        self.pick = Some(pk);
    }

    /// 받는 채널(·단자) 풀다운 (9.0.23 `mt_dd_setting`, 5101). 단자 줄은 OUT 단자가 둘 이상일 때만
    fn open_chan(&mut self, dev: usize, p: &Props) {
        let mut pk = Pick::new(dev);
        pk.at = PickAt::Chan;
        let mut add = |label: &str, act, cur| {
            let mut it = PickItem::new();
            it.label.set(label);
            (it.act, it.cur) = (act, cur);
            pk.push(it);
        };
        if p.midi_jacks.count_ones() >= 2 {
            let mut jack = |name: &str, port: u8| {
                let mut b = Buf::new();
                let _ = lang::fill(&mut b, tr(S::PrDdJack), format_args!("{name}"));
                add(b.as_str(), PickAct::Jack(port), p.midi_port[dev] == port);
            };
            jack(tr(S::PrMidiJackAll), MDP_ANY);
            for j in 0..3u8 {
                if p.midi_jacks >> j & 1 != 0 {
                    jack(Self::jack_name(j), j);
                }
            }
        }
        add(tr(S::PrDdChAll), PickAct::ChAll, p.midi_rx[dev] == 0xFFFF);
        add(tr(S::PrDdChDef), PickAct::ChDefault, false);
        self.pick = Some(pk);
    }

    /// MIDI 입력 장치 풀다운 (9.0.23 `mt_open_in`, 5104)
    fn open_in(&mut self, p: &Props) {
        let mut pk = Pick::new(0);
        pk.at = PickAt::In;
        let mut add = |label: &str, act, cur| {
            let mut it = PickItem::new();
            it.label.set(label);
            (it.act, it.cur) = (act, cur);
            pk.push(it);
        };
        add(tr(S::PrMidiInOff), PickAct::InOff, !p.midi_in);
        let port = Self::in_port(p);
        if p.midi_jacks.count_ones() >= 2 {
            for j in 0..3u8 {
                if p.midi_jacks >> j & 1 != 0 {
                    let mut b = Buf::new();
                    let _ = lang::fill(
                        &mut b,
                        tr(S::PrMidiInUsbTo),
                        format_args!("{}", Self::in_jack_name(j)),
                    );
                    add(b.as_str(), PickAct::In(j), p.midi_in && port == j);
                }
            }
        } else {
            add(tr(S::PrMidiInUsb), PickAct::In(port), p.midi_in);
        }
        self.pick = Some(pk);
    }

    /// 엔진 풀다운
    fn open_engine(&mut self, dev: u8, p: &Props) {
        let mut pk = Pick::new(usize::from(dev));
        pk.at = PickAt::Engine;
        for (i, &name) in engines(dev).iter().enumerate() {
            let mut it = PickItem::new();
            it.label.set(name);
            it.act = PickAct::Engine(i as u8);
            it.cur = p.engine[usize::from(dev)] == i as u8;
            pk.push(it);
        }
        self.pick = Some(pk);
    }

    /// 풀다운에서 고른 줄을 적용한다 (못 고르는 줄이면 열린 채)
    fn pick_enter(&mut self, p: &mut Props) -> PropEvent {
        let Some(pk) = self.pick.as_ref() else {
            return PropEvent::None;
        };
        if pk.n == 0 {
            return PropEvent::None;
        }
        let (it, dev) = (pk.items[pk.sel], pk.dev);
        if it.block != 0 && it.ok {
            self.chosen = Some(it); // 목록은 열어 둔 채 까닭만 알림
            return PropEvent::MidiBlocked(it.block);
        }
        if !it.ok || it.act == PickAct::Info {
            return PropEvent::None;
        }
        self.pick = None;
        match it.act {
            PickAct::Plug(kind) => return PropEvent::MidiPlug(kind),
            PickAct::PlugModel(set) => return PropEvent::MidiPlugModel(set),
            PickAct::Engine(v) => {
                p.engine[dev] = v;
                return PropEvent::Changed;
            }
            PickAct::Jack(port) => p.midi_port[dev] = port,
            PickAct::ChAll => p.midi_rx[dev] = 0xFFFF,
            PickAct::ChDefault => p.midi_rx[dev] = Self::default_rx(p.midi_devs[dev]),
            PickAct::InOff => {
                p.midi_in = false;
                return PropEvent::MidiIn;
            }
            PickAct::In(j) => {
                (p.midi_in, p.midi_in_port) = (true, j);
                return PropEvent::MidiIn;
            }
            _ => {
                self.chosen = Some(it);
                return PropEvent::MidiRomPicked(dev);
            }
        }
        PropEvent::MidiDevSet(dev)
    }

    /// 마우스 한 번 (9.0.23 `mouse_frame` + `hc_val`·`hc_slide`·`hc_mt`·`hc_ddsel`·`hc_ddclose`): 가리키면 고르고, 누르면 키와 같은 일,
    /// 휠 = ↑/↓, 오른쪽 단추 = Esc, 막대·손잡이는 누른 채 끌 수 있음. 풀다운이 열려 있으면 그것만 듣고 밖을 누르면 닫음
    pub fn mouse(&mut self, m: &Ptr, p: &mut Props) -> PropEvent {
        if !m.held {
            self.drag = None;
        }
        if m.press & 2 != 0 {
            self.drag = None;
            return self.key(Key::Esc, p);
        }
        if m.wheel != 0 {
            let k = if m.wheel > 0 { Key::Up } else { Key::Down };
            for _ in 0..m.wheel.unsigned_abs().min(15) {
                self.key(k, p);
            }
            return PropEvent::None;
        }
        let (x, y) = (m.x.max(0) as u32, m.y.max(0) as u32);
        let click = m.press & 1 != 0;
        if let Some(pk) = self.pick.as_mut() {
            let (gx, gy, gw, rh, vis) = pk.geo;
            let row = (rh != 0 && x >= gx && x < gx + gw && y >= gy)
                .then(|| ((y - gy) / rh) as usize)
                .filter(|&k| k < vis && pk.top + k < pk.n);
            match row {
                Some(k) => {
                    if m.moved || click {
                        pk.sel = pk.top + k;
                    }
                    if click {
                        return self.pick_enter(p);
                    }
                }
                None if click => self.pick = None,
                None => {}
            }
            return PropEvent::None;
        }
        if let Some(d) = self.drag {
            return self.drag_to(d, x, p);
        }
        let Some(hit) = self.hits.at(x, y) else {
            return PropEvent::None;
        };
        let row = match hit {
            HitAct::Hover(i) | HitAct::Enter(i) => Some(i),
            HitAct::Value { i, .. }
            | HitAct::Slider { i, .. }
            | HitAct::Knob { i, .. }
            | HitAct::Slot { i, .. }
            | HitAct::Video { i, .. }
            | HitAct::Audio { i, .. }
            | HitAct::Quality { i, .. }
            | HitAct::Chan { i, .. }
            | HitAct::Seg { i, .. } => Some(i),
            HitAct::Group(_) | HitAct::Sub(_) | HitAct::Ins => None,
        };
        if (m.moved || click)
            && let Some(i) = row
        {
            self.sel = usize::from(i);
            self.slot_rst = matches!(hit, HitAct::Slot { pos: 2, .. });
        }
        if !click {
            return PropEvent::None;
        }
        match hit {
            HitAct::Hover(_) => {}
            HitAct::Enter(_) => return self.key(Key::Enter, p),
            HitAct::Value { vx, end, .. } => {
                // 스위치 줄은 어디를 눌러도 켜고 끔 (←/→ 는 이동 키라 값을 바꾸지 않음)
                let sw = rows(self.tab, p)
                    .as_slice()
                    .get(self.sel)
                    .is_some_and(|&r| is_switch(r));
                let k = if x < vx || sw {
                    Key::Enter
                } else if x < vx + end.saturating_sub(vx) / 2 {
                    Key::Left
                } else {
                    Key::Right
                };
                return self.key(k, p);
            }
            HitAct::Slider { .. } | HitAct::Knob { .. } => {
                self.drag = Some(hit);
                return self.drag_to(hit, x, p);
            }
            HitAct::Slot { bit, pos, .. } => {
                if p.slot_lock & bit != 0 {
                    return PropEvent::Locked; // 기종 내장 장치 때문에 켤 수 없음 — 알림만
                }
                slot_set(p, bit, pos);
                return PropEvent::Changed;
            }
            HitAct::Video { i, k } => {
                match rows(self.tab, p).as_slice().get(usize::from(i)) {
                    Some(Row::VAspect) => p.vid.aspect = k.min(2),
                    Some(Row::VVdp) => p.vdp_kind = vdp_pick(p, k),
                    Some(Row::ShotArea) => p.shot_full = k == 0,
                    Some(Row::VMonitor) => p.vid.monitor = k & 3,
                    Some(Row::Icons) => {
                        use crate::status::IconsMode as M;
                        p.icons = [M::On, M::Always, M::Off][usize::from(k.min(2))];
                    }
                    _ => {
                        p.video_out = k;
                        self.out_at = Some((0, k));
                    }
                }
                return PropEvent::Changed;
            }
            HitAct::Audio { k, .. } => {
                // `k` = 보이는 카드 차례
                let (cards, n) = Self::audio_cards(p);
                if usize::from(k) < n {
                    p.audio_out = cards[usize::from(k)].0.value();
                    self.out_at = Some((1, k));
                }
                return PropEvent::Changed;
            }
            HitAct::Quality { k, .. } => {
                set_quality(p, k == 1);
                return PropEvent::MidiFx;
            }
            HitAct::Group(t) => self.goto_tab(t),
            HitAct::Ins => return self.key(Key::Insert, p),
            HitAct::Sub(n) => {
                p.midi_sub = n;
                (self.sel, self.top) = (1, 0);
            }
            HitAct::Chan { dev, .. } => self.open_chan(usize::from(dev), p),
            HitAct::Seg { cell, v, .. } => {
                if p.snd[usize::from(cell)].present {
                    return PropEvent::SndSet(cell, v);
                }
            }
        }
        PropEvent::None
    }

    /// 막대·손잡이를 `x` 자리 값으로 (밖은 끝으로 당김)
    fn drag_to(&mut self, d: HitAct, x: u32, p: &mut Props) -> PropEvent {
        let frac =
            |bx: u32, bw: u32, max: u32| ((x.clamp(bx, bx + bw) - bx) * max / bw.max(1)) as i32;
        match d {
            HitAct::Slider { i, x: bx, w } => {
                let f = frac(bx, w, 1000);
                match rows(self.tab, p).as_slice().get(usize::from(i)) {
                    Some(Row::Speed) => {
                        // 막대 표시(10~1000 %)의 거꾸로, 키처럼 5 % 단위
                        let v = ((10 + f * 990 / 1000 + 2) / 5 * 5).clamp(10, 1000) as u64;
                        if v == p.speed {
                            return PropEvent::None;
                        }
                        p.speed = v;
                    }
                    Some(Row::R800) => {
                        let v = ((10 + f * 490 / 1000 + 2) / 5 * 5).clamp(10, 500) as u64;
                        if v == p.r800_pct {
                            return PropEvent::None;
                        }
                        p.r800_pct = v;
                    }
                    Some(
                        &r @ (Row::VGamma
                        | Row::VBright
                        | Row::VContrast
                        | Row::VSatur
                        | Row::VScan
                        | Row::VBlur
                        | Row::VGlow
                        | Row::VNoise),
                    ) => {
                        let snap = |v: i32, st: i32| (v + st / 2) / st * st;
                        let old = p.vid;
                        match r {
                            Row::VGamma => {
                                p.vid.gamma = snap(50 + f * 150 / 1000, 10).clamp(50, 200) as u8
                            }
                            Row::VBright => p.vid.bright = snap(f / 10, 5).clamp(0, 100) as i8 - 50,
                            Row::VContrast => {
                                p.vid.contrast = snap(50 + f / 10, 5).clamp(50, 150) as u8
                            }
                            Row::VSatur => p.vid.satur = snap(f / 5, 10).clamp(0, 200) as u8,
                            Row::VScan => p.vid.scanlines = snap(f / 10, 5).clamp(0, 100) as u8,
                            Row::VBlur => p.vid.blur = snap(f / 10, 10).clamp(0, 100) as u8,
                            Row::VGlow => p.vid.glow = snap(f / 10, 10).clamp(0, 100) as u8,
                            _ => p.vid.noise = snap(f / 10, 10).clamp(0, 100) as u8,
                        }
                        if p.vid == old {
                            return PropEvent::None;
                        }
                    }
                    Some(Row::Volume) => {
                        let v = (f / 10) as u8;
                        if v == p.volume {
                            return PropEvent::None;
                        }
                        p.volume = v;
                    }
                    _ => return PropEvent::None,
                }
                PropEvent::Changed
            }
            // 9.0.23 `mt_set_bar`: 0~200 → 소리는 반, 좌우는 -100~100 (가운데 둘레는 0). 소리를 올리면 끔이 풀림
            HitAct::Knob {
                dev, pan, x: bx, w, ..
            } => {
                let (f, dev) = (frac(bx, w, 200), usize::from(dev));
                if pan {
                    let v = f - 100;
                    let v = if v > -8 && v < 8 {
                        0
                    } else {
                        v.clamp(-100, 100)
                    } as i8;
                    if v == p.midi_pan[dev] {
                        return PropEvent::None;
                    }
                    p.midi_pan[dev] = v;
                } else {
                    let v = (f / 2).min(100) as u8;
                    if v == p.midi_vol[dev] && (v == 0 || p.midi_mute >> dev & 1 == 0) {
                        return PropEvent::None;
                    }
                    p.midi_vol[dev] = v;
                    if v > 0 {
                        p.midi_mute &= !(1 << dev);
                    }
                }
                PropEvent::MidiDevSet(dev)
            }
            _ => PropEvent::None,
        }
    }

    /// 방금 고른 항목 (`MidiRomPicked` 에 답해서, 한 번만)
    pub fn take_chosen(&mut self) -> Option<PickItem> {
        self.chosen.take()
    }

    /// 고르기 목록이 떠 있나
    pub fn picking(&self) -> bool {
        self.pick.is_some()
    }

    fn name(r: Row) -> &'static str {
        match r {
            Row::Dip(c) => return cell_name(usize::from(c)),
            Row::Engine(_) => return l3("엔진", "Engine", "エンジン"),
            Row::R800 => return l3("R800 속도", "R800 speed", "R800 速度"),
            Row::Quality => return l3("품질", "Quality", "品質"),
            Row::ShotArea => return l3("화면 저장 · 녹화에 담을 것", "Screenshot & video area", "画面保存・録画の範囲"),
            Row::VSharp => return l3("화질 보정 (선명도·색)", "Picture correction", "画質補正 (鮮明さ・色)"),
            Row::OutJack(0) => {
                return l3("MSX-MIDI", "MSX-MIDI", "MSX-MIDI");
            }
            Row::OutJack(1) => return "SFG OUT",
            Row::OutJack(_) => return "Music Module",
            _ => {}
        }
        tr(match r {
            Row::Tab => S::PrTab,
            Row::Machine => S::PrMachine,
            Row::SlotExpand | Row::SlotExpand2 => S::PrSlotExpander,
            Row::Speed | Row::R800 => S::PrEmuCore, // R800 은 위에서 먼저 돌려줌
            Row::SpeedMax => S::PrSpeedMax,
            Row::Icons => S::FxIconsMenu,
            Row::FwSwitch => S::PrFrontSw,
            Row::AutoCtrl => S::PrAutoCtrl,
            Row::BootCtrl => S::PrBootCtrl,
            Row::DiskAccel => S::PrDiskAccel,
            Row::VAspect => S::FxAspect,
            Row::VVdp => S::VdpKind,
            Row::VFast => S::VdpFast,
            Row::VSharp => S::VdpFast, // 위에서 먼저 돌려줌
            Row::VdpTiming => S::PrVdpTiming,
            Row::ShotArea => S::PrVdpTiming, // 위에서 먼저 돌려줌
            Row::VMonitor => S::FxMonitor,
            Row::VMonEmu => S::FxMonEmu,
            Row::VGamma => S::FxGamma,
            Row::VBright => S::FxBright,
            Row::VContrast => S::FxContrast,
            Row::VSatur => S::FxSatur,
            Row::VReset => S::FxVideoReset,
            Row::VScan => S::FxScanlines,
            Row::VBlur => S::FxBlur,
            Row::VGlow => S::FxGlow,
            Row::VNoise => S::FxNoise,
            Row::SprShow => S::PrSprShow,
            Row::SprNoLimit => S::PrSprNolimit,
            Row::Dip(_) | Row::Engine(_) | Row::OutJack(_) | Row::Quality => S::MbSound, // 위에서 돌아감
            Row::Mixer => S::MbMixerMenu,
            Row::VideoOut => S::PrVidOut,
            Row::AudioOut => S::PrAudioOut,
            Row::Volume => S::PrVolume,
            Row::Stereo => S::MbStereo,
            Row::MidiDev(_) => S::PrMidiDev,
            Row::MidiRom(_) => S::PrMidiRom,
            Row::MidiCh(_) => S::PrMidiCh,
            Row::MidiJack(_) => S::PrMidiJack,
            Row::MidiVol(_) => S::MtVolCap,
            Row::MidiPan(_) => S::MtPanCap,
            Row::MidiTest(_) => S::PrMidiTest,
            Row::MidiPlugKind => S::PrMidiPlugKind,
            Row::MidiMixer => S::MbMidiMixerMenu,
            Row::MidiIn => S::PrMidiIn,
            Row::MidiSub => S::PrMidiSub,
            Row::FxOn => S::PrFxOn,
            Row::FxRev => S::PrFxRev,
            Row::FxLen => S::PrFxLen,
            Row::FxCho => S::PrFxCho,
            Row::FxDefault => S::PrFxDefault,
            Row::FxTest => S::PrFxTest,
            Row::FxMtReal => S::PrFxMtReal,
            Row::FxMtRev => S::PrFxMtRev,
            Row::Resume1 => S::PrResume1,
            Row::Resume2 => S::PrResume2,
            Row::InputDev => S::MbInputDev,
            Row::NetWifi => S::MbNetWifi,
            Row::NetWired => S::MbNetWired,
            Row::Close => S::Back,
        })
    }

    /// 다시 시작해야 쓰이는 값: "값 (다시 시작한 뒤)"
    fn later(b: &mut Buf, v: &str) {
        let _ = lang::fill(b, tr(S::PrRestart), format_args!("{v}"));
    }

    fn value(&self, r: Row, p: &Props, machine: &str, b: &mut Buf) {
        use core::fmt::Write;
        let _ = match r {
            Row::Tab => {
                let i = TABS.iter().position(|&t| t == self.tab).unwrap_or(0);
                write!(b, "{}  {}/{}", self.tab.name(), i + 1, TABS.len())
            }
            Row::Machine => write!(b, "{machine}  {}", tr(S::PrOpen)),
            Row::SlotExpand | Row::SlotExpand2 => {
                let bit = if r == Row::SlotExpand { 1 } else { 2 };
                Self::later(b, slot_label(slot_pos(p, bit)));
                Ok(())
            }
            // 최대 속도를 켜면 Z-80 과 R800 둘 다 제한 없이 돈다: 막대는 끝까지, 값은 "최대" (저장된 % 는 그대로 — 끄면 되돌아옴)
            Row::Speed | Row::R800 if p.speed_max => b.write_str(l3("최대", "Max", "最大")),
            Row::Speed => write!(b, "{}%", p.speed),
            Row::R800 => {
                // 실제 클럭 7.159 MHz 기준 (9.0.23 `sl_r800_item`): R800 % × 배수
                let eff = p.r800_pct * p.speed / 100;
                write!(b, "{eff}%")
            }
            Row::SpeedMax => b.write_str(tr(on_off(p.speed_max))),
            Row::Icons => b.write_str(tr(match p.icons {
                crate::status::IconsMode::On => S::FxIconsOn,
                crate::status::IconsMode::Always => S::FxIconsAlways,
                crate::status::IconsMode::Off => S::FxIconsOff,
            })),
            Row::FwSwitch => {
                Self::later(b, tr(on_off(p.fw_switch)));
                Ok(())
            }
            Row::VdpTiming => b.write_str(tr(on_off(p.vdp_timing))),
            Row::ShotArea => b.write_str(shot_area_label(p.shot_full)),
            Row::SprShow => b.write_str(tr(on_off(!p.spr_hide))),
            Row::SprNoLimit => b.write_str(tr(on_off(p.spr_nolimit))),
            Row::Dip(c) => b.write_str(cell_state(usize::from(c), p.snd[usize::from(c)])),
            Row::OutJack(j) => b.write_str(tr(on_off(p.midi_jack_on >> j & 1 != 0))),
            Row::Engine(d) => {
                let v = usize::from(p.engine[usize::from(d)]);
                let _ = b.write_str(engines(d).get(v).copied().unwrap_or(engines(d)[0]));
                if v == 0 {
                    let _ = b.write_str(l3(" (기본)", " (default)", " (標準)"));
                }
                Ok(())
            }
            Row::VideoOut => {
                let mut t = Buf::new();
                let _ = write!(t, "{} / {}", p.video_out + 1, p.video_outs.max(1));
                Self::later(b, t.as_str());
                Ok(())
            }
            Row::AudioOut => {
                use crate::sndsel::Entry;
                let e = crate::sndsel::shown(p.audio_out, crate::sndsel::Present::from_bits(p.audio_has));
                let name = Self::audio_name(e, p);
                // HDA 핀(스피커·HDMI)은 다시 시작한 뒤, 자동·USB 는 곧바로
                if matches!(e, Entry::Speaker | Entry::Hdmi) {
                    Self::later(b, name);
                } else {
                    let _ = b.write_str(name);
                }
                Ok(())
            }
            Row::Volume => write!(b, "{}", p.volume),
            Row::Stereo => b.write_str(tr(if p.stereo { S::PrStereoOn } else { S::PrMono })),
            Row::MidiDev(i) => match p.midi_devs.get(usize::from(i)).copied().unwrap_or(MDK_NONE) {
                MDK_NONE => b.write_str(tr(S::PrMidiEmpty)),
                k => {
                    // 줄 오른쪽의 짧은 상태 (9.0.23 `mt_short_status`)
                    let st = p.midi_stat[usize::from(i).min(MIDI_DEV_MAX - 1)];
                    if st.as_str().is_empty() {
                        write!(b, "{}  [{}]", tr(Self::kind_name(k)), tr(S::PrUnplug))
                    } else {
                        write!(
                            b,
                            "{} - {}  [{}]",
                            tr(Self::kind_name(k)),
                            st.as_str(),
                            tr(S::PrUnplug)
                        )
                    }
                }
            },
            Row::MidiVol(i) => lang::fill(
                b,
                tr(S::MtVolVal),
                format_args!("{}", p.midi_vol[usize::from(i).min(MIDI_DEV_MAX - 1)]),
            ),
            Row::MidiPan(i) => {
                let v = p.midi_pan[usize::from(i).min(MIDI_DEV_MAX - 1)];
                if v == 0 {
                    b.write_str(tr(S::MtPanCenter))
                } else {
                    write!(b, "{} {}", if v < 0 { 'L' } else { 'R' }, v.unsigned_abs())
                }
            }
            Row::MidiRom(i) => {
                b.write_str(p.midi_rom[usize::from(i).min(MIDI_DEV_MAX - 1)].as_str())
            }
            Row::MidiCh(i) => Self::chan_text(p.midi_rx[usize::from(i).min(MIDI_DEV_MAX - 1)], b),
            Row::MidiJack(i) => match p.midi_port[usize::from(i).min(MIDI_DEV_MAX - 1)] {
                MDP_ANY => b.write_str(tr(S::PrMidiJackAll)),
                n => b.write_str(Self::jack_name(n)),
            },
            Row::MidiTest(_) => b.write_str(tr(S::PrMidiTestGo)),
            Row::MidiIn => Self::midi_in_text(p, b),
            Row::MidiSub => {
                if p.midi_sub == 1 {
                    b.write_str(tr(S::PrMidiSubFx))
                } else {
                    let n = p.midi_devs.iter().take_while(|&&k| k != MDK_NONE).count();
                    let _ = lang::fill(
                        b,
                        tr(if p.midi_bad > 0 {
                            S::PrMidiSubBad
                        } else {
                            S::PrMidiSubDev
                        }),
                        format_args!("{n}"),
                    );
                    Ok(())
                }
            }
            Row::FxOn => b.write_str(tr(on_off(p.fx.on))),
            Row::FxRev => Self::pct_text(p.fx.rev, false, b),
            Row::FxLen => Self::pct_text(p.fx.len, true, b),
            Row::FxCho => Self::pct_text(p.fx.cho, false, b),
            Row::FxDefault => b.write_str(tr(S::PrFxDefaultGo)),
            Row::FxTest => b.write_str(tr(S::PrMidiTestGo)),
            Row::FxMtReal => b.write_str(tr(on_off(p.fx.real))),
            Row::Quality => b.write_str(match quality_of(p) {
                1 => l3("저품질", "Low", "低品質"),
                2 => l3("고품질", "High", "高品質"),
                _ => l3("사용자 설정", "Custom", "ユーザー設定"),
            }),
            Row::FxMtRev => b.write_str(tr([
                S::PrFxMtRev0,
                S::PrFxMtRev1,
                S::PrFxMtRev2,
                S::PrFxMtRev3,
                S::PrFxMtRev4,
            ][usize::from(p.fx.mt_rev.min(4))])),
            Row::MidiPlugKind => b.write_str(tr(Self::kind_name(
                PLUG_KINDS[usize::from(p.midi_plug).min(PLUG_KINDS.len() - 1)],
            ))),
            Row::AutoCtrl => b.write_str(tr(on_off(p.auto_ctrl))),
            Row::BootCtrl => b.write_str(tr(on_off(p.boot_ctrl))),
            Row::DiskAccel => b.write_str(tr(on_off(p.disk_accel))),
            Row::VFast => b.write_str(tr(on_off(p.v9968_fast))),
            Row::VSharp => b.write_str(tr(on_off(p.vid_sharp))),
            Row::Resume1 => b.write_str(tr(on_off(p.resume1))),
            Row::Resume2 => b.write_str(tr(on_off(p.resume2))),
            Row::VAspect => b
                .write_str(tr([S::FxAspectSq, S::FxAspectTv, S::FxAspectFull]
                    [usize::from(p.vid.aspect.min(2))])),
            Row::VVdp => b.write_str(vdp_chips(p.vdp_own).0[usize::from(vdp_shown(p))]),
            Row::VMonitor => b.write_str(
                [
                    tr(S::FxMonColor),
                    tr(S::FxMonBw),
                    tr(S::FxMonGreen),
                    tr(S::FxMonAmber),
                ][usize::from(p.vid.monitor & 3)],
            ),
            Row::VMonEmu => b.write_str(
                [
                    tr(S::FxMemuNone),
                    tr(S::FxMemuMon),
                    tr(S::FxMemuYc),
                    tr(S::FxMemuYcn),
                    tr(S::FxMemuComp),
                    tr(S::FxMemuCompn),
                    "Scale 2x",
                    "Hq2x",
                ][usize::from(p.vid.mon_emu % crate::fx::MON_EMU_N)],
            ),
            Row::VGamma => write!(
                b,
                "{}.{}{}",
                p.vid.gamma / 100,
                p.vid.gamma % 100 / 10,
                p.vid.gamma % 10
            ),
            Row::VBright => write!(b, "{:+}", p.vid.bright),
            Row::VContrast => write!(b, "{}%", p.vid.contrast),
            Row::VSatur => write!(b, "{}%", p.vid.satur),
            Row::VScan | Row::VBlur | Row::VGlow | Row::VNoise => {
                let v = match r {
                    Row::VScan => p.vid.scanlines,
                    Row::VBlur => p.vid.blur,
                    Row::VGlow => p.vid.glow,
                    _ => p.vid.noise,
                };
                if v == 0 {
                    b.write_str(tr(S::Off))
                } else {
                    write!(b, "{v}%")
                }
            }
            Row::VReset => Ok(()),
            Row::Mixer | Row::MidiMixer | Row::InputDev | Row::NetWifi | Row::NetWired => {
                b.write_str(tr(S::PrOpen))
            }
            Row::Close => Ok(()),
        };
    }

    /// 세기 % 글 ("100 %", 잔향 길이는 100 이 "기본" — 9.0.23 공간 음향 카드)
    fn pct_text(v: i32, len: bool, b: &mut Buf) -> core::fmt::Result {
        use core::fmt::Write;
        if len && v == 100 {
            b.write_str(tr(S::PrFxDefaultWord))
        } else {
            write!(b, "{v} %")
        }
    }

    /// MIDI IN 단자 이름
    pub const fn in_jack_name(port: u8) -> &'static str {
        match port {
            0 => "MSX-MIDI IN",
            1 => "SFG MIDI IN",
            _ => "Music Module MIDI IN",
        }
    }

    /// MIDI 입력 줄의 글 (9.0.23 `mt_open_in` 풀다운의 지금 값): 받지 않음 · USB MIDI 장치로 받기(단자가 하나) · USB MIDI 장치 → 단자(둘 이상)
    fn midi_in_text(p: &Props, b: &mut Buf) -> core::fmt::Result {
        use core::fmt::Write;
        if !p.midi_in {
            return b.write_str(tr(S::PrMidiInOff));
        }
        if p.midi_jacks.count_ones() >= 2 {
            let _ = lang::fill(
                b,
                tr(S::PrMidiInUsbTo),
                format_args!("{}", Self::in_jack_name(Self::in_port(p))),
            );
        } else {
            b.write_str(tr(S::PrMidiInUsb))?;
        }
        b.write_str(tr(if p.midi_in_dev {
            S::PrMidiInFound
        } else {
            S::PrMidiInNodev
        }))
    }

    /// 지금 받는 IN 단자 (고른 것이 없어졌으면 있는 첫 단자 — 9.0.23 `mt_in_port`)
    pub fn in_port(p: &Props) -> u8 {
        if p.midi_jacks >> p.midi_in_port.min(7) & 1 != 0 {
            return p.midi_in_port;
        }
        (0..3u8).find(|&j| p.midi_jacks >> j & 1 != 0).unwrap_or(0)
    }

    /// MIDI OUT 단자 이름 (9.0.23 `mt_jack_src`)
    pub const fn jack_name(port: u8) -> &'static str {
        match port {
            0 => "MSX-MIDI OUT",
            1 => "SFG MIDI OUT",
            _ => "Music Module MIDI OUT",
        }
    }

    /// 받는 채널 비트 → "2 ~ 10"·"1, 11 ~ 16"·모두·없음 (9.0.23 `mt_chan_text`)
    pub fn chan_text(mask: u16, b: &mut Buf) -> core::fmt::Result {
        use core::fmt::Write;
        if mask == 0xFFFF {
            return b.write_str(tr(S::PrMidiChAll));
        }
        if mask == 0 {
            return b.write_str(tr(S::PrMidiChNone));
        }
        let mut c = 0u32;
        let mut first = true;
        while c < 16 {
            if mask >> c & 1 == 0 {
                c += 1;
                continue;
            }
            let mut e = c;
            while e + 1 < 16 && mask >> (e + 1) & 1 != 0 {
                e += 1;
            }
            if !first {
                b.write_str(", ")?;
            }
            first = false;
            write!(b, "{}", c + 1)?;
            if e > c {
                b.write_str(if e > c + 1 { " ~ " } else { ", " })?;
                write!(b, "{}", e + 1)?;
            }
            c = e + 1;
        }
        Ok(())
    }

    /// 기계 종류별 받는 채널 기본값 (9.0.23: MT-32 = 2~10, 그 밖 = 모두)
    pub const fn default_rx(kind: u8) -> u16 {
        if kind == MDK_MT32 { 0x03FE } else { 0xFFFF }
    }

    /// 기계 종류의 글 (9.0.23 `mt_dd_plug`)
    pub const fn kind_name(k: u8) -> S {
        match k {
            MDK_MT32 => S::PrKindMt32,
            MDK_GS => S::PrKindSc55,
            MDK_USB => S::PrKindUsb,
            MDK_FILE => S::PrKindFile,
            _ => S::PrKindGm,
        }
    }

    /// 소리 출력 줄의 이름 (USB 는 장치 이름)
    fn audio_name(e: crate::sndsel::Entry, p: &Props) -> &str {
        use crate::sndsel::Entry;
        match e {
            Entry::Auto => tr(S::PrAudioAuto),
            Entry::Speaker => tr(S::PrSndSpk),
            Entry::Hdmi => tr(S::PrSndHdmi),
            Entry::Usb if p.audio_usb.as_str().is_empty() => tr(S::PrSndUsb),
            Entry::Usb => p.audio_usb.as_str(),
        }
    }

    /// 소리 출력 카드들: (줄, 알약) — 알약 1 = 고른 것("사용 중"), 4 = 자동으로 지금 소리가 나는 곳("소리 남"), 2 = 있음("연결됨")
    fn audio_cards(p: &Props) -> ([(crate::sndsel::Entry, u8); 4], usize) {
        use crate::sndsel::{Entry, Present};
        let pr = Present::from_bits(p.audio_has);
        let (e, n) = crate::sndsel::entries(pr);
        let pick = crate::sndsel::shown(p.audio_out, pr);
        let mut out = [(Entry::Auto, 2u8); 4];
        for (o, &x) in out.iter_mut().zip(&e[..n]) {
            let badge = if x == pick {
                1
            } else if pick == Entry::Auto && x.value() == p.audio_now {
                4
            } else {
                2
            };
            *o = (x, badge);
        }
        (out, n)
    }

    /// 출력 장치 탭 카드 수 (왼쪽 화면, 오른쪽 소리)
    fn out_counts(p: &Props) -> (u8, u8) {
        (p.video_outs.clamp(1, 6), Self::audio_cards(p).1 as u8)
    }

    /// 출력 장치 탭의 초점 카드 (열, 차례) — 아직 안 움직였으면 지금 고른 줄의 고른 카드. 줄이 사라졌으면(USB 를 뺌) 남은 카드 안으로.
    fn out_focus(&self, p: &Props) -> (u8, u8) {
        let (nv, na) = Self::out_counts(p);
        let (col, i) = self.out_at.unwrap_or_else(|| {
            let rr = rows(self.tab, p);
            if rr.as_slice().get(self.sel) == Some(&Row::AudioOut) {
                let (cards, n) = Self::audio_cards(p);
                (1, cards[..n].iter().position(|c| c.1 == 1).unwrap_or(0) as u8)
            } else {
                (0, p.video_out)
            }
        });
        let n = if col == 0 { nv } else { na };
        (col.min(1), i.min(n.saturating_sub(1)))
    }

    /// 출력 장치 탭 키: 화살표는 화면 배치대로 **이동만** (↑·↓ 같은 열 안, ←·→ 왼쪽 화면 열 ↔ 오른쪽 소리 열의 같은 높이 카드),
    /// Enter·Space = 초점 카드를 고름, `[`·`]` = 그 열에서 앞·뒤 카드를 고름(초점도 따라감), `\` = 처음 값(첫째 화면·자동). 다른 키는 `None`(공통 처리).
    fn out_key(&mut self, k: Key, p: &mut Props) -> Option<PropEvent> {
        let (nv, na) = Self::out_counts(p);
        let (mut col, mut i) = self.out_focus(p);
        let len = |c: u8| if c == 0 { nv } else { na };
        let mut ev = PropEvent::None;
        match k {
            Key::Up => i = i.saturating_sub(1),
            Key::Down => i = (i + 1).min(len(col).saturating_sub(1)),
            Key::Left => col = 0,
            Key::Right => col = 1,
            Key::Enter | Key::Space | Key::PanLeft | Key::PanRight | Key::PanCenter => {
                let n = i32::from(len(col).max(1));
                i = match k {
                    Key::PanLeft => (i32::from(i) - 1).rem_euclid(n) as u8,
                    Key::PanRight => (i32::from(i) + 1).rem_euclid(n) as u8,
                    Key::PanCenter => 0,
                    _ => i,
                };
                if col == 0 {
                    p.video_out = i;
                } else {
                    let (cards, n) = Self::audio_cards(p);
                    p.audio_out = cards[usize::from(i).min(n - 1)].0.value();
                }
                ev = PropEvent::Changed;
            }
            _ => return None,
        }
        let i = i.min(len(col).saturating_sub(1));
        self.out_at = Some((col, i));
        let want = if col == 0 { Row::VideoOut } else { Row::AudioOut };
        let rr = rows(self.tab, p);
        if let Some(s) = rr.as_slice().iter().position(|&r| r == want) {
            self.sel = s;
        }
        Some(ev)
    }

    /// 키 하나를 처리한다. 값은 `p` 에 바로 반영한다.
    pub fn key(&mut self, k: Key, p: &mut Props) -> PropEvent {
        if let Some(pk) = self.pick.as_mut() {
            // 롬 · 음원 고르기 목록이 떠 있는 동안 키는 이 목록이 받는다 (Esc·← = 돌아가기, 창은 안 닫음)
            let n = pk.n.max(1);
            match k {
                Key::Up => pk.sel = (pk.sel + n - 1) % n,
                Key::Down => pk.sel = (pk.sel + 1) % n,
                Key::Esc | Key::Left => self.pick = None,
                Key::Enter => return self.pick_enter(p),
                _ => {}
            }
            return PropEvent::None;
        }
        self.apply_follow(p);
        let rr = rows(self.tab, p);
        let rs = rr.as_slice();
        let n = rs.len();
        self.sel = self.sel.min(n - 1);
        self.skip_hidden(rs, 1);
        if self.tab == Tab::Output
            && let Some(ev) = self.out_key(k, p)
        {
            return ev;
        }
        if self.tab == Tab::Sound {
            let cur = rs[self.sel];
            // 탭 줄의 ←/→ 는 탭 바꾸기 (아래 공통), 나머지 화살표는 보이는 배치대로
            if matches!(k, Key::Up | Key::Down)
                || (matches!(k, Key::Left | Key::Right) && cur != Row::Tab)
            {
                let to = snd_move(cur, k, p);
                self.sel = rs.iter().position(|&r| r == to).unwrap_or(self.sel);
                self.skip_hidden(rs, if k == Key::Up { -1 } else { 1 });
                return PropEvent::None;
            }
            match (cur, k) {
                (Row::Dip(c), Key::Enter | Key::Space) => {
                    let v = p.snd[usize::from(c)];
                    return if v.present {
                        PropEvent::SndSet(c, sndsw::flip_value(v))
                    } else {
                        PropEvent::None
                    };
                }
                (Row::Dip(c), Key::Auto) => {
                    let c9 = usize::from(c);
                    return if sndsw::can_follow(c9) && p.snd[c9].present {
                        PropEvent::SndSet(c, 0)
                    } else {
                        PropEvent::None
                    };
                }
                (Row::Engine(d), Key::Enter | Key::Space) => {
                    self.open_engine(d, p);
                    return PropEvent::None;
                }
                _ => {}
            }
        }
        // 소리 탭 스위치 칸 (MIDI 창의 단자는 `OutJack` 으로 단자마다 따로)
        if let (Row::Dip(c), Key::Enter | Key::Space) = (rs[self.sel], k) {
            let v = p.snd[usize::from(c)];
            return if v.present {
                PropEvent::SndSet(c, sndsw::flip_value(v))
            } else {
                PropEvent::None
            };
        }
        if let (Row::OutJack(j), Key::Enter | Key::Space) = (rs[self.sel], k) {
            return if p.midi_jacks >> j & 1 != 0 {
                PropEvent::MidiJackSet(j, p.midi_jack_on >> j & 1 == 0)
            } else {
                PropEvent::None
            };
        }
        // 슬롯 확장 줄의 Del = RESET (확장 카트리지와 안의 카트리지를 모두 뺌)
        if k == Key::Delete
            && self.tab == Tab::Emu
            && let r @ (Row::SlotExpand | Row::SlotExpand2) = rs[self.sel]
        {
            let bit = if r == Row::SlotExpand { 1 } else { 2 };
            if p.slot_lock & bit != 0 {
                return PropEvent::Locked;
            }
            slot_set(p, bit, 2);
            return PropEvent::Changed;
        }
        // Ins = 음원 꽂기 (맨 위 빈 자리에 꽂을 종류 풀다운)
        if k == Key::Insert {
            if self.tab == Tab::Midi && p.midi_sub == 0 {
                if p.midi_devs.contains(&MDK_NONE) {
                    if let Some(i) = rs.iter().position(|&r| matches!(r, Row::MidiDev(d) if p.midi_devs[usize::from(d)] == MDK_NONE)) {
                        self.sel = i;
                    }
                    self.open_plug(p);
                    return PropEvent::None;
                }
                return PropEvent::MidiPlug(
                    PLUG_KINDS[usize::from(p.midi_plug).min(PLUG_KINDS.len() - 1)],
                ); // 가득 참 알림
            }
            return PropEvent::None;
        }
        // MIDI 설정(음원 창): 화살표는 보이는 배치대로 이동만 한다 — 값은 Enter 로 목록을 열어 고름.
        // 소리·좌우 같은 조정 칸은 `[`·`]` 로 값을 바꾸고 `\`·Enter 로 처음 값 (마스터님 약속: 조정 키는 [ ] — 화살표는 늘 이동, 2026-12-12)
        let knob = self.tab == Tab::Midi && p.midi_sub == 0 && matches!(rs[self.sel], Row::MidiVol(_) | Row::MidiPan(_));
        if self.tab == Tab::Midi
            && p.midi_sub == 0
            && matches!(k, Key::Up | Key::Down | Key::Left | Key::Right)
        {
            let to = midi_move(rs[self.sel], k, rs);
            if let Some(i) = rs.iter().position(|&r| r == to) {
                self.sel = i;
            }
            return PropEvent::None;
        }
        let dir: i32 = match k {
            Key::Up => {
                self.sel = (self.sel + n - 1) % n;
                self.skip_hidden(rs, -1);
                self.slot_rst &= matches!(rs[self.sel], Row::SlotExpand | Row::SlotExpand2);
                return PropEvent::None;
            }
            Key::Down => {
                self.sel = (self.sel + 1) % n;
                self.skip_hidden(rs, 1);
                self.slot_rst &= matches!(rs[self.sel], Row::SlotExpand | Row::SlotExpand2);
                return PropEvent::None;
            }
            Key::Esc => return PropEvent::Close,
            // 9.0.23 `props_key`: Tab = 다음 탭(출력 묶음은 묶음 안에서), 숫자 1~3 = 출력 묶음의 탭 (출력 장치·화면 조정·효과)
            // 화면·효과 두 탭만 Tab 으로 서로 오간다 (다른 창은 탭 개념 없음)
            Key::Tab => {
                match self.tab {
                    Tab::Video => self.goto_tab(Tab::Effects),
                    Tab::Effects => self.goto_tab(Tab::Video),
                    // MIDI: 음원 ↔ 공간 음향
                    Tab::Midi => {
                        p.midi_sub = u8::from(p.midi_sub == 0);
                        (self.sel, self.top) = (1, 0);
                    }
                    _ => {}
                }
                return PropEvent::None;
            }
            Key::Num(_) => return PropEvent::None,
            Key::Left => -1,
            Key::Right => 1,
            Key::Enter => 0,
            Key::PanLeft if knob => -1,
            Key::PanRight if knob => 1,
            Key::PanCenter if knob => 0,
            _ => return PropEvent::None,
        };
        // 속성(Emu) 창: 스위치 줄에서 Enter = 켜고 끔, ←/→ = 이동 — 값을 바꾸지 않는다. 왼쪽 칸 ↔ 오른쪽 칸은 ↑·↓ 로만 (마스터님 2026-12-16)
        if dir != 0 && self.tab == Tab::Emu {
            let go = |me: &mut Self, to: Row| {
                me.sel = rs.iter().position(|&r| r == to).unwrap_or(me.sel)
            };
            // 슬롯 줄: → = SLOT 1 · 그 RESET · SLOT 2 · 그 RESET · 상태 아이콘 차례, ← = 거꾸로 (잠긴 슬롯의 RESET 은 건너뜀)
            let lk = |r: Row| p.slot_lock & if r == Row::SlotExpand { 1 } else { 2 } != 0;
            match (rs[self.sel], self.slot_rst, dir > 0) {
                (r @ (Row::SlotExpand | Row::SlotExpand2), false, true) if !lk(r) => self.slot_rst = true,
                (Row::SlotExpand, _, true) => {
                    self.slot_rst = false;
                    go(self, Row::SlotExpand2);
                }
                (Row::SlotExpand2, _, true) => {
                    self.slot_rst = false;
                    go(self, Row::Icons);
                }
                (Row::SlotExpand | Row::SlotExpand2, true, false) => self.slot_rst = false,
                (Row::SlotExpand2, false, false) => {
                    go(self, Row::SlotExpand);
                    self.slot_rst = !lk(Row::SlotExpand);
                }
                (Row::Icons, _, false) => {
                    go(self, Row::SlotExpand2);
                    self.slot_rst = !lk(Row::SlotExpand2);
                }
                (Row::SlotExpand, false, false) => {}
                _ => self.slot_rst = false,
            }
            if matches!(rs[self.sel], Row::SlotExpand | Row::SlotExpand2 | Row::Icons) {
                return PropEvent::None;
            }
            match rs[self.sel] {
                Row::SpeedMax
                | Row::Resume1
                | Row::Resume2
                | Row::AutoCtrl
                | Row::BootCtrl
                | Row::DiskAccel
                | Row::FwSwitch => {
                    // 오른쪽 칸 안에서만: ← = 위, → = 아래 (왼쪽 칸으로 건너가지 않음 — 칸 사이는 ↑·↓)
                    self.sel = (self.sel + if dir < 0 { n - 1 } else { 1 }) % n;
                    self.skip_hidden(rs, dir);
                    return PropEvent::None;
                }
                _ => {}
            }
        }
        // 다른 창의 스위치 줄도 같은 규칙: ←/→ 는 이동(←=위, →=아래), 값은 Enter 로만
        if dir != 0 && is_switch(rs[self.sel]) {
            self.sel = (self.sel + if dir < 0 { n - 1 } else { 1 }) % n;
            self.skip_hidden(rs, dir);
            return PropEvent::None;
        }
        let step = if dir == 0 { 1 } else { dir };
        let cyc = |v: u8, m: u8| (i32::from(v) + step).rem_euclid(i32::from(m.max(1))) as u8;
        match rs[self.sel] {
            Row::Tab => return PropEvent::None,
            // 기종은 보여주기만 한다 (바꾸는 곳은 메뉴 > 실행 > 기종)
            Row::Machine => return PropEvent::None,
            // 슬롯 1·2 는 서로 다른 스위치: Enter 한 번 = ON, 또 한 번 = OFF (RESET 은 단추·Del). 잠긴 슬롯은 알림만
            r @ (Row::SlotExpand | Row::SlotExpand2) => {
                let bit = if r == Row::SlotExpand { 1 } else { 2 };
                if p.slot_lock & bit != 0 {
                    return PropEvent::Locked;
                }
                // RESET 단추에 있으면 Enter = RESET 누름, 아니면 ON ↔ OFF
                slot_set(p, bit, if self.slot_rst { 2 } else { u8::from(slot_pos(p, bit) == 0) });
            }
            Row::R800 => {
                p.r800_pct = if dir == 0 {
                    100
                } else {
                    (p.r800_pct as i64 + 5 * i64::from(dir)).clamp(10, 500) as u64
                };
            }
            Row::Speed => {
                // 9.0.23 A_SPEED_UP/DOWN: 5 % 씩 10~1000, Enter = 보통(100)
                p.speed = if dir == 0 {
                    100
                } else {
                    (p.speed as i64 + 5 * i64::from(dir)).clamp(10, 1000) as u64
                };
            }
            Row::SpeedMax => p.speed_max = !p.speed_max,
            Row::Icons => {
                use crate::status::IconsMode as M;
                let order = [M::On, M::Always, M::Off];
                let i = order.iter().position(|m| *m == p.icons).unwrap_or(0) as i32;
                p.icons = order[(i + if dir == 0 { 1 } else { dir }).rem_euclid(3) as usize];
            }
            Row::FwSwitch => p.fw_switch = !p.fw_switch,
            Row::AutoCtrl => p.auto_ctrl = !p.auto_ctrl,
            Row::BootCtrl => p.boot_ctrl = !p.boot_ctrl,
            Row::DiskAccel => p.disk_accel = !p.disk_accel,
            Row::VFast => p.v9968_fast = !p.v9968_fast,
            Row::VSharp => p.vid_sharp = !p.vid_sharp,
            Row::VdpTiming => p.vdp_timing = !p.vdp_timing,
            Row::SprShow => p.spr_hide = !p.spr_hide,
            Row::SprNoLimit => p.spr_nolimit = !p.spr_nolimit,
            Row::Dip(_) | Row::Engine(_) | Row::OutJack(_) => return PropEvent::None, // 소리 탭·MIDI 창 앞에서 처리
            // 9.0.23 `opt_prop_change`: 기종 상태 저장 1 과 2 는 하나만 켜짐
            Row::Resume1 => {
                p.resume1 = !p.resume1;
                if p.resume1 {
                    p.resume2 = false;
                }
            }
            Row::Resume2 => {
                p.resume2 = !p.resume2;
                if p.resume2 {
                    p.resume1 = false;
                }
            }
            Row::MidiDev(i) => {
                // 꽂힌 줄: Enter = 빼기, ←/→ = 순서 바꾸기(위·아래). 빈 줄: Enter = 꽂기 풀다운 (←/→ 는 아무 일 없음)
                let i = usize::from(i);
                let plugged = p.midi_devs.iter().take_while(|&&k| k != MDK_NONE).count();
                return if p.midi_devs[i] != MDK_NONE {
                    match dir {
                        0 => PropEvent::MidiUnplug(i),
                        -1 if i > 0 => {
                            self.follow = Some(i - 1);
                            PropEvent::MidiMove(i, -1)
                        }
                        1 if i + 1 < plugged => {
                            self.follow = Some(i + 1);
                            PropEvent::MidiMove(i, 1)
                        }
                        _ => PropEvent::None,
                    }
                } else if dir != 0 || plugged >= MIDI_PLUG_MAX {
                    PropEvent::None
                } else {
                    self.open_plug(p);
                    PropEvent::None
                };
            }
            Row::MidiRom(i) => {
                return if dir == 0 {
                    PropEvent::MidiRomOpen(usize::from(i))
                } else {
                    PropEvent::None
                };
            }
            Row::MidiCh(i) => {
                // Enter = 풀다운(9.0.23), ←/→ = 모두 ↔ 기본값. 기본값이 모두와 같은 기계(MT-32 가 아닌 것)는 모두가 아니면 모두로
                let i = usize::from(i);
                if dir == 0 {
                    self.open_chan(i, p);
                    return PropEvent::None;
                }
                let (cur, def) = (p.midi_rx[i], Self::default_rx(p.midi_devs[i]));
                let next = if cur == 0xFFFF { def } else { 0xFFFF };
                if next == cur {
                    return PropEvent::None;
                }
                p.midi_rx[i] = next;
                return PropEvent::MidiDevSet(i);
            }
            Row::MidiJack(i) => {
                // Enter = 풀다운, ←/→ = 모든 단자 → 있는 단자마다 → 모든 단자
                let i = usize::from(i);
                if dir == 0 {
                    self.open_chan(i, p);
                    return PropEvent::None;
                }
                let mut opts = [MDP_ANY; 4];
                let mut n = 1;
                for j in 0..3u8 {
                    if p.midi_jacks >> j & 1 != 0 {
                        opts[n] = j;
                        n += 1;
                    }
                }
                let at = opts[..n]
                    .iter()
                    .position(|&o| o == p.midi_port[i])
                    .unwrap_or(0) as i32;
                p.midi_port[i] = opts[(at + step).rem_euclid(n as i32) as usize];
                return PropEvent::MidiDevSet(i);
            }
            // 소리: [ ] 5 씩 0~100, Enter·\ = 100. 올리면 끔이 풀림 (손잡이와 같음)
            Row::MidiVol(i) => {
                let i = usize::from(i);
                let v = if dir == 0 {
                    100
                } else {
                    (i32::from(p.midi_vol[i]) + 5 * dir).clamp(0, 100)
                } as u8;
                if v == p.midi_vol[i] && (v == 0 || p.midi_mute >> i & 1 == 0) {
                    return PropEvent::None;
                }
                p.midi_vol[i] = v;
                if v > 0 {
                    p.midi_mute &= !(1 << i);
                }
                return PropEvent::MidiDevSet(i);
            }
            // 좌우: [ ] 5 씩 -100~100, Enter·\ = 가운데
            Row::MidiPan(i) => {
                let i = usize::from(i);
                let v = if dir == 0 {
                    0
                } else {
                    (i32::from(p.midi_pan[i]) + 5 * dir).clamp(-100, 100)
                } as i8;
                if v == p.midi_pan[i] {
                    return PropEvent::None;
                }
                p.midi_pan[i] = v;
                return PropEvent::MidiDevSet(i);
            }
            Row::MidiTest(i) => {
                return if dir == 0 {
                    PropEvent::MidiTest(usize::from(i))
                } else {
                    PropEvent::None
                };
            }
            // Enter = 꽂기 풀다운, ←/→ = 처음 고를 종류
            Row::MidiPlugKind => {
                if dir == 0 {
                    if p.midi_devs.contains(&MDK_NONE) {
                        self.open_plug(p);
                        return PropEvent::None;
                    }
                    return PropEvent::MidiPlug(
                        PLUG_KINDS[usize::from(p.midi_plug).min(PLUG_KINDS.len() - 1)],
                    ); // 가득 참 알림
                }
                p.midi_plug = cyc(p.midi_plug, PLUG_KINDS.len() as u8);
            }
            // MIDI 입력: 받지 않음 → (단자 하나면 USB MIDI 장치로 받기, 둘 이상이면 단자마다) → 받지 않음 (9.0.23 풀다운 항목 차례)
            Row::MidiIn => {
                if dir == 0 {
                    self.open_in(p);
                    return PropEvent::None;
                }
                let mut opts = [0u8; 4]; // 0 = 받지 않음, 1 + 단자
                let mut n = 1;
                for j in 0..3u8 {
                    if p.midi_jacks >> j & 1 != 0 && (n == 1 || p.midi_jacks.count_ones() >= 2) {
                        opts[n] = 1 + j;
                        n += 1;
                    }
                }
                let cur = if p.midi_in { 1 + Self::in_port(p) } else { 0 };
                let at = opts[..n].iter().position(|&o| o == cur).unwrap_or(0) as i32;
                match opts[(at + step).rem_euclid(n as i32) as usize] {
                    0 => p.midi_in = false,
                    o => {
                        p.midi_in = true;
                        p.midi_in_port = o - 1;
                    }
                }
                return PropEvent::MidiIn;
            }
            // 하위 탭 바꾸기 (9.0.23 탭 둘 — 1 기계 / 2 공간 음향)
            Row::MidiSub => {
                p.midi_sub = u8::from(p.midi_sub == 0);
                self.top = 0;
                return PropEvent::None;
            }
            Row::FxOn => {
                p.fx.on = !p.fx.on;
                return PropEvent::MidiFx;
            }
            // 세기: ←/→ 10 씩 0~200, Enter = 100 % (9.0.23 `slide_change`). 꺼져 있으면 바꾸면서 켬
            Row::FxRev | Row::FxLen | Row::FxCho => {
                let v = match rs[self.sel] {
                    Row::FxRev => &mut p.fx.rev,
                    Row::FxLen => &mut p.fx.len,
                    _ => &mut p.fx.cho,
                };
                *v = if dir == 0 {
                    100
                } else {
                    (*v + 10 * dir).clamp(0, 200)
                };
                p.fx.on = true;
                return PropEvent::MidiFx;
            }
            Row::FxDefault => {
                if dir != 0 {
                    return PropEvent::None;
                }
                p.fx.rev = 100;
                p.fx.cho = 100;
                p.fx.len = 100;
                return PropEvent::MidiFx;
            }
            Row::FxTest => {
                return if dir == 0 && p.midi_devs[0] != MDK_NONE {
                    PropEvent::MidiTest(0)
                } else {
                    PropEvent::None
                };
            }
            Row::FxMtReal => {
                p.fx.real = !p.fx.real;
                return PropEvent::MidiFx;
            }
            // 품질: ←(저) →(고), Enter = 지금이 고품질이면 저품질로, 아니면 고품질로. FM 엔진·공간 음향·MT-32 실기 소리를 한 번에 맞춤
            Row::Quality => {
                let high = match dir {
                    0 => quality_of(p) != 2,
                    d => d > 0,
                };
                set_quality(p, high);
                return PropEvent::MidiFx;
            }
            Row::FxMtRev => {
                p.fx.mt_rev = ((i32::from(p.fx.mt_rev) + step).rem_euclid(5)) as u8;
                return PropEvent::MidiFx;
            }
            Row::VAspect => p.vid.aspect = cyc(p.vid.aspect, 3),
            Row::VVdp => p.vdp_kind = vdp_pick(p, cyc(vdp_shown(p), vdp_chips(p.vdp_own).2 as u8)),
            Row::ShotArea => p.shot_full = !p.shot_full,
            Row::VMonitor => p.vid.monitor = cyc(p.vid.monitor, 4),
            Row::VMonEmu => p.vid.mon_emu = cyc(p.vid.mon_emu, crate::fx::MON_EMU_N),
            Row::VGamma => p.vid.gamma = (i32::from(p.vid.gamma) + 10 * dir).clamp(50, 200) as u8,
            Row::VBright => p.vid.bright = (i32::from(p.vid.bright) + 5 * dir).clamp(-50, 50) as i8,
            Row::VContrast => {
                p.vid.contrast = (i32::from(p.vid.contrast) + 5 * dir).clamp(50, 150) as u8
            }
            Row::VSatur => p.vid.satur = (i32::from(p.vid.satur) + 10 * dir).clamp(0, 200) as u8,
            Row::VReset => {
                if dir != 0 {
                    return PropEvent::None;
                }
                p.vid.reset_adjust();
            }
            // 스캔라인: Enter = 끔 ↔ 켬, ←/→ = 5 % 씩. 번짐·글로우·노이즈: ←/→ 10 % 씩, Enter = 끔 ↔ 50 %
            Row::VScan => {
                if dir == 0 {
                    p.vid.toggle_scanlines();
                } else {
                    p.vid.scanlines = (i32::from(p.vid.scanlines) + 5 * dir).clamp(0, 100) as u8;
                }
            }
            r @ (Row::VBlur | Row::VGlow | Row::VNoise) => {
                let v = match r {
                    Row::VBlur => &mut p.vid.blur,
                    Row::VGlow => &mut p.vid.glow,
                    _ => &mut p.vid.noise,
                };
                *v = if dir != 0 {
                    (i32::from(*v) + 10 * dir).clamp(0, 100) as u8
                } else if *v != 0 {
                    0
                } else {
                    50
                };
            }
            Row::VideoOut => p.video_out = cyc(p.video_out, p.video_outs),
            Row::AudioOut => p.audio_out = crate::sndsel::cycle(p.audio_out, crate::sndsel::Present::from_bits(p.audio_has), step),
            Row::Volume => {
                // 9.0.23 A_VOL_UP/DOWN: 2 씩
                if dir == 0 {
                    return PropEvent::None;
                }
                p.volume = (i32::from(p.volume) + 2 * dir).clamp(0, 100) as u8;
            }
            Row::Stereo => p.stereo = !p.stereo,
            r @ (Row::Mixer | Row::MidiMixer | Row::InputDev | Row::NetWifi | Row::NetWired) => {
                if dir != 0 {
                    return PropEvent::None;
                }
                return PropEvent::Open(match r {
                    Row::Mixer => Act::PropsMix,
                    Row::MidiMixer => Act::MidiMix,
                    Row::InputDev => Act::PropsKb,
                    Row::NetWifi => Act::NetWifi,
                    _ => Act::NetWired,
                });
            }
            Row::Close => {
                return if dir == 0 {
                    PropEvent::Close
                } else {
                    PropEvent::None
                };
            }
        }
        PropEvent::Changed
    }

    /// 기계를 맞바꾼 뒤 선택을 그 기계 줄로 옮긴다 (줄 수가 기계 종류마다 달라 줄 번호로는 못 따라감)
    fn apply_follow(&mut self, p: &Props) {
        if let Some(d) = self.follow.take() {
            let rr = rows(self.tab, p);
            if let Some(i) = rr
                .as_slice()
                .iter()
                .position(|&r| r == Row::MidiDev(d as u8))
            {
                self.sel = i;
            }
        }
    }

    /// 탭을 바꾼다 (맨 위 줄로, 목록은 처음부터)
    fn goto_tab(&mut self, t: Tab) {
        self.tab = t;
        self.sel = 0;
        self.top = 0;
    }

    /// 그리지 않는 줄(`hidden`)에 고름이 걸려 있으면 `dir` 쪽으로 보이는 줄까지 넘김
    fn skip_hidden(&mut self, rs: &[Row], dir: i32) {
        let n = rs.len() as i32;
        for _ in 0..n {
            if !rs.get(self.sel).is_some_and(|&r| hidden(self.tab, r)) {
                return;
            }
            self.sel = (self.sel as i32 + dir).rem_euclid(n.max(1)) as usize;
        }
    }

    /// 창을 그린다. `machine` = 지금 기종 이름, `status` = 아래 알림 글. 그린 사각형 `(x, y, w, h)`.
    pub fn draw(
        &mut self,
        c: &mut Canvas<'_>,
        f: &Font,
        sc: u32,
        p: &Props,
        machine: &str,
        status: &str,
    ) -> (u32, u32, u32, u32) {
        self.dd_at = None;
        let mut hits = Hits::new();
        self.apply_follow(p);
        let rr = rows(self.tab, p);
        let rs = rr.as_slice();
        self.skip_hidden(rs, 1);
        let mut bufs: [Buf; MAX_ROWS] = core::array::from_fn(|_| Buf::new());
        let mut names: [Buf; MAX_ROWS] = core::array::from_fn(|_| Buf::new());
        for ((r, b), nm) in rs.iter().zip(bufs.iter_mut()).zip(names.iter_mut()) {
            self.value(*r, p, machine, b);
            if let Row::MidiDev(i) = *r {
                let _ = lang::fill(nm, tr(S::PrMidiDev), format_args!("{}", i + 1));
            }
        }
        let vals: [&str; MAX_ROWS] = core::array::from_fn(|i| {
            if i + 1 == rs.len() {
                status
            } else {
                bufs[i].as_str()
            }
        });
        if crate::uifont::ready() {
            // 새 모양 (시안): 제목·부제는 아래 옛 모양과 같은 글
            let mut sub = Buf::new();
            {
                use core::fmt::Write;
                let _ = write!(sub, "{machine}");
            }
            let title = self.tab.name();
            // 맨 끝 줄 값 자리는 알림 글 — 새 모양은 따로 그린다
            self.draw_new(
                c,
                &ui_prop::Ctx {
                    rs,
                    p,
                    vals: &vals,
                    machine,
                    status,
                    title,
                    sub: sub.as_str(),
                },
            );
            return crate::browse_ui::card_rect(c);
        }
        (0, 0, 0, 0)
    }










    /// 줄의 모양과 보일 값 (9.0.23 `UV_*`: 켜기/끄기 = 스위치, 속도·음량 = 막대, "열기" = 단추, 그 밖 = ‹ 값 ›)
    fn kind_of<'v>(r: Row, p: &Props, val: &'v str, machine: &'v str) -> (Kind, &'v str) {
        match r {
            Row::Speed => (
                Kind::Slider(if p.speed_max {
                    1000
                } else {
                    ((p.speed.saturating_sub(10)) * 1000 / 990) as u32
                }),
                val,
            ),
            Row::Volume => (Kind::Slider((p.volume as u32).min(100) * 10), val),
            Row::SpeedMax => (Kind::Toggle(p.speed_max), ""),
            Row::VdpTiming => (Kind::Toggle(p.vdp_timing), ""),
            Row::SprShow => (Kind::Toggle(!p.spr_hide), ""),
            Row::SprNoLimit => (Kind::Toggle(p.spr_nolimit), ""),
            Row::Stereo => (Kind::Toggle(p.stereo), ""),
            Row::AutoCtrl => (Kind::Toggle(p.auto_ctrl), ""),
            Row::BootCtrl => (Kind::Toggle(p.boot_ctrl), ""),
            Row::DiskAccel => (Kind::Toggle(p.disk_accel), ""),
            Row::VFast => (Kind::Toggle(p.v9968_fast), ""),
            Row::VSharp => (Kind::Toggle(p.vid_sharp), ""),
            Row::Resume1 => (Kind::Toggle(p.resume1), ""),
            Row::Resume2 => (Kind::Toggle(p.resume2), ""),
            Row::FxOn => (Kind::Toggle(p.fx.on), ""),
            Row::FxMtReal => (Kind::Toggle(p.fx.real), ""),
            Row::Machine => (Kind::Action, machine),
            Row::Dip(_) | Row::Engine(_) | Row::Quality => (Kind::Action, val),
            Row::OutJack(j) => (Kind::Toggle(p.midi_jack_on >> j & 1 != 0), ""),
            Row::Mixer
            | Row::MidiMixer
            | Row::InputDev
            | Row::NetWifi
            | Row::NetWired
            | Row::FxDefault
            | Row::FxTest
            | Row::MidiTest(_)
            | Row::VReset
            | Row::Close => (Kind::Action, if r == Row::Close { val } else { "" }),
            _ => (Kind::Choice, val),
        }
    }
}

