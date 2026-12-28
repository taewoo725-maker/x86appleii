# made in Kim.T.W. 수정일 : 2026-12-20
import sys; sys.stdout.reconfigure(encoding="utf-8", newline="\n")
# 펌웨어 파일(rtw8852bt_fw.bin)을 파이썬이 따로 읽어 요소 목록·표 요약을 src/elm_golden.rs 로 만든다 (시험이 러스트 해석기와 대조).
# 쓰기: python -I tools/gen_elm.py <rtw8852bt_fw.bin> > src/elm_golden.rs
# 리눅스 fw.c/fw.h 규칙: 묶음 머리(0xFF, fw_nr, 16바이트 칸) → 마지막 칸 shift+size → 16 맞춤 → 요소(머리 32 + 내용 size, 16 맞춤)
import struct, sys, hashlib

def fnv64(b):
    h = 0xcbf29ce484222325
    for x in b:
        h = ((h ^ x) * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
    return h

d = open(sys.argv[1], 'rb').read()
assert d[0] == 0xFF
nr = d[1]
sh, sz = struct.unpack_from('<II', d, 16 + (nr - 1) * 16 + 4)
off = (sh + sz + 15) & ~15
els = []
while off + 32 < len(d):
    i, size = struct.unpack_from('<II', d, off)
    ver = d[off + 8:off + 12]
    aid = struct.unpack_from('<H', d, off + 12)[0]
    b0 = d[off + 24]
    assert off + 32 + size <= len(d)
    body = d[off + 32:off + 32 + size]
    els.append((i, size, ver, aid, off, b0, fnv64(body)))
    off = (off + 32 + size + 15) & ~15
print('// made in Kim.T.W. 수정일 : 2026-12-20')
print('// 생성 파일 (tools/gen_elm.py) - 손으로 고치지 말 것. 펌웨어 rtw8852bt_fw.bin 을 파이썬이 따로 읽은 요소 목록.')
print('// 파일 크기 %d, sha256 앞 16자 %s' % (len(d), hashlib.sha256(d).hexdigest()[:16].upper()))
print('pub const FILE_LEN: usize = %d;' % len(d))
print('pub const FILE_FNV: u64 = 0x%016X;' % fnv64(d))
print('pub const MFW_END: usize = %d;' % (sh + sz))
print('/// (id, size, ver, aid, 머리 위치, 합집합 첫 바이트, 내용 FNV-1a 64)')
print('pub type ElmRow = (u32, u32, [u8; 4], u16, usize, u8, u64);')
print('pub static ELEMENTS: [ElmRow; %d] = [' % len(els))
for e in els:
    print('    (%d, %d, [%d, %d, %d, %d], %d, %d, %d, 0x%016X),' % (e[0], e[1], *e[2], e[3], e[4], e[5], e[6]))
print('];')
