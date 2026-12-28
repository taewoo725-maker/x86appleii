<!-- made in Kim.T.W. 수정일 : 2026-12-28 -->
# X86APPLEII R

만든이: KimTaeWoo · 도와준이: Lee.J.H

Apple II 계열 에뮬레이터. 운영체제 없이 USB 메모리로 PC 를 바로 켜서 돌아갑니다 (x86-64 UEFI, CSM 끔, Secure Boot 끔).
3.0.0 부터 Rust 로 다시 만든 판입니다. 이전의 C 판(2.9.10 까지)은 이 저장소의 앞 기록과 `X86APPLEII` 태그에 있습니다.

- 기종: Apple ][+ · //e · //e Enhanced · //c · //c+ · IIgs (ROM 01) · Laser 128 · 128EX · 128EX2
- 메뉴 F10, 디스크 F3 · F4, MIDI 전면창 F9, 진단 화면 Ctrl+F6
- 자세한 설명: [읽어주세요.md](읽어주세요.md), 달라진 것: [docs/판기록.md](docs/판기록.md)
- 실제 PC 에서 확인하지 않은 기능이 있습니다. 대부분은 가상 PC(QEMU)에서만 시험했습니다.

## 빌드

Rust(`rust-toolchain.toml` 의 판)가 필요합니다. 의존 크레이트는 `vendor/` 에 있어 인터넷 없이 빌드합니다.

```
cargo build --release --offline -p a2-shell --bin x86apple2 --target x86_64-unknown-uefi
cargo test --release --offline -p a2-core -p a2-midi -p a2-shell --lib
```

## ROM 과 디스크

Apple ROM, MIDI 음원 ROM, 디스크 이미지는 이 저장소에 들어 있지 않습니다. 본인이 가진 것을 USB 의 `SystemROMS\`, `MidiSound\`, `Storage Device\` 에 넣어 씁니다.

## 라이선스

GPL-3.0-or-later. [LICENSE.txt](LICENSE.txt), [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)
