// made in Kim.T.W. 수정일 : 2026-12-19
//! 자동 생성 (rust/tools/audit8265/gen_golden.py) — 리눅스 `fw/api/*.h` 에서 읽은 구조체 크기·칸 위치와 8265-36/8000C-36 펌웨어 TLV 사실. 손으로 고치지 않는다.
#![allow(dead_code)]

// struct iwl_scan_config_v1
pub const SCAN_CFG_SIZE: usize = 36;
pub const SCAN_CFG_FLAGS: usize = 0; // size 4
pub const SCAN_CFG_TX_CHAINS: usize = 4; // size 4
pub const SCAN_CFG_RX_CHAINS: usize = 8; // size 4
pub const SCAN_CFG_LEGACY_RATES: usize = 12; // size 4
pub const SCAN_CFG_OUT_OF_CHANNEL_TIME: usize = 16; // size 4
pub const SCAN_CFG_SUSPEND_TIME: usize = 20; // size 4
pub const SCAN_CFG_DWELL_ACTIVE: usize = 24; // size 1
pub const SCAN_CFG_DWELL_PASSIVE: usize = 25; // size 1
pub const SCAN_CFG_DWELL_FRAGMENTED: usize = 26; // size 1
pub const SCAN_CFG_DWELL_EXTENDED: usize = 27; // size 1
pub const SCAN_CFG_MAC_ADDR: usize = 28; // size 6
pub const SCAN_CFG_BCAST_STA_ID: usize = 34; // size 1
pub const SCAN_CFG_CHANNEL_FLAGS: usize = 35; // size 1
pub const SCAN_CFG_CHANNEL_ARRAY: usize = 36; // size 0

// struct iwl_scan_req_umac
pub const SCAN_REQ_SIZE: usize = 52;
pub const SCAN_REQ_FLAGS: usize = 0; // size 4
pub const SCAN_REQ_UID: usize = 4; // size 4
pub const SCAN_REQ_OOC_PRIORITY: usize = 8; // size 4
pub const SCAN_REQ_GENERAL_FLAGS: usize = 12; // size 2
pub const SCAN_REQ_SCAN_START_MAC_ID: usize = 15; // size 1
pub const SCAN_REQ_V7_ACTIVE_DWELL: usize = 16; // size 1
pub const SCAN_REQ_V7_PASSIVE_DWELL: usize = 17; // size 1
pub const SCAN_REQ_V7_FRAGMENTED_DWELL: usize = 18; // size 1
pub const SCAN_REQ_V7_ADWELL_DEFAULT_N_APS: usize = 19; // size 1
pub const SCAN_REQ_V7_ADWELL_DEFAULT_N_APS_SOCIAL: usize = 20; // size 1
pub const SCAN_REQ_V7_ADWELL_MAX_BUDGET: usize = 22; // size 2
pub const SCAN_REQ_V7_MAX_OUT_TIME: usize = 24; // size 8
pub const SCAN_REQ_V7_SUSPEND_TIME: usize = 32; // size 8
pub const SCAN_REQ_V7_SCAN_PRIORITY: usize = 40; // size 4
pub const SCAN_REQ_V7_CHANNEL: usize = 44; // size 4
pub const SCAN_REQ_V7_CHANNEL_FLAGS: usize = 44; // size 1
pub const SCAN_REQ_V7_CHANNEL_COUNT: usize = 45; // size 1
pub const SCAN_REQ_V7_DATA: usize = 48; // size 0

// struct iwl_scan_channel_cfg_umac
pub const SCAN_CHAN_SIZE: usize = 8;
pub const SCAN_CHAN_FLAGS: usize = 0; // size 4
pub const SCAN_CHAN_CHANNEL_NUM: usize = 4; // size 1
pub const SCAN_CHAN_V1_ITER_COUNT: usize = 5; // size 1
pub const SCAN_CHAN_V1_ITER_INTERVAL: usize = 6; // size 2

// struct iwl_scan_req_umac_tail_v1
pub const SCAN_TAIL_SIZE: usize = 1220;
pub const SCAN_TAIL_SCHEDULE: usize = 0; // size 8
pub const SCAN_TAIL_DELAY: usize = 8; // size 2
pub const SCAN_TAIL_PREQ: usize = 12; // size 528
pub const SCAN_TAIL_PREQ_MAC_HEADER: usize = 12; // size 4
pub const SCAN_TAIL_PREQ_BAND_DATA: usize = 16; // size 8
pub const SCAN_TAIL_PREQ_COMMON_DATA: usize = 24; // size 4
pub const SCAN_TAIL_PREQ_BUF: usize = 28; // size 512
pub const SCAN_TAIL_DIRECT_SCAN: usize = 540; // size 680

// struct iwl_ssid_ie
pub const SCAN_SSID_SIZE: usize = 34;
pub const SCAN_SSID_ID: usize = 0; // size 1
pub const SCAN_SSID_LEN: usize = 1; // size 1
pub const SCAN_SSID_SSID: usize = 2; // size 32

// struct iwl_umac_scan_abort
pub const SCAN_ABORT_SIZE: usize = 8;
pub const SCAN_ABORT_UID: usize = 0; // size 4
pub const SCAN_ABORT_FLAGS: usize = 4; // size 4

// struct iwl_umac_scan_complete
pub const SCAN_DONE_SIZE: usize = 16;
pub const SCAN_DONE_UID: usize = 0; // size 4
pub const SCAN_DONE_LAST_SCHEDULE: usize = 4; // size 1
pub const SCAN_DONE_LAST_ITER: usize = 5; // size 1
pub const SCAN_DONE_STATUS: usize = 6; // size 1
pub const SCAN_DONE_EBS_STATUS: usize = 7; // size 1
pub const SCAN_DONE_TIME_FROM_LAST_ITER: usize = 8; // size 4
pub const SCAN_DONE_RESERVED: usize = 12; // size 4

// struct iwl_mac_ctx_cmd
pub const MAC_CTX_SIZE: usize = 148;
pub const MAC_CTX_ID_AND_COLOR: usize = 0; // size 4
pub const MAC_CTX_ACTION: usize = 4; // size 4
pub const MAC_CTX_MAC_TYPE: usize = 8; // size 4
pub const MAC_CTX_TSF_ID: usize = 12; // size 4
pub const MAC_CTX_NODE_ADDR: usize = 16; // size 6
pub const MAC_CTX_BSSID_ADDR: usize = 24; // size 6
pub const MAC_CTX_CCK_RATES: usize = 32; // size 4
pub const MAC_CTX_OFDM_RATES: usize = 36; // size 4
pub const MAC_CTX_PROTECTION_FLAGS: usize = 40; // size 4
pub const MAC_CTX_CCK_SHORT_PREAMBLE: usize = 44; // size 4
pub const MAC_CTX_SHORT_SLOT: usize = 48; // size 4
pub const MAC_CTX_FILTER_FLAGS: usize = 52; // size 4
pub const MAC_CTX_QOS_FLAGS: usize = 56; // size 4
pub const MAC_CTX_AC: usize = 60; // size 40
pub const MAC_CTX_STA: usize = 100; // size 44
pub const MAC_CTX_STA_IS_ASSOC: usize = 100; // size 4
pub const MAC_CTX_STA_DTIM_TIME: usize = 104; // size 4
pub const MAC_CTX_STA_DTIM_TSF: usize = 108; // size 8
pub const MAC_CTX_STA_BI: usize = 116; // size 4
pub const MAC_CTX_STA_DTIM_INTERVAL: usize = 124; // size 4
pub const MAC_CTX_STA_LISTEN_INTERVAL: usize = 132; // size 4
pub const MAC_CTX_STA_ASSOC_ID: usize = 136; // size 4
pub const MAC_CTX_STA_ASSOC_BEACON_ARRIVE_TIME: usize = 140; // size 4

// struct iwl_ac_qos
pub const MAC_AC_SIZE: usize = 8;
pub const MAC_AC_CW_MIN: usize = 0; // size 2
pub const MAC_AC_CW_MAX: usize = 2; // size 2
pub const MAC_AC_AIFSN: usize = 4; // size 1
pub const MAC_AC_FIFOS_MASK: usize = 5; // size 1
pub const MAC_AC_EDCA_TXOP: usize = 6; // size 2

// struct iwl_mvm_add_sta_cmd
pub const ADD_STA_SIZE: usize = 48;
pub const ADD_STA_ADD_MODIFY: usize = 0; // size 1
pub const ADD_STA_AWAKE_ACS: usize = 1; // size 1
pub const ADD_STA_TID_DISABLE_TX: usize = 2; // size 2
pub const ADD_STA_MAC_ID_N_COLOR: usize = 4; // size 4
pub const ADD_STA_ADDR: usize = 8; // size 6
pub const ADD_STA_STA_ID: usize = 16; // size 1
pub const ADD_STA_MODIFY_MASK: usize = 17; // size 1
pub const ADD_STA_STATION_FLAGS: usize = 20; // size 4
pub const ADD_STA_STATION_FLAGS_MSK: usize = 24; // size 4
pub const ADD_STA_ADD_IMMEDIATE_BA_TID: usize = 28; // size 1
pub const ADD_STA_SLEEP_TX_COUNT: usize = 32; // size 2
pub const ADD_STA_SLEEP_STATE_FLAGS: usize = 34; // size 1
pub const ADD_STA_STATION_TYPE: usize = 35; // size 1
pub const ADD_STA_ASSOC_ID: usize = 36; // size 2
pub const ADD_STA_BEAMFORM_FLAGS: usize = 38; // size 2
pub const ADD_STA_TFD_QUEUE_MSK: usize = 40; // size 4
pub const ADD_STA_RX_BA_WINDOW: usize = 44; // size 2
pub const ADD_STA_SP_LENGTH: usize = 46; // size 1
pub const ADD_STA_UAPSD_ACS: usize = 47; // size 1

// struct iwl_mvm_add_sta_key_cmd_v1
pub const STA_KEY1_SIZE: usize = 64;
pub const STA_KEY1_COMMON_STA_ID: usize = 0; // size 1
pub const STA_KEY1_COMMON_KEY_OFFSET: usize = 1; // size 1
pub const STA_KEY1_COMMON_KEY_FLAGS: usize = 2; // size 2
pub const STA_KEY1_COMMON_KEY: usize = 4; // size 32
pub const STA_KEY1_COMMON_RX_SECUR_SEQ_CNT: usize = 36; // size 16
pub const STA_KEY1_TKIP_RX_TSC_BYTE2: usize = 52; // size 1
pub const STA_KEY1_TKIP_RX_TTAK: usize = 54; // size 10

// struct iwl_tx_cmd_v6_params
pub const TX_CMD_SIZE: usize = 56;
pub const TX_CMD_LEN: usize = 0; // size 2
pub const TX_CMD_OFFLOAD_ASSIST: usize = 2; // size 2
pub const TX_CMD_TX_FLAGS: usize = 4; // size 4
pub const TX_CMD_SCRATCH: usize = 8; // size 4
pub const TX_CMD_RATE_N_FLAGS: usize = 12; // size 4
pub const TX_CMD_STA_ID: usize = 16; // size 1
pub const TX_CMD_SEC_CTL: usize = 17; // size 1
pub const TX_CMD_INITIAL_RATE_INDEX: usize = 18; // size 1
pub const TX_CMD_KEY: usize = 20; // size 16
pub const TX_CMD_LIFE_TIME: usize = 40; // size 4
pub const TX_CMD_DRAM_LSB_PTR: usize = 44; // size 4
pub const TX_CMD_DRAM_MSB_PTR: usize = 48; // size 1
pub const TX_CMD_RTS_RETRY_LIMIT: usize = 49; // size 1
pub const TX_CMD_DATA_RETRY_LIMIT: usize = 50; // size 1
pub const TX_CMD_TID_TSPEC: usize = 51; // size 1
pub const TX_CMD_PM_FRAME_TIMEOUT: usize = 52; // size 2

// struct iwl_phy_context_cmd_v1
pub const PHY_CTX_SIZE: usize = 40;
pub const PHY_CTX_ID_AND_COLOR: usize = 0; // size 4
pub const PHY_CTX_ACTION: usize = 4; // size 4
pub const PHY_CTX_APPLY_TIME: usize = 8; // size 4
pub const PHY_CTX_TX_PARAM_COLOR: usize = 12; // size 4
pub const PHY_CTX_CI: usize = 16; // size 8
pub const PHY_CTX_CI_CHANNEL: usize = 16; // size 4
pub const PHY_CTX_CI_BAND: usize = 20; // size 1
pub const PHY_CTX_CI_WIDTH: usize = 21; // size 1
pub const PHY_CTX_CI_CTRL_POS: usize = 22; // size 1
pub const PHY_CTX_CI_RESERVED: usize = 23; // size 1
pub const PHY_CTX_TAIL: usize = 24; // size 16
pub const PHY_CTX_TAIL_TXCHAIN_INFO: usize = 24; // size 4
pub const PHY_CTX_TAIL_RXCHAIN_INFO: usize = 28; // size 4
pub const PHY_CTX_TAIL_ACQUISITION_DATA: usize = 32; // size 4
pub const PHY_CTX_TAIL_DSP_CFG_FLAGS: usize = 36; // size 4

// struct iwl_fw_channel_info_v1
pub const CHAN1_SIZE: usize = 4;
pub const CHAN1_BAND: usize = 0; // size 1
pub const CHAN1_CHANNEL: usize = 1; // size 1
pub const CHAN1_WIDTH: usize = 2; // size 1
pub const CHAN1_CTRL_POS: usize = 3; // size 1

// struct iwl_binding_cmd_v1
pub const BINDING_SIZE: usize = 24;
pub const BINDING_ID_AND_COLOR: usize = 0; // size 4
pub const BINDING_ACTION: usize = 4; // size 4
pub const BINDING_MACS: usize = 8; // size 12
pub const BINDING_PHY: usize = 20; // size 4

// struct iwl_time_quota_cmd_v1
pub const TIME_QUOTA_SIZE: usize = 48;
pub const TIME_QUOTA_QUOTAS: usize = 0; // size 48
pub const TIME_QUOTA_QUOTAS_ID_AND_COLOR: usize = 0; // size 4
pub const TIME_QUOTA_QUOTAS_QUOTA: usize = 4; // size 4
pub const TIME_QUOTA_QUOTAS_MAX_DURATION: usize = 8; // size 4

// struct iwl_time_event_cmd
pub const TIME_EVENT_SIZE: usize = 36;
pub const TIME_EVENT_ID_AND_COLOR: usize = 0; // size 4
pub const TIME_EVENT_ACTION: usize = 4; // size 4
pub const TIME_EVENT_ID: usize = 8; // size 4
pub const TIME_EVENT_APPLY_TIME: usize = 12; // size 4
pub const TIME_EVENT_MAX_DELAY: usize = 16; // size 4
pub const TIME_EVENT_DEPENDS_ON: usize = 20; // size 4
pub const TIME_EVENT_INTERVAL: usize = 24; // size 4
pub const TIME_EVENT_DURATION: usize = 28; // size 4
pub const TIME_EVENT_REPEAT: usize = 32; // size 1
pub const TIME_EVENT_MAX_FRAGS: usize = 33; // size 1
pub const TIME_EVENT_POLICY: usize = 34; // size 2

// struct iwl_time_event_resp
pub const TE_RESP_SIZE: usize = 16;
pub const TE_RESP_STATUS: usize = 0; // size 4
pub const TE_RESP_ID: usize = 4; // size 4
pub const TE_RESP_UNIQUE_ID: usize = 8; // size 4
pub const TE_RESP_ID_AND_COLOR: usize = 12; // size 4

// struct iwl_time_event_notif
pub const TE_NOTIF_SIZE: usize = 24;
pub const TE_NOTIF_TIMESTAMP: usize = 0; // size 4
pub const TE_NOTIF_SESSION_ID: usize = 4; // size 4
pub const TE_NOTIF_UNIQUE_ID: usize = 8; // size 4
pub const TE_NOTIF_ID_AND_COLOR: usize = 12; // size 4
pub const TE_NOTIF_ACTION: usize = 16; // size 4
pub const TE_NOTIF_STATUS: usize = 20; // size 4

// struct iwl_mac_power_cmd_v2
pub const PM_POWER_SIZE: usize = 40;
pub const PM_POWER_ID_AND_COLOR: usize = 0; // size 4
pub const PM_POWER_FLAGS: usize = 4; // size 2
pub const PM_POWER_KEEP_ALIVE_SECONDS: usize = 6; // size 2
pub const PM_POWER_RX_DATA_TIMEOUT: usize = 8; // size 4
pub const PM_POWER_TX_DATA_TIMEOUT: usize = 12; // size 4
pub const PM_POWER_RX_DATA_TIMEOUT_UAPSD: usize = 16; // size 4
pub const PM_POWER_TX_DATA_TIMEOUT_UAPSD: usize = 20; // size 4
pub const PM_POWER_LPRX_RSSI_THRESHOLD: usize = 24; // size 1
pub const PM_POWER_SKIP_DTIM_PERIODS: usize = 25; // size 1
pub const PM_POWER_SNOOZE_INTERVAL: usize = 26; // size 2
pub const PM_POWER_SNOOZE_WINDOW: usize = 28; // size 2
pub const PM_POWER_SNOOZE_STEP: usize = 30; // size 1
pub const PM_POWER_QNDP_TID: usize = 31; // size 1
pub const PM_POWER_UAPSD_AC_FLAGS: usize = 32; // size 1
pub const PM_POWER_UAPSD_MAX_SP: usize = 33; // size 1
pub const PM_POWER_HEAVY_TX_THLD_PACKETS: usize = 34; // size 1
pub const PM_POWER_HEAVY_RX_THLD_PACKETS: usize = 35; // size 1
pub const PM_POWER_HEAVY_TX_THLD_PERCENTAGE: usize = 36; // size 1
pub const PM_POWER_HEAVY_RX_THLD_PERCENTAGE: usize = 37; // size 1
pub const PM_POWER_LIMITED_PS_THRESHOLD: usize = 38; // size 1
pub const PM_POWER_RESERVED: usize = 39; // size 1

// struct iwl_device_power_cmd
pub const DEV_POWER_SIZE: usize = 4;
pub const DEV_POWER_FLAGS: usize = 0; // size 2
pub const DEV_POWER_RESERVED: usize = 2; // size 2

// struct iwl_sf_cfg_cmd
pub const SF_CFG_SIZE: usize = 92;
pub const SF_CFG_STATE: usize = 0; // size 4
pub const SF_CFG_WATERMARK: usize = 4; // size 8
pub const SF_CFG_LONG_DELAY_TIMEOUTS: usize = 12; // size 40
pub const SF_CFG_FULL_ON_TIMEOUTS: usize = 52; // size 40

// struct iwl_beacon_filter_cmd
pub const BCN_FILTER_SIZE: usize = 60;
pub const BCN_FILTER_BF_THRESHOLD_ABSOLUTE_LOW: usize = 44; // size 8

// struct iwl_phy_cfg_cmd_v1
pub const PHY_CFG_SIZE: usize = 12;
pub const PHY_CFG_PHY_CFG: usize = 0; // size 4
pub const PHY_CFG_CALIB_CONTROL: usize = 4; // size 8
pub const PHY_CFG_CALIB_CONTROL_FLOW_TRIGGER: usize = 4; // size 4
pub const PHY_CFG_CALIB_CONTROL_EVENT_TRIGGER: usize = 8; // size 4

// struct iwl_tx_ant_cfg_cmd
pub const TX_ANT_SIZE: usize = 4;
pub const TX_ANT_VALID: usize = 0; // size 4

// struct iwl_bt_coex_cmd
pub const BT_COEX_SIZE: usize = 8;
pub const BT_COEX_MODE: usize = 0; // size 4
pub const BT_COEX_ENABLED_MODULES: usize = 4; // size 4

// struct iwl_nvm_access_cmd
pub const NVM_ACC_SIZE: usize = 8;
pub const NVM_ACC_OP_CODE: usize = 0; // size 1
pub const NVM_ACC_TARGET: usize = 1; // size 1
pub const NVM_ACC_TYPE: usize = 2; // size 2
pub const NVM_ACC_OFFSET: usize = 4; // size 2
pub const NVM_ACC_LENGTH: usize = 6; // size 2
pub const NVM_ACC_DATA: usize = 8; // size 0

// struct iwl_mcc_update_cmd
pub const MCC_UPD_SIZE: usize = 28;
pub const MCC_UPD_MCC: usize = 0; // size 2
pub const MCC_UPD_SOURCE_ID: usize = 2; // size 1
pub const MCC_UPD_RESERVED: usize = 3; // size 1
pub const MCC_UPD_KEY: usize = 4; // size 4
pub const MCC_UPD_RESERVED2: usize = 8; // size 20

// struct iwl_dqa_enable_cmd
pub const DQA_EN_SIZE: usize = 4;
pub const DQA_EN_CMD_QUEUE: usize = 0; // size 4

// struct iwl_tx_path_flush_cmd_v1
pub const TX_FLUSH_SIZE: usize = 8;
pub const TX_FLUSH_QUEUES_CTL: usize = 0; // size 4
pub const TX_FLUSH_FLUSH_CTL: usize = 4; // size 2
pub const TX_FLUSH_RESERVED: usize = 6; // size 2

// struct iwl_alive_ntf_v3
pub const ALIVE3_SIZE: usize = 68;
pub const ALIVE3_STATUS: usize = 0; // size 2
pub const ALIVE3_FLAGS: usize = 2; // size 2
pub const ALIVE3_LMAC_DATA: usize = 4; // size 48
pub const ALIVE3_LMAC_DATA_UCODE_MAJOR: usize = 4; // size 4
pub const ALIVE3_LMAC_DATA_UCODE_MINOR: usize = 8; // size 4
pub const ALIVE3_LMAC_DATA_VER_SUBTYPE: usize = 12; // size 1
pub const ALIVE3_LMAC_DATA_VER_TYPE: usize = 13; // size 1
pub const ALIVE3_LMAC_DATA_MAC: usize = 14; // size 1
pub const ALIVE3_LMAC_DATA_OPT: usize = 15; // size 1
pub const ALIVE3_LMAC_DATA_TIMESTAMP: usize = 16; // size 4
pub const ALIVE3_LMAC_DATA_DBG_PTRS: usize = 20; // size 32
pub const ALIVE3_LMAC_DATA_DBG_PTRS_ERROR_EVENT_TABLE_PTR: usize = 20; // size 4
pub const ALIVE3_LMAC_DATA_DBG_PTRS_LOG_EVENT_TABLE_PTR: usize = 24; // size 4
pub const ALIVE3_LMAC_DATA_DBG_PTRS_CPU_REGISTER_PTR: usize = 28; // size 4
pub const ALIVE3_LMAC_DATA_DBG_PTRS_DBGM_CONFIG_PTR: usize = 32; // size 4
pub const ALIVE3_LMAC_DATA_DBG_PTRS_ALIVE_COUNTER_PTR: usize = 36; // size 4
pub const ALIVE3_LMAC_DATA_DBG_PTRS_SCD_BASE_PTR: usize = 40; // size 4
pub const ALIVE3_LMAC_DATA_DBG_PTRS_ST_FWRD_ADDR: usize = 44; // size 4
pub const ALIVE3_LMAC_DATA_DBG_PTRS_ST_FWRD_SIZE: usize = 48; // size 4
pub const ALIVE3_UMAC_DATA: usize = 52; // size 16
pub const ALIVE3_UMAC_DATA_UMAC_MAJOR: usize = 52; // size 4
pub const ALIVE3_UMAC_DATA_UMAC_MINOR: usize = 56; // size 4
pub const ALIVE3_UMAC_DATA_DBG_PTRS: usize = 60; // size 8
pub const ALIVE3_UMAC_DATA_DBG_PTRS_ERROR_INFO_ADDR: usize = 60; // size 4
pub const ALIVE3_UMAC_DATA_DBG_PTRS_DBG_PRINT_BUFF_ADDR: usize = 64; // size 4

// struct iwl_fw_paging_cmd
pub const PAGING_SIZE: usize = 144;
pub const PAGING_FLAGS: usize = 0; // size 4
pub const PAGING_BLOCK_SIZE: usize = 4; // size 4
pub const PAGING_BLOCK_NUM: usize = 8; // size 4
pub const PAGING_DEVICE_PHY_ADDR: usize = 12; // size 132

// struct iwl_scd_txq_cfg_cmd
pub const SCD_CFG_SIZE: usize = 12;
pub const SCD_CFG_TOKEN: usize = 0; // size 1
pub const SCD_CFG_STA_ID: usize = 1; // size 1
pub const SCD_CFG_TID: usize = 2; // size 1
pub const SCD_CFG_SCD_QUEUE: usize = 3; // size 1
pub const SCD_CFG_ACTION: usize = 4; // size 1
pub const SCD_CFG_AGGREGATE: usize = 5; // size 1
pub const SCD_CFG_TX_FIFO: usize = 6; // size 1
pub const SCD_CFG_WINDOW: usize = 7; // size 1
pub const SCD_CFG_SSN: usize = 8; // size 2
pub const SCD_CFG_RESERVED: usize = 10; // size 2

// struct iwl_mvm_rm_sta_cmd
pub const REMOVE_STA_SIZE: usize = 4;
pub const REMOVE_STA_STA_ID: usize = 0; // size 1
pub const REMOVE_STA_RESERVED: usize = 1; // size 3

// struct iwl_rx_phy_info
pub const RX_PHY_SIZE: usize = 68;
pub const RX_PHY_NON_CFG_PHY_CNT: usize = 0; // size 1
pub const RX_PHY_SYSTEM_TIMESTAMP: usize = 4; // size 4
pub const RX_PHY_TIMESTAMP: usize = 8; // size 8
pub const RX_PHY_CHANNEL: usize = 22; // size 2
pub const RX_PHY_NON_CFG_PHY: usize = 24; // size 32
pub const RX_PHY_RATE_N_FLAGS: usize = 56; // size 4
pub const RX_PHY_BYTE_COUNT: usize = 60; // size 4

// struct iwl_tx_resp_v3
pub const TX_RESP_SIZE: usize = 36;
pub const TX_RESP_FRAME_COUNT: usize = 0; // size 1
pub const TX_RESP_INITIAL_RATE: usize = 4; // size 4
pub const TX_RESP_TFD_INFO: usize = 24; // size 4
pub const TX_RESP_SEQ_CTL: usize = 28; // size 2
pub const TX_RESP_BYTE_CNT: usize = 30; // size 2
pub const TX_RESP_STATUS: usize = 36; // size 0

// 펌웨어 iwlwifi-8265-36.ucode
pub const FW_8265_API: &[u32] = &[0, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 17, 19, 20, 23, 24, 26, 27, 28, 30, 31, 32, 33, 34, 35, 38, 39, 40];
pub const FW_8265_CAPA: &[u32] = &[0, 1, 2, 3, 4, 5, 8, 9, 12, 16, 17, 18, 19, 20, 22, 23, 24, 26, 27, 28, 31, 33, 34, 41, 64, 65, 66, 67, 70, 71, 73, 74, 75, 76, 77, 78, 80, 81, 84, 88];
pub const FW_8265_NSCAN: u32 = 52;
pub const FW_8265_NCPU: u32 = 2;
/// (묶음, 명령, 명령 판, 알림 판)
pub const FW_8265_CMDS: &[(u8, u8, u8, u8)] = &[(0, 0x01, 3, 0), (0, 0x6a, 1, 0), (0, 0x77, 6, 0), (0, 0x0c, 2, 0), (0, 0x7e, 1, 0), (0, 0x0d, 7, 0), (0, 0x88, 3, 0), (0, 0x0e, 1, 0), (0, 0x98, 1, 0), (0, 0x9b, 6, 0), (0, 0x9c, 1, 0), (0, 0x9f, 4, 0), (0, 0xa3, 1, 0), (0, 0xa9, 1, 0), (0, 0x13, 0, 0), (0, 0xc0, 4, 0), (0, 0xc1, 1, 0), (0, 0xd0, 1, 0), (0, 0xd1, 3, 0), (0, 0xd2, 3, 0), (0, 0xd3, 4, 0), (0, 0xd4, 3, 0), (0, 0xd5, 4, 0), (0, 0xe1, 4, 0), (0, 0xe5, 6, 0), (0, 0x17, 1, 0), (0, 0xee, 2, 0), (0, 0xef, 1, 0), (0, 0x18, 10, 0), (0, 0xf2, 1, 0), (0, 0xf6, 1, 0), (0, 0x19, 2, 0), (0, 0x1c, 5, 0), (0, 0x1d, 1, 0), (0, 0x1e, 1, 0), (0, 0x28, 3, 0), (0, 0x29, 2, 0), (0, 0x2b, 1, 0), (0, 0x2c, 2, 0), (0, 0x43, 2, 0), (0, 0x48, 2, 0), (0, 0x4e, 3, 0), (0, 0x4f, 1, 0), (0, 0x08, 1, 0), (0, 0x55, 1, 0), (0, 0x09, 1, 0), (0, 0x5d, 2, 0), (4, 0x03, 1, 0), (4, 0x04, 1, 0), (4, 0x05, 1, 0)];

// 펌웨어 iwlwifi-8000C-36.ucode
pub const FW_8000C_API: &[u32] = &[0, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 19, 20, 23, 24, 26, 27, 28, 30, 31, 32, 33, 34, 35, 38, 39, 40];
pub const FW_8000C_CAPA: &[u32] = &[0, 1, 2, 3, 4, 5, 8, 9, 12, 16, 17, 18, 19, 20, 22, 23, 24, 25, 26, 27, 28, 31, 33, 34, 41, 64, 65, 66, 67, 70, 71, 73, 74, 75, 76, 77, 78, 80, 81, 84, 88];
pub const FW_8000C_NSCAN: u32 = 52;
pub const FW_8000C_NCPU: u32 = 2;
/// (묶음, 명령, 명령 판, 알림 판)
pub const FW_8000C_CMDS: &[(u8, u8, u8, u8)] = &[(0, 0x01, 3, 0), (0, 0x6a, 1, 0), (0, 0x77, 6, 0), (0, 0x0c, 2, 0), (0, 0x7e, 1, 0), (0, 0x0d, 7, 0), (0, 0x88, 3, 0), (0, 0x0e, 1, 0), (0, 0x98, 1, 0), (0, 0x9b, 6, 0), (0, 0x9c, 1, 0), (0, 0x9f, 4, 0), (0, 0xa3, 1, 0), (0, 0xa9, 1, 0), (0, 0x13, 0, 0), (0, 0xc0, 4, 0), (0, 0xc1, 1, 0), (0, 0xd0, 1, 0), (0, 0xd1, 3, 0), (0, 0xd2, 3, 0), (0, 0xd3, 4, 0), (0, 0xd4, 3, 0), (0, 0xd5, 4, 0), (0, 0xe1, 4, 0), (0, 0xe5, 6, 0), (0, 0x17, 1, 0), (0, 0xee, 2, 0), (0, 0xef, 1, 0), (0, 0x18, 10, 0), (0, 0xf2, 1, 0), (0, 0xf6, 1, 0), (0, 0x19, 2, 0), (0, 0x1c, 5, 0), (0, 0x1d, 1, 0), (0, 0x1e, 1, 0), (0, 0x28, 3, 0), (0, 0x29, 2, 0), (0, 0x2b, 1, 0), (0, 0x2c, 2, 0), (0, 0x43, 1, 0), (0, 0x48, 2, 0), (0, 0x4e, 3, 0), (0, 0x4f, 1, 0), (0, 0x08, 1, 0), (0, 0x55, 1, 0), (0, 0x09, 1, 0), (0, 0x5d, 2, 0), (4, 0x03, 1, 0), (4, 0x04, 1, 0)];

pub const L_API_FRAGMENTED_SCAN: u32 = 8;
pub const L_API_WIFI_MCC_UPDATE: u32 = 9;
pub const L_API_LQ_SS_PARAMS: u32 = 18;
pub const L_API_NEW_VERSION: u32 = 20;
pub const L_API_SCAN_TSF_REPORT: u32 = 28;
pub const L_API_TKIP_MIC_KEYS: u32 = 29;
pub const L_API_STA_TYPE: u32 = 30;
pub const L_API_NAN2_VER2: u32 = 31;
pub const L_API_ADAPTIVE_DWELL: u32 = 32;
pub const L_API_OCE: u32 = 33;
pub const L_API_NEW_BEACON_TEMPLATE: u32 = 34;
pub const L_API_NEW_RX_STATS: u32 = 35;
pub const L_API_WOWLAN_KEY_MATERIAL: u32 = 36;
pub const L_API_QUOTA_LOW_LATENCY: u32 = 38;
pub const L_API_DEPRECATE_TTAK: u32 = 41;
pub const L_API_ADAPTIVE_DWELL_V2: u32 = 42;
pub const L_API_FRAG_EBS: u32 = 44;
pub const L_API_REDUCE_TX_POWER: u32 = 45;
pub const L_API_SHORT_BEACON_NOTIF: u32 = 46;
pub const L_API_BEACON_FILTER_V4: u32 = 47;
pub const L_API_REGULATORY_NVM_INFO: u32 = 48;
pub const L_API_FTM_NEW_RANGE_REQ: u32 = 49;
pub const L_API_SCAN_OFFLOAD_CHANS: u32 = 50;
pub const L_API_MBSSID_HE: u32 = 52;
pub const L_API_WOWLAN_TCP_SYN_WAKE: u32 = 53;
pub const L_API_FTM_RTT_ACCURACY: u32 = 54;
pub const L_API_SAR_TABLE_VER: u32 = 55;
pub const L_API_REDUCED_SCAN_CONFIG: u32 = 56;
pub const L_API_ADWELL_HB_DEF_N_AP: u32 = 57;
pub const L_API_SCAN_EXT_CHAN_VER: u32 = 58;
pub const L_API_BAND_IN_RX_DATA: u32 = 59;
pub const L_API_NO_HOST_DISABLE_TX: u32 = 66;
pub const L_API_INT_DBG_BUF_CLEAR: u32 = 67;
pub const L_API_SMART_FIFO_OFFLOAD: u32 = 68;
pub const L_CAPA_D0I3_SUPPORT: u32 = 0;
pub const L_CAPA_LAR_SUPPORT: u32 = 1;
pub const L_CAPA_UMAC_SCAN: u32 = 2;
pub const L_CAPA_BEAMFORMER: u32 = 3;
pub const L_CAPA_TDLS_SUPPORT: u32 = 6;
pub const L_CAPA_TXPOWER_INSERTION_SUPPORT: u32 = 8;
pub const L_CAPA_DS_PARAM_SET_IE_SUPPORT: u32 = 9;
pub const L_CAPA_WFA_TPC_REP_IE_SUPPORT: u32 = 10;
pub const L_CAPA_QUIET_PERIOD_SUPPORT: u32 = 11;
pub const L_CAPA_DQA_SUPPORT: u32 = 12;
pub const L_CAPA_TDLS_CHANNEL_SWITCH: u32 = 13;
pub const L_CAPA_CNSLDTD_D3_D0_IMG: u32 = 17;
pub const L_CAPA_HOTSPOT_SUPPORT: u32 = 18;
pub const L_CAPA_CSUM_SUPPORT: u32 = 21;
pub const L_CAPA_RADIO_BEACON_STATS: u32 = 22;
pub const L_CAPA_P2P_SCM_UAPSD: u32 = 26;
pub const L_CAPA_BT_COEX_PLCR: u32 = 28;
pub const L_CAPA_LAR_MULTI_MCC: u32 = 29;
pub const L_CAPA_BT_COEX_RRC: u32 = 30;
pub const L_CAPA_GSCAN_SUPPORT: u32 = 31;
pub const L_CAPA_FRAGMENTED_PNVM_IMG: u32 = 32;
pub const L_CAPA_SOC_LATENCY_SUPPORT: u32 = 37;
pub const L_CAPA_STA_PM_NOTIF: u32 = 38;
pub const L_CAPA_BINDING_CDB_SUPPORT: u32 = 39;
pub const L_CAPA_CDB_SUPPORT: u32 = 40;
pub const L_CAPA_D0I3_END_FIRST: u32 = 41;
pub const L_CAPA_TLC_OFFLOAD: u32 = 43;
pub const L_CAPA_DYNAMIC_QUOTA: u32 = 44;
pub const L_CAPA_COEX_SCHEMA_2: u32 = 45;
pub const L_CAPA_CHANNEL_SWITCH_CMD: u32 = 46;
pub const L_CAPA_FTM_CALIBRATED: u32 = 47;
pub const L_CAPA_ULTRA_HB_CHANNELS: u32 = 48;
pub const L_CAPA_CS_MODIFY: u32 = 49;
pub const L_CAPA_SET_LTR_GEN2: u32 = 50;
pub const L_CAPA_SET_PPAG: u32 = 52;
pub const L_CAPA_TAS_CFG: u32 = 53;
pub const L_CAPA_SESSION_PROT_CMD: u32 = 54;
pub const L_CAPA_PROTECTED_TWT: u32 = 56;
pub const L_CAPA_FW_RESET_HANDSHAKE: u32 = 57;
pub const L_CAPA_PASSIVE_6GHZ_SCAN: u32 = 58;
pub const L_CAPA_HIDDEN_6GHZ_SCAN: u32 = 59;
pub const L_CAPA_BROADCAST_TWT: u32 = 60;
pub const L_CAPA_COEX_HIGH_PRIO: u32 = 61;
pub const L_CAPA_RFIM_SUPPORT: u32 = 62;
pub const L_CAPA_BAID_ML_SUPPORT: u32 = 63;
pub const L_CAPA_EXTENDED_DTS_MEASURE: u32 = 64;
pub const L_CAPA_SHORT_PM_TIMEOUTS: u32 = 65;
pub const L_CAPA_BT_MPLUT_SUPPORT: u32 = 67;
pub const L_CAPA_MULTI_QUEUE_RX_SUPPORT: u32 = 68;
pub const L_CAPA_CSA_AND_TBTT_OFFLOAD: u32 = 70;
pub const L_CAPA_BEACON_ANT_SELECTION: u32 = 71;
pub const L_CAPA_BEACON_STORING: u32 = 72;
pub const L_CAPA_LAR_SUPPORT_V3: u32 = 73;
pub const L_CAPA_CT_KILL_BY_FW: u32 = 74;
pub const L_CAPA_TEMP_THS_REPORT_SUPPORT: u32 = 75;
pub const L_CAPA_CTDP_SUPPORT: u32 = 76;
pub const L_CAPA_USNIFFER_UNIFIED: u32 = 77;
pub const L_CAPA_EXTEND_SHARED_MEM_CFG: u32 = 80;
pub const L_CAPA_LQM_SUPPORT: u32 = 81;
pub const L_CAPA_TX_POWER_ACK: u32 = 84;
pub const L_CAPA_D3_DEBUG: u32 = 87;
pub const L_CAPA_LED_CMD_SUPPORT: u32 = 88;
pub const L_CAPA_MCC_UPDATE_11AX_SUPPORT: u32 = 89;
pub const L_CAPA_CSI_REPORTING: u32 = 90;
pub const L_CAPA_DBG_SUSPEND_RESUME_CMD_SUPP: u32 = 92;
pub const L_CAPA_DBG_BUF_ALLOC_CMD_SUPP: u32 = 93;
pub const L_CAPA_BIOS_OVERRIDE_UNII4_US_CA: u32 = 96;
pub const L_CAPA_PSC_CHAN_SUPPORT: u32 = 98;
pub const L_CAPA_BIGTK_SUPPORT: u32 = 100;
pub const L_CAPA_SPP_AMSDU_SUPPORT: u32 = 103;
pub const L_CAPA_DRAM_FRAG_SUPPORT: u32 = 104;
pub const L_CAPA_DUMP_COMPLETE_SUPPORT: u32 = 105;
pub const L_CAPA_SYNCED_TIME: u32 = 106;
pub const L_CAPA_TIME_SYNC_BOTH_FTM_TM: u32 = 108;
pub const L_CAPA_BIGTK_TX_SUPPORT: u32 = 109;
pub const L_CAPA_MLD_API_SUPPORT: u32 = 110;
pub const L_CAPA_SCAN_DONT_TOGGLE_ANT: u32 = 111;
pub const L_CAPA_PPAG_CHINA_BIOS_SUPPORT: u32 = 112;
pub const L_CAPA_OFFLOAD_BTM_SUPPORT: u32 = 113;
pub const L_CAPA_STA_EXP_MFP_SUPPORT: u32 = 114;
pub const L_CAPA_SNIFF_VALIDATE_SUPPORT: u32 = 116;
pub const L_CAPA_CHINA_22_REG_SUPPORT: u32 = 117;
pub const L_CAPA_SECURE_LTF_SUPPORT: u32 = 121;
pub const L_CAPA_MONITOR_PASSIVE_CHANS: u32 = 122;
pub const L_CAPA_BIOS_OVERRIDE_5G9_FOR_CA: u32 = 123;
pub const L_CAPA_UHB_CANADA_TAS_SUPPORT: u32 = 124;
pub const L_CAPA_EXT_FSEQ_IMAGE_SUPPORT: u32 = 125;

pub const L_ID_MAC_CONTEXT_CMD: u32 = 40;
pub const L_ID_PHY_CONTEXT_CMD: u32 = 8;
pub const L_ID_BINDING_CONTEXT_CMD: u32 = 43;
pub const L_ID_ADD_STA: u32 = 24;
pub const L_ID_REMOVE_STA: u32 = 25;
pub const L_ID_ADD_STA_KEY: u32 = 23;
pub const L_ID_SCD_QUEUE_CFG: u32 = 29;
pub const L_ID_TX_CMD: u32 = 28;
pub const L_ID_TXPATH_FLUSH: u32 = 30;
pub const L_ID_TIME_EVENT_CMD: u32 = 41;
pub const L_ID_TIME_EVENT_NOTIFICATION: u32 = 42;
pub const L_ID_TIME_QUOTA_CMD: u32 = 44;
pub const L_ID_MAC_PM_POWER_TABLE: u32 = 169;
pub const L_ID_SCAN_CFG_CMD: u32 = 12;
pub const L_ID_SCAN_REQ_UMAC: u32 = 13;
pub const L_ID_SCAN_ABORT_UMAC: u32 = 14;
pub const L_ID_SCAN_COMPLETE_UMAC: u32 = 15;
pub const L_ID_SCAN_ITERATION_COMPLETE_UMAC: u32 = 181;
pub const L_ID_REPLY_RX_PHY_CMD: u32 = 192;
pub const L_ID_REPLY_RX_MPDU_CMD: u32 = 193;
pub const L_ID_MCC_UPDATE_CMD: u32 = 200;
pub const L_ID_REPLY_ERROR: u32 = 2;
pub const L_ID_MISSED_BEACONS_NOTIFICATION: u32 = 162;
pub const L_ID_STATISTICS_NOTIFICATION: u32 = 157;
pub const L_ID_DTS_MEASUREMENT_NOTIFICATION: u32 = 221;
pub const L_ID_MFUART_LOAD_NOTIFICATION: u32 = 177;

pub const E_ADD_STA_IMMEDIATE_BA_FAILURE: u64 = 4;
pub const E_ADD_STA_KEY: u64 = 23;
pub const E_ADD_STA_MODIFY_NON_EXISTING_STA: u64 = 8;
pub const E_ADD_STA_STATIONS_OVERLOAD: u64 = 2;
pub const E_ADD_STA_SUCCESS: u64 = 1;
pub const E_DUMP_TX_FIFO_FLUSH: u64 = 2;
pub const E_FW_CTXT_ACTION_ADD: u64 = 1;
pub const E_FW_CTXT_ACTION_INVALID: u64 = 0;
pub const E_FW_CTXT_ACTION_MODIFY: u64 = 2;
pub const E_FW_CTXT_ACTION_REMOVE: u64 = 3;
pub const E_FW_CTXT_COLOR_MSK: u64 = 65280;
pub const E_FW_CTXT_COLOR_POS: u64 = 8;
pub const E_FW_CTXT_ID_INVALID: u64 = 255;
pub const E_FW_CTXT_ID_MSK: u64 = 255;
pub const E_FW_CTXT_ID_POS: u64 = 0;
pub const E_FW_CTXT_INVALID: u64 = 4294967295;
pub const E_FW_MAC_TYPE_AUX: u64 = 1;
pub const E_FW_MAC_TYPE_BSS_STA: u64 = 5;
pub const E_FW_MAC_TYPE_FIRST: u64 = 1;
pub const E_FW_MAC_TYPE_GO: u64 = 8;
pub const E_FW_MAC_TYPE_IBSS: u64 = 4;
pub const E_FW_MAC_TYPE_LISTENER: u64 = 2;
pub const E_FW_MAC_TYPE_NAN: u64 = 9;
pub const E_FW_MAC_TYPE_P2P_DEVICE: u64 = 6;
pub const E_FW_MAC_TYPE_P2P_STA: u64 = 7;
pub const E_FW_MAC_TYPE_PIBSS: u64 = 3;
pub const E_IWL_ALWAYS_LONG_GROUP: u64 = 1;
pub const E_IWL_CHANNEL_FLAG_ACCURATE_EBS: u64 = 2;
pub const E_IWL_CHANNEL_FLAG_EBS: u64 = 1;
pub const E_IWL_CHANNEL_FLAG_EBS_ADD: u64 = 4;
pub const E_IWL_CHANNEL_FLAG_PRE_SCAN_PASSIVE2ACTIVE: u64 = 8;
pub const E_IWL_MAX_SCHED_SCAN_PLANS: u64 = 2;
pub const E_IWL_PHY_CHANNEL_MODE20: u64 = 0;
pub const E_IWL_RATE_1M_PLCP: u64 = 10;
pub const E_IWL_RATE_6M_PLCP: u64 = 13;
pub const E_IWL_SCAN_PRIORITY_EXT_0_LOWEST: u64 = 0;
pub const E_IWL_SCAN_PRIORITY_EXT_1: u64 = 1;
pub const E_IWL_SCAN_PRIORITY_EXT_2: u64 = 2;
pub const E_IWL_SCAN_PRIORITY_EXT_3: u64 = 3;
pub const E_IWL_SCAN_PRIORITY_EXT_4: u64 = 4;
pub const E_IWL_SCAN_PRIORITY_EXT_5: u64 = 5;
pub const E_IWL_SCAN_PRIORITY_EXT_6: u64 = 6;
pub const E_IWL_SCAN_PRIORITY_EXT_7_HIGHEST: u64 = 7;
pub const E_IWL_SCAN_PRIORITY_HIGH: u64 = 2;
pub const E_IWL_SCAN_PRIORITY_LOW: u64 = 0;
pub const E_IWL_SCAN_PRIORITY_MEDIUM: u64 = 1;
pub const E_IWL_SCAN_REQ_UMAC_SIZE_V7: u64 = 48;
pub const E_IWL_STA_AUX_ACTIVITY: u64 = 4;
pub const E_IWL_STA_LINK: u64 = 0;
pub const E_IWL_TID_NON_QOS: u64 = 0;
pub const E_IWL_UMAC_SCAN_FLAG_PREEMPTIVE: u64 = 1;
pub const E_IWL_UMAC_SCAN_FLAG_START_NOTIF: u64 = 2;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_ADAPTIVE_DWELL: u64 = 8192;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_EXTENDED_DWELL: u64 = 1024;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_FRAGMENTED: u64 = 128;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_ITER_COMPLETE: u64 = 32;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_LMAC2_FRAGMENTED: u64 = 2048;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_MATCH: u64 = 512;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_MAX_CHNL_TIME: u64 = 16384;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_MULTIPLE_SSID: u64 = 64;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_OVER_BT: u64 = 2;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_PASSIVE: u64 = 8;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_PASS_ALL: u64 = 4;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_PERIODIC: u64 = 1;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_PRE_CONNECT: u64 = 16;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_PROB_REQ_DEFER_SUPP: u64 = 1024;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_PROB_REQ_HIGH_TX_RATE: u64 = 32768;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_RRM_ENABLED: u64 = 256;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_6GHZ_PASSIVE_SCAN: u64 = 8192;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_6GHZ_PASSIVE_SCAN_FILTER_IN: u64 = 16384;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_ADAPTIVE_DWELL: u64 = 128;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_FORCE_PASSIVE: u64 = 2048;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_FRAGMENTED_LMAC1: u64 = 8;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_FRAGMENTED_LMAC2: u64 = 16;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_MATCH: u64 = 32;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_MULTI_SSID: u64 = 1024;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_NTFY_ITER_COMPLETE: u64 = 4;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_NTF_START: u64 = 512;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_OCE: u64 = 32768;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_PASS_ALL: u64 = 2;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_PERIODIC: u64 = 1;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_PREEMPTIVE: u64 = 256;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_TRIGGER_UHB_SCAN: u64 = 4096;
pub const E_IWL_UMAC_SCAN_GEN_FLAGS_V2_USE_ALL_RX_CHAINS: u64 = 64;
pub const E_MAC_FILTER_ACCEPT_GRP: u64 = 4;
pub const E_MAC_FILTER_DIS_DECRYPT: u64 = 8;
pub const E_MAC_FILTER_DIS_GRP_DECRYPT: u64 = 16;
pub const E_MAC_FILTER_IN_11AX: u64 = 16384;
pub const E_MAC_FILTER_IN_BEACON: u64 = 64;
pub const E_MAC_FILTER_IN_CONTROL_AND_MGMT: u64 = 2;
pub const E_MAC_FILTER_IN_CRC32: u64 = 2048;
pub const E_MAC_FILTER_IN_PROBE_REQUEST: u64 = 4096;
pub const E_MAC_FILTER_IN_PROMISC: u64 = 1;
pub const E_MAC_FILTER_OUT_BCAST: u64 = 256;
pub const E_MAC_FLG_SHORT_PREAMBLE: u64 = 32;
pub const E_MAC_FLG_SHORT_SLOT: u64 = 16;
pub const E_MAC_QOS_FLG_TGN: u64 = 2;
pub const E_MAC_QOS_FLG_TXOP_TYPE: u64 = 16;
pub const E_MAC_QOS_FLG_UPDATE_EDCA: u64 = 1;
pub const E_PHY_BAND_24: u64 = 1;
pub const E_PHY_BAND_5: u64 = 0;
pub const E_PHY_BAND_6: u64 = 2;
pub const E_PM_FRAME_ASSOC: u64 = 3;
pub const E_PM_FRAME_MGMT: u64 = 2;
pub const E_PM_FRAME_NONE: u64 = 0;
pub const E_PROBE_OPTION_MAX: u64 = 20;
pub const E_RATE_MCS_ANT_A_MSK: u64 = 16384;
pub const E_RATE_MCS_ANT_POS: u64 = 14;
pub const E_RATE_MCS_CCK_MSK_V1: u64 = 512;
pub const E_RX_MPDU_RES_STATUS_CRC_OK: u64 = 1;
pub const E_RX_MPDU_RES_STATUS_OVERRUN_OK: u64 = 2;
pub const E_SCAN_CONFIG_FLAG_ACTIVATE: u64 = 1;
pub const E_SCAN_CONFIG_FLAG_ALLOW_CHUB_REQS: u64 = 8;
pub const E_SCAN_CONFIG_FLAG_CLEAR_CAM_MODE: u64 = 524288;
pub const E_SCAN_CONFIG_FLAG_CLEAR_FRAGMENTED: u64 = 131072;
pub const E_SCAN_CONFIG_FLAG_CLEAR_LMAC2_FRAGMENTED: u64 = 8388608;
pub const E_SCAN_CONFIG_FLAG_CLEAR_PROMISC_MODE: u64 = 2097152;
pub const E_SCAN_CONFIG_FLAG_DEACTIVATE: u64 = 2;
pub const E_SCAN_CONFIG_FLAG_FORBID_CHUB_REQS: u64 = 4;
pub const E_SCAN_CONFIG_FLAG_SET_ALL_TIMES: u64 = 2048;
pub const E_SCAN_CONFIG_FLAG_SET_AUX_STA_ID: u64 = 1024;
pub const E_SCAN_CONFIG_FLAG_SET_CAM_MODE: u64 = 262144;
pub const E_SCAN_CONFIG_FLAG_SET_CHANNEL_FLAGS: u64 = 8192;
pub const E_SCAN_CONFIG_FLAG_SET_EFFECTIVE_TIMES: u64 = 4096;
pub const E_SCAN_CONFIG_FLAG_SET_FRAGMENTED: u64 = 65536;
pub const E_SCAN_CONFIG_FLAG_SET_LEGACY_RATES: u64 = 16384;
pub const E_SCAN_CONFIG_FLAG_SET_LMAC2_FRAGMENTED: u64 = 4194304;
pub const E_SCAN_CONFIG_FLAG_SET_MAC_ADDR: u64 = 32768;
pub const E_SCAN_CONFIG_FLAG_SET_PROMISC_MODE: u64 = 1048576;
pub const E_SCAN_CONFIG_FLAG_SET_RX_CHAINS: u64 = 512;
pub const E_SCAN_CONFIG_FLAG_SET_TX_CHAINS: u64 = 256;
pub const E_SCAN_CONFIG_RATE_11M: u64 = 2048;
pub const E_SCAN_CONFIG_RATE_12M: u64 = 4;
pub const E_SCAN_CONFIG_RATE_18M: u64 = 8;
pub const E_SCAN_CONFIG_RATE_1M: u64 = 256;
pub const E_SCAN_CONFIG_RATE_24M: u64 = 16;
pub const E_SCAN_CONFIG_RATE_2M: u64 = 512;
pub const E_SCAN_CONFIG_RATE_36M: u64 = 32;
pub const E_SCAN_CONFIG_RATE_48M: u64 = 64;
pub const E_SCAN_CONFIG_RATE_54M: u64 = 128;
pub const E_SCAN_CONFIG_RATE_5M: u64 = 1024;
pub const E_SCAN_CONFIG_RATE_6M: u64 = 1;
pub const E_SCAN_CONFIG_RATE_9M: u64 = 2;
pub const E_SCAN_OFFLOAD_PROBE_REQ_SIZE: u64 = 512;
pub const E_STA_FLG_AGG_MPDU_DENS_16US: u64 = 58720256;
pub const E_STA_FLG_AGG_MPDU_DENS_2US: u64 = 33554432;
pub const E_STA_FLG_AGG_MPDU_DENS_4US: u64 = 41943040;
pub const E_STA_FLG_AGG_MPDU_DENS_8US: u64 = 50331648;
pub const E_STA_FLG_AGG_MPDU_DENS_MSK: u64 = 58720256;
pub const E_STA_FLG_AGG_MPDU_DENS_SHIFT: u64 = 23;
pub const E_STA_FLG_CLASS_ASSOC: u64 = 32768;
pub const E_STA_FLG_CLASS_AUTH: u64 = 16384;
pub const E_STA_FLG_DISABLE_TX: u64 = 16;
pub const E_STA_FLG_DRAIN_FLOW: u64 = 4096;
pub const E_STA_FLG_FAT_EN_160MHZ: u64 = 201326592;
pub const E_STA_FLG_FAT_EN_20MHZ: u64 = 0;
pub const E_STA_FLG_FAT_EN_40MHZ: u64 = 67108864;
pub const E_STA_FLG_FAT_EN_80MHZ: u64 = 134217728;
pub const E_STA_FLG_FAT_EN_MSK: u64 = 201326592;
pub const E_STA_FLG_MAX_AGG_SIZE_1024K: u64 = 3670016;
pub const E_STA_FLG_MAX_AGG_SIZE_128K: u64 = 2097152;
pub const E_STA_FLG_MAX_AGG_SIZE_16K: u64 = 524288;
pub const E_STA_FLG_MAX_AGG_SIZE_256K: u64 = 2621440;
pub const E_STA_FLG_MAX_AGG_SIZE_2M: u64 = 4194304;
pub const E_STA_FLG_MAX_AGG_SIZE_32K: u64 = 1048576;
pub const E_STA_FLG_MAX_AGG_SIZE_4M: u64 = 4718592;
pub const E_STA_FLG_MAX_AGG_SIZE_512K: u64 = 3145728;
pub const E_STA_FLG_MAX_AGG_SIZE_64K: u64 = 1572864;
pub const E_STA_FLG_MAX_AGG_SIZE_8K: u64 = 0;
pub const E_STA_FLG_MAX_AGG_SIZE_MSK: u64 = 7864320;
pub const E_STA_FLG_MAX_AGG_SIZE_SHIFT: u64 = 19;
pub const E_STA_FLG_MIMO_EN_MIMO2: u64 = 268435456;
pub const E_STA_FLG_MIMO_EN_MIMO3: u64 = 536870912;
pub const E_STA_FLG_MIMO_EN_MSK: u64 = 805306368;
pub const E_STA_FLG_MIMO_EN_SISO: u64 = 0;
pub const E_STA_FLG_PAN: u64 = 8192;
pub const E_STA_FLG_PS: u64 = 256;
pub const E_STA_FLG_REDUCED_TX_PWR_CTRL: u64 = 8;
pub const E_STA_FLG_REDUCED_TX_PWR_DATA: u64 = 64;
pub const E_STA_FLG_RTS_MIMO_PROT: u64 = 131072;
pub const E_STA_MODIFY_ADD_BA_TID: u64 = 8;
pub const E_STA_MODIFY_PROT_TH: u64 = 64;
pub const E_STA_MODIFY_QUEUES: u64 = 128;
pub const E_STA_MODIFY_QUEUE_REMOVAL: u64 = 1;
pub const E_STA_MODIFY_REMOVE_BA_TID: u64 = 16;
pub const E_STA_MODIFY_SLEEPING_STA_TX_COUNT: u64 = 32;
pub const E_STA_MODIFY_TID_DISABLE_TX: u64 = 2;
pub const E_STA_MODIFY_UAPSD_ACS: u64 = 4;
pub const E_TE_BSS_STA_AGGRESSIVE_ASSOC: u64 = 0;
pub const E_TE_V2_ABSENCE: u64 = 32768;
pub const E_TE_V2_ABSENCE_POS: u64 = 15;
pub const E_TE_V2_DEFAULT_POLICY: u64 = 0;
pub const E_TE_V2_DEP_OTHER: u64 = 4096;
pub const E_TE_V2_FRAG_DUAL: u64 = 2;
pub const E_TE_V2_FRAG_ENDLESS: u64 = 255;
pub const E_TE_V2_FRAG_MAX: u64 = 254;
pub const E_TE_V2_FRAG_NONE: u64 = 0;
pub const E_TE_V2_FRAG_SINGLE: u64 = 1;
pub const E_TE_V2_NOTIF_HOST_EVENT_END: u64 = 2;
pub const E_TE_V2_NOTIF_HOST_EVENT_START: u64 = 1;
pub const E_TE_V2_NOTIF_HOST_FRAG_END: u64 = 32;
pub const E_TE_V2_NOTIF_HOST_FRAG_START: u64 = 16;
pub const E_TE_V2_NOTIF_INTERNAL_EVENT_END: u64 = 8;
pub const E_TE_V2_NOTIF_INTERNAL_EVENT_START: u64 = 4;
pub const E_TE_V2_NOTIF_INTERNAL_FRAG_END: u64 = 128;
pub const E_TE_V2_NOTIF_INTERNAL_FRAG_START: u64 = 64;
pub const E_TE_V2_PLACEMENT_POS: u64 = 12;
pub const E_TE_V2_REPEAT_ENDLESS: u64 = 255;
pub const E_TE_V2_REPEAT_MAX: u64 = 254;
pub const E_TE_V2_START_IMMEDIATELY: u64 = 2048;
pub const E_TX_CMD_FLG_ACK: u64 = 8;
pub const E_TX_CMD_FLG_BAR: u64 = 64;
pub const E_TX_CMD_FLG_BT_DIS: u64 = 4096;
pub const E_TX_CMD_FLG_BT_PRIO_MASK: u64 = 6144;
pub const E_TX_CMD_FLG_BT_PRIO_POS: u64 = 11;
pub const E_TX_CMD_FLG_CALIB: u64 = 131072;
pub const E_TX_CMD_FLG_CSI_FDBK2HOST: u64 = 1024;
pub const E_TX_CMD_FLG_DUR: u64 = 33554432;
pub const E_TX_CMD_FLG_EXEC_PAPD: u64 = 134217728;
pub const E_TX_CMD_FLG_FW_DROP: u64 = 67108864;
pub const E_TX_CMD_FLG_HCCA_CHUNK: u64 = 2147483648;
pub const E_TX_CMD_FLG_HT_NDPA: u64 = 512;
pub const E_TX_CMD_FLG_KEEP_SEQ_CTL: u64 = 262144;
pub const E_TX_CMD_FLG_MH_PAD: u64 = 1048576;
pub const E_TX_CMD_FLG_MORE_FRAG: u64 = 16384;
pub const E_TX_CMD_FLG_PAPD_TYPE: u64 = 268435456;
pub const E_TX_CMD_FLG_PROT_REQUIRE: u64 = 1;
pub const E_TX_CMD_FLG_RESP_TO_DRV: u64 = 2097152;
pub const E_TX_CMD_FLG_SEQ_CTL: u64 = 8192;
pub const E_TX_CMD_FLG_STA_RATE: u64 = 16;
pub const E_TX_CMD_FLG_TKIP_MIC_DONE: u64 = 8388608;
pub const E_TX_CMD_FLG_TSF: u64 = 65536;
pub const E_TX_CMD_FLG_TXOP_PROT: u64 = 128;
pub const E_TX_CMD_FLG_VHT_NDPA: u64 = 256;
pub const E_TX_CMD_FLG_WRITE_TX_POWER: u64 = 2;
pub const E_TX_CMD_OFFLD_AMSDU: u64 = 14;
pub const E_TX_CMD_OFFLD_IP_HDR: u64 = 0;
pub const E_TX_CMD_OFFLD_L3_EN: u64 = 7;
pub const E_TX_CMD_OFFLD_L4_EN: u64 = 6;
pub const E_TX_CMD_OFFLD_MH_SIZE: u64 = 8;
pub const E_TX_CMD_OFFLD_PAD: u64 = 13;
pub const E_TX_STATUS_DIRECT_DONE: u64 = 2;
pub const E_TX_STATUS_SUCCESS: u64 = 1;
