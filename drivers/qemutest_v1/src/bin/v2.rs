// made in Kim.T.W. 수정일 : 2026-12-19
//! QEMUTEST_v2.DRV — edu 확인 뒤 켜기 실패를 돌려준다 (같은 부팅 안 대신 쓰기 시험)
#![cfg_attr(target_os = "uefi", no_std)]
#![cfg_attr(target_os = "uefi", no_main)]

drv_qemutest_v1::qemutest_block!(drv_qemutest_v1::Mode::FailStart, drvabi::CLASS_WIFI, 1, 2);
