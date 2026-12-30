<!-- made in Kim.T.W. 수정일 : 2026-12-29 -->
# X86APPLEII (X86APPLEII R)

**PC를 켜면 바로 Apple II가 시작되는 UEFI 베어메탈(bare metal) 에뮬레이터**

윈도우도 리눅스도 필요 없습니다. USB 메모리 하나만 꽂으면 PC가 확장 카드와 MIDI 음원 장비까지 갖춘 Apple II가 됩니다.
Apple ][, ][+, //e, //c, //c+, IIgs, Laser 128 계열의 프로그램을 키보드, 마우스, 게임패드로 즐길 수 있습니다.

![X86APPLEII 첫 화면 (자체 대체 ROM)](docs/img/boot.png)

- **설명:** [읽어주세요.md](읽어주세요.md)
- **달라진 것:** [docs/판기록.md](docs/판기록.md)
- **설계서:** [docs/설계서.md](docs/설계서.md)
- **내려받기:** [최신 릴리즈](../../releases/latest)
- **GitHub:** https://github.com/taewoo725-maker/x86appleii

## 새 소식 — 3.3.6

- USB 키보드에서 키를 누르고 있으면 반복됩니다. 겹쳐 누른 키와 USB 키보드 두 대의 오류를 고쳤습니다.
- 저장하다 실패하거나 끊길 때 자료를 잃을 수 있던 곳(USB, exFAT, 가상 하드, 상태 저장)을 고쳤습니다. 끄거나 기종을 바꾸기 전에 저장 실패를 알립니다.
- 가상 하드 내용이 상태를 저장할 때와 다르면, 상태를 불러온 뒤에는 파일이 깨지지 않도록 쓰기 금지가 됩니다.

## 3.3.5의 소식

- MIDI 창(F9)을 열면 CPU를 많이 쓰던 것을 고쳤습니다.
- F9를 누를 때 Apple이 MIDI를 보내고 있으면 화면이 계속 움직이고, 보내지 않으면 창을 닫을 때까지 Apple II가 잠시 멈춥니다.
- MIDI 카드 없이 연 창의 아래에 "Home 음원 목록" 안내를 넣었습니다.

## 3.3.4의 소식

- 정보 창과 설정 파일 머리말의 "도와준이" 표시를 뺐습니다. 기능은 3.3.3과 같습니다.

## 3.3.3의 소식

- 모니터에 "선명 컬러"가 생겼습니다(F5 또는 설정의 모니터 메뉴). 컬러 화면에서 작은 그림이 번져 보일 때 씁니다. 윤곽과 작은 무늬가 또렷해지고, 넓은 색 면은 컬러와 같습니다.
- `.woz` 디스크를 읽다가 멈추던 오류를 고쳤습니다. 2400 A.D.가 `ERR`를 띄우고 멈추던 문제가 해결됐습니다.

## 3.3.2의 소식

- 켤 때 [USB 폴더](#usb-폴더-구성)를 비어 있어도 모두 만듭니다.
- 옛 `DISKS` 폴더를 쓰는 USB에서 디스크가 목록에서 사라질 수 있던 것을 고쳤습니다.

## 3.3.1의 소식

- 부팅 타이틀의 컴퓨터를 화면 가운데로 맞췄습니다.

## 3.3.0의 소식

- **내 구성:** 기종·슬롯 카드·디스크·하드·ROM을 이름 붙여 여러 개 저장하고, 고르면 그대로 부팅합니다.
- **Phasor 사운드 카드:** 12음 (Mockingboard 호환). 음성 칩은 없습니다.
- **ROM 고르기:** 기종마다 쓸 ROM 파일을 고릅니다.
- **설정 위치:** 기종별 설정이 `SystemROMS\기종이름\기종이름.ini`로 옮겨졌습니다. 예전 `INI` 폴더의 값은 처음 켤 때 옮겨 적습니다.
- **메뉴:** 하드 디스크 창이 바로 열리고, 창을 닫으면 앞의 메뉴 자리로 돌아갑니다.

## 3.1.9의 소식

- **원조 Apple ][ (Integer BASIC):** 켜면 `*` 모니터가 뜹니다. `Ctrl+B`로 BASIC, `6 Ctrl+P` 다음 Enter로 디스크 부팅.
- **Win+H 도움말:** 지금 열린 화면이 무엇이고 어떻게 쓰는지 설명합니다.
- **디스크:** 복사 방지 `.woz`, 압축 `.gz`(읽기 전용), 드라이브 1↔2 맞바꾸기, 10 MB 새 하드 만들기
- **그 밖:** 6502 디버거, 화면 글자 저장, 슬롯 구성 저장·불러오기, 드라이브 소리, 섀도 마스크
- **ROM 폴더:** `SystemROMS\기종이름`과 `SystemROMS\Common`에 나눠 담을 수 있습니다.

## 3.1.5의 소식

- **무선랜:** F10 → 설정 → 네트워크 → 무선 네트워크에서 공유기에 접속합니다.
- **F9 MIDI 전면창:** 어느 기종에서나 MIDI 카드 없이 곡을 연주합니다.

## 3.1.3의 소식

- **고침:** 상태 저장 멈춤(Disk II 두 장), //c 하드 디스크 빠짐, 같은 디스크 두 번 넣기, 디스크 창의 F3·F4, 녹음 저장, 2페이지 화면, Laser 부팅 순서
- **고침:** 유선랜이 꺼져 있어 Uthernet II가 통신하지 못하던 것
- **바로잡음:** 무선랜은 아직 안 됩니다. 전에 된다고 적은 것은 잘못입니다.

## 3.1.2의 소식

![부팅 화면](docs/img/title_steps.png)

- **부팅 화면:** 어두운 방에서 모니터가 켜지고, 방이 밝아진 뒤 모니터 속으로 들어가 Apple II가 시작됩니다.
- **고침:** 기종을 고르면 멈추던 문제
- **디스크·하드 디스크 창:** F3이나 파일 - 디스크를 누르면 창이 먼저 열리고 거기서 넣습니다. 하드 디스크를 넣는 움직임이 생겼습니다.

## 3.1.0의 소식


- **Rust로 다시 만들었습니다.** 이전 C 판(2.9.10까지)은 이 저장소의 앞 기록과 `X86APPLEII` 태그에 있습니다.
- **X86MSX식 메뉴(F10)**와 **슬롯 구성** 화면: 꽂은 카드만 동작합니다.
- 기종 추가: **Apple //c+**, **Laser 128 · 128EX · 128EX2**, **Apple IIgs**
- 카드: 듀얼 Mockingboard, 80칸(Videx), Disk II 두 장, S.A.M., Grappler+, Passport MIDI, Uthernet II
- **MIDI 음원과 전면창(F9)**, MIDI 믹서, 소리 믹서, 조이스틱·마우스 창, 영상 녹화

## 장점

- **켜면 바로 Apple II:** 남는 PC나 노트북을 Apple II 전용 컴퓨터로 쓸 수 있습니다.
- **ROM이 없어도 켜짐:** 자체 대체 ROM으로 켜집니다. BASIC을 쓰려면 가지고 있는 Apple ROM을 넣어야 합니다.
- **Apple II의 여러 세대:** ][+부터 IIgs(GS/OS 데스크톱)까지, Laser 128 호환기까지.
- **풍부한 확장 카드:** Mockingboard, Z80(CP/M), 80칸, 하드 디스크, 시계, 직렬·프린터, 마우스, 네트워크
- **PC 하드웨어를 넓게 지원:** X86MSX와 같은 드라이버를 씁니다 ([지원 하드웨어](#지원-하드웨어))
- **쓰기 편함:** 상태 저장, 화면 저장(PNG)·영상 녹화, 텍스트 붙여넣기, 새 디스크 만들기, 카세트 녹음기

<img src="docs/img/menu.png" width="560" alt="F10 메뉴">

<img src="docs/img/slots.png" width="560" alt="슬롯 구성 화면">

## 기종

| 기종 | 내용 |
|---|---|
| Apple ][ | Integer BASIC, 처음 모니터 |
| Apple ][+ | 슬롯 0~7 (ROM이 없어도 대체 ROM으로 켜짐) |
| Apple //e · //e Enhanced | 80열, 더블 HiRes, 보조 메모리 |
| Apple //c · //c+ | 내장 드라이브·직렬·마우스, //c+는 4 MHz와 3.5 드라이브 |
| Apple IIgs (ROM 01·03) | Super Hi-Res, Ensoniq 소리, GS/OS |
| Laser 128 · 128EX · 128EX2 | VTech의 //c 호환기 |

필요한 ROM 파일은 아래 [필요한 ROM](#필요한-rom)에 있습니다.

## X86APPLEII의 특징

### 1. 운영체제 없이, PC가 곧 Apple II
펌웨어(UEFI)에서 바로 시작합니다. 유선랜, 소리, 터치패드 드라이버가 들어 있고, `DRV\` 폴더의 파일을 읽어 씁니다.

### 2. MIDI 음원 장비 내장
MT-32, CM-32L, CM-64, SC-55, SC-88, SC-8850, JV-1080, XV-3080 같은 음원을 안에서 돌립니다. (음원 롬은 따로 준비 — [파일 목록](#midi-음원별-midisound))
MIDI 카드를 슬롯에 꽂으면 Apple 프로그램의 MIDI가 이 음원으로 납니다.

### 3. 실제 장비처럼 보이는 음원 화면
**F9**를 누르면 음원의 앞면이 나오고, USB의 `.mid` 파일을 골라 연주합니다.
MIDI 카드가 없어도 **Home** 키로 음원을 고를 수 있습니다. ROM이 없는 음원은 흐리게 보입니다.

<img src="docs/img/midi_mt32.png" width="760" alt="MT-32 전면창">

<img src="docs/img/midi_select.png" width="760" alt="음원 고르기">

### 4. 꽂은 카드만 동작하는 슬롯
기종마다 슬롯 구성을 따로 저장합니다. 빈 슬롯은 실제 컴퓨터처럼 비어 있습니다.

## 설치와 업데이트

준비물: 64비트 PC (UEFI), USB 메모리, 키보드.

### 처음 설치 (IMG 파일)

1. [Releases](../../releases/latest)에서 `x86appleii-r_v*.img_*.zip`을 받아 압축을 풉니다. `.img` 파일이 나옵니다.
2. [balenaEtcher](https://etcher.balena.io/) 같은 도구로 `.img`를 USB 메모리에 씁니다. **USB의 내용은 모두 지워집니다.** 파티션 표가 없다는 경고가 나오면 그대로 진행합니다.
3. 쓰기가 끝나면 USB를 뺐다 다시 꽂고, ROM을 [필요한 ROM](#필요한-rom)의 폴더에 넣습니다. 디스크 이미지는 `Storage Device\DISK\`, 하드 이미지는 `Storage Device\HARDDISK\`입니다.
4. PC 설정에서 Secure Boot와 CSM을 끄고 USB로 부팅합니다.

`.img`로 만든 USB는 128 MB만 씁니다. MIDI 음원 ROM처럼 큰 파일을 많이 넣으려면, USB를 FAT32로 포맷하고 `full` zip을 맨 위에 풀어 설치합니다.

### 업데이트 (EFI 파일만)

이미 만든 USB는 다시 쓸 필요가 없습니다. 새 릴리스의 `BOOTX64.EFI`를 받아 USB의 `EFI\BOOT\`에 덮어씁니다. ROM·디스크·설정은 그대로 남습니다.
장치 드라이버까지 새로 넣으려면 `usb-addon` zip을 USB 맨 위에 풉니다.

| 키 | 하는 일 |
|---|---|
| F10 | 메뉴 |
| Win+H | 지금 화면의 도움말 |
| F3 · F4 | 드라이브 1·2 디스크 (Ctrl을 함께 누르면 하드 디스크) |
| F12 · Ctrl+F12 | 리셋 · 전원 다시 켜기 |
| F9 | MIDI 전면창 |
| F8 · F7 | 빠른 저장 · 빠른 불러오기 |
| F5 | 모니터 색 (컬러·선명 컬러·흑백·녹색·호박색) |
| PrtSc · Shift+PrtSc | 화면 저장 · 영상 녹화 |

Apple ROM, MIDI 음원 ROM, 디스크 이미지는 들어 있지 않습니다. 본인이 가진 것을 넣어 씁니다.

## USB 폴더 구성

USB의 맨 위(루트) 모습입니다. 폴더는 처음 켤 때 자동으로 만들어집니다.

```
USB
├─ EFI/BOOT/BOOTX64.EFI     본체 — 업데이트할 때 이 파일만 바꿈
├─ DRV/                     장치 드라이버와 무선랜 펌웨어
│  ├─ BOARD/                PC 보드별 설정
│  ├─ INPUT/  TOUCH/        키보드·터치패드
│  ├─ LAN/  WIFI/           유선랜·무선랜
│  ├─ SOUND/                소리 장치
│  └─ ATH10K/               ath10k 무선랜 펌웨어
├─ SystemROMS/              Apple ROM과 기종별 설정
│  ├─ Apple II/  Apple II+/
│  ├─ Apple IIe/  Apple IIe Enhanced/
│  ├─ Apple IIc/  Apple IIc Plus/
│  ├─ Apple IIgs/
│  ├─ Laser 128/  Laser 128EX/  Laser 128EX2/
│  └─ Common/               여러 기종이 같이 쓰는 ROM
├─ Storage Device/          넣어서 쓰는 저장 매체
│  ├─ DISK/                 5.25·3.5 디스크 이미지
│  ├─ HARDDISK/             하드 디스크 이미지
│  ├─ CAS/                  카세트 테이프 (.WAV)
│  ├─ VMFolder/             안의 폴더 하나를 하드 디스크처럼 씀
│  └─ MYSET/                이름 붙여 저장한 "내 구성"
├─ MidiSound/               MIDI 음원 ROM (음원별 폴더)과 SoundFont/
├─ STATES/                  상태 저장 (기종별 폴더)
├─ SCREENSHOTS/             화면 저장 (PNG)
├─ Video/                   녹화한 영상
├─ PRINTER/                 프린터 카드로 출력한 것
├─ TEXT/                    붙여넣을 글, 저장한 화면 글자
├─ Icons/                   MIDI 전면창(F9) 그림
├─ LICENSES/                글꼴 라이선스
├─ LOG/                     문제가 생겼을 때의 기록
├─ X86APPLE.INI             공통 설정 (자동으로 생김)
└─ X86APPLE.LOG             실행 기록 (자동으로 생김)
```

| 폴더 | 넣는 것 · 생기는 것 |
|---|---|
| `EFI\BOOT` | 부팅 파일. PC가 여기서 X86APPLEII를 시작합니다. |
| `DRV` | PC의 장치에 맞춰 읽는 드라이버. 지우지 마세요. |
| `SystemROMS\기종이름` | 그 기종의 ROM을 넣습니다. 기종별 설정(`기종이름.ini`: 슬롯, 넣어 둔 디스크 등)도 여기에 저장됩니다. IIgs 제어판·시계는 `BRAM.BIN`입니다. |
| `SystemROMS\Common` | 같이 쓰는 ROM, 최근 파일(`RECENT.INI`), 테이프 설정(`TAPES.INI`) |
| `Storage Device\DISK` | `.dsk` `.do` `.po` `.woz` `.nib` `.2mg` 디스크. 하위 폴더를 만들어 나눠도 됩니다. |
| `Storage Device\HARDDISK` | `.hdv` `.po` `.2mg` 하드 이미지 |
| `Storage Device\CAS` | 카세트 소리 파일. 녹음한 것도 여기에 생깁니다. |
| `Storage Device\VMFolder` | PC의 파일을 그대로 쓰는 가상 하드. `VMFolder` 안에 폴더를 만들어 파일을 넣습니다. |
| `Storage Device\MYSET` | 메뉴의 "내 구성 저장" 결과. 지우려면 PC에서 파일을 지웁니다. |
| `MidiSound` | 음원 ROM과 `.sf2` — [파일 목록](#midi-음원별-midisound) |
| `STATES` | F8 빠른 저장과 상태 파일 |
| `TEXT` | 붙여넣기(메뉴)에 쓸 `.txt`. 화면 글자 저장도 여기에 생깁니다. |
| `LOG` | 문제를 알릴 때 보내 주면 원인을 찾는 데 도움이 됩니다. |

예전 판에서 쓰던 `DISKS`, `HARDDISK`, `TAPES` 폴더(USB 맨 위)는 새 폴더가 없으면 그대로 씁니다.

## 필요한 ROM

ROM은 저작권이 있어 배포하지 않습니다. 파일 이름이 아래와 같아야 알아봅니다.

### 기종별 (`SystemROMS\`)

| 기종 | 폴더 | ROM 파일 | 글자 ROM (없으면 내장 글꼴) |
|---|---|---|---|
| Apple ][ | `Apple II` | `APPLE2O.ROM` | `341-0036.bin` |
| Apple ][+ | `Apple II+` | `APPLE2P.ROM` (없으면 대체 ROM) | `341-0036.bin` |
| Apple //e | `Apple IIe` | `APPLE2EU.ROM` 또는 `342-0135-A.bin` + `342-0134-A.bin` | `342-0133-A.bin` |
| Apple //e Enhanced | `Apple IIe Enhanced` | `APPLE2E.ROM` 또는 `342-0304-A.bin` + `342-0303-A.bin` | `342-0265-A.bin` |
| Apple //c | `Apple IIc` | `APPLE2C.ROM` | `342-0265-A.bin` |
| Apple //c+ | `Apple IIc Plus` | `APPLE2CP.ROM` (32 KB) | `342-0265-A.bin` |
| Apple IIgs | `Apple IIgs` | ROM 01: `APPLE2GS.ROM` (128 KB) · ROM 03: `APPLE2GS3.ROM` (256 KB) | //e Enhanced의 것 |
| Laser 128 | `Laser 128` | `LASER128.ROM` | `LASER128_VIDEO.ROM` |
| Laser 128EX | `Laser 128EX` | `LASER128EX.ROM` | `LASER128_VIDEO.ROM` |
| Laser 128EX/2 | `Laser 128EX2` | `LASER128EX2.ROM` | `LASER128_VIDEO.ROM` |

여러 기종이 같이 쓰는 것은 `SystemROMS\Common\`에 둡니다.

| 파일 (`Common`) | 쓰는 곳 |
|---|---|
| `DISK2.ROM` (256 바이트) | Disk II 부트 ROM. 없으면 대체 ROM |
| `VIDEX.ROM`, `VIDEXCHR.ROM` | ][+의 80칸 카드 |

다른 이름의 ROM은 메뉴의 **기종 → ROM 고르기**에서 고를 수 있습니다.

### MIDI 음원별 (`MidiSound\`)

한 음원에 적힌 파일이 모두 있어야 켜집니다. 가진 음원의 것만 넣으면 됩니다.

| 음원 | 폴더 | 파일 |
|---|---|---|
| MT-32 | `MT32` | `MT32_CONTROL.ROM`, `MT32_PCM.ROM` |
| CM-32L | `MT32` | `CM32L_CONTROL.ROM`, `CM32L_PCM.ROM` |
| CM-64 (위의 한 쪽 + CM-32P) | `MT32` | `cm-32_p__1.0.0.am27c512.7d.ic9`, `cm32p_wave0.bin`, `cm32p_wave1.bin`, `cm32p_wave2.bin` |
| SC-55 mkII | `SC55` | `rom1.bin`, `rom2.bin`, `waverom1.bin`, `waverom2.bin`, `rom_sm.bin` |
| SC-55 | `SC55` | `sc55_rom1.bin`, `sc55_rom2.bin`, `sc55_waverom1.bin`, `sc55_waverom2.bin`, `sc55_waverom3.bin` |
| SC-155 | `SC155` + `SC55` | `sc155_internal.bin`, `sc155_program_1.00-rev1.bin`과 SC-55의 `sc55_waverom1~3.bin` |
| SC-55ST | `SC55ST` + `SC55` | `sc55st_program_1.00.bin`과 SC-55 mkII의 `rom1.bin`, `waverom1.bin`, `waverom2.bin`, `rom_sm.bin` |
| SC-B55 | `SCB55` + `SC55` | `scb55_internal.bin`, `scb55_program.bin`과 SC-55 mkII의 `waverom1.bin`, `waverom2.bin` |
| SCC-1A | `SCC1A` | `scc1a_internal.bin`, `scc1a_program_1.30.bin`, `scc1a_wave0.bin`, `scc1a_wave1.bin`, `scc1a_wave2.bin` |
| SC-88 · SC-88VL | `SC88` | `sc88_control_1.01.bin` (VL은 `sc88vl_control_1.04.bin`), `sc88_wave0.bin` ~ `sc88_wave3.bin` |
| XP-GS | `XPGS` + `SC88` | `xpgs_control.bin`, `xpgs_wave4.bin`과 SC-88의 웨이브 4개 |
| SC-88Pro | `SC88PRO` | `sc88pro_control_1.02.bin`, `sc88pro_wave0.bin`, `sc88pro_wave1.bin`, `sc88pro_wave2.bin` |
| VE-GS Pro | `VEGSPRO` + `SC88PRO` | `vegspro_control.bin`과 SC-88Pro의 웨이브 3개 |
| SC-880 | `SC880` + `SC88PRO` | `sc880_control_1.04.bin`과 SC-88Pro의 웨이브 3개 |
| SK-88Pro | `SK88PRO` + `SC88PRO` | `sk88pro_program_1.01.bin`과 SC-88Pro의 펌웨어·웨이브 |
| SC-8820 | `SC8820` | `sc8820_internal.bin`, `sc8820_program_2000-11-28.bin`, `sc8820_wave0.bin`, `sc8820_wave1.bin` |
| SC-8850 | `SC8850` | `sc8850_internal.bin`, `sc8850_data.bin`, `sc8850_wave_unscrambled.bin`, `sc8850_program.bin` |
| JV-1080 | `JV1080` | `jv1080_internal.bin`, `jv1080_program.bin`, `jv1080_wave0.bin` ~ `jv1080_wave3.bin` |
| XV-3080 | `XV3080` | `xv3080_internal.bin`, `xv3080_program_1.11.bin`, `xv3080_wave.bin` |
| MV-30 | `MV30` | `mv30_boot_1.03.bin`, `mv30_system_1.091.img`, `mv30_lcd_font.bin`, `cm32p_wave0~2.bin`, `mv30_wave_d.bin`, `mv30_wave_e.bin`, `mv30_wave_f.bin` |
| SoundFont (GM) | `SoundFont` | 아무 `.sf2` 파일 |

## 지원 하드웨어

X86MSX에서 개발한 드라이버를 함께 씁니다.
X86MSX에서의 확인 상태는 [X86MSX 지원 하드웨어 표](https://github.com/taewoo725-maker/NEWX86MSX#지원-하드웨어)에 있습니다.

| 종류 | 지원 |
|---|---|
| 무선랜 | 설정 → 네트워크 → 무선 네트워크… (지원하는 PCI·USB 무선 카드) |
| 유선랜 | Realtek RTL8168·8125, Intel e1000·e1000e |
| 소리 | HD Audio 내장·HDMI, ALC298 앰프, USB 사운드카드, virtio-snd |
| 입력 | USB 키보드·마우스·게임패드, PS/2, 노트북 터치패드 |

## 아직 안 되는 것

- `.d13` (13섹터) 디스크, Uthernet II의 MACRAW 방식
- IIgs 디버거, 가상 하드에서 GS/OS
- MIDI 설정의 공간 음향·MIDI IN·녹음기

## 소스에서 만들기

Rust 도구 모음은 `rust-toolchain.toml`에 적혀 있습니다. 의존 크레이트는 `vendor/`에 있어 인터넷 없이 빌드합니다.

```
cargo build --release --offline -p a2-shell --bin x86apple2 --target x86_64-unknown-uefi
cargo test --release --offline -p a2-core -p a2-midi -p a2-shell --lib
```

만들어진 `target/x86_64-unknown-uefi/release/x86apple2.efi`를 USB의 `EFI/BOOT/BOOTX64.EFI`로 복사하고, `usb/DRV/`를 USB의 `DRV/`로 복사합니다.
ROM은 USB의 `SystemROMS/`에 넣습니다.

드라이버 블록 소스는 `drivers/<칩>_v1/`에 있습니다. 블록과 펌웨어(라이선스 글 포함)는 `usb/DRV/`에 있습니다.

## 라이선스

GNU GPL v3 이상 ([LICENSE.txt](LICENSE.txt)). 함께 쓴 코드의 출처는 [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)에 있습니다.
