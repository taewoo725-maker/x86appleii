# X86APPLEII R3.0.0 실기 확인표

made in Kim.T.W. 수정일 : 2026-12-27

이 판은 **Apple ][+ · //e · //e Enhanced · //c · IIgs** 와 디스크 드라이브가 돈다. 드라이버·USB·키보드·소리·코어와 Apple 화면이 실제 PC 에서 되는지 본다.
QEMU 에서만 확인했고 실기에서는 처음이다.

QEMU 에서 미리 통과한 것: PS/2·USB 키보드, 켠 뒤 꽂기, HDA·USB 소리·virtio 소리, USB 2 포트, 1920×1080, 코어 1·2·4개 (구성별 시험은 Apple 을 넣기 전 판), BASIC·HGR·GR, 끄기·다시 시작. 실기에서는 **실제 하드웨어라서 다른 점**만 보면 된다.

## 1. USB 만들기
1. **지워도 되는 여분 USB** 를 FAT32 로 포맷한다 (포맷하면 안의 것이 모두 지워진다).
2. `시험USB` 폴더 **안의 것**(`EFI`, `DRV`, `SystemROMS`, `Storage Device`, `TEXT`, `LICENSES`)을 USB 맨 위에 복사한다.
3. 다시 만들 때: `tools\make_usb.ps1`

`SystemROMS` 와 `Storage Device\DISK\PRODOS.po` 에는 Apple 저작물이 들어 있다. 이 USB 와 `시험USB` 폴더는 남에게 주지 않는다.

앱은 이 USB 에 `X86APPLE.LOG` 와 `DRV\...\PCMEM.INI`(드라이버 기억)를 적는다. 드라이버를 시도하는 동안 PC 의 UEFI 변수에 "시도 중" 표시를 잠깐 남긴다.

## 2. 켜기
- 펌웨어 설정: **UEFI 모드**, **Secure Boot 끔**.
- 부팅 메뉴에서 이 USB 를 고른다. **USB 3 포트(파란색)** 에 꽂는다 (자체 USB 드라이버는 xHCI 만 다룬다).
- 켜지면 `1/5` ~ `5/5` 가 차례로 뜨고 `APPLE ][` 와 `]` 프롬프트가 나온다. **상태 줄(`SCREEN`·`SOUND`·`USB`·`NET`)은 Ctrl+F6 진단 화면에서 본다.**

## 3. 확인할 것
| # | 해 볼 것 | 정상 |
|---|---|---|
| 1 | 켜기 | `APPLE ][` 와 `]`, 켤 때 삑 소리 한 번 |
| 2 | `PRINT 6*7` Enter | `42` |
| 3 | `FOR I=1 TO 9999:PRINT CHR$(7):NEXT` 후 F12 | 삑 소리가 끊기지 않고 이어지다가 멈춤 |
| 4 | `HGR:HCOLOR=3:HPLOT 0,0 TO 279,159` | 비스듬한 선. `TEXT` 로 돌아옴 |
| 5 | Ctrl+F6 | `SHARED OK`, `SND: ON`, `TAKEN OVER`, `STICK IN` (유선랜이 있으면 `... LAN STARTED`). 다시 Ctrl+F6 |
| 6 | 내장 키보드와 USB 키보드 | 둘 다 글자가 나옴. Shift·←·→ 도 |
| 7 | F10 → ↑↓ 로 고르기 | 메뉴가 열리고 한글이 보임. F10 을 다시 누르면 닫힘 |
| 8 | 메뉴 → 기종 → PC 다시 시작 | 다시 시작하고, 진단 화면에 `LAST RUN LEFT X86APPLE.LOG` |
| 9 | 메뉴 → 기종 → PC 끄기 | 전원이 꺼짐 |
| 10 | (8·9 보다 먼저) F3 → `PRODOS.po` Enter → Ctrl+F12 | `PRODOS ... LOADED` 와 `]` |
| 11 | `10 REM HI` Enter, `SAVE HI` Enter, 5초 기다림, `CATALOG` | `HI` 가 보임 |
| 12 | 끄고 다시 켜서 10번을 한 번 더 하고 `CATALOG` | `HI` 가 남아 있음 |
| 13 | F5 로 색을 바꾸고 3초 뒤 끄고 다시 켜기 | 바꾼 색 그대로, 지난 디스크가 다시 들어가 있음 |
| 14 | `10 PRINT 1` Enter → F8 → `NEW` → F7 → `LIST` | 저장 알림이 뜨고, `10 PRINT 1` 이 돌아옴 |
| 15 | PrtSc (USB 키보드와 내장 키보드 각각) | 저장 알림. USB 의 `SCREENSHOTS` 에 PNG |
| 16 | F10 → 파일 → 텍스트 붙여넣기 → `HELLO.BAS` | `HELLO 1` ~ `HELLO 5` 가 찍힘 |
| 17 | 메뉴 → 파일 → 드라이브 → 드라이브 2 → 새 디스크 만들기 → 형식 ProDOS → Enter | 만들어 넣었다는 알림 |
| 18 | (8·9 보다 먼저) 메뉴 → 기종 → 기종 고르기 → `Apple //e Enhanced` | `Apple //e` 화면, 오른쪽 위 이름판이 바뀜 |
| 19 | `PR#3` Enter → Caps Lock → `abc` | 80열 화면에 소문자. Caps Lock 을 다시 눌러 대문자로 |
| 20 | F3 → `PRODOS.po` → 왼쪽 Alt+F12 | `PRODOS` 가 다시 부팅되고 `128K` 가 보임 |
| 21 | (8·9 보다 먼저, 드라이브는 비우고) Ctrl+F3 → `PRODOS20.HDV` → Ctrl+F12 | `PRODOS ... LOADED FROM /HD20/` |
| 22 | `10 REM HDD` Enter, `SAVE HDT`, 끄고 다시 켜서 `CATALOG` | `HDT` 가 남아 있음 |
| 23 | 메뉴 → 기종 → 기종 고르기 → `Apple //c` → F3 → `PRODOS.po` → 왼쪽 Alt+F12 | `Apple //c` 화면, ProDOS 가 부팅됨 |
| 24 | (USB 마우스, 기종 `Apple //c`) Shift+F3 으로 디스크를 꺼내고 Alt+F12, `Check Disk Drive.` 가 나오면 F12. `PR#4` · `PRINT CHR$(1)` · `PR#0` · `POKE 768,88` · `POKE 769,96` · `CALL 768` 을 한 줄씩 친 뒤 `20 FOR I=1 TO 15000:NEXT` · `30 IN#4:INPUT X,Y,S:IN#0` · `40 PRINT X:PRINT Y` · `RUN`, 도는 동안 마우스를 움직이기 | 0 이 아닌 좌표 |
| 25 | (USB 마우스) 메뉴 → 기종 → 기종 고르기 → `Apple IIgs` → Ctrl+F3 → `GSOS.po` → Ctrl+F12, 1분 기다리기 | GS/OS 데스크톱 (`System.Disk` 아이콘과 `Trash`) |
| 26 | 마우스로 `System.Disk` 를 두 번 누르기, 왼쪽 Alt+W | 창이 열리고, 닫힘. 커서가 손을 따라옴 |
| 27 | F10 | IIgs 메뉴 (파일, 기종, 부팅, 설정, 도움말)와 드라이브 1·2 · 하드 1·2. IIgs 는 아직 소리가 없다 |
| 28 | BASIC 화면이나 GS/OS 에서 Ctrl+왼쪽 Alt+Esc → `Control Panel` → `Display` 에서 배경색을 바꿔 Enter → PC 를 껐다 켜기 | 바꾼 색 그대로. 제어판의 날짜·시각이 PC 시계와 같음 |
| 29 | (IIgs) F3 → `PRODOS.po` → Ctrl+F12 → `10 REM` · `SAVE GSHI` · `CATALOG` | ProDOS 가 뜨고 `GSHI` 가 보임 |
| 30 | 메뉴 → 기종 → 기종 고르기 → `Apple //c+` → F3 → `PRODOS.po` → 왼쪽 Alt+F12 | `Apple //c +` 화면이 잠깐 보이고 ProDOS 가 부팅됨 |
| 31 | 메뉴 → 기종 → 기종 고르기 → `Laser 128`(다음에 `Laser 128EX`, `Laser 128EX/2`) → F3 → `PRODOS.po` → Ctrl+F12 → `10 REM` · `SAVE LTEST` · `CATALOG` · F8 · `HOME` · F7 | ProDOS 가 뜨고 `LTEST` 가 보임. F7 뒤에 목록 화면이 돌아옴 |

## 4. PC 별로 볼 점
| PC | 볼 것 |
|---|---|
| #2 IdeaPad 310-15IKB | Conexant 코덱 14F1:510F 에서 소리. 내장 키보드 (UEFI 모드에서 안 된 기록이 있던 PC) |
| #4 4세대 데스크탑 (ALC887) | PS/2 키보드가 없는 PC — Logitech 무선 수신기로 6번. 8 시리즈 칩셋이라 USB 3 포트에 꼭 꽂기 |
| #1 V14-ARE (AMD) | 첫 실기 부팅 확인. 소리·키보드 |

## 5. 결과 알려 주기
| PC | 켜짐 | 화면 | 소리 | USB | 내장 키보드 | USB 키보드 | 랜 | 메뉴(F10) | 끄기 |
|---|---|---|---|---|---|---|---|---|---|
| #2 | | | | | | | | | |
| #4 | | | | | | | | | |
| #1 | | | | | | | | | |

- USB 를 이 PC 에 다시 꽂고 "로그 봐줘" 라고 하면 `X86APPLE.LOG` 를 읽는다. 마지막으로 켠 PC 의 기록만 남으므로, PC 를 바꾸기 전에 파일 이름을 바꿔 두거나(`X86APPLE_2.LOG`) 복사해 둔다.
- **멈추거나 검은 화면이면:** 화면 사진을 찍는다. 마지막 `n/5` 줄이 멈춘 단계다.
- **`USB FIRMWARE (NOT TAKEN OVER)` 이면:** 기록 파일이 안 남으므로 화면 사진을 찍는다.
- **켤 때마다 저절로 다시 시작하면:** 전원을 끄고 알려 준다 (어느 `n/5` 에서였는지).

## 아직 안 되는 것 (확인하지 않아도 됨)
무선랜, 터치패드, 마우스, 게임패드, 새 하드 만들기, WOZ, 키를 누르고 있을 때의 반복.
