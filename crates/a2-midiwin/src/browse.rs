// made in Kim.T.W. 수정일 : 2026-12-27
//! 파일 고르기의 모델 가운데 그리기에 필요한 것 (X86MSX `browse`)

use crate::lang::{self, S, tr};
use crate::toolwin::Txt;
use crate::menu;
use crate::overlay::Canvas;

/// 어느 창인가 (9.0.23 `browse_slot`)
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    /// 카트리지 (슬롯 번호)
    Rom(u8),
    /// 디스크 드라이브 A(0)·B(1)
    Disk(u8),
    Tape,
    /// 하드 이미지 (`true` = 슬레이브)
    Hard(bool),
    /// 가상 하드 C~H(0~5) 폴더
    Vhd(u8),
    /// MIDI 파일 (MIDI 전면창의 F1 — 고르면 그 기기로 연주)
    Mid,
    /// 어느 것도 정해지지 않음
    #[default]
    Any,
}

impl Kind {
    /// 기억 칸 번호 (롬·디스크·카세트·하드·가상 하드)
    pub fn mem(self) -> usize {
        match self {
            Kind::Rom(_) | Kind::Any => 0,
            Kind::Disk(_) => 1,
            Kind::Tape => 2,
            Kind::Hard(_) => 3,
            Kind::Vhd(_) => 4,
            Kind::Mid => 5,
        }
    }

    /// 부팅 USB 에서 이 창이 처음 열리는 폴더 (9.0.23 `browse_home_dir`)
    pub fn home(self) -> &'static str {
        HOMES[self.mem()]
    }

    /// 목록에 보일 파일인가 (폴더는 늘 보임, 9.0.23 `dir_ok` + `media.c` 표)
    pub fn shows(self, name: &str) -> bool {
        match self {
            Kind::Rom(_) | Kind::Any => menu::is_rom(name) || menu::is_zip(name),
            Kind::Disk(_) => menu::is_disk(name) || menu::is_zip(name),
            Kind::Tape => menu::is_tape(name) || menu::is_zip(name),
            Kind::Hard(_) => menu::is_hard(name) || menu::is_zip(name),
            Kind::Mid => menu::is_midi(name),
            Kind::Vhd(_) => false, // 폴더 목록만 (하드 폴더는 폴더 줄에서 Enter 로 바로 연결)
        }
    }

    /// 묶음 파일 줄에서 Enter 를 눌렀을 때 `arcio` 에 줄 키 (드라이브 B·카세트·슬레이브는 그 종류의 첫 파일)
    pub fn arc_key(self) -> u8 {
        match self {
            Kind::Disk(1) => menu::K_B,
            Kind::Tape => menu::K_T,
            _ => menu::K_ENTER,
        }
    }

    /// 창 제목 (9.0.23 `draw_browser`)
    pub fn title(self, out: &mut Txt<128>) {
        use core::fmt::Write;
        match self {
            Kind::Rom(n) => {
                let _ = write!(out, "{} {}", tr(S::SelectRom), n + 1);
            }
            Kind::Disk(d) => {
                let _ = write!(
                    out,
                    "{} {}",
                    tr(S::SelectDisk),
                    if d == 0 { 'A' } else { 'B' }
                );
            }
            Kind::Tape => {
                let _ = out.write_str(tr(S::SelectTape));
            }
            Kind::Hard(_) => {
                let _ = out.write_str(tr(S::SelectHd));
            }
            Kind::Vhd(d) => {
                // 서랍 이름 "하드 1~6" (드라이브 글자는 이은 차례대로 A: 부터라 제목에 넣지 않음 — 마스터님과 정함)
                let _ = write!(out, "{} {}", tr(S::VhdTitle), d.min(5) + 1);
            }
            Kind::Mid => {
                let _ = out.write_str(tr(S::SelectMidi));
            }
            Kind::Any => {
                let _ = out.write_str(tr(S::SelectRom));
            }
        }
    }

    pub fn filter(self) -> &'static str {
        tr(match self {
            Kind::Rom(_) | Kind::Any => S::RomFilter,
            Kind::Disk(_) => S::DiskFilter,
            Kind::Tape => S::TapeFilter,
            Kind::Hard(_) => S::HdFilter,
            Kind::Vhd(_) => S::VhdSub,
            Kind::Mid => S::MidiFilter,
        })
    }

    /// 아래 명령 줄 글
    pub fn keys(self, in_arc: bool) -> &'static str {
        tr(match self {
            Kind::Vhd(_) => S::VhdBkeys,
            Kind::Rom(_) if in_arc => S::BrowseKeysZiprom,
            _ if in_arc => S::BrowseKeysZip,
            Kind::Rom(_) => S::BrowseKeysRom,
            Kind::Mid => S::BrowseKeysMidi,
            _ => S::BrowseKeysNm,
        })
    }

    pub fn empty(self, in_arc: bool) -> &'static str {
        tr(match self {
            _ if in_arc => S::EmptyZip,
            Kind::Disk(_) => S::EmptyDisk,
            Kind::Tape => S::EmptyTape,
            Kind::Hard(_) => S::EmptyHd,
            Kind::Mid => S::EmptyMidi,
            _ => S::EmptyFolder,
        })
    }
}

const HOMES: [&str; 6] = [
    "Storage Device/ROMS",
    "Storage Device/DISK",
    "Storage Device/CAS",
    "Storage Device/HARDDISK",
    "Storage Device/VMFolder",
    "Storage Device",
];

/// 9.0.23 의 경로 꼴(`0:\a\b`)과 표시 이름(`Drive 1 (boot) > a > b`)
pub fn disp_path(vol: u8, dir: &str, path: &mut Txt<200>, name: &mut Txt<240>) {
    let _ = core::fmt::Write::write_fmt(path, format_args!("{}:\\", vol));
    drive_name(usize::from(vol), "", name);
    for (i, part) in dir.split('/').filter(|s| !s.is_empty()).enumerate() {
        if i > 0 {
            path.push("\\");
        }
        path.push(part);
        name.push(" > ");
        name.push(part);
    }
}

/// 드라이브 이름 (9.0.23 `Drive N …`): 부팅 USB 는 `(boot)`, 다른 USB 는 볼륨 이름
pub fn drive_name<const N: usize>(vol: usize, label: &str, out: &mut Txt<N>) {
    let _ = core::fmt::Write::write_fmt(out, format_args!("Drive {}", vol + 1));
    if vol == 0 {
        out.push(" (boot)");
    } else if !label.is_empty() {
        out.push(" ");
        out.push(label);
    }
}

/// 이동 키 (HID 번호)
pub const K_HOME: u8 = 0x4A;

pub const K_PGUP: u8 = 0x4B;

pub const K_END: u8 = 0x4D;

pub const K_PGDN: u8 = 0x4E;

/// ↑↓·PgUp·PgDn·←→(한 쪽씩)·Home·End 가 옮길 줄. 이동 키가 아니면 `None`. `page` = 보이는 줄 수, `n` = 줄 수
pub fn nav(code: u8, sel: usize, n: usize, page: usize) -> Option<usize> {
    let last = n.saturating_sub(1);
    Some(match code {
        menu::K_UP => sel.saturating_sub(1),
        menu::K_DOWN => (sel + 1).min(last),
        K_PGUP | menu::K_LEFT => sel.saturating_sub(page),
        K_PGDN | menu::K_RIGHT => (sel + page).min(last),
        K_HOME => 0,
        K_END => last,
        _ => return None,
    })
}

/// 글자·숫자 키(HID) → 글자
pub fn key_char(code: u8, shift: bool) -> Option<u8> {
    Some(match code {
        0x04..=0x1D => (if shift { b'A' } else { b'a' }) + (code - 0x04),
        0x1E..=0x26 if !shift => b'1' + (code - 0x1E),
        0x27 if !shift => b'0',
        0x2C => b' ',
        0x2D => {
            if shift {
                b'_'
            } else {
                b'-'
            }
        }
        0x37 if !shift => b'.',
        _ => return None,
    })
}

/// 화면에 그릴 줄 하나의 글
pub struct Cell<'a> {
    pub name: &'a str,
    pub dir: bool,
    pub size: u64,
    /// 매퍼·구분 칸 (가상 하드 창에서는 하드 폴더면 [`crate::browse_ui::VHD_MARK`])
    pub kind: &'a str,
    /// 가상 하드 창의 SYSTEM 칸: 폴더 안 DOS 시스템 파일 이름 (모르면 빈 글, 없으면 "-").
    /// MIDI 파일 고르기에서는 곡 종류 글 ([`crate::miditype::MidiType::label`], 모르면 빈 글)
    pub sys: &'a str,
    /// 가상 하드 창의 용량 칸: 하드 폴더의 용량 (예: "32 MB"), 아니면 빈 글
    pub cap: &'a str,
}

/// 그릴 것
pub struct View<'a> {
    pub kind: Kind,
    /// 드라이브 칩 글 (드라이브 목록이면 `Drives`)
    pub drive: &'a str,
    /// 그 드라이브 안 폴더 경로 (`a > b`)
    pub path: &'a str,
    pub rows: usize,
    /// 항목 수 (`..` 빼고)
    pub count: usize,
    pub sel: usize,
    pub top: usize,
    pub in_arc: bool,
    pub error: bool,
    /// 아래 "파일 이름" 칸의 글
    pub name: &'a str,
    /// 뒤에 슬롯 창을 두고 비껴서 겹쳐 뜸
    pub cascade: bool,
    /// 목록이 아직 오는 중 ("비었음" 글을 보이지 않음)
    pub loading: bool,
    /// 이 목록에 초점이 없음 (MIDI 연주 목록으로 옮겨 감) — 고른 줄을 노랗게 칠하지 않음
    pub dim: bool,
    /// 정보 칸: `None` = 새 DB 가 없어 F1 도 없음, `Some(켜짐)`. 켜져 있으면 목록은 제목만 보이고, 화면이 넓으면 오른쪽에 칸을 붙인다
    pub side: Option<bool>,
}

/// 그린 자리 (마우스)
#[derive(Clone, Copy, Default, Debug)]
pub struct Geo {
    pub list_x: u32,
    pub list_y: u32,
    pub list_w: u32,
    pub row_h: u32,
    pub vis: usize,
    pub top: usize,
    pub rows: usize,
    /// 드라이브 칩 `(x, y, 폭, 높이)`
    pub chip: (u32, u32, u32, u32),
    /// 팝업 창 자리 `(x, y, 폭, 높이)` — 새 모양에서만, 아니면 0
    pub win: (u32, u32, u32, u32),
    /// 고른 줄에서 풀다운을 펼칠 자리 `(x, 줄 위, 줄 아래)`
    pub anchor: (u32, u32, u32),
    /// 아래 키 칩 `(x, y, 폭, 높이, 눌렀을 때의 HID 키)` — 키 0 = 빈 칸
    pub chips: [(u32, u32, u32, u32, u8); 14],
    /// 가상 하드 창 정보판의 하드디스크 그림 자리 `(x, y, 폭, 높이)` — 원판이 돌 때 이 자리만 다시 그린다. 아니면 0
    pub art: (u32, u32, u32, u32),
    /// 정보 칸 자리 `(x, y, 폭, 높이)` — 없으면 0. 창(`win`)은 이것까지
    pub side: (u32, u32, u32, u32),
}

impl Geo {
    pub fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        if self.row_h == 0 || x < self.list_x || x >= self.list_x + self.list_w || y < self.list_y {
            return None;
        }
        let k = ((y - self.list_y) / self.row_h) as usize;
        (k < self.vis && self.top + k < self.rows).then_some(self.top + k)
    }

    /// 아래 키 칩을 누른 자리의 키
    pub fn key_at(&self, x: i32, y: i32) -> Option<u8> {
        let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        self.chips
            .iter()
            .find(|c| c.4 != 0 && x >= c.0 && x < c.0 + c.2 && y >= c.1 && y < c.1 + c.3)
            .map(|c| c.4)
    }

    pub fn on_chip(&self, x: i32, y: i32) -> bool {
        let (cx, cy, cw, ch) = self.chip;
        let (x, y) = (x.max(0) as u32, y.max(0) as u32);
        x >= cx && x < cx + cw && y >= cy && y < cy + ch
    }
}

pub(crate) fn count_text(out: &mut Txt<40>, n: usize) {
    let suffix = match lang::get() {
        0 => "개 항목",
        2 => " 項目",
        _ => " items",
    };
    let _ = core::fmt::Write::write_fmt(out, format_args!("{n}{suffix}"));
}

/// 보이는 줄 수와 맨 윗줄을 고른 줄에 맞춘다
pub fn scroll(sel: usize, top: usize, vis: usize, n: usize) -> usize {
    let mut t = top.min(n.saturating_sub(vis));
    if sel < t {
        t = sel;
    }
    if sel >= t + vis {
        t = sel + 1 - vis;
    }
    t
}
