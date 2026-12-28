// made in Kim.T.W. 수정일 : 2026-12-19
//! QEMUTEST_v1.DRV — 켜기 됨, 공유기와 4-way 까지 (보호 판으로 쓰는 것)
#![cfg_attr(target_os = "uefi", no_std)]
#![cfg_attr(target_os = "uefi", no_main)]

drv_qemutest_v1::qemutest_block!(drv_qemutest_v1::Mode::Ok, drvabi::CLASS_WIFI, 1, 1);
