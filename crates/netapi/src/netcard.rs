// made in Kim.T.W. 수정일 : 2026-12-26
//! X86MSX 네트워크 카트리지 (포트 28h~2Bh) — 9.0.23 `src/netcard.c`·`netcard.h` 이식.
//!
//! 명령·상태 레지스터 틀: 포트 +0 = 명령(쓰기)·상태(읽기), +1 = 자료 창, +2 = 인자(쓰기)·결과(읽기), +3 = 인터럽트(쓰기)·오류 코드(읽기).
//! 실제 통신은 **호스트 쪽**이 한다 — 9.0.23 의 `NetHost` 콜백 묶음이 여기서는 [`NetHost`] 특성(trait)이고, 호출마다 `&mut dyn NetHost` 로 넘긴다
//! (`ScsiMedia` 와 같은 방식, 할당 없음). 9.0.23 에서 NULL 인 칸 = [`NetHost::has`] 가 `false` 인 기능, 호스트 자체가 없음 = [`NoHost`].
//! 9.0.23 은 전역 콜백 셋(`netcard_bootwait_cb`·`boottext_cb`·`bootsetup_cb`)과 전역 명령 수(`netcard_act`)가 따로 있었는데,
//! 여기서는 부팅 콜백이 [`NetHost`] 의 메서드(기본: 아무것도 안 함), 명령 수가 [`NetCard::act`] 필드다 (호스트가 없으면 부팅 콜백도 없는 것).
//! 모든 버퍼는 크기가 정해져 있고(`ARG_MAX`·`RES_MAX`·`DATA_MAX`), 어떤 레지스터 순서에도 패닉하지 않는다.
//!
//! 정답지 검증: `rust/tools/netcard_ref/` (원본 netcard.c 를 가짜 호스트로 돌린 해시) ↔ 이 파일의 `same_as_c_reference` 시험.

use msx_state::{Field, Visit};
use msx_types::{Cycles, Port};

/// 포트 +0 ~ +3 사용, +4 ~ +7 예약 (8포트 단위로 정렬)
pub const DEFAULT_BASE: u8 = 0x28;
/// DNS_START: 길이 1바이트 + 이름 255바이트까지
pub const ARG_MAX: usize = 260;
pub const RES_MAX: usize = 64;
pub const DATA_MAX: usize = 2048;
/// TCP 핸들 0~3
pub const MAX_CONN: usize = 4;
/// UDP 핸들 0~3 (TCP 와 따로 센다)
pub const MAX_UDP: usize = 4;
/// UDP 자료 최대 길이 (이더넷 MTU 1500 - IP 20 - UDP 8)
pub const UDP_MAX: usize = 1472;
/// 명령 하나가 BUSY 로 보이는 시간 (Z80 T-state)
const BUSY_CYCLES: Cycles = Cycles::new(64);

// 상태 포트(+0) 비트
pub const ST_BUSY: u8 = 0x80;
pub const ST_DONE: u8 = 0x40;
pub const ST_IRQ: u8 = 0x20;
pub const ST_NETUP: u8 = 0x10;
pub const ST_ERR: u8 = 0x08;

// 인터럽트 포트(+3) 쓰기 비트
pub const INT_ENABLE: u8 = 0x01;
/// 1 을 쓰면 IRQ 깃발을 지운다
pub const INT_ACK: u8 = 0x02;

// 명령 코드
pub const CMD_RESET: u8 = 0x01;
pub const CMD_NET_STATE: u8 = 0x02;
pub const CMD_GET_IPINFO: u8 = 0x03;
pub const CMD_DNS_START: u8 = 0x10;
pub const CMD_DNS_RESULT: u8 = 0x11;
pub const CMD_DNS_CANCEL: u8 = 0x12;
pub const CMD_DNS_SETIP: u8 = 0x13;
pub const CMD_TCP_OPEN: u8 = 0x20;
pub const CMD_TCP_CLOSE: u8 = 0x21;
pub const CMD_TCP_ABORT: u8 = 0x22;
pub const CMD_TCP_STATE: u8 = 0x23;
pub const CMD_TCP_SEND: u8 = 0x24;
pub const CMD_TCP_RECV: u8 = 0x25;
pub const CMD_TCP_FLUSH: u8 = 0x26;
pub const CMD_TCP_INFO: u8 = 0x27;
pub const CMD_UDP_OPEN: u8 = 0x30;
pub const CMD_UDP_CLOSE: u8 = 0x31;
pub const CMD_UDP_STATE: u8 = 0x32;
pub const CMD_UDP_SEND: u8 = 0x33;
pub const CMD_UDP_RECV: u8 = 0x34;
pub const CMD_ECHO_SEND: u8 = 0x40;
pub const CMD_ECHO_RECV: u8 = 0x41;
pub const CMD_BOOT_WAIT: u8 = 0x42;
pub const CMD_BOOT_SETUP: u8 = 0x43;
pub const CMD_BOOT_TEXT: u8 = 0x44;
/// 부팅 안내에서 F2 → 롬이 글자 화면 설정을 돌림 (인자 = 키, [`SetupTerm`]) — 9.0.23 에 없는 명령
pub const CMD_SETUP_TERM: u8 = 0x45;
/// 설정 화면 글자열의 최대 길이
pub const TERM_MAX: usize = 1536;
/// [`CMD_SETUP_TERM`] 의 인자: 화면을 새로 연다
pub const TERM_OPEN: u8 = 0xFF;
/// [`CMD_SETUP_TERM`] 의 인자: 부팅 안내 화면을 연다 (키는 안 옴) / 롬이 안내 화면을 떠남
pub const TERM_BOOT: u8 = 0xFE;
pub const TERM_CLOSE: u8 = 0xFD;
/// [`TERM_BOOT`] 와 같되 롬이 80 칸 화면을 열었음 (MSX2 부터)
pub const TERM_BOOT_WIDE: u8 = 0xFC;

/// 롬(글자 화면)과 호스트 사이의 우편함. 롬은 키를 놓고 화면 글자열을 가져가고, 호스트(셸)는 프레임마다 키를 읽어 글자열을 채운다.
/// 상태 저장에는 안 들어간다 (리셋하면 비움)
#[derive(Clone, Debug)]
pub struct SetupTerm {
    open: bool,
    fresh: bool,
    closing: bool,
    boot: bool,
    wide: bool,
    keys: [u8; 16],
    nk: usize,
    out: [u8; TERM_MAX],
    nout: usize,
}

impl Default for SetupTerm {
    fn default() -> Self {
        Self::new()
    }
}

impl SetupTerm {
    pub const fn new() -> Self {
        Self { open: false, fresh: false, closing: false, boot: false, wide: false, keys: [0; 16], nk: 0, out: [0; TERM_MAX], nout: 0 }
    }
    /// 롬이 설정 화면을 돌리는 중인가
    pub fn is_open(&self) -> bool {
        self.open && !self.closing
    }
    /// 설정 화면이 아니라 부팅 안내 화면인가
    pub fn is_boot(&self) -> bool {
        self.boot
    }
    /// 부팅 안내 화면이 80 칸인가
    pub fn is_wide(&self) -> bool {
        self.wide
    }
    /// 새로 열렸나 (한 번만 참)
    pub fn take_fresh(&mut self) -> bool {
        core::mem::take(&mut self.fresh)
    }
    pub fn pop_key(&mut self) -> Option<u8> {
        if self.nk == 0 {
            return None;
        }
        let k = self.keys[0];
        self.keys.copy_within(1..self.nk, 0);
        self.nk -= 1;
        Some(k)
    }
    /// 앞에 보낸 글자열을 롬이 가져갔나 (그때만 새로 채운다)
    pub fn can_send(&self) -> bool {
        self.open && self.nout == 0
    }
    /// 화면 글자열을 채울 자리. 채운 길이는 [`SetupTerm::send`] 로
    pub fn buf(&mut self) -> &mut [u8; TERM_MAX] {
        &mut self.out
    }
    pub fn send(&mut self, n: usize) {
        self.nout = n.min(TERM_MAX);
    }
    /// 설정 화면을 끝낸다 (롬이 다음 물음에서 나감)
    pub fn close(&mut self) {
        self.closing = true;
    }
    /// 롬의 물음 하나: (계속 돌릴까, 가져간 글자 수)
    fn exchange(&mut self, key: u8, to: &mut [u8]) -> (bool, usize) {
        if matches!(key, TERM_OPEN | TERM_BOOT | TERM_BOOT_WIDE) {
            *self = Self::new();
            (self.open, self.fresh, self.boot, self.wide) = (true, true, key != TERM_OPEN, key == TERM_BOOT_WIDE);
        } else if key == TERM_CLOSE {
            *self = Self::new();
        } else if key != 0 && self.open && self.nk < self.keys.len() {
            self.keys[self.nk] = key;
            self.nk += 1;
        }
        let n = self.nout.min(to.len());
        to[..n].copy_from_slice(&self.out[..n]);
        self.nout = 0;
        if self.closing {
            (self.open, self.closing) = (false, false);
        }
        (self.open, n)
    }
}

// 오류 코드 (+3 읽기)
pub const E_OK: u8 = 0;
pub const E_BADCMD: u8 = 1;
pub const E_BADARG: u8 = 2;
pub const E_NOHANDLE: u8 = 3;
pub const E_NETDOWN: u8 = 4;
pub const E_TIMEOUT: u8 = 5;
pub const E_HOST: u8 = 6;
pub const E_NOSLOT: u8 = 7;
pub const E_INUSE: u8 = 8;
pub const E_NODATA: u8 = 9;

// NET_STATE 결과
pub const NET_DOWN: i32 = 0;
pub const NET_SETUP: i32 = 1;
pub const NET_UP: i32 = 2;

// DNS_RESULT 상태
pub const DNS_PENDING: u8 = 0;
pub const DNS_OK: u8 = 1;
pub const DNS_FAIL: u8 = 2;
pub const DNS_IDLE: u8 = 3;

// DNS_RESULT 여섯째 바이트 (TCP/IP UNAPI 의 DNS 오류 번호)
pub const DNSERR_UNKNOWN: u8 = 0;
pub const DNSERR_SERVFAIL: u8 = 2;
pub const DNSERR_NXDOMAIN: u8 = 3;
pub const DNSERR_NOREPLY: u8 = 16;
pub const DNSERR_TIMEOUT: u8 = 17;
pub const DNSERR_CANCELLED: u8 = 18;
pub const DNSERR_NETLOST: u8 = 19;

// TCP_STATE 연결 상태 (UEFI Tcp4 상태 번호와 같다)
pub const TCP_CLOSED: u8 = 0;
pub const TCP_SYN_SENT: u8 = 2;
pub const TCP_ESTABLISHED: u8 = 4;
pub const TCP_FIN_WAIT1: u8 = 5;
pub const TCP_CLOSE_WAIT: u8 = 9;

// TCP_STATE 닫힘 이유
pub const REASON_NONE: u8 = 0;
pub const REASON_REFUSED: u8 = 1;
pub const REASON_TIMEOUT: u8 = 2;
pub const REASON_UNREACH: u8 = 3;
pub const REASON_OTHER: u8 = 4;
pub const REASON_NETLOST: u8 = 5;

/// TCP_OPEN 플래그: 3단계에서는 지원하지 않음 (BADARG)
pub const OPEN_PASSIVE: u8 = 0x01;

/// 호스트가 가지거나 안 가질 수 있는 기능 (9.0.23 `NetHost` 의 함수 칸 — NULL 이면 "네트워크 없음")
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostFn {
    NetState,
    GetIpinfo,
    DnsStart,
    DnsResult,
    DnsCancel,
    TcpOpen,
    TcpClose,
    TcpState,
    TcpSend,
    TcpRecv,
    TcpFlush,
    TcpInfo,
    UdpOpen,
    UdpClose,
    UdpState,
    UdpSend,
    UdpRecv,
    EchoSend,
    EchoRecv,
}

/// 호스트(UEFI 쪽 TCP/IP) 연결부 (9.0.23 `NetHost`). 돌려주는 값 0 = 성공, 그 밖 = `E_*` 오류 코드(1~255, 그 밖의 수는 `E_HOST`).
/// [`NetHost::has`] 가 `false` 인 기능은 부르지 않고 "네트워크 없음"(`E_NETDOWN`)으로 본다. 기본 구현은 모두 `E_NETDOWN` 이다.
pub trait NetHost {
    /// 이 기능이 있나 (기본: 있음)
    fn has(&self, _f: HostFn) -> bool {
        true
    }
    /// `NET_*` 중 하나
    fn net_state(&mut self) -> i32 {
        NET_DOWN
    }
    /// 로컬 IP, 서브넷, 게이트웨이, DNS1, DNS2 (각 4바이트)
    fn get_ipinfo(&mut self, _out: &mut [u8; 20]) -> i32 {
        i32::from(E_NETDOWN)
    }
    fn dns_start(&mut self, _name: &[u8]) -> i32 {
        i32::from(E_NETDOWN)
    }
    /// `status` = `DNS_*`, `ip`, `err` = DNS 오류 번호(실패 때만 뜻이 있음)
    fn dns_result(&mut self, _status: &mut u8, _ip: &mut [u8; 4], _err: &mut u8) -> i32 {
        i32::from(E_NETDOWN)
    }
    fn dns_cancel(&mut self) -> i32 {
        i32::from(E_NETDOWN)
    }
    fn tcp_open(&mut self, _lport: u16, _rip: &[u8; 4], _rport: u16, _flags: u8, _handle: &mut u8) -> i32 {
        i32::from(E_NETDOWN)
    }
    fn tcp_close(&mut self, _handle: u8, _abort: bool) -> i32 {
        i32::from(E_NETDOWN)
    }
    fn tcp_state(&mut self, _handle: u8, _state: &mut u8, _rx_avail: &mut u16, _tx_free: &mut u16, _reason: &mut u8) -> i32 {
        i32::from(E_NETDOWN)
    }
    /// `accepted` 는 받아들인 바이트 수 (`data.len()` 을 넘으면 카드가 `E_HOST` 로 본다)
    fn tcp_send(&mut self, _handle: u8, _data: &[u8], _push: bool, _accepted: &mut i32) -> i32 {
        i32::from(E_NETDOWN)
    }
    /// `dst.len()` = 최대 길이. `got` 가 그것을 넘으면 카드가 `E_HOST` 로 본다
    fn tcp_recv(&mut self, _handle: u8, _dst: &mut [u8], _got: &mut i32) -> i32 {
        i32::from(E_NETDOWN)
    }
    fn tcp_flush(&mut self, _handle: u8) -> i32 {
        i32::from(E_NETDOWN)
    }
    /// 상대 IP(4), 상대 포트(2, LE), 내 포트(2, LE)
    fn tcp_info(&mut self, _handle: u8, _out: &mut [u8; 8]) -> i32 {
        i32::from(E_NETDOWN)
    }
    fn udp_open(&mut self, _lport: u16, _handle: &mut u8) -> i32 {
        i32::from(E_NETDOWN)
    }
    fn udp_close(&mut self, _handle: u8) -> i32 {
        i32::from(E_NETDOWN)
    }
    fn udp_state(&mut self, _handle: u8, _count: &mut u8, _oldest: &mut u16, _lport: &mut u16) -> i32 {
        i32::from(E_NETDOWN)
    }
    fn udp_send(&mut self, _handle: u8, _rip: &[u8; 4], _rport: u16, _data: &[u8]) -> i32 {
        i32::from(E_NETDOWN)
    }
    /// 받은 자료가 없으면 `E_NODATA`. 자료가 `dst.len()` 보다 길면 앞부분만 주고 나머지는 버린다
    fn udp_recv(&mut self, _handle: u8, _dst: &mut [u8], _srcip: &mut [u8; 4], _srcport: &mut u16, _got: &mut i32) -> i32 {
        i32::from(E_NETDOWN)
    }
    /// ICMP 에코
    fn echo_send(&mut self, _rip: &[u8; 4], _ttl: u8, _id: u16, _seq: u16, _len: u16) -> i32 {
        i32::from(E_NETDOWN)
    }
    /// 응답이 없으면 `E_NODATA`
    fn echo_recv(&mut self, _out: &mut [u8; 11]) -> i32 {
        i32::from(E_NETDOWN)
    }
    /// 8.0.46 롬(INIT)이 부팅 중에 부르는 "계속 기다릴까?" (9.0.23 `netcard_bootwait_cb`). `start` = 이번 부팅의 첫 물음.
    /// 반환: 비트 0 = 더 기다림, 비트 1 = 무선 카트리지, 비트 2 = 덤. 기본: 0
    fn boot_wait(&mut self, _start: bool) -> i32 {
        0
    }
    /// 8.0.49 안내 화면에 찍을 글자를 `buf` 에 넣고 글자 수를 돌려줌 (9.0.23 `netcard_boottext_cb`, `buf.len()` = 41). 기본: 0
    fn boot_text(&mut self, _buf: &mut [u8]) -> i32 {
        0
    }
    /// 8.0.47 부팅 중 F2 — 호스트가 네트워크 설정 창을 연다 (9.0.23 `netcard_bootsetup_cb`). 기본: 아무것도 안 함
    fn boot_setup(&mut self) {}
}

impl core::fmt::Debug for dyn NetHost + '_ {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("dyn NetHost")
    }
}

/// 호스트가 없음 (9.0.23 `host` 가 모두 NULL): 모든 기능 없음, 링크 DOWN
#[derive(Debug, Clone, Copy, Default)]
pub struct NoHost;

impl NetHost for NoHost {
    fn has(&self, _f: HostFn) -> bool {
        false
    }
}

/// 네트워크 카트리지 장치 (9.0.23 `NetCard`, 호스트 칸은 뺌 — 호출마다 넘긴다)
#[derive(Clone, Debug)]
pub struct NetCard {
    /// 글자 화면 설정 우편함
    pub term: SetupTerm,
    /// 8 의 배수
    pub base: u8,
    pub enabled: bool,
    // 상태
    busy: bool,
    done: bool,
    err: bool,
    irq: bool,
    irq_enable: bool,
    /// DNS_SETIP 로 저장한 IP
    dns_ip_valid: bool,
    dns_ip: [u8; 4],
    errcode: u8,
    /// 이 사이클이 되면 BUSY 가 풀린다 (상태 파일 기록은 u64 와 같은 바이트)
    busy_until: Cycles,
    // 명령 틀
    cmd: u8,
    args: [u8; ARG_MAX],
    nargs: usize,
    res: [u8; RES_MAX],
    nres: usize,
    res_pos: usize,
    // 데이터 창 (+1)
    tx: [u8; DATA_MAX],
    tx_len: usize,
    rx: [u8; DATA_MAX],
    rx_len: usize,
    rx_pos: usize,
    /// 실행한 명령 수 (9.0.23 전역 `netcard_act` — 네트워크 아이콘이 '쓰는 중'을 알아봄). 저장 안 함
    pub act: u32,
}

impl Default for NetCard {
    fn default() -> Self {
        Self::new(DEFAULT_BASE)
    }
}

fn put16(p: &mut [u8], v: u32) {
    if let [a, b, ..] = p {
        *a = v as u8;
        *b = (v >> 8) as u8;
    }
}

impl NetCard {
    /// 전원 투입. 사용 안 함(`enabled = false`) 상태 (9.0.23 `netcard_init`)
    pub const fn new(base: u8) -> Self {
        Self {
            term: SetupTerm::new(),
            base: base & 0xF8,
            enabled: false,
            busy: false,
            done: false,
            err: false,
            irq: false,
            irq_enable: false,
            dns_ip_valid: false,
            dns_ip: [0; 4],
            errcode: E_OK,
            busy_until: Cycles::ZERO,
            cmd: 0,
            args: [0; ARG_MAX],
            nargs: 0,
            res: [0; RES_MAX],
            nres: 0,
            res_pos: 0,
            tx: [0; DATA_MAX],
            tx_len: 0,
            rx: [0; DATA_MAX],
            rx_len: 0,
            rx_pos: 0,
            act: 0,
        }
    }

    fn clear_cmd(&mut self) {
        self.cmd = 0;
        self.nargs = 0;
        self.nres = 0;
        self.res_pos = 0;
        self.tx_len = 0;
        self.rx_len = 0;
        self.rx_pos = 0;
    }

    /// MSX 리셋 (9.0.23 `netcard_reset`). `enabled`·`base` 는 그대로
    pub fn reset(&mut self) {
        self.term = SetupTerm::new();
        self.busy = false;
        self.done = false;
        self.err = false;
        self.irq = false;
        self.irq_enable = false;
        self.errcode = E_OK;
        self.busy_until = Cycles::ZERO;
        self.dns_ip_valid = false;
        self.clear_cmd();
    }

    /// 이 포트가 이 장치 것인가 (정렬 8포트 중 +0~+3)
    pub fn owns(&self, port: u16) -> bool {
        self.enabled && (port & 0xF8) as u8 == self.base && (port & 7) < 4
    }

    /// 1 이면 MSX 인터럽트 선을 올린다
    pub fn irq_line(&self) -> bool {
        self.enabled && self.irq && self.irq_enable
    }

    /// 호스트 쪽 비동기 이벤트용 (받은 자료·망 상태 변화)
    pub fn raise_irq(&mut self) {
        self.irq = true;
    }

    /// 프레임마다 한 번 이상 호출 (BUSY 해제용). `cycles` = CPU 사이클 카운터
    pub fn tick(&mut self, cycles: Cycles) {
        if self.busy && cycles >= self.busy_until {
            self.busy = false;
            if self.errcode != E_OK {
                self.err = true;
            } else {
                self.done = true;
            }
        }
    }

    fn fail(&mut self, code: u8) {
        self.errcode = code;
        self.nres = 0;
        self.res_pos = 0;
    }

    /// 호스트 호출의 반환값(0 = 성공)을 오류 코드로 옮긴다. 1 이상 255 이하가 아니면 호스트 오류로 본다.
    fn host_rc(&mut self, rc: i32) {
        if rc != 0 {
            self.fail(if rc > 0 && rc < 256 { rc as u8 } else { E_HOST });
        }
    }

    fn handle_ok(&mut self, h: u8) -> bool {
        if usize::from(h) >= MAX_CONN {
            self.fail(E_NOHANDLE);
            return false;
        }
        true
    }

    fn udp_handle_ok(&mut self, h: u8) -> bool {
        if usize::from(h) >= MAX_UDP {
            self.fail(E_NOHANDLE);
            return false;
        }
        true
    }

    /// 명령 실행: 결과를 바로 계산해 두고, BUSY 만 시간을 두고 푼다.
    fn run_cmd(&mut self, h: &mut dyn NetHost, cmd: u8) {
        self.act = self.act.wrapping_add(1);
        self.cmd = cmd;
        self.errcode = E_OK;
        self.nres = 0;
        self.res_pos = 0;
        let nargs = self.nargs;
        match cmd {
            CMD_RESET => {
                if nargs != 0 {
                    self.fail(E_BADARG);
                } else {
                    // 하드웨어 리셋과 달리 인터럽트 마스크 설정은 둔다
                    let en = self.irq_enable;
                    self.reset();
                    self.irq_enable = en;
                    self.cmd = cmd;
                }
            }
            CMD_NET_STATE => {
                if nargs != 0 {
                    self.fail(E_BADARG);
                } else {
                    self.res[0] = host_state(h) as u8;
                    self.nres = 1;
                }
            }
            CMD_GET_IPINFO => {
                if nargs != 0 {
                    self.fail(E_BADARG);
                } else if host_state(h) != NET_UP || !h.has(HostFn::GetIpinfo) {
                    self.fail(E_NETDOWN);
                } else if let Some(out) = self.res.first_chunk_mut::<20>() {
                    if h.get_ipinfo(out) != 0 {
                        self.fail(E_HOST);
                    } else {
                        self.nres = 20;
                    }
                } else {
                    self.fail(E_HOST);
                }
            }
            CMD_DNS_START => {
                let len = if nargs >= 1 { usize::from(self.args[0]) } else { 0 };
                if len < 1 || nargs != 1 + len {
                    self.fail(E_BADARG);
                } else {
                    self.dns_ip_valid = false;
                    if host_state(h) != NET_UP || !h.has(HostFn::DnsStart) {
                        self.fail(E_NETDOWN);
                    } else {
                        let rc = h.dns_start(&self.args[1..1 + len]);
                        self.host_rc(rc);
                    }
                }
            }
            CMD_DNS_RESULT => {
                let (mut st, mut ip, mut err) = (DNS_FAIL, [0u8; 4], 0u8);
                if nargs != 0 {
                    self.fail(E_BADARG);
                } else if self.dns_ip_valid {
                    // IP 직접 질의의 저장된 결과
                    self.res[0] = DNS_OK;
                    self.res[1..5].copy_from_slice(&self.dns_ip);
                    self.res[5] = 0;
                    self.nres = 6;
                } else if !h.has(HostFn::DnsResult) {
                    self.fail(E_NETDOWN);
                } else if h.dns_result(&mut st, &mut ip, &mut err) != 0 {
                    self.fail(E_HOST);
                } else {
                    self.res[0] = st;
                    self.res[1..5].copy_from_slice(&ip);
                    self.res[5] = if st == DNS_FAIL { err } else { 0 };
                    self.nres = 6;
                }
            }
            CMD_DNS_SETIP => {
                if nargs != 4 {
                    self.fail(E_BADARG);
                } else {
                    self.dns_ip.copy_from_slice(&self.args[..4]);
                    self.dns_ip_valid = true;
                }
            }
            CMD_DNS_CANCEL => {
                if nargs != 0 {
                    self.fail(E_BADARG);
                } else {
                    self.dns_ip_valid = false;
                    if !h.has(HostFn::DnsCancel) {
                        self.fail(E_NETDOWN);
                    } else {
                        let rc = h.dns_cancel();
                        self.host_rc(rc);
                    }
                }
            }
            CMD_TCP_OPEN => {
                let mut handle = 0u8;
                if nargs != 9 {
                    self.fail(E_BADARG);
                    return;
                }
                let lport = u16::from(self.args[0]) | (u16::from(self.args[1]) << 8);
                let rport = u16::from(self.args[6]) | (u16::from(self.args[7]) << 8);
                let flags = self.args[8];
                if rport == 0 || flags & OPEN_PASSIVE != 0 {
                    self.fail(E_BADARG);
                } else if host_state(h) != NET_UP || !h.has(HostFn::TcpOpen) {
                    self.fail(E_NETDOWN);
                } else {
                    let rip = [self.args[2], self.args[3], self.args[4], self.args[5]];
                    let rc = h.tcp_open(lport, &rip, rport, flags, &mut handle);
                    if rc != 0 {
                        self.host_rc(rc);
                    } else {
                        self.res[0] = handle;
                        self.nres = 1;
                    }
                }
            }
            CMD_TCP_CLOSE | CMD_TCP_ABORT => {
                if nargs != 1 {
                    self.fail(E_BADARG);
                } else if self.handle_ok(self.args[0]) {
                    if !h.has(HostFn::TcpClose) {
                        self.fail(E_NETDOWN);
                    } else {
                        let rc = h.tcp_close(self.args[0], cmd == CMD_TCP_ABORT);
                        self.host_rc(rc);
                    }
                }
            }
            CMD_TCP_STATE => {
                let (mut state, mut reason, mut rxa, mut txf) = (0u8, 0u8, 0u16, 0u16);
                if nargs != 1 {
                    self.fail(E_BADARG);
                } else if self.handle_ok(self.args[0]) {
                    if !h.has(HostFn::TcpState) {
                        self.fail(E_NETDOWN);
                    } else {
                        let rc = h.tcp_state(self.args[0], &mut state, &mut rxa, &mut txf, &mut reason);
                        if rc != 0 {
                            self.host_rc(rc);
                        } else {
                            self.res[0] = state;
                            put16(&mut self.res[1..], u32::from(rxa));
                            put16(&mut self.res[3..], u32::from(txf));
                            self.res[5] = reason;
                            self.nres = 6;
                        }
                    }
                }
            }
            CMD_TCP_SEND => {
                let mut accepted = 0i32;
                if nargs != 4 {
                    self.fail(E_BADARG);
                } else if self.handle_ok(self.args[0]) {
                    let len = usize::from(self.args[1]) | (usize::from(self.args[2]) << 8);
                    // 보낼 자료는 미리 데이터 포트(+1)로 써 둔 것의 앞쪽 len 바이트이다
                    if len < 1 || len > self.tx_len {
                        self.fail(E_BADARG);
                    } else if !h.has(HostFn::TcpSend) {
                        self.fail(E_NETDOWN);
                    } else {
                        let rc = h.tcp_send(self.args[0], &self.tx[..len], self.args[3] & 1 != 0, &mut accepted);
                        if rc != 0 {
                            self.host_rc(rc);
                        } else if accepted < 0 || accepted as usize > len {
                            self.fail(E_HOST);
                        } else {
                            put16(&mut self.res, accepted as u32);
                            self.nres = 2;
                        }
                    }
                }
            }
            CMD_TCP_RECV => {
                let mut got = 0i32;
                if nargs != 3 {
                    self.fail(E_BADARG);
                } else if self.handle_ok(self.args[0]) {
                    let maxlen = usize::from(self.args[1]) | (usize::from(self.args[2]) << 8);
                    if !(1..=DATA_MAX).contains(&maxlen) {
                        self.fail(E_BADARG);
                    } else if !h.has(HostFn::TcpRecv) {
                        self.fail(E_NETDOWN);
                    } else {
                        self.rx_len = 0;
                        self.rx_pos = 0;
                        let rc = h.tcp_recv(self.args[0], &mut self.rx[..maxlen], &mut got);
                        if rc != 0 {
                            self.host_rc(rc);
                        } else if got < 0 || got as usize > maxlen {
                            self.fail(E_HOST);
                        } else {
                            self.rx_len = got as usize;
                            put16(&mut self.res, got as u32);
                            self.nres = 2;
                        }
                    }
                }
            }
            CMD_TCP_FLUSH => {
                if nargs != 1 {
                    self.fail(E_BADARG);
                } else if self.handle_ok(self.args[0]) {
                    if !h.has(HostFn::TcpFlush) {
                        self.fail(E_NETDOWN);
                    } else {
                        let rc = h.tcp_flush(self.args[0]);
                        self.host_rc(rc);
                    }
                }
            }
            CMD_TCP_INFO => {
                if nargs != 1 {
                    self.fail(E_BADARG);
                } else if self.handle_ok(self.args[0]) {
                    if !h.has(HostFn::TcpInfo) {
                        self.fail(E_NETDOWN);
                    } else if let Some(out) = self.res.first_chunk_mut::<8>() {
                        if h.tcp_info(self.args[0], out) != 0 {
                            self.fail(E_NOHANDLE);
                        } else {
                            self.nres = 8;
                        }
                    } else {
                        self.fail(E_HOST);
                    }
                }
            }
            CMD_UDP_OPEN => {
                let mut handle = 0u8;
                if nargs != 2 {
                    self.fail(E_BADARG);
                } else if host_state(h) != NET_UP || !h.has(HostFn::UdpOpen) {
                    self.fail(E_NETDOWN);
                } else {
                    let rc = h.udp_open(u16::from(self.args[0]) | (u16::from(self.args[1]) << 8), &mut handle);
                    if rc != 0 {
                        self.host_rc(rc);
                    } else {
                        self.res[0] = handle;
                        self.nres = 1;
                    }
                }
            }
            CMD_UDP_CLOSE => {
                if nargs != 1 {
                    self.fail(E_BADARG);
                } else if self.udp_handle_ok(self.args[0]) {
                    if !h.has(HostFn::UdpClose) {
                        self.fail(E_NETDOWN);
                    } else {
                        let rc = h.udp_close(self.args[0]);
                        self.host_rc(rc);
                    }
                }
            }
            CMD_UDP_STATE => {
                let (mut count, mut oldest, mut lport) = (0u8, 0u16, 0u16);
                if nargs != 1 {
                    self.fail(E_BADARG);
                } else if self.udp_handle_ok(self.args[0]) {
                    if !h.has(HostFn::UdpState) {
                        self.fail(E_NETDOWN);
                    } else {
                        let rc = h.udp_state(self.args[0], &mut count, &mut oldest, &mut lport);
                        if rc != 0 {
                            self.host_rc(rc);
                        } else {
                            self.res[0] = count;
                            put16(&mut self.res[1..], u32::from(oldest));
                            put16(&mut self.res[3..], u32::from(lport));
                            self.nres = 5;
                        }
                    }
                }
            }
            CMD_UDP_SEND => {
                if nargs != 9 {
                    self.fail(E_BADARG);
                } else if self.udp_handle_ok(self.args[0]) {
                    let rport = u16::from(self.args[5]) | (u16::from(self.args[6]) << 8);
                    let len = usize::from(self.args[7]) | (usize::from(self.args[8]) << 8);
                    // 자료는 미리 데이터 포트(+1)로 써 둔 것의 앞쪽 len 바이트. 길이 0인 데이터그램도 허용
                    if rport == 0 || len > UDP_MAX || len > self.tx_len {
                        self.fail(E_BADARG);
                    } else if host_state(h) != NET_UP || !h.has(HostFn::UdpSend) {
                        self.fail(E_NETDOWN);
                    } else {
                        let rip = [self.args[1], self.args[2], self.args[3], self.args[4]];
                        let rc = h.udp_send(self.args[0], &rip, rport, &self.tx[..len]);
                        self.host_rc(rc);
                    }
                }
            }
            CMD_UDP_RECV => {
                let (mut got, mut sip, mut sport) = (0i32, [0u8; 4], 0u16);
                if nargs != 3 {
                    self.fail(E_BADARG);
                } else if self.udp_handle_ok(self.args[0]) {
                    let maxlen = usize::from(self.args[1]) | (usize::from(self.args[2]) << 8);
                    if maxlen > DATA_MAX {
                        self.fail(E_BADARG);
                    } else if !h.has(HostFn::UdpRecv) {
                        self.fail(E_NETDOWN);
                    } else {
                        self.rx_len = 0;
                        self.rx_pos = 0;
                        let rc = h.udp_recv(self.args[0], &mut self.rx[..maxlen], &mut sip, &mut sport, &mut got);
                        if rc != 0 {
                            self.host_rc(rc);
                        } else if got < 0 || got as usize > maxlen {
                            self.fail(E_HOST);
                        } else {
                            self.rx_len = got as usize;
                            self.res[..4].copy_from_slice(&sip);
                            put16(&mut self.res[4..], u32::from(sport));
                            put16(&mut self.res[6..], got as u32);
                            self.nres = 8;
                        }
                    }
                }
            }
            CMD_ECHO_SEND => {
                if nargs != 11 {
                    self.fail(E_BADARG);
                } else {
                    let id = u16::from(self.args[5]) | (u16::from(self.args[6]) << 8);
                    let seq = u16::from(self.args[7]) | (u16::from(self.args[8]) << 8);
                    let len = u16::from(self.args[9]) | (u16::from(self.args[10]) << 8);
                    if len > 1400 {
                        self.fail(E_BADARG);
                    } else if host_state(h) != NET_UP || !h.has(HostFn::EchoSend) {
                        self.fail(E_NETDOWN);
                    } else {
                        let rip = [self.args[0], self.args[1], self.args[2], self.args[3]];
                        let rc = h.echo_send(&rip, self.args[4], id, seq, len);
                        self.host_rc(rc);
                    }
                }
            }
            CMD_BOOT_WAIT => {
                if nargs != 1 {
                    self.fail(E_BADARG);
                } else {
                    let r = h.boot_wait(self.args[0] != 0);
                    self.res[0] = (r & 1) as u8;
                    self.res[1] = ((r >> 1) & 1) as u8;
                    self.res[2] = ((r >> 2) & 1) as u8;
                    self.nres = 3;
                }
            }
            CMD_BOOT_TEXT => {
                if nargs != 0 {
                    self.fail(E_BADARG);
                } else {
                    let mut tb = [0u8; 44];
                    let mut n = h.boot_text(&mut tb[..41]);
                    n = n.clamp(0, 40);
                    let n = n as usize;
                    self.res[0] = n as u8;
                    self.res[1..1 + n].copy_from_slice(&tb[..n]);
                    self.nres = 1 + n;
                }
            }
            CMD_SETUP_TERM => {
                if nargs != 1 {
                    self.fail(E_BADARG);
                } else {
                    let (go, n) = self.term.exchange(self.args[0], &mut self.rx);
                    self.rx_len = n;
                    self.rx_pos = 0;
                    self.res[0] = u8::from(go);
                    put16(&mut self.res[1..], n as u32);
                    self.nres = 3;
                }
            }
            CMD_BOOT_SETUP => {
                if nargs != 0 {
                    self.fail(E_BADARG);
                } else {
                    h.boot_setup();
                }
            }
            CMD_ECHO_RECV => {
                if nargs != 0 {
                    self.fail(E_BADARG);
                } else if !h.has(HostFn::EchoRecv) {
                    self.fail(E_NETDOWN);
                } else if let Some(out) = self.res.first_chunk_mut::<11>() {
                    let rc = h.echo_recv(out);
                    if rc != 0 {
                        self.host_rc(rc);
                    } else {
                        self.nres = 11;
                    }
                } else {
                    self.fail(E_HOST);
                }
            }
            _ => self.fail(E_BADCMD),
        }
        // 데이터 창으로 쓴 자료는 SEND 한 번에만 쓰인다. 성공이든 실패든, 남은 자료는 MSX 가 다시 쓴다
        if cmd != CMD_RESET {
            self.tx_len = 0;
        }
    }

    /// 포트 읽기 (9.0.23 `netcard_io_read`). `cycles` = CPU 사이클 카운터
    pub fn io_read(&mut self, h: &mut dyn NetHost, port: Port, cycles: Cycles) -> u8 {
        self.tick(cycles);
        match port.low() & 3 {
            0 => {
                let mut s = 0u8;
                if self.busy {
                    s |= ST_BUSY;
                }
                if self.done {
                    s |= ST_DONE;
                }
                if self.irq {
                    s |= ST_IRQ;
                }
                if host_state(h) == NET_UP {
                    s |= ST_NETUP;
                }
                if self.err {
                    s |= ST_ERR;
                }
                s
            }
            1 => {
                if self.rx_pos < self.rx_len {
                    let v = self.rx[self.rx_pos];
                    self.rx_pos += 1;
                    v
                } else {
                    0xFF
                }
            }
            2 => {
                if self.res_pos < self.nres {
                    let v = self.res[self.res_pos];
                    self.res_pos += 1;
                    v
                } else {
                    0xFF
                }
            }
            _ => self.errcode,
        }
    }

    /// 포트 쓰기 (9.0.23 `netcard_io_write`). 쓴 뒤 호출 쪽이 IRQ 선을 맞춘다 (`irq_line`)
    pub fn io_write(&mut self, h: &mut dyn NetHost, port: Port, v: u8, cycles: Cycles) {
        self.tick(cycles);
        match port.low() & 3 {
            0 => {
                if self.busy {
                    return; // BUSY 동안 명령 쓰기는 무시
                }
                self.done = false;
                self.err = false;
                self.run_cmd(h, v);
                self.busy = true;
                self.busy_until = cycles.wrapping_add(BUSY_CYCLES);
                self.nargs = 0; // 다음 명령의 인자를 새로 받는다 (결과는 남긴다)
            }
            1 => {
                if !self.busy && self.tx_len < DATA_MAX {
                    self.tx[self.tx_len] = v;
                    self.tx_len += 1;
                }
            }
            2 => {
                if !self.busy && self.nargs < ARG_MAX {
                    self.args[self.nargs] = v;
                    self.nargs += 1;
                }
            }
            _ => {
                self.irq_enable = v & INT_ENABLE != 0;
                if v & INT_ACK != 0 {
                    self.irq = false;
                }
            }
        }
    }
}

fn host_state(h: &mut dyn NetHost) -> i32 {
    if h.has(HostFn::NetState) { h.net_state() } else { NET_DOWN }
}

/// 상태 저장 (9.0.23 `NET ` 덩이 = 구조체 통째. 호스트 칸은 뺌). 불러온 뒤 기계가 [`NetCard::reset`] 한다 (9.0.23 `msx_state_load` 끝)
impl Field for NetCard {
    fn st(&mut self, v: &mut dyn Visit, name: &str) {
        v.enter(name);
        msx_state::st_fields!(v, self; base, enabled, busy, done, err, irq, irq_enable, dns_ip_valid, dns_ip, errcode, busy_until, cmd, args, nargs, res, nres, res_pos, tx, tx_len, rx, rx_len, rx_pos);
        v.leave();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 시험이 자주 쓰는 카드 포트 (기본 자리 28h~2Bh)
    const P28: Port = Port::new(0x28);
    const P29: Port = Port::new(0x29);
    const P2A: Port = Port::new(0x2A);
    const P2B: Port = Port::new(0x2B);

    struct Rng(u32);
    impl Rng {
        fn next(&mut self) -> u32 {
            self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
            self.0 >> 8
        }
    }

    fn fnv(h: u32, b: u8) -> u32 {
        (h ^ u32::from(b)).wrapping_mul(16777619)
    }
    fn fnv32(mut h: u32, v: u32) -> u32 {
        h = fnv(h, v as u8);
        h = fnv(h, (v >> 8) as u8);
        h = fnv(h, (v >> 16) as u8);
        fnv(h, (v >> 24) as u8)
    }

    // ---------------- 가짜 호스트 (tools/netcard_ref/netcard_ref.c 의 f_* 를 그대로 옮긴 것) ----------------

    #[derive(Default)]
    struct Fk {
        /// NULL 칸 마스크 (비트 n = `HostFn` n 번째가 없음)
        null: u32,
        link: i32,
        hh: u32,
        ns_calls: u32,
        dnsr_calls: u32,
        dnc_calls: u32,
        dns_st: u8,
        dns_mode: i32,
        dns_polls: i32,
        dns_ip: [u8; 4],
        dns_err: u8,
        ts: [u8; 4],
        treason: [u8; 4],
        tpoll: [u32; 4],
        trx: [u32; 4],
        ttx: [u32; 4],
        trxpos: [u32; 4],
        uused: [bool; 4],
        uport: [u16; 4],
        ucnt: [usize; 4],
        uq: [[u16; 4]; 4],
        uopens: u32,
        eq: [[u8; 11]; 4],
        ecnt: usize,
        badhost: bool,
        bw_calls: u32,
        bt_calls: u32,
        bs_calls: u32,
        /// 부팅 콜백이 있는 장면인가 (없으면 9.0.23 의 NULL 콜백 = 0·글자 없음·아무것도 안 함)
        cbon: bool,
    }

    impl Fk {
        fn h8(&mut self, b: u8) {
            self.hh = fnv(self.hh, b);
        }
        fn h32(&mut self, v: u32) {
            self.hh = fnv32(self.hh, v);
        }
        fn new() -> Self {
            Self { dns_st: DNS_IDLE, hh: 2166136261, ..Self::default() }
        }
    }

    fn hidx(f: HostFn) -> u32 {
        f as u32
    }

    impl NetHost for Fk {
        fn has(&self, f: HostFn) -> bool {
            self.null >> hidx(f) & 1 == 0
        }
        fn net_state(&mut self) -> i32 {
            self.ns_calls += 1;
            self.link
        }
        fn get_ipinfo(&mut self, out: &mut [u8; 20]) -> i32 {
            if self.ns_calls.is_multiple_of(7) {
                return 5;
            }
            for (i, o) in out.iter_mut().enumerate() {
                *o = (10 + i * 5) as u8;
            }
            0
        }
        fn dns_start(&mut self, name: &[u8]) -> i32 {
            let len = name.len();
            let mut s = 0u32;
            self.h32(len as u32);
            for &b in name {
                self.h8(b);
                s = s.wrapping_add(u32::from(b));
            }
            if len > 200 {
                return 2;
            }
            if self.dns_st == DNS_PENDING {
                return 7;
            }
            self.dns_mode = (s % 4) as i32;
            self.dns_polls = (s % 3) as i32;
            self.dns_ip = [s as u8, len as u8, (s >> 3) as u8, 1];
            self.dns_err = if self.dns_mode == 2 {
                DNSERR_NXDOMAIN
            } else if self.dns_mode == 3 {
                DNSERR_NOREPLY
            } else {
                0
            };
            self.dns_st = DNS_PENDING;
            0
        }
        fn dns_result(&mut self, status: &mut u8, ip: &mut [u8; 4], err: &mut u8) -> i32 {
            self.dnsr_calls += 1;
            if self.dnsr_calls % 13 == 5 {
                return 9;
            }
            if self.dns_st == DNS_PENDING && self.dns_mode != 3 {
                if self.dns_polls > 0 {
                    self.dns_polls -= 1;
                } else {
                    self.dns_st = if self.dns_mode == 2 { DNS_FAIL } else { DNS_OK };
                }
            }
            *status = self.dns_st;
            *ip = self.dns_ip;
            *err = self.dns_err;
            0
        }
        fn dns_cancel(&mut self) -> i32 {
            self.dnc_calls += 1;
            if self.dnc_calls % 11 == 4 {
                return 8;
            }
            self.dns_st = DNS_IDLE;
            0
        }
        fn tcp_open(&mut self, lport: u16, rip: &[u8; 4], rport: u16, flags: u8, handle: &mut u8) -> i32 {
            self.h32(u32::from(lport));
            self.h32(u32::from(rport));
            self.h8(flags);
            for &b in rip {
                self.h8(b);
            }
            if rport == 9999 {
                return 8;
            }
            if rport == 9998 {
                return 300;
            }
            if rport == 9997 {
                return -5;
            }
            let Some(i) = self.ts.iter().position(|&s| s == TCP_CLOSED) else { return 7 };
            self.ts[i] = TCP_SYN_SENT;
            self.treason[i] = 0;
            self.tpoll[i] = 0;
            self.trx[i] = 0;
            self.ttx[i] = 1000;
            self.trxpos[i] = 0;
            if rport == 80 {
                self.ts[i] = TCP_ESTABLISHED;
                self.trx[i] = 40;
            }
            *handle = i as u8;
            if rport == 9996 {
                *handle = 5;
            }
            0
        }
        fn tcp_close(&mut self, h: u8, abort: bool) -> i32 {
            self.h32(u32::from(h));
            self.h8(u8::from(abort));
            let h = usize::from(h);
            if h >= 4 || self.ts[h] == TCP_CLOSED {
                return 3;
            }
            self.ts[h] = if abort { TCP_CLOSED } else { TCP_FIN_WAIT1 };
            self.tpoll[h] = 0;
            0
        }
        fn tcp_state(&mut self, h: u8, state: &mut u8, rx_avail: &mut u16, tx_free: &mut u16, reason: &mut u8) -> i32 {
            self.h32(u32::from(h));
            let h = usize::from(h);
            if h >= 4 {
                return 3;
            }
            self.tpoll[h] += 1;
            if self.ts[h] == TCP_SYN_SENT && self.tpoll[h] >= 2 {
                self.ts[h] = TCP_ESTABLISHED;
                self.trx[h] += 40;
            }
            if self.ts[h] == TCP_FIN_WAIT1 && self.tpoll[h] >= 3 {
                self.ts[h] = TCP_CLOSED;
            }
            if self.ts[h] == TCP_ESTABLISHED || self.ts[h] == TCP_CLOSE_WAIT {
                self.ttx[h] += 300;
                if self.ttx[h] > 1000 {
                    self.ttx[h] = 1000;
                }
            }
            *state = self.ts[h];
            *rx_avail = self.trx[h].min(65535) as u16;
            *tx_free = self.ttx[h] as u16;
            *reason = self.treason[h];
            0
        }
        fn tcp_send(&mut self, h: u8, data: &[u8], push: bool, accepted: &mut i32) -> i32 {
            let len = data.len();
            self.h32(u32::from(h));
            self.h32(len as u32);
            self.h8(u8::from(push));
            for &b in data {
                self.h8(b);
            }
            let h = usize::from(h);
            if h >= 4 {
                return 3;
            }
            if self.ts[h] != TCP_ESTABLISHED && self.ts[h] != TCP_CLOSE_WAIT {
                return 7;
            }
            if len > 1 && self.badhost {
                *accepted = len as i32 + 1;
                return 0;
            }
            let n = (len as u32).min(self.ttx[h]);
            self.ttx[h] -= n;
            *accepted = n as i32;
            0
        }
        fn tcp_recv(&mut self, h: u8, dst: &mut [u8], got: &mut i32) -> i32 {
            let maxlen = dst.len();
            self.h32(u32::from(h));
            self.h32(maxlen as u32);
            let h = usize::from(h);
            if h >= 4 || self.ts[h] == TCP_CLOSED {
                return 3;
            }
            let n = (maxlen as u32).min(self.trx[h]);
            for i in 0..n {
                dst[i as usize] = (h as u32 * 37).wrapping_add(self.trxpos[h].wrapping_add(i).wrapping_mul(7)) as u8;
            }
            self.trxpos[h] += n;
            self.trx[h] -= n;
            *got = n as i32;
            if self.badhost && maxlen > 1 {
                *got = maxlen as i32 + 1;
            }
            0
        }
        fn tcp_flush(&mut self, h: u8) -> i32 {
            self.h32(u32::from(h));
            let h = usize::from(h);
            if h >= 4 {
                return 3;
            }
            if self.ts[h] == TCP_ESTABLISHED { 0 } else { 6 }
        }
        fn tcp_info(&mut self, h: u8, out: &mut [u8; 8]) -> i32 {
            self.h32(u32::from(h));
            let h = usize::from(h);
            if h >= 4 || self.ts[h] == TCP_CLOSED {
                return 1;
            }
            for (i, o) in out.iter_mut().enumerate() {
                *o = (h * 16 + i * 3 + usize::from(self.ts[h])) as u8;
            }
            0
        }
        fn udp_open(&mut self, lport: u16, handle: &mut u8) -> i32 {
            self.h32(u32::from(lport));
            if lport == 777 {
                return 300;
            }
            let mut port = lport;
            if port == 0 {
                port = 40000u32.wrapping_add(self.uopens) as u16;
                self.uopens += 1;
            }
            if (0..4).any(|i| self.uused[i] && self.uport[i] == port) {
                return 8;
            }
            let Some(i) = self.uused.iter().position(|&u| !u) else { return 7 };
            self.uused[i] = true;
            self.uport[i] = port;
            self.ucnt[i] = 0;
            *handle = i as u8;
            0
        }
        fn udp_close(&mut self, h: u8) -> i32 {
            self.h32(u32::from(h));
            let h = usize::from(h);
            if h >= 4 || !self.uused[h] {
                return 3;
            }
            self.uused[h] = false;
            0
        }
        fn udp_state(&mut self, h: u8, count: &mut u8, oldest: &mut u16, lport: &mut u16) -> i32 {
            self.h32(u32::from(h));
            let h = usize::from(h);
            if h >= 4 || !self.uused[h] {
                return 3;
            }
            *count = self.ucnt[h] as u8;
            *oldest = if self.ucnt[h] != 0 { self.uq[h][0] } else { 0 };
            *lport = self.uport[h];
            0
        }
        fn udp_send(&mut self, h: u8, rip: &[u8; 4], rport: u16, data: &[u8]) -> i32 {
            self.h32(u32::from(h));
            self.h32(u32::from(rport));
            self.h32(data.len() as u32);
            for &b in rip {
                self.h8(b);
            }
            for &b in data {
                self.h8(b);
            }
            let hh = usize::from(h);
            if hh >= 4 || !self.uused[hh] {
                return 3;
            }
            if data.len() == 1000 {
                return 7;
            }
            0
        }
        fn udp_recv(&mut self, h: u8, dst: &mut [u8], srcip: &mut [u8; 4], srcport: &mut u16, got: &mut i32) -> i32 {
            let maxlen = dst.len();
            self.h32(u32::from(h));
            self.h32(maxlen as u32);
            let h = usize::from(h);
            if h >= 4 || !self.uused[h] {
                return 3;
            }
            if self.ucnt[h] == 0 {
                return i32::from(E_NODATA);
            }
            let size = usize::from(self.uq[h][0]);
            let n = size.min(maxlen);
            for (i, d) in dst.iter_mut().enumerate().take(n) {
                *d = (h * 5 + i * 3 + size) as u8;
            }
            *srcip = [192, 168, h as u8, self.ucnt[h] as u8];
            *srcport = (5000 + size) as u16;
            *got = n as i32;
            if self.badhost && maxlen >= 1 {
                *got = maxlen as i32 + 1;
            }
            for i in 0..self.ucnt[h] - 1 {
                self.uq[h][i] = self.uq[h][i + 1];
            }
            self.ucnt[h] -= 1;
            0
        }
        fn echo_send(&mut self, rip: &[u8; 4], ttl: u8, id: u16, seq: u16, len: u16) -> i32 {
            for &b in rip {
                self.h8(b);
            }
            self.h8(ttl);
            self.h32(u32::from(id));
            self.h32(u32::from(seq));
            self.h32(u32::from(len));
            if ttl == 0 {
                return 2;
            }
            if self.ecnt < 4 {
                let e = &mut self.eq[self.ecnt];
                self.ecnt += 1;
                e[..4].copy_from_slice(rip);
                e[4] = ttl - 1;
                e[5] = id as u8;
                e[6] = (id >> 8) as u8;
                e[7] = seq as u8;
                e[8] = (seq >> 8) as u8;
                e[9] = len as u8;
                e[10] = (len >> 8) as u8;
            }
            0
        }
        fn echo_recv(&mut self, out: &mut [u8; 11]) -> i32 {
            if self.ecnt == 0 {
                return i32::from(E_NODATA);
            }
            *out = self.eq[0];
            for i in 0..self.ecnt - 1 {
                self.eq[i] = self.eq[i + 1];
            }
            self.ecnt -= 1;
            0
        }
        fn boot_wait(&mut self, start: bool) -> i32 {
            if !self.cbon {
                return 0;
            }
            let r = (self.bw_calls.wrapping_mul(5).wrapping_add(u32::from(start)) & 7) as i32;
            self.bw_calls += 1;
            self.h32(u32::from(start));
            r
        }
        fn boot_text(&mut self, buf: &mut [u8]) -> i32 {
            if !self.cbon {
                return 0;
            }
            self.bt_calls += 1;
            let k = self.bt_calls % 5;
            if k == 0 {
                return -3;
            }
            let n = if k == 1 { 60 } else { (k * 9) as usize };
            for (i, b) in buf.iter_mut().enumerate().take(n) {
                *b = b'A' + (i % 26) as u8;
            }
            n as i32
        }
        fn boot_setup(&mut self) {
            if !self.cbon {
                return;
            }
            self.bs_calls += 1;
            let v = self.bs_calls;
            self.h32(v);
        }
    }

    // ---------------- 장면 구동 (netcard_ref.c 의 구동을 그대로 옮긴 것 — 난수 부르는 순서도 같다) ----------------

    #[derive(Clone, Copy)]
    struct Ev {
        t: u64,
        kind: u32,
        p: u32,
    }

    struct Ini {
        n: NetCard,
        f: Fk,
        nohost: bool,
        rn: Rng,
        cyc: u64,
        base: u8,
        h: u32,
        h2: u32,
        h3: u32,
        a: Vec<u8>,
        t: Vec<u8>,
        ev: Vec<Ev>,
        evi: usize,
    }

    impl Ini {
        fn pt(&mut self, k: u16) -> u16 {
            let r = self.rn.next() % 5;
            let mut p = u16::from(self.base) + k;
            if r == 0 {
                p += 0x100;
            }
            p
        }
        fn rd(&mut self, k: u16) -> u8 {
            let p = self.pt(k);
            if !self.n.owns(p) {
                self.h = fnv(self.h, 0xEE);
                return 0xFF;
            }
            let mut nh = NoHost;
            let host: &mut dyn NetHost = if self.nohost { &mut nh } else { &mut self.f };
            let v = self.n.io_read(host, Port::new(p), Cycles::new(self.cyc));
            self.h = fnv(self.h, v);
            v
        }
        fn wr(&mut self, k: u16, v: u8) {
            let p = self.pt(k);
            if !self.n.owns(p) {
                self.h = fnv(self.h, 0xEF);
                return;
            }
            let mut nh = NoHost;
            let host: &mut dyn NetHost = if self.nohost { &mut nh } else { &mut self.f };
            self.n.io_write(host, Port::new(p), v, Cycles::new(self.cyc));
        }

        fn hstate(&mut self) {
            let n = &self.n;
            let bits = u32::from(n.busy) | u32::from(n.done) << 1 | u32::from(n.err) << 2 | u32::from(n.irq) << 3 | u32::from(n.irq_enable) << 4 | u32::from(n.dns_ip_valid) << 5 | u32::from(n.enabled) << 6;
            let mut h2 = fnv32(self.h2, bits);
            for &b in &n.dns_ip {
                h2 = fnv(h2, b);
            }
            h2 = fnv(h2, n.errcode);
            h2 = fnv32(h2, n.busy_until.get() as u32);
            h2 = fnv32(h2, (n.busy_until.get() >> 32) as u32);
            h2 = fnv(h2, n.cmd);
            h2 = fnv32(h2, n.nargs as u32);
            h2 = fnv32(h2, n.nres as u32);
            h2 = fnv32(h2, n.res_pos as u32);
            h2 = fnv32(h2, n.tx_len as u32);
            h2 = fnv32(h2, n.rx_len as u32);
            h2 = fnv32(h2, n.rx_pos as u32);
            h2 = fnv32(h2, n.act);
            for &b in &n.args[..n.nargs] {
                h2 = fnv(h2, b);
            }
            for &b in &n.res {
                h2 = fnv(h2, b);
            }
            for &b in &n.tx[..n.tx_len] {
                h2 = fnv(h2, b);
            }
            for &b in &n.rx[..n.rx_len] {
                h2 = fnv(h2, b);
            }
            h2 = fnv(h2, u8::from(n.irq_line()));
            self.h2 = h2;
        }

        fn hfake(&mut self) {
            let f = &self.f;
            let mut h = self.h3;
            h = fnv32(h, f.link as u32);
            h = fnv32(h, f.ns_calls);
            h = fnv32(h, f.dnsr_calls);
            h = fnv32(h, f.dnc_calls);
            h = fnv32(h, u32::from(f.dns_st));
            h = fnv32(h, f.dns_mode as u32);
            h = fnv32(h, f.dns_polls as u32);
            for &b in &f.dns_ip {
                h = fnv(h, b);
            }
            h = fnv(h, f.dns_err);
            for i in 0..4 {
                h = fnv(h, f.ts[i]);
                h = fnv(h, f.treason[i]);
                h = fnv32(h, f.tpoll[i]);
                h = fnv32(h, f.trx[i]);
                h = fnv32(h, f.ttx[i]);
                h = fnv32(h, f.trxpos[i]);
                h = fnv32(h, u32::from(f.uused[i]));
                h = fnv32(h, u32::from(f.uport[i]));
                h = fnv32(h, f.ucnt[i] as u32);
                for &q in &f.uq[i] {
                    h = fnv32(h, u32::from(q));
                }
            }
            h = fnv32(h, f.uopens);
            h = fnv32(h, f.ecnt as u32);
            h = fnv32(h, u32::from(f.badhost));
            for row in &f.eq {
                for &b in row {
                    h = fnv(h, b);
                }
            }
            h = fnv32(h, f.bw_calls);
            h = fnv32(h, f.bt_calls);
            h = fnv32(h, f.bs_calls);
            self.h3 = h;
        }

        fn apply_ev(&mut self, e: Ev) {
            let p = e.p;
            let c = (p & 3) as usize;
            let mut notify = true;
            let f = &mut self.f;
            match e.kind {
                0 => {
                    let lv = (p >> 4) % 6;
                    f.link = if lv < 1 { 0 } else if lv < 2 { 1 } else { 2 };
                }
                1 => {
                    self.n.raise_irq();
                    notify = false;
                }
                2 => {
                    if f.ts[c] == TCP_SYN_SENT {
                        f.ts[c] = TCP_ESTABLISHED;
                    }
                    if f.ts[c] == TCP_ESTABLISHED || f.ts[c] == TCP_CLOSE_WAIT {
                        f.trx[c] += 1 + (p >> 4) % 2500;
                    }
                }
                3 => {
                    if f.ts[c] == TCP_ESTABLISHED {
                        f.ts[c] = TCP_CLOSE_WAIT;
                        f.treason[c] = 0;
                    } else if f.ts[c] == TCP_SYN_SENT {
                        f.ts[c] = TCP_CLOSED;
                        f.treason[c] = REASON_REFUSED;
                    }
                }
                4 => {
                    if f.uused[c] && f.ucnt[c] < 4 {
                        f.uq[c][f.ucnt[c]] = ((p >> 4) % 1473) as u16;
                        f.ucnt[c] += 1;
                    }
                }
                5 => {
                    if f.ecnt < 4 {
                        let q = &mut f.eq[f.ecnt];
                        f.ecnt += 1;
                        *q = [10, 0, (p >> 4) as u8, (p >> 12) as u8, 60, p as u8, (p >> 8) as u8, (p >> 16) as u8, 0, 56, 0];
                    }
                }
                6 => {
                    f.badhost = !f.badhost;
                    notify = false;
                }
                _ => {
                    if f.dns_st == DNS_PENDING {
                        f.dns_st = DNS_OK;
                    }
                }
            }
            if notify && (p >> 31) != 0 {
                self.n.raise_irq();
            }
        }

        fn run_events(&mut self) {
            while self.evi < self.ev.len() && self.ev[self.evi].t <= self.cyc {
                let e = self.ev[self.evi];
                self.apply_ev(e);
                self.evi += 1;
            }
        }

        fn a8(&mut self, v: u8) {
            self.a.push(v);
        }
        fn a16(&mut self, v: u32) {
            self.a8(v as u8);
            self.a8((v >> 8) as u8);
        }

        fn rdres(&mut self) {
            let mut n = self.n.nres as i32 + (self.rn.next() % 3) as i32;
            let t = self.rn.next() % 6;
            if t == 0 {
                n = 1;
            }
            if n > 70 {
                n = 70;
            }
            for _ in 0..n {
                self.rd(2);
            }
        }

        fn rddata(&mut self) {
            let mut n = self.n.rx_len as i32 - self.n.rx_pos as i32;
            let e = (self.rn.next() % 3) as i32;
            let t = self.rn.next() % 5;
            n += e;
            if t == 0 {
                n /= 2;
            }
            n = n.clamp(0, 2060);
            for _ in 0..n {
                self.rd(1);
            }
        }

        fn docmd(&mut self, cmd: u8) {
            let order = self.rn.next() & 1;
            let a = self.a.clone();
            let t = self.t.clone();
            if order != 0 {
                for &b in &t {
                    self.wr(1, b);
                }
                for &b in &a {
                    self.wr(2, b);
                }
            } else {
                for &b in &a {
                    self.wr(2, b);
                }
                for &b in &t {
                    self.wr(1, b);
                }
            }
            let mut r = self.rn.next() % 4;
            if r == 0 {
                self.rd(0);
            }
            self.wr(0, cmd);
            self.rd(0);
            r = self.rn.next() % 3;
            if r == 0 {
                let v1 = self.rn.next();
                let v2 = self.rn.next();
                let v3 = self.rn.next();
                self.wr(1, v1 as u8);
                self.wr(2, v2 as u8);
                self.wr(0, v3 as u8);
                self.rd(0);
            }
            r = self.rn.next() % 3;
            if r == 0 {
                self.rdres();
            }
            for _ in 0..3 {
                let q = self.rn.next() % 4;
                self.cyc += if q == 0 { 10 } else { 40 };
                let s = self.rd(0);
                if s & 0x80 == 0 {
                    break;
                }
            }
            self.rdres();
            self.rddata();
            self.rd(3);
            self.rd(0);
            self.hstate();
            self.hfake();
        }

        fn corrupt(&mut self) {
            let r = self.rn.next() % 10;
            if r == 0 && !self.a.is_empty() {
                self.a.pop();
            } else if r == 1 {
                let v = self.rn.next();
                if self.a.len() < 290 {
                    self.a8(v as u8);
                }
            } else if r == 2 && !self.a.is_empty() {
                let v = self.rn.next();
                self.a[0] = v as u8;
            }
        }

        fn fill_tx(&mut self, n: usize) {
            for _ in 0..n {
                let v = self.rn.next();
                self.t.push(v as u8);
            }
        }

        fn op(&mut self) {
            let mut k = self.rn.next() % 37;
            if k >= 33 {
                k = [26, 27, 28, 28][(k - 33) as usize];
            }
            let mut cmd: u8;
            self.a.clear();
            self.t.clear();
            match k {
                0 => {
                    cmd = CMD_RESET;
                    let t = self.rn.next() % 6;
                    if t == 0 {
                        self.a8(1);
                    }
                }
                1 => cmd = CMD_NET_STATE,
                2 => cmd = CMD_GET_IPINFO,
                3 | 4 => {
                    const CS: &[u8; 6] = b"abxz.0";
                    cmd = CMD_DNS_START;
                    let t = self.rn.next() % 10;
                    let len = if t == 0 {
                        0
                    } else if t == 1 {
                        255
                    } else {
                        1 + self.rn.next() % 30
                    };
                    self.a8(len as u8);
                    for _ in 0..len {
                        let v = self.rn.next();
                        self.a8(CS[(v % 6) as usize]);
                    }
                    let t = self.rn.next() % 8;
                    if t == 0 && self.a.len() > 1 {
                        self.a.pop();
                    }
                }
                5 | 6 => cmd = CMD_DNS_RESULT,
                7 => cmd = CMD_DNS_CANCEL,
                8 => {
                    cmd = CMD_DNS_SETIP;
                    for _ in 0..4 {
                        let v = self.rn.next();
                        self.a8(v as u8);
                    }
                    let t = self.rn.next() % 6;
                    if t == 0 {
                        self.a.pop();
                    }
                }
                9 | 10 => {
                    const RP: [u16; 8] = [80, 80, 0, 9999, 9998, 9997, 9996, 8080];
                    cmd = CMD_TCP_OPEN;
                    let v = self.rn.next();
                    self.a16(v & 0xFFFF);
                    for _ in 0..4 {
                        let v = self.rn.next();
                        self.a8(v as u8);
                    }
                    let t = self.rn.next() % 8;
                    self.a16(u32::from(RP[t as usize]));
                    let t = self.rn.next() % 4;
                    self.a8(u8::from(t == 0));
                }
                11 => {
                    cmd = if self.rn.next() & 1 != 0 { CMD_TCP_CLOSE } else { CMD_TCP_ABORT };
                    let t = self.rn.next() % 6;
                    self.a8(t as u8);
                }
                12 | 13 => {
                    cmd = CMD_TCP_STATE;
                    let t = self.rn.next() % 6;
                    self.a8(t as u8);
                }
                14 | 15 => {
                    cmd = CMD_TCP_SEND;
                    let t = self.rn.next() % 8;
                    let n = if t == 0 {
                        0
                    } else if t <= 4 {
                        1 + (self.rn.next() % 40) as usize
                    } else if t == 5 {
                        100 + (self.rn.next() % 900) as usize
                    } else if t == 6 {
                        2048
                    } else {
                        2060
                    };
                    self.fill_tx(n);
                    let u = self.rn.next() % 6;
                    let mut l = n as u32;
                    if u == 0 {
                        l = n as u32 + 1;
                    } else if u == 1 {
                        l = n as u32 / 2;
                    } else if u == 2 {
                        l = 0;
                    }
                    let push = self.rn.next() & 3;
                    let t = self.rn.next() % 6;
                    self.a8(t as u8);
                    self.a16(l);
                    self.a8(push as u8);
                }
                16 | 17 => {
                    const ML: [u16; 8] = [1, 17, 100, 2048, 2049, 0, 3000, 600];
                    cmd = CMD_TCP_RECV;
                    let t = self.rn.next() % 6;
                    self.a8(t as u8);
                    let u = self.rn.next() % 8;
                    self.a16(u32::from(ML[u as usize]));
                }
                18 => {
                    cmd = CMD_TCP_FLUSH;
                    let t = self.rn.next() % 6;
                    self.a8(t as u8);
                }
                19 => {
                    cmd = CMD_TCP_INFO;
                    let t = self.rn.next() % 6;
                    self.a8(t as u8);
                }
                20 => {
                    const PL: [u16; 6] = [0, 1234, 777, 1234, 0, 4321];
                    cmd = CMD_UDP_OPEN;
                    let t = self.rn.next() % 6;
                    self.a16(u32::from(PL[t as usize]));
                }
                21 => {
                    const SUB: [u8; 4] = [CMD_UDP_CLOSE, CMD_UDP_STATE, CMD_UDP_SEND, CMD_UDP_RECV];
                    let t = self.rn.next() % 4;
                    cmd = SUB[t as usize];
                    let u = self.rn.next() % 6;
                    if cmd == CMD_UDP_CLOSE || cmd == CMD_UDP_STATE {
                        self.a8(u as u8);
                    } else if cmd == CMD_UDP_RECV {
                        const ML: [u16; 5] = [0, 5, 1000, 2048, 2049];
                        self.a8(u as u8);
                        let t = self.rn.next() % 5;
                        self.a16(u32::from(ML[t as usize]));
                    } else {
                        let t = self.rn.next() % 6;
                        let n = if t == 0 {
                            0
                        } else if t <= 2 {
                            1 + (self.rn.next() % 50) as usize
                        } else if t == 3 {
                            1000
                        } else if t == 4 {
                            1472
                        } else {
                            1473 + (self.rn.next() % 30) as usize
                        };
                        self.fill_tx(n);
                        let mut l = n as u32;
                        let t = self.rn.next() % 6;
                        if t == 0 {
                            l = n as u32 + 1;
                        } else if t == 1 {
                            l = n as u32 / 3;
                        }
                        self.a8(u as u8);
                        for _ in 0..4 {
                            let v = self.rn.next();
                            self.a8(v as u8);
                        }
                        let t = self.rn.next() % 5;
                        self.a16(if t == 0 { 0 } else { 5000 + t });
                        self.a16(l);
                    }
                }
                22 => {
                    const EL: [u16; 4] = [0, 56, 1400, 1401];
                    cmd = CMD_ECHO_SEND;
                    for _ in 0..4 {
                        let v = self.rn.next();
                        self.a8(v as u8);
                    }
                    let t = self.rn.next() % 6;
                    self.a8(t as u8);
                    let v = self.rn.next();
                    self.a16(v & 0xFFFF);
                    let v = self.rn.next();
                    self.a16(v & 0xFFFF);
                    let t = self.rn.next() % 4;
                    self.a16(u32::from(EL[t as usize]));
                }
                23 => cmd = CMD_ECHO_RECV,
                24 => {
                    let t = self.rn.next() % 3;
                    if t == 0 {
                        cmd = CMD_BOOT_WAIT;
                        let v = self.rn.next();
                        self.a8((v & 1) as u8);
                    } else if t == 1 {
                        cmd = CMD_BOOT_TEXT;
                    } else {
                        cmd = CMD_BOOT_SETUP;
                    }
                }
                26 => {
                    cmd = CMD_TCP_OPEN;
                    self.a16(0);
                    for b in [10, 0, 0, 1] {
                        self.a8(b);
                    }
                    self.a16(80);
                    self.a8(0);
                }
                27 => {
                    cmd = CMD_TCP_STATE;
                    let t = self.rn.next() % 2;
                    self.a8(t as u8);
                }
                28 => {
                    const SM: [u16; 4] = [1, 2, 5, 64];
                    cmd = CMD_TCP_RECV;
                    let t = self.rn.next() % 3;
                    self.a8(t as u8);
                    let u = self.rn.next() % 4;
                    self.a16(u32::from(SM[u as usize]));
                }
                29 => {
                    cmd = CMD_UDP_OPEN;
                    let t = self.rn.next() % 3;
                    self.a16(if t == 0 { 0 } else if t == 1 { 1234 } else { 4321 });
                }
                30 => {
                    cmd = CMD_UDP_SEND;
                    let u = self.rn.next() % 2;
                    let t = self.rn.next() % 3;
                    let n = if t == 0 { 1472 } else if t == 1 { 1 } else { 20 };
                    self.fill_tx(n);
                    self.a8(u as u8);
                    for _ in 0..4 {
                        let v = self.rn.next();
                        self.a8(v as u8);
                    }
                    self.a16(9000);
                    self.a16(n as u32);
                }
                31 => cmd = CMD_GET_IPINFO,
                32 => {
                    const UM: [u16; 4] = [1, 5, 1472, 2048];
                    cmd = CMD_UDP_RECV;
                    let u = self.rn.next() % 2;
                    self.a8(u as u8);
                    let t = self.rn.next() % 4;
                    self.a16(u32::from(UM[t as usize]));
                }
                _ => {
                    let t = self.rn.next() % 8;
                    if t < 3 {
                        let v = self.rn.next();
                        cmd = v as u8;
                        if cmd == CMD_RESET
                            || (0x01..=0x03).contains(&cmd)
                            || (0x10..=0x13).contains(&cmd)
                            || (0x20..=0x27).contains(&cmd)
                            || (0x30..=0x34).contains(&cmd)
                            || (0x40..=0x44).contains(&cmd)
                        {
                            cmd = 0x77;
                        }
                        let n = self.rn.next() % 6;
                        for _ in 0..n {
                            let v = self.rn.next();
                            self.a8(v as u8);
                        }
                    } else if t == 3 {
                        let v = self.rn.next();
                        self.wr(3, v as u8);
                        self.rd(0);
                        self.cyc += 5;
                        self.hstate();
                        return;
                    } else if t == 4 {
                        self.n.tick(Cycles::new(self.cyc));
                        self.rd(0);
                        self.hstate();
                        return;
                    } else if t == 5 {
                        self.n.reset();
                        self.hstate();
                        return;
                    } else if t == 6 {
                        let m = self.rn.next();
                        if !self.nohost {
                            self.f.null = m & 0x7FFFF;
                        }
                        self.hstate();
                        return;
                    } else {
                        self.n.enabled = !self.n.enabled;
                        self.hstate();
                        return;
                    }
                }
            }
            self.corrupt();
            self.docmd(cmd);
        }
    }

    fn scene(seed: u32) -> (String, Ini) {
        const BASES: [u8; 6] = [0x28, 0x2C, 0x30, 0xF8, 0x00, 0x28];
        let mut rn = Rng(seed);
        let cyc = u64::from(rn.next() % 5000);
        let t = rn.next() % 6;
        let base = BASES[t as usize];
        let mut n = NetCard::new(base);
        n.enabled = seed % 16 != 15;
        let nohost = seed.is_multiple_of(10);
        let cbon = seed % 5 != 2 && !nohost;
        let mut mask = 0;
        if seed % 5 == 3 {
            mask = rn.next() & 0x7FFFF;
        } else if seed % 5 == 4 {
            let a = rn.next();
            let b = rn.next();
            mask = a & b & 0x7FFFF;
        }
        let lk = rn.next() % 5;
        let mut f = Fk::new();
        f.link = if lk >= 2 { 2 } else { lk as i32 };
        f.null = mask;
        f.cbon = cbon;
        let nev = 6 + (rn.next() % 8) as usize;
        let mut ev = Vec::new();
        let mut tt = cyc;
        for _ in 0..nev {
            let d = rn.next() % 2500;
            let mut kd = rn.next() % 10;
            if kd == 8 {
                kd = 2;
            }
            if kd == 9 {
                kd = 4;
            }
            let pp = rn.next();
            tt += u64::from(d);
            ev.push(Ev { t: tt, kind: kd, p: pp });
        }
        let mut ini = Ini { n, f, nohost, rn, cyc, base, h: 2166136261, h2: 2166136261, h3: 2166136261, a: Vec::new(), t: Vec::new(), ev, evi: 0 };
        let nops = 40 + ini.rn.next() % 40;
        for _ in 0..nops {
            let adv = 1 + ini.rn.next() % 700;
            ini.cyc += u64::from(adv);
            ini.run_events();
            ini.op();
            ini.hfake();
            ini.h2 = fnv(ini.h2, u8::from(ini.n.irq_line()));
        }
        let mut q = 0u16;
        while q < 0x40 {
            let o = u8::from(ini.n.owns(q + u16::from(ini.base & 0xF8)));
            ini.h = fnv(ini.h, o);
            q += 7;
        }
        let o = u8::from(ini.n.owns(u16::from(ini.base) + 0x100 * 3));
        ini.h = fnv(ini.h, o);
        (format!("{seed} {:08x} {:08x} {:08x} {:08x}", ini.h, ini.h2, ini.h3, ini.f.hh), ini)
    }

    #[test]
    fn same_as_c_reference() {
        let expected = include_str!("../testdata/netcard_ref_expected.txt");
        let mut lines = expected.lines();
        for seed in 1..=40u32 {
            let (line, _) = scene(seed);
            assert_eq!(line, lines.next().unwrap(), "seed {seed}");
        }
        assert!(lines.next().is_none());
    }

    // ---------------- 동작 시험 ----------------

    struct Basic {
        link: i32,
        dns_polls: u32,
        sent: Vec<u8>,
        echo: Vec<u8>,
    }

    impl NetHost for Basic {
        fn net_state(&mut self) -> i32 {
            self.link
        }
        fn get_ipinfo(&mut self, out: &mut [u8; 20]) -> i32 {
            for (i, o) in out.iter_mut().enumerate() {
                *o = i as u8 + 1;
            }
            0
        }
        fn dns_start(&mut self, name: &[u8]) -> i32 {
            if name == b"fail.test" {
                return i32::from(E_HOST);
            }
            self.dns_polls = 2;
            0
        }
        fn dns_result(&mut self, status: &mut u8, ip: &mut [u8; 4], _err: &mut u8) -> i32 {
            if self.dns_polls > 0 {
                self.dns_polls -= 1;
                *status = DNS_PENDING;
            } else {
                *status = DNS_OK;
                *ip = [93, 184, 216, 34];
            }
            0
        }
        fn tcp_send(&mut self, _h: u8, data: &[u8], _push: bool, accepted: &mut i32) -> i32 {
            self.sent.extend_from_slice(data);
            *accepted = data.len() as i32;
            0
        }
        fn tcp_recv(&mut self, _h: u8, dst: &mut [u8], got: &mut i32) -> i32 {
            let n = self.sent.len().min(dst.len());
            dst[..n].copy_from_slice(&self.sent[..n]);
            self.sent.drain(..n);
            *got = n as i32;
            0
        }
        fn echo_recv(&mut self, out: &mut [u8; 11]) -> i32 {
            if self.echo.len() < 11 {
                return i32::from(E_NODATA);
            }
            out.copy_from_slice(&self.echo[..11]);
            0
        }
    }

    fn basic(link: i32) -> Basic {
        Basic { link, dns_polls: 0, sent: Vec::new(), echo: Vec::new() }
    }

    fn card() -> NetCard {
        NetCard { enabled: true, ..NetCard::default() }
    }

    /// 명령 하나를 보내고 BUSY 가 풀릴 때까지 시간을 보낸 뒤 (오류 코드, 결과 바이트) 를 돌려준다
    fn run(c: &mut NetCard, h: &mut dyn NetHost, now: &mut Cycles, cmd: u8, args: &[u8], data: &[u8]) -> (u8, Vec<u8>) {
        for &b in data {
            c.io_write(h, P29, b, *now);
        }
        for &b in args {
            c.io_write(h, P2A, b, *now);
        }
        c.io_write(h, P28, cmd, *now);
        assert_ne!(c.io_read(h, P28, *now) & ST_BUSY, 0);
        *now += BUSY_CYCLES;
        let st = c.io_read(h, P28, *now);
        assert_eq!(st & ST_BUSY, 0);
        let e = c.io_read(h, P2B, *now);
        assert_eq!(st & (ST_DONE | ST_ERR), if e == E_OK { ST_DONE } else { ST_ERR });
        let mut res = Vec::new();
        for _ in 0..c.nres {
            res.push(c.io_read(h, P2A, *now));
        }
        (e, res)
    }

    #[test]
    fn ports_owned_only_when_enabled_and_aligned() {
        let mut c = NetCard::new(0x2C); // 8 의 배수로 맞춤
        assert_eq!(c.base, 0x28);
        assert!(!c.owns(0x28));
        c.enabled = true;
        for p in 0x28..=0x2B {
            assert!(c.owns(p));
        }
        for p in [0x27, 0x2C, 0x2F, 0x30, 0x08] {
            assert!(!c.owns(p), "{p:02X}");
        }
        assert!(c.owns(0x1_2A));
    }

    #[test]
    fn reset_net_state_ipinfo_and_busy() {
        let mut c = card();
        let mut now = Cycles::new(100);
        let mut h = basic(NET_UP);
        assert_eq!(c.io_read(&mut h, P28, now), ST_NETUP);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_NET_STATE, &[], &[]), (E_OK, vec![2]));
        let (e, r) = run(&mut c, &mut h, &mut now, CMD_GET_IPINFO, &[], &[]);
        assert_eq!(e, E_OK);
        assert_eq!(r, (1..=20).collect::<Vec<u8>>());
        assert_eq!(c.io_read(&mut h, P2A, now), 0xFF, "결과를 다 읽으면 FFh");
        assert_eq!(run(&mut c, &mut h, &mut now, 0x66, &[], &[]).0, E_BADCMD);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_NET_STATE, &[1], &[]).0, E_BADARG);
        // BUSY 동안 쓰기는 무시
        c.io_write(&mut h, P28, CMD_NET_STATE, now);
        c.io_write(&mut h, P2A, 9, now);
        c.io_write(&mut h, P28, 0x66, now);
        assert_eq!(c.nargs, 0);
        assert_eq!(c.io_read(&mut h, P2B, now), E_OK);
        assert_eq!(c.act, 5);
        // 링크 끊김
        h.link = NET_DOWN;
        now += Cycles::new(100);
        assert_eq!(c.io_read(&mut h, P28, now) & ST_NETUP, 0);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_GET_IPINFO, &[], &[]).0, E_NETDOWN);
        // 호스트 없음
        let mut c2 = card();
        assert_eq!(run(&mut c2, &mut NoHost, &mut now, CMD_NET_STATE, &[], &[]), (E_OK, vec![0]));
        assert_eq!(run(&mut c2, &mut NoHost, &mut now, CMD_TCP_STATE, &[0], &[]).0, E_NETDOWN);
        assert_eq!(run(&mut c2, &mut NoHost, &mut now, CMD_BOOT_WAIT, &[1], &[]), (E_OK, vec![0, 0, 0]));
        assert_eq!(run(&mut c2, &mut NoHost, &mut now, CMD_BOOT_TEXT, &[], &[]), (E_OK, vec![0]));
    }

    #[test]
    fn dns_flow_and_setip() {
        let mut c = card();
        let mut now = Cycles::ZERO;
        let mut h = basic(NET_UP);
        let mut a = vec![8u8];
        a.extend_from_slice(b"msx.test");
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_DNS_START, &a, &[]).0, E_OK);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_DNS_RESULT, &[], &[]).1[0], DNS_PENDING);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_DNS_RESULT, &[], &[]).1[0], DNS_PENDING);
        let (e, r) = run(&mut c, &mut h, &mut now, CMD_DNS_RESULT, &[], &[]);
        assert_eq!((e, r), (E_OK, vec![DNS_OK, 93, 184, 216, 34, 0]));
        // 길이가 안 맞으면 BADARG, 이름 0 글자도 BADARG
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_DNS_START, &a[..5], &[]).0, E_BADARG);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_DNS_START, &[0], &[]).0, E_BADARG);
        // 호스트 오류
        let mut f = vec![9u8];
        f.extend_from_slice(b"fail.test");
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_DNS_START, &f, &[]).0, E_HOST);
        // SETIP: 저장한 결과를 DNS_RESULT 가 OK 로 돌려줌, DNS_START 가 지움
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_DNS_SETIP, &[1, 2, 3, 4], &[]).0, E_OK);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_DNS_RESULT, &[], &[]).1, vec![DNS_OK, 1, 2, 3, 4, 0]);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_DNS_SETIP, &[1, 2, 3], &[]).0, E_BADARG);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_DNS_START, &a, &[]).0, E_OK);
        assert_ne!(run(&mut c, &mut h, &mut now, CMD_DNS_RESULT, &[], &[]).1[1], 1);
        // 링크가 없으면 DNS_START 는 NETDOWN, 취소는 호스트에 기본 구현이라 NETDOWN
        h.link = NET_DOWN;
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_DNS_START, &a, &[]).0, E_NETDOWN);
    }

    /// TCP: 열기 → 보내기 → 받기(에코) → 닫기 (가짜 호스트가 보낸 것을 되돌려 줌)
    #[test]
    fn tcp_echo_flow_and_argument_checks() {
        struct Echo {
            sent: Vec<u8>,
            open: bool,
        }
        impl NetHost for Echo {
            fn net_state(&mut self) -> i32 {
                NET_UP
            }
            fn tcp_open(&mut self, lport: u16, rip: &[u8; 4], rport: u16, _f: u8, handle: &mut u8) -> i32 {
                assert_eq!((lport, *rip, rport), (0x1234, [10, 0, 0, 1], 7));
                self.open = true;
                *handle = 2;
                0
            }
            fn tcp_state(&mut self, h: u8, state: &mut u8, rx: &mut u16, tx: &mut u16, reason: &mut u8) -> i32 {
                assert_eq!(h, 2);
                *state = if self.open { TCP_ESTABLISHED } else { TCP_CLOSED };
                *rx = self.sent.len() as u16;
                *tx = 1000;
                *reason = REASON_NONE;
                0
            }
            fn tcp_send(&mut self, _h: u8, d: &[u8], push: bool, acc: &mut i32) -> i32 {
                assert!(push);
                self.sent.extend_from_slice(d);
                *acc = d.len() as i32;
                0
            }
            fn tcp_recv(&mut self, _h: u8, dst: &mut [u8], got: &mut i32) -> i32 {
                let n = self.sent.len().min(dst.len());
                dst[..n].copy_from_slice(&self.sent[..n]);
                self.sent.drain(..n);
                *got = n as i32;
                0
            }
            fn tcp_close(&mut self, h: u8, abort: bool) -> i32 {
                assert_eq!((h, abort), (2, false));
                self.open = false;
                0
            }
        }
        let mut c = card();
        let mut now = Cycles::ZERO;
        let mut h = Echo { sent: Vec::new(), open: false };
        let open = [0x34, 0x12, 10, 0, 0, 1, 7, 0, 0];
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_OPEN, &open, &[]), (E_OK, vec![2]));
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_OPEN, &open[..8], &[]).0, E_BADARG);
        let mut passive = open;
        passive[8] = OPEN_PASSIVE;
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_OPEN, &passive, &[]).0, E_BADARG);
        let mut noport = open;
        noport[6] = 0;
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_OPEN, &noport, &[]).0, E_BADARG);
        // 보내기: 자료 창에 먼저 쓴다 (3바이트), 길이 4 는 BADARG, 자료는 한 번만 쓰임
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_SEND, &[2, 4, 0, 1], b"abc").0, E_BADARG);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_SEND, &[2, 3, 0, 1], b"abc"), (E_OK, vec![3, 0]));
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_SEND, &[2, 3, 0, 1], &[]).0, E_BADARG, "자료는 SEND 한 번에만");
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_SEND, &[4, 1, 0, 1], b"x").0, E_NOHANDLE);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_STATE, &[2], &[]), (E_OK, vec![TCP_ESTABLISHED, 3, 0, 0xE8, 3, 0]));
        // 받기: 결과 = 개수, 자료는 +1 포트
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_RECV, &[2, 0, 1], &[]), (E_OK, vec![3, 0]));
        assert_eq!([c.io_read(&mut h, P29, now), c.io_read(&mut h, P29, now), c.io_read(&mut h, P29, now), c.io_read(&mut h, P29, now)], [b'a', b'b', b'c', 0xFF]);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_RECV, &[2, 0, 0], &[]).0, E_BADARG);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_RECV, &[2, 1, 8], &[]).0, E_BADARG, "2049 > DATA_MAX");
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_CLOSE, &[2], &[]).0, E_OK);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_STATE, &[2], &[]).1[0], TCP_CLOSED);
        // 호스트가 안 가진 기능(TCP_INFO·FLUSH)은 NETDOWN
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_INFO, &[2], &[]).0, E_NOHANDLE, "기본 구현이 E_NETDOWN(0이 아님) → TCP_INFO 는 NOHANDLE");
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_TCP_FLUSH, &[2], &[]).0, E_NETDOWN);
    }

    #[test]
    fn host_bugs_become_e_host_and_odd_rc_clamped() {
        struct Bad;
        impl NetHost for Bad {
            fn net_state(&mut self) -> i32 {
                NET_UP
            }
            fn tcp_send(&mut self, _h: u8, d: &[u8], _p: bool, acc: &mut i32) -> i32 {
                *acc = d.len() as i32 + 1;
                0
            }
            fn tcp_recv(&mut self, _h: u8, dst: &mut [u8], got: &mut i32) -> i32 {
                *got = dst.len() as i32 + 1;
                0
            }
            fn tcp_flush(&mut self, _h: u8) -> i32 {
                -1
            }
            fn tcp_close(&mut self, _h: u8, _a: bool) -> i32 {
                300
            }
            fn tcp_state(&mut self, _h: u8, _s: &mut u8, _r: &mut u16, _t: &mut u16, _re: &mut u8) -> i32 {
                255
            }
            fn udp_recv(&mut self, _h: u8, dst: &mut [u8], _i: &mut [u8; 4], _p: &mut u16, got: &mut i32) -> i32 {
                *got = -1;
                let _ = dst;
                0
            }
            fn boot_text(&mut self, buf: &mut [u8]) -> i32 {
                buf.fill(b'z');
                1000
            }
        }
        let mut c = card();
        let mut now = Cycles::ZERO;
        let h = &mut Bad;
        assert_eq!(run(&mut c, h, &mut now, CMD_TCP_SEND, &[0, 2, 0, 0], b"ab").0, E_HOST);
        assert_eq!(run(&mut c, h, &mut now, CMD_TCP_RECV, &[0, 8, 0], &[]).0, E_HOST);
        assert_eq!(c.rx_len, 0);
        assert_eq!(run(&mut c, h, &mut now, CMD_TCP_FLUSH, &[0], &[]).0, E_HOST);
        assert_eq!(run(&mut c, h, &mut now, CMD_TCP_CLOSE, &[0], &[]).0, E_HOST);
        assert_eq!(run(&mut c, h, &mut now, CMD_TCP_STATE, &[0], &[]).0, 255);
        assert_eq!(run(&mut c, h, &mut now, CMD_UDP_RECV, &[0, 8, 0], &[]).0, E_HOST);
        // 글자 수는 40 으로 잘림
        let (e, r) = run(&mut c, h, &mut now, CMD_BOOT_TEXT, &[], &[]);
        assert_eq!(e, E_OK);
        assert_eq!(r.len(), 41);
        assert_eq!(r[0], 40);
        assert!(r[1..].iter().all(|&b| b == b'z'));
    }

    #[test]
    fn udp_and_echo_commands() {
        struct U {
            sent: Vec<u8>,
        }
        impl NetHost for U {
            fn net_state(&mut self) -> i32 {
                NET_UP
            }
            fn udp_open(&mut self, lport: u16, handle: &mut u8) -> i32 {
                *handle = (lport & 3) as u8;
                0
            }
            fn udp_send(&mut self, _h: u8, rip: &[u8; 4], rport: u16, d: &[u8]) -> i32 {
                self.sent = d.to_vec();
                assert_eq!((rip, rport), (&[1, 2, 3, 4], 0x1F90));
                0
            }
            fn udp_recv(&mut self, _h: u8, dst: &mut [u8], ip: &mut [u8; 4], port: &mut u16, got: &mut i32) -> i32 {
                if self.sent.is_empty() {
                    return i32::from(E_NODATA);
                }
                let n = self.sent.len().min(dst.len());
                dst[..n].copy_from_slice(&self.sent[..n]);
                *ip = [9, 8, 7, 6];
                *port = 0x1234;
                *got = n as i32;
                self.sent.clear();
                0
            }
            fn echo_send(&mut self, rip: &[u8; 4], ttl: u8, id: u16, seq: u16, len: u16) -> i32 {
                assert_eq!((rip, ttl, id, seq, len), (&[8, 8, 8, 8], 64, 0x0201, 0x0403, 56));
                0
            }
        }
        let mut c = card();
        let mut now = Cycles::ZERO;
        let mut h = U { sent: Vec::new() };
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_UDP_OPEN, &[5, 0], &[]), (E_OK, vec![1]));
        let a = [1, 1, 2, 3, 4, 0x90, 0x1F, 3, 0];
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_UDP_SEND, &a, b"hey").0, E_OK);
        // 길이 0 인 데이터그램도 허용, 자료 창보다 긴 길이·포트 0 은 BADARG
        let mut z = a;
        z[7] = 0;
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_UDP_SEND, &z, &[]).0, E_OK);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_UDP_SEND, &a, b"he").0, E_BADARG);
        let mut p0 = a;
        p0[5] = 0;
        p0[6] = 0;
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_UDP_SEND, &p0, b"hey").0, E_BADARG);
        let mut big = a;
        big[7] = 0xC1;
        big[8] = 0x05; // 1473
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_UDP_SEND, &big, &[0; 1500]).0, E_BADARG);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_UDP_SEND, &[9, 1, 2, 3, 4, 0x90, 0x1F, 0, 0], &[]).0, E_NOHANDLE);
        h.sent = b"hello".to_vec();
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_UDP_RECV, &[1, 3, 0], &[]), (E_OK, vec![9, 8, 7, 6, 0x34, 0x12, 3, 0]));
        assert_eq!([c.io_read(&mut h, P29, now), c.io_read(&mut h, P29, now), c.io_read(&mut h, P29, now), c.io_read(&mut h, P29, now)], [b'h', b'e', b'l', 0xFF]);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_UDP_RECV, &[1, 3, 0], &[]).0, E_NODATA);
        let e = [8, 8, 8, 8, 64, 1, 2, 3, 4, 56, 0];
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_ECHO_SEND, &e, &[]).0, E_OK);
        let mut long = e;
        long[9] = 0x79;
        long[10] = 0x05; // 1401
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_ECHO_SEND, &long, &[]).0, E_BADARG);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_ECHO_RECV, &[], &[]).0, E_NETDOWN, "에코 받기 기본 구현");
    }

    #[test]
    fn irq_flag_enable_ack_and_reset() {
        let mut c = card();
        let mut h = basic(NET_UP);
        assert!(!c.irq_line());
        c.raise_irq();
        let t0 = Cycles::ZERO;
        assert_eq!(c.io_read(&mut h, P28, t0) & ST_IRQ, ST_IRQ);
        assert!(!c.irq_line(), "마스크가 꺼져 있으면 선은 안 올라감");
        c.io_write(&mut h, P2B, INT_ENABLE, t0);
        assert!(c.irq_line());
        c.io_write(&mut h, P2B, INT_ENABLE | INT_ACK, t0);
        assert!(!c.irq_line());
        assert_eq!(c.io_read(&mut h, P28, t0) & ST_IRQ, 0);
        c.raise_irq();
        assert!(c.irq_line(), "ACK 는 그때의 깃발만 지움");
        c.io_write(&mut h, P2B, 0, t0); // 마스크 끔
        assert!(!c.irq_line());
        // RESET 명령은 마스크를 둔다, 장치 리셋은 마스크도 지운다
        c.io_write(&mut h, P2B, INT_ENABLE, t0);
        let mut now = Cycles::new(10);
        assert_eq!(run(&mut c, &mut h, &mut now, CMD_RESET, &[], &[]).0, E_OK);
        assert!(!c.irq);
        assert!(c.irq_enable);
        c.raise_irq();
        c.reset();
        assert!(!c.irq && !c.irq_enable && c.enabled);
        // 꺼진 카드는 선을 안 올림
        c.raise_irq();
        c.io_write(&mut h, P2B, INT_ENABLE, t0);
        c.enabled = false;
        assert!(!c.irq_line());
    }

    #[test]
    fn buffers_are_bounded_and_any_sequence_is_safe() {
        let mut c = card();
        let mut h = basic(NET_UP);
        for i in 0..5000u32 {
            c.io_write(&mut h, P29, i as u8, Cycles::ZERO);
            c.io_write(&mut h, P2A, i as u8, Cycles::ZERO);
        }
        assert_eq!(c.tx_len, DATA_MAX);
        assert_eq!(c.nargs, ARG_MAX);
        let mut r = Rng(7);
        let mut now = Cycles::ZERO;
        for _ in 0..20000 {
            let p = 0x28 + (r.next() & 3) as u16;
            let v = r.next() as u8;
            now = now.wrapping_add(Cycles::new(u64::from(r.next() % 90)));
            if r.next().is_multiple_of(2) {
                c.io_write(&mut h, Port::new(p), v, now);
            } else {
                c.io_read(&mut h, Port::new(p), now);
            }
        }
        c.io_write(&mut h, P28, CMD_NET_STATE, Cycles::MAX); // 사이클 오버플로도 안전
        let mut h2 = NoHost;
        for _ in 0..5000 {
            let p = (r.next() & 3) as u16;
            let v = r.next() as u8;
            c.io_write(&mut h2, Port::new(p), v, now);
            c.io_read(&mut h2, Port::new(p), now);
        }
    }
}
