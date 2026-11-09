# X86APPLEII

만든이: KimTaeWoo · 도와준이: Lee.J.H

Apple ][ · ][+ · //e · //c 에뮬레이터. Windows 같은 OS 없이 USB 메모리로 PC를 바로 켜서 돌아갑니다 (UEFI 전용, 2.9.9부터).

- 본체: `\EFI\BOOT\BOOTX64.EFI` (x86-64 UEFI, Secure Boot 끔)
- 메뉴 F11, 디스크 F1 · F3 · F4, 진단 키트 Ctrl+F6
- 마우스는 Apple II 안에서만 (마우스 카드 · //c · 조이스틱 = 마우스)

## 빌드

필요한 것: clang · lld-link(UEFI 본체), gcc(호스트 시험), nasm, cc65(ca65 · ld65, 시험 디스크), python3, mtools, dosfstools(mkfs.fat)

```
make test          # 호스트 시험
make efi           # build/BOOTX64.EFI
make image         # build/a2.img (64 MiB, USB에 그대로 기록)
make qemu-uefi     # QEMU(OVMF)로 부팅
```

## ROM과 디스크

Apple ROM과 디스크 이미지는 이 저장소에 들어 있지 않습니다. 본인 기기의 ROM을 USB의 `\SystemROMS`에, 디스크를 `\DISKS` · `\HARDDISK`에 넣어 쓰세요 (`make image ROMDIR=... DISKDIR=...`).

## 문서

`docs/` — 설계서 · 요구사항서 · 시험 PC 목록

## 라이선스

GPL v3 (`LICENSE.TXT`, `라이선스.txt`). 함께 쓰는 코드·글꼴의 라이선스는 `LICENSES/`, `third_party/NOTICE.txt`.

Copyright (C) 2026 Kimtaewoo
