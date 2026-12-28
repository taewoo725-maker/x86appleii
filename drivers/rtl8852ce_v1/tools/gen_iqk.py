# made in Kim.T.W. 수정일 : 2026-12-20
# 8852C IQK(`rtw8852c_iqk`) 쓰기 순서 골든·표 만들기. 리눅스 rtw89 의 rtw8852c_rfk.c · rtw8852c_rfk_table.c 에서 두 가지를 뽑는다.
#  (1) src/iqk_data.rs   : IQK 가 쓰는 표(레지스터 줄 목록)·배열·레지스터 이름 값 (원본 `reg.h` 에서 풀어 옴) — 엔진이 그대로 쓴다.
#  (2) src/iqk_golden.rs : 원본 C 함수(`rtw8852c_iqk` = `_iqk_init` + `_iqk` → `_doiqk` 경로 A·B)를 작은 해석기로 "실행"해서 얻은
#                          레지스터 쓰기 순서(주소·마스크·값, 읽어서 정해지는 값은 any). 기다림 자리(P)·송신 멈춤/재개 자리(S)도 함께 적는다.
#                          사람이 옮긴 순서를 사람이 다시 믿는 일을 피하려고, 원본 C 를 기계가 따라 읽은 결과를 기준으로 삼는다.
# 8852A 크레이트의 `tools/gen_rfk.py` 해석기를 8852C 에 맞게 고친 사본이다 (그 크레이트는 읽기만 했다).
#   고친 곳: 구조체 칸(`x->f`, `x->f[i]`, `x->f[i][j]`) 저장·읽기, `+=`·`++` 를 구조체 칸에, `continue`, switch 의 아래 case 로 이어짐(fall-through),
#   `read_poll_timeout_atomic` 자리 기록, 8852C 의 `_iqk_check_cal`·`_wait_rx_mode`·`_rfk_restore_*` 를 원본 그대로 실행 (8852A 판은 대신 흉내를 냈다).
# 쓰는 법 (크레이트 폴더에서):  python -I tools/gen_iqk.py "<rtw89 소스 폴더>"
# 원본: Linux rtw89 (SPDX GPL-2.0 OR BSD-3-Clause, Copyright(c) 2019-2022 Realtek Corporation) — BSD-3-Clause 쪽으로 옮김.
import re, sys, os

src = sys.argv[1]


def rd(n):
    return open(os.path.join(src, n), encoding='utf-8', errors='replace').read()


# ---------------------------------------------------------------- #define / enum 풀기
defs = {}
for h in ['reg.h', 'core.h', 'phy.h', 'rtw8852c.h', 'rtw8852c_rfk.h', 'rtw8852c_rfk_table.h', 'rtw8852c_rfk.c']:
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



tbl_src = rd('rtw8852c_rfk_table.c')
rfk_src = rd('rtw8852c_rfk.c')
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


tables = {}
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
    assert len(re.findall(r'RTW89_DECL_RFK_', body)) == len(ops), name

arrays = {}
for m in re.finditer(r'static const u32 (\w+)\[\w*\]\s*=\s*\{(.*?)\};', rfk_src, re.S):
    arrays[m.group(1)] = [evexpr(x) for x in split_args(m.group(2))]
defs['BACKUP_BB_REGS_NR'] = str(len(arrays['rtw8852c_backup_bb_regs']))  # 원본: ARRAY_SIZE(...)
defs['BACKUP_RF_REGS_NR'] = str(len(arrays['rtw8852c_backup_rf_regs']))
structs = {}
for m in re.finditer(r'static const struct rxck_def (\w+)\s*=\s*\{(.*?)\};', rfk_src, re.S):
    vals = [evexpr(x) for x in split_args(m.group(2))]
    structs[m.group(1)] = dict(zip(['ctl', 'en', 'bw0', 'bw1', 'mul', 'lp'], vals))

# ---------------------------------------------------------------- C 해석기 (골든)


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


class Arr:
    """구조체 안의 배열 칸. `dims` 차원, 안 쓴 칸은 ANY"""

    def __init__(self, dims, pre=(), store=None):
        self.dims, self.pre = dims, pre
        self.store = {} if store is None else store

    def __getitem__(self, k):
        key = self.pre + (int(k),)
        if len(key) == self.dims:
            return self.store.get(key, ANY)
        return Arr(self.dims, key, self.store)

    def set(self, key, v):
        self.store[key] = v


class Obj:
    def __init__(self, **kw):
        self.__dict__['_d'] = dict(kw)

    def __getattr__(self, k):
        return self._d.get(k, ANY)

    def __setattr__(self, k, v):
        self._d[k] = v

    def __getitem__(self, k):
        return ANY


class AnyList:
    def __getitem__(self, k):
        return ANY


TOK = re.compile(r'0[xX][0-9a-fA-F]+[uUlL]*|\d+[uUlL]*|[A-Za-z_]\w*|->|<<=|>>=|<<|>>|\+\+|--|&&|\|\||==|!=|<=|>=|[-+*/%&|^]=|[-+*/%&|^~!<>=?:;,.(){}\[\]]')


def strip_comments(s):
    s = re.sub(r'/\*.*?\*/', ' ', s, flags=re.S)
    return re.sub(r'//[^\n]*', ' ', s)


rfk_clean = strip_comments(rfk_src)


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


NOOP = {'rtw89_debug', '_dack_dump', '_rfk_backup_bb_reg', '_rfk_backup_rf_reg', 'ewma_thermal_read', 'str_on_off'}
PYKW = {'try', 'from', 'is', 'in', 'pass', 'del', 'global', 'yield', 'with', 'as', 'lambda', 'def', 'class', 'raise', 'except', 'finally', 'assert', 'nonlocal', 'import'}
TYPES = {'u8', 'u16', 'u32', 'u64', 's8', 's16', 's32', 'int', 'bool', 'const', 'struct', 'enum', 'static', 'unsigned', 'long'}


class Ret(Exception):
    def __init__(self, v):
        self.v = v


class Brk(Exception):
    pass


class Cont(Exception):
    pass


class Interp:
    def __init__(self):
        self.ops = []
        self.depth = 0
        self.iqk = Obj(iqk_band=Arr(1), iqk_bw=Arr(1), iqk_ch=Arr(1), nb_txcfir=Arr(1), nb_rxcfir=Arr(1), is_wb_txiqk=Arr(1), is_wb_rxiqk=Arr(1),
                       lok_cor_fail=Arr(2), lok_fin_fail=Arr(2), iqk_tx_fail=Arr(2), iqk_rx_fail=Arr(2), lok_fail=Arr(1),
                       is_nbiqk=0, is_iqk_init=0, iqk_times=0, iqk_fail_cnt=ANY, syn1to2=0)
        self.rtwdev = Obj(dbcc_en=0, is_tssi_mode=[0, 0], iqk=self.iqk, rfk_mcc=Obj(data=Obj(table_idx=0)))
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
            raise Unsupported('주소/마스크 ANY')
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

    def poll(self, *a):
        # read_poll_timeout_atomic(op, val, cond, sleep_us, timeout_us, sleep_before, 인자...): 기다림 자리를 기록 (경로, 주소, 마스크, 마감 µs)
        args = a[6:]
        if len(args) == 4:  # rtw89_read_rf(rtwdev, path, addr, mask)
            self.ops.append(('P', int(args[1]), int(args[2]), int(args[3]), int(a[4])))
        else:  # rtw89_phy_read32_mask(rtwdev, addr, mask)
            self.ops.append(('P', 0, int(args[1]), int(args[2]), int(a[4])))
        return 0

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
        if name in NOOP or name.startswith('rtw89_btc_'):
            return ANY
        if name in ('rtw89_read_rf', 'rtw89_phy_read32_mask', 'rtw89_read32', 'FIELD_GET', 'FIELD_GET_SIGNED'):
            return ANY
        if name == 'rtw89_chan_get':
            return Obj(band_type=0, band_width=0, channel=1)
        if name == '_kpath':
            return const('RF_AB')
        if name == 'rtw89_chip_stop_sch_tx':
            self.ops.append(('S', 0, 0, 0, 1))
            return ANY
        if name == 'rtw89_chip_resume_sch_tx':
            self.ops.append(('S', 0, 0, 0, 0))
            return ANY
        if name == '_lok_finetune_check':  # 읽어서 정해지는 판정 (결과는 쓰기 값에 쓰이지 않는다)
            return ANY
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

    def store(self, lhs, opx, r, sc):
        """`x->field = v`, `x->field[i] = v`, `x->field[i][j] = v` (그리고 `+=`)."""
        base = self.ev([lhs[0]], sc)
        assert lhs[1] == '->', lhs
        field = lhs[2]
        idx = []
        k = 3
        while k < len(lhs):
            assert lhs[k] == '['
            c = self.find_close(lhs, k, '[', ']')
            idx.append(int(self.ev(lhs[k + 1:c], sc)))
            k = c + 1
        if idx:
            arr = base._d.get(field)
            if not isinstance(arr, Arr):
                arr = base._d[field] = Arr(len(idx))
            key = tuple(idx)
            old = arr.store.get(key, ANY)
            arr.set(key, r if opx == '=' else old + r)
        else:
            old = base._d.get(field, ANY)
            base._d[field] = r if opx == '=' else old + r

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
            if toks[i] in ('case', 'default'):
                while toks[i] != ':':
                    i += 1
                i += 1
                continue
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
                self.run_stmt(toks, c + 1, th_end, sc)
                if th_end < e and toks[th_end] == 'else':
                    self.run_stmt(toks, th_end + 1, e, sc)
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
                except Cont:
                    pass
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
                    self.run_block(toks, hit[0], b1, sc)  # break 를 만나기 전까지 아래 case 로 이어진다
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
        if toks[0] == 'continue':
            raise Cont()
        if toks[0] == 'return':
            raise Ret(self.ev(toks[1:], sc) if len(toks) > 1 else None)
        if toks[0] in TYPES:
            # 선언: 형 단어와 `*` 를 건너뛰고 쉼표로 선언자 나눔
            k = 0
            while k < len(toks) and (toks[k] in TYPES or toks[k] == '*' or (toks[k] != '=' and k + 1 < len(toks) and toks[k + 1] in TYPES) or toks[k] in ('rtw89_dev', 'rtw89_iqk_info', 'rtw89_chan', 'rtw89_dack_info', 'rtw89_rfk_mcc_info_data', 'rxck_def')):
                k += 1
            for dec in split_args(' '.join(toks[k:])):
                dt = TOK.findall(dec)
                dt = [x for x in dt if x != '*']
                name = dt[0]
                if len(dt) > 1 and dt[1] == '[':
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
                        return self.store(lhs, opx, r, sc)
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
            d = 1 if toks[-1] == '++' else -1
            if len(toks) == 2 and n in sc:
                sc[n] = sc[n] + d
            elif len(toks) > 2 and toks[1] == '->':
                self.store(toks[:-1], '+=', d, sc)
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
        if k in ('BIT', 'GENMASK'):
            return {'BIT': BIT, 'GENMASK': GENMASK}[k]
        if k in it.arrays:
            return it.arrays[k]
        if k in structs:
            return Obj(**structs[k])
        if k in defs:
            return const(k)
        if k in ('BACKUP_BB_REGS_NR', 'BACKUP_RF_REGS_NR'):
            return len(it.arrays['rtw8852c_backup_bb_regs' if 'BB' in k else 'rtw8852c_backup_rf_regs'])
        if k == 'read_poll_timeout_atomic':
            return it.poll
        if k.endswith('_') and k[:-1] in PYKW:
            return sc[k[:-1]]
        if k in ('rtw89_read_rf', 'rtw89_phy_read32_mask', 'rtw89_read32', 'FIELD_GET', 'FIELD_GET_SIGNED', 'rtw89_chan_get', '_kpath'):
            return lambda *a, _n=k: it.invoke(_n, list(a))
        if re.match(r'^_\w+$', k) or k.startswith('rtw89_'):
            return lambda *a, _k=k: it.call_py(_k, a)
        raise NameError(k)




Interp.call_py = lambda self, name, a: self.invoke(name, list(a))


def run_iqk_twice():
    """`rtw8852c_iqk` 를 두 번: 처음(`_iqk_init` 이 값을 채움)·두 번째(`_iqk_init` 은 지우기만 하고 돌아옴)"""
    it = Interp()
    outs = []
    for _ in range(2):
        start = len(it.ops)
        it.call('rtw8852c_iqk', [['rtwdev'], ['0'], ['0']], {'rtwdev': it.rtwdev})
        outs.append(it.ops[start:])
    return outs


# ---------------------------------------------------------------- 출력: 데이터
FUNCS = ['rtw8852c_iqk', '_iqk_init', '_iqk', '_doiqk', '_iqk_get_ch_info', '_iqk_macbb_setting', '_iqk_preset', '_iqk_start_iqk', '_iqk_by_path',
         '_iqk_txk_setting', '_iqk_lok', '_lok_finetune_check', '_txk_group_sel', '_iqk_rxk_setting', '_rxk_group_sel', '_iqk_one_shot', '_iqk_check_cal',
         '_iqk_info_iqk', '_iqk_restore', '_iqk_afebb_restore', 'rtw8852c_disable_rxagc', 'rtw8852c_txck_force', 'rtw8852c_rxck_force', '_wait_rx_mode',
         '_kpath', '_rfk_restore_bb_reg', '_rfk_restore_rf_reg', '_iqk_nbtxk', '_iqk_nbrxk']
names = set()
for f in FUNCS:
    for tkn in func_def(f)[1]:
        if re.match(r'^(R|B|RR|ID|IQK|RTW8852C|RF|RXK|TXK)_\w+$', tkn) and tkn in defs:
            names.add(tkn)
names |= {'ADC_480M', 'ADC_960M', 'ADC_1920M', 'DAC_960M', 'DAC_160M', 'RFREG_MASK', 'MASKDWORD', 'MASKBYTE0', 'RR_MOD_V_RX', 'RR_MOD_MASK'}
names = sorted(n for n in names if n in defs)
USE = ['rtw8852c_iqk_rxk_cfg_defs', 'rtw8852c_iqk_afebb_restore_defs_a', 'rtw8852c_iqk_afebb_restore_defs_b']
ARR = ['rtw8852c_backup_bb_regs', 'rtw8852c_backup_rf_regs', '_rxk_g_idxrxgain', '_rxk_g_idxattc2', '_rxk_a_idxrxgain', '_rxk_a_idxattc2', '_rxk_a6_idxrxgain', '_rxk_a6_idxattc2',
       '_txk_g_power_range', '_txk_g_track_range', '_txk_g_gain_bb', '_txk_g_itqt', '_txk_a_power_range', '_txk_a_track_range', '_txk_a_gain_bb', '_txk_a_itqt',
       '_txk_a6_power_range', '_txk_a6_track_range', '_txk_a6_gain_bb', '_txk_a6_itqt']
o = ['// made in Kim.T.W. 수정일 : 2026-12-20',
     '//! 8852C IQK 표·상수 (자동으로 만든 파일 — tools/gen_iqk.py). 값은 리눅스 `rtw8852c_rfk.c`·`rtw8852c_rfk_table.c`·`reg.h` 에서 그대로.',
     '//! Copyright(c) 2019-2022  Realtek Corporation. SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽으로 옮김).',
     '#![allow(dead_code)]', '',
     '/// 표 한 줄 (`rtw89_reg5_def`): 종류(0 RF·1 BB 마스크 쓰기·2 BB 켜기·3 BB 끄기·4 지연)·RF 경로·주소·마스크·값 (지연은 값 = µs)',
     '#[derive(Clone, Copy, Debug, PartialEq, Eq)]', 'pub struct Op {', '    pub kind: u8,', '    pub path: u8,', '    pub addr: u32,', '    pub mask: u32,', '    pub data: u32,', '}', '']
for n in names:
    o.append('pub const %s: u32 = 0x%X;' % (n, const(n)))
o.append('')
for n in USE:
    ops = tables[n]
    o.append('pub static %s: [Op; %d] = [' % (n[len('rtw8852c_'):].upper(), len(ops)))
    for k, p, a_, mk, d in ops:
        o.append('    Op { kind: %d, path: %d, addr: 0x%X, mask: 0x%X, data: 0x%X },' % (k, p, a_, mk, d))
    o.append('];')
    o.append('')
for n in ARR:
    ar = arrays[n]
    nm = n.lstrip('_').replace('rtw8852c_', '').upper()
    o.append('pub const %s: [u32; %d] = [%s];' % (nm, len(ar), ', '.join('0x%X' % x for x in ar)))
for n, d in sorted(structs.items()):
    o.append('/// `%s`: ctl, en, bw0, bw1, mul, lp' % n)
    o.append('pub const %s: [u32; 6] = [%s];' % (n.lstrip('_').upper(), ', '.join('0x%X' % d[k] for k in ['ctl', 'en', 'bw0', 'bw1', 'mul', 'lp'])))
open('src/iqk_data.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(o) + '\n')
print('iqk_data.rs consts', len(names), 'tables', len(USE), 'arrays', len(ARR))

# ---------------------------------------------------------------- 출력: 골든
outs = run_iqk_twice()
g = ['// made in Kim.T.W. 수정일 : 2026-12-20',
     '//! 원본 C `rtw8852c_iqk`(2.4 GHz·20 MHz·`dbcc_en`=0·`table_idx`=0, 경로 A→B)를 해석해서 얻은 쓰기 순서 (자동으로 만든 파일 — tools/gen_iqk.py). 시험 전용.',
     '#![allow(dead_code)]', '',
     '/// 한 줄: 종류 `b\'B\'` BB 마스크 쓰기 / `b\'R\'` RF 쓰기 / `b\'M\'` MAC 쓰기 / `b\'D\'` 지연(µs) / `b\'P\'` 기다림 자리(경로·주소·마스크, 값 = 마감 µs) / `b\'S\'` 송신 멈춤(1)·재개(0),',
     '/// 경로, 주소, 마스크, 값(`any` 면 읽어서 정해지는 값)',
     '#[derive(Clone, Copy, Debug)]', 'pub struct G {', '    pub k: u8,', '    pub p: u8,', '    pub a: u32,', '    pub m: u32,', '    pub v: u32,', '    pub any: bool,', '}', '']
for nm, ops in zip(['IQK_FIRST', 'IQK_SECOND'], outs):
    g.append('pub static GOLD_%s: [G; %d] = [' % (nm, len(ops)))
    for k, p, a, m, v in ops:
        g.append('    G { k: b\'%s\', p: %d, a: 0x%X, m: 0x%X, v: 0x%X, any: %s },' % (k, p, a, m, 0 if v is None else v, 'true' if v is None else 'false'))
    g.append('];')
    g.append('')
    print('golden', nm, len(ops), 'any', sum(1 for x in ops if x[4] is None))
open('src/iqk_golden.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(g) + '\n')
