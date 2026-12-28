# made in Kim.T.W. 수정일 : 2026-12-20
# 전파 교정(RFK) 자료 만들기. 리눅스 rtw89 의 rtw8852bt_rfk.c · rtw8852bt_rfk_table.c 에서 두 가지를 뽑는다.
#  (1) (8852BT 판은 표 만들기 없음 — 표가 코드 안에 있어 엔진이 직접 가진다)
#  (2) src/rfk_golden_bt.rs    : 원본 C 함수(`_rck`·`_dac_cal`·`_rx_dck`·`_iqk_init`+`_iqk`)를 작은 해석기로 "실행"해서 얻은
#                             레지스터 쓰기 순서(주소·마스크·값, 읽어서 정해지는 값은 ANY). 시험이 가짜 칩에 남은 실제 쓰기 순서와 줄 단위로 대조한다.
#                             (사람이 옮긴 순서를 사람이 다시 믿는 일을 피하려고, 원본 C 를 기계가 따라 읽은 결과를 기준으로 삼는다.)
# 쓰는 법:  python -I tools/gen_rfk_bt.py <rtw89 소스 폴더> [DACK,IQK]     (rust/drivers/rtl8852bte_v1 에서)
# 원본: Linux rtw89 (SPDX GPL-2.0 OR BSD-3-Clause, Copyright(c) 2019-2022 Realtek Corporation) — BSD-3-Clause 쪽으로 옮김.
import re, sys, os

src = sys.argv[1]


def rd(n):
    return open(os.path.join(src, n), encoding='utf-8', errors='replace').read()


# ---------------------------------------------------------------- #define / enum 풀기
defs = {}
for h in ['reg.h', 'core.h', 'phy.h', 'rtw8852bt.h', 'rtw8852b_common.h', 'rtw8852b_common.c', 'rtw8852bt_rfk.h', 'rtw8852bt_rfk_table.h', 'rtw8852bt_rfk.c']:
    t = rd(h)
    t = re.sub(r'\\\n', ' ', t)
    for m in re.finditer(r'^[ \t]*#define[ \t]+([A-Za-z_][A-Za-z0-9_]*)[ \t]+(.+?)[ \t]*(?:/\*.*)?$', t, re.M):
        n, e = m.group(1), m.group(2).strip()
        defs.setdefault(n, e)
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


def BIT(n):
    return 1 << n


def GENMASK(h, l):
    return ((1 << (h - l + 1)) - 1) << l


_const_cache = {}


def const(name):
    if name in _const_cache:
        return _const_cache[name]
    e = defs[name]
    e = re.sub(r'/\*.*?\*/', '', e).strip()
    e = re.sub(r'\b(0x[0-9a-fA-F]+|[0-9]+)[uUlL]+\b', r'\1', e)
    e = re.sub(r'\(\s*u(?:8|16|32|64)\s*\)', '', e)
    e = re.sub(r'ARRAY_SIZE\(\s*(\w+)\s*\)', lambda m: str(len(arrays[m.group(1)])), e)

    def sub(m):
        w = m.group(0)
        if w in ('BIT', 'GENMASK'):
            return w
        if w in defs:
            return '(' + str(const(w)) + ')'
        return w
    e = re.sub(r'\b[A-Za-z_][A-Za-z0-9_]*\b', sub, e)
    v = eval(e, {'BIT': BIT, 'GENMASK': GENMASK}, {})
    if isinstance(v, int) and v < 0:
        v &= 0xFFFFFFFF
    _const_cache[name] = v
    return v


# ---------------------------------------------------------------- 표와 배열
tbl_src = rd('rtw8852bt_rfk_table.c')
rfk_src = rd('rtw8852bt_rfk.c') + '\n' + rd('rtw8852b_common.c')
FLAG = {'WRF': 0, 'WM': 1, 'WS': 2, 'WC': 3, 'DELAY': 4}


def split_args(s):
    out, d, cur = [], 0, ''
    for ch in s:
        if ch in '([{':
            d += 1
        if ch in ')]}':
            d -= 1
        if ch == ',' and d == 0:
            out.append(cur.strip())
            cur = ''
        else:
            cur += ch
    if cur.strip():
        out.append(cur.strip())
    return out


def evexpr(e):
    e = re.sub(r'\b(0x[0-9a-fA-F]+|[0-9]+)[uUlL]+\b', r'\1', e)

    def sub(m):
        w = m.group(0)
        if w in ('BIT', 'GENMASK'):
            return w
        if w in defs:
            return str(const(w))
        return w
    e = re.sub(r'\b[A-Za-z_][A-Za-z0-9_]*\b', sub, e)
    return eval(e, {'BIT': BIT, 'GENMASK': GENMASK}, {})


tables = {}  # name -> [(kind, path, addr, mask, data)]
for m in re.finditer(r'static const struct rtw89_reg5_def (\w+)\[\]\s*=\s*\{(.*?)\n\};', tbl_src, re.S):
    name, body = m.group(1), m.group(2)
    ops = []
    for mm in re.finditer(r'RTW89_DECL_RFK_(WRF|WM|WS|WC|DELAY)\((.*?)\)\s*,\s*(?:\n|$)', body):
        kind, args = mm.group(1), split_args(mm.group(2))
        v = [evexpr(a) for a in args]
        if kind == 'WRF':
            ops.append((0, v[0], v[1], v[2], v[3]))
        elif kind == 'WM':
            ops.append((1, 0, v[0], v[1], v[2]))
        elif kind == 'WS':
            ops.append((2, 0, v[0], v[1], 0))
        elif kind == 'WC':
            ops.append((3, 0, v[0], v[1], 0))
        else:
            ops.append((4, 0, 0, 0, v[0]))
    tables[name] = ops

# 개수 검산: 표 안의 RTW89_DECL_RFK_ 줄 수와 같아야 한다
for m in re.finditer(r'static const struct rtw89_reg5_def (\w+)\[\]\s*=\s*\{(.*?)\n\};', tbl_src, re.S):
    n = len(re.findall(r'RTW89_DECL_RFK_', m.group(2)))
    assert n == len(tables[m.group(1)]), m.group(1)

USE = []

arrays = {}
for m in re.finditer(r'static const u32 (\w+)\[\]\s*=\s*\{(.*?)\};', rfk_src, re.S):
    arrays[m.group(1)] = [evexpr(x) for x in split_args(m.group(2))]
reg3 = {}

# ---------------------------------------------------------------- C 해석기 (골든)


RFE_FOR_GOLD = 5  # 골든을 만들 때의 efuse RFE (51 이상이면 `rtw8852bt_adc_cfg` 의 DCIM_RC 가 2)


class Unsupported(Exception):
    pass


class Any_:
    def _o(self, *a):
        return self
    __add__ = __radd__ = __sub__ = __rsub__ = __mul__ = __rmul__ = _o
    __and__ = __rand__ = __or__ = __ror__ = __xor__ = __rxor__ = _o
    __lshift__ = __rlshift__ = __rshift__ = __rrshift__ = _o
    __floordiv__ = __rfloordiv__ = __truediv__ = __rtruediv__ = __mod__ = _o
    __neg__ = __invert__ = __pos__ = _o
    __eq__ = __ne__ = __lt__ = __le__ = __gt__ = __ge__ = _o
    __hash__ = object.__hash__

    def __getitem__(self, k):
        return self

    def __getattr__(self, k):
        if k.startswith('__'):
            raise AttributeError(k)
        return self

    def __bool__(self):
        raise Unsupported('ANY 가 조건에 쓰임')

    def __repr__(self):
        return 'ANY'

    def __index__(self):
        raise Unsupported('ANY 가 첨자/자리에 쓰임')


ANY = Any_()


class Obj:
    def __init__(self, **kw):
        self.__dict__['_d'] = dict(kw)

    def __getattr__(self, k):
        return self._d.get(k, ANY)

    def __getitem__(self, k):
        return ANY


class AnyList:
    def __getitem__(self, k):
        return ANY


TOK = re.compile(r'0[xX][0-9a-fA-F]+[uUlL]*|\d+[uUlL]*|[A-Za-z_]\w*|->|<<=|>>=|<<|>>|\+\+|--|&&|\|\||==|!=|<=|>=|[-+*/%&|^]=|[-+*/%&|^~!<>=?:;,.(){}\[\]]')


def strip_comments(s):
    s = re.sub(r'/\*.*?\*/', ' ', s, flags=re.S)
    return re.sub(r'//[^\n]*', ' ', s)


# 원본의 `static const u32 upd_clk_adc = {0x704};` (중괄호 한 개짜리 스칼라) 는 해석기가 못 읽어 `= 0x704` 로 같은 뜻으로 바꾼다
assert 'upd_clk_adc = {0x704}' in rfk_src
rfk_clean = strip_comments(rfk_src.replace('upd_clk_adc = {0x704}', 'upd_clk_adc = 0x704'))


def func_def(name):
    m = re.search(r'^(?:static\s+)?(?:bool|void|u8|u16|u32|s8|int)\s+' + re.escape(name) + r'\s*\(', rfk_clean, re.M)
    if not m:
        raise Unsupported('함수 없음 ' + name)
    i = m.end() - 1
    d = 0
    j = i
    while True:
        if rfk_clean[j] == '(':
            d += 1
        elif rfk_clean[j] == ')':
            d -= 1
            if d == 0:
                break
        j += 1
    sig = rfk_clean[i + 1:j]
    k = rfk_clean.index('{', j)
    d = 0
    e = k
    while True:
        if rfk_clean[e] == '{':
            d += 1
        elif rfk_clean[e] == '}':
            d -= 1
            if d == 0:
                break
        e += 1
    params = []
    for p in split_args(sig):
        ids = re.findall(r'[A-Za-z_]\w*', p)
        params.append(ids[-1] if ids else '')
    return params, TOK.findall(rfk_clean[k + 1:e])


NOOP = {'rtw89_debug', 'rtw89_chip_stop_sch_tx', 'rtw89_chip_resume_sch_tx', '_dack_dump', '_wait_rx_mode', '_rfk_backup_bb_reg', '_rfk_backup_rf_reg'}
PYKW = {'try', 'from', 'is', 'in', 'pass', 'del', 'global', 'yield', 'with', 'as', 'lambda', 'def', 'class', 'raise', 'except', 'finally', 'assert', 'nonlocal', 'import'}
TYPES = {'u8', 'u16', 'u32', 'u64', 's8', 's16', 's32', 'int', 'bool', 'const', 'struct', 'enum', 'static', 'unsigned', 'long'}


class Ret(Exception):
    def __init__(self, v):
        self.v = v


class Brk(Exception):
    pass


class Interp:
    def __init__(self):
        self.ops = []
        self.depth = 0
        self.iqk = Obj(iqk_band=[0, 0], iqk_bw=[0, 0], is_nbiqk=0, is_iqk_init=0, iqk_times=ANY, iqk_fail_cnt=ANY, iqk_fft_en=0, iqk_sram_en=0, iqk_cfir_en=0, iqk_xym_en=0)
        self.rtwdev = Obj(chip=Obj(chip_id=const('RTL8852BT')), efuse=Obj(rfe_type=RFE_FOR_GOLD), dbcc_en=0, is_tssi_mode=[0, 0], iqk=self.iqk, rfk_mcc=Obj(data=Obj(table_idx=0)))
        self.arrays = arrays

    # --- 식
    def pyexpr(self, toks):
        out = []
        i = 0
        while i < len(toks):
            t = toks[i]
            if t == '(' and i + 2 < len(toks) and toks[i + 1] in TYPES and toks[i + 2] in (')', '*'):
                j = i
                while toks[j] != ')':
                    j += 1
                i = j + 1
                continue
            if t == '->':
                out.append('.')
            elif t == '&&':
                out.append(' and ')
            elif t == '||':
                out.append(' or ')
            elif t == '!':
                out.append(' not ')
            elif t == '&' and (i == 0 or toks[i - 1] in ('(', ',', '=')):
                pass  # 주소 연산자
            elif t == 'true':
                out.append('True')
            elif t == 'false':
                out.append('False')
            elif re.match(r'^(0[xX][0-9a-fA-F]+|\d+)[uUlL]+$', t):
                out.append(re.sub(r'[uUlL]+$', '', t))
            elif t == '/':
                out.append('//')
            elif t in PYKW:
                out.append(t + '_')
            else:
                out.append(t)
            i += 1
        return ' '.join(out)

    def ev(self, toks, scope):
        if not toks:
            return None
        if len(toks) == 2 and toks[1] == '++' and re.match(r'^[A-Za-z_]\w*$', toks[0]):
            v = scope[toks[0]]
            scope[toks[0]] = v + 1
            return v
        src = self.pyexpr(toks)
        env = Scope(self, scope)
        try:
            return eval(src, {}, env)
        except Unsupported:
            raise
        except NameError as ex:
            raise Unsupported('이름 풀이 실패 %s in %s' % (ex, src))

    # --- 쓰기 기록
    def rec(self, kind, path, addr, mask, val):
        if isinstance(addr, Any_) or isinstance(mask, Any_):
            raise Unsupported('주소/마스크 ANY (kind %s addr %r mask %r)' % (kind, addr, mask))
        self.ops.append((kind, int(path), int(addr) & 0xFFFFFFFF, int(mask) & 0xFFFFFFFF, None if isinstance(val, Any_) else int(val) & 0xFFFFFFFF))

    def parser_tbl(self, name):
        for (k, p, a, m, d) in tables[name[:-4] if name.endswith('_tbl') else name]:
            if k == 0:
                self.rec('R', p, a, m, d)
            elif k == 1:
                self.rec('B', 0, a, m, d)
            elif k == 2:
                self.rec('B', 0, a, m, 0xFFFFFFFF)
            elif k == 3:
                self.rec('B', 0, a, m, 0)
            else:
                self.ops.append(('D', 0, 0, 0, d))

    # --- 함수 호출
    def call(self, name, args_toks, scope, evaluated=None):
        # 쓰기·표 해석
        if name == 'rtw89_phy_write32_mask':
            a = [self.ev(x, scope) for x in args_toks[1:]]
            self.rec('B', 0, a[0], a[1], a[2])
            return None
        if name == 'rtw89_phy_write32_set':
            a = [self.ev(x, scope) for x in args_toks[1:]]
            self.rec('B', 0, a[0], a[1], 0xFFFFFFFF)
            return None
        if name == 'rtw89_phy_write32_clr':
            a = [self.ev(x, scope) for x in args_toks[1:]]
            self.rec('B', 0, a[0], a[1], 0)
            return None
        if name == 'rtw89_phy_write32':
            a = [self.ev(x, scope) for x in args_toks[1:]]
            self.rec('B', 0, a[0], 0xFFFFFFFF, a[1])
            return None
        if name == 'rtw89_write_rf':
            a = [self.ev(x, scope) for x in args_toks[1:]]
            self.rec('R', a[0], a[1], a[2], a[3])
            return None
        if name == 'rtw89_write32':
            a = [self.ev(x, scope) for x in args_toks[1:]]
            self.rec('M', 0, a[0], 0xFFFFFFFF, a[1])
            return None
        if name == 'rtw89_rfk_parser':
            nm = args_toks[1][-1] if args_toks[1][0] != '&' else args_toks[1][1]
            if isinstance(scope.get(nm), str):
                nm = scope[nm]
            self.parser_tbl(nm)
            return None
        if name == 'rtw89_rfk_parser_by_cond':
            c = self.ev(args_toks[1], scope)
            t = args_toks[2]
            f = args_toks[3]
            self.parser_tbl((t[1] if t[0] == '&' else t[0]) if bool(c) else (f[1] if f[0] == '&' else f[0]))
            return None
        if name in ('udelay', 'mdelay', 'fsleep'):
            v = self.ev(args_toks[0], scope)
            self.ops.append(('D', 0, 0, 0, int(v) * (1000 if name == 'mdelay' else 1)))
            return None
        if name in NOOP or name.startswith('rtw89_btc_'):
            return ANY
        vals = [self.ev(x, scope) for x in args_toks]
        return self.invoke(name, vals)

    def invoke(self, name, vals):
        if name == 'rtw8852bx_adc_cfg':
            name = 'rtw8852bt_adc_cfg'  # `rtw8852bx_info.adc_cfg = rtw8852bt_adc_cfg` (rtw8852b_common.c)
        if name in NOOP or name.startswith('rtw89_btc_'):
            return ANY
        if name == 'rtw89_phy_read32_mask' and len(vals) >= 3 and vals[1] == const('R_NCTL_RPT') and vals[2] == const('B_NCTL_RPT_FLG'):
            return 0  # 성공한 칩의 길: NCTL 보고의 실패 표시가 서 있지 않다
        if name in ('rtw89_read_rf', 'rtw89_phy_read32_mask', 'rtw89_read32', 'FIELD_GET', 'FIELD_GET_SIGNED'):
            return ANY
        if name == 'rtw89_chan_get':
            return Obj(band_type=0, band_width=0)
        if name == '_kpath':
            return const('RF_AB')
        if name == '_rfk_restore_bb_reg':
            for r in arrays['rtw8852bt_backup_bb_regs']:
                self.rec('B', 0, r, 0xFFFFFFFF, ANY)
            return None
        if name == '_rfk_restore_rf_reg':
            for r in arrays['rtw8852bt_backup_rf_regs']:
                self.rec('R', vals[2], r, 0xFFFFF, ANY)
            return None
        if name == '_iqk_check_cal':  # 기다림 성공·실패 비트 0 을 기준으로
            self.rec('B', 0, const('R_NCTL_N1'), 0xFF, 0)
            return False
        if name == '_lok_finetune_check':
            return False
        params, body = func_def(name)
        sc = {}
        for p, v in zip(params, vals):
            sc[p] = v
        self.depth += 1
        if self.depth > 12:
            raise Unsupported('재귀')
        try:
            self.run_block(body, 0, len(body), sc)
        except Ret as r:
            return r.v
        finally:
            self.depth -= 1
        return None

    # --- 문장
    def find_close(self, toks, i, o, c):
        d = 0
        while True:
            if toks[i] == o:
                d += 1
            elif toks[i] == c:
                d -= 1
                if d == 0:
                    return i
            i += 1

    def stmt_end(self, toks, i):
        """토막 i 에서 시작하는 문장 하나의 끝(다음 시작 위치)"""
        t = toks[i]
        if t == '{':
            return self.find_close(toks, i, '{', '}') + 1
        if t in ('if', 'for', 'while', 'switch'):
            j = self.find_close(toks, i + 1, '(', ')') + 1
            j = self.stmt_end(toks, j)
            if t == 'if' and j < len(toks) and toks[j] == 'else':
                j = self.stmt_end(toks, j + 1)
            return j
        d = 0
        while True:
            if toks[i] in '([{':
                d += 1
            elif toks[i] in ')]}':
                d -= 1
            elif toks[i] == ';' and d == 0:
                return i + 1
            i += 1

    def run_block(self, toks, i, e, sc):
        while i < e:
            j = self.stmt_end(toks, i)
            self.run_stmt(toks, i, j, sc)
            i = j

    def run_stmt(self, toks, i, e, sc):
        t = toks[i]
        if t == '{':
            return self.run_block(toks, i + 1, e - 1, sc)
        if t == ';':
            return
        if t == 'if':
            c = self.find_close(toks, i + 1, '(', ')')
            cond = self.ev(toks[i + 2:c], sc)
            th_end = self.stmt_end(toks, c + 1)
            if isinstance(cond, Any_):
                snap = len(self.ops)
                try:
                    self.run_stmt(toks, c + 1, th_end, sc)
                    if th_end < e and toks[th_end] == 'else':
                        self.run_stmt(toks, th_end + 1, e, sc)
                except (Ret, Brk):
                    raise Unsupported('ANY 조건 안에 return/break 가 있음 (함수가 몰래 일찍 끝나는 것을 막음)')
                if len(self.ops) != snap:
                    raise Unsupported('ANY 조건 안에 쓰기가 있음')
                return
            if bool(cond):
                return self.run_stmt(toks, c + 1, th_end, sc)
            if th_end < e and toks[th_end] == 'else':
                return self.run_stmt(toks, th_end + 1, e, sc)
            return
        if t == 'for':
            c = self.find_close(toks, i + 1, '(', ')')
            hd = toks[i + 2:c]
            parts, cur, d = [], [], 0
            for x in hd:
                if x in '([{':
                    d += 1
                if x in ')]}':
                    d -= 1
                if x == ';' and d == 0:
                    parts.append(cur)
                    cur = []
                else:
                    cur.append(x)
            parts.append(cur)
            self.run_simple(parts[0] + [';'], sc)
            n = 0
            while bool(self.ev(parts[1], sc)):
                n += 1
                if n > 1000:
                    raise Unsupported('반복 너무 김')
                try:
                    self.run_stmt(toks, c + 1, e, sc)
                except Brk:
                    break
                self.run_simple(parts[2] + [';'], sc)
            return
        if t == 'switch':
            c = self.find_close(toks, i + 1, '(', ')')
            v = self.ev(toks[i + 2:c], sc)
            b0 = c + 1
            b1 = self.find_close(toks, b0, '{', '}')
            # case 구간 나누기
            k = b0 + 1
            cases = []
            while k < b1:
                if toks[k] in ('case', 'default'):
                    if toks[k] == 'default':
                        lab = None
                        m = k + 2
                    else:
                        m = k + 1
                        while toks[m] != ':':
                            m += 1
                        lab = toks[k + 1:m]
                        m += 1
                    cases.append([lab, m, None])
                    if len(cases) > 1:
                        cases[-2][2] = k
                    k = m
                else:
                    k += 1
            cases[-1][2] = b1
            hit = None
            for lab, s, en in cases:
                if lab is not None and self.ev(lab, sc) == v:
                    hit = (s, en)
                    break
            if hit is None:
                for lab, s, en in cases:
                    if lab is None:
                        hit = (s, en)
            if hit:
                try:
                    self.run_block(toks, hit[0], hit[1], sc)
                except Brk:
                    pass
            return
        self.run_simple(toks[i:e], sc)

    def run_simple(self, toks, sc):
        if not toks or toks[0] == ';':
            return
        toks = [x for x in toks]
        if toks[-1] == ';':
            toks = toks[:-1]
        if not toks:
            return
        if toks[0] == 'break':
            raise Brk()
        if toks[0] == 'return':
            raise Ret(self.ev(toks[1:], sc) if len(toks) > 1 else None)
        if toks[0] in TYPES:
            # 선언: 형 단어와 `*` 를 건너뛰고 쉼표로 선언자 나눔
            k = 0
            while k < len(toks) and (toks[k] in TYPES or toks[k] == '*' or (toks[k] != '=' and k + 1 < len(toks) and toks[k + 1] in TYPES) or toks[k] in ('rtw89_dev', 'rtw89_iqk_info', 'rtw89_chan', 'rtw89_dack_info', 'rtw89_rfk_mcc_info_data')):
                k += 1
            for dec in split_args(' '.join(toks[k:])):
                dt = TOK.findall(dec)
                dt = [x for x in dt if x != '*']
                name = dt[0]
                if len(dt) > 1 and dt[1] == '[' and '=' in dt and '{' in dt:
                    # 초기값이 있는 지역 배열 (`static const u32 x[2] = {0xC0E8, 0xC1E8};`) 은 그 값을 그대로 쓴다
                    inner = ' '.join(dt[dt.index('{') + 1:len(dt) - 1 - dt[::-1].index('}')])
                    sc[name] = [self.ev(TOK.findall(x), sc) for x in split_args(inner)]
                elif len(dt) > 1 and dt[1] == '[':
                    sc[name] = AnyList()
                elif '=' in dt:
                    sc[name] = self.ev(dt[dt.index('=') + 1:], sc)
                else:
                    sc[name] = ANY
            return
        # 대입 / 증감 / 호출
        if len(toks) >= 2 and toks[0] != '(' and toks[1] == '(' and toks[0] not in sc:
            c = self.find_close(toks, 1, '(', ')')
            self.call(toks[0], split_toks(toks[2:c]), sc)
            return
        for opx in ('=', '+=', '-=', '|=', '&=', '<<=', '>>=', '/='):
            d = 0
            for p, x in enumerate(toks):
                if x in '([{':
                    d += 1
                if x in ')]}':
                    d -= 1
                if x == opx and d == 0:
                    lhs, rhs = toks[:p], toks[p + 1:]
                    if opx == '=' and len(rhs) == 2 and rhs[0] == '&' and rhs[1].endswith('_tbl') and len(lhs) == 1:
                        sc[lhs[0]] = rhs[1]
                        return
                    r = self.ev(rhs, sc)
                    if len(lhs) > 1 and lhs[1] in ('->', '['):
                        return  # 구조체·배열 칸에 저장: 값은 읽어서 정해지는 것이라 ANY 로 둔다
                    if len(lhs) == 1 and re.match(r'^[A-Za-z_]\w*$', lhs[0]):
                        if opx == '=':
                            sc[lhs[0]] = r
                        else:
                            cur = sc.get(lhs[0], ANY)
                            sc[lhs[0]] = {'+=': lambda a, b: a + b, '-=': lambda a, b: a - b, '|=': lambda a, b: a | b, '&=': lambda a, b: a & b,
                                          '<<=': lambda a, b: a << b, '>>=': lambda a, b: a >> b, '/=': lambda a, b: a // b}[opx](cur, r)
                    return
        if toks[-1] == '++' or toks[-1] == '--':
            n = toks[0]
            if len(toks) == 2 and n in sc:
                sc[n] = sc[n] + (1 if toks[-1] == '++' else -1)
            return
        if toks[0] in ('i', 'path') and len(toks) == 2:
            return
        raise Unsupported('문장 해석 못 함: ' + ' '.join(toks[:12]))


def split_toks(toks):
    out, cur, d = [], [], 0
    for x in toks:
        if x in '([{':
            d += 1
        if x in ')]}':
            d -= 1
        if x == ',' and d == 0:
            out.append(cur)
            cur = []
        else:
            cur.append(x)
    if cur:
        out.append(cur)
    return out


class Scope:
    def __init__(self, it, sc):
        self.it, self.sc = it, sc

    def __getitem__(self, k):
        it, sc = self.it, self.sc
        if k in sc:
            return sc[k]
        if k == 'rtwdev':
            return it.rtwdev
        if k == 'iqk_info':
            return it.iqk
        if k == 'ARRAY_SIZE':
            return len
        if k in ('BIT', 'GENMASK'):
            return {'BIT': BIT, 'GENMASK': GENMASK}[k]
        if k in it.arrays:
            return it.arrays[k]
        if k in defs:
            return const(k)
        if k == 'read_poll_timeout_atomic':
            return lambda *a: 0
        if k.endswith('_') and k[:-1] in PYKW:
            return sc[k[:-1]]
        if k in ('rtw89_read_rf', 'rtw89_phy_read32_mask', 'rtw89_read32', 'FIELD_GET', 'FIELD_GET_SIGNED', 'rtw89_chan_get', '_kpath'):
            return lambda *a, _n=k: it.invoke(_n, list(a))
        if re.match(r'^_\w+$', k) or k.startswith('rtw89_'):
            return lambda *a, _k=k: it.call_py(_k, a)
        raise NameError(k)


def call_py_old(self, name, a):
    # 식 안의 함수 호출: 이미 계산된 인자값으로 원본 함수를 실행
    if name == '_kpath':
        return const('RF_AB')
    if name in ('_iqk_one_shot', ):
        pass
    params, body = func_def(name)
    sc = {}
    for p, v in zip(params, a):
        sc[p] = v
    try:
        self.run_block(body, 0, len(body), sc)
    except Ret as r:
        return r.v
    return None


Interp.call_py = lambda self, name, a: self.invoke(name, list(a))


def scenario(steps):
    it = Interp()
    for name, args in steps:
        it.call(name, [TOK.findall(a) for a in args], {'rtwdev': it.rtwdev, 'path': 0, 'false': False})
    return it.ops


# 시나리오


def run_rck():
    it = Interp()
    for path in range(2):
        it.call('_rck', [['rtwdev'], [str(path)]], {'rtwdev': it.rtwdev})
    return it.ops


def run_dack():
    it = Interp()
    it.call('_dac_cal', [['rtwdev'], ['false'], ['0']], {'rtwdev': it.rtwdev})
    return it.ops


def run_rxdck():
    it = Interp()
    it.call('_rx_dck', [['rtwdev'], ['0'], ['true'], ['0']], {'rtwdev': it.rtwdev})
    return it.ops


def run_iqk():
    it = Interp()
    it.call('_iqk_init', [['rtwdev']], {'rtwdev': it.rtwdev})
    it.call('_iqk', [['rtwdev'], ['0'], ['false'], ['0']], {'rtwdev': it.rtwdev})
    return it.ops


g = ['// made in Kim.T.W. 수정일 : 2026-12-20',
     '//! 원본 C 를 해석해서 얻은 레지스터 쓰기 순서 (자동으로 만든 파일 — tools/gen_rfk_bt.py). 시험 전용.',
     '#![allow(dead_code)]', '',
     '// 줄 모양 `G` 는 8852B 골든 파일(rfk_golden.rs)과 같은 것을 쓴다', 'pub use crate::rfk_golden::G;', '']
WANT = sys.argv[2].split(',') if len(sys.argv) > 2 else ['DACK']
for nm, fn in [(n, f) for n, f in [('DACK', run_dack), ('IQK', run_iqk)] if n in WANT]:
    ops = fn()
    g.append('pub static GOLD_BT_%s: [G; %d] = [' % (nm, len(ops)))
    for k, p, a, m, v in ops:
        g.append('    G { k: b\'%s\', p: %d, a: 0x%X, m: 0x%X, v: 0x%X, any: %s },' % (k, p, a, m, 0 if v is None else v, 'true' if v is None else 'false'))
    g.append('];')
    g.append('')
    print('golden', nm, len(ops))
open('src/rfk_golden_bt.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(g) + '\n')
