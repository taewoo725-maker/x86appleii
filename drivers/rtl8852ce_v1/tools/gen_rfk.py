# made in Kim.T.W. 수정일 : 2026-12-20
# 전파 교정(RFK) 표·상수 만들기 (8852C): 리눅스 rtw89 의 rtw8852c_rfk_table.c(DACK 표들)와 reg.h 에서 DACK 이 쓰는 레지스터 이름·값을 읽어 src/rfk_data.rs 로 쓴다.
# 쓰는 법 (크레이트 폴더에서):  python -I tools/gen_rfk.py "<rtw89 소스 폴더>"
# 원본: Linux rtw89 (SPDX GPL-2.0 OR BSD-3-Clause, Copyright(c) 2019-2022 Realtek Corporation) — BSD-3-Clause 쪽으로 옮김.
import re, sys, os

src = sys.argv[1]
rd = lambda n: open(os.path.join(src, n), encoding='utf-8', errors='replace').read()
reg_h, tab_c = rd('reg.h'), rd('rtw8852c_rfk_table.c')
defs = {}
for m in re.finditer(r'^[ \t]*#define[ \t]+([A-Za-z_]\w*)[ \t]+(.+?)[ \t]*(?:/\*.*)?$', reg_h, re.M):
    if '(' not in m.group(1):
        defs.setdefault(m.group(1), m.group(2).strip())


def ev(e, d=0):
    e = e.strip()
    assert d < 8, e
    if re.fullmatch(r'0[xX][0-9a-fA-F]+[uU]?', e):
        return int(e.rstrip('uU'), 16)
    if re.fullmatch(r'\d+', e):
        return int(e)
    m = re.fullmatch(r'GENMASK\((\d+),\s*(\d+)\)', e)
    if m:
        h, l = int(m.group(1)), int(m.group(2))
        return ((1 << (h - l + 1)) - 1) << l
    m = re.fullmatch(r'BIT\((\d+)\)', e)
    if m:
        return 1 << int(m.group(1))
    if e == 'MASKDWORD':
        return 0xFFFFFFFF
    if re.fullmatch(r'[A-Za-z_]\w*', e):
        return ev(defs[e], d + 1)
    raise SystemExit('모르는 식: ' + e)


NAMES = '''R_ADDCK0 B_ADDCK0_RST B_ADDCK0_EN B_ADDCK0 R_ADDCK1 B_ADDCK1_RST B_ADDCK1_EN B_ADDCK1 R_ADDCKR0 B_ADDCKR0_A0 B_ADDCKR0_A1 R_ADDCKR1 B_ADDCKR1_A0 B_ADDCKR1_A1
R_ADDCK0_RL B_ADDCK0_RL1 B_ADDCK0_RL0 B_ADDCK0_RLS R_ADDCK1_RL B_ADDCK1_RL1 B_ADDCK1_RL0 B_ADDCK1_RLS R_P0_RXCK B_P0_TXCK_ON B_P0_TXCK_VAL
R_DACK_S0P0 B_DACK_S0P0_OK R_DACK_S0P1 B_DACK_S0P1_OK R_DACK_S0P2 B_DACK_S0P2_OK R_DACK_S0P3 B_DACK_S0P3_OK R_DACK_S1P0 B_DACK_S1P0_OK R_DACK_S1P1 B_DACK_S1P1_OK R_DACK_S1P2 B_DACK_S1P2_OK R_DACK_S1P3 B_DACK_S1P3_OK
R_DCOF1 B_DCOF1_S R_DACK1_K B_DACK1_EN R_P0_NRBW B_P0_NRBW_DBG R_P1_DBGMOD B_P1_DBGMOD_ON R_DCOF0 B_DCOF0_V R_DCOF8 B_DCOF8_V B_DACK_S0M0 B_DACK_S0M1
R_DACK_BIAS00 B_DACK_BIAS00 R_DACK_BIAS01 B_DACK_BIAS01 R_DACK_DADCK00 B_DACK_DADCK00 R_DACK_DADCK01 B_DACK_DADCK01
R_DACK10 B_DACK10 R_DACK10S B_DACK10S R_DACK11 B_DACK11 R_DACK11S B_DACK11S R_DACK_BIAS10 B_DACK_BIAS10 R_DACK_BIAS11 B_DACK_BIAS11 R_DACK_DADCK10 B_DACK_DADCK10 R_DACK_DADCK11 B_DACK_DADCK11
R_DRCK B_DRCK_EN B_DRCK_IDLE B_DRCK_VAL R_DRCK_RES B_DRCK_RES RR_MODOPT
RR_DCK RR_DCK_LV RR_DCK1 RR_DCK1_DONE RR_DCK1_CLR RR_DCK1_TIA RR_DCK_TIA RR_DCKC RR_DCKC_CHK RR_DCK_DONE RR_RXBB2 RR_RXBB2_IDAC RR_MOD_DCK RR_MOD_LO_SEL RR_LUTPLL RR_CAL_RW RR_RFC RR_WCAL RR_DCK_FINE RR_LUTWA RR_LUTWD0 RR_LUTWD0_MB RR_LUTWD0_LB'''.split()
o = ['// made in Kim.T.W. 수정일 : 2026-12-20',
     '//! 8852C 전파 교정(RFK) 표·상수 — 생성된 파일, 손으로 고치지 말 것 (`tools/gen_rfk.py`). 원본: 리눅스 rtw89 `rtw8852c_rfk_table.c`·`reg.h`,',
     '//! Copyright(c) 2019-2022 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽).', '',
     '/// 표 한 줄: (주소, 마스크, 값). 주소가 `DELAY` 이면 값 µs 기다림 (`RTW89_DECL_RFK_DELAY`)',
     'pub type Row = (u32, u32, u32);', 'pub const DELAY: u32 = 0xFFFF_FFFF;', '']
for n in NAMES:
    o.append('pub const %s: u32 = 0x%X;' % (n, ev(n)))
o.append('')


def table(name):
    m = re.search(r'rtw89_reg5_def %s\[\] = \{(.*?)\n\};' % name, tab_c, re.S)
    rows = []
    for l in m.group(1).split('\n'):
        l = l.strip()
        if not l:
            continue
        a = re.fullmatch(r'RTW89_DECL_RFK_WM\((\w+),\s*([^,]+),\s*(\w+)\),', l)
        if a:
            rows.append((ev(a.group(1)), ev(a.group(2)), ev(a.group(3))))
            continue
        a = re.fullmatch(r'RTW89_DECL_RFK_DELAY\((\d+)\),', l)
        if a:
            rows.append((0xFFFFFFFF, 0, int(a.group(1))))
            continue
        raise SystemExit('모르는 줄: ' + l)
    return rows


for n in ('dack_reload_defs', 'dack_reset_defs_a', 'dack_reset_defs_b', 'dack_defs_s0', 'dack_defs_s1', 'drck_defs'):
    rows = table('rtw8852c_' + n)
    o.append('pub const %s: [Row; %d] = [%s];' % (n.upper(), len(rows), ', '.join('(0x%X, 0x%X, 0x%X)' % r for r in rows)))
open('src/rfk_data.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(o) + '\n')
print('names', len(NAMES))
