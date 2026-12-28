// made in Kim.T.W. 수정일 : 2026-12-19
//! QEMUTEST_v3.DRV — 켜기 안에서 영영 멈춘다 (시도 중 표시 → 다음 부팅에 건너뛰기 시험)
#![cfg_attr(target_os = "uefi", no_std)]
#![cfg_attr(target_os = "uefi", no_main)]

drv_qemutest_v1::qemutest_block!(drv_qemutest_v1::Mode::HangStart, drvabi::CLASS_WIFI, 1, 3);
