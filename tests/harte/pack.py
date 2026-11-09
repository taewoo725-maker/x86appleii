#!/usr/bin/env python3
# 만든이: KimTaeWoo
# 도와준이: Lee.J.H
"""pack.py - conv.py가 만든 명령별 .bin에서 앞의 N개씩 모아 하나로 (저장소에 넣는 작은 시험 묶음)
  pack.py N out.bin in1.bin in2.bin ...
"""
import struct, sys

def skip_state(b, i):
    n = b[i + 7]
    return i + 8 + n * 3

n_keep, out = int(sys.argv[1]), sys.argv[2]
chunks, total = [], 0
for path in sys.argv[3:]:
    b = open(path, 'rb').read()
    cnt = struct.unpack_from('<I', b, 0)[0]
    i = 4
    for t in range(min(cnt, n_keep)):
        s = i
        i = skip_state(b, i)
        i = skip_state(b, i)
        i += 1 + b[i] * 4
        chunks.append(b[s:i])
        total += 1
open(out, 'wb').write(struct.pack('<I', total) + b''.join(chunks))
print(out, total, 'tests')
