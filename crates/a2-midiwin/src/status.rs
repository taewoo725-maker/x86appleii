// made in Kim.T.W. 수정일 : 2026-12-27
//! 둥근 사각형·그림 늘리기(X86MSX `status`)
use crate::overlay::Canvas;

pub(crate) fn rgb(c: [u8; 3]) -> u32 {
    (u32::from(c[0]) << 16) | (u32::from(c[1]) << 8) | u32::from(c[2])
}

pub(crate) fn fill(cv: &mut Canvas<'_>, x: u32, y: u32, w: u32, h: u32, c: [u8; 3]) {
    cv.fill_rect(x, y, w, h, rgb(c));
}

/// 9.0.23 `draw_rgba_scaled`: RGBA 그림(`sw`×`sh`)을 `dw`×`dh` 로 줄여(면적 평균) `bg` 위에 섞어 그림. `mono` 면 알파를 모양으로 보고 `col` 색.
/// `dim`: 0 그대로, 1 반쯤 흐리게(55%), 2 많이 흐리게(30%)
#[allow(clippy::too_many_arguments)]
pub fn draw_rgba_scaled(
    cv: &mut Canvas<'_>,
    x: u32,
    y: u32,
    dw: u32,
    dh: u32,
    px: &[u8],
    sw: u32,
    sh: u32,
    mono: bool,
    col: [u8; 3],
    bg: [u8; 3],
    dim: u8,
) {
    if sw == 0 || sh == 0 || px.len() < (sw * sh * 4) as usize {
        return;
    }
    for oy in 0..dh {
        for ox in 0..dw {
            cv.fill_rect(x + ox, y + oy, 1, 1, rgba_scaled_px(px, (sw, sh), (dw, dh), (ox, oy), mono, col, bg, dim));
        }
    }
}

/// [`draw_rgba_scaled`] 의 점 하나 (`0x00RRGGBB`): 늘리거나 줄인 그림의 (`ox`, `oy`) 점. 그림을 미리 늘려 두는 곳(MIDI 전면창)도 같은 셈을 써서 같은 색이 나온다.
/// `px` 는 `sw`×`sh`×4 바이트 이상이어야 한다
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn rgba_scaled_px(px: &[u8], (sw, sh): (u32, u32), (dw, dh): (u32, u32), (ox, oy): (u32, u32), mono: bool, col: [u8; 3], bg: [u8; 3], dim: u8) -> u32 {
    let sy0 = oy * sh / dh;
    let mut sy1 = (oy + 1) * sh / dh;
    if sy1 <= sy0 {
        sy1 = sy0 + 1;
    }
    let sx0 = ox * sw / dw;
    let mut sx1 = (ox + 1) * sw / dw;
    if sx1 <= sx0 {
        sx1 = sx0 + 1;
    }
    let (mut t, mut n) = ([0u32; 4], 0u32);
    for sy in sy0..sy1 {
        for sx in sx0..sx1 {
            let q = ((sy * sw + sx) * 4) as usize;
            let a = u32::from(px[q + 3]);
            t[0] += u32::from(px[q]) * a;
            t[1] += u32::from(px[q + 1]) * a;
            t[2] += u32::from(px[q + 2]) * a;
            t[3] += a;
            n += 1;
        }
    }
    let mut a = t[3] / n;
    if dim != 0 {
        a = a * if dim == 1 { 55 } else { 30 } / 100;
    }
    let mut c = [0u8; 3];
    for ch in 0..3 {
        let fg = if mono { u32::from(col[ch]) } else { t[ch].checked_div(t[3]).unwrap_or(0) };
        c[ch] = ((u32::from(bg[ch]) * (255 - a) + fg * a) / 255) as u8;
    }
    rgb(c)
}

/// 9.0.23 `ui_rrect`: 둥근 사각형 (반지름 `r`)
pub fn rrect(cv: &mut Canvas<'_>, x: u32, y: u32, w: u32, h: u32, r: u32, c: [u8; 3]) {
    if w == 0 || h == 0 {
        return;
    }
    let mut r = r;
    if r * 2 > h {
        r = h / 2;
    }
    if r * 2 > w {
        r = w / 2;
    }
    for i in 0..r {
        let dy = r - i;
        let mut inn = r;
        for k in (0..=r).rev() {
            if k * k + dy * dy <= r * r + r {
                inn = r - k;
                break;
            }
        }
        fill(cv, x + inn, y + i, w - 2 * inn, 1, c);
        fill(cv, x + inn, y + h - 1 - i, w - 2 * inn, 1, c);
    }
    fill(cv, x, y + r, w, h - 2 * r, c);
}

/// 화면 색 (9.0.23 `ui_rgb` 16~31: 카드·선·글자·흐린 글자·좋음·주의·위험·그림자·꺼진 글자)
pub mod col {
    pub const CARD: [u8; 3] = [22, 28, 41];
    /// 머리·줄무늬 (`C_HEAD`)
    pub const HEAD: [u8; 3] = [30, 38, 56];
    /// 강조 (`C_ACC`)
    pub const ACC: [u8; 3] = [76, 141, 255];
    pub const LINE: [u8; 3] = [46, 58, 82];
    pub const TEXT: [u8; 3] = [230, 234, 242];
    pub const MUTED: [u8; 3] = [136, 146, 166];
    pub const OK: [u8; 3] = [52, 211, 153];
    pub const WARN: [u8; 3] = [251, 191, 36];
    pub const BAD: [u8; 3] = [248, 113, 113];
    pub const SHADOW: [u8; 3] = [5, 7, 11];
    pub const FAINT: [u8; 3] = [82, 93, 115];
}

/// F6 으로 바뀐 뒤 안내할 글 (9.0.23 `S_ICONS_*`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconsMode {
    On,
    Always,
    Off,
}

/// 아이콘 수 (9.0.23 `ICON_COUNT`)
pub const ICON_COUNT: usize = 60;

/// 아이콘 번호 (9.0.23 `ICON_*` 열거 차례)
pub mod ic {
    pub const CAPS: usize = 0;
    pub const FDD: usize = 2;
    pub const CAS: usize = 3;
    pub const HD: usize = 4;
    pub const CART: usize = 5;
    pub const MIXER: usize = 7;
    pub const KEYBOARD: usize = 8;
    pub const GEAR: usize = 9;
    pub const PSG: usize = 10;
    pub const SCC: usize = 11;
    pub const PCM: usize = 12;
    pub const MM: usize = 13;
    pub const MA: usize = 14;
    pub const MS: usize = 15;
    pub const OPP: usize = 16;
    pub const MIDI: usize = 17;
    pub const FOLDER: usize = 19;
    pub const FILE: usize = 20;
    pub const RESET: usize = 22;
    pub const POWER: usize = 23;
    pub const MONITOR: usize = 25;
    pub const SAVE: usize = 27;
    pub const LOAD: usize = 28;
    pub const CAMERA: usize = 29;
    pub const PAUSE: usize = 31;
    pub const MENU: usize = 32;
    pub const SCAN: usize = 33;
    pub const PSG2: usize = 35;
    pub const SOFTMIDI: usize = 36;
    pub const ETC: usize = 38;
    pub const PRINTER: usize = 41;
    pub const Z80: usize = 42;
    pub const R800: usize = 43;
    pub const STATE: usize = 45;
    pub const V9990: usize = 57;
    pub const JOYREX: usize = 58;
    pub const DUALPSG: usize = 59;
}

/// 아이콘 이름 = USB `Icons\이름.png` (9.0.23 `icon_name`)
pub const NAMES: [&str; ICON_COUNT] = [
    "CAPS", "KANA", "FDD", "CAS", "HD", "CART", "SWITCH", "MIXER", "KEYBOARD", "GEAR", "PSG",
    "SCC", "PCM", "M-M", "M-A", "M-S", "OPP", "MIDI", "HANGUL", "FOLDER", "FILE", "POINTER",
    "RESET", "POWER", "SPEED", "MONITOR", "JOY", "SAVE", "LOAD", "CAMERA", "MOUSE", "PAUSE",
    "MENU", "SCAN", "MEDIA", "PSG2", "SOFTMIDI", "USBMIDI", "ETC", "ZIP", "HDD", "PRINTER", "Z80",
    "R800", "TEXT", "STATE", "SOUND", "DISKIMG", "OTHER", "DSK360", "DSK144", "DSK720", "ARROWR",
    "ARROWL", "PICTURE", "MOVIE", "NET", "V9990", "JOYREX", "DUALPSG",
];

static ICONS: &[u8] = include_bytes!("icons_hd.bin");

/// 아이콘 그림 최대 (9.0.23 `ICO_MAX`)
pub const ICO_MAX: u32 = 64;

const ICO_BYTES: usize = (ICO_MAX * ICO_MAX * 4) as usize;

/// 배지 그림 최대 (9.0.23 `BADGE_PW`·`BADGE_PH`)
pub const BADGE_PW: u32 = 512;

pub const BADGE_PH: u32 = 96;

const BADGE_BYTES: usize = (BADGE_PW * BADGE_PH * 4) as usize;

/// 배지 파일 이름 (9.0.23 `badge_file`: `Icons\BADGE_<이름>.png`)
pub const BADGE_NAMES: [&str; 4] = ["MSX", "MSX2", "MSX2+", "turboR"];

/// USB `Icons\` 폴더에서 읽은 아이콘·배지 (9.0.23 `icons_load`·`badges_load` 의 `icon_px`·`icon_kind`·`badge_png`).
/// 없는 그림은 종류 0 = 본체에 든 그림을 쓴다.
pub struct IconSet {
    px: &'static [u8],
    w: [u8; ICON_COUNT],
    h: [u8; ICON_COUNT],
    /// 0 본체 그림, 1 모양(알파만 — 상태 색으로 칠함), 2 색 그림
    kind: [u8; ICON_COUNT],
    badge: &'static [u8],
    bw: [u16; 4],
    bh: [u16; 4],
}

/// 부팅 때 읽은 USB 그림 (없으면 본체 그림만)
static USB_ICONS: hal::sref::StaticRef<IconSet> = hal::sref::StaticRef::new();

impl IconSet {
    /// 9.0.23 `icons_load`·`badges_load`: `\Icons\이름.png`(64×64 까지, 없으면 `\Icons\이름.txt` 16×16 `#` 그림)와 `\Icons\BADGE_<세대>.png`(512×96 까지)를 읽는다.
    /// `rd(경로, 버퍼)` = 파일 읽기(없거나 버퍼보다 크면 `None`), `file` = 파일 버퍼([`crate::pngdec::FILE_MAX`]), `idat`·`raw` = 해독 작업 자리.
    /// `px` = [`ICON_STORE`] 바이트, `badge` = [`BADGE_STORE`] 바이트.
    #[allow(clippy::too_many_arguments)]
    pub fn load(
        px: &'static mut [u8],
        badge: &'static mut [u8],
        rd: &mut dyn FnMut(&str, &mut [u8]) -> Option<usize>,
        file: &mut [u8],
        idat: &mut [u8],
        raw: &mut [u8],
    ) -> Self {
        let (mut w, mut h, mut kind) = ([0u8; ICON_COUNT], [0u8; ICON_COUNT], [0u8; ICON_COUNT]);
        let mut path = [0u8; 64];
        let fmax = crate::pngdec::FILE_MAX.min(file.len());
        let mk = |path: &mut [u8; 64], parts: &[&str]| -> usize {
            let mut n = 0;
            for p in parts {
                for &b in p.as_bytes() {
                    if n < path.len() {
                        path[n] = b;
                        n += 1;
                    }
                }
            }
            n
        };
        for i in 0..ICON_COUNT {
            let dst = &mut px[i * ICO_BYTES..(i + 1) * ICO_BYTES];
            let n = mk(&mut path, &["\\Icons\\", NAMES[i], ".png"]);
            let p = core::str::from_utf8(&path[..n]).unwrap_or("");
            if let Some(len) = rd(p, &mut file[..fmax])
                && let Some((iw, ih, mono)) =
                    crate::pngdec::load_rgba(&file[..len], dst, ICO_MAX, ICO_MAX, idat, raw)
            {
                w[i] = iw as u8;
                h[i] = ih as u8;
                kind[i] = if mono { 1 } else { 2 };
                continue;
            }
            // 16 줄 × 16 글자, '#' = 그림 (9.0.23: 1 KiB 버퍼)
            let n = mk(&mut path, &["\\Icons\\", NAMES[i], ".txt"]);
            let p = core::str::from_utf8(&path[..n]).unwrap_or("");
            let fl = file.len().min(1023);
            let Some(len) = rd(p, &mut file[..fl]).filter(|&l| l > 0) else {
                continue;
            };
            dst[..16 * 16 * 4].fill(0);
            let (mut row, mut col) = (0usize, 0usize);
            for &c in &file[..len] {
                if row >= 16 {
                    break;
                }
                match c {
                    b'\n' => {
                        if col != 0 {
                            row += 1;
                            col = 0;
                        }
                    }
                    b'\r' => {}
                    _ => {
                        if col < 16 {
                            if c == b'#' {
                                dst[(row * 16 + col) * 4 + 3] = 255;
                            }
                            col += 1;
                        }
                    }
                }
            }
            if col != 0 && row < 16 {
                row += 1;
            }
            if row == 16 {
                w[i] = 16;
                h[i] = 16;
                kind[i] = 1;
            }
        }
        let (mut bw, mut bh) = ([0u16; 4], [0u16; 4]);
        for g in 0..4 {
            let dst = &mut badge[g * BADGE_BYTES..(g + 1) * BADGE_BYTES];
            let n = mk(&mut path, &["\\Icons\\BADGE_", BADGE_NAMES[g], ".png"]);
            let p = core::str::from_utf8(&path[..n]).unwrap_or("");
            if let Some(len) = rd(p, &mut file[..fmax])
                && let Some((iw, ih, _)) =
                    crate::pngdec::load_rgba(&file[..len], dst, BADGE_PW, BADGE_PH, idat, raw)
            {
                bw[g] = iw as u16;
                bh[g] = ih as u16;
            }
        }
        Self {
            px,
            w,
            h,
            kind,
            badge,
            bw,
            bh,
        }
    }

    /// 바꿔 쓴 아이콘 수·배지 수
    pub fn count(&self) -> (usize, usize) {
        (
            self.kind.iter().filter(|&&k| k != 0).count(),
            self.bw.iter().filter(|&&w| w != 0).count(),
        )
    }
}

/// 9.0.23 `draw_icon_hd`: 아이콘 `icon` 을 `sz`×`sz` 로 (면적 평균으로 줄임). `main` = 바탕 그림 색, `acc` = 강조 그림 색, `bg` = 그 자리 바탕.
/// USB `Icons\` 에 그 그림이 있으면 그것(색 그림은 꺼진 상태 흐리게, 모양 그림은 상태 색), 없으면 본체 그림.
#[allow(clippy::too_many_arguments)]
pub fn draw_icon(
    cv: &mut Canvas<'_>,
    x: u32,
    y: u32,
    sz: u32,
    icon: usize,
    main: [u8; 3],
    acc: [u8; 3],
    bg: [u8; 3],
) {
    draw_icon_with(USB_ICONS.get(), cv, x, y, sz, icon, main, acc, bg);
}

#[allow(clippy::too_many_arguments)]
fn draw_icon_with(
    usb: Option<&IconSet>,
    cv: &mut Canvas<'_>,
    x: u32,
    y: u32,
    sz: u32,
    icon: usize,
    main: [u8; 3],
    acc: [u8; 3],
    bg: [u8; 3],
) {
    if icon >= ICON_COUNT || sz == 0 {
        return;
    }
    if let Some(s) = usb
        && s.kind[icon] != 0
    {
        let dim = if main == col::FAINT {
            2
        } else if main == col::MUTED {
            1
        } else {
            0
        };
        let mono = s.kind[icon] == 1;
        let p = &s.px[icon * ICO_BYTES..(icon + 1) * ICO_BYTES];
        draw_rgba_scaled(
            cv,
            x,
            y,
            sz,
            sz,
            p,
            u32::from(s.w[icon]),
            u32::from(s.h[icon]),
            mono,
            main,
            bg,
            if mono { 0 } else { dim },
        );
        return;
    }
    let l0 = &ICONS[icon * 2 * 1152..(icon * 2 + 1) * 1152];
    let l1 = &ICONS[(icon * 2 + 1) * 1152..(icon * 2 + 2) * 1152];
    for oy in 0..sz {
        let sy0 = oy * 48 / sz;
        let mut sy1 = (oy + 1) * 48 / sz;
        if sy1 <= sy0 {
            sy1 = sy0 + 1;
        }
        for ox in 0..sz {
            let sx0 = ox * 48 / sz;
            let mut sx1 = (ox + 1) * 48 / sz;
            if sx1 <= sx0 {
                sx1 = sx0 + 1;
            }
            let (mut am, mut aa, mut n) = (0u32, 0u32, 0u32);
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let i = (sy * 48 + sx) as usize;
                    let sh = (i & 1) * 4;
                    am += u32::from((l0[i >> 1] >> sh) & 15);
                    aa += u32::from((l1[i >> 1] >> sh) & 15);
                    n += 1;
                }
            }
            let d = n * 15;
            let mut c = [0u8; 3];
            for ch in 0..3 {
                let v = (u32::from(bg[ch]) * (d - am) + u32::from(main[ch]) * am) / d;
                c[ch] = ((v * (d - aa) + u32::from(acc[ch]) * aa) / d) as u8;
            }
            cv.fill_rect(x + ox, y + oy, 1, 1, rgb(c));
        }
    }
}

/// 믹서 채널의 그림과 짧은 이름
pub fn ch_icon(c: crate::shim::mix::Ch) -> usize {
    use crate::shim::mix::Ch;
    match c {
        Ch::Key => ic::KEYBOARD,
        Ch::Psg => ic::PSG,
        Ch::Midi => ic::MIDI,
    }
}

pub fn ch_label(c: crate::shim::mix::Ch) -> &'static str {
    c.name()
}
