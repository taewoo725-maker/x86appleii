# X86APPLEII R 3.3.6 실기 확인표

made in Kim.T.W. 수정일 : 2026-12-30

실제 PC 에서 드라이버·USB·키보드·소리·코어와 Apple 화면, 3.3.6 까지의 기능이 되는지 본다.
지금까지의 확인은 호스트 시험과 QEMU 이고, **실기 부팅 기록은 아직 없다.**
이 표의 누르는 순서와 화면 문구는 3.3.6 소스를 보고 맞춘 것이며, 이 순서대로 다시 돌려 보지는 않았다.

## 1. USB 만들기
1. **지워도 되는 여분 USB** 를 FAT32 로 포맷한다 (포맷하면 안의 것이 모두 지워진다).
2. 아래 둘 중 하나.
   - **시험 폴더:** `tools\make_usb.ps1` 로 `시험USB` 폴더를 만들고, 폴더 **안의 것**을 모두 USB 맨 위에 복사한다. ROM 과 시험 디스크는 이 PC 에 있는 것만 담긴다.
   - **릴리스:** GitHub 릴리스의 `full` zip 을 USB 맨 위에 풀고, ROM 과 디스크를 직접 넣는다 (`README.md` 의 "필요한 ROM").

시험에 쓰는 파일: `Storage Device\DISK\PRODOS.po`, `Storage Device\HARDDISK\PRODOS20.HDV`·`GSOS.po`, `TEXT\HELLO.BAS`(시험 폴더에만 있음).

`시험USB` 에는 Apple 저작물이 들어 있다. 이 USB 와 `시험USB` 폴더는 남에게 주지 않는다.

앱은 이 USB 에 `X86APPLE.INI`, `X86APPLE.LOG`, `SystemROMS\<기종>\<기종 이름>.ini`, `DRV\...\PCMEM.INI`(드라이버 기억)를 적는다. 드라이버를 시도하는 동안 PC 의 UEFI 변수에 "시도 중" 표시를 잠깐 남긴다.

## 2. 켜기
- 펌웨어 설정: **UEFI 모드**, **CSM 끔**, **Secure Boot 끔**.
- 부팅 메뉴에서 이 USB 를 고른다. **USB 3 포트(파란색)** 에 꽂는다 (자체 USB 드라이버는 xHCI 만 다룬다).
- 켜지면 **부팅 타이틀**(어두운 방의 컴퓨터)이 뜨고, 방이 밝아진 뒤 모니터 속으로 들어가 Apple 화면이 나온다. 처음 기종은 Apple ][+ 다.
- `SCREEN`·`SOUND`·`USB`·`NET` 상태 줄은 **Ctrl+F6** 진단 화면에서 본다.

## 3. 확인할 것
기종을 바꾸는 항목(18~25, 28~31)은 그 기종의 ROM 이 있어야 메뉴에서 고를 수 있다.

### 기본 (Apple ][+)
| # | 해 볼 것 | 정상 |
|---|---|---|
| 1 | 켜기 | 부팅 타이틀 뒤에 `]` 프롬프트, 삑 소리 한 번 |
| 2 | `PRINT 6*7` Enter | `42` |
| 3 | `FOR I=1 TO 9999:PRINT CHR$(7):NEXT` 후 F12 | 삑 소리가 끊기지 않고 이어지다가 멈춤 |
| 4 | `HGR:HCOLOR=3:HPLOT 0,0 TO 279,159` | 비스듬한 선. `TEXT` 로 돌아옴 |
| 5 | Ctrl+F6 | 맨 위에 `R3.3.6`, `SHARED OK`, `SOUND` 줄에 `snd: on`, `TAKEN OVER`, `STICK IN` (유선랜이 있으면 `... LAN STARTED`). 다시 Ctrl+F6 |
| 6 | 내장 키보드와 USB 키보드 | 둘 다 글자가 나옴. Shift·←·→ 도 |
| 7 | F10 → ↑↓ 로 고르기, Win+H | 메뉴가 열리고 한글이 보임. 지금 화면의 도움말. F10 으로 닫힘 |
| 8 | F3 → Enter → `PRODOS.po` 고르고 Ctrl+Enter | 디스크가 들어가고 ProDOS 가 부팅됨 |
| 9 | `10 REM HI` Enter, `SAVE HI` Enter, 5초 기다림, `CATALOG` | `HI` 가 보임 |
| 10 | 메뉴 → 기종 → PC 끄기, 다시 켜서 `CATALOG` | 전원이 꺼짐. 다시 켜면 그 디스크로 부팅되고 `HI` 가 남아 있음 |
| 11 | 메뉴 → 기종 → PC 다시 시작, Ctrl+F6 | 다시 시작하고, 기록 줄에 지난번 `X86APPLE.LOG` 가 있었다는 말 |
| 12 | F5 로 색을 차례로 바꾸기, 3초 뒤 끄고 다시 켜기 | 컬러·선명 컬러·흑백·녹색·호박색. 마지막 색 그대로 |
| 13 | `10 PRINT 1` Enter → F8 → `NEW` → F7 → `LIST` | 저장 알림이 뜨고, `10 PRINT 1` 이 돌아옴 |
| 14 | PrtSc (USB 키보드와 내장 키보드 각각), Shift+PrtSc 로 녹화 시작·멈춤 | `SCREENSHOTS` 에 PNG, `Video` 에 AVI |
| 15 | F10 → 파일 → 텍스트 붙여넣기 → `HELLO.BAS` | `HELLO 1` ~ `HELLO 5` 가 찍힘 |
| 16 | F10 → 파일 → 새 디스크 만들기 → 형식 ProDOS, "만든 뒤" 드라이브 2 → Enter | 만들어 넣었다는 알림 |
| 17 | (드라이브는 비우고) Ctrl+F3 → Enter → `PRODOS20.HDV` 넣기 → F5 | ProDOS 가 하드 디스크로 부팅됨. `SAVE HDT` 뒤 끄고 켜도 남음 |

디스크 창에서: F1 최근 파일, F2 쓰기 보호, F3 다음 디스크, F4 꺼내기, F5 리셋하고 실행. Shift+F3 은 창 없이 바로 꺼낸다.

### 다른 기종
| # | 해 볼 것 | 정상 |
|---|---|---|
| 18 | 메뉴 → 기종 → 기종 고르기 → `Apple //e Enhanced` | `Apple //e` 화면, 오른쪽 위 이름판이 바뀜 |
| 19 | `PR#3` Enter → Caps Lock → `abc` | 80열 화면에 소문자. Caps Lock 을 다시 눌러 대문자로 |
| 20 | F3 → Enter → `PRODOS.po` → Esc → 왼쪽 Alt+F12 | `PRODOS` 가 다시 부팅되고 `128K` 가 보임 |
| 21 | 기종 `Apple //c` → 20번처럼 부팅 | `Apple //c` 화면, ProDOS 가 부팅됨 |
| 22 | (USB 마우스, `Apple //c`) Shift+F3 으로 꺼내고 Alt+F12, `Check Disk Drive.` 가 나오면 F12. `PR#4` · `PRINT CHR$(1)` · `PR#0` · `POKE 768,88` · `POKE 769,96` · `CALL 768` 을 한 줄씩 친 뒤 `20 FOR I=1 TO 15000:NEXT` · `30 IN#4:INPUT X,Y,S:IN#0` · `40 PRINT X:PRINT Y` · `RUN`, 도는 동안 마우스를 움직이기 | 0 이 아닌 좌표 |
| 23 | 기종 `Apple //c+` → 20번처럼 부팅 | ProDOS 가 부팅됨 |
| 24 | 기종 `Laser 128`(다음에 `128EX`, `128EX/2`) → F3 → Enter → `PRODOS.po` → Esc → Ctrl+F12 → `10 REM` · `SAVE LTEST` · `CATALOG` · F8 · `HOME` · F7 | ProDOS 가 뜨고 `LTEST` 가 보임. F7 뒤에 목록 화면이 돌아옴 |
| 25 | 기종 `Apple ][` → `Ctrl+B`, `PRINT 6*7` | `*` 모니터가 뜨고 Integer BASIC 에서 `42` |

### Apple IIgs
| # | 해 볼 것 | 정상 |
|---|---|---|
| 26 | (USB 마우스) 기종 `Apple IIgs (ROM 01)` → Ctrl+F3 → Enter → `GSOS.po` → Esc → Ctrl+F12, 1분 기다리기 | GS/OS 데스크톱 (`System.Disk` 아이콘과 `Trash`), 소리 |
| 27 | 마우스로 `System.Disk` 를 두 번 누르기, 왼쪽 Alt+W | 창이 열리고, 닫힘. 커서가 손을 따라옴 |
| 28 | Ctrl+왼쪽 Alt+Esc → `Control Panel` → `Display` 에서 배경색을 바꿔 Enter → PC 를 껐다 켜기 | 바꾼 색 그대로. 제어판의 날짜·시각이 PC 시계와 같음 |
| 29 | F3 → Enter → `PRODOS.po` → Esc → Ctrl+F12 → `10 REM` · `SAVE GSHI` · `CATALOG` | ProDOS 가 뜨고 `GSHI` 가 보임 |

### 소리·그 밖 (Apple ][+ 또는 //e)
| # | 해 볼 것 | 정상 |
|---|---|---|
| 30 | 슬롯에 MIDI 카드가 없을 때 F9 → Home 으로 음원 고르기 → Ins 로 `.mid` 고르기 (`Storage Device\MIDI`) | 전면판이 뜨고 곡이 들림. Apple 은 창을 닫을 때까지 멈춤. ROM 없는 음원은 흐림 |
| 31 | 기종 → 내 구성 저장… → 기종을 바꾼 뒤 → 내 구성 불러오기… | 저장한 기종·카드·디스크로 부팅 |
| 32 | 설정 → 네트워크 → 무선 네트워크… (지원 무선 카드가 있을 때) | 공유기 목록. 암호를 넣으면 접속, 다시 켜면 저절로 접속 |
| 33 | 도움말 → CPU 상태 보기, 10분 켜 두기 | CPU 온도가 보임(Intel·AMD). 팬이 지나치게 돌지 않음 |

## 4. PC 별로 볼 점
| PC | 볼 것 |
|---|---|
| #2 IdeaPad 310-15IKB | Conexant 코덱 14F1:510F 에서 소리. 내장 키보드 (UEFI 모드에서 안 된 기록이 있던 PC) |
| #4 4세대 데스크탑 (ALC887) | PS/2 키보드가 없는 PC — Logitech 무선 수신기로 6번. 8 시리즈 칩셋이라 USB 3 포트에 꼭 꽂기 |
| #1 V14-ARE (AMD) | 첫 실기 부팅 확인. 소리·키보드 |

## 5. 결과 알려 주기
| PC | 켜짐 | 화면 | 소리 | USB | 내장 키보드 | USB 키보드 | 랜 | 무선랜 | 메뉴(F10) | 끄기 |
|---|---|---|---|---|---|---|---|---|---|---|
| #2 | | | | | | | | | | |
| #4 | | | | | | | | | | |
| #1 | | | | | | | | | | |

- USB 를 이 PC 에 다시 꽂고 "로그 봐줘" 라고 하면 `X86APPLE.LOG` 를 읽는다. 마지막으로 켠 PC 의 기록만 남으므로, PC 를 바꾸기 전에 파일 이름을 바꿔 두거나(`X86APPLE_2.LOG`) 복사해 둔다.
- **멈추거나 검은 화면이면:** 화면 사진을 찍는다. 부팅 타이틀이 떠 있는 동안에는 단계 글(`1/5` ~ `5/5`)이 화면에 나오지 않으므로, 시험판(`--features diag`)으로 다시 켠다. 시험판은 USB 를 넘겨받은 뒤의 기록을 `LOG\DIAG.TXT`·`LOG\PANIC.TXT` 에 남긴다.
- **`USB FIRMWARE (NOT TAKEN OVER)` 이면:** 기록 파일이 안 남으므로 화면 사진을 찍는다.
- **켤 때마다 저절로 다시 시작하면:** 전원을 끄고 알려 준다.

## 3.3.6 에서 고친 것

| # | 할 일 | 되어야 하는 것 |
|---|---|---|
| 1 | USB 키보드로 BASIC 에서 글자 키를 누르고 있기 | 0.5초 뒤부터 이어 찍히고, 떼면 멈춤 |
| 2 | 상태 저장 켬에서 PowerOff 후 다시 켜기 | 하던 화면에서 이어짐 |
| 3 | 가상 하드에 파일을 만든 뒤 끄고 다시 켜기 | 파일이 USB 폴더에 있음. 이어 켰을 때 쓰기 금지 안내가 나올 수 있음 |
| 4 | 빠른 저장(F8) 뒤 가상 하드에 쓰고 빠른 불러오기(F7) | 쓰기 금지 안내. 가상 하드의 파일은 그대로 |
| 5 | 1·2번 디스크를 맞바꾸고 빠른 불러오기 | 저장 때의 드라이브에 다시 들어감 |

## 아직 안 되는 것 (확인하지 않아도 됨)
PS/2 마우스·터치패드, `.d13`(13섹터) 디스크, Uthernet II 의 MACRAW 방식, IIgs 디버거, 가상 하드에서 GS/OS, MIDI 설정의 공간 음향·MIDI IN·녹음기.
