// made in Kim.T.W. 수정일 : 2026-12-19
//! `iwl9_rx` (A-MSDU 풀기 · 중복 걸러내기 · 재정렬) 시험 — 칩이 필요 없는 순수 계산.
//! 설명자 칸 위치·깃발 비트는 `iwl9_golden.rs`(리눅스 `fw/api/rx.h` 에서 스크립트로 뽑음)와 대조하고,
//! 시험용 설명자도 **golden 위치에** 써서 만든다 (드라이버의 해석을 따라 하지 않는다).
//! 한계: 리눅스 사본에 없는 것(QoS A-MSDU 비트 값, 소프트웨어 풀기 서브프레임 모양, FragAttacks 방어)은 표준·기억에 기대므로 golden 이 아니다.

use crate::iwl9_golden as g;
use crate::iwl9_rx::*;
use std::vec::Vec;

const MAC: [u8; 6] = [0x02, 0x11, 0x22, 0x33, 0x44, 0x55];

// ---------------------------------------------------------------- golden 대조
#[test]
fn descriptor_fields_equal_linux_header() {
    assert_eq!(OFF_MFLG2 as u64, g::RX_DESC_MAC_FLAGS2 as u64);
    assert_eq!(OFF_AMSDU_INFO as u64, g::RX_DESC_AMSDU_INFO as u64);
    assert_eq!(OFF_STATUS as u64, g::RX_DESC_STATUS as u64);
    assert_eq!(OFF_REORDER as u64, g::RX_DESC_REORDER_DATA as u64);
    assert_eq!(u64::from(MFLG2_AMSDU), g::E_IWL_RX_MPDU_MFLG2_AMSDU);
    assert_eq!(u64::from(AMSDU_SUB_IDX_MASK), g::E_IWL_RX_MPDU_AMSDU_SUBFRAME_IDX_MASK);
    assert_eq!(u64::from(AMSDU_LAST), g::E_IWL_RX_MPDU_AMSDU_LAST_SUBFRAME);
    assert_eq!(u64::from(REORDER_NSSN_MASK), g::E_IWL_RX_MPDU_REORDER_NSSN_MASK);
    assert_eq!(u64::from(REORDER_SN_MASK), g::E_IWL_RX_MPDU_REORDER_SN_MASK);
    assert_eq!(u64::from(REORDER_SN_SHIFT), g::E_IWL_RX_MPDU_REORDER_SN_SHIFT);
    assert_eq!(u64::from(REORDER_BAID_MASK), g::E_IWL_RX_MPDU_REORDER_BAID_MASK);
    assert_eq!(u64::from(REORDER_BAID_SHIFT), g::E_IWL_RX_MPDU_REORDER_BAID_SHIFT);
    assert_eq!(u64::from(REORDER_OLD_SN), g::E_IWL_RX_MPDU_REORDER_BA_OLD_SN);
    assert_eq!(u64::from(INVALID_BAID), g::E_IWL_RX_REORDER_DATA_INVALID_BAID);
    assert_eq!(u64::from(STATUS_DUPLICATE), g::E_IWL_RX_MPDU_STATUS_DUPLICATE);
}

/// golden 위치에 직접 써서 만든 설명자 (드라이버 쪽 `parse_meta` 와 별개의 손 계산)
#[allow(clippy::too_many_arguments)]
fn desc(amsdu: bool, idx: u8, last: bool, status: u32, baid: u32, sn: u32, nssn: u32, old: bool) -> Vec<u8> {
    let mut d = std::vec![0u8; 48];
    d[g::RX_DESC_MAC_FLAGS2] = if amsdu { g::E_IWL_RX_MPDU_MFLG2_AMSDU as u8 } else { 0 };
    d[g::RX_DESC_AMSDU_INFO] = idx | if last { g::E_IWL_RX_MPDU_AMSDU_LAST_SUBFRAME as u8 } else { 0 };
    d[g::RX_DESC_STATUS..g::RX_DESC_STATUS + 4].copy_from_slice(&status.to_le_bytes());
    let r = nssn | sn << g::E_IWL_RX_MPDU_REORDER_SN_SHIFT | baid << g::E_IWL_RX_MPDU_REORDER_BAID_SHIFT | if old { g::E_IWL_RX_MPDU_REORDER_BA_OLD_SN as u32 } else { 0 };
    d[g::RX_DESC_REORDER_DATA..g::RX_DESC_REORDER_DATA + 4].copy_from_slice(&r.to_le_bytes());
    d
}

#[test]
fn parse_meta_reads_golden_positions() {
    let d = desc(true, 5, true, 0x0040_0801, 9, 0xABC, 0x123, false);
    let m = parse_meta(&d);
    assert_eq!((m.hw_amsdu, m.sub_idx, m.last_sub, m.status), (true, 5, true, 0x0040_0801));
    assert_eq!((m.baid(), m.sn(), m.nssn()), (9, 0xABC, 0x123));
    let d = desc(false, 0, false, 0, 0x7f, 0xFFF, 0xFFF, true);
    let m = parse_meta(&d);
    assert_eq!((m.hw_amsdu, m.baid(), m.sn(), m.nssn(), m.reorder & REORDER_OLD_SN != 0), (false, 0x7f, 0xFFF, 0xFFF, true));
    assert_eq!(parse_meta(&d[..19]), RxMeta::default(), "짧은 설명자");
    assert_eq!(parse_meta(&[]), RxMeta::default());
}

// ---------------------------------------------------------------- 하드웨어가 푼 서브프레임 머리
#[test]
fn hw_amsdu_header_fix() {
    let mut h = std::vec![0u8; 26];
    h[0] = 0x88;
    h[1] = 0x02; // FromDS
    h[16..22].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
    h[24] = 0x80 | 0x05; // A-MSDU 있음 + TID 5
    h[25] = 0x77;
    assert!(fix_hw_amsdu_header(&mut h));
    assert_eq!(&h[16..22], &[6, 5, 4, 3, 2, 1], "주소 3 뒤집기");
    assert_eq!((h[24], h[25]), (0x05, 0x77), "A-MSDU 비트만 지움");
    // 4 주소: 주소 4 도, QoS 는 30 번 칸
    let mut h = std::vec![0u8; 32];
    h[0] = 0x88;
    h[1] = 0x03;
    h[16..22].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
    h[24..30].copy_from_slice(&[10, 11, 12, 13, 14, 15]);
    h[30] = 0x80;
    assert!(fix_hw_amsdu_header(&mut h));
    assert_eq!((&h[16..22], &h[24..30], h[30]), (&[6u8, 5, 4, 3, 2, 1][..], &[15u8, 14, 13, 12, 11, 10][..], 0));
    // QoS 데이터가 아니거나 짧으면 거부 (패닉 없이)
    for fc in [0x08u8, 0x80, 0xC0, 0x00] {
        let mut h = std::vec![0u8; 30];
        h[0] = fc;
        assert!(!fix_hw_amsdu_header(&mut h), "fc {fc:#x}");
    }
    for n in 0..26 {
        let mut h = std::vec![0x88u8; n];
        assert!(!fix_hw_amsdu_header(&mut h));
    }
    let mut h = std::vec![0u8; 30];
    h[0] = 0x88;
    h[1] = 0x03; // 4 주소인데 QoS 자리(30)가 없다
    assert!(!fix_hw_amsdu_header(&mut h));
}

// ---------------------------------------------------------------- 중복 걸러내기
#[test]
fn dup_filter_follows_linux_rules() {
    let mut d = DupFilter::new();
    assert_eq!(d.check(0, true, 0x100, 0, false), Dup::Pass { same_pn: false }, "처음은 재시도여도 통과");
    d.commit(0, 0x100, 0);
    assert_eq!(d.check(0, true, 0x100, 0, false), Dup::Drop, "재시도 + 같은 번호");
    assert_eq!(d.check(0, false, 0x100, 0, false), Dup::Pass { same_pn: false }, "재시도 깃발이 없으면 거르지 않음 (리눅스와 같음)");
    assert_eq!(d.check(0, true, 0x110, 0, false), Dup::Pass { same_pn: false }, "다른 번호");
    assert_eq!(d.check(1, true, 0x100, 0, false), Dup::Pass { same_pn: false }, "다른 TID");
    // A-MSDU: 같은 번호에서 서브프레임 번호가 커지면 통과 + 같은 PN 허용
    assert_eq!(d.check(0, false, 0x100, 1, true), Dup::Pass { same_pn: true });
    assert_eq!(d.check(0, true, 0x100, 1, true), Dup::Pass { same_pn: true }, "재시도여도 번호가 커졌으니 통과");
    d.commit(0, 0x100, 2);
    assert_eq!(d.check(0, true, 0x100, 1, true), Dup::Drop, "번호가 줄거나 같으면 재시도는 버림");
    assert_eq!(d.check(0, true, 0x100, 2, true), Dup::Drop);
    assert_eq!(d.check(0, false, 0x100, 3, false), Dup::Pass { same_pn: false }, "A-MSDU 아니면 같은 PN 허용 안 함");
    // 비QoS 칸(16 → 8번 칸)과 TID 8~15 (버림)
    assert_eq!(d.check(16, true, 5, 0, false), Dup::Pass { same_pn: false });
    d.commit(16, 5, 0);
    assert_eq!(d.check(16, true, 5, 0, false), Dup::Drop);
    for t in 8..16 {
        assert_eq!(d.check(t, false, 1, 0, false), Dup::Drop, "tid {t}");
    }
    assert_eq!(d.check(99, false, 1, 0, false), Dup::Drop);
    d.commit(99, 1, 0); // 범위 밖은 무시 (패닉 없음)
    d.reset();
    assert_eq!(d.check(0, true, 0x100, 0, false), Dup::Pass { same_pn: false });
}

// ---------------------------------------------------------------- 기록 만들기
fn hdr(da: [u8; 6], sa: [u8; 6]) -> [u8; 26] {
    let mut h = [0u8; 26];
    h[0] = 0x88;
    h[1] = 0x02;
    h[4..10].copy_from_slice(&da);
    h[16..22].copy_from_slice(&sa);
    h
}

fn llc(et: [u8; 2], data: &[u8]) -> Vec<u8> {
    let mut v = std::vec![0xAA, 0xAA, 3, 0, 0, 0, et[0], et[1]];
    v.extend_from_slice(data);
    v
}

/// 표준 A-MSDU 서브프레임 (DA SA 길이(큰 바이트 먼저) 본문) + 4 바이트 맞춤 빈칸
fn sub(da: [u8; 6], sa: [u8; 6], body: &[u8], pad: bool) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&da);
    v.extend_from_slice(&sa);
    v.extend_from_slice(&(body.len() as u16).to_be_bytes());
    v.extend_from_slice(body);
    if pad {
        while v.len() % 4 != 0 {
            v.push(0);
        }
    }
    v
}

fn ctx(bcq: bool, eapol_only: bool) -> RecCtx<'static> {
    RecCtx { mac: &MAC, bcq, eapol_only, hw_sub: false }
}

fn recs(o: &RecOut, out: &[u8]) -> Vec<Vec<u8>> {
    Recs(&out[..o.bytes]).map(|r| r.to_vec()).collect()
}

#[test]
fn single_msdu_becomes_one_ethernet_record() {
    let mut out = [0u8; REC_BYTES];
    let h = hdr(MAC, [9; 6]);
    let pl = llc([0x08, 0x00], &[1, 2, 3]);
    let o = build_records(&h, &pl, false, &ctx(false, false), &mut out);
    assert_eq!((o.frames, o.bad), (1, 0));
    let r = recs(&o, &out);
    assert_eq!(r.len(), 1);
    assert_eq!(&r[0][..6], &MAC);
    assert_eq!(&r[0][6..12], &[9; 6]);
    assert_eq!(&r[0][12..], &[8, 0, 1, 2, 3]);
    // 거절: 짧음 · LLC 아님 · 모르는 종류 · 내가 보낸 것(SA) · EAPOL 만 허용 중에 IP
    for (pl, sa, eo) in [(llc([8, 0], &[])[..7].to_vec(), [9u8; 6], false), (std::vec![0xAB; 20], [9; 6], false), (llc([0x86, 0xDD], &[1]), [9; 6], false), (llc([8, 0], &[1]), MAC, false), (llc([8, 0], &[1]), [9; 6], true)] {
        let o = build_records(&hdr(MAC, sa), &pl, false, &ctx(false, eo), &mut out);
        assert_eq!((o.frames, o.bytes, o.bad), (0, 0, 1));
    }
    let o = build_records(&hdr(MAC, [9; 6]), &llc([0x88, 0x8E], &[1]), false, &ctx(false, true), &mut out);
    assert_eq!(o.frames, 1, "EAPOL 은 허용");
    // 이더넷 한도(1536)를 넘는 본문은 버림
    let big = llc([8, 0], &std::vec![0u8; ETH_MAX]);
    let o = build_records(&hdr(MAC, [9; 6]), &big, false, &ctx(false, false), &mut out);
    assert_eq!((o.frames, o.bad), (0, 1));
    assert_eq!(build_records(&h[..21], &pl, false, &ctx(false, false), &mut out).bad, 1, "머리가 짧음");
}

#[test]
fn software_amsdu_splits_with_padding() {
    let mut out = [0u8; REC_BYTES];
    let h = hdr(MAC, [9; 6]);
    let s1 = sub(MAC, [0x10; 6], &llc([8, 0], &[0xA1; 5]), true);
    let s2 = sub(MAC, [0x20; 6], &llc([8, 6], &[0xB2; 7]), true);
    let s3 = sub(MAC, [0x30; 6], &llc([8, 0], &[0xC3; 2]), false); // 마지막은 빈칸 없음
    let mut body = s1.clone();
    body.extend_from_slice(&s2);
    body.extend_from_slice(&s3);
    assert!(s1.len().is_multiple_of(4) && s1.len() > 14 + 13, "빈칸 검증");
    let o = build_records(&h, &body, true, &ctx(false, false), &mut out);
    assert_eq!((o.frames, o.bad), (3, 0));
    let r = recs(&o, &out);
    assert_eq!(&r[0][6..12], &[0x10; 6]);
    assert_eq!(&r[0][14..], &[0xA1; 5]);
    assert_eq!(&r[1][6..12], &[0x20; 6]);
    assert_eq!(&r[1][12..14], &[8, 6]);
    assert_eq!(&r[1][14..], &[0xB2; 7]);
    assert_eq!(&r[2][6..12], &[0x30; 6]);
    assert_eq!(&r[2][14..], &[0xC3; 2]);
    // 서브프레임 하나라도 DA 가 남(유니캐스트)이면 A-MSDU 전체를 버림, 멀티캐스트는 그룹 키가 있을 때만 통과
    let mut b = sub([0x02, 9, 9, 9, 9, 9], [0x10; 6], &llc([8, 0], &[1; 4]), true);
    b.extend_from_slice(&sub([0xFF; 6], [0x20; 6], &llc([8, 6], &[2; 4]), true));
    b.extend_from_slice(&sub(MAC, [0x30; 6], &llc([8, 0], &[3; 4]), false));
    let o = build_records(&h, &b, true, &ctx(false, false), &mut out);
    assert_eq!((o.bytes, o.frames, o.bad), (0, 0, 1));
    let mut b2 = sub(MAC, [0x10; 6], &llc([8, 0], &[1; 4]), true);
    b2.extend_from_slice(&sub([0xFF; 6], [0x20; 6], &llc([8, 6], &[2; 4]), true));
    b2.extend_from_slice(&sub(MAC, [0x30; 6], &llc([8, 0], &[3; 4]), false));
    assert_eq!(build_records(&h, &b2, true, &ctx(false, false), &mut out).frames, 0, "그룹 키 없이 멀티캐스트");
    assert_eq!(build_records(&h, &b2, true, &ctx(true, false), &mut out).frames, 3);
    // SA 가 멀티캐스트이거나 내 주소인 서브프레임은 버림
    let mut b = sub(MAC, [0x01, 0, 0, 0, 0, 1], &llc([8, 0], &[1; 4]), true);
    b.extend_from_slice(&sub(MAC, MAC, &llc([8, 0], &[1; 4]), false));
    let o = build_records(&h, &b, true, &ctx(false, false), &mut out);
    assert_eq!((o.frames, o.bad), (0, 1));
}

#[test]
fn software_amsdu_hostile_inputs() {
    let mut out = [0u8; REC_BYTES];
    let h = hdr(MAC, [9; 6]);
    // 길이가 프레임 밖 → A-MSDU 전체를 버림 (앞의 정상 서브프레임도 내보내지 않음)
    let mut b = sub(MAC, [0x10; 6], &llc([8, 0], &[1; 5]), true);
    let mut bad = sub(MAC, [0x20; 6], &llc([8, 0], &[2; 5]), false);
    bad[12] = 0x7F;
    bad[13] = 0xFF;
    b.extend_from_slice(&bad);
    let o = build_records(&h, &b, true, &ctx(false, false), &mut out);
    assert_eq!((o.bytes, o.frames, o.bad), (0, 0, 1));
    // 길이 0 / 8 미만: 하나만 나빠도 전체 버림
    let mut b = sub(MAC, [0x10; 6], &[], true);
    b.extend_from_slice(&sub(MAC, [0x10; 6], &[1, 2, 3], true));
    b.extend_from_slice(&sub(MAC, [0x20; 6], &llc([8, 0], &[7; 3]), false));
    let o = build_records(&h, &b, true, &ctx(false, false), &mut out);
    assert_eq!((o.bytes, o.frames, o.bad), (0, 0, 1));
    // 나쁜 서브프레임이 맨 뒤여도 앞의 정상 서브프레임은 나가지 않는다
    let mut b = sub(MAC, [0x10; 6], &llc([8, 0], &[1; 5]), true);
    b.extend_from_slice(&sub(MAC, [0x20; 6], &llc([0x86, 0xDD], &[2; 5]), false));
    assert_eq!(build_records(&h, &b, true, &ctx(false, false), &mut out).bytes, 0, "모르는 종류 하나로 전체 버림");
    // 길이 필드가 정확히 남은 만큼(경계) / 하나 더(밖)
    let body = llc([8, 0], &[5; 4]);
    let s = sub(MAC, [0x10; 6], &body, false);
    assert_eq!(build_records(&h, &s, true, &ctx(false, false), &mut out).frames, 1);
    assert_eq!(build_records(&h, &s[..s.len() - 1], true, &ctx(false, false), &mut out).frames, 0);
    // 14 바이트 미만 조각 · 빈 본문
    for n in 0..14 {
        let o = build_records(&h, &std::vec![0u8; n], true, &ctx(false, false), &mut out);
        assert_eq!((o.bytes, o.frames), (0, 0), "{n}");
    }
    // FragAttacks: DA 자리에 RFC1042 머리 → 통째로 버림 (앞서 나온 정상 서브프레임도 내보내지 않음). AARP·IPX 길이면 예외
    let mut b = sub(MAC, [0x10; 6], &llc([8, 0], &[1; 5]), true);
    b.extend_from_slice(&sub([0xAA, 0xAA, 3, 0, 0, 0], [0x20; 6], &llc([8, 0], &[2; 5]), false));
    let o = build_records(&h, &b, true, &ctx(false, false), &mut out);
    assert_eq!((o.bytes, o.frames, o.bad), (0, 0, 1));
    let b = sub([0xAA, 0xAA, 3, 0, 0, 0xF8], [0x20; 6], &llc([8, 0], &[2; 5]), false);
    assert_eq!(build_records(&h, &b, true, &ctx(false, false), &mut out).bytes, 0, "bridge-tunnel");
    // 길이 칸이 0x80F3(AARP): 예외 — DA 가 우리 것이 아니라 서브프레임은 버려지지만 통째로 버리지는 않는다
    let mut s = sub([0xAA, 0xAA, 3, 0, 0, 0], [0x20; 6], &[], false);
    s[12] = 0x80;
    s[13] = 0xF3; // 길이가 프레임 밖이라 중단 (bad 1) — 패닉 없이
    let o = build_records(&h, &s, true, &ctx(false, false), &mut out);
    assert_eq!(o.frames, 0);
    // 작은 출력 자리: 넘치지 않고 그 서브프레임을 버림
    let mut tiny = [0u8; 20];
    let s = sub(MAC, [0x10; 6], &llc([8, 0], &[1; 30]), false);
    let o = build_records(&h, &s, true, &ctx(false, false), &mut tiny);
    assert_eq!((o.frames, o.bytes), (0, 0));
}

fn xorshift(s: &mut u64) -> u64 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    *s
}

#[test]
fn build_records_fuzz_never_panics_or_overflows() {
    let mut s = 0x1234_5678_9ABC_DEF1u64;
    let h = hdr(MAC, [9; 6]);
    let mut out = [0u8; REC_BYTES];
    for it in 0..4000 {
        let n = (xorshift(&mut s) % 2500) as usize;
        let mut pl: Vec<u8> = (0..n).map(|_| xorshift(&mut s) as u8).collect();
        // 구조를 일부 심는다: 그럴듯한 서브프레임 머리 (DA 는 우리 것)
        if it % 2 == 0 && n > 40 {
            pl[..6].copy_from_slice(&MAC);
            pl[12] = (xorshift(&mut s) % 4) as u8;
            pl[14..17].copy_from_slice(&[0xAA, 0xAA, 3]);
        }
        let amsdu = it % 3 != 0;
        let o = build_records(&h, &pl, amsdu, &ctx(it % 5 == 0, it % 7 == 0), &mut out);
        assert!(o.bytes <= out.len());
        let total: usize = Recs(&out[..o.bytes]).map(|r| r.len() + 2).sum();
        assert_eq!(total, o.bytes, "기록 모양이 안 어긋남");
        assert_eq!(Recs(&out[..o.bytes]).count(), usize::from(o.frames));
        assert!(Recs(&out[..o.bytes]).all(|r| (14..=ETH_MAX).contains(&r.len())));
    }
}

#[test]
fn recs_iterator_stops_on_malformed() {
    assert_eq!(Recs(&[]).count(), 0);
    assert_eq!(Recs(&[5]).count(), 0);
    assert_eq!(Recs(&[5, 0, 1, 2]).count(), 0, "길이가 남은 것보다 큼");
    assert_eq!(Recs(&[1, 0, 9, 0, 0]).count(), 2);
}

// ---------------------------------------------------------------- 재정렬
#[derive(Default)]
struct Col(Vec<Vec<u8>>);
impl Sink for Col {
    fn deliver(&mut self, recs: &[u8]) {
        self.0.push(recs.to_vec());
    }
}

/// 내용이 `[sn 낮은 바이트]` 인 기록 덩이
fn rec(tag: u8) -> Vec<u8> {
    let mut v = std::vec![14u8, 0];
    v.extend_from_slice(&[tag; 14]);
    v
}

fn tags(c: &Col) -> Vec<u8> {
    c.0.iter().map(|x| x[2]).collect()
}

const B: u8 = 3;

#[test]
fn in_order_frames_pass_straight_through() {
    let mut r = Reorder::new();
    let mut c = Col::default();
    for sn in 100u16..110 {
        let t = r.input(1000, Seq::new(B, sn, Some(sn + 1), false, false), &rec(sn as u8), &mut c);
        assert_eq!(t, Take::Delivered, "{sn}");
    }
    assert_eq!(tags(&c), (100u8..110).collect::<Vec<_>>());
    assert_eq!((r.stored(), r.head()), (0, 110));
}

#[test]
fn out_of_order_frames_are_held_then_released_in_order() {
    let mut r = Reorder::new();
    let mut c = Col::default();
    // 처음 프레임이 머리를 정한다 (10). 12, 13 이 먼저 오면 기다리고, 11 이 오면 한꺼번에
    assert_eq!(r.input(0, Seq::new(B, 10, None, false, false), &rec(10), &mut c), Take::Delivered);
    assert_eq!(r.input(1, Seq::new(B, 12, None, false, false), &rec(12), &mut c), Take::Stored);
    assert_eq!(r.input(2, Seq::new(B, 13, None, false, false), &rec(13), &mut c), Take::Stored);
    assert_eq!(tags(&c), [10]);
    assert_eq!(r.stored(), 2);
    assert_eq!(r.input(3, Seq::new(B, 11, None, false, false), &rec(11), &mut c), Take::Delivered, "빈 자리를 메우면 연속 구간이 한꺼번에");
    assert_eq!(tags(&c), [10, 11, 12, 13], "저장된 연속 구간이 순서대로 나감");
    assert_eq!(r.input(4, Seq::new(B, 14, None, false, false), &rec(14), &mut c), Take::Delivered);
    assert_eq!(tags(&c), [10, 11, 12, 13, 14]);
    assert_eq!(r.stored(), 0);
}

#[test]
fn nssn_releases_up_to_it_and_old_or_duplicate_are_dropped() {
    let mut r = Reorder::new();
    let mut c = Col::default();
    r.input(0, Seq::new(B, 0, None, false, false), &rec(0), &mut c); // 머리 → 1
    assert_eq!(r.input(0, Seq::new(B, 3, Some(1), false, false), &rec(3), &mut c), Take::Stored);
    assert_eq!(r.input(0, Seq::new(B, 5, Some(1), false, false), &rec(5), &mut c), Take::Stored);
    // NSSN 6: 구멍(1,2,4)을 건너뛰고 3, 5 가 나감
    assert_eq!(r.input(0, Seq::new(B, 6, Some(6), false, false), &rec(6), &mut c), Take::Delivered);
    assert_eq!(tags(&c), [0, 3, 5, 6]);
    assert_eq!(r.head(), 7, "NSSN 까지 머리가 가고 6 번도 연속이라 바로 나감");
    // 머리 뒤에 이미 지나간 번호는 버림
    assert_eq!(r.input(0, Seq::new(B, 2, Some(6), false, false), &rec(2), &mut c), Take::Dropped);
    // 하드웨어 표시: 오래됨(OLD_SN) · 중복(DUPLICATE)
    assert_eq!(r.input(0, Seq::new(B, 20, Some(20), true, false), &rec(20), &mut c), Take::Dropped);
    assert_eq!(r.input(0, Seq::new(B, 20, Some(20), false, true), &rec(20), &mut c), Take::Dropped);
    // 저장 중인 번호와 같은 번호가 또 오면 버림
    assert_eq!(r.input(0, Seq::new(B, 9, Some(6), false, false), &rec(9), &mut c), Take::Stored);
    assert_eq!(r.input(0, Seq::new(B, 9, Some(6), false, false), &rec(9), &mut c), Take::Dropped);
}

#[test]
fn invalid_or_other_baid_bypasses() {
    let mut r = Reorder::new();
    let mut c = Col::default();
    assert_eq!(r.input(0, Seq::new(INVALID_BAID, 1, Some(1), false, false), &rec(1), &mut c), Take::Bypass);
    assert_eq!(r.input(0, Seq::new(B, 1, None, false, false), &rec(1), &mut c), Take::Delivered);
    assert_eq!(r.input(0, Seq::new(B, 3, None, false, false), &rec(3), &mut c), Take::Stored);
    assert_eq!(r.input(0, Seq::new(B + 1, 7, None, false, false), &rec(7), &mut c), Take::Bypass, "저장 중에는 다른 BAID 를 안 다룸");
    assert!(c.0.len() == 1);
    // 처음 프레임이 OLD_SN 이면 세션을 시작하지 않고 바이패스 (리눅스: 첫 프레임이 OLD 면 그냥 통과)
    let mut r = Reorder::new();
    assert_eq!(r.input(0, Seq::new(B, 5, Some(5), true, false), &rec(5), &mut c), Take::Bypass);
    // 비어 있으면 다른 BAID 로 넘어간다
    let mut r = Reorder::new();
    assert_eq!(r.input(0, Seq::new(B, 1, None, false, false), &rec(1), &mut c), Take::Delivered);
    assert_eq!(r.input(0, Seq::new(B + 1, 50, None, false, false), &rec(50), &mut c), Take::Delivered);
    assert_eq!(r.head(), 51);
}

#[test]
fn empty_records_still_consume_their_sequence_number() {
    let mut r = Reorder::new();
    let mut c = Col::default();
    r.input(0, Seq::new(B, 0, None, false, false), &rec(0), &mut c);
    assert_eq!(r.input(0, Seq::new(B, 2, None, false, false), &rec(2), &mut c), Take::Stored);
    // 1 번은 풀고 보니 내보낼 게 없는 프레임 (A-MSDU 서브프레임이 다 걸러짐 등) — 구멍으로 남으면 안 됨
    assert_eq!(r.input(0, Seq::new(B, 1, None, false, false), &[], &mut c), Take::Delivered);
    assert_eq!(r.input(0, Seq::new(B, 3, None, false, false), &rec(3), &mut c), Take::Delivered);
    assert_eq!(tags(&c), [0, 2, 3]);
    // 저장된 빈 번호
    let mut r = Reorder::new();
    let mut c = Col::default();
    r.input(0, Seq::new(B, 0, None, false, false), &rec(0), &mut c);
    assert_eq!(r.input(0, Seq::new(B, 2, None, false, false), &[], &mut c), Take::Stored);
    assert_eq!(r.input(0, Seq::new(B, 3, None, false, false), &rec(3), &mut c), Take::Stored);
    assert_eq!(r.input(0, Seq::new(B, 1, None, false, false), &rec(1), &mut c), Take::Delivered);
    r.input(0, Seq::new(B, 4, None, false, false), &rec(4), &mut c);
    assert_eq!(tags(&c), [0, 1, 3, 4]);
}

#[test]
fn timeout_flushes_holes_in_order() {
    let mut r = Reorder::new();
    let mut c = Col::default();
    r.input(0, Seq::new(B, 0, None, false, false), &rec(0), &mut c);
    r.input(10, Seq::new(B, 5, None, false, false), &rec(5), &mut c);
    r.input(20, Seq::new(B, 3, None, false, false), &rec(3), &mut c);
    r.input(30, Seq::new(B, 7, None, false, false), &rec(7), &mut c);
    r.tick(10 + REORD_TIMEOUT_MS - 1, &mut c);
    assert_eq!(tags(&c), [0], "아직 시간 안 됨");
    r.tick(10 + REORD_TIMEOUT_MS, &mut c);
    assert_eq!(tags(&c), [0, 3, 5, 7], "구멍을 건너뛰고 번호 순서대로");
    assert_eq!((r.stored(), r.head()), (0, 8));
    assert_eq!(r.st.timeout_flush, 1);
    // 이후는 정상 진행
    assert_eq!(r.input(500, Seq::new(B, 8, None, false, false), &rec(8), &mut c), Take::Delivered);
    // 시계가 한 바퀴 돌아도 (u32 wrap) 시간 초과 계산은 안 깨진다
    let mut r = Reorder::new();
    let mut c = Col::default();
    r.input(u32::MAX - 10, Seq::new(B, 0, None, false, false), &rec(0), &mut c);
    r.input(u32::MAX - 5, Seq::new(B, 4, None, false, false), &rec(4), &mut c);
    r.tick(u32::MAX - 1, &mut c);
    assert_eq!(c.0.len(), 1);
    r.tick(100, &mut c);
    assert_eq!(tags(&c), [0, 4]);
}

#[test]
fn window_slides_when_a_far_ahead_number_arrives() {
    let mut r = Reorder::new();
    let mut c = Col::default();
    r.input(0, Seq::new(B, 0, None, false, false), &rec(0), &mut c);
    r.input(0, Seq::new(B, 2, None, false, false), &rec(2), &mut c);
    r.input(0, Seq::new(B, 40, None, false, false), &rec(40), &mut c);
    // 100 번: 윈도우(64)를 밀어야 한다 → head = 100-63 = 37. 37 앞의 저장분(2)은 내보내고, 40 은 남는다
    assert_eq!(r.input(0, Seq::new(B, 100, None, false, false), &rec(100), &mut c), Take::Stored);
    assert_eq!(tags(&c), [0, 2]);
    assert_eq!(r.head(), 37);
    assert_eq!(r.stored(), 2);
    assert_eq!(r.st.slid, 1);
    // 아주 먼 번호(2000 앞)도 한 걸음 안에 (최대 64 칸)
    r.input(0, Seq::new(B, 1500, None, false, false), &rec(77), &mut c);
    assert_eq!(tags(&c), [0, 2, 40, 100], "남은 저장분은 순서대로 모두 나감");
    // 2000 이상 뒤처진(= 아주 오래된) 번호는 오래된 것으로 버림
    assert_eq!(r.input(0, Seq::new(B, 50, None, false, false), &rec(50), &mut c), Take::Dropped);
}

#[test]
fn sequence_numbers_wrap_at_4096() {
    let mut r = Reorder::new();
    let mut c = Col::default();
    assert_eq!(r.input(0, Seq::new(B, 4094, None, false, false), &rec(1), &mut c), Take::Delivered);
    assert_eq!(r.input(0, Seq::new(B, 1, None, false, false), &rec(4), &mut c), Take::Stored, "4095 · 0 이 비었다");
    assert_eq!(r.input(0, Seq::new(B, 4095, None, false, false), &rec(2), &mut c), Take::Delivered);
    assert_eq!(r.input(0, Seq::new(B, 0, None, false, false), &rec(3), &mut c), Take::Delivered);
    assert_eq!(tags(&c), [1, 2, 3, 4]);
    assert_eq!(r.head(), 2);
    assert!(sn_less(4095, 1) && !sn_less(1, 4095) && !sn_less(5, 5) && sn_less(0, 2047) && !sn_less(0, 2049));
}

#[test]
fn pool_full_and_oversize_do_not_lose_order_or_memory() {
    let mut r = Reorder::new();
    let mut c = Col::default();
    r.input(0, Seq::new(B, 0, None, false, false), &rec(0), &mut c);
    // 1 번이 빠진 채 2.. 번을 17 개 → 저장 칸(16)이 차면 가장 앞을 내보낸다
    for sn in 2u16..19 {
        r.input(0, Seq::new(B, sn, None, false, false), &rec(sn as u8), &mut c);
    }
    assert!(r.stored() <= POOL, "저장 {}", r.stored());
    assert_eq!(r.st.pool_full, 1);
    let got = tags(&c);
    assert_eq!(got[0], 0);
    assert!(got.windows(2).all(|w| w[0] < w[1]), "내보낸 순서가 번호 순 {got:?}");
    // 칸보다 큰 덩이: 저장 안 하고 앞의 것을 비운 뒤 바로 내보냄
    let mut r = Reorder::new();
    let mut c = Col::default();
    r.input(0, Seq::new(B, 0, None, false, false), &rec(0), &mut c);
    r.input(0, Seq::new(B, 2, None, false, false), &rec(2), &mut c);
    let big = std::vec![9u8; POOL_BYTES + 1];
    assert_eq!(r.input(0, Seq::new(B, 4, None, false, false), &big, &mut c), Take::Delivered);
    assert_eq!(c.0.len(), 3);
    assert_eq!(c.0[1], rec(2));
    assert_eq!(c.0[2].len(), POOL_BYTES + 1);
    assert_eq!((r.st.oversize, r.head(), r.stored()), (1, 5, 0));
}

#[test]
fn many_holes_random_sequence_is_bounded_and_ordered() {
    // 구멍·중복·먼 번호·시간 초과가 마구 섞여도: 패닉 없음, 저장 ≤ 윈도우, 한 번에 내보내는 수 ≤ 64+, 같은 번호를 두 번 내보내지 않음
    for seed in 1..40u64 {
        let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut r = Reorder::new();
        let mut c = Col::default();
        let mut now = 0u32;
        let mut base = (xorshift(&mut s) % 4096) as u16;
        for _ in 0..3000 {
            now = now.wrapping_add((xorshift(&mut s) % 30) as u32);
            match xorshift(&mut s) % 10 {
                0 => r.tick(now, &mut c),
                k => {
                    let off = match k {
                        1 => (xorshift(&mut s) % 4096) as u16, // 아무 번호
                        2 | 3 => (xorshift(&mut s) % 200) as u16,
                        _ => (xorshift(&mut s) % 16) as u16,
                    };
                    let sn = base.wrapping_add(off) & 0xFFF;
                    let nssn = if xorshift(&mut s).is_multiple_of(4) { Some((sn + (xorshift(&mut s) % 100) as u16) & 0xFFF) } else { None };
                    let before = c.0.len();
                    let recs: Vec<u8> = match xorshift(&mut s) % 20 {
                        0 => Vec::new(),
                        1 => std::vec![1u8; POOL_BYTES + 5],
                        _ => rec(sn as u8),
                    };
                    r.input(now, Seq::new(B, sn, nssn, xorshift(&mut s).is_multiple_of(40), xorshift(&mut s).is_multiple_of(40)), &recs, &mut c);
                    assert!(c.0.len() - before <= WIN + 2, "한 번에 {} 개", c.0.len() - before);
                    if xorshift(&mut s).is_multiple_of(50) {
                        base = base.wrapping_add(300) & 0xFFF;
                    }
                }
            }
            assert!(r.stored() <= WIN);
        }
        // 마지막에 시간이 충분히 지나면 다 비워진다 (영영 막히지 않음)
        r.tick(now.wrapping_add(REORD_TIMEOUT_MS * 2), &mut c);
        assert_eq!(r.stored(), 0, "seed {seed}");
    }
}

#[test]
fn hardware_subframe_checks_da_and_sa() {
    let mut out = [0u8; REC_BYTES];
    let c = |bcq| RecCtx { mac: &MAC, bcq, eapol_only: false, hw_sub: true };
    let pl = llc([8, 0], &[1; 4]);
    // 내 주소 · 유니캐스트 SA → 통과
    assert_eq!(build_records(&hdr(MAC, [0x20; 6]), &pl, false, &c(false), &mut out).frames, 1);
    // 다른 사람 DA → 버림
    assert_eq!(build_records(&hdr([0x02, 9, 9, 9, 9, 9], [0x20; 6]), &pl, false, &c(false), &mut out).frames, 0);
    // 멀티캐스트 DA: 그룹 키가 있을 때만
    assert_eq!(build_records(&hdr([0xFF; 6], [0x20; 6]), &pl, false, &c(false), &mut out).frames, 0);
    assert_eq!(build_records(&hdr([0xFF; 6], [0x20; 6]), &pl, false, &c(true), &mut out).frames, 1);
    // SA 가 멀티캐스트 · 내 주소 → 버림
    assert_eq!(build_records(&hdr(MAC, [0x01, 2, 3, 4, 5, 6]), &pl, false, &c(false), &mut out).frames, 0);
    assert_eq!(build_records(&hdr(MAC, MAC), &pl, false, &c(false), &mut out).frames, 0);
}
