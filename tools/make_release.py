# made in Kim.T.W. 수정일 : 2026-12-29
"""버전 폴더를 만든다: `x86appleii-r v<큰>.<작은>.0\\v<버전>\\{개발자용, 사용자용, 개인판}`.

    python -X utf8 tools\\make_release.py [--reissue 첫판]
    python -X utf8 tools\\make_release.py --dev      개발자용만 (마스터님 2026-12-28: 개발자용 릴리즈는 폴더와 USB 에만)

구성은 X86MSX 방식: 전체파일 = USB 루트에 복사할 것 전부, USB추가파일 = 거기서 루트의 라이선스 글만 뺀 것,
img = 같은 내용의 부팅 USB 이미지(WSL 의 mkfs.vfat·mtools), 개인판 = 사용자용 전체파일 + Apple ROM.
ROM 은 `시험USB`(tools\\make_usb.ps1 로 먼저 만든다)에서 가져온다. 개인판은 올리지 않는다.
사용자용·개발자용에는 ROM·디스크를 넣지 않으며, 끝에 그런 내용이 섞였는지 검사한다.
이미 있는 판 폴더는 덮어쓰지 않는다. 같은 번호를 다시 낼 때는 --reissue 로 앞의 것을 `v<판>_<접미사>` 로 남긴다.
"""
import datetime
import hashlib
import pathlib
import re
import shutil
import subprocess
import sys
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
EFI = ROOT / 'target/x86_64-unknown-uefi/release/x86apple2.efi'
PERSONAL = ROOT / '시험USB'
NAME = 'x86appleii-r'


def version():
    text = (ROOT / 'Cargo.toml').read_text(encoding='utf-8')
    return re.search(r'\[workspace\.package\]\s*version = "([^"]+)"', text).group(1)


def build(diag):
    cmd = ['cargo', 'build', '--release', '--offline', '-p', 'a2-shell', '--bin', 'x86apple2',
           '--target', 'x86_64-unknown-uefi']
    if diag:
        cmd += ['--features', 'diag']
    subprocess.run(cmd, cwd=ROOT, check=True)
    return EFI.read_bytes()


def sha(data):
    return hashlib.sha256(data).hexdigest().upper()


def tree(base, prefix):
    """`base` 아래의 파일을 (묶음 속 이름, 내용) 으로"""
    return [(f'{prefix}{p.relative_to(base).as_posix()}', p.read_bytes())
            for p in sorted(base.rglob('*')) if p.is_file() and '__pycache__' not in p.parts]


def placeholders():
    """파일이 없어도 폴더가 생기게 하는 안내 파일들"""
    machines = ('Apple II', 'Apple II+', 'Apple IIe', 'Apple IIe Enhanced', 'Apple IIc', 'Apple IIc Plus',
                'Apple IIgs', 'Laser 128', 'Laser 128EX', 'Laser 128EX2')
    states = ('APPLE2P', 'APPLE2', 'APPLE2E', 'APPLE2EE', 'APPLE2C', 'APPLE2CP', 'APPLE2GS',
              'LASER128', 'LASER128EX', 'LASER128EX2')
    folders = [('SystemROMS', 'Apple ROM을 이 폴더에 넣습니다.'),
               ('SystemROMS/Common', '여러 기종이 같이 쓰는 ROM을 이 폴더에 넣습니다.')]
    folders += [(f'SystemROMS/{m}', f'{m} ROM을 이 폴더에 넣습니다.') for m in machines]
    folders += [('Storage Device/DISK', '디스크 이미지를 이 폴더에 넣습니다.'),
                ('Storage Device/HARDDISK', '하드 디스크 이미지를 이 폴더에 넣습니다.'),
                ('Storage Device/CAS', '카세트 테이프를 이 폴더에 넣습니다.'),
                ('Storage Device/VMFolder', '가상 하드로 쓸 폴더를 이 안에 만듭니다.'),
                ('Storage Device/MYSET', '내 구성이 여기에 저장됩니다.'),
                ('TEXT', '붙여넣을 글을 이 폴더에 넣습니다.'),
                ('SCREENSHOTS', '화면 사진이 여기에 저장됩니다.'),
                ('Video', '녹화한 영상이 여기에 저장됩니다.'),
                ('PRINTER', '프린터 출력이 여기에 저장됩니다.'),
                ('MidiSound/SoundFont', 'SoundFont를 이 폴더에 넣습니다.'),
                ('LOG', '로그가 여기에 남습니다.')]
    folders += [(f'STATES/{s}', '상태 저장 파일이 여기에 생깁니다.') for s in states]
    return [(f'{f}/여기에_넣기.txt', f'{what}\r\n'.encode('utf-8-sig')) for f, what in folders]


def pack(path, files):
    with zipfile.ZipFile(path, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for name, data in files:
            z.writestr(name, data)


def wsl_path(p):
    p = p.resolve()
    return f'/mnt/{p.drive[0].lower()}{p.as_posix()[2:]}'


def wsl(*args):
    subprocess.run(['wsl', '-e', *args], check=True, stdout=subprocess.DEVNULL)


def image(files, name, work):
    """`files` 를 담은 FAT32 부팅 이미지를 만들어 내용을 돌려준다"""
    stage, img = work / 'tree', work / name
    shutil.rmtree(work, ignore_errors=True)
    for rel, data in files:
        (stage / rel).parent.mkdir(parents=True, exist_ok=True)
        (stage / rel).write_bytes(data)
    wsl('/usr/sbin/mkfs.vfat', '-F', '32', '-n', 'X86APPLE', '-C', wsl_path(img), str(IMG_KIB))
    for p in sorted(stage.iterdir()):
        wsl('mcopy', '-s', '-i', wsl_path(img), wsl_path(p), '::/')
    data = img.read_bytes()
    shutil.rmtree(work)
    return data


def changes():
    text = (ROOT / 'docs/판기록.md').read_text(encoding='utf-8')
    blocks = re.split(r'(?m)^## ', text)[1:]
    return '\n'.join(f'{b.splitlines()[0]} 에서 달라진 것\n' + ''.join(f'  {x}\n' for x in b.splitlines()[1:] if x)
                     for b in blocks)


def source_files():
    files = []
    for name in ('Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', 'LICENSE.txt', 'THIRD-PARTY-NOTICES.txt',
                 '읽어주세요.md', '드라이버_공용.md', '시험USB_확인표.md'):
        if (ROOT / name).is_file():
            files.append((name, (ROOT / name).read_bytes()))
    for name in ('.cargo', 'crates', 'docs', 'drivers', 'tools', 'usb', 'vendor'):
        if (ROOT / name).is_dir():
            files += tree(ROOT / name, f'{name}/')
    return files


USER_README = """X86APPLEII R{v} - {day}
=====================================================

구성 (전체파일 zip 을 푼 것 = USB 루트에 복사할 것 전부)
  EFI\\BOOT\\BOOTX64.EFI     본체 (제품판)
  DRV\\                     장치 드라이버 블록과 무선랜 펌웨어
  SystemROMS\\              Apple ROM 을 넣는 폴더 (ROM 은 들어 있지 않습니다)
  Storage Device\\DISK\\       5.25·3.5 디스크 이미지를 넣는 폴더
  Storage Device\\HARDDISK\\   하드 디스크 이미지를 넣는 폴더
  Storage Device\\CAS\\        카세트 테이프(.WAV) 폴더
  TEXT\\                    붙여넣을 글을 넣는 폴더
  LICENSES\\                글꼴 라이선스
  Icons\\                   MIDI 전면창(F9) 그림
  MidiSound\\               MIDI 음원 롬·SoundFont 를 넣는 폴더 (비어 있습니다)

쓰는 법
  1. 남는 USB 메모리(FAT32) 루트에 복사합니다.
  2. 가진 ROM 을 SystemROMS\\ 의 기종 폴더에 둡니다 (Apple II, Apple II+, Apple IIe,
     Apple IIe Enhanced, Apple IIc, Apple IIc Plus, Apple IIgs, Laser 128, Laser 128EX,
     Laser 128EX2). 여러 기종이 같이 쓰는 것(341-*.bin, 342-0265, VIDEX*, LASER128_VIDEO)은
     Common 폴더. 폴더 없이 SystemROMS\\ 바로 아래에 두어도 읽습니다.
       APPLE2O.ROM, 341-0036.bin                  Apple ][ (Integer BASIC)
       APPLE2P.ROM, 341-0036.bin                  Apple ][+
       APPLE2E.ROM / APPLE2EU.ROM, 342-*.bin      //e, //e Enhanced
       APPLE2C.ROM                                //c
       APPLE2GS.ROM (ROM 01, 128 KB)              IIgs
      VIDEX.ROM, VIDEXCHR.ROM                    ][+ 80칸 카드 (있으면)
     Apple ROM 이 없으면 Apple ][+ 는 자체 대체 ROM 으로 켜집니다.
  3. UEFI(CSM 끔, Secure Boot 끔, x86-64) PC 에서 USB 로 부팅합니다.
  4. 메뉴는 F10 입니다.

{changes}"""

PERSONAL_README = """{v} ({day}) - {summary}. EFI 는 사용자용과 같은 파일 (SHA-256 앞 {short}). 올리지 말 것. 아래는 앞 글.
"""

PERSONAL_BASE = """나의 개인판 전체파일 - X86APPLEII R
남에게 주거나 GitHub·릴리스에 올리지 말 것 (Apple ROM 이 들어 있음).
바탕: 사용자용 전체파일 (USB 루트에 복사할 것 전부). 더한 것: SystemROMS\\ 의 Apple ROM.
넣지 않은 것: 시험판, 디스크, 로그, PC 별 기억 파일.
"""
IMG_KIB = 131072


def release_dev(out, v, day, stamp, diag):
    """개발자용 폴더만 만든다 (사용자용·개인판은 전체 릴리즈 때)"""
    dev = out / '개발자용'
    dev.mkdir(parents=True)
    usb = tree(ROOT / 'usb/DRV', 'DRV/') + tree(PERSONAL / 'LICENSES', 'LICENSES/') + tree(PERSONAL / 'Icons', 'Icons/') + placeholders()
    root_texts = [(n, (ROOT / n).read_bytes()) for n in ('LICENSE.txt', 'THIRD-PARTY-NOTICES.txt')]
    (dev / 'BOOTX64.EFI').write_bytes(diag)
    (dev / 'EFI_정보.txt').write_text(
        f'시험판 BOOTX64.EFI {len(diag)} 바이트 (--features diag)\nSHA-256 {sha(diag)}\nX86APPLEII R{v} ({day})\n실기 부팅은 아직 확인하지 않음\n', encoding='utf-8-sig')
    extra = [('EFI/BOOT/BOOTX64.EFI', diag)] + usb
    pack(dev / f'{NAME}_v{v}_시험판_전체파일_{stamp}.zip', extra + root_texts)
    pack(dev / f'{NAME}_v{v}_시험판_USB추가파일_{stamp}.zip', extra)
    pack(dev / f'{NAME}_src_v{v}_{stamp}.zip', source_files())
    shutil.copy2(ROOT / 'docs/설계서.md', dev / f'{NAME}_설계서_v{v}_{stamp}.md')
    shutil.copy2(ROOT / 'docs/X86APPLEII 인계문서.md', dev / f'{NAME}_인계_v{v}_{stamp}.md')
    private = ('SystemROMS', 'Storage Device', 'DISKS', 'HARDDISK', 'TAPES', 'MidiSound')
    secret = {sha(data) for folder in private if (PERSONAL / folder).is_dir() for _, data in tree(PERSONAL / folder, '')}
    for p in dev.glob('*.zip'):
        with zipfile.ZipFile(p) as z:
            for n in z.namelist():
                if n.endswith('여기에_넣기.txt'):
                    continue
                if sha(z.read(n)) in secret or n.startswith(tuple(f'{f}/' for f in private)):
                    sys.exit(f'저작물이 섞였습니다: {p.name} : {n}')
    print(f'{dev}')
    print(f'시험판 {sha(diag)[:16]}  저작물 검사 통과')


def main():
    v = version()
    major, minor, _ = v.split('.')
    day = datetime.date.today().isoformat()
    stamp = day.replace('-', '')
    series = ROOT / f'{NAME} v{major}.{minor}.0'
    out = series / f'v{v}'
    reissue = sys.argv[2] if len(sys.argv) == 3 and sys.argv[1] == '--reissue' else None
    dev_only = sys.argv[1:] == ['--dev']
    add = sys.argv[1:] == ['--add']  # 개발자용만 먼저 낸 판에 사용자용·개인판을 더한다 (전체 릴리즈)
    if out.exists() and not add:
        if not reissue:
            sys.exit(f'이미 있습니다: {out} (판 번호를 올리거나 --reissue <접미사>)')
        kept = series / f'v{v}_{reissue}'
        if kept.exists():
            sys.exit(f'이미 있습니다: {kept}')
    if not (PERSONAL / 'EFI/BOOT/BOOTX64.EFI').is_file():
        sys.exit('시험USB 가 없습니다. tools\\make_usb.ps1 을 먼저 돌리세요')

    log = changes()  # 빌드 전에 글부터 읽어 둔다
    diag = build(True)
    product = build(False)  # 마지막에 빌드해 target 에는 제품판이 남는다
    if dev_only:
        return release_dev(out, v, day, stamp, diag)
    if out.exists() and not add:
        out.rename(series / f'v{v}_{reissue}')
    dev, user, mine = (out / n for n in ('개발자용', '사용자용', '개인판'))
    for d in ((user,) if add else (dev, user)):
        d.mkdir(parents=True)

    # 올려도 되는 USB 파일: 드라이버, 라이선스, 시험 글, 빈 폴더 안내
    usb = tree(ROOT / 'usb/DRV', 'DRV/') + tree(PERSONAL / 'LICENSES', 'LICENSES/')
    root_texts = [(n, (ROOT / n).read_bytes()) for n in ('LICENSE.txt', 'THIRD-PARTY-NOTICES.txt')]
    # 전면창 그림(자체 그림)은 넣고, 음원 롬 폴더는 빈 안내만 (X86MSX 공개판과 같음)
    usb += tree(PERSONAL / 'Icons', 'Icons/')
    for p in sorted((PERSONAL / 'MidiSound').iterdir()):
        if p.is_dir():
            usb.append((f'MidiSound/{p.name}/여기에_넣기.txt', '음원 롬·SoundFont 를 이 폴더에 넣습니다.\r\n'.encode('utf-8-sig')))
    have = {n for n, _ in usb}
    usb += [x for x in placeholders() if x[0] not in have]

    for d, efi, tag, info in (
        (user, product, '', f'제품판 BOOTX64.EFI {len(product)} 바이트'),
        (dev, diag, '_시험판', f'시험판 BOOTX64.EFI {len(diag)} 바이트 (--features diag)'),
    ):
        if add and d == dev:
            continue
        (d / 'BOOTX64.EFI').write_bytes(efi)
        (d / 'EFI_정보.txt').write_text(
            f'{info}\nSHA-256 {sha(efi)}\nX86APPLEII R{v} ({day})\n실기 부팅은 아직 확인하지 않음\n', encoding='utf-8-sig')
        extra = [('EFI/BOOT/BOOTX64.EFI', efi)] + usb
        pack(d / f'{NAME}_v{v}{tag}_전체파일_{stamp}.zip', extra + root_texts)
        pack(d / f'{NAME}_v{v}{tag}_USB추가파일_{stamp}.zip', extra)
        img = f'{NAME}_v{v}{tag}.img'
        pack(d / f'{NAME}_v{v}{tag}.img_{stamp}.zip', [(img, image(extra + root_texts, img, ROOT / 'target/release-img'))])

    readme = USER_README.format(v=v, day=day, changes=log)
    (user / '읽어주세요.txt').write_text(readme, encoding='utf-8-sig')
    for name in ('LICENSE.txt', 'THIRD-PARTY-NOTICES.txt'):
        if (ROOT / name).is_file():
            shutil.copy2(ROOT / name, user / name)
    for p in (PERSONAL / 'LICENSES').glob('*'):
        shutil.copy2(p, user / p.name)

    if not add:
        pack(dev / f'{NAME}_src_v{v}_{stamp}.zip', source_files())
        shutil.copy2(ROOT / 'docs/설계서.md', dev / f'{NAME}_설계서_v{v}_{stamp}.md')
        shutil.copy2(ROOT / 'docs/X86APPLEII 인계문서.md', dev / f'{NAME}_인계_v{v}_{stamp}.md')

    roms = tree(PERSONAL / 'SystemROMS', 'SystemROMS/') + tree(PERSONAL / 'MidiSound', 'MidiSound/')
    for rel, data in [('EFI/BOOT/BOOTX64.EFI', product)] + usb + root_texts + roms:
        (mine / rel).parent.mkdir(parents=True, exist_ok=True)
        (mine / rel).write_bytes(data)
    (mine / '읽어주세요.txt').write_text(readme, encoding='utf-8-sig')
    # 앞 판의 글이 있으면 그 위에 한 줄을 덧붙인다
    older = sorted((p for p in ROOT.glob(f'{NAME} v*/v*/개인판/나의개인판_읽어주세요.txt') if p.parent != mine),
                   key=lambda p: p.stat().st_mtime)
    before = older[-1].read_text(encoding='utf-8-sig') if older else PERSONAL_BASE
    if PERSONAL_BASE.splitlines()[0] not in before:
        before = PERSONAL_BASE
    summary = log.splitlines()[1].strip().lstrip('- ')
    (mine / '나의개인판_읽어주세요.txt').write_text(
        PERSONAL_README.format(v=v, day=day, summary=summary, short=sha(product)[:16]) + before, encoding='utf-8-sig')

    # 저작물이 섞였는지: 개인판의 ROM·디스크와 같은 내용이 올릴 판에 있으면 안 된다
    # 저작물이 들어갈 수 있는 폴더 (옛 폴더 이름도 계속 막는다)
    private = ('SystemROMS', 'Storage Device', 'DISKS', 'HARDDISK', 'TAPES', 'MidiSound')
    secret = {sha(data) for folder in private if (PERSONAL / folder).is_dir()
              for _, data in tree(PERSONAL / folder, '')}
    checked = 0
    for d in (dev, user):
        for p in d.rglob('*'):
            if not p.is_file():
                continue
            if p.suffix == '.zip':
                with zipfile.ZipFile(p) as z:
                    contents = [(n, z.read(n)) for n in z.namelist()]
                    if any(n.startswith(tuple(f'{f}/' for f in private)) and not n.endswith('여기에_넣기.txt')
                           for n, _ in contents):
                        sys.exit(f'ROM·디스크 폴더에 파일이 있습니다: {p.name} - {out} 를 올리지 마세요')
            else:
                contents = [(p.name, p.read_bytes())]
            for name, data in contents:
                checked += 1
                if sha(data) in secret:
                    sys.exit(f'저작물이 섞였습니다: {p.name} : {name} - {out} 를 올리지 마세요')

    print(f'{out}')
    print(f'제품판 {sha(product)[:16]}  시험판 {sha(diag)[:16]}  저작물 검사 {checked} 개 통과')


if __name__ == '__main__':
    main()
