// made in Kim.T.W. 수정일 : 2026-12-27
//! SmartPort 버스의 하드 디스크 (//c+ 와 SmartPort 가 있는 //c). 펌웨어가 IWM 으로 주고받는 묶음을 그대로 풀고 만든다.
//!
//! 위상 1·3 이 함께 켜지면 버스가 열린다. 위상 0 = REQ (본체), 감지 선 = ACK (장치). 위상 0·2 만 켜지면 버스 리셋.
//! 묶음: `$C3`, 머리 7 바이트(받는 곳·보낸 곳·종류·보조·상태·나머지 수·7바이트 묶음 수), 내용, 체크섬 2, `$C8`.
//! 이미지의 블록은 슬롯 7 카드와 같은 [`crate::hdd::Unit`] 표와 [`BlockIo`] 를 쓴다.

use crate::hdd::{BlockIo, ERR_BLOCK, ERR_IO, ERR_PROTECTED, UNITS, Unit};

const BEGIN: u8 = 0xC3;
const END: u8 = 0xC8;
/// 느린 모드(비트 4 마이크로초)의 한 바이트 = 1 MHz 32 사이클
const BYTE: u64 = 32;
const ERR_COMMAND: u8 = 0x01;
const ERR_STATUS: u8 = 0x21;
const ERR_OFFLINE: u8 = 0x2F;
/// 가장 긴 내용 (나머지 6 + 묶음 127 × 7)과 그 묶음
const DATA_MAX: usize = 6 + 127 * 7;
const PACKET_MAX: usize = 8 + 7 + 127 * 8 + 3;
const COMMAND: u8 = 0x80;
const STATUS: u8 = 0x81;
const DATA: u8 = 0x82;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    /// 명령을 기다림 (ACK 높음)
    Idle,
    /// 묶음을 다 받아 ACK 를 내림. REQ 가 내려가면 처리
    Got,
    /// 처리 중 ([`SmartPort::service`] 를 기다림)
    Work,
    /// 답이 있음 (ACK 높음). REQ 가 올라오면 보냄
    Ready,
    Send,
    /// 다 보내 ACK 를 내림. REQ 가 내려가면 끝
    Sent,
}

pub(crate) struct SmartPort {
    /// 이미지가 들어 있는 장치
    pub(crate) attached: [bool; UNITS],
    /// 펌웨어가 준 번호 (0 = 아직)
    id: [u8; UNITS],
    step: Step,
    open: bool,
    req: bool,
    /// 받는 묶음 (`BEGIN` 부터)
    packet: [u8; PACKET_MAX],
    n: usize,
    kind: u8,
    dest: u8,
    data: [u8; DATA_MAX],
    len: usize,
    /// 내용 묶음을 기다리는 명령
    command: Option<[u8; 9]>,
    /// 보내는 묶음과 다음 바이트가 나갈 시각
    at: usize,
    next: u64,
    pub(crate) busy: [bool; UNITS],
    /// 리셋 뒤 처음 묻는 부팅 블록을 한 번 사양한다 (5.25 디스크가 먼저)
    pub(crate) decline_boot: bool,
    /// 지금 펌웨어가 부팅할 곳을 찾는 중이고 5.25 에 디스크가 있음
    pub(crate) scanning: bool,
}

impl SmartPort {
    pub(crate) const fn new() -> Self {
        Self {
            attached: [false; UNITS],
            id: [0; UNITS],
            step: Step::Idle,
            open: false,
            req: false,
            packet: [0; PACKET_MAX],
            n: 0,
            kind: 0,
            dest: 0,
            data: [0; DATA_MAX],
            len: 0,
            command: None,
            at: 0,
            next: 0,
            busy: [false; UNITS],
            decline_boot: false,
            scanning: false,
        }
    }

    /// 버스에 답할 장치가 있는지
    pub(crate) fn present(&self) -> bool {
        self.attached.iter().any(|&a| a) || self.id.iter().any(|&i| i != 0)
    }

    pub(crate) fn reset(&mut self) {
        self.id = [0; UNITS];
        self.idle();
    }

    fn idle(&mut self) {
        (self.step, self.n, self.command) = (Step::Idle, 0, None);
    }

    /// 상태 저장: 펌웨어가 준 번호 (2 바이트). 켤 때만 받는 것이라 잃으면 리셋 전까지 하드가 안 보인다
    pub(crate) fn ids(&self) -> [u8; UNITS] {
        self.id
    }

    pub(crate) fn set_ids(&mut self, id: [u8; UNITS]) {
        self.idle();
        (self.id, self.open, self.req) = (id, false, false);
    }

    /// 위상 네 줄이 바뀜
    pub(crate) fn lines(&mut self, phases: u8) {
        if phases == 0x05 {
            self.reset();
        }
        let (open, req) = (phases & 0x0A == 0x0A, phases & 0x0B == 0x0B);
        if self.open && !open && self.step != Step::Work {
            self.idle();
        }
        let (rise, fall) = (req && !self.req, !req && self.req);
        (self.open, self.req) = (open, req);
        if rise {
            match self.step {
                Step::Idle => self.n = 0,
                Step::Ready => (self.step, self.at, self.next) = (Step::Send, 0, 0),
                _ => {}
            }
        } else if fall && open {
            match self.step {
                Step::Got => self.step = Step::Work,
                Step::Send | Step::Sent => self.idle(),
                _ => {}
            }
        }
    }

    /// 감지 선에 나오는 ACK
    pub(crate) fn ack(&self) -> bool {
        matches!(self.step, Step::Idle | Step::Ready | Step::Send)
    }

    pub(crate) fn pending(&self) -> bool {
        self.step == Step::Work
    }

    /// 본체가 보낸 바이트
    pub(crate) fn write(&mut self, v: u8) {
        if self.step != Step::Idle || !self.req || (self.n == 0 && v != BEGIN) {
            return;
        }
        self.packet[self.n] = v;
        self.n += 1;
        if self.n < 8 {
            return;
        }
        let (odd, groups) = (usize::from(self.packet[6] & 0x7F), usize::from(self.packet[7] & 0x7F));
        if odd > 6 {
            self.n = 0;
            return;
        }
        let whole = 8 + if odd > 0 { odd + 1 } else { 0 } + groups * 8 + 3;
        if self.n < whole {
            return;
        }
        // 우리 것이 아니거나 깨졌으면 ACK 를 내리지 않는다: 펌웨어가 장치 없음으로 안다
        self.n = 0;
        if self.unpack(odd, groups, whole) && self.ours() {
            self.step = Step::Got;
        }
    }

    fn ours(&self) -> bool {
        // 번호 주기(INIT)는 아직 번호 없는 장치가 받는다
        if self.kind == COMMAND && self.data[0] & 0x3F == 5 { self.unnamed().is_some() } else { self.unit().is_some() }
    }

    fn unnamed(&self) -> Option<usize> {
        (0..UNITS).find(|&u| self.attached[u] && self.id[u] == 0)
    }

    fn unit(&self) -> Option<usize> {
        self.id.iter().position(|&i| i != 0 && i == self.dest)
    }

    fn unpack(&mut self, odd: usize, groups: usize, whole: usize) -> bool {
        let p = &self.packet;
        let mut sum = p[1..8].iter().fold(0, |a, b| a ^ b);
        let (mut at, mut len) = (8, 0);
        let mut take = |at: usize, count: usize| {
            for i in 0..count {
                let v = p[at + 1 + i] & 0x7F | (p[at] << (i + 1)) & 0x80;
                self.data[len] = v;
                sum ^= v;
                len += 1;
            }
        };
        if odd > 0 {
            take(at, odd);
            at += odd + 1;
        }
        for _ in 0..groups {
            take(at, 7);
            at += 8;
        }
        (self.dest, self.kind, self.len) = (p[1] & 0x7F, p[3], len);
        p[whole - 1] == END && p[at] & (p[at + 1] << 1 | 1) == sum
    }

    /// 본체가 읽는 바이트. 새 것이면 비트 7 이 서 있다
    pub(crate) fn read(&mut self, now: u64) -> u8 {
        if self.step != Step::Send || now < self.next {
            return 0;
        }
        self.next = now + BYTE;
        let v = self.packet[self.at];
        self.at += 1;
        if self.at == self.n {
            self.step = Step::Sent;
        }
        v
    }

    /// 답 묶음을 만든다. 내용은 `self.data[..len]`
    fn answer(&mut self, from: u8, kind: u8, status: u8, len: usize) {
        let (odd, groups) = (len % 7, len / 7);
        let head = [0x80, 0x80 | from, kind, 0x80, 0x80 | status, 0x80 | odd as u8, 0x80 | groups as u8];
        let sum = head.iter().chain(&self.data[..len]).fold(0, |a, b| a ^ b);
        self.packet[0] = BEGIN;
        self.packet[1..8].copy_from_slice(&head);
        let mut n = 8;
        let (first, rest) = self.data[..len].split_at(odd);
        for part in core::iter::once(first).filter(|f| !f.is_empty()).chain(rest.chunks(7)) {
            self.packet[n] = part.iter().enumerate().fold(0x80, |m, (i, v)| m | (v & 0x80) >> (i + 1));
            for (o, v) in self.packet[n + 1..].iter_mut().zip(part) {
                *o = v | 0x80;
            }
            n += part.len() + 1;
        }
        self.packet[n..n + 3].copy_from_slice(&[sum | 0xAA, sum >> 1 | 0xAA, END]);
        (self.n, self.step, self.command) = (n + 3, Step::Ready, None);
    }

    /// 받은 묶음을 처리한다
    pub(crate) fn service(&mut self, units: &[Option<Unit>; UNITS], io: &mut dyn BlockIo) {
        let mut c = [0; 9];
        c.copy_from_slice(&self.data[..9]);
        let code = c[0] & 0x3F;
        if self.kind == COMMAND && code == 5 {
            let Some(u) = self.unnamed() else { return self.idle() };
            self.id[u] = self.dest;
            // 상태 0 = 뒤에 장치가 더 있음
            let last = if self.unnamed().is_some() { 0 } else { 0x7F };
            return self.answer(self.dest, STATUS, last, 0);
        }
        let Some(u) = self.unit() else { return self.idle() };
        let id = self.dest;
        if self.kind == COMMAND {
            // 쓰기·제어는 내용 묶음이 이어서 온다
            if matches!(code, 2 | 4 | 9) {
                (self.command, self.step, self.n) = (Some(c), Step::Idle, 0);
                return;
            }
            let (error, len) = self.run(u, &c, units[u], io);
            return self.answer(id, if len > 0 { DATA } else { STATUS }, error, len);
        }
        let Some(c) = self.command.take() else { return self.idle() };
        let error = match (c[0] & 0x3F, units[u]) {
            (_, None) => ERR_OFFLINE,
            (2, Some(x)) if x.protect => ERR_PROTECTED,
            (2, Some(x)) if block(&c) >= x.blocks => ERR_BLOCK,
            (2, _) if self.len == 512 => {
                self.busy[u] = true;
                let data = core::array::from_fn(|i| self.data[i]);
                if io.write(u, block(&c), &data) { 0 } else { ERR_IO }
            }
            // 제어: 리셋 등 할 일 없음
            (4, _) => 0,
            _ => ERR_COMMAND,
        };
        self.answer(id, STATUS, error, 0);
    }

    /// 내용을 받지 않는 명령. (오류, 답 내용의 길이)
    fn run(&mut self, u: usize, c: &[u8; 9], unit: Option<Unit>, io: &mut dyn BlockIo) -> (u8, usize) {
        match (c[0] & 0x3F, unit) {
            (0, _) => {
                let blocks = unit.map_or(0, |x| x.blocks);
                let protect = unit.is_some_and(|x| x.protect);
                // 블록 장치, 쓰기·읽기 됨, 디스크 있음, 포맷 됨 / 쓰기 금지
                self.data[0] = 0xE8 | u8::from(unit.is_some()) << 4 | u8::from(protect) << 2;
                self.data[1..4].copy_from_slice(&blocks.to_le_bytes()[..3]);
                match c[4] {
                    0 => (0, 4),
                    3 => {
                        // 이름표: 길이, 16 글자, 종류 = 하드 디스크, 갈아 끼울 수 없음, 판
                        self.data[4] = 8;
                        self.data[5..21].copy_from_slice(b"HARDDISK        ");
                        self.data[21..25].copy_from_slice(&[0x02, 0x20, 0x00, 0x01]);
                        (0, 25)
                    }
                    _ => (ERR_STATUS, 0),
                }
            }
            (1 | 3, None) => (ERR_OFFLINE, 0),
            (1, Some(_)) if block(c) == 0 && self.scanning && core::mem::take(&mut self.decline_boot) => (ERR_OFFLINE, 0),
            (1, Some(x)) if block(c) >= x.blocks => (ERR_BLOCK, 0),
            (1, _) => {
                self.busy[u] = true;
                let mut data = [0; 512];
                if !io.read(u, block(c), &mut data) {
                    return (ERR_IO, 0);
                }
                self.data[..512].copy_from_slice(&data);
                (0, 512)
            }
            (3, Some(x)) => (if x.protect { ERR_PROTECTED } else { 0 }, 0),
            _ => (ERR_COMMAND, 0),
        }
    }
}

fn block(c: &[u8; 9]) -> u32 {
    u32::from_le_bytes([c[4], c[5], c[6], 0])
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;
    use std::vec::Vec;

    struct Ram(Vec<u8>);

    impl BlockIo for Ram {
        fn read(&mut self, u: usize, b: u32, d: &mut [u8; 512]) -> bool {
            d.copy_from_slice(&self.0[b as usize * 512..][..512]);
            u == 1
        }
        fn write(&mut self, u: usize, b: u32, d: &[u8; 512]) -> bool {
            self.0[b as usize * 512..][..512].copy_from_slice(d);
            u == 1
        }
    }

    /// 본체 쪽: 묶음을 보내고 ACK 를 받았는지
    fn send(p: &mut SmartPort, dest: u8, kind: u8, data: &[u8]) -> bool {
        // 같은 짜임새라 보내는 묶음도 `answer` 로 만들고 받는 곳만 고친다
        let mut host = SmartPort::new();
        host.data[..data.len()].copy_from_slice(data);
        host.answer(0, kind, 0, data.len());
        host.packet[1] |= dest;
        let n = host.n;
        // 체크섬에 받는 곳을 더한다
        let sum = host.packet[n - 3] & (host.packet[n - 2] << 1 | 1) ^ dest;
        (host.packet[n - 3], host.packet[n - 2]) = (sum | 0xAA, sum >> 1 | 0xAA);
        assert!(p.ack());
        p.lines(0x0B);
        for v in [0xFF, 0x3F, 0xCF].into_iter().chain(host.packet[..n].iter().copied()) {
            p.write(v);
        }
        let got = !p.ack();
        p.lines(0x0A);
        got
    }

    fn receive(p: &mut SmartPort) -> (u8, Vec<u8>) {
        assert!(p.ack());
        p.lines(0x0B);
        let (mut got, mut now) = (vec![], 0);
        while p.ack() {
            let v = p.read(now);
            now += 7;
            if v & 0x80 != 0 {
                got.push(v);
            }
        }
        p.lines(0x0A);
        let mut host = SmartPort::new();
        host.packet[..got.len()].copy_from_slice(&got);
        assert!(host.unpack(usize::from(got[6] & 0x7F), usize::from(got[7] & 0x7F), got.len()));
        (got[5] & 0x7F, host.data[..host.len].to_vec())
    }

    #[test]
    fn enumerates_reads_and_writes() {
        let mut p = SmartPort::new();
        p.attached = [false, true];
        let mut units = [None, Some(Unit { blocks: 8, protect: false })];
        let mut io = Ram((0..8 * 512).map(|i| (i * 7 ^ i >> 8) as u8).collect());
        p.lines(0x05);
        p.lines(0x00);
        p.lines(0x0A);
        // 번호 주기: 하나뿐이라 첫 장치가 마지막
        assert!(send(&mut p, 2, COMMAND, &[5, 1, 0, 0, 0, 0, 0, 0, 0]));
        p.service(&units, &mut io);
        assert_eq!(receive(&mut p), (0x7F, vec![]));
        assert!(!send(&mut p, 3, COMMAND, &[5, 1, 0, 0, 0, 0, 0, 0, 0]));
        // 상태
        assert!(send(&mut p, 2, COMMAND, &[0, 3, 0, 0, 0, 0, 0, 0, 0]));
        p.service(&units, &mut io);
        assert_eq!(receive(&mut p), (0, vec![0xF8, 8, 0, 0]));
        // 읽기, 없는 블록
        assert!(send(&mut p, 2, COMMAND, &[1, 3, 0, 0, 5, 0, 0, 0, 0]));
        p.service(&units, &mut io);
        assert_eq!(receive(&mut p), (0, io.0[5 * 512..6 * 512].to_vec()));
        assert!(send(&mut p, 2, COMMAND, &[1, 3, 0, 0, 8, 0, 0, 0, 0]));
        p.service(&units, &mut io);
        assert_eq!(receive(&mut p), (ERR_BLOCK, vec![]));
        // 쓰기, 쓰기 금지
        for protect in [false, true] {
            units[1] = Some(Unit { blocks: 8, protect });
            assert!(send(&mut p, 2, COMMAND, &[2, 3, 0, 0, 3, 0, 0, 0, 0]));
            p.service(&units, &mut io);
            assert!(send(&mut p, 2, DATA, &[if protect { 1 } else { 0xC5 }; 512]));
            p.service(&units, &mut io);
            assert_eq!(receive(&mut p), (if protect { ERR_PROTECTED } else { 0 }, vec![]));
            assert_eq!(io.0[3 * 512], 0xC5);
        }
        // 부팅을 한 번 사양한 다음에는 준다
        (p.decline_boot, p.scanning) = (true, true);
        for want in [ERR_OFFLINE, 0] {
            assert!(send(&mut p, 2, COMMAND, &[1, 3, 0, 0, 0, 0, 0, 0, 0]));
            p.service(&units, &mut io);
            assert_eq!(receive(&mut p).0, want);
        }
    }
}
