// made in Kim.T.W. 수정일 : 2026-12-19
//! 9000(AC9260) 블록 **독립 대조** 시험. 가짜 칩은 이 드라이버가 이해한 대로만 답하므로 "서로 같은 해석"만 증명한다.
//! 여기서는 드라이버 소스를 보지 않고 리눅스 헤더(`fw/api/*.h`)에서 `rust/tools/audit9260/gen_golden.py` 로 뽑은 표
//! (`iwl9_golden.rs`)와, 진짜 9000-pu-b0-jf-b0-46 · 9260-th-b0-jf-b0-46 펌웨어의 TLV(api · capa · 명령 판 표)에 대고 다음을 확인한다.
//! 확인하는 것: 명령·알림 번호, 명령 크기와 칸마다의 위치·값(나머지 칸은 0), 펌웨어 능력과 드라이버가 가정한 갈래,
//! 진짜 펌웨어 파일로 켜기 → 스캔 → 접속을 돌려 보낸 명령 크기 대장, 못된 칩(응답 없음·실패·중복·잡음), WPA2 값과 CCMP 의 nonce·AAD.
//! 가짜 칩 한계 목록은 `docs/드라이버 설계방안/Intel8000.md` 의 "독립 검증" 절.

use super::*;
use crate::iwl9_golden as g;
use crate::wpa_golden as wg;

fn u16at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn w16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn w32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn w64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}
fn e(n: u64) -> u32 {
    n as u32
}
fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}
fn hx(b: &[u8]) -> String {
    b.iter().map(|x| std::format!("{x:02x}")).collect()
}
/// 같은 길이의 두 덩이가 다르면 처음 다른 자리를 알려 준다 (표 이름으로 칸을 찾기 쉽게)
fn same(what: &str, got: &[u8], exp: &[u8]) {
    assert_eq!(got.len(), exp.len(), "{what}: 크기 {} ≠ 리눅스 {}", got.len(), exp.len());
    if let Some(i) = (0..got.len()).find(|&i| got[i] != exp[i]) {
        panic!("{what}: 바이트 {i} 가 다르다 — 드라이버 {:#04x}, 리눅스 기대 {:#04x}\n드라이버 {:02x?}\n기대     {:02x?}", got[i], exp[i], got, exp);
    }
}

// ---------------------------------------------------------------- 1. 번호
#[test]
fn command_and_notification_ids_equal_linux() {
    let wide = |grp: u64, id: u32| (grp << 8 | u64::from(id)) as u16;
    // 묶음 1(IWL_ALWAYS_LONG_GROUP) 으로 보내는 스캔 명령
    assert_eq!(g::E_IWL_ALWAYS_LONG_GROUP, 1);
    assert_eq!(k::C_SCAN_CFG, wide(1, g::L_ID_SCAN_CFG_CMD));
    assert_eq!(k::C_SCAN_REQ_UMAC, wide(1, g::L_ID_SCAN_REQ_UMAC));
    assert_eq!(k::C_SCAN_ABORT_UMAC, wide(1, g::L_ID_SCAN_ABORT_UMAC));
    for (n, ours, lin) in [
        ("MAC_CONTEXT", k::C_MAC_CONTEXT, g::L_ID_MAC_CONTEXT_CMD),
        ("PHY_CONTEXT", k::C_PHY_CONTEXT, g::L_ID_PHY_CONTEXT_CMD),
        ("BINDING", k::C_BINDING, g::L_ID_BINDING_CONTEXT_CMD),
        ("ADD_STA", k::C_ADD_STA, g::L_ID_ADD_STA),
        ("REMOVE_STA", k::C_REMOVE_STA, g::L_ID_REMOVE_STA),
        ("SCD_QUEUE_CFG", k::C_SCD_QUEUE_CFG, g::L_ID_SCD_QUEUE_CFG),
        ("TXPATH_FLUSH", k::C_TXPATH_FLUSH, g::L_ID_TXPATH_FLUSH),
        ("TIME_EVENT", k::C_TIME_EVENT, g::L_ID_TIME_EVENT_CMD),
        ("TIME_QUOTA", k::C_TIME_QUOTA, g::L_ID_TIME_QUOTA_CMD),
        ("MAC_PM_POWER", k::C_MAC_PM_POWER, g::L_ID_MAC_PM_POWER_TABLE),
        ("MCC_UPDATE", k::C_MCC_UPDATE, g::L_ID_MCC_UPDATE_CMD),
    ] {
        assert_eq!(u32::from(ours), lin, "{n}");
    }
    for (n, ours, lin) in [
        ("TX", k::N_TX, g::L_ID_TX_CMD),
        ("TIME_EVENT", k::N_TIME_EVENT, g::L_ID_TIME_EVENT_NOTIFICATION),
        ("SCAN_COMPLETE_UMAC", k::N_SCAN_COMPLETE_UMAC, g::L_ID_SCAN_COMPLETE_UMAC),
        ("RX_PHY", k::N_RX_PHY, g::L_ID_REPLY_RX_PHY_CMD),
        ("RX_MPDU", k::N_RX_MPDU, g::L_ID_REPLY_RX_MPDU_CMD),
        ("REPLY_ERROR", k::N_REPLY_ERROR, g::L_ID_REPLY_ERROR),
    ] {
        assert_eq!(u32::from(ours), lin, "{n}");
    }
}

// ---------------------------------------------------------------- 3. 펌웨어 능력
#[test]
fn real_firmware_tlv_facts_equal_the_golden_table() {
    for (name, api, capa, nscan, cmds) in [("iwlwifi-9000-pu-b0-jf-b0-46.ucode", g::FW_9000PU_API, g::FW_9000PU_CAPA, g::FW_9000PU_NSCAN, g::FW_9000PU_CMDS), ("iwlwifi-9260-th-b0-jf-b0-46.ucode", g::FW_9260TH_API, g::FW_9260TH_CAPA, g::FW_9260TH_NSCAN, g::FW_9260TH_CMDS)] {
        let Some(r) = real_file(name) else { continue };
        let im = fw::parse_8000(&r).unwrap();
        for bit in 0..128u32 {
            assert_eq!(im.has_api(bit), api.contains(&bit), "{name} api {bit}");
            assert_eq!(im.has_capa(bit), capa.contains(&bit), "{name} capa {bit}");
        }
        assert_eq!(im.n_scan_channels, nscan, "{name}");
        // 명령 판 표: 표의 모든 칸을 드라이버가 같게 읽는다
        for &(grp, cmd, ver, _) in cmds {
            assert_eq!(im.cmd_ver_raw(&r, grp, cmd, 0xEE), ver, "{name} grp {grp} cmd {cmd:#x}");
        }
        assert_eq!(im.cmd_ver_raw(&r, 0, 0xFE, 0xEE), 0xEE);
    }
}

/// 드라이버가 스캔·접속에서 가정한 갈래마다, 리눅스가 같은 갈래를 고르는 조건(능력 비트)과 짝지어 둔다.
/// 다른 펌웨어를 끼우면 이 시험이 먼저 알려 준다.
#[test]
fn driver_branch_assumptions_hold_for_the_real_firmware() {
    for name in ["iwlwifi-9000-pu-b0-jf-b0-46.ucode", "iwlwifi-9260-th-b0-jf-b0-46.ucode"] {
        let Some(r) = real_file(name) else { continue };
        let im = fw::parse_8000(&r).unwrap();
        let (a, c) = (|b: u32| im.has_api(b), |b: u32| im.has_capa(b));
        // 스캔: UMAC · 줄인 설정 없음 → 옛 긴 SCAN_CFG(v1) · 적응 대기 V2 → 요청 v8 · 채널 설정 v1 · tail_v1
        assert!(c(g::L_CAPA_UMAC_SCAN), "{name}");
        assert!(!a(g::L_API_REDUCED_SCAN_CONFIG), "{name}");
        assert!(a(g::L_API_ADAPTIVE_DWELL) && a(g::L_API_ADAPTIVE_DWELL_V2), "{name}");
        assert!(!a(g::L_API_SCAN_EXT_CHAN_VER), "{name}");
        // CDB 아님 → SCAN_CFG v1 · BINDING v1(24 바이트)
        assert!(!c(g::L_CAPA_CDB_SUPPORT) && !c(g::L_CAPA_BINDING_CDB_SUPPORT), "{name}");
        // 채널 정보 새 모양(8 바이트) → PHY_CONTEXT(v1 구조) 40 바이트, 다중 큐 수신
        assert!(c(g::L_CAPA_ULTRA_HB_CHANNELS) && c(g::L_CAPA_MULTI_QUEUE_RX_SUPPORT), "{name}");
        assert_eq!(im.n_scan_channels, 52, "{name}");
        // ADD_STA 판 10 (station_type)
        assert!(a(g::L_API_STA_TYPE), "{name}");
        assert_eq!(im.cmd_ver_raw(&r, 1, 0x18, 0), 10, "{name}");
        // 명령 판 (묶음 1 = LONG_GROUP): PHY_CONTEXT 2 · MAC 4 · TX 6 · SCAN_REQ_UMAC 8
        assert_eq!([0x08u8, 0x28, 0x1c, 0x0d].map(|c| im.cmd_ver_raw(&r, 1, c, 0)), [2, 4, 6, 8], "{name}");
        // 키 명령은 쓰지 않는다 (소프트웨어 CCMP) — TKIP 열쇠 API 없음 확인만
        assert!(!a(g::L_API_TKIP_MIC_KEYS), "{name}");
        // 동적 몫 능력 있음 → TIME_QUOTA 를 보내지 않는다 (`iwl_mvm_update_quotas`) · 속도는 TX_CMD 에 직접 (TLC 위임 없음) · 비콘 거르기 v4 아님
        assert!(c(g::L_CAPA_DYNAMIC_QUOTA) && !c(g::L_CAPA_TLC_OFFLOAD) && !a(g::L_API_BEACON_FILTER_V4), "{name}");
        assert!(c(g::L_CAPA_DQA_SUPPORT) && c(g::L_CAPA_LAR_SUPPORT), "{name}");
        // 능력 SOC_LATENCY 있음 → SOC_CONFIGURATION 을 보낸다 (이 드라이버는 BT 설정 뒤에 보낸다)
        assert!(c(g::L_CAPA_SOC_LATENCY_SUPPORT), "{name}");
    }
}

// ---------------------------------------------------------------- 2. 명령 크기 · 칸 위치 · 값
const NSC: usize = 52;

#[test]
fn scan_cfg_bytes_equal_linux_v1_layout() {
    let mut b = [0u8; 256];
    let chans = [1u8, 6, 11, 36, 40];
    let n = k::scan_cfg(&mut b, 3, 3, &MAC, &chans, NSC);
    assert_eq!(n, g::SCAN_CFG_SIZE + NSC);
    let mut x = std::vec![0u8; n];
    let flags = e(g::E_SCAN_CONFIG_FLAG_ACTIVATE | g::E_SCAN_CONFIG_FLAG_ALLOW_CHUB_REQS | g::E_SCAN_CONFIG_FLAG_SET_TX_CHAINS | g::E_SCAN_CONFIG_FLAG_SET_RX_CHAINS | g::E_SCAN_CONFIG_FLAG_SET_AUX_STA_ID | g::E_SCAN_CONFIG_FLAG_SET_ALL_TIMES | g::E_SCAN_CONFIG_FLAG_SET_LEGACY_RATES | g::E_SCAN_CONFIG_FLAG_SET_MAC_ADDR | g::E_SCAN_CONFIG_FLAG_SET_CHANNEL_FLAGS | g::E_SCAN_CONFIG_FLAG_CLEAR_FRAGMENTED) | (chans.len() as u32) << 26;
    w32(&mut x, g::SCAN_CFG_FLAGS, flags);
    w32(&mut x, g::SCAN_CFG_TX_CHAINS, 3);
    w32(&mut x, g::SCAN_CFG_RX_CHAINS, 3);
    // `iwl_mvm_scan_config_rates`: 12 속도 전부, 기본 + 지원(<<16)
    let rates = e(g::E_SCAN_CONFIG_RATE_6M | g::E_SCAN_CONFIG_RATE_9M | g::E_SCAN_CONFIG_RATE_12M | g::E_SCAN_CONFIG_RATE_18M | g::E_SCAN_CONFIG_RATE_24M | g::E_SCAN_CONFIG_RATE_36M | g::E_SCAN_CONFIG_RATE_48M | g::E_SCAN_CONFIG_RATE_54M | g::E_SCAN_CONFIG_RATE_1M | g::E_SCAN_CONFIG_RATE_2M | g::E_SCAN_CONFIG_RATE_5M | g::E_SCAN_CONFIG_RATE_11M);
    w32(&mut x, g::SCAN_CFG_LEGACY_RATES, rates | rates << 16);
    x[g::SCAN_CFG_DWELL_ACTIVE] = 10;
    x[g::SCAN_CFG_DWELL_PASSIVE] = 110;
    x[g::SCAN_CFG_DWELL_FRAGMENTED] = 44;
    x[g::SCAN_CFG_DWELL_EXTENDED] = 90;
    x[g::SCAN_CFG_MAC_ADDR..g::SCAN_CFG_MAC_ADDR + 6].copy_from_slice(&MAC);
    x[g::SCAN_CFG_BCAST_STA_ID] = k::STA_AUX;
    x[g::SCAN_CFG_CHANNEL_FLAGS] = (g::E_IWL_CHANNEL_FLAG_EBS | g::E_IWL_CHANNEL_FLAG_ACCURATE_EBS | g::E_IWL_CHANNEL_FLAG_EBS_ADD | g::E_IWL_CHANNEL_FLAG_PRE_SCAN_PASSIVE2ACTIVE) as u8;
    x[g::SCAN_CFG_CHANNEL_ARRAY..g::SCAN_CFG_CHANNEL_ARRAY + chans.len()].copy_from_slice(&chans);
    same("SCAN_CFG", &b[..n], &x);
}

#[test]
fn scan_req_bytes_equal_linux_v8_layout() {
    let mut b = [0u8; 2048];
    let chans = [1u8, 6, 36];
    let n = k::scan_req_umac(&mut b, 2, 0, &chans, NSC, &MAC);
    assert_eq!(n, g::SCAN_REQ_V8_DATA + g::SCAN_CHAN_SIZE * NSC + g::SCAN_TAIL_SIZE);
    let mut x = std::vec![0u8; n];
    w32(&mut x, g::SCAN_REQ_UID, 2);
    w32(&mut x, g::SCAN_REQ_OOC_PRIORITY, e(g::E_IWL_SCAN_PRIORITY_EXT_6));
    w16(&mut x, g::SCAN_REQ_GENERAL_FLAGS, (g::E_IWL_UMAC_SCAN_GEN_FLAGS_PASSIVE | g::E_IWL_UMAC_SCAN_GEN_FLAGS_PASS_ALL | g::E_IWL_UMAC_SCAN_GEN_FLAGS_ADAPTIVE_DWELL) as u16);
    // 적응 대기 V2: 낮은 띠 칸 [0] 만 (CDB 아님)
    x[g::SCAN_REQ_V8_ACTIVE_DWELL] = 10;
    x[g::SCAN_REQ_V8_PASSIVE_DWELL] = 110;
    x[g::SCAN_REQ_V8_ADWELL_DEFAULT_N_APS] = 2;
    x[g::SCAN_REQ_V8_ADWELL_DEFAULT_N_APS_SOCIAL] = 10;
    x[g::SCAN_REQ_V8_GENERAL_FLAGS2] = e(g::E_IWL_UMAC_SCAN_GEN_FLAGS2_ALLOW_CHNL_REORDER) as u8;
    w16(&mut x, g::SCAN_REQ_V8_ADWELL_MAX_BUDGET, 300);
    w32(&mut x, g::SCAN_REQ_V8_SCAN_PRIORITY, e(g::E_IWL_SCAN_PRIORITY_EXT_6));
    x[g::SCAN_REQ_V8_CHANNEL_COUNT] = chans.len() as u8;
    for (i, &ch) in chans.iter().enumerate() {
        let o = g::SCAN_REQ_V8_DATA + g::SCAN_CHAN_SIZE * i;
        x[o + g::SCAN_CHAN_CHANNEL_NUM] = ch;
        x[o + g::SCAN_CHAN_V1_ITER_COUNT] = 1;
    }
    let t = g::SCAN_REQ_V8_DATA + g::SCAN_CHAN_SIZE * NSC;
    x[t + g::SCAN_TAIL_SCHEDULE + 2] = 1; // 일정[0]: 반복 1
    // 탐색 틀 (`iwl_mvm_build_scan_probe`): 머리 24 + 빈 SSID IE 2 = 26 — 띠·공통 조각 모두 26 에서 시작
    let p = t + g::SCAN_TAIL_PREQ;
    w16(&mut x, p, 0);
    w16(&mut x, p + 2, 26);
    w16(&mut x, t + g::SCAN_TAIL_PREQ_BAND_DATA, 26);
    w16(&mut x, t + g::SCAN_TAIL_PREQ_BAND_DATA + 4, 26);
    w16(&mut x, t + g::SCAN_TAIL_PREQ_COMMON_DATA, 26);
    let f = t + g::SCAN_TAIL_PREQ_BUF;
    x[f] = 0x40;
    x[f + 4..f + 10].fill(0xFF);
    x[f + 10..f + 16].copy_from_slice(&MAC);
    x[f + 16..f + 22].fill(0xFF);
    // 드라이버 쪽 고정 크기 상수도 헤더와 같다
    assert_eq!((k::SCAN_UMAC_FIXED, k::SCAN_UMAC_CHAN, k::SCAN_UMAC_TAIL, k::SCAN_CFG_FIXED), (g::SCAN_REQ_V8_DATA, g::SCAN_CHAN_SIZE, g::SCAN_TAIL_SIZE, g::SCAN_CFG_SIZE));
    same("SCAN_REQ_UMAC", &b[..n], &x);
}

#[test]
fn scan_abort_is_the_full_linux_struct_and_uid_stays_small() {
    // 끝 알림이 안 오면 멈춤 명령: `iwl_umac_scan_abort` 는 uid(4) + flags(4) = 8 바이트
    let f = synth(true);
    let mut d = ready(&f);
    d.bus().scan_swallow = true;
    assert!(d.scan_start());
    run_ms(&mut d, SCAN_PASS_MS + 100);
    let a = d.bus().cmds.iter().find(|c| c.0 == k::C_SCAN_ABORT_UMAC).expect("멈춤 명령").1.clone();
    assert_eq!(a.len(), g::SCAN_ABORT_SIZE);
    let req = d.bus().cmds.iter().find(|c| c.0 == k::C_SCAN_REQ_UMAC).unwrap().1.clone();
    assert_eq!(u32at(&a, g::SCAN_ABORT_UID), u32at(&req, g::SCAN_REQ_UID), "멈출 uid = 요청한 uid");
    assert_eq!(u32at(&a, g::SCAN_ABORT_FLAGS), 0);
    // 리눅스는 uid 를 0..IWL_MAX_UMAC_SCANS(4) 칸 번호로만 쓴다
    run_ms(&mut d, SCAN_PASS_MS + 200); // 두 번째 훑기도 끝나게
    assert!(!d.scanning());
    for _ in 0..4 {
        d.bus().scan_swallow = false;
        assert!(d.scan_start());
        run_ms(&mut d, 80);
    }
    let uids: Vec<u32> = d.bus().cmds.iter().filter(|c| c.0 == k::C_SCAN_REQ_UMAC).map(|c| u32at(&c.1, g::SCAN_REQ_UID)).collect();
    assert!(uids.len() >= 8, "{uids:?}");
    assert!(uids.iter().all(|&u| u < 4), "{uids:?}");
}

#[test]
fn scan_complete_notification_fields() {
    let mut n = [0u8; 16];
    w32(&mut n, g::SCAN_DONE_UID, 3);
    n[g::SCAN_DONE_LAST_SCHEDULE] = 7;
    n[g::SCAN_DONE_LAST_ITER] = 8;
    n[g::SCAN_DONE_STATUS] = 2;
    n[g::SCAN_DONE_EBS_STATUS] = 9;
    w32(&mut n, g::SCAN_DONE_TIME_FROM_LAST_ITER, 0x1234);
    assert_eq!(k::parse_scan_complete_umac(&n), Some((3, 2)));
    assert_eq!(k::parse_scan_complete_umac(&n[..g::SCAN_DONE_SIZE - 1]), None);
}

#[test]
fn mac_context_bytes_equal_linux_layout() {
    for (five, assoc, cap) in [(false, false, 0x0411u16), (true, false, 0x0001), (false, true, 0x0001), (true, true, 0x0431)] {
        let m = k::Mac { action: 2, mac: MAC, bssid: BSSID, five, cap, assoc, aid: 0xC001, bi: 100, dtim_period: 3, dtim_tsf: 0x1_2345_6789, dtim_time: 0xAABB_CCDD, beacon_ts: 0x0102_0304 };
        let mut b = [0u8; 200];
        let n = k::mac_ctx(&mut b, &m);
        assert_eq!(n, g::MAC_CTX_SIZE);
        let mut x = std::vec![0u8; n];
        w32(&mut x, g::MAC_CTX_ACTION, 2);
        w32(&mut x, g::MAC_CTX_MAC_TYPE, e(g::E_FW_MAC_TYPE_BSS_STA));
        x[g::MAC_CTX_NODE_ADDR..g::MAC_CTX_NODE_ADDR + 6].copy_from_slice(&MAC);
        x[g::MAC_CTX_BSSID_ADDR..g::MAC_CTX_BSSID_ADDR + 6].copy_from_slice(&BSSID);
        // `iwl_mvm_ack_rates` — 기본 속도가 없으면 CCK 1·2·5.5·11 전부(0x0F) · OFDM 6·12·24(0x15). 띠와 상관없이 CCK 칸을 채운다
        w32(&mut x, g::MAC_CTX_CCK_RATES, 0x0F);
        w32(&mut x, g::MAC_CTX_OFDM_RATES, 0x15);
        w32(&mut x, g::MAC_CTX_CCK_SHORT_PREAMBLE, if cap & 1 << 5 != 0 { e(g::E_MAC_FLG_SHORT_PREAMBLE) } else { 0 });
        w32(&mut x, g::MAC_CTX_SHORT_SLOT, if five || cap & 1 << 10 != 0 { e(g::E_MAC_FLG_SHORT_SLOT) } else { 0 });
        // 의도한 차이: 리눅스는 결합 뒤 IN_BEACON 을 뺀다 — 이 드라이버는 끊김 감시를 위해 늘 받는다 (`MAC_FILTER`)
        w32(&mut x, g::MAC_CTX_FILTER_FLAGS, e(g::E_MAC_FILTER_ACCEPT_GRP | g::E_MAC_FILTER_IN_BEACON));
        // 4 AC (ucode 순서 BK·BE·VI·VO): fifos_mask = 1 << AC
        let ac = [(15u16, 1023u16, 7u8, 0u16), (15, 1023, 3, 0), (7, 15, 2, 3008), (3, 7, 2, 1504)];
        for (i, &(cmin, cmax, aifsn, txop)) in ac.iter().enumerate() {
            let o = g::MAC_CTX_AC + g::MAC_AC_SIZE * i;
            w16(&mut x, o + g::MAC_AC_CW_MIN, cmin);
            w16(&mut x, o + g::MAC_AC_CW_MAX, cmax);
            x[o + g::MAC_AC_AIFSN] = aifsn;
            x[o + g::MAC_AC_FIFOS_MASK] = 1 << i;
            w16(&mut x, o + g::MAC_AC_EDCA_TXOP, txop);
        }
        w32(&mut x, g::MAC_CTX_STA_IS_ASSOC, u32::from(assoc));
        if assoc {
            w32(&mut x, g::MAC_CTX_STA_DTIM_TIME, 0xAABB_CCDD);
            w64(&mut x, g::MAC_CTX_STA_DTIM_TSF, 0x1_2345_6789);
            // `assoc_beacon_arrive_time` = 리눅스 `sync_device_ts` (비콘을 받은 GP2)
            w32(&mut x, g::MAC_CTX_STA_ASSOC_BEACON_ARRIVE_TIME, 0x0102_0304);
        }
        w32(&mut x, g::MAC_CTX_STA_BI, 100);
        w32(&mut x, g::MAC_CTX_STA_DTIM_INTERVAL, 300);
        w32(&mut x, g::MAC_CTX_STA_LISTEN_INTERVAL, 10);
        w32(&mut x, g::MAC_CTX_STA_ASSOC_ID, 0xC001);
        same(&std::format!("MAC_CONTEXT five={five} assoc={assoc}"), &b[..n], &x);
    }
}

#[test]
fn add_sta_bytes_equal_linux_v10_layout() {
    let cases = [
        k::Sta { sta_id: k::STA_AUX, mac_id: k::MAC_INDEX_AUX, queues: 1 << k::Q_AUX, ty: k::STA_TYPE_AUX_ACTIVITY, ..k::Sta::default() },
        k::Sta { modify: false, sta_id: 0, mac_id: 0, addr: BSSID, modify_mask: 0, flags: 0, flags_msk: k::STA_FLG_LEGACY_MSK, aid: 0, queues: 0, ty: k::STA_TYPE_LINK },
        k::Sta { modify: true, sta_id: 0, mac_id: 0, addr: BSSID, modify_mask: k::STA_MODIFY_QUEUES, flags: 0, flags_msk: k::STA_FLG_LEGACY_MSK, aid: 0, queues: 1 << 5, ty: k::STA_TYPE_LINK },
        k::Sta { modify: true, sta_id: 0, mac_id: 0, addr: BSSID, modify_mask: 0, flags: 0, flags_msk: k::STA_FLG_LEGACY_MSK, aid: 9, queues: 1 << 5, ty: k::STA_TYPE_LINK },
    ];
    for (i, s) in cases.iter().enumerate() {
        let mut b = [0u8; 80];
        let n = k::add_sta(&mut b, s);
        assert_eq!(n, g::ADD_STA_SIZE);
        let mut x = std::vec![0u8; n];
        x[g::ADD_STA_ADD_MODIFY] = u8::from(s.modify); // STA_MODE_ADD 0 · STA_MODE_MODIFY 1
        w16(&mut x, g::ADD_STA_TID_DISABLE_TX, 0xFFFF);
        w32(&mut x, g::ADD_STA_MAC_ID_N_COLOR, s.mac_id);
        x[g::ADD_STA_ADDR..g::ADD_STA_ADDR + 6].copy_from_slice(&s.addr);
        x[g::ADD_STA_STA_ID] = s.sta_id;
        x[g::ADD_STA_MODIFY_MASK] = s.modify_mask;
        w32(&mut x, g::ADD_STA_STATION_FLAGS, s.flags);
        w32(&mut x, g::ADD_STA_STATION_FLAGS_MSK, s.flags_msk);
        x[g::ADD_STA_STATION_TYPE] = s.ty;
        w16(&mut x, g::ADD_STA_ASSOC_ID, s.aid);
        w32(&mut x, g::ADD_STA_TFD_QUEUE_MSK, s.queues);
        same(&std::format!("ADD_STA #{i}"), &b[..n], &x);
    }
    assert_eq!(u64::from(k::STA_MODIFY_QUEUES), g::E_STA_MODIFY_QUEUES);
    assert_eq!(u64::from(k::STA_FLG_LEGACY_MSK), g::E_STA_FLG_FAT_EN_MSK | g::E_STA_FLG_MIMO_EN_MSK | g::E_STA_FLG_RTS_MIMO_PROT);
    assert_eq!(u64::from(k::ADD_STA_SUCCESS), g::E_ADD_STA_SUCCESS);
    assert_eq!((u64::from(k::STA_TYPE_LINK), u64::from(k::STA_TYPE_AUX_ACTIVITY)), (g::E_IWL_STA_LINK, g::E_IWL_STA_AUX_ACTIVITY));
}

#[test]
fn phy_context_bytes_equal_linux_v1_with_ultra_hb() {
    // 능력 ULTRA_HB_CHANNELS 가 있으면 채널 정보는 새 8 바이트 (`iwl_fw_channel_info`) 이고 명령은 패딩 없이 40 바이트
    for (chan, act) in [(6u8, 1u32), (36, 1), (6, 3)] {
        let mut b = [0u8; 80];
        let n = k::phy_ctx(&mut b, act, chan, 3, 3);
        assert_eq!(n, g::PHY_CTX_SIZE);
        let mut x = std::vec![0u8; n];
        w32(&mut x, g::PHY_CTX_ACTION, act);
        let ci = g::PHY_CTX_CI;
        w32(&mut x, ci + g::CHAN1_CHANNEL, u32::from(chan));
        x[ci + g::CHAN1_BAND] = if chan <= 14 { e(g::E_PHY_BAND_24) as u8 } else { e(g::E_PHY_BAND_5) as u8 };
        x[ci + g::CHAN1_WIDTH] = e(g::E_IWL_PHY_CHANNEL_MODE20) as u8;
        w32(&mut x, g::PHY_CTX_TAIL_TXCHAIN_INFO, 3);
        // rxchain: valid(3)<<1 | idle_cnt(1)<<10 | active_cnt(1)<<12 (`iwl_mvm_phy_ctxt_cmd_data_v1`, 다이버시티 없음)
        w32(&mut x, g::PHY_CTX_TAIL_RXCHAIN_INFO, 3 << 1 | 1 << 10 | 1 << 12);
        same(&std::format!("PHY_CONTEXT ch{chan} act{act}"), &b[..n], &x);
    }
}

#[test]
fn binding_time_quota_time_event_bytes_equal_linux() {
    let mut b = [0u8; 80];
    // BINDING v1: ADD → macs[0] = MAC id 0 · 나머지 FW_CTXT_INVALID · phy = 0
    let n = k::binding(&mut b, e(g::E_FW_CTXT_ACTION_ADD));
    assert_eq!(n, g::BINDING_SIZE);
    let mut x = std::vec![0u8; n];
    w32(&mut x, g::BINDING_ACTION, 1);
    w32(&mut x, g::BINDING_MACS, 0);
    w32(&mut x, g::BINDING_MACS + 4, e(g::E_FW_CTXT_INVALID));
    w32(&mut x, g::BINDING_MACS + 8, e(g::E_FW_CTXT_INVALID));
    same("BINDING add", &b[..n], &x);
    // 지우기: 리눅스는 macs 를 모두 INVALID 로 (`iwl_mvm_binding_cmd_fill` 의 REMOVE 갈래)
    let n = k::binding(&mut b, e(g::E_FW_CTXT_ACTION_REMOVE));
    w32(&mut x, g::BINDING_ACTION, 3);
    w32(&mut x, g::BINDING_MACS, e(g::E_FW_CTXT_INVALID));
    same("BINDING remove", &b[..n], &x);
    // TIME_QUOTA v1: 켜면 묶음 0 = 128 (IWL_MVM_MAX_QUOTA) · 나머지 id = INVALID
    let n = k::time_quota(&mut b, true);
    assert_eq!(n, g::TIME_QUOTA_SIZE);
    let mut x = std::vec![0u8; n];
    for i in 0..4 {
        w32(&mut x, 12 * i, e(g::E_FW_CTXT_INVALID));
    }
    w32(&mut x, g::TIME_QUOTA_QUOTAS_ID_AND_COLOR, 0);
    w32(&mut x, g::TIME_QUOTA_QUOTAS_QUOTA, 128);
    same("TIME_QUOTA on", &b[..n], &x);
    let n = k::time_quota(&mut b, false);
    w32(&mut x, g::TIME_QUOTA_QUOTAS_ID_AND_COLOR, e(g::E_FW_CTXT_INVALID));
    w32(&mut x, g::TIME_QUOTA_QUOTAS_QUOTA, 0);
    same("TIME_QUOTA off", &b[..n], &x);
    // TIME_EVENT: 결합 보호 `TE_BSS_STA_AGGRESSIVE_ASSOC`, ADD · 최대 지연 500 · 간격 1 · 길이 600 · 반복 1 · 시작·끝 알림 + 바로 시작
    let n = k::time_event(&mut b, true, 0);
    assert_eq!(n, g::TIME_EVENT_SIZE);
    let mut x = std::vec![0u8; n];
    w32(&mut x, g::TIME_EVENT_ACTION, e(g::E_FW_CTXT_ACTION_ADD));
    w32(&mut x, g::TIME_EVENT_ID, e(g::E_TE_BSS_STA_AGGRESSIVE_ASSOC));
    w32(&mut x, g::TIME_EVENT_MAX_DELAY, 500);
    w32(&mut x, g::TIME_EVENT_INTERVAL, 1);
    w32(&mut x, g::TIME_EVENT_DURATION, 600);
    x[g::TIME_EVENT_REPEAT] = 1;
    w16(&mut x, g::TIME_EVENT_POLICY, (g::E_TE_V2_NOTIF_HOST_EVENT_START | g::E_TE_V2_NOTIF_HOST_EVENT_END | g::E_TE_V2_START_IMMEDIATELY) as u16);
    same("TIME_EVENT add", &b[..n], &x);
    // 지우기: id 칸에 uid (`iwl_mvm_te_clear_data`)
    let n = k::time_event(&mut b, false, 7);
    let mut x = std::vec![0u8; n];
    w32(&mut x, g::TIME_EVENT_ACTION, e(g::E_FW_CTXT_ACTION_REMOVE));
    w32(&mut x, g::TIME_EVENT_ID, 7);
    same("TIME_EVENT remove", &b[..n], &x);
    // 응답 · 알림
    let mut r = [0u8; 16];
    w32(&mut r, g::TE_RESP_STATUS, 0);
    w32(&mut r, g::TE_RESP_UNIQUE_ID, 77);
    assert_eq!(k::parse_te_rsp(&r), Some((0, 77)));
    let mut nt = [0u8; 24];
    w32(&mut nt, g::TE_NOTIF_UNIQUE_ID, 77);
    w32(&mut nt, g::TE_NOTIF_ACTION, 1);
    w32(&mut nt, g::TE_NOTIF_STATUS, 1);
    assert_eq!(k::parse_te_notif(&nt), Some((77, 1, 1)));
    assert_eq!(k::parse_te_notif(&nt[..23]), None);
}

#[test]
fn small_command_bytes_equal_linux() {
    let mut b = [0u8; 160];
    // MAC_PM_POWER_TABLE (v2): id 0 · 깃발 0 · keep alive 25 초
    let n = k::mac_power(&mut b);
    assert_eq!(n, g::PM_POWER_SIZE);
    let mut x = std::vec![0u8; n];
    w16(&mut x, g::PM_POWER_KEEP_ALIVE_SECONDS, 25);
    same("MAC_PM_POWER", &b[..n], &x);
    // SCD_QUEUE_CFG: STA · TID · 큐 · 켜기 1 · FIFO · 창 64
    let n = k::scd_txq_cfg(&mut b, 0, 8, 5, true, 3);
    assert_eq!(n, g::SCD_CFG_SIZE);
    let mut x = std::vec![0u8; n];
    x[g::SCD_CFG_STA_ID] = 0;
    x[g::SCD_CFG_TID] = 8;
    x[g::SCD_CFG_SCD_QUEUE] = 5;
    x[g::SCD_CFG_ACTION] = 1;
    x[g::SCD_CFG_TX_FIFO] = 3;
    x[g::SCD_CFG_WINDOW] = 64;
    same("SCD_QUEUE_CFG on", &b[..n], &x);
    let n = k::scd_txq_cfg(&mut b, 0, 8, 5, false, 0);
    let mut x = std::vec![0u8; n];
    x[g::SCD_CFG_TID] = 8;
    x[g::SCD_CFG_SCD_QUEUE] = 5;
    same("SCD_QUEUE_CFG off", &b[..n], &x);
    // REMOVE_STA · TXPATH_FLUSH
    let n = k::remove_sta(&mut b, 0);
    assert_eq!(&b[..n], &[0u8; 4][..]);
    assert_eq!(n, g::REMOVE_STA_SIZE);
    let n = k::txpath_flush(&mut b, 1 << 5);
    assert_eq!(n, g::TX_FLUSH_SIZE);
    assert_eq!((u32at(&b, g::TX_FLUSH_QUEUES_CTL), u16at(&b, g::TX_FLUSH_FLUSH_CTL), u16at(&b, g::TX_FLUSH_RESERVED)), (1 << 5, e(g::E_DUMP_TX_FIFO_FLUSH) as u16, 0));
    // 켜기 명령 크기
    assert_eq!(k::sf_cfg_init_off(&mut b), g::SF_CFG_SIZE);
    assert_eq!(k::phy_cfg(&mut b, 1, 2, 3), g::PHY_CFG_SIZE);
    assert_eq!(c::tx_ant(&mut b, 3), g::TX_ANT_SIZE);
    assert_eq!(c::bt_config(&mut b, true), g::BT_COEX_SIZE);
    assert_eq!(c::mcc_update(&mut b, *b"ZZ", c::MCC_SOURCE_GET_CURRENT), g::MCC_UPD_SIZE);
    assert_eq!(k::zeros(&mut b, 4), g::DQA_EN_SIZE);
    assert_eq!(k::beacon_filter_off(&mut b, false), g::BCN_FILTER_BF_THRESHOLD_ABSOLUTE_LOW, "API 47(v4) 없으면 bf_threshold_absolute_low 앞까지");
    assert_eq!(k::beacon_filter_off(&mut b, true), g::BCN_FILTER_SIZE);
    assert_eq!(k::nvm_read(&mut b, 1, 0, 2048), g::NVM_ACC_SIZE);
    // BT_CONFIG 값 (`iwl_mvm_send_bt_init_conf`: NW · SYNC2SCO | HIGH_BAND_RET [+ MPLUT])
    c::bt_config(&mut b, false);
    assert_eq!((u32at(&b, g::BT_COEX_MODE), u32at(&b, g::BT_COEX_ENABLED_MODULES)), (1, 0b10100));
}

#[test]
fn tx_cmd_bytes_equal_linux_v6_params() {
    // 관리 프레임: 재시도 3·3 · PM_FRAME_ASSOC / 데이터: RTS 60 · 데이터 15 · PM_FRAME_NONE
    for (mgmt, rate, pm) in [(true, k::RATE_CCK1, 3u16), (false, k::RATE_OFDM6, 0)] {
        let flags = k::TX_FLG_ACK | k::TX_FLG_SEQ_CTL;
        let mut b = [0u8; k::TX_HDR];
        k::tx_cmd(&mut b, 5 << 8 | 9, 97, flags, rate, k::TID_NON_QOS, mgmt, pm, 0x1000_0000 + 12);
        let mut x = std::vec![0u8; k::TX_HDR];
        x[0] = k::N_TX; // 명령 머리: cmd · 묶음 0 · seq
        w16(&mut x, 2, 5 << 8 | 9);
        let p = 4;
        w16(&mut x, p + g::TX_CMD_LEN, 97);
        w16(&mut x, p + g::TX_CMD_OFFLOAD_ASSIST, 12 << 8); // TX_CMD_OFFLD_MH_SIZE = 8: 머리 24 바이트 = 12 낱말 (소프트웨어 암호 → IV 는 머리에 안 넣는다)
        w32(&mut x, p + g::TX_CMD_TX_FLAGS, flags);
        w32(&mut x, p + g::TX_CMD_RATE_N_FLAGS, rate);
        w32(&mut x, p + g::TX_CMD_LIFE_TIME, 0xFFFF_FFFF);
        w32(&mut x, p + g::TX_CMD_DRAM_LSB_PTR, 0x1000_0000 + 12);
        x[p + g::TX_CMD_RTS_RETRY_LIMIT] = if mgmt { 3 } else { 60 };
        x[p + g::TX_CMD_DATA_RETRY_LIMIT] = if mgmt { 3 } else { 15 };
        x[p + g::TX_CMD_TID_TSPEC] = k::TID_NON_QOS;
        w16(&mut x, p + g::TX_CMD_PM_FRAME_TIMEOUT, pm);
        same(&std::format!("TX_CMD mgmt={mgmt}"), &b, &x);
    }
    assert_eq!(k::TX_HDR, 4 + g::TX_CMD_SIZE);
    assert_eq!((u64::from(k::TX_FLG_ACK), u64::from(k::TX_FLG_SEQ_CTL)), (g::E_TX_CMD_FLG_ACK, g::E_TX_CMD_FLG_SEQ_CTL));
    assert_eq!(u64::from(k::RATE_CCK1), g::E_IWL_RATE_1M_PLCP | g::E_RATE_MCS_CCK_MSK_V1 | g::E_RATE_MCS_ANT_A_MSK);
    assert_eq!(u64::from(k::RATE_OFDM6), g::E_IWL_RATE_6M_PLCP | g::E_RATE_MCS_ANT_A_MSK);
    assert_eq!(g::E_RATE_MCS_ANT_A_MSK, 1 << g::E_RATE_MCS_ANT_POS);
}

#[test]
fn tx_response_and_rx_parsers_follow_linux_offsets() {
    // TX 응답 v3: status 가 36 에서 시작 · SSN 은 상태 배열(4 바이트 × frame_count) 바로 뒤
    let mut r = std::vec![0u8; g::TX_RESP_STATUS + 4 + 4];
    r[g::TX_RESP_FRAME_COUNT] = 1;
    w16(&mut r, g::TX_RESP_STATUS, e(g::E_TX_STATUS_SUCCESS) as u16);
    w32(&mut r, g::TX_RESP_STATUS + 4, 0xF000_0123);
    assert_eq!(k::parse_tx_resp(&r), Some((1, 0x123)));
    let mut r2 = std::vec![0u8; g::TX_RESP_STATUS + 8 + 4];
    r2[g::TX_RESP_FRAME_COUNT] = 2;
    w32(&mut r2, g::TX_RESP_STATUS + 8, 0x77);
    assert_eq!(k::parse_tx_resp(&r2).map(|x| x.1), Some(0x77), "frame_count 2 면 SSN 은 8 바이트 뒤");
    assert_eq!(k::parse_tx_resp(&r[..g::TX_RESP_STATUS + 7]), None);
    assert_eq!((u64::from(k::TX_STATUS_SUCCESS), u64::from(k::TX_STATUS_DIRECT_DONE)), (g::E_TX_STATUS_SUCCESS, g::E_TX_STATUS_DIRECT_DONE));
    // RX_MPDU 설명자 (v1, 48 바이트): 칸 위치는 헤더에서 뽑은 값
    let mut d = std::vec![0u8; k::RX_DESC_V1 + 16];
    w16(&mut d, g::RX_DESC_MPDU_LEN, 30);
    d[g::RX_DESC_MAC_FLAGS2] = e(g::E_IWL_RX_MPDU_MFLG2_PAD) as u8;
    w32(&mut d, g::RX_DESC_STATUS, e(g::E_IWL_RX_MPDU_STATUS_CRC_OK | g::E_IWL_RX_MPDU_STATUS_OVERRUN_OK));
    d[g::RX_DESC_V1_ENERGY_A] = 40;
    d[g::RX_DESC_V1_ENERGY_B] = 45;
    d[g::RX_DESC_V1_CHANNEL] = 11;
    w32(&mut d, g::RX_DESC_V1_GP2_ON_AIR_RISE, 0xABCD);
    assert_eq!(k::parse_rx_desc(&d), Some((30, 0x20, 3, 40, 45, 11, 0xABCD)));
    assert_eq!(k::parse_rx_desc(&d[..k::RX_DESC_V1 - 1]), None);
    assert_eq!(k::RX_DESC_V1 as u64, g::RX_DESC_V1 as u64 + 28);
    assert_eq!((u64::from(k::RX_MFLG2_PAD), u64::from(k::RX_MFLG2_AMSDU)), (g::E_IWL_RX_MPDU_MFLG2_PAD, g::E_IWL_RX_MPDU_MFLG2_AMSDU));
    assert_eq!((u64::from(k::RX_ST_CRC_OK), u64::from(k::RX_ST_OVERRUN_OK)), (g::E_IWL_RX_MPDU_STATUS_CRC_OK, g::E_IWL_RX_MPDU_STATUS_OVERRUN_OK));
}

// ---------------------------------------------------------------- 4. 진짜 펌웨어로 켜기→스캔→접속, 보낸 명령 크기 대장
fn expected_len(id: u16, slots: usize) -> Option<usize> {
    let tab: [(u16, usize); 21] = [
        (c::C_SOC_CONFIG, g::SOC_CFG_SIZE),
        (k::C_SCAN_CFG, g::SCAN_CFG_SIZE + slots),
        (k::C_SCAN_REQ_UMAC, g::SCAN_REQ_V8_DATA + g::SCAN_CHAN_SIZE * slots + g::SCAN_TAIL_SIZE),
        (k::C_SCAN_ABORT_UMAC, g::SCAN_ABORT_SIZE),
        (k::C_ADD_STA, g::ADD_STA_SIZE),
        (k::C_MAC_CONTEXT, g::MAC_CTX_SIZE),
        (k::C_PHY_CONTEXT, g::PHY_CTX_SIZE),
        (k::C_BINDING, g::BINDING_SIZE),
        (k::C_TIME_QUOTA, g::TIME_QUOTA_SIZE),
        (k::C_TIME_EVENT, g::TIME_EVENT_SIZE),
        (k::C_MAC_PM_POWER, g::PM_POWER_SIZE),
        (k::C_SCD_QUEUE_CFG, g::SCD_CFG_SIZE),
        (k::C_REMOVE_STA, g::REMOVE_STA_SIZE),
        (k::C_TXPATH_FLUSH, g::TX_FLUSH_SIZE),
        (k::C_SF_CFG, g::SF_CFG_SIZE),
        (k::C_PHY_CFG, g::PHY_CFG_SIZE),
        (k::C_TX_ANT, g::TX_ANT_SIZE),
        (k::C_BT_CONFIG, g::BT_COEX_SIZE),
        (k::C_MCC_UPDATE, g::MCC_UPD_SIZE),
        (k::C_DQA_ENABLE, g::DQA_EN_SIZE),
        (k::C_BEACON_FILTER, g::BCN_FILTER_BF_THRESHOLD_ABSOLUTE_LOW),
    ];
    tab.iter().find(|t| t.0 == id).map(|t| t.1)
}

type Link<'a> = WifiLink<Iwl9<'a, Thru<FakeBus>>>;

fn new_link<'a>(f: &'a [u8], chip: &'static Chip) -> (Link<'a>, FakeAp) {
    new_link_rev(f, chip, HW_REV_8265)
}

fn new_link_rev<'a>(f: &'a [u8], chip: &'static Chip, rev: u32) -> (Link<'a>, FakeAp) {
    let mut d = Iwl9::new(Thru::new(FakeBus::new(rev)), f, chip);
    d.bus().scan_beacon = Some((beacon(b"HomeAP", 6), 6, 40));
    let mut l = WifiLink::new(d, 0xABCD);
    l.dev.begin();
    let (_, mut ap) = setup(b"correct horse", b"correct horse");
    ap.aa = BSSID;
    ap.spa = MAC;
    (l, ap)
}

/// 접속(또는 실패)까지 시계를 돌린다. 한 걸음에 든 일의 최댓값을 함께 돌려준다: (끝난 시각 ms, 걸음당 최대 MMIO 횟수, 최대 DMA 바이트, 최대 지연 µs)
fn pump(l: &mut Link<'_>, ap: &mut FakeAp, max_ms: u32) -> (u32, u64, u64, u64) {
    let (mut seen, mut m4, mut up) = (0usize, false, Vec::new());
    let (mut w_ops, mut w_dma, mut w_us) = (0u64, 0u64, 0u64);
    let mut t = 0u32;
    while t < max_ms && !matches!(l.state(), LinkState::Connected | LinkState::Failed(_) | LinkState::NotFound) {
        t += 1;
        l.dev.bus().adv(1);
        let (o0, d0, s0) = (l.dev.bus().ops, l.dev.bus().dma_bytes, l.dev.bus().slept);
        l.step(t);
        let (o1, d1, s1) = (l.dev.bus().ops, l.dev.bus().dma_bytes, l.dev.bus().slept);
        w_ops = w_ops.max(o1 - o0);
        w_dma = w_dma.max(d1 - d0);
        w_us = w_us.max(s1 - s0);
        air(l.dev.bus(), ap, &mut seen, &mut m4, &mut up);
    }
    (t, w_ops, w_dma, w_us)
}

fn chip_for(id: u16) -> &'static Chip {
    CHIPS.iter().find(|c| c.devices.contains(&id)).unwrap()
}

#[test]
fn every_command_size_matches_linux_when_run_with_real_firmware() {
    for (name, id, rev) in [("iwlwifi-9000-pu-b0-jf-b0-46.ucode", 0x2526u16, HW_REV_8265), ("iwlwifi-9260-th-b0-jf-b0-46.ucode", 0x2526, HW_REV_TH)] {
        let Some(r) = real_file(name) else { continue };
        let (mut l, mut ap) = new_link_rev(&r, chip_for(id), rev);
        assert!(l.connect(b"HomeAP", b"correct horse"));
        let (t, w_ops, w_dma, w_us) = pump(&mut l, &mut ap, 90_000);
        assert_eq!(l.state(), LinkState::Connected, "{name} t={t}");
        // 걸음당 일의 상한 (CLAUDE.md: 한 걸음은 60 ms 안)
        assert!(w_us <= 60_000, "{name}: 한 걸음 최대 지연 {w_us} µs");
        assert!(w_ops < 3000, "{name}: 한 걸음 최대 MMIO {w_ops}");
        assert!(w_dma < 400_000, "{name}: 한 걸음 최대 DMA {w_dma} 바이트");
        l.dev.disassoc();
        run_ms(&mut l.dev, 40);
        let slots = fw::parse_8000(&r).unwrap().n_scan_channels as usize;
        let cmds = l.dev.bus().cmds.clone();
        let mut seen = std::collections::BTreeSet::new();
        for (cid, pl) in &cmds {
            seen.insert(*cid);
            if let Some(n) = expected_len(*cid, slots) {
                assert_eq!(pl.len(), n, "{name}: 명령 {cid:#06x} 크기");
            }
        }
        for need in [k::C_SCAN_CFG, k::C_SCAN_REQ_UMAC, k::C_ADD_STA, k::C_MAC_CONTEXT, k::C_PHY_CONTEXT, k::C_BINDING, k::C_TIME_EVENT, k::C_MAC_PM_POWER, k::C_SCD_QUEUE_CFG, k::C_REMOVE_STA, k::C_TXPATH_FLUSH, k::C_SF_CFG, k::C_PHY_CFG, k::C_TX_ANT, k::C_MCC_UPDATE, k::C_DQA_ENABLE, c::C_SOC_CONFIG] {
            assert!(seen.contains(&need), "{name}: 명령 {need:#06x} 가 안 나감");
        }
        // 동적 몫 능력(44)이 있으면 리눅스는 TIME_QUOTA 를 보내지 않는다 (`iwl_mvm_update_quotas`)
        assert!(!seen.contains(&k::C_TIME_QUOTA), "{name}: TIME_QUOTA 를 보내면 안 된다");
        // 보조 STA 번호: SCAN_CFG 의 bcast_sta_id = 초기화 때 만든 ADD_STA 의 sta_id (station_type 보조)
        let aux = cmds.iter().find(|c| c.0 == k::C_ADD_STA && c.1[g::ADD_STA_STATION_TYPE] == e(g::E_IWL_STA_AUX_ACTIVITY) as u8).expect("보조 STA");
        let cfg = cmds.iter().find(|c| c.0 == k::C_SCAN_CFG).unwrap();
        assert_eq!(aux.1[g::ADD_STA_STA_ID], cfg.1[g::SCAN_CFG_BCAST_STA_ID], "{name}");
        // 진짜 펌웨어 판 표와 다르다는 로그가 없다
        assert!(!l.dev.bus().log.iter().any(|x| x.starts_with("IWL9.ver differs")), "{name}");
    }
}

// ---------------------------------------------------------------- 5. 못된 칩
/// 한 번의 `poll` 이 쓴 지연의 최댓값(µs)
fn drive(d: &mut Iwl9<'_, Thru<FakeBus>>, ms: u32) -> u64 {
    let mut worst = 0u64;
    for _ in 0..ms {
        d.bus().adv(1);
        let s0 = d.bus().slept;
        d.poll(0);
        worst = worst.max(d.bus().slept - s0);
    }
    worst
}

fn ap_home() -> Ap {
    let mut ap = Ap::EMPTY;
    ap.chan = 6;
    ap.bssid = BSSID;
    ap.cap = 0x0411;
    ap.ssid[..6].copy_from_slice(b"HomeAP");
    ap.ssid_len = 6;
    ap.sec = crate::dot11::SEC_WPA2;
    let rsn = crate::dot11::own_rsn_ie([0x00, 0x0F, 0xAC, 0x04]);
    ap.rsn[..rsn.len()].copy_from_slice(&rsn);
    ap.rsn_len = rsn.len() as u8;
    ap
}

#[test]
fn a_dead_chip_never_hangs_any_step() {
    // 이 명령에는 아무 답도 안 하는 칩: 스캔·접속 어느 단계도 `CMD_TIMEOUT_MS` 안팎에서 실패로 끝나야 한다
    let f = synth(true);
    for victim in [k::C_SCAN_CFG, k::C_SCAN_REQ_UMAC] {
        let mut d = ready(&f);
        d.bus().mute_cmd = Some(victim);
        assert!(d.scan_start());
        let worst = drive(&mut d, CMD_TIMEOUT_MS + 500);
        assert!(!d.scanning(), "{victim:#06x}: 스캔이 안 끝남");
        assert!(worst <= 60_000, "한 걸음 {worst} µs");
        drive(&mut d, 50); // 뒤에도 poll 은 계속 안전하다
    }
    for victim in [k::C_PHY_CONTEXT, k::C_BINDING, k::C_MAC_PM_POWER, k::C_MAC_CONTEXT, k::C_ADD_STA, k::C_SCD_QUEUE_CFG, k::C_TIME_EVENT] {
        let mut d = ready(&f);
        d.bus().scan_beacon = Some((beacon(b"HomeAP", 6), 6, 40));
        assert!(d.scan_start());
        drive(&mut d, 60);
        d.bus().mute_cmd = Some(victim);
        assert!(d.assoc_start(&ap_home(), b"HomeAP"));
        let worst = drive(&mut d, CMD_TIMEOUT_MS + 3000);
        assert!(matches!(d.assoc_state(), AssocState::Failed(_)), "{victim:#06x}: {:?}", d.assoc_state());
        assert!(worst <= 60_000, "한 걸음 {worst} µs");
        drive(&mut d, 50);
    }
}

#[test]
fn add_sta_failure_status_fails_cleanly() {
    let f = synth(true);
    for st in [0u32, 2, 4, 8, 0xFFFF_FFFF] {
        let mut d = ready(&f);
        d.bus().add_sta_status = st;
        d.bus().scan_beacon = Some((beacon(b"HomeAP", 6), 6, 40));
        assert!(d.scan_start());
        drive(&mut d, 60);
        assert!(d.assoc_start(&ap_home(), b"HomeAP"));
        drive(&mut d, 300);
        assert!(matches!(d.assoc_state(), AssocState::Failed(4)), "status {st:#x}: {:?}", d.assoc_state());
        assert!(has_log(&mut d, "IWL9.sta res=fail"));
        // 실패 뒤 정리 명령이 나가고 멈춘다
        d.disassoc();
        drive(&mut d, 200);
        assert_eq!(d.assoc_state(), AssocState::Idle);
    }
}

#[test]
fn binding_failure_status_fails_cleanly() {
    // 리눅스 `iwl_mvm_binding_update` 는 BINDING 응답 상태가 0 이 아니면 실패로 본다
    let f = synth(true);
    let mut d = ready(&f);
    d.bus().bind_status = 3;
    d.bus().scan_beacon = Some((beacon(b"HomeAP", 6), 6, 40));
    assert!(d.scan_start());
    drive(&mut d, 60);
    assert!(d.assoc_start(&ap_home(), b"HomeAP"));
    drive(&mut d, 300);
    assert_eq!(d.assoc_state(), AssocState::Failed(5));
    assert!(has_log(&mut d, "IWL9.bind res=fail status=0x3"));
    d.disassoc();
    drive(&mut d, 200);
    assert_eq!(d.assoc_state(), AssocState::Idle);
}

#[test]
fn junk_duplicates_and_stale_replies_are_ignored() {
    let f = synth(true);
    let mut d = ready(&f);
    // 잡음: 모르는 알림(통계 · 온도 · BT) · 짧거나 긴 것 · 엉뚱한 묶음 · 응답인 척하는 오래된 번호
    for (cmd, grp, pl) in [(0x9Du8, 0u8, std::vec![0u8; 200]), (0xDD, 0, std::vec![1u8; 4]), (0xC1, 0, std::vec![]), (0xC0, 0, std::vec![0u8; 5]), (0x6D, 3, std::vec![0u8; 16]), (0x0F, 0, std::vec![]), (0x1C, 0, std::vec![9u8; 3]), (0x2A, 0, std::vec![0u8; 2]), (0x02, 0, std::vec![0u8; 3]), (0x77, 4, std::vec![0u8; 900])] {
        d.bus().push_pkt(cmd, grp, 0x8000, &pl);
    }
    d.bus().push_pkt(0x28, 0, 3, &[0; 4]);
    d.bus().push_pkt(0x18, 0, 200, &[9; 4]);
    drive(&mut d, 20);
    assert_eq!(d.state(), DevState::Ready);
    // 이어서 스캔이 정상으로 돈다 — 모든 응답과 알림을 두 번 받아도
    d.bus().scan_beacon = Some((beacon(b"HomeAP", 6), 6, 40));
    d.bus().dup_replies = true;
    assert!(d.scan_start());
    drive(&mut d, 80);
    assert!(!d.scanning());
    assert_eq!(d.aps().len(), 1);
    assert_eq!(d.state(), DevState::Ready);
}

#[test]
fn scan_complete_with_wrong_uid_times_out_with_abort() {
    let f = synth(true);
    let mut d = ready(&f);
    d.bus().scan_done_uid_xor = 0x55;
    assert!(d.scan_start());
    let worst = drive(&mut d, SCAN_PASS_MS * 2 + 400);
    assert!(worst <= 60_000);
    assert!(d.bus().cmd_ids().contains(&k::C_SCAN_ABORT_UMAC));
    assert!(has_log(&mut d, "IWL9.scan res=timeout"));
    assert!(!d.scanning(), "두 번 훑고 끝난다");
    d.bus().scan_done_uid_xor = 0;
    assert!(d.scan_start());
    drive(&mut d, 80);
    assert!(!d.scanning());
}

#[test]
fn missing_tx_status_does_not_stall_the_link() {
    let f = synth(true);
    let (mut l, mut ap) = new_link(&f, chip());
    l.dev.bus().no_tx_status = true;
    assert!(l.connect(b"HomeAP", b"correct horse"));
    let (t, _, _, w_us) = pump(&mut l, &mut ap, 90_000);
    // TX 응답이 하나도 없어도 (3 초 뒤 `tx_stale` 이 링을 풀어) 접속이 끝나거나 깨끗이 실패한다 — 멈추지 않는다
    assert!(matches!(l.state(), LinkState::Connected | LinkState::Failed(_)), "t={t} {:?}", l.state());
    assert!(w_us <= 60_000);
}

#[test]
fn tx_failure_status_is_logged_and_ring_recovers() {
    let f = synth(true);
    let (mut l, mut ap) = new_link(&f, chip());
    l.dev.bus().tx_status = 0x04;
    assert!(l.connect(b"HomeAP", b"correct horse"));
    let _ = pump(&mut l, &mut ap, 60_000);
    assert!(has_log(&mut l.dev, "IWL9.tx res=fail status=0x4"));
    assert!(matches!(l.state(), LinkState::Connected | LinkState::Failed(_)), "{:?}", l.state());
}

fn mgmt_reply(h0: u8, body: &[u8]) -> Vec<u8> {
    let mut h = std::vec![0u8; 24];
    h[0] = h0;
    h[4..10].copy_from_slice(&MAC);
    h[10..16].copy_from_slice(&BSSID);
    h[16..22].copy_from_slice(&BSSID);
    h.extend_from_slice(body);
    h
}

#[test]
fn auth_or_assoc_rejection_and_silence_are_bounded() {
    let f = synth(true);
    // (인증 거부, 결합 거부, 아예 말 없음)
    for (rej_auth, rej_assoc, silent) in [(true, false, false), (false, true, false), (false, false, true)] {
        let (mut l, _ap) = new_link(&f, chip());
        assert!(l.connect(b"HomeAP", b"correct horse"));
        let mut seen = 0usize;
        let mut t = 0u32;
        while t < 120_000 && !matches!(l.state(), LinkState::Failed(_) | LinkState::Connected) {
            t += 1;
            l.dev.bus().adv(1);
            l.step(t);
            while seen < l.dev.bus().tx_frames.len() {
                let fr = l.dev.bus().tx_frames[seen].2.clone();
                seen += 1;
                if silent {
                    continue;
                }
                if fr[0] == 0xB0 {
                    let status = if rej_auth { 13u8 } else { 0 };
                    let r = mgmt_reply(0xB0, &[0, 0, 2, 0, status, 0]);
                    l.dev.bus().inject_frame(&r, 6, 40);
                } else if fr[0] == 0x00 && rej_assoc {
                    let r = mgmt_reply(0x10, &[0x11, 0x04, 17, 0, 0, 0]);
                    l.dev.bus().inject_frame(&r, 6, 40);
                }
            }
        }
        assert!(matches!(l.state(), LinkState::Failed(_)), "auth {rej_auth} assoc {rej_assoc} silent {silent}: t={t} {:?}", l.state());
        assert!(t < 60_000, "실패까지 너무 오래: {t} ms");
    }
}

#[test]
fn firmware_error_during_connect_is_reported() {
    let f = synth(true);
    for victim in [k::C_PHY_CONTEXT, k::C_ADD_STA, k::C_MAC_CONTEXT, k::C_TIME_EVENT] {
        let mut d = ready(&f);
        d.bus().scan_beacon = Some((beacon(b"HomeAP", 6), 6, 40));
        assert!(d.scan_start());
        drive(&mut d, 60);
        d.bus().fw_err_on_cmd = Some(victim);
        let _ = d.assoc_start(&ap_home(), b"HomeAP");
        drive(&mut d, 400);
        assert_eq!(d.state(), DevState::Failed(FAIL_FWERR), "{victim:#06x}");
    }
}

// ---------------------------------------------------------------- 6. WPA2
#[test]
fn wpa_values_equal_independent_implementation() {
    for (pw, ssid, want) in wg::PMK {
        assert_eq!(hx(&wpa::pmk(pw, ssid)), *want, "PMK {:?}", String::from_utf8_lossy(ssid));
    }
    for (pm, aa, spa, an, sn, want) in wg::PTK {
        let to = |s: &str| unhex(s);
        let got = wpa::ptk(&to(pm).try_into().unwrap(), &to(aa).try_into().unwrap(), &to(spa).try_into().unwrap(), &to(an).try_into().unwrap(), &to(sn).try_into().unwrap());
        assert_eq!(hx(&got), *want);
    }
    for (kck, fr, want) in wg::MIC {
        assert_eq!(hx(&wpa::mic(&unhex(kck), &unhex(fr))), *want);
    }
    for (kek, wrapped, plain) in wg::UNWRAP {
        let kek: [u8; 16] = unhex(kek).try_into().unwrap();
        let w = unhex(wrapped);
        let mut out = [0u8; 64];
        let n = wpa::unwrap(&kek, &w, &mut out).unwrap();
        assert_eq!(hx(&out[..n]), *plain);
        let mut bad = w.clone();
        bad[5] ^= 0x10;
        assert!(wpa::unwrap(&kek, &bad, &mut out).is_none(), "한 비트가 달라지면 거절");
    }
    for (tk, hdr, pn, keyid, pt, want) in wg::CCMP {
        let a = Aes128::new(&unhex(tk).try_into().unwrap());
        let (hdr, pt) = (unhex(hdr), unhex(pt));
        let mut out = std::vec![0u8; pt.len() + 16];
        let n = wpa::ccmp_encrypt(&a, &hdr, pn, *keyid, &pt, &mut out);
        assert_eq!(hx(&out[..n]), *want, "CCMP 머리 {} 바이트 fc {:02x}{:02x}", hdr.len(), hdr[0], hdr[1]);
        let mut back = std::vec![0u8; pt.len() + 16];
        let (m, pn2) = wpa::ccmp_decrypt(&a, &hdr, &out[..n], &mut back).unwrap();
        assert_eq!((&back[..m], pn2), (&pt[..], *pn));
        // 재전송(0x08)·전력 관리(0x10)·추가 자료(0x20) 비트와 순서번호 조각은 AAD 에서 빠지므로 바꿔도 복호된다
        let mut h2 = hdr.clone();
        h2[1] ^= 0x08 | 0x10 | 0x20;
        h2[22] ^= 0xF0;
        h2[23] ^= 0x5A;
        assert!(wpa::ccmp_decrypt(&a, &h2, &out[..n], &mut back).is_some(), "마스크된 비트 (재전송·전력·추가 자료·순서번호)");
        // 주소 하나가 달라지면 거절 (A1·A2·A3)
        for o in [4usize, 10, 16] {
            let mut h3 = hdr.clone();
            h3[o] ^= 1;
            assert!(wpa::ccmp_decrypt(&a, &h3, &out[..n], &mut back).is_none(), "주소 칸 {o}");
        }
        // 암호문 · MIC 한 비트 변조는 거절
        let mut ct = out[..n].to_vec();
        let last = ct.len() - 1;
        ct[last] ^= 1;
        assert!(wpa::ccmp_decrypt(&a, &hdr, &ct, &mut back).is_none());
    }
}

// ---------------------------------------------------------------- 5. 9000 갈래: 다중 큐 수신 · 지속 비트 · 못된 칩
fn prph_at(d: &mut Iwl9<'_, Thru<FakeBus>>, reg: u32) -> u32 {
    d.bus().prph.get(&(reg & 0xF_FFFF)).copied().unwrap_or(0xDEAD_BEEF)
}

#[test]
fn mq_rx_constants_and_init_writes_equal_linux_header() {
    // 레지스터 번호·비트는 `iwl-fh.h` 에서 스크립트로 뽑은 값과 같다
    assert_eq!(u64::from(k::rfh_frbdcb_ba(0)), g::R_RFH_Q0_FRBDCB_BA_LSB);
    assert_eq!(u64::from(k::rfh_frbdcb_widx(0)), g::R_RFH_Q0_FRBDCB_WIDX);
    assert_eq!(u64::from(k::rfh_frbdcb_ridx(0)), g::R_RFH_Q0_FRBDCB_RIDX);
    assert_eq!(u64::from(k::rfh_urbdcb_ba(0)), g::R_RFH_Q0_URBDCB_BA_LSB);
    assert_eq!(u64::from(k::rfh_urbdcb_widx(0)), g::R_RFH_Q0_URBDCB_WIDX);
    assert_eq!(u64::from(k::rfh_urbd_stts(0)), g::R_RFH_Q0_URBD_STTS_WPTR_LSB);
    assert_eq!(u64::from(k::rfh_frbdcb_widx_trg(0)), g::R_RFH_Q0_FRBDCB_WIDX_TRG);
    assert_eq!((u64::from(k::rfh_frbdcb_ba(3)), u64::from(k::rfh_frbdcb_widx_trg(3))), (g::R_RFH_Q0_FRBDCB_BA_LSB + 24, g::R_RFH_Q0_FRBDCB_WIDX_TRG + 12));
    assert_eq!(u64::from(k::RFH_GEN_CFG), g::R_RFH_GEN_CFG);
    assert_eq!(u64::from(k::RFH_GEN_STATUS), g::R_RFH_GEN_STATUS);
    assert_eq!(u64::from(k::RFH_RXF_DMA_CFG), g::R_RFH_RXF_DMA_CFG);
    assert_eq!(u64::from(k::RXF_DMA_IDLE), 1 << 31);
    assert_eq!(u64::from(k::RFH_RXF_DMA_CFG_VAL), g::R_RFH_DMA_EN_ENABLE_VAL | g::R_RFH_RXF_DMA_RB_SIZE_4K | g::R_RFH_RXF_DMA_MIN_RB_4_8 | g::R_RFH_RXF_DMA_DROP_TOO_LARGE_MASK | g::R_RFH_RXF_DMA_RBDCB_SIZE_512);
    assert_eq!(u64::from(k::rfh_gen_cfg(true)), g::R_RFH_GEN_CFG_RFH_DMA_SNOOP | g::R_RFH_GEN_CFG_SERVICE_DMA_SNOOP | (g::R_RFH_GEN_CFG_RB_CHUNK_SIZE_64 * g::R_RFH_GEN_CFG_RB_CHUNK_SIZE));
    assert_eq!(u64::from(k::rfh_gen_cfg(false)), g::R_RFH_GEN_CFG_RFH_DMA_SNOOP | g::R_RFH_GEN_CFG_SERVICE_DMA_SNOOP | g::R_RFH_GEN_CFG_RB_CHUNK_SIZE);
    assert_eq!((u64::from(k::HPM_DEBUG), u64::from(k::PERSISTENCE_BIT), u64::from(k::PREG_PRPH_WPROT_9000), u64::from(k::PREG_WFPM_ACCESS)), (g::R_HPM_DEBUG, g::R_PERSISTENCE_BIT, g::R_PREG_PRPH_WPROT_9000, g::R_PREG_WFPM_ACCESS));
    assert_eq!(u64::from(c::INT_TIMEOUT_DEF), g::R_IWL_HOST_INT_TIMEOUT_DEF);
    assert_eq!(u64::from(c::CSR_INT_COALESCING), g::R_CSR_INT_COALESCING);
    // 켜진 뒤 칩에 실제로 쓴 값
    let f = synth(true);
    for (id, integrated) in [(0x2526u16, false), (0x9DF0, true)] {
        let c = chip_for(id);
        assert_eq!(c.integrated, integrated);
        let mut d = Iwl9::new(Thru::new(FakeBus::new(HW_REV_8265)), &f, c);
        assert_eq!(d.start(), DevState::Ready);
        let (fr, ur, st) = (DMA_BASE + D_RBD as u32, DMA_BASE + D_URB as u32, DMA_BASE + D_STTS as u32);
        assert_eq!((prph_at(&mut d, k::rfh_frbdcb_ba(0)), prph_at(&mut d, k::rfh_frbdcb_ba(0) + 4)), (fr, 0));
        assert_eq!((prph_at(&mut d, k::rfh_urbdcb_ba(0)), prph_at(&mut d, k::rfh_urbdcb_ba(0) + 4)), (ur, 0));
        assert_eq!((prph_at(&mut d, k::rfh_urbd_stts(0)), prph_at(&mut d, k::rfh_urbd_stts(0) + 4)), (st, 0));
        assert_eq!((prph_at(&mut d, k::rfh_frbdcb_widx(0)), prph_at(&mut d, k::rfh_frbdcb_ridx(0)), prph_at(&mut d, k::rfh_urbdcb_widx(0))), (0, 0, 0));
        assert_eq!(prph_at(&mut d, k::RFH_RXF_DMA_CFG), k::RFH_RXF_DMA_CFG_VAL);
        assert_eq!(prph_at(&mut d, k::RFH_GEN_CFG), k::rfh_gen_cfg(integrated), "{id:04x}");
        assert_eq!(prph_at(&mut d, k::RFH_RXF_RXQ_ACTIVE), 1 | 1 << 16);
        // 쓰기 자리 알림(CSR) 은 8 의 배수 (처음 256, 켜는 동안 받은 알림만큼 되돌려 맡겨 256 + n)
        let trg = d.bus().regs[&k::rfh_frbdcb_widx_trg(0)];
        assert!(trg >= 256 && trg % 8 == 0 && trg < 512, "{trg}");
        // 빈 칸 표: 처음 256 칸 = 버퍼 i 주소 | (i + 1) 이었고, 받은 만큼 뒤 칸에 같은 꼴(버퍼 주소 | vid)로 되돌려 맡긴다. 나머지는 0
        let wp = d.rx_wptr as usize;
        let t = d.bus().dma[D_RBD..D_RBD + 512 * 8].to_vec();
        let ent = |i: usize| u64::from_le_bytes(t[i * 8..i * 8 + 8].try_into().unwrap());
        for i in 0..256usize.min(wp.max(256)) {
            let (vid, base) = (ent(i) & 0xFFF, ent(i) & !0xFFF);
            assert!((1..=256).contains(&vid), "칸 {i}");
            assert_eq!(base, u64::from(DMA_BASE) + (D_RXB as u64) + (vid - 1) * 4096, "칸 {i}");
        }
        assert_eq!(ent(0), u64::from(DMA_BASE) + D_RXB as u64 + 1);
        assert!((wp..512).all(|i| ent(i) == 0 || i < 256), "맡기지 않은 칸은 0");
    }
}

#[test]
fn persistence_bit_is_cleared_or_the_start_fails_cleanly() {
    let f = synth(true);
    // 켜져 있으면 지운다 (다른 비트는 그대로)
    let mut d = new_drv(&f);
    d.bus().prph.insert(k::HPM_DEBUG & 0xF_FFFF, 0x1005);
    assert_eq!(d.start(), DevState::Ready);
    assert_eq!(prph_at(&mut d, k::HPM_DEBUG), 0x5);
    assert!(has_log(&mut d, "IWL9.persist res=cleared"));
    // 꺼져 있으면 건드리지 않는다
    let mut d = new_drv(&f);
    d.bus().prph.insert(k::HPM_DEBUG & 0xF_FFFF, 0x5);
    assert_eq!(d.start(), DevState::Ready);
    assert_eq!(prph_at(&mut d, k::HPM_DEBUG), 0x5);
    assert!(!has_log(&mut d, "IWL9.persist"));
    // 쓰기 보호 걸림: 지우지 못하고 실패, 펌웨어는 싣지 않는다
    let mut d = new_drv(&f);
    d.bus().prph.insert(k::HPM_DEBUG & 0xF_FFFF, 0x1005);
    d.bus().prph.insert(k::PREG_PRPH_WPROT_9000 & 0xF_FFFF, 0x1000);
    assert_eq!(d.start(), DevState::Failed(FAIL_PERSIST));
    assert_eq!(prph_at(&mut d, k::HPM_DEBUG), 0x1005, "보호된 칸은 건드리지 않는다");
    assert!(d.bus().loads.is_empty());
    // 칩이 "죽은" 값으로 답해도 (0xFFFFFFFF · 0xA5A5A5A2) 지우려 들지 않는다
    for v in [0xFFFF_FFFFu32, 0xA5A5_A5A2] {
        let mut d = new_drv(&f);
        d.bus().prph.insert(k::HPM_DEBUG & 0xF_FFFF, v);
        assert_eq!(d.start(), DevState::Ready, "{v:#x}");
        assert_eq!(prph_at(&mut d, k::HPM_DEBUG), v);
    }
}

#[test]
fn bad_used_table_entries_are_counted_and_never_hang() {
    let f = synth(true);
    let mut d = ready(&f);
    // 칩이 쓴 칸 표에 0 · 범위 밖 · 12 비트 최대 · 위 비트가 섞인 값을 적는다
    d.bus().bad_vid.extend([0u32, 257, 4095, 0xFFFF_F000, 300]);
    for i in 0..10u8 {
        let mut b = std::vec![0u8; 36];
        b[0] = 0x80;
        b[10] = i;
        d.bus().inject_frame(&b, 1, 50);
    }
    let w = drive(&mut d, 60);
    assert!(w <= 60_000, "한 걸음 {w} µs");
    // 0xFFFF_F000 은 vid 0 (아래 12 비트) — 모두 다섯 번 버렸다, 나머지 다섯은 정상
    assert_eq!(d.rx_badvid, 5);
    assert!(d.rx_frames >= 5, "정상 칸은 계속 받는다 {}", d.rx_frames);
    assert_eq!(d.state(), DevState::Ready);
    assert!(has_log(&mut d, "IWL9.rx res=bad_vid vid=0"));
    // 뒤에도 평소처럼 받는다
    let n = d.rx_frames;
    let mut b = std::vec![0u8; 36];
    b[0] = 0x80;
    d.bus().inject_frame(&b, 1, 50);
    drive(&mut d, 20);
    assert_eq!(d.rx_frames, n + 1);
}

#[test]
fn closed_counter_running_far_ahead_of_the_table_is_bounded_per_step() {
    // 칩 상태 블록이 쓴 칸보다 훨씬 앞을 가리킨다 (표 칸은 0 = vid 0): 한 걸음은 예산(16 칸)만 먹고, 나머지는 다음 걸음에
    let f = synth(true);
    let mut d = ready(&f);
    let r0 = d.rx_read;
    d.bus().dma[D_STTS..D_STTS + 2].copy_from_slice(&500u16.to_le_bytes());
    d.bus().adv(1);
    d.poll(0);
    assert_eq!(d.rx_badvid, 16, "한 걸음 = 칸 16 개");
    let w = drive(&mut d, 100);
    assert!(w <= 60_000, "한 걸음 {w} µs");
    assert!(d.rx_badvid as usize >= 64 && d.rx_reinit >= 1, "잃은 칸이 쌓이면 수신을 다시 맡긴다");
    // 닫은 수가 0xFFF 를 넘는 값을 줘도 표 크기(512)로 자른다 (`r &= size - 1`)
    d.bus().dma[D_STTS..D_STTS + 2].copy_from_slice(&0xFFFFu16.to_le_bytes());
    drive(&mut d, 100);
    assert_eq!(d.state(), DevState::Ready);
    let _ = r0;
}

#[test]
fn padded_frames_and_bad_status_are_handled() {
    let f = synth(true);
    // 802.11 머리 뒤 2 바이트 빈칸 (`MFLG2_PAD`) 을 빼고 같은 프레임으로 읽는다
    let mut d = ready(&f);
    d.bus().pad_rx = true;
    d.bus().scan_beacon = Some((beacon(b"HomeAP", 6), 6, 40));
    assert!(d.scan_start());
    drive(&mut d, 60);
    assert_eq!(d.aps().len(), 1);
    assert_eq!(d.aps().iter().next().unwrap().bssid, BSSID);
    // CRC 나쁨 · 너무 짧음 · 설명자보다 짧은 패킷: 버리고 센다
    let n = d.rx_bad;
    let b = beacon(b"X", 1);
    d.bus().inject_desc(&b, 1, 50, 0, 0);
    d.bus().inject_desc(&b[..5], 1, 50, 0, 3);
    d.bus().push_pkt(k::N_RX_MPDU, 0, 0x8000, &[0u8; 20]);
    drive(&mut d, 20);
    assert_eq!(d.rx_bad, n + 3);
}

#[test]
fn rx_stop_with_a_chip_that_never_goes_idle_is_bounded() {
    let f = synth(true);
    let mut d = ready(&f);
    d.bus().rx_never_idle = true;
    let t0 = d.bus().ms();
    d.power_off();
    assert_eq!(d.state(), DevState::Off);
    assert!(d.bus().ms().wrapping_sub(t0) < 200, "끄기는 짧게 끝난다");
    assert!(has_log(&mut d, "IWL9.stop tx_idle=1 rx_idle=0"));
    assert_eq!(prph_at(&mut d, k::RFH_RXF_DMA_CFG), 0);
}

#[test]
fn chip_that_never_sends_alive_fails_inside_the_30_second_watchdog() {
    let f = synth(true);
    let mut d = new_drv(&f);
    d.bus().no_alive = true;
    let t0 = d.bus().ms();
    let st = d.start();
    let dt = d.bus().ms().wrapping_sub(t0);
    assert!(matches!(st, DevState::Failed(_)), "{st:?}");
    assert!(dt <= 30_000, "{dt} ms");
    // 정리: 실패 뒤 DMA 를 멈추고 깨워 둔 NIC 접근을 풀었다
    assert_eq!(prph_at(&mut d, k::RFH_RXF_DMA_CFG), 0);
    assert_eq!(d.bus().regs.get(&c::CSR_GP_CNTRL).copied().unwrap_or(0) & c::GP_MAC_ACCESS_REQ, 0);
}

#[test]
fn mac_address_comes_from_csr_strap_then_otp_then_the_nvm_order() {
    // 리눅스 `iwl_set_hw_address_from_csr` 의 순서 (STRAP 이 올바르면 STRAP, 아니면 OTP) + 뒤집기 `iwl_flip_hw_address`. 바닥 주소 0x380 은 대조 못 한 가정이다 (이 시험의 값은 가정에서 나온 것이지 golden 이 아니다)
    let f = synth(true);
    let flip = |m: [u8; 6]| (u32::from_le_bytes([m[3], m[2], m[1], m[0]]), u32::from(m[4]) << 8 | u32::from(m[5]));
    let (strap, otp, bad) = ([2u8, 0x11, 0x22, 0x33, 0x44, 0x55], [2u8, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE], [0u8; 6]);
    for (s_mac, o_mac, want) in [(strap, otp, strap), (bad, otp, otp), (bad, bad, MAC)] {
        let mut d = new_drv(&f);
        let (a0, a1) = flip(s_mac);
        d.bus().regs.insert(k::CSR_MAC_ADDR0_STRAP, a0);
        d.bus().regs.insert(k::CSR_MAC_ADDR1_STRAP, a1);
        let (b0, b1) = flip(o_mac);
        d.bus().regs.insert(k::CSR_MAC_ADDR0_OTP, b0);
        d.bus().regs.insert(k::CSR_MAC_ADDR1_OTP, b1);
        assert_eq!(d.start(), DevState::Ready);
        assert_eq!(d.mac(), want);
    }
}

#[test]
fn only_steps_b_and_c_with_a_jf_radio_start() {
    let f = synth(true);
    for (rev, rf, ok) in [(0x311u32, 0x0010_5100u32, true), (0x312, 0x0010_5100, true), (0x311, 0x0010_8100, true), (0x310, 0x0010_5100, false), (0x313, 0x0010_5100, false), (0x311, 0x0010_A000, false), (0x311, 0, false)] {
        let mut d = Iwl9::new(Thru::new(FakeBus::new(rev)), &f, chip());
        d.bus().rf_id = rf;
        let st = d.start();
        if ok {
            assert_eq!(st, DevState::Ready, "{rev:#x} {rf:#x}");
        } else {
            assert_eq!(st, DevState::Failed(FAIL_FWFILE), "{rev:#x} {rf:#x}");
            assert!(d.bus().loads.is_empty() && d.bus().regs.get(&c::CSR_RESET).is_none(), "칩을 만지지 않는다");
        }
    }
}

#[test]
fn lost_buffers_from_bad_vids_never_stop_reception_for_good() {
    // 번호표가 계속 틀려도 (256 번 넘게) 수신 초기화로 되살아나, 뒤의 정상 프레임을 받는다
    let f = synth(true);
    let mut d = ready(&f);
    d.bus().bad_vid.extend(core::iter::repeat_n(0u32, 300));
    for _ in 0..300 {
        let mut b = std::vec![0u8; 36];
        b[0] = 0x80;
        d.bus().inject_frame(&b, 1, 50);
    }
    let w = drive(&mut d, 200);
    assert!(w <= 60_000, "{w} µs");
    assert!(d.rx_reinit >= 1, "{}", d.rx_reinit);
    assert_eq!(d.state(), DevState::Ready);
    d.bus().bad_vid.clear();
    let n = d.rx_frames;
    let mut b = std::vec![0u8; 36];
    b[0] = 0x80;
    d.bus().inject_frame(&b, 1, 50);
    drive(&mut d, 50);
    assert!(d.rx_frames > n, "다시 맡긴 뒤 정상 수신");
}

#[test]
fn empty_firmware_section_is_skipped_without_dma() {
    // 길이 0 조각이 끼어 있으면 DMA 도 50 ms 기다림도 없이 상태 비트만 켜고 넘어간다
    let f = synth(true);
    let mut d = new_drv(&f);
    assert_eq!(d.start(), DevState::Ready);
    let done = |d: &mut Iwl9<'_, Thru<FakeBus>>| d.bus().log.iter().filter(|l| l.contains("sec_done")).count();
    let base = done(&mut d);
    assert_eq!(d.bus().log.iter().filter(|l| l.contains("sec_empty")).count(), 0);
    let g = synth_x(true, true);
    let mut d2 = new_drv(&g);
    let t0 = d2.bus().ms();
    assert_eq!(d2.start(), DevState::Ready, "{:#?}", d2.bus().log);
    assert_eq!(d2.bus().log.iter().filter(|l| l.contains("sec_empty")).count(), 1);
    assert_eq!(done(&mut d2), base, "빈 조각은 DMA 를 쓰지 않는다");
    assert!(d2.bus().ms().wrapping_sub(t0) < 30_000);
}
