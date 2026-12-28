# made in Kim.T.W. 수정일 : 2026-12-26
"""C판 코어와 Rust 코어를 명령 단위로 대조한다 (Windows 에서 실행, C 쪽은 WSL 의 gcc).
  python -I tools/cpu_compare/run.py [C판_소스_zip] [명령수] [씨앗 수]
"""
import pathlib, subprocess, sys, tempfile, zipfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
ZIP = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT.parent / 'X86APPLEII 2.9.11' / 'X86APPLEII_src_v2.9.11.zip'
COUNT = int(sys.argv[2]) if len(sys.argv) > 2 else 5_000_000
SEEDS = int(sys.argv[3]) if len(sys.argv) > 3 else 2

def wsl(p):
    p = pathlib.Path(p).resolve().as_posix()
    return f'/mnt/{p[0].lower()}{p[2:]}'

def main():
    subprocess.run(['cargo', 'build', '--offline', '--release', '-p', 'a2-core', '--example', 'cputrace'], cwd=ROOT, check=True)
    rust = ROOT / 'target' / 'release' / 'examples' / 'cputrace.exe'
    bad = 0
    with tempfile.TemporaryDirectory() as tmp:
        tmp = pathlib.Path(tmp)
        with zipfile.ZipFile(ZIP) as z:
            for name in z.namelist():
                base = name.rsplit('/', 1)[-1]
                if base in ('cpu6502.c', 'cpu6502.h'):
                    (tmp / base).write_bytes(z.read(name))
        cdrv = wsl(tmp / 'cdrv')
        subprocess.run(['wsl.exe', '-e', 'gcc', '-O2', '-I', wsl(tmp), '-o', cdrv, wsl(ROOT / 'tools' / 'cpu_compare' / 'cdrv.c'), wsl(tmp / 'cpu6502.c')], check=True)
        for model, name in ((0, '6502'), (1, '65C02')):
            for seed in range(1, SEEDS + 1):
                s = str(seed * 0x9E3779B97F4A7C15 % 2**64)
                a, b = tmp / 'c.bin', tmp / 'r.bin'
                subprocess.run(['wsl.exe', '-e', cdrv, str(model), str(COUNT), s, wsl(a)], check=True)
                subprocess.run([str(rust), str(model), str(COUNT), s, str(b)], check=True)
                x, y = a.read_bytes(), b.read_bytes()
                if x == y and len(x) == COUNT * 16:
                    print(f'{name} seed {seed}: {COUNT} instructions, 0 different')
                else:
                    bad += 1
                    i = next((i for i in range(0, min(len(x), len(y)), 16) if x[i:i + 16] != y[i:i + 16]), min(len(x), len(y)))
                    print(f'{name} seed {seed}: first difference at instruction {i // 16}: C {x[i:i + 16].hex()} Rust {y[i:i + 16].hex()}')
    sys.exit(1 if bad else 0)

main()
