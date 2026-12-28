// made in Kim.T.W. 수정일 : 2026-12-28
//! Uthernet II (WIZnet W5100). TCP·UDP 소켓 넷만 다룬다 — 실제 통신은 앱이 [`NetPort`] 로 대신한다.
//! 프레임을 그대로 주고받는 MACRAW 방식은 없다 (그 방식을 쓰는 프로그램은 동작하지 않는다).
//!
//! `$C0n4` = 방식 (비트 7 리셋, 비트 1 주소 늘림), `$C0n5·6` = 주소, `$C0n7` = 자료.

/// 소켓이 열려 있는지의 답
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Link {
    Connecting,
    Up,
    /// 상대가 닫았고 받을 것이 남았을 수 있음
    Closing,
    Closed,
}

/// 앱이 내는 네트워크
pub trait NetPort {
    /// `peer` 가 없으면 `port` 에서 기다린다
    fn tcp_open(&mut self, port: u16, peer: Option<([u8; 4], u16)>) -> Option<u8>;
    fn tcp_link(&mut self, h: u8) -> Link;
    /// 받아들인 바이트 수
    fn tcp_send(&mut self, h: u8, data: &[u8]) -> usize;
    fn tcp_recv(&mut self, h: u8, out: &mut [u8]) -> usize;
    fn tcp_close(&mut self, h: u8);
    fn udp_open(&mut self, port: u16) -> Option<u8>;
    fn udp_send(&mut self, h: u8, ip: [u8; 4], port: u16, data: &[u8]);
    /// 받은 것이 있으면 (길이, 보낸 곳)
    fn udp_recv(&mut self, h: u8, out: &mut [u8]) -> Option<(usize, [u8; 4], u16)>;
    fn udp_close(&mut self, h: u8);
}

const SIZE: usize = 0x8000;
const SOCKETS: usize = 4;
const TX: usize = 0x4000;
const RX: usize = 0x6000;
/// 한 번에 옮기는 크기
const CHUNK: usize = 1460;
const QUEUE: usize = 8;

const OPEN: u8 = 0x01;
const LISTEN: u8 = 0x02;
const CONNECT: u8 = 0x04;
const DISCON: u8 = 0x08;
const CLOSE: u8 = 0x10;
const SEND: u8 = 0x20;
const RECV: u8 = 0x40;

const CLOSED: u8 = 0x00;
const INIT: u8 = 0x13;
const LISTENING: u8 = 0x14;
const SYNSENT: u8 = 0x15;
const ESTABLISHED: u8 = 0x17;
const CLOSE_WAIT: u8 = 0x1C;
const UDP: u8 = 0x22;

#[derive(Clone, Copy, Default)]
struct Sock {
    /// 아직 하지 않은 명령 (차례대로) 과 그때 `OPEN` 이 UDP 였는지. 게스트는 한 화면 안에 여럿을 낼 수 있다
    queue: [(u8, bool); QUEUE],
    queued: usize,
    handle: Option<u8>,
    udp: bool,
    /// 다음에 받아 적을 자리
    rx_wr: u16,
}

pub(crate) struct Uthernet {
    mem: [u8; SIZE],
    mode: u8,
    addr: u16,
    sock: [Sock; SOCKETS],
}

const fn base(n: usize) -> usize {
    0x400 + n * 0x100
}

impl Uthernet {
    pub const fn new() -> Self {
        Self { mem: [0; SIZE], mode: 0, addr: 0, sock: [Sock { queue: [(0, false); QUEUE], queued: 0, handle: None, udp: false, rx_wr: 0 }; SOCKETS] }
    }

    pub fn reset(&mut self) {
        self.mem.fill(0);
        (self.mem[0x1A], self.mem[0x1B]) = (0x55, 0x55);
        (self.mode, self.addr) = (0, 0);
        // 열린 연결은 다음 `service` 에서 닫는다
        for s in &mut self.sock {
            (s.queue[0], s.queued) = ((CLOSE, false), 1);
            s.rx_wr = 0;
        }
    }

    fn word(&self, at: usize) -> u16 {
        u16::from_be_bytes([self.mem[at], self.mem[at + 1]])
    }

    fn set_word(&mut self, at: usize, v: u16) {
        self.mem[at..at + 2].copy_from_slice(&v.to_be_bytes());
    }

    /// 버퍼의 시작과 크기 (`sizes` = RMSR·TMSR)
    fn buffer(&self, from: usize, sizes: usize, n: usize) -> (usize, usize) {
        let kb = |i: usize| 1024usize << (self.mem[sizes] >> (2 * i) & 3);
        let at = from + (0..n).map(kb).sum::<usize>();
        let size = kb(n);
        if at + size > from + 0x2000 { (from, 0) } else { (at, size) }
    }

    pub fn io(&mut self, reg: u8, write: bool, v: u8) -> Option<u8> {
        match (reg & 3, write) {
            (0, true) if v & 0x80 != 0 => self.reset(),
            (0, true) => self.mode = v,
            (0, false) => return Some(self.mode),
            (1, true) => self.addr = self.addr & 0x00FF | u16::from(v) << 8,
            (2, true) => self.addr = self.addr & 0xFF00 | u16::from(v),
            (1, false) => return Some((self.addr >> 8) as u8),
            (2, false) => return Some(self.addr as u8),
            _ => {
                let at = usize::from(self.addr);
                let r = if at < SIZE { self.mem[at] } else { 0 };
                if write && at < SIZE {
                    self.store(at, v);
                }
                if self.mode & 2 != 0 {
                    self.addr = self.addr.wrapping_add(1);
                }
                return Some(r);
            }
        }
        Some(0)
    }

    fn store(&mut self, at: usize, v: u8) {
        self.mem[at] = v;
        if (0x400..0x800).contains(&at) && at & 0xFF == 1 {
            let n = (at - 0x400) >> 8;
            // 명령은 받아들인 것으로 읽힌다
            self.mem[at] = 0;
            let s = base(n);
            match v {
                OPEN => {
                    let kind = self.mem[s] & 0x0F;
                    self.mem[s + 3] = match kind {
                        1 => INIT,
                        2 => UDP,
                        _ => CLOSED,
                    };
                    self.sock[n].rx_wr = 0;
                    for r in [0x22, 0x24, 0x28] {
                        self.set_word(s + r, 0);
                    }
                }
                CONNECT => self.mem[s + 3] = SYNSENT,
                LISTEN => self.mem[s + 3] = LISTENING,
                CLOSE | DISCON => self.mem[s + 3] = CLOSED,
                _ => {}
            }
            let udp = self.mem[s + 3] == UDP;
            self.push(n, (v, udp));
        }
    }

    /// 명령을 뒤에 넣는다. 가득 차면 마지막 것을 바꾼다
    fn push(&mut self, n: usize, command: (u8, bool)) {
        let s = &mut self.sock[n];
        s.queued = s.queued.min(QUEUE - 1);
        s.queue[s.queued] = command;
        s.queued += 1;
    }

    /// 버퍼에 이어 쓴다 (원형)
    fn put(&mut self, n: usize, data: &[u8]) {
        let (at, size) = self.buffer(RX, 0x1A, n);
        for &b in data {
            if size != 0 {
                self.mem[at + usize::from(self.sock[n].rx_wr) % size] = b;
            }
            self.sock[n].rx_wr = self.sock[n].rx_wr.wrapping_add(1);
        }
    }

    fn close(&mut self, n: usize, net: &mut dyn NetPort) {
        if let Some(h) = self.sock[n].handle.take() {
            if self.sock[n].udp { net.udp_close(h) } else { net.tcp_close(h) }
        }
    }

    /// 화면 프레임마다: 시킨 일을 하고 받은 것을 버퍼로 옮긴다
    pub fn service(&mut self, net: &mut dyn NetPort) {
        let mut data = [0; CHUNK];
        for n in 0..SOCKETS {
            let s = base(n);
            let port = self.word(s + 4);
            let (queue, queued) = (self.sock[n].queue, core::mem::take(&mut self.sock[n].queued));
            for (i, &(command, udp)) in queue[..queued].iter().enumerate() {
                match command {
                    OPEN => {
                        self.close(n, net);
                        self.sock[n].udp = udp;
                        if udp {
                            self.sock[n].handle = net.udp_open(port);
                        }
                    }
                    CONNECT | LISTEN => {
                        let peer = (command == CONNECT).then(|| {
                            let ip = [self.mem[s + 12], self.mem[s + 13], self.mem[s + 14], self.mem[s + 15]];
                            (ip, self.word(s + 16))
                        });
                        self.sock[n].handle = net.tcp_open(port, peer);
                        if self.sock[n].handle.is_none() {
                            self.mem[s + 3] = CLOSED;
                        }
                    }
                    CLOSE | DISCON => self.close(n, net),
                    // 다 못 보냈고 뒤에 다른 명령이 없으면 다음 화면에 이어서
                    SEND if !self.send(n, net, &mut data) && i + 1 == queued => self.push(n, (SEND, udp)),
                    // 받은 양은 `poll` 이 다시 센다
                    RECV => {}
                    _ => {}
                }
            }
            self.poll(n, net, &mut data);
        }
    }

    /// 다 보냈으면 `true`
    fn send(&mut self, n: usize, net: &mut dyn NetPort, data: &mut [u8; CHUNK]) -> bool {
        let s = base(n);
        let (at, size) = self.buffer(TX, 0x1B, n);
        let Some(h) = self.sock[n].handle else { return true };
        let (mut rd, wr) = (self.word(s + 0x22), self.word(s + 0x24));
        while rd != wr && size != 0 {
            let len = usize::from(wr.wrapping_sub(rd)).min(CHUNK);
            for (i, b) in data[..len].iter_mut().enumerate() {
                *b = self.mem[at + (usize::from(rd) + i) % size];
            }
            let done = if self.sock[n].udp {
                let ip = [self.mem[s + 12], self.mem[s + 13], self.mem[s + 14], self.mem[s + 15]];
                net.udp_send(h, ip, self.word(s + 16), &data[..len]);
                len
            } else {
                net.tcp_send(h, &data[..len]).min(len)
            };
            if done == 0 {
                break;
            }
            rd = rd.wrapping_add(done as u16);
        }
        self.set_word(s + 0x22, rd);
        rd == wr || size == 0
    }

    fn poll(&mut self, n: usize, net: &mut dyn NetPort, data: &mut [u8; CHUNK]) {
        let s = base(n);
        let (_, size) = self.buffer(RX, 0x1A, n);
        let used = usize::from(self.sock[n].rx_wr.wrapping_sub(self.word(s + 0x28)));
        let room = size.saturating_sub(used);
        if let Some(h) = self.sock[n].handle {
            if self.sock[n].udp {
                if room > 8
                    && let Some((len, ip, port)) = net.udp_recv(h, &mut data[..(room - 8).min(CHUNK)])
                {
                    let len = len.min(CHUNK);
                    let [a, b] = port.to_be_bytes();
                    let [c, d] = (len as u16).to_be_bytes();
                    self.put(n, &[ip[0], ip[1], ip[2], ip[3], a, b, c, d]);
                    self.put(n, &data[..len]);
                }
            } else {
                let link = net.tcp_link(h);
                if matches!(link, Link::Up | Link::Closing) && room > 0 {
                    let got = net.tcp_recv(h, &mut data[..room.min(CHUNK)]).min(CHUNK);
                    self.put(n, &data[..got]);
                }
                self.mem[s + 3] = match (link, self.mem[s + 3]) {
                    (Link::Up, _) => ESTABLISHED,
                    (Link::Closing, _) => CLOSE_WAIT,
                    (Link::Closed, _) => {
                        self.close(n, net);
                        CLOSED
                    }
                    (Link::Connecting, was) => was,
                };
            }
        }
        // 보낼 자리와 받은 양
        let (_, tx) = self.buffer(TX, 0x1B, n);
        let queued = usize::from(self.word(s + 0x24).wrapping_sub(self.word(s + 0x22)));
        self.set_word(s + 0x20, tx.saturating_sub(queued) as u16);
        self.set_word(s + 0x26, self.sock[n].rx_wr.wrapping_sub(self.word(s + 0x28)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::boxed::Box;
    use std::vec::Vec;

    #[derive(Default)]
    struct Fake {
        sent: Vec<u8>,
        inbox: Vec<u8>,
        peer: Option<([u8; 4], u16)>,
    }

    impl NetPort for Fake {
        fn tcp_open(&mut self, _: u16, peer: Option<([u8; 4], u16)>) -> Option<u8> {
            self.peer = peer;
            Some(1)
        }
        fn tcp_link(&mut self, _: u8) -> Link {
            Link::Up
        }
        fn tcp_send(&mut self, _: u8, data: &[u8]) -> usize {
            self.sent.extend_from_slice(data);
            data.len()
        }
        fn tcp_recv(&mut self, _: u8, out: &mut [u8]) -> usize {
            let n = self.inbox.len().min(out.len());
            out[..n].copy_from_slice(&self.inbox[..n]);
            self.inbox.drain(..n);
            n
        }
        fn tcp_close(&mut self, _: u8) {}
        fn udp_open(&mut self, _: u16) -> Option<u8> {
            None
        }
        fn udp_send(&mut self, _: u8, _: [u8; 4], _: u16, _: &[u8]) {}
        fn udp_recv(&mut self, _: u8, _: &mut [u8]) -> Option<(usize, [u8; 4], u16)> {
            None
        }
        fn udp_close(&mut self, _: u8) {}
    }

    fn set(u: &mut Uthernet, at: u16, data: &[u8]) {
        u.io(4, true, 3);
        u.io(5, true, (at >> 8) as u8);
        u.io(6, true, at as u8);
        for &b in data {
            u.io(7, true, b);
        }
    }

    fn get(u: &mut Uthernet, at: u16) -> u8 {
        u.io(5, true, (at >> 8) as u8);
        u.io(6, true, at as u8);
        u.io(7, false, 0).unwrap_or(0)
    }

    #[test]
    fn tcp_socket_connects_sends_and_receives() {
        let mut u = Box::new(Uthernet::new());
        u.reset();
        let mut net = Fake::default();
        set(&mut u, 0x400, &[1]);
        set(&mut u, 0x40C, &[10, 0, 0, 2, 0, 80]);
        set(&mut u, 0x401, &[OPEN]);
        u.service(&mut net);
        set(&mut u, 0x401, &[CONNECT]);
        u.service(&mut net);
        assert_eq!((get(&mut u, 0x403), net.peer), (ESTABLISHED, Some(([10, 0, 0, 2], 80))));
        set(&mut u, 0x4000, b"hi");
        set(&mut u, 0x424, &[0, 2]);
        set(&mut u, 0x401, &[SEND]);
        net.inbox.extend_from_slice(b"ok");
        u.service(&mut net);
        assert_eq!(net.sent, b"hi");
        assert_eq!((get(&mut u, 0x427), get(&mut u, 0x6000), get(&mut u, 0x6001)), (2, b'o', b'k'));
    }

    /// 한 화면 안에 낸 명령은 하나도 사라지지 않는다 (DHCP: 열자마자 보내기)
    #[test]
    fn commands_in_one_frame_all_run() {
        let mut u = Box::new(Uthernet::new());
        u.reset();
        let mut net = Fake::default();
        set(&mut u, 0x400, &[1]);
        set(&mut u, 0x40C, &[10, 0, 0, 2, 0, 80]);
        set(&mut u, 0x4000, b"go");
        set(&mut u, 0x424, &[0, 2]);
        set(&mut u, 0x401, &[CLOSE]);
        set(&mut u, 0x401, &[OPEN]);
        set(&mut u, 0x401, &[CONNECT]);
        // OPEN 이 보낼 자리를 비우므로 그 뒤에 다시 적는다
        set(&mut u, 0x424, &[0, 2]);
        set(&mut u, 0x401, &[SEND]);
        u.service(&mut net);
        assert_eq!((net.peer, net.sent.as_slice()), (Some(([10, 0, 0, 2], 80)), &b"go"[..]));
    }
}
