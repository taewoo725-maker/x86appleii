<!-- made in Kim.T.W. 수정일 : 2026-12-27 -->
# 세션 보고: 디스크 넣기 화면

작업 폴더: `H:\Appleii\R_work\disk` (다른 폴더는 읽기만 함)

## 된 것

1. **종류 판별** (`disktype.rs`): DOS 3.3 · ProDOS · Pascal · CP/M, 모르면 `-`. `.dsk .do .po .nib .hdv .2mg`. 확장자가 아니라 내용으로 섹터 순서까지 알아낸다. 이미지를 넣을 때도 알아낸 순서를 쓰므로, 확장자가 틀린 `.dsk` 도 부팅된다.
2. **고르기 화면** (`menu/picker.rs`, 화면안 1): 이름·종류·크기 칸, 종류 거르기, 이름 일부로 찾기, 개수, 폴더 드나들기. 드라이브 1·2 와 하드 1·2 에서 쓴다. 상태 파일·붙여넣기 고르기는 그대로 두었다.
   - Enter 넣기, **Ctrl+Enter 넣고 부팅**, 글자 = 찾기, Tab = 종류 줄(←→, Space), ←→ 쪽 넘기기, Backspace = 글자 지우기·위 폴더, Esc 닫기.
   - Ctrl+Enter 는 이번 부팅만 그 디스크를 먼저 읽는다. 드라이브 2·하드 2 는 넣고 다시 켜기만 한다.
   - USB 읽기는 IO 코어에 맡기고 기다리지 않는다 (`scan.rs`). 한 번 알아낸 종류는 끌 때까지 기억한다.
3. **최근 파일** (`recent.rs`): 드라이브·하드마다 8개. `INI\RECENT.INI` 에 저장하고 모든 기종이 같이 쓴다. 메뉴의 `최근 파일` 줄.
4. **넣고 빼는 움직임** (`menu/diskanim.rs`): 넣기·꺼내기·바꾸기 1.6~2.8초, 아무 키나 누르면 건너뜀. 5.25 디스크·드라이브·보관함 그림은 새로 그렸다. 하드 디스크는 움직임 없이 글로만 알린다.
5. **Ctrl 이 빠지던 것 고침** (`main.rs`): 화면 하나가 0.1초 넘게 밀리면 Ctrl+Enter 가 Enter 로, Ctrl+F3 이 F3 으로 들어갔다. 전부터 있던 문제다. USB 키보드는 이제 글자 하나마다 그때의 Ctrl·Shift 로 본다.

## 확인한 것

| 확인 | 결과 |
|---|---|
| `cargo test` a2-core·a2-shell | 111개 통과, 실패 0 |
| clippy (UEFI), 릴리스 빌드 | 경고 0, 됨 |
| 실제 이미지 판별: GS/OS 6.0.4 `.po` 들, `PRODOS.po`, `GSOS.po`, `PRODOS20.HDV` | ProDOS |
| 실제 이미지 판별: `X86A2TEST.DSK`, Karateka (자체 형식) | `-` |
| 가상 PC //e Enhanced: 목록·찾기·거르기·폴더(한글 이름 포함), Ctrl+Enter 로 순서가 틀린 `.dsk` 부팅, 꺼내기, 최근 파일 | 됨 |
| 가상 PC IIgs: 찾기, 플로피 Ctrl+Enter 부팅, 꺼내기 | 됨 |
| 가상 PC IIgs: 플로피를 넣은 채 `GSOS.po` 에 Ctrl+Enter | GS/OS 데스크톱까지 뜸 |
| 가상 PC ][+: 데이터 디스크를 넣은 채 하드에 Ctrl+Enter → 하드 부팅, 이어 Ctrl+F12 → 플로피 부팅 | 됨 |
| 가상 PC ][+: 바꾸기 움직임, 전원 리셋 뒤 디스크·최근 파일 그대로 | 됨 |
| 가상 PC //e Enhanced: 드라이브 2·하드 2 넣기와 꺼내기, `최근 파일` 줄로 넣기 | 됨 |
| 가상 PC IIgs: `다음 디스크`, 새 디스크를 만들어 넣기 (목록에 DOS 로 나옴) | 됨 |

마지막 고침(5번) 뒤에 다시 돌린 가상 PC 시험은 IIgs 하드 부팅, ][+ 하드·플로피 부팅, 그리고 표의 맨 아래 두 줄이다. 나머지는 그 직전 빌드로 본 것이다.

## 확인 못 한 것

- **실기.** 가상 PC 에서만 봤다.
- **진짜 DOS 3.3 · Pascal · CP/M 디스크.** 이 PC 에 없어서 만든 이미지로만 시험했다.
- 목록을 읽는 동안 화면이 안 끊기는지는 시간을 재지 않았다.
- PS/2 자판(노트북 내장 등)에는 5번을 고치지 않았다. 화면이 크게 밀리면 Ctrl 이 빠질 수 있다.

## 안 되는 것·정한 것

- 찾기는 지금 폴더 안에서만 한다.
- 한 폴더 2000개, 경로 120바이트까지. 넘는 것은 "못 보인 것" 개수로 알린다.
- 알아낸 종류는 USB 에 저장하지 않는다 (켤 때마다 다시 읽음).
- 3.5 디스크 그림과 테이프 창은 없다.

## 고친 파일 (`crates\`)

- 새 파일: `a2-shell/src/` 의 `disktype.rs`, `recent.rs`, `scan.rs`, `menu/picker.rs`, `menu/diskanim.rs`
- a2-shell: `lib.rs`, `disklist.rs`, `config.rs`, `keys.rs`, `files.rs`, `disks.rs`, `harddisk.rs`, `store.rs`, `menu.rs`, `main.rs`
- a2-core: `nib.rs` (`DOS_SKEW` 공개), `machine.rs`·`iigs.rs` (`floppy_first`)

## 합칠 때 조심할 것

1. **settings 세션과 `floppy_first`:** `machine.rs`·`iigs.rs` 의 이름과 줄을 똑같이 맞췄으니 한 번만 넣는다. `main.rs` 의 `boot_floppy.take().unwrap_or(true)` 는 **`unwrap_or(cfg.floppy_first)`** 로 바꿔야 한다. 안 바꾸면 전원을 다시 켤 때 그 설정이 무시된다.
2. **drive35 세션:** 고르기 화면은 `disklist::usable` 로 파일을 거른다. 3.5 이미지는 거기에 더한다.
3. **설정·상태 파일의 디스크 이름**에 하위 폴더(`GAMES/a.dsk`)가 들어갈 수 있다. 예전 파일은 그대로 읽는다. `..` 는 거절한다.
4. **시험 하나의 기대값을 바꿨다:** `config.rs` 에서 `DISKS\sub\a.dsk` 가 전에는 거절(None)이었고 지금은 `sub/a.dsk` 다.
5. `menu.rs`: 메뉴 깊이 `DEPTH` 는 4. 고르기·움직임이 메뉴 자리를 빌리는 `lend()`/`overlay` 가 생겼다. 다섯 칸 배치는 그대로다.
6. `main.rs` 의 USB 자판 읽기 고리(5번)는 다른 세션 것과 합칠 때 빠지지 않게 한다.
