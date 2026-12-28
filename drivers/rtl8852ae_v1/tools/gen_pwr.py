# made in Kim.T.W. 수정일 : 2026-12-20
# src/pwr_tables.rs 만들기: 리눅스 rtw8852a.c 의 전원 켜기·끄기 표 (`rtw8852a_pwron`, `rtw8852a_pwroff`) 를 (주소, 칩 판 마스크, 연결 마스크, 명령, 마스크, 값) 로 옮긴다.
# 원본 SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽), Copyright(c) 2019-2020 Realtek Corporation.
# 쓰는 법 (크레이트 폴더에서): python -I tools/gen_pwr.py "<rtw89 소스 폴더>"
import re, sys, os
src = sys.argv[1]
t = open(os.path.join(src, 'rtw8852a.c'), encoding='utf-8', errors='replace').read()
mac_h = open(os.path.join(src, 'mac.h'), encoding='utf-8', errors='replace').read()
defs = {}
for m in re.finditer(r'^#define\s+(PWR_\w+)\s+(.+?)\s*$', mac_h, re.M):
    defs[m.group(1)] = m.group(2)


def ev(e):
    e = re.sub(r'/\*.*?\*/', '', e).strip()
    e = re.sub(r'\bBIT\(\s*(\d+)\s*\)', r'(1<<\1)', e)
    for _ in range(5):
        e = re.sub(r'\b(PWR_\w+)\b', lambda m: '(' + defs[m.group(1)] + ')' if m.group(1) in defs else m.group(1), e)
        e = re.sub(r'\bBIT\(\s*(\d+)\s*\)', r'(1<<\1)', e)
    return eval('(' + e.replace(chr(10), ' ') + ')', {}, {})


out = ['// made in Kim.T.W. 수정일 : 2026-12-20',
       '//! 8852A 전원 켜기·끄기 표 — 생성된 파일, 손으로 고치지 말 것 (`tools/gen_pwr.py`).',
       '//! 원본: 리눅스 rtw89 `rtw8852a.c` 의 `rtw8852a_pwron`·`rtw8852a_pwroff`, Copyright(c) 2019-2020 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽).',
       '//! 줄 = (주소, 칩 판 마스크, 연결 마스크, 명령 0 쓰기·1 기다림·2 지연·3 끝, 마스크, 값).', '']
for rn, cn in (('PWR_ON', 'rtw8852a_pwron'), ('PWR_OFF', 'rtw8852a_pwroff')):
    m = re.search(r'static const struct rtw89_pwr_cfg ' + cn + r'\[\] = \{(.*?)\n\};', t, re.S)
    rows = re.findall(r'\{\s*(0x[0-9A-Fa-f]+)\s*,\s*([^,]+?)\s*,\s*([^,]+?)\s*,\s*([^,]+?)\s*,\s*(PWR_CMD_\w+)\s*,\s*([^,]+?)\s*,\s*([^}]+?)\s*\}', m.group(1), re.S)
    assert len(re.findall(r'\{\s*0x', m.group(1))) == len(rows), cn
    out.append('pub const %s_ROWS: usize = %d;' % (rn, len(rows)))
    out.append('pub static %s: [(u16, u8, u8, u8, u8, u8); %s_ROWS] = [' % (rn, rn))
    for a, cv, intf, base, cmd, msk, val in rows:
        assert ev(base) == 0 or cmd == 'PWR_CMD_END', (a, base)
        out.append('    (0x%04X, 0x%02X, 0x%02X, %d, 0x%02X, 0x%02X),' % (int(a, 16), ev(cv), ev(intf), ev(cmd), ev(msk), ev(val)))
    out.append('];\n')
    print(rn, len(rows))
open('src/pwr_tables.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(out))
