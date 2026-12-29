// made in Kim.T.W. 수정일 : 2026-12-29
//! F10 메뉴 — 모양은 X86MSX 1.0.2(`shell/src/menurail.rs`: 왼쪽 세로 레일, 그 오른쪽에 열리는 메뉴 칸, 아래 상태판,
//! 오른쪽 위 이름판), 항목 배치는 마스터님이 정한 다섯 칸(파일·기종·부팅·설정·도움말, 2026-12-27), 단축키는 X86APPLEII 2.9.11. 강조색만 Apple 초록.
//! 하드웨어에 닿지 않아 호스트에서 시험한다. 아직 없는 기능(새 하드 만들기 등)의 항목은 흐리게 보인다.

use crate::config::GsSetup;
use crate::disklist::Name;
use crate::gfx::Canvas;
use crate::growview::{self, Room};
use crate::hotkeys::{ComboText, Hot, Hotkeys};
use crate::joy::Joy;
use crate::keyedit::KeyEdit;
use crate::machines;
use a2_core::machine::System;
use crate::keys::{self, Key};
use crate::newdisk::{Kind, NAME_MAX};
use crate::screen::Monitor;
use crate::textbuf::Buf;
use crate::uifont::{Face, Fonts};

pub mod diskanim;
pub mod mediawin;
pub mod picker;
use core::fmt::Write;
use a2_core::slots::{Card, Slots};

#[path = "slotwin.rs"]
mod slotwin;

/// 고를 수 있는 일
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    Restart,
    PowerOff,
    VolUp,
    VolDown,
    Mute,
    SaveDiag,
    KeyHelp,
    About,
    Pause,
    Reset,
    PowerCycle,
    /// 1·2·4 배, 0 = 최대
    Speed(u8),
    Monitor(Monitor),
    Scanlines,
    StatusScreen,
    /// 고르기 창 열기: 디스크(드라이브 0·1) 또는 상태 파일([`STATES`])
    Browse(u8),
    /// 고른 창의 `.1` 번째 파일을 드라이브 `.0` 에
    Pick(u8, u16),
    NextDisk(u8),
    /// 드라이브 1·2 의 디스크 맞바꾸기
    SwapDisks,
    DriveSound,
    Debugger,
    Mask,
    /// 내 구성(기종·카드·디스크·ROM)에 이름을 붙여 저장하는 창 열기
    SaveSet,
    /// 저장 창의 이름으로 저장하기
    MakeSet,
    /// 글자 화면을 `TEXT` 폴더에 글로
    SaveText,
    /// 디스크 고르기 화면에서 고른 파일 넣기 (드라이브 0·1 또는 [`HARDS`], 파일, 넣고 부팅할지)
    Insert(u8, Name, bool),
    /// 최근 파일 다시 넣기 (자리 0~3 = 드라이브 1·2, 하드 디스크 1·2; 몇째)
    Recent(u8, u8),
    Eject(u8),
    Protect(u8),
    EjectHard(u8),
    ProtectHard(u8),
    /// 빈 하드 이미지를 만들어 이 하드 드라이브에
    NewHard(u8),
    /// 3.5 드라이브 (//c+, IIgs)
    Eject35(u8),
    Protect35(u8),
    QuickSave,
    /// 새 상태 파일로
    SaveState,
    QuickLoad,
    Remember,
    Screenshot,
    /// 영상 녹화 시작·멈춤
    VidRec,
    /// 새 디스크 창 열기 (드라이브 0·1 에 넣도록)
    NewDisk(u8),
    /// 새 디스크 창의 내용대로 만들기
    MakeDisk,
    PasteStop,
    /// 기종 바꾸기 (전원을 다시 켬)
    Machine(System),
    CapsLock,
    /// 테이프 창 열기
    Tape,
    /// IIgs 의 메모리 (KB). 전원을 다시 켬
    GsMemory(u16),
    /// IIgs 를 ROM 03 으로. 전원을 다시 켬
    GsRom3(bool),
    /// 하드 디스크가 있어도 드라이브 1 의 디스크로 먼저 부팅
    FloppyFirst,
    Joystick(Joy),
    /// 입력 장치 창 (참 = 조이스틱 탭, 거짓 = 마우스 탭)
    InputWin(bool),
    /// 무선 네트워크 창
    NetWifi,
    UsbMouse,
    /// USB 마우스를 Apple 의 마우스로 쓸지
    AppleMouse(bool),
    /// 단축키 바꾸기 창
    EditKeys,
    /// CPU 상태 보기 (켜고 끄기)
    CpuView,
    /// 시스템 창 (속도·부팅·상태 저장)
    System,
    /// 이 기종의 "상태 저장" 켜고 끄기
    KeepState,
    /// 지난번에 끌 때 저장한 상태를 불러옴 (메뉴에는 없음)
    Resume,
    /// USB 전체 용량 창
    UsbSize,
    /// 다시 시작해서 USB 를 넓히기 (창에서 확인받은 뒤)
    GrowUsb,
    /// 슬롯 구성 창 열기
    Configure,
    /// 이 슬롯 구성으로 바꾸기 (전원을 다시 켬)
    Plug(Slots),
    /// MIDI 음원·믹서 창 열기
    MidiMixer,
    /// F9 MIDI 전면창
    MidiFront,
    /// MIDI 음원 고르기 창
    MidiSelect,
    /// 소리 믹서 창
    Mixer,
}

/// [`Act::Browse`]·[`Act::Pick`] 의 하드 디스크 1·2 번호
pub const HARDS: [u8; 2] = [4, 5];
/// 가상 하드 1·2 의 폴더 고르기 번호
pub const VHDS: [u8; 2] = [30, 31];
/// [`Act::Browse`]·[`Act::Pick`] 의 5.25 드라이브 1~4 번호 (3·4 는 둘째 Disk II 카드)
pub const DRIVE_CODES: [u8; 4] = [0, 1, 6, 7];

/// 그 번호가 가리키는 5.25 드라이브 (0~3)
pub fn drive_of(code: u8) -> Option<usize> {
    DRIVE_CODES.iter().position(|&c| c == code)
}
/// [`Act::Browse`]·[`Act::Pick`] 의 3.5 드라이브 1·2 번호
pub const DISKS_35: [u8; 2] = [20, 21];
/// [`Act::Browse`]·[`Act::Pick`] 의 상태 파일 목록 번호
pub const STATES: u8 = 2;
/// 붙여넣을 글 파일 목록 번호
pub const TEXTS: u8 = 3;
/// 고르기 창의 자리: 이 기종의 ROM 파일
pub const ROMS: u8 = 23;
/// 고르기 창의 자리: 이름 붙여 저장한 내 구성
pub const MYSETS: u8 = 24;
/// 테이프(.WAV) 목록 번호
pub const TAPES: u8 = 22;

/// 메뉴 한 줄. 글 뒤의 `&str` 은 단축키 이름 (없으면 빈 글)
pub enum Item {
    Run(&'static str, Act, &'static str),
    /// 코어·드라이브가 생기면 될 줄 (지금은 흐림)
    Todo(&'static str, &'static str),
    Sub(&'static str, &'static Menu, &'static str),
    /// 지금 음량 (고를 수 없음)
    Volume,
    Sep,
}

pub struct Menu(pub &'static [Item]);

use Item::{Run, Sep, Sub, Todo, Volume};

/// 붙여넣는 동안에는 이 줄이 [`PASTE_STOP`] 이 된다
const PASTE: &str = "텍스트 붙여넣기… (.TXT .BAS)";
const PASTE_STOP: &str = "텍스트 붙여넣기 멈춤";

static DRIVE3: Menu = Menu(&[
    Run("디스크 넣기… (.DSK .DO .PO .NIB)", Act::Browse(6), ""),
    Run("다음 디스크", Act::NextDisk(2), ""),
    Run("꺼내기", Act::Eject(2), ""),
    Sep,
    Run("쓰기 금지", Act::Protect(2), ""),
    Sep,
    Run("새 디스크 만들기… (.DSK .PO)", Act::NewDisk(2), ""),
]);
static DRIVE4: Menu = Menu(&[
    Run("디스크 넣기… (.DSK .DO .PO .NIB)", Act::Browse(7), ""),
    Run("다음 디스크", Act::NextDisk(3), ""),
    Run("꺼내기", Act::Eject(3), ""),
    Sep,
    Run("쓰기 금지", Act::Protect(3), ""),
    Sep,
    Run("새 디스크 만들기… (.DSK .PO)", Act::NewDisk(3), ""),
]);
/// 둘째 Disk II 카드의 드라이브 (1·2번은 디스크 창에서)
static DRIVES34: Menu = Menu(&[Sub("드라이브 3", &DRIVE3, ""), Sub("드라이브 4", &DRIVE4, "")]);
static DISK35_1: Menu = Menu(&[
    Run("디스크 넣기… (800 KB .PO .2MG .DSK)", Act::Browse(DISKS_35[0]), ""),
    Run("꺼내기", Act::Eject35(0), ""),
    Sep,
    Run("쓰기 금지", Act::Protect35(0), ""),
]);
static DISK35_2: Menu = Menu(&[
    Run("디스크 넣기… (800 KB .PO .2MG .DSK)", Act::Browse(DISKS_35[1]), ""),
    Run("꺼내기", Act::Eject35(1), ""),
    Sep,
    Run("쓰기 금지", Act::Protect35(1), ""),
]);
static FILE: Menu = Menu(&[
    Run("디스크", Act::Browse(0), "F3"),
    Sub("디스크 3·4", &DRIVES34, ""),
    Sub("3.5 디스크", &DISK35_1, ""),
    Run("새 디스크 만들기… (.DSK .PO)", Act::NewDisk(0), ""),
    Run("하드 디스크", Act::Browse(HARDS[0]), "Ctrl+F3"),
    Run("새 하드 만들기… (10 MB)", Act::NewHard(0), ""),
    Run("테이프", Act::Tape, ""),
    Run("디스크 1↔2 맞바꾸기", Act::SwapDisks, ""),
    Sep,
    Run("화면 글자 저장 (TXT)", Act::SaveText, ""),
    Run("화면 저장 (PNG)", Act::Screenshot, "PrtSc"),
    Run("영상 녹화 (시작·멈춤)", Act::VidRec, "Shift+PrtSc"),
    Run(PASTE, Act::Browse(TEXTS), ""),
]);
static BOOT: Menu = Menu(&[
    Run("멈춤 / 계속", Act::Pause, ""),
    Run("리셋 (Ctrl+Reset)", Act::Reset, "F12"),
    Run("콜드 부팅 (전원 다시 켜기)", Act::PowerCycle, "Ctrl+F12"),
    Sep,
    Run("빠른 저장", Act::QuickSave, "F8"),
    Run("빠른 불러오기", Act::QuickLoad, "F7"),
    Run("상태를 새 파일로 저장", Act::SaveState, "Alt+F8"),
    Run("상태 목록…", Act::Browse(STATES), "Alt+F7"),
]);
static MONITOR: Menu = Menu(&[
    Run("컬러", Act::Monitor(Monitor::Color), ""),
    Run("선명 컬러", Act::Monitor(Monitor::Sharp), ""),
    Run("흑백", Act::Monitor(Monitor::Gray), ""),
    Run("녹색", Act::Monitor(Monitor::Green), ""),
    Run("호박색", Act::Monitor(Monitor::Amber), ""),
]);
static VOLUME: Menu = Menu(&[
    Volume,
    Run("크게", Act::VolUp, "Ctrl+↑"),
    Run("작게", Act::VolDown, "Ctrl+↓"),
    Sep,
    Run("무음", Act::Mute, "Shift+F9"),
    Run("드라이브 소리", Act::DriveSound, ""),
]);
static MACHINE: Menu = Menu(&[
    Run("Apple ][", Act::Machine(System::II), ""),
    Run("Apple ][+", Act::Machine(System::Plus), ""),
    Run("Apple //e", Act::Machine(System::E), ""),
    Run("Apple //e Enhanced", Act::Machine(System::Enhanced), ""),
    Run("Apple //c", Act::Machine(System::C), ""),
    Run("Apple //c+", Act::Machine(System::CPlus), ""),
    Run("Apple IIgs (ROM 01)", Act::Machine(System::Gs), ""),
    Run("Laser 128", Act::Machine(System::Laser), ""),
    Run("Laser 128EX", Act::Machine(System::LaserEx), ""),
    Run("Laser 128EX/2", Act::Machine(System::LaserEx2), ""),
]);
#[allow(dead_code)]
static JOY: Menu = Menu(&[
    Run("없음", Act::Joystick(Joy::None), ""),
    Run("키패드 (8 4 6 2, 0 . 단추)", Act::Joystick(Joy::Keypad), ""),
    Run("USB 게임패드", Act::Joystick(Joy::Pad), ""),
    Run("마우스", Act::Joystick(Joy::Mouse), ""),
]);
#[allow(dead_code)]
static MOUSE: Menu = Menu(&[
    Run("USB 마우스 쓰기", Act::UsbMouse, ""),
    Sep,
    Todo("터치패드: 자동", ""),
    Todo("터치패드: 켬", ""),
    Todo("터치패드: 끔", ""),
    Sep,
    Run("Apple 마우스로 쓰기: 켬", Act::AppleMouse(true), ""),
    Run("Apple 마우스로 쓰기: 끔", Act::AppleMouse(false), ""),
]);
static MODEL: Menu = Menu(&[
    Sub("기종 고르기", &MACHINE, ""),
    Run("슬롯 구성…", Act::Configure, ""),
    Run("ROM 고르기…", Act::Browse(ROMS), ""),
    Run("내 구성 저장…", Act::SaveSet, ""),
    Run("내 구성 불러오기…", Act::Browse(MYSETS), ""),
    Sep,
    Run("PC 다시 시작", Act::Restart, ""),
    Run("PC 끄기", Act::PowerOff, ""),
]);
static SCREEN: Menu = Menu(&[Sub("모니터", &MONITOR, "F5"), Run("스캔라인", Act::Scanlines, "Shift+F5"), Run("섀도 마스크", Act::Mask, "")]);
static SOUND: Menu = Menu(&[Sub("음량", &VOLUME, ""), Run("믹서…", Act::Mixer, ""), Run("MIDI 전면창", Act::MidiFront, "F9"), Run("MIDI 믹서…", Act::MidiMixer, ""), Run("MIDI 설정…", Act::MidiSelect, "")]);
static INPUT: Menu = Menu(&[Run("조이스틱…", Act::InputWin(true), ""), Run("마우스…", Act::InputWin(false), "")]);
static NETWORK: Menu = Menu(&[Run("무선 네트워크…", Act::NetWifi, "")]);
static CONFIG: Menu = Menu(&[
    Run("시스템…", Act::System, ""),
    Sub("화면", &SCREEN, ""),
    Sub("사운드", &SOUND, ""),
    Sub("입력 장치", &INPUT, ""),
    Sub("네트워크", &NETWORK, ""),
    Sep,
    Run("단축키 변경…", Act::EditKeys, ""),
]);
static HELP: Menu = Menu(&[
    Run("X86AppleII 정보", Act::About, ""),
    Run("키 안내", Act::KeyHelp, ""),
    Run("CPU 상태 보기", Act::CpuView, ""),
    Run("디버거 (6502)", Act::Debugger, ""),
    Run("USB 전체 용량", Act::UsbSize, ""),
]);

pub static BAR: [(&str, &Menu); 5] = [("파일", &FILE), ("기종", &MODEL), ("부팅", &BOOT), ("설정", &CONFIG), ("도움말", &HELP)];

// ───────── Apple IIgs 의 메뉴: 같은 다섯 칸에서 되는 것만 ─────────

static GS_FILE: Menu = Menu(&[
    Run("디스크", Act::Browse(0), "F3"),
    Sub("3.5 디스크 1", &DISK35_1, ""),
    Sub("3.5 디스크 2", &DISK35_2, ""),
    Run("새 디스크 만들기… (.DSK .PO)", Act::NewDisk(0), ""),
    Run("하드 디스크", Act::Browse(HARDS[0]), "Ctrl+F3"),
    Run("디스크 1↔2 맞바꾸기", Act::SwapDisks, ""),
    Sep,
    Run("화면 글자 저장 (TXT)", Act::SaveText, ""),
    Run("화면 저장 (PNG)", Act::Screenshot, "PrtSc"),
    Run("영상 녹화 (시작·멈춤)", Act::VidRec, "Shift+PrtSc"),
    Run(PASTE, Act::Browse(TEXTS), ""),
]);
static GS_MACHINE: Menu = Menu(&[
    Run("Apple ][+", Act::Machine(System::Plus), ""),
    Run("Apple //e", Act::Machine(System::E), ""),
    Run("Apple //e Enhanced", Act::Machine(System::Enhanced), ""),
    Run("Apple //c", Act::Machine(System::C), ""),
    Run("Apple //c+", Act::Machine(System::CPlus), ""),
    Run("Apple IIgs (ROM 01)", Act::Machine(System::Gs), ""),
    Run("Laser 128", Act::Machine(System::Laser), ""),
    Run("Laser 128EX", Act::Machine(System::LaserEx), ""),
    Run("Laser 128EX/2", Act::Machine(System::LaserEx2), ""),
]);
static GS_MODEL: Menu = Menu(&[
    Sub("기종 고르기", &GS_MACHINE, ""),
    Run("슬롯 구성…", Act::Configure, ""),
    Run("내 구성 저장…", Act::SaveSet, ""),
    Run("내 구성 불러오기…", Act::Browse(MYSETS), ""),
    Sep,
    Run("PC 다시 시작", Act::Restart, ""),
    Run("PC 끄기", Act::PowerOff, ""),
]);
static GS_MOUSE: Menu = Menu(&[
    Run("USB 마우스 쓰기", Act::UsbMouse, ""),
    Sep,
    Run("Apple 마우스로 쓰기: 켬", Act::AppleMouse(true), ""),
    Run("Apple 마우스로 쓰기: 끔", Act::AppleMouse(false), ""),
]);
static GS_INPUT: Menu = Menu(&[Run("조이스틱…", Act::InputWin(true), ""), Sub("마우스", &GS_MOUSE, "")]);
static GS_CONFIG: Menu = Menu(&[Run("시스템…", Act::System, ""), Sub("화면", &SCREEN, ""), Sub("사운드", &SOUND, ""), Sub("입력 장치", &GS_INPUT, ""), Sub("네트워크", &NETWORK, ""), Sep, Run("단축키 변경…", Act::EditKeys, "")]);
static GS_HELP: Menu = Menu(&[
    Run("X86AppleII 정보", Act::About, ""),
    Run("키 안내", Act::KeyHelp, ""),
    Run("CPU 상태 보기", Act::CpuView, ""),
    Run("디버거 (6502)", Act::Debugger, ""),
    Run("USB 전체 용량", Act::UsbSize, ""),
]);
static GS_BAR: [(&str, &Menu); 5] = [("파일", &GS_FILE), ("기종", &GS_MODEL), ("부팅", &BOOT), ("설정", &GS_CONFIG), ("도움말", &GS_HELP)];

/// 지금 기종의 메뉴 줄
fn bar_of(system: System) -> &'static [(&'static str, &'static Menu); 5] {
    if system == System::Gs { &GS_BAR } else { &BAR }
}

/// 시스템 창의 줄
#[derive(Clone, Copy, PartialEq, Eq)]
enum SysRow {
    Speed,
    Caps,
    Remember,
    FloppyFirst,
    Keep,
    Memory,
    Rom,
}

fn sys_rows(system: System) -> &'static [SysRow] {
    use SysRow::*;
    if system == System::Gs { &[Speed, Caps, Remember, FloppyFirst, Keep, Memory, Rom] } else { &[Speed, Caps, Remember, FloppyFirst, Keep] }
}

const SPEEDS: [u8; 4] = [1, 2, 4, 0];
const MEMORY: [u16; 4] = [1280, 2048, 4096, 8192];

impl SysRow {
    fn label(self) -> &'static str {
        match self {
            Self::Speed => "속도",
            Self::Caps => "Caps Lock (대문자 고정)",
            Self::Remember => "리부팅 시 디스크 그대로",
            Self::FloppyFirst => "디스크 1로 먼저 부팅",
            Self::Keep => "상태 저장 (이 기종)",
            Self::Memory => "메모리 (바꾸면 다시 켜짐)",
            Self::Rom => "ROM 판 (바꾸면 다시 켜짐)",
        }
    }

    fn value(self, v: &View) -> &'static str {
        let on = |b: bool| if b { "켬" } else { "끔" };
        match self {
            Self::Speed => match v.speed {
                0 => "최대",
                2 => "2배",
                4 => "4배",
                _ => "1배",
            },
            Self::Caps => on(v.caps),
            Self::Remember => on(v.remember),
            Self::FloppyFirst => on(v.floppy_first),
            Self::Keep => on(v.keep_state),
            Self::Memory => match v.gs.memory {
                1280 => "1.25 MB",
                2048 => "2 MB",
                4096 => "4 MB",
                _ => "8 MB",
            },
            // 한 판만 있으면 고른 것과 관계없이 그 판이 돈다
            Self::Rom => if if v.gs.rom3 { v.gs_roms[1] } else { !v.gs_roms[0] } { "ROM 03" } else { "ROM 01" },
        }
    }

    fn change(self, v: &View, next: bool) -> Act {
        let step = |at: usize, n: usize| (at + if next { 1 } else { n - 1 }) % n;
        match self {
            Self::Speed => Act::Speed(SPEEDS[step(SPEEDS.iter().position(|&s| s == v.speed).unwrap_or(0), 4)]),
            Self::Caps => Act::CapsLock,
            Self::Remember => Act::Remember,
            Self::FloppyFirst => Act::FloppyFirst,
            Self::Keep => Act::KeepState,
            Self::Memory => Act::GsMemory(MEMORY[step(MEMORY.iter().position(|&m| m == v.gs.memory).unwrap_or(3), 4)]),
            Self::Rom => Act::GsRom3(!v.gs.rom3),
        }
    }
}

/// 메뉴가 그릴 때·고를 때 알아야 하는 지금 상태
#[derive(Clone, Copy, Default)]
pub struct View<'a> {
    /// 넘겨받은 USB 가 있어 파일을 쓸 수 있음
    pub can_save: bool,
    pub volume: u8,
    pub muted: bool,
    pub drive_sound: bool,
    /// 소리 막대 0~6
    pub level: u8,
    pub paused: bool,
    /// 1·2·4 배, 0 = 최대
    pub speed: u8,
    pub monitor: Monitor,
    pub scanlines: bool,
    pub mask: bool,
    pub status_screen: bool,
    /// 드라이브에 든 파일 이름
    pub drive: [Option<&'a str>; 4],
    pub protect: [bool; 4],
    pub hard: [Option<&'a str>; 2],
    pub hard_protect: [bool; 2],
    /// 방금 읽거나 쓴 하드 디스크 (비트 0 = 1번)
    pub hard_active: u8,
    /// SmartPort 가 없는 //c ROM: 하드 디스크를 달 수 없음
    pub no_hard: bool,
    pub disk35: [Option<&'a str>; 2],
    pub protect35: [bool; 2],
    pub active35: u8,
    pub remember: bool,
    /// 붙여넣는 중
    pub pasting: bool,
    pub system: System,
    /// 꽂힌 카드
    pub slots: Slots,
    /// MIDI 카드가 꽂혀 있음
    pub midi_card: bool,
    /// ROM 이 있는 기종 ([`machines::ALL`] 순서)
    pub roms: [bool; machines::ALL.len()],
    pub gs: GsSetup,
    /// IIgs ROM 01·03 파일이 있는지
    pub gs_roms: [bool; 2],
    pub caps: bool,
    /// 모터가 도는 드라이브 (비트 0 = 드라이브 1)
    pub active: u8,
    /// 고르기 창의 목록
    pub files: &'a [Name],
    pub floppy_first: bool,
    pub joystick: Joy,
    pub usb_mouse: bool,
    pub apple_mouse: bool,
    /// 영상 녹화 중
    pub recording: bool,
    /// 이 기종의 "상태 저장"이 켜짐
    pub keep_state: bool,
    /// 지금 단축키 (메뉴와 키 안내에 보임)
    pub hotkeys: Hotkeys,
    /// 부팅 USB 를 넓힐 수 있는지
    pub room: Room,
}

impl View<'_> {
    /// 켜져 있거나 지금 고른 줄 (앞에 점)
    fn checked(&self, it: &Item) -> bool {
        match *it {
            Run(_, Act::Mute, _) => self.muted,
            Run(_, Act::DriveSound, _) => self.drive_sound,
            Run(_, Act::Pause, _) => self.paused,
            Run(_, Act::Speed(n), _) => n == self.speed,
            Run(_, Act::Monitor(m), _) => m == self.monitor,
            Run(_, Act::Scanlines, _) => self.scanlines,
            Run(_, Act::Mask, _) => self.mask,
            Run(_, Act::StatusScreen, _) => self.status_screen,
            Run(_, Act::Protect(d), _) => self.protect[usize::from(d)],
            Run(_, Act::ProtectHard(u), _) => self.hard_protect[usize::from(u)],
            Run(_, Act::Protect35(d), _) => self.protect35[usize::from(d)],
            Run(_, Act::Remember, _) => self.remember,
            Run(_, Act::GsMemory(kb), _) => kb == self.gs.memory,
            // 한 판만 있으면 고른 것과 관계없이 그 판이 돈다
            Run(_, Act::GsRom3(three), _) => three == if self.gs.rom3 { self.gs_roms[1] } else { !self.gs_roms[0] },
            Run(_, Act::Machine(s), _) => s == self.system,
            Run(_, Act::CapsLock, _) => self.caps,
            Run(_, Act::FloppyFirst, _) => self.floppy_first,
            Run(_, Act::Joystick(j), _) => j == self.joystick,
            Run(_, Act::UsbMouse, _) => self.usb_mouse,
            Run(_, Act::VidRec, _) => self.recording,
            Run(_, Act::AppleMouse(on), _) => on == self.apple_mouse,
            _ => false,
        }
    }

    /// 그 카드가 꽂혀 있어 하드 디스크를 달 수 있는지
    fn has_hard(&self) -> bool {
        self.slots.has(Card::HardDisk)
    }

    /// 카드나 드라이브를 빼서 없어진 줄 (//c 의 하드 디스크는 전부터 흐린 줄)
    fn hidden(&self, it: &Item) -> bool {
        // MIDI 카드가 없으면 MIDI 믹서·설정은 뺀다 (F9 전면창만 남는다)
        if !self.midi_card && matches!(it, Run(_, Act::MidiSelect | Act::MidiMixer, _)) {
            return true;
        }
        let Sub(_, m, _) = it else { return false };
        let is = |list: &[&'static Menu]| list.iter().any(|x| core::ptr::eq(*x, *m));
        let second = self.slots.has_drive(self.system, 2);
        is(&[&DRIVES34, &DRIVE3, &DRIVE4]) && !second || is(&[&DISK35_1]) && !matches!(self.system, System::CPlus | System::Gs)
    }

    fn enabled(&self, it: &Item) -> bool {
        if self.hidden(it) {
            return false;
        }
        // IIgs 에서 아직 안 되는 것
        if self.system == System::Gs
            && let Run(_, act, _) = it
            && gs_lacks(*act)
        {
            return false;
        }
        match it {
            // MIDI 카드는 슬롯이 있는 기종만. 전면창(F9)은 카드와 상관없는 단독 재생기라 어느 기종에서나 열린다
            Run(_, Act::MidiSelect | Act::MidiMixer, _) => !self.system.is_iic() && self.system != System::Gs,
            // //c 첫 판·Laser 128EX/2 처럼 하드 디스크를 달 수 없으면 `no_hard`
            Run(_, Act::Browse(d), _) if HARDS.contains(d) => self.can_save && !self.no_hard && (self.system.is_iic() || self.has_hard()),
            Run(_, Act::ProtectHard(_), _) => !self.no_hard,
            Run(_, Act::NewHard(_), _) => self.can_save && !self.no_hard && (self.system.is_iic() || self.has_hard()),
            Run(_, Act::SaveDiag | Act::Browse(_) | Act::NextDisk(_) | Act::QuickSave | Act::SaveState | Act::QuickLoad | Act::Remember | Act::SaveText | Act::SaveSet | Act::Screenshot | Act::VidRec | Act::NewDisk(_), _) => self.can_save,
            // 카세트 단자는 ][+ 와 //e 에만
            Run(_, Act::Tape, _) => self.can_save && self.system.has_tape(),
            Run(_, Act::Machine(s), _) => machines::ALL.iter().zip(self.roms).any(|(m, has)| m == s && has),
            Run(_, Act::GsRom3(three), _) => self.gs_roms[usize::from(*three)],
            Run(_, Act::Eject(d), _) => self.drive[usize::from(*d)].is_some(),
            Run(_, Act::EjectHard(u), _) => self.hard[usize::from(*u)].is_some(),
            Run(_, Act::Eject35(d), _) => self.disk35[usize::from(*d)].is_some(),
            // 게임패드와 마우스는 넘겨받은 USB 에서만 온다
            Run(_, Act::Joystick(Joy::Pad) | Act::UsbMouse, _) => self.can_save,
            Run(_, Act::Joystick(Joy::Mouse), _) => self.can_save && self.usb_mouse,
            // 마우스가 있는 기종: //c 계열과 IIgs
            Run(_, Act::AppleMouse(_), _) => self.can_save && self.usb_mouse && (self.system.is_iic() || self.system == System::Gs),
            Run(..) | Sub(..) => true,
            Todo(..) | Volume | Sep => false,
        }
    }
}

impl View<'_> {
    /// 줄 오른쪽에 보일 지금 단축키
    fn key_text(&self, it: &Item) -> ComboText {
        match *it {
            Run(_, act, k) => self.hotkeys.label(Some(act), k),
            Todo(_, k) | Sub(_, _, k) => self.hotkeys.label(None, k),
            Volume | Sep => ComboText::default(),
        }
    }
}

/// Apple IIgs 에서 아직 안 되는 동작. IIgs 에는 카세트 단자가 없다
pub fn gs_lacks(act: Act) -> bool {
    matches!(act, Act::Tape)
}

/// 메뉴 칸이 이어 열리는 단계 (파일 ▸ 드라이브 ▸ 드라이브 1 ▸ 최근 파일)
const DEPTH: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dialog {
    System,
    /// CPU 상태 보기 (그림은 앱이 `sysview` 로)
    Cpu,
    Keys,
    About,
    /// USB 전체 용량
    Usb,
}

/// 메뉴 상태
pub struct State {
    pub open: bool,
    /// 다른 창(디스크 고르기, 넣는 움직임)이 메뉴 자리에 떠 있음: 키와 그리기는 그 창이 한다
    pub overlay: bool,
    bar: usize,
    /// 메뉴 칸이 열림 (아니면 레일에서 고르는 중)
    dropped: bool,
    depth: usize,
    sel: [usize; DEPTH],
    pub dialog: Option<Dialog>,
    /// 시스템 창의 고른 줄
    sys_row: usize,
    /// CPU 상태 보기를 단축키로 열었음
    cpu_hot: bool,
    /// 디스크 고르기 창: (드라이브, 고른 줄)
    pub picker: Option<(u8, usize)>,
    /// 새 디스크 창 (열려 있으면)
    pub new_disk: Option<NewDisk>,
    /// 내 구성 저장 창 (이름 넣기)
    pub set_name: Option<SetName>,
    /// 슬롯 구성 창 (열려 있으면)
    slot_win: Option<slotwin::Win>,
    last_new: NewDisk,
    /// 단축키 바꾸기 창. 키는 앱이 [`KeyEdit::press`] 로 바로 넣는다
    pub key_edit: Option<KeyEdit>,
    /// 다른 창에 자리를 내줄 때의 메뉴 자리 (칸이 열렸는지, 깊이) — [`State::resume`]
    kept: (bool, usize),
    /// 메뉴에서 연 팝업창이 있음: 창이 닫히면 열기 전의 메뉴 자리로 돌아간다
    back: bool,
}

/// 새 디스크 창의 내용. 닫아도 형식·이름은 남는다
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NewDisk {
    pub kind: Kind,
    name: [u8; NAME_MAX],
    len: usize,
    /// 0 = 넣지 않음, 1·2 = 그 드라이브
    pub after: u8,
    /// 고를 수 있는 드라이브 수 (2 또는 4)
    pub drives: u8,
    /// 고른 칸: 0 형식, 1 이름, 2 만든 뒤
    field: u8,
    /// 만들지 못한 까닭
    pub note: &'static str,
}

impl NewDisk {
    const fn new() -> Self {
        Self { kind: Kind::Dos, name: *b"NEWDISK\0\0\0\0\0", len: 7, after: 0, drives: 2, field: 0, note: "" }
    }

    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.len]).unwrap_or("")
    }

    /// 키 하나. `Esc` 면 `Some(false)`, 만들라면 `Some(true)`
    fn key(&mut self, a: u8) -> Option<bool> {
        match a {
            0x1B => return Some(false),
            b'\r' if self.len == 0 => self.note = "이름을 넣어 주세요",
            b'\r' => return Some(true),
            0x0B => self.field = (self.field + 2) % 3,
            0x0A => self.field = (self.field + 1) % 3,
            // 이름 칸에서 ← 와 Backspace 는 같은 글자 지우기
            0x08 | 0x7F if self.field == 1 => self.len = self.len.saturating_sub(1),
            0x08 | 0x15 => {
                let step = if a == 0x15 { 1 } else { 2 };
                match self.field {
                    0 => {
                        let i = Kind::ALL.iter().position(|&k| k == self.kind).unwrap_or(0);
                        self.kind = Kind::ALL[(i + step) % 3];
                    }
                    2 => {
                        let n = self.drives + 1;
                        self.after = (self.after + if step == 1 { 1 } else { n - 1 }) % n;
                    }
                    _ => {}
                }
            }
            c if self.field == 1 && (c.is_ascii_alphanumeric() || c == b'-' || c == b'_') && self.len < NAME_MAX => {
                self.name[self.len] = c;
                self.len += 1;
            }
            _ => {}
        }
        None
    }
}

/// 내 구성의 이름 칸
pub const SET_MAX: usize = 40;

/// 내 구성 저장 창의 내용
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SetName {
    name: [u8; SET_MAX],
    len: usize,
    pub note: &'static str,
}

impl SetName {
    /// 처음 이름: 드라이브 1(없으면 하드 1)에 든 파일의 이름, 그것도 없으면 `MYSET`
    fn from_disk(path: Option<&str>) -> Self {
        let leaf = path.map_or("", |p| p.rsplit(['\\', '/']).next().unwrap_or(p));
        let stem = leaf.rsplit_once('.').map_or(leaf, |x| x.0);
        let mut s = Self { name: [0; SET_MAX], len: 0, note: "" };
        for &c in stem.as_bytes() {
            if s.len < SET_MAX && Self::allowed(c) {
                s.name[s.len] = c;
                s.len += 1;
            }
        }
        while s.len > 0 && s.name[s.len - 1] == b' ' {
            s.len -= 1;
        }
        if s.len == 0 {
            s.name[..5].copy_from_slice(b"MYSET");
            s.len = 5;
        }
        s
    }

    fn allowed(c: u8) -> bool {
        c.is_ascii_alphanumeric() || matches!(c, b' ' | b'-' | b'_' | b'(' | b')')
    }

    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.len]).unwrap_or("").trim()
    }

    /// 키 하나. `Esc` 면 `Some(false)`, 저장하라면 `Some(true)`
    fn key(&mut self, a: u8) -> Option<bool> {
        match a {
            0x1B => return Some(false),
            b'\r' if self.name().is_empty() => self.note = "이름을 넣어 주세요",
            b'\r' => return Some(true),
            0x08 | 0x7F => self.len = self.len.saturating_sub(1),
            c if Self::allowed(c) && self.len < SET_MAX => {
                self.name[self.len] = c;
                self.len += 1;
            }
            _ => {}
        }
        None
    }
}

/// 고르기 창에 한 번에 보이는 줄
const PICK_ROWS: usize = 14;

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    pub const fn new() -> Self {
        Self { open: false, overlay: false, bar: 0, dropped: false, depth: 0, sel: [0; DEPTH], dialog: None, sys_row: 0, cpu_hot: false, picker: None, new_disk: None, set_name: None, slot_win: None, last_new: NewDisk::new(), key_edit: None, kept: (false, 0), back: false }
    }

    /// `l` 단계에 열린 메뉴
    fn menu(&self, system: System, l: usize) -> &'static Menu {
        let mut m = bar_of(system)[self.bar].1;
        for i in 0..l {
            if let Sub(_, s, _) = m.0[self.sel[i]] {
                m = s;
            }
        }
        m
    }

    fn drop_first(&mut self, v: &View) {
        self.dropped = true;
        self.depth = 0;
        let m = self.menu(v.system, 0);
        self.sel[0] = m.0.iter().position(|i| v.enabled(i)).unwrap_or(0);
    }

    /// 고를 수 있는 다음 줄 (돌아감)
    fn step(&mut self, down: bool, v: &View) {
        let m = self.menu(v.system, self.depth);
        let n = m.0.len();
        let mut i = self.sel[self.depth];
        for _ in 0..n {
            i = if down { (i + 1) % n } else { (i + n - 1) % n };
            if v.enabled(&m.0[i]) {
                self.sel[self.depth] = i;
                return;
            }
        }
    }

    fn close(&mut self) {
        (self.open, self.overlay) = (false, false);
        self.dialog = None;
        self.picker = None;
        self.key_edit = None;
        self.slot_win = None;
        self.set_name = None;
        if let Some(nd) = self.new_disk.take() {
            self.last_new = nd;
        }
    }

    /// 화면마다: 움직이는 것이 있으면 `true` (다시 그려야 함)
    pub fn animate(&mut self) -> bool {
        self.slot_win.as_mut().is_some_and(|w| {
            let moving = w.moving();
            w.step();
            moving
        })
    }

    /// CPU 상태 보기가 떠 있음 (1초마다 다시 그림)
    /// 메뉴가 띄운 것 중 지금 보이는 것의 도움말. 메뉴가 닫혀 있으면 없음
    pub fn help_topic(&self) -> Option<crate::helpwin::Topic> {
        use crate::helpwin::Topic;
        Some(match () {
            () if self.key_edit.is_some() => Topic::Keys,
            () if self.slot_win.is_some() => Topic::Slots,
            () if self.new_disk.is_some() => Topic::NewDisk,
            () if self.set_name.is_some() || self.picker.is_some_and(|(d, _)| d == MYSETS) => Topic::MySet,
            () if self.picker.is_some_and(|(d, _)| d == ROMS) => Topic::Roms,
            () if self.picker.is_some() => Topic::Files,
            () if self.dialog.is_some() => Topic::Info,
            () if self.open => Topic::Menu,
            () => return None,
        })
    }

    pub fn showing_cpu(&self) -> bool {
        self.open && self.dialog == Some(Dialog::Cpu)
    }

    /// 단축키로 열고 닫기 (메뉴 없이 연 것은 Esc 로 모두 닫힘)
    pub fn toggle_cpu(&mut self) {
        if self.showing_cpu() {
            self.close();
        } else {
            self.close();
            (self.open, self.dialog, self.cpu_hot) = (true, Some(Dialog::Cpu), true);
        }
    }

    /// 새 디스크를 만들었거나 그만둠
    pub fn done(&mut self) {
        self.close();
    }

    /// 다른 창에 자리를 내준다 (끝나면 [`State::done`])
    pub fn lend(&mut self) {
        self.close();
        (self.open, self.overlay, self.dropped, self.depth) = (true, true, false, 0);
    }

    /// 디스크·테이프 창을 Esc 로 닫으면 그 창을 연 메뉴 자리로
    pub fn resume(&mut self) {
        self.close();
        self.back = false;
        (self.open, self.dropped, self.depth) = (true, self.kept.0, self.kept.1);
    }

    /// 팝업창이 닫히면 메뉴로 돌아가야 하는지
    pub fn going_back(&self) -> bool {
        self.back
    }

    /// 돌아가지 않음 (부팅처럼 Apple 화면을 볼 일)
    pub fn forget(&mut self) {
        self.back = false;
    }

    /// 메뉴가 직접 그리는 팝업창이 떠 있음
    pub fn popup(&self) -> bool {
        self.open && !self.overlay && (self.slot_win.is_some() || self.picker.is_some() || self.new_disk.is_some() || self.set_name.is_some() || self.key_edit.is_some())
    }

    /// 상태 파일·글 고르기 창을 연다
    pub fn browse(&mut self, drive: u8, at: usize) {
        self.open = true;
        self.dropped = false;
        self.depth = 0;
        self.dialog = None;
        self.picker = Some((drive, at));
    }

    /// 키 하나. 메뉴가 열려 있으면 모든 키를 메뉴가 먹는다. 골라진 일을 돌려준다.
    pub fn key(&mut self, k: Key, v: &View) -> Option<Act> {
        if self.overlay {
            return None;
        }
        if k == Key::Fn(keys::F10) {
            self.back = false;
            if self.open {
                self.close();
            } else {
                self.open = true;
                self.drop_first(v);
            }
            return None;
        }
        if !self.open {
            return None;
        }
        if let Some((drive, _)) = self.picker {
            // 창을 연 키(F3·F4·F7)를 다시 누르면 닫힘
            let again = match drive {
                0 | 1 => Some(keys::F3 + drive),
                STATES => Some(keys::F7),
                _ => HARDS.iter().position(|&h| h == drive).map(|u| keys::F3 + u as u8),
            };
            if again.is_some_and(|c| k == Key::Fn(c)) {
                self.close();
                return None;
            }
        }
        let Key::Ascii(a) = k else { return None };
        const UP: u8 = 0x0B;
        const DOWN: u8 = 0x0A;
        const LEFT: u8 = 0x08;
        const RIGHT: u8 = 0x15;
        const ENTER: u8 = b'\r';
        const ESC: u8 = 0x1B;
        if let Some(nd) = &mut self.new_disk {
            nd.drives = if v.slots.has_drive(v.system, 2) { 4 } else { 2 };
            return match nd.key(a) {
                Some(true) => Some(Act::MakeDisk),
                Some(false) => {
                    self.close();
                    None
                }
                None => None,
            };
        }
        if let Some(s) = &mut self.set_name {
            return match s.key(a) {
                Some(true) => Some(Act::MakeSet),
                Some(false) => {
                    self.close();
                    None
                }
                None => None,
            };
        }
        if let Some(w) = &mut self.slot_win {
            let event = w.key(a);
            if matches!(event, slotwin::Event::Close | slotwin::Event::Apply(_)) {
                self.close();
            }
            // 적용하면 전원을 다시 켠다: Apple 화면으로
            if matches!(event, slotwin::Event::Apply(_)) {
                self.back = false;
            }
            return match event {
                slotwin::Event::Apply(s) => Some(Act::Plug(s)),
                slotwin::Event::Protect(d) => Some(Act::Protect(d)),
                _ => None,
            };
        }
        if let Some((drive, sel)) = self.picker {
            let n = v.files.len();
            let next = match a {
                ESC => {
                    self.close();
                    return None;
                }
                ENTER if sel < n => {
                    self.close();
                    // 상태 불러오기·글 붙여넣기는 Apple 화면을 볼 일
                    if drive == STATES || drive == TEXTS || drive == ROMS || drive == MYSETS {
                        self.back = false;
                    }
                    return Some(Act::Pick(drive, sel as u16));
                }
                UP if n > 0 => (sel + n - 1) % n,
                DOWN if n > 0 => (sel + 1) % n,
                LEFT => sel.saturating_sub(PICK_ROWS),
                RIGHT => (sel + PICK_ROWS).min(n.saturating_sub(1)),
                // 글자: 그 글자로 시작하는 다음 파일
                _ => (1..=n).map(|i| (sel + i) % n).find(|&i| v.files[i].as_str().bytes().next().is_some_and(|c| c.eq_ignore_ascii_case(&a))).unwrap_or(sel),
            };
            self.picker = Some((drive, next));
            return None;
        }
        if self.dialog == Some(Dialog::System) {
            let rows = sys_rows(v.system);
            let row = self.sys_row.min(rows.len() - 1);
            match a {
                UP => self.sys_row = (row + rows.len() - 1) % rows.len(),
                DOWN => self.sys_row = (row + 1) % rows.len(),
                LEFT => return Some(rows[row].change(v, false)),
                RIGHT | ENTER | b' ' => return Some(rows[row].change(v, true)),
                ESC => self.dialog = None,
                _ => {}
            }
            return None;
        }
        if self.dialog.is_some() {
            if self.dialog == Some(Dialog::Usb) && a.eq_ignore_ascii_case(&b'Y') && matches!(v.room, Room::Can { .. }) {
                self.close();
                return Some(Act::GrowUsb);
            }
            if a == ESC || a == ENTER {
                if self.cpu_hot && self.dialog == Some(Dialog::Cpu) {
                    self.close();
                }
                self.dialog = None;
            }
            return None;
        }
        if !self.dropped {
            match a {
                UP => self.bar = (self.bar + BAR.len() - 1) % BAR.len(),
                DOWN => self.bar = (self.bar + 1) % BAR.len(),
                RIGHT | ENTER => self.drop_first(v),
                ESC => self.close(),
                _ => {}
            }
            return None;
        }
        let item = &self.menu(v.system, self.depth).0[self.sel[self.depth]];
        match a {
            UP => self.step(false, v),
            DOWN => self.step(true, v),
            RIGHT | ENTER => match *item {
                Sub(_, s, _) if self.depth + 1 < DEPTH && v.enabled(item) => {
                    self.depth += 1;
                    self.sel[self.depth] = s.0.iter().position(|i| v.enabled(i)).unwrap_or(0);
                }
                Run(_, Act::Browse(TEXTS), _) if a == ENTER && v.pasting => return self.run(Act::PasteStop),
                Run(_, Act::Configure, _) if a == ENTER => {
                    (self.kept, self.back) = ((self.dropped, self.depth), true);
                    self.dropped = false;
                    let mut inside = [false; 6];
                    for (to, name) in inside.iter_mut().zip(v.drive.iter().chain(&v.hard)) {
                        *to = name.is_some();
                    }
                    self.slot_win = Some(slotwin::Win::new(v.system, v.slots).holding(inside, v.protect));
                }
                Run(_, Act::SaveSet, _) if a == ENTER && v.enabled(item) => {
                    (self.kept, self.back) = ((self.dropped, self.depth), true);
                    self.dropped = false;
                    self.depth = 0;
                    self.set_name = Some(SetName::from_disk(v.drive[0].or(v.hard[0])));
                }
                Run(_, act, _) if a == ENTER && v.enabled(item) => return self.run(act),
                _ => {}
            },
            LEFT | ESC => {
                if self.depth > 0 {
                    self.depth -= 1;
                } else {
                    self.dropped = false;
                }
            }
            _ => {}
        }
        None
    }

    fn run(&mut self, act: Act) -> Option<Act> {
        match act {
            Act::KeyHelp => self.dialog = Some(Dialog::Keys),
            Act::CpuView => (self.dialog, self.cpu_hot) = (Some(Dialog::Cpu), false),
            Act::System => (self.dialog, self.sys_row) = (Some(Dialog::System), 0),
            Act::About => self.dialog = Some(Dialog::About),
            Act::UsbSize => self.dialog = Some(Dialog::Usb),
            Act::EditKeys => {
                (self.kept, self.back) = ((self.dropped, self.depth), true);
                self.key_edit = Some(KeyEdit::new());
            }
            Act::NewDisk(d) => {
                (self.kept, self.back) = ((self.dropped, self.depth), true);
                self.dropped = false;
                self.depth = 0;
                self.new_disk = Some(NewDisk { after: d + 1, field: 0, note: "", ..self.last_new });
            }
            // 음량·화면·속도는 바꾸면서 메뉴를 그대로 둔다
            Act::VolUp | Act::VolDown | Act::Mute | Act::DriveSound | Act::Speed(_) | Act::Monitor(_) | Act::Scanlines | Act::Mask | Act::Protect(_) | Act::ProtectHard(_) | Act::Protect35(_) | Act::Remember | Act::CapsLock | Act::FloppyFirst | Act::KeepState | Act::Joystick(_) | Act::UsbMouse | Act::AppleMouse(_) => return Some(act),
            Act::Restart | Act::PowerOff | Act::SaveDiag | Act::Pause | Act::Reset | Act::PowerCycle | Act::StatusScreen | Act::Browse(_) | Act::Resume | Act::Pick(..) | Act::NextDisk(_) | Act::Insert(..) | Act::Recent(..) | Act::Eject(_) | Act::EjectHard(_) | Act::Eject35(_) | Act::QuickSave | Act::SaveState | Act::QuickLoad | Act::NewHard(_) | Act::SaveSet | Act::MakeSet | Act::Debugger | Act::SwapDisks | Act::SaveText | Act::Screenshot | Act::VidRec | Act::MakeDisk | Act::PasteStop | Act::Machine(_) | Act::Tape | Act::GsMemory(_) | Act::GsRom3(_) | Act::GrowUsb | Act::Configure | Act::Plug(_) | Act::MidiSelect | Act::MidiFront | Act::MidiMixer | Act::Mixer | Act::InputWin(_) | Act::NetWifi => {
                self.kept = (self.dropped, self.depth);
                self.back = matches!(act, Act::Browse(_) | Act::Tape | Act::MidiSelect | Act::MidiFront | Act::MidiMixer | Act::Mixer | Act::InputWin(_) | Act::NetWifi | Act::Debugger);
                self.close();
                return Some(act);
            }
        }
        None
    }
}

// ───────── 그리기 ─────────

pub(crate) const RAIL: u32 = 0x1A_1F_46;
pub(crate) const PANEL: u32 = 0x1F_26_50;
pub(crate) const CHIP: u32 = 0x2A_32_62;
pub(crate) const LINE: u32 = 0x3D_47_80;
const SHADOW: u32 = 0x11_12_2C;
pub(crate) const TEXT: u32 = 0xF4_F6_FF;
pub(crate) const MUTED: u32 = 0xAA_B3_E0;
pub(crate) const FAINT: u32 = 0x87_91_C4;
const DIM: u32 = 0x5C_64_99;
const DIM2: u32 = 0x4C_54_88;
const OFF: u32 = 0x3A_40_70;
/// 강조색 (Apple 녹색 화면)
pub(crate) const ACC: u32 = 0x4F_E3_74;
pub(crate) const ON_ACC: u32 = 0x03_1A_0A;
/// 드라이브가 도는 표시
pub(crate) const LED: u32 = 0xFF_4A_3D;
const STRIPES: [u32; 6] = [0x61_BB_46, 0xFD_B8_27, 0xF5_82_1F, 0xE0_3A_3E, 0x96_3D_97, 0x00_9D_DC];

type Segs = &'static [[i8; 4]];

/// 레일 단추 그림 (24 칸 선분)
const ICONS: [Segs; 5] = [
    &[[6, 3, 14, 3], [14, 3, 18, 7], [18, 7, 18, 21], [18, 21, 6, 21], [6, 21, 6, 3], [14, 3, 14, 7], [14, 7, 18, 7]],
    &[[3, 4, 21, 4], [21, 4, 21, 16], [21, 16, 3, 16], [3, 16, 3, 4], [12, 16, 12, 20], [8, 20, 16, 20]],
    &[[7, 4, 20, 12], [20, 12, 7, 20], [7, 20, 7, 4]],
    &[[4, 7, 14, 7], [18, 7, 20, 7], [4, 17, 6, 17], [10, 17, 20, 17], [14, 4, 14, 10], [6, 14, 6, 20]],
    &[[8, 3, 16, 3], [16, 3, 21, 8], [21, 8, 21, 16], [21, 16, 16, 21], [16, 21, 8, 21], [8, 21, 3, 16], [3, 16, 3, 8], [3, 8, 8, 3], [10, 9, 12, 8], [12, 8, 14, 10], [14, 10, 12, 13], [12, 13, 12, 14], [12, 17, 12, 17]],
];
const DISK_ICON: Segs = &[[4, 4, 17, 4], [17, 4, 20, 7], [20, 7, 20, 20], [20, 20, 4, 20], [4, 20, 4, 4], [8, 4, 8, 9], [8, 9, 15, 9], [15, 9, 15, 4], [8, 20, 8, 14], [8, 14, 16, 14], [16, 14, 16, 20]];
const HARD_ICON: Segs = &[[3, 12, 6, 5], [6, 5, 18, 5], [18, 5, 21, 12], [21, 12, 21, 19], [21, 19, 3, 19], [3, 19, 3, 12], [3, 12, 21, 12], [7, 16, 8, 16]];
const SOUND_ICON: Segs = &[[4, 9, 8, 9], [8, 9, 13, 5], [13, 5, 13, 19], [13, 19, 8, 15], [8, 15, 4, 15], [4, 15, 4, 9], [17, 9, 19, 12], [19, 12, 17, 15]];

/// 높이 800(좁은 화면은 폭 1080) 설계를 화면에 맞추는 배율
#[derive(Clone, Copy)]
pub(crate) struct Scale(usize, usize);

impl Scale {
    pub(crate) fn of(w: usize, h: usize) -> Self {
        if w * 800 < h * 1080 { Self(w, 1080) } else { Self(h, 800) }
    }
    fn p(self, v: usize) -> usize {
        (v * self.0 + self.1 / 2) / self.1
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

pub(crate) struct Draw<'c, 'p, 'f> {
    pub c: &'c mut Canvas<'p>,
    pub f: &'c Fonts<'f>,
    pub k: Scale,
}

impl Draw<'_, '_, '_> {
    pub(crate) fn p(&self, v: usize) -> usize {
        self.k.p(v)
    }

    /// 화면 가운데의 자리
    pub(crate) fn center(&self, w: usize, h: usize) -> Rect {
        Rect { x: self.c.w.saturating_sub(w) / 2, y: self.c.h.saturating_sub(h) / 2, w, h }
    }

    pub(crate) fn line(&self) -> usize {
        self.p(1).max(1)
    }

    /// `v` 는 설계 점, 자리는 화면 점
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn text(&mut self, face: Face, x: usize, y: usize, h: usize, s: &str, v: usize, rgb: u32, max: usize) -> usize {
        let px = self.p(v) as u32;
        self.f.draw(self.c, face, x as u32, y as u32, h as u32, s, px, rgb, max as u32) as usize
    }

    pub(crate) fn width(&self, face: Face, s: &str, v: usize) -> usize {
        self.f.width(face, s, self.p(v) as u32) as usize
    }

    /// 그림자·테두리가 있는 둥근 판
    pub(crate) fn card(&mut self, r: Rect, radius: usize, fill: u32) {
        let (rad, t) = (self.p(radius), self.line());
        self.c.rrect(r.x + self.p(3), r.y + self.p(8), r.w, r.h, rad, SHADOW);
        self.c.boxed(r.x, r.y, r.w, r.h, rad, t, LINE, fill);
    }

    fn rail(&mut self, s: &State, v: &View) -> Rect {
        let r = Rect { x: self.p(7), y: self.p(10), w: self.p(140), h: self.c.h.saturating_sub(self.p(20)) };
        self.card(r, 22, RAIL);
        // 머리: 둥근 판 안에 여섯 색 줄 + "X86APPLE" + II 판
        let (hx, hy, hw, hh) = (r.x + self.p(7), r.y + self.p(8), r.w - self.p(14), self.p(50));
        let (rad, t) = (self.p(12), self.line());
        self.c.boxed(hx, hy, hw, hh, rad, t, LINE, CHIP);
        let (bw, bh) = (self.p(4) * 6, self.p(30));
        let aw = self.width(Face::Bold, "X86", 14);
        let bw2 = self.width(Face::Bold, "APPLE", 14);
        let gx = hx + hw.saturating_sub(bw + self.p(7) + aw + bw2) / 2;
        for (i, &col) in STRIPES.iter().enumerate() {
            self.c.rect(gx + i * self.p(4), hy + (hh - bh) / 2, self.p(4), bh, col);
        }
        let tx = gx + bw + self.p(7);
        let ty = hy + (hh - self.p(33)) / 2;
        self.text(Face::Bold, tx, ty, self.p(16), "X86", 14, TEXT, aw + self.p(2));
        self.text(Face::Bold, tx + aw, ty, self.p(16), "APPLE", 14, ACC, bw2 + self.p(2));
        let gw = self.width(Face::Bold, "II", 9) + self.p(12);
        self.c.rrect(tx, ty + self.p(19), gw, self.p(14), self.p(4), ACC);
        self.text(Face::Bold, tx + self.p(6), ty + self.p(19), self.p(14), "II", 9, ON_ACC, gw);
        // 메뉴 단추
        let mut y = r.y + self.p(66);
        for (i, (label, _)) in bar_of(v.system).iter().enumerate() {
            let slot = Rect { x: r.x + self.p(6), y, w: r.w - self.p(12), h: self.p(37) };
            let sel = i == s.bar;
            let fg = if sel { ON_ACC } else { TEXT };
            if sel {
                self.c.rrect(slot.x, slot.y, slot.w, slot.h, self.p(9), ACC);
            }
            let size = self.p(18);
            self.c.icon(slot.x + self.p(10), slot.y + (slot.h - size) / 2, size, ICONS[i], fg);
            let face = if sel { Face::Bold } else { Face::Regular };
            self.text(face, slot.x + self.p(37), slot.y, slot.h, label, 13, fg, slot.w.saturating_sub(self.p(41)));
            y += self.p(40);
        }
        // 아래 상태판
        let (ix, iw) = (r.x + self.p(8), r.w - self.p(16));
        y += self.p(12) - self.p(3);
        self.c.rect(ix, y, iw, self.line(), LINE);
        y += self.p(6);
        let gs = v.system == System::Gs;
        let on = |bits: u8, i: usize| bits & (1 << i) != 0;
        let rows = [
            Some(("드라이브 1", DISK_ICON, v.drive[0], on(v.active, 0), v.slots.has_drive(v.system, 0))),
            Some(("드라이브 2", DISK_ICON, v.drive[1], on(v.active, 1), v.slots.has_drive(v.system, 1))),
            (gs || v.system == System::CPlus).then_some((if gs { "3.5 드라이브 1" } else { "3.5 드라이브" }, DISK_ICON, v.disk35[0], on(v.active35, 0), true)),
            gs.then_some(("3.5 드라이브 2", DISK_ICON, v.disk35[1], on(v.active35, 1), true)),
            Some(("하드 1", HARD_ICON, v.hard[0], on(v.hard_active, 0), v.has_hard() || v.system.is_iic())),
            Some(("하드 2", HARD_ICON, v.hard[1], on(v.hard_active, 1), v.has_hard() || v.system.is_iic())),
        ];
        for (name, ic, file, busy, there) in rows.into_iter().flatten() {
            let (fg, sub) = if file.is_some() { (TEXT, MUTED) } else { (DIM, DIM2) };
            let h = self.p(36);
            let size = self.p(14);
            self.c.icon(ix + self.p(1), y + (h - size) / 2, size, ic, fg);
            self.text(Face::Regular, ix + self.p(21), y + self.p(3), self.p(15), name, 11, fg, iw - self.p(35));
            self.text(Face::Regular, ix + self.p(21), y + self.p(19), self.p(14), file.unwrap_or(if there { "비어 있음" } else { "빠져 있음" }), 10, sub, iw - self.p(35));
            let d = self.p(6);
            let led = if busy { LED } else { OFF };
            self.c.rrect(ix + iw - d - self.p(1), y + (h - d) / 2, d, d, d / 2, led);
            y += h;
        }
        self.text(Face::Regular, ix + self.p(2), y + self.p(5), self.p(13), "소리", 9, FAINT, iw);
        y += self.p(19);
        let h = self.p(25);
        let size = self.p(14);
        self.c.icon(ix + self.p(1), y + (h - size) / 2, size, SOUND_ICON, TEXT);
        let name = if v.muted { "무음" } else { "삑" };
        self.text(Face::Regular, ix + self.p(21), y, h, name, 11, TEXT, iw.saturating_sub(self.p(21) + self.p(34)));
        let mx = ix + iw - 6 * self.p(5);
        for n in 0..6 {
            let col = if n >= v.level { OFF } else { ACC };
            self.c.rect(mx + usize::from(n) * self.p(5), y + (h - self.p(9)) / 2, self.p(4), self.p(9), col);
        }
        r
    }

    /// 오른쪽 위 이름판
    fn badge(&mut self, system: System) {
        let s = machines::info(system).name;
        let tw = self.width(Face::Bold, s, 14);
        let bw = 6 * self.p(3);
        let (w, h) = (self.p(12) + bw + self.p(9) + tw + self.p(14), self.p(36));
        let Some(x) = self.c.w.checked_sub(w + self.p(10)) else { return };
        let y = self.p(6);
        self.card(Rect { x, y, w, h }, 12, CHIP);
        for (i, &col) in STRIPES.iter().enumerate() {
            self.c.rect(x + self.p(12) + i * self.p(3), y + (h - self.p(20)) / 2, self.p(3), self.p(20), col);
        }
        self.text(Face::Bold, x + self.p(12) + bw + self.p(9), y, h, s, 14, TEXT, tw + self.p(2));
    }

    fn row_h(&self, it: &Item, v: &View) -> usize {
        if v.hidden(it) {
            return 0;
        }
        self.p(if matches!(it, Sep) { 9 } else { 31 })
    }

    /// 메뉴 칸 하나. 고른 줄의 위쪽 y 를 돌려준다
    fn panel(&mut self, m: &Menu, at: (usize, usize), sel: usize, v: &View) -> (Rect, usize) {
        let mut w = self.p(236);
        let mut total = 2 * self.p(6);
        for it in m.0 {
            total += self.row_h(it, v);
            let key = v.key_text(it);
            let (label, extra) = match *it {
                Run(l, ..) | Todo(l, _) | Sub(l, ..) => (l, if key.as_str().is_empty() { 0 } else { self.width(Face::Regular, key.as_str(), 12) + self.p(20) }),
                Volume => ("음량", self.width(Face::Regular, "100%", 12) + self.p(16)),
                Sep => continue,
            };
            w = w.max(self.width(Face::Semi, label, 14) + extra + self.p(60));
        }
        let mut r = Rect { x: at.0, y: at.1, w, h: total };
        r.y = r.y.min(self.c.h.saturating_sub(self.p(10) + r.h));
        r.x = r.x.min(self.c.w.saturating_sub(r.w));
        self.card(r, 14, PANEL);
        let mut y = r.y + self.p(6);
        let mut sel_y = y;
        for (i, it) in m.0.iter().enumerate() {
            let h = self.row_h(it, v);
            if h == 0 {
                continue;
            }
            if matches!(it, Sep) {
                self.c.rect(r.x + self.p(12), y + h / 2, r.w.saturating_sub(self.p(24)), self.line(), LINE);
                y += h;
                continue;
            }
            if i == sel {
                sel_y = y;
            }
            let on = i == sel && v.enabled(it);
            let fg = if on {
                ON_ACC
            } else if matches!(it, Volume) {
                MUTED
            } else if v.enabled(it) {
                TEXT
            } else {
                FAINT
            };
            let (rx, rw) = (r.x + self.p(6), r.w - self.p(12));
            if on {
                self.c.rrect(rx, y, rw, h, self.p(9), ACC);
            }
            let mut tx = rx + self.p(12);
            if v.checked(it) {
                let d = self.p(8);
                self.c.rrect(tx, y + (h - d) / 2, d, d, d / 2, if on { ON_ACC } else { ACC });
                tx += self.p(18);
            }
            let right = rx + rw - self.p(12);
            let face = if on { Face::Semi } else { Face::Regular };
            let mut num = [0u8; 4];
            let key = v.key_text(it);
            let (label, key) = match *it {
                Run(_, Act::Browse(TEXTS), _) if v.pasting => (PASTE_STOP, key.as_str()),
                Run(l, ..) | Todo(l, _) | Sub(l, ..) => (l, key.as_str()),
                Volume => ("음량", percent(v.volume, &mut num)),
                Sep => ("", ""),
            };
            let arrow = if matches!(it, Sub(..)) { self.p(16) } else { 0 };
            let kw = if key.is_empty() { 0 } else { self.width(Face::Regular, key, 12) };
            let max = right.saturating_sub(tx + arrow + if kw > 0 { kw + self.p(20) } else { 0 });
            self.text(face, tx, y, h, label, 14, fg, max);
            if kw > 0 {
                let cx = right.saturating_sub(kw + arrow + self.p(8));
                if !on {
                    self.c.rrect(cx, y + self.p(5), kw + self.p(12), h - self.p(10), self.p(6), CHIP);
                }
                self.text(Face::Regular, cx + self.p(6), y, h, key, 12, if on { ON_ACC } else { MUTED }, kw + self.p(4));
            }
            if arrow > 0 {
                self.text(Face::Bold, right.saturating_sub(self.p(6)), y, h, "›", 16, fg, self.p(12));
            }
            y += h;
        }
        (r, sel_y)
    }

    fn dialog(&mut self, d: Dialog, v: &View) {
        use KeyRow::{Keys, Text as T};
        use Hot::Do as D;
        let system = v.system;
        let (title, rows): (&str, &[(&str, KeyRow)]) = match d {
            Dialog::Usb => return growview::ask(self, v.room),
            Dialog::System | Dialog::Cpu => return,
            Dialog::Keys if system == System::Gs => (
                "키 안내 (Apple IIgs)",
                &[
                    ("메뉴 열기·닫기", Keys(&[Hot::Menu])),
                    ("지금 화면 도움말", T("Win+H")),
                    ("줄 고르기·열기·이전", T("↑ ↓  → Enter  ← Esc")),
                    ("리셋 (Control+Reset)", Keys(&[D(Act::Reset)])),
                    ("전원 다시 켜기", Keys(&[D(Act::PowerCycle)])),
                    ("5.25 넣기", Keys(&[D(Act::Browse(0)), D(Act::Browse(1))])),
                    ("5.25 꺼내기", Keys(&[D(Act::Eject(0)), D(Act::Eject(1))])),
                    ("하드 디스크 넣기", Keys(&[D(Act::Browse(HARDS[0])), D(Act::Browse(HARDS[1]))])),
                    ("제어판", T("Ctrl+왼쪽 Alt+Esc")),
                    ("⌘ (Open Apple)", T("왼쪽 Alt")),
                    ("Option", T("오른쪽 Alt")),
                    ("마우스", T("USB 마우스")),
                    ("빠른 저장·불러오기", Keys(&[D(Act::QuickSave), D(Act::QuickLoad)])),
                    ("상태 새 파일·목록", Keys(&[D(Act::SaveState), D(Act::Browse(STATES))])),
                    ("화면 저장 (PNG)", Keys(&[D(Act::Screenshot)])),
                    ("영상 녹화", Keys(&[D(Act::VidRec)])),
                    ("속도 바꾸기", Keys(&[Hot::SpeedNext])),
                    ("모니터·스캔라인", Keys(&[Hot::MonitorNext, D(Act::Scanlines)])),
                    ("음량·무음", Keys(&[D(Act::VolUp), D(Act::VolDown), D(Act::Mute)])),
                    ("진단 화면·기록", Keys(&[D(Act::StatusScreen), D(Act::SaveDiag)])),
                ],
            ),
            Dialog::Keys => (
                "키 안내",
                &[
                    ("메뉴 열기·닫기", Keys(&[Hot::Menu])),
                    ("지금 화면 도움말", T("Win+H")),
                    ("줄 고르기·열기·이전", T("↑ ↓  → Enter  ← Esc")),
                    ("리셋 (Ctrl+Reset)", Keys(&[D(Act::Reset)])),
                    ("전원 다시 켜기", Keys(&[D(Act::PowerCycle)])),
                    ("디스크 넣기", Keys(&[D(Act::Browse(0)), D(Act::Browse(1))])),
                    ("디스크 꺼내기", Keys(&[D(Act::Eject(0)), D(Act::Eject(1))])),
                    ("하드 디스크 넣기", Keys(&[D(Act::Browse(HARDS[0])), D(Act::Browse(HARDS[1]))])),
                    ("빠른 저장·불러오기", Keys(&[D(Act::QuickSave), D(Act::QuickLoad)])),
                    ("상태 새 파일·목록", Keys(&[D(Act::SaveState), D(Act::Browse(STATES))])),
                    ("화면 저장 (PNG)", Keys(&[D(Act::Screenshot)])),
                    ("영상 녹화", Keys(&[D(Act::VidRec)])),
                    ("속도 바꾸기", Keys(&[Hot::SpeedNext])),
                    ("모니터·스캔라인", Keys(&[Hot::MonitorNext, D(Act::Scanlines)])),
                    ("진단 화면·기록", Keys(&[D(Act::StatusScreen), D(Act::SaveDiag)])),
                    ("음량·무음", Keys(&[D(Act::VolUp), D(Act::VolDown), D(Act::Mute)])),
                    ("Open · Solid Apple", T("왼쪽 · 오른쪽 Alt")),
                    ("대문자 고정 (//e)", T("Caps Lock")),
                ],
            ),
            Dialog::About => (
                "X86AppleII 정보",
                &[("버전", T(concat!("R", env!("CARGO_PKG_VERSION"), " (Rust + 어셈)"))), ("기종", T(machines::info(system).name)), ("만든이", T("KimTaeWoo")), ("도와준이", T("Lee.J.H")), ("글꼴", T("Inter · Noto Sans KR (OFL 1.1)"))],
            ),
        };
        let (w, rh) = (self.p(460), self.p(30));
        let h = self.p(56) + rows.len() * rh + self.p(44);
        let r = Rect { x: self.c.w.saturating_sub(w) / 2, y: self.c.h.saturating_sub(h) / 2, w, h };
        self.card(r, 16, PANEL);
        self.text(Face::Bold, r.x + self.p(22), r.y + self.p(12), self.p(30), title, 17, ACC, w - self.p(44));
        self.c.rect(r.x + self.p(16), r.y + self.p(48), w - self.p(32), self.line(), LINE);
        let mut y = r.y + self.p(56);
        for (a, b) in rows {
            self.text(Face::Regular, r.x + self.p(22), y, rh, a, 14, MUTED, self.p(150));
            let mut keys = Buf::<128>::default();
            let b = match *b {
                T(s) => s,
                Keys(list) => {
                    for (i, &h) in list.iter().enumerate() {
                        let k = v.hotkeys.text_of(h);
                        let _ = write!(keys, "{}{}", if i > 0 { " · " } else { "" }, if k.as_str().is_empty() { "-" } else { k.as_str() });
                    }
                    keys.as_str()
                }
            };
            self.text(Face::Regular, r.x + self.p(180), y, rh, b, 14, TEXT, w - self.p(196));
            y += rh;
        }
        self.text(Face::Regular, r.x + self.p(22), y + self.p(8), self.p(24), "Esc 닫기", 12, FAINT, w);
    }
}

impl Draw<'_, '_, '_> {
    /// 시스템 창: 속도·부팅·상태 저장 (↑↓ 고르기, ←→·Enter 바꾸기)
    fn system(&mut self, sel: usize, v: &View) {
        let rows = sys_rows(v.system);
        let (w, rh) = (self.p(500), self.p(34));
        let h = self.p(56) + rows.len() * rh + self.p(64);
        let r = Rect { x: self.c.w.saturating_sub(w) / 2, y: self.c.h.saturating_sub(h) / 2, w, h };
        self.card(r, 16, PANEL);
        self.text(Face::Bold, r.x + self.p(22), r.y + self.p(12), self.p(30), "시스템", 17, ACC, w - self.p(44));
        self.c.rect(r.x + self.p(16), r.y + self.p(48), w - self.p(32), self.line(), LINE);
        let mut y = r.y + self.p(56);
        for (i, row) in rows.iter().enumerate() {
            let on = i == sel.min(rows.len() - 1);
            if on {
                self.card(Rect { x: r.x + self.p(12), y, w: w - self.p(24), h: rh - self.p(4) }, 8, CHIP);
            }
            let h = rh - self.p(4);
            self.text(Face::Regular, r.x + self.p(22), y, h, row.label(), 14, TEXT, self.p(280));
            let value = row.value(v);
            self.text(Face::Bold, r.x + self.p(330), y, h, value, 14, if value == "끔" { FAINT } else { ACC }, w - self.p(346));
            y += rh;
        }
        let note = if rows[sel.min(rows.len() - 1)] == SysRow::Keep { "켜면 끄거나 다시 시작할 때의 상태로 켜집니다 (기종마다)" } else { "" };
        self.text(Face::Regular, r.x + self.p(22), y + self.p(4), self.p(24), note, 12, MUTED, w - self.p(44));
        self.text(Face::Regular, r.x + self.p(22), y + self.p(30), self.p(24), "↑↓ 고르기 · ←→ Enter 바꾸기 · Esc 닫기", 12, FAINT, w - self.p(44));
    }

    fn picker(&mut self, drive: u8, sel: usize, files: &[Name]) {
        let (w, rh) = (self.p(620), self.p(30));
        let h = self.p(56) + PICK_ROWS * rh + self.p(44);
        let r = Rect { x: self.c.w.saturating_sub(w) / 2, y: self.c.h.saturating_sub(h) / 2, w, h };
        self.card(r, 16, PANEL);
        let (title, none, enter) = match drive {
            0 => ("드라이브 1에 넣을 디스크", "USB 의 Storage Device\\DISK 폴더에 디스크 이미지가 없습니다", "Enter 넣기 · ← → 쪽 넘기기 · Esc 닫기"),
            1 => ("드라이브 2에 넣을 디스크", "USB 의 Storage Device\\DISK 폴더에 디스크 이미지가 없습니다", "Enter 넣기 · ← → 쪽 넘기기 · Esc 닫기"),
            d if d == DRIVE_CODES[2] || d == DRIVE_CODES[3] => (if d == DRIVE_CODES[2] { "드라이브 3에 넣을 디스크" } else { "드라이브 4에 넣을 디스크" }, "USB 의 Storage Device\\DISK 폴더에 디스크 이미지가 없습니다", "Enter 넣기 · ← → 쪽 넘기기 · Esc 닫기"),
            d if HARDS.contains(&d) => (if d == HARDS[0] { "하드 디스크 1에 넣을 이미지" } else { "하드 디스크 2에 넣을 이미지" }, "USB 의 Storage Device\\HARDDISK 폴더에 .HDV .PO .2MG 파일이 없습니다", "Enter 넣기 · ← → 쪽 넘기기 · Esc 닫기"),
            TAPES => ("넣을 테이프", "USB 의 Storage Device\\CAS 폴더에 .WAV 파일이 없습니다", "Enter 넣기 · ← → 쪽 넘기기 · Esc 돌아가기"),
            d if DISKS_35.contains(&d) => ("3.5 드라이브에 넣을 디스크", "USB 의 Storage Device\\DISK 폴더에 800 KB 디스크(.PO .2MG .DSK)가 없습니다", "Enter 넣기 · ← → 쪽 넘기기 · Esc 닫기"),
            MYSETS => ("내 구성 불러오기", "저장한 내 구성이 없습니다 (기종 메뉴의 내 구성 저장)", "Enter 불러오고 부팅 · ← → 쪽 넘기기 · Esc 돌아가기"),
            ROMS => ("이 기종에 쓸 ROM", "USB 의 SystemROMS 기종 폴더에 맞는 ROM 이 없습니다", "Enter 고르고 전원 다시 켜기 · Esc 돌아가기"),
            TEXTS => ("붙여넣을 글", "USB 의 TEXT 폴더에 .TXT .BAS 파일이 없습니다", "Enter 붙여넣기 · ← → 쪽 넘기기 · Esc 닫기"),
            _ => ("불러올 상태", "저장한 상태가 없습니다", "Enter 불러오기 · ← → 쪽 넘기기 · Esc 닫기"),
        };
        self.text(Face::Bold, r.x + self.p(22), r.y + self.p(12), self.p(30), title, 17, ACC, w - self.p(44));
        self.c.rect(r.x + self.p(16), r.y + self.p(48), w - self.p(32), self.line(), LINE);
        let mut y = r.y + self.p(56);
        if files.is_empty() {
            self.text(Face::Regular, r.x + self.p(22), y, rh, none, 14, MUTED, w - self.p(44));
        }
        let top = sel / PICK_ROWS * PICK_ROWS;
        for (i, name) in files.iter().enumerate().skip(top).take(PICK_ROWS) {
            let on = i == sel;
            if on {
                self.c.rrect(r.x + self.p(10), y, w - self.p(20), rh, self.p(9), ACC);
            }
            let face = if on { Face::Semi } else { Face::Regular };
            self.text(face, r.x + self.p(22), y, rh, name.as_str(), 14, if on { ON_ACC } else { TEXT }, w - self.p(44));
            y += rh;
        }
        let foot = r.y + h - self.p(34);
        self.text(Face::Regular, r.x + self.p(22), foot, self.p(24), enter, 12, FAINT, w - self.p(44));
    }
}

impl Draw<'_, '_, '_> {
    fn set_name(&mut self, s: &SetName) {
        let (w, rh) = (self.p(620), self.p(34));
        let h = self.p(56) + rh + self.p(116);
        let r = Rect { x: self.c.w.saturating_sub(w) / 2, y: self.c.h.saturating_sub(h) / 2, w, h };
        self.card(r, 16, PANEL);
        self.text(Face::Bold, r.x + self.p(22), r.y + self.p(12), self.p(30), "내 구성 저장 (Storage Device\\MYSET 폴더)", 17, ACC, w - self.p(44));
        self.c.rect(r.x + self.p(16), r.y + self.p(48), w - self.p(32), self.line(), LINE);
        let y = r.y + self.p(56);
        self.c.rrect(r.x + self.p(10), y, w - self.p(20), rh, self.p(9), ACC);
        self.text(Face::Semi, r.x + self.p(22), y, rh, "이름", 14, ON_ACC, self.p(110));
        let vx = r.x + self.p(140);
        let vw = self.text(Face::Semi, vx, y, rh, s.name(), 14, ON_ACC, w - self.p(180));
        self.c.rect(vx + vw + self.p(2), y + self.p(8), self.p(2), rh - self.p(16), ON_ACC);
        let y = y + rh + self.p(8);
        self.text(Face::Regular, r.x + self.p(22), y, self.p(24), "기종 · 슬롯 카드 · 넣은 디스크와 하드 · ROM 을 담습니다. 같은 이름은 덮어씁니다.", 13, MUTED, w - self.p(44));
        self.text(Face::Semi, r.x + self.p(22), y + self.p(26), self.p(24), s.note, 13, LED, w - self.p(44));
        self.text(Face::Regular, r.x + self.p(22), r.y + h - self.p(34), self.p(24), "이름은 그냥 치기 · Backspace 지우기 · Enter 저장 · Esc 닫기", 12, FAINT, w - self.p(44));
    }

    fn new_disk(&mut self, nd: &NewDisk) {
        let (w, rh) = (self.p(620), self.p(34));
        let h = self.p(56) + 3 * rh + self.p(84);
        let r = Rect { x: self.c.w.saturating_sub(w) / 2, y: self.c.h.saturating_sub(h) / 2, w, h };
        self.card(r, 16, PANEL);
        self.text(Face::Bold, r.x + self.p(22), r.y + self.p(12), self.p(30), "새 디스크 만들기 (140 KB, Storage Device\\DISK 폴더)", 17, ACC, w - self.p(44));
        self.c.rect(r.x + self.p(16), r.y + self.p(48), w - self.p(32), self.line(), LINE);
        let kind = match nd.kind {
            Kind::Dos => "DOS 3.3 데이터 디스크 (.dsk)",
            Kind::Prodos => "ProDOS 빈 볼륨 (.po)",
            Kind::Blank => "포맷 안 된 빈 디스크 (.dsk)",
        };
        let after = ["넣지 않음", "드라이브 1에 넣기", "드라이브 2에 넣기", "드라이브 3에 넣기", "드라이브 4에 넣기"][usize::from(nd.after.min(4))];
        let mut y = r.y + self.p(56);
        for (i, (label, value)) in [("형식", kind), ("이름", nd.name()), ("만든 뒤", after)].into_iter().enumerate() {
            let on = i == usize::from(nd.field);
            if on {
                self.c.rrect(r.x + self.p(10), y, w - self.p(20), rh, self.p(9), ACC);
            }
            let (face, fg) = if on { (Face::Semi, ON_ACC) } else { (Face::Regular, TEXT) };
            self.text(face, r.x + self.p(22), y, rh, label, 14, fg, self.p(110));
            let vx = r.x + self.p(140);
            let vw = self.text(face, vx, y, rh, value, 14, fg, w - self.p(220));
            if i == 1 {
                if on {
                    self.c.rect(vx + vw + self.p(2), y + self.p(8), self.p(2), rh - self.p(16), ON_ACC);
                }
                self.text(face, vx + vw + self.p(10), y, rh, nd.kind.ext(), 14, fg, self.p(50));
            }
            y += rh;
        }
        self.text(Face::Semi, r.x + self.p(22), y + self.p(6), self.p(24), nd.note, 13, LED, w - self.p(44));
        let foot = r.y + h - self.p(34);
        self.text(Face::Regular, r.x + self.p(22), foot, self.p(24), "↑↓ 칸 · ← → 바꾸기 · 이름은 그냥 치기 · Enter 만들기 · Esc 닫기", 12, FAINT, w - self.p(44));
    }
}

/// 화면 아래 알림 한 줄
pub fn toast(c: &mut Canvas<'_>, f: &Fonts<'_>, msg: &str) {
    let k = Scale::of(c.w, c.h);
    let mut d = Draw { c, f, k };
    let tw = d.width(Face::Semi, msg, 15);
    let (w, h) = (tw + d.p(40), d.p(40));
    let r = Rect { x: d.c.w.saturating_sub(w) / 2, y: d.c.h.saturating_sub(h + d.p(20)), w, h };
    d.card(r, 12, CHIP);
    d.text(Face::Semi, r.x + d.p(20), r.y, h, msg, 15, TEXT, tw + d.p(2));
}

/// 키 안내의 오른쪽 글: 정해진 글, 또는 지금 단축키들
#[derive(Clone, Copy)]
enum KeyRow {
    Text(&'static str),
    Keys(&'static [Hot]),
}

/// "70%"
fn percent(v: u8, out: &mut [u8; 4]) -> &str {
    let v = v.min(100);
    let mut n = 0;
    for (d, show) in [(v / 100, v >= 100), (v / 10 % 10, v >= 10), (v % 10, true)] {
        if show {
            out[n] = b'0' + d;
            n += 1;
        }
    }
    out[n] = b'%';
    core::str::from_utf8(&out[..=n]).unwrap_or("")
}

/// 메뉴를 지금 화면 위에 그린다 (닫혀 있으면 아무것도 안 함)
pub fn draw(c: &mut Canvas<'_>, f: &Fonts<'_>, s: &State, v: &View) {
    if !s.open || s.overlay {
        return;
    }
    let k = Scale::of(c.w, c.h);
    if let Some((drive, sel)) = s.picker {
        Draw { c, f, k }.picker(drive, sel, v.files);
        return;
    }
    if let Some(n) = &s.set_name {
        Draw { c, f, k }.set_name(n);
        return;
    }
    if let Some(nd) = &s.new_disk {
        Draw { c, f, k }.new_disk(nd);
        return;
    }
    if let Some(e) = &s.key_edit {
        e.draw(&mut Draw { c, f, k }, &v.hotkeys);
        return;
    }
    if let Some(w) = &s.slot_win {
        Draw { c, f, k }.slot_window(w, v);
        return;
    }
    let mut d = Draw { c, f, k };
    let rail = d.rail(s, v);
    d.badge(v.system);
    if s.dropped {
        let mut at = (rail.x + rail.w + d.p(10), rail.y + d.p(66) + s.bar * d.p(40));
        for l in 0..=s.depth {
            let (r, sel_y) = d.panel(s.menu(v.system, l), at, s.sel[l], v);
            at = (r.x + r.w + d.p(8), sel_y.saturating_sub(d.p(6)));
        }
    }
    match s.dialog {
        Some(Dialog::System) => d.system(s.sys_row, v),
        Some(Dialog::Cpu) => {}
        Some(dl) => d.dialog(dl, v),
        None => {}
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const UP: u8 = 0x0B;
    const DOWN: u8 = 0x0A;
    const LEFT: u8 = 0x08;
    const RIGHT: u8 = 0x15;
    const ENTER: u8 = b'\r';
    const ESC: u8 = 0x1B;

    fn view() -> View<'static> {
        View { can_save: true, volume: 70, level: 3, speed: 1, ..View::default() }
    }

    fn keys(s: &mut State, list: &[u8]) -> Option<Act> {
        let v = view();
        list.iter().fold(None, |_, &a| s.key(Key::Ascii(a), &v))
    }

    fn opened() -> State {
        let mut s = State::new();
        s.key(Key::Fn(keys::F10), &view());
        s
    }

    #[test]
    fn closed_menu_takes_nothing() {
        let mut s = State::new();
        assert_eq!(keys(&mut s, &[DOWN, ENTER]), None);
        assert!(!s.open);
        s.key(Key::Fn(keys::F10), &view());
        assert!(s.open && s.dropped);
        s.key(Key::Fn(keys::F10), &view());
        assert!(!s.open);
    }

    /// 마스터님이 정한 칸과 줄 (2026-12-27)
    #[test]
    fn layout_is_as_ordered() {
        fn names(m: &Menu) -> Vec<&'static str> {
            m.0.iter().filter_map(|i| match *i { Run(l, ..) | Todo(l, _) | Sub(l, ..) => Some(l), _ => None }).collect()
        }
        assert_eq!(BAR.map(|b| b.0), ["파일", "기종", "부팅", "설정", "도움말"]);
        assert_eq!(names(&FILE), ["디스크", "디스크 3·4", "3.5 디스크", "새 디스크 만들기… (.DSK .PO)", "하드 디스크", "새 하드 만들기… (10 MB)", "테이프", "디스크 1↔2 맞바꾸기", "화면 글자 저장 (TXT)", "화면 저장 (PNG)", "영상 녹화 (시작·멈춤)", PASTE]);
        assert_eq!(names(&MODEL), ["기종 고르기", "슬롯 구성…", "ROM 고르기…", "내 구성 저장…", "내 구성 불러오기…", "PC 다시 시작", "PC 끄기"]);
        assert_eq!(names(&BOOT), ["멈춤 / 계속", "리셋 (Ctrl+Reset)", "콜드 부팅 (전원 다시 켜기)", "빠른 저장", "빠른 불러오기", "상태를 새 파일로 저장", "상태 목록…"]);
        assert_eq!(names(&CONFIG), ["시스템…", "화면", "사운드", "입력 장치", "네트워크", "단축키 변경…"]);
        assert_eq!(names(&HELP), ["X86AppleII 정보", "키 안내", "CPU 상태 보기", "디버거 (6502)", "USB 전체 용량"]);
        assert_eq!(GS_BAR.map(|b| b.0), BAR.map(|b| b.0));
    }

    /// 3.5 드라이브 줄은 //c+ (와 IIgs) 에서만 보이고, 하드는 SmartPort 가 없는 //c 에서만 흐리다
    #[test]
    fn disk35_only_on_iic_plus() {
        let files = [Name::new("a.po").unwrap()];
        for (system, want) in [(System::CPlus, Some(Act::Browse(DISKS_35[0]))), (System::Enhanced, Some(Act::MakeDisk))] {
            let v = View { system, files: &files, ..view() };
            let mut s = opened();
            // 둘째 줄: //c+ 는 3.5 디스크 → 넣기, 다른 기종은 새 디스크 만들기 창
            let act = [DOWN, ENTER, ENTER].iter().fold(None, |_, &a| s.key(Key::Ascii(a), &v));
            assert_eq!(act, want);
        }
        for no_hard in [false, true] {
            let v = View { system: System::C, no_hard, ..view() };
            let mut s = opened();
            // 셋째 줄 = 하드 디스크: 누르면 바로 창
            let act = [DOWN, DOWN, ENTER].iter().fold(None, |_, &a| s.key(Key::Ascii(a), &v));
            assert_eq!(act == Some(Act::Browse(HARDS[0])), !no_hard);
        }
    }

    /// CPU 상태 보기도 다른 창처럼 메뉴 위에 뜨고 Esc 로 메뉴에 돌아온다
    #[test]
    fn cpu_view_is_a_menu_window() {
        let mut s = opened();
        assert_eq!(keys(&mut s, &[ESC, UP, ENTER, DOWN, DOWN, ENTER]), None);
        assert!(s.showing_cpu());
        keys(&mut s, &[ESC]);
        assert!(s.open && s.dropped && !s.showing_cpu());
    }

    /// 시스템 창: 줄을 고르고 ←→·Enter 로 바꾼다. 창은 열린 채
    #[test]
    fn system_window() {
        let v = View { speed: 1, ..view() };
        let mut s = opened();
        s.run(Act::System);
        assert_eq!(s.dialog, Some(Dialog::System));
        assert_eq!(s.key(Key::Ascii(RIGHT), &v), Some(Act::Speed(2)));
        assert_eq!(s.key(Key::Ascii(LEFT), &v), Some(Act::Speed(0)));
        assert_eq!(s.key(Key::Ascii(UP), &v), None);
        assert_eq!(s.key(Key::Ascii(ENTER), &v), Some(Act::KeepState));
        assert_eq!(s.dialog, Some(Dialog::System));
        s.key(Key::Ascii(ESC), &v);
        assert_eq!(s.dialog, None);
        assert!(s.open);
        assert_eq!(sys_rows(System::Gs).len(), sys_rows(System::Enhanced).len() + 2);
    }

    /// 모든 하위 메뉴가 [`DEPTH`] 안에 있어 열린다
    #[test]
    fn every_menu_can_open() {
        fn deep(m: &Menu) -> usize {
            1 + m.0.iter().map(|i| if let Sub(_, s, _) = i { deep(s) } else { 0 }).max().unwrap_or(0)
        }
        for (name, m) in BAR.iter().chain(&GS_BAR) {
            assert!(deep(m) <= DEPTH, "{name}");
        }
    }

    #[test]
    fn power_off_is_last_in_model_menu() {
        let mut s = opened();
        // 첫 줄에서 위로 = 맨 끝
        assert_eq!(keys(&mut s, &[ESC, DOWN, ENTER, UP, ENTER]), Some(Act::PowerOff));
        assert!(!s.open);
    }

    #[test]
    fn rail_and_sub_menu() {
        let mut s = opened();
        // Esc → 레일, 설정 → 사운드 → 음량 → 크게 (세 단계)
        keys(&mut s, &[ESC, DOWN, DOWN, DOWN, RIGHT]);
        assert_eq!((s.bar, s.dropped, s.depth), (3, true, 0));
        keys(&mut s, &[DOWN, DOWN, ENTER, ENTER]);
        assert_eq!(s.depth, 2);
        assert_eq!(keys(&mut s, &[ENTER]), Some(Act::VolUp));
        assert!(s.open, "음량을 바꿔도 메뉴는 그대로");
        keys(&mut s, &[LEFT, LEFT]);
        assert_eq!(s.depth, 0);
        keys(&mut s, &[ESC, ESC]);
        assert!(!s.open);
    }

    #[test]
    fn disabled_rows_never_run() {
        // 하드를 못 쓰면 그 줄은 몇 번을 내려가 눌러도 나오지 않는다
        let v = View { system: System::C, no_hard: true, ..view() };
        for n in 0..12 {
            let mut s = opened();
            for _ in 0..n {
                s.key(Key::Ascii(DOWN), &v);
            }
            assert_ne!(s.key(Key::Ascii(ENTER), &v), Some(Act::Browse(HARDS[0])));
        }
    }

    /// 메뉴에서 연 창은 닫으면 그 메뉴 자리로
    #[test]
    fn popup_returns_to_menu() {
        let mut s = opened();
        let at = (s.dropped, s.depth, s.sel[0]);
        assert_eq!(keys(&mut s, &[ENTER]), Some(Act::Browse(0)));
        assert!(s.going_back() && !s.open);
        s.resume();
        assert_eq!((s.dropped, s.depth, s.sel[0]), at);
        assert!(s.open && !s.going_back());
    }

    #[test]
    fn boot_menu_resets() {
        let mut s = opened();
        keys(&mut s, &[ESC, DOWN, DOWN, ENTER]);
        assert_eq!(keys(&mut s, &[DOWN, ENTER]), Some(Act::Reset));
        assert!(!s.open);
    }

    /// 테이프 줄은 카세트 단자가 있는 기종에서만 켜진다
    #[test]
    fn tape_row_needs_a_cassette_port() {
        for (system, want) in [(System::Plus, true), (System::E, true), (System::Enhanced, true), (System::C, false), (System::CPlus, false)] {
            let v = View { system, ..view() };
            let row = FILE.0.iter().find(|i| matches!(i, Run(_, Act::Tape, _))).unwrap();
            assert_eq!(v.enabled(row), want, "{system:?}");
        }
        assert!(gs_lacks(Act::Tape));
    }

    /// 붙여넣는 동안에는 같은 줄이 멈춤이 된다
    #[test]
    fn paste_row_stops_while_pasting() {
        for (pasting, want) in [(false, Act::Browse(TEXTS)), (true, Act::PasteStop)] {
            let v = View { pasting, ..view() };
            let mut s = opened();
            s.key(Key::Ascii(UP), &v);
            assert_eq!(s.key(Key::Ascii(ENTER), &v), Some(want));
        }
    }

    #[test]
    fn picker_picks_and_closes() {
        let files = [Name::new("a.dsk").unwrap(), Name::new("b.dsk").unwrap(), Name::new("c.po").unwrap()];
        let v = View { files: &files, ..view() };
        let mut s = State::new();
        s.browse(1, 0);
        assert_eq!(s.key(Key::Ascii(b'C'), &v), None);
        assert_eq!(s.picker, Some((1, 2)));
        assert_eq!(s.key(Key::Ascii(DOWN), &v), None);
        assert_eq!(s.picker, Some((1, 0)));
        assert_eq!(s.key(Key::Ascii(ENTER), &v), Some(Act::Pick(1, 0)));
        assert!(!s.open && s.picker.is_none());
        s.browse(0, 0);
        s.key(Key::Fn(keys::F3), &v);
        assert!(!s.open);
    }

    #[test]
    fn state_list() {
        let mut s = State::new();
        let files = [Name::new("QUICK.STA").unwrap()];
        let v = View { files: &files, ..view() };
        s.browse(STATES, 0);
        assert_eq!(s.key(Key::Ascii(ENTER), &v), Some(Act::Pick(STATES, 0)));
        s.browse(STATES, 0);
        s.key(Key::Fn(keys::F7), &v);
        assert!(!s.open);
    }

    #[test]
    fn overlay_takes_menu_place() {
        let mut s = opened();
        s.lend();
        assert_eq!(keys(&mut s, &[ESC, ENTER]), None);
        assert!(s.open && s.overlay);
        s.done();
        assert!(!s.open && !s.overlay);
    }

    #[test]
    fn set_name_dialog() {
        let s = SetName::from_disk(Some("0:\\DISKS\\Lode Runner (1983).dsk"));
        assert_eq!(s.name(), "Lode Runner (1983)");
        let mut s = SetName::from_disk(None);
        assert_eq!(s.name(), "MYSET");
        assert_eq!(s.key(b'2'), None);
        assert_eq!(s.key(b'\r'), Some(true));
        assert_eq!(s.name(), "MYSET2");
        assert_eq!(s.key(0x1B), Some(false));
    }

    #[test]
    fn new_disk_dialog() {
        let mut s = opened();
        // 파일 → 새 디스크 만들기
        keys(&mut s, &[DOWN, ENTER]);
        let nd = s.new_disk.expect("창");
        assert_eq!((nd.after, nd.name()), (1, "NEWDISK"));
        // 형식 → ProDOS, 이름 고치기, 넣지 않음
        keys(&mut s, &[RIGHT, DOWN, LEFT, LEFT, b'X', b' ', DOWN, LEFT]);
        let nd = s.new_disk.unwrap();
        assert_eq!((nd.kind, nd.name(), nd.after), (Kind::Prodos, "NEWDIX", 0));
        assert_eq!(keys(&mut s, &[ENTER]), Some(Act::MakeDisk));
        assert!(s.new_disk.is_some(), "만들기가 끝날 때까지 열려 있음");
        keys(&mut s, &[ESC]);
        assert!(!s.open && s.new_disk.is_none());
    }

    #[test]
    fn help_dialog() {
        let mut s = opened();
        keys(&mut s, &[ESC, UP, ENTER, DOWN, ENTER]);
        assert_eq!(s.dialog, Some(Dialog::Keys));
        keys(&mut s, &[DOWN, ESC]);
        assert_eq!(s.dialog, None);
        assert!(s.open);
    }

    #[test]
    fn iigs_menu_shows_only_what_works() {
        fn walk(m: &Menu) {
            for it in m.0 {
                match it {
                    Run(label, act, _) => assert!(!gs_lacks(*act), "{label}"),
                    Sub(_, s, _) => walk(s),
                    Todo(label, _) => panic!("흐린 줄: {label}"),
                    Volume | Sep => {}
                }
            }
        }
        GS_BAR.iter().for_each(|(_, m)| walk(m));
        // 첫 줄 = 5.25 디스크 창
        let v = View { system: System::Gs, ..view() };
        let mut s = State::new();
        s.key(Key::Fn(keys::F10), &v);
        assert_eq!(s.key(Key::Ascii(ENTER), &v), Some(Act::Browse(0)));
        // 파일의 끝 줄은 붙여넣기, 그 위는 화면 저장 (다른 기종과 같은 자리)
        for (ups, want) in [(1, Act::Browse(TEXTS)), (2, Act::VidRec), (3, Act::Screenshot)] {
            let mut s = State::new();
            s.key(Key::Fn(keys::F10), &v);
            (0..ups).for_each(|_| assert_eq!(s.key(Key::Ascii(UP), &v), None));
            assert_eq!(s.key(Key::Ascii(ENTER), &v), Some(want));
        }
    }

    #[test]
    fn percent_text() {
        for (v, s) in [(0, "0%"), (7, "7%"), (70, "70%"), (100, "100%")] {
            assert_eq!(percent(v, &mut [0; 4]), s);
        }
    }

    /// 여러 화면 크기에서 그려도 넘치지 않는다. `A2_MENU_PPM=폴더` 를 주면 그림으로 남긴다.
    #[test]
    fn draws_at_all_sizes() {
        let mut store = vec![0u8; crate::uifont::need()];
        let f = Fonts::unpack(&mut store).expect("글꼴");
        for (w, h) in [(640usize, 480usize), (1024, 768), (1280, 800), (1920, 1080)] {
            let mut px = vec![0x00_20_40u32; w * h];
            let mut c = Canvas { px: &mut px, w, h };
            let mut s = opened();
            keys(&mut s, &[ESC, DOWN, DOWN, DOWN, ENTER, ENTER, ENTER]);
            draw(&mut c, &f, &s, &view());
            assert!(px.contains(&ACC), "{w}x{h}");
            keep_ppm("menu", w, h, &px);
            // 단축키 창, 키 안내, USB 용량 창
            for (n, room) in [("keys", Room::Unknown), ("help", Room::Unknown), ("usb", Room::Can { now: 256 << 20, after: 14 << 30, disk: 15 << 30 }), ("usbfull", Room::Full(15 << 30))] {
                let mut s = opened();
                match n {
                    "keys" => s.key_edit = Some(KeyEdit::new()),
                    "help" => s.dialog = Some(Dialog::Keys),
                    _ => s.dialog = Some(Dialog::Usb),
                }
                let mut px = vec![0x00_20_40u32; w * h];
                draw(&mut Canvas { px: &mut px, w, h }, &f, &s, &View { room, ..view() });
                assert!(px.contains(&ACC));
                keep_ppm(n, w, h, &px);
            }
        }
    }

    /// `A2_MENU_PPM=폴더` 를 주면 그린 것을 그림으로 남긴다
    pub(crate) fn keep_ppm(name: &str, w: usize, h: usize, px: &[u32]) {
        if let Ok(dir) = std::env::var("A2_MENU_PPM") {
            let mut out = format!("P6 {w} {h} 255\n").into_bytes();
            out.extend(px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
            std::fs::write(format!("{dir}/{name}_{w}x{h}.ppm"), out).unwrap();
        }
    }

    /// 메뉴에 적힌 키 글은 모두 단축키 표의 처음 값이다 (Caps Lock 은 바꿀 수 없는 키). 바꾸면 글도 바뀐다
    #[test]
    fn menu_shows_current_hotkeys() {
        fn walk(m: &Menu, v: &View) {
            for it in m.0 {
                let (Run(label, _, k) | Todo(label, k) | Sub(label, _, k)) = *it else { continue };
                assert_eq!(v.key_text(it).as_str(), k, "{label}");
                if let Sub(_, s, _) = it {
                    walk(s, v);
                }
            }
        }
        let mut v = view();
        BAR.iter().chain(&GS_BAR).for_each(|(_, m)| walk(m, &v));
        // 드라이브 1 넣기 = Ctrl+D, 속도 = 없음
        v.hotkeys.set(5, crate::hotkeys::Combo { code: 0x20, mods: crate::hotkeys::CTRL }).unwrap();
        v.hotkeys.clear(4).unwrap();
        assert_eq!(v.key_text(&FILE.0[0]).as_str(), "Ctrl+D");
    }

    /// 넓힐 수 있을 때 Y 를 눌러야만 넓히기가 나간다
    #[test]
    fn grow_needs_yes() {
        let can = Room::Can { now: 1, after: 2, disk: 3 };
        for (room, key, want) in [(can, b'y', Some(Act::GrowUsb)), (can, ENTER, None), (can, ESC, None), (Room::Full(1), b'Y', None), (Room::Cannot(""), b'Y', None), (Room::Unknown, b'Y', None)] {
            let v = View { room, ..view() };
            let mut s = opened();
            for a in [ESC, UP, ENTER, UP, ENTER] {
                assert_eq!(s.key(Key::Ascii(a), &v), None);
            }
            assert_eq!(s.dialog, Some(Dialog::Usb));
            assert_eq!(s.key(Key::Ascii(key), &v), want);
        }
    }

    #[test]
    fn input_rows() {
        let v = View { system: System::C, usb_mouse: true, ..view() };
        assert!(v.enabled(&MOUSE.0[6]) && v.enabled(&JOY.0[3]));
        assert!(!v.enabled(&MOUSE.0[2]), "터치패드는 아직 이어지지 않음");
        // 마우스를 끄거나 마우스가 없는 기종이면 흐림
        assert!(!View { usb_mouse: false, ..v }.enabled(&JOY.0[3]));
        assert!(!View { system: System::E, ..v }.enabled(&MOUSE.0[6]));
        assert!(!View { can_save: false, ..v }.enabled(&JOY.0[2]) && View { can_save: false, ..v }.enabled(&JOY.0[1]));
    }
}
