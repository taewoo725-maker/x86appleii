# made in Kim.T.W. 수정일 : 2026-12-20
# src/phy_tables.rs 만들기: 리눅스 rtw8852c_table.c 의 BB / BB gain / RF A / RF B / NCTL 표를 (주소, 값) 쌍으로 옮긴다.
# 원본 SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽), Copyright(c) 2019-2022 Realtek Corporation.
# 또 표마다 줄 수와 FNV-1a 64 해시(주소·값을 little-endian u32 로 이어 붙인 것)를 같이 적어, 시험이 러스트 쪽에서 원본 .c 를 따로 읽어 다시 대조한다.
# 쓰는 법 (크레이트 폴더에서): python -I tools/gen_tables.py "<rtw89 소스 폴더>"
import re, sys, os
src = sys.argv[1]
t = open(os.path.join(src, 'rtw8852c_table.c'), encoding='utf-8', errors='replace').read()
names = [('BB', 'rtw89_8852c_phy_bb_regs'), ('BB_GAIN', 'rtw89_8852c_phy_bb_reg_gain'),
         ('RADIO_A', 'rtw89_8852c_phy_radioa_regs'), ('RADIO_B', 'rtw89_8852c_phy_radiob_regs'),
         ('NCTL', 'rtw89_8852c_phy_nctl_regs')]
def fnv(rows):
    h = 0xcbf29ce484222325
    for a, v in rows:
        for x in (a, v):
            for i in range(4):
                h ^= (x >> (8 * i)) & 0xFF
                h = (h * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
    return h
out = ['// made in Kim.T.W. 수정일 : 2026-12-20',
       '//! 8852C 물리 계층 표 (BB / BB 이득 / RF A / RF B / NCTL) — 생성된 파일, 손으로 고치지 말 것 (`tools/gen_tables.py`).',
       '//! 원본: 리눅스 rtw89 `rtw8852c_table.c`, Copyright(c) 2019-2022 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽).',
       '//! 각 표는 [주소, 값] 쌍이고, `*_ROWS` 는 원본 C 배열의 줄 수, `*_HASH` 는 FNV-1a 64 (시험이 비교한다).',
       '#![allow(clippy::unreadable_literal)]', '']
for rn, cn in names:
    m = re.search(r'static const struct rtw89_reg2_def ' + cn + r'\[\] = \{(.*?)\n\};', t, re.S)
    body = m.group(1)
    rows = re.findall(r'\{\s*(0x[0-9A-Fa-f]+)\s*,\s*(0x[0-9A-Fa-f]+)\s*\}', body)
    assert body.count('{') == len(rows) and body.count('}') == len(rows), rn
    rows = [(int(a, 16), int(v, 16)) for a, v in rows]
    out.append('pub const %s_ROWS: usize = %d;' % (rn, len(rows)))
    out.append('pub const %s_HASH: u64 = 0x%016X;' % (rn, fnv(rows)))
    out.append('pub static %s: [[u32; 2]; %s_ROWS] = [' % (rn, rn))
    for a, v in rows:
        out.append('    [0x%X, 0x%X],' % (a, v))
    out.append('];\n')
    print(rn, len(rows))
open('src/phy_tables.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(out))
