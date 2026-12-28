# made in Kim.T.W. 수정일 : 2026-12-27
"""C판과 Rust판 Apple ][+ 를 같은 입력으로 돌려 화면(PPM)·소리(WAV)·글자 화면을 대조한다 (Windows 에서, C 쪽은 WSL).
  python -I tools/a2_compare/run.py [--zip C판_소스_zip] [--rom APPLE2P.ROM] [--char 341-0036.bin] [--out 폴더]
ROM 은 Apple 저작물이라 저장소에 넣지 않는다. 없으면 대체 ROM 만 시험한다.
"""
import argparse, pathlib, shutil, subprocess, sys, tempfile, zipfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import mkprodos

ROOT = pathlib.Path(__file__).resolve().parents[2]
UP = ROOT.parent

ap = argparse.ArgumentParser()
ap.add_argument('--zip', default=str(UP / 'X86APPLEII 2.9.11' / 'X86APPLEII_src_v2.9.11.zip'))
ap.add_argument('--rom', default=str(UP / 'X86APPLEII 0.6.0' / 'SystemROMS' / 'APPLE2P.ROM'))
ap.add_argument('--char', default=str(UP / 'X86APPLEII 2.2.1' / 'SystemROMS' / '341-0036.bin'))
ap.add_argument('--out', default='')
ap.add_argument('--disk-rom', default=str(UP / 'X86APPLEII 2.2.1' / 'SystemROMS' / '341-0027.bin'))
ap.add_argument('--hdv', default=str(UP / 'X86APPLEII 0.9.0' / 'HARDDISK' / 'PRODOS20.HDV'))
ap.add_argument('--test-dsk', default=str(UP / 'X86APPLEII 0.6.0' / 'DISKS' / 'X86A2TEST.DSK'))
ap.add_argument('--game', default=str(next(iter((UP / 'X86APPLEII 2.9.1').glob('Karateka*/Kara*.dsk')), '')))
ap.add_argument('--iie-roms', default=str(UP / 'X86APPLEII 2.2.1' / 'SystemROMS'))
ap.add_argument('--iic-old-rom', default=str(UP / 'Appleii romS' / 'apple2co.rom'))
ap.add_argument('--iic-dir', default=str(UP / 'Appleii romS' / 'apple2c'), help='//c 의 다른 판 ROM (MAME 묶음 이름)')
ap.add_argument('--only', default='', help='c = //c 장면만')
A = ap.parse_args()

BASIC = r'HOME:INVERSE:PRINT "INVERSE":FLASH:PRINT "FLASH":NORMAL:PRINT "abc 123 !?#":FOR I=1 TO 5:PRINT I*I;" ";:NEXT:PRINT\n'
LORES = r'GR:FOR C=0 TO 15:COLOR=C:VLIN 0,39 AT C*2:HLIN 0,39 AT C:NEXT\n'
HIRES = r'HGR:FOR C=0 TO 7:HCOLOR=C:HPLOT 0,C*18 TO 279,C*18+17:HPLOT C*30,0 TO 279-C*30,159:NEXT\n'
PAGE2 = r'HGR2:HCOLOR=3:HPLOT 0,0 TO 279,191:HPLOT 279,0 TO 0,191\n'
BELL = r'FOR I=1 TO 4:PRINT CHR$(7):NEXT\n'
# Language Card: ROM 을 RAM 에 복사하고 읽어 본다
LC = r'CALL -151\nC081 C081\nD000<D000.FFFFM\nC083 C083\nD000:EA 12 34\nD000.D003\nC082\nD000.D003\nC080\nD000.D003\n'
SCENES = [
    ('boot', 120, []),
    ('text', 500, [(120, BASIC)]),
    ('lores', 600, [(120, LORES)]),
    ('hires', 900, [(120, HIRES)]),
    ('page2', 500, [(120, PAGE2)]),
    ('bell', 400, [(120, BELL)]),
    ('lc', 1200, [(120, LC)]),
    ('reset', 400, [(120, BASIC)], ['--reset', '300']),
]

# 디스크: (이름, 프레임, 치는 글, 저장 대조 여부)
SAVE = [(900, r'10 PRINT "SAVED BY PRODOS"\n20 END\nSAVE T\nNEW\nLOAD T\nLIST\nCATALOG\n')]
DISK_SCENES = [
    ('test', 600, 'test', [], False),
    ('game', 1800, 'game', [], False),
    ('game-key', 2400, 'game', [(1500, ' ')], False),
    ('po-boot', 900, 'po', [], False),
    ('po-save', 2400, 'po', SAVE, True),
    ('dsk-save', 2400, 'dsk', SAVE, True),
]

def wsl(p):
    p = pathlib.Path(p).resolve().as_posix()
    return f'/mnt/{p[0].lower()}{p[2:]}'

# //e: 80열, 소문자, 더블 LoRes·HiRes, 보조 메모리, Language Card
E80 = r'PR#3\nHOME\nPRINT "lower CASE 80 column {}|~ 0123456789"\nINVERSE:PRINT "inverse abc":FLASH:PRINT "FLASH":NORMAL\nFOR I=1 TO 20:PRINT I*I;" ";:NEXT\n'
MOUSE = r'PR#3\nPRINT CHR$(15);CHR$(27);:FOR I=64 TO 95:PRINT CHR$(I);:NEXT:PRINT CHR$(24);CHR$(14)\n'
DLORES = r'PR#3\nGR:POKE 49246,0:FOR X=0 TO 79:POKE 49237,0:COLOR=X-16*INT(X/16):VLIN 0,39 AT INT(X/2):POKE 49236,0:NEXT\n'
DHIRES = r'PR#3\nHGR:POKE 49246,0:FOR Y=0 TO 191 STEP 3:A=8192+1024*(Y-8*INT(Y/8))+128*(INT(Y/8)-8*INT(Y/64))+40*INT(Y/64):FOR X=0 TO 39 STEP 2:POKE 49237,0:POKE A+X,Y:POKE 49236,0:POKE A+X,X*3:NEXT:NEXT\n'
AUX = r'CALL -151\n300:A9 C1 8D 05 C0 8D 00 20 8D 04 C0 AD 00 20 60\n300G\nC003\n2000\nC002\n2000\n'
LCE = r'CALL -151\nC081 C081\nD000<D000.FFFFM\nC083 C083\nD000:EA 12 34\nD000.D003\nC009\nD000.D003\nC008\nD000.D003\nC082\nD000.D003\n'
E_SCENES = [('boot', 150, []), ('basic', 500, [(150, BASIC)]), ('col80', 1200, [(150, E80)]), ('mouse', 800, [(150, MOUSE)]),
            ('dlores', 2400, [(150, DLORES)]), ('dhires', 3500, [(150, DHIRES)]), ('hires', 900, [(150, HIRES)]), ('aux', 900, [(150, AUX)]),
            ('lc', 1500, [(150, LCE)]), ('reset', 600, [(150, E80)], ['--reset', '500'])]

def iie(tmp, rust, cbin, out):
    bad = total = 0
    roms = pathlib.Path(A.iie_roms)
    for model, mdir, rom, char in (('ee', 'APPLE2EE', 'APPLE2E.ROM', '342-0265-A.bin'), ('e', 'APPLE2E', 'APPLE2EU.ROM', '342-0133-A.bin')):
        if not (roms / rom).is_file() or not (roms / char).is_file():
            print(f'//e ROM 없음 ({roms / rom}) - 건너뜀')
            continue
        usb = tmp / f'usb_{model}'
        (usb / 'SystemROMS').mkdir(parents=True)
        shutil.copy(roms / rom, usb / 'SystemROMS' / rom)
        shutil.copy(roms / char, usb / 'SystemROMS' / char)
        rargs = ['--model', model, '--rom', str(roms / rom), '--char', str(roms / char)]
        disk = []
        if pathlib.Path(A.hdv).is_file():
            po = tmp / 'iie.po'
            po.write_bytes(mkprodos.build(pathlib.Path(A.hdv).read_bytes(), ['PRO.KERNEL', 'BAS.INTERP', 'HELLO']))
            disk = [('po', 2400, [(900, r'PR#3\n10 PRINT "lower"\nSAVE T\nCATALOG\n')], [], po)]
        for scene in E_SCENES + disk:
            name, frames, types = scene[:3]
            extra = scene[3] if len(scene) > 3 else []
            image = scene[4] if len(scene) > 4 else None
            t = [x for f, s in types for x in ('--type', str(f), s)]
            got = {}
            for side in ('c', 'r'):
                ppm, wav = tmp / f'{side}.ppm', tmp / f'{side}.wav'
                common = [str(frames), *t, *extra, '--text']
                if image:
                    d = tmp / f'{side}_iie.po'
                    shutil.copy(image, d)
                if side == 'c':
                    cmd = ['wsl.exe', '-e', cbin, *common, '--machine', f'0:\\INI\\{mdir}', '--usb', wsl(usb), '--ppm', wsl(ppm), '--wav', wsl(wav)]
                    cmd += ['--disk', wsl(d)] if image else []
                else:
                    cmd = [str(rust), str(frames), *rargs, *t, *extra, '--text', '--ppm', str(ppm), '--wav', str(wav)]
                    cmd += ['--disk', str(d)] if image else []
                txt = subprocess.run(cmd, check=True, capture_output=True).stdout.decode('latin-1')
                rows = [l for l in txt.splitlines() if l.startswith('|')]
                got[side] = (ppm.read_bytes(), wav.read_bytes(), rows)
                if out:
                    out.mkdir(parents=True, exist_ok=True)
                    shutil.copy(ppm, out / f'{model}_{name}_{side}.ppm')
            total += 1
            diff = [w for w, a, b in zip(('화면', '소리', '글자'), got['c'], got['r']) if a != b]
            bad += bool(diff)
            print(f'//{model:9} {name:6} {"같음" if not diff else "다름: " + ", ".join(diff)}')
    return bad, total

# //c: 내장 ROM 2뱅크, IWM, 마우스, 직렬. 디스크 없이 켜면 리셋으로 BASIC 에 간다
MOUSEC = r'10 PR#4:PRINT CHR$(1);:PR#0:POKE 768,88:POKE 769,96:CALL 768\n20 FOR I=1 TO 6000:NEXT\n30 IN#4:INPUT X,Y,S:IN#0\n40 PRINT X;",";Y;",";S\nRUN\n'
SERIAL = r'PR#1\nPRINT "TO PRINTER"\nPR#0\nPRINT "BACK"\n'
C_SCENES = [('boot', 400, []), ('basic', 700, [(300, BASIC)]), ('col80', 1400, [(300, E80)]), ('mouse', 1800, [(300, MOUSEC)], ['--mouse', '900', '37', '21', '1']),
            ('serial', 800, [(300, SERIAL)]), ('dlores', 2600, [(300, DLORES)]), ('dhires', 3500, [(300, DHIRES)]), ('aux', 1100, [(300, AUX)]), ('lc', 1700, [(300, LCE)])]

def iic(tmp, rust, cbin, out):
    bad = total = 0
    roms = pathlib.Path(A.iie_roms)
    char = roms / '342-0265-A.bin'
    more = pathlib.Path(A.iic_dir)
    for label, rom in (('c', roms / 'APPLE2C.ROM'), ('c-ff', pathlib.Path(A.iic_old_rom)), ('c-16k', more / 'a2c.128'),
                       ('c-3', more / 'apple2c3' / '342-0445-a.256'), ('c-4', more / 'apple2c4' / '3410445b.256')):
        if not rom.is_file() or not char.is_file() or not pathlib.Path(A.hdv).is_file():
            print(f'//c ROM 없음 ({rom}) - 건너뜀')
            continue
        usb = tmp / f'usb_{label}'
        (usb / 'SystemROMS').mkdir(parents=True)
        shutil.copy(rom, usb / 'SystemROMS' / 'APPLE2C.ROM')
        shutil.copy(char, usb / 'SystemROMS' / char.name)
        po = tmp / 'iic.po'
        po.write_bytes(mkprodos.build(pathlib.Path(A.hdv).read_bytes(), ['PRO.KERNEL', 'BAS.INTERP', 'HELLO']))
        dsk = tmp / 'iic.dsk'
        dsk.write_bytes(mkprodos.to_dos_order(po.read_bytes()))
        disk = [('po', 2400, [(900, r'10 PRINT "lower"\nSAVE T\nCATALOG\n')], [], po), ('dsk', 2400, [(900, r'PR#3\nSAVE T\nCATALOG\n')], [], dsk)]
        for scene in C_SCENES + disk:
            name, frames, types = scene[:3]
            extra = scene[3] if len(scene) > 3 else []
            image = scene[4] if len(scene) > 4 else None
            if image is None and name != 'boot':
                extra = ['--reset', '200', *extra]
            t = [x for f, s in types for x in ('--type', str(f), s)]
            got = {}
            for side in ('c', 'r'):
                ppm, wav = tmp / f'{side}.ppm', tmp / f'{side}.wav'
                common = [str(frames), *t, *extra, '--text']
                d = saved = None
                if image:
                    d = tmp / f'{side}_{image.name}'
                    shutil.copy(image, d)
                    saved = tmp / f'{side}_saved_{image.name}'
                    saved.unlink(missing_ok=True)
                if side == 'c':
                    cmd = ['wsl.exe', '-e', cbin, *common, '--machine', '0:\\INI\\APPLE2C', '--usb', wsl(usb), '--ppm', wsl(ppm), '--wav', wsl(wav)]
                    cmd += ['--disk', wsl(d), '--save-disk', wsl(saved)] if image else []
                else:
                    cmd = [str(rust), str(frames), '--model', 'c', '--rom', str(rom), '--char', str(char), *t, *extra, '--text', '--ppm', str(ppm), '--wav', str(wav)]
                    cmd += ['--disk', str(d), '--save-disk', str(saved)] if image else []
                txt = subprocess.run(cmd, check=True, capture_output=True).stdout.decode('latin-1')
                rows = [l for l in txt.splitlines() if l.startswith('|')]
                img = saved.read_bytes() if saved and saved.is_file() else b''
                got[side] = (ppm.read_bytes(), wav.read_bytes(), rows, img)
                if out:
                    out.mkdir(parents=True, exist_ok=True)
                    shutil.copy(ppm, out / f'{label}_{name}_{side}.ppm')
                    (out / f'{label}_{name}_{side}.txt').write_text('\n'.join(rows), encoding='latin-1')
            total += 1
            diff = [w for w, a, b in zip(('화면', '소리', '글자', '저장 디스크'), got['c'], got['r']) if a != b]
            bad += bool(diff)
            print(f'//{label:9} {name:6} {"같음" if not diff else "다름: " + ", ".join(diff)}' + (f'  (저장 {len(got["r"][3])} 바이트)' if got['r'][3] else ''), flush=True)
    return bad, total

# 하드 디스크: 부팅, 저장, CATALOG, 플로피가 있으면 플로피 먼저, PR#7
def hard(tmp, rust, cbin, out):
    bad = total = 0
    roms = pathlib.Path(A.iie_roms)
    if not pathlib.Path(A.hdv).is_file() or not (roms / 'APPLE2P.ROM').is_file():
        print('하드 이미지나 ROM 없음 - 하드 디스크 건너뜀')
        return 0, 0
    floppy = tmp / 'hd_floppy.po'
    floppy.write_bytes(mkprodos.build(pathlib.Path(A.hdv).read_bytes(), ['PRO.KERNEL', 'BAS.INTERP', 'HELLO']))
    SAVE = r'10 PRINT "HDD"\n20 FOR I=1 TO 9:NEXT\nSAVE HDTEST\nCATALOG\n'
    BIG = r'HGR:HPLOT 0,0 TO 279,159\nBSAVE PIC,A$2000,L$2000\nHGR\nBLOAD PIC\n'
    scenes = [('hdboot', 1200, [], None), ('hdsave', 3000, [(900, SAVE)], None), ('hdbig', 3000, [(900, BIG)], None),
              ('floppy', 2400, [(900, r'CATALOG\nPR#7\n')], floppy)]
    for model, mdir, rom, char in (('plus', 'APPLE2P', 'APPLE2P.ROM', '341-0036.bin'), ('ee', 'APPLE2EE', 'APPLE2E.ROM', '342-0265-A.bin')):
        usb = tmp / f'usb_hd_{model}'
        (usb / 'SystemROMS').mkdir(parents=True)
        (usb / 'INI' / mdir).mkdir(parents=True)
        (usb / 'INI' / mdir / 'machine.ini').write_text('slot0=languagecard\nslot6=diskii\nslot7=harddisk\n' if model == 'plus' else 'slot6=diskii\nslot7=harddisk\n')
        shutil.copy(roms / rom, usb / 'SystemROMS' / rom)
        shutil.copy(roms / char, usb / 'SystemROMS' / char)
        rargs = ['--model', model, '--rom', str(roms / rom), '--char', str(roms / char)]
        for name, frames, types, disk in scenes:
            t = [x for f, s in types for x in ('--type', str(f), s)]
            got = {}
            for side in ('c', 'r'):
                ppm, wav, hd = tmp / f'{side}.ppm', tmp / f'{side}.wav', tmp / f'{side}.hdv'
                shutil.copy(A.hdv, hd)
                if side == 'c':
                    cmd = ['wsl.exe', '-e', cbin, str(frames), *t, '--text', '--machine', f'0:\\INI\\{mdir}', '--usb', wsl(usb), '--ppm', wsl(ppm), '--wav', wsl(wav), '--hdd', wsl(hd)]
                    cmd += ['--disk', wsl(disk)] if disk else []
                else:
                    cmd = [str(rust), str(frames), *rargs, *t, '--text', '--ppm', str(ppm), '--wav', str(wav), '--hdd', str(hd)]
                    cmd += ['--disk', str(disk)] if disk else []
                txt = subprocess.run(cmd, check=True, capture_output=True).stdout.decode('latin-1')
                rows = [l for l in txt.splitlines() if l.startswith('|')]
                got[side] = (ppm.read_bytes(), wav.read_bytes(), rows, hd.read_bytes())
                if out:
                    out.mkdir(parents=True, exist_ok=True)
                    shutil.copy(ppm, out / f'{model}_{name}_{side}.ppm')
            total += 1
            diff = [w for w, a, b in zip(('화면', '소리', '글자', '이미지'), got['c'], got['r']) if a != b]
            bad += bool(diff)
            changed = sum(got['r'][3][i:i + 512] != pathlib.Path(A.hdv).read_bytes()[i:i + 512] for i in range(0, len(got['r'][3]), 512)) if name.startswith(('hdsave', 'hdbig')) else 0
            print(f'{model:9} {name:6} {"같음" if not diff else "다름: " + ", ".join(diff)}' + (f'  (바뀐 블록 {changed})' if changed else ''))
    return bad, total

def main():
    subprocess.run(['cargo', 'build', '--offline', '--release', '-p', 'a2-core', '--example', 'a2run'], cwd=ROOT, check=True)
    rust = ROOT / 'target' / 'release' / 'examples' / 'a2run.exe'
    rom, char = pathlib.Path(A.rom), pathlib.Path(A.char)
    out = pathlib.Path(A.out) if A.out else None
    bad = total = 0
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        src = tmp / 'src'
        with zipfile.ZipFile(A.zip) as z:
            z.extractall(src)
        top = next(p.parent for p in src.rglob('Makefile'))
        subprocess.run(['wsl.exe', '-e', 'make', '-s', '-C', wsl(top), 'build/a2run'], check=True)
        cbin = wsl(top / 'build' / 'a2run')
        if A.only == 'c':
            bad, total = iic(tmp, rust, cbin, out)
            print(f'{total - bad}/{total} 같음')
            sys.exit(1 if bad else 0)
        roms = [('altrom', None, None)]
        if rom.is_file():
            roms.append(('apple', rom, None))
            if char.is_file():
                roms.append(('apple+char', rom, char))
        else:
            print(f'Apple ROM 없음 ({rom}) - 대체 ROM 만')
        for label, r, c in roms:
            usb = tmp / f'usb_{label}'
            (usb / 'SystemROMS').mkdir(parents=True)
            rargs = []
            if r:
                shutil.copy(r, usb / 'SystemROMS' / 'APPLE2P.ROM')
                rargs += ['--rom', str(r)]
            if c:
                shutil.copy(c, usb / 'SystemROMS' / '341-0036.bin')
                rargs += ['--char', str(c)]
            for scene in SCENES:
                name, frames, types = scene[:3]
                extra = scene[3] if len(scene) > 3 else []
                t = [x for f, s in types for x in ('--type', str(f), s)]
                got = {}
                for side in ('c', 'r'):
                    ppm, wav = tmp / f'{side}.ppm', tmp / f'{side}.wav'
                    common = [str(frames), *t, *extra, '--text']
                    if side == 'c':
                        cmd = ['wsl.exe', '-e', cbin, *common, '--usb', wsl(usb), '--ppm', wsl(ppm), '--wav', wsl(wav)]
                    else:
                        cmd = [str(rust), *common, *rargs, '--ppm', str(ppm), '--wav', str(wav)]
                    txt = subprocess.run(cmd, check=True, capture_output=True).stdout.decode('latin-1')
                    rows = [l for l in txt.splitlines() if l.startswith('|')]
                    got[side] = (ppm.read_bytes(), wav.read_bytes(), rows)
                    if out:
                        out.mkdir(parents=True, exist_ok=True)
                        shutil.copy(ppm, out / f'{label}_{name}_{side}.ppm')
                total += 1
                diff = [w for w, a, b in zip(('화면', '소리', '글자'), got['c'], got['r']) if a != b]
                bad += bool(diff)
                print(f'{label:11} {name:6} {"같음" if not diff else "다름: " + ", ".join(diff)}  (소리 {(len(got["c"][1]) - 44) // 2} 표본)')
        bad_e, total_e = iie(tmp, rust, cbin, out)
        bad += bad_e
        total += total_e
        bad_c, total_c = iic(tmp, rust, cbin, out)
        bad += bad_c
        total += total_c
        bad_h, total_h = hard(tmp, rust, cbin, out)
        bad += bad_h
        total += total_h
        disks = {}
        if pathlib.Path(A.test_dsk).is_file():
            disks['test'] = pathlib.Path(A.test_dsk)
        if A.game and pathlib.Path(A.game).is_file():
            disks['game'] = pathlib.Path(A.game)
        if pathlib.Path(A.hdv).is_file():
            po = mkprodos.build(pathlib.Path(A.hdv).read_bytes(), ['PRO.KERNEL', 'BAS.INTERP', 'HELLO'])
            for kind, img in (('po', po), ('dsk', mkprodos.to_dos_order(po))):
                disks[kind] = tmp / f'prodos.{kind}'
                disks[kind].write_bytes(img)
        droms = [('대체', None)] + ([('P5', pathlib.Path(A.disk_rom))] if pathlib.Path(A.disk_rom).is_file() else [])
        for label, drom in droms:
            if not rom.is_file():
                break
            usb = tmp / f'usbd_{label}'
            (usb / 'SystemROMS').mkdir(parents=True)
            shutil.copy(rom, usb / 'SystemROMS' / 'APPLE2P.ROM')
            rargs = ['--rom', str(rom)]
            if drom:
                shutil.copy(drom, usb / 'SystemROMS' / 'DISK2.ROM')
                rargs += ['--diskrom', str(drom)]
            for name, frames, kind, types, save in DISK_SCENES:
                if kind not in disks:
                    print(f'{label:4} {name:9} 건너뜀 (이미지 없음)')
                    continue
                t = [x for f, s in types for x in ('--type', str(f), s)]
                got = {}
                for side in ('c', 'r'):
                    ppm, wav = tmp / f'{side}.ppm', tmp / f'{side}.wav'
                    disk = tmp / f'{side}_{disks[kind].name}'
                    shutil.copy(disks[kind], disk)
                    saved = tmp / f'{side}_saved.{disk.suffix[1:]}'
                    saved.unlink(missing_ok=True)
                    common = [str(frames), *t, '--text']
                    if side == 'c':
                        cmd = ['wsl.exe', '-e', cbin, *common, '--usb', wsl(usb), '--disk', wsl(disk), '--ppm', wsl(ppm), '--wav', wsl(wav)]
                        cmd += ['--save-disk', wsl(saved)] if save else []
                    else:
                        cmd = [str(rust), *common, *rargs, '--disk', str(disk), '--ppm', str(ppm), '--wav', str(wav)]
                        cmd += ['--save-disk', str(saved)] if save else []
                    txt = subprocess.run(cmd, check=True, capture_output=True).stdout.decode('latin-1')
                    rows = [l for l in txt.splitlines() if l.startswith('|')]
                    img = saved.read_bytes() if saved.is_file() else b''
                    got[side] = (ppm.read_bytes(), wav.read_bytes(), rows, img)
                    if out:
                        out.mkdir(parents=True, exist_ok=True)
                        shutil.copy(ppm, out / f'{label}_{name}_{side}.ppm')
                        (out / f'{label}_{name}_{side}.txt').write_text('\n'.join(rows), encoding='latin-1')
                total += 1
                diff = [w for w, a, b in zip(('화면', '소리', '글자', '저장 디스크'), got['c'], got['r']) if a != b]
                bad += bool(diff)
                note = f'저장 {len(got["r"][3])} 바이트' if save else ''
                print(f'{label:4} {name:9} {"같음" if not diff else "다름: " + ", ".join(diff)}  {note}')
    print(f'{total - bad}/{total} 같음')
    sys.exit(1 if bad else 0)

main()
