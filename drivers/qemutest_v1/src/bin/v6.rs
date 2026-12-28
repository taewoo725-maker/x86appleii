// made in Kim.T.W. 수정일 : 2026-12-19
//! QEMUTEST_v6.DRV — 표가 ABI 판 2 를 알린다 (본체보다 새 판 — 앞부분 v1 모양으로 받는지)
#![cfg_attr(target_os = "uefi", no_std)]
#![cfg_attr(target_os = "uefi", no_main)]

drv_qemutest_v1::qemutest_block!(drv_qemutest_v1::Mode::Ok, drvabi::CLASS_WIFI, 2, 6);
