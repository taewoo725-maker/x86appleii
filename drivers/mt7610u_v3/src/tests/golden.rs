// made in Kim.T.W. 수정일 : 2026-12-19
//! 원본·리눅스 소스에서 **스크립트로 뽑은** 요청 차례 표(`golden/fw_seq.txt`, `rust/tools/gen_golden_mt7610u.ps1`)와 블록이 실제로 보내는
//! 요청을 한 바이트씩 맞춰 본다 (가짜 동글이 요청을 기록 → 표와 비교). 그리고 적대적인 동글(답 없음·늘 막힘·짧은 답·중간에 빠짐)에서도
//! 걸음 수·시간이 한없이 늘지 않고 깨끗한 실패 번호로 끝나는지 본다 — 작성자의 가짜 동글(1219h 흉내)과 다른 모양들.

use std::string::String;
use std::vec::Vec;

use super::{Mock, Tr, fake_fw, run};
use crate::chip::{Bringup, Fail, Status};

const GOLDEN: &str = include_str!("../../golden/fw_seq.txt");

/// 기대 요청 하나 (None = 값은 안 봄)
#[derive(Debug, Clone, PartialEq, Eq)]
enum Ex {
    Ctl { rt: u8, req: u8, val: Option<u16>, idx: u16, len: usize, data: Option<u32> },
    Bulk,
    Delay(u32),
}

fn parse(src: &str) -> Vec<Ex> {
    let mut v = Vec::new();
    for l in GOLDEN.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f[0] != src {
            continue;
        }
        let hex = |s: &str| u32::from_str_radix(s, 16).unwrap();
        let ex = match f[1] {
            "W" => Ex::Ctl { rt: 0x40, req: 0x06, val: Some(0), idx: hex(f[2]) as u16, len: 4, data: (f[3] != "*").then(|| hex(f[3])) },
            "R" => Ex::Ctl { rt: 0xC0, req: 0x07, val: Some(0), idx: hex(f[2]) as u16, len: 4, data: None },
            "V" => Ex::Ctl { rt: 0x40, req: 0x01, val: Some(1), idx: 0, len: 0, data: None },
            "F" => Ex::Ctl { rt: 0x40, req: 0x42, val: None, idx: hex(f[2]) as u16, len: 0, data: None },
            "I" => Ex::Ctl { rt: 0x40, req: 0x01, val: Some(hex(f[2]) as u16), idx: 0, len: f[3].parse().unwrap(), data: None },
            "B" => Ex::Bulk,
            "D" => Ex::Delay(f[2].parse().unwrap()),
            o => panic!("golden op {o}"),
        };
        v.push(ex);
    }
    v
}

/// 우리가 보낸 요청 기록에서 시간 쉼(`Delay`)을 뺀 요청들을, 요청 사이 간격과 함께 (rt, req, val, idx, len, data, t) → Ex 모양으로
fn ours(m: &Mock) -> Vec<(Ex, u32)> {
    m.trace
        .iter()
        .map(|t| match *t {
            Tr::Ctl { rt, req, val, idx, len, data, t } => (Ex::Ctl { rt, req, val: Some(val), idx, len, data: Some(data) }, t),
            Tr::Bulk { t, .. } => (Ex::Bulk, t),
        })
        .collect()
}

fn matches_ex(got: &Ex, want: &Ex) -> bool {
    match (got, want) {
        (Ex::Ctl { rt, req, val, idx, len, data }, Ex::Ctl { rt: r2, req: q2, val: v2, idx: i2, len: l2, data: d2 }) => {
            rt == r2 && req == q2 && idx == i2 && len == l2 && v2.is_none_or(|v| *val == Some(v)) && d2.is_none_or(|d| *data == Some(d))
        }
        (Ex::Bulk, Ex::Bulk) => true,
        _ => false,
    }
}

/// 기대 표에서 Delay 를 빼고 (요청, 앞에 있던 쉼 ms) 로 만든다
fn with_gaps(w: &[Ex]) -> Vec<(Ex, u32)> {
    let mut out = Vec::new();
    let mut gap = 0;
    for e in w {
        if let Ex::Delay(d) = e {
            gap = *d;
        } else {
            out.push((e.clone(), gap));
            gap = 0;
        }
    }
    out
}

/// 조각 `n` 개짜리 기대 차례: 표의 첫 F 부터 그 조각 끝(쉼 5 ms)까지가 조각 하나
fn expand(w: &[Ex], chunks: usize) -> Vec<Ex> {
    let first_f = w.iter().position(|e| matches!(e, Ex::Ctl { req: 0x42, .. })).unwrap();
    let end = w[first_f..].iter().position(|e| matches!(e, Ex::Delay(_))).unwrap() + first_f + 1;
    let mut v = w[..first_f].to_vec();
    for _ in 0..chunks {
        v.extend_from_slice(&w[first_f..end]);
    }
    v.extend_from_slice(&w[end..]);
    v
}

/// 블록이 실제로 보낸 요청 중 "USB_DMA_CFG 첫 쓰기"부터 펌웨어 확인 첫 읽기까지
fn fw_phase(m: &Mock) -> Vec<(Ex, u32)> {
    let all = ours(m);
    let from = all.iter().position(|(e, _)| matches!(e, Ex::Ctl { rt: 0x40, req: 6, idx: 0x238, .. })).expect("USB_DMA_CFG write");
    let ivb = all.iter().position(|(e, _)| matches!(e, Ex::Ctl { rt: 0x40, req: 1, val: Some(0x12), .. })).expect("IVB");
    all[from..=ivb + 1].to_vec()
}

fn good_run(ilm: usize, dlm: usize) -> Mock {
    let mut m = Mock::new();
    let mut b = Bringup::new();
    let (s, _, _) = run(&mut m, &mut b, &fake_fw(ilm, dlm), 10_000);
    assert_eq!(s, Status::Ready, "{:?}", m.logs);
    m
}

fn check(want: &[Ex], got: &[(Ex, u32)], what: &str) {
    let w = with_gaps(want);
    assert_eq!(w.len(), got.len(), "{what}: 요청 수\n want {:?}\n got {:?}", w.iter().map(|x| &x.0).collect::<Vec<_>>(), got.iter().map(|x| &x.0).collect::<Vec<_>>());
    for (i, ((we, _), (ge, _))) in w.iter().zip(got).enumerate() {
        assert!(matches_ex(ge, we), "{what}: #{i} 다름\n want {we:?}\n got  {ge:?}");
    }
}

/// 조각 둘(ILM 하나·DLM 하나)로 올릴 때 블록이 보내는 차례가 리눅스 `mt76x0u_load_firmware` + `__mt76x02u_mcu_fw_send_data` 와 한 요청씩 같다
#[test]
fn request_sequence_equals_linux_golden() {
    let lin = parse("linux");
    let want = expand(&lin, 2);
    let m = good_run(1000, 1000);
    check(&want, &fw_phase(&m), "linux");
}

/// 같은 차례가 MediaTek 원본 `andes_usb_loadfw` 와도 같다 — 리셋 요청부터는 한 요청씩 같고, 리셋 앞은 알려진 두 가지만 다르다:
/// ① 리눅스는 USB_DMA_CFG 를 먼저 쓰고(원본은 안 씀) ② COM_REG0(펌웨어 돌고 있나)을 리눅스는 0x1004 쓰기 앞, 원본은 USB_DMA_CFG 설정 뒤에 읽는다.
#[test]
fn request_sequence_equals_vendor_golden() {
    let ven = parse("vendor");
    let want = ven; // 원본 소스에는 ILM 반복·DLM 반복이 따로 있어 이미 조각 둘이다
    // 원본의 DLM 반복도 같은 모양이라 조각 둘 = 원본 소스에 나오는 두 번 (ILM·DLM)
    let m = good_run(1000, 1000);
    let got = fw_phase(&m);
    let v_ix = want.iter().position(|e| matches!(e, Ex::Ctl { req: 1, val: Some(1), .. })).unwrap();
    let g_ix = got.iter().position(|(e, _)| matches!(e, Ex::Ctl { req: 1, val: Some(1), .. })).unwrap();
    // 리셋부터 끝까지: 한 요청씩 같다
    check(&want[v_ix..], &got[g_ix..], "vendor from reset");
    // 리셋 앞: 원본 = [W 1004, R 238, W 238, R 730] / 우리(리눅스) = [W 238, R 730, W 1004, R 238, W 238]
    let pre_w = with_gaps(&want[..v_ix]);
    let pre_g: Vec<&Ex> = got[..g_ix].iter().map(|x| &x.0).collect();
    let pre_w: Vec<&Ex> = pre_w.iter().map(|x| &x.0).collect();
    assert_eq!(pre_w.len(), 4);
    assert_eq!(pre_g.len(), 5);
    assert!(matches_ex(pre_g[2], pre_w[0]) && matches_ex(pre_g[3], pre_w[1]) && matches_ex(pre_g[4], pre_w[2]), "{pre_g:?}");
    assert!(matches_ex(pre_g[1], pre_w[3]), "COM_REG0 읽기");
}

/// 리셋 요청 뒤 5 ms 는 쉬고 나서 다음 요청 (원본·리눅스 모두 5 ms)
#[test]
fn five_ms_after_reset_request() {
    let m = good_run(100, 100);
    let t = ours(&m);
    let i = t.iter().position(|(e, _)| matches!(e, Ex::Ctl { req: 1, val: Some(1), .. })).unwrap();
    assert!(t[i + 1].1 >= t[i].1 + 5, "{} -> {}", t[i].1, t[i + 1].1);
    // 조각 사이도 5 ms
    let b: Vec<u32> = t.iter().filter(|(e, _)| *e == Ex::Bulk).map(|x| x.1).collect();
    assert!(b[1] >= b[0] + 5);
}

/// 첫 조각의 FCE 요청 값: 주소 0x40 (IVB 뒤), 길이 4 바이트 맞춤 ≪ 16 — 원본 `andes_usb_loadfw` 의 0x230·0x232·0x234·0x236 네 개
#[test]
fn fce_requests_values_first_chunk() {
    let m = good_run(100, 100);
    let f: Vec<(u16, u16)> = m.trace.iter().filter_map(|t| if let Tr::Ctl { req: 0x42, val, idx, rt: 0x40, len: 0, .. } = t { Some((*idx, *val)) } else { None }).collect();
    assert_eq!(&f[..4], &[(0x230, 0x40), (0x232, 0), (0x234, 0), (0x236, 100)]);
    assert_eq!(&f[4..8], &[(0x230, 0), (0x232, 8), (0x234, 0), (0x236, 100)]); // DLM 0x80000
}

// ------------------------------------------------------------------ 적대적 동글

fn hostile<F: FnOnce(&mut Mock)>(f: F, limit: u32) -> (Mock, Status, u32) {
    let mut m = Mock::new();
    m.cost_on = true;
    f(&mut m);
    let mut b = Bringup::new();
    let (s, steps, _) = run(&mut m, &mut b, &fake_fw(30_000, 5_000), limit);
    assert!(m.logs.iter().all(|x| x.len() <= 108), "LOG 한 줄은 110 바이트에서 잘린다: {:?}", m.logs);
    // 끝난 뒤에는 버스를 만지지 않는다
    let n = m.ctl_n;
    let _ = b.step(&mut m, &[]);
    assert_eq!(m.ctl_n, n, "실패 뒤에 버스를 만짐");
    (m, s, steps)
}

/// 리셋 뒤 MCU 가 영영 답하지 않는다 (1219j 모양: 첫 쓰기가 시간 초과): 약 3 초 기다린 뒤 코드 33 으로 끝, 걸음마다 시간 한도 안
#[test]
fn reset_then_silence_fails_cleanly_code_33() {
    let (m, s, steps) = hostile(|m| m.after_reset = Some((-0x1FF, u32::MAX / 2)), 20_000);
    assert_eq!(s, Status::Failed(Fail::FwNoWake(-0x1FF)), "{:?}", m.logs);
    assert_eq!(Fail::FwNoWake(0).code(), 33);
    assert!(steps < 400, "steps {steps}");
    assert!(m.max_spent <= 60, "한 걸음 최대 {} ms", m.max_spent);
    // 시험 시계: 3 초 안팎 (리눅스·원본 10 × 300 ms 와 같은 규모)
    assert!((2900..3400).contains(&(m.now - 1000)), "{}", m.now);
    let l = m.logs.join("\n");
    assert!(l.contains("MT76U.fw wake try=1 err=-511 (timeout)"), "{l}");
    assert!(l.contains("MT76U.fw no answer after reset: tries="), "{l}");
    assert!(l.contains("MT76U.fail code=33 why=FwNoWake(-511)"), "{l}");
    // 리셋 요청 하나뿐, 쓰기 요청은 걸음마다 한 번씩만 (예산 -1 이 나오지 않음)
    assert!(!m.trace.iter().any(|t| matches!(t, Tr::Bulk { .. })), "벌크 없음");
    assert!(m.trace.iter().filter(|t| matches!(t, Tr::Ctl { req: 1, .. })).count() == 1);
}

/// 같은 일이 400 ms 만 계속되면 (리셋 뒤 MCU 가 늦게 깨어남 — 1219j 가 이 경우로 보임) 끝까지 켜진다. 옛 코드는 여기서 code 70
#[test]
fn slow_wakeup_400ms_still_boots() {
    let (m, s, _) = hostile(|m| m.after_reset = Some((-0x1FF, 400)), 20_000);
    assert_eq!(s, Status::Ready, "{:?}", m.logs);
    assert!(m.max_spent <= 60);
    let l = m.logs.join("\n");
    assert!(l.contains("MT76U.fw woke after"), "{l}");
    assert!(!l.contains("MT76U.fail"), "{l}");
    // 펌웨어 조각은 깨어난 뒤에만 보냈다
    let t_first_bulk = m.trace.iter().find_map(|t| if let Tr::Bulk { t, .. } = t { Some(*t) } else { None }).unwrap();
    let t_reset = m.trace.iter().find_map(|t| if let Tr::Ctl { req: 1, val: 1, t, .. } = t { Some(*t) } else { None }).unwrap();
    assert!(t_first_bulk >= t_reset + 400);
}

/// 늘 막힘(stall) 도 같은 방식 — 한없이 되풀이하지 않고 33
#[test]
fn reset_then_stall_forever() {
    let (m, s, steps) = hostile(|m| m.after_reset = Some((-0x106, u32::MAX / 2)), 20_000);
    assert_eq!(s, Status::Failed(Fail::FwNoWake(-0x106)), "{:?}", m.logs);
    assert!(steps < 400 && m.max_spent <= 60);
}

/// 장치가 사라짐(-3) 은 기다리지 않고 바로
#[test]
fn reset_then_no_device_is_immediate() {
    let (m, s, steps) = hostile(|m| m.after_reset = Some((-3, u32::MAX / 2)), 20_000);
    assert_eq!(s, Status::Failed(Fail::FwNoWake(-3)));
    assert!(steps < 100, "{steps}");
    assert!(m.now - 1000 < 1000);
}

/// IVB 를 보낸 뒤 MCU 가 서는 동안 제어 요청에 답이 끊긴다 — 읽기 실패는 "아직" 으로 보고 1 초 안에 끝낸다 (옛 코드는 code 70)
#[test]
fn silence_after_ivb_ends_in_fw_no_start() {
    let (m, s, steps) = hostile(|m| m.after_ivb = Some(-0x1FF), 20_000);
    assert_eq!(s, Status::Failed(Fail::FwNoStart), "{:?}", m.logs);
    assert!(steps < 400 && m.max_spent <= 60, "{steps} {}", m.max_spent);
    let l = m.logs.join("\n");
    assert!(l.contains("MT76U.fw res=fail mcu not started") && l.contains("last_err=-511"), "{l}");
}

/// 읽기가 4 바이트보다 짧게만 온다 (칩 번호를 못 읽음): MAC 이 안 깨어난 것으로 끝, 한없이 돌지 않음
#[test]
fn short_reads_never_hang() {
    let (m, s, steps) = hostile(|m| m.short_reads = true, 20_000);
    assert_eq!(s, Status::Failed(Fail::NoMac(1)), "{:?}", m.logs);
    assert!(steps < 4000 && m.max_spent <= 60);
}

/// 어느 제어 요청 번호에서 빠져도(시간 초과가 계속됨) 반드시 Ready 나 Failed 로 끝나고 걸음 수·한 걸음의 시간이 한없이 늘지 않는다
#[test]
fn disconnect_at_every_request_ends_cleanly() {
    let total = good_run(30_000, 100).ctl_n;
    let mut worst = 0;
    for n in 0..total {
        let mut m = Mock::new();
        m.cost_on = true;
        m.die_after = Some(n);
        let mut b = Bringup::new();
        let (s, steps, _) = run(&mut m, &mut b, &fake_fw(30_000, 100), 30_000);
        assert!(matches!(s, Status::Failed(_)), "n={n}: {s:?} {:?}", m.logs);
        worst = worst.max(steps);
        let c = m.ctl_n;
        let _ = b.step(&mut m, &[]);
        assert_eq!(c, m.ctl_n);
    }
    assert!(worst < 5000, "{worst}");
}

/// 실패 기록이 결정적이다: 몇 번째 요청이 무엇이었고 바로 앞에서 무엇이 잘 됐는지
#[test]
fn failure_log_is_decisive() {
    let (m, s, _) = hostile(|m| m.after_ivb = Some(-0x106), 20_000);
    assert!(matches!(s, Status::Failed(_)));
    // FwRun 읽기는 실패로 세지 않으므로 usbfail 줄은 없고, 마지막으로 잘 된 요청 셋 + 마지막 읽기 오류가 남는다
    let l: String = m.logs.join("\n");
    assert!(l.contains("last_read=Err(-262) last_err=-262"), "{l}");
    assert!(l.contains("MT76U.ok #54 40/01/0012/0000/64="), "{l}");
    assert_eq!(m.logs.iter().filter(|x| x.starts_with("MT76U.ok #")).count(), 3, "{l}");
}
