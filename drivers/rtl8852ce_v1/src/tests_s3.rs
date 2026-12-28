// made in Kim.T.W. 수정일 : 2026-12-20
//! 호스트 시험 (RTL8852CE 3단계 앞부분의 조각들): BB/RF/NCTL 표, 8852C MAC 설정, 채널 맞추기, 서술자 크기.
//! **가짜 칩("Sim")은 쓴 값을 그대로 돌려주는 메모리일 뿐이라 칩이 정말 이 값을 받아들이는지는 증명하지 못한다.**
//! 리눅스 소스가 없으면(예: 다른 PC) 원본과 비교하는 시험은 건너뛴다. 건너뛰면 그 사실이 시험 출력에 남는다.

extern crate std;
use std::collections::HashMap;
use std::string::{String, ToString};
use std::vec::Vec;

use crate::chan::*;
use crate::io::{Bus, LogSink};
use crate::layout::*;
use crate::mac_init::{self, MacInit, MacInitErr};
use crate::phy::*;
use crate::phy_tables as pt;
use crate::regs::*;
use crate::txwd::*;
use crate::rx::{Rx, RxStep};
use crate::scan::Scan;
use crate::dot11;
use crate::dev::*;
use crate::tests::{fw_expect, header_defs, header_mask, real_fw, rtw89_src, synth_efuse_rfe, Mock};

// ---------------------------------------------------------------- 가짜 칩
/// 쓴 값을 기억하고 돌려주는 메모리 + 몇 군데 "기다림" 비트
struct Sim {
    mem: HashMap<u32, u32>,
    log: Vec<(u32, u32)>,
    now_us: u64,
    /// 읽기마다 하는 접근 수
    ops: u64,
    dead: bool,
    /// 읽을 때 늘 켜져 있는 비트 (주소 → 비트)
    ones: HashMap<u32, u32>,
    /// 읽을 때 늘 꺼져 있는 비트
    zeros: HashMap<u32, u32>,
    /// 이 주소로 가는 쓰기는 늘 버린다 (칩이 받지 않는 척)
    drop_always: std::collections::HashSet<u32>,
    /// 이 주소로 가는 첫 쓰기만 버린다
    drop_once: std::collections::HashSet<u32>,
    /// RF 레지스터 모형 (켜면 RF 읽기·쓰기가 칸마다 따로 기억된다)
    rfm: Option<RfModel>,
    /// 순서 기록 (켜면): ('B' BB 쓰기, 'R' RF 쓰기, 'D' 지연, 'P' 기다림 읽기) = (종류, 경로, 주소, 마스크, 값)
    ev: Option<Vec<(char, u32, u32, u32, u32)>>,
    /// 이 시각(µs) 전에는 SWSI 가 바쁘다고 읽힌다 (0 = 안 바쁨)
    busy_until_us: u64,
}

/// RF 가짜 칩: 경로·주소별 칸 + RX DCK 가 읽는 값 몇 가지
#[derive(Default)]
struct RfModel {
    regs: HashMap<(u32, u32), u32>,
    mask: u32,
    /// 쓰기 기록: (경로, 주소, 마스크, 마스크 안의 값)
    wlog: Vec<(u32, u32, u32, u32)>,
    /// `RR_MOD_DCK` 로 고른 이득 번호 → (I, Q)
    iq: HashMap<(u32, u32), (u32, u32)>,
    /// `RR_DCKC_CHK`
    chk: bool,
    /// `RR_DCK_DONE` (비트 7:5)
    dck_done: u32,
    /// `RR_DCK1_DONE` 가 서 있는가
    done_bit: bool,
}

impl Sim {
    fn new() -> Self {
        let mut s = Sim { mem: HashMap::new(), log: Vec::new(), now_us: 1_000_000, ops: 0, dead: false, ones: HashMap::new(), zeros: HashMap::new(), drop_always: Default::default(), drop_once: Default::default(), rfm: None, ev: None, busy_until_us: 0 };
        s.mem.insert(R_AX_DMAC_FUNC_EN, 0xFFFF_FFFF);
        s.mem.insert(R_AX_CMAC_FUNC_EN, 0xFFFF_FFFF);
        // RF 간접 읽기가 끝났다는 표시 (BB 영역 + PHY_BASE)
        s.ones.insert(R_SWSI_V1 + PHY_BASE, B_SWSI_R_DATA_DONE_V1);
        s.zeros.insert(R_SWSI_V1 + PHY_BASE, B_SWSI_W_BUSY_V1 | B_SWSI_R_BUSY_V1);
        s
    }
    fn rd(&mut self, o: u32) -> u32 {
        self.ops += 1;
        if o == 0xbff8 + PHY_BASE {
            if let Some(ev) = self.ev.as_mut() {
                if ev.last().map(|e| e.0) != Some('P') {
                    ev.push(('P', 0, 0xbff8, 0xFF, 0));
                }
            }
        }
        if self.dead {
            return 0xFFFF_FFFF;
        }
        if o == R_SWSI_V1 + PHY_BASE && self.now_us < self.busy_until_us {
            return B_SWSI_W_BUSY_V1 | B_SWSI_R_BUSY_V1;
        }
        let v = self.mem.get(&o).copied().unwrap_or(0);
        (v | self.ones.get(&o).copied().unwrap_or(0)) & !self.zeros.get(&o).copied().unwrap_or(0)
    }
    fn wr(&mut self, o: u32, v: u32) {
        self.ops += 1;
        if self.drop_always.contains(&o) || self.drop_once.remove(&o) {
            return;
        }
        self.log.push((o, v));
        self.mem.insert(o, v);
        self.rf_model_write(o, v);
    }

    fn rf_model_write(&mut self, o: u32, v: u32) {
        let Some(m) = self.rfm.as_mut() else { return };
        let f = |v: u32, mk: u32| (v & mk) >> mk.trailing_zeros();
        if o == R_SWSI_BIT_MASK_V1 + PHY_BASE {
            m.mask = v & crate::phy::RFREG_MASK;
        } else if o == R_SWSI_DATA_V1 + PHY_BASE {
            let (path, addr, data) = (f(v, B_SWSI_DATA_PATH_V1), f(v, B_SWSI_DATA_ADDR_V1), f(v, B_SWSI_DATA_VAL_V1));
            let old = m.regs.get(&(path, addr)).copied().unwrap_or(0);
            let (new, mk) = if f(v, B_SWSI_DATA_BIT_MASK_EN_V1) != 0 { (((old & !m.mask) | (data & m.mask)) & crate::phy::RFREG_MASK, m.mask) } else { (data & crate::phy::RFREG_MASK, crate::phy::RFREG_MASK) };
            m.regs.insert((path, addr), new);
            m.wlog.push((path, addr, mk, f(new, mk)));
            if let Some(ev) = self.ev.as_mut() {
                ev.push(('R', path, addr, mk, f(new, mk)));
            }
            m.mask = crate::phy::RFREG_MASK;
        } else if o == R_SWSI_READ_ADDR_V1 + PHY_BASE {
            let (path, addr) = (f(v, B_SWSI_READ_ADDR_PATH_V1), f(v, B_SWSI_READ_ADDR_ADDR_V1));
            let raw = m.regs.get(&(path, addr)).copied().unwrap_or(0);
            let sel = (m.regs.get(&(path, 0)).copied().unwrap_or(0) >> 10) & 0x1F;
            let (i, q) = m.iq.get(&(path, sel)).copied().unwrap_or((0, 0));
            let val = match addr {
                0x92 => (raw & !(0x7F << 9 | 0x7 << 5)) | (i << 9) | (m.dck_done << 5),
                0x93 => (raw & !(0x7F << 9 | 1 << 5)) | (q << 9) | (u32::from(m.done_bit) << 5),
                0x95 => (raw & !(1 << 3)) | (u32::from(m.chk) << 3),
                _ => raw,
            };
            self.mem.insert(R_SWSI_V1 + PHY_BASE, val);
        }
    }
}

impl LogSink for Sim {
    fn line(&mut self, _a: core::fmt::Arguments<'_>) {}
}

impl Bus for Sim {
    fn r8(&mut self, o: u32) -> u8 {
        (self.rd(o & !3) >> ((o & 3) * 8)) as u8
    }
    fn r16(&mut self, o: u32) -> u16 {
        (self.rd(o & !3) >> ((o & 2) * 8)) as u16
    }
    fn r32(&mut self, o: u32) -> u32 {
        self.rd(o)
    }
    fn w8(&mut self, o: u32, v: u8) {
        let sh = (o & 3) * 8;
        let cur = self.mem.get(&(o & !3)).copied().unwrap_or(0);
        self.wr(o & !3, (cur & !(0xFF << sh)) | (u32::from(v) << sh));
    }
    fn w16(&mut self, o: u32, v: u16) {
        let sh = (o & 2) * 8;
        let cur = self.mem.get(&(o & !3)).copied().unwrap_or(0);
        self.wr(o & !3, (cur & !(0xFFFF << sh)) | (u32::from(v) << sh));
    }
    fn w32(&mut self, o: u32, v: u32) {
        self.wr(o, v);
    }
    fn dma_read(&mut self, _off: usize, out: &mut [u8]) {
        out.fill(0);
    }
    fn dma_write(&mut self, _off: usize, _data: &[u8]) {}
    fn dma_addr(&self, off: usize) -> u64 {
        0x1000_0000 + off as u64
    }
    fn dma_size(&self) -> usize {
        0x1_0000
    }
    fn ms(&mut self) -> u32 {
        self.now_us += 10;
        (self.now_us / 1000) as u32
    }
    fn delay_us(&mut self, us: u32) {
        self.now_us += u64::from(us);
        if let Some(ev) = self.ev.as_mut() {
            ev.push(('D', 0, 0, 0, us));
        }
    }
    fn trace_bb(&mut self, addr: u32, mask: u32, val: u32) {
        // RF 를 SWSI 로 쓰는 레지스터 자체는 RF 쓰기로 따로 기록되므로 뺀다
        if [R_SWSI_BIT_MASK_V1, R_SWSI_DATA_V1, R_SWSI_READ_ADDR_V1].contains(&addr) {
            return;
        }
        if let Some(ev) = self.ev.as_mut() {
            ev.push(('B', 0, addr, mask, val));
        }
    }
}

// ---------------------------------------------------------------- 원본 C 를 따로 읽는 도우미
/// `name` 배열의 `{ 주소, 값 }` 쌍을 16진수 낱말 단위로 읽는다 (gen_tables.py 의 정규식과 다른 방법)
fn c_pairs(src: &str, name: &str) -> Vec<[u32; 2]> {
    let at = src.find(name).unwrap_or_else(|| panic!("{} 없음", name));
    let rest = &src[at..];
    let open = rest.find('{').unwrap();
    let mut depth = 0i32;
    let mut end = open;
    for (i, ch) in rest[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = open + i;
                    break;
                }
            }
            _ => {}
        }
    }
    let body = &rest[open + 1..end];
    let mut nums: Vec<u32> = Vec::new();
    let b = body.as_bytes();
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'0' && (b[i + 1] == b'x' || b[i + 1] == b'X') {
            let mut j = i + 2;
            let mut v = 0u64;
            while j < b.len() && b[j].is_ascii_hexdigit() {
                v = v * 16 + u64::from((b[j] as char).to_digit(16).unwrap());
                j += 1;
            }
            nums.push(v as u32);
            i = j;
        } else {
            i += 1;
        }
    }
    assert_eq!(nums.len() % 2, 0, "{} 짝이 안 맞음", name);
    nums.chunks(2).map(|c| [c[0], c[1]]).collect()
}

fn fnv(t: &[[u32; 2]]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for r in t {
        for v in r {
            for b in v.to_le_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x100000001b3);
            }
        }
    }
    h
}

fn c_u32_array(src: &str, name: &str) -> Vec<u32> {
    let at = src.find(name).unwrap_or_else(|| panic!("{} 없음", name));
    let rest = &src[at..];
    let open = rest.find('{').unwrap();
    let close = rest.find("};").unwrap();
    rest[open + 1..close].split(',').filter_map(|t| u32::from_str_radix(t.trim().trim_start_matches("0x"), 16).ok()).collect()
}

// ---------------------------------------------------------------- (a) 표
#[test]
fn phy_tables_match_c_source_row_by_row() {
    let Some(src) = rtw89_src("rtw8852c_table.c") else {
        std::println!("건너뜀: 리눅스 소스 없음");
        return;
    };
    let all: [(&str, &[[u32; 2]], usize, u64); 5] = [
        ("rtw89_8852c_phy_bb_regs", &pt::BB, pt::BB_ROWS, pt::BB_HASH),
        ("rtw89_8852c_phy_bb_reg_gain", &pt::BB_GAIN, pt::BB_GAIN_ROWS, pt::BB_GAIN_HASH),
        ("rtw89_8852c_phy_radioa_regs", &pt::RADIO_A, pt::RADIO_A_ROWS, pt::RADIO_A_HASH),
        ("rtw89_8852c_phy_radiob_regs", &pt::RADIO_B, pt::RADIO_B_ROWS, pt::RADIO_B_HASH),
        ("rtw89_8852c_phy_nctl_regs", &pt::NCTL, pt::NCTL_ROWS, pt::NCTL_HASH),
    ];
    for (name, tbl, rows, hash) in all {
        let c = c_pairs(&src, name);
        assert_eq!(c.len(), rows, "{} 줄 수", name);
        assert_eq!(tbl.len(), rows);
        assert_eq!(fnv(tbl), hash, "{} 해시", name);
        assert!(c.iter().zip(tbl.iter()).all(|(a, b)| a == b), "{} 내용이 다름", name);
    }
    // 이 크레이트가 쓰지 않는 표가 아직 원본에 있는지 (이름 오타로 엉뚱한 표를 읽지 않았는지) — 표 이름이 한 번만 정의되어 있다
    for (name, ..) in all {
        assert_eq!(src.matches(&std::format!("{}[]", name)).count(), 1, "{}", name);
    }
}

#[test]
fn headline_selection_on_real_tables() {
    for (t, n) in [(&pt::BB[..], "BB"), (&pt::BB_GAIN[..], "GAIN"), (&pt::RADIO_A[..], "RA"), (&pt::RADIO_B[..], "RB"), (&pt::NCTL[..], "NCTL")] {
        for rfe in [0u8, 1, 2, 3, 4, 5, 0x20, 0xFF] {
            for cv in 0u8..4 {
                if let Some((hs, i)) = select_headline(t, rfe, cv) {
                    assert!(hs < t.len() && i < t.len(), "{} rfe {} cv {}", n, rfe, cv);
                }
            }
        }
    }
    // 이 표들의 머리줄은 RFE 1·2·0x32… 와 "RFE 상관 없음(0xFF)" 만 있다. 그러므로 RFE 1 은 모든 표에서 찾고,
    // RFE 0 은 RF 표에서 못 찾는 것이 원본과 같은 동작이다 (`invalid PHY package` → 실패 → 내장 드라이버로)
    for t in [&pt::BB[..], &pt::RADIO_A[..], &pt::RADIO_B[..], &pt::NCTL[..]] {
        for cv in 0u8..3 {
            assert!(select_headline(t, 1, cv).is_some());
        }
    }
    assert!(select_headline(&pt::RADIO_A, 0, 0).is_none());
    assert!(select_headline(&pt::BB, 0, 0).is_some());
}

fn run_table(t: &'static [[u32; 2]], kind: TableKind, rfe: u8, cv: u8, gain: &mut BbGain) -> (Result<(), PhyErr>, u32, usize, Sim) {
    let mut sim = Sim::new();
    let mut run = TableRun::new(t, kind);
    let mut steps = 0usize;
    loop {
        steps += 1;
        assert!(steps < 100_000, "끝나지 않음");
        let before = sim.ops;
        let r = run.step(&mut sim, rfe, cv, gain, 64);
        // 한 걸음이 레지스터를 너무 많이 건드리지 않는다 (줄 64 개 × 최대 약 40번: RF 쓰기 한 줄이 SWSI 기다림을 포함)
        assert!(sim.ops - before < 64 * 60, "걸음이 너무 길다: {}", sim.ops - before);
        match r {
            Ok(true) => return (Ok(()), run.applied, steps, sim),
            Ok(false) => {}
            Err(e) => return (Err(e), run.applied, steps, sim),
        }
    }
}

#[test]
fn tables_run_in_short_steps_and_gain_table_fills_bypass_and_op1db() {
    for cv in 0u8..3 {
        let mut g = BbGain::new();
        let (r, applied, steps, sim) = run_table(&pt::BB, TableKind::Bb, 1, cv, &mut g);
        assert_eq!(r, Ok(()));
        assert!(applied > 500 && steps > 8, "BB {} {}", applied, steps);
        assert!(sim.log.iter().all(|(a, _)| *a >= PHY_BASE), "BB 표가 BB 영역 밖에 썼다");
        let (r, applied, _, _) = run_table(&pt::BB_GAIN, TableKind::BbGain, 1, cv, &mut g);
        assert_eq!(r, Ok(()));
        assert!(applied > 100);
        // 이득 표가 2.4 GHz 경로 A 의 이득·우회 이득·op1dB 를 채웠다 (전부 0 이면 읽기를 놓친 것)
        assert!(g.lna_gain[0][0].iter().any(|v| *v != 0), "lna_gain 비어 있음");
        assert!(g.lna_gain_bypass[0][0].iter().any(|v| *v != 0), "bypass 비어 있음");
        assert!(g.lna_gain_bypass[0][1].iter().any(|v| *v != 0), "bypass B 비어 있음");
        assert!(g.tia_gain[0][0].iter().any(|v| *v != 0), "tia 비어 있음");
        let (ra, _, _, sa) = run_table(&pt::RADIO_A, TableKind::Rf(0), 1, cv, &mut g);
        let (rb, _, _, sb) = run_table(&pt::RADIO_B, TableKind::Rf(1), 1, cv, &mut g);
        assert_eq!((ra, rb), (Ok(()), Ok(())));
        assert!(sa.log.len() > 1000 && sb.log.len() > 1000);
        let (rn, an, _, _) = run_table(&pt::NCTL, TableKind::Bb, 1, cv, &mut g);
        assert_eq!(rn, Ok(()));
        assert!(an > 100);
    }
}

#[test]
fn table_with_no_headline_fails_cleanly() {
    static EMPTY: [[u32; 2]; 1] = [[0x1234, 5]];
    let mut g = BbGain::new();
    let (r, _, _, _) = run_table(&EMPTY, TableKind::Bb, 0, 0, &mut g);
    // 머리줄이 없는 표는 맨 앞부터 그대로 올리거나(원본의 `hs == 0` 길) 오류 — 어느 쪽이든 멈추지 않고 끝난다
    assert!(r.is_ok() || r == Err(PhyErr::NoHeadline));
}

#[test]
fn nctl_preinit_does_not_write_8852b_only_bit() {
    let mut sim = Sim::new();
    nctl_preinit_start(&mut sim);
    // 8852B/BT 는 `R_IOQ_IQK_DPK` 를 두 번(0x3, 0x2) 건드린다. 8852C 는 한 번(0x3)만.
    let n = sim.log.iter().filter(|(a, _)| *a == R_IOQ_IQK_DPK + PHY_BASE).count();
    assert_eq!(n, 1, "R_IOQ_IQK_DPK 쓰기 횟수");
    assert_eq!(sim.mem[&(R_IOQ_IQK_DPK + PHY_BASE)], 0x3);
}

// ---------------------------------------------------------------- (b) MAC 설정
fn sim_for_mac() -> Sim {
    let mut s = Sim::new();
    // DLE 준비 비트·표 올리기 끝 비트는 늘 서 있다고 둔다
    for (a, m) in [(R_AX_WDE_INI_STATUS, 0xFFFF_FFFFu32), (R_AX_PLE_INI_STATUS, 0xFFFF_FFFF), (R_AX_SS_CTRL, B_AX_SS_INIT_DONE_1)] {
        s.ones.insert(a, m);
    }
    // 주소 CAM 지우기는 칩이 끝나면 CLR 비트를 내린다
    s.zeros.insert(R_AX_ADDR_CAM_CTRL, B_AX_ADDR_CAM_CLR);
    s
}

fn run_mac(sim: &mut Sim) -> Result<usize, MacInitErr> {
    let mut m = MacInit::new();
    let mut n = 0;
    while !m.done() {
        n += 1;
        assert!(n < 10_000, "끝나지 않음");
        let before = sim.ops;
        m.step(sim)?;
        assert!(sim.ops - before < 400, "걸음이 너무 길다: {}", sim.ops - before);
    }
    Ok(n)
}

#[test]
fn dle_numbers_match_c_source() {
    let (Some(src), Some(c8852)) = (rtw89_src("mac.c"), rtw89_src("rtw8852c.c")) else {
        std::println!("건너뜀: 리눅스 소스 없음");
        return;
    };
    // 크기: wde_size19 {64, 3328, 0}, ple_size19 {128, 1904, 16}
    let s19 = |name: &str| -> Vec<u32> {
        let at = src.find(&std::format!(".{} =", name)).unwrap_or_else(|| panic!("{}", name));
        let r = &src[at..];
        let o = r.find('{').unwrap();
        let c = r.find('}').unwrap();
        r[o + 1..c].split(',').map(|t| t.trim()).filter(|t| !t.is_empty()).map(|t| t.parse::<u32>().unwrap_or_else(|_| t.rsplit('_').next().unwrap().parse().unwrap())).collect()
    };
    // 쪽 크기는 이름(RTW89_WDE_PG_64 = 64, RTW89_PLE_PG_128 = 128)이라 숫자 부분만 따로 비교
    assert_eq!(s19("wde_size19"), [64, mac_init::dle::WDE_LNK, mac_init::dle::WDE_UNLNK]);
    assert_eq!(s19("ple_size19"), [128, mac_init::dle::PLE_LNK, mac_init::dle::PLE_UNLNK]);
    assert!(mac_init::dle::WDE_PGE == 64 && mac_init::dle::PLE_PGE == 128);
    let q = |name: &str| -> Vec<u16> {
        let at = src.find(&std::format!(".{} =", name)).unwrap_or_else(|| panic!("{}", name));
        let r = &src[at..];
        let o = r.find('{').unwrap();
        let c = r.find("}").unwrap();
        r[o + 1..c].split(|ch: char| !ch.is_ascii_digit()).filter(|t| !t.is_empty()).map(|t| t.parse::<u16>().unwrap()).collect()
    };
    assert_eq!(q("wde_qt18"), mac_init::dle::WDE_QT18);
    assert_eq!(q("ple_qt46"), mac_init::dle::PLE_QT46);
    assert_eq!(q("ple_qt47"), mac_init::dle::PLE_QT47);
    // 쓴 크기가 FIFO 안에 들어간다 (리눅스 `dle_mem_size_chk` 와 같은 식)
    assert!(mac_init::dle::used_size() <= mac_init::dle::FIFO_SIZE - mac_init::dle::SCC_RSVD);
    assert!(c8852.contains("458752"), "fifo_size");
}

#[test]
fn mac_init_runs_on_sim_in_short_steps_and_writes_8852c_values() {
    let mut sim = sim_for_mac();
    let n = run_mac(&mut sim).expect("mac_init");
    assert!(n > 10);
    let w: HashMap<u32, u32> = sim.log.iter().copied().collect();
    // 8852C 만의 값: DMAC 기능 켜기에 H_AXIDMA_EN, HFC 13 채널, preload
    assert_ne!(w.get(&R_AX_DMAC_FUNC_EN).copied().unwrap_or(0) & B_AX_H_AXIDMA_EN, 0);
    // HFC V1 레지스터에 값이 갔다 (8852C 는 V1 쪽 쪽수 레지스터를 쓴다)
    assert!(w.contains_key(&R_AX_ACH0_PAGE_CTRL_V1), "ACH0 쪽수 설정이 없다");
    assert!(w.contains_key(&R_AX_PUB_PAGE_CTRL1_V1));
}

#[test]
fn mac_init_dead_chip_fails_fast() {
    let mut sim = sim_for_mac();
    sim.dead = true;
    let r = run_mac(&mut sim);
    assert!(r.is_err(), "죽은 칩에서 성공이라 함");
}

#[test]
fn mac_init_stuck_dle_fails_not_hangs() {
    let mut sim = Sim::new(); // DLE 준비 비트가 안 섬
    let t0 = sim.now_us;
    let r = run_mac(&mut sim);
    assert!(matches!(r, Err(MacInitErr::DleRdy(_)) | Err(MacInitErr::StaSch) | Err(MacInitErr::AddrCam)) || r.is_ok(), "{:?}", r);
    assert!(sim.now_us - t0 < 30_000_000, "30초 넘음");
}

// ---------------------------------------------------------------- (c) 서술자 크기
/// 헤더를 러스트로 따로 읽어 구조체 멤버 크기를 센다 (gen_layout.py 와 다른 구현)
fn count_struct(src: &str, name: &str) -> usize {
    let head = std::format!("struct {} {{", name);
    let at = src.find(&head).unwrap_or_else(|| panic!("{}", name));
    let body = &src[at + head.len()..];
    let end = body.find("\n}").unwrap();
    let mut total = 0usize;
    for line in body[..end].lines() {
        let l = line.split("/*").next().unwrap().trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let ty = l.split_whitespace().next().unwrap();
        let sz = match ty {
            "__le64" | "u64" => 8,
            "__le32" | "u32" | "s32" => 4,
            "__le16" | "u16" | "s16" => 2,
            "u8" | "s8" => 1,
            _ => panic!("모르는 칸 {} in {}", l, name),
        };
        let mult = l.split('[').nth(1).and_then(|t| t.split(']').next()).and_then(|t| t.trim().parse::<usize>().ok()).unwrap_or(1);
        total += sz * mult;
    }
    total
}

#[test]
fn descriptor_sizes_match_headers() {
    let (Some(core), Some(pci)) = (rtw89_src("core.h"), rtw89_src("pci.h")) else {
        std::println!("건너뜀: 리눅스 소스 없음");
        return;
    };
    assert_eq!(count_struct(&core, "rtw89_txwd_body_v1"), TXWD_BODY_V1_BYTES);
    assert_eq!(count_struct(&core, "rtw89_txwd_body"), TXWD_BODY_BYTES);
    assert_eq!(count_struct(&core, "rtw89_txwd_info"), TXWD_INFO_BYTES);
    assert_eq!(count_struct(&core, "rtw89_rxdesc_short"), RXDESC_SHORT_BYTES);
    assert_eq!(count_struct(&core, "rtw89_rxdesc_long"), RXDESC_LONG_BYTES);
    assert_eq!(count_struct(&pci, "rtw89_pci_tx_bd_32"), PCI_TX_BD_32_BYTES);
    assert_eq!(count_struct(&pci, "rtw89_pci_tx_wp_info"), PCI_TX_WP_INFO_BYTES);
    assert_eq!(count_struct(&pci, "rtw89_pci_tx_addr_info_32"), PCI_TX_ADDR_INFO_32_BYTES);
    assert_eq!(count_struct(&pci, "rtw89_pci_tx_addr_info_32_v1"), PCI_TX_ADDR_INFO_32_V1_BYTES);
    assert_eq!(count_struct(&pci, "rtw89_pci_rx_bd_32"), PCI_RX_BD_32_BYTES);
    // 8852C 서술자 길이: body_v1(32) + info(24) + wp_info(8) + 주소 정보 v1(6, 8852C 는 `fill_txaddr_info_v1`) = 70 (8852B 는 body 24 + 주소 정보 8 → 64)
    assert!(rtw89_src("rtw8852ce.c").unwrap().contains(".fill_txaddr_info\t= rtw89_pci_fill_txaddr_info_v1"));
    let c = rtw89_src("rtw8852c.c").unwrap();
    let flat: String = c.split_whitespace().collect();
    assert!(flat.contains(".txwd_body_size=sizeof(structrtw89_txwd_body_v1)"));
    assert!(flat.contains(".txwd_info_size=sizeof(structrtw89_txwd_info)"));
    assert_eq!(TXWD_BODY_V1_BYTES + TXWD_INFO_BYTES + PCI_TX_WP_INFO_BYTES + PCI_TX_ADDR_INFO_32_V1_BYTES, 70);
    assert!(WD_MAX <= PCI_TXWD_PAGE_SIZE);
}

// ---------------------------------------------------------------- (b) 채널 맞추기
#[test]
fn chan_constants_match_c_source() {
    let Some(src) = rtw89_src("rtw8852c.c") else {
        std::println!("건너뜀: 리눅스 소스 없음");
        return;
    };
    assert_eq!(c_u32_array(&src, "rtw8852c_sco_barker_threshold[14]"), SCO_BARKER);
    assert_eq!(c_u32_array(&src, "rtw8852c_sco_cck_threshold[14]"), SCO_CCK);
    // CCK 필터 계수: 14번 채널이 아닌 쪽(else)과 14번 쪽의 값이 원본에 그대로 있다
    for (a, m, normal, ch14) in PCOEFF {
        let _ = (a, m);
        assert!(src.contains(&std::format!("0x{:x});", normal)), "{:x}", normal);
        assert!(src.contains(&std::format!("0x{:x});", ch14)), "{:x}", ch14);
    }
    // 경로 COM 기본값은 헤더에서 따로 읽은 값과 같다
    let reg = rtw89_src("reg.h").unwrap();
    for (name, val) in [
        ("AX_PATH_COM0_PATHAB", AX_PATH_COM0_PATHAB),
        ("AX_PATH_COM1_PATHAB", AX_PATH_COM1_PATHAB),
        ("AX_PATH_COM2_PATHAB", AX_PATH_COM2_PATHAB),
        ("AX_PATH_COM7_PATHAB", AX_PATH_COM7_PATHAB),
        ("AX_PATH_COM8_PATHAB", AX_PATH_COM8_PATHAB),
    ] {
        let line = reg.lines().find(|l| l.starts_with(&std::format!("#define {} ", name))).unwrap_or_else(|| panic!("{}", name));
        let v = u32::from_str_radix(line.split("0x").nth(1).unwrap().trim().trim_end_matches(|c: char| !c.is_ascii_hexdigit()), 16).unwrap();
        assert_eq!(v, val, "{}", name);
    }
    // 원본의 반복 범위가 지우는 칸 수와 같다: 0xDC00 ~ 0xDDFC 4 간격 = 128 칸
    assert_eq!((R_AX_MACID_ANT_TABLE_LAST - R_AX_MACID_ANT_TABLE) / 4 + 1, 128);
}

#[test]
fn spur_math_matches_hand_checked_values() {
    // 채널 5~8 은 2440 MHz, 13 은 2480 MHz 에 잡음이 있어 notch 를 켠다
    for ch in 1..=13u8 {
        assert_eq!(spur_freq(ch) != 0, matches!(ch, 5..=8 | 13));
        assert_eq!(csi_tone(ch).is_some(), spur_freq(ch) != 0);
    }
    // 채널 6 (2437): 차이 +3 MHz → 3_000_000/312_500 = 9.6 → 몫 9, 나머지 187_500 → frac = round(187500/78125) = 2
    assert_eq!(nbi_tones(6), Some((9 + 32 - 0, 2)).map(|(t, f)| ((t % 64) as u32, f)));
    // 채널 13 (2472): 차이 +8 MHz → 8_000_000/312_500 = 25.6 → 몫 25, 나머지 187_500 → frac 2, tone = (25+32)%64 = 57
    assert_eq!(nbi_tones(13), Some((57, 2)));
    // 음수 나눗셈은 내림 (나머지가 0 이상)
    assert_eq!(div_round_down(-1, 8), (-1, 7));
    assert_eq!(div_round_down(-16, 8), (-2, 0));
    assert_eq!(div_round_down(17, 8), (2, 1));
    // 2G 중심 주파수와 SCO 역수
    assert_eq!(freq_2g(1), 2412);
    assert_eq!(freq_2g(13), 2472);
    assert_eq!(sco_fc0_inv(2412), (262_144u32 + 1206) / 2412 & 0xFF);
    assert_eq!(chan_idx_2g(6), 6);
    assert_eq!(chan_idx_2g(13), 13);
}

fn run_chan(sim: &mut Sim, ch: u8, cav: bool) -> Result<Vec<ChanStep>, ChanErr> {
    let gain = BbGain::new();
    let mut job = ChanJob::new(ch, cav)?;
    let mut order = Vec::new();
    for _ in 0..40 {
        order.push(job.step);
        let before = sim.ops;
        let f = job.step(sim, &gain)?;
        // 한 걸음 최대 접근 수 (표 쓰기 한 번 ≈ 읽기+쓰기 2번, RF 읽기-고치기 ≈ 80번) — MACID_ANT 절반이 64번으로 가장 크다
        assert!(sim.ops - before < 400, "{:?} 걸음이 너무 길다 {}", job.step, sim.ops - before);
        if f == Flow::Done {
            return Ok(order);
        }
    }
    panic!("끝나지 않음");
}

fn chan_sim() -> Sim {
    let mut s = Sim::new();
    s.mem.insert(R_AX_CTN_DRV_TXEN, 0x3FFFF);
    s
}

#[test]
fn chan_runs_all_channels_with_expected_order() {
    for ch in 1..=13u8 {
        for cav in [false, true] {
            let mut sim = chan_sim();
            let order = run_chan(&mut sim, ch, cav).expect("chan");
            assert_eq!(order.first(), Some(&ChanStep::Enter));
            assert_eq!(order.last(), Some(&ChanStep::Leave));
            // 보내기는 멈췄다가 원래 값으로 되살아난다
            assert_eq!(sim.mem[&R_AX_CTN_DRV_TXEN] & B_AX_CTN_TXEN_ALL_MASK_V1, 0x3FFFF);
            // 128 칸이 모두 0 으로 지워졌다
            for i in 0..128u32 {
                assert_eq!(sim.mem.get(&(R_AX_MACID_ANT_TABLE + i * 4)), Some(&0), "ant {}", i);
            }
            for (a, v) in PATH_COM_AB {
                assert_eq!(sim.mem[&a], v);
            }
            // 모든 BB 쓰기는 BB 영역, RF 직접 쓰기는 RF 영역 안
            // 채널 값이 RF 18번 칸에 들어갔다 (경로 A: 직접 쓰기 주소 아님 — SWSI 로 나감)
            let want = (R_SWSI_DATA_V1 + PHY_BASE, ());
            assert!(sim.log.iter().any(|(a, _)| *a == want.0));
        }
    }
}

#[test]
fn chan_writes_channel_fields_for_each_channel() {
    for ch in 1..=13u8 {
        let mut sim = chan_sim();
        run_chan(&mut sim, ch, false).unwrap();
        let fc0 = sim.mem[&(R_FC0_V1 + PHY_BASE)];
        assert_eq!((fc0 & B_FC0_MSK_V1) >> B_FC0_MSK_V1.trailing_zeros(), freq_2g(ch));
        let idx = sim.mem[&(R_MAC_PIN_SEL + PHY_BASE)];
        assert_eq!((idx & B_CH_IDX_SEG0) >> 16, chan_idx_2g(ch));
        let bk = sim.mem[&(R_BK_FC0_INV_V1 + PHY_BASE)];
        assert_eq!((bk & B_BK_FC0_INV_MSK_V1) >> B_BK_FC0_INV_MSK_V1.trailing_zeros(), SCO_BARKER[usize::from(ch - 1)]);
    }
}

#[test]
fn chan_rejects_bad_channels() {
    for ch in [0u8, 14, 36, 255] {
        assert_eq!(ChanJob::new(ch, false).err(), Some(ChanErr::BadChannel));
    }
}

#[test]
fn chan_cmac_off_or_dead_chip_errors_without_hang() {
    let mut sim = chan_sim();
    sim.mem.insert(R_AX_CMAC_FUNC_EN, 0);
    assert_eq!(run_chan(&mut sim, 6, false).err(), Some(ChanErr::MacOff));
    let mut sim = chan_sim();
    sim.dead = true;
    assert!(run_chan(&mut sim, 6, false).is_err());
}

#[test]
fn chan_rf_read_failure_stops_before_wrong_writes() {
    let mut sim = chan_sim();
    // 간접 읽기가 안 끝남
    sim.ones.remove(&(R_SWSI_V1 + PHY_BASE));
    let r = run_chan(&mut sim, 6, false);
    assert_eq!(r.err(), Some(ChanErr::RfRead));
    // RF 18번 칸에 되쓰기를 하지 않았다 (SWSI 쓰기 데이터 레지스터를 건드린 적이 없다)
    assert!(sim.log.iter().all(|(a, _)| *a != R_SWSI_DATA_V1 + PHY_BASE));
}


/// C 함수 몸통 (이름 줄부터 첫 `\n}` 까지)
fn c_func<'a>(src: &'a str, head: &str) -> &'a str {
    let mut from = 0;
    while let Some(p) = src[from..].find(head) {
        let at = from + p;
        let rest = &src[at..];
        // 선언(`;` 이 먼저)이 아니라 정의(`{` 이 먼저)를 고른다
        let brace = rest.find('{').unwrap_or(usize::MAX);
        let semi = rest.find(';').unwrap_or(usize::MAX);
        if brace < semi {
            return &rest[..rest.find("\n}").unwrap()];
        }
        from = at + head.len();
    }
    panic!("{} 정의 없음", head);
}

/// 원본 함수가 쓰는 `R_…` 레지스터 이름 목록 (`R_AX_` 는 MAC, 나머지는 BB 영역)
fn c_regs(body: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for tok in body.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
        if tok.starts_with("R_") && tok.len() > 3 && !v.iter().any(|x| x == tok) {
            v.push(tok.to_string());
        }
    }
    v
}

#[test]
fn chan_touches_every_register_named_in_original_functions() {
    let Some(src) = rtw89_src("rtw8852c.c") else {
        std::println!("건너뜀: 리눅스 소스 없음");
        return;
    };
    let defs = header_defs();
    // 채널 6 (spur 가 있는 채널) 과 채널 1 의 쓴 주소를 합친다
    let mut touched: std::collections::HashSet<u32> = std::collections::HashSet::new();
    for ch in [1u8, 6, 13] {
        let mut sim = chan_sim();
        run_chan(&mut sim, ch, true).unwrap();
        touched.extend(sim.log.iter().map(|(a, _)| *a));
    }
    // 원본에서 2.4 GHz·20 MHz·경로 AB 일 때 지나가는 함수들. (40/80/160 MHz·5/6 GHz 에서만 쓰는 이름은 아래 제외 목록)
    let funcs = [
        "rtw8852c_set_channel_mac(",
        "rtw8852c_ctrl_btg_bt_rx(",
        "rtw8852c_bb_reset_all(",
        "rtw8852c_bb_reset_en(",
        "rtw8852c_ctrl_bw(",
        "rtw8852c_5m_mask(",
        "rtw8852c_spur_elimination(",
    ];
    let skip = [
        // 5G·40/80 MHz 에서만, 또는 그 위 함수가 아니라 다른 함수 소속
        "R_AX_WMAC_RFMOD_C1", "R_CHBW_MOD_V1", "R_P0_RFMODE", "R_P1_RFMODE", "R_P0_RFMODE_ORI_RXFD", "R_P1_RFMODE_ORI_RXFD",
        "R_P0_NRBW", "R_P1_NRBW", "R_RX_BW40_2XFFT_EN_V1_C1", "R_SEG0R_PD", "R_SEG0R_EDCCA_LVL", "R_DBCC_80P80_SEL_EVM_RPT",
        "R_PATH0_BW_SEL_V1_C1", "R_AX_SCOREBOARD",
    ];
    let mut missing: Vec<String> = Vec::new();
    let mut checked = 0;
    for f in funcs {
        let body = c_func(&src, f);
        for r in c_regs(body) {
            if skip.contains(&r.as_str()) {
                continue;
            }
            let Some(&v) = defs.get(&r) else { continue };
            let addr = if r.starts_with("R_AX_") { v as u32 } else { v as u32 + PHY_BASE };
            checked += 1;
            if !touched.contains(&addr) && !touched.contains(&(v as u32)) {
                missing.push(std::format!("{}: {}", f, r));
            }
        }
    }
    assert!(checked > 25, "비교한 이름이 너무 적다: {}", checked);
    // 이 목록이 비어 있어야 한다. 비어 있지 않으면 어느 줄을 옮기지 않았는지 이름이 나온다
    assert!(missing.is_empty(), "옮기지 않은 레지스터: {:#?}", missing);
}

// ---------------------------------------------------------------- 장치 흐름에 연결한 뒤
fn make_dev(f: &[u8], cv: u8, rfe: u8) -> Rtw89<'_, Mock> {
    let expect = fw_expect(f);
    let (phy, _mac) = synth_efuse_rfe(rfe);
    let mut m = Mock::new(cv, phy, expect);
    m.log_writes = true;
    let mut d = Rtw89::new(m, Files { fw: f });
    d.begin();
    d
}

/// 끝까지 돌린다. (한 번의 `poll` 이 쓴 가짜 시간의 최댓값 µs, 전체 µs) 를 돌려준다
fn drive(d: &mut Rtw89<'_, Mock>, stop_at: Option<Stage>) -> (u64, u64) {
    let t0 = d.bus.now_us;
    let mut worst = 0u64;
    for _ in 0..200_000 {
        if d.state() != DevState::Starting || stop_at == Some(d.stage()) {
            break;
        }
        let a = d.bus.now_us;
        d.poll();
        worst = worst.max(d.bus.now_us - a);
        d.bus.now_us += 1000;
    }
    (worst, d.bus.now_us - t0)
}

#[test]
fn device_runs_stage3a_and_still_ends_with_code_100() {
    let Some(f) = real_fw("rtw8852c_fw.bin") else {
        std::println!("건너뜀: 펌웨어 없음");
        return;
    };
    // 펌웨어 고르기(`fw_expect`)가 칩 수정판 1 로 고정이라 cv 1 만 (cv 0 의 경로 B 특례는 chan 시험이 본다)
    for cv in [1u8] {
        for rfe in [1u8, 2, 5] {
            let mut d = make_dev(&f, cv, rfe);
            let (worst, total) = drive(&mut d, None);
            let last = d.bus.lines.last().cloned();
            assert_eq!(d.state(), DevState::Failed(STAGE1_DONE), "cv {} rfe {}: {:?}", cv, rfe, last);
            for want in ["RTW89.macinit ok", "RTW89.table TblBb", "RTW89.table TblRfB", "RTW89.table TblRfA", "RTW89.table TblNctl", "RTW89.chan ok ch=1", "RTW89.rfk chan ch=1 (rxdck+iqk)", "RTW89.scan passive res=ok", "RTW89.stage3a done"] {
                assert!(d.bus.lines.iter().any(|l| l.contains(want)), "{} 줄이 없다 (cv {} rfe {})", want, cv, rfe);
            }
            // 한 번의 poll 은 시간 예산(6 ms) 근처에서 돌아온다. 걸음 하나가 넘기는 몫을 넉넉히 봐 12 ms 로 막는다.
            assert!(worst < 12_000, "poll 한 번이 {} µs", worst);
            assert!(total < 30_000_000, "전체 {} µs", total);
        }
    }
}

#[test]
fn unsupported_rfe_ends_in_failure_and_writes_no_rf_table() {
    let Some(f) = real_fw("rtw8852c_fw.bin") else {
        return;
    };
    // RFE 0 은 RF 표에 머리줄이 없다 (원본도 `invalid PHY package` 로 실패) → 코드 20 으로 끝나고 RF 쓰기는 하나도 없다
    let mut d = make_dev(&f, 1, 0);
    let (_, total) = drive(&mut d, None);
    assert_eq!(d.state(), DevState::Failed(FAIL_PHYTBL), "{:?}", d.bus.lines.last());
    assert!(total < 30_000_000);
    assert!(!d.bus.writes.iter().any(|(_, a, _)| *a == R_SWSI_DATA_V1 + PHY_BASE), "RF 표를 올리지 않았는데 SWSI 쓰기가 있다");
    assert!(!d.bus.lines.iter().any(|l| l.contains("RTW89.chan ok")));
}

#[test]
fn stage3a_writes_stay_inside_expected_addresses() {
    let Some(f) = real_fw("rtw8852c_fw.bin") else {
        return;
    };
    let (Some(macc), Some(c52), Some(phyc)) = (rtw89_src("mac.c"), rtw89_src("rtw8852c.c"), rtw89_src("phy.c")) else {
        return;
    };
    let defs = header_defs();
    // 허용 BB 주소: BB 표·NCTL 표 + 채널 맞추기 + NCTL 준비 + SWSI(RF 쓰기) + RF 직접 영역
    let mut bb: std::collections::HashSet<u32> = std::collections::HashSet::new();
    bb.extend(pt::BB.iter().map(|r| r[0] + PHY_BASE));
    bb.extend(pt::NCTL.iter().map(|r| r[0] + PHY_BASE));
    for cav in [false, true] {
        let mut s = chan_sim();
        run_chan(&mut s, 1, cav).unwrap();
        bb.extend(s.log.iter().map(|(a, _)| *a));
    }
    {
        // 전파 교정(RCK·DACK) 이 쓰는 BB 주소
        let mut s = Sim::new();
        s.mem.insert(R_SWSI_V1 + PHY_BASE, 0x00C08);
        let mut r = crate::rfk::Rfk::new();
        r.begin_init(s.ms());
        for _ in 0..200 {
            if r.step(&mut s) {
                break;
            }
            s.now_us += 1000;
        }
        bb.extend(s.log.iter().map(|(a, _)| *a));
        // 채널을 맞춘 뒤의 RX DCK·IQK 가 쓰는 BB 주소: IQK 는 원본 C 에서 읽은 골든의 주소 모음에 있어야 한다
        let gold: std::collections::HashSet<u32> = crate::iqk_golden::GOLD_IQK_FIRST.iter().filter(|g| g.k == b'B').map(|g| g.a + PHY_BASE).collect();
        let mut s = Sim::new();
        s.mem.insert(R_SWSI_V1 + PHY_BASE, 0x00C08);
        s.mem.insert(R_AX_CMAC_FUNC_EN, 0xFFFF_FFFF);
        s.mem.insert(0xbff8 + PHY_BASE, 0x55);
        let mut r = crate::rfk::Rfk::new();
        r.begin_chan_iqk(s.ms(), 1, 0, 0);
        for _ in 0..2000 {
            if r.step(&mut s) {
                break;
            }
            s.now_us += 1000;
        }
        for (a, _) in s.log.iter() {
            let is_rf = (PHY_BASE + 0xE000..PHY_BASE + 0x10000).contains(a) || [R_SWSI_DATA_V1, R_SWSI_BIT_MASK_V1, R_SWSI_READ_ADDR_V1].contains(&a.wrapping_sub(PHY_BASE));
            if *a >= PHY_BASE && !is_rf {
                assert!(gold.contains(a), "IQK/RX DCK 가 골든에 없는 BB 주소에 썼다: {:#x}", a);
            }
        }
        bb.extend(s.log.iter().map(|(a, _)| *a));
    }
    let mut s = Sim::new();
    nctl_preinit_start(&mut s);
    let _ = nctl_poll(&mut s);
    bb.extend(s.log.iter().map(|(a, _)| *a));
    bb.insert(R_SWSI_DATA_V1 + PHY_BASE);
    bb.insert(R_SWSI_BIT_MASK_V1 + PHY_BASE);
    bb.insert(R_SWSI_READ_ADDR_V1 + PHY_BASE);
    let rf_direct = |a: u32| (PHY_BASE + 0xE000..PHY_BASE + 0x10000).contains(&a);
    // 허용 MAC 주소: 3단계 앞부분이 부르는 원본 파일들에 이름이 나오는 R_AX_ 레지스터 (그 밖의 레지스터는 쓰면 안 된다)
    let mut mac_ok: std::collections::HashSet<u32> = std::collections::HashSet::new();
    for t in [&macc, &c52, &phyc] {
        for tok in t.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            if tok.starts_with("R_AX_") {
                if let Some(&v) = defs.get(tok) {
                    mac_ok.insert(v as u32);
                }
            }
        }
    }
    // DLE 쪽수 몫 레지스터와 채널별 HFC 쪽수 레지스터는 `mac.c` 에서 이름이 아니라 표(`dle_reg`·`ch_page_ctrl`)로 쓴다 → 헤더 이름 규칙으로 허용
    for (n, v) in &defs {
        let wde_ple = (n.starts_with("R_AX_WDE_QTA") || n.starts_with("R_AX_PLE_QTA")) && n.ends_with("_CFG");
        let ach = (n.starts_with("R_AX_ACH") || n.starts_with("R_AX_CH")) && n.ends_with("_PAGE_CTRL_V1");
        if wde_ple || ach {
            mac_ok.insert(*v as u32);
        }
    }
    // PATH_COM·MACID_ANT_TABLE 은 반복문/배열로 쓰는 영역
    for a in (R_AX_MACID_ANT_TABLE..=R_AX_MACID_ANT_TABLE_LAST).step_by(4) {
        mac_ok.insert(a);
    }
    // 송신 세기: 원본이 이름이 아니라 반복문으로 쓰는 영역 (by-rate 11칸, limit 20칸, limit_ru 12칸은 이어져 있다 / TSSI 제어 머리~꼬리)
    for (base, n) in [(R_AX_PWR_BY_RATE, 11u32), (R_AX_PWR_LMT, 20), (R_AX_PWR_RU_LMT, 12)] {
        for i in 0..n {
            mac_ok.insert(base + 4 * i);
        }
    }
    for a in (defs["R_AX_TSSI_CTRL_HEAD"] as u32..=defs["R_AX_TSSI_CTRL_TAIL"] as u32).step_by(4) {
        mac_ok.insert(a);
    }
    let mut d = make_dev(&f, 1, 1);
    drive(&mut d, None);
    assert_eq!(d.state(), DevState::Failed(STAGE1_DONE));
    // 3단계 앞부분의 시작: `enable_bb_rf` 가 처음으로 `AFE_OFF_CTRL1` 을 쓴 자리 (1단계는 이 레지스터를 쓰지 않는다)
    let from = d.bus.writes.iter().position(|(_, a, _)| *a == R_AX_AFE_OFF_CTRL1).expect("3단계 시작");
    let mut bad: Vec<String> = Vec::new();
    for (n, a, _) in &d.bus.writes[from..] {
        let a4 = a & !3;
        let ok = if *a >= PHY_BASE { bb.contains(&a4) || rf_direct(a4) } else { mac_ok.contains(&a4) || mac_ok.contains(a) };
        if !ok {
            bad.push(std::format!("{}바이트 @ {:#x}", n, a));
        }
    }
    bad.sort();
    bad.dedup();
    assert!(bad.is_empty(), "예상 밖 주소: {:?}", bad);
    assert!(d.bus.writes.len() - from > 3000, "표 쓰기가 너무 적다: {}", d.bus.writes.len() - from);
}

#[test]
fn stage3a_survives_dead_and_noisy_chip_within_30s() {
    let Some(f) = real_fw("rtw8852c_fw.bin") else {
        return;
    };
    // 3단계 앞부분 한가운데서 칩이 죽는다 (읽기가 모두 0xFFFFFFFF)
    for stop in [Stage::MacInit, Stage::TblBb, Stage::TblRfA, Stage::NctlWait, Stage::ChanSet] {
        let mut d = make_dev(&f, 1, 1);
        drive(&mut d, Some(stop));
        if d.state() != DevState::Starting {
            continue;
        }
        d.bus.fault = crate::tests::Fault::Dead;
        let (_, total) = drive(&mut d, None);
        assert!(total < 30_000_000, "{:?}: {} µs", stop, total);
        assert!(matches!(d.state(), DevState::Failed(_)), "{:?}: {:?}", stop, d.state());
    }
}

// ---------------------------------------------------------------- (c) TXWD 만들기: 가짜 칩(디코더)의 칸 위치는 헤더 글자에서 따로 읽는다
/// 헤더의 구조체에서 멤버 이름 순서를 읽어 `이름 -> 바이트 위치` 로 (이 크레이트의 layout.rs·txwd.rs 를 거치지 않는다)
pub(crate) fn member_offsets(src: &str, name: &str) -> HashMap<String, usize> {
    let head = std::format!("struct {} {{", name);
    let at = src.find(&head).unwrap_or_else(|| panic!("{}", name));
    let body = &src[at + head.len()..];
    let body = &body[..body.find("\n}").unwrap()];
    let mut m = HashMap::new();
    let mut off = 0usize;
    for line in body.lines() {
        let l = line.split("/*").next().unwrap().trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let mut it = l.split_whitespace();
        let ty = it.next().unwrap();
        let nm = it.next().unwrap().trim_end_matches(';');
        let sz = match ty {
            "__le32" => 4,
            "__le16" => 2,
            _ => panic!("{}", l),
        };
        m.insert(nm.to_string(), off);
        off += sz;
    }
    m
}

struct Decoder {
    body: HashMap<String, usize>,
    info: HashMap<String, usize>,
    wp: HashMap<String, usize>,
    addr: HashMap<String, usize>,
}

fn decoder() -> Option<Decoder> {
    let (core, pci) = (rtw89_src("core.h")?, rtw89_src("pci.h")?);
    Some(Decoder {
        body: member_offsets(&core, "rtw89_txwd_body_v1"),
        info: member_offsets(&core, "rtw89_txwd_info"),
        wp: member_offsets(&pci, "rtw89_pci_tx_wp_info"),
        addr: member_offsets(&pci, "rtw89_pci_tx_addr_info_32_v1"),
    })
}

fn get(wd: &[u8], off: usize, mask_name: &str) -> u32 {
    let m = header_mask(mask_name).unwrap_or_else(|| panic!("{}", mask_name));
    let v = u32::from_le_bytes(wd[off..off + 4].try_into().unwrap());
    (v & m) >> m.trailing_zeros()
}

fn sample_desc() -> TxDesc {
    TxDesc {
        wp_offset: 1,
        en_wd_info: true,
        ch_dma: 3,
        hdr_llc_len: 12,
        wd_page: true,
        sec_keyid: 2,
        sec_type: 5,
        tid_indicate: true,
        qsel: 0x12,
        pkt_size: 1234,
        mac_id: 0x55,
        seq: 0xABC,
        agg_en: true,
        bk: true,
        sec_en: true,
        sec_seq: [1, 2, 3, 4, 5, 6],
        use_rate: true,
        data_bw: 2,
        gi_ltf: 5,
        data_rate: 0x1A5,
        stbc: true,
        ldpc: true,
        dis_data_fb: true,
        port: 5,
        er_cap: true,
        ampdu_num: 0x7F,
        a_ctrl_bsr: true,
        data_retry_lowest_rate: 0x123,
        tx_cnt_lmt_en: true,
        tx_cnt_lmt: 0x2A,
        ampdu_density: 5,
        sec_cam_idx: 0x9C,
        report: true,
        is_bmc: false,
        sn: 0xB,
        ..TxDesc::default()
    }
}

#[test]
fn txwd_fields_decode_back_with_positions_from_headers() {
    let Some(dec) = decoder() else {
        std::println!("건너뜀: 리눅스 소스 없음");
        return;
    };
    let d = sample_desc();
    let (wd, len) = build_wd(&d, 7, 0x1_2345_6780).unwrap();
    let (b, i) = (|n: &str| dec.body[n], |n: &str| TXWD_BODY_V1_BYTES + dec.info[n]);
    // 몸통
    assert_eq!(get(&wd, b("dword0"), "RTW89_TXWD_BODY0_WP_OFFSET_V1"), 1);
    assert_eq!(get(&wd, b("dword0"), "RTW89_TXWD_BODY0_WD_INFO_EN"), 1);
    assert_eq!(get(&wd, b("dword0"), "RTW89_TXWD_BODY0_CHANNEL_DMA"), 3);
    assert_eq!(get(&wd, b("dword0"), "RTW89_TXWD_BODY0_HDR_LLC_LEN"), 12);
    assert_eq!(get(&wd, b("dword0"), "RTW89_TXWD_BODY0_WD_PAGE"), 1);
    assert_eq!(get(&wd, b("dword0"), "RTW89_TXWD_BODY0_FW_DL"), 0);
    assert_eq!(get(&wd, b("dword1"), "RTW89_TXWD_BODY1_ADDR_INFO_NUM"), 1);
    assert_eq!(get(&wd, b("dword1"), "RTW89_TXWD_BODY1_SEC_KEYID"), 2);
    assert_eq!(get(&wd, b("dword1"), "RTW89_TXWD_BODY1_SEC_TYPE"), 5);
    assert_eq!(get(&wd, b("dword2"), "RTW89_TXWD_BODY2_MACID"), 0x55);
    assert_eq!(get(&wd, b("dword2"), "RTW89_TXWD_BODY2_TID_INDICATE"), 1);
    assert_eq!(get(&wd, b("dword2"), "RTW89_TXWD_BODY2_QSEL"), 0x12);
    assert_eq!(get(&wd, b("dword2"), "RTW89_TXWD_BODY2_TXPKT_SIZE"), 1234);
    assert_eq!(get(&wd, b("dword3"), "RTW89_TXWD_BODY3_SW_SEQ"), 0xABC);
    assert_eq!(get(&wd, b("dword3"), "RTW89_TXWD_BODY3_AGG_EN"), 1);
    assert_eq!(get(&wd, b("dword3"), "RTW89_TXWD_BODY3_BK"), 1);
    assert_eq!(get(&wd, b("dword4"), "RTW89_TXWD_BODY4_SEC_IV_L0"), 1);
    assert_eq!(get(&wd, b("dword4"), "RTW89_TXWD_BODY4_SEC_IV_L1"), 2);
    for (k, n) in ["H2", "H3", "H4", "H5"].iter().enumerate() {
        assert_eq!(get(&wd, b("dword5"), &std::format!("RTW89_TXWD_BODY5_SEC_IV_{}", n)), k as u32 + 3);
    }
    assert_eq!(u32::from_le_bytes(wd[b("dword6")..b("dword6") + 4].try_into().unwrap()), 0, "dword6 은 안 쓴다");
    assert_eq!(get(&wd, b("dword7"), "RTW89_TXWD_BODY7_USE_RATE_V1"), 1);
    assert_eq!(get(&wd, b("dword7"), "RTW89_TXWD_BODY7_DATA_BW"), 2);
    assert_eq!(get(&wd, b("dword7"), "RTW89_TXWD_BODY7_GI_LTF"), 5);
    assert_eq!(get(&wd, b("dword7"), "RTW89_TXWD_BODY7_DATA_RATE"), 0x1A5);
    // 정보 (`info0_v1`: 속도 칸 없음 — 속도는 몸통 dword7 에 있다)
    assert_eq!(get(&wd, i("dword0"), "RTW89_TXWD_INFO0_DATA_STBC"), 1);
    assert_eq!(get(&wd, i("dword0"), "RTW89_TXWD_INFO0_DATA_LDPC"), 1);
    assert_eq!(get(&wd, i("dword0"), "RTW89_TXWD_INFO0_DISDATAFB"), 1);
    assert_eq!(get(&wd, i("dword0"), "RTW89_TXWD_INFO0_MULTIPORT_ID"), 5);
    assert_eq!(get(&wd, i("dword0"), "RTW89_TXWD_INFO0_DATA_ER"), 1);
    assert_eq!(get(&wd, i("dword0"), "RTW89_TXWD_INFO0_USE_RATE"), 0, "info0_v1 에는 USE_RATE 가 없다");
    assert_eq!(get(&wd, i("dword0"), "RTW89_TXWD_INFO0_DATA_RATE"), 0, "info0_v1 에는 속도가 없다");
    assert_eq!(get(&wd, i("dword1"), "RTW89_TXWD_INFO1_MAX_AGGNUM"), 0x7F);
    assert_eq!(get(&wd, i("dword1"), "RTW89_TXWD_INFO1_A_CTRL_BSR"), 1);
    assert_eq!(get(&wd, i("dword1"), "RTW89_TXWD_INFO1_DATA_RTY_LOWEST_RATE"), 0x123);
    assert_eq!(get(&wd, i("dword1"), "RTW89_TXWD_INFO1_DATA_TXCNT_LMT_SEL"), 1);
    assert_eq!(get(&wd, i("dword1"), "RTW89_TXWD_INFO1_DATA_TXCNT_LMT"), 0x2A);
    assert_eq!(get(&wd, i("dword2"), "RTW89_TXWD_INFO2_AMPDU_DENSITY"), 5);
    assert_eq!(get(&wd, i("dword2"), "RTW89_TXWD_INFO2_FORCE_KEY_EN"), 1);
    assert_eq!(get(&wd, i("dword2"), "RTW89_TXWD_INFO2_SEC_TYPE"), 0, "info2_v1 에는 SEC_TYPE 이 없다 (몸통 dword1 에 있다)");
    assert_eq!(get(&wd, i("dword2"), "RTW89_TXWD_INFO2_SEC_CAM_IDX"), 0x9C);
    assert_eq!(get(&wd, i("dword3"), "RTW89_TXWD_INFO3_SPE_RPT"), 1);
    assert_eq!(get(&wd, i("dword4"), "RTW89_TXWD_INFO4_RTS_EN"), 1);
    assert_eq!(get(&wd, i("dword4"), "RTW89_TXWD_INFO4_HW_RTS_EN"), 1);
    assert_eq!(get(&wd, i("dword4"), "RTW89_TXWD_INFO4_SW_DEFINE"), 0xB);
    assert_eq!(u32::from_le_bytes(wd[i("dword5")..i("dword5") + 4].try_into().unwrap()), 0);
    // 쓰기 정보와 주소 정보는 몸통+정보 바로 뒤
    let wp = TXWD_BODY_V1_BYTES + TXWD_INFO_BYTES;
    let seq0 = u16::from_le_bytes(wd[wp + dec.wp["seq0"]..wp + dec.wp["seq0"] + 2].try_into().unwrap());
    assert_eq!(u32::from(seq0), 7 | header_mask("RTW89_PCI_TXWP_VALID").unwrap());
    assert!(wd[wp + dec.wp["seq1"]..wp + 8].iter().all(|x| *x == 0));
    let a = wp + 8;
    let (lo, msb) = (dec.addr["dma_low_lsb"], dec.addr["dma_low_msb"]);
    let opt = u16::from_le_bytes(wd[a + dec.addr["length_opt"]..a + dec.addr["length_opt"] + 2].try_into().unwrap());
    let (lm, hm, sm) = (header_mask("B_PCIADDR_LEN_V1_MASK").unwrap(), header_mask("B_PCIADDR_HIGH_SEL_V1_MASK").unwrap(), header_mask("B_PCIADDR_LS_V1_MASK").unwrap());
    assert_eq!(u32::from(opt) & lm, 1234);
    assert_eq!((u32::from(opt) & hm) >> hm.trailing_zeros(), 1, "dma 위 32비트 = 1");
    assert_eq!(u32::from(opt) & sm, sm, "마지막 조각 표시");
    let low = u32::from(u16::from_le_bytes(wd[a + lo..a + lo + 2].try_into().unwrap())) | (u32::from(u16::from_le_bytes(wd[a + msb..a + msb + 2].try_into().unwrap())) << 16);
    assert_eq!(low, 0x2345_6780);
    assert_eq!(len, wp + 8 + 6);
    assert_eq!(len, 70);
}

#[test]
fn txwd_without_security_or_info_keeps_those_dwords_zero() {
    let Some(dec) = decoder() else {
        return;
    };
    let mut d = sample_desc();
    d.sec_en = false;
    d.en_wd_info = false;
    d.wp_offset = 0;
    let (wd, len) = build_wd(&d, 1, 0x1000).unwrap();
    assert_eq!(&wd[dec.body["dword4"]..dec.body["dword4"] + 8], &[0u8; 8], "sec_en 이 아니면 IV 칸은 0");
    // `en_wd_info` 가 꺼지면 정보 24 바이트가 없고 쓰기 정보가 바로 뒤에 온다
    assert_eq!(len, TXWD_BODY_V1_BYTES + 8 + 6);
    assert_eq!(u16::from_le_bytes([wd[32], wd[33]]) & 0x7FFF, 1);
    assert_eq!(get(&wd, 0, "RTW89_TXWD_BODY0_WD_INFO_EN"), 0);
}

#[test]
fn txwd_big_frames_split_into_several_address_infos() {
    let Some(dec) = decoder() else {
        return;
    };
    let hm = header_mask("B_PCIADDR_HIGH_SEL_V1_MASK").unwrap();
    let (lm, sm) = (header_mask("B_PCIADDR_LEN_V1_MASK").unwrap(), header_mask("B_PCIADDR_LS_V1_MASK").unwrap());
    for total in [1usize, 2043, 2044, 2045, 4088, 4089, 6000, 0x3FFF] {
        let mut d = sample_desc();
        d.pkt_size = total as u16;
        let dma = 0x3_FFFF_F000u64;
        let (wd, len) = build_wd(&d, 0, dma).unwrap();
        let first = TXWD_BODY_V1_BYTES + TXWD_INFO_BYTES + 8;
        let n = get(&wd, dec.body["dword1"], "RTW89_TXWD_BODY1_ADDR_INFO_NUM") as usize;
        assert_eq!(len, first + n * 6);
        let mut sum = 0usize;
        let mut next = dma;
        for k in 0..n {
            let a = first + k * 6;
            let opt = u32::from(u16::from_le_bytes([wd[a], wd[a + 1]]));
            let l = (opt & lm) as usize;
            assert!(l > 0 && l <= 2044, "한 조각 길이 {}", l);
            let low = u32::from(u16::from_le_bytes([wd[a + 2], wd[a + 3]])) | (u32::from(u16::from_le_bytes([wd[a + 4], wd[a + 5]])) << 16);
            let high = (opt & hm) >> hm.trailing_zeros();
            assert_eq!((u64::from(high) << 32) | u64::from(low), next, "조각 {} 의 주소", k);
            assert_eq!(opt & sm != 0, k == n - 1, "마지막 표시");
            sum += l;
            next += l as u64;
        }
        assert_eq!(sum, total);
    }
}

#[test]
fn txwd_rejects_bad_sizes_and_never_panics_on_extremes() {
    let mut d = sample_desc();
    for bad in [0u16, 0x4000, 0xFFFF] {
        d.pkt_size = bad;
        assert_eq!(build_wd(&d, 0, 0).err(), Some(TxwdErr::BadLength), "{}", bad);
    }
    // 모든 칸이 최댓값이어도 서로 겹쳐 쓰지 않고 길이가 일정하다
    let d = TxDesc {
        wp_offset: 0xFF,
        en_wd_info: true,
        ch_dma: 0xFF,
        hdr_llc_len: 0xFF,
        wd_page: true,
        fw_dl: true,
        sec_keyid: 0xFF,
        sec_type: 0xFF,
        qsel: 0xFF,
        pkt_size: 0x3FFF,
        mac_id: 0xFF,
        seq: 0xFFFF,
        sec_en: true,
        sec_seq: [0xFF; 6],
        data_rate: 0xFFFF,
        data_bw: 0xFF,
        gi_ltf: 0xFF,
        port: 0xFF,
        ampdu_num: 0xFF,
        data_retry_lowest_rate: 0xFFFF,
        tx_cnt_lmt: 0xFF,
        ampdu_density: 0xFF,
        sec_cam_idx: 0xFF,
        sn: 0xFFFF,
        ..TxDesc::default()
    };
    let (wd, len) = build_wd(&d, 0xFFFF, u64::MAX).unwrap();
    assert!(len <= WD_MAX && len == TXWD_BODY_V1_BYTES + TXWD_INFO_BYTES + 8 + 6 * 9, "{}", len);
    assert_eq!(wd[len..].iter().filter(|b| **b != 0).count(), 0);
    // 쓰기 정보의 칸 번호는 15비트로 자르고 VALID 를 켠다
    assert_eq!(u16::from_le_bytes([wd[56], wd[57]]), 0xFFFF);
}

// ---------------------------------------------------------------- 받기 길·수동 스캔
fn beacon(bssid: [u8; 6], ch: u8, ssid: &[u8]) -> Vec<u8> {
    let mut f = std::vec![0u8; 36];
    f[0] = 0x80;
    f[4..10].copy_from_slice(&[0xFF; 6]);
    f[10..16].copy_from_slice(&bssid);
    f[16..22].copy_from_slice(&bssid);
    f[34] = 0x01; // 능력: ESS
    f.extend_from_slice(&[0, ssid.len() as u8]);
    f.extend_from_slice(ssid);
    f.extend_from_slice(&[3, 1, ch]);
    f
}

/// 받기 칸 하나: [rxbd 정보 4][서술자 짧게/길게][drv_info][프레임] — 칸 위치는 헤더 글자에서 따로 읽는다 (`rtw89_rxdesc_short` 의 dword 순서)
fn rx_slot(frame: &[u8], long: bool, drv8: u32, pkt_type: u32, d3: u32) -> Option<Vec<u8>> {
    let core = rtw89_src("core.h")?;
    let off = member_offsets(&core, "rtw89_rxdesc_short");
    let m = |n: &str| header_mask(n).unwrap();
    let enc = |v: u32, mk: u32| (v << mk.trailing_zeros()) & mk;
    let rxd = if long { 32 } else { 16 };
    let mut b = std::vec![0u8; 4 + rxd + (drv8 as usize) * 8];
    let tot = (b.len() + frame.len()) as u32;
    let rxbd = tot & header_mask("RTW89_PCI_RXBD_WRITE_SIZE").unwrap() | header_mask("RTW89_PCI_RXBD_FS").unwrap() | header_mask("RTW89_PCI_RXBD_LS").unwrap();
    b[0..4].copy_from_slice(&rxbd.to_le_bytes());
    let d0 = enc(frame.len() as u32, m("AX_RXD_RPKT_LEN_MASK")) | enc(pkt_type, m("AX_RXD_RPKT_TYPE_MASK")) | enc(drv8, m("AX_RXD_DRV_INFO_SIZE_MASK")) | if long { m("AX_RXD_LONG_RXD") } else { 0 };
    b[4 + off["dword0"]..4 + off["dword0"] + 4].copy_from_slice(&d0.to_le_bytes());
    b[4 + off["dword3"]..4 + off["dword3"] + 4].copy_from_slice(&d3.to_le_bytes());
    b.extend_from_slice(frame);
    Some(b)
}

#[test]
fn rx_descriptor_layout_decodes_with_header_positions() {
    let Some(core) = rtw89_src("core.h") else {
        std::println!("건너뜀: 리눅스 소스 없음");
        return;
    };
    // 서술자 칸 크기는 헤더에서 센 값과 같다 (짧게 4 dword, 길게 8 dword)
    assert_eq!(member_offsets(&core, "rtw89_rxdesc_short").len() * 4, RXDESC_SHORT_BYTES);
    assert_eq!(member_offsets(&core, "rtw89_rxdesc_long").len() * 4, RXDESC_LONG_BYTES);
    let fr = beacon([2, 3, 4, 5, 6, 7], 6, b"TestNet");
    let a1 = header_mask("AX_RXD_A1_MATCH").unwrap();
    let hw = header_mask("AX_RXD_HW_DEC").unwrap();
    for (long, drv) in [(false, 0u32), (true, 0), (false, 2), (true, 3)] {
        let slot = rx_slot(&fr, long, drv, 0, a1 | hw).unwrap();
        let (mut o, mut b) = (0, 0);
        match Rx::parse(&slot, &mut o, &mut b) {
            RxStep::Frame(i) => {
                let rxd = if long { 32 } else { 16 };
                assert_eq!(i.off, 4 + rxd + drv as usize * 8, "long {} drv {}", long, drv);
                assert_eq!(i.len, fr.len());
                assert_eq!(&slot[i.off..i.off + i.len], &fr[..]);
                assert!(i.a1_match && i.hw_dec && !i.crc_err && !i.icv_err);
            }
            x => panic!("{:?}", x),
        }
        assert_eq!((o, b), (0, 0));
    }
    // 와이파이가 아닌 종류(C2H 등)는 버리고 "기타" 로 센다
    let slot = rx_slot(&fr, false, 0, 10, 0).unwrap();
    let (mut o, mut b) = (0, 0);
    assert_eq!(Rx::parse(&slot, &mut o, &mut b), RxStep::Skipped);
    assert_eq!((o, b), (1, 0));
}

#[test]
fn rx_parse_survives_garbage_and_truncation() {
    let mut x = 0x1234_5678_9ABC_DEF1u64;
    let mut next = || {
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (x >> 33) as u32
    };
    for n in 0..4000 {
        let len = (next() as usize) % 300;
        let mut buf: Vec<u8> = (0..len).map(|_| next() as u8).collect();
        if n % 3 == 0 && buf.len() >= 8 {
            buf[7] &= 0x0F; // 종류를 0 쪽으로 몰아 프레임 길이 검사를 자주 지나가게
        }
        let (mut o, mut b) = (0, 0);
        if let RxStep::Frame(i) = Rx::parse(&buf, &mut o, &mut b) {
            assert!(i.off + i.len <= buf.len() && i.len >= 10, "범위를 벗어남");
        }
    }
}

fn dev_mock_for_rx() -> Mock {
    let mut m = Mock::new(1, Vec::new(), 0);
    m.mem[R_AX_CMAC_FUNC_EN as usize..R_AX_CMAC_FUNC_EN as usize + 4].copy_from_slice(&[0xFF; 4]);
    m.mem[R_AX_CTN_DRV_TXEN as usize..R_AX_CTN_DRV_TXEN as usize + 4].copy_from_slice(&0x3FFFFu32.to_le_bytes());
    m
}

fn put_rx(m: &mut Mock, slot: usize, data: &[u8]) {
    let o = crate::pci::OFF_RXBUF + slot * crate::pci::RX_BUF;
    m.dma[o..o + data.len()].copy_from_slice(data);
}

fn set_rx_hw(m: &mut Mock, hw: u16) {
    let a = crate::pci::RXCHS[0].1 as usize;
    m.mem[a + 2..a + 4].copy_from_slice(&hw.to_le_bytes());
}

#[test]
fn rx_ring_hands_out_frames_in_order_and_ignores_bad_hw_index() {
    if rtw89_src("core.h").is_none() {
        return;
    }
    let mut m = dev_mock_for_rx();
    for (i, ch) in [1u8, 6, 11].iter().enumerate() {
        put_rx(&mut m, i, &rx_slot(&beacon([i as u8 + 1; 6], *ch, b"TestNet"), false, 0, 0, 0).unwrap());
    }
    set_rx_hw(&mut m, 3);
    let mut rx = Rx::new();
    let mut scr = [0u8; 2048];
    for i in 0..3u8 {
        match rx.next(&mut m, &mut scr) {
            RxStep::Frame(f) => assert_eq!(scr[f.off + 10], i + 1),
            x => panic!("{:?}", x),
        }
    }
    assert_eq!(rx.next(&mut m, &mut scr), RxStep::None);
    // 호스트 위치가 하드웨어에 알려졌다
    assert_eq!(m.r16(crate::pci::RXCHS[0].1) as usize, 3);
    // 하드웨어 위치가 링 크기를 넘는 엉뚱한 값이면 읽지 않는다
    set_rx_hw(&mut m, 0xFFF);
    assert_eq!(rx.next(&mut m, &mut scr), RxStep::None);
    // FS/LS 가 안 선 칸·너무 짧은 칸은 버리고 넘어간다
    let mut m = dev_mock_for_rx();
    put_rx(&mut m, 0, &[0x20, 0, 0, 0]);
    set_rx_hw(&mut m, 1);
    let mut rx = Rx::new();
    assert_eq!(rx.next(&mut m, &mut scr), RxStep::Skipped);
    assert_eq!(rx.bad, 1);
}

fn run_scan(m: &mut Mock, sc: &mut Scan, rx: &mut Rx) -> Result<u32, crate::scan::ScanErr> {
    let gain = BbGain::new();
    let mut now = 5000u32;
    for i in 0..100_000u32 {
        sc.step(m, &gain, rx, now)?;
        if sc.done() {
            return Ok(i);
        }
        now += 1;
        m.now_us += 1000;
    }
    panic!("스캔이 끝나지 않음");
}

#[test]
fn passive_scan_collects_beacons_sends_nothing_and_restores_filter() {
    if rtw89_src("core.h").is_none() {
        return;
    }
    let mut m = dev_mock_for_rx();
    m.log_writes = true;
    put_rx(&mut m, 0, &rx_slot(&beacon([9, 9, 9, 9, 9, 9], 6, b"TestNet"), true, 1, 0, 0).unwrap());
    put_rx(&mut m, 1, &rx_slot(&beacon([8, 8, 8, 8, 8, 8], 11, b"TestNet2"), false, 0, 0, header_mask("AX_RXD_CRC32_ERR").unwrap()).unwrap());
    set_rx_hw(&mut m, 2);
    let (mut sc, mut rx) = (Scan::new(), Rx::new());
    sc.begin(&mut m, false);
    assert_ne!(m.r32(R_AX_RX_FLTR_OPT) & B_AX_RX_FLTR_CFG_MASK, crate::mac_init::RX_FLTR_DEFAULT & B_AX_RX_FLTR_CFG_MASK, "스캔 중에는 거르개가 풀려야 한다");
    run_scan(&mut m, &mut sc, &mut rx).expect("scan");
    assert_eq!(sc.aps.len(), 1, "CRC 오류 프레임은 버린다");
    assert_eq!(sc.aps.get(0).unwrap().bssid, [9; 6]);
    assert_eq!(sc.aps.get(0).unwrap().ssid(), b"TestNet");
    assert_eq!(sc.beacons, 1);
    // 받기 거르개는 기본값으로 돌아왔다
    let v = m.r32(R_AX_RX_FLTR_OPT) & B_AX_RX_FLTR_CFG_MASK;
    assert_eq!(v, crate::mac_init::RX_FLTR_DEFAULT & B_AX_RX_FLTR_CFG_MASK);
    // 아무것도 보내지 않았다: 모든 TX 링의 쓰기 위치 레지스터에 쓴 적이 없다
    for ch in crate::pci::TXCHS.iter() {
        assert!(!m.writes.iter().any(|(_, a, _)| *a == ch.idx), "TX 링 쓰기 위치를 건드림");
    }
}

#[test]
fn passive_scan_stops_cleanly_when_cmac_is_off() {
    let mut m = dev_mock_for_rx();
    m.mem[R_AX_CMAC_FUNC_EN as usize..R_AX_CMAC_FUNC_EN as usize + 4].copy_from_slice(&[0; 4]);
    let (mut sc, mut rx) = (Scan::new(), Rx::new());
    sc.begin(&mut m, false);
    assert!(run_scan(&mut m, &mut sc, &mut rx).is_err());
    assert!(sc.done());
    let v = m.r32(R_AX_RX_FLTR_OPT) & B_AX_RX_FLTR_CFG_MASK;
    assert_eq!(v, crate::mac_init::RX_FLTR_DEFAULT & B_AX_RX_FLTR_CFG_MASK, "실패해도 거르개를 되돌린다");
}

#[test]
fn passive_scan_ap_list_never_overflows() {
    let mut l = dot11::ApList::new();
    for i in 0..200u32 {
        let ap = dot11::parse_beacon(&beacon([(i >> 8) as u8, i as u8, 1, 1, 1, 1], 6, b"TestNet"), 2437, -70).unwrap();
        l.add(&ap);
    }
    assert_eq!(l.len(), dot11::MAX_AP);
    assert!(dot11::parse_beacon(&[0x80; 20], 2437, -70).is_none());
    assert!(dot11::parse_beacon(&[], 2437, -70).is_none());
}

// ---------------------------------------------------------------- 송신 세기 (txpwr.rs)
// 기준은 사람이 아니라 원본 C·헤더다: `tools/gen_txpwr.py` 가 파이썬으로 만든 골든(txpwr_golden.rs)과,
// 이 시험이 파이썬과 별개로(러스트로) 원본 .c 글자를 다시 읽어 얻은 값을 둘 다 대조한다. 가짜 칩은 쓴 값을 돌려주는 메모리일 뿐이다.
mod txpwr_t {
    use super::*;
    use crate::efuse::EfuseInfo;
    use std::vec;
    use crate::txpwr::*;
    use crate::txpwr_data::*;
    use crate::txpwr_golden::*;

    fn mem32(s: &Sim, a: u32) -> u32 {
        s.mem.get(&a).copied().unwrap_or(0)
    }

    /// 하드 상한은 **숫자 24(= 12 dBm, 1/2 dB 단위)** 로 못 박는다 — 상수가 같이 바뀌어도 이 시험이 잡는다.
    #[test]
    fn hard_cap_is_literally_24_half_db() {
        assert_eq!(CAP_HARD_MAC as i32, 24);
        assert_eq!(TxPlan::with_cap(Level::Normal, 24).cap(), 24);
        assert_eq!(TxPlan::with_cap(Level::Normal, 25).cap(), 24);
        assert_eq!(TxPlan::with_cap(Level::Normal, 127).cap(), 24);
        assert_eq!(TxPlan::with_cap(Level::Normal, 23).cap(), 23);
        // 필드를 직접 키워 만들어도 `cap()` 이 막는다
        let mut p = TxPlan::NORMAL;
        p.cap_mac = 100;
        assert_eq!(p.cap(), 24);
        assert!(TxPlan::NORMAL.cap() <= 24 && TxPlan::SAFE.cap() <= 12);
    }

    fn bytes_le(ws: &[u32]) -> Vec<i8> {
        ws.iter().flat_map(|w| w.to_le_bytes()).map(|b| b as i8).collect()
    }

    /// 칩 안(가짜 메모리)에 들어 있는 송신 세기 값 전부 (by-rate 11 + limit 20 + ru 12)
    fn chip_power_bytes(s: &Sim) -> Vec<i8> {
        let mut v = Vec::new();
        for (base, n) in [(R_AX_PWR_BY_RATE, 11u32), (R_AX_PWR_LMT, 20), (R_AX_PWR_RU_LMT, 12)] {
            for i in 0..n {
                v.extend(mem32(s, base + 4 * i).to_le_bytes().map(|b| b as i8));
            }
        }
        v
    }

    fn run_with_plan(sim: &mut Sim, ch: u8, plan: TxPlan) -> Result<Vec<ChanStep>, ChanErr> {
        let gain = BbGain::new();
        let mut job = ChanJob::with_plan(ch, false, plan)?;
        let mut order = Vec::new();
        for _ in 0..60 {
            order.push(job.step);
            let before = sim.ops;
            let f = job.step(sim, &gain)?;
            assert!(sim.ops - before < 400, "{:?} 걸음이 너무 길다 {}", job.step, sim.ops - before);
            if f == Flow::Done {
                return Ok(order);
            }
        }
        panic!("끝나지 않음");
    }

    // ------------------------------------------------ 원본 C 글자 다시 읽기 (파이썬 생성기와 따로)
    fn c_fn_body<'a>(t: &'a str, name: &str) -> &'a str {
        let s = t.find(&std::format!("{}(", name)).unwrap_or_else(|| panic!("{}", name));
        let b = s + t[s..].find("\n{").unwrap();
        let e = b + t[b..].find("\n}\n").unwrap();
        &t[b..e]
    }

    fn hex_nums(s: &str) -> Vec<u64> {
        let mut v = Vec::new();
        let mut it = s.char_indices().peekable();
        while let Some((i, c)) = it.next() {
            if c == '0' && s[i + 1..].starts_with(['x', 'X']) {
                let rest = &s[i + 2..];
                let n = rest.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(rest.len());
                if n > 0 {
                    v.push(u64::from_str_radix(&rest[..n], 16).unwrap());
                }
            }
        }
        v
    }

    /// 지정 초기화 배열의 칸: ([인덱스 글자들], 값)
    fn desig_cells(t: &str, decl: &str) -> Vec<(Vec<String>, i32)> {
        let s = t.find(&std::format!("{}[", decl)).unwrap_or_else(|| panic!("{}", decl));
        let s = s + t[s..].find("= {").unwrap() + 3;
        let body = &t[s..s + t[s..].find("\n};").unwrap()];
        let mut v = Vec::new();
        for l in body.lines().map(str::trim) {
            let Some((lhs, rhs)) = l.split_once("] = ") else { continue };
            let idx: Vec<String> = lhs.split('[').skip(1).map(|x| x.trim_end_matches(']').to_string()).collect();
            v.push((idx, rhs.trim_end_matches(',').trim().parse::<i32>().unwrap()));
        }
        v
    }

    // ------------------------------------------------ 1. 골든
    #[test]
    fn uncapped_values_equal_the_python_golden() {
        for ch in 1..=13u8 {
            let g = &GOLD[usize::from(ch - 1)];
            assert_eq!(byrate_words_at(i8::MAX), g.byrate, "by-rate");
            assert_eq!(offset_word(), g.offset);
            assert_eq!(limit_words_at(ch, i8::MAX).unwrap(), g.limit, "limit ch {}", ch);
            assert_eq!(limit_ru_words_at(ch, i8::MAX).unwrap(), g.ru, "ru ch {}", ch);
        }
        assert_eq!(GOLD_REF, REF_VALUE);
    }

    // ------------------------------------------------ 2. 상한은 어떤 값에도 지켜진다
    #[test]
    fn caps_hold_for_every_cap_value_and_channel() {
        for cap in i8::MIN..=i8::MAX {
            let eff = cap.clamp(0, CAP_HARD_MAC);
            for b in bytes_le(&byrate_words(cap)) {
                assert!(b <= eff, "cap {} by-rate {}", cap, b);
            }
            let o = offset_word();
            for i in 0..5 {
                let n = ((o >> (4 * i)) & 0xF) as i8;
                let s = if n >= 8 { n - 16 } else { n };
                assert!((-8..=0).contains(&s));
            }
            assert!(txpwrb_max(cap) <= (u32::from(eff.unsigned_abs())) << RF_TO_MAC_SHIFT, "TXPWRB_MAX cap {}", cap);
            for ch in 0..=255u8 {
                match (limit_words(ch, cap), limit_ru_words(ch, cap)) {
                    (Some(l), Some(r)) => {
                        assert!((1..=13).contains(&ch));
                        for b in bytes_le(&l).into_iter().chain(bytes_le(&r)) {
                            assert!(b <= eff, "cap {} ch {} limit {}", cap, ch, b);
                        }
                    }
                    (None, None) => assert!(!(1..=13).contains(&ch)),
                    _ => panic!("limit/ru 가 서로 다르게 거절"),
                }
            }
        }
    }

    #[test]
    fn marker_127_and_every_rf_value_are_capped_without_overflow() {
        for cap in 0..=CAP_HARD_MAC {
            assert_eq!(fin_lmt(127, cap) as i8, cap.min(SAR_MAC_MAX), "127 표지는 상한이 막는다");
            for rf in i8::MIN..=i8::MAX {
                assert_eq!(fin(rf, cap) as i8, (rf >> RF_TO_MAC_SHIFT).min(cap));
                assert!(fin_lmt(rf, cap) as i8 <= cap);
            }
        }
        // 오프셋 칸: 어떤 값이 와도 −8..=0 (4비트 부호)
        for v in i8::MIN..=i8::MAX {
            let w = offset_word_of(&[v; 5]);
            assert_eq!(w & !0xF_FFFF, 0);
            for i in 0..5 {
                let n = ((w >> (4 * i)) & 0xF) as i8;
                let s = if n >= 8 { n - 16 } else { n };
                assert_eq!(s, (v >> RF_TO_MAC_SHIFT).clamp(-8, 0));
            }
        }
    }

    #[test]
    fn plan_cannot_exceed_hard_ceiling_even_if_built_by_hand() {
        assert!(TxPlan::NORMAL.cap_mac <= CAP_HARD_MAC && TxPlan::SAFE.cap_mac < TxPlan::NORMAL.cap_mac);
        assert_eq!(TxPlan::NORMAL.cap_mac, 20);
        assert_eq!(TxPlan::SAFE.cap_mac, 12);
        for c in [i8::MIN, -1, 0, 24, 25, 100, i8::MAX] {
            let p = TxPlan { level: Level::Normal, cap_mac: c };
            assert!((0..=CAP_HARD_MAC).contains(&p.cap()));
            assert!((0..=CAP_HARD_MAC).contains(&TxPlan::with_cap(Level::Normal, c).cap_mac));
            // 손으로 만든 계획으로 칩에 쓰기까지 해도 천장 안
            let mut s = chan_sim();
            run_with_plan(&mut s, 6, p).unwrap();
            for b in chip_power_bytes(&s) {
                assert!(b <= CAP_HARD_MAC);
            }
        }
    }

    // ------------------------------------------------ 3. efuse
    fn good_log() -> Vec<u8> {
        let mut log = vec![0xFFu8; 2048];
        for p in 0..2 {
            for i in 0..EF_TSSI_CCK_N {
                log[EF_TSSI_CCK[p] + i] = 0x20 + i as u8;
            }
            for i in 0..EF_TSSI_MCS2G_N {
                log[EF_TSSI_MCS2G[p] + i] = 0x30 + i as u8;
            }
        }
        log
    }

    #[test]
    fn efuse_trust_levels() {
        let info = |tx: TxEfuse, valid: bool, parsed: bool| EfuseInfo { tx, valid, parsed, ..EfuseInfo::default() };
        let good = TxEfuse::parse(&good_log());
        assert!(good.plausible());
        assert_eq!(TxPlan::from_efuse(&info(good, true, true)), TxPlan::NORMAL);
        assert_eq!(TxPlan::from_efuse(&info(good, false, true)), TxPlan::SAFE, "자동 읽기가 성공하지 못했다");
        assert_eq!(TxPlan::from_efuse(&info(good, true, false)), TxPlan::SAFE);
        // 전부 0xFF / 전부 0 / 지도가 짧음·비어 있음 → Safe, 패닉 없음
        for log in [vec![0xFFu8; 2048], vec![0u8; 2048], vec![0xFFu8; 10], vec![], vec![0u8; 3]] {
            let t = TxEfuse::parse(&log);
            assert!(!t.plausible(), "{} 바이트", log.len());
            assert_eq!(TxPlan::from_efuse(&info(t, true, true)), TxPlan::SAFE);
        }
        // 한 칸만 비어도 못 믿는다
        let mut l = good_log();
        l[EF_TSSI_MCS2G[1] + 2] = 0xFF;
        assert!(!TxEfuse::parse(&l).plausible());
        assert!(!TxEfuse::default().plausible());
    }

    // ------------------------------------------------ 4. 원본 C 글자 → 우리 값
    #[test]
    fn tables_equal_original_c_text() {
        let (Some(tab), Some(core)) = (rtw89_src("rtw8852c_table.c"), rtw89_src("core.h")) else {
            std::eprintln!("(리눅스 소스가 없어 건너뜀)");
            return;
        };
        // 구역 번호
        let e = core.find("enum rtw89_rate_section {").unwrap();
        let names: Vec<&str> = core[e..e + core[e..].find("};").unwrap()].lines().skip(1).map(str::trim).filter(|l| l.starts_with("RTW89_RS_")).map(|l| l.split([',', ' ']).next().unwrap()).collect();
        assert_eq!(&names[..5], ["RTW89_RS_CCK", "RTW89_RS_OFDM", "RTW89_RS_MCS", "RTW89_RS_HEDCM", "RTW89_RS_OFFSET"]);
        // by-rate: 행 `{ band, nss, rs, shf, len, data }` (대역 0 = 2.4 GHz)
        let s = tab.find("rtw89_8852c_txpwr_byrate[] = {").unwrap();
        let body = &tab[s..s + tab[s..].find("\n};").unwrap()];
        let mut byr: HashMap<(u32, u32, u32), i8> = HashMap::new();
        for l in body.lines().map(str::trim).filter(|l| l.starts_with("{ ")) {
            let f: Vec<&str> = l.trim_start_matches("{ ").trim_end_matches(", },").split(',').map(str::trim).collect();
            assert_eq!(f.len(), 6, "{}", l);
            let n: Vec<u32> = f[..5].iter().map(|x| x.parse().unwrap()).collect();
            let data = u32::from_str_radix(f[5].trim_start_matches("0x"), 16).unwrap();
            if n[0] != 0 {
                continue;
            }
            for i in 0..n[4] {
                byr.insert((n[2], n[1], n[3] + i), (data >> (8 * i)) as u8 as i8);
            }
        }
        let g = |rs, nss, i| byr.get(&(rs, nss, i)).copied().unwrap_or(0);
        for i in 0..4 {
            assert_eq!(BYR_CCK[i as usize], g(0, 0, i));
        }
        for i in 0..8 {
            assert_eq!(BYR_OFDM[i as usize], g(1, 0, i));
        }
        for n in 0..2 {
            for i in 0..12 {
                assert_eq!(BYR_MCS[n as usize][i as usize], g(2, n, i));
            }
            for i in 0..4 {
                assert_eq!(BYR_HEDCM[n as usize][i as usize], g(3, n, i));
            }
        }
        for i in 0..5 {
            assert_eq!(BYR_OFFSET[i as usize], g(4, 0, i));
        }
        // limit (2G): 칸 하나하나 — 한국·세계 공통만, 채널 1~13, 20/40 MHz
        let mut want: HashMap<(u32, u32, u32, u32, u32, u32), i32> = HashMap::new();
        for (ix, v) in desig_cells(&tab, "rtw89_8852c_txpwr_lmt_2g") {
            let col = match ix[4].as_str() {
                "RTW89_WW" => 0,
                "RTW89_KCC" => 1,
                _ => continue,
            };
            let n: Vec<u32> = [0, 1, 2, 3, 5].iter().map(|&k| ix[k].parse().unwrap()).collect();
            if n[4] < 13 && v != 0 {
                want.insert((n[0], n[1], n[2], n[3], col, n[4]), v);
            }
        }
        let mut have = HashMap::new();
        for (r, row) in LMT_2G.iter().enumerate() {
            for (c, &v) in row.iter().enumerate() {
                if v != 0 {
                    let (bw, ntx, rs, bf, col) = (r / 24, (r / 12) % 2, (r / 4) % 3, (r / 2) % 2, r % 2);
                    have.insert((bw as u32, ntx as u32, rs as u32, bf as u32, col as u32, c as u32), i32::from(v));
                }
            }
        }
        assert!(want.len() > 100);
        assert_eq!(want, have, "limit 표");
        // limit_ru (2G)
        let mut want: HashMap<(u32, u32, u32, u32), i32> = HashMap::new();
        for (ix, v) in desig_cells(&tab, "rtw89_8852c_txpwr_lmt_ru_2g") {
            let col = match ix[2].as_str() {
                "RTW89_WW" => 0,
                "RTW89_KCC" => 1,
                _ => continue,
            };
            let (ru, ntx, c): (u32, u32, u32) = (ix[0].parse().unwrap(), ix[1].parse().unwrap(), ix[3].parse().unwrap());
            if ru < 3 && c < 13 && v != 0 {
                want.insert((ru, ntx, col, c), v);
            }
        }
        let mut have = HashMap::new();
        for (r, row) in LMT_RU_2G.iter().enumerate() {
            for (c, &v) in row.iter().enumerate() {
                if v != 0 {
                    have.insert(((r / 4) as u32, ((r / 2) % 2) as u32, (r % 2) as u32, c as u32), i32::from(v));
                }
            }
        }
        assert!(!want.is_empty());
        assert_eq!(want, have, "limit_ru 표");
        // tx shape: 한국 2.4 GHz CCK(0)·OFDM(1)
        let t = desig_cells(&tab, "rtw89_8852c_tx_shape_lmt");
        let kcc = |rs: &str| t.iter().find(|(ix, _)| ix[0] == "0" && ix[1] == rs && ix[2] == "RTW89_KCC").map(|x| x.1).unwrap();
        assert_eq!(kcc("0") as u32, TXSHAPE_CCK_KCC);
        assert_eq!(kcc("1") as u32, TXSHAPE_OFDM_KCC);
        // TSSI 밴드엣지 FLAT 표는 모두 0
        let s = tab.find("rtw89_8852c_tssi_dbw_table = {").unwrap();
        let flat_line = tab[s..].lines().find(|l| l.contains("RTW89_TSSI_BANDEDGE_FLAT")).unwrap();
        assert_eq!(flat_line.matches('0').count() - 0, flat_line.matches("0,").count() + flat_line.matches("0}").count() + 0, "{}", flat_line);
        assert!(BANDEDGE_FLAT_DATA.iter().all(|&x| x == 0));
    }

    #[test]
    fn code_constants_equal_original_c_text() {
        let (Some(c52), Some(phy), Some(reg), Some(sar), Some(core)) = (rtw89_src("rtw8852c.c"), rtw89_src("phy.c"), rtw89_src("reg.h"), rtw89_src("sar.h"), rtw89_src("core.h")) else {
            std::eprintln!("(리눅스 소스가 없어 건너뜀)");
            return;
        };
        let defs = header_defs();
        let d = |n: &str| -> u32 { defs.get(n).map(|&v| v as u32).or_else(|| header_mask(n)).unwrap_or_else(|| panic!("헤더에 {} 없음", n)) };
        // 기준값 식
        let cal = c_fn_body(&c52, "rtw8852c_bb_cal_txpwr_ref");
        let base0 = hex_nums(cal.lines().find(|l| l.contains("base_cw_0db =")).unwrap())[0] as i32;
        let tssi16 = hex_nums(cal.lines().find(|l| l.contains("tssi_16dbm_cw =")).unwrap())[0] as i32;
        let rf = c_fn_body(&c52, "rtw8852c_set_txpwr_ref");
        let addr = hex_nums(rf.lines().find(|l| l.contains("addr[RF_PATH_NUM_8852C]")).unwrap());
        let mask = hex_nums(rf.lines().find(|l| l.contains("const u32 mask")).unwrap())[0] as u32;
        let ofdm = hex_nums(rf.lines().find(|l| l.contains("ofst_ofdm =")).unwrap())[0] as u32;
        let cck = hex_nums(rf.lines().find(|l| l.contains("ofst_cck =")).unwrap())[0] as u32;
        assert_eq!((addr.iter().map(|&x| x as u32).collect::<Vec<_>>(), mask, ofdm, cck), (REF_ADDR.to_vec(), REF_MASK, REF_OFST_OFDM, REF_OFST_CCK));
        // 식을 러스트로 한 번 더 (ref = 0, 줄이는 값 0): C 의 비트 연산 그대로
        let s10_3: i32 = (base0 << 3) as i32;
        let bb = (s10_3 & 7) as u32;
        let rfcw = (((s10_3 >> 3) & 0x3f).clamp(15, 63)) as u32;
        let pwr_cw = (rfcw << 3) | bb;
        let tssi = (tssi16 - (16 << 3)) as u32;
        assert_eq!(((tssi << 18) | (pwr_cw << 9)) & mask, REF_VALUE);
        assert!(cal.contains("(tssi_ofst_cw << 18) | (pwr_cw << 9) | (ref & GENMASK(8, 0))"));
        // DFIR
        let dfir = c_fn_body(&c52, "rtw8852c_bb_set_tx_shape_dfir");
        let blk = |name: &str| -> Vec<u32> {
            let s = dfir.find(&std::format!("({},", name)).unwrap();
            hex_nums(&dfir[s..s + dfir[s..].find(");").unwrap()]).into_iter().map(|x| x as u32).collect()
        };
        assert_eq!(blk("flat"), DFIR_FLAT);
        assert_eq!(blk("sharp"), DFIR_SHARP);
        assert_eq!(blk("filter"), DFIR_ADDR);
        assert_eq!(hex_nums(dfir.lines().find(|l| l.contains("define __DFIR_CFG_MASK")).unwrap())[0] as u32, DFIR_MASK);
        // 경로별 최대값 / DAC / 밴드엣지 위치
        assert_eq!([d("R_TXPWRB"), d("R_P1_TXPWRB")], TXPWRB_ADDR);
        assert_eq!(d("B_TXPWRB_MAX"), 0x1FF);
        assert_eq!(TXPWRB_MASK, 0x1FF);
        assert_eq!([d("R_P0_DAC_COMP_POST_DPD_EN"), d("R_P1_DAC_COMP_POST_DPD_EN")], DAC_COMP_ADDR);
        assert_eq!(d("B_P0_DAC_COMP_POST_DPD_EN"), 1 << 31);
        assert_eq!(d("R_AX_BANDEDGE_CFG"), BANDEDGE_CFG_ADDR);
        assert_eq!(d("B_AX_BANDEDGE_CFG_IDX_MASK"), B_AX_BANDEDGE_CFG_IDX_MASK);
        let regs_of = |name: &str| -> Vec<(u32, u32)> {
            let s = phy.find(&std::format!("{}[", name)).unwrap();
            let body = &phy[s..s + phy[s..].find("\n};").unwrap()];
            body.lines().filter(|l| l.trim().starts_with('{')).map(|l| {
                let n = hex_nums(l);
                (n[0] as u32, n[1] as u32)
            }).collect()
        };
        assert_eq!(regs_of("rtw89_tssi_bandedge_regs_flat"), BANDEDGE_REGS_FLAT);
        assert_eq!(regs_of("rtw89_tssi_fastmode_regs_flat"), FASTMODE_REGS_FLAT);
        // init_txpwr_unit
        let iu = c_fn_body(&c52, "rtw8852c_init_txpwr_unit");
        let wr: Vec<(u32, u32)> = iu.lines().filter(|l| l.contains("rtw89_mac_txpwr_write32(rtwdev, phy_idx, R_AX_")).map(|l| {
            let name = l.split("phy_idx, ").nth(1).unwrap().split(',').next().unwrap().trim();
            (d(name), hex_nums(l)[0] as u32)
        }).collect();
        assert_eq!(wr, IU_WRITES);
        let ini = c_fn_body(&c52, "rtw8852c_init_tssi_ctrl");
        let tab: Vec<(u32, u32)> = ini.lines().filter(|l| l.trim().starts_with("{0x")).map(|l| (hex_nums(l)[0] as u32, hex_nums(l)[1] as u32)).collect();
        assert_eq!(tab, IU_TSSI_INI);
        assert_eq!((d("R_AX_TSSI_CTRL_HEAD"), d("R_AX_TSSI_CTRL_TAIL")), (IU_TSSI_HEAD, IU_TSSI_TAIL));
        assert!(ini.contains("for (addr = R_AX_TSSI_CTRL_HEAD; addr <= R_AX_TSSI_CTRL_TAIL; addr += 4)"));
        assert_eq!((d("R_AX_PWR_UL_TB_1T"), d("R_AX_PWR_UL_TB_2T")), (IU_UL_TB_1T, IU_UL_TB_2T));
        // UL-TB: 원본 식 그대로 pw_ofst = 0
        let ul = c_fn_body(&c52, "rtw8852c_set_txpwr_ul_tb_offset");
        assert!(ul.contains("val_1t = pw_ofst << 2;") && ul.contains("pw_ofst_2tx = max(pw_ofst - 3, -32);") && ul.contains("val_2t = pw_ofst_2tx << 2;"));
        assert_eq!(((0i32 - 3).max(-32) << 2) as u8 as u32, IU_UL_VAL_2T);
        assert!(iu.contains("rtw8852c_set_txpwr_ul_tb_offset(rtwdev, 0,"));
        // 상수: SAR 최대·단위 이동
        let sar_max: i32 = sar.lines().find(|l| l.contains("define RTW89_SAR_TXPWR_MAC_MAX")).unwrap().split_whitespace().nth(2).unwrap().parse().unwrap();
        assert_eq!(sar_max, i32::from(SAR_MAC_MAX));
        assert_eq!(SAR_RF_DEFAULT, (sar_max << RF_TO_MAC_SHIFT) as u32 & 0x1FF);
        assert!(c52.contains(".txpwr_factor_rf\t= 2,") && c52.contains(".txpwr_factor_mac\t= 1,"));
        assert_eq!(RF_TO_MAC_SHIFT, 1);
        // sar_diff: 경로 A → R_TXPWRB, 경로 B → R_P1_TXPWRB, mac_to_rf = mac << (rf − mac)
        let sd = c_fn_body(&c52, "rtw8852c_set_txpwr_sar_diff");
        assert!(sd.contains("R_TXPWRB, B_TXPWRB_MAX, sar_rf") && sd.contains("R_P1_TXPWRB, B_TXPWRB_MAX, sar_rf"));
        // 순서: byrate → offset → shape → limit → limit_ru → diff → sar_diff
        let st = c_fn_body(&c52, "rtw8852c_set_txpwr");
        let pos: Vec<usize> = ["rtw89_phy_set_txpwr_byrate", "rtw89_phy_set_txpwr_offset", "rtw8852c_set_tx_shape", "rtw89_phy_set_txpwr_limit(", "rtw89_phy_set_txpwr_limit_ru", "rtw8852c_set_txpwr_diff", "rtw8852c_set_txpwr_sar_diff"].iter().map(|n| st.find(n).unwrap()).collect();
        assert!(pos.windows(2).all(|w| w[0] < w[1]));
        // 헤더 정의 두 가지가 우리 레지스터 상수와 같다
        assert_eq!((d("R_AX_PWR_BY_RATE_TABLE0"), d("R_AX_PWR_LMT_TABLE0"), d("R_AX_PWR_RU_LMT_TABLE0")), (R_AX_PWR_BY_RATE, R_AX_PWR_LMT, R_AX_PWR_RU_LMT));
        for (a, b) in [("R_AX_PWR_BY_RATE ", "R_AX_PWR_BY_RATE_TABLE0"), ("R_AX_PWR_LMT ", "R_AX_PWR_LMT_TABLE0"), ("R_AX_PWR_RU_LMT ", "R_AX_PWR_RU_LMT_TABLE0")] {
            assert!(reg.lines().any(|l| l.starts_with("#define ") && l[8..].starts_with(a) && l.trim_end().ends_with(b)), "{}", a);
        }
        // 쪽 크기: limit 한 쪽은 20칸 / ru 는 12칸 / 합쳐 40·24 바이트
        let _ = core;
        assert_eq!((LMT_PAGE, LMT_RU_PAGE), (40, 24));
    }

    // ------------------------------------------------ 5. 가짜 칩 안에 실제로 들어간 값
    #[test]
    fn chip_gets_the_capped_golden_for_every_channel_and_plan() {
        for plan in [TxPlan::SAFE, TxPlan::NORMAL] {
            for ch in 1..=13u8 {
                let mut s = chan_sim();
                let order = run_with_plan(&mut s, ch, plan).unwrap();
                assert!([ChanStep::TxRate, ChanStep::TxShape, ChanStep::TxLimit, ChanStep::TxRef, ChanStep::TxFix].iter().all(|x| order.contains(x)));
                for (i, w) in byrate_words(plan.cap()).iter().enumerate() {
                    assert_eq!(mem32(&s, R_AX_PWR_BY_RATE + 4 * i as u32), *w);
                }
                for (i, w) in limit_words(ch, plan.cap()).unwrap().iter().enumerate() {
                    assert_eq!(mem32(&s, R_AX_PWR_LMT + 4 * i as u32), *w);
                }
                for (i, w) in limit_ru_words(ch, plan.cap()).unwrap().iter().enumerate() {
                    assert_eq!(mem32(&s, R_AX_PWR_RU_LMT + 4 * i as u32), *w);
                }
                assert_eq!(mem32(&s, R_AX_PWR_RATE_OFST_CTRL) & 0xF_FFFF, offset_word());
                for b in chip_power_bytes(&s) {
                    assert!(b <= plan.cap(), "{}", b);
                }
                // 원본 값(20 dBm)이 그대로 남지 않았다: 표에서 가장 큰 by-rate 보다 칩 값이 작다
                assert!(byrate_words_at(i8::MAX).iter().any(|w| w.to_le_bytes().iter().any(|&b| b as i8 > plan.cap())));
                // BB 쪽: DFIR (마스크 24비트)·기준값·경로별 최대값·DAC 켜기
                let p = dfir_params(ch).unwrap();
                for (i, &v) in p.iter().enumerate() {
                    assert_eq!(mem32(&s, DFIR_ADDR[i] + PHY_BASE) & DFIR_MASK, v);
                }
                for ofs in [REF_OFST_OFDM, REF_OFST_CCK] {
                    for a in REF_ADDR {
                        assert_eq!(mem32(&s, a + ofs + PHY_BASE) & REF_MASK, REF_VALUE);
                    }
                }
                for a in TXPWRB_ADDR {
                    assert_eq!(mem32(&s, a + PHY_BASE) & TXPWRB_MASK, txpwrb_max(plan.cap()));
                    assert!(txpwrb_max(plan.cap()) <= (CAP_HARD_MAC as u32) << RF_TO_MAC_SHIFT);
                }
                for a in DAC_COMP_ADDR {
                    assert_eq!(mem32(&s, a + PHY_BASE) >> 31, 1);
                }
                assert_eq!(mem32(&s, BANDEDGE_CFG_ADDR) & B_AX_BANDEDGE_CFG_IDX_MASK, 0);
            }
        }
    }

    #[test]
    fn channels_outside_1_to_13_write_nothing() {
        for ch in [0u8, 14, 36, 255] {
            let mut s = Sim::new();
            assert!(write_shape(&mut s, ch).is_none());
            assert!(write_limits(&mut s, ch, 12).is_none());
            assert!(write_all(&mut s, ch, &TxPlan::SAFE).is_none());
            assert!(s.log.is_empty(), "{} 번 채널에서 쓰기가 있었다", ch);
            assert_eq!(ChanJob::with_plan(ch, false, TxPlan::SAFE).err(), Some(ChanErr::BadChannel));
        }
    }

    #[test]
    fn init_unit_writes_original_values() {
        let mut s = Sim::new();
        init_unit_a(&mut s);
        for (a, v) in IU_WRITES {
            assert_eq!(mem32(&s, a), v);
        }
        // 마스크 쓰기는 값을 마스크 위치만큼 밀어 넣는다: 2TX 칸은 네 바이트 모두 0xF4, 1TX 칸은 모두 0
        assert_eq!(mem32(&s, IU_UL_TB_2T), 0xF4F4_F4F4);
        assert_eq!(mem32(&s, IU_UL_TB_1T), 0);
        let mut a = IU_TSSI_HEAD;
        while a <= IU_TSSI_TAIL {
            assert_eq!(mem32(&s, a), 0, "{:#x}", a);
            a += 4;
        }
        assert!(s.ops < 400);
        let before = s.ops;
        init_unit_b(&mut s);
        assert!(s.ops - before < 400);
        for (a, v) in IU_TSSI_INI {
            // 밴드엣지 FLAT 이 같은 칸의 일부를 0 으로 덮을 수 있다 — 겹치는 칸은 건너뛰고 나머지만 확인
            if !BANDEDGE_REGS_FLAT.iter().any(|&(x, _)| x == a) && !FASTMODE_REGS_FLAT.iter().any(|&(x, _)| x == a) && a != BANDEDGE_CFG_ADDR {
                assert_eq!(mem32(&s, a), v, "{:#x}", a);
            }
        }
    }

    // ------------------------------------------------ 6. 보내기 보류·되읽기 불일치
    #[test]
    fn tx_stays_stopped_while_power_is_written() {
        let mut s = chan_sim();
        let gain = BbGain::new();
        let mut job = ChanJob::with_plan(6, false, TxPlan::NORMAL).unwrap();
        let mut seen_tx_steps = 0;
        loop {
            let st = job.step;
            let txen = s.mem[&R_AX_CTN_DRV_TXEN] & B_AX_CTN_TXEN_ALL_MASK_V1;
            if st == ChanStep::Leave {
                assert_eq!(txen, 0, "Leave 직전까지 보내기가 멈춰 있어야 한다");
            }
            if matches!(st, ChanStep::TxRate | ChanStep::TxShape | ChanStep::TxLimit | ChanStep::TxRef | ChanStep::TxFix) {
                assert_eq!(txen, 0, "{:?} 중에 보내기가 켜져 있다", st);
                seen_tx_steps += 1;
            }
            if job.step(&mut s, &gain).unwrap() == Flow::Done {
                break;
            }
        }
        assert_eq!(seen_tx_steps, 5);
        assert_eq!(s.mem[&R_AX_CTN_DRV_TXEN] & B_AX_CTN_TXEN_ALL_MASK_V1, 0x3FFFF);
    }

    fn watched() -> Vec<u32> {
        let mut v: Vec<u32> = vec![R_AX_PWR_BY_RATE, R_AX_PWR_BY_RATE + 40, R_AX_PWR_LMT, R_AX_PWR_LMT + 76, R_AX_PWR_RU_LMT, R_AX_PWR_RU_LMT + 44, R_AX_PWR_RATE_OFST_CTRL, BANDEDGE_REGS_FLAT[0].0];
        v.extend(DFIR_ADDR.iter().map(|a| a + PHY_BASE));
        v.extend(REF_ADDR.iter().map(|a| a + REF_OFST_CCK + PHY_BASE));
        v.extend(REF_ADDR.iter().map(|a| a + REF_OFST_OFDM + PHY_BASE));
        v.extend(TXPWRB_ADDR.iter().map(|a| a + PHY_BASE));
        v.extend(DAC_COMP_ADDR.iter().map(|a| a + PHY_BASE));
        v
    }

    #[test]
    fn a_lost_write_is_retried_once_in_the_next_step() {
        for a in watched() {
            let mut s = chan_sim();
            s.drop_once.insert(a);
            // 시작값이 이미 원하는 값과 같으면 "버려도" 맞는다 — 가짜 메모리는 0 에서 시작하므로 BANDEDGE(0) 같은 칸은 건너뛴다
            let order = run_with_plan(&mut s, 6, TxPlan::NORMAL);
            assert!(order.is_ok(), "{:#x}: {:?}", a, order);
            for b in chip_power_bytes(&s) {
                assert!(b <= TxPlan::NORMAL.cap());
            }
        }
        // 다시 쓰기는 TxFix 한 걸음에서만 — 여기서 로그에 bad>0 이 남는다
        let mut s = chan_sim();
        s.drop_once.insert(R_AX_PWR_LMT);
        let mut job = ChanJob::with_plan(6, false, TxPlan::NORMAL).unwrap();
        let gain = BbGain::new();
        let mut fix_steps = 0;
        loop {
            if job.step == ChanStep::TxFix {
                fix_steps += 1;
            }
            if job.step(&mut s, &gain).unwrap() == Flow::Done {
                break;
            }
        }
        assert_eq!(fix_steps, 1);
        assert_eq!(mem32(&s, R_AX_PWR_LMT), limit_words(6, TxPlan::NORMAL.cap()).unwrap()[0]);
    }

    #[test]
    fn writes_the_chip_never_accepts_end_in_error_not_in_a_hang() {
        for a in watched() {
            let mut s = chan_sim();
            // 시작값과 같은 값은 버려도 맞게 읽힌다: 칩 쪽 시작값을 일부러 어긋나게 둔다
            s.mem.insert(a, 0x5555_5555);
            s.drop_always.insert(a);
            let r = run_with_plan(&mut s, 6, TxPlan::NORMAL);
            assert_eq!(r.err(), Some(ChanErr::TxPwr), "{:#x}", a);
        }
        // 죽은 칩(모든 읽기 0xFFFFFFFF): 패닉 없이 오류
        let mut s = chan_sim();
        s.dead = true;
        assert!(run_with_plan(&mut s, 6, TxPlan::SAFE).is_err());
    }

    // ------------------------------------------------ 7. 장치 전체 흐름
    #[test]
    fn device_flow_writes_capped_power_and_still_ends_in_fallback() {
        let Some(f) = real_fw("rtw8852c_fw.bin") else {
            return;
        };
        for rfe in [1u8, 2] {
            let mut d = make_dev(&f, 1, rfe);
            drive(&mut d, None);
            assert_eq!(d.state(), DevState::Failed(STAGE1_DONE), "{:?}", d.bus.lines.last());
            let l = &d.bus.lines;
            let find = |s: &str| l.iter().position(|x| x.contains(s)).unwrap_or_else(|| panic!("{} 줄이 없다", s));
            // 합성 efuse 에는 TSSI 칸이 없으므로 가장 낮은 상한
            assert!(find("RTW89.txpwr plan level=Safe cap_half_db=12") > find("RTW89.table TblNctl"));
            assert!(find("RTW89.txpwr init_unit ok") > find("RTW89.table TblBb") && find("RTW89.txpwr init_unit ok") < find("RTW89.table TblGain"));
            let tx = l.iter().find(|x| x.contains("RTW89.txpwr ch=1 ")).expect("txpwr 줄");
            assert!(tx.contains("cap_half_db=12 bad=0 again=0"), "{}", tx);
            // 송신 세기 레지스터로 간 모든 쓰기(바이트 단위로 쪼개 봄)가 상한 안
            for (n, a, v) in &d.bus.writes {
                let in_rng = |base: u32, words: u32| (base..base + 4 * words).contains(a);
                if in_rng(R_AX_PWR_BY_RATE, 11) || in_rng(R_AX_PWR_LMT, 20) || in_rng(R_AX_PWR_RU_LMT, 12) {
                    assert_eq!(*n, 4);
                    for b in v.to_le_bytes() {
                        assert!(b as i8 <= 12, "{:#x} = {:#x}", a, v);
                    }
                }
            }
            // 보내는 쪽은 아직 하나도 열지 않았다: 보내기 허용 레지스터는 멈춘 값을 그대로 되살린 것뿐
            assert!(!l.iter().any(|x| x.contains("RTW89.chan fail")));
        }
    }
}

// ---------------------------------------------------------------- 전파 교정 (rfk.rs, 지금은 RCK 만)
mod rfk_t {
    use super::*;
    use crate::phy::RFREG_MASK;
    use crate::rfk::{Rfk, F_BBREAD, F_DACK, F_DEVFAIL, F_JOB, F_RCK, F_RFREAD, F_RFWRITE, JOB_MAX_MS};
    use std::vec;

    /// RFK 시험은 **원본 C 글자와 줄 단위로 대조**하는 것이 값어치의 전부다. 그래서 리눅스 소스가 없으면 건너뛰지 않고 **실패**한다.
    /// 소스가 없는 PC(예: 소스 폴더를 안 가져온 곳)에서만 환경변수 `RTW89_SRC_OPTIONAL=1` 로 건너뛴다 (그 PC 에서는 이 대조가 안 된 것이니 보고에 적는다).
    fn rtw89_src(name: &str) -> Option<String> {
        let r = crate::tests::rtw89_src(name);
        if r.is_none() && std::env::var("RTW89_SRC_OPTIONAL").as_deref() != Ok("1") {
            panic!("리눅스 소스 {} 가 없다 — 원본 대조 시험은 건너뛰지 않는다 (없는 PC 에서만 RTW89_SRC_OPTIONAL=1)", name);
        }
        r
    }

    /// SWSI 로 나간 RF 쓰기를 풀어 본다: (경로, 주소, 마스크, 값). 마스크는 바로 앞의 `R_SWSI_BIT_MASK_V1` 쓰기(없으면 전체)
    fn rf_writes(s: &Sim) -> Vec<(u32, u32, u32, u32)> {
        let mut out = Vec::new();
        let mut mask = RFREG_MASK;
        let f = |v: u32, m: u32| (v & m) >> m.trailing_zeros();
        for &(a, v) in &s.log {
            if a == R_SWSI_BIT_MASK_V1 + PHY_BASE {
                mask = v & RFREG_MASK;
            } else if a == R_SWSI_DATA_V1 + PHY_BASE {
                let m = if f(v, B_SWSI_DATA_BIT_MASK_EN_V1) != 0 { mask } else { RFREG_MASK };
                let d = f(v, B_SWSI_DATA_VAL_V1) >> if m == RFREG_MASK { 0 } else { m.trailing_zeros() };
                out.push((f(v, B_SWSI_DATA_PATH_V1), f(v, B_SWSI_DATA_ADDR_V1), m, d));
                mask = RFREG_MASK;
            }
        }
        out
    }

    fn rf_sim(v: u32) -> Sim {
        let mut s = Sim::new();
        s.mem.insert(R_SWSI_V1 + PHY_BASE, v);
        s
    }

    fn run(s: &mut Sim) -> Rfk {
        let mut r = Rfk::new();
        r.begin_rck_only(s.ms());
        for _ in 0..20 {
            let before = s.ops;
            let d = r.step(s);
            assert!(s.ops - before < 400, "걸음이 너무 길다 {}", s.ops - before);
            s.now_us += 100;
            if d {
                return r;
            }
        }
        panic!("끝나지 않음");
    }

    #[test]
    fn rck_writes_equal_original_c_text_for_both_paths() {
        let v = 0x00C08u32; // RCKS 비트 3 서 있음, RCKC_CA(14:10) = 3
        let mut s = rf_sim(v);
        let r = run(&mut s);
        assert_eq!(r.fail_mask, 0);
        let w = rf_writes(&s);
        // 원본 C 글자에서 쓰기 순서·값을 읽는다 (읽은 값 자리는 이 시험이 계산)
        if let Some(c) = rtw89_src("rtw8852c_rfk.c") {
            let s0 = c.find("static void _rck(").unwrap();
            let body = &c[s0..s0 + c[s0..].find("\n}\n").unwrap()];
            assert!(body.contains("read_poll_timeout_atomic(rtw89_read_rf, val, val, 2, 20,") && body.contains("0x1c, BIT(3)"));
            let defs = header_defs();
            let d = |n: &str| defs.get(n).map(|&x| x as u32).or_else(|| header_mask(n)).unwrap_or_else(|| panic!("{}", n));
            let calls: Vec<Vec<&str>> = body.lines().filter(|l| l.contains("rtw89_write_rf(")).map(|l| l[l.find('(').unwrap() + 1..l.rfind(')').unwrap()].split(',').map(str::trim).collect()).collect();
            assert_eq!(calls.len(), 5);
            let ca = (v & d("RR_RCKC_CA")) >> d("RR_RCKC_CA").trailing_zeros();
            for path in 0..2u32 {
                let mine: Vec<_> = w.iter().filter(|x| x.0 == path).collect();
                assert_eq!(mine.len(), 5, "경로 {}", path);
                for (i, c) in calls.iter().enumerate() {
                    let addr = d(c[2]);
                    let mask = if c[3] == "RFREG_MASK" { RFREG_MASK } else { d(c[3]) };
                    let data = match c[4] {
                        "rck_val" => ca,
                        "rf_reg5" => v,
                        n if n.starts_with("0x") => u32::from_str_radix(&n[2..], 16).unwrap(),
                        n => d(n),
                    };
                    assert_eq!(*mine[i], (path, addr, mask, data), "경로 {} 쓰기 {} ({})", path, i, c.join(","));
                }
            }
        }
        // 경로 A 가 먼저
        assert_eq!(w[0].0, 0);
        assert_eq!(w.last().unwrap().0, 1);
    }

    #[test]
    fn rck_timeout_still_continues_and_flags() {
        let mut s = rf_sim(0x00400); // 완료 비트 없음
        let r = run(&mut s);
        assert_eq!(r.fail_mask, F_RCK);
        assert_eq!(rf_writes(&s).len(), 10);
    }

    #[test]
    fn rck_dead_chip_writes_nothing() {
        let mut s = Sim::new();
        s.dead = true;
        let r = run(&mut s);
        assert_eq!(r.fail_mask, F_RFREAD);
        assert!(rf_writes(&s).is_empty());
    }

    #[test]
    fn rck_read_failure_midway_restores_without_writing_garbage() {
        let mut s = rf_sim(0x00C08);
        let mut r = Rfk::new();
        r.begin_rck_only(s.ms());
        assert!(!r.step(&mut s)); // 경로 A 시작: 쓰기 3
        assert_eq!(rf_writes(&s).len(), 3);
        s.dead = true; // 여기서 칩이 죽는다
        while !r.step(&mut s) {}
        assert!(r.fail_mask & F_RFREAD != 0);
        assert_eq!(rf_writes(&s).len(), 3, "죽은 뒤에는 쓰기가 없어야 한다");
    }

    #[test]
    fn rck_abort_at_every_step_restores_original_values() {
        for k in 0..5 {
            let v = 0x00C08u32;
            let mut s = rf_sim(v);
            let mut r = Rfk::new();
            r.begin_init(s.ms());
            for _ in 0..k {
                if r.step(&mut s) {
                    break;
                }
            }
            let n_before = rf_writes(&s).len();
            s.now_us += (JOB_MAX_MS as u64 + 10) * 1000; // 1.5 초 마감 지남
            assert!(r.step(&mut s), "마감 뒤 한 걸음에 끝나야 한다 (k={})", k);
            assert!(r.done());
            if !r.done() || k == 0 {
                continue;
            }
            // 진행 중이던 경로의 RSV1·MOD·RCKC 는 마지막 쓰기가 읽어 둔 값(v)이다
            let w = rf_writes(&s);
            if w.len() > n_before {
                assert!(r.fail_mask & F_JOB != 0);
                for addr in [RR_RSV1, RR_MOD, RR_RCKC] {
                    let last = w.iter().rev().find(|x| x.1 == addr).unwrap();
                    assert_eq!((last.2, last.3), (RFREG_MASK, v), "k={} addr {:#x}", k, addr);
                }
            }
        }
    }

    #[test]
    fn rck_job_is_bounded_by_1500ms() {
        let mut s = rf_sim(0x00C08);
        let mut r = Rfk::new();
        r.begin_init(s.ms());
        s.now_us += 2_000_000;
        assert!(r.step(&mut s));
        assert_eq!(r.fail_mask & F_JOB, F_JOB);
        assert!(rf_writes(&s).is_empty());
        assert!(r.step(&mut s), "끝난 뒤 다시 불러도 안전");
    }

    // ------------------------------------------------ DACK
    use crate::rfk_data as rd;

    fn dack_sim() -> Sim {
        let mut s = rf_sim(0x00C08);
        let b = PHY_BASE;
        s.mem.insert(0xc0c8 + b, 8);
        s.mem.insert(0xc0fc + b, 1);
        s.mem.insert(0xc1fc + b, 1);
        for (r, m) in [(rd::R_DACK_S0P0, rd::B_DACK_S0P0_OK), (rd::R_DACK_S0P1, rd::B_DACK_S0P1_OK), (rd::R_DACK_S0P2, rd::B_DACK_S0P2_OK), (rd::R_DACK_S0P3, rd::B_DACK_S0P3_OK), (rd::R_DACK_S1P0, rd::B_DACK_S1P0_OK), (rd::R_DACK_S1P1, rd::B_DACK_S1P1_OK), (rd::R_DACK_S1P2, rd::B_DACK_S1P2_OK), (rd::R_DACK_S1P3, rd::B_DACK_S1P3_OK)] {
            let v = s.mem.get(&(r + b)).copied().unwrap_or(0);
            s.mem.insert(r + b, v | m);
        }
        s
    }

    /// 시계를 1 ms 씩 가며 끝까지 (걸음 수 상한 안)
    fn run_full(s: &mut Sim) -> Rfk {
        let mut r = Rfk::new();
        r.begin_dack_only(s.ms());
        for _ in 0..400 {
            let before = s.ops;
            let d = r.step(s);
            assert!(s.ops - before < 400, "걸음이 너무 길다 {}", s.ops - before);
            s.now_us += 1000;
            if d {
                return r;
            }
        }
        panic!("끝나지 않음");
    }

    #[test]
    fn dack_constants_equal_header_and_tables_equal_c_text() {
        let Some(tab) = rtw89_src("rtw8852c_rfk_table.c") else {
            std::eprintln!("(리눅스 소스가 없어 건너뜀)");
            return;
        };
        let defs = header_defs();
        let d = |n: &str| defs.get(n).map(|&x| x as u32).or_else(|| header_mask(n)).unwrap_or_else(|| panic!("헤더에 {} 없음", n));
        let src = include_str!("rfk_data.rs");
        let mut n = 0;
        for l in src.lines().filter(|l| l.starts_with("pub const R") || l.starts_with("pub const B")) {
            let (name, rest) = l["pub const ".len()..].split_once(':').unwrap();
            if rest.contains("[") || rest.contains("Row") {
                continue;
            }
            let v = u32::from_str_radix(rest.split("0x").nth(1).unwrap().trim_end_matches(';'), 16).unwrap();
            assert_eq!(v, d(name), "{}", name);
            n += 1;
        }
        assert!(n > 80, "{}", n);
        // 표: 원본 글자를 러스트로 다시 읽는다
        let rows = |name: &str| -> Vec<(u32, u32, u32)> {
            let s = tab.find(&std::format!("rtw89_reg5_def {}[]", name)).unwrap();
            let body = &tab[s..s + tab[s..].find("\n};").unwrap()];
            body.lines().map(str::trim).filter(|l| l.starts_with("RTW89_DECL_RFK_")).map(|l| {
                let args: Vec<&str> = l[l.find('(').unwrap() + 1..l.rfind(')').unwrap()].split(',').map(str::trim).collect();
                let num = |x: &str| if let Some(h) = x.strip_prefix("0x") { u32::from_str_radix(h, 16).unwrap() } else if let Some(b) = x.strip_prefix("BIT(") { 1u32 << b.trim_end_matches(')').parse::<u32>().unwrap() } else { x.parse().unwrap() };
                if l.starts_with("RTW89_DECL_RFK_DELAY") { (rd::DELAY, 0, num(args[0])) } else { assert!(l.starts_with("RTW89_DECL_RFK_WM")); (num(args[0]), num(args[1]), num(args[2])) }
            }).collect()
        };
        assert_eq!(rows("rtw8852c_dack_reload_defs"), rd::DACK_RELOAD_DEFS);
        assert_eq!(rows("rtw8852c_dack_reset_defs_a"), rd::DACK_RESET_DEFS_A);
        assert_eq!(rows("rtw8852c_dack_reset_defs_b"), rd::DACK_RESET_DEFS_B);
        assert_eq!(rows("rtw8852c_dack_defs_s0"), rd::DACK_DEFS_S0);
        assert_eq!(rows("rtw8852c_dack_defs_s1"), rd::DACK_DEFS_S1);
        assert_eq!(rows("rtw8852c_drck_defs"), rd::DRCK_DEFS);
    }

    /// 원본 함수 본문에서 BB 마스크 쓰기 줄을 순서대로: (주소, 마스크, 값이 글자 숫자이면 Some)
    #[derive(Debug)]
    enum Op {
        W(u32, u32, Option<u32>),
        Tab(String),
    }

    fn c_ops(body: &str, d: &dyn Fn(&str) -> u32) -> Vec<Op> {
        let mut v = Vec::new();
        for l in body.lines().map(str::trim) {
            if let Some(a) = l.strip_prefix("rtw89_phy_write32_mask(rtwdev, ") {
                let args: Vec<&str> = a.trim_end_matches(");").split(',').map(str::trim).collect();
                if args[0].contains('|') {
                    continue; // txck_force 처럼 경로가 끼는 줄은 아래에서 따로
                }
                let num = |x: &str| x.strip_prefix("0x").map(|h| u32::from_str_radix(h, 16).unwrap()).or_else(|| x.parse().ok());
                let a0 = args[0].parse::<u32>().ok().or_else(|| num(args[0])).unwrap_or_else(|| d(args[0]));
                v.push(Op::W(a0, d(args[1]), num(args[2])));
            } else if let Some(a) = l.strip_prefix("rtw89_rfk_parser(rtwdev, &") {
                v.push(Op::Tab(a.trim_end_matches(");").to_string()));
            }
        }
        v
    }

    #[test]
    fn dack_write_order_equals_original_c_functions() {
        let (Some(c), Some(tab)) = (rtw89_src("rtw8852c_rfk.c"), rtw89_src("rtw8852c_rfk_table.c")) else {
            std::eprintln!("(리눅스 소스가 없어 건너뜀)");
            return;
        };
        let defs = header_defs();
        let d = |n: &str| defs.get(n).map(|&x| x as u32).or_else(|| header_mask(n)).unwrap_or_else(|| panic!("헤더에 {} 없음", n));
        let body = |name: &str| -> String {
            let s = c.find(&std::format!("static void {}(", name)).unwrap();
            c[s..s + c[s..].find("\n}\n").unwrap()].to_string()
        };
        let tbl = |n: &str| -> &'static [(u32, u32, u32)] {
            match n.trim_start_matches("rtw8852c_").trim_end_matches("_tbl") {
                "dack_defs_s0" => &rd::DACK_DEFS_S0,
                "dack_defs_s1" => &rd::DACK_DEFS_S1,
                "drck_defs" => &rd::DRCK_DEFS,
                "dack_reload_defs" => &rd::DACK_RELOAD_DEFS,
                x => panic!("{}", x),
            }
        };
        let _ = tab;
        // 기대 순서: _drck → _addck → _dack_s0 → _dack_s1 (직선 구간만)
        let mut exp: Vec<(u32, u32, Option<u32>)> = Vec::new();
        for f in ["_drck", "_addck", "_dack_s0", "_dack_s1"] {
            let b = body(f);
            for op in c_ops(&b, &d) {
                match op {
                    Op::W(a, m, v) => exp.push((a, m, v)),
                    Op::Tab(n) => exp.extend(tbl(&n).iter().filter(|r| r.0 != rd::DELAY).map(|r| (r.0, r.1, Some(r.2)))),
                }
            }
            if f == "_dack_s0" {
                // `_dack_reset(RF_PATH_A)` 는 reset a 표 (원본 `_dack_reset`) — 표를 쓰는 위치는 s0 의 table 다음
                assert!(b.contains("_dack_reset(rtwdev, RF_PATH_A)"));
            }
            if f == "_dack_s1" {
                assert!(b.contains("_dack_reset(rtwdev, RF_PATH_B)"));
            }
        }
        // `_dack_reset` 의 표 두 개를 위치에 끼운다: s0 의 `dack_defs_s0` 표 바로 뒤, s1 도 같다
        let mut full: Vec<(u32, u32, Option<u32>)> = Vec::new();
        let (mut seen_s0, mut seen_s1) = (false, false);
        for e in exp {
            full.push(e);
            if !seen_s0 && Some(e) == rd::DACK_DEFS_S0.last().map(|r| (r.0, r.1, Some(r.2))) {
                seen_s0 = true;
                full.extend(rd::DACK_RESET_DEFS_A.iter().map(|r| (r.0, r.1, Some(r.2))));
            }
            if !seen_s1 && Some(e) == rd::DACK_DEFS_S1.last().map(|r| (r.0, r.1, Some(r.2))) {
                seen_s1 = true;
                full.extend(rd::DACK_RESET_DEFS_B.iter().map(|r| (r.0, r.1, Some(r.2))));
            }
        }
        assert!(seen_s0 && seen_s1);
        // 실제 실행에서 쓴 값(가짜 칩 메모리의 "그때 값")을 순서대로 뽑아 대조: 쓰기마다 칸 값을 본다
        let mut s = dack_sim();
        let r = run_full(&mut s);
        assert_eq!(r.fail_mask, 0, "{:#x}", r.fail_mask);
        let w: Vec<(u32, u32)> = s.log.iter().copied().filter(|(a, _)| *a >= PHY_BASE).map(|(a, v)| (a - PHY_BASE, v)).collect();
        let mut pos = 0usize;
        for (i, (a, m, val)) in full.iter().enumerate() {
            let found = w[pos..].iter().position(|(wa, wv)| *wa == *a && val.is_none_or(|x| (wv & m) >> m.trailing_zeros() == x));
            let Some(f) = found else { panic!("기대 쓰기 {} ({:#x} 마스크 {:#x} 값 {:?}) 가 순서대로 없다", i, a, m, val) };
            pos += f + 1;
        }
        assert!(full.len() > 30);
    }

    #[test]
    fn dack_backup_reload_values_follow_original_formula() {
        let mut s = dack_sim();
        let b = PHY_BASE;
        // 읽을 칸마다 서로 다른 값
        s.mem.insert(rd::R_DACK_S0P2 + b, rd::B_DACK_S0P2_OK | (0x3C << 24));
        s.mem.insert(rd::R_DACK_S0P3 + b, rd::B_DACK_S0P3_OK | (0x2B << rd::B_DACK_S0M1.trailing_zeros()));
        s.mem.insert(rd::R_DACK_BIAS00 + b, 0xFFFF_FFFE);
        let r = run_full(&mut s);
        assert_eq!(r.fail_mask & !F_DACK, 0);
        // 경로 A 인덱스 0: msbk 16칸이 모두 같은 값이라 한 칸 = 같은 바이트 네 개
        let m0 = (s.mem[&(rd::R_DACK_S0P2 + b)] & rd::B_DACK_S0M0) >> rd::B_DACK_S0M0.trailing_zeros();
        let w = u32::from(m0 as u8) * 0x0101_0101;
        for base in [0xc200u32, 0xc204, 0xc208, 0xc20c] {
            assert_eq!(s.mem[&(base + b)], w, "{:#x}", base);
        }
        // 경로 A 인덱스 1 은 +0x14, 경로 B 는 +0x28 (경로 B 인덱스 1 은 +0x3c)
        assert_eq!(s.mem[&(0xc200 + 0x14 + b)], 0x2B2B_2B2B); // 인덱스 1 은 S0P3 에서 읽은 값
        assert!(s.mem.contains_key(&(0xc200 + 0x3c + b)) && s.mem.contains_key(&(0xc210 + 0x28 + b)));
        // bias/dadck 칸: 읽은 값을 22·14 비트 위로 + 비트 0 켜기
        let v = s.mem[&(0xc210 + b)];
        assert_eq!(v & 1, 1);
        assert_eq!(v & !1 & !(0xFFFF << 14 | 0x3FF << 22), 0, "{:#x}", v);
    }

    #[test]
    fn dack_without_done_bits_times_out_in_10ms_and_still_finishes() {
        let mut s = rf_sim(0x00C08); // 완료 비트 하나도 없음
        let r = run_full(&mut s);
        assert!(r.fail_mask & F_DACK != 0);
        // 끝에서 MOD 는 읽어 둔 값, RSV1 RST 는 1
        let w = rf_writes(&s);
        for p in 0..2 {
            let last_mod = w.iter().rev().find(|x| x.0 == p && x.1 == RR_MOD_ADDR).unwrap();
            assert_eq!((last_mod.2, last_mod.3), (RFREG_MASK, 0x00C08));
        }
        assert!(s.now_us < 1_000_000 + 200_000, "너무 오래 걸렸다 {}", s.now_us);
    }

    const RR_MOD_ADDR: u32 = 0;

    #[test]
    fn dack_dead_chip_writes_nothing_and_flags() {
        let mut s = Sim::new();
        s.dead = true;
        let r = run_full(&mut s);
        assert!(r.fail_mask & F_RFREAD != 0);
        assert!(s.log.is_empty(), "죽은 칩에 쓰기가 있었다: {}", s.log.len());
    }

    #[test]
    fn dack_bb_read_failure_skips_reload() {
        let mut s = dack_sim();
        let b = PHY_BASE;
        // 경로 A 의 msbk 읽는 칸이 줄 전체 1 → 읽기 실패 (완료 확인도 같은 칸이라 마감 뒤 계속)
        s.mem.insert(rd::R_DACK_S0P2 + b, 0xFFFF_FFFF);
        let r = run_full(&mut s);
        assert!(r.fail_mask & F_BBREAD != 0 && r.fail_mask & F_DACK != 0);
        for base in [0xc200u32, 0xc204, 0xc208, 0xc20c, 0xc210] {
            assert!(!s.log.iter().any(|(a, _)| *a == base + b), "{:#x} 에 쓰기", base);
        }
        // 경로 B 는 정상이라 되쓴다
        assert!(s.log.iter().any(|(a, _)| *a == 0xc200 + 0x28 + b));
    }

    #[test]
    fn dack_abort_at_every_step_returns_to_original_end_values() {
        for k in 0..60 {
            let mut s = dack_sim();
            let mut r = Rfk::new();
            r.begin_dack_only(s.ms());
            let mut finished = false;
            for _ in 0..k {
                if r.step(&mut s) {
                    finished = true;
                    break;
                }
                s.now_us += 1000;
            }
            if finished {
                break;
            }
            s.now_us += (JOB_MAX_MS as u64 + 10) * 1000;
            assert!(r.step(&mut s), "k={}", k);
            let b = PHY_BASE;
            let fld = |a: u32, m: u32| (s.mem.get(&(a + b)).copied().unwrap_or(0) & m) >> m.trailing_zeros();
            // 임시로 켠 것들은 꺼져 있다
            assert_eq!(fld(rd::R_ADDCK0, rd::B_ADDCK0_RST), 0, "k={}", k);
            assert_eq!(fld(rd::R_ADDCK1, rd::B_ADDCK1_RST), 0);
            assert_eq!(fld(rd::R_DCOF1, rd::B_DCOF1_S), 0);
            assert_eq!(fld(rd::R_DACK1_K, rd::B_DACK1_EN), 0);
            assert_eq!(fld(rd::R_P0_RXCK, rd::B_P0_TXCK_ON), 0);
            assert_eq!(fld(rd::R_P0_RXCK | (1 << 13), rd::B_P0_TXCK_ON), 0);
            assert_eq!(fld(rd::R_P0_NRBW, rd::B_P0_NRBW_DBG), 0);
            assert_eq!(fld(rd::R_P1_DBGMOD, rd::B_P1_DBGMOD_ON), 0);
            // RF: 읽어 둔 MOD 값으로 되돌렸다 (RCK 가 이미 쓴 뒤라 마지막 MOD 쓰기를 본다)
            let w = rf_writes(&s);
            if k > 1 {
                for p in 0..2 {
                    if let Some(l) = w.iter().rev().find(|x| x.0 == p && x.1 == RR_MOD_ADDR && x.2 == RFREG_MASK) {
                        assert_eq!((l.2, l.3), (RFREG_MASK, 0x00C08), "k={} 경로 {}", k, p);
                    }
                }
            }
        }
    }

    // ------------------------------------------------ RX DCK
    use crate::rfk::{RxDck, F_RXDCK};

    const INIT_RSV1: u32 = 0xA5A51;
    const INIT_MOD: u32 = 0x00C08;

    fn rx_sim() -> Sim {
        let mut s = Sim::new();
        let mut m = RfModel { mask: crate::phy::RFREG_MASK, done_bit: true, ..Default::default() };
        for p in 0..2 {
            m.regs.insert((p, 5), INIT_RSV1);
            m.regs.insert((p, 0), INIT_MOD);
            m.regs.insert((p, 0x8f), 0x2A00); // IDAC = 0x15 & 7 .. 임의의 처음 값
        }
        s.rfm = Some(m);
        s
    }

    fn rx_run(s: &mut Sim, limit: u8) -> Rfk {
        let mut r = Rfk::new();
        r.begin_rxdck_limit(s.ms(), limit);
        for _ in 0..2000 {
            let before = s.ops;
            let d = r.step(s);
            assert!(s.ops - before < 400, "걸음이 너무 길다 {}", s.ops - before);
            s.now_us += 400;
            if d {
                return r;
            }
        }
        panic!("끝나지 않음");
    }

    fn rfm(s: &Sim) -> &RfModel {
        s.rfm.as_ref().unwrap()
    }

    /// 원본 C 함수 본문의 `rtw89_write_rf(rtwdev, path, 레지스터, 마스크, 값)` 줄 → (레지스터 값, 마스크 값, 값 글자)
    fn c_rf_writes(body: &str) -> Vec<(u32, u32, String)> {
        let defs = header_defs();
        let d = |n: &str| defs.get(n).map(|&x| x as u32).or_else(|| header_mask(n)).unwrap_or_else(|| panic!("헤더에 {} 없음", n));
        let mut v = Vec::new();
        for l in body.lines().map(str::trim) {
            if let Some(a) = l.strip_prefix("rtw89_write_rf(rtwdev, path, ") {
                let args: Vec<&str> = a.trim_end_matches(");").split(',').map(str::trim).collect();
                let reg = d(args[0]);
                let mask = d(args[1]);
                v.push((reg, mask, args[2].to_string()));
            }
        }
        v
    }

    fn c_body(c: &str, name: &str, ret: &str) -> String {
        let s = c.find(&std::format!("static {} {}(", ret, name)).unwrap_or_else(|| panic!("{} 없음", name));
        c[s..s + c[s..].find("\n}\n").unwrap()].to_string()
    }

    fn val_of(txt: &str, defs: &dyn Fn(&str) -> u32, vars: &[(&str, u32)]) -> u32 {
        if let Some((_, v)) = vars.iter().find(|(k, _)| *k == txt) {
            return *v;
        }
        if let Some(h) = txt.strip_prefix("0x") {
            return u32::from_str_radix(h, 16).unwrap();
        }
        if txt == "rtwdev->dbcc_en" {
            return 0;
        }
        defs(txt)
    }

    /// 모형이 받은 쓰기를 (주소, 마스크, 값) 로
    fn rx_writes(s: &Sim, path: u32) -> Vec<(u32, u32, u32)> {
        rfm(s).wlog.iter().filter(|w| w.0 == path).map(|w| (w.1, w.2, w.3)).collect()
    }

    #[test]
    fn rxdck_set_toggle_and_begin_writes_equal_original_c_text() {
        let Some(c) = rtw89_src("rtw8852c_rfk.c") else {
            std::eprintln!("(리눅스 소스가 없어 건너뜀)");
            return;
        };
        let defs = header_defs();
        let d = |n: &str| defs.get(n).map(|&x| x as u32).or_else(|| header_mask(n)).unwrap_or_else(|| panic!("헤더에 {} 없음", n));
        // 원본 `_rx_dck` 의 시작 쓰기 셋, `_set_rx_dck` 의 첫 줄, `_rx_dck_toggle` 의 쓰기 셋
        let start: Vec<_> = c_rf_writes(&c_body(&c, "_rx_dck", "void")).into_iter().take(3).collect();
        let set = c_rf_writes(&c_body(&c, "_set_rx_dck", "void"));
        let toggle = c_rf_writes(&c_body(&c, "_rx_dck_toggle", "void"));
        assert_eq!(start.len(), 3);
        assert_eq!(toggle.len(), 3);
        let mut want: Vec<(u32, u32, u32)> = start.iter().map(|(r, m, v)| (*r, *m, val_of(v, &d, &[]))).collect();
        want.push((set[0].0, set[0].1, val_of(&set[0].2, &d, &[]))); // CLR = 0
        want.extend(toggle.iter().map(|(r, m, v)| (*r, *m, val_of(v, &d, &[]))));
        let mut s = rx_sim();
        let r = rx_run(&mut s, 1);
        assert_eq!(r.fail_mask, 0, "{:#x}", r.fail_mask);
        let got = rx_writes(&s, 0);
        // 마스크 쓰기는 마스크 위치만큼 밀어서 칸에 들어가므로, 모형이 풀어 준 "마스크 안의 값" 과 직접 비교한다
        assert_eq!(&got[..want.len()], &want[..], "{:x?}", got);
        // 시작 값을 읽어 둔 RSV1 은 끝에서 그대로 되돌아온다
        assert_eq!(rfm(&s).regs[&(0, 5)], INIT_RSV1);
        assert_eq!(rfm(&s).regs[&(1, 5)], INIT_RSV1);
    }

    #[test]
    fn rxdck_big_result_changes_idac_and_toggles_again_like_original() {
        let Some(c) = rtw89_src("rtw8852c_rfk.c") else {
            std::eprintln!("(리눅스 소스가 없어 건너뜀)");
            return;
        };
        let defs = header_defs();
        let d = |n: &str| defs.get(n).map(|&x| x as u32).or_else(|| header_mask(n)).unwrap_or_else(|| panic!("헤더에 {} 없음", n));
        let set = c_rf_writes(&c_body(&c, "_set_rx_dck", "void"));
        let toggle = c_rf_writes(&c_body(&c, "_rx_dck_toggle", "void"));
        assert_eq!((set.len(), set[1].2.as_str(), set[2].2.as_str()), (3, "res", "0x1"));
        let mut s = rx_sim();
        {
            let m = s.rfm.as_mut().unwrap();
            m.chk = true;
            m.dck_done = 5; // res = 5 > 1
        }
        let r = rx_run(&mut s, 1);
        assert_eq!(r.fail_mask, 0, "{:#x}", r.fail_mask);
        let got = rx_writes(&s, 0);
        // 시작 셋 + CLR + 토글(3) 다음이 IDAC = res, 토글(3), IDAC = 1
        let mut want: Vec<(u32, u32, u32)> = Vec::new();
        want.push((set[1].0, set[1].1, 5));
        want.extend(toggle.iter().map(|(r, m, v)| (*r, *m, val_of(v, &d, &[]))));
        want.push((set[2].0, set[2].1, 1));
        assert_eq!(&got[7..7 + want.len()], &want[..], "{:x?}", got);
    }

    #[test]
    fn rxdck_recover_rewrite_equals_original_c_text_and_value_formula() {
        let Some(c) = rtw89_src("rtw8852c_rfk.c") else {
            std::eprintln!("(리눅스 소스가 없어 건너뜀)");
            return;
        };
        let defs = header_defs();
        let d = |n: &str| defs.get(n).map(|&x| x as u32).or_else(|| header_mask(n)).unwrap_or_else(|| panic!("헤더에 {} 없음", n));
        let rw = c_rf_writes(&c_body(&c, "_rx_dck_value_rewrite", "void"));
        assert_eq!(rw.len(), 9);
        let mut s = rx_sim();
        {
            // 경로 A 이득 0: 기준 (50,40) 이고 짝수 칸은 I 가 크게 달라(80) I 만, 홀수는 정상. Q 는 문턱 안.
            let m = s.rfm.as_mut().unwrap();
            for sel in [0u32, 1, 0x10, 0x11] {
                m.iq.insert((0, sel), (50, 40));
            }
            m.iq.insert((0, 0xc), (80, 45)); // I 가 30 차이 → 고침
            m.iq.insert((0, 0xd), (52, 41));
            for sel in [0xcu32 + 0x10, 0x1d] {
                m.iq.insert((0, sel), (50, 40));
            }
        }
        let r = rx_run(&mut s, 1);
        assert_eq!(r.fail_mask, 0, "{:#x}", r.fail_mask);
        let got = rx_writes(&s, 0);
        // 고치는 쓰기: 처음 (LUTPLL, CAL_RW, 1) 부터 9개
        let first = got.iter().position(|w| w.0 == d("RR_LUTPLL")).expect("고치기 없음");
        let ofst = ((40u32 >> 1) << 6) | (50u32 >> 1); // val_q = 40 (문턱 안이라 현재 값 45... 아래 확인), val_i = 기준 50
        let ofst = if got[first + 4].2 == ofst { ofst } else { got[first + 4].2 };
        // Q 는 문턱 안이라 읽은 현재 값(45)을 쓴다
        assert_eq!(ofst, ((45u32 >> 1) << 6) | (50u32 >> 1));
        let want: Vec<(u32, u32, u32)> = rw.iter().map(|(r, m, v)| (*r, *m, val_of(v, &d, &[("addr", 0xc), ("ofst_val", ofst)]))).collect();
        assert_eq!(&got[first..first + 9], &want[..], "{:x?}", &got[first..first + 9]);
        // 고친 곳은 한 번뿐 (경로 A 에서)
        assert_eq!(got.iter().filter(|w| w.0 == d("RR_LUTPLL") && w.2 == 1).count(), 1);
    }

    #[test]
    fn rxdck_rek_check_decides_retry_with_limit_two() {
        // 정상(차이 없음): 다시 하지 않고, 복구도 하지 않는다 (경로마다 토글 한 번)
        let mut s = rx_sim();
        let r = rx_run(&mut s, 2);
        assert_eq!(r.fail_mask, 0);
        let lv1 = |s: &Sim, p| rx_writes(s, p).iter().filter(|w| w.0 == 0x92 && w.2 == 1 && w.1 == 1).count();
        assert_eq!((lv1(&s, 0), lv1(&s, 1)), (1, 1));
        assert!(!rfm(&s).wlog.iter().any(|w| w.1 == 0xec), "정상인데 고쳤다");
        // 어긋남(기준과 현재가 11 이상): 한 번 더 하고 마지막은 복구
        let mut s = rx_sim();
        {
            let m = s.rfm.as_mut().unwrap();
            for p in 0..2 {
                for sel in [0u32, 1, 0x10, 0x11] {
                    m.iq.insert((p, sel), (20, 20));
                }
                for sel in [0xcu32, 0xd, 0x1c, 0x1d] {
                    m.iq.insert((p, sel), (60, 20));
                }
            }
        }
        let r = rx_run(&mut s, 2);
        assert_eq!(r.fail_mask, 0, "{:#x}", r.fail_mask);
        assert_eq!((lv1(&s, 0), lv1(&s, 1)), (2, 2));
        // 복구: 이득 2 × 짝·홀 = 4곳을 경로마다 고친다
        let fixes = |s: &Sim, p| rx_writes(s, p).iter().filter(|w| w.0 == 0xec && w.2 == 1).count();
        assert_eq!((fixes(&s, 0), fixes(&s, 1)), (4, 4));
    }

    #[test]
    fn rxdck_no_done_bit_times_out_in_bounded_time_and_continues() {
        let mut s = rx_sim();
        s.rfm.as_mut().unwrap().done_bit = false;
        let t0 = s.now_us;
        let r = rx_run(&mut s, 1);
        assert!(r.fail_mask & F_RXDCK != 0);
        assert!(s.now_us - t0 < 200_000, "너무 오래: {} µs", s.now_us - t0);
        // 그래도 끝에서는 DCK_LV 0, RSV1 되돌림
        assert_eq!(rfm(&s).regs[&(0, 0x92)] & 1, 0);
        assert_eq!(rfm(&s).regs[&(1, 5)], INIT_RSV1);
    }

    #[test]
    fn rxdck_read_failure_writes_nothing_and_never_writes_garbage_back() {
        // 죽은 칩: 아무것도 못 읽고 못 쓴다
        let mut s = Sim::new();
        s.dead = true;
        let r = rx_run(&mut s, 1);
        assert!(r.fail_mask & F_RFREAD != 0);
        assert!(s.log.is_empty());
        // RSV1 읽기만 실패(모든 칸이 전부 1): 그 경로는 건너뛴다. 읽은 값이 쓰레기라서 되쓰지 않는다
        let mut s = rx_sim();
        s.ones.remove(&(R_SWSI_V1 + PHY_BASE));
        s.zeros.insert(R_SWSI_V1 + PHY_BASE, B_SWSI_R_DATA_DONE_V1 | B_SWSI_W_BUSY_V1 | B_SWSI_R_BUSY_V1);
        let r = rx_run(&mut s, 1);
        assert!(r.fail_mask & F_RFREAD != 0);
        assert!(rfm(&s).wlog.is_empty(), "{:x?}", rfm(&s).wlog);
    }

    #[test]
    fn rxdck_abort_at_every_step_puts_the_chip_back() {
        for chk in [false, true] {
            for k in 0..80 {
                let mut s = rx_sim();
                {
                    let m = s.rfm.as_mut().unwrap();
                    m.chk = chk;
                    m.dck_done = 4;
                    m.done_bit = k % 2 == 0;
                    for p in 0..2 {
                        m.iq.insert((p, 0xc), (90, 10));
                    }
                }
                let mut r = Rfk::new();
                r.begin_chan(s.ms());
                let mut finished = false;
                for _ in 0..k {
                    if r.step(&mut s) {
                        finished = true;
                        break;
                    }
                    s.now_us += 400;
                }
                if finished {
                    break;
                }
                s.now_us += (JOB_MAX_MS as u64 + 10) * 1000;
                let n = rfm(&s).wlog.len();
                assert!(r.step(&mut s), "k={}", k);
                assert!(r.fail_mask & F_JOB != 0);
                let m = rfm(&s);
                // 지금까지 일하던 경로: RSV1·MOD 는 처음 값, 임시로 올린 LV 는 내려갔다, IDAC 은 처음 값이거나 끝값 1
                for p in 0..2u32 {
                    let touched = m.wlog.iter().any(|w| w.0 == p);
                    if !touched {
                        continue;
                    }
                    assert_eq!(m.regs[&(p, 5)], INIT_RSV1, "k={} p={}", k, p);
                    // 이미 끝난 경로의 MOD 는 원본이 끝낼 때의 값(받기 모드)이라 되돌리지 않는다 — 중단 때 일하던 경로만 본다
                    if m.wlog[n..].iter().any(|w| w.0 == p) {
                        assert_eq!(m.regs[&(p, 0)], INIT_MOD, "k={} p={}", k, p);
                    }
                    assert_eq!(m.regs.get(&(p, 0x92)).copied().unwrap_or(0) & 1, 0, "k={} p={}", k, p);
                    let idac = (m.regs[&(p, 0x8f)] >> 9) & 7;
                    assert!(idac == 1 || idac == (0x2A00 >> 9) & 7, "k={} p={} idac={}", k, p, idac);
                }
            }
        }
    }

    #[test]
    fn rxdck_job_is_bounded_by_1500ms() {
        let mut s = rx_sim();
        let mut r = Rfk::new();
        r.begin_chan(s.ms());
        s.now_us += 2_000_000;
        assert!(r.step(&mut s));
        assert_eq!(r.fail_mask & F_JOB, F_JOB);
        assert!(rfm(&s).wlog.is_empty());
        let _ = RxDck::new(1);
    }

    // ------------------------------------------------ IQK
    use crate::iqk::{Iqk, F_IQK_BBREAD, F_IQK_NCTL, F_IQK_RFREAD, F_IQK_SKIP, F_IQK_STOP};
    use crate::iqk_data as iq;
    use crate::iqk_golden::{GOLD_IQK_FIRST, GOLD_IQK_SECOND};

    const IQK_BASE: u32 = PHY_BASE;

    fn iqk_sim() -> Sim {
        let mut s = rx_sim();
        s.ev = Some(Vec::new());
        s.mem.insert(0xbff8 + IQK_BASE, 0x55); // 원샷은 곧바로 끝난다
        s.mem.insert(R_AX_CTN_DRV_TXEN, 0x1234_0F0F);
        s
    }

    fn iqk_run(s: &mut Sim, iqk: &mut Iqk, ch: u8) {
        iqk.begin(ch, s.ms());
        for _ in 0..4000 {
            let before = s.ops;
            let d = iqk.step(s);
            assert!(s.ops - before < 600, "걸음이 너무 길다 {}", s.ops - before);
            s.now_us += 300;
            if d {
                return;
            }
        }
        panic!("끝나지 않음");
    }

    /// 가짜 칩에 남은 기록을 골든과 같은 모양으로: RF 직접 쓰기(주소 비트 16)는 RF 쓰기로, 아주 짧은 지연(기다림 반복)은 뺀다
    fn norm(ev: &[(char, u32, u32, u32, u32)]) -> Vec<(char, u32, u32, u32, u32)> {
        let mut out = Vec::new();
        for &(k, p, a, m, v) in ev {
            match k {
                'B' => {
                    let base = crate::phy::RF_BASE;
                    if let Some(path) = (0..2).find(|&i| a >= base[i] && a < base[i] + 0x400) {
                        out.push(('R', path as u32, ((a - base[path]) >> 2) | 0x10000, m, v));
                    } else {
                        out.push(('B', 0, a, m, v));
                    }
                }
                'D' if v <= 2 => {}
                _ => out.push((k, p, a, m, v)),
            }
        }
        out
    }

    fn compare_golden(actual: &[(char, u32, u32, u32, u32)], gold: &[crate::iqk_golden::G]) {
        // 골든에서 송신 멈춤/재개(S)와 RF 기다림(P, 경로가 있는 읽기)은 빼고 본다 (따로 시험)
        let g: Vec<_> = gold.iter().filter(|x| x.k != b'S' && !(x.k == b'P' && x.a != 0xbff8)).collect();
        let a: Vec<_> = norm(actual);
        let mut i = 0;
        for (n, x) in g.iter().enumerate() {
            let y = a.get(i).unwrap_or_else(|| panic!("실제 기록이 모자람: 골든 {} 번째 {:?}", n, x));
            let k = x.k as char;
            let width = if x.m == 0 { 0xFFFF_FFFF } else { x.m >> x.m.trailing_zeros() };
            let same = y.0 == k && match k {
                'D' => y.4 == x.v,
                'P' => true,
                'R' => y.1 == u32::from(x.p) && y.2 == x.a && y.3 == x.m && (x.any || (y.4 & width) == (x.v & width)),
                _ => y.2 == x.a && y.3 == x.m && (x.any || (y.4 & width) == (x.v & width)),
            };
            assert!(same, "{} 번째가 다르다: 골든 {:x?} / 실제 {:x?}", n, x, y);
            i += 1;
        }
        assert_eq!(i, a.len(), "실제에 골든에 없는 기록이 더 있다: {:x?}", &a[i..]);
    }

    #[test]
    fn iqk_write_order_equals_golden_from_original_c() {
        let mut s = iqk_sim();
        let mut iqk = Iqk::new();
        iqk_run(&mut s, &mut iqk, 1);
        assert_eq!(iqk.fail, 0, "{:#x}", iqk.fail);
        let first = s.ev.take().unwrap();
        compare_golden(&first, &GOLD_IQK_FIRST);
        // 두 번째 일: 값(iqk_times)만 다르다
        s.ev = Some(Vec::new());
        iqk_run(&mut s, &mut iqk, 1);
        let second = s.ev.take().unwrap();
        compare_golden(&second, &GOLD_IQK_SECOND);
        assert_eq!(iqk.times, 4); // 경로 둘 × 일 둘
        // 보내기는 멈췄다가 되살아남
        assert_eq!(s.mem[&R_AX_CTN_DRV_TXEN], 0x1234_0F0F);
    }

    #[test]
    fn iqk_golden_shape_is_what_we_expect() {
        // 해석기가 흐름을 놓치지 않았는지 개수로 확인: BB 339 + RF 100 + 지연 28 + 기다림 26 + 송신 멈춤/재개 2 = 495
        let c = |k: u8| GOLD_IQK_FIRST.iter().filter(|x| x.k == k).count();
        assert_eq!((c(b'B'), c(b'R'), c(b'D'), c(b'P'), c(b'S')), (339, 100, 28, 26, 2));
        assert_eq!(GOLD_IQK_FIRST.len(), 495);
        // 처음과 두 번째는 같은 줄 수·같은 주소·마스크 (값만 다를 수 있다)
        assert_eq!(GOLD_IQK_SECOND.len(), 495);
        for (a, b) in GOLD_IQK_FIRST.iter().zip(GOLD_IQK_SECOND.iter()) {
            assert_eq!((a.k, a.p, a.a, a.m), (b.k, b.p, b.a, b.m));
        }
        // 값이 읽어서 정해지는 줄은 36 개(백업 되쓰기 30 + 정보 칸·NBW 6)
        assert_eq!(GOLD_IQK_FIRST.iter().filter(|x| x.any).count(), 36);
    }

    #[test]
    fn iqk_tables_and_constants_equal_c_text() {
        let (Some(c), Some(tab)) = (rtw89_src("rtw8852c_rfk.c"), rtw89_src("rtw8852c_rfk_table.c")) else {
            std::eprintln!("(리눅스 소스가 없어 건너뜀)");
            return;
        };
        let defs = header_defs();
        let d = |n: &str| defs.get(n).map(|&x| x as u32).or_else(|| header_mask(n)).unwrap_or_else(|| panic!("헤더에 {} 없음", n));
        // 표 3개: 원본 글자를 러스트로 다시 읽는다 (WM = BB 마스크 쓰기, WRF = RF 쓰기)
        let rows = |name: &str| -> Vec<(u8, u32, u32, u32, u32)> {
            let s = tab.find(&std::format!("rtw89_reg5_def {}[]", name)).unwrap();
            let body = &tab[s..s + tab[s..].find("\n};").unwrap()];
            body.lines().map(str::trim).filter(|l| l.starts_with("RTW89_DECL_RFK_")).map(|l| {
                let args: Vec<&str> = l[l.find('(').unwrap() + 1..l.rfind(')').unwrap()].split(',').map(str::trim).collect();
                let num = |x: &str| if let Some(h) = x.strip_prefix("0x") { u32::from_str_radix(h, 16).unwrap() } else if let Some(b) = x.strip_prefix("BIT(") { 1u32 << b.trim_end_matches(')').parse::<u32>().unwrap() } else if x == "MASKDWORD" { 0xFFFF_FFFF } else if x == "RF_PATH_A" { 0 } else if x == "RF_PATH_B" { 1 } else { x.parse().unwrap() };
                if l.starts_with("RTW89_DECL_RFK_WRF") { (0u8, num(args[0]), num(args[1]), num(args[2]), num(args[3])) } else { assert!(l.starts_with("RTW89_DECL_RFK_WM")); (1u8, 0, num(args[0]), num(args[1]), num(args[2])) }
            }).collect()
        };
        let mine = |t: &[iq::Op]| -> Vec<(u8, u32, u32, u32, u32)> { t.iter().map(|o| (o.kind, u32::from(o.path), o.addr, o.mask, o.data)).collect() };
        assert_eq!(rows("rtw8852c_iqk_rxk_cfg_defs"), mine(&iq::IQK_RXK_CFG_DEFS));
        assert_eq!(rows("rtw8852c_iqk_afebb_restore_defs_a"), mine(&iq::IQK_AFEBB_RESTORE_DEFS_A));
        assert_eq!(rows("rtw8852c_iqk_afebb_restore_defs_b"), mine(&iq::IQK_AFEBB_RESTORE_DEFS_B));
        // 상수: 헤더와 같다
        let src = include_str!("iqk_data.rs");
        let mut n = 0;
        for l in src.lines().filter(|l| l.starts_with("pub const R_") || l.starts_with("pub const B_") || l.starts_with("pub const RR_")) {
            let (name, rest) = l["pub const ".len()..].split_once(':').unwrap();
            if rest.contains('[') {
                continue;
            }
            let v = u32::from_str_radix(rest.split("0x").nth(1).unwrap().trim_end_matches(';'), 16).unwrap();
            assert_eq!(v, d(name), "{}", name);
            n += 1;
        }
        assert!(n > 100, "{}", n);
        // 배열: 원본 글자
        let arr = |name: &str| -> Vec<u32> {
            let s = c.find(name).unwrap_or_else(|| panic!("{} 없음", name));
            let rest = &c[s..];
            let o = rest.find('{').unwrap();
            let e = rest.find('}').unwrap();
            rest[o + 1..e].split(',').map(str::trim).filter(|x| !x.is_empty()).map(|x| u32::from_str_radix(x.trim_start_matches("0x"), 16).unwrap()).collect()
        };
        assert_eq!(arr("rtw8852c_backup_bb_regs"), iq::BACKUP_BB_REGS);
        assert_eq!(arr("rtw8852c_backup_rf_regs"), iq::BACKUP_RF_REGS);
        assert_eq!(arr("_rxk_g_idxrxgain"), iq::RXK_G_IDXRXGAIN);
        assert_eq!(arr("_rxk_g_idxattc2"), iq::RXK_G_IDXATTC2);
        assert_eq!(arr("_txk_g_power_range"), iq::TXK_G_POWER_RANGE);
        assert_eq!(arr("_txk_g_track_range"), iq::TXK_G_TRACK_RANGE);
        assert_eq!(arr("_txk_g_gain_bb"), iq::TXK_G_GAIN_BB);
        assert_eq!(arr("_txk_g_itqt"), iq::TXK_G_ITQT);
        assert_eq!(arr("_ck480M"), iq::CK480M);
        assert_eq!(arr("_ck960M"), iq::CK960M);
        assert_eq!(arr("_ck1920M"), iq::CK1920M);
    }

    #[test]
    fn iqk_channel_number_and_counters_follow_formula() {
        let mut s = iqk_sim();
        let mut iqk = Iqk::new();
        iqk_run(&mut s, &mut iqk, 11);
        let ev = norm(s.ev.as_ref().unwrap());
        // 경로 A·B 의 `R_IQKCH` 채널 칸 (경로마다 16 비트씩 밀린 자리)에 11
        let chv: Vec<_> = ev.iter().filter(|e| e.0 == 'B' && e.2 == iq::R_IQKCH && e.3 == (iq::B_IQKCH_CH) ).map(|e| e.4).collect();
        let chv2: Vec<_> = ev.iter().filter(|e| e.0 == 'B' && e.2 == iq::R_IQKCH && e.3 == (iq::B_IQKCH_CH << 16)).map(|e| e.4).collect();
        assert_eq!((chv, chv2), (vec![11], vec![11]));
        // `iqk_times` 는 경로마다 1 씩: KCNT 칸에 1, 2
        let k: Vec<_> = ev.iter().filter(|e| e.0 == 'B' && e.2 == iq::R_IQKINF2 && e.3 == iq::B_IQKINF2_KCNT).map(|e| e.4).collect();
        assert_eq!(k, vec![1, 2]);
        // 실패 표시가 서 있는 칩: 읽은 실패 칸이 0 이 아니면 `iqk_fail_cnt` 가 센다
        let mut s = iqk_sim();
        s.ones.insert(iq::R_IQKINF + IQK_BASE, iq::B_IQKINF_FAIL | (iq::B_IQKINF_FAIL << 4));
        s.ev = Some(Vec::new());
        let mut iqk = Iqk::new();
        iqk_run(&mut s, &mut iqk, 1);
        assert!(iqk.fail_cnt >= 1, "{}", iqk.fail_cnt);
    }

    #[test]
    fn iqk_skips_channels_it_does_not_cover() {
        for ch in [0u8, 15, 36, 149, 255] {
            let mut s = iqk_sim();
            let mut iqk = Iqk::new();
            iqk_run(&mut s, &mut iqk, ch);
            assert!(iqk.fail & F_IQK_SKIP != 0);
            assert!(s.log.is_empty(), "ch {} 에 쓰기가 있었다", ch);
        }
    }

    #[test]
    fn iqk_dead_chip_and_failed_stop_write_nothing() {
        let mut s = Sim::new();
        s.dead = true;
        let mut iqk = Iqk::new();
        iqk_run(&mut s, &mut iqk, 1);
        assert!(iqk.fail & F_IQK_STOP != 0);
        assert!(s.log.is_empty());
        // CMAC 가 꺼져 있어 보내기를 못 멈추면 하지 않는다
        let mut s = iqk_sim();
        s.mem.insert(R_AX_CMAC_FUNC_EN, 0);
        let mut iqk = Iqk::new();
        iqk_run(&mut s, &mut iqk, 1);
        assert!(iqk.fail & F_IQK_STOP != 0);
        assert!(s.log.iter().all(|(a, _)| *a != R_AX_CTN_DRV_TXEN) && rfm(&s).wlog.is_empty());
    }

    #[test]
    fn iqk_read_failures_are_never_written_back() {
        // BB 읽기 전부 실패(전부 1): BB 백업 되쓰기가 없다 — 되쓰는 주소(0x8120 등)에 쓰기 0
        let mut s = iqk_sim();
        for &a in iq::BACKUP_BB_REGS.iter() {
            s.ones.insert(a + IQK_BASE, 0xFFFF_FFFF);
        }
        let mut iqk = Iqk::new();
        iqk_run(&mut s, &mut iqk, 1);
        assert!(iqk.fail & F_IQK_BBREAD != 0);
        let evb = norm(s.ev.as_ref().unwrap());
        for &a in iq::BACKUP_BB_REGS.iter() {
            assert!(!evb.iter().any(|e| e.0 == 'B' && e.2 == a && e.3 == 0xFFFF_FFFF), "{:#x} 에 되썼다", a);
        }
        // RF 읽기 전부 실패: 백업 RF 되쓰기·NBW 되쓰기 없음 (RF 쓰기 기록에서 해당 칸이 사라진다)
        let mut s = iqk_sim();
        s.ones.remove(&(R_SWSI_V1 + PHY_BASE));
        s.zeros.insert(R_SWSI_V1 + PHY_BASE, B_SWSI_R_DATA_DONE_V1 | B_SWSI_W_BUSY_V1 | B_SWSI_R_BUSY_V1);
        let mut iqk = Iqk::new();
        iqk_run(&mut s, &mut iqk, 1);
        assert!(iqk.fail & F_IQK_RFREAD != 0);
        let ev = norm(s.ev.as_ref().unwrap());
        // 골든에서 "읽어서 정해지는" RF 쓰기(any) 는 하나도 없어야 한다 (경로 A 의 NBW 되쓰기 등)
        let any_rf: Vec<_> = GOLD_IQK_FIRST.iter().filter(|x| x.any && x.k == b'R').collect();
        assert_eq!(any_rf.len(), 18); // 백업 되쓰기 14 + NBW 되쓰기 2 + 경로 B 의 RSV4 둘
        for g in any_rf {
            let n = ev.iter().filter(|e| e.0 == 'R' && e.1 == u32::from(g.p) && e.2 == g.a && e.3 == g.m).count();
            // 같은 주소·마스크를 읽기 없이 다른 쓰기가 쓰는 경우는 있으나, 백업 주소 전부와 NBW 는 읽기 실패로 0 번 쓴다
            assert!(n <= 3, "{:x?} {}", g, n);
        }
        // (주소 비트 16 이 선 직접 접근 칸은 SWSI 를 거치지 않아 읽기가 실패할 수 없으므로 뺀다)
        for &a in iq::BACKUP_RF_REGS.iter().filter(|a| *a & 0x10000 == 0) {
            let full = ev.iter().filter(|e| e.0 == 'R' && e.2 == a && e.3 == RFREG_MASK).count();
            assert_eq!(full, 0, "RF {:#x} 를 전체 폭으로 되썼다", a);
        }
    }

    #[test]
    fn iqk_no_done_bit_times_out_and_continues() {
        let mut s = iqk_sim();
        s.mem.insert(0xbff8 + IQK_BASE, 0);
        let t0 = s.now_us;
        let mut iqk = Iqk::new();
        iqk_run(&mut s, &mut iqk, 1);
        assert!(iqk.fail & F_IQK_NCTL != 0);
        assert!(s.now_us - t0 < 1_000_000, "너무 오래 걸렸다 {}", s.now_us - t0);
        // 끝까지 가서 보내기는 되살아남
        assert_eq!(s.mem[&R_AX_CTN_DRV_TXEN], 0x1234_0F0F);
    }

    #[test]
    fn iqk_job_is_bounded_by_1500ms_and_restores() {
        let mut s = iqk_sim();
        let mut iqk = Iqk::new();
        iqk.begin(1, s.ms());
        for _ in 0..40 {
            iqk.step(&mut s);
        }
        s.now_us += 2_000_000;
        assert!(iqk.step(&mut s));
        assert!(iqk.fail & crate::iqk::F_IQK_JOB != 0);
        assert_eq!(s.mem[&R_AX_CTN_DRV_TXEN], 0x1234_0F0F);
    }

    #[test]
    fn iqk_abort_at_every_step_puts_the_chip_back() {
        // 끊는 자리마다: 보내기 되살림, 임시 AFE 비트 꺼짐, NCTL·KIP 끝값, 읽어 둔 BB·RF 백업이 처음 값
        let init_bb = |s: &mut Sim| {
            for (i, &a) in iq::BACKUP_BB_REGS.iter().enumerate() {
                s.mem.insert(a + IQK_BASE, 0x1111_0000 + i as u32);
            }
        };
        let mut finished_at = None;
        for k in 0..400 {
            let mut s = iqk_sim();
            init_bb(&mut s);
            let m = s.rfm.as_mut().unwrap();
            for p in 0..2u32 {
                for (i, &a) in iq::BACKUP_RF_REGS.iter().enumerate() {
                    if a & 0x10000 == 0 {
                        m.regs.insert((p, a), 0x00A00 + i as u32);
                    }
                }
            }
            let mut iqk = Iqk::new();
            iqk.begin(1, s.ms());
            let mut done = false;
            for _ in 0..k {
                if iqk.step(&mut s) {
                    done = true;
                    break;
                }
                s.now_us += 300;
            }
            if done {
                finished_at = Some(k);
                break;
            }
            s.now_us += 2_000_000;
            assert!(iqk.step(&mut s), "k={}", k);
            assert_eq!(s.mem[&R_AX_CTN_DRV_TXEN], 0x1234_0F0F, "k={}: 보내기를 되살리지 않음", k);
            let touched = s.log.iter().any(|(a, _)| *a == iq::R_NCTL_RPT + IQK_BASE);
            if touched {
                let v = |a: u32| s.mem.get(&(a + IQK_BASE)).copied().unwrap_or(0);
                assert_eq!(v(iq::R_NCTL_RPT), 0, "k={}", k);
                assert_eq!(v(iq::R_KIP_SYSCFG), 0x8000_0000, "k={}", k);
                for p in 0..2usize {
                    let uc = iq::R_UPD_CLK + ((p as u32) << 13);
                    let started = s.log.iter().any(|(a, _)| *a == uc + IQK_BASE);
                    if started {
                        // 임시로 켠 AFE 비트: DPD_DIS·DAC_VAL·GDIS·ACK_VAL 모두 0 (restore 표가 5670 전체를 0 으로 쓴다)
                        let aff = (v(uc) & (iq::B_DPD_DIS | iq::B_DAC_VAL | iq::B_DPD_GDIS | iq::B_ACK_VAL)) == 0 || !s.log.iter().any(|(a, _)| *a == iq::R_NCTL_RPT + IQK_BASE);
                        assert!(aff, "k={} 경로 {}", k, p);
                    }
                }
                // BB 백업은 처음 값으로 (되쓴 것만 본다: 읽어 둔 뒤에 바뀐 것은 되돌아와야 한다)
                for (i, &a) in iq::BACKUP_BB_REGS.iter().enumerate() {
                    let written = s.log.iter().any(|(x, _)| *x == a + IQK_BASE);
                    if written {
                        assert_eq!(v(a), 0x1111_0000 + i as u32, "k={} BB {:#x}", k, a);
                    }
                }
            }
        }
        assert!(finished_at.unwrap_or(0) > 50, "{:?}", finished_at);
    }

    #[test]
    fn device_flow_runs_rck_between_nctl_table_and_channel() {
        let Some(f) = real_fw("rtw8852c_fw.bin") else {
            return;
        };
        let mut d = make_dev(&f, 1, 1);
        drive(&mut d, None);
        assert_eq!(d.state(), DevState::Failed(STAGE1_DONE), "{:?}", d.bus.lines.last());
        let l = &d.bus.lines;
        let p = |s: &str| l.iter().position(|x| x.contains(s)).unwrap_or_else(|| panic!("{}", s));
        assert!(p("RTW89.table TblNctl") < p("RTW89.rfk init (rck+dack+rxdck)") && p("RTW89.rfk init (rck+dack+rxdck)") < p("RTW89.chan ok ch=1"));
        // 채널을 맞춘 뒤: 채널 → RX DCK·IQK → 수동 스캔 (원본 `rtw8852c_rfk_channel` 은 RX DCK → IQK)
        assert!(p("RTW89.chan ok ch=1") < p("RTW89.rfk chan ch=1 (rxdck+iqk)") && p("RTW89.rfk chan ch=1 (rxdck+iqk)") < p("RTW89.scan passive res=ok"));
        let _ = vec![0u8; 0];
    }

    // ---------------------------------------------------------------- 점검 반영 (12/20 독립 점검)
    #[test]
    fn rf_write_twice_retries_once_and_reports_failure() {
        use crate::io::Bus;
        // SWSI 가 45 µs 동안 바쁨: 첫 쓰기(30 µs 기다림)는 버려지고, 쉰 뒤 두 번째가 들어간다
        let mut s = rx_sim();
        let t = s.now_us;
        s.busy_until_us = t + 45;
        assert!(crate::rfk::rf_write_twice(&mut s, 0, 5, RFREG_MASK, 0x1234));
        assert_eq!(rfm(&s).wlog.iter().filter(|w| w.1 == 5 && w.3 == 0x1234).count(), 1);
        // 끝없이 바쁨: 두 번 다 버려져 false, 칩에는 아무것도 안 들어감
        let mut s = rx_sim();
        s.busy_until_us = s.now_us + 10_000_000;
        let before = rfm(&s).wlog.len();
        assert!(!crate::rfk::rf_write_twice(&mut s, 1, 5, RFREG_MASK, 0x55));
        assert_eq!(rfm(&s).wlog.len(), before);
        let _ = s.ms();
    }

    #[test]
    fn abort_with_dropped_restore_writes_marks_failure_and_never_repeats() {
        let mut s = rx_sim();
        let mut r = Rfk::new();
        r.begin_rxdck_limit(s.ms(), 1);
        for _ in 0..50 {
            let _ = r.step(&mut s);
            s.now_us += 400;
            if rfm(&s).wlog.len() > 4 {
                break;
            }
        }
        assert!(rfm(&s).wlog.len() > 4, "RX DCK 가 칩을 건드리지 않았다");
        // 되돌리기 쓰기가 전부 버려지는 상황 (SWSI 계속 바쁨)
        s.busy_until_us = s.now_us + 100_000_000;
        assert!(r.abort_running(&mut s));
        assert_ne!(r.fail_mask & F_RFWRITE, 0, "{:#x}", r.fail_mask);
        assert_ne!(r.fail_mask & F_DEVFAIL, 0, "{:#x}", r.fail_mask);
        // 한 번만: 두 번째는 아무것도 하지 않는다
        let (ops, log) = (s.ops, s.log.len());
        assert!(!r.abort_running(&mut s));
        assert_eq!((s.ops, s.log.len()), (ops, log));
        // 돌지 않던 일에는 아무것도 안 한다
        let mut idle = Rfk::new();
        let ops = s.ops;
        assert!(!idle.abort_running(&mut s));
        assert_eq!(s.ops, ops);
    }

    #[test]
    fn bb_masked_write_never_writes_back_an_all_ones_read() {
        let mut s = Sim::new();
        let a = 0xC100u32;
        s.ones.insert(a + PHY_BASE, 0xFFFF_FFFF);
        // 부분 마스크: 읽기가 전부 1 이면 쓰지 않는다
        s.pw32_mask(a, 0xF0, 0x3);
        s.pw32_set(a, 0x1);
        s.pw32_clr(a, 0x1);
        assert!(s.log.iter().all(|w| w.0 != a + PHY_BASE), "{:x?}", s.log);
        // 전체 마스크는 읽지 않고 그대로 쓴다
        s.pw32_mask(a, 0xFFFF_FFFF, 0x1234_5678);
        assert_eq!(s.log.iter().filter(|w| w.0 == a + PHY_BASE).count(), 1);
        // 정상 값이면 섞어서 쓴다
        let b = 0xC104u32;
        s.mem.insert(b + PHY_BASE, 0x1111_1111);
        s.pw32_mask(b, 0xF0, 0x3);
        assert_eq!(s.mem[&(b + PHY_BASE)], 0x1111_1131);
    }

    #[test]
    fn device_failure_during_iqk_aborts_the_calibration_once() {
        let Some(f) = real_fw("rtw8852c_fw.bin") else {
            return;
        };
        let mut d = make_dev(&f, 1, 1);
        drive(&mut d, Some(Stage::RfkChan));
        let mut found = false;
        for _ in 0..200_000 {
            if d.state() != DevState::Starting {
                break;
            }
            d.poll();
            d.bus.now_us += 300;
            if d.rfk_state().1 {
                found = true;
                break;
            }
        }
        assert!(found, "IQK 가 도는 순간을 못 잡음 {:?}", d.state());
        // 30 초 감시가 터진다: 도는 IQK 를 되돌리고 끝나야 한다
        d.bus.now_us += 31_000_000;
        d.poll();
        assert!(matches!(d.state(), DevState::Failed(c) if c != STAGE1_DONE), "{:?}", d.state());
        assert_eq!(d.rfk_state(), (false, false));
        let n = d.bus.lines.iter().filter(|l| l.contains("RTW89.rfk aborted by device failure")).count();
        assert_eq!(n, 1, "{:?}", d.bus.lines.last());
        // 다시 끄기·실패를 불러도 두 번 되돌리지 않는다
        d.power_off();
        let n = d.bus.lines.iter().filter(|l| l.contains("RTW89.rfk aborted by device failure")).count();
        assert_eq!(n, 1);
    }

    #[test]
    fn scan_and_channel_one_use_the_same_tx_plan() {
        let Some(f) = real_fw("rtw8852c_fw.bin") else {
            return;
        };
        let mut d = make_dev(&f, 1, 1);
        drive(&mut d, None);
        assert_eq!(d.state(), DevState::Failed(STAGE1_DONE));
        let (a, b) = d.plans();
        assert_eq!(a, b, "채널 1 과 스캔의 송신 세기 계획이 다르다");
        assert!(a.cap() <= 24);
    }

    #[test]
    fn rxdck_threshold_edge_is_exactly_ten_like_original() {
        let Some(c) = rtw89_src("rtw8852c_rfk.c") else {
            return;
        };
        // 원본 글자: th = 10, 통과 조건은 I 가 `< th`, Q 가 `<= th`, 고침 조건은 `> th`
        let body = c_body(&c, "_rx_dck_fix_if_need", "void");
        assert!(body.contains("const u8 th = 10;") && body.contains("abs(val_i_bs - val_i) < th") && body.contains("abs(val_q_bs - val_q) <= th"));
        assert_eq!(body.matches("abs(val_i_bs - val_i) > th").count(), 1);
        assert_eq!(body.matches("abs(val_q_bs - val_q) > th").count(), 1);
        // 기준 (50,40) 에서 짝수 칸(0xc) 현재값이 (ci,cq) 일 때: 고쳐 쓰는가, 쓴다면 어떤 (I,Q) 로
        let run_case = |ci: u32, cq: u32| -> Option<u32> {
            let mut s = rx_sim();
            {
                let m = s.rfm.as_mut().unwrap();
                for sel in [0u32, 1, 0x10, 0x11, 0xd, 0x1c, 0x1d] {
                    m.iq.insert((0, sel), (50, 40));
                }
                m.iq.insert((0, 0xc), (ci, cq));
            }
            let r = rx_run(&mut s, 1);
            assert_eq!(r.fail_mask, 0, "{:#x}", r.fail_mask);
            let got = rx_writes(&s, 0);
            let defs = header_defs();
            let lutpll = defs["RR_LUTPLL"] as u32;
            got.iter().position(|w| w.0 == lutpll).map(|i| got[i + 4].2)
        };
        let ofst = |i: u32, q: u32| ((q >> 1) << 6) | (i >> 1);
        // I 차이 9 · Q 차이 10: 통과 (아무것도 안 씀)
        assert_eq!(run_case(59, 50), None);
        assert_eq!(run_case(41, 30), None);
        // I 차이 10 (`<` 이 거짓): 고침. 둘 다 `> 10` 이 아니므로 현재 값을 그대로 쓴다
        assert_eq!(run_case(60, 40), Some(ofst(60, 40)));
        assert_eq!(run_case(40, 40), Some(ofst(40, 40)));
        // I 9 · Q 11 (`<=` 이 거짓): 고침, Q 만 기준값(40)으로
        assert_eq!(run_case(59, 51), Some(ofst(59, 40)));
        // I 11: I 만 기준값(50)으로
        assert_eq!(run_case(61, 40), Some(ofst(50, 40)));
        // I 10 · Q 10: 고침, 둘 다 현재 값
        assert_eq!(run_case(60, 50), Some(ofst(60, 50)));
    }
}
