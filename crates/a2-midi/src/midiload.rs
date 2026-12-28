// made in Kim.T.W. 수정일 : 2026-12-27
//! 소프트웨어 MIDI 음원(MT-32/CM-32L·SC-55 롬, SoundFont)을 읽어 켜는 일을 **여러 프레임에 나눠** 하는 진행자.
//!
//! 예전에는 실행 중에 롬을 새로 읽으면(MIDI 탭에서 기계를 꽂을 때 등) USB 에서 읽고 SC-55 롬 부팅·GS 리셋을 돌리는 몇 초 동안 에뮬레이션과 소리가 멈췄다.
//! 이제는 프레임마다 [`MidiLoad::step`] 을 시간 한도(`more`) 안에서만 불러, 64 KiB 조각 읽기·롬 부팅 한 덩이씩 진행한다 — 읽는 동안 그 MIDI 기계는
//! 소리 없이 대기하고(`Msx` 의 `midi_wait`), 끝나면 껍데기가 결과를 꽂는다. 시작 때 읽는 길도 같은 진행자를 끝까지 돌려([`MidiLoad::run_all`]) 쓴다.
//! 읽기 도중에 다시 시작·취소해도 이미 잡은 메모리(롬 엔진·SoundFont 자리)는 버리지 않고 다음 일이 이어 쓴다.
//!
//! 이 모듈은 메모리 확보(`Alloc`)와 파일 읽기(`Src`)를 껍데기에서 받으므로 호스트에서 시험된다.
use core::fmt::Arguments;
use crate::cm32p::board::{Cm32p, PROGRAM_SIZE};
use crate::cm32p::wave::{SPACE_SIZE, WAVE_SIZE, clear_space, descramble_bank};
use crate::msx::Sc55Boot;
use crate::la::board::Model as LaModel;
use crate::la::unit::LaUnit;
use crate::mt32::Synth;
use crate::sc55::romid::{RomId, rom_id};
use crate::gs::GsSynth;
use crate::jv1080::board::{WAVE_CHIP_SIZE as JV_CHIP, boot_samples as jv_boot_samples, descramble_wave_block};
use crate::jv1080::synth::Jv1080Synth;
use crate::mv30::board::{BOOT_SIZE as MV_BOOT, DISK_SIZE as MV_DISK, WAVE_SIZE as MV_WAVE, WAVE_SPACE as MV_SPACE, descramble_wave as mv_descramble};
use crate::mv30::synth::Mv30Synth;
use crate::xv3080::board::{CPU_ROM_SIZE as XV_CPU, PROGRAM_ROM_SIZE as XV_PROGRAM, WAVE_SIZE as XV_WAVE, boot_samples as xv_boot_samples};
use crate::xv3080::synth::Xv3080Synth;
use crate::sc55::{SC55_FILES, SC55_NFILE, Sc55, Sc55Model};
use crate::sc88::descramble::{BLOCK, descramble_block};
use crate::sc88::synth::{Sc88ProSynth, Sc88Synth};
use crate::sc8820::synth::Sc8820Synth;
use crate::sc8850::synth::Sc8850Synth;
use crate::sha256::Sha256;

/// 롬 읽기용 임시 자리 (SC-55 waverom1 2 MiB 가 가장 큼)
pub const MIDI_SCRATCH: usize = 2 << 20;
/// SC-88 파일: 펌웨어 하나(512 KiB) + 웨이브 롬 칩 넷(각 2 MiB, `\MidiSound\SC88\`)
pub const SC88_FILES: [&str; 5] = ["ControlROMSC88.bin", "PCM_IC_325.bin", "PCM_IC_326.bin", "PCM_IC_327.bin", "PCM_IC_328.bin"];
/// SC-88 펌웨어가 없을 때 대신 쓰는 SC-88VL 펌웨어 (웨이브 롬은 같음)
pub const SC88_VL_FILE: &str = "ControlROMSC88VL.bin";
/// SC-88 롬 칸마다 받아들이는 다른 이름 (마스터님 롬 모음 `sc88\\` 의 표준 이름). 칸 0 = 펌웨어, 1~4 = 웨이브 칩
pub const SC88_ALIAS: [&[&str]; 5] = [
    &["ControlROMSC88.bin", "sc88_control_1.01.bin", "sc88_control.bin"],
    &["PCM_IC_325.bin", "sc88_wave0.bin"],
    &["PCM_IC_326.bin", "sc88_wave1.bin"],
    &["PCM_IC_327.bin", "sc88_wave2.bin"],
    &["PCM_IC_328.bin", "sc88_wave3.bin"],
];
/// SC-88VL 펌웨어의 다른 이름
pub const SC88_VL_ALIAS: &[&str] = &["ControlROMSC88VL.bin", "sc88vl_control_1.04.bin"];
/// SC-8850 롬 칸마다 받아들이는 이름 (칸 0 CPU · 1 데이터 플래시 · 2 풀린 웨이브 · 3 프로그램)
pub const P50_ALIAS: [&[&str]; 4] = [
    &["8850CPU.bin", "sc8850_internal.bin"],
    &["8850Flash.bin", "sc8850_data.bin"],
    &["SC8850WaveROMUnscrambled.bin", "sc8850_wave_unscrambled.bin"],
    &["8850.bin", "sc8850_program.bin"],
];
/// JV-1080 롬 폴더
pub const JV_DIR: &str = "\\MidiSound\\JV1080\\";
/// JV-1080 롬 칸마다 받아들이는 이름 (칸 0 CPU 안 롬 64 KiB · 1 프로그램 1 MiB · 2~5 웨이브 칩 2 MiB 넷, 핀 순서 그대로 뜬 것)
pub const JV_ALIAS: [&[&str]; 6] = [
    &["jv1080_internal.bin", "jv1080_cpu.bin"],
    &["jv1080_program.bin"],
    &["jv1080_wave0.bin"],
    &["jv1080_wave1.bin"],
    &["jv1080_wave2.bin"],
    &["jv1080_wave3.bin"],
];
const JV_SIZES: [usize; 6] = [0x1_0000, 0x10_0000, JV_CHIP, JV_CHIP, JV_CHIP, JV_CHIP];
/// JV-1080 이 켜는 시간표(공장 초기화 → GM 모드)를 다 밟는 데 드는 512 표본 덩이 수 (48 kHz, 진행 %용 어림)
fn jv_boot_blocks() -> u32 {
    (jv_boot_samples(true) * 48_000 / 32_000 / 512) as u32 + 1
}
/// 켜는 시간표가 이 덩이 수 안에 안 끝나면 롬이 틀린 것으로 본다 (약 30 초)
const JV_BOOT_MAX: u32 = 30 * 48_000 / 512;
/// GM System On 을 보낸 뒤 더 돌리는 덩이 수 (약 0.2 초 — 리셋 처리)
const JV_WARM: u32 = 20;

/// XV-3080 롬 폴더
pub const XV_DIR: &str = "\\MidiSound\\XV3080\\";
/// XV-3080 롬 칸마다 받아들이는 이름 (칸 0 CPU 안 롬 256 KiB · 1 프로그램 2 MiB · 2 웨이브 32 MiB — 웨이브는 풀어 둔 것 그대로 자리에 읽음)
pub const XV_ALIAS: [&[&str]; 3] = [
    &["xv3080_internal.bin", "xv3080_cpu.bin"],
    &["xv3080_program_1.11.bin", "xv3080_program.bin"],
    &["xv3080_wave.bin"],
];
const XV_SIZES: [usize; 3] = [XV_CPU, XV_PROGRAM, XV_WAVE];
/// XV-3080 켜기 한 덩이 (32 kHz 표본 — 약 4 ms 어치, 이 PC 에서 CPU 약 1.5 ms: 일꾼이 없을 때 이 코어의 프레임 몫을 넘지 않게)
const XV_CHUNK: u32 = 128;
/// XV-3080 켜는 시간표(공장 초기화 → GM 모드, 약 16 초 어치)를 다 밟는 덩이 수 (진행 %용)
fn xv_boot_blocks() -> u32 {
    (xv_boot_samples(true) / u64::from(XV_CHUNK)) as u32 + 1
}
/// 이 덩이 수 안에 안 켜지면 롬이 틀린 것으로 본다 (약 40 초 어치)
const XV_BOOT_MAX: u32 = 40 * 32_000 / XV_CHUNK;
/// 일꾼에 맡긴 켜기 판 하나를 기다리는 한도 (초). 확인 횟수가 아니라 시간으로 잼 — 횟수로 세면 한 화면 안에서 다 써 버린다 (2026-12-13 실기: 40% 에서 XV-3080 이 빠짐)
const XV_JOB_WAIT_SECS: u64 = 30;
/// GM System On 을 보낸 뒤 더 돌리는 48 kHz 128 표본 덩이 수 (약 0.2 초 — 덩이가 작아 한 걸음이 MSX 코어를 오래 잡지 않음)
const XV_WARM: u32 = 80;
/// 일꾼 코어에서 XV-3080 을 켤 때 한 판에 밟는 표본 수 (32 kHz 1 초 어치 — 이 PC 에서 약 0.37 초 CPU). 판 사이에 MSX 코어는 끝났나만 본다
const XV_JOB: u32 = 32_000;
/// XV-3080 켜기를 맡기는 함께 하기 칸 (`rt_sched` 칸 4 — MIDI 합성 0·2, 영상 1, 짝 도우미 3 과 겹치지 않음)
pub const BOOT_SLOT: usize = 4;

/// 일꾼 코어에서 XV-3080 켜는 시간표를 [`XV_JOB`] 표본만큼 밟는 일. 음원 객체를 쥐고 가 있다가 끝나면 읽기 진행자가 되찾는다 (기다리지 않음)
pub struct XvBoot {
    s: Option<&'static mut Xv3080Synth>,
    /// 아직 안 켠 음원의 롬 (CPU·프로그램·웨이브) — 있으면 이 판이 먼저 전원을 넣는다 (`start` 도 MSX 코어로 약 9 ms 라 일꾼에서)
    start: Option<(&'static [u8], &'static [u8], &'static [u8])>,
    /// 전원 넣기가 실패했나 (롬 크기가 틀림)
    failed: bool,
}

impl XvBoot {
    pub const fn new() -> Self {
        Self { s: None, start: None, failed: false }
    }
}

impl Default for XvBoot {
    fn default() -> Self {
        Self::new()
    }
}

impl crate::msx::Job for XvBoot {
    fn run(&mut self) {
        if let Some(s) = self.s.as_deref_mut() {
            if let Some((cpu, program, wave)) = self.start.take()
                && !s.start(cpu, program, wave)
            {
                self.failed = true;
                return;
            }
            s.boot_run(XV_JOB);
        }
    }
}
/// MV-30 롬 폴더 (CM-32P 웨이브 A~C 는 CM-64 와 같이 `\MidiSound\MT32\` 에서도 찾는다)
pub const MV_DIR: &str = "\\MidiSound\\MV30\\";
/// MV-30 파일 칸마다 받아들이는 이름: 0 부트 롬 · 1 시스템 디스크(1.091 먼저, 1.08 도 받음) · 2 LCD 글꼴(없어도 됨) · 3~5 웨이브 A~C(CM-32P 웨이브 롬) · 6~8 웨이브 D~F
pub const MV_ALIAS: [&[&str]; 9] = [
    &["mv30_boot_1.03.bin", "mv30_boot.bin"],
    &["mv30_system_1.091.img", "mv30_system_1.08.img", "mv30_system.img"],
    &["mv30_lcd_font.bin"],
    &["cm32p_wave0.bin"],
    &["cm32p_wave1.bin"],
    &["cm32p_wave2.bin"],
    &["mv30_wave_d.bin"],
    &["mv30_wave_e.bin"],
    &["mv30_wave_f.bin"],
];
const MV_SIZES: [usize; 9] = [MV_BOOT, MV_DISK, 0x400, MV_WAVE, MV_WAVE, MV_WAVE, MV_WAVE, MV_WAVE, MV_WAVE];
/// MV-30 부팅 한 덩이 (32 kHz 표본)
const MV_CHUNK: u32 = 512;
/// MV-30 부팅에 드는 대략 에뮬레이션 시간 (ms, 진행 %용 — 시스템 디스크에서 OS 읽기)
const MV_BOOT_MS: usize = 19_000;

/// 이름 목록 중 폴더에 있는 첫 이름 (없으면 목록의 첫 이름)
fn first_present<'n>(src: &mut dyn Src, dir: &str, names: &[&'n str]) -> &'n str {
    names.iter().copied().find(|n| src.size(&path2(dir, n)).is_some()).unwrap_or(names[0])
}
/// SC-88Pro 파일 (`\MidiSound\SC88PRO\`): 펌웨어 하나와 웨이브 롬 셋 (펌웨어가 `vegspro_control.bin` 이면 VE-GS Pro — 같은 웨이브 셋). 칸마다 받아들이는 이름 (앞이 표준 이름, 뒤는 롬 라벨 그대로의 이름)
pub const P88_FILES: [&[&str]; 4] = [
    &["sc88pro_control.bin", "sc88pro_control_1.02.bin", "sc88pro_valid.bin", "vegspro_control.bin"],
    &["sc88pro_wave0.bin", "Roland VE-GSPro_Sample_ROM_A_R01567167 301_Roland XP-GS_v1.01.BIN"],
    &["sc88pro_wave1.bin", "Roland VE-GSPro_Sample_ROM_B_R01567178 302_Roland SC-GS_v1.00.BIN"],
    &["sc88pro_wave2.bin", "Roland VE-GSPro_Sample_ROM_C_R01233667 314_Roland SC-GS_v1.00.BIN"],
];
const P88_SIZES: [usize; 4] = [0x10_0000, 0x80_0000, 0x80_0000, 0x40_0000];
/// 웨이브 롬 칸 안에서 각 파일이 놓일 자리
const P88_WAVE_OFF: [usize; 4] = [0, 0, 0x80_0000, 0x100_0000];
const P88_WAVE_TOTAL: usize = 20 << 20;
/// SC-8850 파일 (`\MidiSound\SC8850\`): CPU 롬 64 KiB · 데이터 플래시 2 MiB · 풀린 웨이브 32 MiB · 프로그램 1 MiB (프로그램은 임시 자리를 거쳐 켤 때만 씀)
/// SC-8820 파일 (`\\MidiSound\\SC8820\\`): 칸 0 CPU 롬 · 1 프로그램 · 2 웨이브(16 MiB) · 3 웨이브(8 MiB). 칸마다 받아들이는 이름
pub const P20_ALIAS: [&[&str]; 4] = [
    &["sc8820_internal.bin", "8820CPU.bin"],
    &["sc8820_program_2000-11-28.bin", "sc8820_program.bin", "8820.bin"],
    &["sc8820_wave0.bin"],
    &["sc8820_wave1.bin"],
];
const P20_SIZES: [usize; 4] = [0x1_0000, 0x20_0000, 0x100_0000, 0x80_0000];
pub const P50_FILES: [&str; 4] = ["8850CPU.bin", "8850Flash.bin", "SC8850WaveROMUnscrambled.bin", "8850.bin"];
const P50_SIZES: [usize; 4] = [0x1_0000, 0x20_0000, 0x200_0000, 0x10_0000];
const SC88_ROM: usize = 0x8_0000;
const SC88_WAVE_CHIP: usize = 0x20_0000;
/// SoundFont 한 파일 최대 (통째로 메모리에 올림)
pub const SF_MAX: usize = 1 << 30;
/// MT-32 제어 롬 후보 이름 (9.0.23 `mt_rom_name`: 기본 이름이 먼저, 날짜·판이 붙은 이름도 찾음)
pub const MT32_CTRL: [&str; 6] = [
    "MT32_CONTROL.ROM",
    "MT32_CONTROL.1987-10-07.v1.07.ROM",
    "mt32_ctrl_1_07.rom",
    "mt32_ctrl_2_07.rom",
    "mt32_ctrl_1_06.rom",
    "mt32_ctrl_1_05.rom",
];
pub const CM32L_CTRL: [&str; 4] = [
    "CM32L_CONTROL.ROM",
    "CM32L_CONTROL.1989-12-05.v1.02.ROM",
    "cm32l_ctrl_1_02.rom",
    "cm32l_ctrl_1_00.rom",
];
/// 이 제어 롬에 맞는 리버브 롬 파일이 있으면 그 경로
fn la_reverb(cx: &mut Cx<'_>, rom_name: &str) -> Option<P2> {
    let names = if la_model(rom_name)? == LaModel::Mt32Old { &LA_REVERB_OLD } else { &LA_REVERB_NEW };
    names.iter().map(|n| path2("\\MidiSound\\MT32\\", n)).find(|p| cx.src.size(p) == Some(LA_REVERB_SIZE))
}

/// 제어 롬 자리 (나머지는 PCM 롬 자리)
const CTRL_MAX: usize = 128 << 10;

/// 파일 읽는 길 (부팅 USB·펌웨어 볼륨 어느 쪽이든)
pub trait Src {
    /// 파일 크기 (없거나 비었으면 `None`). 경로는 `\MidiSound\SC55\rom1.bin` 꼴
    fn size(&mut self, path: &str) -> Option<usize>;
    /// `dst` 는 파일 전체 자리(`size` 바이트). `off` 부터 다음 조각을 `dst[off..]` 에 채우고 읽은 수(≥ 1)를 돌려준다.
    /// 조각 크기는 길 마음(USB 는 64 KiB, 한 번에 다 읽는 길은 전부). 못 읽으면 `None`
    fn read(&mut self, path: &str, off: usize, dst: &mut [u8]) -> Option<usize>;
}

/// MT-32 실기 보드의 리버브 롬 (32 KiB) 후보 이름: (옛 보드, 새 보드·CM). 없으면 보드 흉내 대신 예전 방식(Munt)
const LA_REVERB_OLD: [&str; 4] = ["MT32_REVERB_OLD.ROM", "mt32old_reverb_r15179857.bin", "r15179857.bin", "mt32old_reverb.bin"];
const LA_REVERB_NEW: [&str; 4] = ["MT32_REVERB.ROM", "mt32new_reverb_r15179917.bin", "r15179917.bin", "cm32l_reverb.bin"];
const LA_REVERB_SIZE: usize = 0x8000;
/// 임시 자리(PCM 롬 자리) 안에서 리버브 롬을 읽어 두는 곳 (PCM 롬 1 MiB 뒤)
const LA_REVERB_AT: usize = 1 << 20;
/// 부팅을 한 번에 돌리는 32 kHz 표본 수 (20 ms 분량 — 화면 틀이 넘치지 않게 나눔)
const LA_BOOT_STEP: u32 = 640;

/// 제어 롬 짧은 이름으로 보드 고르기
fn la_model(rom_name: &str) -> Option<LaModel> {
    if rom_name.starts_with("ctrl_cm32ln") {
        Some(LaModel::Cm32ln)
    } else if rom_name.starts_with("ctrl_cm32l") {
        Some(LaModel::Cm32l)
    } else if rom_name.starts_with("ctrl_mt32_2") {
        Some(LaModel::Mt32New)
    } else if rom_name.starts_with("ctrl_mt32_1") || rom_name.starts_with("ctrl_mt32_bl") {
        Some(LaModel::Mt32Old)
    } else {
        None
    }
}

/// 메모리 확보 (껍데기가 UEFI 페이지로) — 한 번 잡은 것은 이 프로그램이 끝날 때까지 안 돌려준다
pub trait Alloc {
    /// 0 으로 채운 `n` 바이트
    fn bytes(&mut self, n: usize) -> Option<&'static mut [u8]>;
    /// 새 SC-55 엔진 (`init_zeroed` 까지)
    fn sc55(&mut self) -> Option<&'static mut Sc55>;
    /// 새 MT-32 엔진 (닫힌 상태)
    fn mt32(&mut self) -> Option<&'static mut Synth>;
    /// 새 LA 실기 보드 (약 2 MiB). 못 주는 길은 `None` (시험용 기본 — 예전 방식으로 남음)
    fn la(&mut self) -> Option<&'static mut LaUnit> {
        None
    }
    /// 새 SC-88Pro 엔진 (꺼진 상태, 약 2 MiB). 못 주는 길은 `None` (시험용 기본)
    fn sc88pro(&mut self) -> Option<&'static mut Sc88ProSynth> {
        None
    }
    /// 새 SC-8820 엔진 (꺼진 상태, 약 1.4 MiB). 못 주는 길은 `None` (시험용 기본)
    fn sc8820(&mut self) -> Option<&'static mut Sc8820Synth> {
        None
    }
    /// 새 SC-8850 엔진 (꺼진 상태). 못 주는 길은 `None` (시험용 기본)
    fn sc8850(&mut self) -> Option<&'static mut Sc8850Synth> {
        None
    }
    /// 새 JV-1080 엔진 (꺼진 상태). 못 주는 길은 `None` (시험용 기본)
    fn jv1080(&mut self) -> Option<&'static mut Jv1080Synth> {
        None
    }
    /// 새 XV-3080 엔진 (꺼진 상태). 못 주는 길은 `None` (시험용 기본)
    fn xv3080(&mut self) -> Option<&'static mut Xv3080Synth> {
        None
    }
    /// 새 MV-30 엔진 (꺼진 상태). 못 주는 길은 `None` (시험용 기본)
    fn mv30(&mut self) -> Option<&'static mut Mv30Synth> {
        None
    }
    /// XV-3080 을 일꾼에서 켜는 일 자리 (맡긴 동안 자리가 움직이지 않게 따로 잡음). 못 주는 길은 `None` — 그러면 이 코어에서 시간을 나눠 켠다
    fn xv_boot(&mut self) -> Option<&'static mut XvBoot> {
        None
    }
    /// 새 SC-88 엔진 (꺼진 상태, 약 2 MiB). 못 주는 길은 `None` (시험용 기본)
    fn sc88(&mut self) -> Option<&'static mut Sc88Synth> {
        None
    }
    /// 새 CM-32P 보드 (CM-64 의 PCM 쪽, 빈 상태). 못 주는 길은 `None` (시험용 기본)
    fn cm32p(&mut self) -> Option<&'static mut Cm32p> {
        None
    }
}

/// CM-32P 롬 파일 (`MidiSound\MT32` 안): 프로그램 롬 64 KiB + 웨이브 롬 512 KiB 셋 — 모두 있어야 켠다 (CM-64 = MT-32 + CM-32P)
pub const CM32P_FILES: [&str; 4] = [
    "cm-32_p__1.0.0.am27c512.7d.ic9",
    "cm32p_wave0.bin",
    "cm32p_wave1.bin",
    "cm32p_wave2.bin",
];

/// 한 번 부를 때의 도구 모음
pub struct Cx<'a> {
    pub src: &'a mut dyn Src,
    pub al: &'a mut dyn Alloc,
    /// 진행 글 (부팅 화면·기록용)
    pub say: &'a mut dyn FnMut(Arguments<'_>),
    /// 읽을 SoundFont 파일 이름 (비면 없음)
    pub sf_name: &'a str,
    /// GS 기계가 읽을 SoundFont 파일 이름 (9.0.23 `GsSoundFont` — 비었거나 `sf_name` 과 같으면 따로 읽지 않고 GM 쪽을 같이 씀)
    pub gs_name: &'a str,
}

/// 파일 하나를 조각씩 읽는 진행 (크기와 지금까지 읽은 바이트)
#[derive(Clone, Copy, Debug, Default)]
struct Fr {
    size: usize,
    off: usize,
    /// 읽는 대로 SHA-256 을 쌓는가 (SC-55 롬만 — 내용으로 알아보려고. SoundFont 같은 큰 파일은 안 함)
    hashed: bool,
    sha: Sha256,
}

impl Fr {
    fn new(size: usize) -> Self {
        Self { size, off: 0, hashed: false, sha: Sha256::new() }
    }

    /// 읽은 조각마다 SHA-256 도 쌓는 읽기
    fn new_hashed(size: usize) -> Self {
        Self { hashed: true, ..Self::new(size) }
    }

    /// 조각을 읽는다 — 시간이 허락하는 만큼(`more`) 이어서, 적어도 한 조각. 끝났으면 `Ok(true)`, 못 읽으면 `Err`
    fn pump(
        &mut self,
        src: &mut dyn Src,
        path: &str,
        buf: &mut [u8],
        more: &mut dyn FnMut() -> bool,
    ) -> Result<bool, ()> {
        let buf = buf.get_mut(..self.size).ok_or(())?;
        loop {
            let n = src.read(path, self.off, buf).filter(|&n| n > 0).ok_or(())?;
            let from = self.off;
            self.off = (self.off + n).min(self.size);
            if self.hashed {
                self.sha.update(&buf[from..self.off]);
            }
            if self.off >= self.size {
                return Ok(true);
            }
            if !more() {
                return Ok(false);
            }
        }
    }
}

/// 파일 이름 칸
#[derive(Clone, Copy, Debug)]
struct Name {
    b: [u8; 64],
    n: usize,
}

impl Default for Name {
    fn default() -> Self {
        Self { b: [0; 64], n: 0 }
    }
}

impl Name {
    fn set(&mut self, s: &str) {
        let n = if s.len() <= self.b.len() { s.len() } else { 0 };
        self.b[..n].copy_from_slice(&s.as_bytes()[..n]);
        self.n = n;
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
    }
}

/// `St::Mt` 의 `set` 값: 고른 롬 파일 이름으로 읽기 (실패하면 자동으로 찾는 0 번으로)
const MT_PICKED: u8 = 10;

#[derive(Clone, Copy, Debug)]
enum St {
    Idle,
    /// 다음에 읽을 것(`codes`)을 고름
    Pick,
    /// MT-32/CM-32L: `set` 0 = MT-32, 1 = CM-32L. `ph` 0 제어 롬 이름 찾기 · 1 제어 롬 읽기 · 3 PCM 롬 읽기 · 4 열기
    Mt {
        set: u8,
        ph: u8,
        ctrl: u8,
        fr: Fr,
        nc: usize,
    },
    /// SC-55: `mi` 0 = SC-55mkII, 1 = SC-55. `ph` 0 첫 파일 있나 · 1 파일 크기 · 2 파일 읽기 · 3 시작
    Sc {
        mi: u8,
        idx: u8,
        ph: u8,
        fr: Fr,
    },
    /// SoundFont: `slot` 0 = GM 음원(`SoundFont=`) · 1 = GS 기계(`GsSoundFont=`). `ph` 0 크기·자리 · 1 읽기
    Sf {
        slot: u8,
        ph: u8,
        fr: Fr,
    },
    /// SC-55 롬 부팅·GS 리셋 처리
    Boot(Sc55Boot),
    /// SC-88: `idx` 0 = 펌웨어 · 1~4 = 웨이브 롬 칩 (PCM_IC_325~328). `ph` 0 크기 확인 · 1 읽기
    S88 { idx: u8, ph: u8, fr: Fr },
    /// SC-88 부팅·GS 리셋 처리
    Boot88(Sc55Boot),
    /// SC-88Pro: `idx` 0 = 펌웨어 · 1~3 = 웨이브 롬 A·B·C. `ph` 0 확인 · 1 읽기 · 2 핀 순서 풀기
    P88 { idx: u8, ph: u8, fr: Fr },
    /// SC-88Pro 부팅·GS 리셋 처리
    BootP88(Sc55Boot),
    /// SC-8850: `idx` 0 = CPU 롬 · 1 = 데이터 플래시 · 2 = 웨이브 · 3 = 프로그램. `ph` 0 확인 · 1 읽기
    P50 { idx: u8, ph: u8, fr: Fr },
    /// SC-8820: `idx` 0 = CPU 롬 · 1 = 프로그램 · 2·3 = 웨이브. `ph` 0 확인 · 1 읽기
    P20 { idx: u8, ph: u8, fr: Fr },
    /// SC-8820 부팅·GS 리셋 처리
    BootP20(Sc55Boot),
    /// SC-55 변종(SC-155·SC-55ST·SC-B55·SCC-1A) 읽기: `idx` 칸 · `ph` 0 확인 · 1 읽기
    V55 { idx: u8, ph: u8, fr: Fr },
    /// SC-155 공장 초기화 진행 (`pos` = 돌린 표본 수)
    V55Reset { pos: u32 },
    /// SC-8850 부팅·GS 리셋 처리
    BootP50(Sc55Boot),
    /// CM-32P: `idx` 0 = 프로그램 롬 · 1~3 = 웨이브 롬. `ph` 0 크기 확인 · 1 읽기
    Cm { idx: u8, ph: u8, fr: Fr },
    /// JV-1080: `idx` 0 = CPU 롬 · 1 = 프로그램 · 2~5 = 웨이브 칩. `ph` 0 확인 · 1 읽기 · 2·3 = 웨이브 칩의 앞·뒤 1 MiB 핀 순서 풀기 (한 걸음에 1 MiB 씩)
    Jv { idx: u8, ph: u8, fr: Fr },
    /// JV-1080 켜기: `n` = 돌린 512 표본 덩이, `warm` = GM System On 뒤 남은 덩이 (0 = 아직 안 보냄)
    BootJv { n: u32, warm: u32 },
    /// XV-3080: `idx` 0 = CPU 롬 · 1 = 프로그램 · 2 = 웨이브(32 MiB). `ph` 0 확인 · 1 읽기 (최종 자리에 바로)
    Xv { idx: u8, ph: u8, fr: Fr },
    /// XV-3080 켜기: `n` = 돌린 덩이([`XV_CHUNK`]), `warm` = GM System On 뒤 남은 덩이 (0 = 아직 안 보냄)
    BootXv { n: u32, warm: u32 },
    /// MV-30: `idx` = [`MV_ALIAS`] 칸. `ph` 0 확인 · 1 읽기 (웨이브는 임시 자리에 읽어 4 MiB 공간의 제 칸에 풀어 놓음)
    Mv { idx: u8, ph: u8, fr: Fr },
    /// MV-30 부팅 (시스템 디스크에서 OS 읽기, 약 19 초 어치를 덩이씩)
    BootMv,
}

/// 읽은 롬·SoundFont 와 읽는 중인 일. 결과는 껍데기가 가져가 꽂는다(`take`).
#[derive(Default)]
pub struct MidiLoad {
    /// 읽어서 열어 둔 MT-32/CM-32L (꽂기 전)
    pub mt32: Option<&'static mut Synth>,
    /// 준비 중인 LA 실기 보드 (다 되면 `mt_obj` 에 꽂음)
    la_obj: Option<&'static mut LaUnit>,
    pub mt32_label: &'static str,
    /// 읽어서 부팅·GS 리셋까지 끝낸 SC-55 (꽂기 전)
    pub sc55: Option<&'static mut Sc55>,
    pub sc55_label: &'static str,
    /// 읽어서 부팅·GS 리셋까지 끝낸 SC-88 (꽂기 전 — SC-55 와 같은 자리에 꽂힘)
    pub sc88: Option<&'static mut Sc88Synth>,
    s88_obj: Option<&'static mut Sc88Synth>,
    /// 읽어서 부팅까지 끝낸 SC-88Pro (꽂기 전 — SC-55 와 같은 자리에 꽂힘)
    pub sc88pro: Option<&'static mut Sc88ProSynth>,
    p88_obj: Option<&'static mut Sc88ProSynth>,
    p88_rom: Option<&'static mut [u8]>,
    /// 0 = SC-88Pro·VE-GS Pro · 1 = SC-880 · 2 = SK-88Pro (`Sc55Set` 4 · 7 · 8)
    p88_var: u8,
    p88_wave: Option<&'static mut [u8]>,
    /// 읽어서 부팅까지 끝낸 SC-8850 (꽂기 전 — SC-55 와 같은 자리에 꽂힘)
    pub sc8850: Option<&'static mut Sc8850Synth>,
    /// 읽어서 부팅까지 끝낸 SC-8820
    pub sc8820: Option<&'static mut Sc8820Synth>,
    p20_obj: Option<&'static mut Sc8820Synth>,
    p20_bufs: [Option<&'static mut [u8]>; 4],
    p50_obj: Option<&'static mut Sc8850Synth>,
    p50_bufs: [Option<&'static mut [u8]>; 3],
    /// 읽어서 켠 JV-1080 (꽂기 전 — SC-55 와 같은 자리에 꽂힘, `Sc55Set` 14)
    pub jv1080: Option<&'static mut Jv1080Synth>,
    jv_obj: Option<&'static mut Jv1080Synth>,
    /// 칸 0 CPU 롬 · 1 프로그램 · 2 풀어 둔 웨이브 8 MiB
    jv_bufs: [Option<&'static mut [u8]>; 3],
    /// 읽어서 켠 XV-3080 (꽂기 전 — SC-55 와 같은 자리에 꽂힘, `Sc55Set` 15)
    pub xv3080: Option<&'static mut Xv3080Synth>,
    xv_obj: Option<&'static mut Xv3080Synth>,
    /// 칸 0 CPU 롬 · 1 프로그램 · 2 웨이브 32 MiB
    xv_bufs: [Option<&'static mut [u8]>; 3],
    /// 일꾼에서 켜는 일 자리와 지금 맡겨 둔 판이 있나
    xv_job: Option<&'static mut XvBoot>,
    xv_job_on: bool,
    /// 켜기 판을 일꾼에 맡긴 때 ([`crate::msx::Fork::clock`]) — 너무 오래 안 돌아오면 손을 뗌 (일꾼이 모두 묶인 PC 에서 40% 에 영영 서지 않게)
    xv_since: u64,
    /// 켜는 동안 빼 둔 짝 도우미 길 (켜는 일은 짝 없이 — 다른 음원이 쓰는 짝과 겹치지 않게. 다 켠 뒤 되돌림)
    xv_par: Option<&'static (dyn crate::sc8850::par::ParRun + Sync)>,
    /// 읽기를 마치고 아직 전원을 안 넣은 XV-3080 롬 (켜기 첫 판이 넣는다)
    xv_roms: Option<(&'static [u8], &'static [u8], &'static [u8])>,
    /// 읽어서 켠 MV-30 (꽂기 전 — SC-55 와 같은 자리에 꽂힘, `Sc55Set` 16)
    pub mv30: Option<&'static mut Mv30Synth>,
    mv_obj: Option<&'static mut Mv30Synth>,
    /// 칸 0 부트 롬 · 1 시스템 디스크 · 2 LCD 글꼴 · 3 풀어 둔 웨이브 공간 4 MiB
    mv_bufs: [Option<&'static mut [u8]>; 4],
    /// MV-30 디스크·글꼴의 실제 파일 크기 (글꼴이 없으면 0)
    mv_font_len: usize,
    s88_rom: Option<&'static mut [u8]>,
    s88_wave: Option<&'static mut [u8]>,
    /// SC-88VL 펌웨어(`ControlROMSC88VL.bin`)를 쓰나 (SC-88 펌웨어가 없을 때만)
    s88_vl: bool,
    /// SC-88 칸을 XPGS 로 읽는다 (`Sc55Set` 9)
    s88_xp: bool,
    /// 읽어서 켠 CM-32P 보드와 풀어 둔 웨이브 공간 (CM-64 의 PCM 쪽, 꽂기 전 — 둘이 같이 나옴)
    pub cm32p: Option<&'static mut Cm32p>,
    pub cm_waves: Option<&'static [u8]>,
    cm_obj: Option<&'static mut Cm32p>,
    cm_space: Option<&'static mut [u8]>,
    /// 읽어 둔 SoundFont (꽂기 전)
    pub sf: Option<&'static [u8]>,
    /// 읽어 둔 GS 기계의 SoundFont (꽂기 전 — 9.0.23 `GsSoundFont`, 칸 1). 이름이 비었거나 GM 쪽과 같으면 읽지 않고 GM 쪽을 같이 쓴다
    pub gs_sf: Option<&'static [u8]>,
    /// GS SoundFont 읽기를 끝까지 해 봤나 / 다른 파일을 골라 다시 읽어야 하나 (GM 쪽 `sf_done`·`sf_stale` 와 같은 뜻)
    gs_done: bool,
    gs_stale: bool,
    gs_buf: Option<&'static mut [u8]>,
    /// SoundFont 를 읽으려 했나 (9.0.23 `sf_load_slot` 이 불렸나 — 그때 고른 첫 .sf2 이름이 `SoundFont=` 로 저장됨)
    pub sf_tried: bool,
    /// SoundFont 읽기를 끝까지 해 봤나 (성공이든 실패든 — 취소돼 읽다 만 것은 아님. 한 번 해 봤으면 롬 대신으로 다시 읽지 않음)
    sf_done: bool,
    /// 다른 SoundFont 를 골라 다시 읽어야 함 ([`MidiLoad::forget_sf`] 가 켜고 읽기를 마치면 끔)
    sf_stale: bool,
    scratch: Option<&'static mut [u8]>,
    /// 만들어 둔 엔진 (읽다 말았으면 다음 일이 이어 씀)
    mt_obj: Option<&'static mut Synth>,
    sc_obj: Option<&'static mut Sc55>,
    sc_label: &'static str,
    /// `Sc55Set` 10~13 에서 고른 SC-55 변종 번호 (`v55_of_set`)
    v55_var: u8,
    sf_buf: Option<&'static mut [u8]>,
    /// 고른 MT-32/CM-32L 롬 파일 (`MidiSound\MT32` 안, 둘 다 비면 자동으로 찾음 — 9.0.23 `MtCtlRom`·`MtPcmRom`)
    mt_ctl: Name,
    mt_pcm: Name,
    /// SC-55 롬 묶음 (9.0.23 `Sc55Set`: 0 자동(mkII 먼저) · 1 mkII 만 · 2 원판만 · 3 SC-88 만)
    sc55_set: u8,
    codes: [u8; 5],
    ncodes: usize,
    ci: usize,
    st: Option<St>,
}

impl MidiLoad {
    pub fn new() -> Self {
        Self::default()
    }

    /// 읽는 중인 일이 있나
    pub fn active(&self) -> bool {
        self.st.is_some_and(|s| !matches!(s, St::Idle))
    }

    /// SoundFont 읽기를 끝까지 해 봤나 (성공이든 실패든 — 취소돼 읽다 만 것은 아님)
    pub fn sf_finished(&self) -> bool {
        self.sf_done
    }

    /// GS SoundFont 읽기를 끝까지 해 봤나
    pub fn gs_finished(&self) -> bool {
        self.gs_done
    }

    /// GS SoundFont 를 다시 읽게 한다 (다른 파일을 골랐거나 GM 쪽과 같게 했을 때) — 읽어 둔 결과·"읽어 봤음" 을 잊는다
    pub fn forget_gs(&mut self) {
        self.gs_sf = None;
        self.gs_done = false;
        self.gs_stale = true;
    }

    /// 이미 꽂힌 GS SoundFont 가 있어도 새로 읽어야 하나
    pub fn gs_stale(&self) -> bool {
        self.gs_stale
    }

    /// 꽂기를 기다리는 결과(롬·SoundFont)가 있나
    pub fn has_result(&self) -> bool {
        self.sf.is_some()
            || self.gs_sf.is_some()
            || self.mt32.is_some()
            || self.sc55.is_some()
            || self.sc88.is_some()
            || self.sc88pro.is_some()
            || self.sc8850.is_some()
            || self.sc8820.is_some()
            || self.jv1080.is_some()
            || self.xv3080.is_some()
            || self.mv30.is_some()
            || self.cm32p.is_some()
    }

    /// 지금 도는 일이 `codes`(2 SoundFont · 3 MT-32 · 4 SC-55 — 2 미만은 무시)와 같은 일인가
    pub fn same_job(&self, codes: &[u8]) -> bool {
        self.active() && Self::norm(codes) == (self.codes, self.ncodes)
    }

    fn norm(codes: &[u8]) -> ([u8; 5], usize) {
        let mut out = [0u8; 5];
        let mut n = 0;
        for &c in codes {
            if c >= 2 && n < out.len() && !out[..n].contains(&c) {
                out[n] = c;
                n += 1;
            }
        }
        (out, n)
    }

    /// 롬 고르기를 알린다 (MIDI 탭의 롬 풀다운): 첫 MT-32/CM-32L 기계의 롬 파일 이름(둘 다 비면 자동)과 SC-55 묶음(0 자동 · 1 mkII · 2 원판).
    /// 이미 도는 일에는 다음 [`MidiLoad::start`] 부터 적용된다. 바뀌었으면 `true`.
    pub fn set_choice(&mut self, mt_ctl: &str, mt_pcm: &str, sc55_set: u8) -> bool {
        let sc55_set = if sc55_set <= 16 { sc55_set } else { 0 };
        let changed = self.mt_ctl.as_str() != mt_ctl
            || self.mt_pcm.as_str() != mt_pcm
            || self.sc55_set != sc55_set;
        self.mt_ctl.set(mt_ctl);
        self.mt_pcm.set(mt_pcm);
        self.sc55_set = sc55_set;
        changed
    }

    /// SoundFont 를 다시 읽게 한다 (다른 파일을 골랐을 때) — 읽어 둔 결과·"읽어 봤음" 을 잊는다. 이미 기계에 꽂힌 SoundFont 메모리는 그대로 남는다(되돌려 받을 길이 없음).
    /// 엔진 자리를 돌려받아 다음 읽기에서 다시 연다 (MT-32 ↔ CM-32L 롬 바꾸기)
    pub fn reuse_mt(&mut self, obj: &'static mut Synth) {
        obj.close();
        self.mt32 = None;
        self.mt_obj = Some(obj);
    }

    pub fn forget_sf(&mut self) {
        self.sf = None;
        self.sf_done = false;
        self.sf_tried = false;
        self.sf_stale = true;
    }

    /// 이미 꽂힌 SoundFont 가 있어도 새로 읽어야 하나 (다른 파일을 골랐고 아직 못 읽음)
    pub fn sf_stale(&self) -> bool {
        self.sf_stale
    }

    /// 새 일을 시작한다 (도는 일이 있으면 버리고 — 이미 읽은 결과와 잡은 메모리는 그대로). 읽을 것이 없으면 곧 끝난 상태
    pub fn start(&mut self, codes: &[u8]) {
        (self.codes, self.ncodes) = Self::norm(codes);
        self.ci = 0;
        self.st = (self.ncodes > 0).then_some(St::Pick);
    }

    /// 도는 일을 멈춘다 (읽던 것은 버리고, 잡은 메모리는 다음 일이 이어 씀)
    pub fn cancel(&mut self) {
        self.st = None;
    }

    /// 끝까지 한꺼번에 돌린다 (시작 때 — 아직 기계가 안 돌고 있음)
    pub fn run_all(&mut self, cx: &mut Cx<'_>) {
        while self.active() {
            self.step(cx, &mut || true);
        }
    }

    /// 시간이 허락하는 만큼(`more` 가 거짓이 되면 멈춤, 적어도 한 걸음) 진행한다. 일이 다 끝났으면 true
    pub fn step(&mut self, cx: &mut Cx<'_>, more: &mut dyn FnMut() -> bool) -> bool {
        self.step_with(cx, more, None)
    }

    /// [`MidiLoad::step`] 에 일꾼 길(`bg`)을 더한 것: 오래 걸리는 켜기(XV-3080 약 16 초 어치)를 일꾼 코어 칸 [`BOOT_SLOT`] 에 맡기고 기다리지 않는다.
    /// `bg` 가 없거나 일꾼·칸이 없으면 예전처럼 이 코어에서 `more` 만큼씩
    pub fn step_with(&mut self, cx: &mut Cx<'_>, more: &mut dyn FnMut() -> bool, bg: Option<&dyn crate::msx::Fork>) -> bool {
        if self.scratch.is_none() && self.active() {
            self.scratch = cx.al.bytes(MIDI_SCRATCH);
            if self.scratch.is_none() {
                (cx.say)(format_args!("MIDI: not enough memory to read ROMs\n"));
                self.st = None;
            }
        }
        let mut sc = self.scratch.take();
        while let Some(st) = self.st {
            self.st = Some(match st {
                St::Idle => break,
                St::Pick => self.pick(),
                St::Mt {
                    set,
                    ph,
                    ctrl,
                    fr,
                    nc,
                } => match sc.as_deref_mut() {
                    Some(s) => self.mt(cx, s, set, ph, ctrl, fr, nc, more),
                    None => St::Idle,
                },
                St::Sc { mi, idx, ph, fr } => match sc.as_deref_mut() {
                    Some(s) => self.sc(cx, s, mi, idx, ph, fr, more),
                    None => St::Idle,
                },
                St::Cm { idx, ph, fr } => match sc.as_deref_mut() {
                    Some(s) => self.cm(cx, s, idx, ph, fr, more),
                    None => St::Idle,
                },
                St::Sf { slot, ph, fr } => self.sf(cx, slot, ph, fr, more),
                St::Boot(b) => self.boot(b, more),
                St::S88 { idx, ph, fr } => match sc.as_deref_mut() {
                    Some(s) => self.s88(cx, s, idx, ph, fr, more),
                    None => St::Idle,
                },
                St::Boot88(b) => self.boot88(b, more),
                St::P88 { idx, ph, fr } => match sc.as_deref_mut() {
                    Some(s) => self.p88(cx, s, idx, ph, fr, more),
                    None => St::Idle,
                },
                St::BootP88(b) => self.boot_p88(b, more),
                St::P50 { idx, ph, fr } => match sc.as_deref_mut() {
                    Some(s) => self.p50(cx, s, idx, ph, fr, more),
                    None => St::Idle,
                },
                St::BootP50(b) => self.boot_p50(b, more),
                St::P20 { idx, ph, fr } => self.p20(cx, idx, ph, fr, more),
                St::BootP20(b) => self.boot_p20(b, more),
                St::V55Reset { pos } => self.v55_reset(pos, more),
                St::V55 { idx, ph, fr } => match sc.as_deref_mut() {
                    Some(s) => self.v55(cx, s, idx, ph, fr, more),
                    None => St::Idle,
                },
                St::Jv { idx, ph, fr } => match sc.as_deref_mut() {
                    Some(s) => self.jv(cx, s, idx, ph, fr, more),
                    None => St::Idle,
                },
                St::BootJv { n, warm } => self.boot_jv(cx, n, warm, more),
                St::Xv { idx, ph, fr } => self.xv(cx, idx, ph, fr, more),
                St::BootXv { n, warm } => self.boot_xv(cx, n, warm, more, bg),
                St::Mv { idx, ph, fr } => match sc.as_deref_mut() {
                    Some(s) => self.mv(cx, s, idx, ph, fr, more),
                    None => St::Idle,
                },
                St::BootMv => self.boot_mv(cx, more),
            });
            if matches!(self.st, Some(St::Idle)) {
                self.st = None;
            }
            // 일꾼의 답을 기다리는 중이면 남은 시간 몫을 헛돌지 않고 다음 프레임에 다시 본다 (CLAUDE.md 1번)
            let waiting = self.xv_job_on && matches!(self.st, Some(St::BootXv { .. }));
            if waiting || !more() {
                break;
            }
        }
        self.scratch = sc;
        !self.active()
    }

    /// 읽는 중인 일의 진행 안내용 (이름, 퍼센트 0~100). 읽는 일이 없으면 `None`. 퍼센트는 롬 파일 조각 읽기와 SC-55 롬 부팅을 합친 대략 값
    pub fn progress(&self) -> Option<(&'static str, u8)> {
        let pct = |fr: &Fr| {
            (fr.off * 100)
                .checked_div(fr.size)
                .map_or(0, |p| p.min(100))
        };
        let (name, p) = match self.st? {
            St::Idle | St::Pick => return None,
            St::Mt { set, ph, fr, .. } => (
                if set == 0 { "MT-32" } else { "CM-32L" },
                if ph >= 4 {
                    100
                } else if ph == 3 {
                    10 + pct(&fr) * 9 / 10
                } else {
                    0
                },
            ),
            St::Sc { mi, idx, ph, fr } => {
                let done = if ph >= 3 {
                    100
                } else {
                    (idx as usize * 100 + if ph == 2 { pct(&fr) } else { 0 }) / SC55_NFILE
                };
                (if mi == 0 { "SC-55mkII" } else { "SC-55" }, done / 2)
            }
            St::Sf { fr, .. } => ("SoundFont", pct(&fr)),
            St::Cm { idx, ph, fr } => (
                "CM-32P",
                (idx as usize * 100 + if ph == 1 { pct(&fr) } else { 0 }) / CM32P_FILES.len(),
            ),
            St::S88 { idx, ph, fr } => (
                "SC-88",
                (idx as usize * 100 + if ph == 1 { pct(&fr) } else { 0 }) / (SC88_FILES.len() * 2),
            ),
            St::Boot88(b) => ("SC-88", 50 + b.done() * 50 / Sc55Boot::TOTAL),
            St::P88 { idx, ph, fr } => (
                p88_label(self.p88_var),
                (idx as usize * 100 + if ph == 1 { pct(&fr) } else { 0 }) / (p88_steps(self.p88_var) * 2),
            ),
            St::BootP88(b) => (p88_label(self.p88_var), 50 + b.done() * 50 / Sc55Boot::TOTAL),
            St::P50 { idx, ph, fr } => (
                "SC-8850",
                (idx as usize * 100 + if ph == 1 { pct(&fr) } else { 0 }) / (P50_FILES.len() * 2),
            ),
            St::BootP50(b) => ("SC-8850", 50 + b.done() * 50 / Sc55Boot::TOTAL),
            St::P20 { idx, ph, fr } => (
                "SC-8820",
                (idx as usize * 100 + if ph == 1 { pct(&fr) } else { 0 }) / (P20_ALIAS.len() * 2),
            ),
            St::BootP20(b) => ("SC-8820", 50 + b.done() * 50 / Sc55Boot::TOTAL),
            St::Jv { idx, ph, fr } => (
                "JV-1080",
                (idx as usize * 100 + if ph == 1 { pct(&fr) } else if ph >= 2 { 100 } else { 0 }) / (JV_ALIAS.len() * 2),
            ),
            St::BootJv { n, .. } => ("JV-1080", 50 + (n as usize * 50 / jv_boot_blocks() as usize).min(49)),
            // XV-3080: 읽기(32 MiB 가 대부분) 40 %, 켜기 60 % (켜는 시간표가 길다)
            St::Xv { idx, ph, fr } => {
                let done: usize = XV_SIZES[..(idx as usize).min(3)].iter().sum::<usize>() + if ph == 1 { fr.off } else { 0 };
                ("XV-3080", done * 40 / XV_SIZES.iter().sum::<usize>())
            }
            St::BootXv { n, .. } => ("XV-3080", 40 + (n as usize * 60 / xv_boot_blocks() as usize).min(59)),
            St::Mv { idx, ph, fr } => ("MV-30", (idx as usize * 100 + if ph == 1 { pct(&fr) } else { 0 }) * 30 / (MV_ALIAS.len() * 100)),
            St::BootMv => (
                "MV-30",
                30 + self.mv_obj.as_deref().map_or(0, |o| o.boot_progress().emulated_ms as usize * 70 / MV_BOOT_MS).min(69),
            ),
            St::V55Reset { pos } => (v55_variant(self.v55_var).name(), (pos as usize * 50 / 496_800).min(50)),
            St::V55 { idx, ph, fr } => (
                v55_variant(self.v55_var).name(),
                (idx as usize * 100 + if ph == 1 { pct(&fr) } else { 0 }) / (v55_files(self.v55_var) * 2),
            ),
            St::Boot(b) => (
                if self.sc_label.is_empty() {
                    "SC-55"
                } else {
                    self.sc_label
                },
                50 + b.done() * 50 / Sc55Boot::TOTAL,
            ),
        };
        Some((name, p.min(100) as u8))
    }

    /// 다음 코드로 (끝이면 `Idle`)
    fn pick(&mut self) -> St {
        while self.ci < self.ncodes {
            let c = self.codes[self.ci];
            self.ci += 1;
            match c {
                3 if self.mt32.is_none() => {
                    return St::Mt {
                        set: if self.mt_ctl.n > 0 { MT_PICKED } else { 0 },
                        ph: 0,
                        ctrl: 0,
                        fr: Fr::default(),
                        nc: 0,
                    };
                }
                // 9.0.23 `sc55_load`: `Sc55Set` 2 = 원판만, 그 밖은 mkII 부터
                // `Sc55Set` 3 = SC-88 만 (SC-55 롬은 보지 않음)
                4 if matches!(self.sc55_set, 3 | 9) && self.sc88.is_none() => {
                    // 3 = SC-88 · 9 = XPGS (같은 보드)
                    self.s88_xp = self.sc55_set == 9;
                    return St::S88 { idx: 0, ph: 0, fr: Fr::default() };
                }
                // `Sc55Set` 4 = SC-88Pro 만
                4 if matches!(self.sc55_set, 4 | 7 | 8) && self.sc88pro.is_none() => {
                    // 4 = SC-88Pro · 7 = SC-880 · 8 = SK-88Pro (모두 같은 보드)
                    self.p88_var = match self.sc55_set {
                        7 => 1,
                        8 => 2,
                        _ => 0,
                    };
                    return St::P88 { idx: 0, ph: 0, fr: Fr::default() };
                }
                // `Sc55Set` 5 = SC-8850 만
                // 10 = SC-155 · 11 = SC-55ST · 12 = SC-B55 · 13 = SCC-1A (SC-55 칩 변종)
                4 if (10..=13).contains(&self.sc55_set) && self.sc55.is_none() => {
                    self.v55_var = v55_of_set(self.sc55_set);
                    return St::V55 { idx: 0, ph: 0, fr: Fr::default() };
                }
                // 14 = JV-1080 (GM 음원 — 자동(0)에서는 고르지 않고 이 번호로 고를 때만)
                4 if self.sc55_set == 14 && self.jv1080.is_none() => {
                    return St::Jv { idx: 0, ph: 0, fr: Fr::default() };
                }
                // 15 = XV-3080 (GM 음원 — 자동(0)에서는 고르지 않음, 무거움: SH-2 + XP 둘)
                4 if self.sc55_set == 15 && self.xv3080.is_none() => {
                    return St::Xv { idx: 0, ph: 0, fr: Fr::default() };
                }
                // 16 = MV-30 (GM 이 아닌 뮤직 스튜디오 — 자동(0)에서는 고르지 않음, 가벼움)
                4 if self.sc55_set == 16 && self.mv30.is_none() => {
                    return St::Mv { idx: 0, ph: 0, fr: Fr::default() };
                }
                4 if self.sc55_set == 6 && self.sc8820.is_none() => {
                    return St::P20 { idx: 0, ph: 0, fr: Fr::default() };
                }
                4 if self.sc55_set == 5 && self.sc8850.is_none() => {
                    return St::P50 { idx: 0, ph: 0, fr: Fr::default() };
                }
                4 if self.sc55_set < 3 && self.sc55.is_none() => {
                    return St::Sc {
                        mi: u8::from(self.sc55_set == 2),
                        idx: 0,
                        ph: 0,
                        fr: Fr::default(),
                    };
                }
                // CM-32P (CM-64 의 PCM 쪽): 롬이 하나라도 없으면 건너뜀 (MT-32 만으로 둠)
                6 if self.cm32p.is_none() => {
                    return St::Cm {
                        idx: 0,
                        ph: 0,
                        fr: Fr::default(),
                    };
                }
                2 if !self.sf_done && self.sf.is_none() => {
                    return St::Sf {
                        slot: 0,
                        ph: 0,
                        fr: Fr::default(),
                    };
                }
                5 if !self.gs_done && self.gs_sf.is_none() => {
                    return St::Sf {
                        slot: 1,
                        ph: 0,
                        fr: Fr::default(),
                    };
                }
                _ => {}
            }
        }
        St::Idle
    }

    /// 롬 음원을 못 열었으면 SoundFont 로 (9.0.23: 롬이 없거나 맞지 않으면 SoundFont, 그것도 없으면 FM), 아니면 다음 코드
    fn rom_failed(&mut self) -> St {
        if !self.sf_done && self.sf.is_none() {
            St::Sf {
                slot: 0,
                ph: 0,
                fr: Fr::default(),
            }
        } else {
            St::Pick
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn mt(
        &mut self,
        cx: &mut Cx<'_>,
        scratch: &mut [u8],
        set: u8,
        ph: u8,
        ctrl: u8,
        fr: Fr,
        nc: usize,
        more: &mut dyn FnMut() -> bool,
    ) -> St {
        let (pick_ctl, pick_pcm) = (self.mt_ctl, self.mt_pcm);
        let picked = [pick_ctl.as_str()];
        let sets: [(&str, &[&str], &str); 2] = [
            ("MT-32", &MT32_CTRL[..], "MT32_PCM.ROM"),
            ("CM-32L", &CM32L_CTRL[..], "CM32L_PCM.ROM"),
        ];
        // 고른 롬 파일(MIDI 탭 롬 풀다운)이 먼저, 안 되면 이름으로 자동으로 찾음 (9.0.23 `mt_ctl_name`·`mt_pcm_name`)
        let sel = if set == MT_PICKED {
            Some(("MT-32/CM-32L", &picked[..], pick_pcm.as_str()))
        } else {
            sets.get(set as usize).copied()
        };
        let Some((label, ctrls, pcm)) = sel else {
            (cx.say)(format_args!(
                "MIDI: no usable MT-32/CM-32L ROM set in MidiSound\\MT32 (MT32_CONTROL.ROM + MT32_PCM.ROM, or CM32L_CONTROL.ROM + CM32L_PCM.ROM)\n"
            ));
            return self.rom_failed();
        };
        let next_set = St::Mt {
            set: if set == MT_PICKED { 0 } else { set + 1 },
            ph: 0,
            ctrl: 0,
            fr: Fr::default(),
            nc: 0,
        };
        let (c, p) = scratch.split_at_mut(CTRL_MAX);
        match ph {
            0 => {
                let found = ctrls
                    .iter()
                    .position(|n| cx.src.size(&path2("\\MidiSound\\MT32\\", n)).is_some());
                match found {
                    Some(i) => match cx.src.size(&path2("\\MidiSound\\MT32\\", ctrls[i])) {
                        Some(sz) if sz <= CTRL_MAX => St::Mt {
                            set,
                            ph: 1,
                            ctrl: i as u8,
                            fr: Fr::new(sz),
                            nc: sz,
                        },
                        _ => next_set,
                    },
                    None => next_set,
                }
            }
            1 => {
                let path = path2("\\MidiSound\\MT32\\", ctrls[ctrl as usize % ctrls.len()]);
                let mut fr = fr;
                match fr.pump(&mut *cx.src, &path, c, more) {
                    Err(()) => next_set,
                    Ok(false) => St::Mt {
                        set,
                        ph,
                        ctrl,
                        fr,
                        nc,
                    },
                    Ok(true) => match cx.src.size(&path2("\\MidiSound\\MT32\\", pcm)) {
                        Some(np) if np <= p.len() => St::Mt {
                            set,
                            ph: 3,
                            ctrl,
                            fr: Fr::new(np),
                            nc,
                        },
                        _ => {
                            (cx.say)(format_args!(
                                "MIDI: {label} control ROM found but {pcm} missing\n"
                            ));
                            next_set
                        }
                    },
                }
            }
            3 => {
                let mut fr = fr;
                match fr.pump(&mut *cx.src, &path2("\\MidiSound\\MT32\\", pcm), p, more) {
                    Err(()) => next_set,
                    Ok(false) => St::Mt {
                        set,
                        ph,
                        ctrl,
                        fr,
                        nc,
                    },
                    Ok(true) => St::Mt {
                        set,
                        ph: 4,
                        ctrl,
                        fr,
                        nc,
                    },
                }
            }
            _ => {
                if ph >= 5 {
                    return self.la_load(cx, scratch, set, ph, fr, nc, more);
                }
                if self.mt_obj.is_none() {
                    self.mt_obj = cx.al.mt32();
                }
                let Some(obj) = self.mt_obj.as_deref_mut() else {
                    (cx.say)(format_args!("MIDI: cannot allocate the MT-32 memory\n"));
                    return self.rom_failed();
                };
                match obj.open(&c[..nc], &p[..fr.size]) {
                    Ok(()) => {
                        let name = obj.control_rom_name();
                        (cx.say)(format_args!("MIDI: {label} ROM {name} loaded\n"));
                        self.mt32_label = label;
                        // 리버브 롬까지 있으면 실기 보드로 (PCM 롬 크기가 보드와 맞아야 함)
                        if la_model(name).is_some_and(|m| m.pcm_size() == fr.size) && la_reverb(cx, name).is_some() {
                            St::Mt { set, ph: 5, ctrl, fr: Fr::new(LA_REVERB_SIZE), nc }
                        } else {
                            self.mt_done()
                        }
                    }
                    Err(e) => {
                        (cx.say)(format_args!("MIDI: {label} ROM does not match ({e:?})\n"));
                        obj.close();
                        next_set
                    }
                }
            }
        }
    }

    /// MT-32 를 내놓고 다음 일로. CM-64: 이어서 CM-32P 롬도 읽는다 (롬이 없으면 조용히 건너뜀 — MT-32 만 남음)
    fn mt_done(&mut self) -> St {
        self.la_obj = None;
        self.mt32 = self.mt_obj.take();
        if self.cm32p.is_none() {
            St::Cm { idx: 0, ph: 0, fr: Fr::default() }
        } else {
            St::Pick
        }
    }

    /// 실기 보드 준비: `ph` 5 리버브 롬 읽기 · 6 보드에 올리기 · 7 펌웨어 부팅 (나눠서). 안 되면 예전 방식(Munt)
    #[allow(clippy::too_many_arguments)]
    fn la_load(&mut self, cx: &mut Cx<'_>, scratch: &mut [u8], set: u8, ph: u8, fr: Fr, nc: usize, more: &mut dyn FnMut() -> bool) -> St {
        let Some(name) = self.mt_obj.as_deref().map(|o| o.control_rom_name()) else {
            return self.mt_done();
        };
        let Some(model) = la_model(name) else {
            return self.mt_done();
        };
        let (c, p) = scratch.split_at_mut(CTRL_MAX);
        let st = |ph, fr| St::Mt { set, ph, ctrl: 0, fr, nc };
        match ph {
            5 => {
                let Some(path) = la_reverb(cx, name) else {
                    return self.mt_done();
                };
                let mut fr = fr;
                match fr.pump(&mut *cx.src, &path, &mut p[LA_REVERB_AT..], more) {
                    Err(()) => self.mt_done(),
                    Ok(false) => st(5, fr),
                    Ok(true) => st(6, fr),
                }
            }
            6 => {
                self.la_obj = cx.al.la();
                let Some(unit) = self.la_obj.as_deref_mut() else {
                    return self.mt_done();
                };
                if !unit.setup(model, &c[..nc], &p[..model.pcm_size()], &p[LA_REVERB_AT..][..LA_REVERB_SIZE]) {
                    return self.mt_done();
                }
                st(7, fr)
            }
            _ => {
                let Some(unit) = self.la_obj.as_deref_mut() else {
                    return self.mt_done();
                };
                loop {
                    if unit.boot(LA_BOOT_STEP) {
                        break;
                    }
                    if !more() {
                        return st(7, fr);
                    }
                }
                if let (Some(unit), Some(obj)) = (self.la_obj.take(), self.mt_obj.as_deref_mut()) {
                    obj.attach_board(unit);
                    (cx.say)(format_args!("MIDI: {name} runs on the emulated LA board\n"));
                }
                self.mt_done()
            }
        }
    }

    /// CM-32P 롬 네 개를 차례로 읽는다: 프로그램 롬은 읽자마자 보드에 올리고, 웨이브 롬은 풀어 4 MiB 공간의 자기 칸에 쓴다.
    /// 하나라도 없거나 안 맞으면 그만두고(보드를 내놓지 않음) 다음 일로 — MT-32 만 남는다
    fn cm(
        &mut self,
        cx: &mut Cx<'_>,
        scratch: &mut [u8],
        idx: u8,
        ph: u8,
        fr: Fr,
        more: &mut dyn FnMut() -> bool,
    ) -> St {
        let i = idx as usize;
        let Some(&name) = CM32P_FILES.get(i) else {
            // 네 개 다 읽음: 보드와 웨이브 공간을 내놓는다
            self.cm32p = self.cm_obj.take();
            self.cm_waves = self.cm_space.take().map(|s| &*s);
            (cx.say)(format_args!("MIDI: CM-32P ROMs loaded (CM-64 = MT-32 + CM-32P)\n"));
            return St::Pick;
        };
        let path = path2("\\MidiSound\\MT32\\", name);
        let want = if i == 0 { PROGRAM_SIZE } else { WAVE_SIZE };
        if ph == 0 {
            return match cx.src.size(&path) {
                Some(sz) if sz == want => St::Cm { idx, ph: 1, fr: Fr::new(sz) },
                found => {
                    if i > 0 || found.is_some() {
                        (cx.say)(format_args!("MIDI: CM-32P ROM {name} missing or wrong size - CM-32P left out\n"));
                    }
                    St::Pick
                }
            };
        }
        let mut fr = fr;
        match fr.pump(&mut *cx.src, &path, scratch, more) {
            Err(()) => {
                (cx.say)(format_args!("MIDI: cannot read CM-32P ROM {name} - CM-32P left out\n"));
                St::Pick
            }
            Ok(false) => St::Cm { idx, ph, fr },
            Ok(true) => {
                let data = &scratch[..want];
                if i == 0 {
                    if self.cm_obj.is_none() {
                        self.cm_obj = cx.al.cm32p();
                    }
                    let ok = self.cm_obj.as_deref_mut().is_some_and(|b| b.setup(data));
                    if !ok {
                        (cx.say)(format_args!("MIDI: cannot start the CM-32P board - CM-32P left out\n"));
                        return St::Pick;
                    }
                } else {
                    if self.cm_space.is_none() {
                        self.cm_space = cx.al.bytes(SPACE_SIZE);
                        if let Some(s) = self.cm_space.as_deref_mut() {
                            clear_space(s);
                        }
                    }
                    let ok = self
                        .cm_space
                        .as_deref_mut()
                        .is_some_and(|s| descramble_bank(data, i - 1, s));
                    if !ok {
                        (cx.say)(format_args!("MIDI: not enough memory for the CM-32P waves - CM-32P left out\n"));
                        return St::Pick;
                    }
                }
                St::Cm { idx: idx + 1, ph: 0, fr: Fr::default() }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn sc(
        &mut self,
        cx: &mut Cx<'_>,
        scratch: &mut [u8],
        mi: u8,
        idx: u8,
        ph: u8,
        fr: Fr,
        more: &mut dyn FnMut() -> bool,
    ) -> St {
        let Some(&(model, label)) =
            [(Sc55Model::Mk2, "SC-55mkII"), (Sc55Model::Mk1, "SC-55")].get(mi as usize)
        else {
            // SC-55 롬이 하나도 안 되면, 자동(0) 일 때 SC-88 롬(`MidiSound\SC88`)이 있으면 그것을 같은 자리에 꽂는다
            if self.sc55_set == 0
                && self.sc88.is_none()
                && SC88_ALIAS[0].iter().chain(SC88_VL_ALIAS).any(|n| cx.src.size(&path2("\\MidiSound\\SC88\\", n)).is_some())
            {
                self.s88_xp = false;
                return St::S88 { idx: 0, ph: 0, fr: Fr::default() };
            }
            // SC-88 도 없으면 SC-88Pro (`MidiSound\SC88PRO`) 를 본다
            if self.sc55_set == 0
                && self.sc88pro.is_none()
                && P88_FILES[0].iter().any(|n| cx.src.size(&path2("\\MidiSound\\SC88PRO\\", n)).is_some())
            {
                self.p88_var = 0;
                return St::P88 { idx: 0, ph: 0, fr: Fr::default() };
            }
            // SC-8850 도 없으면 SC-8820 (`MidiSound\SC8820`)
            if self.sc55_set == 0
                && self.sc8820.is_none()
                && P50_ALIAS[0].iter().all(|n| cx.src.size(&path2("\\MidiSound\\SC8850\\", n)).is_none())
                && P20_ALIAS[0].iter().any(|n| cx.src.size(&path2("\\MidiSound\\SC8820\\", n)).is_some())
            {
                return St::P20 { idx: 0, ph: 0, fr: Fr::default() };
            }
            // SC-88Pro 도 없으면 SC-8850 (`MidiSound\SC8850`)
            if self.sc55_set == 0
                && self.sc8850.is_none()
                && P50_ALIAS[0].iter().any(|n| cx.src.size(&path2("\\MidiSound\\SC8850\\", n)).is_some())
            {
                return St::P50 { idx: 0, ph: 0, fr: Fr::default() };
            }
            (cx.say)(format_args!(
                "MIDI: no usable SC-55 ROM set in MidiSound\\SC55 (rom1/rom2/waverom1/waverom2/rom_sm.bin or the sc55_* set)\n"
            ));
            return self.rom_failed();
        };
        // `Sc55Set` 1 = mkII 만: mkII 가 안 되면 원판으로 넘어가지 않음 (9.0.23 `sc55_load` 의 `sc55_set && m != sc55_set - 1`)
        let next = St::Sc {
            mi: if self.sc55_set == 1 { 2 } else { mi + 1 },
            idx: 0,
            ph: 0,
            fr: Fr::default(),
        };
        let file = |i: u8| path2("\\MidiSound\\SC55\\", SC55_FILES[mi as usize][i as usize]);
        match ph {
            0 => {
                if cx.src.size(&file(0)).is_none() {
                    return next;
                }
                if self.sc_obj.is_none() {
                    self.sc_obj = cx.al.sc55();
                }
                let Some(obj) = self.sc_obj.as_deref_mut() else {
                    (cx.say)(format_args!("MIDI: cannot allocate the SC-55 memory\n"));
                    return self.rom_failed();
                };
                obj.close();
                St::Sc {
                    mi,
                    idx: 0,
                    ph: 1,
                    fr,
                }
            }
            1 => match cx.src.size(&file(idx)) {
                Some(sz) if sz <= scratch.len() => St::Sc {
                    mi,
                    idx,
                    ph: 2,
                    fr: Fr::new_hashed(sz),
                },
                _ => {
                    (cx.say)(format_args!(
                        "MIDI: {label} ROM file {} missing or wrong size\n",
                        SC55_FILES[mi as usize][idx as usize]
                    ));
                    next
                }
            },
            2 => {
                let mut fr = fr;
                match fr.pump(&mut *cx.src, &file(idx), scratch, more) {
                    Err(()) => {
                        (cx.say)(format_args!(
                            "MIDI: {label} ROM file {} missing or wrong size\n",
                            SC55_FILES[mi as usize][idx as usize]
                        ));
                        next
                    }
                    Ok(false) => St::Sc { mi, idx, ph, fr },
                    Ok(true) => {
                        // 내용으로 알아봄: 다른 칸의 롬이면 거부, 표에 없는 내용은 알리고 그대로 씀
                        let name = SC55_FILES[mi as usize][idx as usize];
                        match rom_id(model as u8, idx as usize, &fr.sha.finish()) {
                            RomId::Known(_) => {}
                            RomId::Misplaced(what) => {
                                (cx.say)(format_args!(
                                    "MIDI: {label} ROM file {name} is the wrong ROM ({what}) - skipped\n"
                                ));
                                return next;
                            }
                            RomId::Unknown => (cx.say)(format_args!(
                                "MIDI: {label} ROM file {name} is not in the standard ROM list (SHA-256) - using it anyway\n"
                            )),
                        }
                        let Some(obj) = self.sc_obj.as_deref_mut() else {
                            return St::Idle;
                        };
                        if !obj.load(model, idx as usize, &scratch[..fr.size]) {
                            (cx.say)(format_args!(
                                "MIDI: {label} ROM file {} missing or wrong size\n",
                                SC55_FILES[mi as usize][idx as usize]
                            ));
                            return next;
                        }
                        if idx as usize + 1 >= SC55_NFILE {
                            St::Sc { mi, idx, ph: 3, fr }
                        } else {
                            St::Sc {
                                mi,
                                idx: idx + 1,
                                ph: 1,
                                fr,
                            }
                        }
                    }
                }
            }
            _ => {
                let Some(obj) = self.sc_obj.as_deref_mut() else {
                    return St::Idle;
                };
                if obj.start(model) {
                    (cx.say)(format_args!(
                        "MIDI: {label} ROMs loaded (booting in the background)\n"
                    ));
                    self.sc_label = label;
                    St::Boot(Sc55Boot::new())
                } else {
                    next
                }
            }
        }
    }

    /// SC-88: 펌웨어 하나와 웨이브 롬 칩 넷을 `\MidiSound\SC88\` 에서 읽어 `Sc88Synth` 를 켠다. 하나라도 없으면 SC-88 은 건너뜀
    fn s88(
        &mut self,
        cx: &mut Cx<'_>,
        scratch: &mut [u8],
        idx: u8,
        ph: u8,
        fr: Fr,
        more: &mut dyn FnMut() -> bool,
    ) -> St {
        let i = idx as usize;
        let nsteps = if self.s88_xp { SC88_FILES.len() + 1 } else { SC88_FILES.len() };
        if i >= nsteps {
            let (Some(rom), Some(wave)) = (self.s88_rom.take(), self.s88_wave.take()) else {
                return self.rom_failed();
            };
            let (rom, wave): (&'static [u8], &'static [u8]) = (rom, wave);
            if self.s88_obj.is_none() {
                self.s88_obj = cx.al.sc88();
            }
            let Some(obj) = self.s88_obj.as_deref_mut() else {
                (cx.say)(format_args!("MIDI: cannot allocate the SC-88 memory\n"));
                return self.rom_failed();
            };
            let ok = if self.s88_xp { obj.start_xpgs(rom, wave) } else { obj.start(rom, wave, self.s88_vl) };
            if !ok {
                (cx.say)(format_args!("MIDI: cannot start the SC-88\n"));
                return self.rom_failed();
            }
            (cx.say)(format_args!("MIDI: SC-88 family ROMs loaded (booting in the background)\n"));
            return St::Boot88(Sc55Boot::new());
        };
        let name = if i < SC88_ALIAS.len() { first_present(&mut *cx.src, "\\MidiSound\\SC88\\", SC88_ALIAS[i]) } else { "" };
        // 펌웨어: SC-88 이 없고 SC-88VL 만 있으면 그것을 쓴다 (웨이브 롬은 같음)
        let vl_name = first_present(&mut *cx.src, "\\MidiSound\\SC88\\", SC88_VL_ALIAS);
        let name = if i == 0 && ph == 0 {
            self.s88_vl = cx.src.size(&path2("\\MidiSound\\SC88\\", name)).is_none()
                && cx.src.size(&path2("\\MidiSound\\SC88\\", vl_name)).is_some();
            if self.s88_vl { vl_name } else { name }
        } else if i == 0 && self.s88_vl {
            vl_name
        } else {
            name
        };
        // XPGS: 펌웨어와 5번째 웨이브(2 MiB, 핀 순서)는 XPGS 폴더, 앞 4개 웨이브는 SC88 폴더 것
        let (dir, name) = if self.s88_xp && i == 0 {
            ("\\MidiSound\\XPGS\\", "xpgs_control.bin")
        } else if self.s88_xp && i == SC88_FILES.len() {
            ("\\MidiSound\\XPGS\\", "xpgs_wave4.bin")
        } else {
            ("\\MidiSound\\SC88\\", name)
        };
        if self.s88_xp {
            self.s88_vl = false;
        }
        let path = path2(dir, name);
        let want = if i == 0 { SC88_ROM } else { SC88_WAVE_CHIP };
        if ph == 0 {
            return match cx.src.size(&path) {
                Some(sz) if sz == want => St::S88 { idx, ph: 1, fr: Fr::new(sz) },
                found => {
                    if i > 0 || found.is_some() || self.sc55_set == 3 {
                        (cx.say)(format_args!("MIDI: SC-88 ROM {name} missing or wrong size - SC-88 left out\n"));
                    }
                    self.s88_rom = None;
                    self.s88_wave = None;
                    self.rom_failed()
                }
            };
        }
        let mut fr = fr;
        match fr.pump(&mut *cx.src, &path, scratch, more) {
            Err(()) => {
                (cx.say)(format_args!("MIDI: cannot read SC-88 ROM {name} - SC-88 left out\n"));
                self.rom_failed()
            }
            Ok(false) => St::S88 { idx, ph, fr },
            Ok(true) => {
                let data = &scratch[..want];
                let (dst, off) = if i == 0 {
                    if self.s88_rom.is_none() {
                        self.s88_rom = cx.al.bytes(SC88_ROM);
                    }
                    (self.s88_rom.as_deref_mut(), 0)
                } else {
                    let wlen = SC88_WAVE_CHIP * (SC88_FILES.len() - 1 + usize::from(self.s88_xp));
                    // SC-88 ↔ XPGS 는 웨이브 칸 크기가 다름 — 앞 일이 잡아 둔 칸이 맞지 않으면 새로 (점검 1번)
                    if self.s88_wave.as_deref().is_some_and(|w| w.len() != wlen) {
                        self.s88_wave = None;
                    }
                    if self.s88_wave.is_none() {
                        self.s88_wave = cx.al.bytes(wlen);
                    }
                    (self.s88_wave.as_deref_mut(), (i - 1) * SC88_WAVE_CHIP)
                };
                match dst.and_then(|d| d.get_mut(off..off + want)) {
                    Some(d) => {
                        if i > 0 {
                            // 웨이브 롬(SC-88 의 넷과 XPGS 의 다섯째 모두): 1 MiB 덩어리마다 핀 순서를 풀어 쓴다.
                            // 2026-12-15: 앞의 넷을 풀지 않고 써서 SC-88·XPGS 소리가 내내 지직거렸다 (88emu `WaveRom` 과 같게)
                            for (s, t) in data.as_chunks::<BLOCK>().0.iter().zip(d.as_chunks_mut::<BLOCK>().0.iter_mut()) {
                                descramble_block(s, t);
                            }
                        } else {
                            d.copy_from_slice(data);
                        }
                        // 글자 짝이 뒤집힌 덤프(SC-88VL 등)는 바로잡는다
                        if i == 0 && word_swapped(d) {
                            for p in d.as_chunks_mut::<2>().0.iter_mut() {
                                p.swap(0, 1);
                            }
                        }
                    }
                    None => {
                        (cx.say)(format_args!("MIDI: not enough memory for the SC-88 ROMs - SC-88 left out\n"));
                        self.s88_rom = None;
                        self.s88_wave = None;
                        return self.rom_failed();
                    }
                }
                St::S88 { idx: idx + 1, ph: 0, fr: Fr::default() }
            }
        }
    }

    /// SC-88Pro 계열: 펌웨어 하나와 웨이브 롬 셋(A 8 MiB · B 8 MiB · C 4 MiB, 핀 순서 그대로)을 읽는다.
    /// `p88_var` 0 = SC-88Pro·VE-GS Pro (`\MidiSound\SC88PRO\`), 1 = SC-880 (펌웨어는 `\MidiSound\SC880\`, 웨이브는 SC88PRO 것),
    /// 2 = SK-88Pro (프로그램 EPROM 을 `\MidiSound\SK88PRO\` 에서 읽어 SC-88Pro 펌웨어와 2 MiB 이미지로 짠다 — 마지막 칸).
    /// 웨이브는 큰 칸에 바로 읽은 뒤 1 MiB 덩어리마다 한 단계씩 핀 순서를 푼다 (`ph` 2, 덩어리 번호는 `fr.off`).
    /// 파일이 하나라도 없으면 그 기종은 건너뜀
    fn p88(
        &mut self,
        cx: &mut Cx<'_>,
        scratch: &mut [u8],
        idx: u8,
        ph: u8,
        fr: Fr,
        more: &mut dyn FnMut() -> bool,
    ) -> St {
        let i = idx as usize;
        let var = self.p88_var;
        let label = p88_label(var);
        if i >= p88_steps(var) {
            let (Some(rom), Some(wave)) = (self.p88_rom.take(), self.p88_wave.take()) else {
                return self.rom_failed();
            };
            let (rom, wave): (&'static [u8], &'static [u8]) = (rom, wave);
            if self.p88_obj.is_none() {
                self.p88_obj = cx.al.sc88pro();
            }
            let Some(obj) = self.p88_obj.as_deref_mut() else {
                (cx.say)(format_args!("MIDI: cannot allocate the {label} memory\n"));
                return self.rom_failed();
            };
            let variant = match var {
                1 => crate::sc88::pro::Variant::Sc880,
                2 => crate::sc88::pro::Variant::Sk88Pro,
                _ => crate::sc88::pro::Variant::Sc88Pro,
            };
            if !obj.start_variant(rom, wave, variant) {
                (cx.say)(format_args!("MIDI: cannot start the {label}\n"));
                return self.rom_failed();
            }
            (cx.say)(format_args!("MIDI: {label} ROMs loaded (booting in the background)\n"));
            return St::BootP88(Sc55Boot::new());
        };
        let (mut dir, mut names, want) = p88_spec(var, i);
        let mut found = names.iter().find(|n| cx.src.size(&path2(dir, n)) == Some(want));
        // VE-GS Pro 펌웨어는 자기 폴더(`\MidiSound\VEGSPRO\`)에 있어도 된다
        if found.is_none() && var == 0 && i == 0 {
            const VE: &[&str] = &["vegspro_control.bin"];
            if let Some(n) = VE.iter().find(|n| cx.src.size(&path2("\\MidiSound\\VEGSPRO\\", n)) == Some(want)) {
                dir = "\\MidiSound\\VEGSPRO\\";
                names = VE;
                found = Some(n);
            }
        }
        let Some(&name) = found else {
            (cx.say)(format_args!("MIDI: {label} ROM {} missing or wrong size - {label} left out\n", names[0]));
            self.p88_rom = None;
            self.p88_wave = None;
            return self.rom_failed();
        };
        let path = path2(dir, name);
        // 마지막 칸(SK-88Pro 프로그램)과 펌웨어 칸은 임시 자리를 거치고, 웨이브는 최종 칸에 바로 읽는다
        let wave_slot = (1..=3).contains(&i);
        match ph {
            0 => {
                // 앞 일이 다른 변종(1 MiB ↔ 2 MiB)으로 잡아 둔 칸이면 크기가 맞지 않으므로 새로 잡는다 (2026-12-13 점검 1번: 읽는 중 기종 바꾸기 패닉)
                if self.p88_rom.as_deref().is_some_and(|r| r.len() != p88_rom_size(var)) {
                    self.p88_rom = None;
                }
                if self.p88_rom.is_none() {
                    self.p88_rom = cx.al.bytes(p88_rom_size(var));
                }
                if self.p88_wave.is_none() {
                    self.p88_wave = cx.al.bytes(P88_WAVE_TOTAL);
                }
                if self.p88_rom.is_none() || self.p88_wave.is_none() {
                    (cx.say)(format_args!("MIDI: not enough memory for the {label} ROMs - {label} left out\n"));
                    self.p88_rom = None;
                    self.p88_wave = None;
                    return self.rom_failed();
                }
                St::P88 { idx, ph: 1, fr: Fr::new(want) }
            }
            1 => {
                let mut fr = fr;
                let off = P88_WAVE_OFF[i.min(3)];
                let buf: &mut [u8] = if !wave_slot {
                    &mut scratch[..want]
                } else {
                    match self.p88_wave.as_deref_mut().and_then(|w| w.get_mut(off..off + want)) {
                        Some(b) => b,
                        None => return self.rom_failed(),
                    }
                };
                match fr.pump(&mut *cx.src, &path, buf, more) {
                    Err(()) => {
                        (cx.say)(format_args!("MIDI: cannot read {label} ROM {name} - {label} left out\n"));
                        self.p88_rom = None;
                        self.p88_wave = None;
                        self.rom_failed()
                    }
                    Ok(false) => St::P88 { idx, ph, fr },
                    Ok(true) if i == 0 => {
                        // 펌웨어: 글자 짝을 바로잡아 놓는다 (SK-88Pro 는 앞 1 MiB 에 SC-88Pro 펌웨어를 임시로 둠)
                        let Some(dst) = self.p88_rom.as_deref_mut().and_then(|d| d.get_mut(..want)) else {
                            (cx.say)(format_args!("MIDI: {label} firmware does not fit - {label} left out\n"));
                            self.p88_rom = None;
                            self.p88_wave = None;
                            return self.rom_failed();
                        };
                        {
                            dst.copy_from_slice(&scratch[..want]);
                            if word_swapped(dst) {
                                for p in dst.as_chunks_mut::<2>().0.iter_mut() {
                                    p.swap(0, 1);
                                }
                            }
                        }
                        St::P88 { idx: idx + 1, ph: 0, fr: Fr::default() }
                    }
                    Ok(true) if !wave_slot => {
                        // SK-88Pro 프로그램 EPROM (512 KiB): 글자 짝을 바로잡고, 앞서 읽어 둔 SC-88Pro 펌웨어(1 MiB)와 2 MiB 이미지로 짠다
                        if word_swapped(&scratch[..want]) {
                            for p in scratch[..want].as_chunks_mut::<2>().0.iter_mut() {
                                p.swap(0, 1);
                            }
                        }
                        let (prog, rest) = scratch.split_at_mut(want);
                        let ok = match self.p88_rom.as_deref_mut() {
                            Some(out) if out.len() == 2 << 20 => {
                                let ctl = &mut rest[..1 << 20];
                                ctl.copy_from_slice(&out[..1 << 20]);
                                crate::sc88::pro::build_sk88pro_image(prog, ctl, out)
                            }
                            _ => false,
                        };
                        if !ok {
                            (cx.say)(format_args!("MIDI: cannot build the SK-88Pro image - SK-88Pro left out\n"));
                            self.p88_rom = None;
                            self.p88_wave = None;
                            return self.rom_failed();
                        }
                        St::P88 { idx: idx + 1, ph: 0, fr: Fr::default() }
                    }
                    Ok(true) => St::P88 { idx, ph: 2, fr: Fr::new(want) },
                }
            }
            _ => {
                // 1 MiB 덩어리 하나: 임시 자리에 베낀 뒤 핀 순서를 풀어 제자리에 쓴다
                let block = fr.off / BLOCK;
                let off = P88_WAVE_OFF[i.min(3)] + block * BLOCK;
                if let Some(dst) = self.p88_wave.as_deref_mut().and_then(|w| w.get_mut(off..off + BLOCK)) {
                    scratch[..BLOCK].copy_from_slice(dst);
                    descramble_block(&scratch[..BLOCK], dst);
                }
                let mut fr = fr;
                fr.off += BLOCK;
                if fr.off >= want {
                    St::P88 { idx: idx + 1, ph: 0, fr: Fr::default() }
                } else {
                    St::P88 { idx, ph, fr }
                }
            }
        }
    }

    /// SC-55 계열 변종(SC-155 · SC-55ST · SC-B55 · SCC-1A): 칸마다 파일을 읽어 `load_variant` 로 넣고 `start_variant` 로 켠다.
    /// 파일 자리와 크기는 `v55_spec`. 하나라도 없거나 크기가 틀리면 그 기종은 건너뜀
    fn v55(&mut self, cx: &mut Cx<'_>, scratch: &mut [u8], idx: u8, ph: u8, fr: Fr, more: &mut dyn FnMut() -> bool) -> St {
        let variant = v55_variant(self.v55_var);
        let label = variant.name();
        let i = idx as usize;
        if i >= v55_files(self.v55_var) {
            let Some(obj) = self.sc_obj.as_deref_mut() else {
                return St::Idle;
            };
            if obj.start_variant(variant) {
                (cx.say)(format_args!("MIDI: {label} ROMs loaded (booting in the background)\n"));
                self.sc_label = label;
                // SC-155 는 켠 직후 공장 초기화가 있어야 음색이 바뀜 (에뮬 약 10 초, 나눠 돌림)
                if self.v55_var == 1 {
                    return St::V55Reset { pos: 0 };
                }
                return St::Boot(Sc55Boot::new());
            }
            (cx.say)(format_args!("MIDI: cannot start the {label}\n"));
            return self.rom_failed();
        }
        let (cands, want) = v55_spec(self.v55_var, i);
        let found = cands.iter().find(|(d, n)| cx.src.size(&path2(d, n)) == Some(want));
        let Some(&(dir, name)) = found else {
            (cx.say)(format_args!("MIDI: {label} ROM {} missing or wrong size - {label} left out\n", cands[0].1));
            return self.rom_failed();
        };
        let path = path2(dir, name);
        match ph {
            0 => {
                if i == 0 {
                    if self.sc_obj.is_none() {
                        self.sc_obj = cx.al.sc55();
                    }
                    let Some(obj) = self.sc_obj.as_deref_mut() else {
                        (cx.say)(format_args!("MIDI: cannot allocate the {label} memory\n"));
                        return self.rom_failed();
                    };
                    obj.close();
                }
                St::V55 { idx, ph: 1, fr: Fr::new(want) }
            }
            _ => {
                let mut fr = fr;
                match fr.pump(&mut *cx.src, &path, &mut scratch[..want], more) {
                    Err(()) => {
                        (cx.say)(format_args!("MIDI: cannot read {label} ROM {name} - {label} left out\n"));
                        self.rom_failed()
                    }
                    Ok(false) => St::V55 { idx, ph, fr },
                    Ok(true) => {
                        let Some(obj) = self.sc_obj.as_deref_mut() else {
                            return St::Idle;
                        };
                        if !obj.load_variant(variant, i, &scratch[..want]) {
                            (cx.say)(format_args!("MIDI: {label} ROM {name} rejected - {label} left out\n"));
                            return self.rom_failed();
                        }
                        St::V55 { idx: idx + 1, ph: 0, fr: Fr::default() }
                    }
                }
            }
        }
    }

    /// SC-155 공장 초기화 (배터리 램이 비어 있으면 파트 설정이 엉망이라 음색이 안 바뀜): 에뮬 시간 약 10 초를 조금씩 나눠 돌린다.
    /// `pos` 는 지금까지 돌린 표본 수. 끝나면 부팅 단계로
    fn v55_reset(&mut self, pos: u32, more: &mut dyn FnMut() -> bool) -> St {
        let Some(obj) = self.sc_obj.as_deref_mut() else {
            return St::Idle;
        };
        let mut pos = pos;
        loop {
            if obj.factory_reset_step(&mut pos, 1024) {
                self.sc_label = v55_variant(self.v55_var).name();
                return St::Boot(Sc55Boot::new());
            }
            if !more() {
                return St::V55Reset { pos };
            }
        }
    }

    /// SC-8820: CPU 롬 64 KiB · 프로그램 2 MiB · 웨이브 16 MiB · 웨이브 8 MiB 를 모두 최종 자리에 바로 읽는다 (보드가 빌려 쓴다).
    /// 파일이 하나라도 없으면 SC-8820 은 건너뜀
    fn p20(
        &mut self,
        cx: &mut Cx<'_>,
        idx: u8,
        ph: u8,
        fr: Fr,
        more: &mut dyn FnMut() -> bool,
    ) -> St {
        let i = idx as usize;
        if i >= P20_ALIAS.len() {
            let (Some(cpu), Some(program), Some(w0), Some(w1)) =
                (self.p20_bufs[0].take(), self.p20_bufs[1].take(), self.p20_bufs[2].take(), self.p20_bufs[3].take())
            else {
                return self.rom_failed();
            };
            let (cpu, program, w0, w1): (&'static [u8], &'static [u8], &'static [u8], &'static [u8]) =
                (cpu, program, w0, w1);
            if self.p20_obj.is_none() {
                self.p20_obj = cx.al.sc8820();
            }
            let Some(obj) = self.p20_obj.as_deref_mut() else {
                (cx.say)(format_args!("MIDI: cannot allocate the SC-8820 memory\n"));
                return self.rom_failed();
            };
            if !obj.start(cpu, program, w0, w1) {
                (cx.say)(format_args!("MIDI: cannot start the SC-8820\n"));
                return self.rom_failed();
            }
            (cx.say)(format_args!("MIDI: SC-8820 ROMs loaded (booting in the background)\n"));
            return St::BootP20(Sc55Boot::new());
        }
        let want = P20_SIZES[i];
        let pname = first_present(&mut *cx.src, "\\MidiSound\\SC8820\\", P20_ALIAS[i]);
        let path = path2("\\MidiSound\\SC8820\\", pname);
        if cx.src.size(&path) != Some(want) {
            (cx.say)(format_args!("MIDI: SC-8820 ROM {} missing or wrong size - SC-8820 left out\n", pname));
            self.p20_bufs = [None, None, None, None];
            return self.rom_failed();
        }
        match ph {
            0 => {
                if self.p20_bufs[i].is_none() {
                    self.p20_bufs[i] = cx.al.bytes(want);
                    if self.p20_bufs[i].is_none() {
                        (cx.say)(format_args!("MIDI: not enough memory for the SC-8820 ROMs - SC-8820 left out\n"));
                        self.p20_bufs = [None, None, None, None];
                        return self.rom_failed();
                    }
                }
                St::P20 { idx, ph: 1, fr: Fr::new(want) }
            }
            _ => {
                let mut fr = fr;
                let Some(buf) = self.p20_bufs[i].as_deref_mut() else {
                    return self.rom_failed();
                };
                match fr.pump(&mut *cx.src, &path, buf, more) {
                    Err(()) => {
                        (cx.say)(format_args!("MIDI: cannot read SC-8820 ROM {} - SC-8820 left out\n", pname));
                        self.p20_bufs = [None, None, None, None];
                        self.rom_failed()
                    }
                    Ok(false) => St::P20 { idx, ph, fr },
                    Ok(true) => St::P20 { idx: idx + 1, ph: 0, fr: Fr::default() },
                }
            }
        }
    }

    /// SC-8820 부팅·GS 리셋 처리를 시간이 허락하는 만큼 (적어도 한 덩이)
    fn boot_p20(&mut self, mut b: Sc55Boot, more: &mut dyn FnMut() -> bool) -> St {
        let Some(obj) = self.p20_obj.as_deref_mut() else {
            return St::Idle;
        };
        loop {
            if b.step(obj as &mut dyn GsSynth, 1) {
                self.sc8820 = self.p20_obj.take();
                return St::Pick;
            }
            if !more() {
                return St::BootP20(b);
            }
        }
    }

    /// SC-8850: CPU 롬·데이터 플래시·풀린 웨이브(32 MiB)는 최종 자리에 바로 읽고, 프로그램 1 MiB 는 임시 자리에 읽었다가 켤 때 보드가 복사해 간다.
    /// 파일이 하나라도 없으면 SC-8850 은 건너뜀
    fn p50(
        &mut self,
        cx: &mut Cx<'_>,
        scratch: &mut [u8],
        idx: u8,
        ph: u8,
        fr: Fr,
        more: &mut dyn FnMut() -> bool,
    ) -> St {
        let i = idx as usize;
        if i >= P50_FILES.len() {
            let (Some(cpu), Some(data), Some(wave)) =
                (self.p50_bufs[0].take(), self.p50_bufs[1].take(), self.p50_bufs[2].take())
            else {
                return self.rom_failed();
            };
            let (cpu, data, wave): (&'static [u8], &'static [u8], &'static [u8]) = (cpu, data, wave);
            if self.p50_obj.is_none() {
                self.p50_obj = cx.al.sc8850();
            }
            let Some(obj) = self.p50_obj.as_deref_mut() else {
                (cx.say)(format_args!("MIDI: cannot allocate the SC-8850 memory\n"));
                return self.rom_failed();
            };
            if !obj.start(cpu, &scratch[..P50_SIZES[3]], data, wave) {
                (cx.say)(format_args!("MIDI: cannot start the SC-8850\n"));
                return self.rom_failed();
            }
            (cx.say)(format_args!("MIDI: SC-8850 ROMs loaded (booting in the background)\n"));
            return St::BootP50(Sc55Boot::new());
        }
        let want = P50_SIZES[i];
        let pname = first_present(&mut *cx.src, "\\MidiSound\\SC8850\\", P50_ALIAS[i]);
        let path = path2("\\MidiSound\\SC8850\\", pname);
        if cx.src.size(&path) != Some(want) {
            (cx.say)(format_args!("MIDI: SC-8850 ROM {} missing or wrong size - SC-8850 left out\n", pname));
            self.p50_bufs = [None, None, None];
            return self.rom_failed();
        }
        match ph {
            0 => {
                if i < 3 && self.p50_bufs[i].is_none() {
                    self.p50_bufs[i] = cx.al.bytes(want);
                    if self.p50_bufs[i].is_none() {
                        (cx.say)(format_args!("MIDI: not enough memory for the SC-8850 ROMs - SC-8850 left out\n"));
                        self.p50_bufs = [None, None, None];
                        return self.rom_failed();
                    }
                }
                St::P50 { idx, ph: 1, fr: Fr::new(want) }
            }
            _ => {
                let mut fr = fr;
                let buf: &mut [u8] = if i < 3 {
                    match self.p50_bufs[i].as_deref_mut() {
                        Some(b) => b,
                        None => return self.rom_failed(),
                    }
                } else {
                    &mut scratch[..want]
                };
                match fr.pump(&mut *cx.src, &path, buf, more) {
                    Err(()) => {
                        (cx.say)(format_args!("MIDI: cannot read SC-8850 ROM {} - SC-8850 left out\n", pname));
                        self.p50_bufs = [None, None, None];
                        self.rom_failed()
                    }
                    Ok(false) => St::P50 { idx, ph, fr },
                    Ok(true) => St::P50 { idx: idx + 1, ph: 0, fr: Fr::default() },
                }
            }
        }
    }

    /// SC-8850 부팅·GS 리셋 처리를 시간이 허락하는 만큼 (적어도 한 덩이)
    fn boot_p50(&mut self, mut b: Sc55Boot, more: &mut dyn FnMut() -> bool) -> St {
        let Some(obj) = self.p50_obj.as_deref_mut() else {
            return St::Idle;
        };
        loop {
            if b.step(obj as &mut dyn GsSynth, 1) {
                self.sc8850 = self.p50_obj.take();
                return St::Pick;
            }
            if !more() {
                return St::BootP50(b);
            }
        }
    }

    /// JV-1080: CPU 롬·프로그램은 최종 자리에 바로 읽고, 웨이브 칩 넷(각 2 MiB)은 임시 자리에 읽어 1 MiB 씩 핀 순서를 풀어 8 MiB 자리에 놓는다
    /// (한 걸음 = 64 KiB 조각 읽기 몇 개 또는 1 MiB 풀기 하나 — MSX 코어를 오래 잡지 않음). 파일이 하나라도 없으면 JV-1080 은 건너뜀
    fn jv(&mut self, cx: &mut Cx<'_>, scratch: &mut [u8], idx: u8, ph: u8, fr: Fr, more: &mut dyn FnMut() -> bool) -> St {
        let i = idx as usize;
        let fail = |l: &mut Self| {
            l.jv_bufs = [None, None, None];
            l.rom_failed()
        };
        if i >= JV_ALIAS.len() {
            let (Some(cpu), Some(program), Some(wave)) = (self.jv_bufs[0].take(), self.jv_bufs[1].take(), self.jv_bufs[2].take()) else {
                return self.rom_failed();
            };
            let (cpu, program, wave): (&'static [u8], &'static [u8], &'static [u8]) = (cpu, program, wave);
            if self.jv_obj.is_none() {
                self.jv_obj = cx.al.jv1080();
            }
            let Some(obj) = self.jv_obj.as_deref_mut() else {
                (cx.say)(format_args!("MIDI: cannot allocate the JV-1080 memory\n"));
                return self.rom_failed();
            };
            if !obj.start(cpu, program, wave) {
                (cx.say)(format_args!("MIDI: cannot start the JV-1080\n"));
                return self.rom_failed();
            }
            (cx.say)(format_args!("MIDI: JV-1080 ROMs loaded (booting in the background)\n"));
            return St::BootJv { n: 0, warm: 0 };
        }
        let want = JV_SIZES[i];
        let pname = first_present(&mut *cx.src, JV_DIR, JV_ALIAS[i]);
        let path = path2(JV_DIR, pname);
        match ph {
            0 => {
                if cx.src.size(&path) != Some(want) {
                    (cx.say)(format_args!("MIDI: JV-1080 ROM {} missing or wrong size - JV-1080 left out\n", pname));
                    return fail(self);
                }
                let (slot, size) = if i < 2 { (i, want) } else { (2, JV_CHIP * 4) };
                if self.jv_bufs[slot].is_none() {
                    self.jv_bufs[slot] = cx.al.bytes(size);
                    if self.jv_bufs[slot].is_none() {
                        (cx.say)(format_args!("MIDI: not enough memory for the JV-1080 ROMs - JV-1080 left out\n"));
                        return fail(self);
                    }
                }
                St::Jv { idx, ph: 1, fr: Fr::new(want) }
            }
            1 => {
                let mut fr = fr;
                let buf: &mut [u8] = if i < 2 {
                    match self.jv_bufs[i].as_deref_mut() {
                        Some(b) => b,
                        None => return fail(self),
                    }
                } else {
                    match scratch.get_mut(..want) {
                        Some(b) => b,
                        None => return fail(self),
                    }
                };
                match fr.pump(&mut *cx.src, &path, buf, more) {
                    Err(()) => {
                        (cx.say)(format_args!("MIDI: cannot read JV-1080 ROM {} - JV-1080 left out\n", pname));
                        fail(self)
                    }
                    Ok(false) => St::Jv { idx, ph, fr },
                    Ok(true) if i < 2 => St::Jv { idx: idx + 1, ph: 0, fr: Fr::default() },
                    Ok(true) => St::Jv { idx, ph: 2, fr },
                }
            }
            _ => {
                // 웨이브 칩 (i - 2) 의 앞(ph 2)·뒤(ph 3) 1 MiB 를 풀어 8 MiB 자리의 제 칸에
                let chip = i - 2;
                let mut chips: [&[u8]; 4] = [&[]; 4];
                chips[chip] = &scratch[..JV_CHIP];
                let ok = self.jv_bufs[2].as_deref_mut().is_some_and(|w| descramble_wave_block(chips, chip * 2 + usize::from(ph - 2), w));
                if !ok {
                    return fail(self);
                }
                if ph == 2 { St::Jv { idx, ph: 3, fr } } else { St::Jv { idx: idx + 1, ph: 0, fr: Fr::default() } }
            }
        }
    }

    /// JV-1080 켜는 시간표(공장 초기화 → SHIFT + PERFORM = GM 모드, 약 10 초 어치 표본)를 512 표본 덩이씩 시간이 허락하는 만큼 돌린 뒤 GM System On
    fn boot_jv(&mut self, cx: &mut Cx<'_>, mut n: u32, mut warm: u32, more: &mut dyn FnMut() -> bool) -> St {
        let Some(obj) = self.jv_obj.as_deref_mut() else {
            return St::Idle;
        };
        let (mut l, mut r) = ([0i32; 512], [0i32; 512]);
        loop {
            obj.render(&mut l, &mut r);
            n += 1;
            if warm > 0 {
                warm -= 1;
                if warm == 0 {
                    self.jv1080 = self.jv_obj.take();
                    return St::Pick;
                }
            } else if obj.booted() {
                obj.reset();
                warm = JV_WARM;
            } else if n >= JV_BOOT_MAX {
                (cx.say)(format_args!("MIDI: JV-1080 did not finish booting - JV-1080 left out\n"));
                obj.close();
                return self.rom_failed();
            }
            if !more() {
                return St::BootJv { n, warm };
            }
        }
    }

    /// XV-3080: 세 파일을 최종 자리에 바로 읽는다 (웨이브 32 MiB 는 풀어 둔 것이라 그대로 — 64 KiB 조각씩, MSX 코어를 오래 잡지 않음).
    /// 하나라도 없거나 크기가 틀리면 XV-3080 은 건너뜀
    fn xv(&mut self, cx: &mut Cx<'_>, idx: u8, ph: u8, fr: Fr, more: &mut dyn FnMut() -> bool) -> St {
        let i = idx as usize;
        let fail = |l: &mut Self| {
            l.xv_bufs = [None, None, None];
            l.rom_failed()
        };
        if i >= XV_ALIAS.len() {
            let (Some(cpu), Some(program), Some(wave)) = (self.xv_bufs[0].take(), self.xv_bufs[1].take(), self.xv_bufs[2].take()) else {
                return self.rom_failed();
            };
            let (cpu, program, wave): (&'static [u8], &'static [u8], &'static [u8]) = (cpu, program, wave);
            if self.xv_obj.is_none() {
                self.xv_obj = cx.al.xv3080();
            }
            let Some(obj) = self.xv_obj.as_deref_mut() else {
                (cx.say)(format_args!("MIDI: cannot allocate the XV-3080 memory\n"));
                return self.rom_failed();
            };
            (cx.say)(format_args!("MIDI: XV-3080 ROMs loaded (booting in the background)\n"));
            // 켜는 동안은 짝 도우미 없이 (다 켠 뒤 되돌림). 전원 넣기(`start`)도 켜기 첫 판이 한다
            // 다시 읽을 때는 앞서 떼어 둔 도우미 길이 `xv_par` 에 있으므로 `None` 으로 덮지 않는다 (점검 24번: 한 코어로만 돌던 것)
            if let Some(p) = obj.par() {
                self.xv_par = Some(p);
            }
            obj.set_par(None);
            self.xv_roms = Some((cpu, program, wave));
            return St::BootXv { n: 0, warm: 0 };
        }
        let want = XV_SIZES[i];
        let pname = first_present(&mut *cx.src, XV_DIR, XV_ALIAS[i]);
        let path = path2(XV_DIR, pname);
        match ph {
            0 => {
                if cx.src.size(&path) != Some(want) {
                    (cx.say)(format_args!("MIDI: XV-3080 ROM {} missing or wrong size - XV-3080 left out\n", pname));
                    return fail(self);
                }
                if self.xv_bufs[i].is_none() {
                    self.xv_bufs[i] = cx.al.bytes(want);
                    if self.xv_bufs[i].is_none() {
                        (cx.say)(format_args!("MIDI: not enough memory for the XV-3080 ROMs - XV-3080 left out\n"));
                        return fail(self);
                    }
                }
                St::Xv { idx, ph: 1, fr: Fr::new(want) }
            }
            _ => {
                let mut fr = fr;
                let Some(buf) = self.xv_bufs[i].as_deref_mut() else { return fail(self) };
                match fr.pump(&mut *cx.src, &path, buf, more) {
                    Err(()) => {
                        (cx.say)(format_args!("MIDI: cannot read XV-3080 ROM {} - XV-3080 left out\n", pname));
                        fail(self)
                    }
                    Ok(false) => St::Xv { idx, ph, fr },
                    Ok(true) => St::Xv { idx: idx + 1, ph: 0, fr: Fr::default() },
                }
            }
        }
    }

    /// XV-3080 켜는 시간표(8 초 → 공장 초기화 → GM 키, 약 16 초 어치 — 이 PC 에서 CPU 로 약 6 초)를 소리 없이 돌린 뒤 GM System On.
    /// 일꾼 코어가 있으면 칸 [`BOOT_SLOT`] 에 1 초 어치씩 맡기고 MSX 코어는 끝났나만 본다 (CLAUDE.md 1번 — 느린 일은 다른 코어).
    /// 일꾼이 없으면 이 코어의 프레임 몫(`more`) 안에서 작은 덩이씩 — MSX·소리는 멈추지 않지만 켜기가 오래 걸린다 (XV-3080 은 일꾼 둘이 안 되면 꽂지 않으므로 드묾)
    fn boot_xv(&mut self, cx: &mut Cx<'_>, mut n: u32, mut warm: u32, more: &mut dyn FnMut() -> bool, bg: Option<&dyn crate::msx::Fork>) -> St {
        // 일꾼에 맡겨 둔 판: 끝났으면 음원을 되찾는다 (그 사이 새로 읽은 음원이 있으면 옛것은 버림)
        if self.xv_job_on {
            let Some(f) = bg else { return St::BootXv { n, warm } };
            if !f.poll(BOOT_SLOT) {
                let hz = f.clock_hz();
                if hz > 0 && f.clock().saturating_sub(self.xv_since) >= hz.saturating_mul(XV_JOB_WAIT_SECS) {
                    // 일꾼이 판을 쥔 채 끝내지 못함: 판(과 그 안의 음원)은 일꾼 몫으로 두고 손을 뗀다 — 다시 만지지 않으므로 안전, 메모리만 남음
                    (cx.say)(format_args!("MIDI: XV-3080 boot did not come back from the worker - XV-3080 left out\n"));
                    self.xv_job = None;
                    self.xv_job_on = false;
                    return self.rom_failed();
                }
                return St::BootXv { n, warm };
            }
            self.xv_job_on = false;
            let (back, failed) = self.xv_job.as_deref_mut().map_or((None, false), |j| (j.s.take(), core::mem::take(&mut j.failed)));
            if self.xv_obj.is_none() {
                self.xv_obj = back;
                if failed {
                    (cx.say)(format_args!("MIDI: cannot start the XV-3080\n"));
                    return self.rom_failed();
                }
            }
            n += XV_JOB / XV_CHUNK;
        }
        let Some(obj) = self.xv_obj.as_deref_mut() else {
            return St::Idle;
        };
        if warm == 0 && (self.xv_roms.is_some() || !obj.booted()) {
            if n >= XV_BOOT_MAX {
                (cx.say)(format_args!("MIDI: XV-3080 did not finish booting - XV-3080 left out\n"));
                obj.close();
                return self.rom_failed();
            }
            if let Some(f) = bg.filter(|f| f.lanes() >= 2 && f.has_slot(BOOT_SLOT)) {
                if self.xv_job.is_none() {
                    self.xv_job = cx.al.xv_boot();
                }
                if let Some(job) = self.xv_job.as_deref_mut() {
                    job.s = self.xv_obj.take();
                    job.start = self.xv_roms.take();
                    if f.spawn(BOOT_SLOT, &mut *job) {
                        self.xv_job_on = true;
                        self.xv_since = f.clock();
                        return St::BootXv { n, warm };
                    }
                    // 못 맡김 (칸이 막 찼음 등): 되찾아 이 코어에서
                    self.xv_obj = job.s.take();
                    self.xv_roms = job.start.take();
                }
            }
        }
        let Some(obj) = self.xv_obj.as_deref_mut() else {
            return St::Idle;
        };
        // 일꾼이 없음: 전원 넣기(약 9 ms)도 이 코어에서 한 걸음으로
        if let Some((cpu, program, wave)) = self.xv_roms.take() {
            if !obj.start(cpu, program, wave) {
                (cx.say)(format_args!("MIDI: cannot start the XV-3080\n"));
                return self.rom_failed();
            }
            if !more() {
                return St::BootXv { n, warm };
            }
        }
        let (mut l, mut r) = ([0i32; 128], [0i32; 128]);
        loop {
            if warm > 0 {
                obj.render(&mut l, &mut r);
                warm -= 1;
                if warm == 0 {
                    obj.set_par(self.xv_par.take()); // 짝 도우미 길 되돌림 (연주 때 일꾼이 남으면 XP 두 칩을 나눔)
                    self.xv3080 = self.xv_obj.take();
                    return St::Pick;
                }
            } else if obj.boot_run(XV_CHUNK) {
                obj.reset();
                warm = XV_WARM;
            } else {
                n += 1;
                if n >= XV_BOOT_MAX {
                    (cx.say)(format_args!("MIDI: XV-3080 did not finish booting - XV-3080 left out\n"));
                    obj.close();
                    return self.rom_failed();
                }
            }
            if !more() {
                return St::BootXv { n, warm };
            }
        }
    }

    /// MV-30: 부트 롬·디스크·글꼴은 자리에 바로 읽고, 웨이브 여섯(A~C = CM-32P 웨이브 롬, D~F)은 임시 자리에 읽어 4 MiB 공간(처음 0xFF)의 제 칸에 풀어 놓는다.
    /// 웨이브 A~C 는 `\MidiSound\MV30\` 에 없으면 CM-64 의 `\MidiSound\MT32\` 에서 찾는다. 글꼴이 없으면 LCD 글자만 빈칸. 그 밖에 하나라도 없으면 MV-30 은 건너뜀
    fn mv(&mut self, cx: &mut Cx<'_>, scratch: &mut [u8], idx: u8, ph: u8, fr: Fr, more: &mut dyn FnMut() -> bool) -> St {
        let i = idx as usize;
        let fail = |l: &mut Self| {
            l.mv_bufs = [None, None, None, None];
            l.rom_failed()
        };
        if i >= MV_ALIAS.len() {
            let (Some(boot), Some(disk), Some(waves)) = (self.mv_bufs[0].take(), self.mv_bufs[1].take(), self.mv_bufs[3].take()) else {
                return self.rom_failed();
            };
            let font: &'static [u8] = match self.mv_bufs[2].take() {
                Some(f) => &f[..self.mv_font_len.min(f.len())],
                None => &[],
            };
            let (boot, disk, waves): (&'static [u8], &'static [u8], &'static [u8]) = (boot, disk, waves);
            if self.mv_obj.is_none() {
                self.mv_obj = cx.al.mv30();
            }
            let Some(obj) = self.mv_obj.as_deref_mut() else {
                (cx.say)(format_args!("MIDI: cannot allocate the MV-30 memory\n"));
                return self.rom_failed();
            };
            if !obj.start(boot, disk, waves, font) {
                (cx.say)(format_args!("MIDI: cannot start the MV-30\n"));
                return self.rom_failed();
            }
            (cx.say)(format_args!("MIDI: MV-30 ROMs and system disk loaded (booting in the background)\n"));
            return St::BootMv;
        }
        // 웨이브 A~C: MV30 폴더에 없으면 MT32 폴더
        let dir = if (3..6).contains(&i) && cx.src.size(&path2(MV_DIR, MV_ALIAS[i][0])).is_none() { "\\MidiSound\\MT32\\" } else { MV_DIR };
        let pname = first_present(&mut *cx.src, dir, MV_ALIAS[i]);
        let path = path2(dir, pname);
        let want = MV_SIZES[i];
        match ph {
            0 => {
                let size = cx.src.size(&path);
                if i == 2 && size.is_none_or(|z| z == 0 || z > want) {
                    (cx.say)(format_args!("MIDI: MV-30 LCD font {} missing - LCD letters left blank\n", pname));
                    self.mv_font_len = 0;
                    return St::Mv { idx: idx + 1, ph: 0, fr: Fr::default() };
                }
                let size = if i == 2 { size.unwrap_or(0) } else { want };
                if i != 2 && cx.src.size(&path) != Some(want) {
                    (cx.say)(format_args!("MIDI: MV-30 file {} missing or wrong size - MV-30 left out\n", pname));
                    return fail(self);
                }
                let (slot, alloc) = if i < 3 { (i, want) } else { (3, MV_SPACE) };
                if self.mv_bufs[slot].is_none() {
                    self.mv_bufs[slot] = cx.al.bytes(alloc);
                    match self.mv_bufs[slot].as_deref_mut() {
                        None => {
                            (cx.say)(format_args!("MIDI: not enough memory for the MV-30 - MV-30 left out\n"));
                            return fail(self);
                        }
                        // 웨이브 공간: 없는 칸은 0xFF (보드가 기대하는 빈 롬 값)
                        Some(b) if slot == 3 => b.fill(0xff),
                        Some(_) => {}
                    }
                }
                if i == 2 {
                    self.mv_font_len = size;
                }
                St::Mv { idx, ph: 1, fr: Fr::new(size) }
            }
            _ => {
                let mut fr = fr;
                let n = fr.size;
                let buf: &mut [u8] = if i < 3 {
                    match self.mv_bufs[i].as_deref_mut().and_then(|b| b.get_mut(..n)) {
                        Some(b) => b,
                        None => return fail(self),
                    }
                } else {
                    match scratch.get_mut(..n) {
                        Some(b) => b,
                        None => return fail(self),
                    }
                };
                match fr.pump(&mut *cx.src, &path, buf, more) {
                    Err(()) => {
                        (cx.say)(format_args!("MIDI: cannot read MV-30 file {} - MV-30 left out\n", pname));
                        fail(self)
                    }
                    Ok(false) => St::Mv { idx, ph, fr },
                    Ok(true) => {
                        if i >= 3 {
                            let ok = self.mv_bufs[3].as_deref_mut().is_some_and(|w| mv_descramble(i - 3, &scratch[..n], w));
                            if !ok {
                                (cx.say)(format_args!("MIDI: MV-30 wave {} does not fit - MV-30 left out\n", pname));
                                return fail(self);
                            }
                        }
                        St::Mv { idx: idx + 1, ph: 0, fr: Fr::default() }
                    }
                }
            }
        }
    }

    /// MV-30 부팅 (시스템 디스크에서 OS 읽기, 약 19 초 어치 · CPU 로 약 0.4 초)을 덩이씩 시간이 허락하는 만큼 — 이 코어의 프레임 몫 안에서만
    fn boot_mv(&mut self, cx: &mut Cx<'_>, more: &mut dyn FnMut() -> bool) -> St {
        let Some(obj) = self.mv_obj.as_deref_mut() else {
            return St::Idle;
        };
        loop {
            if obj.boot_step(MV_CHUNK) {
                self.mv30 = self.mv_obj.take();
                return St::Pick;
            }
            if obj.boot_progress().failed {
                (cx.say)(format_args!("MIDI: MV-30 did not finish booting from the system disk - MV-30 left out\n"));
                obj.close();
                return self.rom_failed();
            }
            if !more() {
                return St::BootMv;
            }
        }
    }

    /// SC-88Pro 부팅·GS 리셋 처리를 시간이 허락하는 만큼 (적어도 한 덩이)
    fn boot_p88(&mut self, mut b: Sc55Boot, more: &mut dyn FnMut() -> bool) -> St {
        let Some(obj) = self.p88_obj.as_deref_mut() else {
            return St::Idle;
        };
        loop {
            if b.step(obj as &mut dyn GsSynth, 1) {
                self.sc88pro = self.p88_obj.take();
                return St::Pick;
            }
            if !more() {
                return St::BootP88(b);
            }
        }
    }

    /// SC-88 부팅·GS 리셋 처리를 시간이 허락하는 만큼 (적어도 한 덩이)
    fn boot88(&mut self, mut b: Sc55Boot, more: &mut dyn FnMut() -> bool) -> St {
        let Some(obj) = self.s88_obj.as_deref_mut() else {
            return St::Idle;
        };
        loop {
            if b.step(obj as &mut dyn GsSynth, 1) {
                self.sc88 = self.s88_obj.take();
                return St::Pick;
            }
            if !more() {
                return St::Boot88(b);
            }
        }
    }

    /// 롬 부팅·GS 리셋 처리를 시간이 허락하는 만큼 (적어도 한 덩이)
    fn boot(&mut self, mut b: Sc55Boot, more: &mut dyn FnMut() -> bool) -> St {
        let Some(obj) = self.sc_obj.as_deref_mut() else {
            return St::Idle;
        };
        loop {
            if b.step(obj, 1) {
                self.sc55_label = self.sc_label;
                self.sc55 = self.sc_obj.take();
                return St::Pick;
            }
            if !more() {
                return St::Boot(b);
            }
        }
    }

    fn sf(
        &mut self,
        cx: &mut Cx<'_>,
        slot: u8,
        ph: u8,
        fr: Fr,
        more: &mut dyn FnMut() -> bool,
    ) -> St {
        let name = if slot == 0 { cx.sf_name } else { cx.gs_name };
        let path = path2("\\MidiSound\\SoundFont\\", name);
        if ph == 0 {
            if slot != 0 && (name.is_empty() || name == cx.sf_name) {
                return self.sf_end(slot); // 9.0.23 `gs_slot`: 이름이 없거나 GM 쪽과 같으면 칸 0 을 같이 씀
            }
            if slot == 0 {
                self.sf_tried = true;
            }
            if name.is_empty() {
                // 9.0.23 `sf_load_slot`: 이름도 없고 폴더에 고를 .sf2 도 없으면 읽지 않음 (음원은 FM 으로)
                (cx.say)(format_args!("MIDI: no .sf2 file in MidiSound\\SoundFont\n"));
                return self.sf_end(slot);
            }
            let Some(size) = cx.src.size(&path) else {
                (cx.say)(format_args!(
                    "MIDI: SoundFont {name} not found in MidiSound\\SoundFont\n"
                ));
                return self.sf_end(slot);
            };
            if size > SF_MAX {
                (cx.say)(format_args!(
                    "MIDI: SoundFont {name} is {} MiB (over {} MiB: skipped for now)\n",
                    size >> 20,
                    SF_MAX >> 20
                ));
                return self.sf_end(slot);
            }
            if size >= 32 << 20 {
                (cx.say)(format_args!(
                    "MIDI: reading SoundFont {name} ({} MiB) in the background\n",
                    size >> 20
                ));
            }
            let sb = if slot == 0 {
                &mut self.sf_buf
            } else {
                &mut self.gs_buf
            };
            if sb.as_ref().is_none_or(|b| b.len() < size) {
                *sb = cx.al.bytes(size);
            }
            if sb.is_none() {
                (cx.say)(format_args!(
                    "MIDI: not enough memory for SoundFont {name} ({} MiB)\n",
                    size >> 20
                ));
                return self.sf_end(slot);
            }
            return St::Sf {
                slot,
                ph: 1,
                fr: Fr::new(size),
            };
        }
        let mut fr = fr;
        let sb = if slot == 0 {
            &mut self.sf_buf
        } else {
            &mut self.gs_buf
        };
        let Some(buf) = sb.as_deref_mut() else {
            return self.sf_end(slot);
        };
        match fr.pump(&mut *cx.src, &path, buf, more) {
            Err(()) => self.sf_end(slot),
            Ok(false) => St::Sf { slot, ph, fr },
            Ok(true) => {
                if let Some(b) = sb.take() {
                    let b: &'static [u8] = b;
                    if slot == 0 {
                        self.sf = Some(&b[..fr.size]);
                    } else {
                        self.gs_sf = Some(&b[..fr.size]);
                    }
                }
                self.sf_end(slot)
            }
        }
    }

    /// SoundFont 읽기를 한 번 마쳤다 (성공·실패 모두)
    fn sf_end(&mut self, slot: u8) -> St {
        if slot == 0 {
            self.sf_done = true;
            self.sf_stale = false;
        } else {
            self.gs_done = true;
            self.gs_stale = false;
        }
        St::Pick
    }
}

/// 고정 길이 경로 (`dir` + `name`)
struct P2 {
    b: [u8; 192],
    n: usize,
}

impl core::ops::Deref for P2 {
    type Target = str;
    fn deref(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap_or("")
    }
}

/// SC-88 펌웨어 앞의 예외 벡터표(32비트 큰 쪽 주소: 상위 바이트 0·롬 안·짝수 주소, 또는 비어 있음 FFFFFFFF)에 맞는 칸 수.
/// 글자 짝이 뒤집힌 덤프는 짝을 바꿔 보았을 때 이 수가 더 높다 (9.0.23 이 아니라 gearmulator `rom.cpp` 의 `vectorScore` 와 같은 생각)
fn vector_score(d: &[u8], swapped: bool) -> u32 {
    let at = |i: usize| if swapped { d[i ^ 1] } else { d[i] };
    let mut score = 0;
    for e in 0..32 {
        let b = [at(e * 4), at(e * 4 + 1), at(e * 4 + 2), at(e * 4 + 3)];
        if b == [0xff; 4] || (b[0] == 0 && b[1] <= 0x07 && b[3] & 1 == 0) {
            score += 1;
        }
    }
    score
}

/// 읽는 중 보여 줄 이름
fn p88_label(var: u8) -> &'static str {
    match var {
        1 => "SC-880",
        2 => "SK-88Pro",
        _ => "SC-88Pro",
    }
}

/// `Sc55Set` 10~13 → SC-55 변종 번호 (1 SC-155 · 2 SC-55ST · 3 SC-B55 · 4 SCC-1A)
fn v55_of_set(set: u8) -> u8 {
    set.saturating_sub(9)
}

fn v55_variant(v: u8) -> crate::sc55::Sc55Variant {
    use crate::sc55::Sc55Variant as V;
    match v {
        1 => V::Sc155,
        2 => V::Sc55St,
        3 => V::ScB55,
        _ => V::Scc1a,
    }
}

/// 읽을 파일 개수 (SC-B55 는 4개, 나머지 5개)
fn v55_files(v: u8) -> usize {
    if v == 3 { 4 } else { 5 }
}

type V55Cand = (&'static str, &'static str);

/// 변종 `v` 의 칸 `i` 파일 후보들(자리, 이름)과 크기. 앞쪽부터 찾음
fn v55_spec(v: u8, i: usize) -> (&'static [V55Cand], usize) {
    const MK2_INT: &[V55Cand] = &[("\\MidiSound\\SC55MK2\\", "sc55mk2_internal.bin"), ("\\MidiSound\\SC55\\", "rom1.bin")];
    const MK2_W0: &[V55Cand] = &[("\\MidiSound\\SC55MK2\\", "sc55mk2_wave0.bin"), ("\\MidiSound\\SC55\\", "waverom1.bin")];
    const MK2_W1: &[V55Cand] = &[("\\MidiSound\\SC55MK2\\", "sc55mk2_wave1.bin"), ("\\MidiSound\\SC55\\", "waverom2.bin")];
    const MK2_SM: &[V55Cand] = &[("\\MidiSound\\SC55MK2\\", "rom_sm.bin"), ("\\MidiSound\\SC55\\", "rom_sm.bin")];
    const SC55_W: [&[V55Cand]; 3] = [
        &[("\\MidiSound\\SC55\\", "sc55_wave0.bin"), ("\\MidiSound\\SC55\\", "sc55_waverom1.bin")],
        &[("\\MidiSound\\SC55\\", "sc55_wave1.bin"), ("\\MidiSound\\SC55\\", "sc55_waverom2.bin")],
        &[("\\MidiSound\\SC55\\", "sc55_wave2.bin"), ("\\MidiSound\\SC55\\", "sc55_waverom3.bin")],
    ];
    const SC155: [&[V55Cand]; 2] = [
        &[("\\MidiSound\\SC155\\", "sc155_internal.bin")],
        &[("\\MidiSound\\SC155\\", "sc155_program_1.00-rev1.bin")],
    ];
    const ST_PROG: &[V55Cand] = &[("\\MidiSound\\SC55ST\\", "sc55st_program_1.00.bin")];
    const B55: [&[V55Cand]; 2] = [&[("\\MidiSound\\SCB55\\", "scb55_internal.bin")], &[("\\MidiSound\\SCB55\\", "scb55_program.bin")]];
    const CC1A: [&[V55Cand]; 5] = [
        &[("\\MidiSound\\SCC1A\\", "scc1a_internal.bin")],
        &[("\\MidiSound\\SCC1A\\", "scc1a_program_1.30.bin")],
        &[("\\MidiSound\\SCC1A\\", "scc1a_wave0.bin")],
        &[("\\MidiSound\\SCC1A\\", "scc1a_wave1.bin")],
        &[("\\MidiSound\\SCC1A\\", "scc1a_wave2.bin")],
    ];
    const MIB: usize = 1 << 20;
    match (v, i) {
        (1, 0 | 1) => (SC155[i], if i == 0 { 32768 } else { 262_144 }),
        (1, 2..=4) => (SC55_W[i - 2], MIB),
        (2, 0) => (MK2_INT, 32768),
        (2, 1) => (ST_PROG, 262_144),
        (3, 0 | 1) => (B55[i], if i == 0 { 32768 } else { 262_144 }),
        (2 | 3, 2) => (MK2_W0, 2 * MIB),
        (2 | 3, 3) => (MK2_W1, MIB),
        (2, _) => (MK2_SM, 4096),
        (_, _) => (CC1A[i.min(4)], if i == 0 { 32768 } else if i == 1 { 262_144 } else { MIB }),
    }
}

/// SC-88Pro 계열 읽기 칸 수 (0 = 펌웨어, 1~3 = 웨이브, SK-88Pro 는 4 = 프로그램 EPROM 이 더 있음)
fn p88_steps(var: u8) -> usize {
    if var == 2 { 5 } else { 4 }
}

/// 펌웨어 칸 크기 (SC-880·SK-88Pro 는 2 MiB 이미지)
fn p88_rom_size(var: u8) -> usize {
    if var == 0 { P88_SIZES[0] } else { 2 << 20 }
}

/// (폴더, 받아들이는 이름들, 크기) — 변종 `var`, 칸 `i`
fn p88_spec(var: u8, i: usize) -> (&'static str, &'static [&'static str], usize) {
    const SC880: &[&str] = &["sc880_control_1.04.bin", "sc880_control.bin"];
    const SK: &[&str] = &["sk88pro_program_1.01.bin", "sk88pro_program.bin"];
    match (var, i) {
        (1, 0) => ("\\MidiSound\\SC880\\", SC880, 2 << 20),
        (2, 4) => ("\\MidiSound\\SK88PRO\\", SK, 512 << 10),
        _ => ("\\MidiSound\\SC88PRO\\", P88_FILES[i], P88_SIZES[i]),
    }
}
/// 펌웨어의 글자 짝(2바이트)이 뒤집혀 있나
fn word_swapped(d: &[u8]) -> bool {
    d.len() >= 128 && vector_score(d, true) > vector_score(d, false)
}

fn path2(dir: &str, name: &str) -> P2 {
    let mut p = P2 { b: [0; 192], n: 0 };
    for &c in dir.as_bytes().iter().chain(name.as_bytes()) {
        if p.n < p.b.len() {
            p.b[p.n] = c;
            p.n += 1;
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// 메모리 속 파일 (경로는 대소문자 무시) — 조각 크기를 정해 한 번에 다 못 읽게 한다
    struct Mem {
        files: HashMap<String, Vec<u8>>,
        chunk: usize,
        reads: usize,
    }
    impl Src for Mem {
        fn size(&mut self, path: &str) -> Option<usize> {
            self.files
                .get(&path.to_ascii_lowercase())
                .map(Vec::len)
                .filter(|&n| n > 0)
        }
        fn read(&mut self, path: &str, off: usize, dst: &mut [u8]) -> Option<usize> {
            let f = self.files.get(&path.to_ascii_lowercase())?;
            let n = self.chunk.min(dst.len() - off);
            dst[off..off + n].copy_from_slice(&f[off..off + n]);
            self.reads += 1;
            Some(n)
        }
    }
    struct Heap;
    impl Alloc for Heap {
        fn bytes(&mut self, n: usize) -> Option<&'static mut [u8]> {
            Some(Vec::leak(vec![0u8; n]))
        }
        fn sc55(&mut self) -> Option<&'static mut Sc55> {
            None
        }
        fn mt32(&mut self) -> Option<&'static mut Synth> {
            None
        }
    }
    fn data(n: usize) -> Vec<u8> {
        (0..n)
            .map(|i| (i.wrapping_mul(31) ^ (i >> 7)) as u8)
            .collect()
    }
    fn mem(chunk: usize) -> Mem {
        let mut files = HashMap::new();
        files.insert("\\midisound\\soundfont\\a.sf2".to_string(), data(300_001));
        Mem {
            files,
            chunk,
            reads: 0,
        }
    }

    #[test]
    fn progress_rises_while_reading_and_ends_with_none() {
        let mut l = MidiLoad::new();
        assert_eq!(l.progress(), None);
        let (mut src, mut al, mut say) = (mem(65536), Heap, |_: Arguments<'_>| {});
        l.start(&[2]);
        let mut last = 0u8;
        let mut seen = 0;
        loop {
            let done = l.step(
                &mut Cx {
                    src: &mut src,
                    al: &mut al,
                    say: &mut say,
                    sf_name: "A.sf2",
                    gs_name: "",
                },
                &mut || false,
            );
            if done {
                break;
            }
            let Some((name, p)) = l.progress() else {
                continue;
            }; // 다음 코드를 고르는 사이는 없음
            assert_eq!(name, "SoundFont");
            assert!(p >= last && p <= 100, "퍼센트는 줄지 않음: {last} -> {p}");
            last = p;
            seen += 1;
        }
        assert!(seen >= 3 && last > 0);
        assert_eq!(l.progress(), None);
    }

    /// GS 기계의 SoundFont(코드 5): 이름이 GM 쪽과 다르면 칸 1 에 따로 읽고, 비었거나 같으면 읽지 않고 끝 (GM 쪽을 같이 씀). 다시 읽기는 `forget_gs`.
    #[test]
    fn gs_soundfont_is_its_own_slot() {
        let mut files = HashMap::new();
        files.insert("\\midisound\\soundfont\\a.sf2".to_string(), data(1000));
        files.insert("\\midisound\\soundfont\\b.sf2".to_string(), data(2000));
        let mut src = Mem {
            files,
            chunk: usize::MAX,
            reads: 0,
        };
        let (mut al, mut say) = (Heap, |_: Arguments<'_>| {});
        // 다른 파일: 두 칸 모두 읽음
        let mut l = MidiLoad::new();
        l.start(&[2, 5]);
        l.run_all(&mut Cx {
            src: &mut src,
            al: &mut al,
            say: &mut say,
            sf_name: "A.sf2",
            gs_name: "B.sf2",
        });
        assert_eq!(
            (l.sf.map(<[u8]>::len), l.gs_sf.map(<[u8]>::len)),
            (Some(1000), Some(2000))
        );
        assert!(l.sf_finished() && l.gs_finished() && l.has_result());
        // GS 쪽 이름이 비었거나 GM 쪽과 같으면 읽지 않고 끝으로 침 (결과 없음)
        for gs in ["", "A.sf2"] {
            let mut l = MidiLoad::new();
            l.start(&[5]);
            l.run_all(&mut Cx {
                src: &mut src,
                al: &mut al,
                say: &mut say,
                sf_name: "A.sf2",
                gs_name: gs,
            });
            assert!(
                l.gs_sf.is_none() && l.gs_finished() && !l.active(),
                "gs {gs:?}"
            );
        }
        // 다른 파일을 골라 다시 읽음: 잊기 → 읽어야 함 표시 → 읽고 나면 꺼짐
        l.gs_sf = None;
        l.forget_gs();
        assert!(l.gs_stale() && !l.gs_finished());
        l.start(&[5]);
        l.run_all(&mut Cx {
            src: &mut src,
            al: &mut al,
            say: &mut say,
            sf_name: "A.sf2",
            gs_name: "B.sf2",
        });
        assert!(!l.gs_stale() && l.gs_sf.map(<[u8]>::len) == Some(2000));
        // 파일이 없으면 못 읽고 끝 (소리는 GM 쪽으로)
        let mut l = MidiLoad::new();
        l.start(&[5]);
        l.run_all(&mut Cx {
            src: &mut src,
            al: &mut al,
            say: &mut say,
            sf_name: "A.sf2",
            gs_name: "nope.sf2",
        });
        assert!(l.gs_sf.is_none() && l.gs_finished());
    }

    #[test]
    fn split_read_equals_whole_read() {
        let want = data(300_001);
        // 한 번에 읽은 것
        let (mut whole, mut said) = (MidiLoad::new(), Vec::<String>::new());
        let (mut src, mut al) = (mem(usize::MAX), Heap);
        let mut say = |a: Arguments<'_>| said.push(std::fmt::format(a));
        whole.start(&[2]);
        whole.run_all(&mut Cx {
            src: &mut src,
            al: &mut al,
            say: &mut say,
            sf_name: "A.sf2",
            gs_name: "",
        });
        assert_eq!(whole.sf, Some(&want[..]));
        assert!(whole.sf_tried && !whole.active());
        // 64 KiB 조각 + 한 걸음에 한 조각만 (여러 번 나눠 부름)
        for chunk in [65536usize, 4096, 300_001] {
            let mut part = MidiLoad::new();
            let (mut src, mut al, mut say) = (mem(chunk), Heap, |_: Arguments<'_>| {});
            part.start(&[2]);
            let mut calls = 0;
            while !part.step(
                &mut Cx {
                    src: &mut src,
                    al: &mut al,
                    say: &mut say,
                    sf_name: "A.sf2",
                    gs_name: "",
                },
                &mut || false,
            ) {
                calls += 1;
                assert!(calls < 10_000, "must progress");
            }
            assert_eq!(part.sf, Some(&want[..]), "chunk {chunk}");
            if chunk == 65536 {
                assert!(
                    calls >= 4,
                    "a 300 KB file takes several steps at 64 KiB: {calls}"
                );
                assert_eq!(src.reads, 5);
            }
        }
    }

    #[test]
    fn steps_stay_small_and_restart_is_safe() {
        let want = data(300_001);
        let (mut src, mut al, mut say) = (mem(65536), Heap, |_: Arguments<'_>| {});
        let mut l = MidiLoad::new();
        l.start(&[2]);
        // 두 걸음 읽다가 취소하고 같은 일을 다시 시작해도 결과가 같다 (읽던 자리는 이어 씀)
        for _ in 0..3 {
            l.step(
                &mut Cx {
                    src: &mut src,
                    al: &mut al,
                    say: &mut say,
                    sf_name: "A.sf2",
                    gs_name: "",
                },
                &mut || false,
            );
        }
        assert!(l.active() && l.sf.is_none());
        assert!(l.same_job(&[2, 0, 1]) && !l.same_job(&[3]));
        l.cancel();
        assert!(!l.active() && l.sf.is_none());
        l.start(&[2]);
        l.run_all(&mut Cx {
            src: &mut src,
            al: &mut al,
            say: &mut say,
            sf_name: "A.sf2",
            gs_name: "",
        });
        assert_eq!(l.sf, Some(&want[..]));
        // 이미 읽었으면 다시 읽지 않고 곧 끝
        let r = src.reads;
        l.start(&[2]);
        l.run_all(&mut Cx {
            src: &mut src,
            al: &mut al,
            say: &mut say,
            sf_name: "A.sf2",
            gs_name: "",
        });
        assert_eq!(src.reads, r);
    }

    /// MIDI 탭 롬 풀다운의 고르기: `Sc55Set` 1 = mkII 만(원판 파일이 있어도 안 봄), 2 = 원판만(mkII 를 안 봄), 고른 MT-32 롬 파일은 먼저 보고 안 되면 자동으로
    #[test]
    fn rom_choice_limits_sc55_set_and_names_mt32_files() {
        let (mut src, mut al) = (mem(65536), Heap);
        // 원판(mi 1) 롬 첫 파일만 있음 — 롬 부팅까지는 못 가고(엔진 자리 없음) 어디까지 시도했는지는 안내 글로 가름
        src.files.insert(
            format!("\\midisound\\sc55\\{}", SC55_FILES[1][0]).to_ascii_lowercase(),
            data(100),
        );
        for (set, tried_mk1) in [(0u8, true), (1, false), (2, true)] {
            let mut said = Vec::<String>::new();
            let mut say = |a: Arguments<'_>| said.push(std::fmt::format(a));
            let mut l = MidiLoad::new();
            assert_eq!(l.set_choice("", "", set), set != 0);
            l.start(&[4]);
            l.run_all(&mut Cx {
                src: &mut src,
                al: &mut al,
                say: &mut say,
                sf_name: "A.sf2",
                gs_name: "",
            });
            assert_eq!(
                said.iter().any(|s| s.contains("cannot allocate the SC-55")),
                tried_mk1,
                "Sc55Set {set}: {said:?}"
            );
            assert!(said.iter().any(|s| s.contains("no usable SC-55")) || tried_mk1);
        }
        // 고른 MT-32 롬 파일: 이름이 안내 글에 나타남 (없으면 이름 자동 찾기로 넘어가 "no usable" 까지 감)
        let mut said = Vec::<String>::new();
        let mut say = |a: Arguments<'_>| said.push(std::fmt::format(a));
        src.files
            .insert("\\midisound\\mt32\\my_ctrl.rom".to_string(), data(64 << 10));
        let mut l = MidiLoad::new();
        assert!(l.set_choice("my_ctrl.rom", "my_pcm.rom", 0));
        assert!(
            !l.set_choice("my_ctrl.rom", "my_pcm.rom", 0),
            "같은 값은 바뀐 게 아님"
        );
        l.start(&[3]);
        l.run_all(&mut Cx {
            src: &mut src,
            al: &mut al,
            say: &mut say,
            sf_name: "A.sf2",
            gs_name: "",
        });
        assert!(
            said.iter()
                .any(|s| s.contains("control ROM found but my_pcm.rom missing")),
            "{said:?}"
        );
        assert!(
            said.iter().any(|s| s.contains("no usable MT-32")),
            "자동 찾기로 넘어가 끝까지: {said:?}"
        );
        assert!(l.mt32.is_none());
    }

    #[test]
    fn missing_roms_fall_back_to_soundfont() {
        let want = data(300_001);
        let (mut src, mut al) = (mem(65536), Heap);
        let mut said = Vec::<String>::new();
        let mut say = |a: Arguments<'_>| said.push(std::fmt::format(a));
        for codes in [&[3u8][..], &[4u8][..]] {
            let mut l = MidiLoad::new();
            l.start(codes);
            l.run_all(&mut Cx {
                src: &mut src,
                al: &mut al,
                say: &mut say,
                sf_name: "A.sf2",
                gs_name: "",
            });
            assert!(l.mt32.is_none() && l.sc55.is_none());
            assert_eq!(l.sf, Some(&want[..]), "{codes:?}");
        }
        assert!(said.iter().any(|s| s.contains("no usable MT-32")));
        assert!(said.iter().any(|s| s.contains("no usable SC-55")));
        // 읽을 것이 없는 코드는 바로 끝
        let mut l = MidiLoad::new();
        l.start(&[0, 1]);
        assert!(!l.active());
    }

    /// CM-32P: 롬 네 개가 다 있으면 보드와 웨이브 공간이 나오고, 하나라도 없으면 아무것도 안 나온다
    #[test]
    fn cm32p_needs_all_four_roms() {
        struct HeapCm;
        impl Alloc for HeapCm {
            fn bytes(&mut self, n: usize) -> Option<&'static mut [u8]> {
                Some(Vec::leak(vec![0u8; n]))
            }
            fn sc55(&mut self) -> Option<&'static mut Sc55> {
                None
            }
            fn mt32(&mut self) -> Option<&'static mut Synth> {
                None
            }
            fn cm32p(&mut self) -> Option<&'static mut Cm32p> {
                Some(Box::leak(Box::new(Cm32p::new())))
            }
        }
        std::thread::Builder::new()
            .stack_size(32 << 20)
            .spawn(|| {
                let sizes = [PROGRAM_SIZE, WAVE_SIZE, WAVE_SIZE, WAVE_SIZE];
                for missing in [None, Some(2usize)] {
                    let mut files = HashMap::new();
                    for (i, n) in CM32P_FILES.iter().enumerate() {
                        if Some(i) != missing {
                            files.insert(format!("\\midisound\\mt32\\{n}"), data(sizes[i]));
                        }
                    }
                    let mut src = Mem { files, chunk: 65536, reads: 0 };
                    let (mut al, mut say) = (HeapCm, |_: Arguments<'_>| {});
                    let mut l = MidiLoad::new();
                    l.start(&[6]);
                    l.run_all(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" });
                    if missing.is_none() {
                        assert!(l.cm32p.is_some());
                        assert_eq!(l.cm_waves.map(<[u8]>::len), Some(SPACE_SIZE));
                    } else {
                        assert!(l.cm32p.is_none() && l.cm_waves.is_none());
                    }
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// CM-32P: 진짜 롬 네 개(`midirom\mt32`)로 읽으면 보드가 켜지고 웨이브 공간이 채워진다. 롬이 없으면 건너뜀
    #[test]
    fn cm32p_loads_real_roms() {
        struct HeapR;
        impl Alloc for HeapR {
            fn bytes(&mut self, n: usize) -> Option<&'static mut [u8]> {
                Some(Vec::leak(vec![0u8; n]))
            }
            fn sc55(&mut self) -> Option<&'static mut Sc55> {
                None
            }
            fn mt32(&mut self) -> Option<&'static mut Synth> {
                None
            }
            fn cm32p(&mut self) -> Option<&'static mut Cm32p> {
                Some(Box::leak(Box::new(Cm32p::new())))
            }
        }
        let dir = std::path::Path::new("H:/msx/####USB X86MSX/midirom/mt32");
        let mut files = HashMap::new();
        for n in CM32P_FILES {
            let Ok(d) = std::fs::read(dir.join(n)) else { return };
            files.insert(format!("\\midisound\\mt32\\{n}").to_ascii_lowercase(), d);
        }
        std::thread::Builder::new()
            .stack_size(32 << 20)
            .spawn(move || {
                let mut src = Mem { files, chunk: 65536, reads: 0 };
                let (mut al, mut say) = (HeapR, |_: Arguments<'_>| {});
                let mut l = MidiLoad::new();
                l.start(&[6]);
                l.run_all(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" });
                assert!(l.cm32p.is_some(), "CM-32P 가 안 켜졌다");
                assert_eq!(l.cm_waves.map(<[u8]>::len), Some(SPACE_SIZE));
                assert!(l.cm_waves.is_some_and(|w| w.iter().any(|&b| b != 0)), "웨이브 공간이 비었다");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// MT-32/CM-32L: 리버브 롬까지 있으면 실기 보드로 켜지고, 없으면 예전 방식. 크기는 예전 방식과 3 dB 안. 진짜 롬이 없으면 건너뜀
    #[test]
    fn mt32_uses_the_la_board_when_the_reverb_rom_is_there() {
        struct HeapLa;
        impl Alloc for HeapLa {
            fn bytes(&mut self, n: usize) -> Option<&'static mut [u8]> {
                Some(Vec::leak(vec![0u8; n]))
            }
            fn sc55(&mut self) -> Option<&'static mut Sc55> {
                None
            }
            fn mt32(&mut self) -> Option<&'static mut Synth> {
                Some(Box::leak(Box::new(Synth::new())))
            }
            fn la(&mut self) -> Option<&'static mut LaUnit> {
                Some(Box::leak(Box::new(LaUnit::new())))
            }
        }
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                let local = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../local");
                let roms = local.join("MidiSound/MT32");
                let extra = local.join("롬모음_20261214/1_MIDI_음원롬/mt32_cm32");
                for (ctl, pcm, rev) in [
                    ("MT32_CONTROL.ROM", "MT32_PCM.ROM", "mt32old_reverb_r15179857.bin"),
                    ("mt32_ctrl_2_07.rom", "MT32_PCM.ROM", "mt32new_reverb_r15179917.bin"),
                    ("cm32l_ctrl_1_02.rom", "CM32L_PCM.ROM", "mt32new_reverb_r15179917.bin"),
                ] {
                    let cm = ctl.starts_with("cm32l");
                    let mut loud = [0f64; 2];
                    for board in [false, true] {
                        let mut files = HashMap::new();
                        let name = if cm { "CM32L_CONTROL.ROM" } else { "MT32_CONTROL.ROM" };
                        let pcm_name = if cm { "CM32L_PCM.ROM" } else { "MT32_PCM.ROM" };
                        let (Ok(c), Ok(p), Ok(r)) = (std::fs::read(roms.join(ctl)), std::fs::read(roms.join(pcm)), std::fs::read(extra.join(rev))) else {
                            return;
                        };
                        files.insert(format!("\\midisound\\mt32\\{name}").to_ascii_lowercase(), c);
                        files.insert(format!("\\midisound\\mt32\\{pcm_name}").to_ascii_lowercase(), p);
                        if board {
                            files.insert(format!("\\midisound\\mt32\\{rev}").to_ascii_lowercase(), r);
                        }
                        let mut src = Mem { files, chunk: 65536, reads: 0 };
                        let (mut al, mut say) = (HeapLa, |a: Arguments<'_>| eprint!("{a}"));
                        let mut l = MidiLoad::new();
                        l.start(&[3]);
                        l.run_all(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" });
                        let s = l.mt32.take().expect("MT-32 가 안 켜졌다");
                        assert_eq!(s.has_board(), board);
                        let mut out = vec![0i16; 960];
                        let mut sum = 0f64;
                        for (t, chord) in [[60u8, 64, 67], [62, 65, 69], [55, 59, 62], [60, 64, 72]].iter().enumerate() {
                            for (ch, prog) in [(1u8, 0u8), (2, 48)] {
                                s.parse_stream(&[0xC0 | ch, prog]);
                                for &k in chord {
                                    s.parse_stream(&[0x90 | ch, k + 12 * (t as u8 & 1), 100]);
                                }
                            }
                            for _ in 0..50 {
                                s.render(&mut out);
                                sum += out.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>();
                            }
                            for ch in [1u8, 2] {
                                s.parse_stream(&[0xB0 | ch, 123, 0]);
                            }
                        }
                        loud[usize::from(board)] = (sum / (200.0 * 960.0)).sqrt();
                        eprintln!("{ctl} 보드 {board}: rms {:.0}, 화면 {:?}", loud[usize::from(board)], s.panel_lcd().map(|t| String::from_utf8_lossy(&t).into_owned()));
                    }
                    let db = 20.0 * (loud[1] / loud[0]).log10();
                    eprintln!("{ctl}: 보드 - 예전 = {db:.2} dB");
                    assert!(db.abs() < 3.0, "{ctl} 크기 차이 {db:.2} dB");
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// SC-88: SC-55 롬이 없고 `MidiSound\SC88` 에 롬 다섯 개가 있으면 (자동일 때) 읽어서 켜고 부팅까지 마친다. 진짜 롬이 없으면 건너뜀
    #[test]
    fn sc88_loads_when_no_sc55_roms() {
        struct HeapS88;
        impl Alloc for HeapS88 {
            fn bytes(&mut self, n: usize) -> Option<&'static mut [u8]> {
                Some(Vec::leak(vec![0u8; n]))
            }
            fn sc55(&mut self) -> Option<&'static mut Sc55> {
                None
            }
            fn mt32(&mut self) -> Option<&'static mut Synth> {
                None
            }
            fn sc88(&mut self) -> Option<&'static mut Sc88Synth> {
                Some(Box::leak(Box::new(Sc88Synth::new())))
            }
        }
        let dir = std::path::Path::new("H:/msx/####USB X86MSX/midirom/sc88");
        let mut files = HashMap::new();
        for n in SC88_FILES {
            let Ok(d) = std::fs::read(dir.join(n)) else { return };
            files.insert(format!("\\midisound\\sc88\\{n}").to_ascii_lowercase(), d);
        }
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                let mut src = Mem { files, chunk: 1 << 20, reads: 0 };
                let (mut al, mut say) = (HeapS88, |_: Arguments<'_>| {});
                let mut l = MidiLoad::new();
                l.start(&[4]);
                l.run_all(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" });
                let s = l.sc88.as_deref_mut().expect("SC-88 이 안 켜졌다");
                assert!(s.ready());
                for &x in &[0x90u8, 0x3c, 0x7f] {
                    s.midi(x);
                }
                let (mut a, mut b) = ([0i32; 512], [0i32; 512]);
                let mut peak = 0;
                for _ in 0..200 {
                    s.render(&mut a, &mut b);
                    peak = a.iter().chain(b.iter()).fold(peak, |p, &x: &i32| p.max(x.abs()));
                }
                assert!(peak > 300, "peak {peak}");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// SC-88VL: SC-88 펌웨어 없이 VL 펌웨어만 있어도 같은 길로 켜지고 소리가 난다. 진짜 롬이 없으면 건너뜀
    #[test]
    fn sc88vl_firmware_is_used_when_plain_one_is_missing() {
        struct HeapV;
        impl Alloc for HeapV {
            fn bytes(&mut self, n: usize) -> Option<&'static mut [u8]> {
                Some(Vec::leak(vec![0u8; n]))
            }
            fn sc55(&mut self) -> Option<&'static mut Sc55> {
                None
            }
            fn mt32(&mut self) -> Option<&'static mut Synth> {
                None
            }
            fn sc88(&mut self) -> Option<&'static mut Sc88Synth> {
                Some(Box::leak(Box::new(Sc88Synth::new())))
            }
        }
        let dir = std::path::Path::new("H:/msx/####USB X86MSX/midirom/sc88");
        let mut files = HashMap::new();
        for n in SC88_FILES.iter().skip(1).copied().chain([SC88_VL_FILE]) {
            let Ok(d) = std::fs::read(dir.join(n)) else { return };
            files.insert(format!("\\midisound\\sc88\\{n}").to_ascii_lowercase(), d);
        }
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                let mut src = Mem { files, chunk: 1 << 20, reads: 0 };
                let (mut al, mut say) = (HeapV, |_: Arguments<'_>| {});
                let mut l = MidiLoad::new();
                l.start(&[4]);
                l.run_all(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" });
                let s = l.sc88.as_deref_mut().expect("SC-88VL 이 안 켜졌다");
                for &x in &[0x90u8, 0x3c, 0x7f] {
                    s.midi(x);
                }
                let (mut a, mut b) = ([0i32; 512], [0i32; 512]);
                let mut peak = 0;
                for _ in 0..200 {
                    s.render(&mut a, &mut b);
                    peak = a.iter().chain(b.iter()).fold(peak, |p, &x: &i32| p.max(x.abs()));
                }
                assert!(peak > 300, "peak {peak}");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// SC-8850: 다른 롬이 없고 `MidiSound\SC8850` 에 롬이 있으면 (자동일 때) 읽어서 켜고 소리를 낸다. 진짜 롬이 없으면 건너뜀
    #[test]
    fn sc8850_loads_and_plays() {
        struct Heap50;
        impl Alloc for Heap50 {
            fn bytes(&mut self, n: usize) -> Option<&'static mut [u8]> {
                Some(Vec::leak(vec![0u8; n]))
            }
            fn sc55(&mut self) -> Option<&'static mut Sc55> {
                None
            }
            fn mt32(&mut self) -> Option<&'static mut Synth> {
                None
            }
            fn sc8850(&mut self) -> Option<&'static mut Sc8850Synth> {
                Some(Box::leak(Box::new(Sc8850Synth::new())))
            }
        }
        let dir = std::path::Path::new("H:/msx/####USB X86MSX/midirom/sc8850");
        let mut files = HashMap::new();
        for n in P50_FILES {
            let Ok(d) = std::fs::read(dir.join(n)) else { return };
            files.insert(format!("\\midisound\\sc8850\\{n}").to_ascii_lowercase(), d);
        }
        std::thread::Builder::new()
            .stack_size(128 << 20)
            .spawn(move || {
                let mut src = Mem { files, chunk: 1 << 20, reads: 0 };
                let (mut al, mut say) = (Heap50, |_: Arguments<'_>| {});
                let mut l = MidiLoad::new();
                l.start(&[4]);
                l.run_all(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" });
                let s = l.sc8850.as_deref_mut().expect("SC-8850 이 안 켜졌다");
                for &x in &[0x90u8, 0x3c, 0x7f] {
                    s.midi(x);
                }
                let (mut a, mut b) = ([0i32; 512], [0i32; 512]);
                let mut peak = 0;
                for _ in 0..200 {
                    s.render(&mut a, &mut b);
                    peak = a.iter().chain(b.iter()).fold(peak, |p, &x: &i32| p.max(x.abs()));
                }
                assert!(peak > 300, "peak {peak}");
                // 일꾼 코어의 MIDI 스택은 512 KiB (`JOIN_STACK[0]`): 거기서 화음을 렌더해도 넘치지 않는다 (넘치면 이 시험이 죽음)
                let s: &'static mut Sc8850Synth = l.sc8850.take().unwrap();
                std::thread::Builder::new()
                    .stack_size(512 << 10)
                    .spawn(move || {
                        for n in [0x3cu8, 0x40, 0x43, 0x48, 0x4c, 0x50] {
                            for &x in &[0x90u8, n, 0x7f] {
                                s.midi(x);
                            }
                        }
                        let (mut a, mut b) = ([0i32; 800], [0i32; 800]);
                        for _ in 0..150 {
                            s.render(&mut a, &mut b);
                        }
                    })
                    .unwrap()
                    .join()
                    .unwrap();
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// JV-1080 롬 6 개를 `\MidiSound\JV1080\` 이름으로 담은 가짜 USB (진짜 롬이 없으면 `None`)
    fn jv_files() -> Option<HashMap<String, Vec<u8>>> {
        let dir = std::path::Path::new("H:/msx/NEWmsx/MIDI관련 ROM,패널/jv1080");
        let mut files = HashMap::new();
        for names in JV_ALIAS {
            let d = std::fs::read(dir.join(names[0])).ok()?;
            files.insert(format!("{JV_DIR}{}", names[0]).to_ascii_lowercase(), d);
        }
        Some(files)
    }

    /// XV-3080 롬 셋을 `\MidiSound\XV3080\` 이름으로 담은 가짜 USB (진짜 롬이 없으면 `None`)
    fn xv_files() -> Option<HashMap<String, Vec<u8>>> {
        let dir = std::path::Path::new("H:/msx/NEWmsx/MIDI관련 ROM,패널/xv3080");
        let mut files = HashMap::new();
        for names in XV_ALIAS {
            let d = std::fs::read(dir.join(names[0])).ok()?;
            files.insert(format!("{XV_DIR}{}", names[0]).to_ascii_lowercase(), d);
        }
        Some(files)
    }

    /// MV-30 파일을 `\MidiSound\MV30\` 에, CM-32P 웨이브 A~C 는 CM-64 처럼 `\MidiSound\MT32\` 에 담은 가짜 USB (MT32 폴더에서 찾는 길도 시험).
    /// 시스템 디스크는 1.08 만 넣어 "1.091 먼저, 없으면 1.08" 도 본다
    fn mv_files() -> Option<HashMap<String, Vec<u8>>> {
        let root = std::path::Path::new("H:/msx/NEWmsx/MIDI관련 ROM,패널");
        let mut files = HashMap::new();
        for (k, names) in MV_ALIAS.iter().enumerate() {
            let name = if k == 1 { "mv30_system_1.08.img" } else { names[0] };
            let (from, dir) = if (3..6).contains(&k) { (root.join("mt32_cm32"), "\\MidiSound\\MT32\\") } else { (root.join("mv30"), MV_DIR) };
            let d = std::fs::read(from.join(name)).ok()?;
            files.insert(format!("{dir}{name}").to_ascii_lowercase(), d);
        }
        Some(files)
    }

    struct HeapJv;
    impl Alloc for HeapJv {
        fn bytes(&mut self, n: usize) -> Option<&'static mut [u8]> {
            Some(Vec::leak(vec![0u8; n]))
        }
        fn sc55(&mut self) -> Option<&'static mut Sc55> {
            None
        }
        fn mt32(&mut self) -> Option<&'static mut Synth> {
            None
        }
        fn jv1080(&mut self) -> Option<&'static mut Jv1080Synth> {
            Some(Box::leak(Box::new(Jv1080Synth::new())))
        }
        fn xv3080(&mut self) -> Option<&'static mut Xv3080Synth> {
            Some(Box::leak(Box::new(Xv3080Synth::new())))
        }
        fn mv30(&mut self) -> Option<&'static mut Mv30Synth> {
            Some(Box::leak(Box::new(Mv30Synth::new())))
        }
        fn xv_boot(&mut self) -> Option<&'static mut XvBoot> {
            Some(Box::leak(Box::new(XvBoot::new())))
        }
        fn sc8850(&mut self) -> Option<&'static mut Sc8850Synth> {
            Some(Box::leak(Box::new(Sc8850Synth::new())))
        }
    }

    /// 한 음 1 초 (48 kHz) 를 돌려 (최고 절댓값, RMS)
    fn note_level(s: &mut dyn GsSynth, prog: u8, note: u8) -> (i32, f64) {
        for &x in &[0xC0u8, prog, 0x90, note, 0x7f] {
            s.midi(x);
        }
        let (mut a, mut b) = ([0i32; 480], [0i32; 480]);
        let (mut peak, mut sum, mut n) = (0, 0f64, 0f64);
        for _ in 0..100 {
            s.render(&mut a, &mut b);
            for &x in a.iter().chain(b.iter()) {
                peak = peak.max(x.abs());
                sum += f64::from(x) * f64::from(x);
                n += 1.0;
            }
        }
        for &x in &[0x80u8, note, 0] {
            s.midi(x);
        }
        for _ in 0..100 {
            s.render(&mut a, &mut b);
        }
        (peak, (sum / n).sqrt())
    }

    /// JV-1080: `Sc55Set` 14 로 고르면 `MidiSound\JV1080` 롬을 나눠 읽고(웨이브 칩은 1 MiB 씩 핀 순서 풀기) 켜는 시간표를 덩이씩 돌린 뒤 GM 모드로 소리를 낸다.
    /// 한 걸음(`more` 가 늘 거짓 = 가장 작은 일)이 MSX 코어를 얼마나 잡는지도 잰다. 자동(0)에서는 JV-1080 을 고르지 않는다. 진짜 롬이 없으면 건너뜀
    #[test]
    fn jv1080_loads_and_plays() {
        let Some(files) = jv_files() else { return };
        std::thread::Builder::new()
            .stack_size(128 << 20)
            .spawn(move || {
                let mut src = Mem { files, chunk: 64 << 10, reads: 0 };
                let (mut al, mut say) = (HeapJv, |_: Arguments<'_>| {});
                // 자동: JV-1080 은 건너뜀 (SC 롬이 없으니 아무것도 안 켜짐)
                let mut l = MidiLoad::new();
                l.start(&[4]);
                l.run_all(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" });
                assert!(l.jv1080.is_none(), "자동에서 JV-1080 을 골랐다");
                // 14 = JV-1080
                let mut l = MidiLoad::new();
                l.set_choice("", "", 14);
                l.start(&[4]);
                let (mut steps, mut worst) = (0u32, std::time::Duration::ZERO);
                let mut last_pct = 0u8;
                while l.active() {
                    let t0 = std::time::Instant::now();
                    l.step(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" }, &mut || false);
                    worst = worst.max(t0.elapsed());
                    steps += 1;
                    if let Some((name, p)) = l.progress() {
                        assert_eq!(name, "JV-1080");
                        assert!(p >= last_pct, "진행 % 가 줄었다 {last_pct} → {p}");
                        last_pct = p;
                    }
                    assert!(steps < 20_000, "끝나지 않는다");
                }
                std::println!("JV-1080 읽기·켜기: 걸음 {steps} 번, 한 걸음 최대 {:.2} ms", worst.as_secs_f64() * 1e3);
                let s = l.jv1080.as_deref_mut().expect("JV-1080 이 안 켜졌다");
                assert!(s.booted());
                let (peak, _) = note_level(s, 0, 60);
                assert!(peak > 300, "peak {peak}");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// 기종 번호 `set` 을 골라 `files` 로 읽고 켤 때까지 가장 작은 걸음(`more` 가 늘 거짓)으로 돌린다 → (걸음 수, 한 걸음 최대 시간, 진행 이름이 늘 `name` 이었나·%가 줄지 않았나)
    fn load_set(files: HashMap<String, Vec<u8>>, set: u8, name: &str, bg: Option<&dyn crate::msx::Fork>) -> (MidiLoad, u32, std::time::Duration) {
        let mut src = Mem { files, chunk: 64 << 10, reads: 0 };
        let (mut al, mut say) = (HeapJv, |a: Arguments<'_>| std::print!("{a}"));
        // 자동(0)에서는 고르지 않는다
        let mut l = MidiLoad::new();
        l.start(&[4]);
        l.run_all(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" });
        assert!(l.xv3080.is_none() && l.mv30.is_none(), "자동에서 {name} 을 골랐다");
        let mut l = MidiLoad::new();
        l.set_choice("", "", set);
        l.start(&[4]);
        let (mut steps, mut worst) = (0u32, std::time::Duration::ZERO);
        let mut last_pct = 0u8;
        while l.active() {
            let t0 = std::time::Instant::now();
            let job = l.xv_job_on;
            l.step_with(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" }, &mut || false, bg);
            // 일꾼에 맡긴 판(시험 흉내는 맡기는 자리에서 바로 돌림)은 MSX 코어 시간이 아니므로 빼고 잰다
            if !l.xv_job_on && !job {
                worst = worst.max(t0.elapsed());
            }
            steps += 1;
            if let Some((n, p)) = l.progress() {
                assert_eq!(n, name);
                assert!(p >= last_pct, "진행 % 가 줄었다 {last_pct} → {p}");
                last_pct = p;
            }
            assert!(steps < 40_000, "끝나지 않는다");
        }
        (l, steps, worst)
    }

    /// XV-3080: `Sc55Set` 15 로 고르면 `MidiSound\XV3080` 롬(웨이브 32 MiB 는 그대로 자리에)을 조각씩 읽고, 켜는 시간표(약 16 초 어치)를 덩이씩 소리 없이 돌린 뒤
    /// GM 모드로 소리를 낸다. 한 걸음이 MSX 코어를 얼마나 잡는지도 잰다. 진짜 롬이 없으면 건너뜀
    #[test]
    fn xv3080_loads_and_plays() {
        let Some(files) = xv_files() else { return };
        std::thread::Builder::new()
            .stack_size(128 << 20)
            .spawn(move || {
                // 일꾼 흉내: 맡기면 그 자리에서 끝까지 돌려 둔다 (껍데기의 일꾼 풀처럼 맡김·끝남 확인·되찾기 차례를 밟음)
                struct NowFork(std::sync::atomic::AtomicU32);
                impl crate::msx::Fork for NowFork {
                    fn join(&self, _slot: usize, job: &mut (dyn FnMut() + Send), main: &mut dyn FnMut()) {
                        job();
                        main();
                    }
                    fn lanes(&self) -> usize {
                        3
                    }
                    fn spawn(&self, slot: usize, job: &mut dyn crate::msx::Job) -> bool {
                        assert_eq!(slot, BOOT_SLOT);
                        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        job.run();
                        true
                    }
                }
                let fk = NowFork(0.into());
                let (mut l, steps, worst) = load_set(files, 15, "XV-3080", Some(&fk));
                let jobs = fk.0.load(std::sync::atomic::Ordering::Relaxed);
                std::println!("XV-3080 읽기·켜기: 걸음 {steps} 번 (일꾼에 맡긴 켜기 판 {jobs} 번), MSX 코어 한 걸음 최대 {:.2} ms", worst.as_secs_f64() * 1e3);
                assert!((10..=40).contains(&jobs), "켜기를 일꾼에 1 초 어치씩 맡겨야 함: {jobs}");
                assert!(l.xv3080.as_deref().is_some_and(|s| s.par().is_none()), "시험 할당은 짝 길이 없음 (되돌린 값 = 켜기 전 값)");
                let s = l.xv3080.as_deref_mut().expect("XV-3080 이 안 켜졌다");
                assert!(s.booted());
                let lcd = s.char_lcd().expect("LCD 가 꺼져 있다");
                assert!(lcd.0.starts_with(b"GM"), "GM 모드 화면이 아님: {:?}", std::string::String::from_utf8_lossy(&lcd.0));
                let (peak, _) = note_level(s, 0, 60);
                assert!(peak > 300, "peak {peak}");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// 일꾼이 아직 켜는 중이면 한 걸음에 한 번만 묻고 돌아오며, 포기는 시간(30 초)으로만 한다
    /// (실기 2026-12-13: 묻는 횟수로 세어 첫 화면에서 XV-3080 이 빠지고 진행이 40% 에서 멈춘 것처럼 보였음)
    #[test]
    fn xv_boot_wait_counts_time_not_polls() {
        use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
        struct Busy {
            now: AtomicU64,
            polls: AtomicU64,
        }
        impl crate::msx::Fork for Busy {
            fn join(&self, _slot: usize, job: &mut (dyn FnMut() + Send), main: &mut dyn FnMut()) {
                job();
                main();
            }
            fn lanes(&self) -> usize {
                3
            }
            fn poll(&self, _slot: usize) -> bool {
                self.polls.fetch_add(1, Relaxed);
                false
            }
            fn clock(&self) -> u64 {
                self.now.load(Relaxed)
            }
            fn clock_hz(&self) -> u64 {
                1000
            }
        }
        let fk = Busy { now: AtomicU64::new(0), polls: AtomicU64::new(0) };
        let mut l = MidiLoad::new();
        l.st = Some(St::BootXv { n: 0, warm: 0 });
        l.xv_job_on = true;
        let mut src = mem(4096);
        let mut al = Heap;
        let mut say = |_: core::fmt::Arguments<'_>| {};
        let mut step = |l: &mut MidiLoad| {
            l.step_with(
                &mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" },
                &mut || true,
                Some(&fk),
            )
        };
        for frame in 1..=600 {
            fk.now.store(frame * 16, Relaxed);
            assert!(!step(&mut l));
        }
        assert_eq!(fk.polls.load(Relaxed), 600, "한 걸음에 한 번만 물어야 함");
        assert!(l.xv_job_on && matches!(l.st, Some(St::BootXv { .. })), "9.6 초에는 아직 기다림");
        fk.now.store(30_000, Relaxed);
        step(&mut l);
        assert!(!l.xv_job_on, "30 초가 지나면 포기");
    }

    /// MV-30: `Sc55Set` 16 으로 고르면 부트 롬·시스템 디스크(1.091 이 없으면 1.08)·글꼴·웨이브 여섯(A~C 는 MT32 폴더의 CM-32P 웨이브)을 읽어 풀고,
    /// 디스크에서 OS 를 읽는 부팅(약 19 초 어치)을 덩이씩 돌린 뒤 소리를 낸다. LCD 그림이 나오고 바뀐 횟수가 는다. 진짜 롬이 없으면 건너뜀
    #[test]
    fn mv30_loads_and_plays() {
        let Some(files) = mv_files() else { return };
        std::thread::Builder::new()
            .stack_size(128 << 20)
            .spawn(move || {
                let (mut l, steps, worst) = load_set(files, 16, "MV-30", None);
                std::println!("MV-30 읽기·켜기: 걸음 {steps} 번, 한 걸음 최대 {:.2} ms", worst.as_secs_f64() * 1e3);
                let s = l.mv30.as_deref_mut().expect("MV-30 이 안 켜졌다");
                assert!(s.booted());
                let mut img = [0u8; crate::gs::WIDE_BYTES];
                assert!(s.lcd_wide(&mut img) && img.iter().any(|&b| b != 0), "LCD 그림이 비었다");
                assert!(s.lcd_wide_gen().is_some_and(|g| g > 0));
                // 파트 1 = 채널 1
                let (peak, _) = note_level(s, 0, 60);
                assert!(peak > 300, "peak {peak}");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// JV-1080 과 SC-8850 의 같은 음(GM 1 번 피아노, C4, 세기 127, 1 초) 크기를 견준다 (예전 `jv1080::synth::GAIN_Q8` 384 를 고른 근거 — 지금 크기 맞춤은 `crate::level` 표, 2026-12-13).
    /// 또 CUTOFF(CC74)·RESO(CC71) 에 JV-1080 GM 모드가 반응하는지 본다 (소리의 1 차 차분 에너지 = 밝기). 진짜 롬이 없으면 건너뜀
    #[test]
    #[ignore = "롬 둘을 켜는 긴 시험 — 손으로만 (--ignored --nocapture)"]
    fn jv1080_level_vs_sc8850() {
        let Some(jv) = jv_files() else { return };
        let dir = std::path::Path::new("H:/msx/NEWmsx/MIDI관련 ROM,패널/sc8850");
        let mut files = jv;
        for (i, names) in P50_ALIAS.iter().enumerate() {
            let Ok(d) = std::fs::read(dir.join(names[1])) else { return };
            files.insert(format!("\\midisound\\sc8850\\{}", P50_FILES[i]).to_ascii_lowercase(), d);
        }
        std::thread::Builder::new()
            .stack_size(128 << 20)
            .spawn(move || {
                let mut src = Mem { files, chunk: 1 << 20, reads: 0 };
                let (mut al, mut say) = (HeapJv, |a: Arguments<'_>| std::print!("{a}"));
                let mut l = MidiLoad::new();
                l.set_choice("", "", 14);
                l.start(&[4]);
                l.run_all(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" });
                l.set_choice("", "", 5);
                l.start(&[4]);
                l.run_all(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" });
                let jv = l.jv1080.as_deref_mut().expect("JV-1080");
                let p50 = l.sc8850.as_deref_mut().expect("SC-8850");
                for (prog, note) in [(0u8, 60u8), (48, 60), (80, 72)] {
                    let (jp, jr) = note_level(jv, prog, note);
                    let (sp, sr) = note_level(p50, prog, note);
                    std::println!("프로그램 {prog:3} 음 {note}: JV-1080 최고 {jp:6} RMS {jr:8.1} | SC-8850 최고 {sp:6} RMS {sr:8.1} | 최고 비 {:.2} RMS 비 {:.2}", f64::from(sp) / f64::from(jp.max(1)), sr / jr.max(1.0));
                }
                // CC74·CC71: 톱니(81 번)로 0 과 127 에서 밝기를 견줌
                let bright = |s: &mut dyn GsSynth, cut: u8, res: u8| {
                    for &x in &[0xB0u8, 74, cut, 0xB0, 71, res, 0xC0, 80, 0x90, 48, 0x7f] {
                        s.midi(x);
                    }
                    let (mut a, mut b) = ([0i32; 480], [0i32; 480]);
                    let (mut d, mut e, mut prev) = (0f64, 0f64, 0i32);
                    for k in 0..100 {
                        s.render(&mut a, &mut b);
                        if k >= 20 {
                            for &x in a.iter() {
                                d += f64::from(x - prev).powi(2);
                                e += f64::from(x).powi(2);
                                prev = x;
                            }
                        }
                    }
                    for &x in &[0x80u8, 48, 0, 0xB0, 74, 64, 0xB0, 71, 64] {
                        s.midi(x);
                    }
                    for _ in 0..100 {
                        s.render(&mut a, &mut b);
                    }
                    (d / e.max(1.0)).sqrt()
                };
                for (name, s) in [("JV-1080", jv as &mut dyn GsSynth), ("SC-8850", p50 as &mut dyn GsSynth)] {
                    let (lo, mid, hi) = (bright(s, 0, 64), bright(s, 64, 64), bright(s, 127, 64));
                    let (r0, r1) = (bright(s, 64, 0), bright(s, 64, 127));
                    std::println!("{name}: 밝기 CC74 0/64/127 = {lo:.4}/{mid:.4}/{hi:.4}, CC71 0/127 = {r0:.4}/{r1:.4}");
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// SC-88Pro: SC-55·SC-88 롬이 없고 `MidiSound\SC88PRO` 에 롬이 있으면 (자동일 때) 읽어서 핀 순서를 풀고 켜서 소리를 낸다. 진짜 롬이 없으면 건너뜀
    #[test]
    fn sc88pro_loads_and_plays() {
        struct HeapP;
        impl Alloc for HeapP {
            fn bytes(&mut self, n: usize) -> Option<&'static mut [u8]> {
                Some(Vec::leak(vec![0u8; n]))
            }
            fn sc55(&mut self) -> Option<&'static mut Sc55> {
                None
            }
            fn mt32(&mut self) -> Option<&'static mut Synth> {
                None
            }
            fn sc88pro(&mut self) -> Option<&'static mut Sc88ProSynth> {
                Some(Box::leak(Box::new(Sc88ProSynth::new())))
            }
        }
        let dir = std::path::Path::new("H:/msx/####USB X86MSX/midirom/sc88pro");
        let mut files = HashMap::new();
        for names in P88_FILES {
            let Some((n, d)) = names.iter().find_map(|n| std::fs::read(dir.join(n)).ok().map(|d| (*n, d))) else { return };
            files.insert(format!("\\midisound\\sc88pro\\{n}").to_ascii_lowercase(), d);
        }
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                let mut src = Mem { files, chunk: 1 << 20, reads: 0 };
                let (mut al, mut say) = (HeapP, |_: Arguments<'_>| {});
                let mut l = MidiLoad::new();
                l.start(&[4]);
                l.run_all(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" });
                let s = l.sc88pro.as_deref_mut().expect("SC-88Pro 가 안 켜졌다");
                for &x in &[0x90u8, 0x3c, 0x7f] {
                    s.midi(x);
                }
                let (mut a, mut b) = ([0i32; 512], [0i32; 512]);
                let mut peak = 0;
                for _ in 0..200 {
                    s.render(&mut a, &mut b);
                    peak = a.iter().chain(b.iter()).fold(peak, |p, &x: &i32| p.max(x.abs()));
                }
                assert!(peak > 300, "peak {peak}");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// 마스터님 롬 모음의 표준 이름(`sc88_control_1.01.bin`·`sc88vl_control_1.04.bin`·`sc8850_*`)도 찾아 쓴다
    #[test]
    fn standard_rom_names_are_found() {
        let mut files = HashMap::new();
        for n in ["sc88_wave2.bin", "sc88vl_control_1.04.bin", "sc8850_program.bin", "sc88pro_control_1.02.bin"] {
            files.insert(format!("\\midisound\\x\\{n}"), vec![0u8; 4]);
        }
        let mut src = Mem { files, chunk: 1 << 20, reads: 0 };
        let dir = "\\MidiSound\\X\\";
        assert_eq!(first_present(&mut src, dir, SC88_ALIAS[3]), "sc88_wave2.bin");
        assert_eq!(first_present(&mut src, dir, SC88_VL_ALIAS), "sc88vl_control_1.04.bin");
        assert_eq!(first_present(&mut src, dir, P50_ALIAS[3]), "sc8850_program.bin");
        assert_eq!(first_present(&mut src, dir, P88_FILES[0]), "sc88pro_control_1.02.bin");
        // 아무것도 없으면 표준 첫 이름
        assert_eq!(first_present(&mut src, dir, SC88_ALIAS[1]), "PCM_IC_325.bin");
    }

    /// SC-8820: 다른 롬이 없고 `MidiSound\SC8820` 에 롬이 있으면 (자동일 때) 읽어서 켜고 소리를 낸다.
    /// 마스터님 롬 모음(`MIDI관련 ROM,패널\sc8820`)의 표준 이름을 쓴다. 진짜 롬이 없으면 건너뜀
    #[test]
    fn sc8820_loads_and_plays() {
        struct Heap20;
        impl Alloc for Heap20 {
            fn bytes(&mut self, n: usize) -> Option<&'static mut [u8]> {
                Some(Vec::leak(vec![0u8; n]))
            }
            fn sc55(&mut self) -> Option<&'static mut Sc55> {
                None
            }
            fn mt32(&mut self) -> Option<&'static mut Synth> {
                None
            }
            fn sc8820(&mut self) -> Option<&'static mut Sc8820Synth> {
                Some(Box::leak(Box::new(Sc8820Synth::new())))
            }
        }
        let dir = std::path::Path::new("H:/msx/NEWmsx/MIDI관련 ROM,패널/sc8820");
        let mut files = HashMap::new();
        for names in P20_ALIAS {
            let Some((n, d)) = names.iter().find_map(|n| std::fs::read(dir.join(n)).ok().map(|d| (*n, d))) else { return };
            files.insert(format!("\\midisound\\sc8820\\{n}").to_ascii_lowercase(), d);
        }
        std::thread::Builder::new()
            .stack_size(128 << 20)
            .spawn(move || {
                let mut src = Mem { files, chunk: 1 << 20, reads: 0 };
                let (mut al, mut say) = (Heap20, |_: Arguments<'_>| {});
                let mut l = MidiLoad::new();
                l.start(&[4]);
                l.run_all(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" });
                let s = l.sc8820.as_deref_mut().expect("SC-8820 이 안 켜졌다");
                for &x in &[0x90u8, 0x3c, 0x7f] {
                    s.midi(x);
                }
                let (mut a, mut b) = ([0i32; 512], [0i32; 512]);
                let mut peak = 0;
                for _ in 0..200 {
                    s.render(&mut a, &mut b);
                    peak = a.iter().chain(b.iter()).fold(peak, |p, &x: &i32| p.max(x.abs()));
                }
                assert!(peak > 300, "peak {peak}");
                // 일꾼 코어의 MIDI 스택은 512 KiB: 거기서 화음을 렌더해도 넘치지 않는다
                let s: &'static mut Sc8820Synth = l.sc8820.take().unwrap();
                std::thread::Builder::new()
                    .stack_size(512 << 10)
                    .spawn(move || {
                        for n in [0x3cu8, 0x40, 0x43, 0x48, 0x4c, 0x50] {
                            for &x in &[0x90u8, n, 0x7f] {
                                s.midi(x);
                            }
                        }
                        let (mut a, mut b) = ([0i32; 800], [0i32; 800]);
                        for _ in 0..150 {
                            s.render(&mut a, &mut b);
                        }
                    })
                    .unwrap()
                    .join()
                    .unwrap();
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// SC-880·SK-88Pro: SC-88Pro 보드 변종. 마스터님 롬 모음(`MIDI관련 ROM,패널`)으로 읽어서 켜고 소리를 낸다. 롬이 없으면 건너뜀
    #[test]
    fn sc880_and_sk88pro_load_and_play() {
        struct HeapV;
        impl Alloc for HeapV {
            fn bytes(&mut self, n: usize) -> Option<&'static mut [u8]> {
                Some(Vec::leak(vec![0u8; n]))
            }
            fn sc55(&mut self) -> Option<&'static mut Sc55> {
                None
            }
            fn mt32(&mut self) -> Option<&'static mut Synth> {
                None
            }
            fn sc88pro(&mut self) -> Option<&'static mut Sc88ProSynth> {
                Some(Box::leak(Box::new(Sc88ProSynth::new())))
            }
        }
        let base = std::path::Path::new("H:/msx/NEWmsx/MIDI관련 ROM,패널");
        let rd = |p: &str| std::fs::read(base.join(p)).ok();
        let (Some(c0), Some(w0), Some(w1), Some(w2), Some(c880), Some(sk)) = (
            rd("sc88pro/sc88pro_control_1.02.bin"),
            rd("sc88pro/sc88pro_wave0.bin"),
            rd("sc88pro/sc88pro_wave1.bin"),
            rd("sc88pro/sc88pro_wave2.bin"),
            rd("sc880/sc880_control_1.04.bin"),
            rd("sk88pro/sk88pro_program_1.01.bin"),
        ) else {
            return;
        };
        for (set, name) in [(7u8, "SC-880"), (8, "SK-88Pro")] {
            let mut files = HashMap::new();
            files.insert("\\midisound\\sc88pro\\sc88pro_control_1.02.bin".to_string(), c0.clone());
            files.insert("\\midisound\\sc88pro\\sc88pro_wave0.bin".to_string(), w0.clone());
            files.insert("\\midisound\\sc88pro\\sc88pro_wave1.bin".to_string(), w1.clone());
            files.insert("\\midisound\\sc88pro\\sc88pro_wave2.bin".to_string(), w2.clone());
            files.insert("\\midisound\\sc880\\sc880_control_1.04.bin".to_string(), c880.clone());
            files.insert("\\midisound\\sk88pro\\sk88pro_program_1.01.bin".to_string(), sk.clone());
            std::thread::Builder::new()
                .stack_size(128 << 20)
                .spawn(move || {
                    let mut src = Mem { files, chunk: 1 << 20, reads: 0 };
                    let (mut al, mut say) = (HeapV, |_: Arguments<'_>| {});
                    let mut l = MidiLoad::new();
                    l.set_choice("", "", set);
                    l.start(&[4]);
                    l.run_all(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" });
                    let s = l.sc88pro.as_deref_mut().unwrap_or_else(|| panic!("{name} 이 안 켜졌다"));
                    assert_eq!(s.model_name(), name);
                    for &x in &[0x90u8, 0x3c, 0x7f] {
                        s.midi(x);
                    }
                    let (mut a, mut b) = ([0i32; 512], [0i32; 512]);
                    let mut peak = 0;
                    for _ in 0..200 {
                        s.render(&mut a, &mut b);
                        peak = a.iter().chain(b.iter()).fold(peak, |p, &x: &i32| p.max(x.abs()));
                    }
                    assert!(peak > 300, "{name} peak {peak}");
                })
                .unwrap()
                .join()
                .unwrap();
        }
    }

    /// XPGS: SC-88 웨이브 4개 + XPGS 펌웨어·5번째 웨이브로 읽어서 켜고 소리를 낸다. 롬이 없으면 건너뜀
    #[test]
    fn xpgs_loads_and_plays() {
        struct HeapX;
        impl Alloc for HeapX {
            fn bytes(&mut self, n: usize) -> Option<&'static mut [u8]> {
                Some(Vec::leak(vec![0u8; n]))
            }
            fn sc55(&mut self) -> Option<&'static mut Sc55> {
                None
            }
            fn mt32(&mut self) -> Option<&'static mut Synth> {
                None
            }
            fn sc88(&mut self) -> Option<&'static mut Sc88Synth> {
                Some(Box::leak(Box::new(Sc88Synth::new())))
            }
        }
        let base = std::path::Path::new("H:/msx/NEWmsx/MIDI관련 ROM,패널");
        let rd = |p: &str| std::fs::read(base.join(p)).ok();
        let (Some(c), Some(w0), Some(w1), Some(w2), Some(w3), Some(w4)) = (
            rd("xpgs/xpgs_control.bin"),
            rd("sc88/sc88_wave0.bin"),
            rd("sc88/sc88_wave1.bin"),
            rd("sc88/sc88_wave2.bin"),
            rd("sc88/sc88_wave3.bin"),
            rd("xpgs/xpgs_wave4.bin"),
        ) else {
            return;
        };
        let mut files = HashMap::new();
        files.insert("\\midisound\\xpgs\\xpgs_control.bin".to_string(), c);
        files.insert("\\midisound\\xpgs\\xpgs_wave4.bin".to_string(), w4);
        for (i, w) in [w0, w1, w2, w3].into_iter().enumerate() {
            files.insert(format!("\\midisound\\sc88\\pcm_ic_{}.bin", 325 + i), w);
        }
        std::thread::Builder::new()
            .stack_size(128 << 20)
            .spawn(move || {
                let mut src = Mem { files, chunk: 1 << 20, reads: 0 };
                let (mut al, mut say) = (HeapX, |_: Arguments<'_>| {});
                let mut l = MidiLoad::new();
                l.set_choice("", "", 9);
                l.start(&[4]);
                l.run_all(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" });
                let s = l.sc88.as_deref_mut().expect("XPGS 가 안 켜졌다");
                assert_eq!(s.model_name(), "XPGS");
                for &x in &[0x90u8, 0x3c, 0x7f] {
                    s.midi(x);
                }
                let (mut a, mut b) = ([0i32; 512], [0i32; 512]);
                let mut peak = 0;
                for _ in 0..200 {
                    s.render(&mut a, &mut b);
                    peak = a.iter().chain(b.iter()).fold(peak, |p, &x: &i32| p.max(x.abs()));
                }
                assert!(peak > 300, "XPGS peak {peak}");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    /// SC-55 변종(SC-55ST · SC-B55 · SCC-1A): 마스터님 롬 모음(`MIDI관련 ROM,패널`)으로 읽어서 켜고 소리를 낸다. 롬이 없으면 건너뜀
    #[test]
    fn sc55_variants_load_and_play() {
        struct HeapV;
        impl Alloc for HeapV {
            fn bytes(&mut self, n: usize) -> Option<&'static mut [u8]> {
                Some(Vec::leak(vec![0u8; n]))
            }
            fn sc55(&mut self) -> Option<&'static mut Sc55> {
                Some(Box::leak(Box::new(Sc55::new())))
            }
            fn mt32(&mut self) -> Option<&'static mut Synth> {
                None
            }
        }
        let base = std::path::Path::new("H:/msx/NEWmsx/MIDI관련 ROM,패널");
        let local_sm = std::path::Path::new("H:/msx/NEWmsx/local/MidiSound/SC55/rom_sm.bin");
        // (Sc55Set, 이름, [(USB 쪽 자리, 롬 모음 쪽 파일)])
        type Case<'a> = (u8, &'a str, &'a [(&'a str, &'a str)]);
        let cases: [Case<'_>; 4] = [
            (
                10,
                "SC-155",
                &[
                    ("sc155\\sc155_internal.bin", "sc155/sc155_internal.bin"),
                    ("sc155\\sc155_program_1.00-rev1.bin", "sc155/sc155_program_1.00-rev1.bin"),
                    ("sc55\\sc55_wave0.bin", "sc55/sc55_wave0.bin"),
                    ("sc55\\sc55_wave1.bin", "sc55/sc55_wave1.bin"),
                    ("sc55\\sc55_wave2.bin", "sc55/sc55_wave2.bin"),
                ],
            ),
            (
                12,
                "SC-B55",
                &[
                    ("scb55\\scb55_internal.bin", "scb55/scb55_internal.bin"),
                    ("scb55\\scb55_program.bin", "scb55/scb55_program.bin"),
                    ("sc55mk2\\sc55mk2_wave0.bin", "sc55mk2/sc55mk2_wave0.bin"),
                    ("sc55mk2\\sc55mk2_wave1.bin", "sc55mk2/sc55mk2_wave1.bin"),
                ],
            ),
            (
                13,
                "SCC-1A",
                &[
                    ("scc1a\\scc1a_internal.bin", "scc1a/scc1a_internal.bin"),
                    ("scc1a\\scc1a_program_1.30.bin", "scc1a/scc1a_program_1.30.bin"),
                    ("scc1a\\scc1a_wave0.bin", "scc1a/scc1a_wave0.bin"),
                    ("scc1a\\scc1a_wave1.bin", "scc1a/scc1a_wave1.bin"),
                    ("scc1a\\scc1a_wave2.bin", "scc1a/scc1a_wave2.bin"),
                ],
            ),
            (
                11,
                "SC-55ST",
                &[
                    ("sc55st\\sc55st_program_1.00.bin", "sc55st/sc55st_program_1.00.bin"),
                    ("sc55mk2\\sc55mk2_internal.bin", "sc55mk2/sc55mk2_internal.bin"),
                    ("sc55mk2\\sc55mk2_wave0.bin", "sc55mk2/sc55mk2_wave0.bin"),
                    ("sc55mk2\\sc55mk2_wave1.bin", "sc55mk2/sc55mk2_wave1.bin"),
                ],
            ),
        ];
        for (set, name, list) in cases {
            let mut files = HashMap::new();
            let mut ok = true;
            for (usb, rel) in list {
                match std::fs::read(base.join(rel)) {
                    Ok(d) => {
                        files.insert(format!("\\midisound\\{usb}"), d);
                    }
                    Err(_) => ok = false,
                }
            }
            if set == 11 {
                match std::fs::read(local_sm) {
                    Ok(d) => {
                        files.insert("\\midisound\\sc55mk2\\rom_sm.bin".to_string(), d);
                    }
                    Err(_) => ok = false,
                }
            }
            if !ok {
                continue;
            }
            std::thread::Builder::new()
                .stack_size(128 << 20)
                .spawn(move || {
                    let mut src = Mem { files, chunk: 1 << 20, reads: 0 };
                    let (mut al, mut say) = (HeapV, |_: Arguments<'_>| {});
                    let mut l = MidiLoad::new();
                    l.set_choice("", "", set);
                    l.start(&[4]);
                    l.run_all(&mut Cx { src: &mut src, al: &mut al, say: &mut say, sf_name: "", gs_name: "" });
                    let s = l.sc55.as_deref_mut().unwrap_or_else(|| panic!("{name} 이 안 켜졌다"));
                    assert_eq!(s.model_name(), name);
                    for &x in &[0x90u8, 0x3c, 0x7f] {
                        s.midi(x);
                    }
                    let (mut a, mut b) = ([0i32; 512], [0i32; 512]);
                    let mut peak = 0;
                    for _ in 0..200 {
                        s.render(&mut a, &mut b);
                        peak = a.iter().chain(b.iter()).fold(peak, |p, &x: &i32| p.max(x.abs()));
                    }
                    assert!(peak > 300, "{name} peak {peak}");
                    if set == 10 {
                        // 공장 초기화가 돌았으면 프로그램 체인지로 소리가 바뀐다
                        let mut energy = |pc: u8| {
                            for &x in &[0xC0u8, pc, 0x90, 0x3c, 0x7f] {
                                s.midi(x);
                            }
                            let mut e = 0i64;
                            for _ in 0..40 {
                                s.render(&mut a, &mut b);
                                e += a.iter().map(|&x| i64::from(x).abs()).sum::<i64>();
                            }
                            for &x in &[0x80u8, 0x3c, 0x40] {
                                s.midi(x);
                            }
                            for _ in 0..40 {
                                s.render(&mut a, &mut b);
                            }
                            e
                        };
                        let (e0, e8) = (energy(0), energy(8));
                        assert_ne!(e0, e8, "SC-155 프로그램 체인지가 안 먹음");
                    }
                })
                .unwrap()
                .join()
                .unwrap();
        }
    }

}
