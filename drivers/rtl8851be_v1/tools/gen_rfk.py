# made in Kim.T.W. 수정일 : 2026-12-20
# 전파 교정(RFK) 자료 만들기 (RTL8851B, 경로 A 하나). 리눅스 rtw89 의 rtw8851b_rfk.c · rtw8851b_rfk_table.c 에서 두 가지를 뽑는다.
#  (1) src/rfk_data.rs      : 교정에 쓰는 표(레지스터 줄 목록)와 배열 — 엔진이 그대로 쓴다.
#  (2) src/rfk_golden.rs    : 원본 C 함수(`rtw8851b_dpk_init`·`rtw8851b_aack`·`_rck`·`_dac_cal`·`_rx_dck`·`_iqk_init`+`_iqk`)를 작은 해석기로 "실행"해서 얻은
#                             레지스터 쓰기 순서(주소·마스크·값, 읽어서 정해지는 값은 ANY). 시험이 가짜 칩에 남은 실제 쓰기 순서와 줄 단위로 대조한다.
#                             (사람이 옮긴 순서를 사람이 다시 믿는 일을 피하려고, 원본 C 를 기계가 따라 읽은 결과를 기준으로 삼는다.)
# 쓰는 법:  python -I tools/gen_rfk.py <rtw89 소스 폴더>     (rust/drivers/rtl8851be_v1 에서)
# 원본: Linux rtw89 (SPDX GPL-2.0 OR BSD-3-Clause, Copyright(c) 2019-2022 Realtek Corporation) — BSD-3-Clause 쪽으로 옮김.
import re, sys, os

src = sys.argv[1]


def rd(n):
    return open(os.path.join(src, n), encoding='utf-8', errors='replace').read()


# ---------------------------------------------------------------- #define / enum 풀기
defs = {}
for h in ['reg.h', 'core.h', 'phy.h', 'rtw8851b.h', 'rtw8851b_rfk.h', 'rtw8851b_rfk.c']:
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


# ---------------------------------------------------------------- 표와 배열
tbl_src = rd('rtw8851b_rfk_table.c')
rfk_src = rd('rtw8851b_rfk.c')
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

USE = ['dadck_setup_defs', 'dadck_post_defs', 'dack_s0_1_defs', 'dack_s0_2_defs', 'dack_manual_off_defs', 'iqk_rxclk_others_defs',
       'iqk_txk_2ghz_defs', 'iqk_afebb_restore_defs', 'iqk_macbb_defs', 'iqk_macbb_bh_defs']

# 파일 맨 앞(들여쓰기 없음)의 `static const u32 이름[..] = {..};` 만 전역 배열. 함수 안(들여쓰기 있음)의 같은 이름 배열(`g_itqt` 등)은 따로 인터프리터가 읽는다.
arrays = {}
for m in re.finditer(r'^static const u32 (\w+)\[[^\]]*\]\s*=\s*\{(.*?)\};', rfk_src, re.S | re.M):
    arrays[m.group(1)] = [evexpr(x) for x in split_args(m.group(2))]

o = ['// made in Kim.T.W. 수정일 : 2026-12-20',
     '//! 전파 교정 표와 배열 (자동으로 만든 파일 — tools/gen_rfk.py). 값은 리눅스 `rtw8851b_rfk_table.c`·`rtw8851b_rfk.c` 에서 그대로.',
     '//! Copyright(c) 2022-2023  Realtek Corporation. SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽으로 옮김).',
     '#![allow(dead_code)]', '',
     'pub const OP_WRF: u8 = 0;', 'pub const OP_WM: u8 = 1;', 'pub const OP_WS: u8 = 2;', 'pub const OP_WC: u8 = 3;', 'pub const OP_DELAY: u8 = 4;', '',
     '/// 표 한 줄 (`rtw89_reg5_def`): 종류·RF 경로·주소·마스크·값 (DELAY 는 값 = µs)',
     '#[derive(Clone, Copy, Debug, PartialEq, Eq)]', 'pub struct Op {', '    pub kind: u8,', '    pub path: u8,', '    pub addr: u32,', '    pub mask: u32,', '    pub data: u32,', '}', '']
for n in USE:
    ops = tables['rtw8851b_' + n]
    o.append('pub static %s: [Op; %d] = [' % (n.upper(), len(ops)))
    for k, p, a, mk, d in ops:
        o.append('    Op { kind: %d, path: %d, addr: 0x%X, mask: 0x%X, data: 0x%X },' % (k, p, a, mk, d))
    o.append('];')
    o.append('')
# 2.4 GHz 에 쓰는 배열만 (5 GHz 용 a_* 는 쓰지 않는다)
for rn, nm in [('g_idxrxgain', 'G_IDXRXGAIN'), ('g_idxattc2', 'G_IDXATTC2'), ('g_idxrxagc', 'G_IDXRXAGC'), ('g_power_range', 'G_POWER_RANGE'),
               ('g_track_range', 'G_TRACK_RANGE'), ('g_gain_bb', 'G_GAIN_BB'), ('g_itqt', 'G_ITQT'), ('rtw8851b_backup_bb_regs', 'BACKUP_BB_REGS'),
               ('rtw8851b_backup_rf_regs', 'BACKUP_RF_REGS')]:
    a = arrays[rn]
    o.append('pub const %s: [u32; %d] = [%s];' % (nm, len(a), ', '.join('0x%X' % x for x in a)))
# `_iqk_2g_lok` 안에 든 함수 안 배열 (LOK 열 단계)
m = re.search(r'static bool _iqk_2g_lok\(.*?\n\}\n', rfk_src, re.S)
lok = {}
for mm in re.finditer(r'static const u32 (\w+)\[[^\]]*\]\s*=\s*\{(.*?)\};', m.group(0), re.S):
    lok[mm.group(1)] = [evexpr(x) for x in split_args(mm.group(2))]
for rn, nm in [('g_txbb', 'LOK_G_TXBB'), ('g_itqt', 'LOK_G_ITQT'), ('g_wa', 'LOK_G_WA')]:
    a = lok[rn]
    o.append('pub const %s: [u32; %d] = [%s];' % (nm, len(a), ', '.join('0x%X' % x for x in a)))
open('src/rfk_data.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(o) + '\n')
print('rfk_data.rs tables', len(USE))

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
        # 2.4 GHz · 20 MHz · 광대역(NB 아님) · SRAM 덤프 끔 (`_iqk_init` 의 값)
        self.iqk = Obj(iqk_band=[0, 0], iqk_bw=[0, 0], is_nbiqk=0, is_iqk_init=0, iqk_sram_en=0, iqk_times=ANY, iqk_fail_cnt=ANY)
        self.rtwdev = Obj(dbcc_en=0, is_tssi_mode=[0, 0], iqk=self.iqk)
        self.arrays = arrays
        # 읽어서 정해지는 값 중, 원본 흐름이 조건으로 쓰는 것만 값을 정해 준다 (나머지는 ANY)
        self.read_rf = {}      # RF 주소 -> 값
        self.read_bb = {}      # (BB 주소, 마스크) -> 값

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
        if name == 'rtw89_write_rf':
            a = [self.ev(x, scope) for x in args_toks[1:]]
            self.rec('R', a[0], a[1], a[2], a[3])
            return None
        if name == 'rtw89_phy_write32':
            a = [self.ev(x, scope) for x in args_toks[1:]]
            self.rec('B', 0, a[0], 0xFFFFFFFF, a[1])
            return None
        if name == 'rtw89_write32':
            a = [self.ev(x, scope) for x in args_toks[1:]]
            self.rec('M', 0, a[0], 0xFFFFFFFF, a[1])
            return None
        if name == 'rtw89_write32_mask':
            a = [self.ev(x, scope) for x in args_toks[1:]]
            self.rec('N', 0, a[0], a[1], a[2])
            return None
        if name == 'rtw89_rfk_parser':
            self.parser_tbl(args_toks[1][-1] if args_toks[1][0] != '&' else args_toks[1][1])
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
        if name == 'rtw89_read_rf':
            return self.read_rf.get(int(vals[2]), ANY) if not isinstance(vals[2], Any_) else ANY
        if name == 'rtw89_phy_read32_mask':
            if isinstance(vals[1], Any_) or isinstance(vals[2], Any_):
                return ANY
            return self.read_bb.get((int(vals[1]), int(vals[2])), ANY)
        if name in ('rtw89_read32', 'FIELD_GET', 'FIELD_GET_SIGNED', 'sign_extend32'):
            return ANY
        if name == 'rtw89_chan_get':
            return Obj(band_type=0, band_width=0)
        if name == '_rfk_restore_bb_reg':
            # 백업 값은 읽어서 정해지는 값 (포인터로 넘겨 받는 배열이라 해석기가 직접 하지 않고 배열 이름으로)
            for r in arrays['rtw8851b_backup_bb_regs']:
                self.rec('B', 0, r, 0xFFFFFFFF, ANY)
            return None
        if name == '_rfk_restore_rf_reg':
            for r in arrays['rtw8851b_backup_rf_regs']:
                self.rec('R', vals[2], r, 0xFFFFF, ANY)
            return None
        if name == '_iqk_check_cal':  # 기다림 성공(두 번 다 시간 안에 끝남)을 기준으로. 끝의 쓰기만 남는다
            self.rec('B', 0, const('R_NCTL_N1'), const('MASKBYTE0'), 0)
            return False
        params, body = func_def(name)
        sc = {}
        for p, v in zip(params, vals):
            sc[p] = v
        if name == '_iqk_sram':
            return self.sram_dump(params, body, sc)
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

    def sram_dump(self, params, body, sc):
        """`_iqk_sram`: 원본은 SRAM 색인을 320 번 바꿔 가며 읽어 로그만 남긴다. 읽기 값은 어디에도 쓰이지 않으므로, 색인 쓰기 두 묶음(0x9f+1 번씩)은 골든에서 뺀다.
        앞 5 줄(준비)과 뒤 2 줄(0 으로 되돌리기)만 남는다. 원본 줄 수가 달라지면 여기서 멈춘다."""
        n0 = len(self.ops)
        self.depth += 1
        try:
            self.run_block(body, 0, len(body), sc)
        finally:
            self.depth -= 1
        blk = self.ops[n0:]
        assert len(blk) == 5 + 160 + 160 + 2, len(blk)
        self.ops[n0:] = blk[:5] + blk[-2:]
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
                # 몸이 빈 case 는 다음 case 로 이어서 내려간다 (`case A: default: ...`)
                start = [(s_, e_) for _l, s_, e_ in cases].index(hit)
                try:
                    for s_, e_ in [(s_, e_) for _l, s_, e_ in cases][start:]:
                        self.run_block(toks, s_, e_, sc)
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
                if len(dt) > 1 and dt[1] == '[':
                    if '=' in dt and '{' in dt:
                        # 초기값이 있는 배열 (`static const u32 g_txbb[N] = {...}`): 값을 그대로 읽는다
                        a0 = dt.index('{')
                        a1 = len(dt) - 1 - dt[::-1].index('}')
                        sc[name] = [self.ev(x, sc) for x in split_toks(dt[a0 + 1:a1])]
                    elif dt.count('[') == 1:
                        # 한 줄짜리 배열: 칸마다 ANY, 원소 대입을 따라간다
                        try:
                            n = int(self.ev(dt[2:dt.index(']')], sc)) if dt[2] != ']' else 0
                        except Exception:
                            n = None
                        sc[name] = [ANY] * n if n else AnyList()
                    else:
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
                    r = self.ev(rhs, sc)
                    if opx == '=' and len(lhs) >= 4 and lhs[1] == '[' and lhs[-1] == ']' and isinstance(sc.get(lhs[0]), list):
                        # `ib[i] = ...` : 한 줄짜리 배열의 원소 대입
                        sc[lhs[0]][int(self.ev(lhs[2:-1], sc))] = r
                        return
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
            elif len(toks) == 2:
                raise Unsupported('증감 대상을 모름: ' + n)
            # 길이가 2 보다 크면 구조체 멤버 (`iqk_info->iqk_times++`): 읽어서 정하는 값이라 따라가지 않는다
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
        if k in defs:
            return const(k)
        if k == 'read_poll_timeout_atomic':
            return lambda *a: 0
        if k == 'sign_extend32':
            return lambda *a: ANY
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


def run_dpk_init():
    it = Interp()
    it.call('rtw8851b_dpk_init', [['rtwdev']], {'rtwdev': it.rtwdev})
    return it.ops


def run_aack():
    it = Interp()
    # 4 곳의 IBD 읽기가 모두 0 이 아님 → 첫 시도에서 끝 (`ib[0..3] != 0` 이면 break)
    it.read_rf[const('RR_IBD')] = 1
    it.call('rtw8851b_aack', [['rtwdev']], {'rtwdev': it.rtwdev})
    return it.ops


def run_rck():
    it = Interp()
    it.call('_rck', [['rtwdev'], ['0']], {'rtwdev': it.rtwdev})
    return it.ops


def run_dack():
    it = Interp()
    it.call('_dac_cal', [['rtwdev'], ['false']], {'rtwdev': it.rtwdev})
    return it.ops


def run_rxdck():
    it = Interp()
    it.call('_rx_dck', [['rtwdev'], ['0'], ['false'], ['0']], {'rtwdev': it.rtwdev})
    return it.ops


def run_iqk(flag):
    """flag = NCTL 결과 보고의 실패 비트 (0 이면 성공 가지, 1 이면 TXK·RXK 실패 가지)"""
    it = Interp()
    it.read_bb[(const('R_NCTL_RPT'), const('B_NCTL_RPT_FLG'))] = flag
    it.call('_iqk_init', [['rtwdev']], {'rtwdev': it.rtwdev})
    it.call('_iqk', [['rtwdev'], ['0'], ['false'], ['0']], {'rtwdev': it.rtwdev})
    return it.ops


g = ['// made in Kim.T.W. 수정일 : 2026-12-20',
     '//! 원본 C 를 해석해서 얻은 레지스터 쓰기 순서 (자동으로 만든 파일 — tools/gen_rfk.py). 시험 전용.',
     '#![allow(dead_code)]', '',
     '/// 쓰기 한 줄: 종류 `b\'B\'` BB 마스크 쓰기 / `b\'R\'` RF 쓰기 / `b\'M\'` MAC 32비트 쓰기 / `b\'N\'` MAC 마스크 쓰기 / `b\'D\'` 지연(µs), 경로, 주소, 마스크, 값(`any` 면 읽어서 정해지는 값)',
     '#[derive(Clone, Copy, Debug)]', 'pub struct G {', '    pub k: u8,', '    pub p: u8,', '    pub a: u32,', '    pub m: u32,', '    pub v: u32,', '    pub any: bool,', '}', '']
for nm, fn in [('DPKINIT', run_dpk_init), ('AACK', run_aack), ('RCK', run_rck), ('DACK', run_dack), ('RXDCK', run_rxdck), ('IQK', lambda: run_iqk(0)), ('IQK_FAIL', lambda: run_iqk(1))]:
    ops = fn()
    g.append('pub static GOLD_%s: [G; %d] = [' % (nm, len(ops)))
    for k, p, a, m, v in ops:
        g.append('    G { k: b\'%s\', p: %d, a: 0x%X, m: 0x%X, v: 0x%X, any: %s },' % (k, p, a, m, 0 if v is None else v, 'true' if v is None else 'false'))
    g.append('];')
    g.append('')
    print('golden', nm, len(ops))
open('src/rfk_golden.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(g) + '\n')
