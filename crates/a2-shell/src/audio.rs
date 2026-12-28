// made in Kim.T.W. 수정일 : 2026-12-26
//! 소리 출력 단계 — 9.0.23 `kernel/hda.c` `hda_write2` 의 계산 부분 + `sndrs.h`(속도 맞춤·부드러운 자르기) + `sndlat.c`(목표 지연) (S1c).
//!
//! 프레임마다 MSX 소리(48 kHz 모노 약 800 샘플)를 HDA 링(스테레오 8192 프레임)에 쓴다:
//! 재생 위치와 쓴 자리 사이(지연)를 목표(33 ms)에 맞게 — 모자라면 앞으로 건너뛰고 무음, 목표 지연을 늘림 / 넘치면 나머지 버림·목표를 줄임 /
//! 그 사이의 작은 차이는 선형 보간으로 속도를 ±0.5 % 안에서 천천히 맞춤(음 떨림 없게). 직류 제거, 음량(기본 70 → ×1.4), HDMI 는 ×2, 부드러운 자르기.
//! 하드웨어는 [`AudioOut`] 로만 닿는다(호스트 시험에서는 가짜 장치).

pub const RING_FRAMES: i32 = 8192;
pub const TARGET_LAT: i32 = 1600;
const LOW_LAT: i32 = 400;
const SNDLAT_STEP: i32 = 400;
/// 모자람 없이 이만큼(프레임, 10 초) 지나면 목표 지연을 이만큼(샘플, ≈6.7 ms) 되돌린다 — 부팅 때 파일 읽기로 모자람이 나도 곡 내내 늦지 않게 (2026-12-15, 전엔 20 초에 160)
const SNDLAT_DOWN_FRAMES: i32 = 600;
const SNDLAT_DOWN_STEP: i32 = 320;
const SNDLAT_UP_STEP: i32 = 800;
const SNDLAT_OLD_MAX: i32 = 5000;
const SNDLAT_FRAME_NOMINAL: i32 = 800;
const SNDLAT_SAFETY: i32 = 480;
const SNDLAT_OVER_MARGIN: i32 = 256;
const SNDRS_KNEE: i32 = 23000;
/// 재생 위치 뒤로 이만큼(프레임, ≈5 ms)은 비우지 않는다 — 위치 보고가 실제 재생보다 앞설 수 있음
const CLR_GUARD: i32 = 256;

/// 출력 장치 (HDA)
pub trait AudioOut {
    /// 재생 위치 날값 (바이트)
    fn raw_pos(&self) -> u32;
    /// 스트림이 돌고 FIFO 준비됨 (위치만 멈춘 장치 판별)
    fn running(&self) -> bool;
    /// 다시 열기 (위치가 멈췄을 때)
    fn reopen(&mut self) -> bool;
    /// 디지털(HDMI·DP) 출력 — 2 배
    fn digital(&self) -> bool;
    /// 링 (스테레오 16비트 × RING_FRAMES)
    fn ring(&mut self) -> &mut [i16];
    /// 링 프레임 [first, first+count) 를 장치가 볼 수 있게
    fn flush(&mut self, first: usize, count: usize);
    /// 헤드폰 감지 등 (약 0.5 초마다)
    fn poll(&mut self);
}

/// 링 전체를 무음으로 — 화면 위 메뉴가 열려 기계가 멈춘 동안 장치가 링을 되풀이해 마지막 소리가 계속 나지 않게.
/// (9.0.23 `play_audio` 는 멈춘 동안 프레임마다 무음을 쓴다. R 의 메뉴 고리는 소리를 안 쓰므로 열 때 한 번 비운다 — 들리는 결과는 같음.)
pub fn silence_ring<D: AudioOut>(dev: &mut D) {
    let r = dev.ring();
    r.fill(0);
    let frames = r.len() / 2;
    dev.flush(0, frames);
}

/// 소리 장치를 바꿀 때 앞 장치 링에서 줄여 끄는 길이 (프레임, 48 kHz 에서 10 ms)
pub const SWITCH_FADE: i32 = 480;

/// 앞 장치의 링을 끈다 (실행 중 출력 전환 — `sndsel::Switch::switch_to`): 재생 위치 바로 뒤 [`CLR_GUARD`] 는 그대로 두고(이미 나가는 중일 수 있음),
/// 그다음 [`SWITCH_FADE`] 프레임은 점점 작게, 나머지는 0. 딱 소리 없이 끊기고 지난 바퀴 소리가 되풀이되지 않는다. 기다리지 않는다.
pub fn fade_out_ring<D: AudioOut>(dev: &mut D) {
    let pos = (dev.raw_pos() / 4) as i32;
    let r = dev.ring();
    let frames = (r.len() / 2) as i32;
    if frames == 0 {
        return;
    }
    let start = pos + CLR_GUARD;
    for k in 0..frames - CLR_GUARD.min(frames) {
        let q = ((start + k).rem_euclid(frames) * 2) as usize;
        if k < SWITCH_FADE {
            let g = SWITCH_FADE - k;
            r[q] = (i32::from(r[q]) * g / SWITCH_FADE) as i16;
            r[q + 1] = (i32::from(r[q + 1]) * g / SWITCH_FADE) as i16;
        } else {
            r[q] = 0;
            r[q + 1] = 0;
        }
    }
    dev.flush(0, frames as usize);
}

fn sndlat_max_target(ring: i32) -> i32 {
    (ring - SNDLAT_OVER_MARGIN - SNDLAT_FRAME_NOMINAL - SNDLAT_SAFETY).min(SNDLAT_OLD_MAX)
}
fn sndlat_after_underrun(target: i32, ring: i32) -> i32 {
    let cap = sndlat_max_target(ring);
    if target >= cap {
        return target.min(cap);
    }
    (target + SNDLAT_UP_STEP).min(cap)
}
fn sndlat_after_overflow(target: i32, base: i32) -> i32 {
    (target - SNDLAT_STEP).max(base)
}

/// 출력 직전 부드러운 한계 (23000 까지 그대로, 그 위는 32767 로 점근) — 9.0.23 `sndrs_soft`
pub fn soft(s: i32) -> i32 {
    let a = s.abs();
    if a <= SNDRS_KNEE {
        return s;
    }
    let r = 32767 - SNDRS_KNEE;
    let over = (a - SNDRS_KNEE).min(0x3FFF_FFFF / 2);
    let o = SNDRS_KNEE + (i64::from(r) * i64::from(over) / i64::from(over + r)) as i32;
    if s < 0 { -o } else { o }
}

/// 직류 제거기 한 채널 — 1차 고역 통과 `y = x − 앞x + y·(1 − 2⁻¹²)`, 차단 약 1.9 Hz (48 kHz).
/// 9.0.23 은 `y·255/256`(약 30 Hz)이라 베이스가 깎이고 PSG 로 내는 샘플(목소리·드럼)의 평평한 부분이 5 ms 안에 처졌다.
/// 이것은 20 Hz 에서도 0.05 dB 안쪽, 50 Hz 네모파의 평평한 부분도 10 ms 동안 11 % 만 처진다. 상태는 Q16 이라 정수로 잘라 생기는 오차가 쌓이지 않는다.
#[derive(Clone, Copy, Default)]
pub struct DcBlock {
    x: i32,
    y: i64,
}

impl DcBlock {
    const SHIFT: u32 = 12;

    pub fn step(&mut self, x: i32) -> i32 {
        self.y += (i64::from(x) - i64::from(self.x)) << 16;
        self.y -= self.y >> Self::SHIFT;
        self.x = x;
        ((self.y + (1 << 15)) >> 16) as i32
    }
}

/// 속도 맞춤 상태 (9.0.23 `SndRs`)
#[derive(Clone, Copy)]
struct Rs {
    p: u32,
    prev_l: i32,
    prev_r: i32,
    d_avg: i32,
    init: bool,
}

impl Rs {
    fn new(target: i32) -> Self {
        Self {
            p: 0,
            prev_l: 0,
            prev_r: 0,
            d_avg: target,
            init: false,
        }
    }
    /// 9.0.23 `sndrs_step` (기본 루틴): 지연 평균이 목표보다 많으면 빨리 먹음, ±0.5 %
    fn step(&mut self, d: i32, target: i32) -> i32 {
        self.d_avg += (d - self.d_avg) / 16;
        let err = self.d_avg - target;
        let adj = ((i64::from(err) * 65536 / (48000 * 4)) as i32).clamp(-327, 327);
        65536 + adj
    }
    /// 9.0.23 `sndrs_run`: 왼쪽 `l`·오른쪽 `r`(길이 같음, 모노면 같은 조각)를 같은 `step` 걸음으로 읽어 `out_l`·`out_r` 에. 쓴 개수.
    fn run<T: Copy + Into<i32>>(
        &mut self,
        l: &[T],
        r: &[T],
        step: i32,
        out_l: &mut [i32],
        out_r: &mut [i32],
    ) -> usize {
        let n = l.len().min(r.len());
        if !self.init {
            self.init = true;
            self.prev_l = if n > 0 { l[0].into() } else { 0 };
            self.prev_r = if n > 0 { r[0].into() } else { 0 };
        }
        let mut o = 0;
        let cap = out_l.len().min(out_r.len());
        while o < cap {
            let i = (self.p >> 16) as usize;
            let f = i64::from(self.p & 0xFFFF);
            if i >= n {
                break;
            }
            let (al, ar) = if i > 0 {
                (l[i - 1].into(), r[i - 1].into())
            } else {
                (self.prev_l, self.prev_r)
            };
            let (bl, br): (i32, i32) = (l[i].into(), r[i].into());
            out_l[o] = al + ((i64::from(bl - al) * f) >> 16) as i32;
            out_r[o] = ar + ((i64::from(br - ar) * f) >> 16) as i32;
            o += 1;
            self.p = self.p.wrapping_add(step as u32);
        }
        if (self.p >> 16) as usize >= n {
            self.p = self.p.wrapping_sub((n as u32) << 16);
            if n > 0 {
                self.prev_l = l[n - 1].into();
                self.prev_r = r[n - 1].into();
            }
        }
        o
    }
}

/// 링 쓰기 상태 (9.0.23 `hda.c` 의 전역 상태들)
pub struct Writer {
    wpos: i32,
    tgt_lat: i32,
    ok_frames: i32,
    prev_pos: i32,
    prev_q: i32,
    rs: Rs,
    /// 직류 제거 (왼쪽·오른쪽)
    dc: [DcBlock; 2],
    /// 노트북 스피커 보정 세기 0 끔 (부르는 쪽이 내장 스피커일 때만 켬) 과 그 필터 상태
    pub speaker_fix: u8,
    fx: crate::spkfx::SpkFx,
    stall_frames: i32,
    last_raw: i64,
    recoveries: i32,
    est_pos: i32,
    /// 첫 쓰기에서 쓸 자리를 그때의 재생 위치에 맞춘다 (장치가 먼저 돌고 있던 USB 오디오·virtio-snd 용 — HDA 는 9.0.23 과 같게 켜지 않음)
    center_first: bool,
    /// [`Writer::gate`] 가 소리를 끊어 둔 중
    gated: bool,
    /// 링에서 "이미 재생이 지나가 0 으로 비운" 구간의 끝 (다음에 비울 첫 프레임, −1 = 아직 모름)
    clr: i32,
    /// 위치를 추정으로 (장치가 위치를 안 알려 줌)
    pub estimated: bool,
    /// 모자람(건너뜀)·넘침(버림)·자르기 횟수 — 소리 끊김 계수 (S1d)
    pub under: u32,
    pub over: u32,
    pub clip: u32,
    pub peak: i32,
    /// 링에 쓴 소리의 가장 큰 크기 (시험판 10 초 줄이 읽고 0 으로) · 들어온 소리(믹서 전, 넓은 값)의 가장 큰 크기 · 곱한 크기(마스터, 끔이면 0)
    pub peak_win: i32,
    pub in_peak_win: i32,
    pub gain_last: i32,
    /// 쓴 횟수(프레임), 처음 8 번 모자람이 난 쓰기 번호 — 끊김이 언제 나는지
    pub writes: u32,
    pub under_at: [u32; 8],
    /// 장치가 가져간(재생 위치가 나아간) 프레임 합 — 장치 재생 속도 재기
    pub consumed: u64,
    /// 진단(시험판 10 초 줄): 쓰기 때마다 링에 쌓여 있던 양(프레임)의 가장 작은·가장 큰 값, 합, 횟수 — [`Writer::lat_take`]
    lat_min: i32,
    lat_max: i32,
    lat_sum: i64,
    lat_n: u32,
    last_q: i32,
    /// 장치를 바꾼 뒤 남은 키워 올리기 프레임 ([`Writer::switched`], 0 = 끝)
    fade_in: i32,
}

impl Writer {
    /// `estimated` = 장치가 처음부터 위치를 안 알려 줌
    pub fn new(estimated: bool) -> Self {
        Self {
            wpos: TARGET_LAT,
            tgt_lat: TARGET_LAT,
            ok_frames: 0,
            prev_pos: -1,
            prev_q: 0,
            rs: Rs::new(TARGET_LAT),
            dc: [DcBlock::default(); 2],
            speaker_fix: 0,
            fx: crate::spkfx::SpkFx::default(),
            stall_frames: 0,
            last_raw: -1,
            recoveries: 0,
            est_pos: 0,
            center_first: false,
            gated: false,
            clr: -1,
            estimated,
            under: 0,
            over: 0,
            clip: 0,
            peak: 0,
            peak_win: 0,
            in_peak_win: 0,
            gain_last: 0,
            writes: 0,
            under_at: [0; 8],
            consumed: 0,
            lat_min: i32::MAX,
            lat_max: 0,
            lat_sum: 0,
            lat_n: 0,
            last_q: 0,
            fade_in: 0,
        }
    }

    /// 소리 장치를 바꾼 뒤(실행 중 HDA ↔ USB) 부른다: 새 장치의 재생 위치에 자리를 새로 맞추고(다음 쓰기에서 위치 + 목표 지연),
    /// 위치 멈춤·다시 열기 기록을 지우고, 첫 [`SWITCH_FADE`] 프레임은 0 에서 키워 올린다(딱 소리 없이). 모자람으로 세지 않는다.
    /// `estimated` = 새 장치가 위치를 안 알려 줌(HDA 의 `pos_estimated`). 스피커 보정 필터 상태도 새로.
    pub fn switched(&mut self, estimated: bool) {
        self.estimated = estimated;
        self.est_pos = 0;
        self.wpos = TARGET_LAT;
        self.tgt_lat = TARGET_LAT;
        self.ok_frames = 0;
        self.rs = Rs::new(TARGET_LAT);
        self.fx = crate::spkfx::SpkFx::default();
        self.stall_frames = 0;
        self.recoveries = 0;
        self.clr = -1;
        self.prev_pos = -1;
        self.prev_q = 0;
        self.last_raw = -1;
        self.center_first = true;
        self.fade_in = SWITCH_FADE;
    }

    /// 지난번 뒤 쓰기 때마다 링에 쌓여 있던 양 (가장 작은, 가장 큰, 평균: 프레임 = 48 kHz 에서 샘플, 쓴 횟수)을 돌려주고 지운다 — 소리가 얼마나 늦게 나가는지 (시험판 로그)
    pub fn lat_take(&mut self) -> (i32, i32, i32, u32) {
        let n = self.lat_n;
        let r = if n == 0 { (0, 0, 0, 0) } else { (self.lat_min, self.lat_max, (self.lat_sum / i64::from(n)) as i32, n) };
        self.lat_min = i32::MAX;
        self.lat_max = 0;
        self.lat_sum = 0;
        self.lat_n = 0;
        r
    }

    /// 첫 쓰기에서 쓸 자리를 그때의 재생 위치 + 목표 지연에 맞추게 한다. 장치가 쓰기 전부터 돌고 있어 첫 위치가 0 이 아닌 백엔드(USB 오디오·virtio-snd)가 쓴다 —
    /// 안 맞추면 처음 몇 초 동안 "넘침"으로 소리를 버리며 천천히 맞춰진다. 첫 위치가 0 이면 결과가 같다(HDA 는 9.0.23 과 같게 쓰지 않음).
    pub fn center_on_first_write(&mut self) {
        self.center_first = true;
    }

    /// **일부러** 멈췄다 돌아온 뒤(파일 읽기·쓰기 등, 링을 비우고 멈춤) 부른다: 다음 쓰기에서 지금 재생 위치 + 목표 지연으로 자리만 다시 맞춘다.
    /// 부르지 않으면 모자람으로 세어 목표 지연이 늘고(한 번에 +16.7 ms), 원래대로 돌아오는 데 100 초쯤 걸린다.
    pub fn after_pause(&mut self) {
        self.center_first = true;
        self.prev_pos = -1;
        self.last_raw = -1;
        self.stall_frames = 0;
        self.rs.d_avg = self.tgt_lat;
    }

    /// 프레임마다 부른다: 이번 프레임의 소리를 낼 것인가(`on`). 최대 속도·디스크 읽기처럼 프레임이 실제보다 빨리 도는 동안에 쓰면
    /// 링에 소리가 쌓여 0.16 초까지 늦어지므로 내지 않는다 (9.0.23 `play_audio`: `fe_speed_pct() == 0` 이면 무음).
    /// 끊을 때 링을 비우고, 다시 낼 때는 모자람으로 세지 않고 자리를 새로 맞춘다. `on` 을 그대로 돌려준다.
    pub fn gate<D: AudioOut>(&mut self, dev: &mut D, on: bool) -> bool {
        if !on {
            if !self.gated {
                silence_ring(dev);
                self.gated = true;
            }
        } else if self.gated {
            self.gated = false;
            self.after_pause();
        }
        on
    }

    /// 이번 쓰기 직전에 링에 쌓여 있던 양 (프레임) — 시험판 끊김 줄용
    pub fn last_queue(&self) -> i32 {
        self.last_q
    }

    /// 목표 지연 (샘플)
    pub fn target(&self) -> i32 {
        self.tgt_lat
    }

    /// 재생 위치가 이미 지나간 칸을 0 으로 비운다 (문서 §0 #2): 메인 고리가 오래 서서 장치가 쓴 자리를 앞질러 가도
    /// 지난 바퀴의 소리가 되풀이되지 않고 무음이 되게 한다. 위치 보고가 FIFO 만큼 앞설 수 있어(AMD 등) 위치 뒤 `CLR_GUARD` 프레임은 남긴다.
    fn clear_behind<D: AudioOut>(&mut self, dev: &mut D, pos: i32) {
        let target = (pos - CLR_GUARD).rem_euclid(RING_FRAMES);
        if self.clr < 0 {
            self.clr = target;
            return;
        }
        let n = (target - self.clr).rem_euclid(RING_FRAMES);
        if n == 0 {
            return;
        }
        if n > RING_FRAMES / 2 {
            self.clr = target; // 위치가 거꾸로 간 것(다시 열기 등) — 비우지 않고 기준만 맞춤
            return;
        }
        let ring = dev.ring();
        for k in 0..n {
            let q = ((self.clr + k) % RING_FRAMES) as usize;
            ring[q * 2] = 0;
            ring[q * 2 + 1] = 0;
        }
        let first = self.clr;
        if first + n <= RING_FRAMES {
            dev.flush(first as usize, n as usize);
        } else {
            dev.flush(first as usize, (RING_FRAMES - first) as usize);
            dev.flush(0, (first + n - RING_FRAMES) as usize);
        }
        self.clr = target;
    }

    /// 한 프레임 소리 쓰기 (9.0.23 `hda_write2`, 모노). `volume` 0~100 (출력 = 입력 × volume / 50), `mute`.
    pub fn write<D: AudioOut, T: Copy + Into<i32>>(&mut self, dev: &mut D, mono: &[T], volume: i32, mute: bool) {
        self.write_stereo(dev, mono, mono, volume, mute);
    }

    /// 한 프레임 소리 쓰기, 좌우 따로 (`left`·`right` 길이 같음). 나머지는 [`Writer::write`] 와 같다.
    /// 16비트로 자르기 전의 넓은 값(`i32`)을 받으면 직류를 먼저 빼고 나서 부드럽게 자른다 (PSG 처럼 한쪽으로 치우친 소리가 자르기에 먼저 걸리지 않게).
    pub fn write_stereo<D: AudioOut, T: Copy + Into<i32>>(
        &mut self,
        dev: &mut D,
        left: &[T],
        right: &[T],
        volume: i32,
        mute: bool,
    ) {
        let n = left.len().min(right.len());
        let (left, right) = (&left[..n], &right[..n]);
        for (&a, &b) in left.iter().zip(right) {
            let (a, b): (i32, i32) = (a.into(), b.into());
            self.in_peak_win = self.in_peak_win.max(a.saturating_abs()).max(b.saturating_abs());
        }
        self.writes = self.writes.wrapping_add(1);
        dev.poll();
        let raw = dev.raw_pos();
        let pos;
        if self.estimated {
            pos = self.est_pos;
            self.est_pos = (self.est_pos + n as i32) % RING_FRAMES;
        } else {
            if i64::from(raw) == self.last_raw {
                self.stall_frames += 1;
                if self.stall_frames > 120 {
                    // 약 2 초 재생 위치 멈춤
                    self.stall_frames = 0;
                    if dev.running() {
                        self.estimated = true;
                        self.est_pos = (self.wpos - TARGET_LAT + RING_FRAMES) % RING_FRAMES;
                        return;
                    }
                    if self.recoveries < 3 {
                        self.last_raw = -1;
                        self.recoveries += 1;
                        if dev.reopen() {
                            self.clr = -1;
                            self.wpos = TARGET_LAT;
                            self.prev_pos = -1;
                            self.rs = Rs::new(TARGET_LAT);
                            self.tgt_lat = TARGET_LAT;
                            self.ok_frames = 0;
                        }
                        return;
                    }
                    self.estimated = true;
                    self.est_pos = (self.wpos - TARGET_LAT + RING_FRAMES) % RING_FRAMES;
                }
            } else {
                self.stall_frames = 0;
                self.last_raw = i64::from(raw);
            }
            pos = (raw / 4) as i32 % RING_FRAMES;
        }
        if self.prev_pos >= 0 {
            self.consumed += ((pos - self.prev_pos + RING_FRAMES) % RING_FRAMES) as u64;
        }
        if self.center_first {
            self.center_first = false;
            if self.prev_pos < 0 && !self.estimated {
                self.wpos = (pos + self.tgt_lat) % RING_FRAMES;
            }
        }
        self.clear_behind(dev, pos);
        let mut d = (self.wpos - pos + RING_FRAMES) % RING_FRAMES;
        // 쌓아 둔 양보다 오래 멈췄다 돌아오면 넘침이 아니라 모자람
        if !self.estimated
            && self.prev_pos >= 0
            && (pos - self.prev_pos + RING_FRAMES) % RING_FRAMES > self.prev_q
        {
            d = 0;
        }
        self.last_q = d.max(0);
        if d < LOW_LAT {
            // 모자람: 앞으로 건너뛰고 그 자리는 무음
            if (self.under as usize) < self.under_at.len() {
                self.under_at[self.under as usize] = self.writes;
            }
            self.under += 1;
            self.tgt_lat = sndlat_after_underrun(self.tgt_lat, RING_FRAMES);
            self.ok_frames = 0;
            let np = (pos + self.tgt_lat) % RING_FRAMES;
            let ring = dev.ring();
            for k in 0..self.tgt_lat {
                let q = ((pos + k) % RING_FRAMES) as usize;
                ring[q * 2] = 0;
                ring[q * 2 + 1] = 0;
            }
            dev.flush(0, RING_FRAMES as usize);
            self.wpos = np;
            d = self.tgt_lat;
            self.rs.d_avg = self.tgt_lat;
        } else if self.tgt_lat > TARGET_LAT {
            self.ok_frames += 1;
            if self.ok_frames >= SNDLAT_DOWN_FRAMES {
                self.ok_frames = 0;
                self.tgt_lat = (self.tgt_lat - SNDLAT_DOWN_STEP).max(TARGET_LAT);
            }
        }
        let dq = d.max(0);
        self.lat_min = self.lat_min.min(dq);
        self.lat_max = self.lat_max.max(dq);
        self.lat_sum += i64::from(dq);
        self.lat_n += 1;
        let mut gain = if mute { 0 } else { volume };
        if dev.digital() {
            gain *= 2; // HDMI·DP 는 앰프가 없어 소리가 작음
        }
        self.gain_last = gain;
        let fw0 = self.wpos;
        let mut fcnt = 0;
        let (left, right) = (&left[..n.min(2000)], &right[..n.min(2000)]);
        let step = self.rs.step(d, self.tgt_lat);
        let mut rl = [0i32; 2400];
        let mut rr = [0i32; 2400];
        let on = self.rs.run(left, right, step, &mut rl, &mut rr);
        for (&x, &xr) in rl[..on].iter().zip(&rr[..on]) {
            let dd = (self.wpos - pos + RING_FRAMES) % RING_FRAMES;
            if dd > RING_FRAMES - SNDLAT_OVER_MARGIN {
                self.over += 1; // 넘침: 나머지 버림, 목표 한 단계 내림
                self.tgt_lat = sndlat_after_overflow(self.tgt_lat, TARGET_LAT);
                break;
            }
            let (y, yr) = (self.dc[0].step(x), self.dc[1].step(xr)); // 직류 제거
            let (y, yr) = self.fx.step(self.speaker_fix, y, yr);
            let (mut s, mut sr) = (((i64::from(y) * i64::from(gain)) / 50) as i32, ((i64::from(yr) * i64::from(gain)) / 50) as i32);
            if self.fade_in > 0 {
                // 장치를 바꾼 직후: 0 에서 키워 올림
                let k = SWITCH_FADE - self.fade_in;
                (s, sr) = (s * k / SWITCH_FADE, sr * k / SWITCH_FADE);
                self.fade_in -= 1;
            }
            if !(-32768..=32767).contains(&s) || !(-32768..=32767).contains(&sr) {
                self.clip += 1;
            }
            let (s, sr) = (soft(s), soft(sr));
            self.peak = self.peak.max(s.abs()).max(sr.abs());
            self.peak_win = self.peak_win.max(s.abs()).max(sr.abs());
            let ring = dev.ring();
            ring[self.wpos as usize * 2] = s as i16;
            ring[self.wpos as usize * 2 + 1] = sr as i16;
            self.wpos = (self.wpos + 1) % RING_FRAMES;
            fcnt += 1;
        }
        self.prev_pos = pos;
        self.prev_q = (self.wpos - pos + RING_FRAMES) % RING_FRAMES;
        if fcnt > 0 {
            if fw0 + fcnt <= RING_FRAMES {
                dev.flush(fw0 as usize, fcnt as usize);
            } else {
                dev.flush(fw0 as usize, (RING_FRAMES - fw0) as usize);
                dev.flush(0, (fw0 + fcnt - RING_FRAMES) as usize);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 가짜 장치: 프레임마다 `rate` 프레임씩 재생 위치가 나아감
    struct Fake {
        ring: Vec<i16>,
        pos: u32,
    }
    impl AudioOut for Fake {
        fn raw_pos(&self) -> u32 {
            self.pos * 4
        }
        fn running(&self) -> bool {
            true
        }
        fn reopen(&mut self) -> bool {
            true
        }
        fn digital(&self) -> bool {
            false
        }
        fn ring(&mut self) -> &mut [i16] {
            &mut self.ring
        }
        fn flush(&mut self, _: usize, _: usize) {}
        fn poll(&mut self) {}
    }

    #[test]
    fn silence_ring_clears_whole_ring() {
        let mut dev = Fake {
            ring: vec![1234; RING_FRAMES as usize * 2],
            pos: 0,
        };
        silence_ring(&mut dev);
        assert!(dev.ring.iter().all(|&s| s == 0));
    }

    #[test]
    fn steady_stream_keeps_latency_near_target_without_dropouts() {
        let mut dev = Fake {
            ring: vec![0; RING_FRAMES as usize * 2],
            pos: 0,
        };
        let mut w = Writer::new(false);
        let tone: Vec<i16> = (0..801)
            .map(|i| if (i / 55) % 2 == 0 { 3000 } else { -3000 })
            .collect();
        for f in 0..3000u32 {
            w.write(&mut dev, &tone, 70, false);
            // 재생은 48000 / 59.92 ≈ 801.07 프레임씩
            dev.pos = (dev.pos + 801 + u32::from(f % 14 == 0)) % RING_FRAMES as u32;
        }
        assert_eq!(w.under, 0, "시작 때 지연 1600 ≥ 400 이라 모자람 없음");
        assert_eq!(w.over, 0);
        let d = (w.wpos - dev.pos as i32 + RING_FRAMES) % RING_FRAMES;
        assert!((d - w.target()).abs() < 900, "지연 {d} 목표 {}", w.target());
    }

    #[test]
    fn fast_loading_is_silent_and_does_not_pile_up_latency() {
        let mut dev = Fake { ring: vec![0; RING_FRAMES as usize * 2], pos: 0 };
        let mut w = Writer::new(false);
        let tone = [1000i16; 801];
        let frame = |w: &mut Writer, dev: &mut Fake, on: bool, played: u32| {
            if w.gate(dev, on) {
                w.write(dev, &tone, 70, false);
            }
            dev.pos = (dev.pos + played) % RING_FRAMES as u32;
        };
        for _ in 0..100 {
            frame(&mut w, &mut dev, true, 801);
        }
        // 읽는 동안: 한 프레임에 장치는 조금만 나아감 (프레임이 4 배 빨리 돎)
        for _ in 0..200 {
            frame(&mut w, &mut dev, false, 200);
        }
        assert!(dev.ring.iter().all(|&s| s == 0));
        for _ in 0..100 {
            frame(&mut w, &mut dev, true, 801);
        }
        assert_eq!((w.under, w.over, w.target()), (0, 0, TARGET_LAT));
        assert!(w.last_queue() <= TARGET_LAT + 900, "{}", w.last_queue());
    }

    #[test]
    fn an_intended_pause_does_not_raise_the_latency() {
        for told in [false, true] {
            let mut dev = Fake {
                ring: vec![0; RING_FRAMES as usize * 2],
                pos: 0,
            };
            let mut w = Writer::new(false);
            let tone = [1000i16; 801];
            for _ in 0..100 {
                w.write(&mut dev, &tone, 70, false);
                dev.pos = (dev.pos + 801) % RING_FRAMES as u32;
            }
            let before = w.target();
            // 파일을 쓰느라 0.2 초 멈춤
            silence_ring(&mut dev);
            dev.pos = (dev.pos + 9600) % RING_FRAMES as u32;
            if told {
                w.after_pause();
            }
            w.write(&mut dev, &tone, 70, false);
            if told {
                assert_eq!((w.under, w.target()), (0, before));
                let d = (w.wpos - dev.pos as i32 + RING_FRAMES) % RING_FRAMES;
                assert!((d - before).abs() <= 1700, "다시 목표 지연 근처 {d}");
            } else {
                assert_eq!(w.under, 1);
                assert!(w.target() > before);
            }
        }
    }

    #[test]
    fn consumed_frames_behind_play_position_are_zeroed() {
        let mut dev = Fake {
            ring: vec![0; RING_FRAMES as usize * 2],
            pos: 0,
        };
        let mut w = Writer::new(false);
        let tone: Vec<i16> = (0..801)
            .map(|i| if (i / 55) % 2 == 0 { 3000 } else { -3000 })
            .collect();
        for _ in 0..20 {
            w.write(&mut dev, &tone, 70, false);
            dev.pos = (dev.pos + 801) % RING_FRAMES as u32;
        }
        w.write(&mut dev, &tone, 70, false); // 이 쓰기가 지금 위치 뒤를 비움
        let pos = dev.pos as i32;
        let at = |k: i32| {
            let q = (pos - k).rem_euclid(RING_FRAMES) as usize;
            (dev.ring[q * 2], dev.ring[q * 2 + 1])
        };
        for k in CLR_GUARD + 1..2000 {
            assert_eq!(at(k), (0, 0), "위치 뒤 {k} 프레임 칸은 비어 있어야 함");
        }
        // 위치 앞(아직 재생 안 한 칸)은 소리가 있어야 함 (지우면 안 됨)
        let ahead_has_sound = (0..800).any(|k| at(-k) != (0, 0));
        assert!(ahead_has_sound, "아직 재생 안 한 칸을 지웠음");
    }

    #[test]
    fn long_stall_replays_silence_not_old_sound() {
        let mut dev = Fake {
            ring: vec![0; RING_FRAMES as usize * 2],
            pos: 0,
        };
        let mut w = Writer::new(false);
        let tone: Vec<i16> = (0..801)
            .map(|i| if (i / 55) % 2 == 0 { 3000 } else { -3000 })
            .collect();
        for _ in 0..30 {
            w.write(&mut dev, &tone, 70, false);
            dev.pos = (dev.pos + 801) % RING_FRAMES as u32;
        }
        // 메인이 멈춘 동안 장치가 쓴 자리를 앞질러 3000 프레임 더 재생 → 그 구간은 무음이어야(옛 소리 되풀이 아님)
        let wpos = w.wpos;
        for step in 1..=7 {
            dev.pos = (dev.pos + 400) % RING_FRAMES as u32;
            w.write(&mut dev, &[] as &[i16], 70, false); // 위치만 갱신 (쓸 소리 없음)
            let _ = step;
        }
        let mut sound = 0;
        for k in 0..2400 {
            let q = ((wpos + k) % RING_FRAMES) as usize;
            if dev.ring[q * 2] != 0 {
                sound += 1;
            }
        }
        assert_eq!(sound, 0, "쓴 자리 뒤 {sound} 프레임에 옛 소리가 남아 있음");
    }

    /// 모자람으로 올라간 목표 지연은 모자람 없이 2 분쯤이면 원래(33 ms)로 돌아온다
    #[test]
    fn target_returns_within_about_two_minutes() {
        let mut w = Writer::new(false);
        w.tgt_lat = 5000;
        let mut d = Fake { ring: vec![0; RING_FRAMES as usize * 2], pos: 0 };
        let mono = [0i16; 800];
        for _ in 0..(120 * 60) {
            d.pos = (d.pos + 800) % RING_FRAMES as u32;
            w.write(&mut d, &mono, 70, false);
            if w.under > 0 {
                break;
            }
        }
        assert_eq!(w.under, 0, "시험 장치가 모자라면 안 됨");
        assert_eq!(w.target(), TARGET_LAT);
    }

    #[test]
    fn late_frame_is_underrun_then_recovers() {
        let mut dev = Fake {
            ring: vec![0; RING_FRAMES as usize * 2],
            pos: 0,
        };
        let mut w = Writer::new(false);
        let s = [1000i16; 801];
        for _ in 0..10 {
            w.write(&mut dev, &s, 70, false);
            dev.pos = (dev.pos + 801) % RING_FRAMES as u32;
        }
        let u0 = w.under;
        dev.pos = (dev.pos + 2400) % RING_FRAMES as u32; // 50 ms 늦음
        w.write(&mut dev, &s, 70, false);
        assert_eq!(w.under, u0 + 1);
        assert_eq!(w.target(), TARGET_LAT + 800);
    }

    #[test]
    fn stereo_writes_left_and_right_separately_and_mono_matches() {
        let mut dev = Fake {
            ring: vec![0; RING_FRAMES as usize * 2],
            pos: 0,
        };
        let mut w = Writer::new(false);
        let l: Vec<i16> = (0..801)
            .map(|i| if (i / 55) % 2 == 0 { 3000 } else { -3000 })
            .collect();
        let r = vec![0i16; 801];
        for _ in 0..20 {
            w.write_stereo(&mut dev, &l, &r, 70, false);
            dev.pos = (dev.pos + 801) % RING_FRAMES as u32;
        }
        let lp = dev
            .ring
            .iter()
            .step_by(2)
            .map(|&x| i32::from(x).abs())
            .max()
            .unwrap();
        let rp = dev
            .ring
            .iter()
            .skip(1)
            .step_by(2)
            .map(|&x| i32::from(x).abs())
            .max()
            .unwrap();
        assert!(lp > 1000 && rp == 0, "L {lp} R {rp}");
        // 모노 쓰기는 좌우가 같다
        let mut dev2 = Fake {
            ring: vec![0; RING_FRAMES as usize * 2],
            pos: 0,
        };
        let mut w2 = Writer::new(false);
        for _ in 0..20 {
            w2.write(&mut dev2, &l, 70, false);
            dev2.pos = (dev2.pos + 801) % RING_FRAMES as u32;
        }
        assert!(dev2.ring.chunks(2).all(|c| c[0] == c[1]));
        // 왼쪽만 따로 쓴 값은 모노 쓰기의 왼쪽과 같다(같은 입력이면 같은 길)
        assert!(
            dev.ring
                .iter()
                .step_by(2)
                .zip(dev2.ring.iter().step_by(2))
                .all(|(a, b)| a == b)
        );
    }

    /// 장치가 먼저 돌고 있어 첫 위치가 0 이 아닐 때(USB 오디오·virtio-snd): 맞추기를 켜면 첫 쓰기에서 지연이 목표에 맞는다
    #[test]
    fn center_on_first_write_aligns_to_running_device() {
        let tone: Vec<i16> = (0..801)
            .map(|i| if (i / 55) % 2 == 0 { 3000 } else { -3000 })
            .collect();
        let run = |center: bool| {
            let mut dev = Fake {
                ring: vec![0; RING_FRAMES as usize * 2],
                pos: 1700,
            }; // 쓸 자리(1600) 바로 뒤 — 맞추지 않으면 지연이 링을 거의 한 바퀴로 보임
            let mut w = Writer::new(false);
            if center {
                w.center_on_first_write();
            }
            for _ in 0..200 {
                w.write(&mut dev, &tone, 70, false);
                dev.pos = (dev.pos + 801) % RING_FRAMES as u32;
            }
            (
                w.under,
                w.over,
                (w.wpos - dev.pos as i32).rem_euclid(RING_FRAMES),
            )
        };
        let (u, o, d) = run(true);
        assert_eq!((u, o), (0, 0), "첫 위치에 맞추면 넘침·모자람 없음");
        assert!((d - TARGET_LAT).abs() < 900, "지연 {d}");
        let (_, o0, _) = run(false);
        assert!(o0 > 0, "맞추지 않으면(HDA 처럼) 처음에 넘침이 난다: {o0}");
    }

    /// 첫 위치가 0 이면 맞추기를 켜도 켜지 않은 것과 소리가 비트까지 같다 (HDA 와 같은 길)
    #[test]
    fn center_on_first_write_is_identity_when_device_starts_at_zero() {
        let tone: Vec<i16> = (0..801)
            .map(|i| if (i / 55) % 2 == 0 { 3000 } else { -3000 })
            .collect();
        let run = |center: bool| {
            let mut dev = Fake {
                ring: vec![0; RING_FRAMES as usize * 2],
                pos: 0,
            };
            let mut w = Writer::new(false);
            if center {
                w.center_on_first_write();
            }
            for f in 0..300u32 {
                w.write(&mut dev, &tone, 70, false);
                dev.pos = (dev.pos + 801 + u32::from(f % 14 == 0)) % RING_FRAMES as u32;
            }
            dev.ring
        };
        assert!(run(true) == run(false));
    }
    /// 직류 15000 위의 사인파를 직류 제거기에 2 초 넣고 뒤 1 초의 최대값 (진폭 대비 비율 — 앞 1 초에 직류가 다 빠짐)
    fn dc_sine_gain(hz: f64) -> f64 {
        let mut d = DcBlock::default();
        let mut peak = 0i32;
        for i in 0..96_000 {
            let x = (10_000.0 * (2.0 * core::f64::consts::PI * hz * f64::from(i) / 48_000.0).sin()) as i32 + 15_000;
            let y = d.step(x);
            if i >= 48_000 {
                peak = peak.max(y.abs());
            }
        }
        f64::from(peak) / 10_000.0
    }

    /// 베이스가 약해지지 않는다: 20 Hz 도 0.1 dB(1.2 %) 안쪽, 40 Hz·100 Hz 는 거의 그대로 (예전 30 Hz 필터는 20 Hz 를 −5 dB 깎았음)
    #[test]
    fn dc_block_keeps_bass() {
        for (hz, min) in [(20.0, 0.988), (40.0, 0.997), (100.0, 0.999)] {
            let g = dc_sine_gain(hz);
            assert!(g >= min && g <= 1.002, "{hz} Hz: {g}");
        }
    }

    /// PSG 로 내는 샘플의 모양: 위로 치우친(직류 15000) 50 Hz 네모파 — 평평한 부분 10 ms 동안 처짐이 12 % 안쪽 (예전 필터는 85 %)
    #[test]
    fn dc_block_keeps_psg_sample_shape() {
        let mut d = DcBlock::default();
        let mut last = (0, 0);
        for i in 0..48_000 {
            let hi = (i / 480) % 2 == 0;
            let x = 15_000 + if hi { 4_000 } else { -4_000 };
            let y = d.step(x);
            // 마지막 위쪽 반 주기: 시작과 끝
            if i >= 47_040 - 960 && i < 47_040 - 480 {
                if i == 47_040 - 960 {
                    last.0 = y;
                }
                last.1 = y;
            }
        }
        let (start, end) = last;
        assert!(start > 3_500 && end > 0, "{start} {end}");
        let droop = f64::from(start - end) / f64::from(start);
        assert!(droop < 0.12, "처짐 {droop}");
    }

    /// 직류는 반 초 안에 빠지고, 오래 같은 값이면 정확히 0 으로 간다 (정수로 잘라 생기는 오차가 쌓이지 않음)
    #[test]
    fn dc_block_removes_offset_without_drift() {
        let mut d = DcBlock::default();
        let mut y = 0;
        for i in 0..(48_000 * 3) {
            y = d.step(20_000);
            if i == 24_000 {
                assert!(y.abs() < 400, "반 초 뒤 {y}");
            }
        }
        assert!(y.abs() <= 1, "3 초 뒤 {y}");
        // 음수 쪽도 같다
        let mut d = DcBlock::default();
        for _ in 0..(48_000 * 3) {
            y = d.step(-20_000);
        }
        assert!(y.abs() <= 1, "{y}");
    }

    /// 16비트를 넘는 넓은 값을 받아도 직류를 먼저 빼므로 소리가 잘리지 않는다 (직류 +30000 위의 작은 소리)
    #[test]
    fn wide_input_is_not_clipped_before_dc_removal() {
        let mut dev = Fake {
            ring: vec![0; RING_FRAMES as usize * 2],
            pos: 0,
        };
        let mut w = Writer::new(false);
        let tone: Vec<i32> = (0..801).map(|i| 30_000 + if (i / 20) % 2 == 0 { 6_000 } else { -6_000 }).collect();
        // 처음 3 초: 직류가 빠지는 동안
        for f in 0..180u32 {
            w.write(&mut dev, &tone, 50, false);
            dev.pos = (dev.pos + 801 + u32::from(f % 14 == 0)) % RING_FRAMES as u32;
        }
        // 직류가 빠진 뒤에는 ±6000 네모파라 자르기에 안 걸림. 예전처럼 16비트로 먼저 잘랐다면 위쪽(36000)이 32767 에 걸려 모양이 찌그러짐
        let before = w.clip;
        let mut peak = 0i32;
        for f in 0..60u32 {
            w.write(&mut dev, &tone, 50, false);
            dev.pos = (dev.pos + 801 + u32::from(f % 14 == 0)) % RING_FRAMES as u32;
            peak = peak.max(dev.ring.iter().map(|&s| i32::from(s).abs()).max().unwrap_or(0));
        }
        assert_eq!(w.clip, before, "직류가 빠진 뒤에도 잘림");
        // 위아래가 같은 크기로 나옴 (잘렸다면 한쪽이 작음)
        let (mx, mn) = (dev.ring.iter().map(|&s| i32::from(s)).max().unwrap(), dev.ring.iter().map(|&s| i32::from(s)).min().unwrap());
        assert!((mx + mn).abs() < 300 && mx > 5_000, "{mx} {mn} {peak}");
    }

    #[test]
    fn soft_clip_is_identity_below_knee_and_bounded() {
        assert_eq!(soft(1234), 1234);
        assert_eq!(soft(-23000), -23000);
        assert!(soft(100_000) <= 32767 && soft(100_000) > 30000);
        assert_eq!(soft(-100_000), -soft(100_000));
    }
}
