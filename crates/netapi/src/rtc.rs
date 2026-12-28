// made in Kim.T.W. 수정일 : 2026-12-26
//! RTC (RP5C01, 포트 B4h·B5h) — D2. 정답지: 9.0.23 `msx.c` 의 `msx_rtc_secs`·`msx_rtc_set`·`rtc_time`·`rtc_fields`·
//! `rtc_read`·`rtc_write`·`ior_rtc`·`iow_rtc`.
//!
//! 시각 = PC 시계(`set`, 없으면 2026-10-01 0시) + 에뮬레이션 시간(Z80 3579545 Hz 기준) + MSX 가 바꾼 만큼(`delta`).
//! 블록 0 = 시계(읽을 때마다 계산), 블록 1~3 = RAM 4비트 × 13 (블록 1 의 11번 = 윤년 카운터 = 연도 % 4).
//! 기종에 RTC 가 없으면(`on = false`) 읽기 FFh, 쓰기는 레지스터 고르기(B4h)만.

const MDAYS: [u8; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
/// 2026-10-01 0시 (1980-01-01 부터 초)
const BASE: u32 = 1_475_280_000;

use msx_types::Cycles;

fn leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// 9.0.23 `msx_rtc_secs`: 날짜·시각 → 1980-01-01 0시부터 초 (범위 밖은 끝값으로)
pub fn secs(y: i32, mo: i32, d: i32, h: i32, mi: i32, s: i32) -> u32 {
    let y = y.max(1980);
    let mo = mo.clamp(1, 12);
    let d = d.max(1);
    let mut days: u32 = 0;
    for yy in 1980..y {
        days += if leap(yy) { 366 } else { 365 };
    }
    for m in 1..mo {
        days += u32::from(MDAYS[(m - 1) as usize]) + u32::from(m == 2 && leap(y));
    }
    days += (d - 1) as u32;
    days.wrapping_mul(86400)
        .wrapping_add((h as u32).wrapping_mul(3600))
        .wrapping_add((mi as u32).wrapping_mul(60))
        .wrapping_add(s as u32)
}

/// 9.0.23 `rtc_fields`: 초 → 13 칸 (초 1·10, 분 1·10, 시 1·10, 요일, 일 1·10, 월 1·10, 연 1·10)
fn fields(t: u32) -> [u8; 13] {
    let sec = t % 60;
    let min = t / 60 % 60;
    let hour = t / 3600 % 24;
    let mut days = t / 86400;
    let wd = (2 + days) % 7; // 1980-01-01 = 화요일 (일요일 = 0)
    let mut y = 1980;
    while days >= if leap(y) { 366 } else { 365 } {
        days -= if leap(y) { 366 } else { 365 };
        y += 1;
    }
    let mut mo = 0usize;
    while days >= u32::from(MDAYS[mo]) + u32::from(mo == 1 && leap(y)) {
        days -= u32::from(MDAYS[mo]) + u32::from(mo == 1 && leap(y));
        mo += 1;
    }
    let day = days + 1;
    let yr = ((y - 1980) % 100) as u32;
    let mo = mo as u32 + 1;
    [sec % 10, sec / 10, min % 10, min / 10, hour % 10, hour / 10, wd, day % 10, day / 10, mo % 10, mo / 10, yr % 10, yr / 10].map(|v| v as u8)
}

/// RTC 상태 (9.0.23 `MSX` 의 `rtc_*` 칸)
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rtc {
    /// 기종에 있음 (9.0.23 `rtc_on = V99x8 || [CMOS] Enable CMOS`)
    pub on: bool,
    pub sel: u8,
    pub mode: u8,
    /// [블록][레지스터] (블록 0 = 쓰는 중인 시계 값)
    pub regs: [[u8; 13]; 4],
    /// PC 시계 (0 = 없음)
    pub now: u32,
    /// `now` 를 정한 CPU 시각 (상태 파일 기록은 u64 와 같은 바이트)
    pub reference: Cycles,
    /// MSX 가 바꾼 만큼 (초)
    pub delta: i32,
    /// 마지막으로 시계 칸에 쓴 CPU 시각 (0 = 아직 안 씀)
    pub wlast: Cycles,
}

impl Rtc {
    /// 9.0.23 `msx_rtc_set`: PC 시계를 `secs` 로 (지금 CPU 시각 `cycles` 기준)
    pub fn set(&mut self, secs: u32, cycles: Cycles) {
        self.now = secs;
        self.reference = cycles;
    }

    /// 9.0.23 `fe.c rtc_sync`: PC 시계 `pc`(초, [`secs`])를 MSX RTC 에. `force` 가 아니면 PC 시계 밖의 시계 값(MSX 에서 바꾼 만큼은 뺀)이 1초 넘게 어긋났을 때만 맞춤(멈춤·속도 조절 뒤)
    pub fn sync_pc(&mut self, pc: u32, cycles: Cycles, force: bool) {
        let el = if cycles >= self.reference { (cycles - self.reference).whole_secs() as u32 } else { 0 };
        let cur = self.now.wrapping_add(el);
        let d = pc.wrapping_sub(cur) as i32;
        if force || self.now == 0 || !(-1..=1).contains(&d) {
            self.set(pc, cycles);
        }
    }

    /// 9.0.23 `rtc_time`
    pub fn time(&self, cycles: Cycles) -> u32 {
        let base = if self.now != 0 { self.now } else { BASE };
        let el = if cycles >= self.reference { (cycles - self.reference).whole_secs() } else { 0 };
        base.wrapping_add(el as u32).wrapping_add(self.delta as u32)
    }

    fn read(&self, cycles: Cycles) -> u8 {
        let blk = usize::from(self.mode & 3);
        let r = usize::from(self.sel);
        if r >= 13 {
            return 0xF0 | if r == 13 { self.mode } else { 0x0F };
        }
        if blk == 1 && r == 11 {
            let v = fields(self.time(cycles));
            return 0xF0 | ((v[12] * 10 + v[11]) & 3);
        }
        if blk != 0 {
            return 0xF0 | (self.regs[blk][r] & 0x0F);
        }
        0xF0 | fields(self.time(cycles))[r]
    }

    fn write(&mut self, v: u8, cycles: Cycles) {
        let r = usize::from(self.sel);
        if r == 13 {
            self.mode = v & 0x0F;
        } else if r < 13 && self.mode & 3 != 0 {
            self.regs[usize::from(self.mode & 3)][r] = v & 0x0F;
        } else if r < 13 && r != 6 {
            // 블록 0: MSX 가 시각·날짜를 바꿈 → 그만큼 어긋남으로 기억
            let t = self.time(cycles);
            if self.wlast == Cycles::ZERO || cycles - self.wlast > Cycles::from_secs(1) {
                self.regs[0] = fields(t); // 새로 쓰기 시작: 지금 값부터
            }
            self.wlast = cycles;
            self.regs[0][r] = v & 0x0F;
            let f = self.regs[0].map(i32::from);
            let (sec, min, hour) = (f[1] * 10 + f[0], f[3] * 10 + f[2], f[5] * 10 + f[4]);
            let (day, mon, yr) = (f[8] * 10 + f[7], f[10] * 10 + f[9], f[12] * 10 + f[11]);
            if sec > 59 || min > 59 || hour > 23 || !(1..=31).contains(&day) || !(1..=12).contains(&mon) {
                return; // 쓰는 중간의 값
            }
            let nt = secs(1980 + yr, mon, day, hour, min, sec);
            self.delta = self.delta.wrapping_add(nt.wrapping_sub(t) as i32);
        }
    }

    /// 9.0.23 `ior_rtc`: B5h 만 (B4h 읽기는 사슬에 안 걸림)
    pub fn io_read(&self, port: u8, cycles: Cycles) -> Option<u8> {
        (port == 0xB5).then(|| if self.on { self.read(cycles) } else { 0xFF })
    }

    /// 9.0.23 `iow_rtc` (늘 처리함)
    pub fn io_write(&mut self, port: u8, v: u8, cycles: Cycles) {
        if port == 0xB4 {
            self.sel = v & 0x0F;
        } else if self.on {
            self.write(v, cycles);
        }
    }
}


impl msx_state::Field for Rtc {
    fn st(&mut self, v: &mut dyn msx_state::Visit, name: &str) {
        v.enter(name);
        msx_state::st_fields!(v, self; on, sel, mode, regs, now, reference, delta, wlast);
        v.leave();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rd(r: &mut Rtc, reg: u8, t: u64) -> u8 {
        let t = Cycles::new(t);
        r.io_write(0xB4, reg, t);
        r.io_read(0xB5, t).unwrap()
    }

    /// 시험 줄을 짧게: 맨 정수 시각으로 쓰기
    fn wr(r: &mut Rtc, port: u8, v: u8, t: u64) {
        r.io_write(port, v, Cycles::new(t));
    }

    /// 시험 줄을 짧게: 맨 정수 시각으로 읽기
    fn get(r: &Rtc, port: u8, t: u64) -> Option<u8> {
        r.io_read(port, Cycles::new(t))
    }

    /// `fe.c rtc_sync` 규칙: 처음(PC 시계 없음)엔 맞추고, 그 뒤엔 1초 넘게 어긋날 때(또는 force)만
    #[test]
    fn sync_pc_sets_only_when_off_by_more_than_a_second() {
        let mut r = Rtc { on: true, ..Rtc::default() };
        let pc = secs(2027, 3, 4, 5, 6, 7);
        r.sync_pc(pc, Cycles::ZERO, false);
        assert_eq!((r.now, r.reference), (pc, Cycles::ZERO), "처음에는 맞춤");
        // 10 초 뒤 PC 시계도 10 초 갔다면(어긋남 0) 안 건드림
        let t = Cycles::from_secs(10);
        let t5 = t + Cycles::new(5);
        r.sync_pc(pc + 10, t, false);
        assert_eq!((r.now, r.reference), (pc, Cycles::ZERO));
        // 1 초 어긋남은 허용, 2 초 어긋나면 맞춤
        r.sync_pc(pc + 11, t, false);
        assert_eq!(r.reference, Cycles::ZERO, "1 초 차이는 그대로");
        r.sync_pc(pc + 12, t, false);
        assert_eq!((r.now, r.reference), (pc + 12, t), "2 초 어긋남 → 맞춤");
        // force 는 늘 맞춤
        r.sync_pc(pc + 12, t5, true);
        assert_eq!(r.reference, t5);
        // MSX 가 바꾼 만큼(delta)은 PC 비교에 안 들어감
        r.delta = 3600;
        r.sync_pc(pc + 12, t5, false);
        assert_eq!(r.reference, t5, "delta 는 무시하고 PC 시계와 맞음");
    }

    #[test]
    fn base_time_is_2026_10_01_thursday() {
        assert_eq!(secs(2026, 10, 1, 0, 0, 0), BASE);
        let mut r = Rtc { on: true, ..Rtc::default() };
        // 연 46 (2026-1980), 월 10, 일 01, 목요일(4), 0시 0분 0초
        let v: [u8; 13] = core::array::from_fn(|i| rd(&mut r, i as u8, 0) & 0x0F);
        assert_eq!(v, [0, 0, 0, 0, 0, 0, 4, 1, 0, 0, 1, 6, 4]);
        // 61 초 + 조금 뒤
        let t = Cycles::from_secs(61).get() + 100;
        assert_eq!(rd(&mut r, 0, t) & 0x0F, 1);
        assert_eq!(rd(&mut r, 2, t) & 0x0F, 1);
        assert_eq!(rd(&mut r, 13, t), 0xF0);
        assert_eq!(rd(&mut r, 14, t), 0xFF);
    }

    #[test]
    fn ram_blocks_leap_counter_and_off() {
        let mut r = Rtc { on: true, ..Rtc::default() };
        wr(&mut r, 0xB4, 13, 0);
        wr(&mut r, 0xB5, 0x02, 0); // 블록 2
        wr(&mut r, 0xB4, 5, 0);
        wr(&mut r, 0xB5, 0xA7, 0);
        assert_eq!(get(&r, 0xB5, 0), Some(0xF7));
        wr(&mut r, 0xB4, 13, 0);
        wr(&mut r, 0xB5, 0x01, 0); // 블록 1: 11번 = 윤년 카운터 (2026 → 46 % 4 = 2)
        assert_eq!(rd(&mut r, 11, 0), 0xF2);
        assert_eq!(get(&r, 0xB4, 0), None);
        let mut off = Rtc::default();
        wr(&mut off, 0xB4, 3, 0);
        wr(&mut off, 0xB5, 9, 0);
        assert_eq!(get(&off, 0xB5, 0), Some(0xFF));
        assert_eq!((off.sel, off.regs), (3, [[0; 13]; 4]));
    }

    #[test]
    fn msx_sets_clock_by_delta() {
        let mut r = Rtc { on: true, ..Rtc::default() };
        // 시(1의 자리)를 5 로: 2026-10-01 05:00:00 → 어긋남 +5 시간
        wr(&mut r, 0xB4, 4, 1000);
        wr(&mut r, 0xB5, 5, 1000);
        assert_eq!(r.delta, 5 * 3600);
        assert_eq!(rd(&mut r, 4, 2000) & 0x0F, 5);
        // 1 초 안에 이어 쓰면 기억한 칸에 이어서 (분 10의 자리 = 3)
        wr(&mut r, 0xB4, 3, 3000);
        wr(&mut r, 0xB5, 3, 3000);
        assert_eq!(r.delta, 5 * 3600 + 30 * 60);
    }
}
