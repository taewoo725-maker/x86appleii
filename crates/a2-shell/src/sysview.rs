// made in Kim.T.W. 수정일 : 2026-12-27
//! CPU 상태 보기 — X86MSX 시스템 보기의 "성능" 쪽(코어별 사용률, 최근 60초, 메모리, 디스크)에 지금 Apple 의 CPU 를 더한 창.
//! 재는 일은 앱이 하고 여기는 그리기만 한다. 잴 수 없는 값은 `None` 으로 받아 "-" 로 보인다.

use crate::gfx::Canvas;
use crate::menu::{ACC, CHIP, Draw, FAINT, LINE, MUTED, PANEL, RAIL, Scale, TEXT};
use crate::textbuf::{self, Buf};
use crate::uifont::{Face, Fonts};

/// 그래프의 칸 수 (1칸 = 1초)
pub const HIST: usize = 60;
/// 보이는 일꾼 코어 수
pub const WORKERS: usize = 14;

/// 최근 60초. 뒤가 새것
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct History {
    v: [u8; HIST],
    n: usize,
}

impl Default for History {
    fn default() -> Self {
        Self { v: [0; HIST], n: 0 }
    }
}

impl History {
    /// 백분율 하나
    pub fn push(&mut self, percent: u8) {
        self.v.copy_within(1.., 0);
        self.v[HIST - 1] = percent.min(100);
        self.n = (self.n + 1).min(HIST);
    }

    pub fn list(&self) -> &[u8] {
        &self.v[HIST - self.n..]
    }
}

/// 지난 1초의 USB 파일 접근
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Disk {
    pub busy_permille: u16,
    pub reads: u32,
    pub writes: u32,
}

/// Apple 쪽 CPU
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Regs {
    pub pc: u16,
    pub a: u16,
    pub x: u16,
    pub y: u16,
    pub s: u16,
    pub p: u8,
    /// 65C816 에만: 뱅크 K·B, 직접 쪽 D, 에뮬레이션 모드
    pub wide: Option<Wide>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Wide {
    pub k: u8,
    pub b: u8,
    pub d: u16,
    pub e: bool,
}

#[derive(Clone, Copy)]
pub struct Apple<'a> {
    pub name: &'a str,
    pub cpu: &'a str,
    /// 지금 정해진 클록 (kHz)
    pub clock_khz: u32,
    /// 지난 1초에 실제로 돌린 사이클 (kHz), 실물에 대한 속도 (천분율)
    pub speed: Option<(u32, u32)>,
    pub paused: bool,
    pub regs: Regs,
}

#[derive(Clone, Copy)]
pub struct Info<'a> {
    pub cpu_name: &'a str,
    /// 기준 속도 (TSC)
    pub base_hz: u64,
    /// (쓸 수 있는, 모든) 논리 CPU
    pub cpus: (usize, usize),
    /// 에뮬레이터를 돌리는 코어의 천분율
    pub main: Option<u16>,
    pub workers: usize,
    pub worker_permille: Option<[u16; WORKERS]>,
    /// USB 를 맡은 코어가 있음 (늘 살피며 돌아 사용률은 잴 수 없음)
    pub usb_core: bool,
    pub hist: &'a [u8],
    /// (모두, 남은) 바이트
    pub memory: Option<(u64, u64)>,
    /// CPU 온도(℃). 읽을 수 없는 CPU·가상 PC 면 `None`
    pub temp_c: Option<i32>,
    /// 열 막기의 클럭 상한 (배수, ×100 MHz. 0 = 막지 않음)
    pub cap: u32,
    pub disk: Option<Disk>,
    pub apple: Apple<'a>,
}

/// "3.70 GHz" / "1.02 MHz"
fn hertz(hz: u64) -> Buf<16> {
    if hz == 0 {
        Buf::of(format_args!("-"))
    } else if hz >= 1_000_000_000 {
        Buf::of(format_args!("{}.{:02} GHz", hz / 1_000_000_000, hz / 10_000_000 % 100))
    } else {
        Buf::of(format_args!("{}.{:02} MHz", hz / 1_000_000, hz / 10_000 % 100))
    }
}

fn percent(permille: Option<u16>) -> Buf<8> {
    match permille {
        Some(p) => Buf::of(format_args!("{}%", (u32::from(p) + 5) / 10)),
        None => Buf::of(format_args!("-")),
    }
}

/// 상태 레지스터의 글자: 선 비트는 큰 글자, 아니면 점. 65C816 네이티브면 비트 5·4 = M·X
fn flags(r: &Regs) -> Buf<8> {
    let names = if r.wide.is_some_and(|w| !w.e) { b"NVMXDIZC" } else { b"NV-BDIZC" };
    let mut t = [b'.'; 8];
    for (i, c) in t.iter_mut().enumerate() {
        if r.p & (0x80 >> i) != 0 {
            *c = names[i];
        }
    }
    Buf::of(format_args!("{}", core::str::from_utf8(&t).unwrap_or("")))
}

struct Col {
    x: usize,
    w: usize,
    y: usize,
}

impl Draw<'_, '_, '_> {
    fn head(&mut self, at: &mut Col, title: &str, side: &str) {
        let h = self.p(24);
        let tw = self.text(Face::Bold, at.x, at.y, h, title, 14, ACC, at.w);
        let max = at.w.saturating_sub(tw + self.p(12));
        let sw = self.width(Face::Regular, side, 12).min(max);
        self.text(Face::Regular, at.x + at.w - sw, at.y, h, side, 12, MUTED, sw + 1);
        at.y += self.p(28);
    }

    fn pair(&mut self, at: &mut Col, name: &str, value: &str) {
        let h = self.p(23);
        self.text(Face::Regular, at.x, at.y, h, name, 13, MUTED, self.p(110));
        self.text(Face::Semi, at.x + self.p(112), at.y, h, value, 13, TEXT, at.w.saturating_sub(self.p(112)));
        at.y += h;
    }

    /// 이름, 막대, 백분율
    fn gauge(&mut self, x: usize, y: usize, w: usize, name: &str, permille: Option<u16>) {
        let (h, nw, vw) = (self.p(20), self.p(66), self.p(38));
        self.text(Face::Regular, x, y, h, name, 12, MUTED, nw);
        let (bx, bw, bh) = (x + nw, w.saturating_sub(nw + vw + self.p(8)), self.p(8));
        self.c.rrect(bx, y + (h - bh) / 2, bw, bh, bh / 2, CHIP);
        let on = bw * usize::from(permille.unwrap_or(0).min(1000)) / 1000;
        if on > 0 {
            self.c.rrect(bx, y + (h - bh) / 2, on, bh, bh / 2, ACC);
        }
        self.text(Face::Semi, bx + bw + self.p(8), y, h, percent(permille).as_str(), 12, TEXT, vw);
    }
}

/// 창을 화면 가운데에 그린다
pub fn draw(c: &mut Canvas<'_>, f: &Fonts<'_>, v: &Info<'_>) {
    let k = Scale::of(c.w, c.h);
    let d = &mut Draw { c, f, k };
    let (w, h) = (d.p(960), d.p(620));
    let r = d.center(w, h);
    d.card(r, 16, PANEL);
    d.text(Face::Bold, r.x + d.p(22), r.y + d.p(12), d.p(30), "CPU 상태 보기", 17, ACC, w / 2);
    let line = d.line();
    d.c.rect(r.x + d.p(16), r.y + d.p(48), w - d.p(32), line, LINE);
    d.text(Face::Regular, r.x + d.p(22), r.y + h - d.p(32), d.p(24), "Esc 닫기 · 1초마다 새로 잽니다 · 창이 떠 있는 동안에도 Apple 은 계속 돕니다", 12, FAINT, w - d.p(44));

    // 왼쪽: 이 PC
    let mut at = Col { x: r.x + d.p(22), w: d.p(560), y: r.y + d.p(58) };
    let name = if v.cpu_name.is_empty() { "-" } else { v.cpu_name };
    d.head(&mut at, "이 PC 의 CPU", name);
    let speed = Buf::<64>::of(format_args!("{} · 논리 CPU {}개 가운데 {}개 켜짐", hertz(v.base_hz).as_str(), v.cpus.1, v.cpus.0));
    d.pair(&mut at, "기준 속도", speed.as_str());
    let temp = v.temp_c.map(|c| match v.cap {
        0 => Buf::<48>::of(format_args!("{c} °C")),
        n => Buf::<48>::of(format_args!("{c} °C · 클럭 상한 {}.{} GHz", n / 10, n % 10)),
    });
    d.pair(&mut at, "CPU 온도", temp.as_ref().map_or("읽을 수 없음", |t| t.as_str()));
    at.y += d.p(6);
    // 코어별 사용률 (두 칸)
    let gw = (at.w - d.p(20)) / 2;
    let shown = v.workers.min(WORKERS);
    let cells = 1 + shown + usize::from(v.usb_core);
    for i in 0..cells {
        let (label, value) = match i {
            0 => (Buf::<24>::of(format_args!("메인")), v.main),
            _ if i <= shown => (Buf::of(format_args!("일꾼 {i}")), v.worker_permille.map(|p| p[i - 1])),
            _ => (Buf::of(format_args!("USB 전담")), None),
        };
        d.gauge(at.x + (i % 2) * (gw + d.p(20)), at.y + i / 2 * d.p(21), gw, label.as_str(), value);
    }
    at.y += cells.div_ceil(2) * d.p(21) + d.p(12);
    let last = v.hist.last().map(|&p| u16::from(p) * 10);
    let side = Buf::<32>::of(format_args!("지금 {}", percent(last).as_str()));
    d.head(&mut at, "메인 코어 · 최근 60초", side.as_str());
    let gh = (r.y + h).saturating_sub(at.y + d.p(180)).max(d.p(60));
    let rad = d.p(6);
    d.c.boxed(at.x, at.y, at.w, gh, rad, line, LINE, RAIL);
    let (ix, iy, iw, ih) = (at.x + line, at.y + line, at.w - 2 * line, gh - 2 * line);
    for q in 1..4 {
        d.c.rect(ix, iy + ih * q / 4, iw, line, CHIP);
    }
    let bar = (iw / HIST).max(1);
    for (i, &p) in v.hist.iter().rev().take(iw / bar).enumerate() {
        let bh = ih * usize::from(p.min(100)) / 100;
        d.c.rect(ix + iw - bar * (i + 1), iy + ih - bh, bar - usize::from(bar > 2), bh, ACC);
    }
    at.y += gh + d.p(10);
    let (mem, permille) = match v.memory {
        Some((all, free)) if all > 0 => {
            let used = all.saturating_sub(free);
            (Buf::<48>::of(format_args!("{} / {}", textbuf::size(used).as_str(), textbuf::size(all).as_str())), Some((used * 1000 / all) as u16))
        }
        _ => (Buf::of(format_args!("-")), None),
    };
    d.pair(&mut at, "메모리", mem.as_str());
    d.gauge(at.x, at.y, at.w, "", permille);
    at.y += d.p(24);
    let disk = match v.disk {
        Some(k) => Buf::<64>::of(format_args!("읽기 {}번 · 쓰기 {}번 (지난 1초)", k.reads, k.writes)),
        None => Buf::of(format_args!("-")),
    };
    d.pair(&mut at, "디스크 (USB)", disk.as_str());
    d.gauge(at.x, at.y, at.w, "", v.disk.map(|k| k.busy_permille));

    // 오른쪽: Apple
    let a = &v.apple;
    let mut at = Col { x: r.x + d.p(612), w: w - d.p(634), y: r.y + d.p(58) };
    d.c.rect(at.x - d.p(16), at.y, line, h - d.p(100), LINE);
    d.head(&mut at, "Apple 의 CPU", if a.paused { "멈춤" } else { "" });
    d.pair(&mut at, "기종", a.name);
    d.pair(&mut at, "CPU", a.cpu);
    d.pair(&mut at, "클록", hertz(u64::from(a.clock_khz) * 1000).as_str());
    let (real, ratio) = match a.speed {
        Some((khz, permille)) if !a.paused => (hertz(u64::from(khz) * 1000), Buf::<16>::of(format_args!("{}.{}%", permille / 10, permille % 10))),
        _ => (hertz(0), Buf::of(format_args!("-"))),
    };
    d.pair(&mut at, "실제로 돈 속도", real.as_str());
    d.pair(&mut at, "실물에 견준", ratio.as_str());
    at.y += d.p(10);
    d.head(&mut at, "레지스터", "");
    let g = &a.regs;
    let mut reg = |d: &mut Draw<'_, '_, '_>, name: &str, v: Buf<24>| {
        let h = d.p(30);
        d.c.rrect(at.x, at.y + d.p(2), at.w, h - d.p(4), d.p(7), CHIP);
        d.text(Face::Bold, at.x + d.p(12), at.y, h, name, 14, ACC, d.p(60));
        d.text(Face::Semi, at.x + d.p(74), at.y, h, v.as_str(), 15, TEXT, at.w - d.p(84));
        at.y += h;
    };
    let word = |wide: bool, v: u16| if wide { Buf::<24>::of(format_args!("${v:04X}")) } else { Buf::of(format_args!("${:02X}", v & 0xFF)) };
    match g.wide {
        Some(q) => {
            reg(d, "PC", Buf::of(format_args!("${:02X}/{:04X}", q.k, g.pc)));
            for (n, v) in [("A", g.a), ("X", g.x), ("Y", g.y), ("S", g.s), ("D", q.d)] {
                reg(d, n, word(true, v));
            }
            reg(d, "B", Buf::of(format_args!("${:02X}", q.b)));
            reg(d, "P", Buf::of(format_args!("${:02X}  {}  E={}", g.p, flags(g).as_str(), u8::from(q.e))));
        }
        None => {
            reg(d, "PC", word(true, g.pc));
            for (n, v) in [("A", g.a), ("X", g.x), ("Y", g.y)] {
                reg(d, n, word(false, v));
            }
            reg(d, "S", Buf::of(format_args!("$01{:02X}", g.s & 0xFF)));
            reg(d, "P", Buf::of(format_args!("${:02X}  {}", g.p, flags(g).as_str())));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_keeps_last_minute() {
        let mut h = History::default();
        assert!(h.list().is_empty());
        for i in 0..70 {
            h.push(i);
        }
        assert_eq!((h.list().len(), h.list()[0], h.list()[59]), (60, 10, 69));
        h.push(250);
        assert_eq!(h.list()[59], 100);
    }

    #[test]
    fn texts() {
        assert_eq!(hertz(3_700_000_000).as_str(), "3.70 GHz");
        assert_eq!(hertz(1_020_484).as_str(), "1.02 MHz");
        assert_eq!((hertz(0).as_str(), percent(None).as_str(), percent(Some(374)).as_str()), ("-", "-", "37%"));
        let r = Regs { p: 0xB1, ..Regs::default() };
        assert_eq!(flags(&r).as_str(), "N.-B...C");
        let r = Regs { p: 0xB1, wide: Some(Wide::default()), ..Regs::default() };
        assert_eq!(flags(&r).as_str(), "N.MX...C");
    }

    /// 여러 크기에서 넘치지 않고 그린다. `A2_MENU_PPM=폴더` 를 주면 그림으로 남긴다
    #[test]
    fn draws_at_all_sizes() {
        let mut store = vec![0u8; crate::uifont::need()];
        let f = Fonts::unpack(&mut store).expect("글꼴");
        let hist: Vec<u8> = (0..60).map(|i| 20 + (i * 7 % 50) as u8).collect();
        let apple = Apple { name: "Apple IIgs", cpu: "65C816", clock_khz: 2800, speed: Some((2798, 999)), paused: false, regs: Regs { wide: Some(Wide::default()), ..Regs::default() } };
        let full = Info { cpu_name: "12th Gen Intel(R) Core(TM) i7-12700H", base_hz: 2_688_000_000, cpus: (20, 20), main: Some(431), workers: 40, worker_permille: Some([120; WORKERS]), usb_core: true, hist: &hist, memory: Some((16 << 30, 9 << 30)), temp_c: Some(62), cap: 35, disk: Some(Disk { busy_permille: 30, reads: 12, writes: 1 }), apple };
        let bare = Info { cpu_name: "", base_hz: 0, main: None, workers: 0, worker_permille: None, usb_core: false, hist: &[], memory: None, temp_c: None, cap: 0, disk: None, apple: Apple { name: "Apple ][+", cpu: "6502", clock_khz: 1020, speed: None, paused: true, regs: Regs::default() }, ..full };
        for (w, h) in [(640usize, 480usize), (1024, 768), (1280, 800), (1920, 1080)] {
            for (n, v) in [&full, &bare].into_iter().enumerate() {
                let mut px = vec![0u32; w * h];
                draw(&mut Canvas { px: &mut px, w, h }, &f, v);
                assert!(px.contains(&ACC));
                crate::menu::tests::keep_ppm(&format!("cpu{n}"), w, h, &px);
            }
        }
    }
}
