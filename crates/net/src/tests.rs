// made in Kim.T.W. 수정일 : 2026-12-26
//! 호스트 시험: 가짜 랜 선 한 가닥 양쪽에 `Net`(시험 대상)과 "상대"(smoltcp 로 짠 작은 서버 — DHCP·DNS·TCP 에코·UDP 에코·PING 응답)를 달고,
//! 9.0.23 `nethost_lwip.c` 와 같은 반환 코드·상태 번호로 `NetHost` 를 두드린다.
use super::*;
use core::cell::Cell;
use netapi::netcard::E_NODATA;
use smoltcp::wire::{DhcpMessageType, DhcpPacket, DhcpRepr, IpEndpoint};
use std::boxed::Box;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::vec::Vec;

type Q = Rc<RefCell<VecDeque<Vec<u8>>>>;

#[derive(Clone)]
struct Port {
    rx: Q,
    tx: Q,
    mac: [u8; 6],
    link: Rc<Cell<bool>>,
}

impl Nic for Port {
    fn mac(&self) -> [u8; 6] {
        self.mac
    }
    fn link(&mut self) -> bool {
        self.link.get()
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        self.tx.borrow_mut().push_back(frame.to_vec());
        true
    }
    fn rx(&mut self, buf: &mut [u8]) -> usize {
        match self.rx.borrow_mut().pop_front() {
            Some(f) => {
                buf[..f.len()].copy_from_slice(&f);
                f.len()
            }
            None => 0,
        }
    }
}

// ---- 상대 쪽 장치
struct PRx(Vec<u8>);
struct PTx<'a>(&'a Q);
impl RxToken for PRx {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}
impl TxToken for PTx<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut v = std::vec![0u8; len];
        let r = f(&mut v);
        self.0.borrow_mut().push_back(v);
        r
    }
}
struct PeerDev {
    rx: Q,
    tx: Q,
}
impl Device for PeerDev {
    type RxToken<'b> = PRx;
    type TxToken<'b> = PTx<'b>;
    fn receive(&mut self, _t: Instant) -> Option<(PRx, PTx<'_>)> {
        let f = self.rx.borrow_mut().pop_front()?;
        Some((PRx(f), PTx(&self.tx)))
    }
    fn transmit(&mut self, _t: Instant) -> Option<PTx<'_>> {
        Some(PTx(&self.tx))
    }
    fn capabilities(&self) -> DeviceCapabilities {
        let mut c = DeviceCapabilities::default();
        c.medium = Medium::Ethernet;
        c.max_transmission_unit = 1514;
        c
    }
}

fn leak_buf(n: usize) -> &'static mut [u8] {
    Box::leak(std::vec![0u8; n].into_boxed_slice())
}

const PEER_IP: [u8; 4] = [10, 0, 0, 1];
const CLIENT_IP: [u8; 4] = [10, 0, 0, 50];
const WEB_IP: [u8; 4] = [10, 0, 0, 99];

struct Peer {
    iface: Interface,
    dev: PeerDev,
    sockets: SocketSet<'static>,
    echo: SocketHandle,
    bye: SocketHandle,
    udp_echo: SocketHandle,
    dns: SocketHandle,
    dhcp: SocketHandle,
    bye_sent: bool,
    // DHCP 를 해 주는가 (끄면 수동 주소 시험)
    dhcp_on: bool,
    // 받은 DNS 질의 수
    dns_seen: u32,
    // 받은 DHCP 메시지: (종류, 요청한 주소, 서버 식별자가 있었나)
    dhcp_seen: Vec<(DhcpMessageType, Option<[u8; 4]>, bool)>,
    // 지난번 주소 요청(서버 식별자 없는 REQUEST)에 대답하지 않는다
    mute_reboot: bool,
}

impl Peer {
    fn new(rx: Q, tx: Q, now: Instant) -> Peer {
        let mut dev = PeerDev { rx, tx };
        let mut cfg = Config::new(HardwareAddress::Ethernet(EthernetAddress([2, 0, 0, 0, 0, 1])));
        cfg.random_seed = 77;
        let mut iface = Interface::new(cfg, &mut dev, now);
        iface.update_ip_addrs(|a| {
            let _ = a.push(IpCidr::Ipv4(Ipv4Cidr::new(Ipv4Address::from(PEER_IP), 24)));
        });
        let slots: &'static mut [SocketStorage<'static>] = Box::leak((0..8).map(|_| SocketStorage::EMPTY).collect::<Vec<_>>().into_boxed_slice());
        let mut sockets = SocketSet::new(slots);
        let mut mk_tcp = |port: u16| {
            let mut s = tcp::Socket::new(tcp::SocketBuffer::new(leak_buf(4096)), tcp::SocketBuffer::new(leak_buf(4096)));
            s.listen(port).unwrap();
            sockets.add(s)
        };
        let echo = mk_tcp(7);
        let bye = mk_tcp(9);
        let mut mk_udp = |port: u16| {
            let meta_rx: &'static mut [udp::PacketMetadata] = Box::leak(std::vec![udp::PacketMetadata::EMPTY; 4].into_boxed_slice());
            let meta_tx: &'static mut [udp::PacketMetadata] = Box::leak(std::vec![udp::PacketMetadata::EMPTY; 4].into_boxed_slice());
            let mut s = udp::Socket::new(udp::PacketBuffer::new(meta_rx, leak_buf(6000)), udp::PacketBuffer::new(meta_tx, leak_buf(6000)));
            s.bind(port).unwrap();
            sockets.add(s)
        };
        let udp_echo = mk_udp(7000);
        let dns = mk_udp(53);
        let dhcp = mk_udp(67);
        Peer { iface, dev, sockets, echo, bye, udp_echo, dns, dhcp, bye_sent: false, dhcp_on: true, dns_seen: 0, dhcp_seen: Vec::new(), mute_reboot: false }
    }

    fn poll(&mut self, ms: u64) {
        let now = Instant::from_millis(ms as i64);
        for _ in 0..4 {
            self.iface.poll(now, &mut self.dev, &mut self.sockets);
            self.serve();
        }
    }

    fn serve(&mut self) {
        // TCP 에코 (7)
        let s = self.sockets.get_mut::<tcp::Socket>(self.echo);
        if s.can_recv() && s.can_send() {
            let mut b = [0u8; 512];
            let n = s.recv_slice(&mut b).unwrap_or(0);
            let _ = s.send_slice(&b[..n]);
        }
        if s.state() == tcp::State::CloseWait {
            s.close();
        }
        if s.state() == tcp::State::Closed {
            let _ = s.listen(7);
        }
        // "안녕 하고 닫는" 서버 (9)
        let s = self.sockets.get_mut::<tcp::Socket>(self.bye);
        if s.state() == tcp::State::Established && !self.bye_sent && s.can_send() {
            let _ = s.send_slice(b"bye");
            s.close();
            self.bye_sent = true;
        }
        if s.state() == tcp::State::Closed {
            self.bye_sent = false;
            let _ = s.listen(9);
        }
        // UDP 에코
        let s = self.sockets.get_mut::<udp::Socket>(self.udp_echo);
        let mut b = [0u8; 1500];
        while let Ok((n, meta)) = s.recv_slice(&mut b) {
            let _ = s.send_slice(&b[..n], meta.endpoint);
        }
        // DNS
        let s = self.sockets.get_mut::<udp::Socket>(self.dns);
        while let Ok((n, meta)) = s.recv_slice(&mut b) {
            self.dns_seen += 1;
            let q = &b[..n];
            let mut i = 12;
            while q[i] != 0 {
                i += q[i] as usize + 1;
            }
            let qend = i + 5;
            let nx = q[12..qend].starts_with(&[2, b'n', b'x']);
            let mut r = Vec::new();
            r.extend_from_slice(&q[0..2]);
            r.extend_from_slice(&if nx { [0x81, 0x83] } else { [0x81, 0x80] });
            r.extend_from_slice(&[0, 1, 0, if nx { 0 } else { 1 }, 0, 0, 0, 0]);
            r.extend_from_slice(&q[12..qend]);
            if !nx {
                r.extend_from_slice(&[0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);
                r.extend_from_slice(&WEB_IP);
            }
            let _ = s.send_slice(&r, meta.endpoint);
        }
        // DHCP
        let dhcp_on = self.dhcp_on;
        let s = self.sockets.get_mut::<udp::Socket>(self.dhcp);
        while let Ok((n, _)) = s.recv_slice(&mut b) {
            if !dhcp_on {
                continue;
            }
            let Ok(pkt) = DhcpPacket::new_checked(&b[..n]) else { continue };
            let Ok(req) = DhcpRepr::parse(&pkt) else { continue };
            let asked = req.requested_ip.map(|a| a.octets());
            self.dhcp_seen.push((req.message_type, asked, req.server_identifier.is_some()));
            let reboot = req.message_type == DhcpMessageType::Request && req.server_identifier.is_none();
            if reboot && self.mute_reboot {
                continue;
            }
            let kind = match req.message_type {
                DhcpMessageType::Discover => DhcpMessageType::Offer,
                DhcpMessageType::Request if reboot && asked != Some(CLIENT_IP) => DhcpMessageType::Nak,
                DhcpMessageType::Request => DhcpMessageType::Ack,
                _ => continue,
            };
            let me = Ipv4Address::from(PEER_IP);
            let rep = DhcpRepr {
                message_type: kind,
                transaction_id: req.transaction_id,
                secs: 0,
                client_hardware_address: req.client_hardware_address,
                client_ip: Ipv4Address::UNSPECIFIED,
                your_ip: Ipv4Address::from(CLIENT_IP),
                server_ip: me,
                router: Some(me),
                subnet_mask: Some(Ipv4Address::new(255, 255, 255, 0)),
                relay_agent_ip: Ipv4Address::UNSPECIFIED,
                broadcast: true,
                requested_ip: None,
                client_identifier: None,
                server_identifier: Some(me),
                parameter_request_list: None,
                dns_servers: Some(heapless::Vec::from_slice(&[me]).unwrap()),
                max_size: None,
                renew_duration: None,
                rebind_duration: None,
                lease_duration: Some(3600),
                additional_options: &[],
            };
            let mut out = std::vec![0u8; rep.buffer_len()];
            let mut p = DhcpPacket::new_unchecked(&mut out[..]);
            rep.emit(&mut p).unwrap();
            let _ = s.send_slice(&out, IpEndpoint::new(IpAddress::Ipv4(Ipv4Address::BROADCAST), 68));
        }
    }
}

struct Env {
    net: Net<'static>,
    peer: Peer,
    t: u64,
    link: Rc<Cell<bool>>,
}

impl Env {
    fn new() -> Env {
        let a: Q = Rc::new(RefCell::new(VecDeque::new()));
        let b: Q = Rc::new(RefCell::new(VecDeque::new()));
        let link = Rc::new(Cell::new(true));
        let nic: &'static mut Port = Box::leak(Box::new(Port { rx: a.clone(), tx: b.clone(), mac: [2, 0, 0, 0, 0, 50], link: link.clone() }));
        let bufs: &'static mut NetBufs = Box::leak(Box::new(NetBufs::zeroed()));
        let aux: &'static mut NetAux<'static> = Box::leak(Box::new(NetAux::new()));
        let net = Net::new(bufs, aux, nic, 12345, 0);
        let peer = Peer::new(b, a, Instant::from_millis(0));
        Env { net, peer, t: 0, link }
    }

    fn run(&mut self, ms: u64) {
        let end = self.t + ms;
        while self.t < end {
            self.t += 5;
            self.net.poll(self.t);
            self.peer.poll(self.t);
        }
    }

    fn until(&mut self, ms: u64, mut f: impl FnMut(&mut Net<'static>) -> bool) -> bool {
        let end = self.t + ms;
        while self.t < end {
            if f(&mut self.net) {
                return true;
            }
            self.run(5);
        }
        f(&mut self.net)
    }

    fn up(&mut self) {
        assert!(self.until(20_000, |n| n.net_state() == NET_UP), "DHCP 로 주소를 못 받음");
    }

    fn tcp_state(&mut self, h: u8) -> (u8, u16, u16, u8) {
        let (mut st, mut rx, mut tx, mut why) = (0, 0, 0, 0);
        assert_eq!(self.net.tcp_state(h, &mut st, &mut rx, &mut tx, &mut why), 0);
        (st, rx, tx, why)
    }

    fn open(&mut self, port: u16) -> u8 {
        let mut h = 0;
        assert_eq!(self.net.tcp_open(0, &PEER_IP, port, 0, &mut h), 0);
        h
    }

    fn wait_state(&mut self, h: u8, want: u8) -> bool {
        self.until(5000, |n| {
            let (mut s, mut a, mut b, mut c) = (0, 0, 0, 0);
            n.tcp_state(h, &mut s, &mut a, &mut b, &mut c);
            s == want
        })
    }
}

#[test]
fn dhcp_gives_address_info_and_state_steps() {
    let mut e = Env::new();
    assert_eq!(e.net.net_state(), NET_DOWN); // 첫 poll 전: 링크 모름
    e.run(10);
    assert_eq!(e.net.net_state(), NET_SETUP); // 링크 O, 주소 아직
    let mut info = [0u8; 20];
    assert_eq!(e.net.get_ipinfo(&mut info), i32::from(E_NETDOWN));
    e.up();
    assert_eq!(e.net.get_ipinfo(&mut info), 0);
    assert_eq!(&info[0..4], &CLIENT_IP);
    assert_eq!(&info[4..8], &[255, 255, 255, 0]);
    assert_eq!(&info[8..12], &PEER_IP);
    assert_eq!(&info[12..16], &PEER_IP);
    assert_eq!(&info[16..20], &[0, 0, 0, 0]);
    assert!(e.net.take_event());
    let (link, ip, rx, tx) = e.net.diag();
    assert!(link && ip && rx > 0 && tx > 0);
}

fn last(ip: [u8; 4], gw: [u8; 4], valid: bool) -> LastLease {
    LastLease { addr: Manual { ip, mask: [255, 255, 255, 0], gw, dns: gw }, valid }
}

fn address(e: &mut Env) -> [u8; 4] {
    let i = e.net.ipinfo();
    [i[0], i[1], i[2], i[3]]
}

#[test]
fn no_dhcp_answer_keeps_a_valid_lease_if_the_gateway_is_there() {
    let mut e = Env::new();
    e.peer.dhcp_on = false;
    e.net.set_last(last(CLIENT_IP, PEER_IP, true));
    e.run(11_000);
    assert_eq!(e.net.net_state(), NET_SETUP, "먼저 DHCP 를 기다림");
    e.up();
    assert_eq!(address(&mut e), CLIENT_IP);
    assert_eq!(e.net.lease(), None, "서버에게서 받은 것이 아니면 다시 적지 않음");
}

#[test]
fn no_dhcp_answer_and_no_usable_lease_gives_a_link_local_address() {
    for l in [None, Some(last(CLIENT_IP, PEER_IP, false)), Some(last(CLIENT_IP, [10, 0, 0, 77], true))] {
        let mut e = Env::new();
        e.peer.dhcp_on = false;
        if let Some(l) = l {
            e.net.set_last(l);
        }
        e.up();
        assert_eq!(address(&mut e)[..2], [169, 254]);
        // 서버가 나타나면 그 주소로 바꾼다
        e.peer.dhcp_on = true;
        e.run(40_000);
        assert_eq!(address(&mut e), CLIENT_IP);
        assert_eq!(e.net.lease().map(|(a, s)| (a.ip, a.gw, s)), Some((CLIENT_IP, PEER_IP, 3600)));
    }
}

#[test]
fn manual_address_is_not_reported_while_not_connected() {
    let mut e = Env::new();
    e.link.set(false);
    e.net.set_config(Some(Manual { ip: CLIENT_IP, mask: [255, 255, 255, 0], gw: PEER_IP, dns: PEER_IP }));
    e.run(50);
    let mut info = [0u8; 20];
    assert!(!e.net.diag().1);
    assert_eq!(e.net.get_ipinfo(&mut info), i32::from(E_NETDOWN));
    e.link.set(true);
    e.run(50);
    assert!(e.net.diag().1);
    assert_eq!(e.net.get_ipinfo(&mut info), 0);
    assert_eq!(&info[..4], &CLIENT_IP);
}

#[test]
fn last_address_is_requested_first() {
    let mut e = Env::new();
    e.net.set_last(last(CLIENT_IP, PEER_IP, true));
    e.up();
    assert_eq!(e.peer.dhcp_seen.first(), Some(&(DhcpMessageType::Request, Some(CLIENT_IP), false)), "바로 REQUEST");
    assert!(e.peer.dhcp_seen.iter().all(|m| m.0 != DhcpMessageType::Discover));
    assert_eq!(e.net.lease().map(|l| l.0.ip), Some(CLIENT_IP));
    // 선이 빠졌다 다시 꽂히면 또 그 주소부터
    e.link.set(false);
    e.peer.dhcp_on = false; // 선이 빠진 동안은 대답이 오지 않음
    e.run(50);
    assert_eq!(e.net.lease(), None);
    e.peer.dhcp_seen.clear();
    e.peer.dhcp_on = true;
    e.link.set(true);
    e.up();
    assert_eq!(e.peer.dhcp_seen.first(), Some(&(DhcpMessageType::Request, Some(CLIENT_IP), false)));
}

#[test]
fn refused_last_address_starts_over_at_once() {
    let mut e = Env::new();
    e.net.set_last(last([192, 168, 9, 9], [192, 168, 9, 1], true));
    assert!(e.until(1000, |n| n.net_state() == NET_UP), "거절당하면 기다리지 않고 처음부터");
    assert_eq!(e.peer.dhcp_seen[0], (DhcpMessageType::Request, Some([192, 168, 9, 9]), false));
    assert_eq!(e.peer.dhcp_seen[1].0, DhcpMessageType::Discover);
    assert_eq!(e.net.lease().map(|l| l.0.ip), Some(CLIENT_IP));
}

#[test]
fn silent_server_falls_back_to_discover() {
    let mut e = Env::new();
    e.peer.mute_reboot = true;
    e.net.set_last(last(CLIENT_IP, PEER_IP, true));
    e.up();
    let kinds: Vec<_> = e.peer.dhcp_seen.iter().map(|m| m.0).collect();
    assert_eq!(kinds[..3], [DhcpMessageType::Request, DhcpMessageType::Request, DhcpMessageType::Discover]);
    assert!(e.t < 12_000, "{}", e.t);
}

#[test]
fn manual_address_works_without_dhcp_and_back() {
    let mut e = Env::new();
    e.peer.dhcp_on = false;
    e.net.set_config(Some(Manual { ip: CLIENT_IP, mask: [255, 255, 255, 0], gw: PEER_IP, dns: PEER_IP }));
    e.run(50);
    assert_eq!(e.net.net_state(), NET_UP);
    let mut info = [0u8; 20];
    assert_eq!(e.net.get_ipinfo(&mut info), 0);
    assert_eq!(&info[0..4], &CLIENT_IP);
    let h = e.open(7);
    assert!(e.wait_state(h, TCP_ESTABLISHED));
    // DHCP 로 돌아가면 주소를 잃고(연결은 "망 잃음"), 다시 받을 수 있다
    e.peer.dhcp_on = true;
    e.net.set_config(None);
    assert_ne!(e.net.net_state(), NET_UP);
    assert_eq!(e.tcp_state(h).3, REASON_NETLOST);
    assert_eq!(e.tcp_state(h).0, TCP_CLOSED);
    e.up();
}

#[test]
fn shut_leaves_no_address_even_a_manual_one() {
    let mut e = Env::new();
    e.net.set_config(Some(Manual { ip: [10, 0, 0, 5], mask: [255, 255, 255, 0], gw: [10, 0, 0, 1], dns: [10, 0, 0, 1] }));
    e.run(10); // 연결 확인
    assert!(e.net.diag().1);
    e.net.shut();
    assert!(!e.net.diag().1);
    assert_eq!(e.net.ipinfo(), [0; 20]);
    e.net.renew();
    assert_eq!(&e.net.ipinfo()[..4], &[10, 0, 0, 5]);
}

#[test]
fn renew_drops_address_and_gets_it_again() {
    let mut e = Env::new();
    e.up();
    let h = e.open(7);
    assert!(e.wait_state(h, TCP_ESTABLISHED));
    // 다시 연결: 주소를 버리고(연결은 "망 잃음") DHCP 를 처음부터 → 다시 받는다
    e.net.renew();
    assert_ne!(e.net.net_state(), NET_UP);
    assert_eq!(e.tcp_state(h).3, REASON_NETLOST);
    assert_eq!(e.net.config(), None);
    e.up();
    let mut info = [0u8; 20];
    assert_eq!(e.net.get_ipinfo(&mut info), 0);
    assert_eq!(&info[0..4], &CLIENT_IP);
    // 수동 주소에서 다시 연결 = 같은 주소를 다시 넣음
    let m = Manual { ip: [10, 0, 2, 77], mask: [255, 255, 255, 0], gw: PEER_IP, dns: PEER_IP };
    e.peer.dhcp_on = false;
    e.net.set_config(Some(m));
    e.net.renew();
    e.run(20);
    assert_eq!(e.net.net_state(), NET_UP);
    assert_eq!(e.net.config(), Some(m));
    assert_eq!(e.net.get_ipinfo(&mut info), 0);
    assert_eq!(&info[0..4], &[10, 0, 2, 77]);
}

#[test]
fn same_config_again_keeps_the_address() {
    let mut e = Env::new();
    e.up();
    let h = e.open(7);
    assert!(e.wait_state(h, TCP_ESTABLISHED));
    e.net.set_config(None);
    assert_eq!(e.net.net_state(), NET_UP);
    assert_eq!(e.tcp_state(h).0, TCP_ESTABLISHED);
}

#[test]
fn dns_ok_nxdomain_cancel_busy_and_numeric() {
    let mut e = Env::new();
    let (mut st, mut ip, mut err) = (0u8, [0u8; 4], 0u8);
    assert_eq!(e.net.dns_start(b"host.test"), i32::from(E_NETDOWN)); // 주소 전
    e.up();
    assert_eq!(e.net.dns_start(b""), i32::from(E_BADARG));
    assert_eq!(e.net.dns_start(b"a b"), i32::from(E_BADARG));
    assert_eq!(e.net.dns_start(b"host.test"), 0);
    assert_eq!(e.net.dns_start(b"other.test"), i32::from(E_NOSLOT)); // 진행 중
    e.net.dns_result(&mut st, &mut ip, &mut err);
    assert_eq!(st, DNS_PENDING);
    assert!(e.until(5000, |n| {
        n.dns_result(&mut st, &mut ip, &mut err);
        st != DNS_PENDING
    }));
    assert_eq!((st, ip, err), (DNS_OK, WEB_IP, 0));
    // 없는 이름: 빨리 끝났으니 "없는 이름"
    assert_eq!(e.net.dns_start(b"nx.test"), 0);
    assert!(e.until(5000, |n| {
        n.dns_result(&mut st, &mut ip, &mut err);
        st != DNS_PENDING
    }));
    assert_eq!((st, ip, err), (DNS_FAIL, [0; 4], DNSERR_NXDOMAIN));
    // 취소 → IDLE
    assert_eq!(e.net.dns_start(b"host.test"), 0);
    assert_eq!(e.net.dns_cancel(), 0);
    e.net.dns_result(&mut st, &mut ip, &mut err);
    assert_eq!(st, DNS_IDLE);
    e.run(200); // 늦게 온 답은 버려진다
    e.net.dns_result(&mut st, &mut ip, &mut err);
    assert_eq!(st, DNS_IDLE);
    // 숫자 주소는 질의 없이
    let seen = e.peer.dns_seen;
    assert_eq!(e.net.dns_start(b"1.2.3.4"), 0);
    e.net.dns_result(&mut st, &mut ip, &mut err);
    assert_eq!((st, ip), (DNS_OK, [1, 2, 3, 4]));
    assert_eq!(e.peer.dns_seen, seen);
}

#[test]
fn tcp_echo_round_trip_and_close() {
    let mut e = Env::new();
    e.up();
    let h = e.open(7);
    assert_eq!(e.tcp_state(h).0, TCP_SYN_SENT);
    assert!(e.wait_state(h, TCP_ESTABLISHED));
    let (_, rx, tx, why) = e.tcp_state(h);
    assert_eq!((rx, why), (0, REASON_NONE));
    assert!(tx > 1000);
    let mut info = [0u8; 8];
    assert_eq!(e.net.tcp_info(h, &mut info), 0);
    assert_eq!(&info[0..4], &PEER_IP);
    assert_eq!(&info[4..6], &7u16.to_le_bytes());
    let lp = u16::from_le_bytes([info[6], info[7]]);
    assert!((16384..=32767).contains(&lp));
    // 보내고 에코를 받음 (큰 자료: 여러 번에 나눠)
    let msg: Vec<u8> = (0..3000u32).map(|i| (i * 7) as u8).collect();
    let mut sent = 0usize;
    let mut got: Vec<u8> = Vec::new();
    let end = e.t + 20_000;
    while got.len() < msg.len() && e.t < end {
        if sent < msg.len() {
            let mut acc = 0;
            assert_eq!(e.net.tcp_send(h, &msg[sent..], true, &mut acc), 0);
            sent += acc as usize;
        }
        let mut buf = [0u8; 700];
        let mut n = 0;
        assert_eq!(e.net.tcp_recv(h, &mut buf, &mut n), 0);
        got.extend_from_slice(&buf[..n as usize]);
        e.run(5);
    }
    assert_eq!(got, msg);
    assert_eq!(e.net.tcp_flush(h), 0);
    // 닫기: 핸들이 바로 비고, 끝난 소켓은 뒤에서 정리되어 닫은 직후 여러 번 열어도 모자라지 않음
    assert_eq!(e.net.tcp_close(h, false), 0);
    assert_eq!(e.net.tcp_close(h, false), 0); // 이미 없음 → 0
    let (mut s, mut a, mut b, mut c) = (0, 0, 0, 0);
    assert_eq!(e.net.tcp_state(h, &mut s, &mut a, &mut b, &mut c), i32::from(E_NOHANDLE));
    e.run(500);
    for _ in 0..6 {
        let h2 = e.open(7);
        assert!(e.wait_state(h2, TCP_ESTABLISHED));
        e.net.tcp_close(h2, false);
        e.run(300);
    }
}

#[test]
fn peer_close_keeps_data_until_read() {
    let mut e = Env::new();
    e.up();
    let h = e.open(9);
    assert!(e.wait_state(h, TCP_CLOSE_WAIT));
    let (_, rx, _, _) = e.tcp_state(h);
    assert_eq!(rx, 3);
    let mut buf = [0u8; 8];
    let mut n = 0;
    assert_eq!(e.net.tcp_recv(h, &mut buf, &mut n), 0);
    assert_eq!((n, &buf[..3]), (3, &b"bye"[..]));
    assert_eq!(e.net.tcp_recv(h, &mut buf, &mut n), 0);
    assert_eq!(n, 0);
    // 이쪽에서도 닫으면 정상 종료
    assert_eq!(e.net.tcp_close(h, false), 0);
    e.run(500);
    assert!(e.net.take_event());
}

#[test]
fn refused_connection_and_argument_errors() {
    let mut e = Env::new();
    let mut h = 0;
    assert_eq!(e.net.tcp_open(0, &PEER_IP, 7, 0, &mut h), i32::from(E_NETDOWN));
    e.up();
    assert_eq!(e.net.tcp_open(0, &PEER_IP, 7, OPEN_PASSIVE, &mut h), i32::from(E_BADARG));
    let h = e.open(10); // 듣는 이 없음 → RST
    assert!(e.wait_state(h, TCP_CLOSED));
    assert_eq!(e.tcp_state(h).3, REASON_REFUSED);
    // 같은 지역 포트 중복 → INUSE, 핸들 부족 → NOSLOT
    let mut h1 = 0;
    assert_eq!(e.net.tcp_open(5000, &PEER_IP, 7, 0, &mut h1), 0);
    let mut h2 = 0;
    assert_eq!(e.net.tcp_open(5000, &PEER_IP, 7, 0, &mut h2), i32::from(E_INUSE));
    let mut full = false;
    for _ in 0..NCONN {
        let mut x = 0;
        match e.net.tcp_open(0, &PEER_IP, 7, 0, &mut x) {
            0 => {}
            r => {
                assert_eq!(r, i32::from(E_NOSLOT));
                full = true;
            }
        }
    }
    assert!(full);
    // 모르는 핸들 (연 적 없는 번호)
    let (mut s, mut a, mut b, mut c) = (0, 0, 0, 0);
    let free = (0..NCONN as u8).find(|&i| e.net.tcp_close(i, true) == 0 && e.net.tcp_state(i, &mut s, &mut a, &mut b, &mut c) != 0).unwrap();
    let mut acc = 0;
    assert_eq!(e.net.tcp_send(free, b"x", false, &mut acc), i32::from(E_NOHANDLE));
    let mut n = 0;
    let mut d = [0u8; 4];
    assert_eq!(e.net.tcp_recv(free, &mut d, &mut n), i32::from(E_NOHANDLE));
    assert_eq!(e.net.tcp_flush(free), i32::from(E_NOHANDLE));
    assert_eq!(e.net.tcp_info(free, &mut [0u8; 8]), i32::from(E_NOHANDLE));
    assert_eq!(e.net.tcp_send(200, b"x", false, &mut acc), i32::from(E_NOHANDLE));
}

#[test]
fn link_loss_kills_connections_and_dns() {
    let mut e = Env::new();
    e.up();
    let h = e.open(7);
    assert!(e.wait_state(h, TCP_ESTABLISHED));
    assert_eq!(e.net.dns_start(b"host.test"), 0);
    e.net.take_event();
    e.link.set(false);
    e.run(20);
    assert_eq!(e.net.net_state(), NET_DOWN);
    assert!(e.net.take_event());
    let (st, _, _, why) = e.tcp_state(h);
    assert_eq!((st, why), (TCP_CLOSED, REASON_NETLOST));
    let (mut s, mut ip, mut err) = (0u8, [0u8; 4], 0u8);
    e.net.dns_result(&mut s, &mut ip, &mut err);
    assert_eq!((s, err), (DNS_FAIL, DNSERR_NETLOST));
    let mut acc = 0;
    assert_eq!(e.net.tcp_send(h, b"x", false, &mut acc), i32::from(E_NOHANDLE));
    assert_eq!(e.net.tcp_close(h, true), 0);
    // 선이 돌아오면 링크는 올라온다 (주소는 DHCP 갱신 몫 — 오래 걸릴 수 있어 상태만 확인)
    e.link.set(true);
    e.run(20);
    assert_ne!(e.net.net_state(), NET_DOWN);
}

#[test]
fn udp_echo_queue_limits_and_errors() {
    let mut e = Env::new();
    let mut h = 0;
    assert_eq!(e.net.udp_open(0, &mut h), i32::from(E_NETDOWN));
    e.up();
    assert_eq!(e.net.udp_open(0, &mut h), 0);
    let (mut cnt, mut old, mut lp) = (0u8, 0u16, 0u16);
    assert_eq!(e.net.udp_state(h, &mut cnt, &mut old, &mut lp), 0);
    assert_eq!((cnt, old), (0, 0));
    assert!((16384..=32767).contains(&lp));
    let mut h2 = 0;
    assert_eq!(e.net.udp_open(lp, &mut h2), i32::from(E_INUSE));
    assert_eq!(e.net.udp_open(6000, &mut h2), 0);
    assert_ne!(h2, h);
    // 받을 것이 없음
    let mut d = [0u8; 2000];
    let (mut ip, mut port, mut got) = ([0u8; 4], 0u16, 0i32);
    assert_eq!(e.net.udp_recv(h, &mut d, &mut ip, &mut port, &mut got), i32::from(E_NODATA));
    // 보내고 에코 (길이 다른 것 여섯 개: 칸은 4 — 나머지는 소켓에 남거나 버려짐)
    for i in 1..=6usize {
        let msg: Vec<u8> = (0..i * 10).map(|x| x as u8).collect();
        assert_eq!(e.net.udp_send(h, &PEER_IP, 7000, &msg), 0, "send {i}");
        e.run(20);
    }
    e.run(100);
    assert_eq!(e.net.udp_state(h, &mut cnt, &mut old, &mut lp), 0);
    assert_eq!(cnt as usize, UQ);
    assert_eq!(old, 10); // 가장 오래된 것
    for i in 1..=UQ {
        assert_eq!(e.net.udp_recv(h, &mut d, &mut ip, &mut port, &mut got), 0);
        assert_eq!((got as usize, ip, port), (i * 10, PEER_IP, 7000));
        assert_eq!(d[..got as usize], (0..i * 10).map(|x| x as u8).collect::<Vec<_>>()[..]);
        e.run(5);
    }
    // 칸이 비면 소켓에 남아 있던 것이 이어서 들어옴
    e.run(50);
    assert_eq!(e.net.udp_state(h, &mut cnt, &mut old, &mut lp), 0);
    assert!(cnt as usize >= 1);
    // 작은 상자로 받으면 앞부분만
    let mut small = [0u8; 4];
    assert_eq!(e.net.udp_recv(h, &mut small, &mut ip, &mut port, &mut got), 0);
    assert_eq!(got, 4);
    // 너무 큰 자료·모르는 핸들·닫기
    assert_eq!(e.net.udp_send(h, &PEER_IP, 7000, &std::vec![0u8; UDP_MAX + 1]), i32::from(E_BADARG));
    assert_eq!(e.net.udp_send(3, &PEER_IP, 7000, b"x"), i32::from(E_NOHANDLE));
    assert_eq!(e.net.udp_close(h), 0);
    assert_eq!(e.net.udp_close(h), i32::from(E_NOHANDLE));
    assert_eq!(e.net.udp_state(h, &mut cnt, &mut old, &mut lp), i32::from(E_NOHANDLE));
    assert_eq!(e.net.udp_open(0, &mut h), 0); // 핸들 되살림
}

#[test]
fn ping_reply_keeps_msx_id_and_seq() {
    let mut e = Env::new();
    let mut out = [0u8; 11];
    assert_eq!(e.net.echo_send(&PEER_IP, 0, 1, 1, 8), i32::from(E_NETDOWN));
    e.up();
    assert_eq!(e.net.echo_recv(&mut out), i32::from(E_NODATA));
    assert_eq!(e.net.echo_send(&PEER_IP, 64, 0xBEEF, 0x0102, 100), 0);
    let mut got = false;
    for _ in 0..600 {
        e.run(5);
        if e.net.echo_recv(&mut out) == 0 {
            got = true;
            break;
        }
    }
    assert!(got);
    assert_eq!(&out[0..4], &PEER_IP);
    assert_eq!(u16::from_le_bytes([out[5], out[6]]), 0xBEEF);
    assert_eq!(u16::from_le_bytes([out[7], out[8]]), 0x0102);
    assert_eq!(u16::from_le_bytes([out[9], out[10]]), 100);
    assert_eq!(e.net.echo_recv(&mut out), i32::from(E_NODATA));
    assert_eq!(e.net.echo_send(&PEER_IP, 0, 1, 1, 2000), i32::from(E_BADARG));
}

#[test]
fn any_call_sequence_is_safe() {
    // 아무 순서로 불러도 패닉이 없어야 한다 (모르는 핸들·닫은 것 또 닫기·DNS 취소 겹침 등)
    let mut e = Env::new();
    let mut seed = 99u32;
    let mut rnd = move || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 16) as usize
    };
    for step in 0..400 {
        let h = (rnd() % 6) as u8;
        let mut b = [0u8; 64];
        let (mut a1, mut a2, mut a3, mut a4) = (0u8, 0u16, 0u16, 0u8);
        let mut g = 0i32;
        match rnd() % 17 {
            0 => {
                let mut x = 0;
                let p = [7u16, 9, 10][rnd() % 3];
                e.net.tcp_open(0, &PEER_IP, p, 0, &mut x);
            }
            1 => {
                e.net.tcp_close(h, rnd() % 2 == 0);
            }
            2 => {
                e.net.tcp_state(h, &mut a1, &mut a2, &mut a3, &mut a4);
            }
            3 => {
                let n = rnd() % 64;
                e.net.tcp_send(h, &b[..n], rnd() % 2 == 0, &mut g);
            }
            4 => {
                e.net.tcp_recv(h, &mut b, &mut g);
            }
            5 => {
                e.net.tcp_flush(h);
            }
            6 => {
                let mut x = 0;
                let p = (rnd() % 3) as u16 * 100;
                e.net.udp_open(p, &mut x);
            }
            7 => {
                e.net.udp_close(h);
            }
            8 => {
                let n = rnd() % 64;
                e.net.udp_send(h, &PEER_IP, 7000, &b[..n]);
            }
            9 => {
                e.net.udp_recv(h, &mut b, &mut [0; 4], &mut a3, &mut g);
            }
            10 => {
                e.net.dns_start(b"host.test");
            }
            11 => {
                e.net.dns_cancel();
            }
            12 => {
                e.net.echo_send(&PEER_IP, 0, step as u16, 1, 20);
            }
            13 => {
                e.net.echo_recv(&mut [0u8; 11]);
            }
            14 => {
                e.net.udp_state(h, &mut a1, &mut a3, &mut a2);
            }
            15 => {
                let up = rnd() % 8 != 0;
                e.link.set(up);
            }
            _ => {
                e.run(40);
            }
        }
        e.run(5);
    }
}

/// 진짜 `NetCard`(포트 28h~2Bh)를 `Net` 호스트에 물려 MSX 가 보는 순서 그대로: DNS → TCP 에코 → UDP → PING
mod through_card {
    use super::*;
    use netapi::netcard::{
        CMD_DNS_RESULT, CMD_DNS_START, CMD_ECHO_RECV, CMD_ECHO_SEND, CMD_NET_STATE, CMD_TCP_CLOSE, CMD_TCP_OPEN, CMD_TCP_RECV, CMD_TCP_SEND, CMD_TCP_STATE, CMD_UDP_OPEN,
        CMD_UDP_RECV, CMD_UDP_SEND, E_OK, NetCard, ST_BUSY,
    };

    struct Cart {
        c: NetCard,
        /// CPU 시각 (맨 정수로 두고 부를 때 `.into()` 로 `Cycles` — 포트도 `u16` 에서 `.into()` 로 `Port`. net 은 msx-types 에 직접 의존하지 않음)
        now: u64,
    }

    impl Cart {
        /// 명령 하나: (오류 코드, 결과 바이트)
        fn cmd(&mut self, e: &mut Env, cmd: u8, args: &[u8], data: &[u8]) -> (u8, Vec<u8>) {
            for &b in data {
                self.c.io_write(&mut e.net, 0x29u16.into(), b, self.now.into());
            }
            for &b in args {
                self.c.io_write(&mut e.net, 0x2Au16.into(), b, self.now.into());
            }
            self.c.io_write(&mut e.net, 0x28u16.into(), cmd, self.now.into());
            while self.c.io_read(&mut e.net, 0x28u16.into(), self.now.into()) & ST_BUSY != 0 {
                self.now += 64;
            }
            let err = self.c.io_read(&mut e.net, 0x2Bu16.into(), self.now.into());
            let n = match cmd {
                CMD_NET_STATE | CMD_TCP_OPEN | CMD_UDP_OPEN => 1,
                CMD_DNS_RESULT | CMD_TCP_STATE => 6,
                CMD_TCP_SEND | CMD_TCP_RECV => 2,
                CMD_UDP_RECV => 8,
                CMD_ECHO_RECV => 11,
                _ => 0,
            };
            let mut res = Vec::new();
            if err == E_OK {
                for _ in 0..n {
                    res.push(self.c.io_read(&mut e.net, 0x2Au16.into(), self.now.into()));
                }
            }
            e.run(5); // 그 사이 망이 돈다
            (err, res)
        }

        /// 자료 창(+1)에서 n 바이트
        fn take(&mut self, e: &mut Env, n: usize) -> Vec<u8> {
            (0..n).map(|_| self.c.io_read(&mut e.net, 0x29u16.into(), self.now.into())).collect()
        }
    }

    #[test]
    fn dns_tcp_udp_ping_via_card_ports() {
        let mut e = Env::new();
        e.up();
        let mut c = NetCard::default();
        c.enabled = true;
        let mut m = Cart { c, now: 1000 };
        assert_eq!(m.cmd(&mut e, CMD_NET_STATE, &[], &[]), (E_OK, std::vec![2]));
        // DNS
        let mut a = std::vec![9u8];
        a.extend_from_slice(b"host.test");
        assert_eq!(m.cmd(&mut e, CMD_DNS_START, &a, &[]).0, E_OK);
        let mut r = Vec::new();
        for _ in 0..400 {
            r = m.cmd(&mut e, CMD_DNS_RESULT, &[], &[]).1;
            if r[0] != DNS_PENDING {
                break;
            }
        }
        assert_eq!(r, std::vec![DNS_OK, 10, 0, 0, 99, 0]);
        // TCP 에코
        let mut open = std::vec![0u8, 0]; // 내 포트 0
        open.extend_from_slice(&PEER_IP);
        open.extend_from_slice(&7u16.to_le_bytes());
        open.push(0);
        let (er, res) = m.cmd(&mut e, CMD_TCP_OPEN, &open, &[]);
        assert_eq!(er, E_OK);
        let h = res[0];
        let mut st = Vec::new();
        for _ in 0..400 {
            st = m.cmd(&mut e, CMD_TCP_STATE, &[h], &[]).1;
            if st[0] == TCP_ESTABLISHED {
                break;
            }
        }
        assert_eq!(st[0], TCP_ESTABLISHED);
        let payload = b"hello from the MSX";
        let (er, res) = m.cmd(&mut e, CMD_TCP_SEND, &[h, payload.len() as u8, 0, 1], payload);
        assert_eq!(er, E_OK);
        assert_eq!(res[0] as usize, payload.len());
        let mut got = Vec::new();
        for _ in 0..400 {
            let (er, res) = m.cmd(&mut e, CMD_TCP_RECV, &[h, 64, 0], &[]);
            assert_eq!(er, E_OK);
            let n = usize::from(res[0]) | (usize::from(res[1]) << 8);
            got.extend(m.take(&mut e, n));
            if got.len() >= payload.len() {
                break;
            }
        }
        assert_eq!(got, payload);
        assert_eq!(m.cmd(&mut e, CMD_TCP_CLOSE, &[h], &[]).0, E_OK);
        // UDP 에코
        let (er, res) = m.cmd(&mut e, CMD_UDP_OPEN, &[0, 0], &[]);
        assert_eq!(er, E_OK);
        let uh = res[0];
        let mut a = std::vec![uh];
        a.extend_from_slice(&PEER_IP);
        a.extend_from_slice(&7000u16.to_le_bytes());
        a.extend_from_slice(&5u16.to_le_bytes());
        assert_eq!(m.cmd(&mut e, CMD_UDP_SEND, &a, b"ABCDE").0, E_OK);
        let mut ok = false;
        for _ in 0..400 {
            let (er, res) = m.cmd(&mut e, CMD_UDP_RECV, &[uh, 64, 0], &[]);
            if er == E_OK {
                assert_eq!(&res[0..4], &PEER_IP);
                assert_eq!(u16::from_le_bytes([res[4], res[5]]), 7000);
                assert_eq!(u16::from_le_bytes([res[6], res[7]]), 5);
                let d = m.take(&mut e, 5);
                assert_eq!(d, b"ABCDE");
                ok = true;
                break;
            }
            assert_eq!(er, E_NODATA);
        }
        assert!(ok);
        // PING
        let mut a = Vec::new();
        a.extend_from_slice(&PEER_IP);
        a.push(0);
        a.extend_from_slice(&0x4321u16.to_le_bytes());
        a.extend_from_slice(&9u16.to_le_bytes());
        a.extend_from_slice(&16u16.to_le_bytes());
        assert_eq!(m.cmd(&mut e, CMD_ECHO_SEND, &a, &[]).0, E_OK);
        let mut ok = false;
        for _ in 0..400 {
            let (er, res) = m.cmd(&mut e, CMD_ECHO_RECV, &[], &[]);
            if er == E_OK {
                assert_eq!(&res[0..4], &PEER_IP);
                assert_eq!(u16::from_le_bytes([res[5], res[6]]), 0x4321);
                assert_eq!(u16::from_le_bytes([res[7], res[8]]), 9);
                assert_eq!(u16::from_le_bytes([res[9], res[10]]), 16);
                ok = true;
                break;
            }
        }
        assert!(ok);
    }
}

#[test]
fn wired_first_then_wireless() {
    let s = |have, on, up| SideNow { have, on, up };
    let ok = s(true, true, true);
    let off = s(true, false, true);
    let none = SideNow::default();
    // 둘 다 되면 유선
    assert!(!use_wifi(ok, ok));
    // 유선을 끄면 무선, 무선을 끄면 유선
    assert!(use_wifi(off, ok));
    assert!(!use_wifi(ok, off));
    // 유선이 켜져 있어도 선이 빠졌으면 무선, 다시 꽂으면 유선
    assert!(use_wifi(s(true, true, false), ok));
    assert!(!use_wifi(ok, s(true, true, false)));
    // 둘 다 아직 안 붙었으면 유선에서 기다림
    assert!(!use_wifi(s(true, true, false), s(true, true, false)));
    // 한쪽 랜카드만 있으면 그쪽
    assert!(use_wifi(none, ok) && use_wifi(none, off));
    assert!(!use_wifi(ok, none) && !use_wifi(off, none));
    // 유선이 꺼지고 무선이 아직 붙는 중이면 무선에서 기다림
    assert!(use_wifi(off, s(true, true, false)));
}
