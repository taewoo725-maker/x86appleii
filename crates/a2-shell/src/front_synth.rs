// made in Kim.T.W. 수정일 : 2026-12-28
//! MIDI 카드 없이 F9 전면창만 열었을 때의 음원 고르기 (88emuplayer 처럼): 창 아래 왼쪽의 풀다운 칸과 그 위로 펼치는 팝업.
//! 롬이 없는 음원은 흐리게 "롬 없음"으로 보이고 고를 수 없다. Home 또는 마우스로 열고, ↑↓←→ 고르기 · Enter 이 음원으로 · Esc 그대로 두기.

use super::Front;
use crate::files::Files;
use crate::keys::Key;
use crate::midi::Midi;
use a2_midi::rack;
use a2_midiwin::font::SMALL;
use a2_midiwin::overlay::Canvas;
use a2_midiwin::romsets::{MtScan, Why};
use a2_shell::disklist::Name;
use core::fmt::Write;
use io_boot::Storage;

/// 팝업의 칸 (머리글, 음원). [`MT`]·[`CM`] 은 롬 모델로 가르는 MT-32 두 줄, [`CM64`] 는 CM-32L + CM-32P, 0 은 빼기
const MT: u8 = 100;
const CM: u8 = 101;
const CM64: u8 = 103;
/// 그림에는 있지만 아직 못 울리는 것
const XPGS: u8 = 102;
const COLS: [(&str, &[u8]); 3] = [
    ("GS", &[5, 4, 6, 7, 8, 9, 10, 11]),
    ("GS", &[XPGS, 13, 14, 15, 16, 17, 18, 19]),
    ("LA · 그 밖", &[MT, CM, CM64, rack::GM_SF, rack::GM_FM, rack::USB, rack::NONE]),
];
const ROWS: usize = 9;
/// 창 아래 풀다운 칸의 폭 (배율 1)
pub(super) const CELL_W: u32 = 124;
const COL_W: u32 = 150;

const PANEL: u32 = 0x001E_1814;
const ORANGE: u32 = 0x00E8_A33D;
const BLUE: u32 = 0x0078_A0E0;
const WHITE: u32 = 0x00F0_F0F0;
const GRAY: u32 = 0x0070_7078;
const DARK: u32 = 0x0018_181C;
const GREEN: u32 = 0x004F_E374;

#[derive(Clone, Copy)]
pub(super) struct Choose {
    pub open: bool,
    item: [[u8; ROWS]; 3],
    n: [usize; 3],
    /// 고를 수 있는가
    ok: [[bool; ROWS]; 3],
    col: usize,
    row: usize,
    /// MT-32 · CM-32L 의 (제어 롬, 소리 롬)
    mt: [Option<[Option<Name>; 2]>; 2],
    /// 지금 고른 MT 모델
    now_cm: bool,
    /// 지금 CM-64 로 울리나
    now_64: bool,
    /// 창이 그려진 자리 (x, y, 폭, 높이, 배율)
    win: (u32, u32, u32, u32, u32),
    /// 마우스 화살표 (움직인 적이 있을 때만)
    mouse: Option<(i32, i32)>,
    down: bool,
}

impl Choose {
    pub const fn new() -> Self {
        Self { open: false, item: [[0; ROWS]; 3], n: [0; 3], ok: [[false; ROWS]; 3], col: 0, row: 0, mt: [None; 2], now_cm: false, now_64: false, win: (0, 0, 0, 0, 1), mouse: None, down: false }
    }

    /// 풀다운 칸 (x, y, 폭, 높이)
    fn cell(&self) -> (u32, u32, u32, u32) {
        let (x, y, _, h, sc) = self.win;
        (x + 4 * sc, (y + h).saturating_sub(22 * sc), CELL_W * sc, 20 * sc)
    }

    /// 팝업 (x, y, 폭, 높이, 줄 높이)
    fn popup(&self) -> (u32, u32, u32, u32, u32) {
        let sc = self.win.4;
        let line = (SMALL.height + 3) * sc;
        let rows = self.n.iter().copied().max().unwrap_or(0) as u32;
        let h = line * (rows + 2) + 12 * sc;
        let cols = self.n.iter().filter(|&&n| n > 0).count() as u32;
        let w = (COL_W * cols).max(230) * sc;
        (self.cell().0, self.cell().1.saturating_sub(h + 8 * sc), w, h, line)
    }

    /// `(col, row)` 줄이 화면에서 차지하는 자리
    fn line_at(&self, col: usize, row: usize) -> (u32, u32, u32, u32) {
        let (x, y, _, _, line) = self.popup();
        let sc = self.win.4;
        let shown = self.n[..col].iter().filter(|&&n| n > 0).count() as u32;
        (x + 6 * sc + COL_W * sc * shown, y + 6 * sc + line * (row as u32 + 2), (COL_W - 12) * sc, line)
    }

    /// 위·아래의 고를 수 있는 줄로
    fn step_row(&mut self, down: bool) {
        let n = self.n[self.col].max(1);
        for _ in 0..n {
            self.row = (self.row + if down { 1 } else { n - 1 }) % n;
            if self.ok[self.col][self.row] {
                break;
            }
        }
    }

    /// 옆 칸에서 가장 가까운 고를 수 있는 줄로
    fn step_col(&mut self, right: bool) {
        for _ in 0..3 {
            self.col = (self.col + if right { 1 } else { 2 }) % 3;
            let near = (0..self.n[self.col]).filter(|&r| self.ok[self.col][r]).min_by_key(|&r| r.abs_diff(self.row));
            if let Some(row) = near {
                self.row = row;
                break;
            }
        }
    }
}

fn label(sound: u8) -> &'static str {
    match sound {
        MT => "MT-32",
        XPGS => "XPGS",
        CM64 => "CM-64",
        CM => "CM-32L",
        rack::NONE => "빼기",
        rack::GM_SF => "GM SoundFont",
        rack::GM_FM => "FM (내장)",
        rack::USB => "USB MIDI",
        s => rack::SOUNDS.get(usize::from(s)).copied().unwrap_or(""),
    }
}

/// MT-32 음원 가운데 지금 어느 줄인가
fn mt_line(cm32l: bool, cm64: bool) -> u8 {
    match (cm64, cm32l) {
        (true, _) => CM64,
        (false, true) => CM,
        (false, false) => MT,
    }
}

/// CM-32P 롬 넷이 모두 있는가
fn cm32p_present(files: &mut Files, st: &mut Storage) -> bool {
    let mut found = 0u8;
    let _ = files.list(st, "MidiSound/MT32", |name, size| {
        for (i, want) in a2_midi::midiload::CM32P_FILES.iter().enumerate() {
            if size > 0 && name.eq_ignore_ascii_case(want) {
                found |= 1 << i;
            }
        }
    });
    found == 0x0F
}

/// 음원이 읽는 `MidiSound/` 아래 폴더
fn dirs(sound: u8) -> &'static [&'static str] {
    match sound {
        rack::GM_SF => &["SoundFont"],
        4 => &["sc55mk2"],
        5 => &["sc55"],
        6 => &["sc88"],
        7 => &["sc88pro", "vegspro"],
        8 => &["sc8850"],
        9 => &["sc8820"],
        10 => &["sc880"],
        11 => &["sk88pro"],
        13 => &["sc155"],
        14 => &["sc55st"],
        15 => &["scb55"],
        16 => &["scc1a"],
        17 => &["jv1080"],
        18 => &["xv3080"],
        19 => &["mv30"],
        _ => &[],
    }
}

/// 그 음원의 파일이 USB 에 있는가
fn present(files: &mut Files, st: &mut Storage, sound: u8) -> bool {
    // 내장 FM · USB MIDI · 빼기는 파일이 없어도 된다
    if matches!(sound, rack::NONE | rack::GM_FM | rack::USB) {
        return true;
    }
    dirs(sound).iter().any(|d| {
        let mut path = crate::Line::new();
        let _ = write!(path, "MidiSound/{d}");
        let mut any = false;
        // 안내 글(.txt)만 든 빈 폴더는 없는 것. SoundFont 는 .sf2 가 있어야 한다
        let _ = files.list(st, path.as_str(), |name, size| {
            let ext = name.rsplit_once('.').map_or("", |x| x.1);
            let fits = if sound == rack::GM_SF { ext.eq_ignore_ascii_case("sf2") } else { !ext.eq_ignore_ascii_case("txt") };
            any |= size > 0 && fits;
        });
        any
    })
}

impl Front {
    /// 팝업을 연다 (`now` = 지금 음원)
    fn choose_open(&mut self, synth: &mut Midi, files: &mut Files, st: Option<&mut Storage>) {
        let Some(st) = st else { return };
        let now = synth.rack.setup.dev[0].sound;
        let now_cm = super::mt_is_cm32l(synth);
        let now_64 = synth.rack.has_cm();
        // MT-32 롬은 내용을 보고 MT-32 인지 CM-32L 인지 가른다
        let mut mt: [Option<[Option<Name>; 2]>; 2] = [None; 2];
        if let Some(buf) = self.rom_scan.as_deref_mut() {
            let mut io = super::midiset::Roms { files: &mut *files, st: &mut *st };
            let scan = MtScan::scan(&mut io, buf);
            // 두루 쓰이는 판을 먼저 (CM-32LN 롬은 실기 보드에서 소리가 끊겼다)
            let rank = |label: &str| match label {
                "MT-32 v1.07" | "CM-32L v1.02" => 0,
                "CM-32LN v1.00" => 2,
                _ => 1,
            };
            let mut best = [u8::MAX; 2];
            for s in scan.sets[..scan.n].iter().filter(|s| s.why == Why::None) {
                let m = usize::from(s.model).min(1);
                if rank(s.label) < best[m] {
                    best[m] = rank(s.label);
                    mt[m] = Some([Name::new(s.ctl.as_str()), Name::new(s.pcm.as_str())]);
                }
            }
        }
        let pcm = cm32p_present(files, st);
        let c = &mut self.choose;
        (c.item, c.n, c.ok, c.col, c.row, c.mt, c.now_cm, c.now_64) = ([[0; ROWS]; 3], [0; 3], [[false; ROWS]; 3], usize::MAX, 0, mt, now_cm, now_64);
        for (col, (_, list)) in COLS.iter().enumerate() {
            for &sound in list.iter() {
                let there = match sound {
                    MT => c.mt[0].is_some(),
                    CM => c.mt[1].is_some(),
                    // CM-64 = CM-32L + CM-32P
                    CM64 => c.mt[1].is_some() && pcm,
                    XPGS => false,
                    s => present(files, st, s),
                };
                let row = c.n[col];
                (c.item[col][row], c.ok[col][row]) = (sound, there);
                c.n[col] += 1;
                if sound == now || (now == rack::MT32 && sound == mt_line(now_cm, now_64)) {
                    (c.col, c.row) = (col, row);
                }
            }
        }
        // 지금 음원이 없으면 FM (늘 있다)
        if c.col == usize::MAX {
            (c.col, c.row) = (2, (0..c.n[2]).find(|&r| c.item[2][r] == rack::GM_FM).unwrap_or(0));
        }
        c.open = true;
    }

    /// 고른 줄로 정한다
    fn choose_take(&mut self, out: &mut super::Out) {
        let c = &mut self.choose;
        c.open = false;
        let sound = c.item[c.col][c.row];
        match sound {
            MT | CM | CM64 => {
                out.player = Some(rack::MT32);
                out.mt_rom = c.mt[usize::from(sound != MT)];
                out.cm64 = Some(sound == CM64);
            }
            s => out.player = Some(s),
        }
    }

    /// 카드 없이 열었을 때의 키. 여기서 썼으면 `true`
    pub(super) fn choose_key(&mut self, k: Key, synth: &mut Midi, files: &mut Files, st: Option<&mut Storage>, out: &mut super::Out) -> bool {
        let home = matches!(k, Key::Fn(0xC7) | Key::Other(0xC7));
        if !self.choose.open {
            if home {
                self.choose_open(synth, files, st);
            }
            return home;
        }
        let c = &mut self.choose;
        match k {
            Key::Ascii(0x0B) => c.step_row(false),
            Key::Ascii(0x0A) => c.step_row(true),
            Key::Ascii(0x08) => c.step_col(false),
            Key::Ascii(0x15) => c.step_col(true),
            Key::Ascii(0x1B) => c.open = false,
            Key::Ascii(b'\r') => self.choose_take(out),
            _ if home => c.open = false,
            _ => {}
        }
        true
    }

    /// 마우스가 움직였거나 단추가 바뀌었다 (카드 없이 연 창에서만)
    pub fn mouse(&mut self, dx: i32, dy: i32, buttons: u8, synth: &mut Midi, files: &mut Files, st: Option<&mut Storage>) -> super::Out {
        let mut out = super::Out::default();
        if self.card || self.win.is_none() || self.pick.open {
            return out;
        }
        let c = &mut self.choose;
        let (x, y, w, h, _) = c.win;
        let at = c.mouse.unwrap_or(((x + w / 2) as i32, (y + h / 2) as i32));
        let at = ((at.0 + dx).clamp(0, (x * 2 + w) as i32 - 1), (at.1 + dy).clamp(0, (y + h) as i32 - 1));
        c.mouse = Some(at);
        out.redraw = true;
        let down = buttons & 1 != 0;
        let click = down && !c.down;
        c.down = down;
        if !click {
            return out;
        }
        let inside = |(x, y, w, h): (u32, u32, u32, u32)| at.0 >= x as i32 && at.0 < (x + w) as i32 && at.1 >= y as i32 && at.1 < (y + h) as i32;
        if inside(c.cell()) {
            if c.open {
                c.open = false;
            } else {
                self.choose_open(synth, files, st);
            }
        } else if c.open {
            let hit = (0..3).flat_map(|col| (0..c.n[col]).map(move |row| (col, row))).find(|&(col, row)| inside(c.line_at(col, row)));
            match hit {
                Some(at) if c.ok[at.0][at.1] => {
                    (c.col, c.row) = at;
                    self.choose_take(&mut out);
                    out.redraw = true;
                }
                // 흐린 줄은 아무 일 없음
                Some(_) => {}
                None => c.open = false,
            }
        }
        out
    }

    /// 창(`win` = 자리와 배율) 위에 풀다운 칸과 팝업, 마우스 화살표
    pub(super) fn choose_draw(&mut self, c: &mut Canvas<'_>, win: (u32, u32, u32, u32, u32), synth: &mut Midi) {
        self.choose.win = win;
        let ch = &self.choose;
        let sc = win.4;
        let f = &SMALL;
        let now = synth.rack.setup.dev[0].sound;
        let name = match now {
            rack::NONE => "음원 없음",
            rack::MT32 => label(mt_line(super::mt_is_cm32l(synth), synth.rack.has_cm())),
            s => label(s),
        };
        let (x, y, w, h) = ch.cell();
        c.fill_rect(x, y, w, h, PANEL);
        c.frame(x, y, w, h, ORANGE);
        c.text_s(f, x + 6 * sc, y + 2 * sc, name, WHITE, None, sc);
        c.text_s(f, (x + w).saturating_sub(14 * sc), y + 2 * sc, if ch.open { "▲" } else { "▼" }, ORANGE, None, sc);
        if ch.open {
            // 창의 키 안내 줄을 팝업의 안내로 바꿔 쓴다
            let (wx, wy, ww, wh, _) = win;
            let hx = x + w + 8 * sc;
            c.fill_rect(hx, (wy + wh).saturating_sub(22 * sc), (wx + ww).saturating_sub(hx + 2 * sc), 20 * sc, DARK);
            c.text_s(f, hx, y + 2 * sc, "↑↓←→ 고르기 · Enter 이 음원으로 · Esc 그대로 두기   ● 지금 음원", WHITE, None, sc);
            let (px, py, pw, ph, line) = ch.popup();
            c.fill_rect(px, py, pw, ph, PANEL);
            c.frame(px, py, pw, ph, ORANGE);
            c.frame(px + 1, py + 1, pw - 2, ph - 2, ORANGE);
            c.text_s(f, px + 12 * sc, py + 6 * sc, "음원 고르기 - 1번 자리", ORANGE, None, sc);
            for (col, (head, _)) in COLS.iter().enumerate() {
                if ch.n[col] == 0 {
                    continue;
                }
                let (hx, hy, _, _) = ch.line_at(col, 0);
                c.text_s(f, hx + 6 * sc, hy - line, head, BLUE, None, sc);
                for row in 0..ch.n[col] {
                    let (lx, ly, lw, lh) = ch.line_at(col, row);
                    let sound = ch.item[col][row];
                    let on = (col, row) == (ch.col, ch.row);
                    if on {
                        c.fill_rect(lx, ly, lw, lh, ORANGE);
                    }
                    let cur = match sound {
                        MT | CM | CM64 => now == rack::MT32 && sound == mt_line(ch.now_cm, ch.now_64),
                        rack::NONE => false,
                        s => s == now,
                    };
                    let fg = if on { DARK } else if ch.ok[col][row] { WHITE } else { GRAY };
                    if !ch.ok[col][row] {
                        // XPGS 는 롬이 있어도 아직 고를 수 없다
                        let why = if sound == XPGS { "아직" } else { "롬 없음" };
                        c.text_s(f, lx + 96 * sc, ly + sc, why, GRAY, None, sc);
                    }
                    if cur {
                        c.text_s(f, lx + 2 * sc, ly + sc, "●", if on { DARK } else { GREEN }, None, sc);
                    }
                    c.text_s(f, lx + 16 * sc, ly + sc, label(sound), fg, None, sc);
                }
            }
        }
        if let Some((mx, my)) = ch.mouse {
            let (mx, my) = (mx as u32, my as u32);
            for i in 0..12 * sc {
                c.fill_rect(mx, my + i, (i * 2 / 3 + 1).min(8 * sc), 1, WHITE);
            }
        }
    }
}
