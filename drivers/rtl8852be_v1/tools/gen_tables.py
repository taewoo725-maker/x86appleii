# made in Kim.T.W. 수정일 : 2026-12-19
# src/phy_tables.rs 만들기: 리눅스 rtw8852b_table.c 의 BB/BB gain/RF A/RF B/NCTL 표를 (주소, 값) 쌍으로 옮긴다.
# 원본 SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽), Copyright(c) 2019-2020 Realtek Corporation.
# 쓰는 법 (크레이트 폴더에서): python -I tools/gen_tables.py "<rtw89 소스 폴더>"
import re, sys, os
src = sys.argv[1]
t = open(os.path.join(src, 'rtw8852b_table.c'), encoding='utf-8', errors='replace').read()
names = [('BB', 'rtw89_8852b_phy_bb_regs'), ('BB_GAIN', 'rtw89_8852b_phy_bb_reg_gain'),
         ('RADIO_A', 'rtw89_8852b_phy_radioa_regs'), ('RADIO_B', 'rtw89_8852b_phy_radiob_regs'),
         ('NCTL', 'rtw89_8852b_phy_nctl_regs')]
out = ['// made in Kim.T.W. 수정일 : 2026-12-19',
       '//! 8852B 물리 계층 표 (BB / BB gain / RF A / RF B / NCTL) — 생성된 파일, 손으로 고치지 말 것 (`tools/gen_tables.py`).',
       '//! 원본: 리눅스 rtw89 `rtw8852b_table.c`, Copyright(c) 2019-2020 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽).',
       '//! 각 표는 [주소, 값] 쌍이고, `*_ROWS` 는 원본 C 배열의 줄 수 (시험이 길이와 비교한다).', '']
for rn, cn in names:
    m = re.search(r'static const struct rtw89_reg2_def ' + cn + r'\[\] = \{(.*?)\n\};', t, re.S)
    rows = re.findall(r'\{\s*(0x[0-9A-Fa-f]+)\s*,\s*(0x[0-9A-Fa-f]+)\s*\}', m.group(1))
    assert len(re.findall(r'\{', m.group(1))) == len(rows), rn  # 여는 괄호 수와 같아야 함
    out.append('pub const %s_ROWS: usize = %d;' % (rn, len(rows)))
    out.append('pub static %s: [[u32; 2]; %s_ROWS] = [' % (rn, rn))
    for a, v in rows:
        out.append('    [0x%X, 0x%X],' % (int(a, 16), int(v, 16)))
    out.append('];\n')
    print(rn, len(rows))
open('src/phy_tables.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(out))
