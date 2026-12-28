# made in Kim.T.W. 수정일 : 2026-12-26
"""하드 디스크 이미지(.hdv)에서 부트 블록과 파일 몇 개를 옮겨 140 KB ProDOS 시험 디스크를 만든다.
  python -I mkprodos.py 원본.hdv out.po [파일이름 ...]
ProDOS 는 Apple 저작물이라 만든 디스크는 시험에만 쓰고 저장소에 넣지 않는다.
"""
import struct, sys

SKEW_PO = [0, 8, 1, 9, 2, 10, 3, 11, 4, 12, 5, 13, 6, 14, 7, 15]
SKEW_DOS = [0, 7, 14, 6, 13, 5, 12, 4, 11, 3, 10, 2, 9, 1, 8, 15]

def build(hdv, names):
    blk = lambda n: hdv[n * 512:n * 512 + 512]
    entries, b = {}, 2
    while b:
        x = blk(b)
        for i in range(13):
            e = x[4 + i * 39:43 + i * 39]
            if e[0] >> 4 in (1, 2, 3):
                entries[e[1:1 + (e[0] & 15)].decode('latin-1')] = bytearray(e)
        b = x[2] | x[3] << 8

    def data_blocks(e):
        kind, key = e[0] >> 4, e[0x11] | e[0x12] << 8
        eof = int.from_bytes(e[0x15:0x18], 'little')
        n = (eof + 511) // 512
        if kind == 1:
            ptrs = [key]
        elif kind == 2:
            ix = blk(key)
            ptrs = [ix[i] | ix[256 + i] << 8 for i in range(n)]
        else:
            master = blk(key)
            ptrs = []
            for m in range((n + 255) // 256):
                ix = blk(master[m] | master[256 + m] << 8)
                ptrs += [ix[i] | ix[256 + i] << 8 for i in range(256)]
            ptrs = ptrs[:n]
        return [blk(p) if p else bytes(512) for p in ptrs]

    img = bytearray(280 * 512)
    put = lambda n, d: img.__setitem__(slice(n * 512, n * 512 + len(d)), d)
    put(0, blk(0) + blk(1))
    head = bytearray(blk(2)[4:43])
    head[0x21:0x23] = struct.pack('<H', len(names))
    head[0x23:0x27] = struct.pack('<HH', 6, 280)
    dirs = [bytearray(512) for _ in range(4)]
    for i, d in enumerate(dirs):
        d[0:4] = struct.pack('<HH', 2 + i - 1 if i else 0, 3 + i if i < 3 else 0)
    dirs[0][4:43] = head
    used = 7
    for slot, name in enumerate(names, start=1):
        e, data = entries[name], data_blocks(entries[name])
        if len(data) <= 1:
            kind, key, total = 1, used, 1
            put(used, data[0] if data else bytes(512))
            used += 1
        else:
            kind, key, total = 2, used, len(data) + 1
            ix = bytearray(512)
            for i, d in enumerate(data):
                p = used + 1 + i
                ix[i], ix[256 + i] = p & 255, p >> 8
                put(p, d)
            put(used, ix)
            used += total
        e[0] = kind << 4 | (e[0] & 15)
        e[0x11:0x15] = struct.pack('<HH', key, total)
        e[0x25:0x27] = struct.pack('<H', 2)
        dirs[0][4 + slot * 39:43 + slot * 39] = e
    for i, d in enumerate(dirs):
        put(2 + i, d)
    bitmap = bytearray(512)
    for n in range(used, 280):
        bitmap[n >> 3] |= 0x80 >> (n & 7)
    put(6, bitmap)
    return bytes(img)

def to_dos_order(po):
    """같은 디스크를 DOS 3.3 섹터 순서(.dsk)로"""
    out = bytearray(len(po))
    for t in range(35):
        for phys in range(16):
            a, b = (t * 16 + SKEW_DOS[phys]) * 256, (t * 16 + SKEW_PO[phys]) * 256
            out[a:a + 256] = po[b:b + 256]
    return bytes(out)

if __name__ == '__main__':
    img = build(open(sys.argv[1], 'rb').read(), sys.argv[3:] or ['PRO.KERNEL', 'BAS.INTERP', 'HELLO'])
    if sys.argv[2].lower().endswith(('.dsk', '.do')):
        img = to_dos_order(img)
    open(sys.argv[2], 'wb').write(img)
