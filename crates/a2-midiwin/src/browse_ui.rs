// made in Kim.T.W. 수정일 : 2026-12-27
//! 창 틀 도우미(X86MSX `browse_ui`)
use crate::overlay::Canvas;
use crate::browse::{count_text, scroll};
use crate::toolwin::Txt;
use crate::lang::{self, S, tr};
use crate::browse::{self, Cell, Geo, Kind, View};
use crate::status;
use crate::uifont::{self, Face};

pub(crate) const CARD: [u8; 3] = [0x1f, 0x26, 0x50];

pub(crate) const HEADBG: [u8; 3] = [0x2a, 0x32, 0x62];

pub(crate) const LINE: [u8; 3] = [0x3d, 0x47, 0x80];

pub(crate) const DARK: [u8; 3] = [0x17, 0x1c, 0x3f];

pub(crate) const TEXT: [u8; 3] = [0xf4, 0xf6, 0xff];

pub(crate) const MUTED: [u8; 3] = [0xaa, 0xb3, 0xe0];

pub(crate) const FAINT: [u8; 3] = [0x87, 0x91, 0xc4];

pub(crate) const ACC: [u8; 3] = [0x4f, 0xe3, 0x74];

pub(crate) const ON_ACC: [u8; 3] = [0x03, 0x1a, 0x0a];

pub(crate) const SEL: [u8; 3] = [0x36, 0x40, 0x7a];

pub(crate) const CHIP: [u8; 3] = [0x31, 0x3a, 0x72];

pub(crate) const CHIPLINE: [u8; 3] = [0x4a, 0x55, 0x96];

pub(crate) const THUMB: [u8; 3] = [0x68, 0x72, 0xb0];

pub(crate) const SHADOW: [u8; 3] = [0x11, 0x12, 0x2c];

pub(crate) const OK: [u8; 3] = [0x46, 0xe3, 0x9a];

pub(crate) const BLUE: [u8; 3] = [0x3f, 0xc9, 0x66];

pub(crate) const BADTXT: [u8; 3] = [0xff, 0x8a, 0x8f];

pub(crate) const STRIPES: [[u8; 3]; 4] = [
    [0xff, 0x5a, 0x5f],
    [0xff, 0xd2, 0x3f],
    [0x46, 0xe3, 0x9a],
    [0x4b, 0x8b, 0xff],
];

/// 1280×800 기준 점을 화면 점으로
#[derive(Clone, Copy)]
pub(crate) struct Scale {
    num: u32,
    den: u32,
}

impl Scale {
    /// 높이 800 이 화면 높이가 되게. 폭이 좁으면(창 1040 + 여백) 폭에 맞춘다
    pub(crate) fn of(w: u32, h: u32) -> Self {
        if u64::from(w) * 800 < u64::from(h) * 1080 {
            Self { num: w, den: 1080 }
        } else {
            Self { num: h, den: 800 }
        }
    }

    /// `uw`×`uh` 점 설계가 화면에 들어가는 배율 (세부 믹서: 1280×800)
    pub(crate) fn fit(w: u32, h: u32, uw: u32, uh: u32) -> Self {
        if u64::from(w) * u64::from(uh) < u64::from(h) * u64::from(uw) {
            Self { num: w, den: uw }
        } else {
            Self { num: h, den: uh }
        }
    }

    pub(crate) fn p(self, v: u32) -> u32 {
        (v * self.num + self.den / 2) / self.den
    }

    /// 선 두께 (1 점 이상)
    pub(crate) fn line(self) -> u32 {
        self.p(1).max(1)
    }
}

pub(crate) fn rect(c: &mut Canvas<'_>, x: u32, y: u32, w: u32, h: u32, color: [u8; 3]) {
    c.fill_rect(x, y, w, h, status::rgb(color));
}

/// 카드 `w`×`h` 의 왼쪽 위 — 창 틀을 그리는 곳([`frame`]·[`draw_machines`])이 모두 여기서 정한다. 보통은 화면 가운데, 팝업 방식이면 정한 자리
/// (오른쪽·아래가 넘으면 화면 안쪽으로 보정). 그림자(오른쪽 4·아래 12 점)까지 화면 안에 들어오게 하고, 그 사각형을 [`card_rect`] 용으로 적어 둔다
fn card_at(c: &Canvas<'_>, k: Scale, w: u32, h: u32) -> (u32, u32) {
    (c.w.saturating_sub(w) / 2, c.h.saturating_sub(h) / 2)
}

/// 테두리 있는 둥근 상자
#[allow(clippy::too_many_arguments)]
pub(crate) fn boxed(
    c: &mut Canvas<'_>,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    r: u32,
    t: u32,
    line: [u8; 3],
    fill: [u8; 3],
) {
    status::rrect(c, x, y, w, h, r, line);
    status::rrect(
        c,
        x + t,
        y + t,
        w.saturating_sub(2 * t),
        h.saturating_sub(2 * t),
        r.saturating_sub(t),
        fill,
    );
}

/// 글을 낱말 단위로 `max` 폭에 나눠 그린다 (넘치는 낱말이 하나면 그대로 잘림). 돌려줌 = 줄 수
#[allow(clippy::too_many_arguments)]
pub(crate) fn wrapped(
    c: Option<&mut Canvas<'_>>,
    x: u32,
    y: u32,
    lh: u32,
    s: &str,
    px: u32,
    max: u32,
    color: [u8; 3],
) -> u32 {
    let mut c = c;
    let (mut start, mut n) = (0, 0);
    while start < s.len() {
        let mut end = s.len();
        while uifont::width(Face::Regular, &s[start..end], px) > max {
            match s[start..end].rfind(' ') {
                Some(i) if i > 0 => end = start + i,
                _ => break,
            }
        }
        if let Some(cv) = c.as_deref_mut() {
            uifont::draw(
                cv,
                Face::Regular,
                x,
                y + n * lh,
                lh,
                &s[start..end],
                px,
                color,
                max,
            );
        }
        n += 1;
        start = end;
        while s[start..].starts_with(' ') {
            start += 1;
        }
    }
    n
}

/// 창 틀의 자리 (화면 점)
pub(crate) struct Frame {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) w: u32,
    /// 머리 아래 선 다음 줄
    pub(crate) body_y: u32,
    /// 키 줄 위 선
    pub(crate) cmd_y: u32,
    /// 머리 높이 (위 가장자리부터 아래 선 위까지)
    pub(crate) head: u32,
    /// 제목 글의 오른쪽 끝 (그 뒤에 알약 같은 것을 붙일 때)
    pub(crate) title_end: u32,
    /// 키 칩이 눌리는 자리 `(x, y, w, h)` — `hints` 와 같은 차례, 안 그린 칩(Enter 등)은 0
    pub(crate) chips: [(u32, u32, u32, u32); 12],
}

/// 키 칩을 한 줄씩 깔아 본다. `put(색인, x 어긋남, 줄, 키 칸 너비, 칩 전체 너비)` 를 칩마다 부르고 줄 수를 돌려줌.
/// `wrap` 이 거짓이면 한 줄에 안 들어가는 칩부터는 버림.
fn chip_flow(
    k: Scale,
    lw: u32,
    hints: &[(&str, &str)],
    wrap: bool,
    mut put: impl FnMut(usize, u32, u32, u32, u32),
) -> u32 {
    let p = |v: u32| k.p(v);
    let (mut kx, mut row) = (0u32, 0u32);
    let keep_enter = false;
    for (i, (key, desc)) in hints.iter().enumerate() {
        if obvious_key(key) && !(keep_enter && *key == "Enter") {
            continue;
        }
        let kw = uifont::width(Face::Mono, key, p(11)) + p(16);
        let all = kw
            + if desc.is_empty() {
                0
            } else {
                p(6) + uifont::width(Face::Regular, desc, p(12))
            };
        if kx > 0 && kx + all > lw {
            if !wrap {
                break;
            }
            kx = 0;
            row += 1;
        }
        put(i, kx, row, kw, all);
        kx += all + p(18);
    }
    row + 1
}

/// 창 폭 `w`(점)에서 키 칩이 차지하는 줄 수 (미디어 창처럼 줄을 바꿀 때)
pub(crate) fn foot_rows(k: Scale, w: u32, hints: &[(&str, &str)]) -> u32 {
    chip_flow(
        k,
        w.saturating_sub(k.p(48)),
        hints,
        true,
        |_, _, _, _, _| {},
    )
}

/// 본문 높이 `body` · 키 줄 수 `rows` 일 때 창 높이 (점)
pub(crate) fn frame_h(k: Scale, body: u32, rows: u32) -> u32 {
    k.p(52) + k.line() + body + k.p(14) + rows * k.p(28) + k.line()
}

/// 시안의 창 틀: 카드, 머리(네 색 줄 + 제목 + 부제 + 오른쪽 칩), 아래 키 줄. `wu`×`hu` = 1280×800 기준 크기.
/// MSX 화면 위에 뜨는 팝업 (바탕을 칠하지 않고 창 자리를 [`crate::damage::note_win`] 에 적음)
#[allow(clippy::too_many_arguments)]
pub(crate) fn frame(
    c: &mut Canvas<'_>,
    k: Scale,
    wu: u32,
    hu: u32,
    title: &str,
    sub: &str,
    chip: &str,
    hints: &[(&str, &str)],
) -> Frame {
    let (w, h) = (k.p(wu).min(c.w), k.p(hu).min(c.h));
    frame_px(c, k, (w, h), None, title, sub, chip, hints, false)
}

/// [`frame`] 의 점 단위 판. `at` 이 `Some` 이면 그 자리에 놓고(미디어 창: 자기가 그림 자리를 돌려줌) 팝업 자리 계산·damage 기록은 안 함.
/// `wrap` 이면 키 칩이 한 줄에 안 들어갈 때 다음 줄로 (높이는 [`frame_h`] 로 미리 계산).
#[allow(clippy::too_many_arguments)]
pub(crate) fn frame_px(
    c: &mut Canvas<'_>,
    k: Scale,
    (w, h): (u32, u32),
    at: Option<(u32, u32)>,
    title: &str,
    sub: &str,
    chip: &str,
    hints: &[(&str, &str)],
    wrap: bool,
) -> Frame {
    let p = |v: u32| k.p(v);
    let t = k.line();
    let (cw, chh) = (c.w, c.h);
    let (x, y, shadow) = match at {
        Some((x, y)) => (x, y, p(6)),
        None => {
            let (x, y) = card_at(c, k, w, h);
            crate::damage::note_win(x, y, (w + p(4)).min(cw - x), (h + p(12)).min(chh - y));
            (x, y, p(4))
        }
    };
    status::rrect(c, x + shadow, y + p(12), w, h, p(14), SHADOW);
    boxed(c, x, y, w, h, p(14), t, LINE, CARD);
    // 머리 (디스크 창 모양): 띠 없이 네 색 줄 + 제목, 아래에 줄. 부제는 제목 옆, 칩은 오른쪽 끝
    let hh = p(52);
    let lx = x + p(24);
    let lw = w.saturating_sub(p(48));
    for (i, col) in STRIPES.iter().enumerate() {
        status::rrect(
            c,
            lx + p(6 * i as u32),
            y + (hh - p(28)) / 2,
            p(4),
            p(28),
            p(2),
            *col,
        );
    }
    let pw = if chip.is_empty() {
        0
    } else {
        uifont::width(Face::Regular, chip, p(12)) + p(26)
    };
    let tx = lx + p(34);
    let tmax = lw.saturating_sub(p(34) + pw + p(12));
    let tw = uifont::draw(c, Face::Bold, tx, y, hh, title, p(17), TEXT, tmax);
    if !sub.is_empty() {
        uifont::draw(
            c,
            Face::Regular,
            tx + tw + p(14),
            y,
            hh,
            sub,
            p(12),
            MUTED,
            tmax.saturating_sub(tw + p(14)),
        );
    }
    rect(c, lx, y + hh, lw, t, LINE);
    if pw > 0 {
        let (chx, chy, chip_h) = (lx + lw - pw, y + (hh - p(24)) / 2, p(24));
        boxed(c, chx, chy, pw, chip_h, chip_h / 2, t, LINE, DARK);
        uifont::draw(
            c,
            Face::Regular,
            chx + p(13),
            chy,
            chip_h,
            chip,
            p(12),
            MUTED,
            pw,
        );
    }
    // 아래 키 줄: 카드 위에 줄 하나와 칩 (미디어 창과 같은 모양)
    let rows = if wrap { foot_rows(k, w, hints) } else { 1 };
    let cmd_h = p(14) + rows * p(28);
    let cmd_y = y + h - t - cmd_h;
    rect(c, lx, cmd_y, lw, t, LINE);
    let (kh, bh) = (p(28), p(20));
    let mut chips = [(0, 0, 0, 0); 12];
    chip_flow(k, lw, hints, wrap, |i, off, row, kw, all| {
        let (kx, ky) = (lx + off, cmd_y + p(7) + row * kh);
        status::rrect(c, kx, ky + (kh - bh) / 2, kw, bh, p(6), HEADBG);
        uifont::draw(
            c,
            Face::Mono,
            kx + p(8),
            ky + (kh - bh) / 2,
            bh,
            hints[i].0,
            p(11),
            MUTED,
            kw,
        );
        let dx = kx + kw + p(6);
        uifont::draw(
            c,
            Face::Regular,
            dx,
            ky,
            kh,
            hints[i].1,
            p(12),
            MUTED,
            (lx + lw).saturating_sub(dx),
        );
        if i < chips.len() {
            chips[i] = (kx, ky, all, kh);
        }
    });
    Frame {
        x,
        y,
        w,
        body_y: y + hh + t,
        cmd_y,
        head: hh,
        title_end: tx + tw,
        chips,
    }
}

/// 한국어만 싣는다
pub fn pick(ko: &'static str, _: &'static str, _: &'static str) -> &'static str {
    ko
}

/// 창을 띄울 자리 (화면 전체)
pub fn card_rect(c: &Canvas<'_>) -> (u32, u32, u32, u32) {
    (0, 0, c.w, c.h)
}

/// 가운데 창
pub fn mid_win(cw: u32, ch: u32) -> (u32, u32, u32, u32) {
    let (w, h) = (cw * 3 / 4, ch * 3 / 4);
    ((cw - w) / 2, (ch - h) / 2, w, h)
}

/// 누구나 아는 키는 안내에 적지 않는다
pub(crate) fn obvious_key(k: &str) -> bool {
    matches!(k, "Enter" | "Backspace" | "←/→" | "←→" | "Left/Right" | "←→↑↓" | "↑↓←→" | "Arrows")
}


/// 세로 스크롤 막대
#[allow(clippy::too_many_arguments)]
pub(crate) fn bar(
    c: &mut Canvas<'_>,
    k: Scale,
    x: u32,
    y: u32,
    h: u32,
    top: usize,
    vis: usize,
    total: usize,
) {
    if total <= vis {
        return;
    }
    let p = |v: u32| k.p(v);
    status::rrect(c, x, y, p(6), h, p(3), CHIP);
    let th = ((u64::from(h) * vis as u64 / total as u64) as u32)
        .max(p(24))
        .min(h);
    let ty = (u64::from(h - th) * top as u64 / (total - vis) as u64) as u32;
    status::rrect(c, x, y + ty, p(6), th, p(3), THUMB);
}

pub(crate) const WARNTXT: [u8; 3] = [0xff, 0xd0, 0x7a];

/// 선 그림 아이콘 (시안의 24×24 길, 선 두께 1.8): 점에서 선분까지 거리로 부드럽게
pub(crate) fn icon(
    c: &mut Canvas<'_>,
    x: u32,
    y: u32,
    size: u32,
    segs: &[[i32; 4]],
    color: [u8; 3],
) {
    let rgb = status::rgb(color);
    let key = || {
        segs.iter()
            .fold(crate::damage::key(&[6, x, y, size, rgb]), |h, s| {
                crate::damage::key(&[h, s[0] as u32, s[1] as u32, s[2] as u32, s[3] as u32])
            })
    };
    if !crate::damage::op(
        c,
        i64::from(x),
        i64::from(y),
        i64::from(size),
        i64::from(size),
        key,
    ) {
        return;
    }
    let size_i = i64::from(size.max(1));
    // 24 칸 → size 점. 계산은 1/256 점
    let to = |v: i32| i64::from(v) * size_i * 256 / 24;
    let half = 18 * size_i * 256 / (24 * 20); // 1.8 / 2 칸
    for py in 0..size {
        for px in 0..size {
            let (cx, cy) = (i64::from(px) * 256 + 128, i64::from(py) * 256 + 128);
            let mut best = i64::MAX;
            for s in segs {
                let (ax, ay, bx, by) = (to(s[0]), to(s[1]), to(s[2]), to(s[3]));
                let (dx, dy) = (bx - ax, by - ay);
                let len2 = dx * dx + dy * dy;
                let t = if len2 == 0 {
                    0
                } else {
                    (((cx - ax) * dx + (cy - ay) * dy) * 256 / len2).clamp(0, 256)
                };
                let (ex, ey) = (cx - ax - dx * t / 256, cy - ay - dy * t / 256);
                best = best.min(ex * ex + ey * ey);
            }
            let dist = (best as u64).isqrt() as i64;
            let a = (half + 128 - dist).clamp(0, 256);
            if a > 0 {
                c.blend(x + px, y + py, (a * 255 / 256) as u32, rgb);
            }
        }
    }
}

/// 아래 키 줄: 지금 창의 명령 줄 글을 (키, 설명)으로
pub(crate) fn keys<'a>(s: &'a str, out: &mut [(&'a str, &'a str); 12]) -> usize {
    let mut n = 0;
    for part in s
        .split("  ")
        .flat_map(|p| p.split(", "))
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        if n == out.len() {
            break;
        }
        // "[ ] 값" 처럼 키 자체에 빈칸이 있는 것 (조정 키 [ ])
        out[n] = match part.strip_prefix("[ ] ") {
            Some(d) => (&part[..3], d.trim()),
            None => part.split_once(' ').map_or((part, ""), |(k, d)| (k, d.trim())),
        };
        n += 1;
    }
    n
}

/// 누구나 아는 키를 빼고 앞으로 당긴 뒤 남은 수
pub(crate) fn drop_obvious(hs: &mut [(&str, &str); 12], n: usize) -> usize {
    let mut m = 0;
    for i in 0..n {
        if !obvious_key(hs[i].0) {
            hs[m] = hs[i];
            m += 1;
        }
    }
    m
}

pub(crate) const FOLDER: [u8; 3] = [0xff, 0xd2, 0x3f];

pub(crate) const FILE: [u8; 3] = [0x6e, 0xa0, 0xff];

/// 가상 하드 폴더(X86MSX.VHD 가 든 폴더) 표시 색 — 가상 하드 탐색기에서 그냥 폴더(노랑)와 구분
pub(crate) const VHD_FOLDER: [u8; 3] = [0xb0, 0x7c, 0xff];

/// 가상 하드 탐색기 목록에서 가상 하드 폴더 줄의 `Cell::kind` 표식
pub const VHD_MARK: &str = "VHD";

/// MIDI 파일 고르기에서 Space 로 표시한 줄의 `Cell::kind` 표식 (초록 네모·초록 이름)
pub const MID_MARK: &str = "MARK";

pub(crate) const ICON_FOLDER: [[i32; 4]; 6] = [
    [3, 7, 9, 7],
    [9, 7, 11, 9],
    [11, 9, 21, 9],
    [21, 9, 21, 19],
    [21, 19, 3, 19],
    [3, 19, 3, 7],
];

fn size_text(out: &mut Txt<24>, size: u64) {
    let _ = if size < 1024 {
        core::fmt::Write::write_fmt(out, format_args!("{size} B"))
    } else {
        core::fmt::Write::write_fmt(out, format_args!("{} KB", size.div_ceil(1024)))
    };
}

/// 비껴서 겹칠 때 선택창이 밀리는 만큼 (가로, 세로)
pub(crate) const CASCADE: (u32, u32) = (20, 30);

/// 선택창 자리 `(x, y, 폭, 높이)`
/// 고르기 창의 목록 부분 자리와 오른쪽 정보 칸의 폭 (칸이 꺼졌거나 화면이 좁으면 0)
fn pick_place(c: &Canvas<'_>, k: Scale, v: &View<'_>) -> ((u32, u32, u32, u32), u32) {
    let want = v.side == Some(true) && matches!(v.kind, Kind::Rom(_) | Kind::Disk(_) | Kind::Tape);
    let sw = if want && c.w >= k.p(800) + k.p(SIDE_W) + k.p(16) {
        k.p(SIDE_W)
    } else {
        0
    };
    (win_place_wh(c.w, c.h, k, v.cascade, v.kind, sw), sw)
}

/// 정보 칸의 폭 (1280×800 기준 점)
const SIDE_W: u32 = 450;

/// `side` = 오른쪽에 붙는 칸의 폭 — 둘을 합쳐 가운데. 돌려주는 폭은 목록 부분
fn win_place_wh(cw: u32, ch: u32, k: Scale, cascade: bool, kind: Kind, side: u32) -> (u32, u32, u32, u32) {
    let p = |v: u32| k.p(v);
    let (w, h) = (p(800).min(cw), p(520).min(ch));
    let (mut x, mut y) = ((cw - w - side) / 2, (ch - h) / 2);
    // MIDI 파일 고르기: 왼쪽에 연주 목록 칸을 두고 오른쪽으로 (뒤의 전면창과 상관없이 가운데)
    if kind == Kind::Mid {
        return (crate::midilist::place_x(cw, k, w).1, y, w, h);
    }
    // 뒤에 창(슬롯 창)을 두고 뜰 때는 오른쪽 아래로 비껴서
    if cascade {
        x = (x + p(CASCADE.0)).min(cw - w - side);
        y = (y + p(CASCADE.1)).min(ch - h);
    }
    (x, y, w, h)
}

/// 목록 줄의 칸 경계 — 모든 줄이 같다: [이름 … 남는 폭 모두] [ROMtype: 오른쪽 맞춤, 크기 칸에 붙임] [크기: 오른쪽 맞춤].
/// ROMtype 칸보다 긴 글(드문 특수 종류)은 칸 안에서 잘린다
struct ListCols {
    bx: u32,
    bw: u32,
    colr: u32,
    size_w: u32,
    map_w: u32,
    map_right: u32,
    map_x: u32,
    show_map: bool,
    vhd: bool,
    /// MIDI 파일 고르기: 크기 앞에 곡 종류 이름표 칸 ([`crate::miditype`], `Cell::sys` 에 글)
    mid: bool,
    /// 가상 하드 창: 용량 이름표의 오른쪽 끝
    cap_right: u32,
    /// msxsort 이름표를 떼고 제목만 보임 (정보 칸이 켜져 있을 때)
    clean: bool,
}

/// 가상 하드 창: 왼쪽 목록이 차지하는 폭 (%), 줄 높이, 정보판 최소 높이 (1280×800 기준 점)
const VHD_LIST_PCT: u32 = 52;

const VHD_ROW_H: u32 = 46;

const VHD_PANEL_H: u32 = 292;

const VHD_TEXT: [u8; 3] = [0xc9, 0xa2, 0xff];

/// 하드 케이스 색: 고른 줄(호박색), 보통 줄(보라 테두리), 정보판 큰 그림
pub(crate) const TONE_SEL: crate::hddraw::Tone = crate::hddraw::Tone {
    line: [0x7a, 0x3a, 0x00],
    fill: ACC,
    plat: [0x4a, 0x30, 0x00],
    ring: [0x2a, 0x1a, 0x00],
    mark: [0x2a, 0x1a, 0x00],
    hub: [0x2a, 0x1a, 0x00],
};

pub(crate) const TONE_HARD: crate::hddraw::Tone = crate::hddraw::Tone {
    line: [0x7a, 0x3f, 0xd0],
    fill: [0x26, 0x2b, 0x5c],
    plat: [0x2b, 0x2f, 0x66],
    ring: VHD_FOLDER,
    mark: VHD_FOLDER,
    hub: ACC,
};

pub(crate) const TONE_ART: crate::hddraw::Tone = crate::hddraw::Tone {
    line: [0x7a, 0x3f, 0xd0],
    fill: [0x1a, 0x1f, 0x45],
    plat: [0x2b, 0x2f, 0x66],
    ring: VHD_FOLDER,
    mark: [0xc3, 0xc9, 0xee],
    hub: ACC,
};

pub(crate) const TONE_EMPTY: crate::hddraw::Tone = crate::hddraw::Tone {
    line: [0x5a, 0x62, 0x96],
    fill: [0x1a, 0x1f, 0x45],
    plat: [0x1a, 0x1f, 0x45],
    ring: [0x5a, 0x62, 0x96],
    mark: [0x5a, 0x62, 0x96],
    hub: [0x5a, 0x62, 0x96],
};

/// 정보판 바탕
const PANEL: [u8; 3] = [0x26, 0x2b, 0x5c];

impl ListCols {
    fn of(k: Scale, x: u32, w: u32, kind: Kind) -> Self {
        let p = |v: u32| k.p(v);
        let show_map = !matches!(kind, Kind::Vhd(_) | Kind::Hard(_) | Kind::Mid);
        let vhd = matches!(kind, Kind::Vhd(_));
        // 가상 하드 창: 왼쪽은 케이스 줄 목록 (창 폭의 절반 남짓, 오른쪽 끝에 스크롤 막대 자리), 오른쪽은 정보판
        let (bx, bw) = if vhd {
            (
                x + p(24),
                (w.saturating_sub(p(48)) * VHD_LIST_PCT / 100).saturating_sub(p(14)),
            )
        } else {
            (x + p(12), w.saturating_sub(p(24)))
        };
        let colr = if vhd {
            bx + bw
        } else {
            (x + w).saturating_sub(p(36))
        };
        let size_w = uifont::width(Face::Mono, "00000 KB", p(12));
        let map_w = uifont::width(Face::Semi, "ASCII16 SRAM", p(12)) + p(4);
        let map_right = colr.saturating_sub(if vhd { 0 } else { size_w + p(10) });
        // 용량 이름표의 오른쪽 끝 (케이스 줄 안, LED 앞)
        let cap_right = colr.saturating_sub(p(26));
        Self {
            bx,
            bw,
            colr,
            size_w,
            map_w,
            map_right,
            map_x: map_right.saturating_sub(map_w),
            show_map,
            vhd,
            mid: kind == Kind::Mid,
            cap_right,
            clean: false,
        }
    }

    /// 가상 하드 창 줄 하나: 하드 폴더는 하드디스크 케이스 (안에 폴더 이름), 보통 폴더는 선 상자
    fn vhd_row(&self, c: &mut Canvas<'_>, k: Scale, ry: u32, rh: u32, r: &Cell<'_>, sel: bool) {
        let p = |v: u32| k.p(v);
        let t = k.line();
        let (bx, bw) = (self.bx, self.bw);
        let (y, h) = (ry + p(2), rh.saturating_sub(p(5)));
        let hard = r.dir && r.kind == VHD_MARK;
        let face = if sel { Face::Semi } else { Face::Regular };
        let nx = bx + p(60);
        if hard {
            let tone = if sel { TONE_SEL } else { TONE_HARD };
            boxed(c, bx, y, bw, h, p(10), t + 1, tone.line, tone.fill);
            let (fg, tag_bg, tag_fg) = if sel {
                (ON_ACC, ON_ACC, [0xff, 0xd4, 0x8a])
            } else {
                (VHD_TEXT, [0x3b, 0x2a, 0x6b], VHD_TEXT)
            };
            crate::hddraw::platter(c, bx + p(28), y + h / 2, h * 36 / 100, 0, tone, t, false);
            let tag = if r.cap.is_empty() {
                "가상 하드"
            } else {
                r.cap
            };
            let tw = uifont::width(Face::Semi, tag, p(12));
            let (gw, th) = (tw + p(16), p(22));
            let (gx, gy) = (
                self.cap_right.saturating_sub(gw),
                y + h.saturating_sub(th) / 2,
            );
            status::rrect(c, gx, gy, gw, th, p(6), tag_bg);
            uifont::draw(
                c,
                Face::Semi,
                gx + p(8),
                gy,
                th,
                tag,
                p(12),
                tag_fg,
                tw + p(2),
            );
            uifont::draw(
                c,
                face,
                nx,
                y,
                h,
                r.name,
                p(16),
                fg,
                gx.saturating_sub(nx + p(8)),
            );
            crate::hddraw::disc(c, bx + bw - p(13), y + p(11), p(3), OK);
        } else {
            let (line, fill) = if sel { (ACC, ACC) } else { (CHIPLINE, CARD) };
            boxed(c, bx, y, bw, h, p(10), t, line, fill);
            let sz = p(22);
            icon(
                c,
                bx + p(17),
                y + h.saturating_sub(sz) / 2,
                sz,
                &ICON_FOLDER,
                if sel { ON_ACC } else { FOLDER },
            );
            let sys = if sel { ON_ACC } else { FAINT };
            let sw = if r.sys.is_empty() || r.sys == "-" {
                0
            } else {
                uifont::width(Face::Regular, r.sys, p(12))
            };
            uifont::draw(
                c,
                face,
                nx,
                y,
                h,
                r.name,
                p(15),
                if sel { ON_ACC } else { TEXT },
                self.colr
                    .saturating_sub(p(16))
                    .saturating_sub(nx + sw + p(12)),
            );
            if sw > 0 {
                uifont::draw(
                    c,
                    Face::Regular,
                    self.colr.saturating_sub(sw + p(14)),
                    y,
                    h,
                    r.sys,
                    p(12),
                    sys,
                    sw + p(2),
                );
            }
        }
    }

    /// MIDI 곡 종류 이름표의 오른쪽 끝 (크기 칸 앞)
    fn mid_right(&self, k: Scale) -> u32 {
        self.colr.saturating_sub(self.size_w + k.p(14))
    }

    /// 줄 하나 (위 `ry`, 높이 `rh`)
    fn row(&self, c: &mut Canvas<'_>, k: Scale, ry: u32, rh: u32, r: &Cell<'_>, sel: bool) {
        let p = |v: u32| k.p(v);
        if self.vhd {
            return self.vhd_row(c, k, ry, rh, r, sel);
        }
        let (bx, bw, colr) = (self.bx, self.bw, self.colr);
        if sel {
            status::rrect(c, bx, ry, bw, rh, p(9), ACC);
        }
        let (fg, sub) = if sel { (ON_ACC, ON_ACC) } else { (TEXT, MUTED) };
        let sq = p(14);
        let hard = r.dir && r.kind == VHD_MARK;
        let marked = !r.dir && r.kind == MID_MARK;
        status::rrect(
            c,
            bx + p(12),
            ry + (rh - sq) / 2,
            sq,
            sq,
            p(4),
            if marked {
                OK
            } else if sel {
                ON_ACC
            } else if hard {
                VHD_FOLDER
            } else if r.dir {
                FOLDER
            } else {
                FILE
            },
        );
        let nx = bx + p(12) + sq + p(10);
        let face = if sel { Face::Semi } else { Face::Regular };
        // 파일 줄의 이름 끝은 종류를 아직 몰라도 늘 같은 자리
        let name_end = if r.dir {
            colr.saturating_sub(p(20))
        } else if self.show_map {
            self.map_x.saturating_sub(p(10))
        } else if self.mid {
            self.mid_right(k).saturating_sub(crate::miditype::tag_w(k) + p(10))
        } else {
            colr.saturating_sub(self.size_w + p(10))
        };
        let shown = if self.clean && !r.dir {
            crate::gameinfo::clean_name(r.name)
        } else {
            Txt::from(r.name)
        };
        uifont::draw(
            c,
            face,
            nx,
            ry,
            rh,
            shown.as_str(),
            p(14),
            if hard && !sel {
                VHD_FOLDER
            } else if marked && !sel {
                OK
            } else {
                fg
            },
            name_end.saturating_sub(nx),
        );
        if r.dir {
            uifont::draw(
                c,
                face,
                colr.saturating_sub(p(8)),
                ry,
                rh,
                "›",
                p(14),
                sub,
                p(12),
            );
            return;
        }
        // MIDI 곡 종류 (모르는 동안은 빈 칸 — IO 코어가 앞부분을 읽어 오면 그 줄만 다시 그림)
        if let Some(t) = crate::miditype::MidiType::parse(r.sys).filter(|_| self.mid) {
            let _ = crate::miditype::draw_tag(c, k, self.mid_right(k), ry, rh, t);
        }
        if self.show_map {
            let tw = uifont::width(face, r.kind, p(12)).min(self.map_w);
            uifont::draw(
                c,
                face,
                self.map_right.saturating_sub(tw),
                ry,
                rh,
                r.kind,
                p(12),
                sub,
                tw,
            );
        }
        if !self.vhd {
            let mut s: Txt<24> = Txt::new();
            size_text(&mut s, r.size);
            let sw = uifont::width(Face::Mono, s.as_str(), p(12));
            uifont::draw(
                c,
                Face::Mono,
                colr.saturating_sub(sw),
                ry,
                rh,
                s.as_str(),
                p(12),
                sub,
                p(90),
            );
        }
    }
}

/// 이미 `geo` 대로 그려 둔 창에서 목록의 `i` 번째 줄만 다시 그린다 (ROMtype 칸이 채워졌을 때 — 창 전체를 다시 그리지 않게).
/// 그린 사각형 `(x0, y0, x1, y1)`. 그 줄이 보이지 않으면 `None`
pub fn draw_row<'r>(
    c: &mut Canvas<'_>,
    v: &View<'_>,
    geo: &Geo,
    i: usize,
    row: &dyn Fn(usize) -> Cell<'r>,
) -> Option<(u32, u32, u32, u32)> {
    if geo.row_h == 0 || i < geo.top || i >= geo.top + geo.vis || i >= geo.rows {
        return None;
    }
    let k = Scale::of(c.w, c.h);
    let (x, _, w, _) = pick_place(c, k, v).0;
    let mut cols = ListCols::of(k, x, w, v.kind);
    cols.clean = v.side == Some(true);
    let (rh, ry) = (geo.row_h, geo.list_y + (i - geo.top) as u32 * geo.row_h);
    status::rrect(c, cols.bx, ry, cols.bw, rh, 0, CARD); // 그 줄 바탕 (창 안쪽 색)
    cols.row(c, k, ry, rh, &row(i), i == v.sel && !v.dim);
    Some((cols.bx, ry, cols.bx + cols.bw, ry + rh))
}

/// 창을 그린다. 돌려줌 = 목록·드라이브 칸 자리(마우스)
pub fn draw<'r>(c: &mut Canvas<'_>, v: &View<'_>, row: &dyn Fn(usize) -> Cell<'r>) -> Geo {
    let k = Scale::of(c.w, c.h);
    let p = |v: u32| k.p(v);
    let t = k.line();
    let ((x, y, w, h), sw) = pick_place(c, k, v);
    let (lx, lw) = (x + p(24), w.saturating_sub(p(48)));

    // 키 칩 자리: 한 줄에 안 들면 두 줄 (창 높이를 정하려고 먼저 계산)
    let mut hs = [("", ""); 12];
    let mut n = keys(v.kind.keys(v.in_arc), &mut hs);
    // 선택창에는 지우기·새 폴더가 없고, ←/→ 페이지는 칩 없이 둔다 — 글에 있어도 칩을 내지 않는다.
    // 가상 하드 창은 Enter 하나(하드 폴더면 마운트, 아니면 가상 하드 추가)라 A-Z 는 칩을 내지 않고, Ins·Del·F4 는 아래에서 직접 넣는다
    let vhd = matches!(v.kind, Kind::Vhd(_));
    let mut m = 0;
    for i in 0..n {
        let drop = matches!(hs[i].0, "Del" | "Ins")
            || (vhd && !matches!(hs[i].0, "Enter" | "Backspace" | "Esc"));
        if !drop {
            hs[m] = hs[i];
            m += 1;
        }
    }
    n = m;
    if v.side.is_some() && matches!(v.kind, Kind::Rom(_) | Kind::Disk(_) | Kind::Tape) && n < hs.len() {
        hs[n] = ("F1", "정보 칸");
        n += 1;
    }
    if vhd {
        // 가상 하드 창: Ins 폴더 추가 · Del 폴더 삭제(빈 폴더만) · F4 마운트 해제
        for chip in [
            ("Ins", "폴더 추가"),
            ("Del", "폴더 삭제"),
            ("F4", "마운트 해제"),
        ] {
            if n < hs.len() {
                hs[n] = chip;
                n += 1;
            }
        }
    }
    // MIDI 파일 고르기의 Enter 는 '목록에 넣기' 라 당연하지 않다 — 남긴다
    if v.kind != Kind::Mid {
        n = drop_obvious(&mut hs, n);
    }
    let one = |key: &str, desc: &str| {
        uifont::width(Face::Mono, key, p(11))
            + p(16)
            + if desc.is_empty() {
                0
            } else {
                p(6) + uifont::width(Face::Regular, desc, p(12))
            }
    };
    let gap = p(16);
    let mut at = [(0u32, 0u32); 12];
    let (mut kx, mut line) = (0u32, 0u32);
    for (i, (key, desc)) in hs[..n].iter().enumerate() {
        let ow = one(key, desc);
        if kx > 0 && kx + ow > lw {
            kx = 0;
            line += 1;
        }
        at[i] = (kx, line);
        kx += ow + gap;
    }
    let kh = p(28);
    let cmd_h = (line + 1) * kh + p(18);

    status::rrect(c, x + p(6), y + p(12), w + sw, h, p(14), SHADOW);
    boxed(
        c,
        x,
        y,
        w + sw,
        h,
        p(14),
        t,
        if v.cascade { ACC } else { LINE },
        CARD,
    );

    // 머리: 네 색 줄 · 제목 · 항목 수
    let hh = p(52);
    for (i, col) in STRIPES.iter().enumerate() {
        status::rrect(
            c,
            x + p(24) + p(6 * i as u32),
            y + (hh - p(28)) / 2,
            p(4),
            p(28),
            p(2),
            *col,
        );
    }
    let tx = x + p(24 + 22 + 12);
    let mut title: Txt<128> = Txt::new();
    short_title(v.kind, &mut title);
    let mut count: Txt<40> = Txt::new();
    let _ = core::fmt::Write::write_fmt(
        &mut count,
        format_args!("{}{}", v.count, "개 항목"),
    );
    let cw = uifont::width(Face::Regular, count.as_str(), p(12));
    let cx = (x + w).saturating_sub(p(24) + cw);
    uifont::draw(
        c,
        Face::Bold,
        tx,
        y,
        hh,
        title.as_str(),
        p(17),
        TEXT,
        cx.saturating_sub(tx + p(12)),
    );
    uifont::draw(
        c,
        Face::Regular,
        cx,
        y,
        hh,
        count.as_str(),
        p(12),
        MUTED,
        cw + p(2),
    );
    rect(c, lx, y + hh, lw, t, LINE);

    // 경로 줄
    let (py, ph) = (y + hh + t, p(34));
    let end = lx + lw;
    let mut rx = lx + p(4);
    rx += uifont::draw(
        c,
        Face::Regular,
        rx,
        py,
        ph,
        "드라이브",
        p(13),
        MUTED,
        end.saturating_sub(rx),
    );
    let mut chip = (lx, py, rx.saturating_sub(lx), ph);
    // 마지막 조각만 호박색 굵게. 드라이브 목록을 보는 중이면 경로가 비어 있다
    let parts = || core::iter::once(v.drive).chain(v.path.split(" > ").filter(|s| !s.is_empty()));
    let total = parts().count();
    if !v.path.is_empty() || v.drive != tr(S::Drives) {
        for (i, part) in parts().enumerate() {
            if rx + p(40) >= end {
                break;
            }
            rx += p(8);
            rx += uifont::draw(c, Face::Regular, rx, py, ph, "›", p(13), FAINT, p(20));
            rx += p(8);
            let last = i + 1 == total;
            rx += uifont::draw(
                c,
                if last { Face::Semi } else { Face::Regular },
                rx,
                py,
                ph,
                part,
                p(13),
                if last { ACC } else { TEXT },
                end.saturating_sub(rx),
            );
            if i == 0 {
                chip.2 = rx.saturating_sub(lx);
            }
        }
    }
    rect(c, lx, py + ph, lw, t, LINE);

    // 키 칩 그리기 (자리는 위에서 계산)
    let mut chips = [(0, 0, 0, 0, 0u8); 14];
    let mut chip_n = 0;
    let cmd_y = (y + h).saturating_sub(cmd_h);
    rect(c, lx, cmd_y, lw, t, LINE);
    for (i, (key, desc)) in hs[..n].iter().enumerate() {
        let (ax, al) = at[i];
        let (mut kx, ky) = (lx + ax, cmd_y + p(9) + al * kh);
        // 마우스로 누를 수 있게 칩(키 + 설명) 자리를 적어 둔다
        let code = match *key {
            "Esc" => 0x29,
            "Ins" => 0x49,
            "Del" => 0x4C,
            "F3" => 0x3C,
            "F4" => 0x3D,
            "F5" => 0x3E,
            "F1" => 0x3A,
            _ => 0,
        };
        if code != 0 && chip_n < chips.len() {
            chips[chip_n] = (kx, ky, one(key, desc), kh, code);
            chip_n += 1;
        }
        let kw = uifont::width(Face::Mono, key, p(11)) + p(16);
        let bh = p(20);
        status::rrect(c, kx, ky + (kh - bh) / 2, kw, bh, p(6), HEADBG);
        uifont::draw(
            c,
            Face::Mono,
            kx + p(8),
            ky + (kh - bh) / 2,
            bh,
            key,
            p(11),
            MUTED,
            kw,
        );
        kx += kw;
        if !desc.is_empty() {
            kx += p(6);
            uifont::draw(
                c,
                Face::Regular,
                kx,
                ky,
                kh,
                desc,
                p(12),
                MUTED,
                (lx + lw).saturating_sub(kx),
            );
        }
    }

    // 목록: 메뉴처럼 줄 31, 고른 줄 호박색, 앞에 색 네모 (가상 하드 창은 케이스 줄)
    let area_y = py + ph + t + p(6);
    let rh = p(if vhd { VHD_ROW_H } else { 31 }).max(1);

    let vis = (cmd_y.saturating_sub(area_y + p(6)) / rh).max(1) as usize;
    let top = scroll(v.sel, v.top, vis, v.rows);
    let mut cols = ListCols::of(k, x, w, v.kind);
    cols.clean = v.side == Some(true);
    let (bx, bw, map_x) = (cols.bx, cols.bw, cols.map_x);
    let mut sel_y = area_y;
    for n in 0..vis.min(v.rows.saturating_sub(top)) {
        let i = top + n;
        let ry = area_y + n as u32 * rh;
        if i == v.sel {
            sel_y = ry;
        }
        cols.row(c, k, ry, rh, &row(i), i == v.sel && !v.dim);
    }
    if v.error {
        uifont::draw(
            c,
            Face::Regular,
            lx,
            area_y + rh,
            rh,
            tr(S::CannotRead),
            p(14),
            FOLDER,
            lw,
        );
    } else if v.count == 0 && !v.loading {
        uifont::draw(
            c,
            Face::Regular,
            lx,
            area_y + if v.rows > 0 { rh } else { 0 },
            rh,
            v.kind.empty(v.in_arc),
            p(14),
            MUTED,
            lw,
        );
    }
    // 가상 하드 창: 오른쪽 정보판 (고른 폴더의 하드디스크 그림과 설명)
    let mut art = (0, 0, 0, 0);
    if vhd {
        let (ax, aw) = (bx + bw + p(24), (lx + lw).saturating_sub(bx + bw + p(24)));
        let ph_ = (vis as u32 * rh)
            .max(p(VHD_PANEL_H))
            .min(cmd_y.saturating_sub(area_y + p(6)));
        art = vhd_panel(c, k, (ax, area_y, aw, ph_), &row(v.sel), 0);
    }
    // 스크롤 막대 (가상 하드 창은 목록 오른쪽 끝)
    if v.rows > vis {
        let (sx, sy, sh) = (
            if vhd {
                bx + bw + p(6)
            } else {
                (x + w).saturating_sub(p(10))
            },
            area_y,
            vis as u32 * rh,
        );
        status::rrect(c, sx, sy, p(5), sh, p(3), CHIP);
        let th = (u64::from(sh) * vis as u64 / v.rows as u64) as u32;
        let th = th.max(p(24)).min(sh);
        let ty = (u64::from(sh) * top as u64 / v.rows as u64) as u32;
        status::rrect(c, sx, sy + ty.min(sh - th), p(5), th, p(3), THUMB);
    }
    Geo {
        list_x: bx,
        list_y: area_y,
        list_w: bw,
        row_h: rh,
        vis,
        top,
        rows: v.rows,
        chip,
        win: (x, y, w + sw, h),
        anchor: (map_x, sel_y, sel_y + rh),
        chips,
        art,
        side: if sw > 0 { (x + w, y, sw, h) } else { (0, 0, 0, 0) },
    }
}

/// 가상 하드 창의 정보판: 바탕 상자 + 고른 폴더의 하드디스크 그림 + 이름·SYSTEM·용량·종류.
/// `step` = 원판이 돈 칸. 돌려줌 = 그림 자리 `(x, y, 폭, 높이)` (움직일 때 이 자리만 [`draw_art`] 로 다시 그린다)
fn vhd_panel(
    c: &mut Canvas<'_>,
    k: Scale,
    rect: (u32, u32, u32, u32),
    cell: &Cell<'_>,
    step: u32,
) -> (u32, u32, u32, u32) {
    let p = |v: u32| k.p(v);
    let t = k.line();
    let (x, y, w, h) = rect;
    boxed(c, x, y, w, h, p(12), t, LINE, PANEL);
    let pad = p(14);
    let aw = w.saturating_sub(2 * pad);
    let ah = draw_art(c, k, (x + pad, y + p(12), aw, 0), cell, step);
    let art = (x + pad, y + p(12), aw, ah);
    let hard = cell.dir && cell.kind == VHD_MARK;
    let (tx, mut ty) = (x + pad, y + p(12) + ah + p(8));
    let lh = p(26);
    if cell.name == ".." {
        uifont::draw(
            c,
            Face::Regular,
            tx,
            ty,
            lh,
            "위 폴더로",
            p(14),
            MUTED,
            aw,
        );
        return art;
    }
    // 이름 + 상태 이름표
    let (tag, tag_bg, tag_fg) = if hard {
        (
            "가상 하드",
            [0x1f, 0x5a, 0x3a],
            [0x6e, 0xe7, 0xa8],
        )
    } else {
        ("하드 아님", CHIP, MUTED)
    };
    let gw = uifont::width(Face::Semi, tag, p(12)) + p(20);
    uifont::draw(
        c,
        Face::Bold,
        tx,
        ty,
        lh,
        cell.name,
        p(17),
        TEXT,
        aw.saturating_sub(gw + p(8)),
    );
    status::rrect(c, tx + aw - gw, ty + p(2), gw, lh - p(4), p(10), tag_bg);
    uifont::draw(
        c,
        Face::Semi,
        tx + aw - gw + p(10),
        ty + p(2),
        lh - p(4),
        tag,
        p(12),
        tag_fg,
        gw,
    );
    ty += lh + p(2);
    let line = |c: &mut Canvas<'_>, ty: u32, label: &str, val: &str, col: [u8; 3]| {
        uifont::draw(c, Face::Regular, tx, ty, lh, label, p(13), FAINT, aw / 3);
        let vw = uifont::width(Face::Regular, val, p(13)).min(aw * 2 / 3);
        uifont::draw(
            c,
            Face::Regular,
            tx + aw - vw,
            ty,
            lh,
            val,
            p(13),
            col,
            vw + p(2),
        );
    };
    let sys = if cell.sys.is_empty() { "…" } else { cell.sys };
    line(
        c,
        ty,
        "SYSTEM",
        sys,
        if cell.sys == "-" { FAINT } else { TEXT },
    );
    ty += lh;
    if hard {
        line(
            c,
            ty,
            "용량",
            if cell.cap.is_empty() { "…" } else { cell.cap },
            TEXT,
        );
        ty += lh;
        line(c, ty, "종류", "ProDOS VHD", VHD_TEXT);
    } else {
        wrapped(
            Some(c),
            tx,
            ty + p(2),
            p(20),
            "Enter 를 누르면 이 폴더를 하드 폴더로 만듭니다",
            p(13),
            aw,
            WARNTXT,
        );
    }
    art
}

fn draw_art(
    c: &mut Canvas<'_>,
    k: Scale,
    at: (u32, u32, u32, u32),
    cell: &Cell<'_>,
    step: u32,
) -> u32 {
    let p = |v: u32| k.p(v);
    let hard = cell.dir && cell.kind == VHD_MARK;
    let tone = if hard { TONE_ART } else { TONE_EMPTY };
    let label = if hard {
        if cell.cap.is_empty() {
            "가상 하드"
        } else {
            cell.cap
        }
    } else {
        "하드 아님"
    };
    let mut put = |c: &mut Canvas<'_>, lx: u32, ly: u32, lw: u32, lh: u32| {
        status::rrect(
            c,
            lx,
            ly,
            lw,
            lh,
            p(5),
            if hard { [0x2b, 0x2f, 0x66] } else { PANEL },
        );
        let tw = uifont::width(Face::Regular, label, p(13)).min(lw);
        uifont::draw(
            c,
            Face::Regular,
            lx + (lw - tw) / 2,
            ly,
            lh,
            label,
            p(13),
            if hard { TEXT } else { FAINT },
            tw + p(2),
        );
    };
    crate::hddraw::art(c, at.0, at.1, at.2, hard, step, tone, PANEL, &mut put)
}

/// 팝업의 짧은 제목: 어디에 꽂을 것인지만
fn short_title(kind: Kind, out: &mut Txt<128>) {
    use core::fmt::Write;
    match kind {
        Kind::Rom(n) => {
            let _ = write!(
                out,
                "{} {} {}",
                "슬롯",
                n + 1,
                "카트리지"
            );
        }
        Kind::Disk(d) => {
            let _ = write!(
                out,
                "{} {} {}",
                "드라이브",
                if d == 0 { 'A' } else { 'B' },
                "디스크"
            );
        }
        Kind::Tape => {
            let _ = out.write_str("카세트 테이프");
        }
        Kind::Hard(_) => {
            let _ = out.write_str("하드 디스크");
        }
        Kind::Any => {
            let _ = out.write_str("롬 파일");
        }
        Kind::Vhd(_) | Kind::Mid => kind.title(out),
    }
}

/// 원 (9.0.23 `g_disc`: 지름 2r+1)
fn disc(c: &mut Canvas<'_>, cx: u32, cy: u32, r: u32, col: [u8; 3]) {
    status::rrect(c, cx.saturating_sub(r), cy.saturating_sub(r), 2 * r + 1, 2 * r + 1, r, col);
}

/// 화면을 어둡게 (시안 `rgba(14,16,54,.62)`)
pub(crate) fn dim(c: &mut Canvas<'_>) {
    c.shade(158, 0x000E_1036);
}
