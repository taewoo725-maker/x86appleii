// made in Kim.T.W. 수정일 : 2026-12-27
//! Uthernet II 의 통신: PC 의 TCP/IP (`io-boot` 의 대리자) 에 잇는다.

use a2_core::uthernet::{Link, NetPort};
use netapi::netcard::{NetHost, OPEN_PASSIVE, TCP_CLOSE_WAIT, TCP_CLOSED, TCP_ESTABLISHED};

pub struct Host<'a, H: NetHost>(pub &'a mut H);

impl<H: NetHost> NetPort for Host<'_, H> {
    fn tcp_open(&mut self, port: u16, peer: Option<([u8; 4], u16)>) -> Option<u8> {
        let mut h = 0;
        let (ip, rport, flags) = match peer {
            Some((ip, rport)) => (ip, rport, 0),
            None => ([0; 4], 0, OPEN_PASSIVE),
        };
        (self.0.tcp_open(port, &ip, rport, flags, &mut h) == 0).then_some(h)
    }

    fn tcp_link(&mut self, h: u8) -> Link {
        let (mut state, mut rx, mut tx, mut reason) = (0, 0, 0, 0);
        if self.0.tcp_state(h, &mut state, &mut rx, &mut tx, &mut reason) != 0 {
            return Link::Closed;
        }
        match state {
            TCP_ESTABLISHED => Link::Up,
            // 상대가 닫아도 받을 것이 남았으면 마저 받는다
            TCP_CLOSE_WAIT => Link::Closing,
            TCP_CLOSED if rx > 0 => Link::Closing,
            TCP_CLOSED => Link::Closed,
            _ => Link::Connecting,
        }
    }

    fn tcp_send(&mut self, h: u8, data: &[u8]) -> usize {
        let mut n = 0;
        if self.0.tcp_send(h, data, true, &mut n) != 0 {
            return 0;
        }
        usize::try_from(n).unwrap_or(0)
    }

    fn tcp_recv(&mut self, h: u8, out: &mut [u8]) -> usize {
        let mut n = 0;
        if self.0.tcp_recv(h, out, &mut n) != 0 {
            return 0;
        }
        usize::try_from(n).unwrap_or(0).min(out.len())
    }

    fn tcp_close(&mut self, h: u8) {
        let _ = self.0.tcp_close(h, false);
    }

    fn udp_open(&mut self, port: u16) -> Option<u8> {
        let mut h = 0;
        (self.0.udp_open(port, &mut h) == 0).then_some(h)
    }

    fn udp_send(&mut self, h: u8, ip: [u8; 4], port: u16, data: &[u8]) {
        let _ = self.0.udp_send(h, &ip, port, data);
    }

    fn udp_recv(&mut self, h: u8, out: &mut [u8]) -> Option<(usize, [u8; 4], u16)> {
        let (mut ip, mut port, mut n) = ([0; 4], 0, 0);
        (self.0.udp_recv(h, out, &mut ip, &mut port, &mut n) == 0).then(|| (usize::try_from(n).unwrap_or(0).min(out.len()), ip, port))
    }

    fn udp_close(&mut self, h: u8) {
        let _ = self.0.udp_close(h);
    }
}
