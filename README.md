<!-- made in Kim.T.W. 수정일 : 2026-12-29 -->
# X86APPLEII (X86APPLEII R)

**PC 를 켜면 바로 Apple II 가 뜨는 UEFI 에뮬레이터**

윈도도 리눅스도 필요 없습니다. USB 메모리 하나 꽂으면, 확장 카드와 MIDI 음원 장비까지 갖춘 Apple II 가 됩니다.
Apple ][, ][+, //e, //c, //c+, IIgs, Laser 128 계열의 프로그램을 키보드·마우스·게임패드로 즐깁니다.

![X86APPLEII 첫 화면 (자체 대체 ROM)](docs/img/boot.png)

- **설명:** [읽어주세요.md](읽어주세요.md)
- **달라진 것:** [docs/판기록.md](docs/판기록.md)
- **설계서:** [docs/설계서.md](docs/설계서.md)
- **내려받기:** [Releases](../../releases/latest)

## 새 소식 — 3.3.1

- 부팅 타이틀의 컴퓨터를 화면 가운데로 맞췄습니다.

## 3.3.0 의 소식

- **내 구성:** 기종·슬롯 카드·디스크·하드·ROM 을 이름 붙여 여러 개 저장하고, 고르면 그대로 부팅합니다.
- **Phasor 사운드 카드:** 12음 (Mockingboard 호환). 음성 칩은 없습니다.
- **ROM 고르기:** 기종마다 쓸 ROM 파일을 고릅니다.
- **설정 위치:** 기종별 설정이 `SystemROMS\기종이름\기종이름.ini` 로 옮겨졌습니다. 예전 `INI` 폴더의 값은 처음 켤 때 옮겨 적습니다.
- **메뉴:** 하드 디스크 창이 바로 열리고, 창을 닫으면 앞의 메뉴 자리로 돌아갑니다.
- 확인하지 못한 것: 실제 PC (가상 PC 에서만 확인)

## 3.1.9 의 소식

- **원조 Apple ][ (Integer BASIC):** 켜면 `*` 모니터가 뜹니다. `Ctrl+B` 로 BASIC, `6 Ctrl+P` 다음 Enter 로 디스크 부팅.
- **Win+H 도움말:** 지금 열린 화면이 무엇이고 어떻게 쓰는지 설명합니다.
- **디스크:** 복사 방지 `.woz`, 압축 `.gz`(읽기 전용), 드라이브 1↔2 맞바꾸기, 10 MB 새 하드 만들기
- **그 밖:** 6502 디버거, 화면 글자 저장, 슬롯 구성 저장·불러오기, 드라이브 소리, 섀도 마스크
- **ROM 폴더:** `SystemROMS\기종이름` 과 `SystemROMS\Common` 에 나눠 담을 수 있습니다.
- 확인하지 못한 것: 실제 PC (가상 PC 에서만 확인)

## 3.1.5 의 소식

- **무선랜:** F10 → 설정 → 네트워크 → 무선 네트워크에서 공유기에 접속합니다. 실제 무선 카드로는 아직 확인하지 않았습니다.
- **F9 MIDI 전면창:** 어느 기종에서나 MIDI 카드 없이 곡을 연주합니다.

## 3.1.3 의 소식

- **고침:** 상태 저장 멈춤(Disk II 두 장), //c 하드 디스크 빠짐, 같은 디스크 두 번 넣기, 디스크 창의 F3·F4, 녹음 저장, 2페이지 화면, Laser 부팅 순서
- **고침:** 유선랜이 꺼져 있어 Uthernet II 가 통신하지 못하던 것 — 실제 통신은 아직 확인하지 않았습니다.
- **바로잡음:** 무선랜은 아직 안 됩니다. 전에 된다고 적은 것은 잘못입니다.

## 3.1.2 의 소식

![부팅 화면](docs/img/title_steps.png)

- **부팅 화면:** 어두운 방에서 모니터가 켜지고, 방이 밝아진 뒤 모니터 속으로 들어가 Apple II 가 시작됩니다.
- **고침:** 기종을 고르면 멈추던 문제
- **디스크·하드 디스크 창:** F3 이나 파일 - 디스크를 누르면 창이 먼저 열리고 거기서 넣습니다. 하드 디스크를 넣는 움직임이 생겼습니다.
- 확인하지 못한 것: 가상 PC(QEMU)에서만 확인했고 실제 PC 에서는 확인하지 않았습니다.

## 3.1.0 의 소식


- **Rust 로 다시 만들었습니다.** 이전 C 판(2.9.10 까지)은 이 저장소의 앞 기록과 `X86APPLEII` 태그에 있습니다.
- **X86MSX 식 메뉴(F10)** 와 **슬롯 구성** 화면: 꽂은 카드만 동작합니다.
- 기종 추가: **Apple //c+**, **Laser 128 · 128EX · 128EX2**, **Apple IIgs**
- 카드: 듀얼 Mockingboard, 80칸(Videx), Disk II 두 장, S.A.M., Grappler+, Passport MIDI, Uthernet II
- **MIDI 음원과 전면창(F9)**, MIDI 믹서, 소리 믹서, 조이스틱·마우스 창, 영상 녹화
- 확인하지 못한 것: 대부분 가상 PC(QEMU)로 시험했고, 실제 PC 에서 확인하지 않은 기능이 있습니다.

## 장점

- **켜면 바로 Apple II:** 남는 PC 나 노트북이 Apple II 전용기가 됩니다.
- **ROM 이 없어도 켜짐:** 자체 대체 ROM 으로 켜집니다. BASIC 을 쓰려면 본인이 가진 Apple ROM 을 넣습니다.
- **Apple II 의 여러 세대:** ][+ 부터 IIgs(GS/OS 데스크톱)까지, Laser 128 호환기까지.
- **풍부한 확장 카드:** Mockingboard, Z80(CP/M), 80칸, 하드 디스크, 시계, 직렬·프린터, 마우스, 네트워크
- **PC 하드웨어를 넓게 지원:** X86MSX 와 같은 드라이버를 씁니다 ([지원 하드웨어](#지원-하드웨어))
- **쓰기 편함:** 상태 저장, 화면 저장(PNG)·영상 녹화, 텍스트 붙여넣기, 새 디스크 만들기, 카세트 녹음기

<img src="docs/img/menu.png" width="560" alt="F10 메뉴">

<img src="docs/img/slots.png" width="560" alt="슬롯 구성 화면">

## 기종

| 기종 | 내용 | 필요한 ROM (`SystemROMS\`) |
|---|---|---|
| Apple ][ | Integer BASIC, 처음 모니터 | `APPLE2O.ROM` |
| Apple ][+ | 슬롯 0~7 | `APPLE2P.ROM` (없으면 대체 ROM) |
| Apple //e · //e Enhanced | 80열, 더블 HiRes, 보조 메모리 | `APPLE2EU.ROM` · `APPLE2E.ROM` |
| Apple //c · //c+ | 내장 드라이브·직렬·마우스, //c+ 는 4 MHz 와 3.5 드라이브 | `APPLE2C.ROM` · `APPLE2CP.ROM` |
| Apple IIgs (ROM 01) | Super Hi-Res, Ensoniq 소리, GS/OS | `APPLE2GS.ROM` |
| Laser 128 · 128EX · 128EX2 | VTech 의 //c 호환기 | `LASER128*.ROM` |

ROM 은 `SystemROMS\` 바로 아래에 두거나 기종 폴더(`Apple II`, `Apple II+`, `Apple IIe`, `Apple IIe Enhanced`, `Apple IIc`, `Apple IIc Plus`, `Apple IIgs`, `Laser 128`, `Laser 128EX`, `Laser 128EX2`)에 나눠 담습니다. 여러 기종이 같이 쓰는 ROM 은 `Common` 폴더입니다.

## X86APPLEII 의 특징

### 1. 운영체제 없이, PC 가 곧 Apple II
펌웨어(UEFI)에서 바로 시작합니다. 유선랜·소리·터치패드 드라이버를 직접 가지고 있고, `DRV\` 의 블록 파일로 끼워 넣습니다.

### 2. MIDI 음원 장비가 안에
MT-32, CM-32L, CM-64, SC-55, SC-88, SC-8850, JV-1080, XV-3080 같은 음원을 안에서 돌립니다. (음원 롬은 따로 준비)
MIDI 카드를 슬롯에 꽂으면 Apple 프로그램의 MIDI 가 이 음원으로 납니다.

### 3. 실제 장비처럼 보이는 음원 앞면
**F9** 를 누르면 음원의 앞면이 나오고, USB 의 `.mid` 파일을 골라 연주합니다.
MIDI 카드가 없을 때는 **Home** 으로 음원을 고릅니다 (롬이 없는 음원은 흐림).

<img src="docs/img/midi_mt32.png" width="760" alt="MT-32 전면창">

<img src="docs/img/midi_select.png" width="760" alt="음원 고르기">

### 4. 꽂은 카드만 동작하는 슬롯
기종마다 슬롯 구성이 따로 저장됩니다. 빈 슬롯은 실기처럼 비어 있습니다.

## 써 보기

1. 64비트 PC (UEFI), FAT32 USB 메모리, 키보드를 준비합니다.
2. 릴리스의 `full` zip 을 USB 맨 위에 풉니다.
3. PC 설정에서 Secure Boot 와 CSM 을 끄고 USB 로 부팅합니다.
4. 디스크 이미지는 `Storage Device\DISK\`, 하드 이미지는 `Storage Device\HARDDISK\` 에 넣습니다.

| 키 | 하는 일 |
|---|---|
| F10 | 메뉴 |
| Win+H | 지금 화면의 도움말 |
| F3 · F4 | 드라이브 1·2 디스크 (Ctrl 을 함께 누르면 하드 디스크) |
| F12 · Ctrl+F12 | 리셋 · 전원 다시 켜기 |
| F9 | MIDI 전면창 |
| F8 · F7 | 빠른 저장 · 빠른 불러오기 |
| F5 | 모니터 색 (컬러·흑백·녹색·호박색) |
| PrtSc · Shift+PrtSc | 화면 저장 · 영상 녹화 |

Apple ROM, MIDI 음원 ROM, 디스크 이미지는 들어 있지 않습니다. 본인이 가진 것을 넣어 씁니다.

## 지원 하드웨어

X86MSX 에서 개발한 드라이버를 함께 씁니다. **X86APPLEII 에서는 실제 PC 로 칩마다 확인하지 않았습니다.**
X86MSX 에서의 확인 상태는 [X86MSX 지원 하드웨어 표](https://github.com/taewoo725-maker/NEWX86MSX#지원-하드웨어)에 있습니다.

| 종류 | 지원 |
|---|---|
| 무선랜 | 설정 → 네트워크 → 무선 네트워크… (지원하는 PCI·USB 무선 카드). **실기에서 확인하지 않았습니다** |
| 유선랜 | Realtek RTL8168·8125, Intel e1000·e1000e |
| 소리 | HD Audio 내장·HDMI, ALC298 앰프, USB 사운드카드, virtio-snd |
| 입력 | USB 키보드·마우스·게임패드, PS/2, 노트북 터치패드 |

## 아직 안 되는 것

- `.d13` (13섹터) 디스크, Uthernet II 의 MACRAW 방식
- IIgs 디버거, 가상 하드에서 GS/OS
- MIDI 설정의 공간 음향·MIDI IN·녹음기

## 소스에서 만들기

Rust 도구 모음은 `rust-toolchain.toml` 에 적혀 있습니다. 의존 크레이트는 `vendor/` 에 있어 인터넷 없이 빌드합니다.

```
cargo build --release --offline -p a2-shell --bin x86apple2 --target x86_64-unknown-uefi
cargo test --release --offline -p a2-core -p a2-midi -p a2-shell --lib
```

만들어진 `target/x86_64-unknown-uefi/release/x86apple2.efi` 를 USB 의 `EFI/BOOT/BOOTX64.EFI` 로 복사하고, `usb/DRV/` 를 USB 의 `DRV/` 로 복사합니다.
ROM 은 USB 의 `SystemROMS/` 에 넣습니다.

드라이버 블록 소스는 `drivers/<칩>_v1/` 에 있습니다. 블록과 펌웨어(라이선스 글 포함)는 `usb/DRV/` 에 있습니다.

## 라이선스

GNU GPL v3 이상 ([LICENSE.txt](LICENSE.txt)). 함께 쓴 코드의 출처는 [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) 에 있습니다.
