// made in Kim.T.W. 수정일 : 2026-12-19
//! 독립 점검 시험 (1219 점검): ① 원본 헤더 비트 위치로 파이썬이 만든 받기·보내기 꾸러미(`golden/audit_vectors.txt`,
//! `rust/tools/audit7610u/audit_7610u.py`)를 바이트 단위로 대조 ② 독립 구현 CCMP ③ 가짜 동글이 너그러웠던 곳(L2PAD·암호 오류 비트·TID 별 PN·
//! 관리 끝점 거절·보정 이상 응답·일부만 온 꾸러미)을 못되게 ④ 무작위로 망가뜨린 꾸러미 수천 개 — 죽거나 범위를 넘어 읽지 않고, 한 걸음이 길어지지 않는다.

use super::*;

const VEC: &str = include_str!("../../golden/audit_vectors.txt");

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn vec_lines(tag: &str) -> Vec<&'static str> {
    VEC.lines().filter(|l| l.starts_with(tag)).collect()
}

// ------------------------------------------------------------------ 1. 원본 비트 위치로 만든 값과 대조

#[test]
fn rx_packets_built_from_vendor_bit_positions_parse_exactly() {
    let ls = vec_lines("RX ");
    assert!(ls.len() >= 4);
    for l in ls {
        let parts: Vec<&str> = l.split(" | ").collect();
        let head: Vec<&str> = parts[0].split(' ').collect();
        let pk = unhex(head[2]);
        let n: usize = parts[1].parse().unwrap();
        let exp: Vec<&str> = parts[2].split(' ').collect();
        let (mut off, mut got) = (0usize, 0usize);
        while let Some(d) = frame::rx_next(&pk, &mut off).unwrap_or_else(|_| panic!("{}", head[1])) {
            let e = &exp[got * 5..got * 5 + 5];
            assert_eq!((u32::from(d.wcid), u32::from(d.mpdu_len), u32::from(d.rssi0)), (e[0].parse().unwrap(), e[1].parse().unwrap(), e[2].parse().unwrap()), "{}", head[1]);
            assert_eq!(d.l2pad(), e[3] == "1", "{}", head[1]);
            let want = unhex(e[4]);
            let mut have = pk[d.start..d.start + want.len() + if d.l2pad() { 2 } else { 0 }].to_vec();
            if d.l2pad() {
                // QoS 머리 26 바이트 바로 뒤의 빈칸 2 바이트를 뺀다
                assert_eq!(&have[26..28], &[0, 0]);
                have.drain(26..28);
            }
            assert_eq!(have, want, "{} 프레임 바이트", head[1]);
            got += 1;
        }
        assert_eq!((got, off), (n, pk.len()), "{}", head[1]);
    }
}

#[test]
fn tx_packets_match_bytes_built_from_vendor_bit_positions() {
    let ls = vec_lines("TX ");
    assert!(ls.len() >= 6);
    for l in ls {
        let f: Vec<&str> = l.split(' ').collect();
        let (fr, qsel, ack, phy, mcs, want) = (unhex(f[1]), f[2].parse::<u8>().unwrap(), f[3] == "1", f[4].parse::<u8>().unwrap(), f[5].parse::<u8>().unwrap(), unhex(f[6]));
        let mut out = [0u8; 2400];
        let n = frame::pack_tx(&mut out, &fr, qsel, true, (phy, mcs), 0xFF, ack);
        assert_eq!(&out[..n], &want[..], "프레임 {} 바이트 qsel={qsel} ack={ack}", fr.len());
        // 4 바이트 맞춤 + 끝 0 넷 (리눅스 mt76x02u_skb_dma_info 와 같은 계산)
        assert_eq!(n, 4 + (20 + fr.len()).next_multiple_of(4) + 4);
    }
}

#[test]
fn ccmp_equals_independent_python_openssl_implementation() {
    let ls = vec_lines("CCMP ");
    assert!(ls.len() >= 6);
    for l in ls {
        let f: Vec<&str> = l.split(' ').collect();
        let tk: [u8; 16] = unhex(f[1]).try_into().unwrap();
        let (hdr, pn, pt, want) = (unhex(f[2]), unhex(f[3]), unhex(f[4]), unhex(f[5]));
        let a = Aes128::new(&tk);
        let pn6: [u8; 6] = pn.try_into().unwrap();
        let mut out = vec![0u8; pt.len() + 16];
        let n = wpa::ccmp_encrypt(&a, &hdr, &pn6, 0, &pt, &mut out);
        assert_eq!(&out[..n], &want[..], "hdr {} 바이트 본문 {}", hdr.len(), pt.len());
        let mut back = vec![0u8; want.len()];
        let (m, pn2) = wpa::ccmp_decrypt(&a, &hdr, &want, &mut back).expect("복호");
        assert_eq!((&back[..m], pn2), (&pt[..], pn6));
        // 머리의 재전송·전력 관리·추가 자료 비트는 AAD 에서 가려진다 (복호가 되어야 함), 주소 한 비트는 안 가려져 실패해야 함
        let mut h2 = hdr.clone();
        h2[1] |= 0x38;
        assert!(wpa::ccmp_decrypt(&a, &h2, &want, &mut back).is_some());
        h2[5] ^= 1;
        assert!(wpa::ccmp_decrypt(&a, &h2, &want, &mut back).is_none());
        // 순번 칸(머리 22..24 의 위 12 비트)은 가려진다
        let mut h3 = hdr.clone();
        h3[22] = (h3[22] & 0x0F) | 0xA0;
        h3[23] ^= 0x77;
        if hdr.len() == 24 || hdr[0] & 0x80 != 0 {
            assert!(wpa::ccmp_decrypt(&a, &h3, &want, &mut back).is_some(), "순번 칸은 AAD 에서 0");
        }
    }
}

// ------------------------------------------------------------------ 2. 가짜 동글이 너그러웠던 곳

/// 연결·키까지 된 링크. 쌍 키 = [7; 16]
fn linked() -> Rig {
    let mut r = Rig::new(b"password!");
    connect(&mut r);
    assert_eq!(r.link.assoc_state().0, AS_DONE, "{}", r.logs());
    assert!(r.link.install_key(&KeyC { pairwise: 1, idx: 0, len: 16, cipher_ccmp: 1, peer: AP_MAC, _pad: [0; 2], key: [7; 32] }));
    r.link.port_open(true);
    drain(&mut r);
    r
}

fn drain(r: &mut Rig) -> Vec<Vec<u8>> {
    // 받기는 부름 한 번에 꾸러미 하나
    for _ in 0..8 {
        r.tick(1);
    }
    let mut v = Vec::new();
    let mut b = [0u8; 1600];
    let mut n = r.link.rx_eth(&mut b);
    while n > 0 {
        v.push(b[..n].to_vec());
        n = r.link.rx_eth(&mut b);
    }
    v
}

fn qos_ccmp(tid: u8, pn: u64, payload: &[u8]) -> Vec<u8> {
    let mut h = vec![0x88u8, 0x42, 0, 0];
    h.extend_from_slice(&STA);
    h.extend_from_slice(&AP_MAC);
    h.extend_from_slice(&src_of_ap());
    h.extend_from_slice(&[0, 0, tid, 0]);
    let p6 = pn.to_le_bytes();
    let pn6 = [p6[0], p6[1], p6[2], p6[3], p6[4], p6[5]];
    let k = Aes128::new(&[7; 16]);
    let mut out = vec![0u8; payload.len() + 16];
    let n = wpa::ccmp_encrypt(&k, &h, &pn6, 0, payload, &mut out);
    h.extend_from_slice(&out[..n]);
    h
}

fn inject(r: &mut Rig, frame: &[u8], info: u32) {
    let mut b = vec![0u8; frame.len() + 80];
    let n = frame::pack_rx(&mut b, frame, 0xC0, info);
    assert!(n > 0);
    r.bus.rx.push_back(b[..n].to_vec());
}

#[test]
fn qos_data_with_l2pad_is_decrypted_with_all_bytes() {
    // 칩이 QoS 머리(26) 뒤에 빈칸 2 바이트를 끼우고 MPDU 길이에는 넣지 않는다 (원본 RXWI 주석 · 리눅스 mt76x02_remove_hdr_pad)
    let mut r = linked();
    let pl = llc([0x08, 0x00], b"hello-qos-with-pad");
    let f = qos_ccmp(0, 5, &pl);
    inject(&mut r, &f, frame::RXINFO_L2PAD);
    let got = drain(&mut r);
    assert_eq!(got.len(), 1, "{}\n{:?}", r.logs(), r.link.stats);
    assert_eq!(&got[0][14..], b"hello-qos-with-pad");
    assert_eq!(r.link.stats.rx_dec_fail, 0);
    // 같은 프레임을 빈칸 없이(비트 없음) 줘도 같은 결과
    let f2 = qos_ccmp(0, 6, &pl);
    inject(&mut r, &f2, 0);
    assert_eq!(drain(&mut r).len(), 1);
}

#[test]
fn replay_counter_is_kept_per_tid() {
    let mut r = linked();
    let pl = llc([0x08, 0x00], b"x");
    inject(&mut r, &qos_ccmp(0, 10, &pl), 0);
    inject(&mut r, &qos_ccmp(6, 3, &pl), 0); // 다른 TID 는 따로 센다
    assert_eq!(drain(&mut r).len(), 2, "{:?}", r.link.stats);
    inject(&mut r, &qos_ccmp(0, 10, &pl), 0); // 같은 TID 의 다시 보냄은 버림
    inject(&mut r, &qos_ccmp(6, 3, &pl), 0);
    inject(&mut r, &qos_ccmp(6, 4, &pl), 0);
    assert_eq!(drain(&mut r).len(), 1);
    assert_eq!(r.link.stats.rx_replay, 2);
}

#[test]
fn cipher_error_bit_without_chip_decrypt_does_not_hide_beacons() {
    // 칩이 풀어 보지 않았으면 암호 오류 비트는 믿지 않는다. 풀어 본 것(Decrypted)의 오류만 버린다
    let mut r = Rig::new(b"password!");
    r.boot();
    assert!(r.link.scan_start(true));
    let mut f = mgmt_hdr(8, &[0xFF; 6], &AP_MAC, &AP_MAC);
    f.extend_from_slice(&beacon_body(SSID, 1, None));
    inject(&mut r, &f, frame::RXINFO_CIPHER_ERR);
    r.until(300, |r| r.link.stats.rx_pkts >= 1);
    assert_eq!(r.link.stats.rx_drop_crc, 0);
    assert!(find_ap(&r, SSID).is_some());
    let mut g = mgmt_hdr(8, &[0xFF; 6], &OTHER_MAC, &OTHER_MAC);
    g.extend_from_slice(&beacon_body(b"Decrypted", 1, None));
    inject(&mut r, &g, frame::RXINFO_CIPHER_ERR | frame::RXINFO_DECRYPTED);
    r.until(300, |r| r.link.stats.rx_drop_crc >= 1);
    assert!(find_ap(&r, b"Decrypted").is_none());
    assert!(r.logs().contains("MT76U.rx hwdec info="), "{}", r.logs());
}

#[test]
fn partial_aggregate_keeps_the_good_frame_and_counts_the_cut_one() {
    let mut r = Rig::new(b"password!");
    r.boot();
    assert!(r.link.scan_start(true));
    let mut f = mgmt_hdr(8, &[0xFF; 6], &AP_MAC, &AP_MAC);
    f.extend_from_slice(&beacon_body(SSID, 1, None));
    let mut b = vec![0u8; 300];
    let n = frame::pack_rx(&mut b, &f, 0xC8, 0);
    let mut two = b[..n].to_vec();
    two.extend_from_slice(&b[..n - 9]); // 두 번째는 잘림
    r.bus.rx.push_back(two);
    r.until(300, |r| r.link.stats.rx_bad >= 1);
    assert!(find_ap(&r, SSID).is_some());
    assert!(r.link.stats.rx_bad >= 1 && r.link.failed().is_none());
}

#[test]
fn rx_next_never_points_outside_the_buffer() {
    let mut seed = 0x1234_5678u32;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    for len in 0..140usize {
        for round in 0..300 {
            let mut b = vec![0u8; len];
            for x in b.iter_mut() {
                *x = rnd() as u8;
            }
            if round % 3 == 0 && len >= 12 {
                // 그럴싸한 머리: dma_len 은 4 의 배수, 프레임 길이도 맞춤
                let d = (len.saturating_sub(4) & !3) as u16;
                b[..2].copy_from_slice(&d.to_le_bytes());
                b[2] = 0;
                b[3] = 0;
                b[8..12].copy_from_slice(&(((rnd() % 140) & 0x3FFF) << 16).to_le_bytes());
            }
            let mut off = 0usize;
            let mut guard = 0;
            while let Ok(Some(d)) = frame::rx_next(&b, &mut off) {
                let pad = if d.l2pad() { 2 } else { 0 };
                assert!(d.start + usize::from(d.mpdu_len) + pad <= b.len(), "len={len} off={off} d={d:?}");
                assert!(off <= b.len());
                guard += 1;
                assert!(guard <= len / 36 + 1, "진행이 없다");
            }
        }
    }
}

// ------------------------------------------------------------------ 3. 못된 동글·공유기

#[test]
fn host_that_forbids_the_management_endpoint_falls_back_without_failing() {
    // 진짜 호스트(io-usb wifipipe)는 보내기 끝점 둘(명령·BE)만 연다: 논리 5 는 -2 로 거절된다
    let mut r = Rig::new(b"password!");
    r.bus.h.forbid_ep5 = true;
    connect(&mut r);
    assert_eq!(r.link.assoc_state(), (AS_DONE, 0), "{}", r.logs());
    assert!(r.link.failed().is_none());
    assert!(r.bus.violations.is_empty(), "{:?}", r.bus.violations);
    assert!(r.bus.tx_data.iter().all(|(ep, _)| *ep == 1));
    // v5: 거절될 끝점 5 는 처음부터 건드리지 않고, 로그에 끝점·시도가 남는다
    assert_eq!(r.bus.ep5_tries, 0);
    let l = r.logs();
    assert!(l.contains("MT76U.assoc auth tx try=1 ep=1 q=2 ok=1") && l.contains("MT76U.assoc req tx try=1 ep=1 q=2 ok=1"), "{l}");
    assert!(r.link.stats.tx_mgmt_ok >= 2 && r.link.stats.tx_mgmt_ok == r.link.stats.mgmt_tx);
}

#[test]
fn bulk_out_stall_fails_cleanly_and_each_step_stays_short() {
    let mut r = Rig::new(b"password!");
    r.boot();
    r.bus.h.tx_err = Some(-0x106);
    assert!(r.link.scan_start(false));
    let mut worst = 0;
    for _ in 0..400 {
        let t0 = r.bus.now + 5;
        r.tick(5);
        worst = worst.max(r.bus.now - t0);
        if r.link.failed().is_some() {
            break;
        }
    }
    assert_eq!(r.link.failed(), Some(F_TX_BULK), "{}", r.logs());
    assert!(r.logs().contains("(stall)"), "{}", r.logs());
    assert!(worst <= 60, "한 걸음이 {worst} ms 걸림");
    let c = r.bus.ctl_n;
    r.tick(50);
    assert_eq!(r.bus.ctl_n, c, "죽은 뒤엔 요청 없음");
}

#[test]
fn unplug_during_auth_ends_with_clean_failure() {
    let mut r = Rig::new(b"password!");
    r.boot();
    r.bus.air.behave = Behave::AuthSilent;
    r.scan(false);
    let ap = find_ap(&r, SSID).unwrap();
    assert!(r.link.assoc_start(&ap, SSID));
    r.until(2_000, |r| r.bus.air.mgmt_seen.contains(&0xB0));
    r.bus.unplugged = true;
    r.until(3_000, |r| r.link.failed().is_some());
    assert!(r.link.failed().is_some(), "{}", r.logs());
    assert_eq!(r.link.assoc_state(), (AS_FAILED, AC_DEAD), "{}", r.logs());
    assert!(r.bus.max_bulk <= 16);
}

#[test]
fn lost_auth_and_assoc_frames_are_retried_and_late_answers_are_harmless() {
    // 공중에서 인증 요청 둘, 결합 요청 하나를 잃음 → 셋째·둘째에서 성공
    let mut r = Rig::new(b"password!");
    r.boot();
    r.scan(false);
    let ap = find_ap(&r, SSID).unwrap();
    r.bus.air.behave = Behave::AuthSilent;
    assert!(r.link.assoc_start(&ap, SSID));
    r.until(3_000, |r| r.bus.air.mgmt_seen.iter().filter(|&&x| x == 0xB0).count() >= 2);
    r.bus.air.behave = Behave::AssocSilent; // 인증만 답함
    r.until(3_000, |r| r.bus.air.mgmt_seen.iter().filter(|&&x| x == 0x00).count() >= 1);
    r.bus.air.behave = Behave::Normal;
    r.until(5_000, |r| r.link.assoc_state().0 != drvabi::AS_WORKING);
    assert_eq!(r.link.assoc_state(), (AS_DONE, 0), "{}", r.logs());
    assert!(r.logs().contains("MT76U.assoc auth tx try=3") && r.logs().contains("MT76U.assoc req tx try=2"), "{}", r.logs());

    // 끝내 못 한 뒤에 늦게 온 답은 상태를 바꾸지 않는다
    let mut r = Rig::new(b"password!");
    r.boot();
    r.bus.air.behave = Behave::AuthSilent;
    r.scan(false);
    let ap = find_ap(&r, SSID).unwrap();
    assert!(r.link.assoc_start(&ap, SSID));
    r.until(5_000, |r| r.link.assoc_state().0 == AS_FAILED);
    let mut late = mgmt_hdr(11, &STA, &AP_MAC, &AP_MAC);
    late.extend_from_slice(&[0, 0, 2, 0, 0, 0]);
    inject(&mut r, &late, 0);
    let mut late2 = mgmt_hdr(1, &STA, &AP_MAC, &AP_MAC);
    late2.extend_from_slice(&[0x11, 4, 0, 0, 1, 0xC0]);
    inject(&mut r, &late2, 0);
    r.tick(20);
    assert_eq!(r.link.assoc_state(), (AS_FAILED, AC_AUTH_TIMEOUT));
    assert!(!r.link.is_linked());
}

#[test]
fn wrong_sequence_calibration_reply_counts_as_no_answer() {
    let mut r = Rig::new(b"password!");
    r.bus.h.cal_wrong_seq = true;
    let t = r.until(60_000, |r| r.link.booted() || r.link.failed().is_some());
    assert!(r.link.booted(), "{}", r.logs());
    assert!(!r.link.cal_ok() && t < 6_000, "{t} ms");
    assert!(r.logs().contains("cal=timeout"));
}

#[test]
fn usb_error_on_the_command_response_endpoint_fails_the_boot_cleanly() {
    let mut r = Rig::new(b"password!");
    r.bus.h.resp_err = Some(-0x106);
    r.until(10_000, |r| r.link.failed().is_some() || r.link.booted());
    assert_eq!(r.link.failed(), Some(91), "{}", r.logs());
    assert!(r.logs().contains("MT76U.s3fail code=91"), "{}", r.logs());
    assert!(r.logs().iter_lines_ok());
}

trait LinesOk {
    fn iter_lines_ok(&self) -> bool;
}
impl LinesOk for String {
    fn iter_lines_ok(&self) -> bool {
        self.lines().all(|l| l.len() <= LOG_MAX && l.is_ascii())
    }
}

#[test]
fn random_garbage_and_mutated_packets_never_kill_or_stall_the_link() {
    let mut seed = 0xC0FF_EE11u32;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    // 연결된 상태에서 (데이터 경로 포함) 좋은 꾸러미를 섞어 가며 망가뜨린다
    let mut r = linked();
    let pl = llc([0x08, 0x00], b"fuzz-seed-payload");
    let mut good = 0u32;
    let mut worst = 0u32;
    for i in 0..4000u32 {
        let mut b;
        match rnd() % 4 {
            0 => {
                b = vec![0u8; (rnd() % 200) as usize];
                for x in b.iter_mut() {
                    *x = rnd() as u8;
                }
            }
            1 => {
                let f = qos_ccmp((rnd() % 16) as u8, 1000 + u64::from(i), &pl);
                b = vec![0u8; f.len() + 80];
                let n = frame::pack_rx(&mut b, &f, rnd() as u8, rnd() & 0x0F0F_FFFF);
                b.truncate(n);
                good += 1;
            }
            2 => {
                // 임의 머리 + 임의 길이의 프레임
                let mut f = vec![0u8; 10 + (rnd() % 120) as usize];
                for x in f.iter_mut() {
                    *x = rnd() as u8;
                }
                b = vec![0u8; f.len() + 80];
                let n = frame::pack_rx(&mut b, &f, 0xC0, rnd() & 0x0F0F_FFFF);
                b.truncate(n);
            }
            _ => {
                let f = qos_ccmp(0, 5000 + u64::from(i), &pl);
                b = vec![0u8; f.len() + 80];
                let n = frame::pack_rx(&mut b, &f, 0xC0, 0);
                b.truncate(n);
                for _ in 0..(1 + rnd() % 6) {
                    let k = (rnd() as usize) % b.len();
                    b[k] ^= 1 << (rnd() % 8);
                }
                if rnd() % 3 == 0 {
                    b.truncate((rnd() as usize) % (b.len() + 1));
                }
            }
        }
        r.bus.rx.push_back(b);
        let t0 = r.bus.now + 1;
        r.tick(1);
        worst = worst.max(r.bus.now - t0);
        let mut buf = [0u8; 1600];
        while r.link.rx_eth(&mut buf) > 0 {}
        if i % 500 == 0 {
            // 가끔 연결 상태가 무너지는 것(끊김 알림)은 허용 — 단 장치가 죽지는 않는다
            assert!(r.link.failed().is_none(), "{i}: {}", r.logs());
        }
    }
    assert!(good > 500);
    assert!(r.link.failed().is_none(), "{}", r.logs());
    assert!(worst <= 60, "한 걸음 {worst} ms");
    assert!(r.bus.max_bulk <= 16);
    // 같은 짓을 훑는 중(관리 프레임 파서)에도
    let mut r = Rig::new(b"password!");
    r.boot();
    assert!(r.link.scan_start(true));
    for _ in 0..3000 {
        let mut f = vec![0u8; 10 + (rnd() % 200) as usize];
        for x in f.iter_mut() {
            *x = rnd() as u8;
        }
        if rnd() % 2 == 0 {
            f[0] = if rnd() % 2 == 0 { 0x80 } else { 0x50 };
        }
        let mut b = vec![0u8; f.len() + 80];
        let n = frame::pack_rx(&mut b, &f, 0xC0, 0);
        b.truncate(n);
        r.bus.rx.push_back(b);
        r.tick(1);
    }
    assert!(r.link.failed().is_none(), "{}", r.logs());
}

#[test]
fn long_pause_between_host_polls_is_noted_in_the_log() {
    // 호스트가 오래 안 부르면(진짜 부팅 때 터치패드 검사 등) 받기 큐가 넘칠 수 있다 → 틈을 로그에 남겨 원인을 가린다
    let mut r = Rig::new(b"password!");
    connect(&mut r);
    r.tick(20);
    r.bus.now += 700;
    r.tick(20);
    r.tick(20);
    let l = r.logs();
    assert!(l.contains("MT76U.gap 7") && l.contains("ms between polls"), "{l}");
    assert!(l.lines().all(|x| x.len() <= 108), "{l}");
    assert!(r.link.stats.rx_pkts > 0);
}
