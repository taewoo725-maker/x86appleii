# made in Kim.T.W. 수정일 : 2026-12-26
"""X86MSX(NEWmsx)에서 개발한 드라이버·플랫폼을 X86APPLEII 로 받아 온다. NEWmsx 는 읽기만 한다.

    python tools/sync_x86msx.py            # 점검: 무엇이 달라졌는지만 보인다
    python tools/sync_x86msx.py --apply    # 받아 오기

원본(소스)  : NEWmsx 의 커밋된 상태(HEAD). 커밋하지 않은 작업은 받지 않는다.
합치는 법   : 지난번에 받은 커밋(tools/x86msx_base.txt)을 기준으로 3방향 합치기.
              이쪽에서 고친 곳(netapi 로 바꾼 것 등)은 남고, 저쪽에서 바뀐 곳만 들어온다.
              겹치면 아무것도 쓰지 않고 알린다.
블록(.DRV)  : NEWmsx 의 블록 폴더와 가장 새 배포판에서 새 파일만 더한다. 있는 .DRV 는 절대 덮지 않는다.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# 같이 쓰는 곳: (NEWmsx 안의 경로, 이쪽 경로)
SHARED = [('rust/drivers', 'drivers'), ('rust/vendor', 'vendor')]
SHARED += [(f'rust/crates/{c}', f'crates/{c}') for c in (
    'hal', 'rt-sched', 'drvabi', 'drvmgr', 'fs', 'usb-host', 'io-usb', 'io-svc', 'io-boot',
    'net', 'nic-pci', 'wifi', 'msx-types', 'msx-state')]
# msx-core 에서 떼어 온 파일 (netapi)
SHARED += [(f'rust/crates/msx-core/src/{f}.rs', f'crates/netapi/src/{f}.rs') for f in ('netcard', 'netboot', 'rtc')]
# 이쪽에 두지 않는 파일
SKIP = {'crates/rt-sched/src/xppair_test.rs'}
# 드라이버 규격: 바뀌면 .DRV 와 적재 쪽을 함께 받아야 한다
ABI = ('crates/drvabi/', 'crates/drvmgr/')


def git(src, *args):
    return subprocess.run(['git', '-C', src, '-c', 'core.quotepath=off', *args], check=True, capture_output=True).stdout


def tree(src, rev):
    """이쪽 경로 -> (저쪽 경로, blob)"""
    out = {}
    paths = [p for p, _ in SHARED]
    for rec in git(src, 'ls-tree', '-r', '-z', rev, '--', *paths).split(b'\0'):
        if not rec:
            continue
        meta, path = rec.split(b'\t', 1)
        path = path.decode('utf-8')
        for up, here in SHARED:
            if path == up or path.startswith(up + '/'):
                mine = here + path[len(up):]
                if mine not in SKIP:
                    out[mine] = (path, meta.split()[2].decode())
                break
    return out


def blob(src, sha):
    return git(src, 'cat-file', 'blob', sha)


def norm(b):
    return b.replace(b'\r\n', b'\n')


def adapt(mine, data):
    """이쪽 작업공간에는 msx-synth 가 없다 (시험에만 쓰던 의존)"""
    if mine.endswith('/Cargo.toml') and not mine.startswith('vendor/'):
        data = re.sub(rb'(?m)^msx-synth\s*=.*\n', b'', data)
    return data


def merge(ours, base, theirs):
    with tempfile.TemporaryDirectory() as d:
        names = []
        for n, b in (('ours', ours), ('base', base), ('theirs', theirs)):
            names.append(os.path.join(d, n))
            with open(names[-1], 'wb') as f:
                f.write(b)
        r = subprocess.run(['git', 'merge-file', '-p', *names], capture_output=True)
        return (r.stdout, r.returncode == 0)


def plan_source(src, dst, base, head):
    old, new = tree(src, base), tree(src, head)
    writes, deletes, conflicts = {}, [], []
    for mine in sorted(set(old) | set(new)):
        a, b = old.get(mine), new.get(mine)
        if a and b and a[1] == b[1]:
            continue  # 저쪽에서 안 바뀜
        path = os.path.join(dst, mine)
        have = open(path, 'rb').read() if os.path.isfile(path) else None
        base_b = adapt(mine, norm(blob(src, a[1]))) if a else None
        new_b = adapt(mine, norm(blob(src, b[1]))) if b else None
        cur = norm(have) if have is not None else None
        if cur == new_b:
            continue
        if new_b is None:  # 저쪽에서 지움
            (deletes if cur == base_b else conflicts).append(mine)
        elif cur is None:
            if base_b is None:
                writes[mine] = new_b
            else:
                conflicts.append(mine)  # 이쪽에서 지웠는데 저쪽에서 고침
        elif cur == base_b:
            writes[mine] = new_b
        elif base_b is None:
            conflicts.append(mine)
        else:
            merged, ok = merge(cur, base_b, new_b)
            if ok:
                writes[mine] = adapt(mine, merged)
            else:
                conflicts.append(mine)
    return writes, deletes, conflicts


def block_sources(src):
    """블록을 가져올 곳. 앞의 것이 먼저 (개발 중인 블록 폴더 → 가장 새 배포판)"""
    out = []
    dev = os.path.join(src, '무선랜에 관한 모든것', '블록')
    if os.path.isdir(dev):
        out.append(dev)
    rel = []
    for top in os.listdir(src):
        if not top.lower().startswith('newmsx v'):
            continue
        for ver in os.listdir(os.path.join(src, top)):
            m = re.match(r'v(\d+)\.(\d+)\.(\d+)', ver)
            drv = os.path.join(src, top, ver, '개인판', 'DRV')
            if m and os.path.isdir(drv):
                rel.append((tuple(map(int, m.groups())), drv))
    if rel:
        out.append(max(rel)[1])
    return out


def sections(path):
    with open(path, 'rb') as f:
        return set(re.findall(rb'(?m)^\[([^\]\r\n]+\.DRV)\]', f.read()))


def plan_blocks(src, dst):
    """(복사할 것 {이쪽 상대 경로: 원본}, 알릴 것)"""
    copies, warns = {}, []
    root = os.path.join(dst, 'usb', 'DRV')
    for top in block_sources(src):
        for cls in sorted(os.listdir(top)):
            cdir = os.path.join(top, cls)
            if not os.path.isdir(cdir):
                continue
            for block in sorted(os.listdir(cdir)):
                bdir = os.path.join(cdir, block)
                if not os.path.isfile(os.path.join(bdir, 'BLOCK.INI')):
                    continue
                for dp, _, files in os.walk(bdir):
                    for f in files:
                        s = os.path.join(dp, f)
                        rel = os.path.relpath(s, top).replace('\\', '/')
                        t = os.path.join(root, rel)
                        if f.upper() == 'PCMEM.INI' or rel in copies:
                            continue
                        if not os.path.exists(t):
                            copies[rel] = s
                        elif f.upper() == 'BLOCK.INI':
                            if sections(s) > sections(t):  # 판이 늘어난 때만
                                copies[rel] = s
                        elif f.upper().endswith('.DRV') and open(s, 'rb').read() != open(t, 'rb').read():
                            warns.append(f'{rel}: 같은 이름인데 바이트가 다름 ({s}) - 덮지 않음')
    return copies, warns


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--apply', action='store_true', help='실제로 받아 온다')
    ap.add_argument('--src', default='H:/msx/NEWmsx', help='NEWmsx 저장소 (읽기만)')
    ap.add_argument('--dst', default=HERE, help='X86APPLEII-R 폴더')
    ap.add_argument('--blocks-only', action='store_true', help='.DRV 블록만')
    a = ap.parse_args()
    sys.stdout.reconfigure(encoding='utf-8')

    base_file = os.path.join(a.dst, 'tools', 'x86msx_base.txt')
    base = open(base_file, encoding='ascii').read().split()[0]
    head = git(a.src, 'rev-parse', 'HEAD').decode().strip()
    dirty = [l for l in git(a.src, 'status', '--porcelain', '--', *[p for p, _ in SHARED]).decode('utf-8').splitlines()]
    writes, deletes, conflicts = ({}, [], []) if a.blocks_only else plan_source(a.src, a.dst, base, head)
    copies, warns = plan_blocks(a.src, a.dst)

    print(f'기준 {base[:8]} -> NEWmsx HEAD {head[:8]}')
    if dirty:
        print(f'주의: NEWmsx 의 같이 쓰는 곳에 커밋하지 않은 것 {len(dirty)}개 - 받지 않음')
    print(f'소스: 바뀜 {len(writes)}, 지움 {len(deletes)}, 겹침 {len(conflicts)}')
    for p in sorted(writes):
        print('  M', p)
    for p in deletes:
        print('  D', p)
    for p in conflicts:
        print('  !! 겹침', p)
    if any(p.startswith(ABI) for p in list(writes) + deletes):
        print('주의: 드라이버 규격(drvabi·drvmgr)이 바뀜 - 소스까지 받아야 새 .DRV 를 쓸 수 있다')
    print(f'블록: 더하거나 고칠 파일 {len(copies)}')
    for p in sorted(copies):
        print('  +', p)
    for w in warns:
        print('  !!', w)

    if not a.apply:
        return 1 if conflicts else 0
    if conflicts:
        print('겹침이 있어 아무것도 쓰지 않았다. 겹친 파일을 손으로 맞춘 뒤 다시.')
        return 1
    backup = os.path.join(a.dst, 'target', 'sync-backup', head[:8])
    for p in list(writes) + deletes + ['usb/DRV/' + c for c in copies]:
        src_p = os.path.join(a.dst, p)
        if os.path.isfile(src_p):
            os.makedirs(os.path.dirname(os.path.join(backup, p)), exist_ok=True)
            shutil.copy2(src_p, os.path.join(backup, p))
    for p, data in writes.items():
        t = os.path.join(a.dst, p)
        os.makedirs(os.path.dirname(t), exist_ok=True)
        with open(t, 'wb') as f:
            f.write(data)
    for p in deletes:
        os.remove(os.path.join(a.dst, p))
    for p, s in copies.items():
        t = os.path.join(a.dst, 'usb', 'DRV', p)
        os.makedirs(os.path.dirname(t), exist_ok=True)
        shutil.copy2(s, t)
    if not a.blocks_only:
        with open(base_file, 'w', encoding='ascii', newline='\n') as f:
            f.write(head + '\n')
    print('받아 왔다. 확인: cargo test --release  /  cargo build --release --target x86_64-unknown-uefi --workspace')
    return 0


if __name__ == '__main__':
    sys.exit(main())
