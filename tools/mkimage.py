#!/usr/bin/env python3
# 만든이: KimTaeWoo
# 도와준이: Lee.J.H
"""mkimage.py - X86APPLEII 부팅 USB 이미지 조립 (설계서 §2.1, X86MSX mkimage.py 기준)

배치
  LBA 0          MBR: FAT32 파티션 표만 (2.9.9: 레거시 BIOS 부팅 코드 없앰, UEFI 전용)
  LBA 2048~      FAT32 파티션 "X86APPLE2"                <- Windows에서 보임
                   \\EFI\\BOOT\\BOOTX64.EFI                UEFI 부팅용 (x86_64)
                   \\INI\\  \\SystemROMS\\  \\DISKS\\  \\HARDDISK\\  \\STATES\\  \\SCREENSHOTS\\  \\Icons\\
                   \\읽어보기.TXT

사용법: mkimage.py out.img --efi BOOTX64.EFI [--roms DIR] [--disks DIR]
  --roms DIR   DIR의 파일을 \\SystemROMS에 넣는다 (본인 ROM, 배포 이미지에는 넣지 않음)
  --disks DIR  DIR의 파일을 \\DISKS에 넣는다
"""
import os, struct, subprocess, sys, tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
IMAGE_MIB = 64
PART_LBA = 2048

README = """X86APPLEII - Apple II 에뮬레이터 부팅 USB
==========================================
만든이: KimTaeWoo
도와준이: Lee.J.H

이 USB로 PC를 켜면 X86APPLEII가 시작됩니다 (Windows 등 OS 없이 바로).
  UEFI 부팅만: EFI\\BOOT\\BOOTX64.EFI (펌웨어 설정에서 Secure Boot 끄기)
  2.9.9부터 레거시(BIOS/CSM) 부팅은 없앴습니다. 펌웨어를 UEFI 모드로 두세요.

폴더
  SystemROMS\\   Apple II 시스템 ROM (본인 기기의 ROM을 넣는 곳, 배포하지 마세요)
                 (2.2: 파일 이름이 아니라 내용으로 기종·판을 알아냄. F11 → 구성 → 기기 구성의 CPU · ROM 판 탭)
                 ][    처음 모니터: APPLE2.ROM·APPLE2O.ROM (12 KB) 또는 341-0001~0003 + 341-0004 칩, 341-0016 (Programmer's Aid)
                       자동 시작 모니터: APPLE2A.ROM 또는 341-0001~0003 + 341-0020 칩
                 ][+   APPLE2P.ROM / APPLE.ROM / APPLE2.ROM (12~20 KB) 또는 341-0011~0020 칩 6개, DISK2.ROM / 341-0027 (256 바이트)
                 //e   원판: APPLE2E.ROM·APPLE2EU.ROM (16·32 KB) 또는 342-0135-A + 342-0134-A, 글자 342-0133-A
                       Enhanced: APPLE2E.ROM·APPLE2EE.ROM 또는 342-0304-A + 342-0303-A, 글자 342-0265-A
                 //c   APPLE2C.ROM·APPLE2CO.ROM·APPLE2C_ROM0/3/4.ROM, 342-0272-A (ROM 255 16 KB / ROM 0·3·4 32 KB)
  INI\\          기종 설정: APPLE2 / APPLE2P / APPLE2E / APPLE2EE / APPLE2C\\machine.ini (F11 → 구성 → 기종, 기기 구성)
  DISKS\\        5.25인치 디스크 이미지 (.dsk .do .po .nib .woz)
  HARDDISK\\     ProDOS 하드 디스크 이미지 (.hdv .po .2mg)
  STATES\\       상태 저장
  SCREENSHOTS\\  화면 저장
  Icons\\        메뉴·상태 칩·파일 선택 아이콘 (같은 이름 PNG로 바꿔 쓸 수 있음, Icons\\README.txt)

키
  F11 메뉴 (파일 · Apple // · 화면·소리 · 구성 · 도움말), 닫을 때까지 그대로
  F1 디스크 메뉴 (드라이브·하드 디스크, 새 디스크), F3 / F4 드라이브 1 / 2 폴더 (Shift = 꺼냄), Ctrl+F3 / Ctrl+F4 하드 디스크 1 / 2
  Ctrl+F6 진단 키트 (키보드 · 마우스 · 소리 · 장치)
  F9 무음, Ctrl+↑/↓ 음량
  F12 리셋 (Ctrl+Reset), Ctrl+F12 전원 다시 켜기, Ctrl+Alt+Del PC 재부팅
  F2 속도, F5 모니터, Shift+F5 스캔라인, F6 표시(기종 배지·드라이브 아이콘) 켜기/끄기, F10 조이스틱, Pause 멈춤, F7/F8 상태 불러오기/저장
  마우스: Apple II 안에서만 (마우스 카드 · //c · 조이스틱 = 마우스). 메뉴 · 창은 키보드로 (2.9.9)
"""


def chs(lba):
    spt, heads = 63, 255
    c = lba // (spt * heads)
    if c > 1023:
        return bytes([0xFE, 0xFF, 0xFF])
    h = (lba // spt) % heads
    s = lba % spt + 1
    return bytes([h, s | ((c >> 2) & 0xC0), c & 0xFF])


def opt(argv, name):
    if name in argv:
        i = argv.index(name)
        v = argv[i + 1]
        del argv[i:i + 2]
        return v
    return None


def main():
    argv = sys.argv[1:]
    efi = opt(argv, '--efi')
    roms = opt(argv, '--roms')
    disks = opt(argv, '--disks')
    if len(argv) != 1 or not efi:
        sys.exit(__doc__)
    out, = argv
    head = bytearray(512)                                          # 2.9.9: 부팅 코드 없는 MBR (파티션 표 + 55AA)
    head[510:512] = b'\x55\xaa'

    total = IMAGE_MIB * 2048
    part_sectors = total - PART_LBA
    entry = bytes([0x80]) + chs(PART_LBA) + bytes([0x0C]) + chs(total - 1) + struct.pack('<II', PART_LBA, part_sectors)
    head[0x1BE:0x1CE] = entry
    head[0x1CE:0x1FE] = b'\0' * 48

    env = dict(os.environ, MTOOLS_SKIP_CHECK='1')
    with tempfile.TemporaryDirectory() as tmp:
        part = os.path.join(tmp, 'part.img')
        with open(part, 'wb') as f:
            f.truncate(part_sectors * 512)
        subprocess.run(['mkfs.fat', '-F', '32', '-s', '1', '-S', '512', '-h', str(PART_LBA), '-n', 'X86APPLE2', part],
                       check=True, stdout=subprocess.DEVNULL)

        def mt(*a):
            subprocess.run(a, check=True, env=env, stdout=subprocess.DEVNULL)

        if efi:
            mt('mmd', '-i', part, '::/EFI')
            mt('mmd', '-i', part, '::/EFI/BOOT')
            mt('mcopy', '-i', part, efi, '::/EFI/BOOT/BOOTX64.EFI')
        for d in ['INI', 'SystemROMS', 'DISKS', 'HARDDISK', 'STATES', 'SCREENSHOTS', 'PRINTER', 'TESTS']:
            mt('mmd', '-i', part, '::/' + d)
        dt = os.path.join(ROOT, 'tests', 'data', '6502_functional_test.bin')   # 0.2: 실기 CPU 자체 시험 (Klaus Dormann, GPL-3)
        if os.path.exists(dt):
            mt('mcopy', '-i', part, dt, '::/TESTS/6502TEST.BIN')
        mdir = os.path.join(ROOT, 'ini')
        for m in sorted(os.listdir(mdir)) if os.path.isdir(mdir) else []:
            mt('mmd', '-i', part, '::/INI/' + m)
            for f in sorted(os.listdir(os.path.join(mdir, m))):
                mt('mcopy', '-i', part, os.path.join(mdir, m, f), '::/INI/' + m + '/' + f)
        for src, dst in ((roms, 'SystemROMS'), (disks, 'DISKS')):
            for f in sorted(os.listdir(src)) if src and os.path.isdir(src) else []:
                mt('mcopy', '-i', part, os.path.join(src, f), '::/' + dst + '/' + f)
        mt('mmd', '-i', part, '::/Icons')                              # 0.5.1: 아이콘 (X86MSX와 같은 \Icons 폴더, 바꿔 쓸 수 있음)
        idir = os.path.join(ROOT, 'assets', 'icons')
        for f in sorted(os.listdir(idir)) if os.path.isdir(idir) else []:
            mt('mcopy', '-i', part, os.path.join(idir, f), '::/Icons/' + f)
        ir = os.path.join(tmp, 'icons_readme.txt')
        with open(ir, 'wb') as f:
            f.write(open(os.path.join(ROOT, 'assets', 'icons_readme.txt'), encoding='utf-8').read().replace('\n', '\r\n').encode('utf-8-sig'))
        mt('mcopy', '-i', part, ir, '::/Icons/README.txt')
        lic = os.path.join(ROOT, 'third_party', 'galmuri', 'LICENSE.txt')
        if os.path.exists(lic):
            mt('mcopy', '-i', part, lic, '::/LICENSE-Galmuri-font.txt')
        def crlf(srcp, dst):                                           # 2.8.7: 라이선스 (윈도 메모장에서 읽히게 CRLF)
            tf = os.path.join(tmp, 'lic.tmp')
            with open(tf, 'wb') as f:
                f.write(open(srcp, encoding='utf-8').read().replace('\r\n', '\n').replace('\n', '\r\n').encode('utf-8'))
            mt('mcopy', '-o', '-i', part, tf, dst)
        if os.path.exists(os.path.join(ROOT, 'LICENSE.TXT')):
            crlf(os.path.join(ROOT, 'LICENSE.TXT'), '::/LICENSE.TXT')
            crlf(os.path.join(ROOT, '라이선스.txt'), '::/라이선스.txt')
            mt('mmd', '-i', part, '::/LICENSES')
            for f in sorted(os.listdir(os.path.join(ROOT, 'LICENSES'))):
                crlf(os.path.join(ROOT, 'LICENSES', f), '::/LICENSES/' + f)
        nt = os.path.join(ROOT, 'third_party', 'NOTICE.txt')          # 0.6: 열린 소스 고지 (GPL v2+)
        if os.path.exists(nt):
            nf = os.path.join(tmp, 'notice.txt')
            with open(nf, 'wb') as f:
                f.write(open(nt, encoding='utf-8').read().replace('\n', '\r\n').encode('utf-8-sig'))
            mt('mcopy', '-i', part, nf, '::/NOTICE.TXT')
        rd = os.path.join(tmp, 'readme.txt')
        with open(rd, 'wb') as f:
            f.write(README.replace('\n', '\r\n').encode('utf-8-sig'))
        mt('mcopy', '-i', part, rd, '::/읽어보기.TXT')
        listing = subprocess.run(['mdir', '-i', part, '-/', '::/'], env=env, capture_output=True, text=True).stdout
        part_data = open(part, 'rb').read()

    img = bytes(head) + b'\0' * (PART_LBA * 512 - len(head)) + part_data
    assert len(img) == total * 512
    open(out, 'wb').write(img)
    print('%s: %d MiB, UEFI only, FAT32 partition at LBA %d' % (out, IMAGE_MIB, PART_LBA))
    for line in listing.splitlines():
        t = line.strip()
        if t and not t.startswith('.') and ('BIN' in t or 'EFI' in t or 'TXT' in t or '<DIR>' in t):
            print('  ' + t)


main()
