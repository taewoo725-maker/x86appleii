# made in Kim.T.W. 수정일 : 2026-12-20
# src/regs.rs 만들기: 이 크레이트의 소스(regs.rs 제외)에서 쓰는 R_AX_/B_AX_/... 이름을 찾아, 리눅스 rtw89 헤더의 #define 값을 풀어 Rust 상수로 적는다.
# 쓰는 법:  python -I tools/gen_regs.py <rtw89 소스 폴더>     (rust/drivers/rtl8852be_v1 에서)
# 원본: Linux rtw89 (SPDX GPL-2.0 OR BSD-3-Clause, Copyright(c) 2019-2020 Realtek Corporation) — BSD-3-Clause 쪽으로 옮김.
import re, sys, os, glob
src = sys.argv[1]
defs = {}
for h in ['reg.h', 'mac.h', 'pci.h', 'efuse.h', 'fw.h', 'core.h', 'rtw8852b_common.h', 'txrx.h', 'efuse.c', 'cam.h', 'phy.h', 'rtw8852b.h', 'rtw8852b_rfk.h', 'mac.c', 'phy.c', 'fw.c', 'cam.c', 'core.c', 'pci.c', 'rtw8852b.c', 'rtw8852b_common.c', 'rtw8852b_rfk.c', 'rtw8852bt_rfk.c', 'rtw8852bt.h', 'rtw8852bt.c', 'txrx.c']:
    if not os.path.exists(os.path.join(src, h)):
        continue
    t = open(os.path.join(src, h), encoding='utf-8', errors='replace').read()
    t = re.sub(r'\\\n', ' ', t)
    for m in re.finditer(r'^[ \t]*#define[ \t]+([A-Za-z_][A-Za-z0-9_]*)[ \t]+(.+?)[ \t]*(?:/\*.*)?$', t, re.M):
        n, e = m.group(1), m.group(2).strip()
        if '(' in n:
            continue
        defs.setdefault(n, e)
    # enum 안의 `이름 = 값,` (XTAL_SI_* 등)
    for m in re.finditer(r'^[ \t]+((?:XTAL_SI|RTW89_TXCH)_[A-Za-z0-9_]+)[ \t]*=[ \t]*(0x[0-9a-fA-F]+|[0-9]+)[ \t]*,', t, re.M):
        defs.setdefault(m.group(1), m.group(2))
    # 일반 enum: 이름 = 식, 또는 앞 값 + 1
    for em in re.finditer(r'enum\s+[A-Za-z0-9_]*\s*\{(.*?)\n?\}\s*;', t, re.S):
        prev = None
        for raw in re.sub(r'/\*.*?\*/', '', em.group(1), flags=re.S).split('\n'):
            raw = re.sub(r'//.*', '', raw).strip().rstrip(',').strip()
            if not raw or '(' in raw.split('=')[0]:
                continue
            m2 = re.match(r'^([A-Za-z_][A-Za-z0-9_]*)\s*(?:=\s*(.+))?$', raw)
            if not m2:
                continue
            n2, e2 = m2.group(1), m2.group(2)
            if e2 is None:
                e2 = '0' if prev is None else '(%s)+1' % prev
            defs.setdefault(n2, e2)
            prev = n2
def ev(name, depth=0):
    e = defs[name]
    e = re.sub(r'/\*.*?\*/', '', e).strip()
    e = re.sub(r'\b(0x[0-9a-fA-F]+|[0-9]+)[uUlL]+\b', r'\1', e)
    e = re.sub(r'\bFIELD_PREP_CONST\(\s*([^,]+?)\s*,\s*([^)]+?)\s*\)', r'((\2)<<(((\1)&-(\1)).bit_length()-1))', e)
    e = re.sub(r'\(\s*u(?:8|16|32|64)\s*\)', '', e)
    e = re.sub(r'\bBIT\(\s*([^)]+?)\s*\)', r'(1<<(\1))', e)
    e = re.sub(r'\bGENMASK\(\s*([^,]+?)\s*,\s*([^)]+?)\s*\)', r'((((1<<((\1)-(\2)+1))-1))<<(\2))', e)
    def sub(m):
        w = m.group(0)
        if w in defs:
            return '(' + str(ev(w, depth + 1)) + ')'
        return w
    e = re.sub(r'\b[A-Za-z_][A-Za-z0-9_]*\b', sub, e)
    e = e.replace('~', '~')
    v = eval(e, {}, {})
    return v & 0xFFFFFFFF if isinstance(v, int) and v < 0 else v
used = set()
for f in glob.glob('src/*.rs'):
    if f.endswith('regs.rs'):
        continue
    for m in re.finditer(r'\b([A-Z][A-Z0-9_]{3,})\b', open(f, encoding='utf-8').read()):
        if m.group(1) in defs:
            used.add(m.group(1))
out = ['// made in Kim.T.W. 수정일 : 2026-12-20',
       '//! 레지스터·비트 이름 (자동으로 만든 파일 — tools/gen_regs.py). 값은 리눅스 rtw89 헤더에서 그대로.',
       '//! Copyright(c) 2019-2020  Realtek Corporation. SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽으로 옮김).',
       '#![allow(dead_code)]', '']
miss = []
for n in sorted(used):
    if n not in defs:
        miss.append(n)
        continue
    try:
        v = ev(n)
    except Exception as ex:
        miss.append(n + ' (eval: %s: %s)' % (defs[n], ex))
        continue
    out.append('pub const %s: u32 = 0x%X;' % (n, v))
open('src/regs.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(out) + '\n')
print('consts', len(out) - 5, 'missing:', *miss, sep='\n  ')
