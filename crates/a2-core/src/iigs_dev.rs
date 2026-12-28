// made in Kim.T.W. 수정일 : 2026-12-27
//! IIgs 의 부속 칩: ADB 마이크로컨트롤러(펌웨어를 흉내)와 시계·배터리 RAM.

use crate::state::Fields;

/// ADB: ROM 01·03 마이크로컨트롤러의 명령 응답. 펌웨어 파일 없이 동작만 흉내 낸다
pub struct Adb {
    command: u8,
    params: [u8; 8],
    have: usize,
    need: usize,
    reply: [u8; 16],
    read: usize,
    len: usize,
    modes: u8,
    config: [u8; 3],
    ram: [u8; 256],
    /// $C027 의 인터럽트 허용 비트
    enables: u8,
    key: u8,
    /// 아직 읽지 않은 마우스 움직임과 버튼
    move_x: i32,
    move_y: i32,
    button: bool,
    moved: bool,
    /// X 를 읽고 Y 를 읽기 전
    second: bool,
    strobe: bool,
    /// $C025: 0x80 애플(Command), 0x40 옵션, 0x02 컨트롤
    pub modifiers: u8,
    /// ROM 03 의 컨트롤러 (판 번호와 동기 명령의 길이가 다르다)
    pub(crate) rom3: bool,
    /// 진단: $C026 에 최근에 쓴 바이트 (가장 새것이 마지막)
    pub history: [u8; 32],
    /// 진단: 마지막으로 본 모르는 명령
    pub unknown: Option<u8>,
}

impl Adb {
    pub fn new() -> Self {
        Self {
            command: 0,
            params: [0; 8],
            have: 0,
            need: 0,
            reply: [0; 16],
            read: 0,
            len: 0,
            modes: 0,
            config: [0; 3],
            ram: [0; 256],
            enables: 0,
            key: 0,
            move_x: 0,
            move_y: 0,
            button: false,
            moved: false,
            second: false,
            strobe: false,
            modifiers: 0,
            rom3: false,
            unknown: None,
            history: [0; 32],
        }
    }

    pub fn reset(&mut self) {
        (self.have, self.need, self.read, self.len, self.enables, self.strobe) = (0, 0, 0, 0, 0, false);
        (self.move_x, self.move_y, self.moved, self.second) = (0, 0, false, false);
    }

    /// 글자 하나를 눌렀다 뗀 것처럼 넣는다
    pub fn press(&mut self, ascii: u8) {
        (self.key, self.strobe) = (ascii & 0x7F, true);
    }

    /// 앞 글자를 아직 안 가져갔는지
    pub fn waiting(&self) -> bool {
        self.strobe
    }

    /// 상태 저장·불러오기. 눌린 수식 키는 넣지 않는다
    pub(crate) fn fields(&mut self, f: &mut Fields<'_>) {
        f.u8(&mut self.command);
        f.bytes(&mut self.params);
        f.bytes(&mut self.reply);
        f.bytes(&mut self.config);
        f.bytes(&mut self.ram);
        for v in [&mut self.modes, &mut self.enables, &mut self.key] {
            f.u8(v);
        }
        for v in [&mut self.moved, &mut self.second, &mut self.strobe] {
            f.flag(v);
        }
        for (v, max) in [(&mut self.have, 8), (&mut self.need, 8), (&mut self.read, 16), (&mut self.len, 16)] {
            let mut b = *v as u8;
            f.u8(&mut b);
            *v = usize::from(b).min(max);
        }
        if f.load {
            (self.move_x, self.move_y, self.button, self.modifiers) = (0, 0, false, 0);
        }
    }

    pub fn key(&self) -> u8 {
        self.key | u8::from(self.strobe) << 7
    }

    /// Control+⌘+Esc: 컨트롤러가 '데스크 관리자 키' 상태 바이트를 올린다 (제어판 부르기)
    pub fn desk_manager(&mut self) {
        (self.reply[0], self.read, self.len) = (0x20, 0, 1);
    }

    /// $C010: 스트로브를 지우고 눌려 있는지(없음) 돌려준다
    pub fn clear_strobe(&mut self) -> u8 {
        self.strobe = false;
        self.key
    }

    /// 마우스를 움직이거나 버튼을 바꾼다
    pub fn move_mouse(&mut self, dx: i32, dy: i32, button: bool) {
        if dx != 0 || dy != 0 || button != self.button {
            self.move_x = self.move_x.saturating_add(dx);
            self.move_y = self.move_y.saturating_add(dy);
            (self.button, self.moved) = (button, true);
        }
    }

    /// $C024: X, 다음에 Y. 아래 7비트 = 움직임, 비트 7 = 버튼이 떼어져 있음
    pub fn mouse(&mut self) -> u8 {
        let take = |v: &mut i32| {
            let d = (*v).clamp(-63, 63);
            *v -= d;
            (d & 0x7F) as u8
        };
        if self.second {
            self.second = false;
            let y = take(&mut self.move_y) | if self.button { 0 } else { 0x80 };
            self.moved = self.move_x != 0 || self.move_y != 0;
            y
        } else {
            self.second = true;
            0x80 | take(&mut self.move_x)
        }
    }

    pub fn status(&self) -> u8 {
        self.enables
            | if self.moved { 0x80 } else { 0 }
            | if self.read < self.len { 0x20 } else { 0 }
            | if self.strobe { 0x08 } else { 0 }
            | if self.second { 0x02 } else { 0 }
    }

    pub fn set_status(&mut self, v: u8) {
        self.enables = v & 0x54;
    }

    pub fn irq(&self) -> bool {
        (self.enables & 0x40 != 0 && self.moved) || (self.enables & 0x10 != 0 && self.read < self.len) || (self.enables & 0x04 != 0 && self.strobe)
    }

    pub fn data(&mut self) -> u8 {
        if self.read < self.len {
            self.read += 1;
            self.reply[self.read - 1]
        } else {
            0
        }
    }

    /// $C026 에 쓴 바이트: 명령 또는 그 인자
    pub fn command(&mut self, v: u8) {
        self.history.copy_within(1.., 0);
        self.history[31] = v;
        if self.have < self.need {
            self.params[self.have] = v;
            self.have += 1;
        } else {
            self.command = v;
            self.have = 0;
            self.need = match v {
                0x04 | 0x05 | 0x11 => 1,
                0x06 => 3,
                0x07 if self.rom3 => 8,
                0x07 => 4,
                0x12 | 0x13 if self.rom3 => 2,
                0x08 | 0x09 => 2,
                0xB0..=0xBF => 2,
                _ => 0,
            };
        }
        if self.have == self.need {
            (self.have, self.need) = (0, 0);
            self.execute();
        }
    }

    fn answer(&mut self, bytes: &[u8]) {
        self.reply[..bytes.len()].copy_from_slice(bytes);
        (self.read, self.len) = (0, bytes.len());
    }

    fn execute(&mut self) {
        let p = self.params;
        match self.command {
            0x01..=0x03 | 0x10..=0x13 | 0x40 | 0x70..=0x73 => {}
            0x04 => self.modes |= p[0],
            0x05 => self.modes &= !p[0],
            0x06 => self.config = [p[0], p[1], p[2]],
            0x07 => {
                self.modes = p[0];
                self.config = [p[1], p[2], p[3]];
            }
            0x08 => self.ram[usize::from(p[0])] = p[1],
            0x09 => {
                let v = if p[1] == 0 { self.ram[usize::from(p[0])] } else { 0 };
                self.answer(&[v]);
            }
            0x0A => self.answer(&[self.modes]),
            0x0B => self.answer(&self.config.clone()),
            // 펌웨어 판: ROM 01 = 5, ROM 03 = 6
            0x0D => self.answer(&[if self.rom3 { 6 } else { 5 }]),
            // 장치 레지스터 쓰기: 할 일 없음
            0xB0..=0xBF => {}
            // 장치 레지스터 읽기 (Talk). 답 = 머리글(비트 7, 아래 3비트 = 자료 수 - 1) + 자료.
            // 답하지 않으면 ROM 이 시간 초과 오류를 내고 GS/OS 가 죽는다
            0xC0..=0xFF => match (self.command >> 4 & 3, self.command & 15) {
                // 3번 레지스터: 자판(2)·마우스(3)의 주소와 종류
                (3, 2) => self.answer(&[0x81, 0x62, 0x01]),
                (3, 3) => self.answer(&[0x81, 0x63, 0x01]),
                _ => self.answer(&[0x80]),
            },
            // 글자 집합과 자판 배열: 개수와 번호
            0x0E => self.answer(&[1, 0]),
            0x0F => self.answer(&[1, 0]),
            other => self.unknown = Some(other),
        }
    }
}

impl Default for Adb {
    fn default() -> Self {
        Self::new()
    }
}

/// 시계와 256 바이트 배터리 RAM. $C033(자료)·$C034(제어)로 한 바이트씩 오간다
pub struct Rtc {
    pub ram: [u8; 256],
    /// 1904-01-01 부터의 초
    pub seconds: u32,
    command: u8,
    address: u8,
    state: State,
    protect: bool,
    /// 손님 프로그램이 시계를 새로 맞췄음 ([`Self::take_set`] 가 지움)
    set: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Command,
    Extended,
    Data,
}

impl Rtc {
    pub fn new() -> Self {
        Self { ram: [0; 256], seconds: 0, command: 0, address: 0, state: State::Command, protect: false, set: false }
    }

    /// 지난번 뒤로 시계를 맞췄는지
    pub fn take_set(&mut self) -> bool {
        core::mem::take(&mut self.set)
    }

    /// 상태 저장·불러오기: 배터리 RAM 과 거래 중인 자리. 시계의 시각은 PC 를 따라가므로 넣지 않는다
    pub(crate) fn fields(&mut self, f: &mut Fields<'_>) {
        f.bytes(&mut self.ram);
        f.u8(&mut self.command);
        f.u8(&mut self.address);
        f.flag(&mut self.protect);
        let mut state = match self.state {
            State::Command => 0,
            State::Extended => 1,
            State::Data => 2,
        };
        f.u8(&mut state);
        self.state = [State::Command, State::Extended, State::Data][usize::from(state.min(2))];
    }

    pub fn tick(&mut self) {
        self.seconds = self.seconds.wrapping_add(1);
    }

    /// 바이트 하나. `reading` 이면 칩에서 `data` 로, `last` 면 거래를 끝낸다
    pub fn transfer(&mut self, data: &mut u8, reading: bool, last: bool) {
        match self.state {
            State::Command if !reading => {
                self.command = *data;
                self.state = if *data & 0x78 == 0x38 { State::Extended } else { State::Data };
            }
            State::Command => {}
            State::Extended => {
                self.address = (self.command & 7) << 5 | (*data & 0x7C) >> 2;
                self.state = State::Data;
            }
            State::Data => {
                self.data(data, reading);
                self.state = State::Command;
            }
        }
        if last {
            self.state = State::Command;
        }
    }

    fn data(&mut self, data: &mut u8, reading: bool) {
        let extended = self.command & 0x78 == 0x38;
        let reg = (self.command >> 2) & 0x1F;
        if reading {
            *data = match reg {
                _ if extended => self.ram[usize::from(self.address)],
                0..=7 => self.seconds.to_le_bytes()[usize::from(reg & 3)],
                8..=11 | 16..=31 => self.ram[usize::from(reg)],
                _ => 0,
            };
        } else if reg == 13 && !extended {
            self.protect = *data & 0x80 != 0;
        } else if !self.protect {
            match reg {
                _ if extended => self.ram[usize::from(self.address)] = *data,
                0..=7 => {
                    let mut b = self.seconds.to_le_bytes();
                    b[usize::from(reg & 3)] = *data;
                    self.seconds = u32::from_le_bytes(b);
                    self.set = true;
                }
                8..=11 | 16..=31 => self.ram[usize::from(reg)] = *data,
                _ => {}
            }
        }
    }
}

impl Default for Rtc {
    fn default() -> Self {
        Self::new()
    }
}

/// 직렬 칩(Z8530)의 한 채널. 아무것도 꽂혀 있지 않고, 레지스터 되읽기와 내부 루프백만 된다
#[derive(Clone, Copy, Default)]
pub struct Scc {
    wr: [u8; 16],
    pointer: u8,
    rx: [u8; 4],
    waiting: usize,
}

impl Scc {
    pub(crate) fn fields(&mut self, f: &mut Fields<'_>) {
        f.bytes(&mut self.wr);
        f.u8(&mut self.pointer);
        f.bytes(&mut self.rx);
        let mut waiting = self.waiting as u8;
        f.u8(&mut waiting);
        (self.pointer, self.waiting) = (self.pointer & 15, usize::from(waiting).min(self.rx.len()));
    }

    pub fn control_write(&mut self, v: u8) {
        let r = usize::from(self.pointer);
        if r == 0 {
            // 명령 001 은 위쪽 레지스터(8-15)
            self.pointer = (v & 7) | if v & 0x38 == 0x08 { 8 } else { 0 };
            return;
        }
        self.wr[r] = v;
        self.pointer = 0;
        // WR9 의 채널·전체 리셋
        if r == 9 && v & 0xC0 != 0 {
            self.waiting = 0;
        }
    }

    pub fn control_read(&mut self) -> u8 {
        let r = core::mem::take(&mut self.pointer);
        match r {
            // 보낼 수 있음, 받은 것이 있음
            0 => 0x04 | u8::from(self.waiting > 0),
            // 모두 보냄
            1 => 0x07,
            2 | 12 | 13 => self.wr[usize::from(r)],
            15 => self.wr[15] & 0xFA,
            _ => 0,
        }
    }

    pub fn data_write(&mut self, v: u8) {
        // WR14 비트 4: 내부 루프백
        if self.wr[14] & 0x10 != 0 && self.waiting < self.rx.len() {
            self.rx[self.waiting] = v;
            self.waiting += 1;
        }
    }

    pub fn data_read(&mut self) -> u8 {
        let v = self.rx[0];
        if self.waiting > 0 {
            self.rx.copy_within(1.., 0);
            self.waiting -= 1;
        }
        v
    }
}
