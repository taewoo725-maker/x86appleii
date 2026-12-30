// made in Kim.T.W. 수정일 : 2026-12-29
//! Disk II 컨트롤러 + 드라이브 2대. X86APPLEII 2.9.11 `src/disk2.c` 를 옮김 (IWM 은 일부만).
//!
//!   $C0n0~7 스텝 모터 위상, 8/9 모터 끔/켬 (끔은 약 1초 뒤), A/B 드라이브 1/2, C/D Q6, E/F Q7 (n = 8 + 슬롯)
//!
//! 디스크는 니블 트랙으로 들고 있고 회전은 사이클로 센다: 1 니블 = 32 사이클.
//! `.woz` 는 니블이 아니라 비트 줄로 돈다 ([`crate::woz`]): `pos` 는 비트 자리, 머리는 1/4 트랙까지.
//! 읽기 래치는 새 니블에서 비트 7 이 서고, 한 번 읽으면 다음 니블까지 내려간다.

use crate::hdd::{BlockIo, UNITS, Unit};
use crate::nib::{self, DSK_SIZE, NIB_SIZE, Order, TRACK_LEN, TRACKS};
use crate::smartport::SmartPort;
use crate::sony::{self, Sony};
use crate::state::{Reader, Writer};
use crate::woz::{self, SLOTS, Woz};

const CYC_PER_NIB: u64 = 32;
/// 모터 끔 지연 약 1초
const MOTOR_DELAY: u64 = 1_020_484;

pub struct Drive {
    /// 니블 트랙 (앞의 35 칸). `.woz` 는 칸마다 트랙 비트
    pub(crate) nib: [[u8; TRACK_LEN]; SLOTS],
    pub(crate) is_woz: bool,
    woz: Woz,
    pub(crate) loaded: bool,
    pub(crate) wp: bool,
    order: Order,
    /// `.nib` 파일 그대로인지 (아니면 섹터 이미지)
    is_nib: bool,
    pub(crate) dirty: bool,
    /// 머리 위치 (반트랙 0~68)
    pub(crate) ht: u8,
    pos: usize,
    /// 비트 7 을 이미 준 위치 + 1 (0 = 없음)
    last_read: usize,
    pub(crate) spin_cycle: u64,
}

impl Drive {
    const fn new() -> Self {
        Self { nib: [[0; TRACK_LEN]; SLOTS], is_woz: false, woz: Woz::EMPTY, loaded: false, wp: false, order: Order::Dos, is_nib: false, dirty: false, ht: 0, pos: 0, last_read: 0, spin_cycle: 0 }
    }

    pub(crate) fn track(&self) -> usize {
        usize::from(self.ht).div_ceil(2).min(TRACKS - 1)
    }

    /// 트랙 `t` 의 니블. `.woz` 는 비트를 풀어 `buf` 에 담는다
    pub(crate) fn nibbles<'a>(&'a self, t: usize, buf: &'a mut [u8; TRACK_LEN]) -> &'a [u8; TRACK_LEN] {
        if !self.is_woz {
            return &self.nib[t];
        }
        self.woz.nibbles(&self.nib, t, buf);
        buf
    }

    /// 쓰기 금지 (설정 또는 `.woz` 파일 자체)
    fn locked(&self) -> bool {
        self.wp || self.is_woz && self.woz.protected
    }

    /// 머리의 1/4 트랙. 이웃한 위상이 함께 켜져 있으면 사이에 선다
    fn quarter(&self, phases: u8) -> usize {
        let (q, p) = (usize::from(self.ht) * 2, self.ht & 3);
        let on = |p: u8| phases & 1 << (p & 3) != 0;
        match (on(p), on(p + 3), on(p + 1)) {
            (true, true, false) => q.saturating_sub(1),
            (true, false, true) => q + 1,
            _ => q,
        }
    }
}

pub struct Disk2 {
    pub(crate) d: [Drive; 2],
    pub(crate) cur: usize,
    pub(crate) motor: bool,
    /// 0 이 아니면 이 사이클에 모터가 꺼짐
    pub(crate) motor_off_at: u64,
    q6: bool,
    pub(crate) q7: bool,
    wptr: usize,
    writing: bool,
    /// `.woz` 에 아직 다 쓰지 않은 바이트와 받은 시각
    out: Option<(u8, u64)>,
    /// //c 의 IWM: 모드 레지스터와 상태 읽기가 있다
    pub(crate) iwm: bool,
    pub(crate) iwm_mode: u8,
    /// //c+: MIG 이 고른 내장 3.5 / 바깥 3.5. IIgs 는 `sel35` 만 쓴다 (`$C031` 비트 6)
    pub(crate) int35: bool,
    pub(crate) sel35: bool,
    /// //c+: 3.5 드라이브의 SEL 선 (MIG 이 바꾼다)
    pub(crate) hdsel: bool,
    /// Laser 128EX/2: `$C0ED` 로 3.5 드라이브를 골라 5.25 드라이브가 끊김
    pub(crate) off525: bool,
    /// IWM 에 마지막으로 바이트를 써 넣은 시각
    sent_at: u64,
    /// 스테퍼 위상 네 줄 (비트 = 위상)
    pub(crate) phases: u8,
    /// 머리가 움직인 횟수 (드라이브 소리)
    pub(crate) steps: u32,
    /// IIgs: `sel35` 가 켜지면 드라이브 1·2 가 모두 3.5
    pub(crate) gs: bool,
    pub(crate) d35: [Sony; sony::DRIVES],
    /// //c·//c+ 의 SmartPort 하드 디스크
    pub(crate) port: SmartPort,
}

impl Default for Disk2 {
    fn default() -> Self {
        Self::new()
    }
}

/// //c·//c+: 디스크가 없는 드라이브에서 읽히는 잡음 (32 사이클에 한 바이트).
/// 0 만 주면 ROM 과 ProDOS 가 바이트를 끝없이 기다린다
fn noise(now: u64) -> u8 {
    if now % 32 < 8 { 0x80 | (((now / 32) as u32).wrapping_mul(0x9E37_79B1) >> 24) as u8 } else { 0 }
}

impl Disk2 {
    pub const fn new() -> Self {
        Self { d: [Drive::new(), Drive::new()], cur: 0, motor: false, motor_off_at: 0, q6: false, q7: false, wptr: 0, writing: false, out: None, iwm: false, iwm_mode: 0, steps: 0, int35: false, sel35: false, hdsel: false, off525: false, sent_at: 0, phases: 0, gs: false, d35: [Sony::new(), Sony::new()], port: SmartPort::new() }
    }

    fn motor_on(&mut self, now: u64) -> bool {
        if self.motor && self.motor_off_at != 0 && now >= self.motor_off_at {
            (self.motor, self.motor_off_at) = (false, 0);
        }
        self.motor
    }

    /// 마지막으로 맞춘 뒤 흐른 사이클만큼 돌린다 (모터가 돌 때만)
    fn spin(&mut self, now: u64) {
        let on = self.motor_on(now);
        let (phases, writing) = (self.phases, self.out.is_some());
        let d = &mut self.d[self.cur];
        if !on {
            d.spin_cycle = now;
            return;
        }
        if d.is_woz {
            d.woz.seek(d.quarter(phases), &mut d.pos);
            // 쓰는 동안 비트 자리는 쓰기가 옮긴다
            if !writing {
                let n = d.woz.elapsed(now.saturating_sub(d.spin_cycle));
                d.woz.run(&d.nib, &mut d.pos, n);
                d.spin_cycle = now;
            }
            return;
        }
        let steps = now.saturating_sub(d.spin_cycle) / CYC_PER_NIB;
        d.pos = ((d.pos as u64 + steps) % TRACK_LEN as u64) as usize;
        d.spin_cycle += steps * CYC_PER_NIB;
    }

    /// `.woz`: 받아 둔 바이트를 다음 바이트까지 흐른 비트만큼 트랙에 적는다
    fn put_out(&mut self, now: u64, last: bool) {
        let Some((v, at)) = self.out.take() else { return };
        let d = &mut self.d[self.cur];
        let n = d.woz.cells(now.saturating_sub(at));
        // 마지막 바이트이거나 한참 뒤면 8 비트
        let n = if last || !(1..=40).contains(&n) { 8 } else { n };
        if d.woz.write(&mut d.nib, &mut d.pos, v, n) {
            d.dirty = true;
        }
        d.spin_cycle = now;
    }

    /// 위상 p 를 켤 때 머리를 반트랙 옮긴다
    fn step_on(&mut self, p: u8) {
        let d = &mut self.d[self.cur];
        let was = d.ht;
        if p == (d.ht + 1) & 3 && d.ht < 68 {
            d.ht += 1;
        } else if p == (d.ht + 3) & 3 && d.ht > 0 {
            d.ht -= 1;
        }
        self.steps = self.steps.wrapping_add(u32::from(d.ht != was));
    }

    /// 지금 고른 3.5 드라이브
    pub(crate) fn sony(&self) -> Option<usize> {
        if self.gs { self.sel35.then_some(self.cur) } else { (self.int35 && self.cur == 1).then_some(0) }
    }

    /// 3.5 드라이브가 골라져 있을 때의 접근 (스위치는 이미 바뀜). `None` 이면 IWM 모드 쓰기
    fn sony_io(&mut self, u: usize, reg: u8, write: bool, v: u8, now: u64) -> Option<u8> {
        let on = self.motor && self.motor_off_at == 0;
        let (odd, side) = (reg & 1 != 0, usize::from(self.hdsel));
        let lines = self.phases & 7 | u8::from(self.hdsel) << 3;
        let d = &mut self.d35[u];
        if reg == 7 {
            d.strobe(lines);
        }
        Some(match (self.q7, self.q6, write) {
            (true, true, true) if odd && !on => return None,
            (true, true, true) if odd => {
                d.write(v, side, now);
                0
            }
            (true, false, false) => d.handshake(now),
            (false, true, false) => u8::from(d.sense(lines, now)) << 7 | u8::from(on) << 5 | self.iwm_mode,
            (false, false, false) if !odd && on => d.read(side, now),
            _ => 0,
        })
    }

    /// 명령마다: 블록을 읽거나 써야 하는지
    pub(crate) fn pending(&self) -> bool {
        self.port.pending() || self.d35[0].pending() || self.d35[1].pending()
    }

    /// 3.5 드라이브의 트랙과 SmartPort 명령을 처리한다
    pub(crate) fn service(&mut self, units: &[Option<Unit>; UNITS], io: &mut dyn BlockIo) {
        for (u, d) in self.d35.iter_mut().enumerate().filter(|(_, d)| d.pending()) {
            d.service(sony::UNIT + u, io);
        }
        if self.port.pending() {
            self.port.service(units, io);
        }
    }

    /// 프레임마다: 쓰기가 멎은 3.5 드라이브의 바뀐 내용을 이미지로
    pub(crate) fn settle(&mut self, now: u64, io: &mut dyn BlockIo) {
        for (u, d) in self.d35.iter_mut().enumerate().filter(|(_, d)| d.settled(now)) {
            d.flush(sony::UNIT + u, io);
        }
    }

    /// 이미지에 아직 옮기지 않은 3.5 의 내용을 모두 쓴다
    pub(crate) fn flush_35(&mut self, io: &mut dyn BlockIo) -> bool {
        self.d35.iter_mut().enumerate().fold(true, |ok, (u, d)| d.flush(sony::UNIT + u, io) && ok)
    }

    pub(crate) fn active_35(&self, now: u64) -> u8 {
        u8::from(self.d35[0].busy(now)) | u8::from(self.d35[1].busy(now)) << 1
    }

    /// `$C0n0~$C0nF` 접근. `now` = CPU 사이클
    pub(crate) fn io(&mut self, reg: u8, write: bool, v: u8, now: u64) -> u8 {
        self.spin(now);
        let reg = reg & 15;
        match reg {
            0..8 => {
                self.phases = self.phases & !(1 << (reg >> 1)) | (reg & 1) << (reg >> 1);
                if self.sony().is_none() && self.iwm && !self.gs {
                    self.port.lines(self.phases & 0x0F);
                }
                if reg & 1 != 0 && !self.off525 && self.sony().is_none() && self.motor_on(now) {
                    self.step_on(reg >> 1);
                }
            }
            8 => {
                if self.iwm && self.iwm_mode & 4 != 0 {
                    // IWM 모드 비트 2: 1초를 기다리지 않고 끈다
                    (self.motor, self.motor_off_at) = (false, 0);
                } else if self.motor && self.motor_off_at == 0 {
                    self.motor_off_at = now + MOTOR_DELAY;
                }
            }
            9 => {
                (self.motor, self.motor_off_at) = (true, 0);
                self.d[self.cur].spin_cycle = now;
            }
            10 | 11 => {
                let n = usize::from(reg & 1);
                if self.cur != n {
                    // 쓰는 중에 드라이브를 바꾸면 남은 바이트는 옛 드라이브에, 쓰기 위치는 새 드라이브의 것으로
                    self.put_out(now, true);
                    self.cur = n;
                    self.d[n].spin_cycle = now;
                    self.wptr = self.d[n].pos % TRACK_LEN;
                }
            }
            12 => self.q6 = false,
            13 => self.q6 = true,
            14 => {
                self.put_out(now, true);
                (self.q7, self.writing) = (false, false);
            }
            _ => {
                self.q7 = true;
                if !self.writing {
                    self.writing = true;
                    self.wptr = self.d[self.cur].pos;
                }
            }
        }
        let odd = reg & 1 != 0;
        if let Some(u) = self.sony() {
            return self.sony_io(u, reg, write, v, now).unwrap_or_else(|| {
                self.iwm_mode = v & 0x1F;
                0
            });
        }
        if write && odd && self.q7 && self.q6 {
            self.sent_at = now;
        }
        // IWM 보내기 상태 (Q7 높음·Q6 낮음): 비트 7 받을 수 있음, 6 아직 다 안 나감. //c+ 펌웨어가 기다린다
        if self.iwm && !write && self.q7 && !self.q6 {
            return 0x80 | u8::from(now.saturating_sub(self.sent_at) < 40) << 6;
        }
        // 위상 1·3 이 함께 켜지면 SmartPort 버스 신호: 5.25 드라이브는 끊긴다 (쓰지 않는다)
        // 35sel 은 드라이브 1 에서는 끊지 않는다: //c+ 펌웨어가 켠 채로 바깥 5.25 의 디스크를 읽어 확인한다
        let absent = self.off525 || (self.sel35 && self.cur == 1) || (self.iwm && self.phases & 0x0A == 0x0A);
        // IWM: 모터를 끄라고 한 뒤(또는 꺼짐) Q6·Q7 이 높을 때 쓰면 모드 레지스터
        if self.iwm && write && odd && self.q7 && self.q6 && (!self.motor || self.motor_off_at != 0) {
            self.iwm_mode = v & 0x1F;
            return 0;
        }
        if self.iwm && !self.gs && self.phases & 0x0A == 0x0A && self.port.present() {
            let on = self.motor && self.motor_off_at == 0;
            return match (self.q7, self.q6, write) {
                (true, true, true) if odd => {
                    self.port.write(v);
                    0
                }
                (false, true, false) => u8::from(self.port.ack()) << 7 | u8::from(on) << 5 | self.iwm_mode,
                (false, false, false) if !odd => self.port.read(now),
                _ => 0,
            };
        }
        if absent {
            // 빈 자리·SmartPort 버스: 감지 선은 높고, 읽을 것도 적을 곳도 없다 (빈 자리를 읽으면 잡음)
            let on = self.motor && self.motor_off_at == 0;
            if !write && !odd && !self.q6 && !self.q7 && !self.gs && self.phases & 0x0A != 0x0A && self.motor_on(now) {
                return noise(now);
            }
            return if !write && self.q6 && !self.q7 { 0x80 | u8::from(on) << 5 | self.iwm_mode } else { 0 };
        }
        // 쓰기: Q7·Q6 이 높을 때 홀수 주소로 쓴 값을 트랙에 이어 적는다
        if write && odd && self.q7 && self.q6 {
            if self.d[self.cur].loaded && !self.d[self.cur].locked() && self.motor_on(now) {
                if self.d[self.cur].is_woz {
                    self.put_out(now, false);
                    self.out = Some((v, now));
                    return 0;
                }
                let d = &mut self.d[self.cur];
                let t = d.track();
                d.nib[t][self.wptr] = v;
                self.wptr = (self.wptr + 1) % TRACK_LEN;
                d.pos = self.wptr; // 쓰는 동안 회전 위치 = 쓰기 위치
                d.spin_cycle = now;
                d.dirty = true;
            }
            return 0;
        }
        let protect = |d: &Drive| if d.locked() { 0x80 } else { 0 };
        // IWM 상태: 비트 7 쓰기 금지, 5 모터 켜짐, 0~4 모드
        if self.iwm && !write && self.q6 && !self.q7 {
            let on = self.motor && self.motor_off_at == 0;
            return protect(&self.d[self.cur]) | u8::from(on) << 5 | self.iwm_mode;
        }
        if write || odd {
            // 쓰기 금지 감지 (Q6H 뒤 Q7L 읽기)
            return if self.q6 && !self.q7 { protect(&self.d[self.cur]) } else { 0 };
        }
        if self.q6 || self.q7 {
            return if self.q6 && !self.q7 { protect(&self.d[self.cur]) } else { 0 };
        }
        // 읽기 래치
        if !self.motor_on(now) {
            return 0;
        }
        if !self.d[self.cur].loaded {
            return if self.iwm && !self.gs { noise(now) } else { 0 };
        }
        let d = &mut self.d[self.cur];
        if d.is_woz {
            return d.woz.latch;
        }
        let n = d.nib[d.track()][d.pos % TRACK_LEN];
        if d.last_read == d.pos + 1 {
            return n & 0x7F;
        }
        d.last_read = d.pos + 1;
        n
    }

    /// 디스크 넣기: 섹터 이미지 143,360 바이트, `.nib` 232,960 바이트 또는 `.woz`. 못 읽으면 `false`
    pub(crate) fn insert(&mut self, drive: usize, data: &[u8], order: Order, wp: bool) -> bool {
        if drive & 1 == self.cur {
            self.out = None;
        }
        let d = &mut self.d[drive & 1];
        if woz::is_woz(data) {
            let Some(w) = Woz::load(data, &mut d.nib) else { return false };
            (d.woz, d.is_woz, d.is_nib) = (w, true, false);
            (d.order, d.wp, d.loaded, d.dirty, d.pos, d.last_read) = (order, wp, true, false, 0, 0);
            return true;
        }
        match data.len() {
            DSK_SIZE => {
                for (t, track) in d.nib.iter_mut().take(TRACKS).enumerate() {
                    nib::encode_image_track(data, order, t, track);
                }
            }
            NIB_SIZE => {
                d.nib[..TRACKS].as_flattened_mut().copy_from_slice(data);
            }
            _ => return false,
        }
        (d.is_nib, d.is_woz) = (data.len() == NIB_SIZE, false);
        (d.order, d.wp, d.loaded, d.dirty, d.pos, d.last_read) = (order, wp, true, false, 0, 0);
        true
    }

    pub(crate) fn protect(&mut self, drive: usize, wp: bool) {
        self.d[drive & 1].wp = wp;
    }

    pub(crate) fn eject(&mut self, drive: usize) {
        let d = &mut self.d[drive & 1];
        (d.loaded, d.dirty) = (false, false);
    }

    /// IWM 은 리셋 선을 받는다: 모터 끔, 모드·Q6·Q7 지움
    pub(crate) fn iwm_reset(&mut self) {
        (self.motor, self.motor_off_at, self.iwm_mode) = (false, 0, 0);
        (self.q6, self.q7, self.writing) = (false, false, false);
        self.out = None;
        self.phases = 0;
        self.port.lines(0);
    }

    /// 넣을 때의 형식으로 되돌린 이미지를 만든다. 섹터를 못 읽거나 `out` 이 작으면 `None`
    pub(crate) fn save(&self, drive: usize, out: &mut [u8]) -> Option<usize> {
        let d = &self.d[drive & 1];
        if !d.loaded {
            return None;
        }
        if d.is_woz {
            // `out` 에는 원래 파일이 들어 있어야 한다
            return d.woz.store(&d.nib, out);
        }
        if d.is_nib {
            let out = out.get_mut(..NIB_SIZE)?;
            out.copy_from_slice(d.nib[..TRACKS].as_flattened());
            return Some(NIB_SIZE);
        }
        let out = out.get_mut(..DSK_SIZE)?;
        out.fill(0);
        for (t, track) in d.nib.iter().take(TRACKS).enumerate() {
            if !nib::decode_image_track(track, d.order, t, out) {
                return None;
            }
        }
        Some(DSK_SIZE)
    }

    /// 상태 저장: 컨트롤러와 머리 위치 (17 + 2×24 바이트). 디스크 내용·쓰기 금지·형식은 넣지 않는다
    pub(crate) fn write_state(&self, w: &mut Writer<'_>) {
        w.u8(self.cur as u8);
        w.flag(self.motor);
        w.u64(self.motor_off_at);
        w.flag(self.q6);
        w.flag(self.q7);
        w.flag(self.writing);
        for d in &self.d {
            w.u8(d.ht);
        }
        w.u16(self.wptr as u16);
        for d in &self.d {
            w.u32(d.pos as u32);
            w.u32(d.last_read as u32);
            w.u64(d.spin_cycle);
            w.u64(0);
        }
    }

    pub(crate) fn read_state(&mut self, r: &mut Reader<'_>) {
        self.cur = usize::from(r.u8() & 1);
        self.motor = r.flag();
        self.motor_off_at = r.u64();
        self.q6 = r.flag();
        self.q7 = r.flag();
        self.writing = r.flag();
        for d in &mut self.d {
            d.ht = r.u8().min(68);
        }
        self.wptr = usize::from(r.u16()) % TRACK_LEN;
        for d in &mut self.d {
            d.pos = r.u32() as usize % (TRACK_LEN * 8);
            d.last_read = (r.u32() as usize).min(TRACK_LEN);
            d.spin_cycle = r.u64();
            r.u64();
        }
    }

    /// 저장할 때 원래 파일이 먼저 있어야 하는지: 그 길이
    pub(crate) fn patch_len(&self, drive: usize) -> Option<usize> {
        let d = &self.d[drive & 1];
        d.is_woz.then(|| d.woz.file_len())
    }

    /// 모터가 도는 드라이브 (비트 0 = 드라이브 1)
    pub(crate) fn active(&self, now: u64) -> u8 {
        if !self.motor || self.sony().is_some() || (self.motor_off_at != 0 && now >= self.motor_off_at) { 0 } else { 1 << self.cur }
    }
}
