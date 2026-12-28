// made in Kim.T.W. 수정일 : 2026-12-19
//! QEMUTEST_v7.DRV — open 이 실패를 돌려준다
#![cfg_attr(target_os = "uefi", no_std)]
#![cfg_attr(target_os = "uefi", no_main)]

drv_qemutest_v1::qemutest_block!(drv_qemutest_v1::Mode::OpenFail, drvabi::CLASS_WIFI, 1, 7);
