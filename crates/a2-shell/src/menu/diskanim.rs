// made in Kim.T.W. 수정일 : 2026-12-28
//! 디스크를 넣고 빼는 움직임. X86MSX `diskwin.rs` 의 짜임(보관함 → 드라이브 위 → 들어감, 튀어나옴 → 보관함)을 옮기고,
//! 그림은 5.25 인치 디스크와 Disk II 드라이브로 새로 그렸다. 실제로 넣고 빼는 일은 앱이 먼저 끝내고, 여기는 보여 주기만 한다.

use super::{ACC, CHIP, Draw, FAINT, LED, LINE, MUTED, ON_ACC, PANEL, Rect, SHADOW, STRIPES, Scale, TEXT};
use crate::disklist::Name;
use crate::gfx::Canvas;
use crate::uifont::{Face, Fonts};

/// 보관함과 드라이브 위를 오가는 시간 (ms)
const FLY: u64 = 440;
/// 드라이브에 들어가는 시간
const IN: u64 = 520;
/// 드라이브에서 나오는 시간
const OUT: u64 = 420;
/// 드라이브 문이 열리거나 닫히는 시간
const DOOR: u64 = 170;
/// 문을 닫고 불이 켜져 있는 시간
const SPIN: u64 = 520;
/// 보관함에 꽂힌 뒤 잠깐
const REST: u64 = 160;
const LOAD: u64 = FLY + IN + DOOR + SPIN;
const UNLOAD: u64 = DOOR + OUT + FLY;

/// 보관함의 디스크 수와 드라이브 1·2 의 자리 (앞에서 몇째)
const BOX_N: usize = 8;
const BOX_AT: [usize; 2] = [2, 4];
/// 디스크 이름표의 색 띠
const BAND: [u32; 2] = [0xE0_3A_3E, 0x00_9D_DC];
const BOX_COLORS: [u32; 6] = [0x61_BB_46, 0xFD_B8_27, 0xF5_82_1F, 0x96_3D_97, 0x87_91_C4, 0x2A_84_96];
const JACKET: u32 = 0x33_35_41;
const JACKET_HI: u32 = 0x5C_60_74;
const MEDIA: u32 = 0x7A_5A_46;
const PAPER: u32 = 0xF4_F1_E6;
const PAPER_LINE: u32 = 0xC9_C4_B2;
const CASE: u32 = 0xD6_CB_B0;
const CASE_HI: u32 = 0xEA_E2_CC;
const FRONT: u32 = 0x17_18_1D;
const FRONT_HI: u32 = 0x2C_2E_37;
const SLOT: u32 = 0x03_03_05;
const DOOR_COLOR: u32 = 0x33_35_3F;
const LED_OFF: u32 = 0x4A_1C_1A;
const BOX_BACK: u32 = 0x17_1C_2E;
const BOX_FRONT: u32 = 0x36_3E_55;
const BOX_EDGE: u32 = 0x55_5F_7A;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Move {
    Load,
    Unload,
    /// 먼저 든 것을 빼고 새것을 넣음
    Swap,
}

/// 한 순간의 모습
#[derive(Clone, Copy, PartialEq, Debug)]
struct Pose {
    disk: Option<(Name, Place)>,
    /// 문이 열린 정도 (0~1000)
    door: u32,
    led: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    /// 보관함(0) ~ 드라이브 위(1000)
    Fly(u32),
    /// 드라이브 위(0) ~ 다 들어감(1000)
    Slide(u32),
}

pub struct DiskAnim {
    mv: Option<Move>,
    drive: usize,
    old: Name,
    new: Name,
    /// 움직임이 끝난 뒤의 두 드라이브
    names: [Option<Name>; 2],
    protect: [bool; 2],
    /// 끝나면 부팅
    boot: bool,
    start: Option<u64>,
    t: u64,
}

/// 움직임이 끝났을 때
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Idle,
    /// 움직이는 중 (다시 그릴 것)
    Moving,
    /// 방금 끝남, 이어서 부팅할지
    Done(bool),
}

impl Default for DiskAnim {
    fn default() -> Self {
        Self::new()
    }
}

/// 천천히 출발해 천천히 멈춤 (0~1000)
fn ease(t: u64, len: u64) -> u32 {
    let f = (t * 1000 / len).min(1000);
    (f * f * (3000 - 2 * f) / 1_000_000) as u32
}

impl DiskAnim {
    pub const fn new() -> Self {
        Self { mv: None, drive: 0, old: Name::EMPTY, new: Name::EMPTY, names: [None; 2], protect: [false; 2], boot: false, start: None, t: 0 }
    }

    pub fn active(&self) -> bool {
        self.mv.is_some()
    }

    /// 드라이브 `drive` 에 든 것이 `old` 에서 `names[drive]` 로 바뀌었다. 보여 줄 것이 없으면 `false`
    pub fn play(&mut self, drive: usize, old: Option<Name>, names: [Option<Name>; 2], protect: [bool; 2], boot: bool) -> bool {
        let mv = match (old, names[drive]) {
            (None, Some(_)) => Move::Load,
            (Some(_), None) => Move::Unload,
            (Some(_), Some(_)) => Move::Swap,
            (None, None) => return false,
        };
        *self = Self { mv: Some(mv), drive, old: old.unwrap_or(Name::EMPTY), new: names[drive].unwrap_or(Name::EMPTY), names, protect, boot, start: None, t: 0 };
        true
    }

    fn len(mv: Move) -> u64 {
        match mv {
            Move::Load => LOAD,
            Move::Unload => UNLOAD + REST,
            Move::Swap => UNLOAD + LOAD,
        }
    }

    /// 끝으로 건너뛴다
    pub fn skip(&mut self) {
        if self.mv.is_some() {
            self.start = Some(0);
        }
    }

    pub fn step(&mut self, now_ms: u64) -> Step {
        let Some(mv) = self.mv else { return Step::Idle };
        self.t = now_ms.saturating_sub(*self.start.get_or_insert(now_ms));
        if self.t >= Self::len(mv) {
            self.mv = None;
            return Step::Done(self.boot);
        }
        Step::Moving
    }

    fn pose(&self) -> Pose {
        let load = |t: u64| {
            let place = if t < FLY { Place::Fly(ease(t, FLY)) } else { Place::Slide(ease(t - FLY, IN)) };
            let shut = t.saturating_sub(FLY + IN);
            Pose { disk: Some((self.new, place)), door: 1000 - ease(shut, DOOR), led: shut >= DOOR }
        };
        let unload = |t: u64| {
            let place = if t < DOOR + OUT { Place::Slide(1000 - ease(t.saturating_sub(DOOR), OUT)) } else { Place::Fly(1000 - ease(t - DOOR - OUT, FLY)) };
            Pose { disk: Some((self.old, place)), door: ease(t, DOOR), led: false }
        };
        match self.mv {
            None => Pose { disk: None, door: 0, led: false },
            Some(Move::Load) => load(self.t),
            Some(Move::Unload | Move::Swap) if self.t < UNLOAD => unload(self.t),
            Some(Move::Unload) => Pose { disk: None, door: 1000, led: false },
            Some(Move::Swap) => load(self.t - UNLOAD),
        }
    }

    /// 움직임이 없는 디스크 창의 모습 (`drive` = 고른 드라이브)
    pub(crate) fn idle(drive: usize, names: [Option<Name>; 2], protect: [bool; 2]) -> Self {
        Self { drive, names, protect, ..Self::new() }
    }

    /// 그리고 창의 자리 (x, y, 폭, 높이)를 돌려준다
    pub fn draw(&self, c: &mut Canvas<'_>, f: &Fonts<'_>) -> (usize, usize, usize, usize) {
        self.scene(c, f, None)
    }

    /// `keys` = 디스크 창이면 아래 키 줄과 알림 글
    pub(crate) fn scene(&self, c: &mut Canvas<'_>, f: &Fonts<'_>, keys: Option<(&[(&str, &str)], &str)>) -> (usize, usize, usize, usize) {
        let k = Scale::of(c.w, c.h);
        let mut d = Draw { c, f, k };
        let pose = self.pose();
        let (w, h) = (d.p(800), d.p(430));
        let r = Rect { x: d.c.w.saturating_sub(w) / 2, y: d.c.h.saturating_sub(h) / 2, w, h };
        d.card(r, 16, PANEL);
        let line = d.line();
        let title = match (self.mv, self.drive) {
            (None, _) => "디스크",
            (Some(Move::Unload), 0) => "드라이브 1에서 꺼내기",
            (Some(Move::Unload), _) => "드라이브 2에서 꺼내기",
            (Some(Move::Swap), 0) => "드라이브 1의 디스크 바꾸기",
            (Some(Move::Swap), _) => "드라이브 2의 디스크 바꾸기",
            (_, 0) => "드라이브 1에 넣기",
            _ => "드라이브 2에 넣기",
        };
        d.text(Face::Bold, r.x + d.p(22), r.y + d.p(12), d.p(30), title, 17, ACC, w - d.p(44));
        d.c.rect(r.x + d.p(16), r.y + d.p(48), w - d.p(32), line, LINE);
        let foot = r.y + h - d.p(36);
        match keys {
            Some((chips, note)) => {
                if !note.is_empty() {
                    d.text(Face::Regular, r.x + d.p(22), foot - d.p(24), d.p(22), note, 12, ACC, w - d.p(44));
                }
                d.chips((r.x + d.p(22), foot, w - d.p(44)), chips);
            }
            None => {
                d.text(Face::Regular, r.x + d.p(22), foot, d.p(24), "아무 키나 누르면 건너뜁니다", 12, FAINT, w - d.p(44));
            }
        }

        let (side, body) = (d.p(150), (d.p(256), d.p(104)));
        let body_y = r.y + d.p(56) + d.p(8) + side + d.p(8);
        let mids = [r.x + d.p(150), r.x + w - d.p(150)];
        for (i, &mid) in mids.iter().enumerate() {
            let mine = i == self.drive;
            let shown = match pose.disk {
                Some((n, _)) if mine => Some(n),
                _ => self.names[i],
            };
            d.drive(Drive { mid, y: body_y, size: body, n: i, door: if mine && self.mv.is_some() { pose.door } else if self.names[i].is_some() { 0 } else { 1000 }, led: mine && pose.led, name: shown, on: mine });
        }
        // 보관함: 날아가는 디스크는 제 자리 뒤쪽 것들과 앞쪽 것들 사이
        let bx = Rect { x: r.x + w / 2 - d.p(64), y: body_y + body.1 - d.p(150), w: d.p(128), h: d.p(150) };
        let out = [0, 1].map(|i| self.names[i].is_some() || (i == self.drive && pose.disk.is_some()));
        let above = (mids[self.drive] - side / 2, body_y - d.p(8) - side, side);
        let mut fly = None;
        match pose.disk {
            Some((name, Place::Fly(f))) => fly = Some((name, f, above)),
            Some((name, Place::Slide(f))) => {
                // 드라이브 입구 아래는 안 보임
                let slot = body_y + d.p(35);
                let top = above.1 + (slot - above.1) * f as usize / 1000;
                d.disk(&name, self.drive, self.protect[self.drive], (above.0, top, side), slot);
            }
            None => {}
        }
        d.case(bx, self.drive, self.protect[self.drive], out, fly);
        (r.x, r.y, w, h)
    }
}

struct Drive {
    mid: usize,
    y: usize,
    size: (usize, usize),
    n: usize,
    door: u32,
    led: bool,
    name: Option<Name>,
    on: bool,
}

impl Draw<'_, '_, '_> {
    /// `end` 위쪽만 보이는 사각형
    fn clipped(&mut self, x: usize, y: usize, w: usize, h: usize, end: usize, rgb: u32) {
        if end > y {
            self.c.rect(x, y, w, h.min(end - y), rgb);
        }
    }

    /// 5.25 인치 디스크. 이름표가 위, 헤드 구멍이 아래(먼저 들어가는 쪽). `end` 아래는 안 보인다
    fn disk(&mut self, name: &Name, n: usize, protect: bool, (x, y, side): (usize, usize, usize), end: usize) {
        let pc = |v: usize| side * v / 1000;
        let (cx, cy) = (x + side / 2, y + pc(560));
        // 가운데 구멍은 비쳐 보이고, 오른쪽 위에는 쓰기 홈
        let (hole, media) = (pc(98), pc(130));
        let (cut_y, cut_h, cut_w) = (y + pc(190), pc(75), pc(42));
        for row in y..(y + side).min(end) {
            let corner = pc(22).saturating_sub((row - y).min(y + side - 1 - row));
            let open = !protect && (cut_y..cut_y + cut_h).contains(&row);
            let (l, r) = (x + corner, x + side - corner - if open { cut_w } else { 0 });
            let half = |rad: usize| (rad * rad).checked_sub(row.abs_diff(cy) * row.abs_diff(cy)).map(usize::isqrt);
            let (hub, ring) = (half(hole), half(media));
            let from = hub.unwrap_or(0);
            if hub.is_some() {
                self.c.rect(l, row, cx - from - l, 1, JACKET);
                self.c.rect(cx + from, row, r - cx - from, 1, JACKET);
            } else {
                self.c.rect(l, row, r - l, 1, JACKET);
            }
            if let Some(v) = ring {
                self.c.rect(cx - v, row, v - from, 1, MEDIA);
                self.c.rect(cx + from, row, v - from, 1, MEDIA);
            }
        }
        let t = self.line();
        self.clipped(x + pc(22), y, side - pc(44), t, end, JACKET_HI);
        self.clipped(x, y + pc(22), t, side - pc(44), end, JACKET_HI);
        if protect {
            // 쓰기 금지 딱지
            self.clipped(x + side - pc(62), cut_y - pc(15), pc(62), cut_h + pc(30), end, 0xC9_CF_DC);
        }
        // 헤드 구멍 (둥근 끝), 위치 구멍, 아래 홈 두 개
        let (sw, top, bottom) = (pc(38), y + pc(740), y + pc(960));
        for row in top..bottom.min(end) {
            let edge = (row - top).min(bottom - 1 - row);
            let v = if edge < sw { (sw * sw - (sw - edge) * (sw - edge)).isqrt() } else { sw };
            self.c.rect(cx - v, row, 2 * v, 1, MEDIA);
        }
        self.clipped(cx + pc(150), cy - pc(90), pc(30), pc(30), end, MEDIA);
        for dx in [cx - pc(130), cx + pc(100)] {
            self.clipped(dx, y + side - pc(25), pc(30), pc(25), end, JACKET_HI);
        }
        // 이름표
        let (lx, ly, lw, lh) = (x + pc(70), y + pc(50), side * 4 / 5, pc(290));
        self.clipped(lx, ly, lw, lh, end, PAPER);
        self.clipped(lx, ly, lw, pc(70), end, BAND[n]);
        for j in 0..2 {
            self.clipped(lx + pc(40), ly + pc(205) + j * pc(45), lw - pc(80), t, end, PAPER_LINE);
        }
        let (ty, th) = (ly + pc(75), pc(120));
        if ty + th <= end {
            let s = name.leaf();
            let s = s.rsplit_once('.').map_or(s, |v| v.0);
            let max = lw - pc(60);
            let v = (side * 11 / self.p(150).max(1)).max(6);
            let tw = self.width(Face::Bold, s, v).min(max);
            self.text(Face::Bold, lx + (lw - tw) / 2, ty, th, s, v, ON_ACC, tw + 1);
        }
    }

    /// Disk II 드라이브 앞모습과 이름
    fn drive(&mut self, v: Drive) {
        let (w, h) = v.size;
        let (x, y) = (v.mid - w / 2, v.y);
        let line = self.line();
        self.c.rrect(x + self.p(3), y + self.p(6), w, h, self.p(8), SHADOW);
        self.c.boxed(x, y, w, h, self.p(8), line, CASE_HI, CASE);
        let m = self.p(7);
        let (fx, fy, fw, fh) = (x + m, y + m, w - 2 * m, h - 2 * m);
        self.c.rrect(fx, fy, fw, fh, self.p(4), FRONT);
        self.c.rect(fx + self.p(4), fy + line, fw - self.p(8), line, FRONT_HI);
        // 입구와 문: 열리면 위로 젖혀진다
        let (sy, sh) = (y + self.p(35), self.p(6));
        self.c.rrect(fx + self.p(10), sy, fw - self.p(20), sh, self.p(2), SLOT);
        let (dw, dx) = (self.p(76), v.mid - self.p(38));
        let full = self.p(26);
        let shut = full * (1000 - v.door as usize) / 1000;
        if shut > self.p(8) {
            self.c.rrect(dx, sy - self.p(3), dw, shut, self.p(3), DOOR_COLOR);
            self.c.rect(dx + self.p(6), sy + shut - self.p(7), dw - self.p(12), line, BOX_EDGE);
        } else {
            let up = self.p(12) * v.door as usize / 1000;
            self.c.rrect(dx, sy - self.p(2) - up, dw, up + self.p(2), self.p(2), DOOR_COLOR);
            self.c.rect(dx + self.p(4), sy - self.p(2) - up, dw - self.p(8), line, BOX_EDGE);
        }
        // 여섯 색 줄, 글자, 불
        let by = y + h - self.p(34);
        for (i, &col) in STRIPES.iter().enumerate() {
            self.c.rect(fx + self.p(12), by + self.p(1) + i * self.p(3), self.p(12), self.p(3), col);
        }
        self.text(Face::Bold, fx + self.p(30), by, self.p(20), "disk II", 13, PAPER, self.p(60));
        let (lx, l) = (fx + fw - self.p(22), self.p(9));
        self.c.rrect(lx, by + self.p(6), l, l, l / 2, if v.led { LED } else { LED_OFF });
        let tw = self.width(Face::Semi, "IN USE", 9);
        self.text(Face::Semi, lx - self.p(6) - tw, by, self.p(21), "IN USE", 9, FAINT, tw + self.p(1));
        // 이름표
        let label = if v.n == 0 { "드라이브 1" } else { "드라이브 2" };
        let ny = y + h + self.p(8);
        let lw = self.width(Face::Semi, label, 13);
        self.text(Face::Semi, v.mid - lw / 2, ny, self.p(20), label, 13, if v.on { ACC } else { TEXT }, lw + self.p(2));
        let name = v.name.as_ref().map_or("비어 있음", Name::leaf);
        let nw = self.width(Face::Regular, name, 11).min(w);
        self.text(Face::Regular, v.mid - nw / 2, ny + self.p(20), self.p(16), name, 11, MUTED, nw + 1);
    }

    /// 가운데 보관함. `out` = 드라이브 1·2 의 디스크가 나와 있는지, `fly` = 오가는 디스크 (이름, 0~1000, 드라이브 위 자리)
    fn case(&mut self, b: Rect, n: usize, protect: bool, out: [bool; 2], fly: Option<(Name, u32, (usize, usize, usize))>) {
        let line = self.line();
        // 뒤로 젖힌 뚜껑
        let lid = self.p(34);
        for r in 0..lid {
            let inset = self.p(3) + (lid - r) * self.p(5) / lid;
            self.c.rect(b.x + inset, b.y + self.p(10) - self.p(10).min(b.y) + r, b.w - 2 * inset, 1, if r == 0 { BOX_EDGE } else { CHIP });
        }
        self.c.rrect(b.x, b.y + self.p(30), b.w, b.h - self.p(30), self.p(7), BOX_BACK);
        let wall = b.y + b.h - self.p(46);
        let (sx, sw, pitch) = (b.x + self.p(9), b.w - self.p(18), self.p(7));
        let top = |s: &Self, j: usize| wall - s.p(16) - j * pitch;
        let mut flown = fly.is_none();
        for j in (0..BOX_N).rev() {
            let at = BOX_AT.iter().position(|&s| s == j);
            if let (Some((name, f, above)), false) = (fly, flown)
                && (at == Some(n) || j < BOX_AT[n])
            {
                let from = (sx, top(self, BOX_AT[n]), sw);
                let mix = |a: usize, z: usize| (a * (1000 - f as usize) + z * f as usize) / 1000;
                let lift = self.p(40) * (4 * f * (1000 - f) / 1000) as usize / 1000;
                let place = (mix(from.0, above.0), mix(from.1, above.1).saturating_sub(lift), mix(from.2, above.2));
                self.disk(&name, n, protect, place, b.y + b.h);
                flown = true;
            }
            if at.is_some_and(|d| out[d]) {
                continue;
            }
            let y = top(self, j);
            let band = at.map_or(BOX_COLORS[j % BOX_COLORS.len()], |d| BAND[d]);
            self.c.rect(sx, y, sw, wall + self.p(4) - y, JACKET);
            self.c.rect(sx, y, sw, line, JACKET_HI);
            self.c.rect(sx + sw / 10, y + self.p(2), sw * 4 / 5, self.p(3), band);
        }
        // 앞벽과 이름
        self.c.rrect(b.x - self.p(2), wall, b.w + self.p(4), b.y + b.h - wall, self.p(7), BOX_FRONT);
        self.c.rect(b.x + self.p(6), wall + self.p(2), b.w - self.p(12), line, BOX_EDGE);
        let tw = self.width(Face::Semi, "디스크 보관함", 11);
        self.text(Face::Semi, b.x + (b.w - tw) / 2, wall + self.p(12), self.p(20), "디스크 보관함", 11, TEXT, tw + 1);
    }
}

/// 시험 그림을 `A2_MENU_PPM` 폴더에 남긴다
#[cfg(test)]
pub(crate) fn ppm(name: &str, px: &[u32], w: usize, h: usize) {
    if let Ok(dir) = std::env::var("A2_MENU_PPM") {
        let mut out = format!("P6 {w} {h} 255\n").into_bytes();
        out.extend(px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
        std::fs::write(format!("{dir}/{name}_{w}x{h}.ppm"), out).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_in_order_and_ends() {
        let (a, b) = (Name::new("a.dsk"), Name::new("GAMES/b.dsk"));
        let mut m = DiskAnim::new();
        assert!(!m.play(0, None, [None, b], [false; 2], false));
        assert_eq!(m.step(5), Step::Idle);
        assert!(m.play(0, a, [b, None], [false; 2], true));
        let (mut seen, mut doors) = (Vec::new(), Vec::new());
        let mut now = 1000;
        while m.step(now) == Step::Moving {
            let p = m.pose();
            if let Some((n, place)) = p.disk {
                let key = (n.leaf().to_string(), matches!(place, Place::Fly(_)));
                if seen.last() != Some(&key) {
                    seen.push(key);
                }
            }
            doors.push(p.door);
            now += 16;
        }
        let s = |n: &str, f| (n.to_string(), f);
        assert_eq!(seen, [s("a.dsk", false), s("a.dsk", true), s("b.dsk", true), s("b.dsk", false)]);
        assert!(doors[0] == 0 && doors.contains(&1000) && doors.last() == Some(&0));
        assert!(!m.active() && now - 1000 < 3200);
        // 건너뛰기는 다음 걸음에 끝나고 부팅 여부가 남는다
        assert!(m.play(1, None, [None, a], [false; 2], true));
        assert_eq!(m.step(50_000), Step::Moving);
        m.skip();
        assert_eq!((m.step(50_016), m.step(50_032)), (Step::Done(true), Step::Idle));
    }

    /// 모든 순간을 여러 화면 크기에서 그려도 넘치지 않는다
    #[test]
    fn draws_every_moment() {
        let mut store = vec![0u8; crate::uifont::need()];
        let f = Fonts::unpack(&mut store).expect("글꼴");
        let (a, b) = (Name::new("Mystery House.dsk"), Name::new("GAMES/아주 긴 이름의 디스크 이미지 파일입니다.dsk"));
        for (w, h) in [(640usize, 480usize), (1280, 800), (1920, 1080)] {
            for (drive, old, names, wp) in [(0, None, [a, b], [false, true]), (1, b, [a, None], [false, true]), (0, a, [b, None], [false; 2])] {
                let mut m = DiskAnim::new();
                m.play(drive, old, names, wp, false);
                let mut now = 0;
                while m.step(now) == Step::Moving {
                    let mut px = vec![0x00_20_40u32; w * h];
                    let (x, y, dw, dh) = m.draw(&mut Canvas { px: &mut px, w, h }, &f);
                    assert!(x + dw <= w && y + dh <= h);
                    if w == 1280 {
                        ppm(&format!("anim{}_{now:04}", drive + usize::from(old.is_some())), &px, w, h);
                    }
                    now += if w == 1280 { 200 } else { 97 };
                }
            }
        }
    }
}
