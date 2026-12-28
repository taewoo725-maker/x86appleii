// made in Kim.T.W. 수정일 : 2026-12-20
//! 8852C 송신 세기 원본 표 (2.4 GHz 1~13 채널, 한국 규제 도메인 KCC 와 세계 공통 WW 만) — 생성된 파일, 손으로 고치지 말 것 (`tools/gen_txpwr.py`).
//! 원본: 리눅스 rtw89 `rtw8852c_table.c`(by-rate `rtw89_8852c_txpwr_byrate`, `rtw89_8852c_txpwr_lmt_2g`, `rtw89_8852c_txpwr_lmt_ru_2g`, tx_shape, tssi_dbw), `rtw8852c.c`, `rtw8852c.h`(efuse 구조체),
//! Copyright(c) 2019-2022 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽). 값은 **원본 단위 그대로(1/4 dB, "RF 단위")** 이다. 상한은 `txpwr.rs` 가 따로 씌운다.

/// 원본 단위 비트 이동: RF 단위(1/4 dB) → MAC 단위(1/2 dB)
pub const RF_TO_MAC_SHIFT: u32 = 1;
pub const MAC_UNITS_PER_DB: i32 = 2;
pub const SAR_MAC_MAX: i8 = 63;
pub const LMT_PAGE: usize = 40;
pub const LMT_RU_PAGE: usize = 24;
pub const OFF_CCK_20M: usize = 0;
pub const OFF_CCK_40M: usize = 2;
pub const OFF_OFDM: usize = 4;
pub const OFF_MCS_20M0: usize = 6;
pub const OFF_RU26: usize = 0;
pub const OFF_RU52: usize = 8;
pub const OFF_RU106: usize = 16;
pub const REF_VALUE: u32 = 0x2B27000;  // set_txpwr_ref(ref = 0, 안테나 차이 0) 가 두 경로에 쓰는 값 (마스크 0x7FFFFFF)
pub const REF_MASK: u32 = 0x7FFFFFF;
pub const REF_ADDR: [u32; 2] = [0x5800, 0x7800];
pub const REF_OFST_OFDM: u32 = 4;
pub const REF_OFST_CCK: u32 = 8;
pub const TXSHAPE_OFDM_KCC: u32 = 0;  // `rtw89_get_tx_shape_idx(2G, OFDM)`, 한국 도메인 (= 밴드엣지 FLAT)
pub const TXSHAPE_CCK_KCC: u32 = 0;  // 같은 CCK (0 = DFIR flat, 1 = sharp)
pub const DFIR_MASK: u32 = 0xFFFFFF;
pub const DFIR_ADDR: [u32; 8] = [0x45BC, 0x45CC, 0x45D0, 0x45D4, 0x45D8, 0x45C0, 0x45C4, 0x45C8];
pub const DFIR_FLAT: [u32; 8] = [0x3D23FF, 0x29B354, 0xFC1C8, 0xFDB053, 0xF86F9A, 0xFAEF92, 0xFE5FCC, 0xFFDFF5];
pub const DFIR_SHARP: [u32; 8] = [0x3D83FF, 0x2C636A, 0x13F204, 0x8090, 0xF87FB0, 0xF99F83, 0xFDBFBA, 0x3FF5];
pub const DAC_COMP_ADDR: [u32; 2] = [0x58F8, 0x78F8];  // 각각 비트 31 을 1 로
pub const TXPWRB_ADDR: [u32; 2] = [0x56CC, 0x76CC];  // B_TXPWRB_MAX = 비트 8..0
pub const TXPWRB_MASK: u32 = 0x1FF;
pub const SAR_RF_DEFAULT: u32 = 126;  // SAR 설정이 없을 때 원본이 쓰는 값 (RF 단위)
pub const BANDEDGE_REGS_FLAT: [(u32, u32); 15] = [(0xD91C, 0xFF000000), (0xD920, 0xFF), (0xD920, 0xFF00), (0xD920, 0xFF0000), (0xD920, 0xFF000000), (0xD924, 0xFF), (0xD924, 0xFF00), (0xD914, 0xFF000000), (0xD918, 0xFF), (0xD918, 0xFF00), (0xD918, 0xFF0000), (0xD918, 0xFF000000), (0xD91C, 0xFF), (0xD91C, 0xFF00), (0xD91C, 0xFF0000)];
pub const BANDEDGE_FLAT_DATA: [u32; 15] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
pub const FASTMODE_REGS_FLAT: [(u32, u32); 4] = [(0xD934, 0xFF0000), (0xD934, 0xFF000000), (0xD938, 0xFF), (0xD934, 0xFF00)];
pub const BANDEDGE_CFG_ADDR: u32 = 0xD94C;  // 마스크 비트 31..30 에 FLAT(0)
pub const IU_WRITES: [(u32, u32); 3] = [(0xD248, 0x07763333), (0xD220, 0x01EBF000), (0xD240, 0x0002F8FF)];  // init_txpwr_unit 의 첫 세 쓰기
pub const IU_UL_TB_1T: u32 = 0xD28C;
pub const IU_UL_TB_2T: u32 = 0xD290;
pub const IU_UL_VAL_1T: u32 = 0;
pub const IU_UL_VAL_2T: u32 = 0xF4;  // (max(0-3,-32))<<2 = -12
pub const IU_TSSI_HEAD: u32 = 0xD908;
pub const IU_TSSI_TAIL: u32 = 0xD95C;
pub const IU_TSSI_INI: [(u32, u32); 6] = [(0xD938, 0x00010100), (0xD93C, 0x0500D500), (0xD940, 0x00000500), (0xD944, 0x00000005), (0xD94C, 0x00220000), (0xD950, 0x00030000)];

/// by-rate 표 (원본 RF 단위 = 1/4 dB): CCK 4, OFDM 8, MCS(1SS·2SS) 12, HEDCM(1SS·2SS) 4, 오프셋 5
pub const BYR_CCK: [i8; 4] = [80, 80, 80, 80];
pub const BYR_OFDM: [i8; 8] = [80, 80, 80, 80, 80, 80, 76, 72];
pub const BYR_MCS: [[i8; 12]; 2] = [[80, 80, 80, 80, 80, 76, 72, 68, 64, 60, 56, 52], [80, 80, 80, 80, 80, 76, 72, 68, 64, 60, 56, 52]];
pub const BYR_HEDCM: [[i8; 4]; 2] = [[80, 80, 80, 80], [80, 80, 80, 80]];
pub const BYR_OFFSET: [i8; 5] = [0, 0, 0, 0, 0];

/// 한 줄 = 채널 1~13 (원본 RF 단위). 순서: [bw 2][ntx 2][rs 3 = CCK·OFDM·MCS][bf 2][도메인 2 = WW·KCC]. 0 = "표에 없음"(원본은 WW 로 대신)
pub const LMT_2G_ROWS: usize = 48;
pub const LMT_2G: [[i8; 13]; LMT_2G_ROWS] = [
    [56, 56, 56, 56, 56, 56, 56, 56, 56, 56, 56, 56, 46],
    [68, 68, 68, 68, 68, 68, 68, 68, 68, 70, 70, 70, 70],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [58, 58, 58, 58, 58, 58, 58, 58, 58, 58, 58, 58, 40],
    [68, 68, 68, 68, 76, 76, 76, 76, 76, 70, 70, 70, 70],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [58, 58, 58, 58, 58, 58, 58, 58, 58, 58, 58, 58, 38],
    [70, 70, 70, 70, 78, 78, 78, 78, 78, 66, 66, 66, 66],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [42, 42, 42, 42, 42, 42, 42, 42, 42, 42, 42, 42, 18],
    [56, 56, 56, 56, 56, 56, 56, 56, 56, 56, 56, 56, 56],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [46, 46, 46, 46, 46, 46, 46, 46, 46, 46, 46, 46, 36],
    [64, 64, 64, 64, 66, 66, 66, 66, 66, 64, 64, 64, 64],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [46, 46, 46, 46, 46, 46, 46, 46, 46, 46, 46, 46, 16],
    [66, 66, 66, 66, 66, 66, 66, 66, 66, 64, 64, 64, 64],
    [34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 16],
    [66, 66, 66, 66, 66, 66, 66, 66, 66, 64, 64, 64, 64],
    [0, 0, 44, 56, 56, 56, 46, 46, 28, 26, 26, 0, 0],
    [127, 127, 68, 68, 68, 68, 68, 68, 70, 70, 70, 127, 127],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 58, 58, 58, 58, 58, 58, 58, 58, 56, 0, 0],
    [127, 127, 68, 68, 68, 74, 74, 74, 68, 68, 68, 127, 127],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 44, 44, 44, 44, 40, 40, 14, 14, 12, 0, 0],
    [127, 127, 56, 56, 56, 56, 56, 56, 58, 58, 58, 127, 127],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 34, 34, 34, 34, 34, 34, 34, 34, 34, 0, 0],
    [127, 127, 64, 64, 64, 66, 66, 66, 64, 64, 64, 127, 127],
    [0, 0, 34, 34, 34, 34, 34, 34, 34, 34, 34, 0, 0],
    [127, 127, 64, 64, 64, 66, 66, 66, 64, 64, 64, 127, 127],
];

/// 순서: [ru 3 = 26·52·106][ntx 2][도메인 2 = WW·KCC]
pub const LMT_RU_2G_ROWS: usize = 12;
pub const LMT_RU_2G: [[i8; 13]; LMT_RU_2G_ROWS] = [
    [32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 26, -20],
    [42, 42, 42, 42, 44, 44, 44, 44, 44, 42, 42, 42, 42],
    [20, 22, 22, 22, 22, 22, 22, 22, 22, 22, 22, 22, -30],
    [30, 30, 30, 30, 34, 34, 34, 34, 34, 32, 32, 32, 32],
    [42, 44, 44, 44, 44, 44, 40, 40, 40, 40, 44, 36, 4],
    [54, 54, 54, 54, 56, 56, 56, 56, 56, 56, 56, 56, 56],
    [32, 32, 32, 32, 32, 32, 30, 30, 30, 30, 32, 30, -6],
    [42, 42, 42, 42, 44, 44, 44, 44, 44, 44, 44, 44, 44],
    [56, 54, 54, 54, 54, 56, 48, 48, 48, 48, 56, 48, 16],
    [60, 60, 60, 60, 60, 60, 60, 60, 60, 60, 60, 60, 60],
    [44, 44, 44, 44, 44, 44, 42, 42, 42, 42, 44, 44, 6],
    [48, 48, 48, 48, 48, 48, 48, 48, 48, 48, 48, 48, 48],
];

// ---- efuse 논리 지도 안 칸 위치 (`struct rtw8852c_efuse`, __packed; 이 스크립트가 헤더에서 센 값)
pub const EF_CHANNEL_PLAN: usize = 0x2B8;
pub const EF_XTAL_K: usize = 0x2B9;
pub const EF_RFE_TYPE: usize = 0x2CA;
pub const EF_COUNTRY: usize = 0x2CB;
pub const EF_MAC_PCIE: usize = 0x400;
pub const EF_TX_BB_SWING_2G: usize = 0x2C6;
pub const EF_THERM: [usize; 2] = [0x2D0, 0x2D1];
pub const EF_TSSI_CCK: [usize; 2] = [0x210, 0x23A];  // 각 6칸
pub const EF_TSSI_MCS2G: [usize; 2] = [0x216, 0x240];  // 각 5칸
pub const EF_TSSI_CCK_N: usize = 6;
pub const EF_TSSI_MCS2G_N: usize = 5;

