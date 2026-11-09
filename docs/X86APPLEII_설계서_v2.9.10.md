# X86APPLEII 설계서 0.x

**문서 버전:** 2.9.10
**만든이:** KimTaeWoo · **도와준이:** Lee.J.H
**작성일:** 2026-10-05
**짝 문서:** X86APPLEII 요구사항서 0.1
**기준 설계:** X86MSX 설계서 2.x 최종 + 3.x (3.0.3). 부팅 체인·플랫폼(`FePlatform`)·프런트엔드·메모리 배치·빌드 방식은 X86MSX를 그대로 가져오고, 이 문서는 **바꾸는 곳과 새로 짜는 Apple II 코어**를 적는다.

> **설계 원칙**
> 1. **플랫폼은 가져오고, 코어만 새로:** `boot/`, `uefi/`, `kernel/`(화면·소리·입력·FAT·UI)은 X86MSX 3.0.3에서 복사해 이름만 바꾼다. `src/`(기계 코어)는 Apple II용으로 새로 쓴다.
> 2. **코어는 하드웨어와 무관:** `src/`는 표준 C만 쓰고, 호스트(Linux/WSL)에서 `make test`로 먼저 확인한 뒤 QEMU·실기로 간다.
> 3. **프런트엔드와 코어 사이에 얇은 기계 인터페이스(`EmuCore`)**를 둔다. X86MSX의 `fe.c`가 `MSX *`를 직접 만지던 곳을 이 인터페이스로 바꿔, 나중에 두 프로젝트가 같은 프런트엔드를 나눠 쓸 수 있게 한다.
> 4. **어셈블러는 꼭 필요한 곳에:** 부팅(16비트 실모드), 보호 모드 진입, BIOS 썽크, 인터럽트 진입부, 화면 확대 블릿(SSE2). CPU 코어는 C가 기준 구현이고, NASM 구현은 같은 시험을 통과할 때만 바꿔 끼운다.

---

## 1. 전체 구조

```text
┌──────────────────────────────────────────────────────────────────────┐
│ 프런트엔드 kernel/fe.c, fe_ui.inc (X86MSX 재사용)                    │
│   메뉴 막대 · 카드 창 · 파일 선택 · 상태 칩 · 단축키 · 설정 · 상태 저장 │
└───────────────▲──────────────────────────────────────▲───────────────┘
                │ EmuCore (새 인터페이스, §8.2)         │ FePlatform (X86MSX 그대로)
┌───────────────┴──────────────┐      ┌────────────────┴──────────────────────┐
│ Apple II 코어 src/ (새로)    │      │ 플랫폼 (X86MSX 재사용)                 │
│  cpu6502  : 6502 / 65C02     │      │  레거시: boot/ loader.asm, thunk.asm,   │
│  apple2   : 메모리 표·스위치 │      │          kernel/kmain.c bios.c fat.c   │
│  video    : 텍스트·Lo·HiRes  │      │          VBE 8/32비트, PIT, 8042       │
│  speaker  : 1비트 → PCM      │      │  UEFI  : uefi/main.c (GOP, SFS 파일,   │
│  disk2    : Disk II + 니블   │      │          usbkbd·usbpad·usbmouse, TSC)  │
│  lc, aux  : LC·IIe 보조 메모리│      │  공통  : hda.c(소리), png.c, font      │
│  slots    : 슬롯 카드 표      │      └────────────────────────────────────────┘
│  mb, via  : Mockingboard     │
│  (psg.c는 X86MSX 재사용)     │
└──────────────────────────────┘
```

| 계층 | 디렉터리 | 출처 | 하는 일 |
|---|---|---|---|
| 부트 | `boot/` | X86MSX 복사, 파일 이름만 변경 | MBR → 2단계 로더 → 보호 모드 → 본체 |
| 레거시 플랫폼 | `kernel/kmain.c`, `bios.c`, `fat.c`, `entry.asm`, `ps2aux.inc` | X86MSX 복사 | 화면 모드, PIT 타이머, INT 13h 썽크로 USB 파일 읽기·쓰기 |
| UEFI 플랫폼 | `uefi/` | X86MSX 복사 | GOP, Simple File System, USB HID, 페이지 테이블 WC/UC |
| 공통 장치 | `kernel/hda.c`, `input.c`, `hidmouse.c`, `hidpad.c`, `png.c` | X86MSX 복사 | 소리, 키 큐, 마우스·패드 해석, PNG |
| 프런트엔드 | `kernel/fe*.c/.inc`, `lang.h` | X86MSX 복사 후 MSX 전용 부분 걷어냄 | UI 전부 |
| 코어 | `src/` | **새로** | Apple II 기계 |
| 시험 | `tests/`, `host/` | 새로(틀은 X86MSX) | 호스트 단위 시험, 헤드리스 실행기 `a2run` |
| 도구 | `tools/` | `mkimage.py`·`mkfont.py`·`mkicons_hd.py` 수정 | USB 이미지 만들기 |

## 2. 부트 체인 (X86MSX와 같음)

### 2.1 USB 이미지 배치

| LBA | 내용 | Windows |
|---|---|---|
| 0 | MBR(`boot/mbr.inc`) + 파티션 표(FAT32 1개). 0x5A까지 BPB 자리를 비움 | 안 보임 |
| 1 ~ 2047 | 2단계 로더(`boot/loader.asm`) | 안 보임 |
| 2048 ~ | FAT32 파티션 `X86APPLE2`: `\X86APPLE.BIN`, `\EFI\BOOT\BOOTX64.EFI`, `\INI`, `\SystemROMS`, `\DISKS` … | 보임 |

`tools/mkimage.py`가 `build/a2.img`(64 MiB)를 만든다. USB에 그대로 기록(Rufus DD 모드, `dd`).

### 2.2 레거시 BIOS(CSM) 경로

1. **MBR** (`mbr.inc`, 16비트): INT 13h 확장(41h) 확인 → AH=42h LBA 읽기로 2단계를 0x7E00에. 확장이 없으면 CHS 한 섹터씩.
2. **2단계 로더** (`loader.asm`, 16비트):
   1. A20 켜기(INT 15h 2401h + 포트 0x92), 언리얼 모드(FS 4 GiB).
   2. FAT32에서 `\X86APPLE.BIN`을 0x100000에 적재(한도 8 MiB). X86MSX의 `path_kernel`만 바꾼다.
   3. INT 15h E801로 1 MiB 위 메모리 끝 → `BootInfo.mem_end`.
   4. VBE 모드 선택: 640×480 ~ 1920×1200 선형 8/32비트 중 **560×384가 가장 크게 정수배**로 들어가는 것(점수 함수만 Apple II용으로 바꿈, §5.5).
   5. `BootInfo`(0x0500)·적재 목록(0x0600) 남기고 GDT 로드 → CR0.PE → `jmp 0x08:pm_entry` → 0x100000.
3. **본체 진입** (`kernel/entry.asm`, 32비트): ESP 0x90000, 자체 GDT, BSS 지우기, `kmain()`.
4. **kmain** (`kernel/kmain.c`): IDT·PIC(0x20/0x28)·PIT, PAT로 프레임 버퍼 WC, HD Audio, 8042, FAT 초기화 → `machine_load("0:\INI\...")` → `fe_init` → 프레임 루프.
5. **파일 접근**: `boot/thunk.asm`을 0x9000에 복사, 실모드로 내려가 INT 13h → `kernel/bios.c` + `kernel/fat.c`(FAT16/32, 긴 이름, 쓰기·지우기).

`BootInfo` 구조(`kernel/bootinfo.h`)는 그대로 쓰고 매직만 `'MSXP'` → `'A2PL'`로 바꾼다.

### 2.3 UEFI 경로

1. 펌웨어가 `\EFI\BOOT\BOOTX64.EFI`(x86_64 PE, `clang -target x86_64-windows` + `lld-link /subsystem:efi_application`) 실행.
2. `uefi/main.c` `efi_main`: **ExitBootServices를 하지 않는다**(X86MSX v11 결정). 실행 중에도 Simple File System으로 디스크 이미지를 읽고 쓴다.
3. GOP: 1920×1200 이하 가장 큰 32비트 모드, 뒤 버퍼 → `Blt`(바뀐 줄만, `fe_take_dirty`).
4. 펌웨어 페이지 테이블 항목 수정: 프레임 버퍼 WC, HD Audio DMA UC.
5. 입력: `usbkbd.c`(HID 부트 보고 직접), 노트북 8042 폴링, `usbpad.c`, `usbmouse.c`.
6. 시간: TSC를 `Stall`로 보정, 폴링.
7. `FePlatform`을 채워 `fe_init` → 같은 프레임 루프.

### 2.4 레거시 메모리 배치 (X86MSX `memmap.h` 기준, 크기만 줄임)

| 영역 | 주소 | 크기 | 내용 |
|---|---|---|---|
| 실모드 영역 | 0x0000 ~ 0x9FFFF | 640 KB | IVT, BootInfo 0x0500, 썽크 0x9000, 스택 0x90000 |
| 본체 + BSS | 0x00100000 ~ 0x01FFFFFF | 31 MiB | 링크 뒤 `__bss_end < 0x02000000` 검사(Makefile) |
| HD Audio DMA (UC) | 0x02000000 ~ 0x023FFFFF | 4 MiB | `hda.c` |
| 작업 메모리 `scratch` | 0x02400000 ~ 0x033FFFFF | 16 MiB | 상태 저장, PNG, 디스크 이미지 버퍼, WOZ |
| 필요 RAM | — | **64 MiB** | `mem_end < 0x03400000`이면 `fe_fatal("메모리가 부족합니다")` |

Apple II 기계 메모리(최대 128 KB + ROM 32 KB + 디스크 2 × 232 KB)는 BSS에 정적으로 둔다. X86MSX의 `xram`·USB 확장 영역은 쓰지 않는다.

## 3. 6502 / 65C02 CPU 코어 (`src/cpu6502.c/h`)

### 3.1 인터페이스

```c
typedef struct {
    uint16_t pc; uint8_t a, x, y, s, p;
    uint8_t  model;          /* CPU_6502, CPU_65C02 */
    uint8_t  irq, nmi;       /* 선 상태 (장치가 올리고 내림) */
    uint64_t cycles;         /* 전원 켠 뒤 누적 사이클 (모든 장치의 시간 기준) */
    void    *ctx;
} Cpu6502;

uint8_t a2_read(void *ctx, uint16_t addr);      /* apple2.c가 제공 */
void    a2_write(void *ctx, uint16_t addr, uint8_t v);

void cpu_reset(Cpu6502 *c);
int  cpu_step(Cpu6502 *c);                       /* 명령 하나, 쓴 사이클 반환 */
int  cpu_run(Cpu6502 *c, uint64_t until);        /* until 사이클까지 */
```

### 3.2 구현

- **디코드:** 256칸 `switch`. 주소 지정 방식은 `static inline` 함수(zp, zpx, abs, absx, ind_y …)로, 페이지 경계를 넘으면 +1을 반환.
- **사이클 정확도:** 명령 단위로 사이클을 더하되, 메모리 접근 순서는 실제 칩과 같게(읽기-수정-쓰기의 이중 쓰기, abs,X의 잘못된 주소 더미 읽기) 한다. 소프트 스위치가 더미 읽기에 반응하기 때문(예: `STA $C0xx,X`, `$C083` 두 번 읽기).
- **NMOS / 65C02:** 같은 파일에 표 두 벌(`op_cycles[2][256]`)과 `model` 분기. 65C02: BRA, PHX/PLX/PHY/PLY, STZ, TRB/TSB, `(zp)`, `JMP (abs,X)`, BBR/BBS/RMB/SMB(Rockwell), `JMP ($xxFF)` 버그 고침, BCD 보정 +1, 미정의 명령 = NOP(바이트 수·사이클 표).
- **NMOS 비공식 명령:** LAX, SAX, DCP, ISC, SLO, RLA, SRE, RRA, ANC, ALR, ARR, SBX, 불안정 명령(ANE, LXA 등)은 상수 근사.
- **인터럽트:** 명령 사이에서 `nmi` 상승 에지 / `irq && !(p & I)` 확인, 7사이클.
- **NASM 구현(선택, 0.7 검토):** `src/cpu6502_x86.asm`, 같은 `Cpu6502` 구조 오프셋, 플래그를 x86 플래그에서 바로 계산. 레거시(elf32)만. 호스트에서 `gcc -m32`로 C 구현과 같은 시험을 통과해야 Makefile `CPU_IMPL=asm`을 켠다. Apple II는 1 MHz라 C로도 충분히 빠르므로 필수가 아니다.

### 3.3 시험

| 시험 | 내용 |
|---|---|
| `tests/dormann.c` | Klaus Dormann `6502_functional_test.bin`, `65C02_extended_opcodes_test.bin` — 성공 주소 도달 |
| `tests/harte.c` | Tom Harte SingleStepTests(6502, 65C02 JSON): 명령마다 레지스터·메모리·**버스 순서**·사이클 비교 |
| `tests/bcdtest.c` | 10진 모드 전 조합 |
| `tests/cputime.c` | 명령별 사이클 표 확인(페이지 경계, 분기) |

## 4. 메모리와 소프트 스위치 (`src/apple2.c`, `lc.c`, `aux.c`)

### 4.1 페이지 표

256바이트 페이지마다 읽기·쓰기 포인터 표를 둔다.

```c
uint8_t *rd_page[256];   /* NULL이면 a2_io_read */
uint8_t *wr_page[256];   /* NULL이면 a2_io_write (ROM은 버리는 페이지로) */
```

- `a2_read`: `p = rd_page[addr >> 8]; return p ? p[addr & 0xFF] : a2_io_read(addr);`
- `$C0`~`$CF` 페이지는 항상 NULL → `a2_io_*`가 처리(소프트 스위치, 슬롯 ROM, `$CFFF` 확장 ROM 해제).
- 스위치가 바뀔 때만 `map_rebuild()`가 해당 구간(`$0000`~`$01FF`, `$0200`~`$BFFF`, `$D000`~`$FFFF`, 80STORE이면 `$0400`~`$07FF`·`$2000`~`$3FFF`)의 포인터를 다시 계산.

### 4.2 II+ 주소 지도

| 주소 | 내용 |
|---|---|
| `$0000`~`$BFFF` | 주 RAM 48 KB |
| `$C000`~`$C00F` | 키보드 읽기 |
| `$C010`~`$C01F` | 키 스트로브 지움 |
| `$C020` | 카세트 출력(무시) |
| `$C030` | 스피커 토글 |
| `$C050`~`$C057` | TXTCLR/TXTSET, MIXCLR/MIXSET, LOWSCR/HISCR, LORES/HIRES |
| `$C058`~`$C05F` | 애넌시에이터 0~3 (IIe: `$C05E`/`$C05F` = DHGR) |
| `$C060`~`$C063` | 카세트 입력, 버튼 0~2 |
| `$C064`~`$C067` | 패들 0~3 타이머 |
| `$C070` | 패들 타이머 시작 |
| `$C080`~`$C08F` | 슬롯 0: Language Card |
| `$C090`~`$C0FF` | 슬롯 1~7 I/O (`$C080 + n*16`) |
| `$C100`~`$C7FF` | 슬롯 1~7 ROM 256 B |
| `$C800`~`$CFFF` | 확장 ROM(마지막에 `$Cn00`을 읽은 슬롯), `$CFFF` 접근 시 해제 |
| `$D000`~`$FFFF` | ROM 12 KB 또는 LC RAM |

### 4.3 Language Card (`lc.c`)

- 주소 비트: 비트 3 = 뱅크(0 → 뱅크 2, 1 → 뱅크 1), 비트 0·1 = 읽기 원천과 쓰기 허용.
- 쓰기 허용은 **홀수 주소를 연속 두 번 읽을 때** 켜짐(`pre_write` 플래그). 쓰기 접근은 `pre_write`를 지운다.
- 저장: `lc_ram[16384]`(뱅크 1·2 4 KB × 2 + 공통 8 KB).

### 4.4 IIe 보조 메모리 (`aux.c`, 1.1)

| 스위치 | 쓰기 끔/켬 | 상태 읽기 |
|---|---|---|
| 80STORE | `$C000`/`$C001` | `$C018` |
| RAMRD | `$C002`/`$C003` | `$C013` |
| RAMWRT | `$C004`/`$C005` | `$C014` |
| INTCXROM | `$C006`/`$C007` | `$C015` |
| ALTZP | `$C008`/`$C009` | `$C016` |
| SLOTC3ROM | `$C00A`/`$C00B` | `$C017` |
| 80COL | `$C00C`/`$C00D` | `$C01F` |
| ALTCHARSET | `$C00E`/`$C00F` | `$C01E` |

상태 읽기는 비트 7만 스위치 값이고 나머지 7비트는 떠 있는 버스(키보드 래치). 80STORE가 켜지면 PAGE2가 페이지 선택 대신 텍스트(·HIRES이면 HiRes 페이지 1) 영역의 주/보조 선택이 된다.

### 4.5 떠 있는 버스

비디오 스캐너가 이 사이클에 읽는 주소를 `video_scan_addr(cycles)`로 계산해 빈 I/O 읽기에 그 바이트를 돌려준다. 일부 게임의 화면 동기화(VBL 감지)에 필요.

## 5. 비디오 (`src/video.c`)

### 5.1 타이밍

| 값 | 크기 |
|---|---|
| 줄당 사이클 | 65 (25 수평 귀선 + 40 표시) |
| 프레임 줄 수 | 262 (192 표시 + 70 수직 귀선) |
| 프레임 사이클 | 17,030 |
| 프레임율 | 1,020,484 Hz / 17,030 = 59.92 Hz |

프레임 루프: 줄마다 `cpu_run(+65)` → 표시 줄이면 `video_line(y)`로 그 순간의 스위치 상태로 한 줄 그림. 중간 분할 화면이 줄 단위로 맞는다(VID-06).

### 5.2 주소 계산

```c
/* 텍스트·LoRes 줄 r (0~23) */
uint16_t text_base(int r)  { return 0x0400 + (r & 7) * 0x80 + (r >> 3) * 0x28; }
/* HiRes 줄 y (0~191) */
uint16_t hires_base(int y) { return 0x2000 + (y & 7) * 0x400 + ((y >> 3) & 7) * 0x80 + (y >> 6) * 0x28; }
```

페이지 2는 `+0x0400`(텍스트), `+0x2000`(HiRes).

### 5.3 출력 버퍼

- 코어는 **560×192 8비트 색 번호** 버퍼(`vid_fb`)에 그리고, 프런트엔드가 세로 2배(560×384)로 늘려 화면에 놓는다.
- 색 번호 0~15 = LoRes 16색, 16~19 = 흑백·녹색·호박색 단색 밝기. 8비트 VBE 모드는 이 번호를 DAC 팔레트로 그대로(`FePlatform.set_palette`), 32비트는 표에서 RGB.

### 5.4 모드별 그리기

| 모드 | 방법 |
|---|---|
| 텍스트 40 | 문자 ROM(II+ 2 KB / IIe 4 KB) 7×8, 한 점 = 2화소. 반전(`$00`~`$3F`), 깜빡임(`$40`~`$7F`, 약 2 Hz = 16프레임 토글) |
| 텍스트 80 | 보조 바이트 → 주 바이트 순서로 7화소씩, 한 점 = 1화소 |
| LoRes | 바이트 아래 니블 = 위 4줄, 위 니블 = 아래 4줄, 7×4 블록 |
| HiRes | 비트 0~6 = 7화소(아래 비트가 왼쪽), 한 화소 = 2점. 비트 7 = 반 점(1화소) 오른쪽 이동 |
| DHGR (1.1) | 보조·주 교대 7비트씩 → 560점, 4점 = 1색 |
| 혼합 | 160~191줄은 텍스트 |

### 5.5 NTSC 색

- **컬러 TV 모드:** 줄 전체를 560점 비트열로 만든 뒤, 점마다 주변 4점 창(위상 = x & 3)을 표(`ntsc_lut[4][16]`)로 색 번호로 바꾼다. 이 방식이 HiRes 아티팩트 색(보라·초록 / 파랑·주황), 경계 번짐, DHGR 16색을 한 코드로 처리한다.
- **RGB 모드:** HiRes는 화소 쌍 규칙(같은 비트 연속 = 흰/검, 홀짝 위치 = 색)으로 선명하게.
- **단색 모니터:** 비트열 그대로.
- 화면 배율: 레거시 로더 점수 = 560×384의 정수배(세로 2배 → 1120×768이 1366×768에 맞음), UEFI는 4:3 유지 정수배, 남는 곳은 테두리색. 스캔라인 선택 시 홀수 줄 50% 어둡게.

## 6. Disk II와 저장 장치 (`src/disk2.c`, `nib.c`, `woz.c`, `blkdev.c`)

### 6.1 컨트롤러 (슬롯 6, `$C0E0`~`$C0EF`)

| 주소 | 기능 |
|---|---|
| `$C0E0`~`$C0E7` | 스텝 모터 위상 0~3 끔/켬 |
| `$C0E8`/`$C0E9` | 모터 끔/켬(끔은 약 1초 뒤) |
| `$C0EA`/`$C0EB` | 드라이브 1/2 |
| `$C0EC`/`$C0ED` | Q6 낮음/높음 (읽기·쓰기 데이터 / 쓰기 금지 감지) |
| `$C0EE`/`$C0EF` | Q7 낮음/높음 (읽기/쓰기 모드) |

- `$C600` = P5 부트 ROM 256 B(`DISK2.ROM`).
- **헤드:** 반트랙 0~69. 켜진 위상과 현재 위치 차이로 ±1 반트랙 이동.
- **회전:** 1비트 = 4사이클, 1바이트 ≈ 32사이클. 드라이브 위치 = `(cycles - motor_on_cycles) / 32 mod track_len` 을 읽을 때 계산(지연 계산, 장치가 매 사이클 돌지 않음).
- **읽기 래치:** Q6=0·Q7=0에서 짝수 주소 읽기 → 지금 바이트(비트 7이 서야 유효, 다음 바이트 전까지 유지).
- **쓰기:** Q7=1에서 Q6=1 쓰기로 래치 적재, 32사이클마다 트랙에 씀. 트랙에 `dirty`.

### 6.2 이미지 형식

| 형식 | 적재 | 저장 |
|---|---|---|
| `.dsk`/`.do` | 섹터 → 니블 트랙(6&2 GCR, 주소 필드 `D5 AA 96`, 데이터 `D5 AA AD`, 끝 `DE AA EB`, 볼륨 254, 동기 바이트 `FF` 40개 + 섹터 사이 6개), DOS 3.3 섹터 순서 표 | 꺼낼 때 니블 → 섹터 복호. 복호 실패 트랙이 있으면 `.nib`로 따로 저장하자고 묻기 |
| `.po` | 같음, ProDOS 순서 표 | 같음 |
| `.nib` | 35트랙 × 6,656바이트 그대로 | 그대로 |
| `.woz` (1.2) | TRKS 비트 스트림, TMAP으로 반트랙 → 트랙, 비트 단위 위치(1비트 = 4사이클, 약한 비트 무작위) | 바뀐 트랙만 다시 씀 |

디스크 버퍼: 드라이브마다 35 × 6,656바이트(WOZ는 트랙당 최대 13 KB 비트) 정적 버퍼.

### 6.3 ProDOS 블록 장치 (슬롯 7, 1.2)

- 슬롯 ROM에 ProDOS 블록 장치 식별 바이트(`$Cn01`=`$20`, `$Cn03`=`$00`, `$Cn05`=`$03`, `$CnFF`=진입 낮은 바이트)와 작은 6502 진입 코드를 직접 만들어 넣는다.
- 진입 코드가 특수 I/O 주소에 쓰면 C가 `FePlatform.hd_read/hd_write`(X86MSX 2.8의 512바이트 섹터 접근)로 블록 하나를 처리 → 메모리에 직접 복사. 32 MB까지.

### 6.4 USB 쓰기 정책

- 디스크 이미지는 메모리에서 고치고, 꺼낼 때·기종 전환·메뉴 "저장"·전원 끄기 메뉴에서 `FePlatform.write_file` + `flush`.
- 레거시: `kernel/fat.c`가 INT 13h 썽크로 씀(X86MSX와 같음). UEFI: `EFI_FILE_PROTOCOL.Write`.

## 7. 키보드·소리·조이스틱·타이밍

### 7.1 키보드 (`src/kbd.c` + `kernel/a2keys.c`)

- PC 스캔 코드 → `kernel/input.c` 큐 → `a2keys.c`에서 ASCII로(미국 배열 글자 기준). Ctrl 조합 = `& 0x1F`. II+ 모드는 소문자를 대문자로.
- 코어: `kbd_latch = ascii | 0x80`; `$C000` 읽기 = 래치, `$C010` = 비트 7 지움. IIe `$C010` 읽기 비트 7 = 지금 키가 눌려 있음(AKD).
- 자동 반복: Apple II+는 REPT 키 대신 PC 키 반복(설정 지연·속도)을 그대로 사용.
- 특수 키: Ctrl+Break / Ctrl+F12 = RESET 선, Ctrl+Shift+F12 = 전원 다시 켜기, 왼/오른 Alt = 열린/닫힌 사과(IIe, 버튼 0/1과 공유).
- 붙여넣기: 텍스트 파일 바이트를 프레임마다 래치가 빈 것을 보고 하나씩(CR/LF → `$8D`).

### 7.2 스피커 (`src/speaker.c`)

- `$C030` 접근 때 `toggle_cycles[]`에 사이클 기록.
- 프레임 끝에 48 kHz 표본으로 변환: 표본 하나 = 약 21.26사이클 구간에서 스피커가 높은 시간 비율 → ±진폭(구간 평균으로 앨리어싱 줄임) → 1차 고역 통과(직류 제거) → 16비트.
- 프레임당 약 801표본 → `FePlatform.audio`. 오래 토글이 없으면 진폭을 천천히 0으로(실기 스피커 특성).

### 7.3 Mockingboard (1.2)

- 슬롯 4 `$C400`~`$C4FF`: 6522 VIA × 2(`src/via6522.c`, 타이머 1/2 → IRQ), 각 VIA 포트 A/B → AY-3-8910 제어. AY는 X86MSX `src/psg.c` 재사용(클럭 1.0227 MHz로 설정), 왼쪽/오른쪽.

### 7.4 패들·조이스틱 (`src/paddle.c`)

- `$C070` 접근 = 시작 사이클 기록. `$C064+n` 읽기 비트 7 = `cycles - start < 11 × value(n)` (value 0~255, 약 2.8 ms까지).
- 값 원천: USB 게임패드 축(`pad_read`) → 0~255, 키패드(설정 키로 0/127/255), PC 마우스(마우스 → 패들 0/1). 버튼 = 패드 버튼 / Alt.

### 7.5 시간 맞추기

| 플랫폼 | 방법 |
|---|---|
| 레거시 | PIT 1 kHz 인터럽트로 ms 시계, 프레임 목표 16.689 ms마다 `hlt` 대기 |
| UEFI | TSC 보정 ms 시계 폴링 |
| 공통 | 소리 링 버퍼 채움 정도로 ±0.5% 미세 조정(X86MSX 방식). 최대 속도 = 기다리지 않음, 디스크 모터 켜짐 중 자동 최대 속도(설정) |

## 8. 프런트엔드·설정·소스·빌드

### 8.1 메뉴 (F11 메뉴 막대, X86MSX 카드 디자인)

| 메뉴 | 항목 |
|---|---|
| 파일 | 디스크 1 넣기…, 디스크 2 넣기…, 꺼내기, 새 디스크…, 하드 디스크…, 텍스트 붙여넣기…, 화면 저장 |
| 기계 | 기종 고르기(II+, IIe, Enhanced IIe, IIc), 리셋(Ctrl+Reset), 전원 다시, 속도(1/2/4배/최대), 슬롯 카드 설정 |
| 화면 | 컬러 TV / RGB / 흑백 / 녹색 / 호박색, 스캔라인, 배율 |
| 소리 | 음량, 무음, 스피커/Mockingboard 켜기 |
| 도구 | 상태 저장/불러오기(10칸), 빠른 저장 F5 / 불러오기 F7, 조이스틱 설정 |
| 도움말 | 도움말, 진단(X86MSX `fe_sys.inc` 재사용), 정보 |

### 8.2 기계 인터페이스 `EmuCore`

X86MSX `fe.c`의 MSX 직접 호출을 이 표로 바꾼다.

```c
typedef struct {
    const char *name;                                   /* "Apple IIe" */
    int  (*load)(const char *machine_ini);              /* ROM 읽기, 기계 조립 */
    void (*reset)(int cold);
    void (*run_frame)(void);                            /* 17,030사이클 */
    const uint8_t *(*frame)(int *w, int *h);            /* 560×192 색 번호 */
    int  (*audio)(int16_t *out, int max);               /* 이 프레임 표본 */
    void (*key)(int ascii, int down);
    void (*special)(int what, int down);                /* RESET, 사과 키 */
    void (*paddle)(int n, int value, int button);
    int  (*media_insert)(int slot, int drive, const char *path);
    int  (*media_eject)(int slot, int drive);           /* 쓰기 반영 */
    int  (*state_save)(uint8_t *buf, uint32_t max);
    int  (*state_load)(const uint8_t *buf, uint32_t len);
    int  (*leds)(void);                                 /* 드라이브 표시등 비트 */
} EmuCore;
```

### 8.3 기종 설정 `\INI\<기종>\machine.ini`

```ini
[Machine]
Name=Apple ][+
Model=II+          ; II, II+, IIe, IIeEnh, IIc
Cpu=6502           ; 6502, 65C02
Ram=48             ; KB (IIe/IIc는 128 고정)
Rom=..\..\SystemROMS\APPLE2P.ROM
CharRom=..\..\SystemROMS\APPLE2P_CHAR.ROM
[Slots]
0=LanguageCard
4=Mockingboard
6=Disk2
7=ProDOSBlock
```

`\X86APPLE.INI`(마지막 기종, 드라이브별 마지막 이미지, 화면, 음량, 언어, 단축키)는 X86MSX 설정 파일 코드(16 KB 고정 크기, 제자리 다시 쓰기)를 재사용.

### 8.4 소스 지도

```text
x86apple2/
  boot/     mbr.inc  loader.asm  thunk.asm                  ← X86MSX (이름·매직·VBE 점수만)
  kernel/   entry.asm kmain.c bios.c fat.c hda.c input.c ps2aux.inc
            hidmouse.c hidpad.c png.c font_data.c lang.h memmap.h bootinfo.h link.ld
            fe.c fe_ui.inc fe_sys.inc fe_state.inc a2keys.c machine.c   ← fe는 EmuCore로 수정
  uefi/     main.c efi.h usbkbd.c usbpad.c usbmouse.c        ← X86MSX
  src/      cpu6502.c/h apple2.c/h lc.c aux.c video.c/h ntsc.c speaker.c kbd.c paddle.c
            disk2.c/h nib.c woz.c blkdev.c slots.c via6522.c mockingboard.c psg.c(재사용) profile.c
  host/     a2run.c (헤드리스: 프레임 수, 키 입력, 화면 PPM, WAV)
  tests/    dormann.c harte.c bcdtest.c videotest.c niltest.c disktest.c lctest.c auxtest.c
  tools/    mkimage.py mkfont.py mkicons_hd.py ntsc_lut.py
  Makefile
```

### 8.5 빌드 (X86MSX Makefile 규칙 그대로)

| 대상 | 도구 | 결과 |
|---|---|---|
| `make` / `make test` | gcc(호스트) | `build/a2run`, 단위 시험 |
| 로더 | `nasm -f bin` | `build/loader.bin` |
| 썽크 | `nasm -f bin` | `build/thunk.bin` (entry.asm이 `incbin`) |
| 레거시 본체 | `gcc -m32 -march=i686 -ffreestanding -mgeneral-regs-only -nostdinc` + `ld -m elf_i386 -T kernel/link.ld` → objcopy | `build/X86APPLE.BIN` (`__bss_end` 검사) |
| UEFI | `clang -target x86_64-windows -ffreestanding` + `lld-link /subsystem:efi_application /entry:efi_main` | `build/BOOTX64.EFI` |
| 이미지 | `python3 tools/mkimage.py` | `build/a2.img` (64 MiB), `--no-roms` |
| QEMU | `tools/qemu/` 스크립트 | SeaBIOS·OVMF + `qemu-xhci usb-kbd intel-hda` |

배포 폴더(버전마다): `BOOTX64.EFI`, `X86APPLE.BIN`, 이미지 zip(ROM 없음), 소스 zip(빌드 결과 제외), 요구사항서·설계서 — X86MSX와 같은 규칙.

## 9. 개발 단계·시험·위험

### 9.1 단계

| 버전 | 이름 | 할 일 | 끝 조건 |
|---|---|---|---|
| **0.1** | 플랫폼 이식 | X86MSX 3.0.3 복사, `src/` 비우고 "빈 기계"(색 막대 + 소리 440 Hz) 연결, 이름·폴더·매직 변경, `EmuCore` 도입 | QEMU 레거시·UEFI 부팅, 메뉴 동작 |
| **0.2** | 6502 코어 | `cpu6502.c` NMOS + 시험 틀 | Dormann 통과, Harte 6502 100% |
| **0.3** | II+ 기본 | 메모리 표, 텍스트·LoRes·HiRes, 키보드, 스피커 | `]` 프롬프트, `HGR` 그림, BEEP — 실기 |
| **0.4** | 디스크 | Disk II, `.dsk/.po/.nib`, Language Card | DOS 3.3 / ProDOS 8 부팅, `SAVE` 후 다시 부팅해도 남음 |
| **0.5** | 메뉴·설정 | 파일 선택, machine.ini, 화면 종류, 조이스틱, 상태 칩 | 키보드만으로 디스크 교체·기종 전환 |
| **0.6** | 다듬기 | 상태 저장, 붙여넣기, 줄 단위 비디오, 떠 있는 버스, 새 디스크, PNG | 상태 저장 왕복 시험 |
| **1.0** | II+ 완성 | 실기 확인, 문서 "구현 결과"로 정리 | 게임 목록 시험 통과(§9.2) |
| **1.1** | IIe | 65C02, 보조 메모리, 80열, DHGR, MouseText | Harte 65C02, ProDOS 2.4 + 80열, DHGR 그림 |
| **1.2** | 확장 카드 | Mockingboard, WOZ, ProDOS 블록 장치, 시계, 마우스 카드 | Ultima IV(Mockingboard), WOZ 복사 방지 디스크 |
| **2.0** | IIc | IIc ROM 뱅크, 내장 장치 매핑 | IIc 부팅, 마우스 |

### 9.2 시험 계획

| 종류 | 내용 | 언제 |
|---|---|---|
| CPU | Dormann, Harte, BCD | `make test` 매번 |
| 메모리 | `lctest`(LC 두 번 읽기 규칙), `auxtest`(IIe 스위치 조합 × 주소) | `make test` |
| 비디오 | `videotest`: 알려진 메모리 덤프 → 화면 PPM을 기준 그림과 체크섬 비교(모드·색 방식별) | `make test` |
| 디스크 | `niltest`: `.dsk` → 니블 → `.dsk` 왕복 같음, `disktest`: 헤드리스 DOS 3.3 부팅 후 `CATALOG` 글자 확인(이미지가 있을 때만) | `make test` |
| 부팅 | `a2run` 400프레임 → 텍스트 화면에 `]` | `make test` |
| 소리 | `a2run --wav`: `CALL -198`(BEEP) 주파수 약 1 kHz 측정(X86MSX `wavfreq.py`) | `make test` |
| 플랫폼 | QEMU SeaBIOS(레거시), OVMF(UEFI): 부팅, 키, 소리 녹음, 디스크 쓰기 | 단계마다 |
| 실기 | Acer Aspire V5-171(레거시·UEFI), Lenovo V14-ARE(UEFI) | 단계마다 |
| 게임 목록 | Lode Runner, Choplifter, Karateka, Oregon Trail, Ultima IV, Prince of Persia(IIe) | 1.0 / 1.1 |

### 9.3 위험

| 위험 | 영향 | 대책 |
|---|---|---|
| ROM 저작권 | 배포 불가 | ROM 없는 이미지만 배포, 사용자가 `\SystemROMS`에 넣음. 없으면 안내 화면 |
| 복사 방지 디스크 타이밍 | 일부 게임 안 됨 | 1.0은 `.dsk/.nib`, 1.2에서 WOZ 비트 단위 + 사이클 정확 버스 순서 |
| NTSC 색 정확도 | 색이 다르게 보임 | 4점 창 표 방식 + RGB 모드 선택, 기준 그림 시험 |
| 레거시 로더 본체 크기 | 8 MiB 넘으면 부팅 안 됨 | Makefile 크기 검사(X86MSX 3.0 규칙) |
| X86MSX `fe.c`의 MSX 의존 | 이식 시간 증가 | 0.1에서 `EmuCore`로 경계를 먼저 자름 |
| USB 쓰기 중 전원 끔 | 이미지 손상 | 메모리에서 고치고 꺼낼 때 한 번에 씀, 메뉴 "전원 끄기"에서 저장 |
| 인텔 SST/SOF 노트북 소리 | 소리 없음 | X86MSX와 같은 제한(문서에 명시) |

## 10. 0.1.0 구현 결과 (플랫폼 이식)

### 10.1 가져온 것과 바꾼 것

| 파일 | X86MSX 3.0.3에서 | 바꾼 점 |
|---|---|---|
| `boot/mbr.inc`, `boot/thunk.asm`, `kernel/entry.asm`, `kernel/link.ld` | 그대로 | 없음 |
| `boot/loader.asm` | 복사 | 본체 `\X86APPLE.BIN`(8.3 `X86APPLEBIN`, 없으면 `\X86A2.BIN`), 적재 목록 매직 `'A2PL'`, VBE 점수 = min(가로/280, 세로/192) |
| `kernel/kmain.c` | 복사 | MSX 기계·`machine_load` 뺌, 탐색기 확장자(.dsk .do .po .nib .woz .hdv .2mg .a2s .txt .bas), 프레임 시간 = `fe_frame_ns()`(PIT 클럭 환산), 필요 메모리 64 MB |
| `uefi/main.c` | 복사 | 같은 정리, 작업 메모리 16 MiB, 외장 매퍼 메모리 뺌, 프레임 시간 = TSC × `fe_frame_ns()` |
| `kernel/memmap.h` | 다시 씀 | HD Audio DMA 0x02000000, scratch 0x02400000(16 MiB), USB 확장 임시 0x03400000(80 MiB), `MEM_RUN_END` 52 MiB |
| `kernel/fe.h` | 다시 씀 | `FePlatform` 그대로(xram만 뺌). `fe_init(d, p)`, `fe_start()`, `fe_frame_ns()` |
| `kernel/fe.c` | **새로** | 아래 §10.2 |
| `kernel/hda.c`, `bios.c`, `fat.c`, `usbgrow.c`, `hidmouse.c`, `hidpad.c`, `font_data.c`, `libc.c`, `uefi/usb*.c`, `efi.h` | 그대로 | `usbgrow.c` 볼륨 이름 `X86APPLE2`만 |
| `src/emucore.h` | **새로** | 기계 인터페이스 `EmuCore` (§8.2를 구현에 맞춰: `load(dir, rd, err)`, `run_frame`, `frame_ns`, `frame`, `audio`, `key`, `key_up`, `special`, `paddle`, `leds`, `status`) |
| `src/testcore.c` | **새로** | 0.1 빈 기계 |
| `host/a2run.c`, `tools/mkimage.py`, `tools/qemu/run.sh`, `Makefile` | 새로(틀은 X86MSX) | |

### 10.2 프런트엔드 0.1 (`kernel/fe.c`, 약 400줄)

- **배치:** 세로 정수배 k = 화면 높이 / 192, 높이 192k, 가로 = 높이 × 4/3(화면보다 넓으면 화면 폭). 가로는 560점 → 화면 폭 `xmap[]` 최근접. 1920×1200 → 1536×1152, 1366×768 → 1024×768.
- **바뀐 줄만:** 코어 화면(560×192)을 줄마다 앞 프레임과 비교해 바뀐 줄만 그림 → UEFI Blt 범위도 그만큼.
- **색:** 8비트 = DAC 0~15 Apple II 16색(IIgs 표준 값), 240~255 장식 색(kmain `set_palette` 그대로). 32비트 = 같은 표.
- **상태 줄(아래):** 버전, 코어 상태, 속도·CPU 사용률, WC, 소리, USB 키보드 수, CAPS, 키 안내. 부팅 뒤 5초·키를 누를 때마다 2초 보이고, F10으로 고정. 숨길 때 그 아래 기계 화면 줄을 다시 그림.
- **키:** 스캔 코드 세트 1(E0·E1 접두 포함) → ASCII. Caps Lock(처음 켜짐), Shift, Ctrl 조합(`& 0x1F`), ← `$08`, → `$15`, ↑ `$0B`, ↓ `$0A`, Delete `$7F`, 키패드. 왼/오른 Alt = 열린/닫힌 사과(`special`).
- **단축키:** F12 리셋, Ctrl+F12 전원 다시, Ctrl+Break 리셋, F10 상태 줄, F9 무음, Ctrl+↑/↓ 음량(10%), Ctrl+Alt+Del PC 재부팅.

### 10.3 빈 기계 (`src/testcore.c`)

위쪽 LoRes 16색 막대, 마지막 키 코드(16진 2자리), 누른 횟수, 움직이는 점(프레임 확인), 리셋하면 왼쪽 자홍 막대. 키마다 440 Hz 0.2초. 프레임 = 16,688,154 ns(17,030사이클 / 1,020,484.32 Hz).

### 10.4 크기와 확인

| 항목 | 값 |
|---|---|
| `X86APPLE.BIN` | 362,992 바이트, `__bss_end` 0x002E5160 |
| `BOOTX64.EFI` | 405,504 바이트 |
| 이미지 | `build/a2.img` 64 MiB |

| 시험 | 결과 |
|---|---|
| `make test` (호스트 a2run) | 120프레임, 표본 96,120개(= 801 × 120) |
| QEMU SeaBIOS(레거시), 1920×1200 32비트 | 부팅, 색 막대, PS/2 키(`a b c Shift+z` → 4회, 마지막 0x7A), F10 상태 줄: speed 100% busy 3%, WC on (PAT), snd on. HD Audio 녹음 441 Hz 0.2초 |
| QEMU OVMF(UEFI) + xHCI USB 키보드 | 부팅, USB 키(`a b` → 0x42), speed 99% busy 8%, WC on (PAT), snd on, usb: kbd 1 |
| 실기 | 아직 (Acer V5-171, Lenovo V14-ARE에서 확인 필요) |


## 11. 0.2.0 구현 결과 (6502 / 65C02 코어)

### 11.1 구조 (`src/cpu6502.c`, 약 560줄)

- **버스 사이클 단위:** 명령의 모든 사이클이 `read`/`write` 한 번이고 `cycles`를 1 늘린다(§3.2의 "명령 단위 + 접근 순서"보다 한 단계 정확). 더미 접근 주소까지 실제 칩과 같다.
  - NMOS: 인덱스 페이지 넘김 더미 = (base 상위)|(ea 하위), 쓰기·RMW는 항상 더미, RMW = 읽기 → 옛 값 쓰기 → 새 값 쓰기, `JMP ($xxFF)` 버그.
  - 65C02: 인덱스 더미 = 마지막 오퍼랜드 바이트, RMW = 읽기 → 다시 읽기 → 쓰기, abs,X 시프트는 페이지를 넘을 때만 7사이클(INC/DEC는 항상), `JMP (abs)` 6사이클(가운데 사이클이 옛 버그 주소 읽기), 10진 ADC/SBC +1사이클.
- **명령:** NMOS 공식 151개 + 비공식 전부(SLO RLA SRE RRA SAX LAX DCP ISC ANC ALR ARR ANE LXA SBX LAS SHA SHX SHY TAS, 여러 NOP, JAM = 멈춤). ANE·LXA 상수 0xEE. ARR 10진 동작 포함.
- **65C02 = Apple IIe Enhanced 판:** BRA, PHX/PLX/PHY/PLY, STZ, TSB/TRB, `(zp)`, BIT 새 모드, INC/DEC A, `JMP (abs,X)`. Rockwell 비트 명령(BBR/BBS/RMB/SMB)과 WAI/STP는 NOP(바이트 수·사이클은 synertek65c02 시험과 같음).
- **10진 모드:** NMOS는 N·V·Z를 중간값·이진값에서(실칩과 같은 "틀린" 플래그), 65C02는 보정된 결과에서 N·Z.
- **인터럽트:** `irq`(레벨), `nmi`(요청 플래그), 명령 사이에서 확인, 7사이클. 65C02는 인터럽트·BRK에서 D를 지움. RESET 7사이클(스택 읽기 3번).
- **어셈블러 구현:** 만들지 않기로 함. 호스트에서 초당 약 3억 사이클(실제 Apple II의 약 300배), QEMU에서도 충분해 C 구현만으로 NFR-04를 넉넉히 만족.

### 11.2 시험

| 시험 | 결과 |
|---|---|
| Tom Harte SingleStepTests `6502` 256개 명령 × 1만 개 (레지스터·메모리·**사이클별 버스 주소·값·읽기/쓰기**) | 2,560,000 / 2,560,000 |
| Tom Harte `synertek65c02` 256 × 1만 | 2,560,000 / 2,560,000 |
| Klaus Dormann `6502_functional_test` (6502 / 65C02) | 둘 다 통과($3469, 약 9,600만 사이클) |
| `tests/cputest.c`: RESET·IRQ·NMI 사이클과 스택, I 가림, 65C02 D 지움, 모니터 WAIT($FCA8) 시간 공식 (26+27A+5A²)/2 | 통과 |
| 저장소 묶음 `tests/data/harte_*.bin`(명령마다 100개, `make test`) | 25,600 / 25,600 × 2 |
| **실기 자체 시험** (USB `\TESTS\6502TEST.BIN`이 있으면 빈 기계가 부팅 직후 6502·65C02 Dormann 시험을 돌려 상태 줄과 화면 초록 칸으로 보임) | QEMU 레거시·UEFI 모두 6502 PASS, 65C02 PASS |

- 65C02 10진 즉시값 ADC/SBC의 덧붙는 사이클은 synertek65c02 시험이 고정 주소($56 / $00)를 읽어서 그대로 맞췄다(실기에서는 영 페이지 읽기라 영향 없음).
- 전체 Harte 시험은 저장소에 넣지 않는다(약 300 MB). `tests/harte/conv.py`로 내려받은 JSON을 바꾸고 `make harte-full HARTE_DIR=…`.
- QEMU 레거시(TCG)에서는 자체 시험 중 속도가 잠깐 떨어짐(한 프레임 100만 사이클). 실기에서는 1~2초.

## 12. 0.3.0 구현 결과 (Apple II+ 기본)

### 12.1 기계 (`src/apple2.c`)

- **메모리:** RAM 48 KB(`$0000`~`$BFFF`), ROM 12 KB(`$D000`~`$FFFF`), `$C000`~`$C0FF` 소프트 스위치, `$C100`~`$CFFF` 빈 슬롯(0 읽힘; 슬롯 카드는 0.4). §4.1의 페이지 표는 0.4(Language Card)에서 넣고, 0.3은 주소 범위 비교로 충분.
- **스위치:** `$C000` 키(비트 7 = 새 키), `$C010` 스트로브 지움, `$C030` 스피커, `$C050`~`$C057` TEXT/MIXED/PAGE2/HIRES, `$C058`~`$C05F` 애넌시에이터, `$C061`~`$C063` 버튼, `$C064`~`$C067` 패들(시작 뒤 11 × 값 사이클 동안 비트 7), `$C070` 패들 시작. 읽기·쓰기 모두 반응(CPU 더미 접근 포함).
- **ROM 찾기:** `\SystemROMS\` 안 `APPLE2P.ROM`, `APPLE2PLUS.ROM`, `Apple2_Plus.rom`, `APPLE2+.ROM`, `APPLE2.ROM` 순서. 크기 12/16/20/32 KB를 받고 끝 12 KB를 쓴다. 상태 줄에 쓴 파일 이름.
- **대체 ROM** (`tools/altrom.s` → ca65 → `src/altrom.c`, 자체 제작이라 배포 가능): Apple ROM이 없을 때. 안내 글, 키 입력을 글로 찍고 삑(약 1 kHz 0.1초), 1 텍스트 · 2 LoRes 16색 막대 · 3 HiRes 6색 막대 · 4 HiRes + 혼합 글.
- **리셋:** F12 = RESET 선(메모리 유지, Ctrl+Reset과 같음), Ctrl+F12 = 전원 다시(RAM을 $00/$FF 줄무늬로, $3F4를 깨서 콜드 스타트).
- **키:** II+는 소문자를 대문자로(대체 ROM도 같음). 왼/오른 Alt = 버튼 0/1.
- **시간:** 줄마다 65사이클 실행 → 표시 줄(0~191)이면 그 순간 스위치로 그 줄을 그림. 프레임 = 17,030사이클.

### 12.2 화면 (`src/video.c`)

| 모드 | 방법 |
|---|---|
| 텍스트 40 | 문자 7×8, 점 하나 = 2화소. 화면 코드 `$00`~`$3F` 반전, `$40`~`$7F` 깜빡임(16프레임마다), `$80`~ 보통. 글꼴 = 본체 5×7 글꼴 `src/a2font.c`(`tools/mkfont5x7.py`, 자체 제작, II+ 2513 문자 배치) |
| LoRes | 바이트 아래 니블 = 위 4줄, 위 니블 = 아래 4줄, 한 칸 14×4 |
| HiRes | 한 줄을 560점 비트열로(비트 하나 = 2점, 비트 7 = 1점 늦춤, 늦춘 자리는 앞 점이 이어짐). 점 i의 색 = 주변 4점(i−1 ~ i+2)을 위상(점 & 3) 자리에 놓은 4비트 = LoRes 색 번호 → 보라·초록·파랑·주황·흰 + 경계 번짐(§5.5 NTSC 방식을 바로 씀) |
| 혼합 | 160~191줄 텍스트 |
| 페이지 2 | 텍스트 +`$400`, HiRes +`$2000` |

### 12.3 스피커

`$C030` 접근마다 프레임 안 사이클을 기록 → 프레임 끝에 48 kHz 표본마다(21.26사이클) 막이 높았던 비율 × 진폭. 본체에 실수 연산이 없어 사이클 × 65536 고정 소수점. 직류는 `hda.c`가 걸러 냄.

### 12.4 확인

| 시험 | 결과 |
|---|---|
| 호스트 `a2run`: 대체 ROM 안내 글·키 글·화면 4모드 그림 | 맞음 (텍스트 덤프·PPM) |
| 삑 소리 주파수 (`a2run --wav`) | 1,043 Hz |
| QEMU 레거시(PS/2 키): 글, `HI!`, HiRes 6색 | 맞음 |
| QEMU UEFI(USB 키): 글, `ABC`, LoRes 16색 | 맞음 |
| 실제 Apple II+ ROM으로 `]` 프롬프트 | **ROM을 받으면 확인** (사용자 ROM 필요) |

## 13. 0.4.0 구현 결과 (Disk II · Language Card)

### 13.1 Language Card (`src/apple2.c`, 슬롯 0)

- 16 KB: 뱅크 1·2 `$D000`(4 KB씩) + 공통 `$E000`~`$FFFF`(8 KB). `$C080 + n`: 비트 3 = 뱅크(0 → 뱅크 2), n & 3 = 0 RAM 읽기·쓰기 금지 / 1 ROM 읽기·쓰기 허용 / 2 ROM 읽기·쓰기 금지 / 3 RAM 읽기·쓰기 허용.
- 쓰기 허용은 홀수 주소를 연속 두 번 **읽어야** 켜짐(쓰기 접근은 미리 단계를 지움, 짝수 주소는 끔). 켤 때 = ROM 읽기, RAM 쓰기, 뱅크 2. CPU가 사이클 단위라 `INC $C083` 같은 RMW 이중 접근도 실기처럼.

### 13.2 Disk II (`src/disk2.c`, `src/nib.c`)

| 부분 | 구현 |
|---|---|
| 슬롯 6 | `$C0E0`~`$C0EF` 스위치, `$C600` 부트 ROM: `\SystemROMS\DISK2.ROM`(또는 Disk2.rom, DISKII.ROM, P5.ROM, 341-0027.ROM, 256바이트). 없으면 **대체 부트 ROM** |
| 머리 | 반트랙 0~68. 위상 p를 켤 때 p = (ht+1)&3이면 +1, (ht−1)&3이면 −1 (모터가 돌 때만, 실기처럼). 트랙 = (ht+1)/2 |
| 회전 | 1니블 = 32사이클, 위치 = 모터가 돈 사이클 / 32 (지연 계산). 모터 끔은 약 1초 뒤 |
| 읽기 래치 | 머리가 새 니블에 오면 비트 7이 선 값, 한 번 읽으면 다음 니블까지 비트 7을 내린 값 → `LDA $C08C,X / BPL` 고리가 니블마다 한 번 |
| 쓰기 | Q7 높음 + Q6 높음에서 홀수 주소로 쓴 값마다 쓰기 위치에 이어 씀(Q7을 켠 순간의 위치부터). Q6H 뒤 Q7L 읽기 = 쓰기 금지 비트 |
| 이미지 | `.dsk`/`.do`(DOS 3.3 순서), `.po`(ProDOS 순서) 143,360 → 넣을 때 니블 트랙(6,656바이트: 틈 48, 섹터마다 주소 14 + 틈 6 + 데이터 349 + 틈 27, 볼륨 254), `.nib` 232,960 그대로 |
| 6&2 | DOS 3.3 PRENIBL/POSTNIBL과 같은 배치 (nib.c 머리말). 물리 → DOS 순서 {0,7,14,6,13,5,12,4,11,3,10,2,9,1,8,15}, → ProDOS {0,8,1,9,2,10,3,11,4,12,5,13,6,14,7,15} |
| 되돌려 쓰기 | 바뀐 디스크는 그 드라이브가 2초 동안 안 돌면 원래 형식으로 되돌려(섹터 이미지는 트랙마다 주소 필드를 찾아 복호) USB에 씀. 복호 못 하는 트랙이 있으면 쓰지 않고 알림 |

### 13.3 대체 Disk II 슬롯 ROM (`src/bootrom.c`, 0.4.2부터 "덫" 방식)

`\SystemROMS\DISK2.ROM`이 없을 때 슬롯 6에 둔다. Apple P5 코드를 쓰지 않고, CPU가 정해진 자리에 오면 에뮬레이터가 그 일을 C로 해 준다(실행 고리가 `$C6xx` 페이지일 때만 확인, 드라이브 1에 디스크가 있을 때만).

| 자리 | 하는 일 |
|---|---|
| `$C600` (PR#6, 자동 시작) | `$2B` = `$60`, `$3C` = `$03`, 모터·드라이브 1·트랙 0, P5처럼 `$0356`~`$03BF`에 니블 표, 블록 0 뒷반(물리 섹터 2) → `$0900`, 그리고 `$C65C`처럼 섹터 0 → `$0800` |
| `$C65C` (P5 약속) | 지금 트랙에서 섹터 (`$3D`)를 (`$26`)에, `$27`·`$3D` + 1, `$3D` < (`$0800`)이면 되풀이, 아니면 A = `$3D`, X = `$2B`로 `JMP $0801`. DOS 3.3 부트 섹터가 `JMP ($003E)`로 부른다 |
| `$C6F0` (ProDOS 블록 장치) | `$42` 명령(0 상태 / 1 읽기 / 2 쓰기 / 3 포맷), `$43` 장치(비트 7 = 드라이브 2), `$44`/`$45` 버퍼, `$46`/`$47` 블록. 블록 b = 트랙 b/8의 ProDOS 섹터 (b%8)×2, +1 → 물리 섹터. 쓰기 = 그 트랙 16섹터를 복호해 바꾸고 니블 트랙을 다시 만듦. 끝에 C = 오류, A = 오류 번호($27 입출력, $2B 쓰기 금지, $2F 디스크 없음), RTS |
| `$C6FC`~`$C6FF` | 블록 수 280, 특성 `$97`, 드라이버 위치 `$F0` |

- 식별 바이트 `$Cn01`=`$20` `$Cn03`=`$00` `$Cn05`=`$03` `$Cn07`=`$3C` → 자동 시작 ROM·DOS가 디스크 카드로 알아봄.
- `$CnFF` ≠ 0이라 ProDOS는 이 슬롯을 **블록 장치**로 쓴다. (ProDOS의 Disk II 경로는 P5의 `$Cn5E`~`$CnEA` 코드를 자기 메모리로 복사해 고쳐 쓰므로 P5 코드 없이는 안 됨 — 0.4.1이 ProDOS에서 멈춘 원인.) DOS 3.3은 부팅 뒤 자기 RWTS로 Disk II 하드웨어를 직접 쓴다.
- 0.4.0/0.4.1의 어셈블러 대체 부트 ROM(`tools/altdisk.s`)은 없앴다.
- 대체 메인 ROM에서 `5` = `JMP $C600`.

### 13.4 프런트엔드

- `\DISKS` 폴더(`.dsk .do .po .nib`)를 F3 = 드라이브 1 다음 이미지, Shift+F3 = 꺼냄, F4 / Shift+F4 = 드라이브 2. 켤 때 첫 이미지를 드라이브 1에.
- 상태 줄: `D1:이름*+` (`*` 도는 중, `+` 아직 안 쓴 바뀐 내용), 알림 `[…]` 3초.
- 이미지 버퍼 256 KB(정적). 메뉴·파일 선택 창은 0.5.

### 13.5 시험

| 시험 | 결과 |
|---|---|
| `niltest`: 무작위 140 KB 이미지 → 니블 → 섹터 (DOS·ProDOS 순서), 모두 0인 섹터 = `$96` 343개, 바이트 0 비트 자리 | 통과 |
| `disktest`: 6502 프로그램(`tests/diskio.s`)이 실제 버스 사이클로 위상 스텝 → 트랙 0, 1, 17, 34, 3의 16섹터 데이터 필드를 받음 → C가 복호해 이미지와 비교 | 80섹터 모두 같음, 트랙마다 약 1~1.4바퀴 |
| `disktest`: 같은 프로그램이 쓰기 모드로 트랙 20 물리 섹터 5를 다시 씀 → 되돌린 이미지에서 그 섹터만 바뀜 | 통과 |
| `disktest`: Language Card 스위치(두 번 읽기, 쓰기로는 안 켜짐, 뱅크 1/2, `$E000`) | 통과 |
| `disktest`: 대체 부트 ROM이 시험 디스크 T0S0을 `$0800`에 읽고 `$0801`로 (X = `$60`) | 통과 |
| QEMU 레거시·UEFI: 대체 ROM에서 `5` → 시험 디스크(`\DISKS\X86A2TEST.DSK`) 부팅 화면 "DISK II BOOT OK, SLOT 6" | 둘 다 맞음 |
| DOS 3.3 / ProDOS 실제 부팅, USB 되돌려 쓰기 | **진짜 ROM·디스크로 확인 필요** |

## 14. 0.4.1 결과 (진짜 Apple II+ ROM)

사용자가 준 ROM(`apple2p.rom` 20 KB → 끝 12 KB = `$D000`~`$FFFF`)으로 확인했다. ROM은 이미지·소스에 넣지 않는다.

| 시험 | 결과 |
|---|---|
| 켜기: 자동 시작 ROM → "APPLE ][" → 삑(0.1초) → Applesoft `]` (디스크 없을 때) | 맞음 |
| BASIC: `PRINT 2+2` → 4, `FOR … NEXT` 프로그램 입력·`RUN`·`LIST` | 맞음 |
| 모니터: `CALL -151`, `F800L` 역어셈블 | 맞음 |
| `HGR` + `HCOLOR` 1~7 막대 + 대각선 | 초록·보라·흰·검·주황·파랑·흰 (Applesoft 순서와 같음) |
| `GR` + `COLOR` 0~15 `VLIN` | 16색 막대 |
| `CALL -198` (삑) | 937 Hz, 약 0.1초 |
| 시험 디스크를 넣고 켜기 → 자동 시작이 대체 부트 ROM으로 부팅 | "DISK II BOOT OK, SLOT 6" |
| QEMU 레거시(PS/2): F12 → `PRINT 7*6` → 42 | 맞음 |
| QEMU UEFI(USB 키): `CALL -151`, `F800L` | 맞음 |
| DOS 3.3 / ProDOS 디스크 부팅 | **디스크 이미지를 받으면 확인** |

고친 것:
- **키 미리 받기:** 래치에 안 읽힌 키가 있으면 줄(32개)에 세워 두고, 프로그램이 `$C010`으로 지우면 다음 키를 넣는다. 빠르게 치거나 프로그램이 도는 동안 친 키가 사라지지 않는다(실기는 덮어씀).
- 대체 부트 ROM을 P5 약속에 맞춤(§13.3), 디스크 없으면 숨김.

## 15. 0.4.2 결과 (DOS 3.3 · ProDOS 부팅)

사용자 디스크(`Apple DOS v3.3 1980Apple.do`, `PRODOS_B.4.dsk`, 둘 다 143,360바이트, DOS 순서)로 확인. 디스크·ROM은 저장소·이미지에 넣지 않는다.

| 시험 | 호스트 | QEMU UEFI | QEMU 레거시 |
|---|---|---|---|
| DOS 3.3 System Master 부팅 → `]` | 맞음 | 맞음 | 맞음 |
| `CATALOG` | 목록 19개 | 맞음 | 맞음 |
| `SAVE` → 다시 넣고 `RUN` | "SAVED BY X86APPLEII" | USB 파일 바뀜 (`[D1 저장함]`) | — |
| ProDOS B.4 부팅 (슬롯 표: 0 LANGUAGE CARD, 1~5·7 EMPTY, 6 USED) | 맞음 | F3 + Ctrl+F12로 바꿔 부팅 | 맞음 |
| ProDOS `CAT` | 13개, 53 블록 남음 | 맞음 | 맞음 |
| ProDOS `SAVE` → 다시 넣고 `RUN` | "PRODOS SAVE OK" | — | — |

고친 것:
- 0.4.1에서 DOS 3.3이 "APPLE ]["에서 멈춘 것은 0.4.0의 대체 부트 ROM(첫 섹터만 읽고 `$C65C`가 없음)을 쓴 경우였다. 0.4.1 대체 ROM으로는 호스트·QEMU에서 부팅된다. ProDOS는 0.4.1에서도 멈췄다(위 §13.3) → 덫 방식 + 블록 장치로 해결.
- **떠 있는 버스**(설계서 §4.5): 빈 슬롯 ROM 읽기 = 비디오가 그 사이클에 읽는 바이트 → ProDOS가 빈 슬롯을 "EMPTY"로 알아봄.
- 켤 때 `\DISKS`를 이름순으로 넣고 시험 디스크 `X86A2TEST.DSK`는 맨 뒤.
- `a2run --save-disk`: 끝에서 드라이브 1을 원래 형식으로 저장 (쓰기 시험용).

## 16. 0.5.0 구현 결과 (메뉴·설정·화면 종류·조이스틱)

### 16.1 메뉴 (F11, `kernel/fe_menu.inc`)

메뉴가 열려 있는 동안 기계는 멈추고 소리는 무음을 흘린다(HD Audio 고리가 옛 소리를 되풀이하지 않게). 키보드만으로:
↑/↓ 고르기, ←/→ 값 바꾸기, Enter 실행·파일 고르기, Del(또는 Backspace) 디스크 꺼내기, Esc·F11 닫기.

| 항목 | 값 |
|---|---|
| 디스크 1 / 2 | 지금 이름 → Enter = 파일 고르기, Del = 꺼냄 |
| 디스크 1 / 2 쓰기 금지 | 끔 / 켬 (Q6H·Q7L 감지 비트와 ProDOS `$2B` 오류) |
| 텍스트 붙여넣기 | `.TXT`·`.BAS`를 고르면 키 입력으로 흘려 넣음 (CR LF → CR, 탭 → 빈칸, BOM 무시, 기계의 키 줄이 빌 때마다) |
| 리셋 / 전원 다시 켜기 | Ctrl+Reset / 콜드 리셋 |
| 속도 | 1배 · 2배 · 4배 · 최대 (`fe_speed_pct` → 플랫폼이 기다리는 시간), 1배가 아니면 소리 끔 |
| 디스크가 도는 동안 최대 속도 | 켬(기본) / 끔 |
| 화면 | 컬러 · 흑백 · 녹색 · 호박색 |
| 스캔라인 | 세로 배율 2 이상일 때 줄마다 마지막 화소 줄을 55 % 밝기로 |
| 음량 / 무음 | 10 단위 |
| 조이스틱 | 없음 · 키패드(4 6 8 2, 7 9 1 3 대각선, 0 / . 단추) · USB 게임패드(UEFI, `pad_read`) · 마우스(이동량 누적 0~255, 왼·오른 단추) |
| 소문자를 대문자로 | II+ 기본 켬 |
| PC 다시 시작 / PC 끄기 | 바뀐 디스크를 먼저 저장 |

### 16.2 파일 고르기

`\DISKS`에서 시작(지금 넣은 디스크가 있으면 그 폴더). 폴더 먼저 이름순, 크기(KB). Enter = 폴더 열기 / 넣기, Backspace = 위 폴더, 드라이브 맨 위에서 Backspace = 모든 드라이브 목록(UEFI: 다른 USB·디스크도). UEFI 파일 이름을 UTF-8로 바꿔 한글 이름도 보임.

### 16.3 설정 파일 `\X86APPLE.INI`

바뀔 때마다 씀(없으면 만듦). 켤 때 읽어 마지막 디스크 1·2를 넣고 그 디스크로 부팅(없으면 `\DISKS` 이름순 첫 이미지).

```ini
Monitor=0        ; 0 컬러 1 흑백 2 녹색 3 호박색
Scanlines=0
Speed=0          ; 0 1배 1 2배 2 4배 3 최대
DiskTurbo=1
Volume=70
Mute=0
Joystick=0       ; 0 없음 1 키패드 2 게임패드 3 마우스
Upper=1
WP1=0
WP2=0
Disk1=0:\DISKS\Apple DOS v3.3 1980Apple.do
Disk2=
```

### 16.4 화면 종류

- 단색 모니터는 코어가 색 대신 점을 그린다(`EMU_OPT_MONO`): HiRes = 560점 비트열 그대로, LoRes = 색 번호 4비트를 점 무늬로. fe가 흰·녹·호박색으로 칠함.
- 8비트 화면: DAC 0~15 = 지금 16색, 16~31 = 스캔라인용 어두운 16색, 224~255 = 메뉴 색 32개(`fe_ui_rgb`, 0.5.1부터. 0.5.0은 240~255 16개). kmain `set_palette`가 모니터를 바꿀 때마다 다시 씀.

### 16.5 기계 인터페이스 추가

`EmuCore.set_option(EMU_OPT_MONO / WP0 / WP1 / UPPER)`, `EmuCore.key_room()`(붙여넣기).

### 16.6 확인

| 시험 | 결과 |
|---|---|
| QEMU UEFI: F11 메뉴, 화면 → 흑백, 디스크 2 파일 고르기 창(`\DISKS` 3개) | 맞음 |
| QEMU UEFI: `\X86APPLE.INI` 생성·`Monitor=1`·`Disk1=` 경로 | 맞음 |
| QEMU UEFI: 붙여넣기 `PASTE.TXT`(4줄 + RUN) → "PASTE TEST LINE 1~10" | 맞음 |
| QEMU 레거시: 화면 → 녹색 | 맞음 |
| 조이스틱(게임패드·마우스), 8비트 화면 스캔라인 | 실기 확인 필요 |

## 17. 0.5.1 결과 (메뉴 디자인을 X86MSX와 같게)

두 에뮬레이터의 생김새를 맞추려고 F11 메뉴를 X86MSX 3.0의 디자인으로 바꿨다. 틀·크기·간격·조작은 X86MSX와 같고 **색만** Apple 쪽으로 다르다.

### 17.1 색 (`kernel/fe.c` `ui_rgb[32]`)

| 자리 | 쓰임 | X86MSX | X86APPLEII |
|---|---|---|---|
| 16 `C_BACK` | 창 바탕 | #0B0F17 (남색 검정) | #0A0E0C (초록 검정) |
| 17 `C_CARD` / 18 `C_HEAD` | 카드 / 머리·줄무늬 | #161C29 / #1E2638 | #141B17 / #1B241F |
| 19 `C_ROWSEL` | 고른 줄(비활성) | #243454 | #223629 |
| 23 `C_ACC` / 24 `C_ACC2` | 강조 / 고른 줄 | #4C8DFF / #2A5BBF (파랑) | #61BB46 / #2C7634 (Apple 초록) |
| 26 `C_WARN` / 27 `C_BAD` | 주의 / 위험 | #FBBF24 / #F87171 | #FDB827 / #E2383E (Apple 노랑·빨강) |
| 12·13·14 | (빈 자리) | — | Apple 무지개 주황 #F5821F·보라 #963D97·파랑 #009DDC |

카드 머리 왼쪽 띠: X86MSX = MSX 네 색(빨강·노랑·초록·파랑), X86APPLEII = **Apple 여섯 색**(초록·노랑·주황·빨강·보라·파랑). 상태 줄도 같은 색(머리색 바탕 + 무지개 띠).

### 17.2 그리기 함수 (`kernel/fe_ui.inc`, X86MSX `fe_ui.inc`에서 옮김)

`ui_rrect`(둥근 사각형) · `ui_rframe` · `ui_keychip`(키 칩) · `ui_card`(그림자 + 머리 + 띠 + 제목·부제 + 오른쪽 칩) · `ui_cmdbar`(아래 명령 줄, "키 설명  키 설명") · `ui_section` · `ui_list_row_bg` · `ui_scrollbar`. 글자는 `text_fs(글꼴, 배율, …)`로 크게: 화면 높이 1000 이상이면 Galmuri11 x2(줄 32점)·작은 글 Galmuri14, 600 이상이면 Galmuri14(21점)·Galmuri11, 그 아래는 Galmuri11.

### 17.2a 아이콘 (`kernel/icons.h/c`, `icons_hd.c`, USB `\Icons` 폴더 — X86MSX 3.0과 같은 방식)

- 아이콘 20개: FDD · DRIVE(Disk II) · LOCK(쓰기 금지) · FOLDER · FILE · PASTE · RESET · POWER · SPEED · MONITOR · SOUND · MUTE · JOY · KEYBOARD · CAPS · CPU · HELP · INFO · GEAR · POINTER. 차례 = `kernel/icons.h` `ICON_*`, 이름 = `icon_name[]`.
- `tools/mkicons_hd.py`(X86MSX 생성기에 Apple용 그림을 넣음)가 두 가지를 만든다: 본체에 든 그림 `kernel/icons_hd.c`(48x48 알파 2장 = 바탕·강조, 4비트) + USB용 색 PNG `assets/icons/이름.png`(48x48, 투명 배경).
- 이미지를 만들 때 `assets/icons/*.png`와 `assets/icons_readme.txt`(→ `README.txt`)를 USB `\Icons`에 넣는다. 켤 때 `icons_load()`가 `\Icons\이름.png`(64x64까지, `kernel/png.c` + tinf)를 읽는다. 있으면 그 그림, 없으면 본체 그림. 색 그림은 그대로(꺼짐·없음은 흐리게), 흑백 그림은 모양으로 보고 상태 색으로 칠함. `이름.txt`(16x16 '#')도 받음.
- 그리기 `draw_icon_hd(x, y, 크기, 아이콘, 상태 색, 강조 색, 바탕)`: 면적 평균으로 줄여 바탕과 섞음. 32비트 화면은 RGB 그대로, 8비트 화면은 DAC 32~211의 6x6x5 색 상자에서 가장 가까운 색(`fe_fill_rgb`, kmain `set_palette`).
- 쓰는 곳: 드롭다운 항목 왼쪽(드라이브·디스크·자물쇠·붙여넣기·리셋·전원·속도·모니터·소리·조이스틱·대문자·도움말·정보, 켜짐 항목은 초록 점), 옆 칩(DRIVE·SPEED·SOUND/MUTE·JOY), 파일 고르기(FOLDER·FDD·FILE).

### 17.3 메뉴 막대와 드롭다운 (`kernel/fe_menu.inc`)

| 메뉴 | 항목 (오른쪽 = 키 칩, ▶ = 하위 메뉴, ● = 켜짐) |
|---|---|
| 파일 | 드라이브 1: 이름 ▶ (디스크 넣기..., 다음 디스크 F3, 꺼내기 Shift+F3, 쓰기 금지 ●) · 드라이브 2 ▶ (F4) · 텍스트 붙여넣기... · 붙여넣기 멈춤 · PC 다시 시작 Ctrl+Alt+Del · PC 끄기 |
| 실행 | 리셋 F12 · 전원 다시 켜기 Ctrl+F12 · 속도 ▶ (1배·2배·4배·최대) · 디스크가 도는 동안 최대 속도 ● |
| 옵션 | 모니터 ▶ (컬러·흑백·녹색·호박색) · 스캔라인 ● · 소리 ▶ (음량 n% · 크게 Ctrl+↑ · 작게 Ctrl+↓ · 무음 F9) · 조이스틱 ▶ (없음·키패드·USB 게임패드·마우스) · 소문자를 대문자로 ● · 상태 줄 늘 보이기 F10 |
| 도움말 | 키 안내 (카드 창) · X86APPLEII 정보 (카드 창) |

- 키: ←/→ 메뉴(하위 메뉴가 있으면 → 로 펼침), ↑/↓ 항목, Enter 실행, Esc 한 단계 닫기, F11 모두 닫기, 드라이브 줄에서 Del = 꺼내기. X86MSX와 같은 규칙.
- 켜기/끄기·고르기 항목(쓰기 금지, 속도, 모니터, 스캔라인, 소리, 조이스틱, 대문자, 상태 줄)은 메뉴를 열어 둔 채 바뀌고 뒤 화면에 바로 보인다(모니터를 바꾸면 멈춘 기계 화면 색이 바로 바뀜). 리셋·전원·다음 디스크·붙여넣기 멈춤은 실행 뒤 메뉴를 닫는다.
- 오른쪽 끝: **X86APPLEII 로고**(X86MSX 3.2의 X86MSX 로고와 같은 자리·모양) — 어두운 둥근 칸 안 Apple 여섯 색 줄 + 굵은 "X86"(초록) "APPLE"(흰색) "II"(노랑) + 작은 판 번호. 그 왼쪽에 키 안내 칩 "←→ 메뉴  ↑↓ 항목  Enter 실행  Esc 닫기"(자리가 모자라면 키 안내를 뺌). `logo_draw()`.
- 다시 그리기: 고른 줄만 바뀌면 막대·드롭다운만 덧그리고, 드롭다운이 줄거나 창을 닫으면 기계 화면부터 다시 그림(`screen_redraw`: 여백을 지우고 줄 캐시를 비워 `draw_screen`).

### 17.4 카드 창

- 파일 고르기: 제목 "드라이브 n에 넣을 디스크", 부제 = 지금 폴더, 오른쪽 칩 = 지금 디스크. 줄무늬 목록(폴더 먼저, 이름순), 아이콘, 오른쪽에 종류(DOS 순서·ProDOS 순서·섹터 이미지·니블)·크기, 스크롤 막대, 아래 명령 줄(↑↓ · Enter · Backspace · Del · Esc).
- 키 안내·정보: 같은 카드 + 구역 머리 + 키 칩. Esc/Enter = 메뉴로 돌아감.

### 17.5 옆 자리 칩

기계 화면 양옆 여백이 150점(배율 2면 300점) 이상일 때(예: 1366x768, 1920x1080) 늘 보인다. 위끝은 **기계 화면 위끝(`scr_y`)에 맞춘다**(메뉴가 열려 막대와 겹치면 막대 아래로). 왼쪽: 기계 카드(여섯 색 줄 + "Apple ][+" + "48K · Disk II"). 오른쪽: 드라이브 1·2(DRIVE 아이콘: 비어 있음 회색, 들어 있음 초록, 도는 중 빨강), 속도, 소리(SOUND/MUTE), 조이스틱. 내용이 바뀔 때만 다시 그림.

### 17.5a 시스템 ROM 폴더 이름: `\ROMS` → `\SystemROMS`

사용자 ROM(APPLE2P.ROM, DISK2.ROM …) 폴더를 `\SystemROMS`로 바꿨다(`src/apple2.c` ROM 찾기, `tools/mkimage.py`, 대체 ROM 안내 글). 0.5.0까지 쓰던 USB의 `\ROMS`도 찾는다(`\SystemROMS`에 없을 때).

### 17.6 PC에서 보는 시험 `host/fehost.c` (`make build/fehost`)

`fe.c`를 리눅스에서 그대로 돌려 해상도를 골라 PPM으로 찍는다: `build/fehost 루트 1366 768 f:200 k:57 shot:a.ppm` (k: 스캔 코드, e: E0 확장 키). QEMU가 고르지 않는 해상도(1366x768, 1280x1024, 800x600)의 배치를 확인하는 데 씀.

### 17.7 확인

| 시험 | 결과 |
|---|---|
| QEMU UEFI 1920x1200: 메뉴 막대·드롭다운·하위 메뉴·키 칩·파일 고르기·키 안내·모니터 바꾸기 | 맞음 |
| QEMU 레거시 1920x1200: 드라이브 1 ▶ 디스크 넣기 → 파일 고르기, 실행 → 리셋 | 맞음 |
| QEMU UEFI·레거시: `\Icons` PNG 아이콘을 읽어 메뉴·파일 고르기에 그림 | 맞음 |
| fehost 1366x768 / 1280x1024 / 800x600 / 1920x1080: 배치·옆 칩 | 맞음 (800x600은 키 안내 마지막 구역이 잘림) |
| `make test` (CPU·디스크·기계) | 전부 통과 |

## 18. 0.6.0 결과 (슬롯 구성 · Mockingboard)

Apple II처럼 슬롯 0~7에 꽂은 카드에 따라 장치가 생긴다. 카드가 없는 슬롯은 떠 있는 버스를 읽는다.

### 18.1 참고한 열린 소스

| 소스 | 라이선스 | 가져온 것 |
|---|---|---|
| AppleWin (github.com/AppleWin/AppleWin) `source/6522.cpp`, `Card.h`, `CardManager.cpp` | GPL v2 이상 | 6522 타이머 동작(불러온 뒤 latch+2 사이클에 IRQ, 자유 실행 주기 latch+2, IRB/IRA = 출력 \| ~DDR, 켤 때 T1 latch $FFFF), 카드 종류·슬롯 규칙(Language Card는 슬롯 0) |
| Fuse 에뮬레이터 `sound.c` (AppleWin `source/AY8910.cpp`) | GPL v2 이상 | AY-3-8912 실측 음량 표, 잡음 17비트 RNG, 엔벨로프 끝 처리 |
| Virtual ][ (상용, 소스 없음) | — | 화면만 참고: "Slot connections" 나무 목록 + 오른쪽 "Slot contents" 고르기 + "카드를 바꾸면 다시 켬" 안내. 프로그램 코드·그림은 쓰지 않음 |

GPL 코드를 옮겨 왔으므로 X86APPLEII 소스·바이너리는 GPL v2 이상 조건으로 배포한다(소스 zip을 함께 배포).
본체는 실수 연산을 쓰지 않으므로(커널 `-mgeneral-regs-only`) 위 동작을 정수로 다시 썼다.

### 18.2 슬롯 (`src/apple2.c`)

- `\INI\APPLE2P\machine.ini`: `Slot0=LanguageCard` … `Slot7=Empty`. 이름은 대소문자·빈칸 무시(`DiskII`/`Disk II`/`Disk2`, `Mockingboard`/`MB`, `LanguageCard`/`LC`, `Empty`/`None`). 파일이 없으면 Slot0=LanguageCard, Slot6=DiskII.
- 규칙: Language Card는 슬롯 0에만, 슬롯 0에는 Language Card만, Disk II 2장까지, Mockingboard 1장. 어기면 그 줄을 무시하고 상태 줄에 `machine.ini: … S7`.
- `$C080+16n` (DEVSEL): 슬롯 n의 카드 — Language Card 스위치 / Disk II 스위치 / 빈 슬롯은 떠 있는 버스. `$Cn00~$CnFF` (IOSEL): Disk II 부트 ROM / Mockingboard VIA / 빈 슬롯은 떠 있는 버스. `$C800~$CFFF`: 떠 있는 버스.
- 드라이브 번호: Disk II 카드를 슬롯 번호가 큰 것부터 0, 1 → 드라이브 1·2 = 부팅하는 카드(자동 시작 ROM이 7 → 1로 찾음), 3·4 = 둘째 카드.
- 대체 슬롯 ROM(`src/bootrom.c`)도 카드가 꽂힌 슬롯의 `$Cn00 / $Cn5C / $CnF0`에서 덫이 걸림. `$2B` = 슬롯 x 16.

### 18.3 Mockingboard (`src/mockingboard.c/h`)

- `$Cn00~$Cn7F` VIA 1 → AY 1, `$Cn80~$CnFF` VIA 2 → AY 2. 포트 B PB0 BC1, PB1 BDIR, PB2 /RESET, 포트 A 데이터.
- IRQ: VIA 타이머 → CPU IRQ 선 비트 0. 프레임 고리는 다음 타이머 사건(`mb_next_event`)에서 CPU를 멈춰 IRQ 선을 사이클 단위로 맞춘다.
- AY: 시계 1.0227 MHz, 시계/8 단위로 톤·잡음·엔벨로프. 48 kHz 표본은 스피커와 같은 경계로, 레지스터를 쓰는 순간까지 미리 그림(프레임 안 시각이 맞음). 두 AY를 모노로 합쳐 직류를 걸러 스피커에 더함.
- 시험 `tests/mbtest.c`: 톤 주기 $100 → 249.2 Hz(이론 249.1 Hz), 타이머 1 IRQ, 슬롯 규칙, 빈 슬롯.

### 18.4 프런트엔드

- 드라이브 4대까지(`NDRV`): 파일 메뉴 "드라이브 n (슬롯 s): 이름", 카드가 없는 드라이브는 숨김. `\X86APPLE.INI` Disk1~4, WP1~4. F3/F4 = 드라이브 1/2.
- **실행 → 슬롯 구성...** (Virtual ][ 창처럼): 왼쪽 나무 목록(Apple ][+ › 슬롯 연결 › 슬롯 0~7, Disk II 아래 "연결 1·2: 드라이브 n · 디스크 이름", 내장 연결: 화면 출력·카세트·게임 연결), 오른쪽 "슬롯 n 내용 ◀ 카드 ▶" + 카드 그림 + 설명 + "카드를 꽂거나 빼면 기계를 다시 켭니다". ↑↓ 슬롯, ←→ 카드, Enter = `machine.ini`를 쓰고 기계를 다시 조립·전원 켜기(바뀐 디스크는 저장 뒤 다시 넣음), Esc 취소. 바꾼 슬롯은 `*`.
- 옆 칩: 드라이브 칩이 드라이브 수만큼, 이름에 슬롯(`드라이브 1 · S6`). 기계 카드 둘째 줄 = 꽂은 카드(`48K · LC · Mockingboard · Disk II x2`).

### 18.4a 0.6.1: 기종 설정 폴더 이름 `\MACHINES` → `\INI`

`\INI\APPLE2P\machine.ini`. 슬롯 구성 창은 이 자리에 쓰고(폴더가 없으면 만듦), 켤 때 `\INI`에 없고 0.6.0의 `\MACHINES\APPLE2P\machine.ini`가 있으면 그것을 읽는다 (`kernel/fe.c` `machine_dir()`). 소스의 `machines/` 폴더도 `ini/`로.

### 18.4b 0.6.2: 메뉴 막대 키 안내·아래 상태 줄 없앰

- 메뉴 막대 오른쪽의 키 안내 칩(←→ 메뉴 ↑↓ 항목 Enter 실행 Esc 닫기)을 소스에서 지웠다. 오른쪽 끝에는 X86APPLEII 로고만.
- 화면 맨 아래 글자 상태 줄(`draw_status`)과 F10(상태 줄 늘 보이기), 옵션 메뉴의 그 항목을 지웠다. 드라이브·속도·소리 상태는 옆 칩으로 보고, 알림(디스크 넣음·저장 실패 등)은 도움말 → X86APPLEII 정보의 "마지막 알림"에 남는다.

### 18.5 확인

| 시험 | 결과 |
|---|---|
| `make test` (+ `mbtest`) | 전부 통과, Mockingboard 톤 249.2 Hz |
| a2run: 기본 구성 DOS 3.3 부팅, Disk II 슬롯 5만 → ProDOS가 슬롯 5에서 부팅 | 맞음 |
| fehost 1366x768: 슬롯 구성 창, 슬롯 3에 Disk II 추가 → machine.ini 씀, 다시 켜서 드라이브 4대, 디스크 다시 넣음 | 맞음 |
| QEMU UEFI·레거시: 부팅, 슬롯 구성 창 | 맞음 |
| Mockingboard 음악 프로그램(실제 디스크) | 디스크를 받으면 확인 |

## 19. 0.7.0 결과 (OpenEmulator 방식 기기 구성)

사용자가 준 OpenEmulator 1.1.1 소스(libemulation, GPL v3)를 살펴보고 기기 구성 방식을 그것에 맞췄다.

### 19.1 OpenEmulator에서 가져온 것

| OpenEmulator | X86APPLEII |
|---|---|
| EDL `<port type="Apple II Slot" group="expansions">` / `<connector type=…>`: 기계·카드는 포트를 갖고, 기기는 맞는 커넥터 종류의 포트에만 꽂힘 | 포트 종류 `CN_SLOT0`(슬롯 0), `CN_SLOT`(슬롯 1~7), `CN_DRIVE`(Disk II 카드의 Drive 1·2), `CN_VIDEO`(화면 포트), `CN_GAME`(게임 포트). 라이브러리 기기 `libdev[]`마다 커넥터 종류 |
| 기기 창: 기계 → 확장(expansions) / 주변기기(peripherals), 카드 밑에 카드의 포트 | 왼쪽 목록: Apple ][ plus › 확장 슬롯(슬롯 0~7, Disk II 카드 밑에 드라이브 1·2) › 주변기기(화면 포트, 게임 포트) |
| 하드웨어 라이브러리: 그림 + 이름 + 설명, 포트에 끌어다 꽂음 | 오른쪽: 포트(커넥터 그림) · 연결된 기기(그림·만든 곳·설명) · 라이브러리(그 포트에 맞는 기기만). Enter로 꽂기, Del로 빼기 |
| `Apple Disk II Interface Card.xml`의 drive1/drive2 포트 | `machine.ini` `Slot6.Drive1=DiskII`, `Slot6.Drive2=Empty`. 빈 드라이브 포트는 디스크를 넣을 수 없고 메뉴·옆 칩에서 숨김 |
| `AppleIISlotController`: $Cn00 접근 → 그 카드의 $C800 확장 ROM, $CFFF → 끔 | `a2.c8_slot` (지금 카드들은 확장 ROM이 없어 떠 있는 버스) |
| `SAMDACCard` (Zellyn Hunter): $C0n0~$C0nF 쓰기 → 8비트 DAC, 읽기 → 떠 있는 버스 | 카드 `CARD_SAM` (`SAM`): 쓴 시각·값을 기록해 48 kHz 표본 구간마다 시간 평균 |
| 커넥터 그림 Edge50 / Header2x10 / DIP16 / RCA Female | `Icons\PORT_SLOT.png` `PORT_DRIVE.png` `PORT_GAME.png` `PORT_VIDEO.png` |

OpenEmulator에 든 Apple ROM 파일과 Apple 로고가 보이는 기기 사진은 쓰지 않았다. 라이선스: OpenEmulator GPL v3 → X86APPLEII 전체를 GPL v3로 (`NOTICE.TXT`).

### 19.2 기기 구성 창 (실행 → 기기 구성...)

- 왼쪽 목록 ↑↓로 포트, Enter·→로 라이브러리, 라이브러리에서 ↑↓·Enter로 꽂기(첫 줄 "비우기"), ←·Esc로 목록, Del로 빼기.
- 화면 포트 = 모니터 4종(옵션 → 모니터와 같음), 게임 포트 = 조이스틱 3종(키패드·USB 게임패드·마우스).
- 바꾼 포트는 `*`. Esc로 닫을 때 바뀐 것이 있으면 "바꾼 구성을 적용할까요?" (Enter 적용 / Esc 버리기 / Backspace 계속). 카드·드라이브가 바뀌면 `machine.ini`를 쓰고 기계를 다시 켬, 화면·게임 포트만이면 바로 적용.
- 규칙: Language Card는 슬롯 0에만, Disk II 카드 2장, Mockingboard 1장, S.A.M. 1장.

### 19.3 확인

| 시험 | 결과 |
|---|---|
| `make test` (`mbtest`에 드라이브 포트·S.A.M. 추가) | 전부 통과 |
| fehost: 기기 구성 창, 드라이브 2 빼기 → `Slot6.Drive2=Empty` 저장, 다시 켜서 드라이브 2 숨김 | 맞음 |
| QEMU UEFI·레거시: 기기 구성 창 | 맞음 |

### 19.4 0.7.1: OpenEmulator ROM · 기기 사진

사용자 허락으로 OpenEmulator 1.1.1 자료(`modules/libemulation/res`)의 Apple ROM과 기기 사진을 쓴다. 둘 다 **사용자 USB에만** 넣고, 배포 img·src zip에는 넣지 않는다 (Apple 저작물·상표).

- 본체 ROM: `\SystemROMS\APPLE2P.ROM`(12 KB)이 없으면 낱개 칩 6개를 이어 붙인다: `341-0011-D0.bin` `341-0012-D8.bin` `341-0013-E0.bin` `341-0014-E8.bin` `341-0015-F0.bin` `341-0020-F8.bin` (각 2 KB, $D000~$FFFF). OpenEmulator II+ ROM은 사용자 `APPLE2P.ROM`과 2바이트만 다름.
- 글자 ROM: `APPLE2P_CHAR.ROM` / `341-0036.bin` / `CHAR.ROM` 중 처음 것의 앞 512바이트(문자×8+줄, 각 `& 0x7F`, bit6 = 왼쪽 점)를 `charrom`에 씀 (`has_charrom`). 없으면 내장 글꼴.
- Disk II 부트 ROM: `DISK2.ROM`에 더해 `341-0027.bin`(P5, 256 B)도 찾음 → 진짜 P5로 부팅 (`has_disk=1`). 없으면 대체 부트 ROM.
- 기기 사진: `\Icons\DEV_*.png` (128x128 RGBA). `libdev[]`에 `photo` 칸, `devs_load()`(`ports_load()` 끝에서), `dev_draw()`: 사진이 있으면 `draw_rgba_scaled`, 없으면 아이콘. "연결된 기기" 상자의 그림을 `LH*4`로 키움 (OpenEmulator 기기 창처럼). 기계 머리 그림은 `DEV_APPLE2.png`.

| 파일 | OpenEmulator 원본 |
|---|---|
| DEV_LANGUAGE | Apple/Apple Language Card |
| DEV_DISK2CARD | Apple/Apple Disk II Interface Card |
| DEV_DISK2 | Apple/Apple Disk II |
| DEV_MON_COLOR | Apple/AppleColor Composite Monitor IIe |
| DEV_MON_MONO | Generic/Monochrome Monitor |
| DEV_MON_GREEN | Apple/Apple Monitor II |
| DEV_MON_AMBER | Apple/Apple Monitor III |
| DEV_JOY | Apple/Apple Hand Controllers |
| DEV_SAM | Don't Ask/S.A.M. Front |
| DEV_APPLE2 | Apple/Apple II |
| (Mockingboard) | 사진 없음 → 아이콘 |

확인: `make test` 전부 통과. 호스트에서 낱개 ROM·P5·글자 ROM으로 DOS 3.3·ProDOS 부팅, 진짜 글자 모양. QEMU UEFI·레거시: 시험 디스크 진짜 P5로 부팅, 기기 구성 창 사진 (레거시 8bpp 색 육면체로도 맞음).

## 20. 0.8.0 구현 결과 (상태 저장 · 화면 저장 · 새 디스크 · 기종별 설정 · 알림)

### 20.1 상태 저장 (`src/apple2.c` `a_state_*`, `kernel/fe_state.inc`)

- 코어 약속 `EmuCore`에 `state_size` / `state_save` / `state_load`를 더함. Apple II 코어는 `Apple2` 구조체를 그대로 쓰되 ROM 3개(rom·charrom·disk_rom), 디스크 니블 4대분, 화면 버퍼는 뺀다 → 약 120 KB.
  불러올 때 CPU 버스 함수·ROM 유무·디스크 파일 정보(넣었는지, 쓰기 금지, 순서, 이름)·단색·대문자 설정은 지금 것을 남기고, 디스크 `dirty`는 지움. 슬롯·드라이브 포트가 다르면 -3.
- 프런트엔드 파일 = `StHeader`(마법 `X86A2ST1`, 판, 기종 `APPLE2P`, 기기 구성 card[8]·drv[8][2], 디스크 경로 4개·쓰기 금지, 속도, 시각, 64비트 여부) + 코어 내용.
- 저장 전에 바뀐 디스크를 파일로 쓰고, 상태에는 경로만 넣음 (X86MSX 2.10과 같음). 불러올 때: ① 기기 구성이 다르면 `machine.ini`를 그때 구성으로 쓰고 기계를 다시 조립 ② 디스크를 그때 경로에서 다시 넣음 ③ 기계 상태.
- 폴더는 기종마다: `\STATES\APPLE2P\QUICK.STA`(F8 저장 / F7 불러오기), `STATE0001.STA`…(Alt+F8 / Alt+F7 목록 창: 새것부터, 둘째 줄에 그때 디스크, Del 두 번 = 지우기).
- 레거시(32비트 gcc)와 UEFI(64비트 clang)는 구조체 배치가 달라 서로 불러올 수 없음 → 머리의 `boot64`로 알아보고 "UEFI로 켰을 때 저장한 상태" 처럼 알림.
- 시험 `tests/sttest.c`: 디스크가 도는 중에 저장 → 90프레임 → 불러오기 → 90프레임이 RAM·화면·사이클·소리까지 같음, 잘못된 파일·다른 구성 거절.

### 20.2 화면 저장

PrtScr(또는 Alt+PrtScr = SysRq): `\SCREENSHOTS\X86APPLEII_0001.PNG`…, 560x384 24비트(한 줄을 두 번), 지금 모니터 색. zlib 저장 블록(압축 없음, X86MSX와 같음) → 약 630 KB.

### 20.3 새 디스크 만들기 (파일 → 새 디스크 만들기...)

| 형식 | 파일 | 내용 |
|---|---|---|
| DOS 3.3 데이터 디스크 | `\DISKS\이름.DSK` (DOS 순서) | T17S0 VTOC(볼륨 254, 트랙 3~34 빔, 17 제외), T17 S15~S1 목록 사슬. 트랙 0~2는 DOS 자리로 남김 |
| ProDOS 빈 볼륨 | `\DISKS\이름.PO` | 블록 2~5 볼륨 목록(이름 = 파일 이름, 만든 날짜 = PC 시계), 블록 6 비트맵(7~279 빔) |
| 포맷 안 된 디스크 | `\DISKS\이름.DSK` | 모두 0 (INIT / FORMAT용) |

DOS·ProDOS 디스크의 부트 섹터에는 X86APPLEII가 만든 작은 코드: 부팅하면 "THIS IS A DATA DISK, NOT A BOOT DISK."를 찍고 멈춤 (Apple 코드가 들어가지 않음). 만든 뒤 바로 드라이브에 넣을 수 있음.
확인: 진짜 DOS 3.3에서 `CATALOG,D2` → `SAVE TEST,D2` → 다시 켜서 `RUN TEST,D2` = HELLO, ProDOS에서 `CAT,S6,D2` = /MYDISK 273블록 빔, `SAVE /MYDISK/PROG`.

### 20.4 기종별 드라이브 설정 · 디스크 기억 옵션

- 고친 문제: 디스크를 꺼내도 다시 켜면 돌아옴 — 꺼낼 때 `dpath`만 지우고 설정 파일의 옛 경로(`ini_disk`)가 남았고, 켤 때 드라이브 1이 비면 `\DISKS` 첫 디스크를 넣었기 때문. 이제 꺼내면 둘 다 지우고, `\DISKS` 첫 디스크는 그 기종을 처음 켤 때(기종별 설정 파일이 없을 때)만.
- 기종별 설정 `\INI\APPLE2P\settings.ini` = `WP1~4`, `Disk1~4`. IIe·IIc가 들어오면 `\INI\APPLE2E\settings.ini` 처럼 따로. 공통 `\X86APPLE.INI`에는 화면·속도·소리·조이스틱·대문자·`RememberDisks`. (0.7까지의 공통 파일 디스크 값은 기종별 파일이 없을 때 한 번 읽음)
- 옵션 → "다시 켜도 디스크 그대로 (기종마다)" (`RememberDisks`, 기본 켬): 끄면 켤 때 드라이브가 비어 있고 디스크 경로를 저장하지 않음.

### 20.5 알림

0.6.2에 화면 아래 상태 줄을 없앤 뒤 알림이 보이지 않던 것을, 모든 알림(`show_msg`·상태 저장·디스크 넣기·꺼내기·저장)을 기계 화면 **가운데** 카드로 2.5초 (사용자 요청). "D1: …" 알림은 제목 "드라이브 1". 메뉴가 열려 있으면 닫힌 뒤에 뜸. 떠 있는 동안 매 프레임 다시 그리고, 사라지면 그 아래 화면 줄을 다시 그림.

### 20.6 메뉴·키·아이콘

- 파일 메뉴: 새 디스크 만들기, 빠른 저장(F8), 빠른 불러오기(F7), 상태 저장 (새 파일)(Alt+F8), 상태 불러오기...(Alt+F7), 화면 저장(PrtScr). 키 안내 창에 "상태와 화면".
- 아이콘 4개 추가 (`tools/mkicons_hd.py`, `\Icons`): SAVE, LOAD, CAMERA, NEWDISK.
- `host/fehost.c`: 모든 파일 쓰기·만들기·지우기·시계·작업 메모리, `p:`/`r:`(누름·뗌), `ms:`(기다림). `host/a2run.c`: `--disk2`.

### 20.7 확인

| 시험 | 결과 |
|---|---|
| `make test` (+ `sttest`) | 전부 통과 |
| fehost: F8 → F7, 기기 구성이 다른 상태 불러오기(machine.ini 되돌림), 꺼낸 디스크가 다시 켜도 빔, 새 디스크 창 | 맞음 |
| QEMU UEFI·레거시: F8 저장 → 다시 켜서 F7, PrtScr PNG, 새 디스크 창 | 맞음 |

### 20.8 0.8.1: 실제 Apple II 속도에 맞춤 (AppleWin·OpenEmulator와 같게)

사용자: "이상하게 빠르다". 기계 자체 시간은 맞았다 (프레임 = 262줄 x 65사이클 = 17,030사이클, 16.688 ms → 1.0205 MHz, Harte 사이클 시험 통과). 빨라지던 까닭 두 가지를 고침:

1. **디스크 가속이 너무 오래 켜짐.** 0.5부터 "디스크가 도는 동안 최대 속도"가 기본으로 켜져 있었는데, 판정이 "모터가 돔"이라 프로그램이 디스크를 다 읽고 모터를 끈 뒤에도 실제 모터가 멈추기까지의 1초(Disk II 지연) 동안 계속 최대 속도였다. 게임이 장면마다 디스크를 읽으면 읽은 뒤 1초씩 수십 배로 달렸다.
   → `disk2_busy()`: 모터가 돌고 **최근 20 ms 안에 컨트롤러를 건드렸을 때만** 가속 (`EmuCore.media_busy`). 디스크를 읽는 동안만 빠르고, 나머지는 1배 (AppleWin "Enhanced disk speed"와 같은 느낌, OpenEmulator는 가속 없음 = 메뉴에서 끄면 같음).
2. **UEFI 시계.** UEFI는 켤 때 `BS->Stall(0.1초)`로 TSC 주파수를 쟀는데 펌웨어에 따라 몇 % 틀릴 수 있다 (그러면 그만큼 빠르거나 느리고, 잰 속도도 100%로 보임).
   → 0.2초로 재고, 켠 뒤 5분 동안 펌웨어 시계(GetTime)의 초 경계를 잡아 10초 이상 모이면 0.3% 넘게 다를 때 고침 (`tsc_rtc_tick`). 밀리초 시계는 뒤로 가지 않게 기준을 옮김. 레거시는 PIT 1 kHz 인터럽트라 그대로.

보이게: 오른쪽 속도 칩 제목 "속도 · 지금 N%", 정보 창 "실제 속도 N% (1.02 MHz = 100%) · CPU 사용 N%" (메뉴가 열려 있던 1초는 뺌). QEMU UEFI 99%, 레거시 100%.

## 21. 0.9.0 구현 결과 (하드 디스크 카드)

### 21.1 카드 (`src/hdd.c/h`, `src/apple2.c`)

AppleWin "Hard disk" 카드와 같은 방식의 ProDOS 블록 장치. 한 장(보통 슬롯 7), 하드 디스크 2대. 카드 ROM 256바이트는 X86APPLEII가 직접 짠 코드 (슬롯마다 주소를 넣어 만듦, Apple 코드 없음).

| 자리 | 내용 |
|---|---|
| `$Cn00` 부팅 | 서명 `$Cn01=$20 $Cn03=$00 $Cn05=$03 $Cn07=$3C` (자동 시작 ROM이 슬롯 7 → 1로 찾는 값). 1번의 블록 0 → `$0800`, `LDX #슬롯x16`, `JMP $0801`. 실패하면 자동 시작 ROM이 찾는 중일 때(`$00`=0, `$01`=`$Cn`) `JMP $FABA`(다음 슬롯, 진짜 ROM에서 확인), 아니면 `JMP $E000` |
| `$CnE0` 드라이버 | `STA $C0n0`(명령 실행) → `LDX $C0n2` `LDY $C0n3` `LDA $C0n1` `CMP #1` `RTS` (A = 오류, C = 오류, STATUS면 X·Y = 블록 수) |
| `$CnFC~FF` | 블록 수 0(STATUS로), `$17`(2대·읽기·쓰기·상태), 입구 `$E0` |
| `$C0n0` 쓰기 | 0페이지 `$42` 명령(0 STATUS, 1 READ, 2 WRITE, 3 FORMAT), `$43` 장치(비트 7 = 2번), `$44~45` 버퍼, `$46~47` 블록을 읽어 512바이트를 한 번에 옮김 (Language Card 쓰기 허용도 따름) |
| 오류 | `$27` 입출력, `$28` 장치 없음, `$2B` 쓰기 금지, `$2D` 블록 번호 |

- 코어 약속(`EmuCore`): `set_block_io`(프런트엔드가 주는 블록 읽기·쓰기), `hdd_count/slot/insert/eject/name/leds/set_wp`. 이미지 내용은 코어에 올리지 않음 → 32 MB(65535블록)까지.
- `machine.ini`: `Slot7=HardDisk` (기본 구성에도 넣음 — 이미지가 없으면 자동 시작 ROM이 슬롯 6으로 넘어감). 기기 구성 창 라이브러리에 "하드 디스크 카드"(사진 `Icons\DEV_HDDCARD.png` = OpenEmulator R&D CFFA), 1장만.
- 상태 저장: 하드 디스크는 경로만 (`StHeader.hpath/hwp`, 마법 `X86A2ST2`), 불러오면 그때 파일을 다시 염.

### 21.2 플랫폼·프런트엔드

- `FePlatform.hd_open/close/read/write/flush`에 장치 번호 `u`를 더함 (두 파일을 함께). 레거시 = 파일의 FAT 구간표로 장치 LBA에 바로, UEFI = 파일 프로토콜 + 1초 쉬면 `Flush`.
- `.hdv` `.po`(큰 것) = ProDOS 순서 그대로, `.2mg` = 머리의 데이터 위치(보통 64바이트, 512 정렬이 아니면 두 섹터를 읽고 씀)·길이·잠금 비트.
- 파일 메뉴 "하드 디스크 1·2 (슬롯 7): 이름" → 넣기...(`\HARDDISK`, `.HDV .PO .2MG`), 꺼내기, 쓰기 금지. 카드가 없으면 숨김. 오른쪽 칩 "하드 디스크 1 · S7"(읽고 쓸 때 빨강). 기종별 설정 `HDD1/HDD2`, `HWP1/HWP2`.
- 새 디스크 만들기: "ProDOS 하드 디스크 (.HDV)" 5·10·20·32 MB, `make_file`로 앞부분(부트·볼륨 목록·비트맵)만 쓰고 나머지 0. 부트 블록은 자동 시작 중이면 다음 슬롯으로 넘김 (빈 하드 디스크가 디스크 부팅을 막지 않게).
- `tools/mkprodos_hdv.py`: ProDOS 디스크(.dsk/.po)의 파일을 새 크기의 .hdv로 옮김 (부트 블록은 원본, 목록·비트맵은 새로). 개인용 이미지의 `PRODOS20.HDV`(/HD20, 40960블록) = 사용자의 ProDOS B.4 디스크로 만듦.

### 21.3 확인

| 시험 | 결과 |
|---|---|
| `make test` (+ `hddtest`: 서명, STATUS·READ·WRITE, 범위·쓰기 금지·장치 없음) | 전부 통과 |
| 호스트: 디스크로 ProDOS 부팅 + 빈 32 MB 볼륨 `CAT` `SAVE` `RUN` | 맞음 |
| 호스트: 하드 디스크만으로 ProDOS 부팅 (슬롯 7이 6보다 먼저), 빈 하드 디스크면 슬롯 6으로 넘어감 | 맞음 |
| QEMU UEFI·레거시: 개인용 이미지 PRODOS20.HDV로 부팅, `CAT`, `SAVE` → 다시 켜서 `RUN` | 맞음 |

## 22. 1.0.0 구현 결과 (Apple ][+ 완성: WOZ · 시계 카드)

### 22.1 WOZ 디스크 (`src/disk2.c/h`)

- `.woz` 1.0·2.0 읽기 (INFO·TMAP·TRKS, 5.25인치만). 드라이브마다 비트열 48트랙 x 8 KB(트랙당 65,536비트까지), 1/4 트랙 지도는 반트랙 머리 위치 x 2로.
- 읽기: WOZ 비트 시간(INFO 39, 보통 32 = 4 µs = 4.08사이클)마다 한 비트를 시프트 레지스터로. 비트 7이 서면 데이터 레지스터에 보이고 **2비트(약 8사이클) 유지** 뒤 반쯤 찬 값 → RWTS의 7사이클 `LDA/BPL` 고리가 니블마다 정확히 한 번 받음 (진짜 Disk II처럼 10비트 동기 바이트로 자기 동기). 0이 3개 넘게 이어지면 MC3470처럼 아무 비트(약 30% 1).
- 쓰기: 래치를 넣으면 컨트롤러 시계(정확히 4사이클)마다 한 비트씩 내보냄 → DOS의 40사이클 동기 바이트가 10비트로 써짐. 빈 1/4 트랙에 쓰면 새 트랙(51,200비트).
- 머리가 트랙을 옮기면 비트 위치를 길이 비율로 옮김. 오래 안 봤으면(0.4초 넘게) 그만큼만 돌림.
- 저장: WOZ2로 다시 만듦 (머리 1536바이트 + 트랙마다 512바이트 블록, CRC32). 상태 저장에는 비트열을 넣지 않음 (파일에서 다시 넣음).
- 확인: `disktest` (10비트 동기 WOZ를 7사이클 읽기로 16섹터, 32사이클 쓰기 후 다시 읽기, 이웃 섹터 그대로, WOZ2 저장 후 다시 넣기), 진짜 DOS 3.3 WOZ(`tools/dsk2woz.py`로 만듦) 부팅·`CATALOG`·`SAVE`·`LOAD`, ProDOS WOZ 부팅.
- 참고: DOS 3.3은 WOZ(진짜 디스크 길이·틈)에서 니블 이미지(.dsk)보다 파일 읽기가 느림 (DOS 3.3이 섹터 사이 처리에 시간이 걸려 한 바퀴씩 더 도는 것 — 실기와 같음). 디스크 가속(디스크를 읽는 동안 최대 속도)이 켜져 있으면 느낌은 같음.

### 22.2 시계 카드 (`src/hdd.c` `clock_make_rom`, `src/apple2.c`)

- ProDOS의 ThunderClock 드라이버가 찾는 약속만 맞춘 카드 (ROM은 직접 짠 코드): 서명 `$Cn00/02/04/06 = $08 $28 $58 $70`, `$Cn08` 읽기 → `STA $C0n0` → 기계가 `$0200`에 `"MM,WW,DD,HH,MM,SS"` + CR (비트 7 켬, WW = 요일 0 일요일)을 씀, `$Cn0B` 방식(받기만).
- 시각은 프런트엔드의 PC 시계 (`EmuCore.set_clock(P.now)`, 레거시 = CMOS, UEFI = GetTime).
- ThunderClock에는 년도가 없어 ProDOS가 요일·날짜로 년도를 정함 → ProDOS 판의 년도 표에 따라 다름 (개인용 하드 디스크의 ProDOS B.4는 1987년으로 보임, 날짜·요일·시각은 맞음).
- 기본 구성 `Slot1=Clock`. 기기 구성 라이브러리 "시계 카드 (ThunderClock 호환)", 1장만. 아이콘 `CLOCK`.

### 22.3 확인

| 시험 | 결과 |
|---|---|
| `make test` (`disktest` WOZ, `hddtest` 시계 문자열) | 전부 통과 |
| 호스트: DOS 3.3·ProDOS WOZ 부팅, DOS `SAVE` → 저장한 WOZ2에서 `LOAD` | 맞음 |
| QEMU UEFI·레거시: 개인용 이미지(시계 + 하드 디스크)에서 ProDOS `SAVE` → `CAT`에 오늘 날짜 | 맞음 |
| 게임 목록(Lode Runner, Choplifter, Karateka, Oregon Trail, Ultima IV) | 디스크 이미지가 없어 아직 (사용자 실기 시험) |

## 23. 1.1.0 구현 결과 (Apple //e · Enhanced //e)

### 23.1 기종

| 기종 | 폴더 | CPU | ROM (`\SystemROMS`, OpenEmulator 파일 이름) |
|---|---|---|---|
| Apple ][+ | `\INI\APPLE2P` | 6502 | `APPLE2P.ROM` 또는 `341-0011~0020` (그대로) |
| Apple //e | `\INI\APPLE2E` | 6502 | `342-0135-A.bin`(CD) + `342-0134-A.bin`(EF), 글자 `342-0133-A.bin` (또는 `APPLE2E.ROM` 16 KB) |
| Apple //e Enhanced | `\INI\APPLE2EE` | 65C02 | `342-0304-A.bin` + `342-0303-A.bin`, 글자 `342-0265-A.bin` (또는 `APPLE2EE.ROM`) |

- 코어는 기종 폴더 이름 끝(`APPLE2E`, `APPLE2EE`)으로 기종을 정함 (`model_of`). ROM이 없으면 load가 실패하고 프런트엔드가 ][+로 되돌림 (알림).
- 실행 → 기종: 지금 기종의 디스크를 저장하고 설정을 쓴 뒤 새 기종의 `settings.ini`·`machine.ini`로 다시 조립. `\X86APPLE.INI`의 `Machine=`로 다음에도 그 기종. 상태는 `\STATES\<기종>`, 대문자 설정은 기종마다(//e 기본 끔).
- //e `machine.ini`: Language Card·확장 80열 카드(보조 64 KB)는 본체 (슬롯 0은 고칠 수 없음). 기본 Slot1=Clock, Slot4=Mockingboard, Slot6=DiskII, Slot7=HardDisk.

### 23.2 메모리·스위치 (`src/apple2.c`)

- 보조 메모리 `aux[48K]` + `aux_lc[16K]`. `$0000~$01FF`·LC = ALTZP, `$0200~$BFFF` = RAMRD/RAMWRT, 80STORE면 `$0400~$07FF`(HIRES면 `$2000~$3FFF`도) = PAGE2.
- `$C000~$C00F` 쓰기 = 80STORE, RAMRD, RAMWRT, INTCXROM, ALTZP, SLOTC3ROM, 80COL, ALTCHARSET (끔/켬). `$C010` = 스트로브 지움 + 비트 7 = 아무 키나 눌림. `$C011~$C01F` 상태 (LC 뱅크·읽기, 스위치들, `$C019` 화면 중 = 1, TEXT·MIXED·PAGE2·HIRES·ALTCHAR·80COL), 아래 7비트 = 키 래치.
- 내부 ROM `cxrom[$C000~$CFFF]`: INTCXROM이면 `$C100~$CFFF` 모두, SLOTC3ROM 끔이면 `$C3xx` 내부 + INTC8ROM 켬 → `$C800~$CFFF` 내부, `$CFFF`에 꺼짐.
- `$C05E`/`$C05F` = 더블 HiRes 켬/끔. 리셋 = MMU·IOU 스위치 끔, LC = ROM 읽기·뱅크 2.
- 하드 디스크 DMA도 RAMWRT·80STORE를 따름 (`mem_load`/`mem_store`).

### 23.3 화면 (`src/video.c`)

- 글자 ROM(4 KB, 앞 2 KB 사용): 값이 뒤집혀 있고 비트 0이 왼쪽. ALTCHARSET이면 `$40~$5F` MouseText, `$60~$7F` 반전 소문자. 기본 모음의 `$40~$7F`는 `$80~` 정상 글자를 깜빡임으로.
- 80열: 칸마다 보조 바이트 7점 + 본 바이트 7점 (560점). 더블 LoRes: 80칸, 보조 칸 색은 한 비트 돌려 저장된 값. 더블 HiRes: 보조 7비트 + 본 7비트, 색은 HiRes와 같이 4점 창으로.
- 80STORE면 PAGE2는 메모리 고르기라 화면은 1쪽.

### 23.4 확인

| 시험 | 결과 |
|---|---|
| `make test` (+ `iietest`: 스위치·상태·내부 ROM·80열·리셋) | 전부 통과 |
| 호스트: //e·Enhanced //e ROM으로 "Apple //e", ProDOS 하드 디스크 부팅(128K, 슬롯 3 80열 카드), `PR#3` 80열, DOS 3.3 부팅 | 맞음 |
| QEMU UEFI·레거시: 개인용 이미지 Enhanced //e, `PR#3` → `CAT` 80열 | 맞음 |

## 24. 1.2.0 구현 결과 (프린터 카드 · 마우스 카드)

### 24.1 프린터 카드 (`printer_make_rom`)

- 직접 짠 ROM 6바이트: `$Cn00` = `STA $C0n0` `JMP $FDF0`. `PR#n`이면 모니터·DOS가 글자마다 `$Cn00`을 A = 글자로 부름 → 기계 버퍼(4 KB)에 쌓고 화면에도(COUT1).
- 프런트엔드(`printer_frame`): 프레임마다 가져와 비트 7을 지우고 CR → CR LF, 2초 동안 더 안 오면 `\PRINTER\PRINTnnnn.TXT`에 씀 (켤 때마다 새 파일, 그 뒤로는 같은 파일을 다시 씀). 알림 "프린터 출력을 저장함".

### 24.2 마우스 카드 (`mouse_make_rom`, `mouse_fn`)

- Apple Mouse 약속: 서명 `$Cn05=$38 $Cn07=$18 $Cn0B=$01 $Cn0C=$20 $CnFB=$D6`, 입구 표 `$Cn12~$Cn19` = SETMOUSE, SERVEMOUSE, READMOUSE, CLEARMOUSE, POSMOUSE, CLAMPMOUSE, HOMEMOUSE, INITMOUSE. 입구마다 `STA $C0n0+번호` → `LDA $C0n8` → `LSR`(C = 결과) → `RTS` (ROM은 직접 짠 코드).
- 화면 구멍: X `$0478+n`/`$0578+n`, Y `$04F8+n`/`$05F8+n`, 상태 `$0778+n`(7 단추, 6 지난 단추, 5 움직임, 3·2·1 인터럽트 까닭), 방식 `$07F8+n`. CLAMPMOUSE는 `$0478/$0578`(최소)·`$04F8/$05F8`(최대), 처음 경계 0~1023.
- 인터럽트: 방식 비트 3(VBL)·1(움직임)·2(단추)면 프레임마다 CPU IRQ 비트 2, SERVEMOUSE가 지우고 C = 0.
- PC 마우스(USB·PS/2)를 카드로 (`mouse_card_frame`, 조이스틱 방식이 "마우스"면 조이스틱이 먼저).

### 24.3 그 밖

- 기기 구성: 라이브러리가 길면 고른 줄이 보이게 밀기, 기계 이름·사진이 기종대로 (`Icons\DEV_APPLE2E.png`).
- USB에 `\PRINTER` 폴더. 아이콘 `PRINTER`.
- 확인: `hddtest`에 프린터(글자 2개)·마우스(서명, INIT·SET·READ, 움직임·단추, 경계) 추가, `make test` 전부 통과. QEMU UEFI·레거시 부팅.

## 25. 1.2.1 게임 시험과 플로피 먼저 부팅

### 25.1 게임 목록 시험 (사용자 디스크 이미지, 배포 파일에는 넣지 않음)

| 게임 | ][+ | //e | Enhanced //e | 확인한 것 |
|---|---|---|---|---|
| Lode Runner (4play rev A·B) | 됨 | 됨 | 됨 | 시연, 키로 시작해 점수 오름 |
| Karateka (.do) | 됨 | 됨 | 됨 | 이야기 화면 → 싸움 화면 |
| Karateka II - The Movie (Side A) | 됨 | 됨 | 됨 | 약 23초 읽은 뒤 제목·움직이는 장면 (64K + Applesoft 필요, 읽기가 원래 김) |
| Ultima IV (Side A) | 됨 | 됨 | 됨 | 제목, 선택 메뉴(Mockingboard 항목 포함), 새 게임 이름 묻기 |

- QEMU UEFI(Karateka)·레거시(Lode Runner)에서 하드 디스크를 꽂은 채 부팅 확인.
- `host/a2run --trace N`: N프레임마다 PC·레지스터·화면 방식·LC·머리 위치·모터를 찍음 (시험용).

### 25.2 플로피 먼저 부팅 (옵션, 기본 켬)

- 문제: 기본 구성은 슬롯 7 하드 디스크 → 자동 시작 ROM이 7부터 찾으니 게임 디스크를 넣어도 ProDOS가 뜸.
- 하드 디스크 ROM의 부팅 읽기를 `JSR $CnF0`(STA `$C0n4` → JMP `$CnE3`)으로 바꿈. 기계가 `$C0n4` 쓰기를 받으면
  자동 시작 중(`$00` = 0, `$01` = `$Cn`)이고, 하드 디스크보다 아래 슬롯 Disk II의 드라이브 1에 디스크가 있으면 `$28`(장치 없음)을 돌려줌
  → ROM이 `$FABA`로 다음 슬롯을 찾아 플로피로 부팅. 아니면 보통 READ.
- `PR#7`이나 드라이브 1이 비었을 때는 그대로 하드 디스크로 부팅.
- `EMU_OPT_FLOPPY_FIRST`, 옵션 메뉴 "드라이브 1 디스크로 먼저 부팅 (하드 디스크보다)", `X86APPLE.INI`의 `FloppyFirst=`.
- 상태 저장 구조체는 바뀌지 않음 (설정은 `apple2.c` 안 정적 변수).

## 26. 2.0.0 Apple //c

참고: Apple IIc Technical Reference, MAME `apple2e.cpp`(BSD-3, 동작만 참고·코드 복사 없음). OpenEmulator에는 //c가 없음.

### 26.1 기종·ROM

- 기종 `A2M_IIC`, 폴더 `\INI\APPLE2C`(이름 끝 `apple2c`로 판별), CPU 65C02, 메모리 128K(본체 + 보조 64K, LC 본체).
- ROM `\SystemROMS\`: `APPLE2C.ROM`, `342-0445-B.bin`, `342-0445-A.bin`, `342-0033-A.bin`, `3420033a.256`, `342-0272-A.bin`, `a2c.128` 차례로.
  - 16 KB(ROM 255) 또는 32 KB(ROM 0·3·4). 앞 16 KB = `$C000`~`$FFFF`(뱅크 1), 뒤 16 KB = 뱅크 2 → `rom2[]`.
  - 글자 ROM은 Enhanced //e와 같은 `342-0265-A.bin`(CRC 2651014D = MAME `341-0265-a.chr`).
  - ROM이 없으면 오류 글 → 프런트엔드가 ][+로 켬(알림).
- 상태 저장: `rom2`는 ROM 묶음에 붙여 빼고 저장, `iic_rom32`는 지금 것을 지킴.

### 26.2 메모리 지도

- `$C100`~`$CFFF`는 늘 내장 ROM(INTCXROM·SLOTC3ROM 스위치는 써도 보이는 것은 같음). `$D000`~`$FFFF`는 LC 읽기면 RAM, 아니면 ROM.
- `$C02x` 아무 접근 = ROM 뱅크 바꿈(`romsw`). 32 KB ROM이면 `$C100`~`$FFFF` 전체가 뒤 뱅크. 켤 때 뱅크 1.

### 26.3 I/O (`iic_io`)

| 주소 | 동작 |
|---|---|
| `$C015` / `$C017` 읽기 | 마우스 X0 / Y0 인터럽트 비트 7, 읽으면 IRQ 내림 |
| `$C019` 읽기 | VBL 인터럽트 대기 (IIc는 VBLBAR가 아님) |
| `$C040`~`$C043` | XY 허용, VBL 허용, X0 모서리, Y0 모서리 상태 |
| `$C048` | 마우스 X/Y 인터럽트 지움 |
| `$C058`~`$C05F` | IOUDIS 꺼짐: DisXY/EnbXY, DisVBL/EnVBL, X0·Y0 모서리 (올라감/내려감). 켜짐: ][e처럼 애넌시에이터, `$C05E/F` 더블 HiRes |
| `$C060` | 40/80 스위치 (지금은 늘 40) |
| `$C063` | 마우스 단추 (눌리면 0) |
| `$C066` / `$C067` | 마우스 X1 / Y1 (방향) |
| `$C07x` | VBL 인터럽트 지움 + 패들. `$C078/A/C/E` 쓰기 = IOUDIS 켬, 홀수 = 끔. 읽기 짝수 = IOUDIS, 홀수 = 더블 HiRes |
| `$C098`~`$C09B` | 직렬 포트 1 (6551): 보낸 바이트 → 프린터 버퍼 → `\PRINTER`. 상태 = 보낼 수 있음, DCD·DSR 들어옴 |
| `$C0A8`~`$C0AB` | 직렬 포트 2 (모뎀): 받기만 하고 버림 |
| `$C0E0`~`$C0EF` | 내장 Disk II (드라이브 1 내장 + 2 바깥). 부트 코드는 본체 ROM `$C600` |

- CPU IRQ 비트: 8 = VBL, 16 = 마우스 XY. 192줄(수직 귀선 시작)에서 VBL 허용이면 IRQ.
- 마우스: PC 마우스 움직임을 `mcount_x/y`에 쌓고, 줄마다 한 칸씩 직교 신호로(X0 뒤집기 + X1 방향). 고른 모서리면 인터럽트. 펌웨어(본체 ROM)가 위치를 셈.

### 26.4 프런트엔드

- 기종 표에 `APPLE2C "Apple //c"`, 실행 → 기종 → Apple //c.
- 기기 구성 창: "본체에 든 장치 (//c는 슬롯이 없음)". 슬롯 자리마다 본체 장치 이름(직렬 1 프린터, 직렬 2 모뎀, 80열, 마우스, Disk II). 슬롯·드라이브는 바꿀 수 없음(알림), 모니터·조이스틱은 바꿈.
- 기계 사진 `\Icons\DEV_APPLE2C.png`(없으면 아이콘).
- `ini/APPLE2C/machine.ini`: 설명만(SlotN= 줄은 읽지 않음).

### 26.5 시험

- `tests/iictest.c`(가짜 32 KB/16 KB ROM): 내장 ROM, `$C028` 뱅크, LC, IOUDIS, VBL 인터럽트·지움·막기, 마우스 직교 신호·인터럽트·단추·방향, 더블 HiRes, 직렬 포트 → 프린터, 상태 저장 왕복, 16 KB ROM, ROM 없음 알림.
- 개발 중에만: Enhanced //e ROM의 `$C600`에 P5를 넣은 가짜 //c ROM으로 //c 모드에서 DOS 3.3 부팅·CATALOG, Karateka, QEMU UEFI·레거시 부팅 확인(가짜 ROM은 어디에도 넣지 않음).
- **남은 것**: 진짜 //c ROM으로 부팅·마우스 프로그램 확인 (사용자 ROM 필요). ROM 0의 UniDisk 3.5(SmartPort), ROM 3·4의 메모리 확장(`$C0C0`)은 아직 없음.

## 27. 2.1.0 기종 정리: Apple ][ · ][+ · //e · //c

사용자 요청: 기종은 **Apple ][, Apple ][+, Apple //e, Apple //c** 넷.

- 새 기종 `A2M_II` (처음 Apple ][): 폴더 `\INI\APPLE2`, CPU 6502, 48K(+ 슬롯 0 Language Card), 대문자만.
  - ROM: `\SystemROMS\APPLE2.ROM`(12 KB) 또는 OpenEmulator 칩 `341-0001-00`~`341-0004-00`(Integer BASIC `$E000`~`$F7FF` + 처음 모니터 `$F800`), `341-0016-00`(Programmer's Aid, `$D000`, 있으면). `$D800` 빈 소켓.
  - 자동 시작 ROM이 없어 켜면 모니터 `*`. 디스크 부팅은 `6 Ctrl+P` Enter (또는 `C600G`). 켤 때·기종을 바꿀 때 알림으로 알려 줌.
  - ROM이 없으면 오류 → ][+로 켬. ][+ ROM 이름 목록에서 `APPLE2.ROM`은 뺌(이제 Apple ][ 것).
- `A2_IS_E(m)` 매크로: //e 계열(//e, Enhanced //e, //c)만 보조 메모리·MMU·소문자. 예전 `model != A2M_PLUS` 판별을 모두 바꿈.
- 메뉴 실행 → 기종: Apple ][ / Apple ][+ / Apple //e / Apple //c, 나눔 선, "//e를 Enhanced로 (65C02 · MouseText)" 켜고 끄기.
  - //e는 이 선택에 따라 `APPLE2E` 또는 `APPLE2EE` 폴더·ROM. 설정 `IIeEnhanced=`(X86APPLE.INI). //e를 쓰는 중에 바꾸면 바로 다시 켬.
- 기종 표(fe.c) 순서는 그대로 두고 끝에 `APPLE2`를 붙임(0번 ][+ = ROM이 없을 때 되돌아가는 기종).
- QEMU UEFI·레거시: Apple ][로 켜 `*` → `6 Ctrl+P` Enter → DOS 3.3이 Integer BASIC `>`로 뜸.
- 주의: 자동 시작 ROM의 루틴을 쓰는 디스크(예: 크랙판 Karateka)는 처음 Apple ][에서 돌지 않음 (실기와 같음 → ][+로).
- 시험: `iictest`에 Apple ][(모델·6502·대문자·보조 메모리 없음·ROM 없음 알림·][+는 그대로) 추가. a2run으로 Integer BASIC(`E000G` → `>`), `6 Ctrl+P`로 DOS 3.3 부팅 확인.

## 28. 2.1.1 진짜 //c ROM 시험, IWM, ROM 판별

사용자가 준 ROM 5개를 살펴봄 (개인용에만 씀):

| 파일 | 크기 | 무엇 |
|---|---|---|
| `APPLE2C.ROM` | 32 KB | //c **ROM 0** (`$FBBF` = 0, `$FBC0` = 0, UniDisk 3.5 펌웨어). 뱅크 1 리셋 $FA62, 뱅크 2 벡터 $C788 |
| `apple2o.rom` | 12 KB | 처음 Apple ][: 341-0016(D0) + 341-0012(D8) + Integer BASIC 341-0001~0003 + 처음 모니터 341-0004 (리셋 $FF59) |
| `apple.rom` | 12 KB | Apple ][+: 341-0011~0015 + 자동 시작 모니터 (341-0020과 IRQ 벡터 2바이트만 다름) |
| `APPLE2.ROM` | 20 KB | 앞 8 KB 다른 것 + 끝 12 KB = 위 ][+ ROM과 같음 |
| `APPLE2E.ROM` | 32 KB | 끝 16 KB = Enhanced //e (342-0304 + 342-0303과 같음). 앞 16 KB는 다른 판 |

고친 것:
- **IWM (//c 디스크 칩)**: //c ROM 0은 켤 때 IWM 모드 레지스터를 쓰고 상태 레지스터로 확인 → 예전에는 같은 고리에서 멈춤.
  - `Disk2.iwm`(//c만): 모터를 끄라고 한 뒤 Q6H·Q7H 쓰기 = 모드(비트 0~4), Q6H·Q7L 읽기 = 상태(비트 7 쓰기 금지, 5 모터, 0~4 모드).
  - //c 리셋은 IWM도 리셋: 모터 끔, 모드·Q6·Q7 지움 (안 하면 Ctrl+Reset 뒤 모터가 꺼지길 기다리며 멈춤).
- **마우스**: 펌웨어가 앞 인터럽트를 받기 전에는 다음 칸을 내보내지 않음(움직임을 잃던 문제), PC 1칸 = //c 1칸(인터럽트가 두 칸에 한 번이라 2배).
  - 확인: Applesoft `PR#4 : PRINT CHR$(1) : PR#0 : IN#4 : INPUT X,Y,S` → PC 마우스 (40, 25) + 단추 = `40 25 2`.
- **ROM 판별 (이름보다 내용)**:
  - Apple ][: `APPLE2O.ROM`·`APPLE2.ROM`·`APPLE.ROM`(12/16/20 KB, 끝 12 KB) 중 리셋 벡터가 **$FF59**(처음 모니터)인 것, 없으면 칩 341-0001~0004.
  - ][+: 예전 이름 + `APPLE.ROM`·`APPLE2.ROM` 중 리셋 벡터가 **$FA62**(자동 시작)인 것.
  - //e·Enhanced //e: `APPLE2E.ROM`·`APPLE2EE.ROM`·`Apple2e.rom`·`Apple2e_Enhanced.rom`(16/32 KB, 끝 16 KB)의 **$FBC0** = $EA → //e, $E0 → Enhanced. 없으면 칩.
  - //c: 상태 줄에 ROM 판 (`$FBBF`: $FF = 255, 0, 3, 4).
- `a2run --mouse F dx dy 단추`, `--type`을 여러 번(두 번째부터 앞 입력이 끝난 뒤).

확인 (진짜 //c ROM 0): 켜면 "Apple //c", DOS 3.3 부팅·CATALOG, ProDOS B.4(//e로 알아봄 — B.4가 //c를 모름), PR#3 80열, Karateka·Lode Runner·Ultima IV, 마우스.
QEMU UEFI·레거시에서 //c로 Karateka 부팅. 올린 ROM만으로 다섯 기종(][, ][+, Enhanced //e, //c) 켜짐 (//e는 올린 파일에 없어 칩이 필요).

## 29. 2.2.0 ROM 판 고르기 · CPU 바꾸기

사용자 요청: "기종별로 오리지널과 개량형 등을 구분해서 CPU를 교체할 수 있도록". asimov 미러(`ftp.apple.asimov.net/emulators/rom_images`)의 ROM 묶음을 사용자가 받아 줌(ROMS.ZIP, apple_2c_original_rom, apple_2e_unenhanced_rom, apl2a100 등). 내용을 비교해서 판을 정했다 (§29.1). ROM 파일은 배포 이미지·소스에 넣지 않는다.

### 29.1 받은 ROM 확인

| 파일 | 크기 | 판별 | 결과 |
|---|---|---|---|
| `apple_iic_rom/APPLE2C.ROM` | 32 KB | 앞 16 KB `$FBC0=00`, `$FBBF=00` | //c ROM 0 |
| `apple2co.rom` | 32 KB (16 KB 두 번) | `$FBBF=FF` | //c ROM 255 |
| `ROMS/3420272A.BIN` | 16 KB | ROM 255와 `$C000~$C0FF`(I/O 자리)만 다름 | //c ROM 255 칩 |
| `ROMS/3420033A.BIN` | 16 KB | APPLE2C.ROM 앞 16 KB와 I/O 자리만 다름 | ROM 0의 **뱅크 1만** → 혼자는 못 씀 (거부) |
| `apple2eu.rom` | 32 KB | 뒤 16 KB = 342-0135 + 342-0134, `$FBC0=EA` | 원판 //e |
| `apple_iie_rom/APPLE2E.ROM` | 32 KB | `$FBC0=E0` | Enhanced //e |
| `APPLE2EKRK_V3.ROM` 등 | 32 KB | Enhanced에서 91바이트 고친 것(모니터 진입 해킹) | Enhanced로 보임 (사용자가 이름을 바꿔 넣으면 씀) |
| `apple_ii+_rom/APPLE2.ROM` | 20 KB | 리셋 `$FA62`, `$E000 = 4C 28 F1` | ][+ (341-0011~0015·0020 칩과 같음) |
| `apl2a100/APPLE2A.ROM` | 12 KB | 리셋 `$FA62`, `$E000 = 20 00 F0` (Integer BASIC) | ][ 자동 시작 (Dosius 합성판) |
| `ROMS/341020f8.bin` | 2 KB | ][+의 `$F800`과 같음 | 자동 시작 모니터 341-0020 |
| `13-sector-disk-ii-roms` | 256 B ×2 | DOS 3.2 P5·P6 | 이번 판에선 쓰지 않음 (13섹터 디스크는 나중) |

### 29.2 판 목록 (`src/apple2.c` var_*)

| 기종 | 판 0 | 판 1 | 판 2 | 판 3 | 자동 순서 |
|---|---|---|---|---|---|
| Apple ][ | 처음 모니터 (1977, 리셋 `$FF59`, 자동 시작 없음) | 자동 시작 모니터 (1979, Integer BASIC + 341-0020) | | | 0, 1 |
| Apple ][+ | Applesoft · 자동 시작 | 내장 대체 ROM | | | 0, 1 |
| Apple //e | 원판 (6502) | Enhanced (65C02 · MouseText) | | | 판 = 기종 폴더 (APPLE2E / APPLE2EE) |
| Apple //c | ROM 255 (16 KB) | ROM 0 (32 KB) | ROM 3 | ROM 4 | 0판 → 255 → 4 → 3 |

- **내용으로 고름** (`rom_kind`): 길이 16/32 KB이고 `$FBB3=06`이면 //e·//c. //c는 `$FBC0=00`(32 KB면 앞 절반), `$FBBF` = 판(`FF`·`00`·`03`·`04`, `05` = //c Plus는 받지 않음). 16 KB인데 판이 255가 아니면 뱅크 2가 없는 것이라 거부. //e는 끝 16 KB의 `$FBC0`(`EA` 원판, `E0` Enhanced). 그 밖 12~32 KB는 끝 12 KB의 리셋 벡터: `$FF59` = ][ 처음, `$FA62` + `$E000 = 20 00 F0` = ][ 자동 시작, `$FA62` 그 밖 = ][+.
- **찾는 차례** (`rom_find`): 한 파일 이름 목록(`one_files`: APPLE2.ROM·APPLE2O.ROM·APPLE2A.ROM·APPLE2P.ROM·APPLE2E.ROM·APPLE2EU.ROM·APPLE2C.ROM·APPLE2CO.ROM·APPLE2C_ROM0/3/4.ROM·342-0272-A 등)을 모두 읽어 판이 맞는 첫 파일, 없으면 칩 조립. 칩 이름은 여러 꼴을 다 봄: `341-0001-00.bin`(OpenEmulator), `341-0011-D0.bin`, `342-0135-A.bin`, `341011d0.bin`·`3420135A.BIN`(asimov ROMS.ZIP).
- ][ 칩: `$E000~$F7FF` = 341-0001~0003, `$F800` = 341-0004(처음) / 341-0020(자동 시작), `$D000` = 341-0016(있으면), `$D800` 빈 소켓 `FF`.
- 고른 판의 ROM이 없으면 자동으로 켜고 상태 줄에 "(고른 판의 ROM이 없어 자동으로)".

### 29.3 CPU 바꾸기

- `EMU_OPT_CPU`: 0 기종 기본(][·][+·원판 //e = 6502, Enhanced //e·//c = 65C02), 1 NMOS 6502, 2 65C02. 다음 `load`부터 (`cpu_init`의 모델만 바꿈). 실기의 "65C02 업그레이드"(][+·원판 //e에 65C02 꽂기)와 같은 실험이 됨.
- Enhanced //e·//c ROM은 65C02 명령을 쓰므로 6502로 바꾸면 멈춤(실기와 같음) → 알림에 "65C02 명령을 쓰는 ROM이라 6502로는 멈출 수 있음".
- 상태 저장에는 CPU 모델이 들어 있어 불러오면 저장할 때 CPU로 돎. ROM 판(`a2.romvar`)이 다르면 불러오지 않음(-3, 기기 구성이 다름).

### 29.4 인터페이스 (`EmuCore` 2.2)

- `set_option(EMU_OPT_ROMVAR, v)`: 다음 load의 판 (-1 자동). `set_option(EMU_OPT_CPU, c)`.
- `rom_probe(dir, rd)`: 그 기종 폴더의 판들 중 ROM이 있는 것 (비트). 기계 상태를 건드리지 않음 (작업 버퍼 `rimg`만).
- `rom_var_name(dir, v)`, `rom_var()`, `cpu_type()`.

### 29.5 프런트엔드

- 실행 → **ROM 판**: 자동 + 기종의 판들. ROM이 없는 판은 흐리게 "- ROM 없음", 쓰는 판에 점. //e는 자동이 없고(판 = 기종 폴더) 고르면 APPLE2E ↔ APPLE2EE로 바꿔 켬 (2.1의 "//e를 Enhanced로" 항목은 이 메뉴로 옮김).
- 실행 → **CPU 바꾸기**: 기종 기본(6502/65C02 표시) · 6502 (NMOS) · 65C02 (CMOS).
- 고르면 디스크를 저장하고 같은 기종을 다시 조립해 전원을 다시 켬 (`mach_switch_f(기종, 1)`), 알림 "ROM 판을 바꿔 다시 켰음: …" / "CPU를 6502로 바꿔 다시 켰음".
- 기종마다 `\INI\<기종>\settings.ini`에 `RomVar=`(-1 자동)·`Cpu=`(0 기본).
- 정보 창: 기계 줄에 지금 CPU("(바꾼 CPU)"), "ROM 판" 줄.
- 메뉴: 동작이 붙은 나눔 선(`{0, A_ROMVA, 0}`)도 숨길 수 있게, 하위 메뉴를 열 때 숨긴 항목은 건너뜀.
- 처음 Apple ][ 안내("6 Ctrl+P")는 처음 모니터 판에서만.

### 29.6 시험

- `tests/iictest.c`: ROM 0 판별, 16 KB ROM 0 거부, ROM 255, probe 마스크, 없는 판 → 자동, //c + 6502, ][+ + 65C02, ROM 없는 ][+ = 대체 판, ][ probe. 가짜 ROM에 `$FBB3=06` 표시를 넣음 (iietest도).
- `a2run --romvar N --cpu N --probe`. 진짜 ROM(사용자 USB)으로 DOS 3.3 부팅: ][ 처음(`C600G` → `>` Integer), ][ 자동 시작, ][+ 65C02, ][+ 대체, //e 원판·원판+65C02, Enhanced, Enhanced+6502, //c ROM 255·ROM 0 — 모두 "DOS VERSION 3.3 SYSTEM MASTER". //c ROM 0 + 6502는 멈춤(예상대로).
- fehost: ROM 판 메뉴(//c 4판, ROM 3·4 흐림), CPU 메뉴, ][ 자동 시작 판으로 바꿔 디스크 자동 부팅, //e 원판 → Enhanced, 정보 창.

## 30. 2.2.1 //e·//c가 안 켜지던 문제

사용자 사진: //c 화면 위에 "Apple //c" 대신 "A00,% //#", 드라이브 1·2 비어 있음.

| 문제 | 원인 | 고침 |
|---|---|---|
| 글자가 깨짐 ("Apple" → "A00,%") | 글자 ROM(342-0265-A / 342-0133-A)이 없을 때 만드는 대체 글자 ROM이 소문자를 `& $3F`로 대문자·숫자 자리에 넣음 ('p' $70 → '0' $30) | 대체 글자 ROM을 진짜 배치로: $00~$3F 반전 대문자, $40~$5F MouseText(Enhanced·//c는 바둑판 $56·$57만, 원판 //e는 반전 대문자), $60~$7F 반전 소문자, $80~$DF 정상, $E0~$FF 정상 소문자, $FF 바둑판(Enhanced 커서). 소문자 5x7 글꼴 `a2_font5x7_lc` 추가 |
| 멈춘 것처럼 보임 | 드라이브 1이 비어 //c·//e ROM이 디스크를 계속 기다림 (실기와 같음) | 켤 때·기종을 바꿀 때 알림 "드라이브 1이 비어 있어 디스크를 기다림: F3 디스크 넣기, F12(리셋) = BASIC" |
| ROM이 없으면 PC가 멈춤 | `fe_start`의 ][+ 대체: `settings_load()`가 X86APPLE.INI의 `Machine=`를 다시 읽어 기종을 //e·//c로 되돌림 → 두 번째 조립도 실패 → `fe_fatal`. 다시 켜도 같은 설정이라 메뉴로 돌아갈 수 없었음 | 대체 뒤 `mach_sel = 0`을 다시 둠 |
| 파일 이름이 다르면 ROM을 못 찾음 | 정해진 이름만 읽음 | 프런트엔드가 `\SystemROMS` 목록을 읽어 12·16·20·32 KB 파일 이름을 모두 코어에 줌 (`EmuCore.set_rom_files`), 코어가 내용으로 판을 고름 (§29.2) |
| 왜 안 되는지 모름 | 알림이 "ROM이 없음"뿐 | 못 찾으면 폴더에 있는 ROM과 종류를 알림에 붙임 ("SystemROMS에 있는 것: APPLE2E.ROM = //e Enhanced, …"). 알림은 " · "에서 줄을 나눠 4줄까지, 줄마다 1.5초 더 |

ROM 세트 (사용자 개인용, 배포 이미지에 넣지 않음): `APPLE2O.ROM`(][ 처음 = Programmer's Aid 341-0016 + 빈 소켓 + 341-0001~0003 + 341-0004), `APPLE2A.ROM`(][ 자동 시작 = 같은 것 + 341-0020), `APPLE2P.ROM`(][+ = 341-0011~0015 + 0020; asimov APPLE2.ROM은 IRQ 벡터 `$FFFE`가 `$FF59`로 2바이트 다름, 칩은 `$FA40`), `APPLE2EU.ROM`(원판 //e), `APPLE2E.ROM`(Enhanced), `APPLE2C.ROM`(//c ROM 0), `APPLE2CO.ROM`(ROM 255), 글자 `342-0133-A.bin`(원판 //e)·`342-0265-A.bin`(Enhanced·//c)·`341-0036.bin`(][·][+), Disk II P5 `341-0027.bin`.

## 31. 2.2.2 기기 구성 창 탭 (CPU · ROM 판 · 슬롯카드변경)

사용자 요청: 기기 구성 창의 탭 순서를 CPU, ROM 판, 포트·기기(이름을 "슬롯카드변경"으로).

- 창 위에 탭 3개: **CPU** · **ROM 판** · **슬롯카드변경** (0.7부터의 포트·라이브러리 화면). 바뀐 슬롯 구성이 있으면 탭 이름에 `*`.
- 키: Tab / Shift+Tab, 숫자 1·2·3, CPU·ROM 판 탭에선 ←→도 탭을 바꿈. 슬롯카드변경 탭에선 포트 목록에서 ←가 ROM 판 탭으로 (→·Enter는 라이브러리, 0.7과 같음. Tab은 이제 탭 바꾸기).
- CPU·ROM 판 탭의 줄은 실행 메뉴의 `m_cpu`·`m_romv` 항목을 그대로 씀(`pc_tab_rows`, 숨긴 항목·나눔 선 뺌) → 글자·체크·흐림·동작이 메뉴와 같음. Enter = `do_action` (디스크 저장 → 같은 기종 다시 조립 → 전원 다시 켬). ROM이 없는 판, 지금 쓰는 판, 슬롯 구성을 바꾼 채 고르면 알림 줄에 이유.
- 오른쪽 "지금": CPU(바꾼 CPU 표시), ROM 판, 상태 줄(읽은 ROM 파일), 주의(6502로 바꾸면 Enhanced //e·//c ROM은 멈춤 / 다시 켬).
- 창을 열면 마지막에 본 탭 (`pc_tab`, 처음은 CPU). 탭을 바꾸면 지금 쓰는 줄을 고른 줄로.
- 실행 메뉴의 "ROM 판"·"CPU 바꾸기" 하위 메뉴는 그대로 둠 (같은 동작).
- **2.2.3**: 사용자 요청으로 실행 메뉴에서 "ROM 판"·"CPU 바꾸기"를 뺌 (기기 구성 탭과 겹침). 실행 메뉴 항목 이름은 2.2.4부터 그냥 "기기 구성" (사용자 요청). `m_romv`·`m_cpu` 목록은 탭의 줄로만 씀. 메뉴 구성도 `X86APPLEII_메뉴구성도_v2.2.4.html`.

## 33. 2.4.0 풀화면 · 떠 있는 막대 · PC 마우스

사용자 요청: Virtual ][ 스타일 + 제안 디자인(디자인 캔버스 "X86APPLEII 새 화면 디자인"), "화면은 X86MSX처럼 풀화면, 위·아래 메뉴는 3초 뒤 사라지게, X86MSX처럼 마우스 모듈".

### 33.1 풀화면 (`kernel/fe.c` layout)
- X86MSX 3.0 방식: 위아래 2 mm(EDID `mm_h`, 없으면 높이 1 %)만 비우고 세로를 꽉 채움, 4:3, 가로 가운데(4의 배수). 정수 배율 대신 `row_y[193]`(줄마다 화면 y). 스캔라인 = 줄 높이 2 이상일 때 마지막 줄을 어둡게. `xmap` 4096.
- 옆 칩(드라이브·속도·소리·조이스틱, 기계 배지)은 그리지 않음(`side_draw` 끔) → 떠 있는 막대로.

### 33.2 떠 있는 막대 (`kernel/fe_mouse.inc`)
- **위 도구 막대**: 무지개 띠 + 기종 이름 + CPU·메모리 | 모니터(F5) · 스캔라인(F6) · Caps · 조이스틱(F10) | 저장(F8) · 불러오기(F7) · 멈춤(Pause) · 화면 저장(PrtScr) | 속도 네 칸(F2) | 음량 막대(F9 무음) | 오른쪽 끝 메뉴(F11) · 리셋(F12) · 전원(Ctrl+F12). 단추마다 아이콘(본체 아이콘 또는 그린 막대) + 이름 + 단축키 칩(새 키 F2·F5·F6·F10·Pause는 노란 글자). 켜진 것은 진한 초록 바탕, 가리키면 밝게.
- 폭이 모자라면 차례로: 배지 이름 작은 글씨 → 단추 이름 빼기(아이콘 + 키) → 속도 한 칸(누르면 다음)·음량 짧게 → 배지 빼기 (1920·1366·800에서 확인).
- **아래 드라이브 막대**: 연결된 드라이브·하드 디스크마다 칩(아이콘, "드라이브 1 · 슬롯 6", 이름 또는 "비어 있음 · 눌러서 넣기", 도는 중이면 빨간 테두리, F3/F4 칩). 많으면 폭을 줄임. 오른쪽: 마우스 안내, 지금 속도.
- 보이기: 켤 때, 마우스를 움직일 때, 단축키(F2·F3·F4·F5·F6·F7·F8·F9·F10·F12)를 누를 때. `OV_MS` 3000 ms 뒤 사라짐(포인터가 막대 위면 그대로). 사라질 때 `screen_redraw`로 밑 화면을 다시.
- 그리기: 기계 화면 줄(`draw_row`)이 막대 자리를 덮으면 `ov_dirty`, 상태 서명(드라이브 이름·불·속도·음량·가리킨 단추 …)이 바뀌면 다시 그림. 메뉴가 열려 있으면 그리지 않음.
- 누르기: 단추 = 같은 동작(`act_*`), 기종 배지 = 기기 구성 창, 드라이브 칩 = 파일 고르기 창 (오른쪽 단추 = 꺼내기), 음량 막대 = 누른 자리 값(10 단위), 음량 위 휠 = ±10.

### 33.3 PC 마우스 (X86MSX `mouse_frame`·`ptr_*`를 옮김)
- 플랫폼 `mouse_read`(UEFI USB HID + PS/2, 레거시 PS/2 — 0.x부터 있던 `hidmouse.c`·`ps2aux.inc`)를 프레임마다 한 번 읽음. 이동 × `S`.
- 포인터: `Icons\POINTER.png` 또는 본체 그림, 22×S(최대 3배). 그리기 전 아래 화소 저장, 다음 프레임 처음에 되돌림 (`fe_frame` = `ptr_restore` → 키 → `mouse_frame` → 기계 → 화면 → 막대 → 알림 → `ptr_draw`). 8비트 화면은 흰색/그림자 두 색. 보임: 메뉴가 열렸으면 늘, 아니면 움직인 뒤 3초.
- 메뉴: 가리키면 그 줄을 고름(다른 메뉴 막대 이름을 가리키면 그 메뉴로), 누르면 Enter(하위 메뉴 열기 또는 실행), 메뉴 밖 = 닫기, 오른쪽 단추 = Esc, 휠 = ↑/↓.
- 창: 파일 고르기 줄(고른 줄을 다시 누르면 넣기·열기), 기기 구성 탭·CPU/ROM 판 줄·포트 줄·라이브러리 줄(그릴 때 자리를 남김: `chg_*`, `pcg_*`), 키 안내·정보는 누르면 닫기.
- 기계 화면: 왼쪽 단추 = 기계가 마우스를 잡음(마우스 카드·//c 내장 마우스 `core->mouse_input(0,0,0)`이 1, 또는 조이스틱 "마우스" 모드) → 이동량을 기계로(조이스틱은 `ms_x·ms_y·ms_b`), 포인터·막대 숨김. **Ctrl+Alt** 또는 F11(메뉴가 열리면)로 놓음. 오른쪽 단추 = 메뉴.
- 2.3까지의 `mouse_card_frame`(늘 기계로)과 조이스틱 "마우스"의 직접 읽기는 없앰 → 잡았을 때만.

### 33.4 새 단축키·멈춤
- F2 속도 차례, F5 모니터 차례, F6 스캔라인, F10 조이스틱 차례 (`ov_hotkey`, 메뉴가 닫혀 있을 때), Pause(E1 묶음) = 멈춤/계속. 멈춤 = 기계를 돌리지 않고 소리 무음, 막대·알림·포인터는 그대로.
- 키 안내 창·README에 추가.

### 33.4a 2.4.1 메뉴에서 겹치는 것 빼기
사용자 요청("마우스로 누르는 막대와 F11 메뉴에 이중으로 있음"): 막대에 있는 것은 F11 메뉴에서 뺌.
- 파일: 빠른 저장 · 빠른 불러오기 · 화면 저장 뺌 (남음: 드라이브 1~4 ▶, 하드 디스크 1·2 ▶, 새 디스크, 상태 저장(새 파일), 상태 불러오기, 붙여넣기, PC 다시 시작·끄기). 드라이브 하위 메뉴는 쓰기 금지·다음 디스크가 있어 남김.
- 실행: 리셋 · 전원 다시 켜기 · 속도 ▶ 뺌 (남음: 기종 ▶, 기기 구성, 디스크 동안 최대 속도).
- 옵션: 모니터 ▶ · 스캔라인 · 소리 ▶ · 조이스틱 ▶ 뺌 (남음: 소문자를 대문자로, 다시 켜도 디스크 그대로, 드라이브 1 먼저 부팅).
- 키보드만 쓸 때는 단축키 그대로: F7 F8 PrtScr F12 Ctrl+F12 F2 F5 F6 F9 Ctrl+↑↓ F10 (누르면 막대가 3초 보임). `m_speed`·`m_mon`·`m_snd`·`m_joy` 목록은 코드에 남김(아이콘 표).

### 33.4b 2.4.2 막대는 화면 끝에서, 마우스 두 모드
사용자 요청: 마우스를 움직이기만 해도 막대가 나오던 것을 → 포인터를 화면 위로 옮기면 나오게.
- **PC 마우스 모드**(포인터): 포인터가 화면 위끝(3×S 줄 안) = 도구 막대만, 아래끝 = 드라이브 막대만 (`ov_on` 비트 0 위·비트 1 아래, `ov_show_part`). 가운데서 움직이면 포인터만. 막대 위에 있으면 3초가 계속 늘어남. 켤 때와 단축키는 둘 다(`ov_show`). 단추를 눌러도 보이는 쪽만 유지.
- **Apple 마우스 모드**(기계가 잡음): 화면 누르기 또는 도구 막대의 새 단추 "Apple 마우스"(ICON_POINTER, 마우스가 없는 구성이면 흐리고 누르면 안내). Ctrl+Alt 또는 F11로 PC 마우스로. 이 모드에서는 포인터·막대가 없음.
- 드라이브 막대 오른쪽 글: "PC 마우스 · 위끝 = 도구, 아래끝 = 드라이브 · 화면 누르기 = Apple 마우스" / "Apple 마우스 · Ctrl+Alt로 PC 마우스".

### 33.4c 2.4.3 겹치는 메뉴는 막대의 팝업으로
사용자 요청: F11 메뉴의 드라이브·하드 디스크는 드라이브 막대로 되니 빼고, 이렇게 겹치는 것은 막대를 누르면 팝업으로.
- **팝업 메뉴** (`pop_mode`, `pop_open(menu, x, y, up)`): 메뉴 막대 없이 그 자리에 드롭다운 하나. 같은 메뉴 장치(가리키기·누르기·키보드 ↑↓ Enter →, 하위 메뉴, 단축키 칩)를 씀. 맨 위에서 ← 또는 Esc = 닫기. 팝업 밑에 떠 있는 막대를 그대로 그림. 팝업에서 창(파일 고르기 등)을 열면 보통 메뉴 막대로.
- 드라이브 칩 → 그 드라이브 메뉴(디스크 넣기 · 다음 디스크 F3/F4 · 꺼내기 · 쓰기 금지 · 새 디스크), 칩 바로 위에. 하드 디스크 칩 → 하드 디스크 메뉴. 오른쪽 단추 = 꺼내기 그대로.
- 도구 막대 저장 → [빠른 저장 F8 / 상태 저장(새 파일) Alt+F8], 불러오기 → [빠른 불러오기 F7 / 상태 불러오기 Alt+F7], 단추 바로 아래.
- **F1** = 디스크 팝업(`m_disks`: 드라이브 1~4 ▶ · 하드 디스크 1·2 ▶ · 새 디스크), 드라이브 막대 위 왼쪽 → 키보드만으로도 그대로.
- F11 파일 메뉴에서 드라이브 1~4 · 하드 디스크 1·2 · 새 디스크 · 상태 저장 · 상태 불러오기를 뺌 (남음: 붙여넣기 · 붙여넣기 멈춤 · PC 다시 시작 · PC 끄기).
- 막대의 누를 자리를 막대 위끝·아래끝까지 넓힘 (포인터가 화면 끝에 붙어 있어도 눌림).

### 33.4d 2.4.4 오른쪽 세로 드라이브 판 · 회색 막대 · 0.5초
사용자 요청: 아래 드라이브 막대를 오른쪽 여백에 세로로, 동작하면 아이콘을 노랗게, "비어 있음" 글자를 작게, 위 막대 바탕을 회색 계열로(잘 안 보임), 아이콘·글자색도 대비 좋게, 여백의 크기는 모니터마다 다르니 고려, 사라지는 시간 0.5초.
- **오른쪽 드라이브 판** (`rp_layout`, `RP_CH`): 화면 오른쪽 여백(`D.w - scr_x - scr_w`)이 120×S 이상이면 여백 가운데에 늘 보임(`rp_fixed`, 폭 = 여백 - 16×S, 최대 300×S, 화면을 가리지 않음). 좁으면(4:3 모니터 등) 폭 250×S로 화면 위에 떠서, 포인터가 오른쪽 끝(3×S)으로 가면 나옴. 위끝은 도구 막대 아래(`tb_h() + 10×S`).
- 판 안: "드라이브" + F1 칩, 드라이브·하드 디스크 칩을 세로로(칩 높이 `SLH + LH + 23×S`), 아래 마우스 안내 두 줄 + 지금 속도. 판 폭에 맞춰: 아이콘 = 칩 폭의 1/5까지, 이름 줄이 아주 좁으면 "D1"·"HD 1", "· S6"·"· 금지"는 자리가 있을 때만, 이름은 큰 글씨가 안 들어가면 작은 글씨, 빈 드라이브는 작은 글씨 "비어 있음 · 눌러서 넣기"(좁으면 "비어 있음").
- **동작 중**: 칩 테두리·이름 줄·아이콘을 노랑(C_WARN). Icons 폴더의 색 그림이어도 모양(알파)만 노랗게 그림.
- 칩을 누르면 그 드라이브 팝업이 칩 왼쪽에(`pop_ralign_now`: pop_x = 팝업 오른쪽 끝), F1 팝업은 판 왼쪽.
- **회색 막대**: 쓰지 않던 옛 색 칸을 막대용으로 바꿈 — 바탕 (94,100,108), 가리킴 (122,128,136), 선 (136,142,150), 꺼짐 (168,173,180), 이름 (222,226,231), 키 칩 (38,41,46), 칩 바탕 (70,75,82), 강조 밝은 초록 (156,236,124). 글자는 흰색, 새 키는 노랑. (`T_*` 이름, 8비트 화면도 같은 DAC 칸)
- **시간**: 포인터가 막대·판을 떠나면 0.5초(`OV_MS 500`) 뒤 사라짐. 켤 때·단축키는 1.5초(`OV_KEY_MS`). 포인터 숨김은 3초(`PTR_MS`) 그대로.

### 33.4e 2.4.5 늘 보이는 표시 (F6)
사용자 요청: 막대가 사라져도 남아야 할 것 = 왼쪽 Apple 기종 배지, 오른쪽 드라이브·하드 디스크는 아이콘만 오른쪽 아래 끝에. F6 = 켜기/끄기, 상태는 저장.
- `ov_on` 비트 2(4) = 늘 보이는 표시 (`st_layout`·`st_draw`). F6(`st_on`, X86APPLE.INI `Indicators=`)으로 켜고 끔, 다시 켜도 그대로.
- **기종 배지**: 무지개 띠 + 기종 이름(큰 글씨) + CPU · 메모리, 왼쪽 위. 왼쪽 여백에 들어가면 여백 가운데, 아니면 화면 위에 겹침(`sb_over`). 도구 막대가 보일 때는 그리지 않음(막대에 같은 배지). 누르면 기기 구성.
- **드라이브 아이콘**: 칸 = `LH × 1.5` 아이콘 + 12×S, 오른쪽 여백이 칸보다 넓으면 여백 안에 세로로(아래끝 정렬), 아니면 오른쪽 아래 구석에 가로로(`si_over`). 동작 중 = 노란 테두리·노란 아이콘, 빈 드라이브 = 흐림, 칸 구석에 번호(1·2·H1·H2). 2.4.6부터 누르는 기능 없음(표시만, 사용자 요청 — 누르면 기계 화면을 누른 것과 같음). 드라이브 판이 보일 때는 그리지 않음(나타날 때 `screen_redraw`로 지움).
- 화면 위에 겹친 표시는 그 줄이 다시 그려지면 다시 그림(`draw_row`의 `sb_over`·`si_over` 검사).
- 드라이브 판은 이제 늘 보이지 않고 도구 막대와 같이: 포인터가 위끝 = 도구 막대 + 드라이브 판, 오른쪽 끝 = 드라이브 판, 떠나면 0.5초 뒤 사라짐.
- 스캔라인 키 F6 → **Shift+F5** (F6은 표시).

### 33.4f 2.4.7 파일 고르기의 ".."
- 폴더 안(드라이브 목록이 아닐 때) 목록 맨 위에 `..`(폴더 아이콘, 오른쪽 "위 폴더"). Enter 또는 마우스 한 번 누르기 = 위 폴더 (`ch_up`, Backspace·←와 같음). 처음 고른 줄은 `..` 다음 항목.
- 위 폴더로 가면 나온 폴더를 골라 둠.

### 33.4g 2.4.8 기종 배지가 화면을 가리지 않게
사용자 요청: //e·//c일 때 배지가 커져 Apple 화면을 가림 → 작게 하거나 내려서 가리지 않게.
- `st_layout`이 왼쪽 여백(`scr_x - 12×S`)에 맞는 모양을 차례로 고름 (`sb_mode`): 0 큰 이름 + CPU·메모리, 1 작은 이름, 2 이름을 마지막 빈칸에서 두 줄로("Apple //e" / "Enhanced") + CPU·메모리, 3 무지개 띠만.
- 여백이 아예 없으면(4:3·5:4 모니터) 화면 위쪽 대신 **왼쪽 아래 구석**에 띠만 작게.
- 1366×768·1920×1080에서 "Apple //e Enhanced"는 두 줄 모양으로 여백 안.

### 33.4h 2.4.9 팝업에서 연 창의 Esc · 포인터 · 오른쪽 아래 아이콘
사용자 요청(영상): 드라이브 칩을 눌러 나온 팝업 → 디스크 넣기 창 → Esc를 누르면 F11 메뉴 막대가 나옴. Esc면 그냥 없어져야 함.
- 전에는 팝업에서 창을 열면 `pop_mode = 0`으로 바꿔 보통 F11 메뉴처럼 그렸음 (위에 F11 막대, 닫으면 F11 메뉴로).
- 이제 `pop_dlg`: 팝업(`pop_mode`)에서 창을 열면 1. 그동안 위는 **회색 도구 막대 그대로**이고 `bar_h()`가 도구 막대 높이(`ovt_h`)를 돌려줘 창이 그 밑에 그려짐. 창이 닫히면(Esc·오른쪽 단추·고르기 끝) `menu_draw_if_needed`가 `menu_close()` — 팝업까지 모두 닫고 기계 화면으로.
- 포인터: 도구 막대·드라이브 판·배지 위(`ov_contains`)에 있으면 3초가 지나도 숨기지 않음 (`ptr_wanted`). 기계 화면 위에서만 3초 뒤 숨김.
- 늘 보이는 드라이브·하드 아이콘(`st_layout`): 넷을 한 줄로 늘어놓지 않고 **디스크는 디스크끼리, 하드는 하드끼리 한 줄씩** (위 줄 드라이브 1·2, 아래 줄 하드 1·2). 줄마다 오른쪽 끝에 맞추고, 묶음은 **오른쪽 화면 끝·아래**에 붙임 (끝에서 6×S). 여백이 좁아도 같은 모양 (`si_over`면 화면 위에 겹쳐 그림).
- 위 막대 모양은 지금 회색 그대로 (디자인 시안의 밀대 모양으로 되돌리지 않음, 사용자 확인).

### 33.4i 2.5.0 포인터 0.8초
사용자 요청: 마우스 포인터도 0.8초면 사라지게. `PTR_MS` 3000 → 800. 기계 화면 위에서 0.8초 움직이지 않으면 숨김. 메뉴가 열려 있거나 막대·드라이브 판·배지 위면 그대로 보임 (2.4.9).

### 33.4j 2.5.1 마우스로 하위 메뉴 고르기
사용자 요청: F11 메뉴에서 마우스로 실행 → 기종을 누르면 하위 메뉴가 사라져 기종을 고를 수 없음.
- 원인 1 (`menu_hover`): 하위 메뉴가 열린 상태에서 포인터가 부모 항목(기종) 위를 지나가기만 해도 `depth = a + 1`로 하위 메뉴를 닫았음 → 하위 메뉴로 가는 길에 닫힘. 이제 하위 메뉴가 열린 그 항목 위에서는 그대로 둠.
- ▶ 항목은 가리키기만 해도 하위 메뉴가 열림 (보통 PC 메뉴처럼). 팝업 메뉴도 같음.
- 원인 2 (`menu_click`): 가리키기로 이미 열린 막대 메뉴(실행)를 누르면 닫혔음(토글). 이제 누르면 열린 채 그대로 (닫기는 Esc·바깥 누르기·F11).
- 시험(fehost 1366×768): F11 → 실행 누르기 → 기종 → 오른쪽으로 → Apple ][+ 누르기 → 기종이 ][+로 바뀜.

### 33.4k 2.6.0 단축키 바꾸기 (X86MSX 2.9 단축키 편집기를 옮김)
사용자 요청: 단축키를 바꿀 수 있는 화면 (X86MSX 참조).
- `kernel/fe_keys.inc`: 단축키 표 `hk_def[]` (23줄: 메뉴, 디스크 팝업, 속도, 드라이브 1·2 다음/꺼내기, 모니터, 스캔라인, 표시, 빠른·목록 불러오기, 빠른·새 파일 저장, 무음, 조이스틱, 리셋, 전원, 멈춤, 화면 저장, 음량 크게·작게, 리셋 두 번째 키(Ctrl+Break)). 키 = 스캔 코드 세트 1 (`k | E0이면 0x80`, Pause = 0xC5), 수식 = 1 Shift · 2 Ctrl · 4 Alt (왼쪽·오른쪽 구분 없음). 수식이 꼭 같아야 맞음 (`hk_find`).
- 설정 `X86APPLE.INI`의 `Hotkeys=`: 표 순서대로 키·수식을 16진 4글자씩, 키 00 = 지움. 표 끝에 새 줄이 붙어도 앞부분만 읽음 (X86MSX `Shortcuts=`와 같은 방식).
- `key_byte`(fe.c): 수식 키 → 키패드 조이스틱 → (단축키 바꾸기 창이면 모든 키를 창으로) → Ctrl+Alt+Del(고정) → 표에서 찾기: 메뉴 키면 `menu_key(MK_TOGGLE)`, 메뉴가 열렸으면 메뉴로, 아니면 `hk_do(동작)` → Caps Lock(고정) → Apple 키. 전에 `ov_hotkey`와 if 줄로 박혀 있던 키는 모두 표로 옮김. 마우스 메뉴 단추·오른쪽 단추도 `MK_TOGGLE`.
- `kernel/fe_keyed.inc`: 창 7 "단축키 바꾸기" (옵션 → 단축키 바꾸기). 동작 · 키(칩) 두 줄, 바꾼 줄은 "* 바꿈". ↑↓ PgUp/PgDn Home/End 고르기, Enter(또는 고른 줄을 한 번 더 누르기) = 새 키 잡기 → 수식과 함께 다음 키, Esc 취소. Del/Backspace 지우기, F5 처음대로, Esc 돌아가기. 같은 조합을 쓰던 다른 동작은 지우고 알림.
- 막는 키: Ctrl+Alt+Del, Caps Lock, 수식 없는 글자·방향·Enter 등 (Apple 키보드로 가야 함). 혼자 되는 키 = F1~F12, Pause, PrtScr, Scroll Lock, Break, Ins/Home/End/PgUp/PgDn, Menu.
- 막대 단추 칩·드라이브 판(F1·F3·F4)·속도 F2·음량 F9·메뉴 오른쪽 글(`item_keys`)·키 안내 창이 모두 지금 표에서 (`hk_label`). 지운 키는 칩을 그리지 않음.
- 시험: fehost 1366×768 — 모니터를 Ctrl+F5로 바꾸면 F5는 아무것도 안 하고 Ctrl+F5가 모니터를 바꿈, 다시 켜도 설정에서 읽음. QEMU UEFI: 창 열기, Enter → Ctrl+F6로 메뉴 키 바꿈.

### 33.4l 2.7.0 USB 전체 용량 사용 (X86MSX 도움말 → 시스템 → USB 전체 용량 사용을 옮김)
사용자 요청: X86MSX처럼 도움말에 "USB 전체 용량 사용".
- 64 MB 이미지를 큰 USB에 쓰면 FAT32 파티션이 63 MB로 남음. `kernel/usbgrow.c`(X86MSX에서 옮겨 와 있던 것)가 첫 파티션의 파일을 모두 메모리(80 MB)로 읽고, USB 전체 크기의 FAT32를 새로 만든 뒤 파일을 다시 쓰고 MBR 파티션 표를 고침. LBA 1~2047의 레거시 로더는 그대로.
- 플랫폼: 레거시 `kmain.c` plat_grow_query/run (BIOS INT 13h, 메모리 MEM_GROW 0x03400000 + 80 MB → 132 MB 이상 필요), UEFI `uefi/main.c` (부팅 파티션의 부모 Block I/O, AllocatePages 80 MB). 이미 연결돼 있었고 메뉴만 없었음.
- `kernel/fe_grow.inc`: 창 8 (도움말 → USB 전체 용량 사용). 지금 파티션 · USB 전체 크기 · 쓰는 부분 막대, 설명·경고(전원을 끄거나 USB를 뽑지 말 것). Enter 진행 → 바뀐 디스크 저장·하드 디스크 파일 닫기·설정 저장 → 진행 막대(%) → 완료하면 2.5초 뒤 다시 시작. 이미 전체 크기면 알림, 실패하면 오류와 "다시 시작하세요". 못 쓰는 경우(메모리 부족·USB를 못 찾음) 안내만.
- 시험: `tests/growtest.c`(make의 build/growtest) — 개인용 이미지를 512 MB로 늘린 파일에서 63 → 511 MB, 파일 목록·ROM·PRODOS20.HDV 내용 같음, LBA 1~2047 같음. QEMU 레거시 BIOS · UEFI(USB 저장 장치) 모두 메뉴로 실행 → 다시 시작 → 511 MB, 파일 그대로, ProDOS 하드 디스크로 부팅.

### 33.4m 2.7.1 큰 게임 모음 폴더에서 파일 고르기가 깨지던 문제
사용자 보고: DISKS\GAME(게임마다 폴더, 581개)에 들어가면 .DSK가 안 보이고 Backspace·..이 드라이브 목록으로 감 (UEFI).
- 원인 (`uefi/main.c` plat_list): 항목 수가 max(256)에 닿았는지 보기 전에 `out[n]`에 이름을 써서, 257번째 항목이 `ch_list[256]` 바로 뒤의 변수 = 지금 폴더 경로 `ch_path`를 덮었음 (예: "Octopede v2.0 (2020-07-19)(Mangin, Charles)(US)"). 그 뒤의 모든 경로가 틀려 목록이 비고 위로 가면 드라이브 목록.
- 고침: max를 먼저 확인. 파일 고르기 목록 256 → 2048 (`CH_MAX`), 레거시 `fat_tmp` 1024 → 4096.
- 긴 이름 (TOSEC 이름은 147바이트까지): 이름 key 128 → 256 (`FatEntry`, `FeDirEntry`, `usbgrow` Node), 경로 dpath·hpath·ini_disk·ini_hdd·ch_path 256 → 512, 설정 쓰기 버퍼 1024 → 8192·읽기 2048 → 8192. 상태 파일 머리의 경로(256)는 호환 때문에 그대로 (아주 긴 경로는 상태에서만 잘림).
- 파일 고르기: 폴더를 못 읽으면 `ch_fail` — "이 폴더를 읽을 수 없어요" 안내, 위로 갈 때 못 읽는 위 폴더는 건너뜀, 기억한 폴더를 못 읽으면 DISKS → USB 맨 위 → 드라이브 목록 (2.4.7의 ".." 줄 때문에 이 되돌림이 안 되던 것도 고침).
- 시험: 사용자의 F:\DISKS\GAME 이름 581개로 같은 트리를 만든 이미지 — 2.7.0은 같은 증상 재현, 2.7.1은 QEMU UEFI·레거시 모두 폴더 안 .dsk 보임, Backspace = GAME으로, End → 마지막 폴더 디스크 넣기 됨. 128바이트 넘는 이름 폴더도 열림.
- 참고: USB 전체 용량 사용은 파일 전체를 80 MB 메모리에 올리므로, 게임을 많이 복사하기 전에 먼저 해야 함 (넘으면 "not enough memory for files"로 아무것도 바꾸지 않고 멈춤).

### 33.4n 2.7.2 메뉴 "실행" → "구성", Apple 마우스 단추를 메뉴로
사용자 요청: 도구 막대의 "Apple 마우스 (Ctrl+Alt)" 단추를 실행 → 기기 구성 쪽 메뉴로, "실행"은 "구성"으로.
- 그 단추의 기능: PC 마우스를 에뮬 안의 Apple 마우스(마우스 카드 · //c 마우스 포트 · 조이스틱 = 마우스)로 넘김 (`capture_set(1)`). 넘기면 포인터가 사라지고 마우스 움직임이 Apple로 감. Ctrl+Alt(또는 F11)로 PC 마우스로 되돌림. 화면을 눌러도 넘어감(마우스가 있는 구성일 때).
- 도구 막대에서 `OB_MOUSE` 단추를 뺌. 메뉴 막대 이름 `bar_label` "실행" → "구성". 구성 메뉴: 기종 ▶ · 기기 구성 · **PC 마우스를 Apple 마우스로 쓰기** (`A_AMOUSE`, 오른쪽 글 "놓기 Ctrl+Alt", 아이콘 포인터) · 디스크 최대 속도. Apple 마우스가 없는 구성이면 누를 때 "이 구성에는 Apple 마우스가 없음 · 구성 → 기기 구성 → 슬롯카드변경에서 마우스 카드, 또는 조이스틱 = 마우스 (F10)".
- 안내 글·README·machine.ini 주석의 "실행 →"을 "구성 →"으로.

### 33.4o 2.7.3 파일 고르기를 다시 열면 넣은 게임 자리로
사용자 요청: 폴더에서 디스크를 넣고 다시 열면 고른 게임에 있어야 하는데 맨 위로 감.
- `ch_start`: 지금 디스크가 있는 폴더를 연 뒤 그 파일을 골라 둠 (이름 비교, 대소문자 무시). 전에는 늘 첫 줄.
- 게임마다 폴더가 하나씩인 모음(TOSEC 등)이면 — 그 폴더에 이 디스크 하나뿐이면 — 위 목록(예: DISKS\GAME)을 열고 그 게임 폴더를 골라 둠 (`ch_up`이 나온 폴더를 고름). Enter 두 번이면 같은 디스크, ↑↓로 옆 게임.
- 2.7.1 전에는 긴 경로(256바이트 넘음)가 잘려 다시 열 때 폴더를 못 읽었음 (지금은 512).
- 시험: QEMU UEFI, 581개 GAME 트리 — Black Cauldron (Disk 1 of 3) 넣고 F1 → 드라이브 1 → 디스크 넣기 → GAME 목록에 그 폴더가 골라져 있음, Enter·Enter로 다시 넣기.

### 33.4p 2.7.4 파일 고르기: 고른 자리 기억 · 첫 글자로 가기 · ←→ 한 페이지
사용자 요청: 폴더에서 게임(예: "2400 a.d. - player disk.woz")을 골라 넣고 다시 그 폴더에 오면 그 파일 자리에 있어야 함 (2.7.3의 "게임 폴더면 위 목록으로"는 잘못 알아들은 것이라 뺌). 첫 글자를 치면 그 글자로, ← → 는 한 페이지씩.
- `ch_mem[32]`: 폴더마다 마지막으로 고른 항목 (폴더 경로 · 이름 · 나이, 꽉 차면 오래된 것부터). `ch_remember`는 Enter(넣기·폴더 열기) · Backspace(위로) · Esc 때, `ch_recall`은 `ch_load` 끝에서. 파일 고르기를 열 때는 지금 넣은 디스크가 기억보다 먼저.
- 키: ← = PgUp, → = PgDn (보이는 줄 수 - 1), 위 폴더는 Backspace만 (전에는 ←도 위 폴더). 글자·숫자 키 = 지금 줄 다음부터 그 글자로 시작하는 항목 (대소문자 무시, 끝에서 처음으로 돌아감, ".." 건너뜀). 아래 안내 줄에 "←→ 한 페이지 · A~Z·0~9 첫 글자로".
- 시험: QEMU UEFI — woz 폴더에서 2400 a.d. - player disk.woz 넣기 → 다시 열면 그 줄; 커서를 옮기고 Esc 해도 다시 열면 넣은 디스크 줄; 아래 폴더에 들어갔다 Backspace면 그 폴더 줄; GAME(581개)에서 S → 첫 S 게임, → 한 페이지.

### 33.4q 2.7.5 녹색 줄(고른 줄)을 폴더마다 늘 기억
사용자 요청: 디스크 폴더에서 녹색으로 고른 게임을, 폴더를 나갔다 와도 기억.
- `ch_remember`를 녹색 줄이 움직일 때마다 (↑↓ · ←→ · 글자 · 마우스로 한 번 누름 · 휠) 부름. 전에는 Enter·Backspace·Esc 때만이라 마우스로 ..을 누르면 자리를 잃었음.
- 파일 고르기를 열 때: 그 폴더에 기억한 줄이 있으면 그것 (`ch_recalled`), 없을 때만 지금 넣은 디스크.
- 시험: QEMU UEFI — woz 폴더에서 2400 a.d. player 넣기 → 다시 열어 Z(zork.dsk) → Backspace → DISKS에서 woz 줄 → Enter → zork.dsk가 녹색 → Esc → 다시 열어도 zork.dsk.

### 33.4r 2.7.6 마우스가 잠깐씩 멈춤 (USB 무선 마우스) — 진단과 한 가지 고침
사용자 보고: USB 무선 마우스 포인터가 잠깐 멈췄다 다시 움직임 (UEFI, Lenovo 노트북).
- 고침: `uefi/main.c` `tsc_rtc_tick` — 켠 뒤 5분 동안 프레임마다 펌웨어 GetTime을 부르는데, RTC 갱신을 기다리는 펌웨어는 한 번에 몇 ms~수십 ms 걸려 프레임이 멈칫할 수 있음. 한 번에 2 ms 넘게 걸린 것이 3번이면 그만 부름 (TSC 보정은 켤 때 잰 값을 씀).
- 진단 (구성 → … 도움말 → X86APPLEII 정보): "마우스" = 장치 이름 · 움직임 수 · 끊김 수(움직이던 중 0.1~2초 동안 자료가 없던 횟수, 가장 긴 ms), "프레임" = 가장 긴 프레임 사이(ms, 보통 17). 끊김이 많은데 프레임이 17 근처면 마우스 쪽(무선 수신기·전파), 프레임도 길면 에뮬 쪽.
- 참고: USB 3.0 포트에 꽂은 USB 메모리 옆의 2.4 GHz 무선 수신기는 전파 간섭으로 끊기는 일이 많음 → 수신기를 다른 쪽 포트나 USB 2.0 포트로.

### 33.4s 2.7.7 "디스크를 바꾸세요" 팝업 · 큰 폴더 8192개
사용자 보고: 켜면 "PLEASE BOOT OTHER SIDE. FLIP DISK AND PRESS RETURN."만 나옴 (USB I:). 원인: I:\INI\APPLE2P·APPLE2EE\settings.ini의 Disk1=…\conan side b.woz — 게임 중 B면으로 바꾼 채 꺼서 다시 켤 때마다 B면으로 부팅 ("다시 켜도 디스크 그대로"). 그 줄을 side a로 고쳐 줌. side a는 a2run으로 타이틀(Datasoft 1984)까지 나오는 것 확인.
- 사용자 요청: 저 메시지는 팝업으로. `kernel/fe_swap.inc` (창 9): 30프레임마다 텍스트 화면 24줄에서 "OTHER SIDE · FLIP DISK · FLIP THE DISK · FLIP OVER · TURN (THE) DISK OVER · TURN OVER THE DISK · INSERT SIDE · INSERT DISK · PUT SIDE · REVERSE SIDE · BOOT SIDE"를 찾으면 (`a2_text_char`) 기계를 멈추고 한글 팝업 — 게임이 쓴 글 두 줄, 뜻, 지금 디스크, 할 일. 같은 폴더에서 짝 디스크 (side a↔b, side 1↔2, disk 1↔2, disk a↔b, side one↔two, 글자 크기 유지)를 찾아 Enter = 그것을 드라이브 1에 넣고 RETURN, F1 = 파일 고르기 (그 줄에), Esc = 닫기. 글이 화면에서 사라져야 다시 띄움.
- 한 폴더에 파일 2000개 넘게 (I:\DISKS\GAME): 파일 고르기 목록 2048 → 8192 (`CH_MAX`), 레거시 `fat_tmp` 8192, 정렬을 셸 정렬로 (삽입 정렬은 수천 개에서 느림). 시험: 3001개 폴더 QEMU UEFI, 이름순, End = 마지막.
- 시험: fehost — Disk1 = conan side b로 켜면 팝업, Enter → side a 넣고 RETURN → 타이틀 화면.

### 33.4t 2.7.8 "다음 디스크" = 같은 게임의 다음 면·장
사용자 질문: 디스크 넣기 밑의 "다음 디스크"는 무슨 뜻? 같은 이름의 끝이 A·B나 1·2·3·4면 다음 디스크로 생각해야 하지 않나.
- 전에는 \DISKS 맨 위 폴더의 이름순 다음 파일 (F3 / F4).
- 이제 (`disk_next_set`, fe_swap.inc): 지금 디스크 이름에서 "side a…h", "side 1…", "disk 1…", "disk a…" (앞뒤가 단어 경계) 를 찾아 뒤쪽 것부터 하나 올림 — "Disk 1 of 3 Side A" → Side B → Disk 2 Side A → … 끝이면 처음(Disk 1 Side A). 같은 폴더에서 찾고 (확장자가 달라도 됨), 게임마다 폴더(TOSEC)면 위 폴더에서 같은 규칙의 폴더 안 디스크. 짝 규칙이 없는 이름은 같은 폴더의 이름순 다음 파일 (끝이면 처음). 지금 디스크가 없으면 전처럼 \DISKS 첫 디스크.
- 메뉴 글 "다음 디스크 (같은 게임의 다음 면·장)", 키 안내·단축키 이름도.
- 시험(fehost, F3 네 번): Game (Disk 1 of 2 Side A) → Side B → Disk 2 Side A → Disk 1 Side A; conan side a ↔ b; abm.dsk → conan side a; TOSEC 폴더 BC (Disk 1 of 3 Side A) → Side B → Disk 2 Side A → 처음.

### 33.4u 2.7.9 디스크 바꾸라는 글 → 파일 고르기를 바로 엶 (2.7.7 팝업은 뺌)
사용자 요청: 2.7.7에 넣은 안내 팝업 코드는 지우고, 그 글이 나오면 다음 디스크를 넣게 디스크 폴더를 열어 줄 것.
- `fe_swap.inc`: 팝업(창 9, draw_swap·swap_key·짝 찾기) 지움. `swap_watch`가 글을 찾으면 드라이브 1의 파일 고르기(`ch_start(0)`)를 열고, `disk_next_name`(2.7.8 다음 디스크 규칙: 다음 면·장 → 같은 폴더 다음 파일, 게임마다 폴더면 위 폴더의 다음 폴더)으로 찾은 줄을 그 폴더의 기억(`ch_mem_set`)에 넣어 그 줄에 놓아 둠. 알림 "게임이 디스크를 바꾸라고 해요 · 넣을 디스크를 고르고 Enter → 게임에서 RETURN". 글이 화면에서 사라져야 다시 엶.
- `disk_next_set`(F3·F4)은 `disk_next_name`을 함께 씀.
- 시험: fehost — conan side b로 켜면 GAME 폴더가 열리고 conan side a.woz 줄이 골라져 있음 → Enter → RETURN → 타이틀.

### 33.4v 2.7.10 디스크를 바꿔도 RETURN·F3이 안 먹던 문제
사용자 보고: 그 글이 나와서 F3을 누르거나 폴더에서 바꾸고 RETURN을 쳐도 반응이 없음.
- 원인 (QEMU UEFI에서 똑같이 재현): 2.7.7·2.7.9가 파일 고르기를 열 때 `pop_mode = 0` — 그래서 Esc로 닫으면 F11 메뉴 막대가 열린 채 남고 기계는 멈춰 있음. 그 상태에서 F3은 메뉴가 먹고, RETURN은 "파일" 메뉴를 엶 → 게임에는 아무것도 안 감.
- 고침: `pop_mode = 1`로 엶 → 팝업에서 연 창(2.4.9 `pop_dlg`)처럼 Esc·넣기 모두 메뉴까지 닫고 기계가 바로 돌아감.
- 시험 (QEMU UEFI, 사용자 machine.ini·settings.ini, Apple //e Enhanced): conan side b로 켬 → 파일 고르기 열림 → ① Esc → F3(side a) → RETURN → 타이틀, ② Enter(side a 넣기) → RETURN → 타이틀.

### 33.4w 2.7.11 디스크 바꾸라는 글 → 파일 고르기 자동으로 열기를 뺌
사용자 요청: "이 메시지가 나오면 디스크 폴더 창을 띄워 달라"는 것을 취소.
- `fe_swap.inc`의 `swap_watch`(텍스트 화면 글 찾기)와 그 호출을 지움. 이제 게임 글이 나와도 에뮬은 아무것도 하지 않음 — 사용자가 F3(다음 디스크 = 다음 면·장)이나 F1 → 디스크 넣기로 바꾸고 RETURN.
- 남긴 것: 2.7.8 다음 디스크 규칙(`disk_next_name`·`disk_next_set`).
- 시험: fehost Apple //e Enhanced, conan side b로 켬 → 글만 나옴 → F3(side a) → RETURN → 타이틀.

### 33.4x 2.8.0 F11 메뉴에 마우스 막대 기능을 모두 (막대 5개)
사용자 요청: 마우스가 없어도 F11만으로 다 할 수 있게. 마우스 막대(위 도구 막대 · 오른쪽 드라이브 판 · 팝업)는 그대로 두고, 막대는 5개 이하.
- 메뉴 막대 `BAR_N 5`: 파일 · 기계 · 화면·소리 · 구성 · 도움말 (`m_file`, `m_ctl`, `m_av`, `m_cfg`, `m_help`). 옛 `m_run`, `m_opt`, `m_snd`는 지움 (옵션 항목은 구성 아래로).
- 파일: 드라이브 1~4 ▶ · 하드 디스크 1·2 ▶ (`m_drive*`·`m_hdd*` 다시 씀, 없는 장치는 예전처럼 숨김) · 새 디스크 · 빠른 저장 · 상태를 새 파일로 저장 · 빠른 불러오기 · 상태 목록에서 불러오기 · 화면 저장 · 붙여넣기 · 붙여넣기 멈춤 · PC 다시 시작 · PC 끄기.
- 기계: 멈춤/계속(새 `A_PAUSE` → `act_pause`) · 리셋 · 전원 다시 켜기 · 속도 ▶ · 디스크 읽고 쓰는 동안 최대 속도(구성에서 옮김).
- 화면·소리: 모니터 ▶ · 스캔라인 · 늘 보이는 표시(새 `A_INDIC` = `st_on`) · 음량 ▶(`m_vol`: 지금 음량 · 크게 · 작게) · 무음.
- 구성: 기종 ▶ · 기기 구성 · 조이스틱 ▶ · PC 마우스를 Apple 마우스로 쓰기 · Caps Lock(새 `A_CAPS` = `caps`) · 소문자를 대문자로 · 다시 켜도 디스크 그대로 · 드라이브 1 먼저 부팅 · 단축키 바꾸기.
- 오른쪽 키 글은 `hk_label`(멈춤 · 스캔라인 · 표시 추가). `paused` 선언을 `fe_menu.inc` 앞으로 옮김, `act_pause` 앞 선언.
- 시험: fehost 1280×800 — 막대 5개, 메뉴마다 그림 확인, 기계 → 멈춤 Enter → 도구 막대 "계속"·드라이브 판 "멈춤 · Pause로 계속". `make test` 25600 통과.

### 33.4y 2.8.1 노트북에서 단축키가 하나도 안 먹던 문제 (수식 키 남음 대비 · 키 진단)
사용자 보고: Lenovo IdeaPad 310-15IKB(회사 노트북)에서 F11을 비롯한 단축키가 모두 안 먹음. BIOS Hotkey Mode를 바꿔도 같음. QEMU UEFI·레거시에서는 됨.
- 의심: 단축키는 수식(Ctrl·Alt·Shift)이 꼭 같아야 맞는데, 노트북에서 수식 키가 "눌린 채"로 남으면(터치패드 바이트가 키보드 쪽으로 오거나 Fn 키 순서) 모든 단축키가 빗나감.
- `key_byte`: 정확히 맞는 단축키가 없고 수식이 눌려 있고 키가 F 키 · Pause · PrtScr처럼 혼자 쓰는 키(`ke_alone_ok`)면, 수식 없이 한 번 더 찾음. 맞으면 수식 상태를 모두 지움.
- 진단: 정보 창 "키 (최근)" 줄 = 마지막 스캔 코드 12개(16진) + 지금 눌린 것으로 보는 수식 키. (`kdiag`)
- 시험: fehost에서 Ctrl 누름만 보내고 F11 → 메뉴가 열림. 정보 창 줄 확인. `make test` 25600 통과.

### 33.4z 2.8.2 노트북 키보드 다시 켜기 · 진단 파일 (USB 맨 위 X86DIAG.TXT)
사용자 보고 (2.8.1 정보 창 사진): Lenovo IdeaPad 310-15IKB, UEFI 부팅. "키 (최근)" = (아직 없음) → 노트북 키보드에서 스캔 코드가 하나도 안 들어옴. 터치패드(PS/2)·USB 마우스는 됨.
- 원인 추정: `detach_ps2_driver`로 펌웨어 PS/2 키보드 드라이버를 떼면 8042 키보드 인터페이스(명령 바이트 비트 4)나 키보드 스캔이 꺼진 채로 남음. `ps2_mouse_init`은 비트 4를 건드리지 않았음.
- `uefi/main.c kbd_enable()` (`kbc_init` 끝): 0xAE(키보드 인터페이스 켜기) → 명령 바이트 읽어 비트 4 지우고 비트 6(세트 1 변환) 켬 → 키보드에 0xF4(스캔 켜기), 응답(FA) 기록. 플랫폼 정보 줄 "8042 cmd xx -> xx, kbd F4 ack xx, status xx".
- 진단 파일 `kernel/fe_diag.inc`: `\X86DIAG.TXT`에 버전·시각·기종, 최근 스캔 코드 64개(`KDIAG_N`), 수식 키 상태, 메뉴·멈춤·잡기 상태, 단축키 표, 마우스·프레임·속도, 플랫폼 정보(부팅 방식 · 8042 · USB · PS/2 마우스 · 소리). 저장 때: 도움말 → 진단 파일 저장, 정보 창 열 때, 에뮬 시작 30초 · 2분 뒤 자동, PC 다시 시작·끄기·Ctrl+Alt+Del 직전. (사용자 요청: 사진 대신 파일로)
- 시간은 에뮬 시작 기준 (`diag_secs`, UEFI P.ms는 PC 전원부터).
- 시험: fehost (정보 창·메뉴 저장, 스캔 코드 기록), QEMU UEFI (키 입력 그대로, 30초 자동 저장, 8042 cmd 45->45 ack FA). `make test` 25600 통과.

### 33.4z2 2.8.3 진단 파일을 USB \LOG 폴더로
사용자 요청: X86DIAG.TXT를 USB 맨 위 LOG 폴더에. `DIAG_PATH` = `0:\LOG\X86DIAG.TXT`, 저장 전에 `P.create("0:\LOG", 1)`(없으면 만듦). 메뉴 글·알림도 바꿈.
- 사용자 확인: USB 키보드는 되고 노트북 내장 키보드만 안 됨 (USB에 들어 있던 것은 2.8.1 — 2.8.2의 키보드 다시 켜기는 아직 시험 전).
- 시험: fehost·QEMU UEFI에서 LOG 폴더가 생기고 30초 자동 저장. `make test` 25600 통과.

### 33.4z3 2.8.4 상태 아이콘은 사용 중일 때만
사용자 요청: 오른쪽 아래 드라이브·하드 디스크 아이콘은 사용 중일 때만, 메뉴를 띄우면 모두.
- `st_draw`: 위 도구 막대가 보이지 않으면(ov_on 비트 0 없음) 불이 켜진(읽고 쓰는 중) 드라이브·하드만 그림. 자리는 그대로(번호 순 고정). 도구 막대가 보이면 모두. 마우스·F1로 드라이브 판이 뜨면 거기에 모두 보임(전과 같음).
- 꺼진 아이콘이 생기면(`st_shown_prev`에 있고 지금 없음) `screen_redraw`로 그 자리를 지움 (불이 바뀔 때만).
- 기종 배지(왼쪽 위)는 그대로 (F6로 끔).
- 요구사항서 원칙 3: "외부 라이브러리는 쓰지 않는다" → "사용할 수 있다" (사용자 요청).
- 시험: fehost 1920×1080 — 드라이브 1이 돌 때 1번만 보임, 드라이브 2는 안 보임, 포인터를 위로 → 막대·드라이브 판에 모두. `make test` 25600 통과.

### 33.4z4 2.8.5 메뉴가 보이면 넣은 디스크·하드 아이콘 모두
사용자 요청: F11 메뉴나 마우스 메뉴가 나오면 오른쪽 아래 상태 아이콘에 디스크·하드가 들어 있는 것은 모두 보여야 함.
- `st_draw`를 기종 배지와 `st_icons(menu_mode)`로 나눔. 보일 아이콘 = 읽고 쓰는 중이거나, `menu_mode`이고 디스크·하드가 들어 있음.
- 마우스 메뉴(도구 막대·드라이브 판, ov_on 비트 0·1)가 보이면 `menu_mode` = 1. 드라이브 판과 겹치는 작은 화면에서는 판에만.
- F11 메뉴: `menu_draw_if_needed`가 드롭다운을 그린 뒤 `st_icons(1)` (창이 열려 있을 때는 안 그림). 메뉴 중에는 지우기용 `screen_redraw`를 하지 않음(닫을 때 전체를 다시 그림).
- 시험: fehost 1920×1080 하드 1 = PRODOS20.HDV — 평소 아이콘 없음, F11 메뉴·마우스 메뉴에서 하드 1 아이콘. `make test` 25600 통과.

### 33.4z5 2.8.6 F3·F4 = 넣을 디스크 창, Ctrl+F3·Ctrl+F4 = 하드 디스크 창
사용자 요청: F3 = 드라이브 1에 넣을 디스크 팝업 창, F4 = 드라이브 2, LCtrl+F3 = 하드 디스크 1에 넣을 이미지, LCtrl+F4 = 하드 디스크 2.
- 단축키 표 끝에 네 줄: `HK_D1INS`(F3) · `HK_D2INS`(F4) · `HK_H1INS`(Ctrl+F3) · `HK_H2INS`(Ctrl+F4). 수식은 왼쪽·오른쪽 Ctrl을 가리지 않음(표 규칙).
- 다음 디스크(`HK_D1NEXT`·`HK_D2NEXT`)는 처음 키 없음 — 메뉴(드라이브 ▶ 다음 디스크)로, 단축키 바꾸기에서 키를 줄 수 있음.
- `hk_do`: `menu_open = 1; pop_mode = 1;` 후 `ch_start(드라이브 / CH_HDD0 + n)` → 고르기 창. Esc = 모두 닫힘(2.4.9 팝업 규칙). 드라이브·하드 카드가 없으면 알림.
- 예전 설정(Hotkeys= 23줄): F3·F4가 다음 디스크로 그대로면 비움. 새 줄의 처음 키를 다른 동작이 이미 쓰면 새 줄은 비움.
- 메뉴 오른쪽 키 글·드라이브 판 칩·키 안내도 새 키로.
- 시험: fehost (예전 설정이 든 USB) F3 → 드라이브 1 창, Esc → 모두 닫힘, Ctrl+F3 → 하드 1 창, F4 → 드라이브 2 창. `make test` 25600 통과.

### 33.4z6 2.8.7 라이선스 파일
사용자 요청: 쓰는 라이선스마다 X86APPLEII 라이선스를 만들 것.
- 소스 맨 위 `LICENSE.TXT` = X86APPLEII 고지(한글·영어, Copyright (C) 2026 Kimtaewoo) + GPL v3 원문.
- `LICENSES/`: GPL-3.0.txt, GPL-2.0.txt(AppleWin·Fuse, v2 이상 → v3로 함께), Zlib-tinf.txt, OFL-1.1-Galmuri.txt, SingleStepTests-65x02.txt(Tom Harte 시험 자료 — 라이선스 확인 필요, 소스 zip tests/data에만).
- `라이선스.txt`: 부분별 라이선스 표(한글), 들어 있지 않은 것(ROM·디스크), 개인용 이미지는 배포 안 함.
- `tools/mkimage.py`: USB 맨 위에 LICENSE.TXT · 라이선스.txt · LICENSES 폴더 (CRLF). `third_party/NOTICE.txt`에 Tom Harte 줄과 라이선스 파일 안내.
- 확인: 배포 이미지 SystemROMS 0개, 소스 zip ROM·디스크 0개. `make test` 25600 통과.

### 33.4z7 2.8.8 저작권자 이름
사용자 요청: LICENSE.TXT · 라이선스.txt의 저작권 줄 = "Copyright (C) 2026 Kimtaewoo". 코드 동작은 2.8.7과 같음.

### 33.4z8 2.8.9 이름 바꾸기 · 새 디스크/새 하드 · 무음 자리
사용자 요청 세 가지.
1. 이름: 파일 고르기 창 제목·단축키 이름 "드라이브 1에 넣을 디스크" → "드라이브 1 폴더" (2·하드 디스크 1·2도 "… 폴더"). 메뉴 막대 "기계" → "Apple //" (앞에 X86APPLEII 여섯 색 띠, `bar_lw`로 자리 계산 — 막대 그리기·마우스 누르기·자리 모두). Apple 로고 그림은 쓰지 않음.
2. 새 디스크: 드라이브 1~4 하위 "새 디스크 만들기... (.DSK .PO)" (`A_NEWFL0+n`, 형식 DOS 3.3 · ProDOS · 빈 디스크만, 만든 뒤 그 드라이브에 넣기가 처음 값), 하드 디스크 1·2 하위 "새 하드 만들기... (.HDV)" (`A_NEWHD0+n`, .HDV만, 창 제목도 "새 하드 만들기"). 파일 메뉴에서 뺌. `nd_open(mode, after)` (0 모든 형식 = F1 팝업 아래 항목, 1 디스크만, 2 하드만).
3. 화면·소리: 무음을 음량 하위(지금 음량 · 크게 · 작게 · ─ · 무음)로.
- 시험: fehost 1280×800 — 막대 "Apple //", 드라이브 1 ▶ 새 디스크 (.DSK .PO), 하드 1 ▶ 새 하드 → 창 "새 하드 만들기" (.HDV, 하드 디스크 1에 넣기), F3 창 "드라이브 1 폴더", 화면·소리 ▶ 음량 ▶ 무음. `make test` 25600 통과.

### 33.4z9 2.9.0 소리 드라이버를 X86MSX 4.0.34로 · 시험 PC 목록
사용자 보고: 회사 노트북(Lenovo IdeaPad 310-15IKB)에서 소리가 안 남(삐 소리도 없음). X86MSX를 참조해 고칠 것. 사용자 요청: PC마다 사운드카드·메인보드가 달라 따로 관리.
- `kernel/hda.c` · `hda.h`를 X86MSX 4.0.34 것으로 바꿈 (X86MSX 시험 PC 목록에서 이 노트북은 "확인됨"). 2.8.9까지의 hda.c(X86MSX 3.0 무렵)에 없던 것: 응답 없는 코덱 처리(4.0.17·4.0.21), Intel은 직접 명령으로 바꿀 때 CORB/RIRB 끔(4.0.19), 헤드폰 꽂힘 감지 → 스피커 끔/켬(3.7.2, 4.0.34), 스테레오 `hda_write2`(3.3.3), `hda_silence`(3.8.1), 진단 줄 늘림.
- 재부팅 직전 `hda_silence()` (UEFI `plat_reboot`, 레거시 `reboot`).
- 진단 파일 `\LOG\X86DIAG.TXT`에 "[소리 장치 (HD Audio)]": 음량·무음, `hda_sound_diag` 줄(스트림 RUN·LPIB·쓰기 위치·peak·re-init, 코덱 AFG·GPIO, 핀 ctl·eapd·pwr·sense·amp, 경로).
- 새 문서 `docs/X86APPLEII_시험PC목록.md`: PC마다 CPU·사운드·부팅·화면·키보드·마우스·소리·저장장치 판정과 기록, PC마다 다른 점 → 소스 위치, 진행 절차.
- 시험: QEMU UEFI (intel-hda + hda-duplex) 소리 스트림 RUN 1 · peak 16716, 진단 파일 소리 줄 확인. `make test` 25600 통과.

### 33.4z10 2.9.1 이어폰 모드 알림
사용자 확인: 이어폰 모드도 넣었는지. 스피커 끄고 켜기(hp_poll, 이어폰을 꽂으면 스피커·라인 출력 끔, 빼면 다시)는 2.9.0의 hda.c에 들어 있음. 화면 알림을 X86MSX 4.0.34처럼 더함.
- `FePlatform.hp_state` = `hda_headphone` (UEFI·레거시). `fe_frame`에서 바뀌면 알림 "이어폰을 꽂았습니다 / 이어폰을 뺐습니다".
- 진단 파일 [소리 장치]에 "이어폰: 꽂힘 / 빠짐 / 모름".
- 시험: QEMU UEFI 부팅·30초 진단 파일. `make test` 25600 통과.

### 33.4z11 2.9.2 플로피 드라이브 폴더에서 zip 읽기
사용자 요청: 플로피 드라이브 쪽 폴더는 zip도 읽어야 함.
- `kernel/zipx.c` · `zipx.h` (X86MSX 4.0.34, tinf로 deflate 풂)를 가져옴. Makefile 세 곳(fehost · 레거시 · UEFI)에 추가.
- `is_disk_name`에 .zip → 드라이브 폴더(파일 고르기)·DISKS 첫 디스크·다음 디스크 목록에 보임. 형식 글 "ZIP (안의 디스크)".
- `disk_insert_path`: zip이면 파일을 `zbuf`(1 MB)에 읽고 `zip_extract_nth(…, "dsk|do|po|nib|woz", n)`으로 n번째 디스크 이미지(이름순)를 꺼내 넣음. 기계에는 안의 파일 이름을 줌(형식을 확장자로 앎). 알림 "이름 (zip 1/2)".
- 다음 디스크(`disk_next_set`): zip 안에 디스크가 여러 장이면 그 안의 다음 장 (끝이면 처음).
- zip에서 꺼낸 디스크는 바뀐 내용을 저장하지 않음(`disk_save`가 건너뜀, X86MSX와 같음). 설정에는 zip 경로가 남고 다시 켜면 첫 장.
- 하드 디스크 폴더는 그대로(zip 안 됨).
- 시험: fehost — 두 장 든 zip(시험용, 배포 안 함) → "Karateka II Side A.dsk (zip 1/2)", 다음 디스크 → 2/2 → 1/2, settings.ini Disk1 = zip 경로. 레거시 BSS 끝 0x1034780 < 0x2000000. `make test` 25600 통과.

### 33.4z12 2.9.3 마우스 설정 · 진단 키트
사용자 요청: 마우스 설정(마우스를 쓸지, 터치패드를 쓸지, PC 마우스를 Apple 마우스로 쓸지), 소리 · 마우스 · 키보드 등을 진단하는 키트.
- 구성 → 마우스 ▶: USB 마우스 쓰기(`m_usb`), 터치패드 자동/켬/끔(`m_tp` 2/1/0, 자동 = USB 마우스가 없을 때만), Apple 마우스 쓰지 않음/화면을 누르면/켜자마자(`cap_mode` 0/1/2), 지금 Apple 마우스로 쓰기. 설정 MouseUSB= · Touchpad= · MouseCapture=.
- `FePlatform.mouse_use(usb, tp)`를 매 프레임 알림. UEFI `plat_mouse_read`: 둘 다 읽고(쌓이지 않게) 설정대로 버림. 레거시는 USB 마우스도 BIOS가 PS/2로 보여 줘서 구분 못 함 → 둘 다 끄면 끔.
- 켜자마자: 기종마다 한 번(`cap_auto_done`, 기종 바꾸면 다시), 마우스가 있고 기계가 마우스를 받을 때. 쓰지 않음이면 화면을 눌러도 잡지 않음.
- 진단 키트 `kernel/fe_kit.inc` (대화 창 9, 도움말 → 진단 키트, 단축키 Ctrl+F6 `HK_KIT`): 탭 1 키보드(kdiag을 키 단위로 풀어 이름 · 누름/뗌 · 스캔 코드, 수식 키 칩, 8042 · USB 키보드 줄), 2 마우스(장치, 설정, 단추 칩, 마지막 · 누적 움직임, 끊김), 3 소리(음량 · 이어폰, T = 1초 436 Hz 시험음 — 메뉴 중 무음 대신 네모파, 음량 50% 이상, HD Audio 줄 = 탭을 열 때 · R에서만 읽음), 4 장치(P.info 전부). S = 진단 파일 저장. 모든 키(뗌 포함)를 키트가 받음, Esc 닫기, Tab · 1~4 탭, 탭 누르기(마우스).
- 소리 진단을 0.1초마다 읽으면 QEMU에서 코덱 응답이 늦어 "no response"가 되고 hda.c가 이후 명령(이어폰 감지 포함)을 끄므로 캐시함.
- 시험: fehost(키보드 · 마우스 탭, 마우스 메뉴), QEMU UEFI(소리 탭 codec · pin 줄, 시험음 peak 10061, 장치 탭). `make test` 25600 통과.

### 33.4z13 2.9.4 손을 떼도 키가 계속 들어가던 문제
사용자 보고 (#2 회사 노트북): 내장 키보드, 그리고 외장 키보드도 손을 떼도 키가 계속 반복됨.
- 원인: PS/2 경로(노트북 키보드, Legacy support에서는 USB 키보드도 펌웨어가 8042로 보냄)는 누르고 있으면 같은 눌림 코드를 초당 10번 넘게 보냄(자동 반복). `a_key`는 빠르게 친 키를 잃지 않으려고 32개까지 줄에 세우는데, 자동 반복까지 줄에 쌓여 프로그램이 키를 늦게 읽으면 뗀 뒤에도 쌓인 키가 계속 들어감. (X86MSX 4.0.14와 같은 문제)
- `key_byte`: 눌린 키 표 `key_held`(뗌이 오면 지움). 뗌 없이 또 온 눌림 = 자동 반복 → `core->key(a | EMU_KEY_REPEAT)`.
- `a_key`: `EMU_KEY_REPEAT`면 줄에 세우지 않고 래치가 비었을 때만 넣음 (실제 Apple처럼 반복은 래치만 덮음). 다른 키를 빠르게 친 것은 그대로 줄에.
- 시험: fehost 멈춤 중 A 눌림 40번(반복) + 뗌 → 계속 → "A" 하나. A B C D를 빠르게 → "ABCD". `make test` 25600 통과.

### 33.4z14 2.9.5 키를 지우지 않는 프로그램: PC 키를 떼면 읽은 키를 지움
사용자 보고: Karateka (1984)(Brøderbund)[h 2 player Charles Mangin][48K].dsk에서 스페이스를 누르면 계속 반복, 좌우 키는 안 먹음.
- 추적(시험용 빌드): 스페이스 래치 뒤 게임은 $C000만 계속 읽고 $C010(지우기)에 한 번도 접근 안 함. 역어셈블: $6EA9가 NOP NOP NOP (해킹판에서 원래 지우기 명령을 지운 것으로 보임), $76A8 LDY $C010은 $D0≠0 · $36=0 · $C4≠0이면 건너뜀. $C4 = 조작 방식 (J = 0 조이스틱, K = 1 키보드). → 실제 Apple에서도 키가 계속 눌린 것으로 남는 디스크.
- 고침(호환): `kbd_seen` = 래치의 키를 프로그램이 $C000으로 읽었음(II+ · IIe 경로). `a_key_up`(PC 키를 뗌): 읽었는데 안 지운 키면 래치 지움. 아직 안 읽은 키(빨리 친 키)는 그대로. IIe AKD($C010 비트 7)도 누름/뗌에 따라 (전에는 늘 0).
- `kbd_seen`은 Apple2 구조체의 kq[32] 뒤 빈자리 → sizeof(Apple2) 2846016 · kq_n 자리 그대로 (예전 상태 파일 그대로 불러옴).
- 이 디스크의 키: 스페이스 = 자세, C = 뒤로, V = 앞으로, Q · A · Z = 주먹 (좌우 화살표는 게임이 읽지 않음, $C995는 다른 곳). J/K = 조이스틱/키보드.
- 화면 시험기: 64바이트 넘는 긴 이름을 key에도 넣음(실제 USB와 같게). 시험: 스페이스 한 번 → 자세에서 멈춤, 두 번 → 서기에서 멈춤, V를 누른 채 → 앞으로, 떼면 멈춤. `make test` 25600 통과. 시험 디스크는 배포물에 넣지 않음.

### 33.4z15 2.9.6 터치패드 처음 값 (예방) · 버전 글자
사용자 보고 (#2 회사 노트북): 터치패드가 안 된다고 했다가 "잘 됨, 잘못 알았음"으로 정정. 그래도 아래 경우를 막으려고 고침.
- 걱정한 경우: 2.9.3의 터치패드 처음 값 "자동 = USB 마우스가 없을 때만". USB 마우스 개수(`mouse_usb_read`)는 움직임과 상관없이 마우스 기능이 있는 USB 장치를 모두 셈 → 무선 키보드 수신기처럼 마우스 기능만 붙은 장치가 꽂혀 있으면 터치패드를 끔.
- 고침: 처음 값 = 켬(2.9.2까지와 같음). 설정 이름을 TouchpadMode=로 바꿔 2.9.3~2.9.5가 처음 값으로 저장한 Touchpad=2는 읽지 않음. "자동"은 USB 마우스가 10초 안에 실제로 움직였을 때만 터치패드를 쉼(`usb_active_ms`).
- 2.9.5는 화면 버전 글자가 2.9.4로 남아 있었음(VERSION 안 올림) → 2.9.6에서 맞춤.
- 시험: QEMU UEFI PS/2 마우스가 진단 키트 마우스 탭에서 움직임. `make test` 25600 통과.

### 33.4z16 2.9.7 마우스 끊김 진단 (원인 가르기)
사용자 요청: #4 회사 4세대 데스크탑(Logitech 무선 수신기 046D:C534) 진단 파일에 "마우스 끊김 11번, 가장 긴 934 ms" → 원인 찾기.
- 2.7.6 끊김 수의 문제: 화면 쪽(`mouse_frame`)에서 "움직임 자료 사이가 0.1~2초 빈 것"을 모두 셈 → 손을 멈췄다 다시 움직인 것도 끊김으로 셈. 그래서 11번이 진짜 끊김인지 알 수 없음. #4는 가장 긴 프레임 262 ms (켜고 30초 진단 파일 저장 때로 추정).
- 끊김을 셋으로 가름:
  1. **쉼**: 쉬었다 다시 온 첫 자료의 이동량이 평소(이어서 움직일 때의 평균)와 비슷 → 손을 멈춘 것, 정상. 진단 파일 "움직임 사이 쉼".
  2. **튐**: 다시 온 첫 자료가 평균 × 4 + 12보다 큼 → 마우스는 계속 움직였는데 그사이 자료가 안 옴. 화면 쪽 "쉬었다 크게 튐"(`diag_fjump`)과 USB 콜백 쪽 "USB mouse gaps: jump"(`uefi/usbmouse.c`, 펌웨어 타이머에서 잼)을 따로 셈.
  3. **프레임 멈춤**: 주 루프 각 부분(8042 · USB 키보드 · 게임패드 · 마우스 · fe_frame · 화면 Blt)이 가장 오래 걸린 ms와 100 ms 넘은 프레임 수 (켜고 5초 뒤부터). 진단 파일 저장에 걸린 ms도 적음.
- 읽는 법: USB 쪽 jump가 있으면 무선·수신기·펌웨어 USB 쪽, USB 쪽은 없는데 화면 쪽 튐만 있으면 에뮬 프레임이 멈춘 것(loop max ms에서 어느 부분인지), 둘 다 없고 쉼만 있으면 정상.
- 최근 6개 끊김을 `JUMP/pause at 초 gap ms, move 이동량 (avg 평균)`으로 적음. 진단 키트 마우스 탭 "끊김 (쉬었다 튐)", 정보 창도 튐 수로.
- 시험: QEMU UEFI USB 마우스 — 작게 움직이다 크게 → USB jump 1 · 화면 튐 1, 0.3초마다 작게 → pause만. loop max ms 모두 15 이하, 100 ms 넘은 프레임 0. `make test` 통과.

### 33.4z17 2.9.8 마우스 막대 없앰 · 메뉴 시간 제한 없음
사용자 요청: "마우스 메뉴는 다 걷어내고 메뉴는 3초 제한 없애줘".
- 없앤 것: 위 도구 막대(켤 때 · 단축키 · 포인터를 위끝으로 옮길 때 잠깐 나왔다 사라지던 것)와 오른쪽 드라이브 판(여백 · 오른쪽 끝). `fe_mouse.inc` `NO_BARS 1` → `ov_show` · `ov_show_part`가 막대를 켜지 않음. 막대 그리기 코드는 남겨 둠(되돌리기 쉽게).
- 그대로인 것: F11 메뉴(2.8.0부터 막대 기능이 모두 들어 있음), 오른쪽 단추 = 메뉴 열기 · 뒤로, 메뉴 · 창 누르기, 휠 = ↑↓, F1 디스크 팝업, 늘 보이는 표시(F6: 기종 배지 · 오른쪽 아래 드라이브 아이콘), 화면 누르기 → Apple 마우스(마우스 설정대로).
- 메뉴 시간 제한: F11 메뉴 · 팝업은 원래 시간으로 닫히지 않음. 시간으로 사라지던 것은 막대뿐이라 막대를 없애서 시간 제한이 없어짐. 메뉴는 Esc · F11 · 메뉴 밖 누르기로만 닫힘.
- 도움말 키 안내 "PC 마우스" 줄, 하드 디스크 카드 설명(드라이브 막대 → F11 파일)을 고침.
- 2.9.7 진단 키트 키보드 탭에 "loop max ms" 줄이 끼던 것("8042" 글자에 걸림) → 이름을 ps2kbd로.
- 시험: QEMU UEFI USB 마우스 — 켤 때 · 포인터를 위끝으로 옮겨도 막대 없음, 오른쪽 단추로 연 메뉴가 7초 뒤에도 그대로, F1 팝업 정상. `make test` 통과.

### 33.4z18 2.9.9 UEFI 전용 (레거시 없앰) · 마우스는 Apple II 안에서만
사용자 결정·요청: "앞으로 UEFI 쪽으로만 개발, 레거시 쪽은 다 지워줘", "마우스는 Apple II 안에서만 사용".
- **레거시 없앰** (이 문서의 레거시 절 §2.1 로더 · 32비트 본체 · VBE 화면 · BIOS 썽크는 2.9.8까지의 기록):
  - 지운 파일: `boot/` (loader.asm · mbr.inc · thunk.asm), `kernel/kmain.c` · `bios.c` · `bios.h` · `bootinfo.h` · `entry.asm` · `link.ld` · `memmap.h` · `libm.c`(쓰는 곳 없음).
  - `Makefile`: 레거시 본체 절(KSRC · build/k · kernel.elf · X86APPLE.BIN), `kernel` · `qemu-bios` 대상을 뺌. `make image` = UEFI 전용, `make dist`에 X86APPLE.BIN 없음.
  - `tools/mkimage.py out.img --efi BOOTX64.EFI`: MBR은 파티션 표 + 55AA만(부팅 코드 0), LBA 1~2047 빈칸, \X86APPLE.BIN 없음. 읽어보기.TXT를 UEFI 전용 · 2.9.8 막대 없음 · 2.9.9 마우스로 고침.
  - `tools/qemu/run.sh`는 uefi만.
  - 남긴 것: `kernel/ps2aux.inc`(UEFI main.c가 PS/2 터치패드에 씀), `kernel/fat.c` · `usbgrow.c`(UEFI · 시험이 씀), 프런트엔드의 8비트 화면 길(화면 시험기와 공용, 주석에 "옛 레거시"로 표시).
  - 시험 PC #5 Acer Aspire V5-171(레거시 전용)은 X86APPLEII로 시험할 수 없음.
- **마우스는 Apple II 안에서만** (`fe.c` `NO_POINTER 1`):
  - PC 포인터 · 메뉴 · 창 누르기 · 오른쪽 단추 메뉴 · 휠 없음. 메뉴 · 창은 키보드로만.
  - `mouse_frame`: 구성 → 마우스 → "Apple 마우스로 쓰기: 켬"이고 기계에 마우스가 있으면(마우스 카드 · //c · 조이스틱 = 마우스) 메뉴가 닫혀 있고 멈춤이 아닐 때 늘 기계로. 메뉴가 열리면 기계 마우스 단추를 뗀 것으로 하고 쉼. 잡기 · 놓기(화면 누르기 · Ctrl+Alt · 토스트) 없음, `capture_set`은 아무것도 안 함.
  - 메뉴: 마우스 하위의 "Apple 마우스: 쓰지 않음 · 화면을 누르면 · 켜자마자"와 "지금 PC 마우스를 Apple 마우스로 쓰기" → "Apple 마우스로 쓰기: 켬 / 끔" 둘. 설정 MouseCapture= 0 끔, 1·2 켬(예전 값 그대로 읽힘).
  - 진단 파일 · 키트의 끊김 진단(2.9.7)은 그대로.
- 개인용 이미지: 새 UEFI 전용 이미지에 예전 개인용의 SystemROMS · DISKS · HARDDISK · INI를 옮겨 담음(예전 이미지의 깨진 한글 이름 라이선스 파일도 함께 정리).
- 시험: `make test` 통과(25600). QEMU UEFI(USB 마우스): 부팅, 마우스를 움직이고 오른쪽 단추를 눌러도 포인터 · 메뉴 없음. 화면 시험기 //c: 마우스 움직임이 기계로(진단 파일 "Apple 마우스로 잡음 1").

### 33.4z19 2.9.10 만든이 · 도와준이
사용자 요청: "; 만든이: KimTaeWoo", "; 도와준이: Lee.J.H"를 모든 소스에.
- 자체 소스 96개 맨 위에 두 줄 (C · 헤더 · .inc는 `/* */`, NASM · ca65는 `;`, Python · 셸 · Makefile은 `#`, 셸뱅 다음 줄). `third_party/`(tinf, Galmuri)는 남의 저작물이라 넣지 않음.
- 정보 창(도움말 → X86APPLEII 정보)에 "만든이 KimTaeWoo", "도와준이 Lee.J.H" 줄. 자동으로 쓰는 \X86APPLE.INI · 기종별 settings.ini 머리, `ini/*/machine.ini` 머리, 읽어보기.TXT, README.md, 이 문서들 머리에도.
- 저작권 줄 "Copyright (C) 2026 Kimtaewoo"(LICENSE.TXT · 라이선스.txt)는 그대로.
- 시험: `make test` 통과, QEMU UEFI 정보 창에 두 줄.

### 33.5 시험
- `host/fehost.c`: `m:dx,dy,dz,단추`(움직이고 누르고 떼기), `mv:dx,dy`. 1366×768: 막대 → 3초 뒤 풀화면, 스캔라인 단추, 드라이브 1 → 파일 고르기, 화면 오른쪽 단추 → 메뉴, 메뉴 가리키기, //c 화면 누르기 → "마우스를 기계가 씀".
- `tools/qemu/mon.py`: `mm:dx,dy`, `mb:n`. QEMU 레거시(PS/2)·UEFI 1920×1200: 막대·포인터·오른쪽 단추 메뉴·3초 뒤 사라짐.
- `Makefile`: fehost가 `kernel/*.inc`에 따름.

## 부록 A. 버전 이력

| 버전 | 날짜 | 내용 |
|---|---|---|
| 0.1 (문서) | 2026-10-05 | 첫 설계서. X86MSX 3.0.3 부트 체인·플랫폼 재사용, Apple II 코어 설계 |
| **0.1.0** | 2026-10-05 | 플랫폼 이식: 레거시·UEFI 부팅, 새 프런트엔드, `EmuCore`, 빈 기계 (§10) |
| **0.2.0** | 2026-10-05 | 6502/65C02 코어(버스 사이클 단위), Harte 전부·Dormann 통과, 실기 자체 시험 (§11) |
| **0.2.1** | 2026-10-05 | 자체 시험 파일이 없으면 상태 줄에 "\\TESTS\\6502TEST.BIN이 없음"을 보임 (본체 파일만 덮어써서 TESTS 폴더가 없던 경우) |
| **0.2.2** | 2026-10-05 | 자체 시험 결과를 화면에 큰 글로(6502 / 65C02 PASS·FAIL·TESTING, 파일 없으면 NO TEST FILE), 읽기 실패 코드·크기를 상태 줄에, 리셋 표시를 자홍 막대 → 흰 줄, 상태 줄 글꼴을 화면 높이 720 이상이면 큰 글꼴로 |
| **0.3.0** | 2026-10-05 | Apple II+ 기계: 메모리·스위치·텍스트·LoRes·HiRes(NTSC 근사)·키보드·스피커·패들, 대체 ROM (§12). 기본 기계가 빈 기계 → Apple ][+ |
| **0.4.0** | 2026-10-05 | Language Card, Disk II(니블 트랙·사이클 회전·읽기/쓰기), .dsk/.do/.po/.nib, 대체 부트 ROM, F3/F4 디스크, 시험 디스크 (§13) |
| **0.4.1** | 2026-10-05 | 진짜 Apple II+ ROM으로 BASIC·모니터·HGR·GR·소리 확인, 키 미리 받기, 대체 부트 ROM을 P5 약속(`$Cn5C`)에 맞춤 (§14) |
| **0.4.2** | 2026-10-05 | 대체 슬롯 ROM을 덫 방식 + ProDOS 블록 장치로, DOS 3.3·ProDOS 부팅·저장 확인, 떠 있는 버스, 디스크 이름순 (§15) |
| **0.5.0** | 2026-10-05 | F11 메뉴, 파일 고르기, 설정 파일, 모니터 4종·스캔라인, 속도·디스크 가속, 조이스틱 3종, 붙여넣기, 쓰기 금지 (§16) |
| **0.5.1** | 2026-10-05 | 메뉴를 X86MSX 디자인(메뉴 막대 + 드롭다운 + 카드 창 + 키 칩 + 옆 칩)으로, 색은 Apple 초록·무지개 띠. UI 색 32개(DAC 224~255), 글자 배율, 아이콘(`\Icons` 폴더, X86MSX 방식), 메뉴 막대 오른쪽 X86APPLEII 로고, 옆 칩을 기계 화면 위끝에 맞춤, `host/fehost.c`, ROM 폴더 `\SystemROMS` (§17) |
| **0.6.0** | 2026-10-05 | 슬롯 0~7 카드 구성(machine.ini + 슬롯 구성 창, Virtual ][ 화면 참고), Disk II 아무 슬롯·2장(드라이브 4대), Mockingboard(AppleWin 6522 · Fuse AY 참고, GPL v2+) (§18) |
| **0.6.1** | 2026-10-05 | 기종 설정 폴더 `\MACHINES` → `\INI` (예전 폴더도 읽음) (§18.4a) |
| **0.6.2** | 2026-10-05 | 메뉴 막대 키 안내 칩, 화면 아래 상태 줄·F10 없앰 (§18.4b) |
| **0.7.0** | 2026-10-05 | OpenEmulator 방식 기기 구성(포트·커넥터·라이브러리), Disk II 드라이브 포트, S.A.M. 카드, $C800 슬롯 고르기, GPL v3 (§19) |
| **0.7.1** | 2026-10-05 | OpenEmulator Apple ROM(낱개 칩·P5 341-0027·글자 ROM 341-0036) 읽기, 기기 구성 창에 OpenEmulator 기기 사진 (§19.4) |
| **0.8.0** | 2026-10-05 | 상태 저장·불러오기(기종별 폴더), 화면 저장 PNG, 새 디스크 만들기, 기종별 드라이브 설정 + 디스크 기억 옵션, 꺼낸 디스크가 돌아오던 문제, 모든 알림을 화면 가운데에 (§20) |
| **0.8.1** | 2026-10-05 | 실제 속도에 맞춤: 디스크 가속은 디스크를 읽고 쓰는 동안만(모터가 멈추길 기다리는 1초는 1배), UEFI TSC를 펌웨어 시계로 바로잡음, 잰 속도를 속도 칩·정보 창에 (§20.8) |
| **0.9.0** | 2026-10-05 | 하드 디스크 카드 (ProDOS 블록 장치, 2대, .hdv .po .2mg 32 MB까지), 새 하드 디스크 만들기, 개인용 이미지에 ProDOS 20 MB 하드 디스크 (§21) |
| **1.0.0** | 2026-10-05 | Apple ][+ 완성: WOZ 1·2 디스크(비트 단위 읽기·쓰기), 시계 카드(ThunderClock 호환), 기본 구성 Slot1=Clock (§22) |
| **1.1.0** | 2026-10-06 | Apple //e · Enhanced //e (보조 64 KB, MMU·IOU 스위치, 80열·MouseText·더블 LoRes/HiRes, 내부 슬롯 3 ROM), 실행 → 기종, 기종별 폴더 (§23) |
| **1.2.0** | 2026-10-06 | 프린터 카드(→ \\PRINTER), Apple 마우스 카드(PC 마우스, 인터럽트), 기기 구성 라이브러리 밀기 (§24) |
| **1.2.1** | 2026-10-06 | 게임 목록 시험(Lode Runner·Karateka·Karateka II·Ultima IV), 플로피 먼저 부팅 옵션, a2run --trace (§25) |
| **2.0.0** | 2026-10-06 | Apple //c: 내장 ROM·ROM 뱅크, IOUDIS, VBL·마우스 인터럽트, 직교 마우스, 직렬 포트 2개(1 = 프린터), 내장 Disk II, 기종 메뉴·기기 구성 (§26). 진짜 ROM 시험은 남음 |
| **2.1.0** | 2026-10-06 | 기종 넷으로 정리: Apple ][ 추가(Integer BASIC, 자동 시작 없음), //e Enhanced는 //e의 선택 (§27) |
| **2.1.1** | 2026-10-06 | 진짜 //c ROM 0으로 부팅·마우스 확인: IWM 모드·상태 레지스터, //c 리셋이 IWM도 리셋, 마우스 움직임 잃지 않게, ROM을 내용으로 판별 (§28) |
| **2.2.0** | 2026-10-06 | ROM 판 고르기(][ 처음·자동 시작, ][+ · 대체, //e 원판·Enhanced, //c ROM 255·0·3·4, 내용으로 판별, asimov ROM 이름 꼴), CPU 바꾸기(6502 / 65C02), 기종마다 RomVar=·Cpu= (§29) |
| **2.2.1** | 2026-10-06 | //e·//c 대체 글자 ROM 배치(소문자 깨짐), 빈 드라이브 안내, ROM이 없을 때 ][+ 대체가 멈추던 문제, \\SystemROMS 파일을 이름과 상관없이 내용으로 찾기, 찾은 ROM 진단 알림 (§30) |
| **2.2.2** | 2026-10-06 | 기기 구성 창 탭: CPU · ROM 판 · 슬롯카드변경 (§31) |
| **2.2.3** | 2026-10-06 | 실행 메뉴에서 ROM 판·CPU 바꾸기 빼기 (기기 구성 탭으로), 메뉴 구성도 (§31) |
| **2.2.4** | 2026-10-06 | 실행 메뉴 항목 이름을 "기기 구성"으로 (§31) |
| **2.3.0** | 2026-10-06 | 메뉴 정리 시도: 파일 · 디스크 · 기계 · 화면·소리 · 입력 · 도움말 (사용자가 취소) |
| **2.3.1** | 2026-10-06 | 2.3.0 메뉴 정리 취소: 메뉴를 2.2.4 모양(파일 · 실행 · 옵션 · 도움말)으로 되돌림. 다른 기능은 2.2.4와 같음 |
| **2.4.0** | 2026-10-06 | 풀화면(X86MSX 방식), 떠 있는 도구 막대·드라이브 막대(3초 뒤 사라짐), PC 마우스(포인터·메뉴·창·막대 누르기, 화면 누르면 기계로·Ctrl+Alt 놓기), 단축키 F2·F5·F6·F10·Pause (§33) |
| **2.4.1** | 2026-10-06 | 막대와 겹치는 F11 메뉴 항목 빼기 (§33.4a) |
| **2.4.2** | 2026-10-06 | 막대는 포인터를 화면 위끝(도구)·아래끝(드라이브)으로 옮길 때만, 도구 막대에 "Apple 마우스" 단추, PC/Apple 마우스 모드 안내 (§33.4b) |
| **2.4.3** | 2026-10-06 | 겹치는 메뉴를 막대 팝업으로: 드라이브·하드 디스크 칩, 저장·불러오기 단추, F1 디스크 팝업. F11 파일 메뉴에서 빼기 (§33.4c) |
| **2.4.4** | 2026-10-06 | 드라이브를 오른쪽 여백 세로 판으로(모니터 폭에 맞춤, 좁으면 오른쪽 끝에서 나옴), 동작 중 노란 아이콘, 빈 드라이브 작은 글씨, 회색 막대·대비 색, 사라짐 0.5초 (§33.4d) |
| **2.4.5** | 2026-10-06 | 늘 보이는 표시(왼쪽 위 기종 배지, 오른쪽 아래 드라이브 아이콘) F6 켜기/끄기·저장, 스캔라인 Shift+F5 (§33.4e) |
| **2.4.6** | 2026-10-06 | 오른쪽 아래 드라이브 아이콘은 동작 때 켜지는 표시만 (누르면 팝업 없앰) (§33.4e) |
| **2.4.7** | 2026-10-06 | 파일 고르기 목록 맨 위 ".." = 위 폴더 (§33.4f) |
| **2.4.8** | 2026-10-06 | 기종 배지를 왼쪽 여백에 맞춰 줄임(작은 글씨·두 줄·띠만, 여백 없으면 왼쪽 아래) (§33.4g) |
| **2.4.9** | 2026-10-06 | 팝업에서 연 창을 Esc로 닫으면 F11 메뉴로 가지 않고 모두 닫힘, 그동안 위는 도구 막대 그대로. 막대·판 위에서 포인터 안 숨김. 아래 드라이브·하드 아이콘을 위 줄 디스크·아래 줄 하드로 오른쪽 화면 끝에 (§33.4h) |
| **2.5.0** | 2026-10-06 | 마우스 포인터가 기계 화면 위에서 0.8초 움직이지 않으면 숨김 (전에는 3초) (§33.4i) |
| **2.5.1** | 2026-10-06 | 마우스로 하위 메뉴(실행 → 기종) 고르기 고침: 부모 항목 위에서 하위 메뉴가 닫히던 문제, 열린 막대 메뉴를 누르면 닫히던 문제. ▶ 항목은 가리키면 열림 (§33.4j) |
| **2.6.0** | 2026-10-06 | 단축키 바꾸기 창 (옵션 → 단축키 바꾸기, X86MSX 2.9 편집기를 옮김), 설정 Hotkeys=, 막대·메뉴·키 안내의 키 글자가 바꾼 키를 따라감 (§33.4k) |
| **2.7.0** | 2026-10-06 | 도움말 → USB 전체 용량 사용 (X86MSX를 옮김, 창 8), tests/growtest (§33.4l) |
| **2.7.1** | 2026-10-06 | 파일 고르기: UEFI 목록이 256개를 넘으면 폴더 경로를 덮어 쓰던 문제(게임 폴더가 비고 ..이 드라이브 목록으로) 고침, 목록 2048개, 긴 이름·경로 (§33.4m) |
| **2.7.2** | 2026-10-06 | 메뉴 "실행" → "구성", 도구 막대의 Apple 마우스 단추를 구성 메뉴로 (§33.4n) |
| **2.7.3** | 2026-10-06 | 파일 고르기를 다시 열면 넣은 디스크(게임마다 폴더면 그 게임 폴더)를 골라 둠 (§33.4o) |
| **2.7.4** | 2026-10-06 | 파일 고르기: 폴더마다 고른 자리 기억(2.7.3의 위 목록으로 가기는 뺌), 첫 글자로 가기, ←→ 한 페이지 (§33.4p) |
| **2.7.5** | 2026-10-06 | 파일 고르기: 녹색 줄을 움직일 때마다 폴더마다 기억, 다시 열면 넣은 디스크보다 기억한 줄 먼저 (§33.4q) |
| **2.7.6** | 2026-10-06 | 마우스 끊김: 느린 GetTime 보정 그만, 정보 창에 마우스 끊김·가장 긴 프레임 진단 (§33.4r) |
| **2.7.7** | 2026-10-06 | 디스크 바꾸라는 게임 글 → 한글 팝업 (짝 디스크 넣고 계속), 파일 고르기 8192개·셸 정렬 (§33.4s) |
| **2.7.8** | 2026-10-06 | 다음 디스크(F3·F4) = 같은 게임의 다음 면·장 (Side A→B, Disk 1→2…), 없으면 같은 폴더의 다음 파일 (§33.4t) |
| **2.7.9** | 2026-10-06 | 디스크 바꾸라는 게임 글 → 팝업 대신 파일 고르기를 열고 다음 디스크 줄에 (§33.4u) |
| **2.7.10** | 2026-10-06 | 디스크 바꾸라는 글로 연 파일 고르기를 Esc로 닫으면 메뉴가 남아 F3·RETURN이 안 먹던 문제 (§33.4v) |
| **2.7.11** | 2026-10-06 | 디스크 바꾸라는 글이 나와도 파일 고르기를 자동으로 열지 않음 (사용자 요청으로 뺌) (§33.4w) |
| **2.8.0** | 2026-10-06 | F11 메뉴에 마우스 막대 기능을 모두 (파일 · 기계 · 화면·소리 · 구성 · 도움말, 막대 5개), 마우스 막대는 그대로 (§33.4x) |
| **2.8.1** | 2026-10-12 | 노트북에서 단축키가 안 먹던 문제 대비 (수식 키가 남아도 F 키 단축키 동작), 정보 창에 키 진단 (§33.4y) |
| **2.8.2** | 2026-10-12 | UEFI에서 노트북 내장 키보드를 다시 켬 (키가 하나도 안 들어오던 문제), 진단 파일 USB 맨 위 X86DIAG.TXT (§33.4z) |
| **2.8.3** | 2026-10-12 | 진단 파일을 USB \\LOG\\X86DIAG.TXT로 (§33.4z2) |
| **2.8.4** | 2026-10-12 | 오른쪽 아래 상태 아이콘은 사용 중일 때만, 원칙 3 외부 라이브러리 사용 가능 (§33.4z3) |
| **2.8.5** | 2026-10-12 | F11 메뉴·마우스 메뉴가 보이면 오른쪽 아래에 넣은 디스크·하드 아이콘 모두 (§33.4z4) |
| **2.8.6** | 2026-10-12 | F3·F4 = 드라이브 1·2에 넣을 디스크 창, Ctrl+F3·Ctrl+F4 = 하드 디스크 1·2 창 (§33.4z5) |
| **2.8.7** | 2026-10-12 | 라이선스 파일: LICENSE.TXT(GPL v3), LICENSES 폴더, 라이선스.txt (§33.4z6) |
| **2.8.8** | 2026-10-12 | 라이선스 저작권자를 Kimtaewoo로 (LICENSE.TXT · 라이선스.txt) |
| **2.8.9** | 2026-10-12 | "… 폴더" 이름, 기계 → Apple //, 새 디스크는 드라이브 하위·새 하드는 하드 디스크 하위, 무음은 음량 아래 (§33.4z8) |
| **2.9.0** | 2026-10-12 | 소리 드라이버 hda.c를 X86MSX 4.0.34로, 진단 파일에 소리 장치 줄, 시험 PC 목록 문서 (§33.4z9) |
| **2.9.1** | 2026-10-12 | 이어폰 꽂음/뺌 알림 (X86MSX 4.0.34), 진단 파일에 이어폰 상태 (§33.4z10) |
| **2.9.2** | 2026-10-12 | 플로피 드라이브 폴더에서 zip 안의 디스크 이미지 읽기, zip 안 다음 장 (§33.4z11) |
| **2.9.3** | 2026-10-12 | 마우스 설정(USB · 터치패드 · Apple 마우스), 진단 키트(Ctrl+F6: 키보드 · 마우스 · 소리 · 장치) (§33.4z12) |
| **2.9.4** | 2026-10-12 | 손을 떼도 키가 계속 들어가던 문제: 키보드 자동 반복을 키 줄에 쌓지 않음 (§33.4z13) |
| **2.9.5** | 2026-10-12 | 키를 지우지 않는 프로그램(Karateka 2인용 해킹판)에서 PC 키를 떼면 읽은 키를 지움, IIe AKD (§33.4z14) |
| **2.9.6** | 2026-10-12 | 터치패드 처음 값 = 켬(예방), 자동은 USB 마우스를 실제로 움직일 때만 터치패드를 쉼, 2.9.5 화면 버전 글자 바로잡음 (§33.4z15) |
| **2.9.7** | 2026-10-12 | 마우스 끊김 진단: 손 멈춤(쉼)·자료가 안 온 끊김(튐)·프레임 멈춤을 가름, USB 콜백 쪽 끊김 기록, 주 루프 부분별 시간 (§33.4z16) |
| **2.9.8** | 2026-11-09 | 마우스 막대(위 도구 막대 · 오른쪽 드라이브 판) 없앰, 메뉴는 시간 제한 없이 닫을 때까지, 진단 키트 키보드 탭 줄 정리 (§33.4z17) |
| **2.9.9** | 2026-11-09 | UEFI 전용: 레거시 BIOS 부팅(로더 · X86APPLE.BIN · 32비트 본체) 없앰, 마우스는 Apple II 안에서만 (PC 포인터 없음) (§33.4z18) |
| **2.9.10** | 2026-11-09 | 만든이 KimTaeWoo · 도와준이 Lee.J.H를 모든 자체 소스 · 정보 창 · INI · 읽어보기에 (§33.4z19) |
