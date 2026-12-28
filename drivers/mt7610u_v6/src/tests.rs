// made in Kim.T.W. 수정일 : 2026-12-19
//! 가짜 MT7610U 동글로 켜기 1단계를 시험한다: 레지스터 읽기·쓰기 기록, 펌웨어 조각, 리눅스 차례와 대조, 걸음마다 일의 양.

use std::collections::HashMap;
use std::string::{String, ToString};
use std::vec::Vec;
use std::{format, vec};

use crate::bus::{EP_IN_CMD_RESP, EP_OUT_CMD, UsbBus};
use crate::chip::{Bringup, Fail, Status};
use crate::fw::{self, FwErr, FwImage};
use crate::mcu;
use crate::regs::*;

/// 가짜 동글
struct Mock {
    regs: HashMap<u32, u32>,
    /// 기록 (요청·벌크 하나에 한 줄)
    ops: Vec<String>,
    /// 벌크 OUT 자료 그대로
    bulks: Vec<(u8, Vec<u8>)>,
    /// FCE 16 비트 쓰기 (index, value)
    fce: Vec<(u16, u16)>,
    ivb: Option<Vec<u8>>,
    logs: Vec<String>,
    now: u32,
    /// MAC_CSR0 이 0 을 돌려줄 남은 횟수
    mac_sleepy: u32,
    /// IVB 를 받으면 MCU 가 선다
    mcu_starts: bool,
    /// 처음부터 펌웨어가 돌고 있음
    fw_running: bool,
    rev: u32,
    /// 이 수만큼 제어 요청을 받은 뒤로는 모두 실패 (빠짐 흉내)
    die_after: Option<usize>,
    ctl_n: usize,
    /// eFuse 0x00..0x3F (EFUSE_CTRL 의 AIN 으로 16 바이트씩)
    efuse: [u8; 64],
    resp: Vec<Vec<u8>>,
    delay_total: u64,
    /// 순번 있는 MCU 명령에 펌웨어처럼 답한다 (2단계 시험)
    auto_resp: bool,
    /// MCU 로 쓴 MAC·BBP (주소에서 WLAN_MEMMAP_OFFSET 뺀 것)
    mcu_w: Vec<(u32, u32)>,
    /// MCU 로 쓴 RF (뱅크, 번호, 값)
    rf_w: Vec<(u8, u8, u8)>,
    rf: HashMap<(u8, u8), u8>,
    /// BBP CORE_R0 가 죽은 값을 돌려줌
    bbp_dead: bool,
    /// 펌웨어 리셋 요청(DEV_MODE 1)에 답하지 않음 — 시간이 다 됨 (1219h 시험 PC 1번 흉내)
    reset_hangs: bool,
    /// 이 주소 읽기는 늘 막힘(stall) — 실패 기록 시험
    stall_read: Option<u32>,
    /// 제어·벌크 요청 전부의 기록 (원본·리눅스 golden 표와 맞춰 보기)
    trace: Vec<Tr>,
    /// 실제 호스트처럼 시간 초과가 시간을 먹고, 걸음 예산(60 ms)을 넘으면 그 걸음의 나머지 요청이 -1
    cost_on: bool,
    spent: u32,
    /// 펌웨어 리셋 요청이 끝난 시각 (없으면 아직)
    reset_at: Option<u32>,
    /// 리셋 뒤 `ms` 동안 모든 제어 요청이 `err` 로 실패 (MCU 가 깨어나는 중 / 장치가 다시 열거되는 중 흉내)
    after_reset: Option<(i32, u32)>,
    /// IVB 를 받은 뒤 모든 제어 요청이 이 오류 (MCU 가 서는 중에 답이 끊김)
    after_ivb: Option<i32>,
    /// 읽기가 4 바이트보다 짧게 끝남
    short_reads: bool,
    /// 한 걸음에서 쓴 시간 최대 (ms)
    max_spent: u32,
}

/// 요청 한 줄 기록
#[derive(Debug, Clone, PartialEq, Eq)]
enum Tr {
    Ctl { rt: u8, req: u8, val: u16, idx: u16, len: usize, data: u32, t: u32 },
    Bulk { ep: u8, len: usize, t: u32 },
}

impl Mock {
    fn new() -> Self {
        let mut efuse = [0xFFu8; 64];
        efuse[4..10].copy_from_slice(&[0x00, 0x0E, 0x8E, 0x12, 0x34, 0x56]);
        Self {
            regs: HashMap::new(),
            ops: Vec::new(),
            bulks: Vec::new(),
            fce: Vec::new(),
            ivb: None,
            logs: Vec::new(),
            now: 1000,
            mac_sleepy: 3,
            mcu_starts: true,
            fw_running: false,
            rev: 0x7610_0002,
            die_after: None,
            ctl_n: 0,
            efuse,
            resp: Vec::new(),
            delay_total: 0,
            auto_resp: false,
            mcu_w: Vec::new(),
            rf_w: Vec::new(),
            rf: HashMap::new(),
            bbp_dead: false,
            reset_hangs: false,
            stall_read: None,
            trace: Vec::new(),
            cost_on: false,
            spent: 0,
            reset_at: None,
            after_reset: None,
            after_ivb: None,
            short_reads: false,
            max_spent: 0,
        }
    }

    fn read(&mut self, a: u32) -> u32 {
        match a {
            ASIC_VERSION => self.rev,
            MAC_CSR0 => {
                if self.mac_sleepy > 0 {
                    self.mac_sleepy -= 1;
                    0
                } else {
                    0x7610_0500
                }
            }
            CMB_CTRL => {
                if self.regs.get(&WLAN_FUN_CTRL).copied().unwrap_or(0) & WLAN_EN != 0 {
                    CMB_CTRL_XTAL_RDY | CMB_CTRL_PLL_LD
                } else {
                    0
                }
            }
            COM_REG0 => u32::from(self.fw_running),
            EFUSE_CTRL => {
                // 읽기를 걸면 다음 읽기에서 끝나 있다
                let v = self.regs.get(&EFUSE_CTRL).copied().unwrap_or(EFUSE_CTRL_SEL);
                self.regs.insert(EFUSE_CTRL, v & !EFUSE_CTRL_KICK);
                v
            }
            a if (EFUSE_DATA_BASE..EFUSE_DATA_BASE + 16).contains(&a) => {
                let blk = (((self.regs.get(&EFUSE_CTRL).copied().unwrap_or(0) & EFUSE_CTRL_AIN) >> 16) & !0xF) as usize;
                let i = blk + (a - EFUSE_DATA_BASE) as usize;
                u32::from_le_bytes(self.efuse[i..i + 4].try_into().unwrap())
            }
            0x2000 => {
                if self.bbp_dead {
                    0
                } else {
                    0x0101_0000
                }
            }
            WPDMA_GLO_CFG => 0,
            a => self.regs.get(&a).copied().unwrap_or(0),
        }
    }

    /// 칩을 처음부터 다시 켤 때 (리눅스 순서 비교용) 기록에서 레지스터 일만
    fn reg_ops(&self) -> Vec<String> {
        self.ops.iter().filter(|o| o.starts_with("wr ") || o.starts_with("bulk") || o.starts_with("mode")).cloned().collect()
    }
}

impl UsbBus for Mock {
    fn ctl(&mut self, req_type: u8, req: u8, value: u16, index: u16, buf: &mut [u8], timeout_ms: u32) -> Result<usize, i32> {
        self.ctl_n += 1;
        let mut d = [0u8; 4];
        let k = buf.len().min(4);
        d[..k].copy_from_slice(&buf[..k]);
        self.trace.push(Tr::Ctl { rt: req_type, req, val: value, idx: index, len: buf.len(), data: u32::from_le_bytes(d), t: self.now });
        if self.cost_on && self.spent > 60 {
            return Err(-1); // 호스트 예산: 앞의 느린 요청이 이 부름의 60 ms 를 다 썼다
        }
        let hang = if self.after_ivb.is_some() && self.ivb.is_some() {
            self.after_ivb
        } else {
            self.after_reset.and_then(|(e, until)| self.reset_at.filter(|&t| self.now < t + until).map(|_| e))
        };
        if let Some(e) = hang {
            if self.cost_on {
                self.now += timeout_ms.min(100);
                self.spent += timeout_ms.min(100);
            }
            return Err(e);
        }
        if self.die_after.is_some_and(|n| self.ctl_n > n) {
            return Err(-0x1FF);
        }
        let addr = (u32::from(value) << 16) | u32::from(index);
        match (req_type, req) {
            (RT_IN, VEND_MULTI_READ) if self.stall_read == Some(addr) => Err(-0x106),
            (RT_IN, VEND_MULTI_READ) if self.short_reads => Ok(2),
            (RT_IN, VEND_MULTI_READ) => {
                let v = self.read(addr);
                buf[..4].copy_from_slice(&v.to_le_bytes());
                self.ops.push(format!("rd {addr:04X}"));
                Ok(4)
            }
            (RT_OUT, VEND_MULTI_WRITE) => {
                for (k, c) in buf.chunks(4).enumerate() {
                    let v = u32::from_le_bytes(c.try_into().unwrap());
                    let a = addr + 4 * k as u32;
                    self.regs.insert(a, v);
                    self.ops.push(format!("wr {a:04X}={v:08X}"));
                }
                Ok(buf.len())
            }
            (RT_OUT, VEND_WRITE_FCE) => {
                self.fce.push((index, value));
                self.ops.push(format!("fce {index:04X}={value:04X}"));
                Ok(0)
            }
            (RT_OUT, VEND_DEV_MODE) if value == DEV_MODE_FW_RESET && self.reset_hangs => {
                self.ops.push(format!("mode {value:02X} len={} (timeout)", buf.len()));
                self.now += 100;
                Err(-0x1FF)
            }
            (RT_OUT, VEND_DEV_MODE) => {
                if value == DEV_MODE_FW_RESET {
                    self.reset_at = Some(self.now);
                }
                self.ops.push(format!("mode {value:02X} len={}", buf.len()));
                if value == DEV_MODE_LOAD_IVB {
                    self.ivb = Some(buf.to_vec());
                    self.fw_running = self.mcu_starts;
                }
                Ok(buf.len())
            }
            _ => Err(-0x106),
        }
    }

    fn bulk_out(&mut self, ep: u8, data: &[u8], _timeout_ms: u32) -> Result<(), i32> {
        self.trace.push(Tr::Bulk { ep, len: data.len(), t: self.now });
        self.ops.push(format!("bulk ep{ep} len={}", data.len()));
        self.bulks.push((ep, data.to_vec()));
        if self.auto_resp && ep == EP_OUT_CMD && data.len() >= 4 {
            let w = u32::from_le_bytes(data[..4].try_into().unwrap());
            let (seq, cmd, len) = ((w >> 16) & 0xF, (w >> 20) & 0x7F, (w & 0xFFFF) as usize);
            let body = &data[4..4 + len];
            let mut r = (seq << 16).to_le_bytes().to_vec();
            for p in body.chunks(8) {
                let a = u32::from_le_bytes(p[..4].try_into().unwrap());
                let v = u32::from_le_bytes(p[4..8].try_into().unwrap());
                let rf = (a & RF_SELECT != 0).then_some((((a >> 16) & 0xFF) as u8, (a & 0xFF) as u8));
                match (cmd, rf) {
                    (CMD_RANDOM_WRITE, Some(k)) => {
                        self.rf.insert(k, v as u8);
                        self.rf_w.push((k.0, k.1, v as u8));
                    }
                    (CMD_RANDOM_WRITE, None) => {
                        self.regs.insert(a - WLAN_MEMMAP_OFFSET, v);
                        self.mcu_w.push((a - WLAN_MEMMAP_OFFSET, v));
                    }
                    (CMD_RANDOM_READ, Some(k)) => {
                        r.extend(a.to_le_bytes());
                        r.extend(u32::from(self.rf.get(&k).copied().unwrap_or(0x15)).to_le_bytes());
                    }
                    _ => {}
                }
            }
            if seq != 0 {
                self.resp.insert(0, r);
            }
        }
        Ok(())
    }

    fn bulk_in(&mut self, ep: u8, buf: &mut [u8]) -> Result<usize, i32> {
        if ep == crate::bus::EP_IN_RX {
            return Ok(0);
        }
        assert_eq!(ep, EP_IN_CMD_RESP);
        match self.resp.pop() {
            Some(r) => {
                buf[..r.len()].copy_from_slice(&r);
                Ok(r.len())
            }
            None => Ok(0),
        }
    }

    fn ms(&mut self) -> u32 {
        self.now
    }

    fn delay_us(&mut self, us: u32) {
        self.delay_total += u64::from(us);
    }

    fn log(&mut self, line: &str) {
        assert!(line.is_ascii(), "{line}");
        self.logs.push(line.to_string());
    }
}

/// 가짜 펌웨어: IVB 64 + ILM `ilm` + DLM `dlm` (바이트 값 = 자리 무늬)
fn fake_fw(ilm: usize, dlm: usize) -> Vec<u8> {
    let ilm_len = 64 + ilm;
    let mut f = vec![0u8; 32];
    f[0..4].copy_from_slice(&(ilm_len as u32).to_le_bytes());
    f[4..8].copy_from_slice(&(dlm as u32).to_le_bytes());
    f[8..10].copy_from_slice(&0x7640u16.to_le_bytes());
    f[10..12].copy_from_slice(&0x0100u16.to_le_bytes());
    f.extend((0..ilm_len + dlm).map(|i| (i * 7 + 3) as u8));
    f
}

/// 끝날 때까지 걸음 (걸음마다 1 ms). 걸음 수와 걸음 하나의 제어 요청 최대 수
fn run(m: &mut Mock, b: &mut Bringup, fw: &[u8], limit: u32) -> (Status, u32, usize) {
    let mut most = 0;
    for n in 0..limit {
        let before = m.ctl_n;
        m.spent = 0;
        let s = b.step(m, fw);
        m.max_spent = m.max_spent.max(m.spent);
        most = most.max(m.ctl_n - before);
        if s != Status::Busy {
            return (s, n, most);
        }
        m.now += 1;
    }
    (Status::Busy, limit, most)
}

#[test]
fn bringup_stage1_full() {
    let fwf = fake_fw(30_000, 5_000);
    let mut m = Mock::new();
    let mut b = Bringup::new();
    let (s, steps, most) = run(&mut m, &mut b, &fwf, 10_000);
    assert_eq!(s, Status::Ready, "{:?}", m.logs);
    // 걸음 하나는 작다: 펌웨어 조각 걸음 = FCE 4 + 읽기·쓰기 2 (+ 다시 해 보기 없음)
    assert!(most <= 10, "most ctl per step {most}");
    assert!(steps < 400, "steps {steps}");
    assert!(m.delay_total < 1000);
    // 조각: ILM 30000 = 14576 + 14576 + 848, DLM 5000 하나 → 벌크 4 + MCU 명령 1
    let lens: Vec<usize> = m.bulks.iter().map(|b| b.1.len()).collect();
    assert_eq!(lens, vec![4 + 14576 + 4, 4 + 14576 + 4, 4 + 848 + 4, 4 + 5000 + 4, 4 + 8 + 4]);
    assert!(m.bulks.iter().all(|b| b.0 == EP_OUT_CMD));
    // FCE 주소: 0x40, 0x40+14576, 0x40+29152, 0x80000 (16 비트 둘씩), 길이 << 16
    let addr: Vec<u32> = m.fce.chunks(4).map(|c| u32::from(c[0].1) | (u32::from(c[1].1) << 16)).collect();
    assert_eq!(addr, vec![0x40, 0x40 + 14576, 0x40 + 29152, 0x80000]);
    let lenw: Vec<u32> = m.fce.chunks(4).map(|c| u32::from(c[2].1) | (u32::from(c[3].1) << 16)).collect();
    assert_eq!(lenw, vec![14576 << 16, 14576 << 16, 848 << 16, 5000 << 16]);
    assert!(m.fce.chunks(4).all(|c| c[0].0 == 0x230 && c[1].0 == 0x232 && c[2].0 == 0x234 && c[3].0 == 0x236));
    // TXINFO 와 자료
    let img = FwImage::parse(&fwf).unwrap();
    let first = &m.bulks[0].1;
    assert_eq!(u32::from_le_bytes(first[..4].try_into().unwrap()), (2 << 27) | 14576 | (1 << 30));
    assert_eq!(&first[4..4 + 14576], &img.ilm[..14576]);
    let last = &m.bulks[3].1;
    assert_eq!(&last[4..4 + 5000], img.dlm);
    assert_eq!(&last[4 + 5000..], &[0, 0, 0, 0]);
    assert_eq!(m.ivb.as_deref(), Some(img.ivb));
    // MCU Q_SELECT: 응답 없는 명령(순번 0), 명령 1, 자료 = 1, 1
    let q = &m.bulks[4].1;
    assert_eq!(u32::from_le_bytes(q[..4].try_into().unwrap()), 8 | (2 << 27) | (1 << 20) | (1 << 30));
    assert_eq!(&q[4..12], &[1, 0, 0, 0, 1, 0, 0, 0]);
    // 기록 줄 (MAC 뒤 셋은 가림)
    let l = m.logs.join("\n");
    assert!(l.contains("MT76U.found rev=76100002 macrev=76100500 efuse=1"), "{l}");
    assert!(l.contains("MT76U.fw res=ok ver=0100 build=7640 chunks=4 ms="), "{l}");
    assert!(l.contains("MT76U.mac 00:0e:8e:xx:xx:xx"), "{l}");
    assert!(!l.contains("12:34:56") && !l.contains("34:56"), "{l}");
    assert_eq!(b.info.mac, [0x00, 0x0E, 0x8E, 0x12, 0x34, 0x56]);
    assert!(b.info.total_ms >= 200, "CSR reset holds 200 ms");
}

/// 쓰기 차례가 리눅스 mt76x0u (probe → mcu_init → init_usb_dma → init_hardware 앞부분) 와 같은지
#[test]
fn write_order_matches_linux() {
    let fwf = fake_fw(100, 100);
    let mut m = Mock::new();
    let mut b = Bringup::new();
    assert_eq!(run(&mut m, &mut b, &fwf, 10_000).0, Status::Ready);
    let got = m.reg_ops();
    let w = |a: u32, v: u32| format!("wr {a:04X}={v:08X}");
    let exp = vec![
        // 칩 끄기 (처음 WLAN_FUN_CTRL = 0): 그대로 쓰고, WLAN_EN 내려 다시
        w(WLAN_FUN_CTRL, 0),
        w(WLAN_FUN_CTRL, 0),
        // 켜기+리셋: GPIO 출력 켬 (WLAN_EN 이 꺼져 있어 WLAN·RF 리셋은 없음) → WLAN_EN|CLK_EN
        w(WLAN_FUN_CTRL, 0xFF00_0000),
        w(WLAN_FUN_CTRL, 0xFF00_0003),
        // mcu_init
        w(USB_DMA_CFG, 0x00C0_0000),
        w(MAC_SYS_CTRL, 0x2C),
        w(USB_DMA_CFG, 0x00C0_0020),
        "mode 01 len=0".into(),
        w(FCE_PSE_CTRL, 1),
        w(TX_CPU_FROM_FCE_BASE_PTR, 0x0040_0230),
        w(TX_CPU_FROM_FCE_MAX_COUNT, 1),
        w(FCE_PDMA_GLOBAL_CONF, 0x44),
        w(FCE_SKIP_FS, 3),
        w(USB_DMA_CFG, 0x00C1_0020),
        w(USB_DMA_CFG, 0x00C0_0020),
        "bulk ep0 len=108".into(),
        w(TX_CPU_FROM_FCE_CPU_DESC_IDX, 1),
        "bulk ep0 len=108".into(),
        w(TX_CPU_FROM_FCE_CPU_DESC_IDX, 2),
        "mode 12 len=64".into(),
        w(FCE_PSE_CTRL, 1),
        // init_usb_dma
        w(USB_DMA_CFG, 0x00C0_0020),
        w(USB_DMA_CFG, 0x00C4_0020),
        w(USB_DMA_CFG, 0x00C0_0020),
        // init_hardware: CSR·BBP 리셋 → 풀기 → Q_SELECT
        w(MAC_SYS_CTRL, 3),
        w(MAC_SYS_CTRL, 0),
        "bulk ep0 len=16".into(),
        // eFuse 주소 0 읽기 (처음 값 SEL 비트)
        w(EFUSE_CTRL, EFUSE_CTRL_SEL | EFUSE_CTRL_KICK),
    ];
    assert_eq!(got, exp);
}

#[test]
fn firmware_file_checks() {
    assert_eq!(FwImage::parse(&[0u8; 10]), Err(FwErr::Short));
    let mut f = fake_fw(10, 10);
    f[0..4].copy_from_slice(&64u32.to_le_bytes());
    assert_eq!(FwImage::parse(&f), Err(FwErr::NoIlm));
    let mut f = fake_fw(10, 10);
    f.push(0);
    assert_eq!(FwImage::parse(&f), Err(FwErr::Size));
    // 잘못된 파일이면 올리기 전에 멈춘다
    let mut m = Mock::new();
    let mut b = Bringup::new();
    assert_eq!(run(&mut m, &mut b, &[1, 2, 3], 10_000).0, Status::Failed(Fail::FwFile(FwErr::Short)));
    assert!(m.bulks.is_empty());
}

/// 저장소 밖(무선랜에 관한 모든것\펌웨어)의 진짜 mt7610u.bin 이 있으면 머리·조각 수를 본다 (없으면 건너뜀 — 파일은 저장소에 넣지 않는다)
#[test]
fn real_firmware_if_present() {
    let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../무선랜에 관한 모든것/펌웨어/MT7610U/mt7610u.bin");
    let Ok(f) = std::fs::read(p) else { return };
    let img = FwImage::parse(&f).expect("mt7610u.bin");
    assert_eq!((img.ilm.len(), img.dlm.len()), (68716, 11476));
    assert_eq!(img.chunks(), 6);
    assert_eq!(img.chunk(5).map(|c| c.1), Some(fw::DLM_OFFSET));
    let mut m = Mock::new();
    let mut b = Bringup::new();
    assert_eq!(run(&mut m, &mut b, &f, 10_000).0, Status::Ready);
    assert_eq!(m.bulks.len(), 7);
    std::println!("{}", m.logs.join("\n"));
}

#[test]
fn warm_start_skips_upload() {
    let mut m = Mock::new();
    m.fw_running = true;
    let mut b = Bringup::new();
    assert_eq!(run(&mut m, &mut b, &fake_fw(100, 100), 10_000).0, Status::Ready);
    assert!(b.info.fw_was_running);
    assert_eq!(m.bulks.len(), 1, "Q_SELECT only");
}

#[test]
fn mcu_never_starts() {
    let mut m = Mock::new();
    m.mcu_starts = false;
    let mut b = Bringup::new();
    let (s, steps, _) = run(&mut m, &mut b, &fake_fw(100, 100), 10_000);
    assert_eq!(s, Status::Failed(Fail::FwNoStart));
    assert!((1000..1300).contains(&steps), "{steps}");
    assert!(m.logs.iter().any(|l| l.starts_with("MT76U.fw res=fail")));
}

#[test]
fn wrong_chip_and_dead_mac_and_unplug() {
    let mut m = Mock::new();
    m.rev = 0x7612_0000;
    let mut b = Bringup::new();
    assert_eq!(run(&mut m, &mut b, &fake_fw(100, 100), 10_000).0, Status::Failed(Fail::NotMt76x0(0x7612_0000)));

    let mut m = Mock::new();
    m.mac_sleepy = u32::MAX;
    let mut b = Bringup::new();
    let (s, steps, _) = run(&mut m, &mut b, &fake_fw(100, 100), 10_000);
    assert_eq!(s, Status::Failed(Fail::NoMac(1)));
    assert!((3000..3100).contains(&steps));

    // 펌웨어 올리는 중에 빠짐 → 제어 요청 실패로 멈춤 (다시 해 보기 3번)
    let mut m = Mock::new();
    m.die_after = Some(40);
    let mut b = Bringup::new();
    assert_eq!(run(&mut m, &mut b, &fake_fw(30_000, 100), 10_000).0, Status::Failed(Fail::Usb(-0x1FF)));
    // 멈춘 뒤에는 버스를 만지지 않는다
    let n = m.ctl_n;
    let _ = b.step(&mut m, &[]);
    assert_eq!(m.ctl_n, n);
}

#[test]
fn mcu_response_by_seq() {
    let mut m = Mock::new();
    let mut seq = mcu::Seq::default();
    let p = mcu::send(&mut m, &mut seq, 3, &[9, 9], true, 300).unwrap().unwrap();
    assert_eq!(p.seq, 1);
    assert_eq!(m.bulks[0].1.len(), 4 + 4 + 4);
    // 아직 없음 → 다른 순번 → 내 순번 끝 (사건 0 = 명령 끝)
    assert_eq!(mcu::poll_resp(&mut m, &p), None);
    m.resp.push((1u32 << 16).to_le_bytes().to_vec());
    m.resp.push((5u32 << 16).to_le_bytes().to_vec());
    assert_eq!(mcu::poll_resp(&mut m, &p), None);
    assert_eq!(mcu::poll_resp(&mut m, &p), Some(Ok(())));
    // 시간 지남
    m.now += 400;
    assert_eq!(mcu::poll_resp(&mut m, &p), Some(Err(-2)));
    // 순번은 1..15 를 돈다
    let mut s = mcu::Seq(14);
    assert_eq!((s.bump(), s.bump(), s.bump()), (15, 1, 2));
}

mod golden;
mod stage2;
mod stage3;

/// v2 고침 (1219h 실기 code 70): 펌웨어 리셋 요청이 시간이 다 돼도 원본처럼 넘어가 끝까지 켜진다. 그 요청은 한 번만, 걸음의 마지막
#[test]
fn fw_reset_timeout_is_ignored() {
    let fwf = fake_fw(30_000, 5_000);
    let mut m = Mock::new();
    m.reset_hangs = true;
    let mut b = Bringup::new();
    let (s, _, _) = run(&mut m, &mut b, &fwf, 10_000);
    assert_eq!(s, Status::Ready, "{:?}", m.logs);
    let i = m.ops.iter().position(|o| o.starts_with("mode 01")).unwrap();
    assert_eq!(m.ops.iter().filter(|o| o.starts_with("mode 01")).count(), 1, "다시 해 보지 않음");
    // 같은 걸음에서 그 뒤의 요청 없음: 다음 요청은 5 ms 뒤 걸음의 FCE 쓰기
    assert_eq!(m.ops[i + 1], "wr 0800=00000001", "{:?}", &m.ops[i..i + 3]);
    let l = m.logs.join("\n");
    assert!(l.contains("MT76U.fw reset request err=-511 (timeout) - ignored"), "{l}");
    assert!(!l.contains("MT76U.fail"), "{l}");
}

/// 끝내 실패한 요청은 단계·요청·값·길이·까닭·앞 단계와 함께 한 줄로 (실기 한 번으로 자리를 알게)
#[test]
fn usb_failure_logs_detail() {
    let fwf = fake_fw(30_000, 5_000);
    let mut m = Mock::new();
    m.stall_read = Some(CMB_CTRL);
    let mut b = Bringup::new();
    let (s, _, _) = run(&mut m, &mut b, &fwf, 10_000);
    assert!(matches!(s, Status::Failed(Fail::Usb(-0x106))), "{s:?}");
    let l = m.logs.join("\n");
    assert!(l.contains(&format!("MT76U.usbfail #16 Pll C0/07/{:04X}/{:04X}/4 err=-262 (stall) fails=1 ms=18", CMB_CTRL >> 16, CMB_CTRL & 0xFFFF)), "{l}");
    assert!(l.contains("MT76U.phases ok=Start,ProbeMac,PowerOn"), "{l}");
    assert!(l.contains("MT76U.sent=16") && l.contains("MT76U.ok #13 40/06/0000/0080/4=FF000003"), "{l}");
    assert!(m.logs.iter().all(|x| x.len() <= 108), "LOG 한 줄은 110 바이트에서 잘린다: {l}");
    assert!(l.contains("MT76U.fail code=70 why=Usb(-262)"), "{l}");
}
