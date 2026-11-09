#!/usr/bin/env python3
# 만든이: KimTaeWoo
# 도와준이: Lee.J.H
"""mktestdisk.py - 시험 디스크 X86A2TEST.DSK (DOS 3.3 순서 140 KB): T0S0 = tools/testboot.s, 나머지 섹터 = 트랙·섹터 무늬
  mktestdisk.py out.dsk"""
import os, subprocess, sys, tempfile
here = os.path.dirname(os.path.abspath(__file__))
with tempfile.TemporaryDirectory() as t:
    subprocess.run(['ca65', '-o', t + '/b.o', here + '/testboot.s'], check=True)
    subprocess.run(['ld65', '-t', 'none', '-S', '0x0800', '-o', t + '/b.bin', t + '/b.o'], check=True)
    boot = open(t + '/b.bin', 'rb').read()
assert len(boot) <= 256
img = bytearray()
for trk in range(35):
    for sec in range(16):
        img += bytes(((trk * 16 + sec + i) & 0xFF) for i in range(256))
img[0:256] = boot + bytes(256 - len(boot))
open(sys.argv[1], 'wb').write(img)
print(sys.argv[1], len(img), 'bytes, boot', len(boot))
