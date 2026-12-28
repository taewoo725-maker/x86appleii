// made in Kim.T.W. 수정일 : 2026-12-27
//! 믹서 창 (S2c) — F10 메뉴의 "Mixer". 9.0.23 믹서(`fe.c draw_mixer`·키 처리)의 값과 규칙을 따르되, 창은 S2b 파일 창과 같은 목록 꼴:
//! 줄 차례는 9.0.23 `mix_visible` 처럼 이 기계에 있는 음원(`Msx::ch_present`) 다음 마스터, 끝에 이 판의 "설정 저장"·"닫기". 처음 고른 줄 = 마스터(9.0.23 8.7.16).
//! 키(9.0.23 믹서 키 그대로): ←→ 채널 고르기(돌아감) · ↑ 음량 +5(끔 풀림) · ↓ 음량 −5 · Space·Enter·키패드 Enter 끄기/켜기
//! (저장 줄의 Enter = 저장, 닫기 줄의 Enter = 닫기) · `[` `]` `\` 좌우 · Esc 닫기.
//! 창이 떠 있어도 기계는 계속 돌고(§8-25 라이브 창), 바꾼 값은 키마다 바로 소리에 쓰인다(부르는 쪽이 `Changed` 를 받으면 `Mixer` 를 기계에 넣음).

use crate::font::Font;
use crate::lang::{S, tr};
use crate::overlay::{Canvas, Key};
use crate::shim::mix::{Ch, Mixer};
use crate::status::{self, col};
use crate::toolwin::Ptr;

/// 창의 한 줄
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// 노트북 스피커 보정 (아래 줄 단추: `[` `]` 로 끔·약·강, Enter 는 차례로)
    Spk,
    Master,
    Ch(Ch),
    /// "세부 믹서…" (아래 줄 단추 — [`MixerWin::with_detail`] 일 때만)
    Detail,
    Save,
    Close,
}

/// 키 하나의 결과
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixEvent {
    None,
    /// 값이 바뀌었다
    Changed,
    /// "설정 저장"을 골랐다
    Save,
    /// 세부 믹서를 열어 달라
    Detail,
    Close,
}

/// 음량 한 칸 (9.0.23 믹서 키 ±5)
const STEP: u8 = 5;
/// 좌우 팬 한 칸 (9.0.23 믹서 키 `[` `]` ±10)
const PAN_STEP: i8 = 10;

/// 9.0.23 `meter_db`: 최대 진폭(0~65535) → dB 눈금 0~1000 (64 이하 = 0, 16384 이상 = 1000, 사이는 log2 근사)
pub fn meter_db(v: u32) -> i32 {
    if v <= 64 {
        return 0;
    }
    if v >= 16384 {
        return 1000;
    }
    let e = v.ilog2() as i32; // 정수 부분
    let f = ((v << (16 - e)) & 0xFFFF) as i64; // 소수 부분 (0~65535): 1 + f 의 log2 ≈ f·(1 + 0.34·(1 − f))
    let fr = ((f * (65536 + (65536 - f) * 22282 / 65536) / 65536) >> 8) as i32; // 0~255
    let l = e * 256 + fr - 6 * 256; // log2(v) − log2(64), 0 ~ 8·256
    l * 1000 / (8 * 256)
}

pub struct MixerWin {
    rows: [Row; Ch::N + 5],
    n: usize,
    pub sel: usize,
    /// 계기 0~1000 (채널 [`Ch::ALL`] 차례, 마지막 = 마스터) — 오르면 즉시, 내릴 때 ×7/8 (9.0.23 `mix_meter_frame`)
    meter: [i32; Ch::N + 1],
    /// 마지막으로 그린 띠 자리 (마우스 맞춤용)
    geo: Geo,
    /// 마지막으로 그린 "세부 믹서…" 단추 자리 (x, y, 폭, 높이)
    detail_at: (u32, u32, u32, u32),
    /// 막대를 누른 채 끌고 있는 띠 (줄 번호)
    drag: Option<usize>,
}

/// 띠 자리: 띠 `k` 의 가로 `(x, 폭)`, 띠 세로 `y`·`h`, 페이더 막대 세로 `ty`·`bh` (9.0.23 `hit_add(hc_mix, c, ty, bar_h, 0, cx, Y, cw, H)`)
#[derive(Clone, Copy)]
struct Geo {
    cells: [(u32, u32); Ch::N + 1],
    n: usize,
    y: u32,
    h: u32,
    ty: u32,
    bh: u32,
}

impl MixerWin {
    /// `present(c)` = 이 기계에 그 음원이 있는가
    pub fn new(present: impl Fn(Ch) -> bool) -> Self {
        let mut rows = [Row::Close; Ch::N + 5];
        let mut n = 0;
        for c in Ch::ALL {
            if present(c) {
                rows[n] = Row::Ch(c);
                n += 1;
            }
        }
        let master = n;
        rows[n] = Row::Master;
        rows[n + 1] = Row::Spk;
        rows[n + 2] = Row::Save;
        rows[n + 3] = Row::Close;
        Self {
            rows,
            n: n + 4,
            sel: master,
            meter: [0; Ch::N + 1],
            geo: Geo {
                cells: [(0, 0); Ch::N + 1],
                n: 0,
                y: 0,
                h: 0,
                ty: 0,
                bh: 0,
            },
            drag: None,
            detail_at: (0, 0, 0, 0),
        }
    }

    /// 아래 줄에 "세부 믹서…" 단추를 더한다 (마스터 → 스피커 → 세부 믹서 → 저장 → 닫기)
    pub fn with_detail(mut self) -> Self {
        let at = self.n - 2;
        self.rows.copy_within(at..self.n, at + 1);
        self.rows[at] = Row::Detail;
        self.n += 1;
        self
    }

    /// 계기에 한 프레임 값을 넣는다: `lvl` = 기계의 채널별 최대 진폭, `master_peak` = 합 소리의 최대 진폭 × 마스터 음량 / 100.
    /// 믹서 창이 열려 있어도 기계가 계속 돌므로(§8-25) 프레임마다 한 번 넣는다.
    pub fn feed(&mut self, lvl: &[u16; Ch::N], master_peak: u32) {
        for c in 0..=Ch::N {
            let v = if c == Ch::N {
                master_peak.min(65535)
            } else {
                u32::from(lvl[c])
            };
            let t = meter_db(v);
            self.meter[c] = if t > self.meter[c] {
                t
            } else {
                self.meter[c] * 7 / 8
            };
        }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows[..self.n]
    }

    pub fn key(&mut self, k: Key, mx: &mut Mixer) -> MixEvent {
        let row = self.rows[self.sel];
        let (vol, mute) = match row {
            Row::Master => (Some(&mut mx.master), Some(&mut mx.master_mute)),
            Row::Ch(c) => (
                Some(&mut mx.vol[c as usize]),
                Some(&mut mx.mute[c as usize]),
            ),
            _ => (None, None),
        };
        match k {
            // 9.0.23 `mix_step`: ←/→ 로 화면 차례대로 줄을 고름 (끝에서 돌아감)
            Key::Left => {
                self.sel = (self.sel + self.n - 1) % self.n;
                MixEvent::None
            }
            Key::Right => {
                self.sel = (self.sel + 1) % self.n;
                MixEvent::None
            }
            Key::Esc => MixEvent::Close,
            Key::Tab | Key::Num(_) | Key::PageUp | Key::PageDown | Key::Auto | Key::Insert | Key::Delete => {
                MixEvent::None
            }
            Key::Up | Key::Down => {
                let Some(v) = vol else { return MixEvent::None };
                let nv = if k == Key::Down {
                    v.saturating_sub(STEP)
                } else {
                    (*v + STEP).min(100)
                };
                // 9.0.23: ↑ 로 올리면 끔이 풀린다
                if k == Key::Up
                    && let Some(m) = mute
                {
                    *m = false;
                }
                *v = nv;
                MixEvent::Changed
            }
            // 9.0.23: Space 도 Enter 처럼 끄기/켜기 (저장·닫기 줄에서는 아무 일 없음)
            Key::Space => {
                let Some(m) = mute else { return MixEvent::None };
                *m = !*m;
                MixEvent::Changed
            }
            Key::PanLeft | Key::PanRight | Key::PanCenter => {
                // 좌우 팬 (9.0.23 `[` −10 · `]` +10 · `\` 가운데): 팬이 되는 채널 줄만
                if row == Row::Spk {
                    mx.spk = match k {
                        Key::PanLeft => mx.spk.saturating_sub(1),
                        Key::PanRight => (mx.spk + 1).min(2),
                        _ => 0,
                    };
                    return MixEvent::Changed;
                }
                let Row::Ch(c) = row else {
                    return MixEvent::None;
                };
                if !c.pan_ok() {
                    return MixEvent::None;
                }
                let p = &mut mx.pan[c as usize];
                *p = match k {
                    Key::PanLeft => (*p - PAN_STEP).max(-100),
                    Key::PanRight => (*p + PAN_STEP).min(100),
                    _ => 0,
                };
                MixEvent::Changed
            }
            Key::Enter => match row {
                Row::Spk => {
                    mx.spk = (mx.spk + 1) % 3;
                    MixEvent::Changed
                }
                Row::Save => MixEvent::Save,
                Row::Detail => MixEvent::Detail,
                Row::Close => MixEvent::Close,
                _ => {
                    if let Some(m) = mute {
                        *m = !*m;
                    }
                    MixEvent::Changed
                }
            },
        }
    }

    /// 마우스 (9.0.23 `hc_mix` + 공통): 가리키면 그 띠를 고름 · 막대를 누르면 그 자리 음량(끔 풀림)이고 누른 채 끌면 따라감 ·
    /// 막대 아래(좌우·켜기 단추 자리)를 누르면 끄기/켜기 · 휠 = ↑/↓ 키 · 오른쪽 단추 = Esc. 값이 바뀌면 `Changed`
    pub fn mouse(&mut self, p: &Ptr, mx: &mut Mixer) -> MixEvent {
        if p.press & 2 != 0 {
            return MixEvent::Close;
        }
        let d = self.detail_at;
        let (x, y) = (p.x.max(0) as u32, p.y.max(0) as u32);
        if p.press & 1 != 0 && x >= d.0 && x < d.0 + d.2 && y >= d.1 && y < d.1 + d.3 {
            return MixEvent::Detail;
        }
        let mut changed = false;
        if p.wheel != 0 {
            let k = if p.wheel > 0 { Key::Up } else { Key::Down };
            for _ in 0..p.wheel.unsigned_abs().min(15) {
                changed |= self.key(k, mx) == MixEvent::Changed;
            }
        }
        let g = self.geo;
        let (px, py) = (p.x.max(0) as u32, p.y.max(0) as u32);
        let hit = (0..g.n.min(self.n)).find(|&k| {
            let (cx, cw) = g.cells[k];
            px >= cx && px < cx + cw && py >= g.y && py < g.y + g.h
        });
        // 막대 위의 한 점 → 음량 0~100 (막대 밖은 끝으로 당김)
        let vol_at = |y: u32| {
            (((g.ty + g.bh).saturating_sub(y.clamp(g.ty, g.ty + g.bh.max(1) - 1))) * 100
                / g.bh.max(1)) as u8
        };
        if !p.held {
            self.drag = None;
        }
        if p.press & 1 != 0 {
            self.drag = None;
            if let Some(k) = hit {
                self.sel = k;
                if py >= g.ty && py < g.ty + g.bh {
                    self.drag = Some(k);
                    changed |= self.set_vol(k, Some(vol_at(py)), mx);
                } else if py >= g.ty + g.bh {
                    changed |= self.toggle_mute(k, mx);
                }
            }
        } else if let Some(k) = self.drag {
            if p.moved {
                changed |= self.set_vol(k, Some(vol_at(py)), mx);
            }
        } else if p.moved
            && let Some(k) = hit
        {
            self.sel = k;
        }
        if changed {
            MixEvent::Changed
        } else {
            MixEvent::None
        }
    }

    /// 줄 `k`(채널·마스터)의 음량을 정하고 끔을 푼다
    fn set_vol(&mut self, k: usize, v: Option<u8>, mx: &mut Mixer) -> bool {
        let (Some(v), Some(row)) = (v, self.rows().get(k).copied()) else {
            return false;
        };
        match row {
            Row::Master => (mx.master, mx.master_mute) = (v.min(100), false),
            Row::Ch(c) => (mx.vol[c as usize], mx.mute[c as usize]) = (v.min(100), false),
            _ => return false,
        }
        true
    }

    /// 줄 `k` 끄기/켜기
    fn toggle_mute(&mut self, k: usize, mx: &mut Mixer) -> bool {
        let Some(row) = self.rows().get(k).copied() else {
            return false;
        };
        match row {
            Row::Master => mx.master_mute = !mx.master_mute,
            Row::Ch(c) => mx.mute[c as usize] = !mx.mute[c as usize],
            _ => return false,
        }
        self.sel = k;
        true
    }

    /// 그린다(`status` = 저장 줄 오른쪽 글). 9.0.23 `draw_mixer`: 화면 가득한 카드 안에 채널마다 둥근 띠(아이콘·이름·값 알약·눈금 페이더·LED 계기·좌우·켜기 단추)를
    /// 콘솔처럼 늘어놓고, 무리(음원 | 키 클릭 | 마스터) 사이에 가는 선, 고른 띠 전체 이름은 아래 설명 줄. 그린 사각형 = 화면 전체.
    pub fn draw(
        &mut self,
        c: &mut Canvas<'_>,
        f: &Font,
        sc: u32,
        mx: &Mixer,
        status: &str,
    ) -> (u32, u32, u32, u32) {
        if crate::uifont::ready() {
            self.draw_new(c, mx, status);
            return crate::browse_ui::card_rect(c);
        }
        (0, 0, 0, 0)
    }
}

impl MixerWin {
    /// 새 모양 (시안 `Mixer`): 가운데 카드에 채널마다 띠(아이콘·이름·값·페이더+계기·좌우·켜기), 아래에 이름 줄과 저장·닫기 단추
    fn draw_new(&mut self, c: &mut Canvas<'_>, mx: &Mixer, status: &str) {
        use crate::browse_ui::{
            ACC, BADTXT, CHIP, CHIPLINE, DARK, FAINT, LINE, MUTED, ON_ACC, Scale, TEXT, boxed,
            frame, icon,
        };
        use crate::ui_mix::{self as um, FILL};
        use crate::uifont::{self, Face};
        let k = Scale::of(c.w, c.h);
        let p = |v: u32| k.p(v);
        let strips = self
            .rows()
            .iter()
            .take_while(|r| matches!(r, Row::Ch(_) | Row::Master))
            .count();
        let n = strips.max(1) as u32;
        let wu = (40 + n * 118 + (n - 1) * 12 + 2).clamp(680, 1040);
        let help = [tr(S::MixHelp), tr(S::ApplyNow)];
        let mut keys = [("", ""); 10];
        let mut notes = [""; 2];
        let (nk, _) = crate::ui::split_hints(&help, &mut keys, &mut notes);
        let f = frame(
            c,
            k,
            wu,
            2 + 65 + 18 + 328 + 12 + 38 + 16 + 42,
            tr(S::Mixer),
            "",
            "",
            &keys[..nk],
        );
        let (bx, bw) = (f.x + p(21), f.w.saturating_sub(p(42)));
        let gap = if n > 9 { 6 } else { 12 };
        let sw = um::strip_w(k, bw, n, gap).min(p(150));
        let x0 = bx + bw.saturating_sub(sw * n + p(gap) * (n - 1)) / 2;
        let (y0, sh) = (f.body_y + p(18), p(328));
        let ty = y0 + p(14 + 24 + 6 + 16 + 8 + 26 + 12);
        let bh = p(150);
        self.geo = Geo {
            cells: [(0, 0); Ch::N + 1],
            n: strips,
            y: y0,
            h: sh,
            ty,
            bh,
        };
        for i in 0..strips {
            let (name, short, vol, mute, pan, level, ch) = match self.rows[i] {
                Row::Ch(ch) => (
                    ch.name(),
                    status::ch_label(ch),
                    mx.vol[ch as usize],
                    mx.mute[ch as usize],
                    ch.pan_ok().then(|| mx.pan[ch as usize]),
                    self.meter[ch as usize],
                    Some(ch),
                ),
                _ => (
                    tr(S::MixMaster),
                    "MASTER",
                    mx.master,
                    mx.master_mute,
                    None,
                    self.meter[Ch::N],
                    None,
                ),
            };
            let sel = i == self.sel;
            let x = x0 + i as u32 * (sw + p(gap));
            self.geo.cells[i] = (x, sw);
            um::strip(c, k, x, y0, sw, sh, sel);
            let bg = if sel { um::STRIPSEL } else { DARK };
            let ic = if sel { ACC } else { TEXT };
            let (ix, iy, isz) = (x + sw.saturating_sub(p(24)) / 2, y0 + p(14), p(24));
            match ch {
                None => icon(c, ix, iy, isz, &ICON_MASTER, ic),
                Some(Ch::Psg) => icon(c, ix, iy, isz, &ICON_PSG, ic),
                Some(Ch::Midi) => icon(c, ix, iy, isz, &ICON_MIDI, ic),
                Some(Ch::Key) => icon(c, ix, iy, isz, &ICON_KBD, ic),
                Some(ch) => status::draw_icon(c, ix, iy, isz, status::ch_icon(ch), ic, ic, bg),
            }
            let lim = sw.saturating_sub(p(8));
            let nm = if uifont::width(Face::Semi, name, p(12)) > lim {
                short
            } else {
                name
            };
            um::center(
                c,
                Face::Semi,
                x + p(4),
                y0 + p(44),
                lim,
                p(16),
                nm,
                p(12),
                if sel { TEXT } else { MUTED },
            );
            let pw = p(66).min(sw.saturating_sub(p(6)));
            let (px, py) = (x + (sw - pw) / 2, y0 + p(68));
            boxed(
                c,
                px,
                py,
                pw,
                p(26),
                p(13),
                k.line(),
                if mute {
                    um::BAD
                } else if sel {
                    ACC
                } else {
                    LINE
                },
                DARK,
            );
            let mut tx = crate::toolwin::Txt::<8>::new();
            let _ = core::fmt::Write::write_fmt(&mut tx, format_args!("{vol}"));
            um::center(
                c,
                Face::Mono,
                px,
                py,
                pw,
                p(26),
                if mute { "MUTE" } else { tx.as_str() },
                p(12),
                if mute { BADTXT } else { TEXT },
            );
            let mid = x + sw / 2;
            um::fader(
                c,
                k,
                mid,
                ty,
                bh,
                vol,
                mute,
                if sel { ACC } else { FILL },
                TEXT,
            );
            um::meter(
                c,
                k,
                mid + p(21),
                ty,
                bh,
                if mute { 0 } else { level.max(0) as u32 },
            );
            if let (true, Some(v)) = (mx.stereo, pan) {
                let mut b = [0u8; 8];
                let len = pan_text(v, &mut b);
                um::center(
                    c,
                    Face::Regular,
                    x,
                    ty + bh + p(6),
                    sw,
                    p(14),
                    core::str::from_utf8(&b[..len]).unwrap_or("C"),
                    p(11),
                    if v != 0 { um::VALUE } else { FAINT },
                );
            }
            let ow = p(80).min(sw.saturating_sub(p(10)));
            um::onoff(
                c,
                k,
                x + (sw - ow) / 2,
                ty + bh + p(30),
                ow,
                mute,
                false,
                bg,
            );
        }
        // 아래 줄: 고른 띠의 전체 이름(단추 줄에서는 상태 글) + 설정 저장·닫기
        let ry = y0 + sh + p(12);
        let full = match self.rows().get(self.sel) {
            Some(Row::Master) => tr(S::MixMaster),
            Some(Row::Ch(ch)) => ch.name(),
            _ => status,
        };
        let mut right = f.x + f.w - p(21);
        for (r, label) in [(Row::Close, tr(S::Close)), (Row::Save, tr(S::SaveSettings)), (Row::Detail, detail_label()), (Row::Spk, spk_label(mx.spk))] {
            if r == Row::Detail && !self.rows().contains(&r) {
                continue;
            }
            let on = self.rows().get(self.sel) == Some(&r);
            let w = uifont::width(Face::Bold, label, p(14)) + p(34);
            right = right.saturating_sub(w);
            if r == Row::Detail {
                self.detail_at = (right, ry, w, p(38));
            }
            boxed(
                c,
                right,
                ry,
                w,
                p(38),
                p(10),
                k.line(),
                if on { ACC } else { CHIPLINE },
                if on { ACC } else { CHIP },
            );
            um::center(
                c,
                if on { Face::Bold } else { Face::Regular },
                right,
                ry,
                w,
                p(38),
                label,
                p(14),
                if on { ON_ACC } else { TEXT },
            );
            right = right.saturating_sub(p(10));
        }
        let lx = f.x + p(21);
        uifont::draw(
            c,
            Face::Regular,
            lx,
            ry,
            p(38),
            full,
            p(12),
            MUTED,
            right.saturating_sub(lx),
        );
    }
}

fn detail_label() -> &'static str {
    "세부 믹서…"
}

fn spk_label(v: u8) -> &'static str {
    tr(match v {
        1 => S::SpkLow,
        2 => S::SpkHigh,
        _ => S::SpkOff,
    })
}

/// 시안의 선 그림 (24 칸)
const ICON_PSG: [[i32; 4]; 6] = [
    [3, 12, 5, 12],
    [5, 12, 7, 6],
    [7, 6, 10, 18],
    [10, 18, 13, 9],
    [13, 9, 15, 12],
    [15, 12, 21, 12],
];
const ICON_MIDI: [[i32; 4]; 6] = [
    [4, 18, 4, 8],
    [8, 18, 8, 6],
    [12, 18, 12, 8],
    [16, 18, 16, 6],
    [20, 18, 20, 8],
    [3, 18, 21, 18],
];
const ICON_KBD: [[i32; 4]; 8] = [
    [3, 7, 21, 7],
    [21, 7, 21, 17],
    [21, 17, 3, 17],
    [3, 17, 3, 7],
    [7, 11, 9, 11],
    [11, 11, 13, 11],
    [15, 11, 17, 11],
    [8, 14, 16, 14],
];
const ICON_MASTER: [[i32; 4]; 6] = [
    [6, 4, 6, 20],
    [12, 4, 12, 20],
    [18, 4, 18, 20],
    [4, 9, 8, 9],
    [10, 14, 14, 14],
    [16, 8, 20, 8],
];

/// `C` / `L30` / `R100`
fn pan_text(p: i8, out: &mut [u8; 8]) -> usize {
    if p == 0 {
        out[0] = b'C';
        return 1;
    }
    out[0] = if p < 0 { b'L' } else { b'R' };
    let a = p.unsigned_abs();
    let d = [b'0' + a / 100, b'0' + a / 10 % 10, b'0' + a % 10];
    let at = if a >= 100 {
        0
    } else if a >= 10 {
        1
    } else {
        2
    };
    let len = 3 - at;
    out[1..=len].copy_from_slice(&d[at..]);
    len + 1
}

