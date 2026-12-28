// made in Kim.T.W. 수정일 : 2026-12-19
//! QEMUTEST_v5.DRV — 표의 종류가 SOUND (WIFI 폴더에 놓이면 거절돼야 함)
#![cfg_attr(target_os = "uefi", no_std)]
#![cfg_attr(target_os = "uefi", no_main)]

drv_qemutest_v1::qemutest_block!(drv_qemutest_v1::Mode::Ok, drvabi::CLASS_SOUND, 1, 5);
