#!/usr/bin/env python3
# 만든이: KimTaeWoo
# 도와준이: Lee.J.H
"""mkaltrom.py - tools/altrom.s를 ca65/ld65로 조립해 src/altrom.c(12 KB 표)로"""
import os, subprocess, tempfile
here = os.path.dirname(os.path.abspath(__file__))
with tempfile.TemporaryDirectory() as t:
    o, b = os.path.join(t, 'a.o'), os.path.join(t, 'a.bin')
    subprocess.run(['ca65', '-o', o, os.path.join(here, 'altrom.s')], check=True)
    subprocess.run(['ld65', '-t', 'none', '-S', '0xD000', '-o', b, o], check=True)
    data = open(b, 'rb').read()
assert len(data) == 0x3000, len(data)
lines = ['/* altrom.c - tools/mkaltrom.py가 tools/altrom.s에서 만듦. X86APPLEII 대체 ROM $D000~$FFFF (자체 제작) */',
         '#include <stdint.h>', 'const uint8_t a2_altrom[0x3000] = {']
for i in range(0, len(data), 16):
    lines.append('    ' + ','.join('0x%02X' % x for x in data[i:i + 16]) + ',')
lines.append('};')
open(os.path.join(here, '..', 'src', 'altrom.c'), 'w').write('\n'.join(lines) + '\n')
print('altrom.c: %d bytes, reset vector $%04X' % (len(data), data[0x2FFC] | data[0x2FFD] << 8))

