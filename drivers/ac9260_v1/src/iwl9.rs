// made in Kim.T.W. 수정일 : 2026-12-19
//! 인텔 9000 집안 무선랜 드라이버 — **Wireless-AC 9260 · 9461 · 9462 · 9560** (PCI 8086:2526·271B·271C·30DC·31DC·9DF0·A370), 펌웨어 `iwlwifi-9000-pu-b0-jf-b0-46`(hw_rev 형 0x31) · `iwlwifi-9260-th-b0-jf-b0-46`(0x32).
//! 아래 "8000 길" 설명은 이 코드의 바탕(8000 집안)이다 — 9000 에서 바뀐 것은 lib.rs 머리말 참조. 8000 집안 길: 7000 집안 드라이버(`ac9260_v1` 의 `iwl7`)를 바탕으로
//! 리눅스 iwlwifi 의 8000 집안 길(`pcie/trans.c` 의 `iwl_pcie_load_given_ucode_8000`·`iwl_pcie_load_cpu_sections_8000`, `fw/paging.c`,
//! `mvm/fw.c`, `mvm/nvm.c`, `iwl-nvm-parse.c`, `cfg/8000.c`)를 더했다
//! (SPDX GPL-2.0 OR BSD-3-Clause, Copyright Intel Corporation · Intel Mobile Communications GmbH · Intel Deutschland GmbH, THIRD-PARTY-NOTICES 참조).
//! 실제 칩으로는 **전혀 시험하지 못했다** (8265 가 있는 PC 가 없다 — 호스트 가짜 칩 시험뿐).
//!
//! 7000 길과 같은 것: 옛 PCIe 전송(수신 링 하나·128 바이트 TFD·31 큐), 켜기용(INIT) 펌웨어 → 칩 멈춤 → 본(RT) 펌웨어, PHY DB 돌려주기, DQA, MAC/BINDING/STA 명령.
//! 8000 에서 달라진 것 (이 파일의 바뀐 곳):
//! - **보안 부팅**: 조각을 `CPU1 → (칸막이) → CPU2` 순으로 하나씩 싣고, 조각마다 `FH_UCODE_LOAD_STATUS` 에 비트를 켠다 (CPU1 아래 16 비트, CPU2 위 16 비트).
//!   싣기 앞에 `WFPM_GP2 = 0x01010101` · `RELEASE_CPU_RESET`(0x300C 비트 24). 끝에 `CSR_RESET = 0` 은 하지 않는다. 페이징 조각은 싣지 않는다.
//! - **페이징**: 본 펌웨어가 켜진 뒤 CSS(4 KiB) 와 32 KiB 덩이들을 DRAM 에 복사하고 `FW_PAGING_BLOCK_CMD` 로 주소를 알려 준다 (`iwl_init_paging`).
//! - **APMG 없음** (`apmg_not_supported`): DMA 시계·L1-Active·PS_CTRL 을 만지지 않는다. 대신 `CSR_HW_IF_CONFIG` 의 RADIO_SI 는 켜지 않고,
//!   NIC 접근·`INIT_DONE` 뒤에 2 µs 쉰다. 끝낼 때 ME 알림은 APMG 가 아니라 `CSR_HW_IF_CONFIG` 의 `WAKE_ME | WAKE_ME_PCIE_OWNER_EN`.
//! - **NVM**: 확장형(`IWL_NVM_EXT`) — 구역 SW·REGULATORY·HW(10)·MAC_OVERRIDE·PHY_SKU 를 2 KiB 씩 읽어 MAC(MAC_OVERRIDE → 없으면 `WFMP_MAC_ADDR_0/1`)·라디오 설정·SKU·안테나·LAR 를 얻는다.
//!   INIT 펌웨어에서는 BT 설정을 보내지 않는다 (`device_family < 8000` 만). 5 GHz 채널 표는 37 칸 ([`k::CH5`]).
//! - **ADD_STA 판 10** (48 바이트, `station_type`): 보조 STA 는 `IWL_STA_AUX_ACTIVITY`.
//!
//! **아직 안 한 것(2 단계)**: 스캔은 7000 의 LMAC 스캔(0x51) 그대로라 8265-36 에서는 맞지 않는다 (이 펌웨어는 UMAC 스캔 SCAN_CFG/SCAN_REQ_UMAC v7 을 쓴다) → [`WifiDev::scan_start`] 는
//! 아직 실패를 돌려준다. TX_CMD 판·시간 사건·MAC 문맥은 표(`VER_EXPECT`)로 대조만 한다. 따라서 이 판은 **칩 켜기(`Ready`)까지**다.
//!
//! 켜기 모두 `poll` 이 조금씩 나아가고 기다림은 시계로 잰다. 바쁜 기다림은 레지스터 확인 몇 ms 뿐이다 (조각 하나 싣기는 한 걸음에 한 덩이).

use crate::dev::{AssocState, DevState, KeyInfo, WifiDev};
use crate::dnote;
use crate::dot11::{self, Ap, ApList};
use crate::iwl::Chip;
use crate::iwl9_cmd::{self as k, Alive};
use crate::iwl9_rx as rx;
use crate::iwl_cmd::{self as c, get16, get32};
use crate::iwl_fw::{self as fw, Image};
pub use crate::rtw_io::Bus;
use crate::wpa::{self, Aes128};

// ---------------------------------------------------------------- DMA 배치 (4 GiB 아래, 시작은 4 KiB 맞춤)
/// 수신 빈 칸 표 (512 × 8 바이트 = 4 KiB, `RFH_Q_FRBDCB_BA`) · 쓴 칸 표 (512 × 4 = 2 KiB, `RFH_Q_URBDCB_BA`) · 상태 (16 바이트, `iwl_rb_status`)
pub const D_RBD: usize = 0x0000;
pub const D_URB: usize = 0x7000;
pub const D_STTS: usize = 0x7800;
/// keep-warm 쪽 (4 KiB)
pub const D_KW: usize = 0x1000;
/// 바이트 수 표 (31 큐 × 320 × 2 = 19840, 1 KiB 맞춤)
pub const D_BC: usize = 0x2000;
/// TFD 링 (256 × 128 = 32 KiB): 명령 큐 0 · 송신 큐 5 · 나머지 큐가 같이 가리키는 빈 링
pub const D_CMDQ: usize = 0x8000;
pub const D_TXQ: usize = 0x10000;
pub const D_DUMMY: usize = 0x18000;
/// 명령 버퍼 32 칸 × 4 KiB (PHY DB 한 칸이 클 수 있다) · 송신 버퍼 32 칸 × 2 KiB
pub const D_CMD_BUF: usize = 0x20000;
pub const D_TX_BUF: usize = 0x40000;
/// 펌웨어 조각 한 번 싣는 자리 (128 KiB, `FH_MEM_TB_MAX_LENGTH`)
pub const D_FWB: usize = 0x60000;
/// 수신 버퍼 256 × 4 KiB
pub const D_RXB: usize = 0x80000;
/// 페이징 (8000 집안, `fw/paging.c`): CSS 4 KiB 한 칸 (`D_PG_CSS`) 과 32 KiB 덩이 최대 [`PG_MAX_BLOCKS`] 개 (`D_PG` 부터, 32 KiB 맞춤). 8265-36 은 5 덩이, 8000C-36 도 5 덩이.
pub const D_PG_CSS: usize = D_RXB + RXN * RB_SIZE;
pub const D_PG: usize = D_PG_CSS + 0x8000;
pub const PG_MAX_BLOCKS: usize = 8;
pub const DMA_NEED: usize = D_PG + PG_MAX_BLOCKS * k::PAGING_BLOCK;

/// 수신 버퍼 수 (vid 1..=RXN) · 표 칸 수 (512, 2 의 거듭제곱)
const RXN: usize = 256;
const RXQ_SIZE: usize = 512;
const RB_SIZE: usize = 4096;
const RING: u16 = 256;
const CMD_WIN: usize = 32;
const CMD_SLOT: usize = 4096;
const TX_BUFS: u16 = 32;
const TX_SLOT: usize = 2048;
const FW_CHUNK: usize = 0x20000;
/// 번호표가 틀려 잃은 버퍼가 이만큼 쌓이면 수신을 다시 맡긴다
const RX_LOST_MAX: u32 = 64;
const RX_BUDGET: usize = 16;
/// 명령이 없을 때 칩 오류를 확인하는 간격 (ms). 명령을 보낸 동안은 poll 마다.
const ERR_CHECK_MS: u32 = 20;
/// 한 번의 poll 에 DMA 에서 읽는 바이트 (넘으면 다음 poll 로) — 캐시 안 되는 메모리라 많이 읽으면 MSX 가 멈춘다
const RX_BYTE_BUDGET: usize = 6 * 1024;
const CMD_TIMEOUT_MS: u32 = 2000;
const ALIVE_TIMEOUT_MS: u32 = 2000;
const INIT_TIMEOUT_MS: u32 = 2000;
/// 펌웨어 조각 하나 DMA 끝 비트를 이만큼 못 보면 그냥 다음으로 (128 KiB 는 1 ms 안에 끝난다; 리눅스는 5 초)
const CHUNK_FALLBACK_MS: u32 = 50;
const SCAN_PASS_MS: u32 = 8000;
const SCAN_PASSES: u32 = 2;
const PROT_WAIT_MS: u32 = 520;
const BCN_WAIT_MS: u32 = 300;
const TX_STALE_MS: u32 = 3000;
const BEACON_LOSS_MS: u32 = 10_000;

/// 켜기 실패 번호 (`DevState::Failed`, 22000 드라이버와 같은 뜻)
pub const FAIL_FWFILE: i32 = 1;
pub const FAIL_NODEV: i32 = 2;
pub const FAIL_PREPARE: i32 = 3;
pub const FAIL_CLOCK: i32 = 4;
pub const FAIL_DMA: i32 = 5;
pub const FAIL_ALIVE: i32 = 6;
pub const FAIL_CMD: i32 = 7;
pub const FAIL_FWERR: i32 = 8;
pub const FAIL_MAC: i32 = 9;
pub const FAIL_TIMEOUT: i32 = 11;
pub const FAIL_PHYDB: i32 = 14;
/// NVM 구역을 못 읽었거나 필수 구역이 없다 · 페이징 준비·명령 실패
pub const FAIL_NVM: i32 = 15;
pub const FAIL_PAGING: i32 = 16;
/// 지속 비트를 지울 수 없다 (쓰기 보호)
pub const FAIL_PERSIST: i32 = 17;

/// PHY DB (보정 결과) 보관
const PDB_BYTES: usize = 24 * 1024;
const PDB_N: usize = 48;

/// 켜기 단계
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Probe,
    /// 카드 준비 (`iwl_pcie_prepare_card_hw`) → `next`
    Prep,
    /// 레지스터 비트 기다림 → `next`
    WaitReg,
    Firmware,
    /// `start_hw`: SW 리셋 → 준비 → APM
    StartHw,
    /// APM 켜기 (`iwl_pcie_apm_init`): 비트 → NIC 켜기 → APMG
    Apm0,
    Apm1,
    /// `start_fw`: 준비 → 인터럽트 지우기 → APM → NIC 설정·수신·송신
    StartFw0,
    StartFw1,
    FwNic,
    FwLoad,
    AliveWait,
    Init,
    /// INIT 펌웨어 뒤 칩 멈춤 (`_iwl_trans_pcie_stop_device`) → 본 펌웨어
    Stop,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cx {
    Idle,
    Tear(u8),
    Setup(u8),
    Prot(u32),
    Auth(u8, u32),
    Assoc(u8, u32),
    Bss(u8),
    Done,
    Failed(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Own {
    Init,
    Scan,
    Cx,
}

#[derive(Clone, Copy, Debug)]
struct Pend {
    seq: u16,
    id: u16,
    who: Own,
    t0: u32,
    done: bool,
}

enum Gate {
    Go,
    Wait,
    Timeout(u16),
}

const HAVE_PHY: u16 = 1;
const HAVE_BIND: u16 = 2;
const HAVE_MACB: u16 = 4;
const HAVE_STA: u16 = 8;
const HAVE_Q: u16 = 16;
const HAVE_ASSOC: u16 = 32;
const HAVE_QUOTA: u16 = 64;

const RXQ: usize = 16;
const RXQ_BYTES: usize = 1536;

/// 마지막 공유기 비콘 (MAC 문맥의 DTIM 시각)
#[derive(Clone, Copy, Debug, Default)]
struct Bcn {
    t: u32,
    tsf: u64,
    gp2: u32,
    bi: u32,
    dtim_count: u32,
    dtim_period: u32,
}

/// 인텔 8000 집안 칩 드라이버
pub struct Iwl9<'a, B: Bus> {
    bus: B,
    chip: &'static Chip,
    /// TH 펌웨어 (`file` 은 Probe 뒤 고른 파일)
    file_th: &'a [u8],
    /// 고른 펌웨어 이름 (Probe 뒤)
    fw_name: &'static str,
    file: &'a [u8],
    img: Image,
    state: DevState,
    stage: Stage,
    next: Stage,
    apm_next: Stage,
    wake: u32,
    deadline: u32,
    sub: u32,
    prep_n: u32,
    wait_reg: u32,
    wait_mask: u32,
    wait_want: u32,
    wait_why: &'static str,
    in_start: bool,
    /// 지금 본 펌웨어(RT) 차례인가 (아니면 켜기용 INIT)
    rt: bool,
    fw_running: bool,
    pub hw_rev: u32,
    mac: [u8; 6],
    tx_ant: u8,
    rx_ant: u8,
    /// 확장 NVM 에서 모은 값 (구역 SW·REGULATORY·HW·MAC_OVERRIDE·PHY_SKU) · 지금 읽는 구역 번호(`NVM_SECS` 안 칸)·자리
    nvm8: k::Nvm8,
    nvm_i: usize,
    nvm_off: u16,
    /// 펌웨어가 알리는 안테나 (PHY_SKU TLV) — NVM 이 허락한 것과 겹친 것이 `tx_ant`·`rx_ant`
    fw_tx_ant: u8,
    fw_rx_ant: u8,
    /// 페이징을 이미 보냈나 · 덩이 수 · 마지막 덩이의 페이지 수
    pg_done: bool,
    pg_blocks: usize,
    pg_last: usize,
    /// 보안 부팅 싣기: 지금 CPU(1·2) · 조각 번호 매기는 비트(1, 3, 7, …) · 싣기 앞 일(`WFPM_GP2`·`RELEASE_CPU_RESET`)을 했나
    cpu: u8,
    sec_num: u32,
    load_pre: bool,
    /// MCC 가 허락한 2.4 GHz 칸 (비트 0 = 1 번) · 5 GHz 칸 ([`k::CH5`])
    ch2: u16,
    ch5: u64,
    // 펌웨어 싣기
    sec_i: usize,
    sec_off: usize,
    chunk_busy: bool,
    chunk_ext: bool,
    chunk_t0: u32,
    load_t0: u32,
    chunks: u32,
    chunk_miss: u32,
    alive: Alive,
    got_alive: bool,
    init_done: bool,
    // PHY DB
    pdb: [u8; PDB_BYTES],
    pdb_used: usize,
    /// (종류, chg, 자리, 길이)
    pdb_ent: [(u16, u16, u32, u16); PDB_N],
    pdb_n: usize,
    pdb_last: i32,
    pdb_sent: u32,
    // 수신
    /// 쓴 칸 표를 읽은 자리 (0..512) · 빈 칸 표 쓰기 자리 (0..512) · 버퍼마다 칩에 맡겨져 있는가 (이중 사용 막이)
    rx_read: usize,
    rx_wptr: u32,
    rx_posted: [u64; RXN / 64],
    /// 칩이 준 이상한 vid 수 (0 · 범위 밖 · 맡기지 않은 버퍼)
    pub rx_badvid: u32,
    /// 마지막 수신 초기화 뒤 잃은 버퍼 수 · 초기화 횟수
    rx_lost: u32,
    pub rx_reinit: u32,
    /// `fail` 안에서 `stop_dma` 가 도는 중
    stopping: bool,
    rb: [u8; RB_SIZE],
    fr: [u8; 2400],
    fr_len: usize,
    last_chan: u8,
    last_rssi: i32,
    last_gp2: u32,
    pub rx_frames: u32,
    pub rx_bad: u32,
    pub rx_notifs: u32,
    /// 마지막 수신 한 번: 버퍼 수 · 읽은 바이트 · 처음 4 패킷의 (묶음<<8 | 번호) — `IWL9.slow` 줄용
    rx_last: (u16, u16, [u16; 4]),
    /// 마지막 수신 한 번의 구간 시간 ms: 상태 읽기 · 버퍼 읽기·처리 · 쓰기 위치 알림
    rx_t: [u32; 3],
    /// 마지막 칩 오류 확인(`CSR_INT` 읽기) 때 — 쉬는 동안은 [`ERR_CHECK_MS`] 에 한 번 (2번 PC: 이 읽기 한 번이 가끔 9~10 ms)
    err_at: u32,
    /// 마지막으로 읽은 `CSR_INT` (느린 줄용)
    last_int: u32,
    pub tx_done: u32,
    // 명령
    cmd_wp: u16,
    cmd_rp: u16,
    pend: Option<Pend>,
    hold: bool,
    rsp: [u8; 2112],
    rsp_len: usize,
    err_logged: bool,
    // 송신 (큐 5)
    tx_wp: u16,
    tx_rp: u16,
    tx_live: bool,
    tx_t: u32,
    // 스캔
    aps: ApList,
    scan_active: bool,
    scan_sent: bool,
    scan_cfg_done: bool,
    scan_uid: u8,
    scan_done: bool,
    scan_pass: u32,
    scan_deadline: u32,
    // 접속
    cx: Cx,
    want_cx: bool,
    have: u16,
    tgt: Ap,
    tgt_ssid: [u8; 32],
    tgt_ssid_len: usize,
    listen: bool,
    bcq: bool,
    auth_status: Option<u16>,
    assoc_status: Option<(u16, u16)>,
    deauthed: bool,
    prot_started: bool,
    te_uid: u32,
    te_live: bool,
    bss_t0: u32,
    bcn: Bcn,
    linked: bool,
    lost: bool,
    last_bcn: u32,
    saw_bcn: bool,
    aid: u16,
    tk: Option<Aes128>,
    gtk: Option<Aes128>,
    /// CCMP 수신 PN 되풀이 검사표 (복호가 성공한 프레임만 검사)
    rx_pn: wpa::RxPnWindow,
    gtk_raw: [u8; 16],
    grp_tkip: bool,
    txpn: [u8; 6],
    port_open: bool,
    rxq: [[u8; RXQ_BYTES]; RXQ],
    rxq_len: [u16; RXQ],
    rxq_head: usize,
    rxq_tail: usize,
    plain: [u8; 2400],
    /// A-MSDU·중복·재정렬 (`iwl9_rx`): 마지막 수신 설명자 정보 · 중복 표 · 재정렬 저장소 · 이더넷 기록 모음 자리
    rxd: rx::RxMeta,
    rx_dup: rx::DupFilter,
    reord: rx::Reorder,
    /// 재정렬 켜기. 기본 꺼짐: 리눅스 `iwl_mvm_reorder` 는 9000 에서 맨 앞에서 돌려보낸다. 켜도 BAID 가 유효(≠0x7f)한 프레임만 다룬다
    pub reord_on: bool,
    recs: [u8; rx::REC_BYTES],
    /// 하드웨어가 푼 · 소프트웨어가 푼 A-MSDU 프레임 수 · 버린 서브프레임 수 · 중복으로 버린 수
    pub rx_amsdu_hw: u32,
    pub rx_amsdu_sw: u32,
    pub rx_sub_bad: u32,
    pub rx_dup_drop: u32,
    /// 조각이라 버린 프레임 수
    pub rx_frag_drop: u32,
}

impl<'a, B: Bus> Iwl9<'a, B> {
    /// `fw` = `iwlwifi-8265-36.ucode` 나 `iwlwifi-8000C-36.ucode` 파일 내용
    pub fn new(bus: B, fw: &'a [u8], chip: &'static Chip) -> Self {
        Self::new2(bus, fw, fw, chip)
    }

    /// 파일 둘: `fw_pu` = `iwlwifi-9000-pu-b0-jf-b0-46`, `fw_th` = `iwlwifi-9260-th-b0-jf-b0-46`. 쓸 파일은 Probe 에서 `hw_rev` 종류 칸으로 고른다.
    pub fn new2(bus: B, fw_pu: &'a [u8], fw_th: &'a [u8], chip: &'static Chip) -> Self {
        Self {
            bus,
            chip,
            file: fw_pu,
            file_th: fw_th,
            fw_name: "",
            img: Image::default(),
            state: DevState::Off,
            stage: Stage::Probe,
            next: Stage::Probe,
            apm_next: Stage::StartFw0,
            wake: 0,
            deadline: 0,
            sub: 0,
            prep_n: 0,
            wait_reg: 0,
            wait_mask: 0,
            wait_want: 0,
            wait_why: "",
            in_start: false,
            rt: false,
            fw_running: false,
            hw_rev: 0,
            mac: [0; 6],
            tx_ant: 1,
            rx_ant: 1,
            nvm8: k::Nvm8::default(),
            nvm_i: 0,
            nvm_off: 0,
            fw_tx_ant: 1,
            fw_rx_ant: 1,
            pg_done: false,
            pg_blocks: 0,
            pg_last: 0,
            cpu: 1,
            sec_num: 1,
            load_pre: false,
            ch2: 0,
            ch5: 0,
            sec_i: 0,
            sec_off: 0,
            chunk_busy: false,
            chunk_ext: false,
            chunk_t0: 0,
            load_t0: 0,
            chunks: 0,
            chunk_miss: 0,
            alive: Alive::default(),
            got_alive: false,
            init_done: false,
            pdb: [0; PDB_BYTES],
            pdb_used: 0,
            pdb_ent: [(0, 0, 0, 0); PDB_N],
            pdb_n: 0,
            pdb_last: -1,
            pdb_sent: 0,
            rx_read: 0,
            rx_wptr: 0,
            rx_posted: [0; RXN / 64],
            rx_badvid: 0,
            rx_lost: 0,
            rx_reinit: 0,
            stopping: false,
            rb: [0; RB_SIZE],
            fr: [0; 2400],
            fr_len: 0,
            last_chan: 0,
            last_rssi: -128,
            last_gp2: 0,
            rx_frames: 0,
            rx_bad: 0,
            rx_notifs: 0,
            rx_last: (0, 0, [0; 4]),
            rx_t: [0; 3],
            err_at: 0u32.wrapping_sub(ERR_CHECK_MS),
            last_int: 0,
            tx_done: 0,
            cmd_wp: 0,
            cmd_rp: 0,
            pend: None,
            hold: false,
            rsp: [0; 2112],
            rsp_len: 0,
            err_logged: false,
            tx_wp: 0,
            tx_rp: 0,
            tx_live: false,
            tx_t: 0,
            aps: ApList::new(),
            scan_active: false,
            scan_sent: false,
            scan_cfg_done: false,
            scan_uid: 0,
            scan_done: false,
            scan_pass: 0,
            scan_deadline: 0,
            cx: Cx::Idle,
            want_cx: false,
            have: 0,
            tgt: Ap::EMPTY,
            tgt_ssid: [0; 32],
            tgt_ssid_len: 0,
            listen: false,
            bcq: false,
            auth_status: None,
            assoc_status: None,
            deauthed: false,
            prot_started: false,
            te_uid: 0,
            te_live: false,
            bss_t0: 0,
            bcn: Bcn::default(),
            linked: false,
            lost: false,
            last_bcn: 0,
            saw_bcn: false,
            aid: 0,
            tk: None,
            gtk: None,
            rx_pn: wpa::RxPnWindow::new(),
            gtk_raw: [0; 16],
            grp_tkip: false,
            txpn: [0; 6],
            port_open: false,
            rxq: [[0; RXQ_BYTES]; RXQ],
            rxq_len: [0; RXQ],
            rxq_head: 0,
            rxq_tail: 0,
            plain: [0; 2400],
            rxd: rx::RxMeta { hw_amsdu: false, sub_idx: 0, last_sub: false, status: 0, reorder: 0 },
            rx_dup: rx::DupFilter::new(),
            reord: rx::Reorder::new(),
            reord_on: false,
            recs: [0; rx::REC_BYTES],
            rx_amsdu_hw: 0,
            rx_amsdu_sw: 0,
            rx_sub_bad: 0,
            rx_dup_drop: 0,
            rx_frag_drop: 0,
        }
    }

    pub fn into_bus(self) -> B {
        self.bus
    }

    pub fn bus(&mut self) -> &mut B {
        &mut self.bus
    }

    pub fn chip(&self) -> &'static Chip {
        self.chip
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    pub fn begin(&mut self) {
        if self.state == DevState::Off {
            self.state = DevState::Starting;
            self.stage = Stage::Probe;
            self.sub = 0;
            self.rt = false;
            self.pend = None;
            self.wake = self.bus.ms();
        }
    }

    /// 막고 끝까지 켠다 (부팅 때 메인 코어가 한 번). 최대 30 초.
    pub fn start(&mut self) -> DevState {
        self.begin();
        self.in_start = true;
        let t0 = self.bus.ms();
        while self.state == DevState::Starting {
            if self.bus.ms().wrapping_sub(t0) > 30_000 {
                dnote!(self.bus, "IWL9.fail stage={:?} code={} why=start_timeout", self.stage, FAIL_TIMEOUT);
                self.state = DevState::Failed(FAIL_TIMEOUT);
                break;
            }
            let now = self.bus.ms();
            if (now.wrapping_sub(self.wake) as i32) < 0 {
                self.bus.delay_us(200);
                continue;
            }
            self.init_step();
            self.bus.delay_us(20);
        }
        self.in_start = false;
        self.state
    }

    /// 칩을 멈추고 돌려준다 (`_iwl_trans_pcie_stop_device` + `iwl_trans_pcie_op_mode_leave`: 8000 은 CSR 의 WAKE_ME 로 ME 에 알림)
    pub fn power_off(&mut self) {
        self.listen = false;
        if self.state == DevState::Off {
            return;
        }
        self.stop_dma();
        // `iwl_pcie_apm_stop(op_mode_leave)` 8000 갈래: 링크 절전 막기 → WAKE_ME + PCIE_OWNER_EN → 1 ms → 풀기 → 5 ms
        self.set_bit(c::CSR_DBG_LINK_PWR_MGMT, c::RESET_LINK_PWR_MGMT_DISABLED);
        self.set_bit(c::CSR_HW_IF_CONFIG, c::HW_IF_WAKE_ME | k::HW_IF_WAKE_ME_PCIE_OWNER_EN);
        self.bus.delay_us(1000);
        self.clr_bit(c::CSR_DBG_LINK_PWR_MGMT, c::RESET_LINK_PWR_MGMT_DISABLED);
        self.bus.delay_us(5000);
        self.apm_stop();
        self.bus.w32(c::CSR_INT_MASK, 0);
        self.bus.w32(c::CSR_INT, 0xFFFF_FFFF);
        self.state = DevState::Off;
    }

    fn fail(&mut self, code: i32, why: &str) {
        dnote!(self.bus, "IWL9.fail stage={:?} rt={} sub={} code={} why={}", self.stage, u8::from(self.rt), self.sub, code, why);
        let _ = why;
        self.state = DevState::Failed(code);
        // 실패하면 호스트는 같은 부팅에서 붙박이 드라이버로 넘어간다 — 칩 DMA(수신 표·송신 링)가 우리 메모리를 계속 가리키면 안 되므로 여기서 바로 멈춘다 (호스트의 `power_off` 와 겹쳐도 안전)
        if !self.stopping {
            self.stopping = true;
            self.stop_dma();
            self.stopping = false;
        }
    }

    fn after_ms(&mut self, ms: u32) {
        self.wake = self.bus.ms().wrapping_add(ms);
    }

    fn set_deadline(&mut self, ms: u32) {
        self.deadline = self.bus.ms().wrapping_add(ms);
    }

    fn past_deadline(&mut self) -> bool {
        (self.bus.ms().wrapping_sub(self.deadline) as i32) >= 0
    }

    // ------------------------------------------------------------ 레지스터
    fn set_bit(&mut self, r: u32, b: u32) {
        let v = self.bus.r32(r);
        self.bus.w32(r, v | b);
    }

    fn clr_bit(&mut self, r: u32, b: u32) {
        let v = self.bus.r32(r);
        self.bus.w32(r, v & !b);
    }

    fn poll_bits(&mut self, r: u32, mask: u32, want: u32, us: u32) -> bool {
        let mut t = 0;
        loop {
            if self.bus.r32(r) & mask == want {
                return true;
            }
            if t >= us {
                return false;
            }
            self.bus.delay_us(10);
            t += 10;
        }
    }

    /// NIC 접근 잡기 (`iwl_trans_pcie_grab_nic_access`: 비트 켜고 8000 집안은 2 µs 쉰 뒤 확인, 최대 15 ms)
    fn grab(&mut self) -> bool {
        self.set_bit(c::CSR_GP_CNTRL, c::GP_MAC_ACCESS_REQ);
        self.bus.delay_us(2);
        let ok = self.poll_bits(c::CSR_GP_CNTRL, c::GP_MAC_CLOCK_READY | c::GP_GOING_TO_SLEEP, c::GP_MAC_CLOCK_READY, 15_000);
        if !ok {
            if !self.hold {
                self.clr_bit(c::CSR_GP_CNTRL, c::GP_MAC_ACCESS_REQ);
            }
            dnote!(self.bus, "IWL9.nic res=fail why=grab gp={:#x}", self.bus.r32(c::CSR_GP_CNTRL));
        }
        ok
    }

    /// 놓기 — 명령을 보내는 중(`hold`)이면 깨워 둔 채로 (`apmg_wake_up_wa`)
    fn release(&mut self) {
        if !self.hold {
            self.clr_bit(c::CSR_GP_CNTRL, c::GP_MAC_ACCESS_REQ);
        }
    }

    fn prph_r(&mut self, reg: u32) -> u32 {
        if !self.grab() {
            return 0xFFFF_FFFF;
        }
        self.bus.w32(c::HBUS_TARG_PRPH_RADDR, c::prph_addr(reg));
        let v = self.bus.r32(c::HBUS_TARG_PRPH_RDAT);
        self.release();
        v
    }

    fn prph_w(&mut self, reg: u32, v: u32) {
        if !self.grab() {
            return;
        }
        self.bus.w32(c::HBUS_TARG_PRPH_WADDR, c::prph_addr(reg));
        self.bus.w32(c::HBUS_TARG_PRPH_WDAT, v);
        self.release();
    }

    fn prph_set(&mut self, reg: u32, b: u32) {
        let v = self.prph_r(reg);
        self.prph_w(reg, v | b);
    }

    fn prph_clr(&mut self, reg: u32, b: u32) {
        let v = self.prph_r(reg);
        self.prph_w(reg, v & !b);
    }

    fn sram_r(&mut self, addr: u32, out: &mut [u32]) {
        if !self.grab() {
            return;
        }
        self.bus.w32(c::HBUS_TARG_MEM_RADDR, addr);
        for w in out.iter_mut() {
            *w = self.bus.r32(c::HBUS_TARG_MEM_RDAT);
        }
        self.release();
    }

    fn sram_w(&mut self, addr: u32, vals: &[u32]) {
        if !self.grab() {
            return;
        }
        self.bus.w32(k::HBUS_TARG_MEM_WADDR, addr);
        for &v in vals {
            self.bus.w32(k::HBUS_TARG_MEM_WDAT, v);
        }
        self.release();
    }

    fn pa(&self, off: usize) -> u32 {
        self.bus.dma_addr(off)
    }

    fn set_hw_ready(&mut self) -> bool {
        self.set_bit(c::CSR_HW_IF_CONFIG, c::HW_IF_PCI_OWN_SET);
        let ok = self.poll_bits(c::CSR_HW_IF_CONFIG, c::HW_IF_PCI_OWN_SET, c::HW_IF_PCI_OWN_SET, 50);
        if ok {
            self.set_bit(c::CSR_MBOX_SET, c::MBOX_OS_ALIVE);
        }
        ok
    }

    fn go_prep(&mut self, next: Stage) {
        self.next = next;
        self.prep_n = 0;
        self.stage = Stage::Prep;
    }

    fn go_wait(&mut self, reg: u32, mask: u32, want: u32, ms: u32, why: &'static str, next: Stage) {
        self.wait_reg = reg;
        self.wait_mask = mask;
        self.wait_want = want;
        self.wait_why = why;
        self.next = next;
        self.set_deadline(ms);
        self.stage = Stage::WaitReg;
    }

    /// `iwl_trans_activate_nic`: INIT_DONE → (8000 은 2 µs) → MAC 시계 (최대 25 ms)
    fn go_activate(&mut self, next: Stage) {
        self.set_bit(c::CSR_GP_CNTRL, c::GP_INIT_DONE);
        self.bus.delay_us(2);
        self.go_wait(c::CSR_GP_CNTRL, c::GP_MAC_CLOCK_READY, c::GP_MAC_CLOCK_READY, 25, "clock", next);
    }

    /// 지속 비트 지우기 (`iwl_trans_pcie_clear_persistence_bit`, NIC 접근을 잡지 않는 읽기·쓰기). 못 지우면 실패로 끝내고 `false`
    fn clear_persistence(&mut self) -> bool {
        self.bus.w32(c::HBUS_TARG_PRPH_RADDR, c::prph_addr(k::HPM_DEBUG));
        let hpm = self.bus.r32(c::HBUS_TARG_PRPH_RDAT);
        if k::is_hw_error_value(hpm) || hpm & k::PERSISTENCE_BIT == 0 {
            return true;
        }
        self.bus.w32(c::HBUS_TARG_PRPH_RADDR, c::prph_addr(k::PREG_PRPH_WPROT_9000));
        let wp = self.bus.r32(c::HBUS_TARG_PRPH_RDAT);
        if wp & k::PREG_WFPM_ACCESS != 0 {
            dnote!(self.bus, "IWL9.persist res=fail why=wprot hpm={:#x} wprot={:#x}", hpm, wp);
            self.fail(FAIL_PERSIST, "persistence");
            return false;
        }
        self.bus.w32(c::HBUS_TARG_PRPH_WADDR, c::prph_addr(k::HPM_DEBUG));
        self.bus.w32(c::HBUS_TARG_PRPH_WDAT, hpm & !k::PERSISTENCE_BIT);
        dnote!(self.bus, "IWL9.persist res=cleared hpm={:#x}", hpm);
        true
    }

    fn sw_reset(&mut self, next: Stage) {
        self.set_bit(c::CSR_RESET, c::RESET_SW_RESET);
        self.after_ms(5);
        self.go_prep(next);
    }

    fn st_prep(&mut self) {
        if self.set_hw_ready() {
            self.stage = self.next;
            return;
        }
        if self.prep_n == 0 {
            self.set_bit(c::CSR_DBG_LINK_PWR_MGMT, c::RESET_LINK_PWR_MGMT_DISABLED);
            self.set_bit(c::CSR_HW_IF_CONFIG, c::HW_IF_WAKE_ME);
            self.set_deadline(1800);
            self.prep_n = 1;
            self.after_ms(1);
            return;
        }
        if self.past_deadline() {
            self.fail(FAIL_PREPARE, "prepare_card");
        } else {
            if self.prep_n.is_multiple_of(150) {
                self.set_bit(c::CSR_HW_IF_CONFIG, c::HW_IF_WAKE_ME);
            }
            self.prep_n += 1;
            self.after_ms(1);
        }
    }

    // ------------------------------------------------------------ 켜기 걸음
    fn init_step(&mut self) {
        if self.state != DevState::Starting {
            return;
        }
        let now = self.bus.ms();
        if self.fw_running {
            if self.check_fw_error() {
                return;
            }
            self.rx_poll(now);
        }
        match self.stage {
            Stage::Probe => {
                self.hw_rev = self.bus.r32(c::CSR_HW_REV);
                if self.hw_rev == 0xFFFF_FFFF || self.hw_rev == 0 {
                    self.fail(FAIL_NODEV, "hw_rev");
                    return;
                }
                // 펌웨어 고르기 (리눅스 `iwl_drv_get_fwname_pre`): 종류 칸 `(hw_rev & 0xFFF0) >> 4` 0x31 = PU, 0x32 = TH. 단계(step) 는 아래 4 비트, 9000 은 A(0) 를 거부한다
                let ty = (self.hw_rev & 0xFFF0) >> 4;
                let step = self.hw_rev & 0xF;
                let (pick, fname) = match ty {
                    0x31 => (self.file, self.chip.fw_files[0]),
                    0x32 => (self.file_th, self.chip.fw_files[1]),
                    _ => ("".as_bytes(), ""),
                };
                dnote!(self.bus, "IWL9.probe hw_rev={:#x} type={:#x} step={} chip={} fw={}", self.hw_rev, ty, step, self.chip.name, fname);
                // 리눅스 `iwl_request_firmware`: 9000 은 단계 B(1)·C(2) 만 허용. RF 는 JF(`CSR_HW_RFID_TYPE` 0x105=JF2 · 0x108=JF1)만 — 모르는 RF 는 칩을 더 만지지 않고 거부
                let rf = self.bus.r32(c::CSR_HW_RF_ID);
                let rf_type = (rf & 0x00FF_F000) >> 12;
                let why = if fname.is_empty() {
                    "hw_type"
                } else if step != 1 && step != 2 {
                    "step"
                } else if rf_type != 0x105 && rf_type != 0x108 {
                    "rf_type"
                } else {
                    ""
                };
                if !why.is_empty() {
                    dnote!(self.bus, "IWL9.probe res=fail why={} rf_id={:#x}", why, rf);
                    self.fail(FAIL_FWFILE, why);
                    return;
                }
                self.file = pick;
                self.fw_name = fname;
                self.go_prep(Stage::Firmware);
            }
            Stage::Prep => self.st_prep(),
            Stage::WaitReg => {
                if self.bus.r32(self.wait_reg) & self.wait_mask == self.wait_want {
                    self.stage = self.next;
                } else if self.past_deadline() {
                    let w = self.wait_why;
                    self.fail(FAIL_CLOCK, w);
                } else {
                    self.after_ms(1);
                }
            }
            Stage::Firmware => self.st_firmware(),
            Stage::StartHw => {
                if !self.clear_persistence() {
                    return;
                }
                self.apm_next = Stage::StartFw0;
                self.sw_reset(Stage::Apm0);
            }
            Stage::Apm0 => {
                // `iwl_pcie_apm_init` (8000 집안은 7000 의 L0S 나가기 시계 끔(`DIS_L0S_EXIT_TIMER`)이 없다)
                self.set_bit(c::CSR_GIO_CHICKEN_BITS, c::GIO_CHICKEN_L1A_NO_L0S_RX);
                self.set_bit(c::CSR_DBG_HPET_MEM, c::HPET_MEM_VAL);
                self.set_bit(c::CSR_HW_IF_CONFIG, c::HW_IF_HAP_WAKE);
                self.set_bit(c::CSR_GIO, c::GIO_L0S_DISABLED);
                self.go_activate(Stage::Apm1);
            }
            Stage::Apm1 => {
                // APMG 는 8000 집안에 없다 (`apmg_not_supported`): DMA 시계·L1-Active·RF-kill 끼어들기 지우기를 하지 않는다
                if self.apm_next == Stage::StartFw0 {
                    self.bus.w32(c::CSR_INT_MASK, c::INT_RF_KILL);
                    let rf_on = self.bus.r32(c::CSR_GP_CNTRL) & c::GP_HW_RF_KILL_SW != 0;
                    dnote!(self.bus, "IWL9.start_hw res=ok rt={} rfkill={}", u8::from(self.rt), u8::from(!rf_on));
                }
                self.stage = self.apm_next;
            }
            Stage::StartFw0 => self.go_prep(Stage::StartFw1),
            Stage::StartFw1 => {
                // `iwl_trans_pcie_start_fw`: 인터럽트 끄고 지우기 → RF·명령 막힘 비트 → NIC 초기화(APM 다시)
                self.bus.w32(c::CSR_INT_MASK, 0);
                self.bus.w32(c::CSR_INT, 0xFFFF_FFFF);
                self.bus.w32(c::CSR_FH_INT_STATUS, 0xFFFF_FFFF);
                self.bus.w32(c::CSR_GP1_CLR, c::GP1_SW_BIT_RFKILL);
                self.bus.w32(c::CSR_GP1_CLR, c::GP1_CMD_BLOCKED);
                self.bus.w32(c::CSR_INT, 0xFFFF_FFFF);
                self.apm_next = Stage::FwNic;
                self.stage = Stage::Apm0;
            }
            Stage::FwNic => self.st_fw_nic(),
            Stage::FwLoad => self.st_fw_load(now),
            Stage::AliveWait => {
                if self.got_alive {
                    let a = self.alive;
                    dnote!(
                        self.bus,
                        "IWL9.alive res={} rt={} status={:#06x} len={} ver={}.{} lmac_err={:#x} scd={:#x} chunks={} miss={}",
                        if a.status == c::ALIVE_OK { "ok" } else { "fail" },
                        u8::from(self.rt),
                        a.status,
                        a.len,
                        a.major,
                        a.minor,
                        a.lmac_err,
                        a.scd_base,
                        self.chunks,
                        self.chunk_miss
                    );
                    if a.status != c::ALIVE_OK {
                        self.fail(FAIL_ALIVE, "status");
                        return;
                    }
                    self.tx_start();
                    self.stage = Stage::Init;
                    self.sub = 0;
                    self.deadline = 0;
                } else if self.past_deadline() {
                    dnote!(self.bus, "IWL9.alive res=fail why=timeout rt={} int={:#x} rx_read={} notifs={}", u8::from(self.rt), self.bus.r32(c::CSR_INT), self.rx_read, self.rx_notifs);
                    self.fail(FAIL_ALIVE, "timeout");
                } else {
                    self.after_ms(1);
                }
            }
            Stage::Init => {
                if self.rt {
                    self.st_rt(now);
                } else {
                    self.st_init(now);
                }
            }
            Stage::Stop => {
                if self.sub == 0 {
                    // INIT 펌웨어 끝 → 칩 멈춤 (본 펌웨어는 처음부터 다시 싣는다)
                    self.fw_running = false;
                    self.pend = None;
                    self.stop_dma();
                    self.set_bit(c::CSR_RESET, c::RESET_STOP_MASTER);
                    let _ = self.poll_bits(c::CSR_RESET, c::RESET_MASTER_DISABLED, c::RESET_MASTER_DISABLED, 100);
                    self.set_bit(c::CSR_RESET, c::RESET_SW_RESET);
                    self.sub = 1;
                    self.after_ms(5);
                } else {
                    self.clr_bit(c::CSR_GP_CNTRL, c::GP_INIT_DONE);
                    self.bus.w32(c::CSR_INT_MASK, 0);
                    self.bus.w32(c::CSR_INT, 0xFFFF_FFFF);
                    self.rt = true;
                    self.sub = 0;
                    self.stage = Stage::StartHw;
                }
            }
            Stage::Done => {}
        }
    }

    fn st_firmware(&mut self) {
        let name = self.fw_name;
        if self.file.is_empty() {
            dnote!(self.bus, "IWL9.fw res=fail why=missing name={}", name);
            self.fail(FAIL_FWFILE, "missing");
            return;
        }
        match fw::parse_8000(self.file) {
            Ok(im) => {
                let sum = |a: &[fw::Sec]| a.iter().map(|s| s.len as usize).sum::<usize>();
                dnote!(
                    self.bus,
                    "IWL9.fw res=ok name={} bytes={} ver={} rt_cpu1={}/{} rt_cpu2={}/{} rt_paging={}/{} paging_size={} init_cpu1={}/{} init_cpu2={}/{} cpus={} scan_ch={} phy_sku={:#x} calib_rt={:#x}/{:#x} calib_init={:#x}/{:#x}",
                    name,
                    self.file.len(),
                    im.ver,
                    im.n_lmac,
                    sum(&im.lmac[..im.n_lmac]),
                    im.n_umac,
                    sum(&im.umac[..im.n_umac]),
                    im.n_paging,
                    sum(&im.paging[..im.n_paging]),
                    im.paging_size,
                    im.n_init,
                    sum(&im.init[..im.n_init]),
                    im.n_init2,
                    sum(&im.init2[..im.n_init2]),
                    im.n_cpu,
                    im.n_scan_channels,
                    im.phy_sku,
                    im.calib[0].0,
                    im.calib[0].1,
                    im.calib[1].0,
                    im.calib[1].1
                );
                dnote!(self.bus, "IWL9.fw caps lar={} dqa={} umac_scan={} api_sta_type={} api_mcc_v2={}", u8::from(im.has_capa(fw::CAPA_LAR_SUPPORT)), u8::from(im.has_capa(fw::CAPA_DQA_SUPPORT)), u8::from(im.has_capa(fw::CAPA_UMAC_SCAN)), u8::from(im.has_api(30)), u8::from(im.has_api(9)));
                // 8000 집안은 CPU 둘 (`num_of_cpus` = 2) 이고 CPU2 조각이 있어야 보안 부팅이 끝난다
                // 켜기용(INIT) 이미지는 CPU 가름표가 없을 수도 있다 (진짜 9000-46 파일: 9 조각 모두 CPU1 묶음, 리눅스도 그대로 CPU1 쪽에서 모두 싣고 CPU2 쪽은 비운 채 0xFFFFFFFF 만 쓴다)
                if im.n_cpu < 2 || im.n_umac == 0 {
                    self.fail(FAIL_FWFILE, "not_dual_cpu");
                    return;
                }
                // 페이징 (본 펌웨어): TLV 크기가 4 KiB 의 배수이고 덩이 수가 DMA 자리 안, 조각은 CSS + 데이터
                if im.paging_size != 0 {
                    let ok = k::paging_shape(im.paging_size).is_some_and(|(b, _)| b <= PG_MAX_BLOCKS) && im.n_paging >= 2 && im.paging[0].len as usize <= k::PAGE_SIZE && im.paging[1].len == im.paging_size;
                    if !ok {
                        dnote!(self.bus, "IWL9.fw res=fail why=paging_shape paging_size={} secs={}", im.paging_size, im.n_paging);
                        self.fail(FAIL_FWFILE, "paging_shape");
                        return;
                    }
                }
                if self.bus.dma_size() < DMA_NEED {
                    self.fail(FAIL_DMA, "dma_small");
                    return;
                }
                self.img = im;
                let (t, r) = (im.tx_ant(), im.rx_ant());
                self.fw_tx_ant = if t == 0 { 1 } else { t };
                self.fw_rx_ant = if r == 0 { 1 } else { r };
                self.tx_ant = self.fw_tx_ant;
                self.rx_ant = self.fw_rx_ant;
                self.rt = false;
                self.stage = Stage::StartHw;
            }
            Err(e) => {
                dnote!(self.bus, "IWL9.fw res=fail why=parse err={:?} name={}", e, name);
                let _ = e;
                self.fail(FAIL_FWFILE, "parse");
            }
        }
    }

    /// `iwl_pcie_nic_init`: (전원 `iwl_pcie_set_pwr` 은 8000 에서 하지 않는다) → NIC 설정 → 수신 → 송신 → 그림자 레지스터 → 펌웨어 싣기 준비
    fn st_fw_nic(&mut self) {
        // `iwl_mvm_nic_config`: MAC 단계 · PHY 종류·단계·대시. 8000 집안은 RADIO_SI 를 켜지 않는다 (마스크에는 있어 지워진다)
        let phy = self.img.phy_sku;
        let mut val = self.hw_rev & c::HW_IF_MSK_MAC_STEP_DASH;
        val |= (phy & 3) << 10 | ((phy >> 2) & 3) << 14 | ((phy >> 4) & 3) << 12;
        let mask = c::HW_IF_MSK_MAC_STEP_DASH | c::HW_IF_MSK_PHY_TYPE | c::HW_IF_MSK_PHY_STEP | c::HW_IF_MSK_PHY_DASH | c::HW_IF_BIT_RADIO_SI | c::HW_IF_BIT_MAC_SI;
        let cur = self.bus.r32(c::CSR_HW_IF_CONFIG);
        self.bus.w32(c::CSR_HW_IF_CONFIG, (cur & !mask) | val);
        self.rx_init();
        self.tx_init();
        self.set_bit(c::CSR_MAC_SHADOW_REG_CTRL, 0x800F_FFFF);
        // 펌웨어 싣기 끼어들기만 (`iwl_enable_fw_load_int`) · RF 비트 두 번
        self.bus.w32(c::CSR_INT_MASK, k::INT_FH_TX);
        self.bus.w32(c::CSR_GP1_CLR, c::GP1_SW_BIT_RFKILL);
        self.bus.w32(c::CSR_GP1_CLR, c::GP1_SW_BIT_RFKILL);
        self.pg_done = false;
        self.pg_blocks = 0;
        self.scan_cfg_done = false;
        self.sec_i = 0;
        self.sec_off = 0;
        self.cpu = 1;
        self.sec_num = 1;
        self.load_pre = false;
        self.chunk_busy = false;
        self.chunks = 0;
        self.chunk_miss = 0;
        self.got_alive = false;
        self.init_done = false;
        self.stage = Stage::FwLoad;
    }

    /// 수신 (`iwl_pcie_rx_init` → `iwl_pcie_rx_hw_init`): 빈 칸 256 개 모두 버퍼 i, 쓰기 자리 248
    fn rx_init(&mut self) {
        // 빈 칸 표: 버퍼 i (vid = i + 1) 를 처음부터 모두 맡긴다 (`iwl_pcie_rxq_restock`). 나머지 칸은 0
        let mut tbl = [0u8; RXQ_SIZE * 8];
        for (i, e) in tbl.as_chunks_mut::<8>().0.iter_mut().take(RXN).enumerate() {
            e.copy_from_slice(&k::rfh_free_entry(u64::from(self.pa(D_RXB + i * RB_SIZE)), (i + 1) as u16).to_le_bytes());
        }
        self.bus.dma_write(D_RBD, &tbl);
        self.bus.dma_write(D_URB, &[0u8; RXQ_SIZE * 4]);
        self.bus.dma_write(D_STTS, &[0u8; 16]);
        self.bus.fence();
        let (fr, ur, st) = (u64::from(self.pa(D_RBD)), u64::from(self.pa(D_URB)), u64::from(self.pa(D_STTS)));
        if self.grab() {
            // `iwl_pcie_rx_mq_hw_init`: DMA 멈춤 → 큐 끔 → 표 주소 · 상태 주소 · 색인 0 → DMA 켬 → 스누프·덩이 → 큐 켬
            self.prph_nw(k::RFH_RXF_DMA_CFG, 0);
            self.prph_nw(k::RFH_RXF_RXQ_ACTIVE, 0);
            self.prph_nw64(k::rfh_frbdcb_ba(0), fr);
            self.prph_nw64(k::rfh_urbdcb_ba(0), ur);
            self.prph_nw64(k::rfh_urbd_stts(0), st);
            self.prph_nw(k::rfh_frbdcb_widx(0), 0);
            self.prph_nw(k::rfh_frbdcb_ridx(0), 0);
            self.prph_nw(k::rfh_urbdcb_widx(0), 0);
            self.prph_nw(k::RFH_RXF_DMA_CFG, k::RFH_RXF_DMA_CFG_VAL);
            self.prph_nw(k::RFH_GEN_CFG, k::rfh_gen_cfg(self.chip.integrated));
            self.prph_nw(k::RFH_RXF_RXQ_ACTIVE, 1 | 1 << 16);
            self.release();
        }
        self.bus.w8(c::CSR_INT_COALESCING, c::INT_TIMEOUT_DEF);
        self.rx_read = 0;
        self.rx_wptr = RXN as u32;
        self.rx_posted = [u64::MAX; RXN / 64];
        self.bus.w32(k::rfh_frbdcb_widx_trg(0), self.rx_wptr & !7);
    }

    /// NIC 접근을 잡은 채로 쓰는 프리퍼럴 쓰기 (`iwl_write_prph_no_grab`)
    fn prph_nw(&mut self, reg: u32, v: u32) {
        self.bus.w32(c::HBUS_TARG_PRPH_WADDR, c::prph_addr(reg));
        self.bus.w32(c::HBUS_TARG_PRPH_WDAT, v);
    }

    /// 64 비트 프리퍼럴 쓰기: 아래 낱말 `reg`, 위 낱말 `reg + 4` (`iwl_write_prph64_no_grab`)
    fn prph_nw64(&mut self, reg: u32, v: u64) {
        self.prph_nw(reg, v as u32);
        self.prph_nw(reg + 4, (v >> 32) as u32);
    }

    /// 송신 (`iwl_pcie_tx_init`): FIFO 끔 → keep-warm → 31 큐 링 바닥 → 스케줄러 자동 켜기·31 큐
    fn tx_init(&mut self) {
        self.bus.dma_write(D_KW, &[0u8; 4096]);
        self.bus.dma_write(D_BC, &[0u8; k::BC_TBL_BYTES]);
        for base in [D_CMDQ, D_TXQ, D_DUMMY] {
            self.bus.dma_write(base, &[0u8; RING as usize * k::TFD_SIZE]);
        }
        self.bus.fence();
        self.prph_w(k::SCD_TXFACT, 0);
        let kw = self.pa(D_KW) >> 4;
        let mut rings = [0u32; k::N_QUEUES as usize];
        for (q, r) in rings.iter_mut().enumerate() {
            let off = match q as u16 {
                k::Q_CMD => D_CMDQ,
                k::Q_MGMT => D_TXQ,
                _ => D_DUMMY,
            };
            *r = self.pa(off) >> 8;
        }
        if self.grab() {
            self.bus.w32(k::FH_KW_MEM_ADDR, kw);
            for (q, &r) in rings.iter().enumerate() {
                self.bus.w32(k::fh_cbbc(q as u32), r);
            }
            self.release();
        }
        self.prph_set(k::SCD_GP_CTRL, k::SCD_GP_AUTO_ACTIVE | k::SCD_GP_31_QUEUES);
        self.cmd_wp = 0;
        self.cmd_rp = 0;
        self.tx_wp = 0;
        self.tx_rp = 0;
        self.tx_live = false;
    }

    /// 펌웨어 조각 싣기, 8000 집안 보안 부팅 (`iwl_pcie_load_given_ucode_8000` → `iwl_pcie_load_cpu_sections_8000` → `iwl_pcie_load_section` →
    /// `iwl_pcie_load_firmware_chunk_fh`): 앞 일(`WFPM_GP2`·CPU 리셋 풀기) → CPU1 조각들(조각마다 상태 비트) → `0xFFFF` → CPU2 조각들 → `0xFFFFFFFF`.
    /// 한 걸음에 한 덩이(≤ 128 KiB)만 보낸다.
    fn st_fw_load(&mut self, now: u32) {
        if !self.load_pre {
            // 싣기 앞 일: `WFPM_GP2` 는 디버그용 기록 자리 (읽어 로그, 0x01010101 로 채움), 그다음 CPU 리셋 풀기 (보안 ROM 이 조각을 받을 준비)
            let gp2 = self.prph_r(k::WFPM_GP2);
            self.prph_w(k::WFPM_GP2, k::WFPM_GP2_INIT);
            self.prph_w(k::RELEASE_CPU_RESET, k::RELEASE_CPU_RESET_BIT);
            dnote!(self.bus, "IWL9.fwload start rt={} cpu1_secs={} cpu2_secs={} gp2_was={:#x}", u8::from(self.rt), self.cpu_secs(1).len(), self.cpu_secs(2).len(), gp2);
            self.load_pre = true;
            self.load_t0 = now;
            return;
        }
        if self.chunk_busy {
            let int = self.bus.r32(c::CSR_INT);
            let waited = now.wrapping_sub(self.chunk_t0);
            if int & k::INT_FH_TX == 0 && waited < CHUNK_FALLBACK_MS {
                self.after_ms(0);
                return;
            }
            if int & k::INT_FH_TX != 0 {
                self.bus.w32(c::CSR_INT, k::INT_FH_TX);
                self.bus.w32(c::CSR_FH_INT_STATUS, k::FH_INT_TX_MASK);
            } else {
                self.chunk_miss += 1;
                dnote!(self.bus, "IWL9.fwload int=miss cpu={} sec={} off={:#x} waited={} tssr={:#x}", self.cpu, self.sec_i, self.sec_off, waited, self.bus.r32(k::FH_TSSR_TX_STATUS));
            }
            if self.chunk_ext {
                self.prph_clr(k::LMPM_CHICK, 1);
            }
            self.chunk_busy = false;
            let len = self.cpu_secs(self.cpu).get(self.sec_i).map_or(0, |s| s.len as usize);
            self.sec_off += FW_CHUNK;
            if self.sec_off >= len {
                // 조각 하나 끝: 상태에 이 조각의 비트를 켠다 (`FH_UCODE_LOAD_STATUS`, 직접 읽고 쓰기)
                let shift = if self.cpu == 1 { 0 } else { 16 };
                let v = self.bus.r32(k::FH_UCODE_LOAD_STATUS) | self.sec_num << shift;
                self.bus.w32(k::FH_UCODE_LOAD_STATUS, v);
                dnote!(self.bus, "IWL9.fwload sec_done cpu={} sec={} status={:#x}", self.cpu, self.sec_i, v);
                self.sec_num = (self.sec_num << 1) | 1;
                self.sec_i += 1;
                self.sec_off = 0;
            }
        }
        let secs = self.cpu_secs(self.cpu);
        let Some(&s) = secs.get(self.sec_i) else {
            // 이 CPU 의 조각이 끝 (`iwl_enable_interrupts` 는 부르지 않는다 — 이 드라이버는 CSR_INT 를 읽어 보고 끼어들기를 켜지 않는다)
            let (cpu, n) = (self.cpu, secs.len());
            let done = if cpu == 1 { 0xFFFF } else { 0xFFFF_FFFF };
            self.bus.w32(k::FH_UCODE_LOAD_STATUS, done);
            dnote!(self.bus, "IWL9.fwload cpu_done cpu={} secs={} status={:#x}", cpu, n, done);
            if cpu == 1 {
                self.cpu = 2;
                self.sec_i = 0;
                self.sec_off = 0;
                self.sec_num = 1;
                return;
            }
            // 다 실었다. 7000 과 달리 `CSR_RESET = 0` 은 하지 않는다 (CPU 리셋은 싣기 앞에서 풀었다)
            dnote!(self.bus, "IWL9.fwload res=ok rt={} chunks={} miss={} ms={}", u8::from(self.rt), self.chunks, self.chunk_miss, now.wrapping_sub(self.load_t0));
            self.bus.w32(c::CSR_INT_MASK, 0);
            self.fw_running = true;
            self.got_alive = false;
            self.set_deadline(ALIVE_TIMEOUT_MS);
            self.stage = Stage::AliveWait;
            return;
        };
        if s.len == 0 {
            // 길이 0 조각: DMA 도 50 ms 기다림도 없이 건너뛰고 상태 비트만 처리 (리눅스와 같게)
            let shift = if self.cpu == 1 { 0 } else { 16 };
            let v = self.bus.r32(k::FH_UCODE_LOAD_STATUS) | self.sec_num << shift;
            self.bus.w32(k::FH_UCODE_LOAD_STATUS, v);
            dnote!(self.bus, "IWL9.fwload sec_empty cpu={} sec={} status={:#x}", self.cpu, self.sec_i, v);
            self.sec_num = (self.sec_num << 1) | 1;
            self.sec_i += 1;
            self.sec_off = 0;
            return;
        }
        let n = (s.len as usize - self.sec_off).min(FW_CHUNK);
        let a = s.off as usize + self.sec_off;
        let Some(d) = self.file.get(a..a + n) else {
            self.fail(FAIL_FWFILE, "section_range");
            return;
        };
        self.bus.dma_write(D_FWB, d);
        self.bus.fence();
        let dst = s.addr + self.sec_off as u32;
        self.chunk_ext = (k::FW_MEM_EXT_START..=k::FW_MEM_EXT_END).contains(&dst);
        if self.chunk_ext {
            self.prph_set(k::LMPM_CHICK, 1);
        }
        let pa = self.pa(D_FWB);
        if !self.grab() {
            self.fail(FAIL_CLOCK, "fwload_grab");
            return;
        }
        self.bus.w32(k::fh_tx_config(k::FH_SRVC_CHNL), 0);
        self.bus.w32(k::FH_SRVC_SRAM_ADDR, dst);
        self.bus.w32(k::FH_TFDIB_CTRL0, pa);
        self.bus.w32(k::FH_TFDIB_CTRL1, n as u32);
        self.bus.w32(k::FH_TX_BUF_STS, k::FH_TX_BUF_STS_VAL);
        self.bus.w32(k::fh_tx_config(k::FH_SRVC_CHNL), k::FH_TX_CONFIG_LOAD);
        self.release();
        self.chunk_busy = true;
        self.chunk_t0 = self.bus.ms();
        self.chunks += 1;
    }

    /// 이번 펌웨어(INIT 또는 RT)의 CPU `cpu`(1·2) 조각들 — 페이징 조각은 싣지 않는다 (RT 는 [`Self::st_paging`])
    fn cpu_secs(&self, cpu: u8) -> &[fw::Sec] {
        match (self.rt, cpu) {
            (false, 1) => &self.img.init[..self.img.n_init],
            (false, _) => &self.img.init2[..self.img.n_init2],
            (true, 1) => &self.img.lmac[..self.img.n_lmac],
            (true, _) => &self.img.umac[..self.img.n_umac],
        }
    }

    /// ALIVE 뒤 스케줄러 (`iwl_pcie_tx_start`): SRAM 문맥 지우기 → 바이트 수 표 → 명령 큐(0, FIFO 7) 켜기 → FIFO·DMA 채널.
    /// 7000 과 다른 점: 끝의 L1-Active 켜기(APMG)가 8000 에는 없다 (`device_family < 8000` 만).
    fn tx_start(&mut self) {
        let base = self.prph_r(k::SCD_SRAM_BASE);
        self.sram_w(base + k::SCD_CTX_OFF, &[0u32; k::SCD_CLEAR_DWORDS]);
        let bc = self.pa(D_BC) >> 10;
        self.prph_w(k::SCD_DRAM_BASE, bc);
        self.prph_w(k::SCD_EN_CTRL, 0);
        self.prph_w(k::scd_status(0), k::SCD_INACTIVE);
        self.prph_clr(k::SCD_AGGR_SEL, 1);
        if self.grab() {
            self.bus.w32(c::HBUS_TARG_WRPTR, 0);
            self.release();
        }
        self.prph_w(k::scd_rdptr(0), 0);
        self.sram_w(base + k::SCD_CTX_OFF, &[0, k::SCD_CTX2_64]);
        self.prph_w(k::scd_status(0), k::SCD_CMDQ_STATUS);
        self.prph_w(k::SCD_EN_CTRL, 1);
        self.prph_w(k::SCD_TXFACT, 0xFF);
        if self.grab() {
            for ch in 0..8 {
                self.bus.w32(k::fh_tx_config(ch), k::FH_TX_CONFIG_RUN);
            }
            let v = self.bus.r32(k::FH_TX_CHICKEN_BITS);
            self.bus.w32(k::FH_TX_CHICKEN_BITS, v | k::FH_TX_CHICKEN_SCD_AUTO_RETRY_EN);
            self.release();
        }
        self.cmd_wp = 0;
        self.cmd_rp = 0;
        dnote!(self.bus, "IWL9.txstart scd_base={:#x} alive_scd={:#x}", base, self.alive.scd_base);
    }

    /// DMA 멈춤 (`iwl_pcie_tx_stop` · `iwl_pcie_rx_stop` · DMA 시계 끔)
    fn stop_dma(&mut self) {
        self.bus.w32(c::CSR_INT_MASK, 0);
        self.bus.w32(c::CSR_INT, 0xFFFF_FFFF);
        self.bus.w32(c::CSR_FH_INT_STATUS, 0xFFFF_FFFF);
        self.bus.w32(k::CSR_DRAM_INT_TBL, 0);
        self.prph_w(k::SCD_TXFACT, 0);
        if self.grab() {
            for ch in 0..8 {
                self.bus.w32(k::fh_tx_config(ch), 0);
            }
            let ok = self.poll_bits(k::FH_TSSR_TX_STATUS, 0x00FF_0000, 0x00FF_0000, 5000);
            // `iwl_pcie_rx_stop` (다중 큐): RFH DMA 끄고 RFH_GEN_STATUS 의 쉼 비트를 최대 1 ms 기다린다
            self.prph_nw(k::RFH_RXF_DMA_CFG, 0);
            let mut rok = false;
            for _ in 0..100 {
                self.bus.w32(c::HBUS_TARG_PRPH_RADDR, c::prph_addr(k::RFH_GEN_STATUS));
                if self.bus.r32(c::HBUS_TARG_PRPH_RDAT) & k::RXF_DMA_IDLE != 0 {
                    rok = true;
                    break;
                }
                self.bus.delay_us(10);
            }
            if !ok || !rok {
                dnote!(self.bus, "IWL9.stop tx_idle={} rx_idle={}", u8::from(ok), u8::from(rok));
            }
            self.release();
        }
        self.hold = false;
        self.clr_bit(c::CSR_GP_CNTRL, c::GP_MAC_ACCESS_REQ);
        self.tx_live = false;
    }

    /// `iwl_pcie_apm_stop`: 버스 주인 멈춤 → SW 리셋 → INIT_DONE 끔
    fn apm_stop(&mut self) {
        self.set_bit(c::CSR_RESET, c::RESET_STOP_MASTER);
        let _ = self.poll_bits(c::CSR_RESET, c::RESET_MASTER_DISABLED, c::RESET_MASTER_DISABLED, 100);
        self.set_bit(c::CSR_RESET, c::RESET_SW_RESET);
        self.bus.delay_us(5000);
        self.clr_bit(c::CSR_GP_CNTRL, c::GP_INIT_DONE);
    }

    fn check_fw_error(&mut self) -> bool {
        let int = self.bus.r32(c::CSR_INT);
        self.last_int = int;
        if int == 0xFFFF_FFFF || int & (c::INT_SW_ERR | c::INT_HW_ERR) == 0 {
            return false;
        }
        if !self.err_logged {
            self.err_logged = true;
            let a = self.alive.lmac_err;
            let mut l = [0u32; 32];
            if a != 0 {
                self.sram_r(a, &mut l);
            }
            dnote!(self.bus, "IWL9.fwerr int={:#x} rt={} stage={:?} sub={} ptr={:#x} last_cmd={:#06x}", int, u8::from(self.rt), self.stage, self.sub, a, self.pend.map_or(0, |p| p.id));
            // `iwl_error_event_table`: valid · error_id · trm0 · trm1 · blink2 · ilink1 · ilink2 · data1 · data2 · data3 · bcon_time · tsf_lo · tsf_hi · gp1 · gp2 · … · hcmd(23) · isr0~4 · last_cmd_id(29)
            dnote!(self.bus, "IWL9.fwerr valid={:#x} id={:#x} trm0={:#x} trm1={:#x} blink2={:#x} ilink1={:#x} ilink2={:#x}", l[0], l[1], l[2], l[3], l[4], l[5], l[6]);
            dnote!(self.bus, "IWL9.fwerr data1={:#x} data2={:#x} data3={:#x} gp1={:#x} gp2={:#x} hcmd={:#x} isr0={:#x} last={:#x}", l[7], l[8], l[9], l[13], l[14], l[23], l[24], l[29]);
            let _ = (l, int, a);
        }
        self.fail(FAIL_FWERR, "fw_error");
        true
    }

    // ------------------------------------------------------------ 명령
    /// 명령 하나 (리눅스 `iwl_pcie_enqueue_hcmd`): 묶음 0 은 4 바이트 머리. TFD 는 링 칸 `wp`(0..255), 버퍼는 `wp % 32`.
    fn send(&mut self, who: Own, id: u16, data: &[u8]) -> bool {
        let hl = if id >> 8 == 0 { 4 } else { 8 };
        let total = hl + data.len();
        if self.pend.is_some() || total > CMD_SLOT {
            return false;
        }
        let wp = self.cmd_wp;
        let slot = D_CMD_BUF + (usize::from(wp) % CMD_WIN) * CMD_SLOT;
        let mut h = [0u8; 8];
        let _ = k::cmd_hdr(&mut h, id, wp, data.len() as u16, 0);
        self.bus.dma_write(slot, &h[..hl]);
        self.bus.dma_write(slot + hl, data);
        let a = self.pa(slot);
        let mut t = [0u8; k::TFD_SIZE];
        if total > k::FIRST_TB {
            k::tfd(&mut t, &[(a, k::FIRST_TB as u16), (a + k::FIRST_TB as u32, (total - k::FIRST_TB) as u16)]);
        } else {
            k::tfd(&mut t, &[(a, total as u16)]);
        }
        self.bus.dma_write(D_CMDQ + usize::from(wp) * k::TFD_SIZE, &t);
        self.bus.fence();
        // `apmg_wake_up_wa`: 명령 큐가 빌 때까지 MAC 을 깨워 둔다
        if !self.hold {
            if !self.grab() {
                return false;
            }
            self.hold = true;
        }
        self.cmd_wp = (wp + 1) % RING;
        self.bus.w32(c::HBUS_TARG_WRPTR, u32::from(self.cmd_wp));
        let now = self.bus.ms();
        dnote!(self.bus, "IWL9.cmd id={:#06x} len={} seq={}", id, data.len(), wp);
        self.pend = Some(Pend { seq: wp, id, who, t0: now, done: false });
        true
    }

    fn gate(&mut self, who: Own, now: u32) -> Gate {
        match self.pend {
            None => Gate::Go,
            Some(p) if p.who != who => Gate::Wait,
            Some(p) if p.done => {
                self.pend = None;
                Gate::Go
            }
            Some(p) if now.wrapping_sub(p.t0) > CMD_TIMEOUT_MS => {
                self.pend = None;
                self.hold = false;
                self.release();
                Gate::Timeout(p.id)
            }
            Some(_) => Gate::Wait,
        }
    }

    fn init_gate(&mut self, now: u32) -> bool {
        match self.gate(Own::Init, now) {
            Gate::Go => true,
            Gate::Wait => {
                self.after_ms(1);
                false
            }
            Gate::Timeout(id) => {
                dnote!(self.bus, "IWL9.cmd res=fail id={:#06x} why=timeout rt={} sub={}", id, u8::from(self.rt), self.sub);
                let _ = id;
                self.fail(FAIL_CMD, "init_cmd");
                false
            }
        }
    }

    /// 켜기용(INIT) 펌웨어 (`iwl_run_init_mvm_ucode`, 8000 갈래): NVM(구역 SW·REGULATORY·HW·MAC_OVERRIDE·PHY_SKU) → TX_ANT → PHY_CFG(INIT 보정) → INIT_COMPLETE 까지 PHY DB 모으기.
    /// 7000 과 달리 BT 설정은 보내지 않는다 (`device_family < 8000` 만 `iwl_mvm_send_bt_init_conf`).
    fn st_init(&mut self, now: u32) {
        if !self.init_gate(now) {
            return;
        }
        let mut b = [0u8; 64];
        match self.sub {
            // NVM 읽기 시작
            0 => {
                self.nvm8 = k::Nvm8::default();
                self.nvm_i = 0;
                self.nvm_off = 0;
                self.sub = 1;
            }
            // 구역 `NVM_SECS[nvm_i]` 의 `nvm_off` 자리부터 한 덩이 (`iwl_nvm_read_chunk`)
            1 => {
                let n = k::nvm_read(&mut b, k::NVM_SECS[self.nvm_i], self.nvm_off, k::NVM_CHUNK);
                if self.send(Own::Init, k::C_NVM_ACCESS, &b[..n]) {
                    self.sub = 2;
                } else {
                    self.after_ms(1);
                }
            }
            // 응답: 데이터면 모으고, 꽉 찼으면 같은 구역 다음 덩이, 아니면 다음 구역
            2 => {
                let sec = k::NVM_SECS[self.nvm_i];
                let mut next_sec = true;
                match k::nvm_chunk(&self.rsp[..self.rsp_len], self.nvm_off, k::NVM_CHUNK) {
                    Ok(k::NvmChunk::Data(n)) => {
                        let n = usize::from(n);
                        self.nvm8.feed(sec, usize::from(self.nvm_off), &self.rsp[8..8 + n]);
                        self.nvm_off += n as u16;
                        if n == usize::from(k::NVM_CHUNK) {
                            next_sec = false;
                        }
                    }
                    Ok(k::NvmChunk::End) => {}
                    Ok(k::NvmChunk::Absent) => {
                        // 구역이 없다 — 리눅스는 -ENODATA 로 이 구역을 버린다
                        self.nvm8.drop_section(sec);
                        dnote!(self.bus, "IWL9.nvm section={} res=absent", sec);
                        self.nvm_off = 0;
                    }
                    Err(_) => {
                        dnote!(self.bus, "IWL9.nvm res=fail section={} off={} rsp_len={} head={:02x?}", sec, self.nvm_off, self.rsp_len, &self.rsp[..self.rsp_len.min(8)]);
                        self.fail(FAIL_NVM, "nvm_chunk");
                        return;
                    }
                }
                if next_sec {
                    if self.nvm8.has(sec) {
                        dnote!(self.bus, "IWL9.nvm section={} bytes={}", sec, self.nvm_off);
                    }
                    self.nvm_i += 1;
                    self.nvm_off = 0;
                    self.sub = if self.nvm_i < k::NVM_SECS.len() { 1 } else { 3 };
                } else {
                    self.sub = 1;
                }
            }
            // NVM 해석 (`iwl_parse_nvm_sections` → `iwl_parse_nvm_data`) → TX_ANT
            3 => {
                if !self.nvm8.complete() {
                    dnote!(self.bus, "IWL9.nvm res=fail why=missing_sections have={:#06x} (SW=1 REG=3 HW=10 MAO=11 SKU=12)", self.nvm8.present);
                    self.fail(FAIL_NVM, "nvm_missing");
                    return;
                }
                // MAC: MAC_OVERRIDE(쓸 수 있으면) → 없으면 OTP (`WFMP_MAC_ADDR_0/1`) — `iwl_set_hw_address_family_8000`
                // 9000 집안은 CSR 에서 먼저 읽는다 (`iwl_set_hw_address_from_csr`: STRAP(제조사가 구운 값)이 올바르면 그것, 아니면 OTP). **대조 못 함**: 이 리눅스 사본에 `cfg/9000.c` 가 없어 "9000 이 `mac_addr_from_csr` = 0x380 을 쓴다" 는 기억에 기댄다 — 둘 다 비면 아래 NVM 순서로 넘어간다
                let csr = {
                    let mut m = k::wfmp_mac(self.bus.r32(k::CSR_MAC_ADDR0_STRAP), self.bus.r32(k::CSR_MAC_ADDR1_STRAP));
                    let mut src = "csr_strap";
                    if !c::mac_valid(&m) {
                        m = k::wfmp_mac(self.bus.r32(k::CSR_MAC_ADDR0_OTP), self.bus.r32(k::CSR_MAC_ADDR1_OTP));
                        src = "csr_otp";
                    }
                    c::mac_valid(&m).then_some((m, src))
                };
                let (mac, src) = match self.nvm8.mac_override() {
                    _ if csr.is_some() => csr.unwrap_or(([0; 6], "")),
                    Some(m) => (m, "override"),
                    None if self.nvm8.has(k::NVM_SEC_HW) => {
                        let a0 = self.prph_r(k::WFMP_MAC_ADDR_0);
                        let a1 = self.prph_r(k::WFMP_MAC_ADDR_1);
                        (k::wfmp_mac(a0, a1), "otp")
                    }
                    None => ([0; 6], "none"),
                };
                if !c::mac_valid(&mac) {
                    dnote!(self.bus, "IWL9.nvm res=fail why=no_mac src={}", src);
                    self.fail(FAIL_MAC, "no_mac");
                    return;
                }
                self.mac = mac;
                // 안테나: 펌웨어가 알린 것과 NVM 이 허락한 것의 겹침 (`iwl_mvm_get_valid_tx_ant`: 겹침이 비면 리눅스는 0 을 보내지만 여기서는 펌웨어 값으로 간다)
                let (nt, nr) = (self.nvm8.valid_tx_ant(), self.nvm8.valid_rx_ant());
                let (t, r) = (if nt != 0 { self.fw_tx_ant & nt } else { self.fw_tx_ant }, if nr != 0 { self.fw_rx_ant & nr } else { self.fw_rx_ant });
                self.tx_ant = if t == 0 { self.fw_tx_ant } else { t };
                self.rx_ant = if r == 0 { self.fw_rx_ant } else { r };
                dnote!(
                    self.bus,
                    "IWL9.nvm res=ok ver={:#x} sku={:#x} radio_cfg={:#x} tx_ant={:#x} rx_ant={:#x} lar={} n_hw_addrs={} mac_src={} mac={:02x}:{:02x}:{:02x}:..",
                    self.nvm8.version(),
                    self.nvm8.sku(),
                    self.nvm8.radio_cfg(),
                    self.tx_ant,
                    self.rx_ant,
                    u8::from(self.nvm8.lar_enabled()),
                    self.nvm8.n_hw_addrs(),
                    src,
                    self.mac[0],
                    self.mac[1],
                    self.mac[2]
                );
                let rf_on = self.bus.r32(c::CSR_GP_CNTRL) & c::GP_HW_RF_KILL_SW != 0;
                if !rf_on {
                    // 리눅스도 RF-kill 이면 여기서 그만둔다 (보정 없음)
                    dnote!(self.bus, "IWL9.rfkill res=on — 무선 스위치가 꺼져 있다");
                }
                let n = c::tx_ant(&mut b, self.tx_ant);
                if self.send(Own::Init, k::C_TX_ANT, &b[..n]) {
                    self.sub = 4;
                } else {
                    self.after_ms(1);
                }
            }
            4 => {
                let (fl, ev) = self.img.calib[1];
                let n = k::phy_cfg(&mut b, self.phy_cfg(), fl, ev);
                if self.send(Own::Init, k::C_PHY_CFG, &b[..n]) {
                    self.sub = 5;
                    self.deadline = 0;
                } else {
                    self.after_ms(1);
                }
            }
            5 => {
                if self.deadline == 0 {
                    self.set_deadline(INIT_TIMEOUT_MS);
                }
                if !self.init_done {
                    if self.past_deadline() {
                        dnote!(self.bus, "IWL9.init_complete res=fail why=timeout phydb={}", self.pdb_n);
                        self.fail(FAIL_CMD, "init_complete");
                    } else {
                        self.after_ms(1);
                    }
                    return;
                }
                let cnt = |t: u16, s: &Self| s.pdb_ent[..s.pdb_n].iter().filter(|e| e.0 == t).count();
                dnote!(
                    self.bus,
                    "IWL9.init_complete res=ok phydb cfg={} nch={} papd={} txp={} bytes={}",
                    cnt(1, self),
                    cnt(2, self),
                    cnt(4, self),
                    cnt(5, self),
                    self.pdb_used
                );
                self.stage = Stage::Stop;
                self.sub = 0;
            }
            _ => {}
        }
    }

    /// 페이징 한 걸음: `pg_blocks` = 이미 복사한 조각 수 (0 → CSS, 1.. → 데이터 덩이). 다 복사하면 `FW_PAGING_BLOCK_CMD` 를 보낸다.
    fn st_paging(&mut self) {
        let Some((blocks, last)) = k::paging_shape(self.img.paging_size) else {
            self.fail(FAIL_PAGING, "shape");
            return;
        };
        let i = self.pg_blocks;
        if i <= blocks {
            let (dst, off, len) = if i == 0 {
                let s = self.img.paging[0];
                (D_PG_CSS, s.off as usize, (s.len as usize).min(k::PAGE_SIZE))
            } else {
                let s = self.img.paging[1];
                let o = (i - 1) * k::PAGING_BLOCK;
                (D_PG + o, s.off as usize + o, (s.len as usize - o).min(k::PAGING_BLOCK))
            };
            let Some(d) = self.file.get(off..off + len) else {
                self.fail(FAIL_PAGING, "range");
                return;
            };
            self.bus.dma_write(dst, d);
            self.pg_blocks += 1;
            self.after_ms(0);
            return;
        }
        let mut addrs = [0u32; k::PAGING_ADDRS];
        addrs[0] = self.pa(D_PG_CSS);
        for j in 0..blocks {
            addrs[1 + j] = self.pa(D_PG + j * k::PAGING_BLOCK);
        }
        if addrs[..=blocks].iter().any(|a| a & 0xFFF != 0) {
            self.fail(FAIL_PAGING, "align");
            return;
        }
        for a in addrs.iter_mut() {
            *a >>= 12;
        }
        self.bus.fence();
        let mut b = [0u8; k::PAGING_CMD_BYTES];
        let n = k::paging_cmd(&mut b, blocks, last, &addrs);
        if self.send(Own::Init, k::C_FW_PAGING, &b[..n]) {
            self.pg_last = last;
            self.pg_done = true;
            dnote!(self.bus, "IWL9.paging res=ok blocks={} last_pages={} css={:#x} first={:#x}", blocks, last, addrs[0] << 12, addrs[1] << 12);
        } else {
            self.after_ms(1);
        }
    }

    /// PHY 설정 낱말 (`iwl_mvm_get_phy_config`): 펌웨어 값에서 송·수신 안테나 칸만 쓸 수 있는 안테나로 줄인다
    fn phy_cfg(&self) -> u32 {
        let mask = !(0xFFu32 << 16) | u32::from(self.tx_ant) << 16 | u32::from(self.rx_ant) << 20;
        self.img.phy_sku & mask
    }

    /// PHY DB 다음 칸 (리눅스 `iwl_send_phy_db_data` 순서: CFG → NCH → PAPD 0.. → TXP 0..)
    fn pdb_next(&self) -> Option<usize> {
        let rank = |t: u16| match t {
            1 => 0,
            2 => 1,
            4 => 2,
            _ => 3,
        };
        let key = |e: &(u16, u16, u32, u16)| (rank(e.0) << 16) | i32::from(e.1);
        self.pdb_ent[..self.pdb_n].iter().enumerate().filter(|(_, e)| key(e) > self.pdb_last).min_by_key(|(_, e)| key(e)).map(|(i, _)| i)
    }

    /// 본 펌웨어 (`iwl_mvm_load_rt_fw` → `iwl_mvm_up`)
    fn st_rt(&mut self, now: u32) {
        if !self.init_gate(now) {
            return;
        }
        // 페이징 (`iwl_init_paging`·`iwl_send_paging_cmd`): 본 펌웨어가 켜진 직후, 한 걸음에 한 조각만 DRAM 에 복사하고 마지막에 명령
        if self.sub == 0 && !self.pg_done && self.img.paging_size != 0 {
            self.st_paging();
            return;
        }
        let mut b = [0u8; 160];
        let ok = match self.sub {
            0 => {
                self.pdb_last = -1;
                self.pdb_sent = 0;
                let n = k::sf_cfg_init_off(&mut b);
                self.send(Own::Init, k::C_SF_CFG, &b[..n])
            }
            1 => {
                let n = c::tx_ant(&mut b, self.tx_ant);
                self.send(Own::Init, k::C_TX_ANT, &b[..n])
            }
            2 => {
                // 보정 돌려주기: 받은 칸을 그대로 (CFG·NCH 가 없으면 리눅스처럼 길이 0 으로)
                let Some(i) = self.pdb_next() else {
                    let papd = self.pdb_ent[..self.pdb_n].iter().any(|e| e.0 == 4);
                    let txp = self.pdb_ent[..self.pdb_n].iter().any(|e| e.0 == 5);
                    dnote!(self.bus, "IWL9.phydb res={} sent={} papd={} txp={}", if papd && txp { "ok" } else { "partial" }, self.pdb_sent, u8::from(papd), u8::from(txp));
                    self.sub = 3;
                    return;
                };
                let (ty, chg, off, len) = self.pdb_ent[i];
                let rank = match ty {
                    1 => 0,
                    2 => 1,
                    4 => 2,
                    _ => 3,
                };
                let mut cb = [0u8; CMD_SLOT];
                let (o, l) = (off as usize, usize::from(len));
                let n = k::phy_db(&mut cb, ty, &self.pdb[o..o + l]);
                let ok = self.send(Own::Init, k::C_PHY_DB, &cb[..n]);
                if ok {
                    self.pdb_last = (rank << 16) | i32::from(chg);
                    self.pdb_sent += 1;
                }
                if !ok {
                    self.after_ms(1);
                }
                return;
            }
            3 => {
                let (fl, ev) = self.img.calib[0];
                let n = k::phy_cfg(&mut b, self.phy_cfg(), fl, ev);
                self.send(Own::Init, k::C_PHY_CFG, &b[..n])
            }
            4 => {
                let n = c::bt_config(&mut b, self.img.has_capa(fw::CAPA_BT_MPLUT));
                self.send(Own::Init, k::C_BT_CONFIG, &b[..n])
            }
            // `iwl_set_soc_latency` (능력 SOC_LATENCY_SUPPORT(37), BT 설정 바로 뒤): 칩셋 안/따로 · 지연 값은 칩 표 (**대조 못 함**, 기억)
            5 => {
                if !self.img.has_capa(fw::CAPA_SOC_LATENCY) {
                    self.sub += 1;
                    return;
                }
                let sv = self.img.cmd_ver_raw(self.file, 1, 0x0d, 0);
                let n = c::soc_config(&mut b, self.chip.lat, sv);
                self.send(Own::Init, c::C_SOC_CONFIG, &b[..n])
            }
            6 => {
                if !self.img.has_capa(fw::CAPA_DQA_SUPPORT) {
                    dnote!(self.bus, "IWL9.dqa res=missing — 이 드라이버는 DQA 펌웨어만 안다");
                    self.fail(FAIL_FWFILE, "no_dqa");
                    return;
                }
                let n = k::zeros(&mut b, 4);
                self.send(Own::Init, k::C_DQA_ENABLE, &b[..n])
            }
            7 => {
                // 보조 STA 큐 1 (`iwl_mvm_add_aux_sta`): 호스트는 쓰기 자리만, 스케줄러는 펌웨어가
                self.txq_wrptr(k::Q_AUX, 0);
                let n = k::scd_txq_cfg(&mut b, k::STA_AUX, k::TID_NON_QOS, k::Q_AUX, true, k::FIFO_MCAST);
                self.send(Own::Init, k::C_SCD_QUEUE_CFG, &b[..n])
            }
            8 => {
                let s = k::Sta { sta_id: k::STA_AUX, mac_id: k::MAC_INDEX_AUX, queues: 1 << k::Q_AUX, ty: k::STA_TYPE_AUX_ACTIVITY, ..k::Sta::default() };
                let n = k::add_sta(&mut b, &s);
                self.send(Own::Init, k::C_ADD_STA, &b[..n])
            }
            9 => {
                let st = get32(&self.rsp, 0);
                if self.rsp_len < 4 || st & 0xFF != k::ADD_STA_SUCCESS {
                    dnote!(self.bus, "IWL9.aux_sta res=fail status={:#x} len={}", st, self.rsp_len);
                }
                // 74 CT_KILL_BY_FW + 75 TEMP_THS_REPORT: 온도 보호를 펌웨어에 맡긴다
                if !(self.img.has_capa(74) && self.img.has_capa(75)) {
                    self.sub += 1;
                    return;
                }
                let n = k::zeros(&mut b, 20);
                self.send(Own::Init, k::C_TEMP_THS, &b[..n])
            }
            10 => {
                let n = k::zeros(&mut b, 4);
                self.send(Own::Init, k::C_POWER_TABLE, &b[..n])
            }
            11 => {
                // `iwl_mvm_is_lar_supported` (확장 NVM): 펌웨어 능력 AND NVM 의 LAR 비트
                if !(self.img.has_capa(fw::CAPA_LAR_SUPPORT) && self.nvm8.lar_enabled()) {
                    self.ch2 = 0x07FF;
                    self.sub += 1;
                    return;
                }
                // API 9 (WIFI_MCC_UPDATE) 또는 능력 29 → 원천 0x10 GET_CURRENT
                let src = if self.img.has_api(9) || self.img.has_capa(29) { c::MCC_SOURCE_GET_CURRENT } else { c::MCC_SOURCE_OLD_FW };
                let n = c::mcc_update(&mut b, *b"ZZ", src);
                self.rsp_len = 0;
                self.send(Own::Init, k::C_MCC_UPDATE, &b[..n])
            }
            12 => {
                if self.rsp_len > 0 {
                    match k::parse_mcc(&self.rsp[..self.rsp_len]) {
                        Some((cc, m2, m5)) => {
                            self.ch2 = m2;
                            self.ch5 = if self.nvm8.sku() & k::NVM_SKU_52GHZ != 0 { m5 } else { 0 };
                            dnote!(self.bus, "IWL9.mcc cc={}{} status={} ch2={:#x} ch5={} mask={:#x} len={}", char::from(cc[0]), char::from(cc[1]), get32(&self.rsp, 0), m2, self.ch5.count_ones(), self.ch5, self.rsp_len);
                        }
                        None => dnote!(self.bus, "IWL9.mcc res=fail len={}", self.rsp_len),
                    }
                }
                if self.ch2 == 0 {
                    self.ch2 = 0x07FF;
                }
                let m = k::Mac { action: k::ACT_ADD, mac: self.mac, ..k::Mac::default() };
                let n = k::mac_ctx(&mut b, &m);
                self.send(Own::Init, k::C_MAC_CONTEXT, &b[..n])
            }
            // 리눅스 `iwl_mvm_mac_add_interface`: MAC 추가 → MAC 전원 → 비콘 거르기 끔
            13 => {
                let n = k::mac_power(&mut b);
                self.send(Own::Init, k::C_MAC_PM_POWER, &b[..n])
            }
            14 => {
                let n = k::beacon_filter_off(&mut b, self.img.has_api(47));
                self.send(Own::Init, k::C_BEACON_FILTER, &b[..n])
            }
            _ => {
                dnote!(self.bus, "IWL9.ready res=ok chip={} fw={} hw_rev={:#x}", self.chip.name, self.img.ver, self.hw_rev);
                // DMA 메모리 읽기 속도 (2번 PC 수신 6~9 ms 원인 찾기): 4 KiB 를 16 번 — 진단판만
                #[cfg(any(feature = "diag", test))]
                {
                    let mut tmp = [0u8; RB_SIZE];
                    let b0 = self.bus.ms();
                    for i in 0..16 {
                        self.bus.dma_read(D_RXB + i * RB_SIZE, &mut tmp);
                    }
                    let b1 = self.bus.ms();
                    for _ in 0..64 {
                        let _ = self.bus.r32(c::CSR_INT);
                    }
                    let b2 = self.bus.ms();
                    dnote!(self.bus, "IWL9.bench dma_64k_ms={} csr_read_x64_ms={}", b1.wrapping_sub(b0), b2.wrapping_sub(b1));
                }
                // 펌웨어 명령 판 표와 우리 모양 대조 (표는 옛 명령을 묶음 0 으로 적는다)
                for &(name, cmd, want) in VER_EXPECT {
                    let got = self.img.cmd_ver_raw(self.file, 1, cmd, 0);
                    if got != 0 && got != want {
                        dnote!(self.bus, "IWL9.ver differs cmd={} id={:#x} fw={} ours={}", name, cmd, got, want);
                    }
                }
                self.stage = Stage::Done;
                self.state = DevState::Ready;
                return;
            }
        };
        if ok {
            self.sub += 1;
        } else {
            self.after_ms(1);
        }
    }

    /// 큐 쓰기 자리 (`iwl_trans_pcie_txq_enable` cfg 없음: `HBUS_TARG_WRPTR = ssn | q << 8`)
    fn txq_wrptr(&mut self, q: u16, ssn: u16) {
        if self.grab() {
            self.bus.w32(c::HBUS_TARG_WRPTR, u32::from(ssn & 0xFF) | u32::from(q) << 8);
            self.release();
        }
    }

    // ------------------------------------------------------------ 수신
    fn rx_poll(&mut self, now: u32) {
        self.reord_tick(now);
        let ta = self.bus.ms();
        let mut st = [0u8; 2];
        self.bus.dma_read(D_STTS, &mut st);
        let tb = self.bus.ms();
        // 9000 A0 우회 (`r &= queue_size - 1`): 상태의 닫은 수를 표 크기로 자른다
        let closed = usize::from(u16::from_le_bytes(st) & 0xFFF) & (RXQ_SIZE - 1);
        self.rx_last = (0, 0, [0; 4]);
        let (mut n, mut bytes) = (0, 0);
        while self.rx_read != closed && n < RX_BUDGET && bytes < RX_BYTE_BUDGET {
            let mut e = [0u8; 4];
            self.bus.dma_read(D_URB + self.rx_read * 4, &mut e);
            let vid = (u32::from_le_bytes(e) & 0xFFF) as usize;
            self.rx_read = (self.rx_read + 1) & (RXQ_SIZE - 1);
            n += 1;
            // vid 검사 (리눅스: `vid != 0 && vid <= pool`, 버퍼마다 `invalid` 깃발): 범위 밖이거나 맡기지 않은 버퍼면 버린다 — 되돌려 맡기지 않는다
            let (w, bit) = ((vid.wrapping_sub(1)) / 64, 1u64 << (vid.wrapping_sub(1) % 64));
            if vid == 0 || vid > RXN || self.rx_posted[w] & bit == 0 {
                self.rx_badvid += 1;
                self.rx_lost += 1;
                if self.rx_badvid <= 4 {
                    dnote!(self.bus, "IWL9.rx res=bad_vid vid={} idx={} total={}", vid, self.rx_read, self.rx_badvid);
                }
                continue;
            }
            self.rx_posted[w] &= !bit;
            bytes += self.rx_rb(now, D_RXB + (vid - 1) * RB_SIZE);
            // 다시 맡긴다 (`iwl_pcie_rx_reuse_rbd` → 빈 칸 표 다음 칸)
            let slot = (self.rx_wptr as usize) & (RXQ_SIZE - 1);
            let ent = k::rfh_free_entry(u64::from(self.pa(D_RXB + (vid - 1) * RB_SIZE)), vid as u16);
            self.bus.dma_write(D_RBD + slot * 8, &ent.to_le_bytes());
            self.rx_posted[w] |= bit;
            self.rx_wptr = (self.rx_wptr + 1) & (RXQ_SIZE as u32 - 1);
        }
        // 번호표가 틀린 칸마다 칩 쪽 버퍼가 하나씩 사라진다 (어느 것인지 몰라 되돌려 맡길 수 없다). 64 개 쌓이면 수신을 멈췄다 처음부터 다시 맡긴다 — 256 번 틀려도 수신이 영영 멈추지 않는다
        if self.rx_lost >= RX_LOST_MAX {
            self.rx_reinit += 1;
            dnote!(self.bus, "IWL9.rx res=reinit lost={} count={}", self.rx_lost, self.rx_reinit);
            if self.grab() {
                self.prph_nw(k::RFH_RXF_DMA_CFG, 0);
                for _ in 0..100 {
                    self.bus.w32(c::HBUS_TARG_PRPH_RADDR, c::prph_addr(k::RFH_GEN_STATUS));
                    if self.bus.r32(c::HBUS_TARG_PRPH_RDAT) & k::RXF_DMA_IDLE != 0 {
                        break;
                    }
                    self.bus.delay_us(10);
                }
                self.release();
            }
            self.rx_init();
            self.rx_lost = 0;
            return;
        }
        self.rx_last.0 = n as u16;
        self.rx_last.1 = bytes.min(0xFFFF) as u16;
        let tc = self.bus.ms();
        if n > 0 {
            // 8 의 배수로 내림해서 알린다 (`write_actual = round_down(write, 8)`)
            self.bus.fence();
            self.bus.w32(k::rfh_frbdcb_widx_trg(0), self.rx_wptr & !7);
        }
        let td = self.bus.ms();
        self.rx_t = [tb.wrapping_sub(ta), tc.wrapping_sub(tb), td.wrapping_sub(tc)];
    }

    /// 수신 버퍼 하나 안의 패킷들 (`iwl_pcie_rx_handle_rb`, 64 바이트 맞춤)
    /// 버퍼 전체(4 KiB)가 아니라 패킷마다 길이만큼만 읽는다 (DMA 메모리 읽기가 느리다). 읽은 바이트 수를 돌려준다.
    fn rx_rb(&mut self, now: u32, base: usize) -> usize {
        let mut off = 0usize;
        let mut read = 0;
        while off + 12 < RB_SIZE {
            let mut h = [0u8; 4];
            self.bus.dma_read(base + off, &mut h);
            read += 4;
            let lnf = u32::from_le_bytes(h);
            if lnf == c::FRAME_INVALID {
                break;
            }
            let len = (lnf & 0x3FFF) as usize;
            if len < 4 || off + 4 + len > RB_SIZE {
                break;
            }
            self.rb[off..off + 4].copy_from_slice(&h);
            self.bus.dma_read(base + off + 4, &mut self.rb[off + 4..off + 4 + len]);
            read += len;
            self.rx_packet(now, off + 4, len);
            off += (len + 4).div_ceil(c::FRAME_ALIGN) * c::FRAME_ALIGN;
        }
        read
    }

    fn rx_packet(&mut self, now: u32, p: usize, len: usize) {
        let cmd = self.rb[p];
        let grp = self.rb[p + 1];
        if let Some(s) = self.rx_last.2.iter_mut().find(|s| **s == 0) {
            *s = u16::from(grp) << 8 | u16::from(cmd);
        }
        let seq = get16(&self.rb, p + 2);
        let pl = p + 4;
        let plen = len - 4;
        if grp == 0 && cmd == k::N_TX {
            self.tx_resp(seq, pl, plen);
            return;
        }
        if seq & c::SEQ_RX_FRAME == 0 {
            if (seq >> 8) & 0x1F == 0
                && let Some(pd) = self.pend.as_mut()
                && pd.seq == seq & 0xFF
                && !pd.done
            {
                pd.done = true;
                let n = plen.min(self.rsp.len());
                self.rsp[..n].copy_from_slice(&self.rb[pl..pl + n]);
                self.rsp_len = n;
                self.cmd_rp = self.cmd_wp;
                // 명령 큐가 비었다 → MAC 깨움 풀기
                if self.hold {
                    self.hold = false;
                    self.release();
                }
            }
            return;
        }
        self.rx_notifs += 1;
        if grp != 0 {
            return;
        }
        match cmd {
            k::N_ALIVE => match k::parse_alive(&self.rb[pl..pl + plen]) {
                Some(a) => {
                    self.alive = a;
                    self.got_alive = true;
                }
                None => {
                    dnote!(self.bus, "IWL9.alive res=fail why=short len={}", plen);
                }
            },
            k::N_INIT_COMPLETE => self.init_done = true,
            k::N_CALIB_RES => self.pdb_store(pl, plen),
            k::N_RX_MPDU => self.rx_mpdu(now, pl, plen),
            k::N_SCAN_COMPLETE_UMAC => {
                let (uid, st) = k::parse_scan_complete_umac(&self.rb[pl..pl + plen]).unwrap_or((0, 0xFF));
                dnote!(self.bus, "IWL9.scan_done umac uid={} status={} aps={}", uid, st, self.aps.len());
                if uid == u32::from(self.scan_uid) {
                    self.scan_done = true;
                }
            }
            k::N_TIME_EVENT => {
                if let Some((uid, act, st)) = k::parse_te_notif(&self.rb[pl..pl + plen]) {
                    dnote!(self.bus, "IWL9.te notif uid={} ours={} action={} status={}", uid, self.te_uid, act, st);
                }
                if let Some((uid, act, st)) = k::parse_te_notif(&self.rb[pl..pl + plen])
                    && uid == self.te_uid
                {
                    if act & 1 != 0 && st != 0 {
                        self.prot_started = true;
                    }
                    if act & 2 != 0 || st == 0 {
                        self.te_live = false;
                        self.prot_started |= st == 0;
                    }
                }
            }
            k::N_REPLY_ERROR => {
                dnote!(self.bus, "IWL9.reply_error type={:#x} cmd={:#x} seq={:#x} info={:#x}", get32(&self.rb, pl), self.rb[pl + 4], get16(&self.rb, pl + 6), get32(&self.rb, pl + 8));
            }
            _ => {}
        }
    }

    /// CALIB_RES_NOTIF_PHY_DB (`iwl_phy_db_set_section`): 종류 1·2 는 하나, 4·5 는 chg 번호마다
    fn pdb_store(&mut self, pl: usize, plen: usize) {
        if plen < 4 {
            return;
        }
        let ty = get16(&self.rb, pl);
        let len = usize::from(get16(&self.rb, pl + 2));
        if plen < 4 + len || !matches!(ty, 1 | 2 | 4 | 5) {
            dnote!(self.bus, "IWL9.phydb skip type={} len={} plen={}", ty, len, plen);
            return;
        }
        let chg = if ty >= 4 && len >= 2 { get16(&self.rb, pl + 4) } else { 0 };
        if 8 + len > CMD_SLOT {
            dnote!(self.bus, "IWL9.phydb res=fail why=too_big type={} len={}", ty, len);
            self.fail(FAIL_PHYDB, "phydb_big");
            return;
        }
        // 같은 칸이 다시 오면 새로 (자리는 새로 잡는다)
        let idx = self.pdb_ent[..self.pdb_n].iter().position(|e| e.0 == ty && e.1 == chg);
        if self.pdb_used + len > PDB_BYTES || (idx.is_none() && self.pdb_n >= PDB_N) {
            dnote!(self.bus, "IWL9.phydb res=fail why=full type={} chg={} used={} n={}", ty, chg, self.pdb_used, self.pdb_n);
            self.fail(FAIL_PHYDB, "phydb_full");
            return;
        }
        let off = self.pdb_used;
        self.pdb[off..off + len].copy_from_slice(&self.rb[pl + 4..pl + 4 + len]);
        self.pdb_used += len;
        let e = (ty, chg, off as u32, len as u16);
        match idx {
            Some(i) => self.pdb_ent[i] = e,
            None => {
                self.pdb_ent[self.pdb_n] = e;
                self.pdb_n += 1;
            }
        }
    }

    fn tx_resp(&mut self, seq: u16, pl: usize, plen: usize) {
        let Some((st, ssn)) = k::parse_tx_resp(&self.rb[pl..pl + plen]) else { return };
        self.tx_done += 1;
        let q = (seq >> 8) & 0x1F;
        let s = st & 0xFF;
        if s != k::TX_STATUS_SUCCESS && s != k::TX_STATUS_DIRECT_DONE {
            dnote!(self.bus, "IWL9.tx res=fail status={:#x} q={} retries={}", st, q, self.rb[pl + 3]);
        }
        if q == k::Q_MGMT && self.tx_live {
            let target = ssn & 0xFF;
            let mut n = 0;
            while self.tx_rp != target && self.tx_rp != self.tx_wp && n < RING {
                self.tx_rp = (self.tx_rp + 1) % RING;
                n += 1;
            }
        }
    }

    /// REPLY_RX_MPDU_CMD (새 모양, RX_PHY 알림 없음): 설명자 48 바이트 + 프레임. 프레임은 암호가 풀리지 않은 채 오고 (소프트웨어 CCMP), `PAD` 면 802.11 머리 뒤에 빈 2 바이트가 낀다
    fn rx_mpdu(&mut self, now: u32, pl: usize, plen: usize) {
        let Some((mlen, fl2, status, ea, eb, ch, gp2)) = k::parse_rx_desc(&self.rb[pl..pl + plen]) else {
            self.rx_bad += 1;
            return;
        };
        let mut n = usize::from(mlen);
        if status & (k::RX_ST_CRC_OK | k::RX_ST_OVERRUN_OK) != (k::RX_ST_CRC_OK | k::RX_ST_OVERRUN_OK) || n < 10 || k::RX_DESC_V1 + n > plen {
            self.rx_bad += 1;
            return;
        }
        let s = pl + k::RX_DESC_V1;
        let pad = fl2 & k::RX_MFLG2_PAD != 0;
        let hl = k::hdr_len(u16::from_le_bytes([self.rb[s], self.rb[s + 1]]));
        if pad && n < hl + 2 {
            self.rx_bad += 1;
            return;
        }
        if n - usize::from(pad) * 2 > self.fr.len() {
            self.rx_bad += 1;
            return;
        }
        if pad {
            self.fr[..hl].copy_from_slice(&self.rb[s..s + hl]);
            self.fr[hl..n - 2].copy_from_slice(&self.rb[s + hl + 2..s + n]);
            n -= 2;
        } else {
            self.fr[..n].copy_from_slice(&self.rb[s..s + n]);
        }
        self.fr_len = n;
        self.rx_frames += 1;
        // 세기: 두 안테나 중 센 쪽 (`-energy`, 0 이면 없음) · 채널 · 장치 시각
        let f = |x: u8| if x == 0 { -128 } else { -i32::from(x) };
        self.last_chan = ch;
        self.last_rssi = f(ea).max(f(eb));
        self.last_gp2 = gp2;
        self.rxd = rx::parse_meta(&self.rb[pl..pl + plen]);
        let (ch, rssi) = (self.last_chan, self.last_rssi);
        self.rx_frame(now, ch, rssi);
    }

    fn rx_frame(&mut self, now: u32, chan: u8, rssi: i32) {
        let flen = self.fr_len;
        let f0 = self.fr[0];
        let ty = (f0 >> 2) & 3;
        let st = (f0 >> 4) & 15;
        if ty == 0 && (st == 8 || st == 5) && flen >= 36 {
            let f = &self.fr[..flen];
            if st == 8 && f[16..22] == self.tgt.bssid {
                if self.linked {
                    self.last_bcn = now;
                    self.saw_bcn = true;
                }
                // DTIM 시각용 (`iwl_mvm_mac_ctxt_cmd_fill_sta`: 비콘의 TSF·장치 시각·TIM)
                let mut tsf = [0u8; 8];
                tsf.copy_from_slice(&f[24..32]);
                let (dc, dp) = tim(f).unwrap_or((0, 1));
                self.bcn = Bcn { t: now, tsf: u64::from_le_bytes(tsf), gp2: self.last_gp2, bi: u32::from(get16(f, 32)).max(1), dtim_count: dc, dtim_period: dp.max(1) };
            }
            let freq = dot11::chan_freq(u32::from(chan));
            if let Some(mut ap) = dot11::parse_beacon(f, freq, rssi) {
                if ap.chan == 0 {
                    ap.chan = u32::from(chan);
                }
                if self.chan_ok(ap.chan) {
                    self.aps.add(&ap);
                }
            }
            return;
        }
        if !self.listen || (ty == 0 && st == 4) || flen < 24 {
            return;
        }
        let a1 = &self.fr[4..10];
        let ok_dest = if a1[0] & 1 != 0 { self.bcq } else { a1 == self.mac };
        if !ok_dest {
            return;
        }
        if ty == 0 {
            if flen < 26 || self.fr[10..16] != self.tgt.bssid {
                return;
            }
            let d = &self.fr[..flen];
            match f0 {
                0xB0 if flen >= 30 => self.auth_status = Some(u16::from(d[28]) | u16::from(d[29]) << 8),
                0x10 if flen >= 30 => self.assoc_status = Some((u16::from(d[26]) | u16::from(d[27]) << 8, (u16::from(d[28]) | u16::from(d[29]) << 8) & 0x3FFF)),
                0xC0 | 0xA0 => {
                    self.deauthed = true;
                    if self.linked {
                        dnote!(self.bus, "IWL9.link res=down why=deauth");
                        self.lost = true;
                    }
                }
                _ => {}
            }
        } else if ty == 2 {
            self.rx_data(flen);
        }
    }

    /// 받은 데이터 → (소프트웨어 복호) → 이더넷 (22000 드라이버와 같은 규칙).
    /// 순서: 거르기 → 중복 검사(보기만) → 복호·MIC → PN 되풀이 → 중복 기억 → (하드웨어가 푼 A-MSDU 면 머리 되돌리기) → 기록 만들기(소프트웨어 A-MSDU 풀기) → (재정렬) → 수신 큐.
    /// 어느 단계든 실패하면 그 프레임만 버리고 돌아간다.
    fn rx_data(&mut self, flen: usize) {
        let f = &self.fr[..flen];
        let qos = f[0] & 0x80 != 0;
        let hl = 24 + if qos { 2 } else { 0 };
        if flen < hl + 8 || f[1] & 3 != 2 || (f[0] >> 4) & 4 != 0 || f[10..16] != self.tgt.bssid {
            return;
        }
        // 조각 프레임(MoreFrag 또는 조각번호≠0)은 이어붙이지 않고 버린다 (조각 섞기 공격 방지)
        if f[1] & 0x04 != 0 || f[22] & 0x0F != 0 {
            self.rx_frag_drop += 1;
            return;
        }
        let meta = self.rxd;
        if meta.hw_amsdu && !qos {
            self.rx_sub_bad += 1;
            return;
        }
        let body = &f[hl..];
        let protected = f[1] & 0x40 != 0;
        let mc = f[4] & 1 != 0;
        let tid = wpa::rx_tid(f);
        let seq_ctrl = u16::from(f[22]) | u16::from(f[23]) << 8;
        // 중복 재전송 (`iwl_mvm_is_dup`): 멀티캐스트는 거르지 않는다. 여기서는 보기만, 기억은 복호가 성공한 뒤
        let same_pn = if mc {
            false
        } else {
            match self.rx_dup.check(tid, f[1] & 0x08 != 0, seq_ctrl, meta.sub_idx, meta.hw_amsdu) {
                rx::Dup::Drop => {
                    self.rx_dup_drop += 1;
                    return;
                }
                rx::Dup::Pass { same_pn } => same_pn,
            }
        };
        let plen = if protected {
            if mc {
                if self.grp_tkip {
                    match wpa::tkip_decrypt(&self.gtk_raw, &f[..hl], body, &mut self.plain) {
                        Ok(n) => n,
                        Err(_) => return,
                    }
                } else {
                    let Some(k) = self.gtk.as_ref() else { return };
                    match wpa::ccmp_decrypt(k, &f[..hl], body, &mut self.plain) {
                        Some((n, pn)) => {
                            // 복호(MIC)가 맞은 뒤에만 PN 되풀이를 검사한다
                            if !self.rx_pn.accept_gtk_ex(body[3] >> 6, tid, pn, same_pn) {
                                return;
                            }
                            n
                        }
                        None => return,
                    }
                }
            } else {
                let Some(k) = self.tk.as_ref() else { return };
                match wpa::ccmp_decrypt(k, &f[..hl], body, &mut self.plain) {
                    Some((n, pn)) => {
                        if !self.rx_pn.accept_ptk_ex(tid, pn, same_pn) {
                            return;
                        }
                        n
                    }
                    None => return,
                }
            }
        } else {
            if body.len() > self.plain.len() {
                return;
            }
            self.plain[..body.len()].copy_from_slice(body);
            body.len()
        };
        if !mc {
            self.rx_dup.commit(tid, seq_ctrl, meta.sub_idx);
        }
        // 머리 사본 (주소 1 = DA, 주소 3 = SA). 하드웨어가 푼 서브프레임이면 QoS A-MSDU 비트를 지우고 주소 3·4 를 되돌린다
        let mut h = [0u8; 32];
        let hn = hl.min(32);
        h[..hn].copy_from_slice(&f[..hn]);
        let sw_amsdu = qos && f[hl - 2] & rx::QOS_AMSDU != 0 && !meta.hw_amsdu;
        if meta.hw_amsdu {
            if !rx::fix_hw_amsdu_header(&mut h[..hn]) {
                self.rx_sub_bad += 1;
                return;
            }
            self.rx_amsdu_hw += 1;
        } else if sw_amsdu {
            self.rx_amsdu_sw += 1;
        }
        let eapol_only = !protected && self.tk.is_some();
        let ctx = rx::RecCtx { mac: &self.mac, bcq: self.bcq, eapol_only, hw_sub: meta.hw_amsdu };
        let o = rx::build_records(&h[..hn], &self.plain[..plen], sw_amsdu, &ctx, &mut self.recs);
        self.rx_sub_bad += u32::from(o.bad);
        let mut sink = RxqSink { q: &mut self.rxq, len: &mut self.rxq_len, head: &mut self.rxq_head, tail: self.rxq_tail };
        let recs = &self.recs[..o.bytes];
        // 재정렬 (켜져 있고 BAID 가 유효한 QoS 유니캐스트 데이터만)
        if self.reord_on && qos && !mc && meta.baid() != rx::INVALID_BAID {
            let now = self.bus.ms();
            let seq = rx::Seq::new(meta.baid(), meta.sn(), Some(meta.nssn()), meta.reorder & rx::REORDER_OLD_SN != 0, meta.status & rx::STATUS_DUPLICATE != 0);
            if meta.hw_amsdu {
                // 서브프레임은 도착 순서대로 바로 내보내고, 마지막 서브프레임에서만 순서 번호를 소비한다
                rx::Sink::deliver(&mut sink, recs);
                if meta.last_sub {
                    self.reord.input(now, seq, &[], &mut sink);
                }
            } else if self.reord.input(now, seq, recs, &mut sink) == rx::Take::Bypass {
                rx::Sink::deliver(&mut sink, recs);
            }
            return;
        }
        rx::Sink::deliver(&mut sink, recs);
    }

    /// 재정렬 시간 초과 (저장된 프레임이 있을 때만 일함)
    fn reord_tick(&mut self, now: u32) {
        if self.reord.stored() == 0 {
            return;
        }
        let mut sink = RxqSink { q: &mut self.rxq, len: &mut self.rxq_len, head: &mut self.rxq_head, tail: self.rxq_tail };
        self.reord.tick(now, &mut sink);
    }

    // ------------------------------------------------------------ 송신 (큐 5, TID 8)
    fn tx_stale(&mut self, now: u32) {
        if self.tx_live && self.tx_rp != self.tx_wp && now.wrapping_sub(self.tx_t) > TX_STALE_MS {
            self.tx_rp = self.tx_wp;
        }
    }

    /// 802.11 프레임 하나 (`iwl_trans_pcie_tx`): TB0 = 앞 20, TB1 = 나머지 명령 + 802.11 머리(64), TB2 = 몸 · 바이트 수 칸 (4 바이트 단위 | STA)
    fn tx_frame(&mut self, fr: &[u8], mgmt: bool, rate: u32, pm: u16) -> bool {
        let used = (self.tx_wp + RING - self.tx_rp) % RING;
        if !self.tx_live || fr.len() < 24 || k::TX_HDR + fr.len() > TX_SLOT || used + 1 >= TX_BUFS {
            return false;
        }
        let wp = self.tx_wp;
        let slot = D_TX_BUF + usize::from(wp % TX_BUFS) * TX_SLOT;
        let a = self.pa(slot);
        let mut h = [0u8; k::TX_HDR];
        let ucast = fr[4] & 1 == 0;
        let flags = k::TX_FLG_SEQ_CTL | if ucast { k::TX_FLG_ACK } else { 0 };
        k::tx_cmd(&mut h, k::Q_MGMT << 8 | wp, fr.len() as u16, flags, rate, k::TID_NON_QOS, mgmt, pm, a + 12);
        self.bus.dma_write(slot, &h);
        self.bus.dma_write(slot + k::TX_HDR, fr);
        let hl = 24usize;
        let body = fr.len() - hl;
        let tb1 = (k::TX_HDR + hl - k::FIRST_TB) as u16;
        let all = [(a, k::FIRST_TB as u16), (a + k::FIRST_TB as u32, tb1), (a + (k::TX_HDR + hl) as u32, body as u16)];
        let tbs = if body > 0 { &all[..] } else { &all[..2] };
        let mut t = [0u8; k::TFD_SIZE];
        k::tfd(&mut t, tbs);
        self.bus.dma_write(D_TXQ + usize::from(wp) * k::TFD_SIZE, &t);
        let bce = k::bc_entry(fr.len(), k::STA_AP).to_le_bytes();
        let qb = D_BC + usize::from(k::Q_MGMT) * k::BC_PER_Q * 2;
        self.bus.dma_write(qb + usize::from(wp) * 2, &bce);
        if wp < 64 {
            self.bus.dma_write(qb + (256 + usize::from(wp)) * 2, &bce);
        }
        self.bus.fence();
        self.tx_wp = (wp + 1) % RING;
        self.tx_t = self.bus.ms();
        self.bus.w32(c::HBUS_TARG_WRPTR, u32::from(self.tx_wp) | u32::from(k::Q_MGMT) << 8);
        true
    }

    /// 관리 프레임: 2.4 GHz CCK 1M, 5 GHz OFDM 6M · 결합 요청은 PM 3, 나머지 2
    fn tx_mgmt(&mut self, fr: &[u8]) -> bool {
        let pm = if fr[0] == 0x00 || fr[0] == 0x20 { 3 } else { 2 };
        self.tx_frame(fr, true, k::mgmt_rate(self.tgt.chan), pm)
    }

    /// 데이터 (이더넷 → 802.11, 짝 키가 있으면 CCMP). EAPOL 은 관리 속도·PM 2, 나머지는 OFDM 6M.
    fn tx_data(&mut self, eth: &[u8]) -> bool {
        let mut fr = [0u8; 1800];
        let n = dot11::eth_to_data(eth, &self.tgt.bssid, &mut fr);
        if n == 0 {
            return false;
        }
        let eapol = eth[12] == 0x88 && eth[13] == 0x8E;
        let mut out = [0u8; 1800];
        let total;
        if let Some(key) = self.tk.as_ref() {
            fr[1] |= 0x40;
            let mut pn = self.txpn;
            for b in pn.iter_mut() {
                *b = b.wrapping_add(1);
                if *b != 0 {
                    break;
                }
            }
            if 24 + 16 + (n - 24) > out.len() {
                return false;
            }
            out[..24].copy_from_slice(&fr[..24]);
            let k2 = wpa::ccmp_encrypt(key, &fr[..24], &pn, 0, &fr[24..n], &mut out[24..]);
            self.txpn = pn;
            total = 24 + k2;
        } else {
            out[..n].copy_from_slice(&fr[..n]);
            total = n;
        }
        if eapol { self.tx_frame(&out[..total], false, k::mgmt_rate(self.tgt.chan), 2) } else { self.tx_frame(&out[..total], false, k::RATE_OFDM6, 0) }
    }

    /// 쓸 수 있는 채널 (MCC 가 허락한 것)
    fn chan_ok(&self, ch: u32) -> bool {
        if (1..=14).contains(&ch) {
            return self.ch2 >> (ch - 1) & 1 != 0;
        }
        k::CH5.iter().position(|&x| u32::from(x) == ch).is_some_and(|i| self.ch5 >> i & 1 != 0)
    }

    // ------------------------------------------------------------ 스캔 (UMAC)
    /// 펌웨어가 알린 스캔 채널 칸 수 (TLV 31)
    fn scan_slots(&self) -> usize {
        match self.img.n_scan_channels as usize {
            1..=64 => self.img.n_scan_channels as usize,
            _ => 52,
        }
    }

    /// 이 칩이 가진 채널 전부 (NVM 의 2.4 GHz 1..14 + 5 GHz 표, `iwl_mvm_fill_channels`) — 법규 거름(LAR)은 스캔 요청 쪽에서 한다
    fn nvm_channels(&self) -> ([u8; 14 + k::CH5.len()], usize) {
        let mut c = [0u8; 14 + k::CH5.len()];
        let mut n = 0;
        for ch in 1..=14u8 {
            c[n] = ch;
            n += 1;
        }
        if self.nvm8.sku() & k::NVM_SKU_52GHZ != 0 {
            for &ch in k::CH5.iter() {
                c[n] = ch;
                n += 1;
            }
        }
        (c, n)
    }

    /// 한 걸음: ① 처음 한 번 SCAN_CFG ② 한 번 훑을 때마다 SCAN_REQ_UMAC (수동, 채널 전체 한 번) ③ 끝 알림(0x0f) 기다림 — 끝나면 한 번 더. 명령 하나 보내기만 하고 돌아온다.
    fn scan_poll(&mut self, now: u32) {
        if !self.scan_active {
            return;
        }
        match self.gate(Own::Scan, now) {
            Gate::Go => {}
            Gate::Wait => return,
            Gate::Timeout(id) => {
                dnote!(self.bus, "IWL9.cmd res=fail id={:#06x} why=timeout", id);
                let _ = id;
                self.scan_active = false;
                return;
            }
        }
        if !self.scan_cfg_done {
            let nsc = self.scan_slots();
            let (chans, nc) = self.nvm_channels();
            let mut b = [0u8; 256];
            let mac = self.mac;
            let n = k::scan_cfg(&mut b, self.tx_ant, self.rx_ant, &mac, &chans[..nc], nsc);
            if self.send(Own::Scan, k::C_SCAN_CFG, &b[..n]) {
                self.scan_cfg_done = true;
                dnote!(self.bus, "IWL9.scan cfg res=sent size={} chans={} slots={} tx_ant={:#x} rx_ant={:#x} bcast_sta={}", n, nc.min(nsc), nsc, self.tx_ant, self.rx_ant, k::STA_AUX);
            }
            return;
        }
        if !self.scan_sent {
            // 펌웨어가 알린 채널 칸 수 (8265-36 = 52). 요청은 항상 이 칸 수만큼 채널 칸을 싣는다
            let nsc = self.scan_slots();
            let mut chans = [0u8; 14 + k::CH5.len()];
            let mut nc = 0;
            for ch in 1..=14u8 {
                if self.ch2 >> (ch - 1) & 1 != 0 {
                    chans[nc] = ch;
                    nc += 1;
                }
            }
            for (i, &ch) in k::CH5.iter().enumerate() {
                if self.ch5 >> i & 1 != 0 {
                    chans[nc] = ch;
                    nc += 1;
                }
            }
            let nc = nc.min(nsc);
            let mut b = [0u8; 2048];
            if k::scan_umac_size(nsc) > b.len() {
                self.scan_active = false;
                return;
            }
            let mac = self.mac;
            // 리눅스는 uid 를 0..IWL_MAX_UMAC_SCANS(4) 칸 번호로만 쓴다
            self.scan_uid = (self.scan_uid + 1) & 3;
            let n = k::scan_req_umac(&mut b, u32::from(self.scan_uid), 0, &chans[..nc], nsc, &mac);
            self.scan_done = false;
            if self.send(Own::Scan, k::C_SCAN_REQ_UMAC, &b[..n]) {
                self.scan_sent = true;
                self.scan_deadline = now.wrapping_add(SCAN_PASS_MS);
                dnote!(self.bus, "IWL9.scan res=start umac pass={} uid={} chans={} cfg_slots={} size={}", self.scan_pass, self.scan_uid, nc, nsc, n);
            }
            return;
        }
        let timeout = (now.wrapping_sub(self.scan_deadline) as i32) >= 0;
        if self.scan_done || timeout {
            if timeout && !self.scan_done {
                // `iwl_umac_scan_abort` = uid(4) + flags(4) = 8 바이트
                let mut ab = [0u8; 8];
                ab[..4].copy_from_slice(&u32::from(self.scan_uid).to_le_bytes());
                let _ = self.send(Own::Scan, k::C_SCAN_ABORT_UMAC, &ab);
                dnote!(self.bus, "IWL9.scan res=timeout pass={} uid={}", self.scan_pass, self.scan_uid);
            }
            self.scan_pass += 1;
            self.scan_sent = false;
            if self.scan_pass >= SCAN_PASSES {
                self.scan_active = false;
            }
        }
    }

    // ------------------------------------------------------------ 접속
    fn cx_fail(&mut self, code: i32, stage: &str) {
        dnote!(self.bus, "IWL9.conn res=fail stage={} code={}", stage, code);
        let _ = stage;
        self.want_cx = false;
        self.cx = Cx::Failed(code);
    }

    fn cx_poll(&mut self, now: u32) {
        if matches!(self.cx, Cx::Idle | Cx::Done | Cx::Failed(_)) {
            return;
        }
        let waiting_frame = matches!(self.cx, Cx::Prot(_) | Cx::Auth(..) | Cx::Assoc(..));
        if !waiting_frame {
            match self.gate(Own::Cx, now) {
                Gate::Go => {}
                Gate::Wait => return,
                Gate::Timeout(id) => {
                    dnote!(self.bus, "IWL9.cmd res=fail id={:#06x} why=timeout", id);
                    let _ = id;
                    self.cx_fail(3, "cmd");
                    return;
                }
            }
        } else if self.pend.is_some_and(|p| p.who == Own::Cx) {
            let _ = self.gate(Own::Cx, now);
        }
        match self.cx {
            Cx::Tear(s) => self.cx_tear(s),
            Cx::Setup(s) => self.cx_setup(s, now),
            Cx::Prot(t0) => {
                if self.prot_started {
                    dnote!(self.bus, "IWL9.prot res=ok ch={}", self.tgt.chan);
                    self.cx = Cx::Auth(0, 0);
                } else if now.wrapping_sub(t0) > PROT_WAIT_MS {
                    // 리눅스는 시작 알림을 기다리지 않고 인증을 보낸다
                    dnote!(self.bus, "IWL9.prot res=timeout ch={}", self.tgt.chan);
                    self.cx = Cx::Auth(0, 0);
                }
            }
            Cx::Auth(tr, t0) => {
                if t0 == 0 {
                    let mut fr = [0u8; 40];
                    let n = dot11::build_auth(&mut fr, &self.tgt.bssid, &self.mac);
                    self.auth_status = None;
                    self.deauthed = false;
                    let _ = self.tx_mgmt(&fr[..n]);
                    self.cx = Cx::Auth(tr, now.max(1));
                    return;
                }
                if let Some(s) = self.auth_status {
                    dnote!(self.bus, "IWL9.auth try={} status={:04x}", tr, s);
                    if s == 0 {
                        self.cx = Cx::Assoc(0, 0);
                        return;
                    }
                    self.auth_status = None;
                    self.cx = Cx::Auth(tr + 1, 0);
                } else if self.deauthed || now.wrapping_sub(t0) > 600 {
                    self.cx = Cx::Auth(tr + 1, 0);
                } else {
                    return;
                }
                if let Cx::Auth(t, _) = self.cx
                    && t >= 4
                {
                    self.cx_fail(1, "auth");
                }
            }
            Cx::Assoc(tr, t0) => {
                if t0 == 0 {
                    let mut fr = [0u8; 160];
                    let ssid = self.tgt_ssid;
                    let rsn = self.tgt.rsn;
                    let n = dot11::build_assoc(&mut fr, &self.tgt.bssid, &self.mac, &ssid[..self.tgt_ssid_len], self.tgt.cap, false, &rsn[..usize::from(self.tgt.rsn_len)]);
                    self.assoc_status = None;
                    self.deauthed = false;
                    let _ = self.tx_mgmt(&fr[..n]);
                    self.cx = Cx::Assoc(tr, now.max(1));
                    return;
                }
                if let Some((s, aid)) = self.assoc_status {
                    dnote!(self.bus, "IWL9.assoc try={} status={:04x} aid={:04x}", tr, s, aid);
                    if s == 0 {
                        self.aid = aid;
                        self.bss_t0 = now;
                        self.cx = Cx::Bss(0);
                        return;
                    }
                    self.assoc_status = None;
                    self.cx = Cx::Assoc(tr + 1, 0);
                } else if self.deauthed || now.wrapping_sub(t0) > 800 {
                    self.cx = Cx::Assoc(tr + 1, 0);
                } else {
                    return;
                }
                if let Cx::Assoc(t, _) = self.cx
                    && t >= 4
                {
                    self.cx_fail(2, "assoc");
                }
            }
            Cx::Bss(s) => self.cx_bss(s, now),
            Cx::Idle | Cx::Done | Cx::Failed(_) => {}
        }
    }

    fn ap_sta(&self, modify: bool, mask: u8, aid: u16) -> k::Sta {
        let queues = if self.tx_live { 1 << k::Q_MGMT } else { 0 };
        k::Sta { modify, sta_id: k::STA_AP, mac_id: 0, addr: self.tgt.bssid, modify_mask: mask, flags: 0, ty: k::STA_TYPE_LINK, flags_msk: k::STA_FLG_LEGACY_MSK, aid, queues }
    }

    fn mac_cmd(&self, action: u32, bssid: [u8; 6], assoc: bool) -> k::Mac {
        let b = self.bcn;
        let offs = u64::from(b.dtim_count) * u64::from(b.bi) * 1024;
        k::Mac {
            action,
            mac: self.mac,
            bssid,
            five: self.tgt.chan > 14,
            cap: self.tgt.cap,
            assoc,
            aid: if assoc || bssid != [0; 6] { self.aid } else { 0 },
            bi: b.bi.max(100),
            dtim_period: b.dtim_period,
            dtim_tsf: b.tsf.wrapping_add(offs),
            dtim_time: b.gp2.wrapping_add(offs as u32),
            beacon_ts: b.gp2,
        }
    }

    fn sta_ok(&mut self, what: &str) -> bool {
        let st = get32(&self.rsp, 0);
        if self.rsp_len < 4 || st & 0xFF != k::ADD_STA_SUCCESS {
            dnote!(self.bus, "IWL9.sta res=fail step={} status={:#x}", what, st);
            let _ = what;
            self.cx_fail(4, "add_sta");
            return false;
        }
        true
    }

    /// 접속 준비 (리눅스 `assign_vif_chanctx` → `bss_info(BSSID)` → `sta_state(NONE)` → 큐 → `mgd_prepare_tx`)
    fn cx_setup(&mut self, s: u8, now: u32) {
        let mut b = [0u8; 160];
        let ok = match s {
            0 => {
                let n = k::phy_ctx(&mut b, k::ACT_ADD, self.tgt.chan as u8, self.tx_ant, self.rx_ant);
                self.have |= HAVE_PHY;
                self.send(Own::Cx, k::C_PHY_CONTEXT, &b[..n])
            }
            1 => {
                let n = k::binding(&mut b, k::ACT_ADD);
                self.have |= HAVE_BIND;
                self.send(Own::Cx, k::C_BINDING, &b[..n])
            }
            // `assign_vif_chanctx`: BINDING 뒤 MAC 전원 ("전원을 시간 몫보다 먼저 — 아니면 펌웨어가 투덜댐")
            2 => {
                // BINDING 응답: 리눅스 `iwl_mvm_binding_update` 는 `send_cmd_pdu_status` 로 0 이 아니면 실패로 본다
                if self.rsp_len >= 4 && get32(&self.rsp, 0) != 0 {
                    dnote!(self.bus, "IWL9.bind res=fail status={:#x}", get32(&self.rsp, 0));
                    self.cx_fail(5, "binding");
                    return;
                }
                let n = k::mac_power(&mut b);
                self.send(Own::Cx, k::C_MAC_PM_POWER, &b[..n])
            }
            3 => {
                self.bcn = Bcn::default();
                let m = self.mac_cmd(k::ACT_MODIFY, self.tgt.bssid, false);
                let n = k::mac_ctx(&mut b, &m);
                self.have |= HAVE_MACB;
                self.send(Own::Cx, k::C_MAC_CONTEXT, &b[..n])
            }
            4 => {
                let st = self.ap_sta(false, 0, 0);
                let n = k::add_sta(&mut b, &st);
                self.have |= HAVE_STA;
                self.send(Own::Cx, k::C_ADD_STA, &b[..n])
            }
            5 => {
                if !self.sta_ok("add") {
                    return;
                }
                // 관리·QoS 없는 데이터 큐 5 (TID 8, FIFO VO): 쓰기 자리 0 → SCD_QUEUE_CFG
                self.bus.dma_write(D_TXQ, &[0u8; RING as usize * k::TFD_SIZE]);
                self.tx_wp = 0;
                self.tx_rp = 0;
                self.txq_wrptr(k::Q_MGMT, 0);
                let n = k::scd_txq_cfg(&mut b, k::STA_AP, k::TID_NON_QOS, k::Q_MGMT, true, k::FIFO_VO);
                self.have |= HAVE_Q;
                self.send(Own::Cx, k::C_SCD_QUEUE_CFG, &b[..n])
            }
            6 => {
                self.tx_live = true;
                let st = self.ap_sta(true, k::STA_MODIFY_QUEUES, 0);
                let n = k::add_sta(&mut b, &st);
                self.send(Own::Cx, k::C_ADD_STA, &b[..n])
            }
            7 => {
                if !self.sta_ok("queues") {
                    return;
                }
                self.prot_started = false;
                self.rsp_len = 0;
                let n = k::time_event(&mut b, true, 0);
                self.send(Own::Cx, k::C_TIME_EVENT, &b[..n])
            }
            _ => {
                match k::parse_te_rsp(&self.rsp[..self.rsp_len]) {
                    Some((st, uid)) => {
                        self.te_uid = uid;
                        self.te_live = st == 0;
                        dnote!(self.bus, "IWL9.te add status={} uid={}", st, uid);
                    }
                    None => dnote!(self.bus, "IWL9.te add res=fail len={}", self.rsp_len),
                }
                self.cx = Cx::Prot(now);
                return;
            }
        };
        if ok {
            self.cx = Cx::Setup(s + 1);
        }
    }

    /// 결합 뒤 (`sta_state(ASSOC)` → `bss_info_changed(ASSOC)`): STA(aid) → 비콘 하나 기다려 MAC(결합·DTIM) → 시간 몫 → 시간 사건 지우기
    fn cx_bss(&mut self, s: u8, now: u32) {
        let mut b = [0u8; 160];
        let ok = match s {
            0 => {
                let st = self.ap_sta(true, 0, self.aid);
                let n = k::add_sta(&mut b, &st);
                self.send(Own::Cx, k::C_ADD_STA, &b[..n])
            }
            1 => {
                let fresh = (self.bcn.t.wrapping_sub(self.bss_t0) as i32) >= 0 && self.bcn.bi > 0 && self.bcn.t != 0;
                if !fresh && now.wrapping_sub(self.bss_t0) < BCN_WAIT_MS {
                    return;
                }
                let have = self.bcn.t != 0;
                dnote!(self.bus, "IWL9.bss aid={} beacon={} fresh={} bi={} dtim={}/{}", self.aid, u8::from(have), u8::from(fresh), self.bcn.bi, self.bcn.dtim_count, self.bcn.dtim_period);
                // 비콘을 하나도 못 봤으면 리눅스처럼 결합 표시 없이 aid 만 (DTIM 을 모름)
                let m = self.mac_cmd(k::ACT_MODIFY, self.tgt.bssid, have);
                let n = k::mac_ctx(&mut b, &m);
                self.have |= HAVE_ASSOC;
                self.send(Own::Cx, k::C_MAC_CONTEXT, &b[..n])
            }
            // `bss_info_changed(ASSOC)`: MAC 뒤 MAC 전원
            2 => {
                let n = k::mac_power(&mut b);
                self.send(Own::Cx, k::C_MAC_PM_POWER, &b[..n])
            }
            3 => {
                if self.img.has_capa(fw::CAPA_DYNAMIC_QUOTA) {
                    self.cx = Cx::Bss(4);
                    return;
                }
                let n = k::time_quota(&mut b, true);
                self.have |= HAVE_QUOTA;
                self.send(Own::Cx, k::C_TIME_QUOTA, &b[..n])
            }
            4 => {
                if !self.te_live {
                    self.cx = Cx::Bss(5);
                    return;
                }
                self.te_live = false;
                let n = k::time_event(&mut b, false, self.te_uid);
                self.send(Own::Cx, k::C_TIME_EVENT, &b[..n])
            }
            _ => {
                dnote!(self.bus, "IWL9.conn res=ok ch={} aid={}", self.tgt.chan, self.aid);
                self.linked = true;
                self.lost = false;
                self.saw_bcn = false;
                self.last_bcn = now;
                self.cx = Cx::Done;
                return;
            }
        };
        if ok {
            self.cx = Cx::Bss(s + 1);
        }
    }

    /// 앞 접속 정리 (`iwl_mvm_rm_sta` · `unassign_vif_chanctx`, 올린 것만): 시간 사건 → MAC(결합 아님) → 시간 몫 → 비우기 → 큐 끔 → STA → BINDING → PHY → MAC(BSSID 비움)
    fn cx_tear(&mut self, s: u8) {
        let mut b = [0u8; 160];
        let (bit, ok) = match s {
            0 if self.te_live => {
                self.te_live = false;
                let n = k::time_event(&mut b, false, self.te_uid);
                (0, self.send(Own::Cx, k::C_TIME_EVENT, &b[..n]))
            }
            1 if self.have & HAVE_ASSOC != 0 => {
                let m = self.mac_cmd(k::ACT_MODIFY, self.tgt.bssid, false);
                let n = k::mac_ctx(&mut b, &m);
                (HAVE_ASSOC, self.send(Own::Cx, k::C_MAC_CONTEXT, &b[..n]))
            }
            2 if self.have & HAVE_QUOTA != 0 => {
                let n = k::time_quota(&mut b, false);
                (HAVE_QUOTA, self.send(Own::Cx, k::C_TIME_QUOTA, &b[..n]))
            }
            3 if self.have & HAVE_Q != 0 => {
                let n = k::txpath_flush(&mut b, 1 << k::Q_MGMT);
                (0, self.send(Own::Cx, k::C_TXPATH_FLUSH, &b[..n]))
            }
            4 if self.have & HAVE_Q != 0 => {
                self.tx_live = false;
                let n = k::scd_txq_cfg(&mut b, k::STA_AP, k::TID_NON_QOS, k::Q_MGMT, false, 0);
                (HAVE_Q, self.send(Own::Cx, k::C_SCD_QUEUE_CFG, &b[..n]))
            }
            5 if self.have & HAVE_STA != 0 => {
                let n = k::remove_sta(&mut b, k::STA_AP);
                (HAVE_STA, self.send(Own::Cx, k::C_REMOVE_STA, &b[..n]))
            }
            6 if self.have & HAVE_BIND != 0 => {
                let n = k::binding(&mut b, k::ACT_REMOVE);
                (HAVE_BIND, self.send(Own::Cx, k::C_BINDING, &b[..n]))
            }
            7 if self.have & HAVE_PHY != 0 => {
                let n = k::phy_ctx(&mut b, k::ACT_REMOVE, self.tgt.chan as u8, self.tx_ant, self.rx_ant);
                (HAVE_PHY, self.send(Own::Cx, k::C_PHY_CONTEXT, &b[..n]))
            }
            8 if self.have & HAVE_MACB != 0 => {
                let m = self.mac_cmd(k::ACT_MODIFY, [0; 6], false);
                let n = k::mac_ctx(&mut b, &m);
                (HAVE_MACB, self.send(Own::Cx, k::C_MAC_CONTEXT, &b[..n]))
            }
            0..=8 => (0, true),
            _ => {
                self.have = 0;
                self.tx_live = false;
                self.cx = if self.want_cx { Cx::Setup(0) } else { Cx::Idle };
                return;
            }
        };
        if ok {
            self.have &= !bit;
            self.cx = Cx::Tear(s + 1);
        }
    }

    fn reset_link(&mut self) {
        self.tk = None;
        self.gtk = None;
        self.rx_pn.reset();
        self.rx_dup.reset();
        self.reord.reset();
        self.rxd = rx::RxMeta::default();
        self.bcq = false;
        self.grp_tkip = false;
        self.txpn = [0; 6];
        self.port_open = false;
        self.linked = false;
        self.lost = false;
        self.aid = 0;
        self.rxq_head = 0;
        self.rxq_tail = 0;
    }
}

/// 수신 큐에 이더넷 기록을 쌓는 곳 (`iwl9_rx::Sink`). 큐가 꽉 차면 그 기록만 버린다.
struct RxqSink<'a> {
    q: &'a mut [[u8; RXQ_BYTES]; RXQ],
    len: &'a mut [u16; RXQ],
    head: &'a mut usize,
    tail: usize,
}

impl rx::Sink for RxqSink<'_> {
    fn deliver(&mut self, recs: &[u8]) {
        for r in rx::Recs(recs) {
            let next = (*self.head + 1) % RXQ;
            if next == self.tail || r.len() > RXQ_BYTES || r.len() < 14 {
                continue;
            }
            self.q[*self.head][..r.len()].copy_from_slice(r);
            self.len[*self.head] = r.len() as u16;
            *self.head = next;
        }
    }
}

/// 펌웨어 명령 판 표 (묶음 0) 와 이 드라이버의 모양 — 다르면 로그로 남긴다
const VER_EXPECT: &[(&str, u8, u8)] = &[
    ("PHY_CONTEXT", 0x08, 2),
    ("ADD_STA", 0x18, 10),
    ("REMOVE_STA", 0x19, 2),
    ("SCD_QUEUE_CFG", 0x1d, 1),
    ("TXPATH_FLUSH", 0x1e, 1),
    ("MAC_CONTEXT", 0x28, 4),
    ("TIME_EVENT", 0x29, 2),
    ("BINDING", 0x2b, 1),
    ("NVM_ACCESS", 0x88, 3),
    ("TX_CMD", 0x1c, 6),
    ("SCAN_CFG", 0x0c, 2),
    ("SCAN_REQ_UMAC", 0x0d, 8),
    ("PHY_CFG", 0x6a, 2),
];

/// 비콘의 TIM (DTIM 셈, DTIM 주기)
fn tim(f: &[u8]) -> Option<(u32, u32)> {
    let mut o = 36;
    while o + 2 <= f.len() {
        let (id, l) = (f[o], usize::from(f[o + 1]));
        if o + 2 + l > f.len() {
            return None;
        }
        if id == 5 && l >= 2 {
            return Some((u32::from(f[o + 2]), u32::from(f[o + 3])));
        }
        o += 2 + l;
    }
    None
}

impl<B: Bus> WifiDev for Iwl9<'_, B> {
    fn name(&self) -> &'static str {
        self.chip.name
    }

    fn mac(&self) -> [u8; 6] {
        self.mac
    }

    fn poll(&mut self, _now: u32) {
        let now = self.bus.ms();
        match self.state {
            DevState::Off | DevState::Failed(_) => {}
            DevState::Starting => {
                if (now.wrapping_sub(self.wake) as i32) >= 0 {
                    self.init_step();
                }
            }
            DevState::Ready => {
                if (self.pend.is_some() || self.hold || now.wrapping_sub(self.err_at) >= ERR_CHECK_MS) && {
                    self.err_at = now;
                    self.check_fw_error()
                } {
                    self.lost = self.linked;
                    return;
                }
                let t0 = self.bus.ms();
                let f0 = self.rx_frames;
                self.rx_poll(now);
                let t1 = self.bus.ms();
                self.tx_stale(now);
                self.scan_poll(now);
                self.cx_poll(now);
                // 한 번에 5 ms 넘게 걸리면 어디서인지 남긴다 (1218b 2번 PC: 찾는 중 `net 23.30 ms` 한 번)
                let t2 = self.bus.ms();
                if t2.wrapping_sub(now) >= 5 {
                    let (n, by, ids) = self.rx_last;
                    dnote!(
                        self.bus,
                        "IWL9.slow ms={} err_ms={} int={:#x} rx_ms={} (stts={} rb={} wptr={}) rbs={} bytes={} pkts={:#x},{:#x},{:#x},{:#x} frames={} scan={} cx={:?}",
                        t2.wrapping_sub(now),
                        t0.wrapping_sub(now),
                        self.last_int,
                        t1.wrapping_sub(t0),
                        self.rx_t[0],
                        self.rx_t[1],
                        self.rx_t[2],
                        n,
                        by,
                        ids[0],
                        ids[1],
                        ids[2],
                        ids[3],
                        self.rx_frames - f0,
                        u8::from(self.scan_active),
                        self.cx
                    );
                }
                if self.linked && !self.lost && self.saw_bcn && now.wrapping_sub(self.last_bcn) > BEACON_LOSS_MS {
                    dnote!(self.bus, "IWL9.link res=down why=no_beacon");
                    self.lost = true;
                }
            }
        }
    }

    fn state(&self) -> DevState {
        self.state
    }

    fn scan_start(&mut self) -> bool {
        if self.state != DevState::Ready || self.scan_active || self.linked || !matches!(self.cx, Cx::Idle | Cx::Failed(_) | Cx::Tear(_)) {
            return false;
        }
        self.aps.clear();
        self.scan_pass = 0;
        self.scan_sent = false;
        self.scan_done = false;
        self.scan_active = true;
        true
    }

    fn scanning(&self) -> bool {
        self.scan_active
    }

    fn aps(&self) -> &ApList {
        &self.aps
    }

    fn assoc_start(&mut self, ap: &Ap, ssid: &[u8]) -> bool {
        if self.state != DevState::Ready || ssid.len() > 32 || !self.chan_ok(ap.chan) {
            return false;
        }
        if self.scan_active {
            self.scan_active = false;
            if self.pend.is_some_and(|p| p.who == Own::Scan) {
                self.pend = None;
            }
        }
        self.tgt = *ap;
        self.tgt_ssid[..ssid.len()].copy_from_slice(ssid);
        self.tgt_ssid_len = ssid.len();
        self.reset_link();
        self.listen = true;
        self.want_cx = true;
        self.cx = if self.have != 0 { Cx::Tear(0) } else { Cx::Setup(0) };
        true
    }

    fn assoc_state(&self) -> AssocState {
        match self.cx {
            Cx::Idle => AssocState::Idle,
            Cx::Tear(_) if !self.want_cx => AssocState::Idle,
            Cx::Done => AssocState::Done,
            Cx::Failed(c) => AssocState::Failed(c),
            _ => AssocState::Working,
        }
    }

    fn install_key(&mut self, key: &KeyInfo) -> bool {
        if key.len < 16 || self.cx != Cx::Done {
            return false;
        }
        let mut raw = [0u8; 16];
        raw.copy_from_slice(&key.key[..16]);
        if key.pairwise {
            if !key.cipher_ccmp {
                return false;
            }
            self.tk = Some(Aes128::new(&raw));
            self.rx_pn.reset_ptk();
            self.txpn = [0; 6];
        } else if key.cipher_ccmp {
            self.gtk = Some(Aes128::new(&raw));
            self.rx_pn.reset_gtk(key.idx);
            self.grp_tkip = false;
            self.bcq = true;
        } else {
            self.gtk_raw = raw;
            self.gtk = None;
            self.grp_tkip = true;
            self.bcq = true;
        }
        true
    }

    fn port_open(&mut self, open: bool) {
        self.port_open = open;
    }

    fn disassoc(&mut self) {
        if self.state == DevState::Ready && (self.cx == Cx::Done || self.linked) && self.tx_live {
            let mut fr = [0u8; 26];
            fr[0] = 0xC0;
            fr[4..10].copy_from_slice(&self.tgt.bssid);
            fr[10..16].copy_from_slice(&self.mac);
            fr[16..22].copy_from_slice(&self.tgt.bssid);
            fr[24] = 3;
            let _ = self.tx_mgmt(&fr);
        }
        if self.pend.is_some_and(|p| p.who == Own::Cx) {
            self.pend = None;
            self.hold = false;
            self.release();
        }
        self.want_cx = false;
        self.listen = false;
        self.reset_link();
        self.cx = if (self.have != 0 || self.te_live) && self.state == DevState::Ready { Cx::Tear(0) } else { Cx::Idle };
    }

    fn tx_eth(&mut self, eth: &[u8]) -> bool {
        if self.state != DevState::Ready || self.cx != Cx::Done || eth.len() < 14 {
            return false;
        }
        let eapol = eth[12] == 0x88 && eth[13] == 0x8E;
        if !eapol && !(self.port_open && self.tk.is_some()) {
            return false;
        }
        self.tx_data(eth)
    }

    fn rx_eth(&mut self, buf: &mut [u8]) -> usize {
        if self.rxq_head == self.rxq_tail {
            return 0;
        }
        let n = usize::from(self.rxq_len[self.rxq_tail]).min(buf.len());
        buf[..n].copy_from_slice(&self.rxq[self.rxq_tail][..n]);
        self.rxq_tail = (self.rxq_tail + 1) % RXQ;
        n
    }

    fn link_lost(&self) -> bool {
        self.lost
    }
}

#[cfg(test)]
#[path = "iwl9_tests.rs"]
mod tests;
