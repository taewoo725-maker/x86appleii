#!/usr/bin/env python3
# 만든이: KimTaeWoo
# 도와준이: Lee.J.H
"""mkprodos_hdv.py - ProDOS 디스크(.dsk/.do DOS 순서, .po ProDOS 순서)의 파일을 새 ProDOS 하드 디스크 이미지(.hdv)로 옮긴다 (0.9).
   부트 블록 0~1은 원본 것을 그대로 (그래서 하드 디스크 카드로 바로 부팅), 볼륨 목록·비트맵은 새 크기로 새로 만든다.
   사용: mkprodos_hdv.py 원본.dsk 새.hdv 블록수 [볼륨이름]     예) ... PRODOS.DSK PRODOS20.HDV 40960 HD20
   개인 USB용 도구: 원본 디스크(ProDOS 등)는 사용자 것이며 배포 이미지에 넣지 않는다."""
import sys

def load_blocks(path):
    d = open(path, 'rb').read()
    if path.lower().endswith('.po') or len(d) != 143360:
        return lambda b: d[b * 512:b * 512 + 512], len(d) // 512
    T = [[0, 14], [13, 12], [11, 10], [9, 8], [7, 6], [5, 4], [3, 2], [1, 15]]     # DOS 순서 섹터 → ProDOS 블록
    def blk(b):
        t, i = b // 8, b % 8
        return b''.join(d[(t * 16 + T[i][h]) * 256:(t * 16 + T[i][h]) * 256 + 256] for h in range(2))
    return blk, 280

def main():
    src, dst, n = sys.argv[1], sys.argv[2], int(sys.argv[3])
    rd, _ = load_blocks(src)
    n = min(n, 65535)
    img = bytearray(n * 512)
    nbm = (n + 4095) // 4096
    nxt = [6 + nbm]
    def alloc():
        b = nxt[0]; nxt[0] += 1
        assert b < n, 'disk full'
        return b
    def put(b, data): img[b * 512:b * 512 + 512] = data.ljust(512, b'\0')
    def w16(buf, o, v): buf[o] = v & 255; buf[o + 1] = v >> 8
    def r16(buf, o): return buf[o] | buf[o + 1] << 8
    img[0:1024] = rd(0) + rd(1)                                  # 부트 블록
    def copy_file(st, key):                                      # 새 key 블록, 쓴 블록 수
        if st == 1:
            b = alloc(); put(b, rd(key)); return b, 1
        if st == 2 or st == 3:
            idx = bytearray(rd(key)); nb = alloc(); used = 1
            new = bytearray(512)
            for i in range(256):
                p = idx[i] | idx[256 + i] << 8
                if not p: continue
                if st == 2: q = alloc(); put(q, rd(p)); used += 1
                else: q, u = copy_file(2, p); used += u
                new[i] = q & 255; new[256 + i] = q >> 8
            put(nb, new); return nb, used
        raise SystemExit('모르는 저장 형식 %X' % st)
    def copy_dir(key, newkey, parent_blk, parent_ent, is_vol, extra_blocks):
        chain = []; b = key
        while b: chain.append(b); b = r16(rd(b), 2)
        newchain = [newkey] + extra_blocks[:len(chain) - 1]
        while len(newchain) < len(chain): newchain.append(alloc())
        if is_vol:                                               # 볼륨 목록은 4블록 (2~5)
            chain_len = max(len(chain), 4)
            newchain = [2, 3, 4, 5][:chain_len]
        total = 0
        bufs = []
        for k, ob in enumerate(chain):
            d = bytearray(rd(ob))
            w16(d, 0, newchain[k - 1] if k else 0); w16(d, 2, newchain[k + 1] if k + 1 < len(newchain) else 0)
            for i in range(13):
                o = 4 + i * 0x27; e = d[o:o + 0x27]; st = e[0] >> 4
                if k == 0 and i == 0:
                    if is_vol: w16(d, o + 0x23, 6); w16(d, o + 0x25, n)
                    else: w16(d, o + 0x23, parent_blk); d[o + 0x25] = parent_ent
                    continue
                if not st: continue
                if st == 0xD:
                    nk = alloc(); u = copy_dir(r16(e, 0x11), nk, newchain[k], i + 1, False, [])
                    w16(d, o + 0x11, nk); w16(d, o + 0x13, u)
                else:
                    nk, u = copy_file(st, r16(e, 0x11)); w16(d, o + 0x11, nk); w16(d, o + 0x13, u)
                w16(d, o + 0x25, newkey)                         # 헤더 포인터 = 이 목록의 첫 블록
            bufs.append(d)
        for k, d in enumerate(bufs): put(newchain[k], bytes(d)); total += 1
        for k in range(len(bufs), len(newchain)):                # 볼륨 목록 남은 블록
            d = bytearray(512); w16(d, 0, newchain[k - 1]); w16(d, 2, newchain[k + 1] if k + 1 < len(newchain) else 0); put(newchain[k], bytes(d))
        return total
    copy_dir(2, 2, 0, 0, True, [])
    if len(sys.argv) > 4:                                        # 볼륨 이름 바꾸기
        v = sys.argv[4].upper()[:15].encode(); o = 2 * 512 + 4
        img[o] = 0xF0 | len(v); img[o + 1:o + 16] = v.ljust(15, b'\0')
    bm = bytearray(nbm * 512)
    for b in range(nxt[0], n): bm[b // 8] |= 0x80 >> (b % 8)
    img[6 * 512:(6 + nbm) * 512] = bm
    open(dst, 'wb').write(img)
    print('%s: %d blocks (%d MB), used %d' % (dst, n, n // 2048, nxt[0]))
main()
