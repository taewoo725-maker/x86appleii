// made in Kim.T.W. 수정일 : 2026-12-10
//! SC-88 보조 MCU 모형.
//!
//! 이식 원본: gearmulator `source/ronaldo/88emu/88lib/mcu/sc88_submcu.{h,cpp}` (GPL-3.0).
//!
//! 본체 CPU(H8/500)는 MIDI 바이트를 직접 보지 못한다. 따로 있는 보조 MCU가
//! 입력 세 곳(IN A, IN B, COMPUTER)의 바이트를 읽어 해석하고,
//! 다 만든 기록(`Record`)을 우편함으로 넘겨 준다. 이 파일이 그 보조 MCU 역할이다.
//!
//! - 입력 하나마다 달리기 상태(running status)와 시스템 익스클루시브 모으기 상태를 따로 가진다.
//! - 우편함 자체(공유 RAM, IRQ2, 읽으면 확인하는 약속, 받는 속도 맞추기)는 보드가 맡는다.
//! - 보내는 쪽 고리(송신 링)는 DIN MIDI 속도(31250 baud)로 여기서 비운다.
//!
//! 동작을 멈추지 않게 하려고 힙을 쓰지 않는다. C++ 의 `std::function` 출력구와 `std::deque`,
//! `std::vector` 는 모두 고정 크기 배열로 바꿨다.
//!
//! - 기록은 [`Sc88SubMcu::pop_record`] 로 하나씩 꺼낸다.
//! - 밖으로 나가는 MIDI 바이트는 [`Sc88SubMcu::pop_midi_out`] 이나
//!   [`Sc88SubMcu::read_midi_out`] 으로 꺼낸다.

/// 입력 개수: IN A, IN B, COMPUTER.
pub const SOURCE_COUNT: usize = 3;

/// 송신 링 읽기 위치가 들어 있는 공유 RAM 주소.
pub const TX_READ: usize = 0xd4;
/// 송신 링 쓰기 위치가 들어 있는 공유 RAM 주소.
pub const TX_WRITE: usize = 0xd5;

/// 보조 MCU 공유 RAM 창(256바이트). 보드가 가지고 있다가 호출 때마다 빌려 준다.
pub type SharedRam = [u8; 0x100];

/// 기록 하나에 실리는 덩어리의 최대 크기(7비트 포인터라서 0x7f).
pub const MAX_PAYLOAD: usize = 0x7f;

/// 기록 대기줄 크기. DT1 하나가 두 덩어리, RQ1 한 개가 한 기록이다.
/// 보드가 와이어 속도로 꺼내므로 64개면 충분하다. 넘치면 새 기록을 버린다(`dropped_records`).
pub const RECORD_QUEUE_CAP: usize = 64;
/// 대기줄 끝의 몇 칸은 E1(송신 깨우기)만 쓸 수 있게 남겨 둔다.
const RECORD_RESERVE: usize = 4;

/// 나가는 MIDI 바이트 줄 크기. 넘치면 새 바이트를 버린다(`dropped_midi_out`).
pub const MIDI_OUT_CAP: usize = 1024;

/// 송신 링에서 아직 안 보낸 꾸러미를 담는 줄 크기.
/// 링이 156바이트이고 꾸러미는 4바이트 이상이므로 동시에 39개를 넘을 수 없다.
pub const OUT_QUEUE_CAP: usize = 40;
/// 꾸러미 하나의 최대 길이(링 크기 때문에 실제로는 148 이하).
const OUT_PACKET_MAX: usize = 152;

/// 한 입력에서 모아 두는 SysEx 의 최대 크기(펌웨어가 받아 주는 크기보다 크다).
const MAX_SYSEX_BYTES: usize = 0x100;

const OP_SYSEX_CONTINUE: u8 = 0xe7;
const OP_SYSEX_ERROR: u8 = 0xe0;
const OP_SYSEX_UNI_NON_RT: u8 = 0xee;
const OP_SYSEX_UNI_RT: u8 = 0xef;

/// 우편함 기록 하나. ISR(00:0bc2)이 읽는 모양 그대로다.
#[derive(Clone, Copy)]
pub struct Record {
    /// 선로에서 오는 데 걸린 바이트 수.
    pub wire_bytes: u8,
    /// 우편함 명령 번호.
    pub command: u8,
    /// 비트 0-3 채널, 4-5 입력, 6 뒤에 더 있음, 7 벌크 경로.
    pub channel: u8,
    /// 데이터 1, 벌크이면 실린 길이.
    pub param1: u8,
    /// 데이터 2, 벌크이면 공유 RAM 포인터.
    pub param2: u8,
    payload: [u8; MAX_PAYLOAD],
    payload_len: u8,
}

impl Record {
    /// 빈 기록(wire_bytes 3).
    pub const fn new() -> Self {
        Self {
            wire_bytes: 3,
            command: 0,
            channel: 0,
            param1: 0,
            param2: 0,
            payload: [0; MAX_PAYLOAD],
            payload_len: 0,
        }
    }

    /// 벌크 덩어리. 기록을 올릴 때 공유 RAM 의 `param2` 자리에 복사한다. 일반 메시지는 비어 있다.
    pub fn payload(&self) -> &[u8] {
        &self.payload[..self.payload_len as usize]
    }

    fn set_payload(&mut self, data: &[u8]) {
        let n = data.len().min(MAX_PAYLOAD);
        self.payload[..n].copy_from_slice(&data[..n]);
        self.payload_len = n as u8;
    }
}

impl Default for Record {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
struct Source {
    running_status: u8,
    data: [u8; 2],
    have: u8,
    bytes_this_message: u8,
    in_sysex: bool,
    sysex_overrun: bool,
    sysex: [u8; MAX_SYSEX_BYTES],
    sysex_len: usize,
}

impl Source {
    const fn new() -> Self {
        Self {
            running_status: 0,
            data: [0; 2],
            have: 0,
            bytes_this_message: 0,
            in_sysex: false,
            sysex_overrun: false,
            sysex: [0; MAX_SYSEX_BYTES],
            sysex_len: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct OutputPacket {
    bytes: [u8; OUT_PACKET_MAX],
    len: usize,
    end: u8,
    offset: usize,
}

impl OutputPacket {
    const fn new() -> Self {
        Self {
            bytes: [0; OUT_PACKET_MAX],
            len: 0,
            end: 0,
            offset: 0,
        }
    }
}

/// 기록 대기줄(고정 링).
struct RecordQueue {
    items: [Record; RECORD_QUEUE_CAP],
    head: usize,
    len: usize,
    dropped: u32,
}

impl RecordQueue {
    const fn new() -> Self {
        Self {
            items: [Record::new(); RECORD_QUEUE_CAP],
            head: 0,
            len: 0,
            dropped: 0,
        }
    }

    fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    /// 일반 기록이 쓸 수 있는 빈 칸 수.
    fn free(&self) -> usize {
        (RECORD_QUEUE_CAP - RECORD_RESERVE).saturating_sub(self.len)
    }

    fn push_raw(&mut self, r: &Record) -> bool {
        if self.len >= RECORD_QUEUE_CAP {
            self.dropped = self.dropped.wrapping_add(1);
            return false;
        }
        let at = (self.head + self.len) % RECORD_QUEUE_CAP;
        self.items[at] = *r;
        self.len += 1;
        true
    }

    /// 일반 기록: 남겨 둔 칸은 건드리지 않는다. 가득이면 새 기록을 버린다.
    fn push(&mut self, r: &Record) {
        if self.free() == 0 {
            self.dropped = self.dropped.wrapping_add(1);
            return;
        }
        self.push_raw(r);
    }

    fn pop(&mut self) -> Option<Record> {
        if self.len == 0 {
            return None;
        }
        let r = self.items[self.head];
        self.head = (self.head + 1) % RECORD_QUEUE_CAP;
        self.len -= 1;
        Some(r)
    }
}

/// 주소 블록과 가운데 주소로 펌웨어의 명령 번호를 만든다. 모르는 블록은 0.
fn address_opcode(block: u8, middle: u8) -> u8 {
    let family = match block {
        0x00 => 0x20,
        0x08 => 0x28,
        0x0c => 0x30,
        0x0f => 0x38,
        0x10 => 0x10,
        0x18 => 0x18,
        0x20 => 0x40,
        0x21 => 0x50,
        0x22 => 0xa0,
        0x23 => 0xb0,
        0x24 => 0xb1,
        0x25 => 0xb2,
        0x26 => 0xb3,
        0x27 => 0xb4,
        0x28 => 0x48,
        0x29 => 0x58,
        0x2a => 0xa8,
        0x2b => 0xb8,
        0x40 => 0x60,
        0x41 => 0x80,
        0x48 => 0x68,
        0x49 => 0x88,
        0x50 => 0x70,
        0x51 => 0x90,
        0x58 => 0x78,
        0x59 => 0x98,
        _ => return 0,
    };
    family | (middle >> 4)
}

/// SC-88 / SC-88Pro 보조 MCU.
pub struct Sc88SubMcu {
    out_queue: [OutputPacket; OUT_QUEUE_CAP],
    out_head: usize,
    out_len: usize,
    midi_out: [u8; MIDI_OUT_CAP],
    midi_out_head: usize,
    midi_out_len: usize,
    output_phase: u32,
    output_pause: u32,
    records: RecordQueue,
    dropped_midi_out: u32,
    stage_offset: u16,
    stage_capacity: u16,
    sources: [Source; SOURCE_COUNT],
}

impl Sc88SubMcu {
    /// `stage_offset`/`stage_capacity`: 보드가 벌크 덩어리에 내주는 공유 RAM 창(우편함 레지스터 바깥).
    pub const fn new(stage_offset: u16, stage_capacity: u16) -> Self {
        Self {
            out_queue: [OutputPacket::new(); OUT_QUEUE_CAP],
            out_head: 0,
            out_len: 0,
            midi_out: [0; MIDI_OUT_CAP],
            midi_out_head: 0,
            midi_out_len: 0,
            output_phase: 0,
            output_pause: 0,
            records: RecordQueue::new(),
            dropped_midi_out: 0,
            stage_offset,
            stage_capacity,
            sources: [Source::new(); SOURCE_COUNT],
        }
    }

    /// 모든 상태를 처음으로 되돌린다(대기줄 포함, 버린 개수는 유지).
    pub fn reset(&mut self) {
        self.sources = [Source::new(); SOURCE_COUNT];
        self.records.clear();
        self.out_head = 0;
        self.out_len = 0;
        self.midi_out_head = 0;
        self.midi_out_len = 0;
        self.output_phase = 0;
        self.output_pause = 0;
    }

    /// 대기줄이 가득 차서 버린 기록 수.
    pub fn dropped_records(&self) -> u32 {
        self.records.dropped
    }

    /// 나가는 MIDI 줄이 가득 차서 버린 바이트 수.
    pub fn dropped_midi_out(&self) -> u32 {
        self.dropped_midi_out
    }

    /// 보드가 아직 안 꺼낸 기록 수.
    pub fn pending_records(&self) -> usize {
        self.records.len
    }

    /// 다음 우편함 기록을 꺼낸다. 없으면 `None`.
    pub fn pop_record(&mut self) -> Option<Record> {
        self.records.pop()
    }

    /// 나가는 MIDI 바이트 하나를 꺼낸다. 없으면 `None`.
    pub fn pop_midi_out(&mut self) -> Option<u8> {
        if self.midi_out_len == 0 {
            return None;
        }
        let b = self.midi_out[self.midi_out_head];
        self.midi_out_head = (self.midi_out_head + 1) % MIDI_OUT_CAP;
        self.midi_out_len -= 1;
        Some(b)
    }

    /// 나가는 MIDI 바이트를 `out` 에 가능한 만큼 꺼내고 개수를 돌려준다.
    pub fn read_midi_out(&mut self, out: &mut [u8]) -> usize {
        let mut n = 0;
        while n < out.len() {
            match self.pop_midi_out() {
                Some(b) => {
                    out[n] = b;
                    n += 1;
                }
                None => break,
            }
        }
        n
    }

    fn write_midi_out(&mut self, b: u8) {
        if self.midi_out_len >= MIDI_OUT_CAP {
            self.dropped_midi_out = self.dropped_midi_out.wrapping_add(1);
            return;
        }
        let at = (self.midi_out_head + self.midi_out_len) % MIDI_OUT_CAP;
        self.midi_out[at] = b;
        self.midi_out_len += 1;
    }

    /// 송신 링을 처음 상태(0x24)로 둔다. 두 펌웨어 모두 링이 0xc0 에서 0x24 로 돌아온다.
    pub fn start_output(&mut self, ram: &mut SharedRam) {
        ram[TX_READ] = 0x24;
        ram[TX_WRITE] = 0x24;
        self.out_head = 0;
        self.out_len = 0;
        self.output_phase = 0;
        self.output_pause = 0;
    }

    /// 펌웨어가 쓰기 위치를 `write` 로 올렸을 때 부른다. 새 꾸러미를 복사해 둔다.
    ///
    /// 앞에 길이 바이트가 있고 꾸러미는 4바이트 단위로 채워진다.
    /// 받는 우편함도 같은 RAM 을 쓰므로 올리는 순간에 복사해 둔다.
    pub fn commit_output(&mut self, ram: &SharedRam, write: u8) {
        let mut pos = ram[TX_WRITE];
        if !(0x24..0xc0).contains(&pos) || !(0x24..0xc0).contains(&write) || pos == write {
            return;
        }
        let available = (write as usize + 0x9c - pos as usize) % 0x9c;
        let length = ram[pos as usize] as usize;
        if length == 0 || ((length + 4) & !3) != available || length > OUT_PACKET_MAX {
            return;
        }
        if self.out_len >= OUT_QUEUE_CAP {
            return;
        }
        let at = (self.out_head + self.out_len) % OUT_QUEUE_CAP;
        let packet = &mut self.out_queue[at];
        packet.end = write;
        packet.len = length;
        packet.offset = 0;
        for slot in packet.bytes.iter_mut().take(length) {
            pos += 1;
            if pos == 0xc0 {
                pos = 0x24;
            }
            *slot = ram[pos as usize];
        }
        self.out_len += 1;
    }

    /// 표본 하나마다 부른다. 31250 baud 로 바이트를 하나씩 내보낸다.
    pub fn clock_output(&mut self, ram: &mut SharedRam, sample_rate: u32) {
        if self.output_pause != 0 {
            self.output_pause -= 1;
            return;
        }
        if self.out_len == 0 {
            self.output_phase = 0;
            return;
        }
        let head = self.out_head;
        let packet = self.out_queue[head];
        let mut offset = packet.offset;
        if offset == 0 && packet.len == 3 && packet.bytes[0] == 0xff && packet.bytes[1] == 0 {
            // FF 00 xx 는 보조 MCU 지연 명령이다. MIDI 시스템 리셋이 아니다.
            self.output_pause = (packet.bytes[2] as u64 * sample_rate as u64 / 1000) as u32;
            offset = packet.len;
        } else {
            self.output_phase = self.output_phase.wrapping_add(3125); // 한 바이트 10비트
            if self.output_phase < sample_rate {
                return;
            }
            self.output_phase -= sample_rate;
            self.write_midi_out(packet.bytes[offset]);
            offset += 1;
        }
        self.out_queue[head].offset = offset;
        if offset == packet.len {
            ram[TX_READ] = packet.end;
            self.out_head = (self.out_head + 1) % OUT_QUEUE_CAP;
            self.out_len -= 1;
            // E1: 송신 링 자리를 기다리는 펌웨어 작업을 깨운다(SC-88 00:0cc7).
            let mut ready = Record::new();
            ready.command = 0xe1;
            ready.wire_bytes = 0;
            self.records.push_raw(&ready);
        }
    }

    /// 입력 `source`(0..3)에서 온 선로 바이트 하나. 다 만든 기록은 `pop_record` 로 나온다.
    pub fn midi_in(&mut self, source: u8, byte: u8) {
        let si = source as usize;
        if si >= SOURCE_COUNT {
            return;
        }
        // 실시간 바이트는 어디서든 올 수 있고 모으기 상태를 건드리지 않는다. 그냥 삼킨다.
        if byte >= 0xf8 {
            return;
        }
        let stage_offset = self.stage_offset;
        let stage_capacity = self.stage_capacity;
        let q = &mut self.records;
        let s = &mut self.sources[si];

        s.bytes_this_message = s.bytes_this_message.wrapping_add(1);

        if byte >= 0x80 {
            // 실시간이 아닌 상태 바이트는 진행 중인 SysEx 를 끝낸다. F7 만 유효한 메시지로 만든다.
            if s.in_sysex {
                s.in_sysex = false;
                if byte == 0xf7 && !s.sysex_overrun {
                    end_of_sysex(q, stage_offset, stage_capacity, source, &s.sysex[..s.sysex_len]);
                    s.sysex_len = 0;
                    return;
                }
                s.sysex_len = 0;
            }
            if byte == 0xf0 {
                s.in_sysex = true;
                s.sysex_overrun = false;
                s.sysex[0] = byte;
                s.sysex_len = 1;
                s.running_status = 0;
                s.bytes_this_message = 1;
                return;
            }
            if byte >= 0xf1 {
                // 시스템 공통(F1-F6): 달리기 상태만 지운다.
                s.running_status = 0;
                s.have = 0;
                s.bytes_this_message = 0;
                return;
            }
            s.running_status = byte;
            s.have = 0;
            s.bytes_this_message = 1;
            return;
        }

        // 데이터 바이트.
        if s.in_sysex {
            if s.sysex_len >= MAX_SYSEX_BYTES {
                s.sysex_overrun = true;
            } else {
                s.sysex[s.sysex_len] = byte;
                s.sysex_len += 1;
            }
            return;
        }
        if s.running_status == 0 {
            return;
        }
        s.data[s.have as usize] = byte;
        s.have += 1;
        let status = s.running_status & 0xf0;
        let need = if status == 0xc0 || status == 0xd0 { 1 } else { 2 };
        if s.have >= need {
            // 채널 음성 메시지 완성: 명령 = (상태 >> 4) - 7.
            let mut r = Record::new();
            r.command = (status >> 4) - 7;
            r.channel = (s.running_status & 0x0f) | (source << 4);
            r.param1 = s.data[0];
            r.param2 = if s.have > 1 { s.data[1] } else { 0 };
            r.wire_bytes = s.bytes_this_message.max(1);
            s.have = 0;
            s.bytes_this_message = 0;
            q.push(&r);
        }
    }
}

fn checksum_ok(bytes: &[u8]) -> bool {
    bytes.iter().fold(0u8, |a, &b| a.wrapping_add(b)) & 0x7f == 0
}

/// F7 로 끝난 SysEx 하나를 분류해 기록으로 만든다. `sx` 는 F0 부터 체크섬까지(F7 은 없음).
fn end_of_sysex(q: &mut RecordQueue, off: u16, cap: u16, source: u8, sx: &[u8]) {
    if sx.len() < 3 {
        return;
    }
    // 범용 메시지(GM System On / Master Volume)는 원시 전달.
    if sx[1] == 0x7e || sx[1] == 0x7f {
        if sx[1] == 0x7e && sx.len() >= 5 && sx[3] == 0x09 {
            raw_transfer(q, off, cap, source, OP_SYSEX_UNI_NON_RT, sx);
        } else if sx[1] == 0x7f && sx.len() >= 7 && sx[3] == 0x04 && sx[4] == 0x01 {
            raw_transfer(q, off, cap, source, OP_SYSEX_UNI_RT, sx);
        }
        return;
    }
    // 야마하 XG: Pro 펌웨어의 EC.
    if sx[1] == 0x43 {
        if sx.len() >= 8 && sx[2] == 0x10 && sx[3] == 0x4c {
            raw_transfer(q, off, cap, source, 0xec, sx);
        }
        return;
    }
    // 롤랜드 DT1 / RQ1.
    if sx[1] != 0x41 {
        return;
    }
    if sx.len() < 6 {
        return;
    }
    // 화면 블록(0x10 대)은 모델 ID 0x45 로 온다.
    let display_model = sx[3] == 0x45 && sx.len() >= 7 && (sx[5] & 0xf0) == 0x10;
    if sx[3] != 0x42 && !display_model {
        return;
    }
    if sx[4] == 0x11 {
        if sx[3] == 0x42 {
            request(q, off, source, sx);
        }
        return;
    }
    if sx[4] != 0x12 {
        return;
    }
    decoded_transfer(q, off, cap, source, sx);
}

/// 롤랜드 RQ1: F0 41 dev 42 11 a1 a2 a3 s1 s2 s3 sum. 답은 CPU 가 만든다.
/// 길이 바이트의 7번 비트를 세운 벌크 기록으로 올리고, 헤더(41 dev 42 11)를 그대로 싣는다.
fn request(q: &mut RecordQueue, off: u16, source: u8, sx: &[u8]) {
    const RQ1_SIZE: usize = 12;
    const ADDR: usize = 5;
    if sx.len() != RQ1_SIZE {
        return;
    }
    if !checksum_ok(&sx[ADDR..]) {
        let mut e = Record::new();
        e.command = OP_SYSEX_ERROR;
        e.channel = source << 4;
        e.param1 = 3;
        e.wire_bytes = (RQ1_SIZE + 1) as u8;
        q.push(&e);
        return;
    }
    let middle = sx[ADDR + 1];
    let command = address_opcode(sx[ADDR], middle);
    if command == 0 {
        return;
    }
    let mut r = Record::new();
    r.command = command;
    r.channel = 0x80 | (source << 4) | (middle & 0x0f);
    r.param1 = 0x80 | (RQ1_SIZE as u8 - 1);
    r.param2 = off as u8;
    r.set_payload(&sx[1..]);
    r.wire_bytes = (RQ1_SIZE + 1) as u8;
    q.push(&r);
}

/// 원시 전달: 제조사 바이트부터 끝까지를 그대로 싣는다.
fn raw_transfer(q: &mut RecordQueue, off: u16, cap: u16, source: u8, command: u8, sx: &[u8]) {
    let length = sx.len() - 1;
    if length > MAX_PAYLOAD.min(cap as usize) {
        return;
    }
    let mut r = Record::new();
    r.command = command;
    r.channel = 0x80 | (source << 4);
    r.param1 = length as u8;
    r.param2 = off as u8;
    r.set_payload(&sx[1..]);
    r.wire_bytes = (sx.len() + 1) as u8;
    q.push(&r);
}

/// 롤랜드 DT1: F0 41 dev 42 12 a1 a2 a3 data.. sum. 풀어서 덩어리(<=0x7f)로 나눠 올린다.
fn decoded_transfer(q: &mut RecordQueue, off: u16, cap: u16, source: u8, sx: &[u8]) {
    const ADDR: usize = 5;
    const HEADER: usize = 4;
    // 펌웨어가 받아 주는 최대 크기(00:0daa).
    const MAX_LEN: usize = 0x8a + 7 - 1;
    let src = source << 4;
    if sx.len() < ADDR + 4 {
        return;
    }
    // 체크섬이 안 맞으면 E0(Check Sum Error) 기록.
    if !checksum_ok(&sx[ADDR..]) {
        let mut e = Record::new();
        e.command = OP_SYSEX_ERROR;
        e.channel = src;
        e.param1 = 3;
        e.wire_bytes = (sx.len() + 1).min(255) as u8;
        q.push(&e);
        return;
    }
    let body = sx.len() - ADDR;
    let mut command = sx[ADDR];
    let mut src_bits = src;
    if command < 0x10 {
        command = 0x20;
    }
    // 모듈 B 주소(0x50-0x5f)는 A 주소 + IN B 로 바꾸고 체크섬을 맞춘다.
    let mut address_delta = 0u8;
    if (0x50..=0x5f).contains(&command) {
        command -= 0x10;
        src_bits = 1 << 4;
        address_delta = 0x10;
    }
    let chunk_max = MAX_PAYLOAD.min(cap as usize);
    if chunk_max == 0 {
        return;
    }
    let len = HEADER + body;
    if len > MAX_LEN {
        return;
    }
    let mut staged = [0u8; MAX_LEN];
    staged[HEADER..len].copy_from_slice(&sx[ADDR..]);
    if address_delta != 0 {
        staged[HEADER] = command;
        staged[len - 1] = (staged[len - 1].wrapping_add(address_delta)) & 0x7f;
    }
    // 덩어리가 다 들어갈 자리가 없으면 하나도 올리지 않는다(반쪽 전송 방지).
    let chunks = len.div_ceil(chunk_max);
    if q.free() < chunks {
        q.dropped = q.dropped.wrapping_add(1);
        return;
    }
    let mut sent = 0;
    let mut first = true;
    while sent < len {
        let take = (len - sent).min(chunk_max);
        let more = sent + take < len;
        let mut r = Record::new();
        r.command = if first { command } else { OP_SYSEX_CONTINUE };
        r.channel = 0x80 | src_bits | if more { 0x40 } else { 0 };
        r.param1 = take as u8;
        r.param2 = off as u8;
        r.set_payload(&staged[sent..sent + take]);
        // 선로 비용: 첫 덩어리는 5바이트 머리(헤더 4바이트 대신), 마지막은 F7 하나가 더 붙는다.
        let mut wire = take;
        if first {
            wire += ADDR - HEADER;
        }
        if !more {
            wire += 1;
        }
        r.wire_bytes = wire.min(255) as u8;
        q.push(&r);
        sent += take;
        first = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fx {
        mcu: Sc88SubMcu,
        ram: SharedRam,
        records: [Record; 64],
        count: usize,
        out: [u8; 512],
        out_len: usize,
    }

    impl Fx {
        fn new() -> Self {
            let mut f = Self {
                mcu: Sc88SubMcu::new(0x14, 0x6c),
                ram: [0; 0x100],
                records: [Record::new(); 64],
                count: 0,
                out: [0; 512],
                out_len: 0,
            };
            f.mcu.start_output(&mut f.ram);
            f
        }
        fn run(&mut self, n: u32) {
            for _ in 0..n {
                self.mcu.clock_output(&mut self.ram, 32000);
            }
        }
        fn input(&mut self, bytes: &[u8], source: u8) {
            for &b in bytes {
                self.mcu.midi_in(source, b);
            }
        }
        /// 쌓인 기록을 모아 온다.
        fn collect(&mut self) -> &[Record] {
            while let Some(r) = self.mcu.pop_record() {
                self.records[self.count] = r;
                self.count += 1;
            }
            &self.records[..self.count]
        }
        fn clear(&mut self) {
            self.collect();
            self.count = 0;
        }
        fn drain_out(&mut self) -> &[u8] {
            while let Some(b) = self.mcu.pop_midi_out() {
                self.out[self.out_len] = b;
                self.out_len += 1;
            }
            &self.out[..self.out_len]
        }
        fn publish(&mut self, bytes: &[u8]) -> u8 {
            let start = self.ram[TX_WRITE];
            let mut pos = start;
            self.ram[pos as usize] = bytes.len() as u8;
            for &b in bytes {
                pos += 1;
                if pos == 0xc0 {
                    pos = 0x24;
                }
                self.ram[pos as usize] = b;
            }
            let padded = (bytes.len() + 4) & !3;
            let end = (0x24 + (start as usize - 0x24 + padded) % 0x9c) as u8;
            self.mcu.commit_output(&self.ram, end);
            self.ram[TX_WRITE] = end;
            end
        }
    }

    /// 주소 + 데이터에 맞는 DT1 체크섬을 붙여 SysEx(F0 ~ 체크섬)를 만든다.
    fn dt1(buf: &mut [u8], addr: [u8; 3], data: &[u8]) -> usize {
        buf[..5].copy_from_slice(&[0xf0, 0x41, 0x10, 0x42, 0x12]);
        buf[5..8].copy_from_slice(&addr);
        buf[8..8 + data.len()].copy_from_slice(data);
        let n = 8 + data.len();
        let sum: u32 = buf[5..n].iter().map(|&b| b as u32).sum();
        buf[n] = ((0x80 - (sum & 0x7f)) & 0x7f) as u8;
        n + 1
    }

    #[test]
    fn output_ring() {
        let mut f = Fx::new();
        f.ram[TX_READ] = 0xbc;
        f.ram[TX_WRITE] = 0xbc;
        let message = [0xf0, 0x41, 0x10, 0x42, 0x12, 0x40, 0, 0x7f, 0, 0x41, 0xf7];
        let end = f.publish(&message);
        assert_eq!(end, 0x2c);
        for b in f.ram[..0xc0].iter_mut() {
            *b = 0;
        }
        f.run(112);
        assert_eq!(f.drain_out().len(), 10);
        assert_eq!(f.collect().len(), 0);
        f.run(1);
        let out = f.drain_out();
        assert_eq!(out, &message);
        assert_eq!(f.ram[TX_READ], end);
        let recs = f.collect();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].command, 0xe1);
        assert_eq!(recs[0].wire_bytes, 0);
    }

    #[test]
    fn delay_and_reset() {
        let mut f = Fx::new();
        f.publish(&[0xff, 0, 45]);
        f.publish(&[0x90, 60, 100]);
        f.run(1441);
        assert_eq!(f.drain_out().len(), 0);
        f.run(31);
        let out = f.drain_out();
        assert_eq!(out.len(), 3);
        assert_eq!(out[0], 0x90);
        f.publish(&[0x90, 61, 100]);
        f.mcu.reset();
        f.mcu.start_output(&mut f.ram);
        f.run(1000);
        f.out_len = 0;
        assert_eq!(f.drain_out().len(), 0);
        assert_eq!(f.ram[TX_READ], f.ram[TX_WRITE]);
    }

    #[test]
    fn raw_requests() {
        let mut f = Fx::new();
        f.input(&[0xf0, 0x43, 0x10, 0x4c, 0, 0, 0x7e, 0, 0xf7], 0);
        let r = f.collect();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].command, 0xec);
        assert_eq!(r[0].param1, 7);
        assert_eq!(r[0].payload()[0], 0x43);
        assert_eq!(r[0].wire_bytes, 9);
    }

    #[test]
    fn requests() {
        let mut f = Fx::new();
        f.input(&[0xf0, 0x41, 0x10, 0x42, 0x11, 0x40, 0x11, 0x19, 0, 0, 1, 0x15, 0xf7], 1);
        let r = f.collect();
        assert_eq!(r.len(), 1);
        let level = r[0];
        assert_eq!(level.command, 0x61);
        assert_eq!(level.channel, 0x91);
        assert_eq!(level.param1, 0x8b);
        assert_eq!(level.param2, 0x14);
        assert_eq!(level.wire_bytes, 13);
        assert_eq!(level.payload(), &[0x41, 0x10, 0x42, 0x11, 0x40, 0x11, 0x19, 0, 0, 1, 0x15]);

        f.clear();
        f.input(&[0xf0, 0x41, 0x10, 0x42, 0x11, 0x50, 0x00, 0x04, 0, 0, 1, 0x2b, 0xf7], 0);
        f.input(&[0xf0, 0x41, 0x10, 0x42, 0x11, 0x41, 0x02, 0x3c, 0, 0, 1, 0x00, 0xf7], 0);
        f.input(&[0xf0, 0x41, 0x10, 0x42, 0x11, 0x0c, 0, 0, 0, 0, 0, 0x74, 0xf7], 1);
        let r = f.collect();
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].command, 0x70);
        assert_eq!(r[0].channel, 0x80);
        assert_eq!(r[1].command, 0x80);
        assert_eq!(r[1].channel, 0x82);
        assert_eq!(r[2].command, 0x30);
        assert_eq!(r[2].channel, 0x90);

        f.clear();
        f.input(&[0xf0, 0x41, 0x10, 0x42, 0x11, 0x40, 0x11, 0x19, 0, 0, 1, 0x16, 0xf7], 0);
        let r = f.collect();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].command, 0xe0);
        assert_eq!(r[0].param1, 3);
        f.clear();
        f.input(&[0xf0, 0x41, 0x10, 0x42, 0x11, 0x40, 0x11, 0x19, 1, 0x15, 0xf7], 0);
        f.input(&[0xf0, 0x41, 0x10, 0x42, 0x11, 0x30, 0, 0, 0, 0, 1, 0x4f, 0xf7], 0);
        assert!(f.collect().is_empty());
    }

    #[test]
    fn universal_messages() {
        let mut f = Fx::new();
        f.input(&[0xf0, 0x7e, 0x7f, 0x09, 0x01, 0xf7], 1);
        f.input(&[0xf0, 0x7f, 0x7f, 0x04, 0x01, 0x00, 0x64, 0xf7], 0);
        f.input(&[0xf0, 0x7e, 0x7f, 0x06, 0x01, 0xf7], 0);
        let r = f.collect();
        assert_eq!(r.len(), 2);
        let gm = r[0];
        assert_eq!(gm.command, 0xee);
        assert_eq!(gm.channel, 0x90);
        assert_eq!(gm.param1, 4);
        assert_eq!(gm.param2, 0x14);
        assert_eq!(gm.payload(), &[0x7e, 0x7f, 0x09, 0x01]);
        let v = r[1];
        assert_eq!(v.command, 0xef);
        assert_eq!(v.channel, 0x80);
        assert_eq!(v.param1, 6);
        assert_eq!(v.payload(), &[0x7f, 0x7f, 0x04, 0x01, 0x00, 0x64]);
    }

    #[test]
    fn channel_message_rx_port() {
        for part in 0..32u8 {
            let mut f = Fx::new();
            let checksum = ((-1i32 - part as i32) & 0x7f) as u8;
            f.input(&[0xf0, 0x41, 0x10, 0x42, 0x12, 0, 1, part, 0, checksum, 0xf7], 1);
            let r = f.collect();
            assert_eq!(r.len(), 1);
            assert_eq!(r[0].command, 0x20);
            assert_eq!(r[0].channel, 0x90);
            assert_eq!(r[0].payload(), &[0, 0, 0, 0, 0, 1, part, 0, checksum]);
            f.input(&[0x90, 60, 100], 0);
            let r = f.collect();
            assert_eq!(r.len(), 2);
            assert_eq!(r[1].channel, 0);
        }
        let mut f = Fx::new();
        f.input(&[0xf0, 0x41, 0x10, 0x42, 0x12, 0, 1, 0x10, 0, 0x70, 0xf7], 0);
        let r = f.collect();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].command, 0xe0);
        f.clear();
        f.input(&[0xf0, 0x41, 0x10, 0x42, 0x12, 0, 0, 0x7f, 1, 0, 0xf7], 0);
        let r = f.collect();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].command, 0x20);
    }

    #[test]
    fn low_blocks() {
        for block in [0x08u8, 0x0c] {
            let mut f = Fx::new();
            let checksum = ((0x80 - ((block as u32 + 0x20 + 0x04 + 0x01) & 0x7f)) & 0x7f) as u8;
            f.input(&[0xf0, 0x41, 0x10, 0x42, 0x12, block, 0x20, 0x04, 0x01, checksum, 0xf7], 0);
            let r = f.collect();
            assert_eq!(r.len(), 1);
            assert_eq!(r[0].command, 0x20);
            assert_eq!(r[0].channel, 0x80);
            assert_eq!(r[0].payload(), &[0, 0, 0, 0, block, 0x20, 0x04, 0x01, checksum]);
        }
        let mut f = Fx::new();
        f.input(&[0xf0, 0x41, 0x10, 0x42, 0x12, 0x40, 0x41, 0x19, 0x00, 0x66, 0xf7], 0);
        let r = f.collect();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].command, 0x40);
    }

    // ---- 아래는 이식하면서 더한 시험 ----

    #[test]
    fn running_status() {
        let mut f = Fx::new();
        f.input(&[0x93, 60, 100, 62, 101, 0xc2, 5, 7], 2);
        let r = f.collect();
        assert_eq!(r.len(), 4);
        assert_eq!((r[0].command, r[0].channel, r[0].param1, r[0].param2), (2, 0x23, 60, 100));
        assert_eq!(r[0].wire_bytes, 3);
        // 달리기 상태: 상태 바이트가 없어서 한 바이트 덜 든다.
        assert_eq!((r[1].command, r[1].param1, r[1].param2, r[1].wire_bytes), (2, 62, 101, 2));
        assert_eq!((r[2].command, r[2].channel, r[2].param1, r[2].param2), (5, 0x22, 5, 0));
        assert_eq!(r[2].wire_bytes, 2);
        assert_eq!((r[3].command, r[3].param1, r[3].wire_bytes), (5, 7, 1));
        // 상태 없이 온 데이터 바이트는 버린다.
        let mut f = Fx::new();
        f.input(&[1, 2, 3], 0);
        assert!(f.collect().is_empty());
        // 잘못된 입력 번호는 무시한다.
        f.input(&[0x90, 1, 1], 3);
        assert!(f.collect().is_empty());
    }

    #[test]
    fn running_status_cleared_by_system() {
        let mut f = Fx::new();
        f.input(&[0x90, 60, 100, 0xf6, 61, 100], 0);
        assert_eq!(f.collect().len(), 1);
        // SysEx 시작도 달리기 상태를 지운다.
        f.input(&[0x90, 60, 100, 0xf0, 0xf7, 61, 100], 0);
        assert_eq!(f.collect().len(), 2);
    }

    #[test]
    fn realtime_interleave() {
        let mut f = Fx::new();
        f.input(&[0x90, 0xf8, 60, 0xfe, 100], 0);
        let r = f.collect();
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].param1, r[0].param2, r[0].wire_bytes), (60, 100, 3));
        // SysEx 한가운데 실시간이 끼어도 영향이 없다.
        let mut f = Fx::new();
        f.input(&[0xf0, 0x7e, 0xf8, 0x7f, 0x09, 0xff, 0x01, 0xf7], 0);
        let r = f.collect();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].payload(), &[0x7e, 0x7f, 0x09, 0x01]);
    }

    #[test]
    fn sysex_aborted_and_overrun() {
        let mut f = Fx::new();
        // F7 없이 다른 상태 바이트가 오면 버린다.
        f.input(&[0xf0, 0x7e, 0x7f, 0x09, 0x01, 0x90, 60, 100, 0xf7], 0);
        let r = f.collect();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].command, 2);
        // 너무 긴 SysEx 는 버린다.
        let mut f = Fx::new();
        f.mcu.midi_in(0, 0xf0);
        f.mcu.midi_in(0, 0x7e);
        for _ in 0..400 {
            f.mcu.midi_in(0, 0x7f);
        }
        f.mcu.midi_in(0, 0xf7);
        assert!(f.collect().is_empty());
        // 그 뒤 새 SysEx 는 다시 받는다.
        f.input(&[0xf0, 0x7e, 0x7f, 0x09, 0x01, 0xf7], 0);
        assert_eq!(f.collect().len(), 1);
    }

    #[test]
    fn sources_are_independent() {
        let mut f = Fx::new();
        f.mcu.midi_in(0, 0x90);
        f.mcu.midi_in(1, 0xb1);
        f.mcu.midi_in(0, 60);
        f.mcu.midi_in(1, 7);
        f.mcu.midi_in(0, 100);
        f.mcu.midi_in(1, 99);
        let r = f.collect();
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].command, r[0].channel), (2, 0x00));
        assert_eq!((r[1].command, r[1].channel, r[1].param1, r[1].param2), (4, 0x11, 7, 99));
    }

    #[test]
    fn dt1_split_in_chunks() {
        // 사용자 악기 덤프: 0x48 블록, 데이터 128바이트 -> 쌓이는 바이트 136.
        let mut f = Fx::new();
        f.mcu = Sc88SubMcu::new(0x14, 0x7f); // 창이 0x7f 이상이어야 덩어리가 꽉 찬다
        f.mcu.start_output(&mut f.ram);
        let mut buf = [0u8; 256];
        let mut data = [0u8; 128];
        for (i, d) in data.iter_mut().enumerate() {
            *d = (i as u8) & 0x7f;
        }
        let n = dt1(&mut buf, [0x48, 0x00, 0x00], &data);
        f.input(&buf[..n], 0);
        f.input(&[0xf7], 0);
        let r = f.collect();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].command, 0x48);
        assert_eq!(r[0].channel, 0xc0);
        assert_eq!(r[0].param1, 0x7f);
        assert_eq!(r[0].param2, 0x14);
        assert_eq!(r[0].payload().len(), 0x7f);
        assert_eq!(&r[0].payload()[..5], &[0, 0, 0, 0, 0x48]);
        assert_eq!(r[0].wire_bytes, 0x7f + 1);
        assert_eq!(r[1].command, 0xe7);
        assert_eq!(r[1].channel, 0x80);
        assert_eq!(r[1].param1, 9);
        assert_eq!(r[1].wire_bytes, 10);
        assert_eq!(r[1].payload()[8], buf[n - 1]);
    }

    #[test]
    fn dt1_module_b_translated() {
        let mut f = Fx::new();
        let mut buf = [0u8; 32];
        let n = dt1(&mut buf, [0x50, 0x01, 0x02], &[0x33]);
        f.input(&buf[..n], 0);
        f.input(&[0xf7], 0);
        let r = f.collect();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].command, 0x40);
        assert_eq!(r[0].channel, 0x90);
        let p = r[0].payload();
        assert_eq!(p[4], 0x40);
        // 바꾼 주소로 체크섬이 다시 맞아야 한다.
        assert!(checksum_ok(&p[4..]));
    }

    #[test]
    fn dt1_classification_and_limits() {
        let mut f = Fx::new();
        // 모르는 제조사, 다른 모델, 너무 짧은 것은 버린다.
        f.input(&[0xf0, 0x42, 0x10, 0x42, 0x12, 0, 0, 0, 0xf7], 0);
        f.input(&[0xf0, 0x41, 0x10, 0x43, 0x12, 0, 0, 0, 0, 0xf7], 0);
        f.input(&[0xf0, 0x41, 0xf7], 0);
        f.input(&[0xf0, 0x41, 0x10, 0x42, 0x12, 0x40, 0x00, 0xf7], 0);
        assert!(f.collect().is_empty());
        // 화면 블록은 모델 0x45 로 와도 받는다.
        let mut buf = [0u8; 32];
        let n = dt1(&mut buf, [0x10, 0x00, 0x00], &[0x41]);
        buf[3] = 0x45;
        f.input(&buf[..n], 0);
        f.input(&[0xf7], 0);
        let r = f.collect();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].command, 0x10);
        // 너무 큰 전송(쌓인 바이트가 144 초과)은 버린다.
        let mut f = Fx::new();
        let mut buf = [0u8; 256];
        let data = [0u8; 140];
        let n = dt1(&mut buf, [0x48, 0, 0], &data);
        f.input(&buf[..n], 0);
        f.input(&[0xf7], 0);
        assert!(f.collect().is_empty());
    }

    #[test]
    fn voice_commands() {
        let mut f = Fx::new();
        f.input(&[0x80, 1, 2, 0xa1, 3, 4, 0xb2, 5, 6, 0xd3, 7, 0xe4, 8, 9], 0);
        let r = f.collect();
        let cmds: [u8; 5] = [1, 3, 4, 6, 7];
        assert_eq!(r.len(), 5);
        for (i, c) in cmds.iter().enumerate() {
            assert_eq!(r[i].command, *c);
            assert_eq!(r[i].channel, i as u8);
        }
    }

    #[test]
    fn queue_overflow_keeps_e1_room() {
        let mut f = Fx::new();
        f.input(&[0x90], 0);
        for _ in 0..200 {
            f.input(&[60, 100], 0);
        }
        assert_eq!(f.mcu.pending_records(), RECORD_QUEUE_CAP - RECORD_RESERVE);
        assert!(f.mcu.dropped_records() > 0);
        // 가득이어도 E1 은 들어간다.
        f.publish(&[0x90, 1, 2]);
        f.run(40);
        assert_eq!(f.mcu.pending_records(), RECORD_QUEUE_CAP - RECORD_RESERVE + 1);
    }

    #[test]
    fn commit_rejects_bad_packets() {
        let mut f = Fx::new();
        // 길이 0, 위치 범위 밖, 길이와 칸 수가 안 맞는 경우.
        f.ram[0x24] = 0;
        f.mcu.commit_output(&f.ram, 0x28);
        f.ram[0x24] = 3;
        f.mcu.commit_output(&f.ram, 0x30);
        f.mcu.commit_output(&f.ram, 0xc0);
        f.mcu.commit_output(&f.ram, 0x24);
        f.run(200);
        assert_eq!(f.drain_out().len(), 0);
        assert_eq!(f.ram[TX_READ], 0x24);
    }
}
