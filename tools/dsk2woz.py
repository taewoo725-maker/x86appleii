#!/usr/bin/env python3
# 만든이: KimTaeWoo
# 도와준이: Lee.J.H
"""dsk2woz.py - .dsk/.do(DOS 순서)·.po 섹터 이미지를 WOZ2로 (1.0 시험용). 동기 바이트는 진짜 디스크처럼 10비트 (FF + 0 0).
   사용: dsk2woz.py 원본.dsk 새.woz"""
import sys, struct, zlib
src = open(sys.argv[1], 'rb').read()
po = sys.argv[1].lower().endswith('.po')
WT = [0x96,0x97,0x9A,0x9B,0x9D,0x9E,0x9F,0xA6,0xA7,0xAB,0xAC,0xAD,0xAE,0xAF,0xB2,0xB3,0xB4,0xB5,0xB6,0xB7,0xB9,0xBA,0xBB,0xBC,0xBD,0xBE,0xBF,0xCB,0xCD,0xCE,0xCF,0xD3,
      0xD6,0xD7,0xD9,0xDA,0xDB,0xDC,0xDD,0xDE,0xDF,0xE5,0xE6,0xE7,0xE9,0xEA,0xEB,0xEC,0xED,0xEE,0xEF,0xF2,0xF3,0xF4,0xF5,0xF6,0xF7,0xF9,0xFA,0xFB,0xFC,0xFD,0xFE,0xFF]
DOS = [0,7,14,6,13,5,12,4,11,3,10,2,9,1,8,15]      # 물리 → DOS 논리
PRO = [0,8,1,9,2,10,3,11,4,12,5,13,6,14,7,15]      # 물리 → ProDOS 순서
def enc62(d):
    aux = [0] * 86
    for i in range(86):
        v = 0
        for k, j in enumerate((i, i + 86, i + 172)):
            if j < 256: b = d[j] & 3; v |= (((b & 1) << 1) | ((b >> 1) & 1)) << (k * 2)
        aux[i] = v
    raw = aux + [b >> 2 for b in d]
    out, last = [], 0
    for v in raw: out.append(WT[v ^ last]); last = v
    out.append(WT[last]); return out
def track_bits(t):
    bits = []
    def B(v, n=8): bits.extend((v >> (7 - i)) & 1 for i in range(n))
    def sync(n):
        for _ in range(n): B(0xFF); bits.extend([0, 0])
    def f44(v): B((v >> 1) | 0xAA); B(v | 0xAA)
    sync(40)
    for ps in range(16):
        ls = (PRO if po else DOS)[ps]
        B(0xD5); B(0xAA); B(0x96); f44(254); f44(t); f44(ps); f44(254 ^ t ^ ps); B(0xDE); B(0xAA); B(0xEB)
        sync(6); B(0xD5); B(0xAA); B(0xAD)
        for n in enc62(src[(t * 16 + ls) * 256:(t * 16 + ls) * 256 + 256]): B(n)
        B(0xDE); B(0xAA); B(0xEB); sync(20)
    return bits
info = bytearray(60); info[0] = 2; info[1] = 1; info[5:37] = b'X86APPLEII dsk2woz'.ljust(32); info[37] = 1; info[38] = 0; info[39] = 32; info[44] = 13
tmap = bytearray([0xFF] * 160)
for t in range(35):
    for q in (t * 4 - 1, t * 4, t * 4 + 1):
        if 0 <= q < 160: tmap[q] = t
trk_table = bytearray(1280); data = bytearray(); blk = 3
for t in range(35):
    b = track_bits(t); by = bytearray((len(b) + 7) // 8)
    for i, v in enumerate(b):
        if v: by[i >> 3] |= 0x80 >> (i & 7)
    nb = (len(by) + 511) // 512
    struct.pack_into('<HHI', trk_table, t * 8, blk, nb, len(b)); data += by.ljust(nb * 512, b'\0'); blk += nb
body = b'INFO' + struct.pack('<I', 60) + info + b'TMAP' + struct.pack('<I', 160) + tmap + b'TRKS' + struct.pack('<I', 1280 + len(data)) + trk_table + data
open(sys.argv[2], 'wb').write(b'WOZ2\xFF\n\r\n' + struct.pack('<I', zlib.crc32(body)) + body)
print(sys.argv[2], len(body) + 12, 'bytes')
