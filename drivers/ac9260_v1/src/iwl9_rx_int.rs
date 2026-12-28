// made in Kim.T.W. 수정일 : 2026-12-19
//! 수신 경로(`rx_frame` → `rx_data`)에 A-MSDU 풀기 · 중복 걸러내기 · PN · 재정렬을 이어 붙인 **통합 시험**. 칩 없이 호스트에서 `Iwl9` 에 프레임을 직접 먹인다.
//! 한계: 하드웨어가 푼 A-MSDU 의 설명자는 우리가 손으로 만든 것이고, 실제 9000 이 암호 걸린 A-MSDU 를 어떻게 올리는지(복호 여부·머리)는 칩에서만 안다.

use super::*;
use crate::iwl9_rx as rx;

const SA_A: [u8; 6] = [0x66, 1, 2, 3, 4, 5];
const SA_B: [u8; 6] = [0x68, 1, 2, 3, 4, 6];
const KEY: [u8; 16] = [7; 16];

fn dev() -> Iwl9<'static, Thru<FakeBus>> {
    let mut d = Iwl9::new(Thru::new(FakeBus::new(HW_REV_8265)), &[], chip());
    d.mac = MAC;
    d.tgt.bssid = BSSID;
    d.listen = true;
    d
}

fn llc(et: [u8; 2], data: &[u8]) -> Vec<u8> {
    let mut v = std::vec![0xAA, 0xAA, 3, 0, 0, 0, et[0], et[1]];
    v.extend_from_slice(data);
    v
}

fn sub(da: [u8; 6], sa: [u8; 6], body: &[u8], pad: bool) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&da);
    v.extend_from_slice(&sa);
    v.extend_from_slice(&(body.len() as u16).to_be_bytes());
    v.extend_from_slice(body);
    while pad && v.len() % 4 != 0 {
        v.push(0);
    }
    v
}

/// QoS 데이터 (AP → 우리). `qc0` = QoS 제어 첫 바이트, `seq` = 순서 번호 필드(조각 포함 16비트)
fn qhdr(qc0: u8, seq: u16, retry: bool, prot: bool) -> Vec<u8> {
    let mut h = std::vec![0u8; 26];
    h[0] = 0x88;
    h[1] = 0x02 | if retry { 0x08 } else { 0 } | if prot { 0x40 } else { 0 };
    h[4..10].copy_from_slice(&MAC);
    h[10..16].copy_from_slice(&BSSID);
    h[16..22].copy_from_slice(&SA_A);
    h[22..24].copy_from_slice(&seq.to_le_bytes());
    h[24] = qc0;
    h
}

fn enc(h: &[u8], pn: u8, pt: &[u8]) -> Vec<u8> {
    let a = Aes128::new(&KEY);
    let mut e = std::vec![0u8; pt.len() + 16];
    let n = wpa::ccmp_encrypt(&a, h, &[pn, 0, 0, 0, 0, 0], 0, pt, &mut e);
    let mut f = h.to_vec();
    f.extend_from_slice(&e[..n]);
    f
}

fn feed(d: &mut Iwl9<'static, Thru<FakeBus>>, f: &[u8], meta: rx::RxMeta) {
    d.fr[..f.len()].copy_from_slice(f);
    d.fr_len = f.len();
    d.rxd = meta;
    d.rx_frame(1000, 6, -40);
}

fn drain(d: &mut Iwl9<'static, Thru<FakeBus>>) -> Vec<Vec<u8>> {
    let mut v = Vec::new();
    loop {
        let mut b = [0u8; 1600];
        let n = d.rx_eth(&mut b);
        if n == 0 {
            return v;
        }
        v.push(b[..n].to_vec());
    }
}

fn keyed() -> Iwl9<'static, Thru<FakeBus>> {
    let mut d = dev();
    d.tk = Some(Aes128::new(&KEY));
    d
}

fn amsdu3() -> Vec<u8> {
    let mut b = sub(MAC, SA_A, &llc([8, 0], &[0xA1; 5]), true);
    b.extend_from_slice(&sub(MAC, SA_B, &llc([8, 6], &[0xB2; 9]), true));
    b.extend_from_slice(&sub(MAC, SA_A, &llc([8, 0], &[0xC3; 2]), false));
    b
}

#[test]
fn encrypted_software_amsdu_is_split_and_protected_by_pn() {
    let mut d = keyed();
    let f = enc(&qhdr(0x80, 0x0100, false, true), 1, &amsdu3());
    feed(&mut d, &f, rx::RxMeta::default());
    let r = drain(&mut d);
    assert_eq!(r.len(), 3);
    assert_eq!((&r[0][..6], &r[0][6..12], &r[0][12..14], &r[0][14..]), (&MAC[..], &SA_A[..], &[8u8, 0][..], &[0xA1u8; 5][..]));
    assert_eq!((&r[1][6..12], &r[1][12..14], &r[1][14..]), (&SA_B[..], &[8u8, 6][..], &[0xB2u8; 9][..]));
    assert_eq!(&r[2][14..], &[0xC3; 2]);
    assert_eq!((d.rx_amsdu_sw, d.rx_sub_bad), (1, 0));
    // 같은 PN 으로 다시 (되풀이) → 올리지 않음
    feed(&mut d, &f, rx::RxMeta::default());
    assert!(drain(&mut d).is_empty());
    // 더 큰 PN + 재시도 깃발 + 같은 순서 번호 → 중복(재시도)이라 버림
    let g = enc(&qhdr(0x80, 0x0100, true, true), 2, &amsdu3());
    feed(&mut d, &g, rx::RxMeta::default());
    assert!(drain(&mut d).is_empty());
    assert_eq!(d.rx_dup_drop, 1);
    // 새 순서 번호 + 더 큰 PN 은 통과
    feed(&mut d, &enc(&qhdr(0x80, 0x0110, false, true), 3, &amsdu3()), rx::RxMeta::default());
    assert_eq!(drain(&mut d).len(), 3);
}

#[test]
fn forged_mic_never_moves_dup_or_pn_memory() {
    let mut d = keyed();
    let mut bad = enc(&qhdr(0x80, 0x0200, false, true), 9, &amsdu3());
    let n = bad.len();
    bad[n - 1] ^= 1;
    feed(&mut d, &bad, rx::RxMeta::default());
    assert!(drain(&mut d).is_empty());
    // 진짜 프레임(같은 순서 번호의 재시도, 더 작은 PN)이 여전히 통과 — 가짜가 기억을 올리지 못했다
    feed(&mut d, &enc(&qhdr(0x80, 0x0200, true, true), 2, &amsdu3()), rx::RxMeta::default());
    assert_eq!(drain(&mut d).len(), 3);
}

#[test]
fn hostile_software_amsdu_is_survived_and_queue_stays_bounded() {
    let mut d = keyed();
    let mut pn = 0u8;
    // 길이가 프레임 밖 / 길이 0 / 짧은 조각 / DA 에 RFC1042 — 매번 접속은 계속 되고 나쁜 것만 버려진다
    let mut cases: Vec<Vec<u8>> = Vec::new();
    let mut a = sub(MAC, SA_A, &llc([8, 0], &[1; 5]), true);
    a[12] = 0xFF;
    a[13] = 0xFF;
    cases.push(a);
    cases.push(sub(MAC, SA_A, &[], false));
    cases.push(std::vec![1, 2, 3]);
    cases.push(sub([0xAA, 0xAA, 3, 0, 0, 0], SA_A, &llc([8, 0], &[1; 5]), false));
    for (i, body) in cases.into_iter().enumerate() {
        pn += 1;
        feed(&mut d, &enc(&qhdr(0x80, 0x0300 + 16 * i as u16, false, true), pn, &body), rx::RxMeta::default());
        assert!(drain(&mut d).is_empty(), "사례 {i}");
    }
    assert!(d.rx_sub_bad >= 3, "나쁜 서브프레임 수 {}", d.rx_sub_bad); // 3바이트짜리는 머리 검사에서 먼저 버려져 세지 않는다
    // 읽지 않고 계속 쏟아부어도 수신 큐는 넘치지 않고(16 칸), 읽으면 아직도 정상
    for i in 0..60u16 {
        pn = pn.wrapping_add(1).max(10);
        let p = 10 + i as u8;
        feed(&mut d, &enc(&qhdr(0x80, 0x0400 + 16 * i, false, true), p, &amsdu3()), rx::RxMeta::default());
    }
    let r = drain(&mut d);
    assert!(r.len() < RXQ, "{}", r.len());
    assert!(!r.is_empty());
}

fn hw_meta(idx: u8, last: bool) -> rx::RxMeta {
    rx::RxMeta { hw_amsdu: true, sub_idx: idx, last_sub: last, status: 3, reorder: u32::from(rx::INVALID_BAID) << rx::REORDER_BAID_SHIFT }
}

/// 하드웨어가 푼 서브프레임: 머리 복사 + 주소 3 이 (뒤집힌) SA, 주소 1 = 서브프레임 DA, QoS A-MSDU 비트 켜진 채
fn hw_sub(seq: u16, retry: bool, sa: [u8; 6], prot: bool) -> Vec<u8> {
    let mut h = qhdr(0x80, seq, retry, prot);
    let mut s = sa;
    s.reverse();
    h[16..22].copy_from_slice(&s);
    h
}

#[test]
fn hardware_deaggregated_subframes_get_header_fixed_and_dups_dropped() {
    let mut d = dev(); // 암호 없음 (열린 망)
    let body = |t: u8| {
        let mut v = llc([8, 0], &[t; 4]);
        let mut f = hw_sub(0x0500, false, SA_A, false);
        f.append(&mut v);
        f
    };
    feed(&mut d, &body(1), hw_meta(0, false));
    feed(&mut d, &body(2), hw_meta(1, false));
    feed(&mut d, &body(3), hw_meta(2, true));
    let r = drain(&mut d);
    assert_eq!(r.len(), 3, "같은 순서 번호의 서브프레임 세 개 모두 올라감");
    for (i, e) in r.iter().enumerate() {
        assert_eq!((&e[..6], &e[6..12], &e[14..]), (&MAC[..], &SA_A[..], &[i as u8 + 1; 4][..]), "SA 는 되돌린 값");
    }
    assert_eq!((d.rx_amsdu_hw, d.rx_sub_bad), (3, 0));
    // 재시도로 다시 온 서브프레임 1 (번호가 안 커짐) → 버림, 새 서브프레임 3 은 통과
    let mut again = body(2);
    again[1] |= 0x08;
    feed(&mut d, &again, hw_meta(1, false));
    assert!(drain(&mut d).is_empty());
    let mut more = body(4);
    more[1] |= 0x08;
    feed(&mut d, &more, hw_meta(3, true));
    assert_eq!(drain(&mut d).len(), 1);
    assert_eq!(d.rx_dup_drop, 1);
    // QoS 가 아닌 프레임에 A-MSDU 표시가 붙으면 버림
    let mut nq = body(1);
    nq[0] = 0x08;
    feed(&mut d, &nq, hw_meta(0, true));
    assert!(drain(&mut d).is_empty());
    assert_eq!(d.rx_sub_bad, 1);
}

#[test]
fn hardware_subframes_may_share_the_pn_but_a_true_replay_is_rejected() {
    let mut d = keyed();
    let mk = |idx_seq: u16, retry: bool, pn: u8| enc(&hw_sub(idx_seq, retry, SA_A, true), pn, &llc([8, 0], &[5; 4]));
    // 첫 서브프레임(PN 5) → 둘째(같은 PN 5, 서브프레임 번호가 커짐) 허용 — 복호는 되지만 이 머리는 AAD 가 다르므로(주소 3) 여기선 암호화도 같은 머리로 했다
    feed(&mut d, &mk(0x0600, false, 5), hw_meta(0, false));
    assert_eq!(drain(&mut d).len(), 1);
    feed(&mut d, &mk(0x0600, false, 5), hw_meta(1, false));
    assert_eq!(drain(&mut d).len(), 1, "같은 PN 허용(서브프레임 번호가 커졌다)");
    // 서브프레임 번호가 안 커졌는데 같은 PN → 되풀이(재시도 깃발 없이 오면 중복 검사는 통과하지만 PN 이 막는다)
    feed(&mut d, &mk(0x0600, false, 5), hw_meta(1, false));
    assert!(drain(&mut d).is_empty(), "PN 되풀이");
    // 같은 서브프레임 번호에서 PN 이 낮아지면 막는다
    feed(&mut d, &mk(0x0610, false, 4), hw_meta(0, false));
    assert!(drain(&mut d).is_empty());
    // 일반(비A-MSDU) 프레임은 같은 PN 을 받지 않는다
    feed(&mut d, &enc(&qhdr(0x00, 0x0620, false, true), 5, &llc([8, 0], &[1; 4])), rx::RxMeta::default());
    assert!(drain(&mut d).is_empty());
    feed(&mut d, &enc(&qhdr(0x00, 0x0630, false, true), 6, &llc([8, 0], &[1; 4])), rx::RxMeta::default());
    assert_eq!(drain(&mut d).len(), 1);
}

fn bmeta(baid: u8, sn: u16, nssn: u16) -> rx::RxMeta {
    rx::RxMeta { hw_amsdu: false, sub_idx: 0, last_sub: false, status: 3, reorder: u32::from(nssn) | u32::from(sn) << rx::REORDER_SN_SHIFT | u32::from(baid) << rx::REORDER_BAID_SHIFT }
}

#[test]
fn reorder_is_off_by_default_and_works_when_enabled() {
    let one = |t: u8| {
        let mut f = qhdr(0x00, 0x0700 + 16 * u16::from(t), false, false);
        f.extend_from_slice(&llc([8, 0], &[t; 4]));
        f
    };
    // 꺼짐(기본): BAID 가 유효해도 도착 순서 그대로
    let mut d = dev();
    assert!(!d.reord_on);
    for (i, t) in [10u8, 12, 11].iter().enumerate() {
        feed(&mut d, &one(*t), bmeta(2, 10 + i as u16, 0));
    }
    let r = drain(&mut d);
    assert_eq!(r.iter().map(|e| e[14]).collect::<Vec<_>>(), [10, 12, 11]);
    // 켬: 순서 번호대로
    let mut d = dev();
    d.reord_on = true;
    for t in [10u8, 12, 13, 11, 14] {
        feed(&mut d, &one(t), bmeta(2, u16::from(t), 0));
    }
    let r = drain(&mut d);
    assert_eq!(r.iter().map(|e| e[14]).collect::<Vec<_>>(), [10, 11, 12, 13, 14]);
    // BAID 없음(0x7f)은 그대로 통과
    feed(&mut d, &one(50), bmeta(rx::INVALID_BAID, 0, 0));
    assert_eq!(drain(&mut d).len(), 1);
    // 구멍: 시간 초과로 풀림 (`reord_tick`) — 새 세션(처음 프레임이 머리를 정함)
    let mut d = dev();
    d.reord_on = true;
    feed(&mut d, &one(60), bmeta(2, 60, 0)); // 머리 61 이 됨
    assert_eq!(drain(&mut d).len(), 1);
    feed(&mut d, &one(63), bmeta(2, 63, 0));
    assert!(drain(&mut d).is_empty(), "61·62 가 비었으니 기다림");
    let t0 = d.bus.ms();
    d.reord_tick(t0 + 10);
    assert!(drain(&mut d).is_empty());
    d.reord_tick(t0 + rx::REORD_TIMEOUT_MS + 5);
    let r = drain(&mut d);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0][14], 63);
    // 끊김(reset_link) 뒤에는 저장소가 비어 있다
    feed(&mut d, &one(70), bmeta(2, 70, 0));
    d.reset_link();
    assert_eq!(d.reord.stored(), 0);
}

#[test]
fn reorder_with_hardware_subframes_consumes_the_number_on_the_last_one() {
    let mut d = dev();
    d.reord_on = true;
    let mk = |sn: u16, nssn: u16, idx: u8, last: bool| {
        let mut m = bmeta(1, sn, nssn);
        m.hw_amsdu = true;
        m.sub_idx = idx;
        m.last_sub = last;
        let mut f = hw_sub(0x0800 + 16 * sn, false, SA_A, false);
        f.extend_from_slice(&llc([8, 0], &[idx + 1; 4]));
        (f, m)
    };
    // SN 0 의 서브프레임 둘 (끝에서 번호 소비), 이어서 SN 1 정상
    for (f, m) in [mk(0, 1, 0, false), mk(0, 1, 1, true)] {
        feed(&mut d, &f, m);
    }
    assert_eq!(drain(&mut d).len(), 2);
    let mut f = qhdr(0x00, 0x0810, false, false);
    f.extend_from_slice(&llc([8, 0], &[9; 4]));
    feed(&mut d, &f, bmeta(1, 1, 2));
    assert_eq!(drain(&mut d).len(), 1);
    assert_eq!(d.reord.stored(), 0, "막힌 번호 없음");
}

#[test]
fn fuzz_receive_path_never_panics() {
    let mut d = keyed();
    d.reord_on = true;
    let mut s = 0xDEAD_BEEF_1234_5678u64;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    for i in 0..3000u32 {
        let n = (next() % 200) as usize;
        let mut f: Vec<u8> = (0..n).map(|_| next() as u8).collect();
        if f.len() >= 26 {
            f[0] = if i % 3 == 0 { 0x88 } else { 0x08 };
            f[1] = 0x02 | (next() as u8 & 0x48);
            f[4..10].copy_from_slice(&MAC);
            f[10..16].copy_from_slice(&BSSID);
            f[24] = next() as u8;
        }
        if f.len() < 24 {
            f.resize(24, 0);
        }
        let m = rx::RxMeta { hw_amsdu: next() % 3 == 0, sub_idx: (next() % 6) as u8, last_sub: next() % 2 == 0, status: next() as u32, reorder: next() as u32 };
        feed(&mut d, &f, m);
        if i % 50 == 0 {
            drain(&mut d);
            d.reord_tick(1000 + i * 7);
        }
        assert!(d.reord.stored() <= 64);
    }
}

#[test]
fn driver_state_size_stays_modest() {
    // 재정렬 저장소(약 24 KiB)를 더해도 상태 전체가 UEFI 쪽 정적 칸에 무리 없이 들어간다 (기록용 상한)
    let n = core::mem::size_of::<Iwl9<'static, Thru<FakeBus>>>();
    std::println!("Iwl9 크기 {n} 바이트");
    assert!(n < 160 * 1024, "{n}");
}

#[test]
fn fragments_are_dropped_and_one_bad_subframe_drops_the_whole_amsdu() {
    let mut d = keyed();
    // MoreFrag 깃발 · 조각번호 1 → 버림 (올바른 암호여도)
    let mut h = qhdr(0x00, 0x0900, false, true);
    h[1] |= 0x04;
    feed(&mut d, &enc(&h, 1, &llc([8, 0], &[1; 4])), rx::RxMeta::default());
    assert!(drain(&mut d).is_empty());
    feed(&mut d, &enc(&qhdr(0x00, 0x0901, false, true), 2, &llc([8, 0], &[1; 4])), rx::RxMeta::default());
    assert!(drain(&mut d).is_empty());
    assert_eq!(d.rx_frag_drop, 2);
    // 조각이 PN 기억을 올리지 않았으니 PN 1 의 정상 프레임은 통과
    feed(&mut d, &enc(&qhdr(0x00, 0x0910, false, true), 1, &llc([8, 0], &[1; 4])), rx::RxMeta::default());
    assert_eq!(drain(&mut d).len(), 1);
    // A-MSDU: 앞 서브프레임은 정상, 뒤 서브프레임이 나쁨(모르는 종류) → 하나도 안 올라감
    let mut b = sub(MAC, SA_A, &llc([8, 0], &[1; 5]), true);
    b.extend_from_slice(&sub(MAC, SA_B, &llc([0x86, 0xDD], &[2; 5]), false));
    feed(&mut d, &enc(&qhdr(0x80, 0x0920, false, true), 2, &b), rx::RxMeta::default());
    assert!(drain(&mut d).is_empty());
    // 하드웨어 서브프레임: SA 가 멀티캐스트(뒤집기 전 값이 홀수 시작) → 버림
    let mut dd = dev();
    let mut f = hw_sub(0x0930, false, [0x01, 2, 3, 4, 5, 6], false);
    f.extend_from_slice(&llc([8, 0], &[1; 4]));
    feed(&mut dd, &f, hw_meta(0, true));
    assert!(drain(&mut dd).is_empty());
}
