// made in Kim.T.W. 수정일 : 2026-12-29
//! Apple ][+ 화면: 텍스트 40열, LoRes, HiRes(NTSC 근사 색), 혼합, 페이지 1/2. X86APPLEII 2.9.11 `src/video.c` 를 옮김.
//!
//! 출력은 560×192 색 번호(LoRes 16색). HiRes 화소 하나 = 2점, 텍스트·LoRes 한 칸 = 14점.
//! 줄마다 그 순간의 스위치로 그려서 줄 단위 분할 화면이 맞다.

pub const WIDTH: usize = 560;
pub const HEIGHT: usize = 192;
pub const BLACK: u8 = 0;
pub const WHITE: u8 = 15;

/// 화면을 정하는 소프트 스위치
#[derive(Clone, Copy, Default, Debug)]
pub struct Mode {
    pub text: bool,
    pub mixed: bool,
    pub page2: bool,
    pub hires: bool,
    /// 단색 모니터: HiRes·LoRes 를 색 대신 점으로
    pub mono: bool,
    /// 선명 컬러: 윤곽과 작은 무늬는 점 모양 그대로, 색만 입힘
    pub sharp: bool,
    /// 깜빡임 상태
    pub flash: bool,
    /// 아래는 //e 만
    pub iie: bool,
    pub col80: bool,
    pub dhires: bool,
    pub altchar: bool,
    /// 80STORE: PAGE2 는 보조 메모리 고르기 (화면은 1쪽)
    pub s80store: bool,
}

impl Mode {
    fn shows_page2(self) -> bool {
        self.page2 && !self.s80store
    }
}

/// 화면이 읽는 메모리와 글자 ROM
pub(crate) struct Source<'a> {
    pub ram: &'a [u8],
    pub aux: &'a [u8],
    /// ][+: 64 글자 × 8 줄, 비트 6 = 왼쪽
    pub charrom: &'a [u8; 2048],
    /// //e: 342-0265 배치 (256 글자 × 8 줄, 값은 뒤집혀 있고 비트 0 = 왼쪽)
    pub vidrom: &'a [u8; 4096],
}

fn text_base(row: usize) -> usize {
    0x400 + (row & 7) * 0x80 + (row >> 3) * 0x28
}

/// 글자 화면을 글로: 줄마다 뒤 빈칸을 떼고 `\r\n`. 그림만 있는 화면이면 0, `out` 은 2048 바이트면 넉넉
pub(crate) fn text(s: &Source<'_>, m: Mode, out: &mut [u8]) -> usize {
    let first = if m.text { 0 } else if m.mixed { 20 } else { return 0 };
    let cols = if m.iie && m.col80 { 80 } else { 40 };
    let mut n = 0;
    for row in first..24 {
        let base = text_base(row) + if m.shows_page2() { 0x400 } else { 0 };
        let mut line = [b' '; 80];
        for (i, ch) in line.iter_mut().enumerate().take(cols) {
            let c = if cols == 40 { s.ram[base + i] } else if i & 1 == 0 { s.aux[base + i / 2] } else { s.ram[base + i / 2] };
            *ch = ascii(m, c);
        }
        let end = line.iter().rposition(|&c| c != b' ').map_or(0, |e| e + 1);
        for &b in line[..end].iter().chain(b"\r\n") {
            if let Some(o) = out.get_mut(n) {
                *o = b;
                n += 1;
            }
        }
    }
    n
}

/// 화면 코드 → ASCII. MouseText 는 빈칸
fn ascii(m: Mode, c: u8) -> u8 {
    let six = |c: u8| if c & 0x3F < 0x20 { (c & 0x3F) + 0x40 } else { c & 0x3F };
    let a = c & 0x7F;
    match c {
        _ if !m.iie => six(c),
        0x80.. if a < 0x20 => a + 0x40,
        0x80.. => if a == 0x7F { b' ' } else { a },
        0x60.. if m.altchar => c,
        0x40..0x60 if m.altchar => b' ',
        _ => six(c),
    }
}

fn hires_base(y: usize) -> usize {
    0x2000 + (y & 7) * 0x400 + ((y >> 3) & 7) * 0x80 + (y >> 6) * 0x28
}

/// ][+ 문자 한 줄: 7점 (비트 6 = 왼쪽), 반전·깜빡임 반영
fn char_row(charrom: &[u8; 2048], m: Mode, c: u8, r: usize) -> u8 {
    // 화면 코드 & $3F: 0~31 = '@'~'_', 32~63 = ' '~'?'
    let bits = charrom[usize::from(c & 0x3F) * 8 + r];
    if c < 0x40 || (c < 0x80 && m.flash) { !bits & 0x7F } else { bits }
}

/// //e 문자 한 줄 (비트 6 = 왼쪽). 기본 글자 모음의 $40~$7F 는 깜빡이는 글자, 대체 모음은 MouseText·반전 소문자
fn iie_row(vidrom: &[u8; 4096], m: Mode, c: u8, r: usize) -> u8 {
    let (g, flash) = if !m.altchar && (0x40..0x80).contains(&c) { ((c & 0x3F) | 0x80, m.flash) } else { (c, false) };
    let mut v = !vidrom[usize::from(g) * 8 + r] & 0x7F;
    if flash {
        v = !v & 0x7F;
    }
    v.reverse_bits() >> 1
}

fn text40(s: &Source<'_>, m: Mode, y: usize, o: &mut [u8]) {
    let base = text_base(y >> 3) + if m.shows_page2() { 0x400 } else { 0 };
    for (col, cell) in o.as_chunks_mut::<14>().0.iter_mut().enumerate() {
        let c = s.ram[base + col];
        let bits = if m.iie { iie_row(s.vidrom, m, c, y & 7) } else { char_row(s.charrom, m, c, y & 7) };
        for (k, dot) in cell.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            dot.fill(if bits & (0x40 >> k) != 0 { WHITE } else { BLACK });
        }
    }
}

/// 80열: 보조 바이트, 본 바이트 순서로 7점씩
fn text80(s: &Source<'_>, m: Mode, y: usize, o: &mut [u8]) {
    let base = text_base(y >> 3) + if m.shows_page2() { 0x400 } else { 0 };
    for (i, cell) in o.as_chunks_mut::<7>().0.iter_mut().enumerate() {
        let a = base + i / 2;
        let bits = iie_row(s.vidrom, m, if i & 1 == 0 { s.aux[a] } else { s.ram[a] }, y & 7);
        for (k, dot) in cell.iter_mut().enumerate() {
            *dot = if bits & (0x40 >> k) != 0 { WHITE } else { BLACK };
        }
    }
}

/// 선명 컬러 (`o` 는 번짐 있는 색): 무늬가 4점마다 되풀이되는 넓은 면은 색 그대로 두고, 윤곽과 작은 무늬는
/// 점이 켜진 곳만 칠한다. 켜진 점이 셋 이상 이어지면 흰색
fn sharpen(dots: &[u8], o: &mut [u8]) {
    let on = |j: usize| dots.get(j).is_some_and(|&d| d != 0);
    for (i, p) in o.iter_mut().enumerate() {
        if (i.saturating_sub(3)..=i).filter(|&j| j + 4 < WIDTH).all(|j| on(j) == on(j + 4)) {
            continue;
        }
        if !on(i) {
            *p = BLACK;
            continue;
        }
        let left = (1..=2).take_while(|&k| i >= k && on(i - k)).count();
        let right = (1..=2).take_while(|&k| on(i + k)).count();
        if left + right >= 2 {
            *p = WHITE;
        }
    }
}

/// 점 무늬(560점) → 색: 점 i 의 색 = 주변 4점을 색 반송파 위상(점 & 3) 자리에 둔 4비트
fn dots_to_color(mono: bool, dots: &[u8], o: &mut [u8]) {
    for (i, p) in o.iter_mut().enumerate() {
        if mono {
            *p = if dots[i] != 0 { WHITE } else { BLACK };
            continue;
        }
        let from = i.saturating_sub(1);
        let near = dots[from..(i + 3).min(dots.len())].iter().enumerate();
        *p = near.filter(|&(_, &d)| d != 0).fold(0, |n, (k, _)| n | 1 << ((from + k) & 3));
    }
}

/// 더블 LoRes: 80칸, 보조 칸 색은 한 비트 돌려 저장됨
fn dlores(s: &Source<'_>, m: Mode, y: usize, o: &mut [u8]) {
    let base = text_base(y >> 3) + if m.shows_page2() { 0x400 } else { 0 };
    let mut dots = [0u8; WIDTH];
    for (i, cell) in dots.as_chunks_mut::<7>().0.iter_mut().enumerate() {
        let a = base + i / 2;
        let b = if i & 1 == 0 { s.aux[a] } else { s.ram[a] };
        let mut c = if (y & 7) >= 4 { b >> 4 } else { b & 15 };
        if i & 1 == 0 {
            c = ((c << 1) | (c >> 3)) & 15;
        }
        for (k, dot) in cell.iter_mut().enumerate() {
            *dot = (c >> ((i * 7 + k) & 3)) & 1;
        }
    }
    dots_to_color(m.mono, &dots, o);
}

/// 더블 HiRes: 보조 7비트, 본 7비트 순서로 560점
fn dhires(s: &Source<'_>, m: Mode, y: usize, o: &mut [u8]) {
    let base = hires_base(y) + if m.shows_page2() { 0x2000 } else { 0 };
    let mut dots = [0u8; WIDTH];
    for (i, cell) in dots.as_chunks_mut::<7>().0.iter_mut().enumerate() {
        let a = base + i / 2;
        let b = if i & 1 == 0 { s.aux[a] } else { s.ram[a] };
        for (k, dot) in cell.iter_mut().enumerate() {
            *dot = (b >> k) & 1;
        }
    }
    dots_to_color(m.mono, &dots, o);
    if m.sharp && !m.mono {
        sharpen(&dots, o);
    }
}

fn lores(ram: &[u8], m: Mode, y: usize, o: &mut [u8]) {
    let base = text_base(y >> 3) + if m.shows_page2() { 0x400 } else { 0 };
    for (col, cell) in o.as_chunks_mut::<14>().0.iter_mut().enumerate() {
        let b = ram[base + col];
        let c = if (y & 7) >= 4 { b >> 4 } else { b & 15 };
        if m.mono {
            // 색 번호의 4비트가 점 무늬로 (위상 = 점 위치 & 3)
            for (k, dot) in cell.iter_mut().enumerate() {
                *dot = if (c >> ((col * 14 + k) & 3)) & 1 != 0 { WHITE } else { BLACK };
            }
        } else {
            cell.fill(c);
        }
    }
}

/// HiRes 한 줄의 560 점 (비트 7 이 선 바이트는 1 점 늦고 앞 점이 이어짐). `dots[1..=560]`, 앞뒤 여유
fn hires_dots(ram: &[u8], m: Mode, y: usize) -> [u8; 564] {
    let base = hires_base(y) + if m.shows_page2() { 0x2000 } else { 0 };
    let mut dots = [0u8; 564];
    let mut last = 0;
    for col in 0..40 {
        let b = ram[base + col];
        let (d, shift) = (1 + col * 14, usize::from(b >> 7));
        if shift != 0 {
            dots[d] = last;
        }
        for k in 0..7 {
            let on = (b >> k) & 1;
            dots[d + shift + k * 2] = on;
            if k * 2 + 1 + shift < 14 {
                dots[d + shift + k * 2 + 1] = on;
            }
            last = on;
        }
    }
    dots
}

fn hires(ram: &[u8], m: Mode, y: usize, o: &mut [u8]) {
    let dots = hires_dots(ram, m, y);
    if m.mono {
        for (i, p) in o.iter_mut().enumerate() {
            *p = if dots[i + 1] != 0 { WHITE } else { BLACK };
        }
        return;
    }
    // 점 i 의 색 = 주변 4점(i-1 ~ i+2)을 색 반송파 위상(점 위치 & 3) 자리에 놓은 4비트
    for (i, p) in o.iter_mut().enumerate() {
        let mut n = 0;
        for q in i.saturating_sub(1)..=(i + 2).min(WIDTH - 1) {
            if dots[q + 1] != 0 {
                n |= 1 << (q & 3);
            }
        }
        *p = n;
    }
    if m.sharp {
        sharpen(&dots[1..=WIDTH], o);
    }
}

/// 표시 줄 `y`(0~191)를 그린다. `o` 는 560 점
pub(crate) fn line(s: &Source<'_>, m: Mode, y: usize, o: &mut [u8]) {
    if m.text || (m.mixed && y >= 160) {
        if m.iie && m.col80 { text80(s, m, y, o) } else { text40(s, m, y, o) }
    } else if m.iie && m.col80 && m.dhires {
        if m.hires { dhires(s, m, y, o) } else { dlores(s, m, y, o) }
    } else if m.hires {
        hires(s.ram, m, y, o);
    } else {
        lores(s.ram, m, y, o);
    }
}

#[cfg(test)]
mod sharp_tests {
    use super::*;

    fn row(bytes: &[u8], sharp: bool) -> [u8; WIDTH] {
        let mut ram = [0u8; 0x4000];
        ram[0x2000..0x2000 + bytes.len()].copy_from_slice(bytes);
        let mut o = [0u8; WIDTH];
        hires(&ram, Mode { hires: true, sharp, ..Mode::default() }, 0, &mut o);
        o
    }

    #[test]
    fn sharp_keeps_solid_color_and_cuts_fringes() {
        // 보라 면은 번짐 있는 컬러와 같다
        let violet: [u8; 40] = core::array::from_fn(|i| if i & 1 == 0 { 0x55 } else { 0x2A });
        let (a, b) = (row(&violet, false), row(&violet, true));
        assert_eq!(a[4..WIDTH - 4], b[4..WIDTH - 4]);
        // 흰 세로줄 (HiRes 두 점 = 4점): 그 자리만 흰색, 둘레에 색이 없다
        let line = [0, 0, 0x18];
        let (a, b) = (row(&line, false), row(&line, true));
        assert_ne!(a.iter().filter(|&&c| c != BLACK && c != WHITE).count(), 0);
        assert!(b.iter().enumerate().all(|(i, &c)| c == if (34..38).contains(&i) { WHITE } else { BLACK }));
        // 점 하나(2점)는 색 점으로 남는다
        let dot = row(&[0x01], true);
        assert!(dot[0] != BLACK && dot[0] != WHITE && dot[0] == dot[1]);
        assert!(dot[2..].iter().all(|&c| c == BLACK));
    }
}
