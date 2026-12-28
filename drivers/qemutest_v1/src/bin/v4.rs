// made in Kim.T.W. 수정일 : 2026-12-19
//! QEMUTEST_v4.DRV — 켜기 됨 (보호 안 된 시험 판 — 지문 잠금 뒤 다른 후보 시험)
#![cfg_attr(target_os = "uefi", no_std)]
#![cfg_attr(target_os = "uefi", no_main)]

drv_qemutest_v1::qemutest_block!(drv_qemutest_v1::Mode::Ok, drvabi::CLASS_WIFI, 1, 4);
