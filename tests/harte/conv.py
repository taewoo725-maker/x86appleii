#!/usr/bin/env python3
# 만든이: KimTaeWoo
# 도와준이: Lee.J.H
"""conv.py - Tom Harte SingleStepTests(65x02) JSON → 작은 이진 파일 (tests/harte.c가 읽음)

  conv.py in.json out.bin [최대 개수]
형식(테스트마다): 처음 상태, 끝 상태, 버스 사이클
  상태 = pc(u16) s a x y p(u8) n(u8) [주소(u16) 값(u8)] x n
  사이클 = n(u8) [주소(u16) 값(u8) 쓰기(u8: 0 읽기, 1 쓰기)] x n
"""
import json, struct, sys

def state(st):
    b = struct.pack('<HBBBBBB', st['pc'], st['s'], st['a'], st['x'], st['y'], st['p'], len(st['ram']))
    for a, v in st['ram']:
        b += struct.pack('<HB', a, v)
    return b

def main():
    src, dst = sys.argv[1], sys.argv[2]
    lim = int(sys.argv[3]) if len(sys.argv) > 3 else None
    tests = json.load(open(src))
    if lim:
        tests = tests[:lim]
    out = bytearray(struct.pack('<I', len(tests)))
    for t in tests:
        out += state(t['initial']) + state(t['final'])
        cy = t['cycles']
        out += struct.pack('<B', len(cy))
        for a, v, k in cy:
            out += struct.pack('<HBB', a, v if v is not None else 0, 1 if k == 'write' else 0)
    open(dst, 'wb').write(out)

main()
