// made in Kim.T.W. 수정일 : 2026-12-30
//! 넘겨받은 USB 의 파일 — 파일 서비스는 IO 코어에 있으므로 요청을 넣고 답을 기다린다(최대 5 초).

use hal::BspToken;
use io_boot::{CH, Storage};
use io_svc::{Done, PostError, dirent, status};

/// 기다리는 부탁의 표시 (뒤 세 바이트는 차례): 부탁마다 달라야 늦게 온 옛 답을 새 답으로 잘못 받지 않는다
const TAG: u32 = 0x4400_0000;
/// 기다리지 않는 부탁의 표시 (뒤 두 바이트는 차례)
const SIDE_TAG: u32 = 0x5349_0000;
/// 답이 없음 (서비스의 결과 코드와 겹치지 않는 값)
const TIMEOUT: u8 = 0xFF;

pub struct Files {
    chunk: &'static mut [u8],
    tsc_hz: u64,
    /// 답을 기다리는 부탁 하나: (표시, 그만 기다릴 때, 폴더 목록인지)
    side: Option<(u32, u64, bool)>,
    side_turn: u32,
    turn: u32,
}

/// 기다리지 않는 부탁([`Files::side_post`])이 어떻게 됐는지
pub enum Side<'a> {
    /// 부탁한 것이 없음 (또는 답이 버려져 다시 부탁해야 함)
    Free,
    Waiting,
    Failed,
    Read(&'a [u8]),
    /// 폴더 목록: (항목 수, 더 있는지, 꾸러미)
    List(u32, bool, &'a [u8]),
}

impl Files {
    pub fn new(t: &BspToken, tsc_hz: u64) -> Option<Self> {
        Some(Self { chunk: hal::uefi::alloc_pages(t, CH, false)?, tsc_hz, side: None, side_turn: 0, turn: 0 })
    }

    /// `from`(TSC) 부터 지금까지
    pub fn millis(&self, from: u64) -> u64 {
        (hal::time::tsc() - from) / (self.tsc_hz / 1000).max(1)
    }

    /// 요청 하나를 넣고 그 답을 기다린다
    fn call(&mut self, st: &mut Storage, post: impl FnMut(&mut Storage, u32) -> Result<(), PostError>) -> Result<Done, u8> {
        self.call_for(5, st, post)
    }

    /// 요청 하나를 넣고 그 답을 `secs` 초까지 기다린다
    fn call_for(&mut self, secs: u64, st: &mut Storage, mut post: impl FnMut(&mut Storage, u32) -> Result<(), PostError>) -> Result<Done, u8> {
        let end = hal::time::tsc() + self.tsc_hz * secs;
        self.turn = (self.turn + 1) & 0xFF_FFFF;
        let tag = TAG | self.turn;
        let mut posted = false;
        while hal::time::tsc() < end {
            if !posted {
                match post(st, tag) {
                    Ok(()) => posted = true,
                    Err(PostError::Busy) => {}
                    Err(PostError::TooBig) => return Err(status::BAD_REQUEST),
                }
            }
            let done = st.client().poll(self.chunk);
            // 기다리지 않는 부탁의 답이 여기로 오면 버리고, 그쪽이 다시 부탁하게 한다
            if done.is_some_and(|d| self.side.is_some_and(|(tag, ..)| tag == d.tag)) {
                self.side = None;
            }
            if let Some(d) = done
                && posted
                && d.tag == tag
            {
                match d.status {
                    status::OK => return Ok(d),
                    status::BUSY => posted = false,
                    s => return Err(s),
                }
            }
            core::hint::spin_loop();
        }
        Err(TIMEOUT)
    }

    /// 부탁을 넣고 바로 돌아온다. 자리가 없으면 넣지 않는다 (다음에 다시)
    pub fn side_post(&mut self, st: &mut Storage, list: bool, post: impl FnOnce(&mut Storage, u32) -> Result<(), PostError>) {
        self.side_turn = (self.side_turn + 1) & 0xFFFF;
        let tag = SIDE_TAG | self.side_turn;
        if post(st, tag).is_ok() {
            self.side = Some((tag, hal::time::tsc() + self.tsc_hz * 5, list));
        }
    }

    pub fn side_poll(&mut self, st: &mut Storage) -> Side<'_> {
        let Some((tag, end, list)) = self.side else { return Side::Free };
        match st.client().poll(self.chunk) {
            Some(d) if d.tag == tag => {
                self.side = None;
                match d.status {
                    status::OK if list => {
                        let (count, more, used) = d.list_info();
                        Side::List(count, more, &self.chunk[..used.min(CH)])
                    }
                    status::OK => Side::Read(&self.chunk[..(d.value as usize).min(CH)]),
                    status::BUSY => Side::Free,
                    _ => Side::Failed,
                }
            }
            None if hal::time::tsc() > end => {
                self.side = None;
                Side::Failed
            }
            _ => Side::Waiting,
        }
    }

    /// 답이 필요 없어짐 (늦게 온 답은 표시가 달라 버려진다)
    pub fn side_drop(&mut self) {
        self.side = None;
    }

    /// 파일 크기. 없으면 `Err(NOT_FOUND)`
    pub fn size(&mut self, st: &mut Storage, path: &str) -> Result<u64, u8> {
        self.call(st, |st, tag| st.client().ask_size(tag, path)).map(|d| d.value)
    }

    /// 파일을 `buf` 에 읽고 길이를 돌려준다 (`buf` 보다 긴 파일은 앞부분만). 실패하면 `io_svc::status` 값
    pub fn read(&mut self, st: &mut Storage, path: &str, buf: &mut [u8]) -> Result<usize, u8> {
        let mut n = 0;
        while n < buf.len() {
            let room = (buf.len() - n).min(CH);
            let d = self.call(st, |st, tag| st.client().read(tag, path, n as u64, room))?;
            let got = (d.value as usize).min(room);
            buf[n..n + got].copy_from_slice(&self.chunk[..got]);
            n += got;
            if got < room {
                break;
            }
        }
        Ok(n)
    }

    /// `offset` 부터 `buf`(≤ 64 KiB)에 읽고 길이를 돌려준다
    pub fn read_at(&mut self, st: &mut Storage, path: &str, offset: u64, buf: &mut [u8]) -> Result<usize, u8> {
        let room = buf.len().min(CH);
        let d = self.call(st, |st, tag| st.client().read(tag, path, offset, room))?;
        let got = (d.value as usize).min(room);
        buf[..got].copy_from_slice(&self.chunk[..got]);
        Ok(got)
    }

    /// 있는 파일의 `offset` 부터 크기를 안 바꾸고 덮어쓴다
    pub fn write_at(&mut self, st: &mut Storage, path: &str, offset: u64, data: &[u8]) -> bool {
        io_boot::allow_writes();
        self.call(st, |st, tag| st.client().write_at(tag, path, offset, data)).is_ok()
    }

    /// 파일 전체를 바꿔 쓴다. 64 KiB 씩 모음 버퍼에 넣고 한 번에 확정 (끊겨도 옛것 또는 새것)
    pub fn write(&mut self, st: &mut Storage, path: &str, data: &[u8]) -> bool {
        io_boot::allow_writes();
        for (i, part) in data.chunks(CH).enumerate() {
            if self.call(st, |st, tag| st.client().append(tag, (i * CH) as u64, part)).is_err() {
                return false;
            }
        }
        // 큰 파일(IIgs 상태·테이프)은 느린 USB 에서 5 초를 넘을 수 있다: 1 MB 에 3 초씩 더
        self.call_for(5 + data.len() as u64 / (1 << 20) * 3, st, |st, tag| st.client().commit(tag, path, data.len() as u64)).is_ok()
    }

    /// `head` 로 시작하고 나머지는 0 인 `total` 바이트 파일을 [`Self::write`] 처럼 한 번에 확정
    pub fn write_sparse(&mut self, st: &mut Storage, path: &str, head: &[u8], total: u64) -> bool {
        io_boot::allow_writes();
        let zeros = [0u8; 16 * 1024];
        let mut done = 0;
        while done < total {
            let left = (total - done).min(zeros.len() as u64) as usize;
            let part = if done < head.len() as u64 { &head[done as usize..] } else { &zeros[..left] };
            let part = &part[..part.len().min(left)];
            if self.call(st, |st, tag| st.client().append(tag, done, part)).is_err() {
                return false;
            }
            done += part.len() as u64;
        }
        self.call_for(5 + total / (1 << 20) * 3, st, |st, tag| st.client().commit(tag, path, total)).is_ok()
    }

    /// 폴더를 만든다 (이미 있으면 성공). 부모부터 차례로 준다
    pub fn mkdirs(&mut self, st: &mut Storage, dirs: &[&str]) -> bool {
        io_boot::allow_writes();
        dirs.iter().all(|d| self.call(st, |st, tag| st.client().mkdir(tag, d)).is_ok())
    }

    /// 파일을 지운다
    pub fn remove(&mut self, st: &mut Storage, path: &str) -> bool {
        io_boot::allow_writes();
        self.call(st, |st, tag| st.client().remove(tag, path)).is_ok()
    }

    /// `dir` 의 항목마다 (이름, 크기, 폴더인가)
    pub fn list_all(&mut self, st: &mut Storage, dir: &str, mut each: impl FnMut(&str, u64, bool)) -> Result<(), u8> {
        let mut skip = 0;
        loop {
            let d = self.call(st, |st, tag| st.client().list(tag, dir, skip))?;
            let (count, more, used) = d.list_info();
            for e in dirent::entries(&self.chunk[..used.min(CH)]) {
                each(e.name, e.size, e.kind != dirent::Kind::File);
            }
            skip += count;
            if !more || count == 0 {
                return Ok(());
            }
        }
    }

    /// `dir` 의 파일마다 (이름, 크기)
    pub fn list(&mut self, st: &mut Storage, dir: &str, mut each: impl FnMut(&str, u64)) -> Result<(), u8> {
        let mut skip = 0;
        loop {
            let d = self.call(st, |st, tag| st.client().list(tag, dir, skip))?;
            let (count, more, used) = d.list_info();
            for e in dirent::entries(&self.chunk[..used.min(CH)]) {
                if e.kind == dirent::Kind::File {
                    each(e.name, e.size);
                }
            }
            skip += count;
            if !more || count == 0 {
                return Ok(());
            }
        }
    }
}
