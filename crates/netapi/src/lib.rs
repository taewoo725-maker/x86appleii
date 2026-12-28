// made in Kim.T.W. 수정일 : 2026-12-26
//! 플랫폼과 기계 코어 사이의 네트워크 약속. NEWmsx 1.0.2 `msx-core` 에서 옮김 (동작은 그대로).
//! 플랫폼 크레이트(net·io-boot)가 기계 코어에 의존하지 않게 하려고 따로 둔다.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod netboot;
pub mod netcard;
pub mod rtc;
