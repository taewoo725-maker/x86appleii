# made in Kim.T.W. 수정일 : 2026-12-20
# 송신 세기 표 만들기: 리눅스 rtw89 의 8851B 송신 세기 원본(by-rate·limit·limit_ru 표, 한국 규제 도메인 값, efuse 구조체 칸 위치, 기준값 식)을 읽어
#   src/txpwr_data.rs  (실제 코드가 쓰는 상수: 2.4 GHz 1~13 채널만)
#   src/txpwr_golden.rs (시험 전용: 원본 함수 `rtw89_phy_set_txpwr_*` 의 흐름을 파이썬이 따라가 얻은 레지스터 값 — 상한 없는 "원본 그대로" 값)
# 을 만든다. 5 GHz·6 GHz·40 MHz 이상은 만들지 않는다 (마스터님 결정: 5 GHz 는 아주 나중).
# 쓰는 법 (크레이트 폴더에서):  python -I tools/gen_txpwr.py "<rtw89 소스 폴더>"
# 원본: Linux rtw89 (SPDX GPL-2.0 OR BSD-3-Clause, Copyright(c) 2019-2023 Realtek Corporation) — BSD-3-Clause 쪽으로 옮김.
# 8851B 는 RF 경로 하나(1×1)라 by-rate 7칸·limit 10칸·limit_ru 6칸이고, RFE 종류 2 는 `_type2` 표를 쓴다(core.c `rtw89_core_setup_rfe_parms`) — 두 벌 모두 만든다.
import re, sys, os

src = sys.argv[1]


def rd(n):
    return open(os.path.join(src, n), encoding='utf-8', errors='replace').read()


core_h, table_c, common_h, common_c, b_c, phy_h, regd_c, reg_h = (
    rd('core.h'), rd('rtw8851b_table.c'), rd('rtw8851b.h'), rd('rtw8851b.c'), rd('rtw8851b.c'), rd('phy.h'), rd('regd.c'), rd('reg.h'))


def enum_of(text, name):
    m = re.search(r'enum\s+' + name + r'\s*\{(.*?)\};', text, re.S)
    d, prev = {}, -1
    for raw in re.sub(r'/\*.*?\*/', '', m.group(1), flags=re.S).split('\n'):
        raw = re.sub(r'//.*', '', raw).strip().rstrip(',').strip()
        if not raw:
            continue
        a = re.match(r'^(\w+)\s*(?:=\s*(.+))?$', raw)
        n, e = a.group(1), a.group(2)
        if e is None:
            prev += 1
        else:
            e = e.strip()
            prev = int(e, 0) if re.fullmatch(r'0x[0-9a-fA-F]+|\d+', e) else d[e] if e in d else eval(re.sub(r'\b[A-Za-z_]\w*\b', lambda x: str(d[x.group(0)]), e))
        d[n] = prev
    return d


REGD = enum_of(core_h, 'rtw89_regulation_type')
RS = enum_of(core_h, 'rtw89_rate_section')
NSS = enum_of(core_h, 'rtw89_nss')
BW_SEC = enum_of(phy_h, 'rtw89_bandwidth_section_num_ax')
RU = enum_of(core_h, 'rtw89_ru_bandwidth')
OFS = enum_of(core_h, 'rtw89_rate_offset_indexes')
RATE_NUM = enum_of(core_h, 'rtw89_rate_num')
assert REGD['RTW89_WW'] == 0

# ---- 한국 도메인 = regd.c 의 COUNTRY_REGD("KR", 2G, 5G, 6G, ...) 의 2G 칸
m = re.search(r'COUNTRY_REGD\("KR",\s*(\w+),\s*(\w+),\s*(\w+),', regd_c)
KR_2G = REGD[m.group(1)]
assert m.group(1) == 'RTW89_KCC'

# ---- 칩 정보 (단위 자리: 1/2^factor dB)
F = {k: int(re.search(r'\.txpwr_factor_' + k + r'\s*=\s*(\d+)', b_c).group(1)) for k in ('bb', 'rf', 'mac')}
SAR_MAX = int(re.search(r'#define RTW89_SAR_TXPWR_MAC_MAX\s+(\d+)', rd('sar.h')).group(1))
PAGE_LMT = int(re.search(r'#define RTW89_TXPWR_LMT_PAGE_SIZE_AX\s+(\d+)', phy_h).group(1))
PAGE_RU = int(re.search(r'#define RTW89_TXPWR_LMT_RU_PAGE_SIZE_AX\s+(\d+)', phy_h).group(1))
RF_PATHS = 1  # rtw8851b.c: .rf_path_num = 1
assert re.search(r'\.rf_path_num\s*=\s*1', b_c)
TBL = ['', '_type2']  # 0 = 기본(`dflt_parms`), 1 = RFE 종류 2 (`rtw89_8851b_rfe_parms_type2`)
assert re.search(r'\.rfe_type\s*=\s*2', table_c)


def rf_to_mac(v):
    return v >> (F['rf'] - F['mac'])


def dbm_to_mac_clamp(d):
    return max(-64, min(63, d << F['mac']))


# ---- by-rate 표 (원본 rtw89_phy_load_txpwr_byrate 를 따라 함: desc.ofdma = 0, 대역 0 = 2G)
def load_byr(name):
    body = re.search(name + r'\[\] = \{(.*?)\n\};', table_c, re.S).group(1)
    out = {}  # (rs, nss, idx) -> s8
    for band, nss, rs, shf, ln, data in re.findall(r'\{\s*(\d+),\s*(\d+),\s*(\d+),\s*(\d+),\s*(\d+),\s*(0x[0-9a-fA-F]+),?\s*\}', body):
        band, nss, rs, shf, ln, data = int(band), int(nss), int(rs), int(shf), int(ln), int(data, 16)
        if band != 0:
            continue
        for i in range(ln):
            v = (data >> (8 * i)) & 0xff
            out[(rs, nss, shf + i)] = v - 256 if v > 127 else v
    assert len(re.findall(r'\{\s*\d+,', body)) == len(re.findall(r'\{\s*(\d+),\s*(\d+),\s*(\d+),\s*(\d+),\s*(\d+),\s*(0x[0-9a-fA-F]+),?\s*\}', body))
    return out


BYR = [load_byr(r'rtw89_8851b_txpwr_byrate' + s) for s in TBL]


def byrate(t, rs, nss, idx):  # 원본 rtw89_phy_read_txpwr_byrate (대역 2G, bw 0) → 맥 단위
    return rf_to_mac(BYR[t].get((rs, nss, idx), 0))


# ---- limit / limit_ru 표 (지정 초기화 `[a][b]..[ch] = v`)
def desig(name):
    m = re.search(name + r'\[.*?\]\s*=\s*\{(.*?)\n\};', table_c, re.S)
    out = {}
    for ent in re.finditer(r'((?:\[\w+\])+)\s*=\s*(-?\d+),', m.group(1)):
        idx = [x for x in re.findall(r'\[(\w+)\]', ent.group(1))]
        idx = tuple(REGD[x] if x in REGD else int(x) for x in idx)
        assert idx not in out, idx
        out[idx] = int(ent.group(2))
    return out


LMTS = [desig(r'rtw89_8851b_txpwr_lmt_2g' + s) for s in TBL]        # [bw][ntx][rs][bf][regd][ch]
LMT_RUS = [desig(r'rtw89_8851b_txpwr_lmt_ru_2g' + s) for s in TBL]  # [ru][ntx][regd][ch]
assert all(len(k) == 6 for L in LMTS for k in L) and all(len(k) == 4 for L in LMT_RUS for k in L)
TXSHAPE = desig(r'rtw89_8851b_tx_shape_lmt')  # [band][rs][regd]
SHAPE_CCK = TXSHAPE.get((0, RS['RTW89_RS_CCK'], KR_2G), 0)
SHAPE_OFDM = TXSHAPE.get((0, RS['RTW89_RS_OFDM'], KR_2G), 0)


def lmt_read(t, bw, ntx, rs, bf, chi):  # 원본 rtw89_phy_read_txpwr_limit (대역 2G, 안테나 이득·SAR·TPE 없음)
    v = LMTS[t].get((bw, ntx, rs, bf, KR_2G, chi), 0)
    if v == 0:
        v = LMTS[t].get((bw, ntx, rs, bf, REGD['RTW89_WW'], chi), 0)
    lmt = rf_to_mac(min(v, 127))
    cstr = dbm_to_mac_clamp(127)
    return min(lmt, SAR_MAX, cstr)


def ru_read(t, ru, ntx, chi):  # 원본 rtw89_phy_read_txpwr_limit_ru
    v = LMT_RUS[t].get((ru, ntx, KR_2G, chi), 0)
    if v == 0:
        v = LMT_RUS[t].get((ru, ntx, REGD['RTW89_WW'], chi), 0)
    return min(rf_to_mac(min(v, 127)), SAR_MAX, dbm_to_mac_clamp(127))


def le32(bs):
    return sum((b & 0xff) << (8 * i) for i, b in enumerate(bs))


# ---- 원본 흐름 (한 채널 = 20 MHz 2.4 GHz)
RS_IDX_NUM = {RS['RTW89_RS_CCK']: RATE_NUM['RTW89_RATE_CCK_NUM'], RS['RTW89_RS_OFDM']: RATE_NUM['RTW89_RATE_OFDM_NUM'],
              RS['RTW89_RS_MCS']: RATE_NUM['RTW89_RATE_MCS_NUM_AX'], RS['RTW89_RS_HEDCM']: RATE_NUM['RTW89_RATE_HEDCM_NUM']}
RS_NSS_NUM = {RS['RTW89_RS_CCK']: 1, RS['RTW89_RS_OFDM']: 1, RS['RTW89_RS_MCS']: NSS['RTW89_NSS_NUM'], RS['RTW89_RS_HEDCM']: NSS['RTW89_NSS_HEDCM_NUM']}


def flow_byrate(t):
    words = []
    for nss in range(RF_PATHS):
        for rs in (RS['RTW89_RS_CCK'], RS['RTW89_RS_OFDM'], RS['RTW89_RS_MCS'], RS['RTW89_RS_HEDCM']):
            if nss >= RS_NSS_NUM[rs]:
                continue
            v = []
            for idx in range(RS_IDX_NUM[rs]):
                v.append(byrate(t, rs, nss, idx))
                if (idx + 1) % 4 == 0:
                    words.append(le32(v))
                    v = []
    return words


def flow_offset(t):
    v = [byrate(t, RS['RTW89_RS_OFFSET'], 0, i) for i in range(OFS['RTW89_RATE_OFFSET_NUM_AX'])]
    assert len(v) == 5
    return sum((x & 0xf) << (4 * i) for i, x in enumerate(v))


def struct_fields(text, name):
    m = re.search(r'struct\s+' + name + r'\s*\{(.*?)\};', text, re.S)
    out = []
    for ln in m.group(1).split(';'):
        a = re.match(r'\s*s8\s+(\w+)((?:\[\w+\])*)', ln)
        if a:
            dims = [int(x) if x.isdigit() else {**BW_SEC, 'RTW89_BF_NUM': 2, 'RTW89_RU_SEC_NUM_AX': 8}[x] for x in re.findall(r'\[(\w+)\]', a.group(2))]
            n = 1
            for d in dims:
                n *= d
            out.append((a.group(1), n))
    return out


LIMIT_LAYOUT = struct_fields(phy_h, 'rtw89_txpwr_limit_ax')
RU_LAYOUT = struct_fields(phy_h, 'rtw89_txpwr_limit_ru_ax')
assert sum(n for _, n in LIMIT_LAYOUT) == PAGE_LMT and sum(n for _, n in RU_LAYOUT) == PAGE_RU
OFF = {}
o = 0
for n, c in LIMIT_LAYOUT:
    OFF[n] = o
    o += c
ROFF = {}
o = 0
for n, c in RU_LAYOUT:
    ROFF[n] = o
    o += c
BW20, BW40 = 0, 1  # rtw89_channel_width: 20M = 0, 40M = 1 (2G 표의 첫 칸)
assert re.search(r'RTW89_CHANNEL_WIDTH_20\s*=\s*0', core_h) or re.search(r'RTW89_CHANNEL_WIDTH_20,', core_h)


def flow_limit(t, chi):
    words = []
    for ntx in range(RF_PATHS):
        page = [0] * PAGE_LMT  # memset 0
        for bf in range(2):
            page[OFF['cck_20m'] + bf] = lmt_read(t, BW20, ntx, RS['RTW89_RS_CCK'], bf, chi)
            page[OFF['cck_40m'] + bf] = lmt_read(t, BW40, ntx, RS['RTW89_RS_CCK'], bf, chi)
            page[OFF['ofdm'] + bf] = lmt_read(t, BW20, ntx, RS['RTW89_RS_OFDM'], bf, chi)
            page[OFF['mcs_20m'] + bf] = lmt_read(t, BW20, ntx, RS['RTW89_RS_MCS'], bf, chi)  # mcs_20m[0][bf]
        for j in range(0, PAGE_LMT, 4):
            words.append(le32(page[j:j + 4]))
    return words


def flow_ru(t, chi):
    words = []
    for ntx in range(RF_PATHS):
        page = [0] * PAGE_RU
        page[ROFF['ru26']] = ru_read(t, RU['RTW89_RU26'], ntx, chi)
        page[ROFF['ru52']] = ru_read(t, RU['RTW89_RU52'], ntx, chi)
        page[ROFF['ru106']] = ru_read(t, RU['RTW89_RU106'], ntx, chi)
        for j in range(0, PAGE_RU, 4):
            words.append(le32(page[j:j + 4]))
    return words


# ---- 기준값 (rtw8851b_bb_cal_txpwr_ref, ref = 0, 안테나 이득·SAR 차이 = 0)
ref_c = common_c
tssi16 = int(re.search(r'tssi_16dbm_cw\s*=\s*(0x[0-9a-fA-F]+)', ref_c).group(1), 16)
base0 = int(re.search(r'base_cw_0db\s*=\s*(0x[0-9a-fA-F]+)', ref_c).group(1), 16)
ofst_ofdm = int(re.search(r'ofst_ofdm\s*=\s*(0x[0-9a-fA-F]+)', ref_c).group(1), 16)
ofst_cck = int(re.search(r'ofst_cck\s*=\s*(0x[0-9a-fA-F]+)', ref_c).group(1), 16)
ref_addr = [int(x, 16) for x in re.search(r'\baddr\[RF_PATH_NUM_8851B\] = \{(0x\w+)\}', ref_c).groups()]
assert (ref_addr, ofst_ofdm, ofst_cck) == ([0x5800], 4, 8)


def bit_masks(name):
    m = re.search(r'#define\s+' + name + r'\s+GENMASK\((\d+),\s*(\d+)\)', reg_h)
    return int(m.group(1)), int(m.group(2))


TS_HI, TS_LO = bit_masks('B_DPD_TSSI_CW')
PW_HI, PW_LO = bit_masks('B_DPD_PWR_CW')
RF_HI, RF_LO = bit_masks('B_DPD_REF')
assert (RF_LO, PW_LO, TS_LO) == (0, 9, 18)


def cal_ref(ref, dec):
    s10_3 = (ref << 1) + (base0 << 3) - dec
    bb = s10_3 & 7
    rf = (s10_3 >> 3) & 0x3f  # GENMASK(8, 3)
    rf = max(15, min(63, rf))
    pwr_cw = (rf << 3) | bb
    tssi = ((tssi16 + (ref << 1) - (16 << 3)) - dec) & 0xffffffff
    return ((tssi & ((1 << (TS_HI - TS_LO + 1)) - 1)) << TS_LO) | ((pwr_cw & ((1 << (PW_HI - PW_LO + 1)) - 1)) << PW_LO) | (ref & ((1 << (RF_HI - RF_LO + 1)) - 1))


REF_VAL = cal_ref(0, 0)

# ---- efuse 구조체 칸 위치 (rtw8851b.h, __packed)
CONST = {'ETH_ALEN': 6}
for n in ('TSSI_CCK_CH_GROUP_NUM', 'TSSI_MCS_2G_CH_GROUP_NUM', 'TSSI_MCS_5G_CH_GROUP_NUM'):
    CONST[n] = int(re.search(r'#define ' + n + r'\s+(\d+)', core_h).group(1))
SIZES = {'u8': 1, 's8': 1, 'u16': 2, 's16': 2}


def layout(name, base_text):
    m = re.search(r'struct\s+' + name + r'\s*\{(.*?)\n\}\s*(?:__packed)?;', base_text, re.S)
    body = m.group(1)
    fields = {}
    off = 0
    bitpos = None  # (바이트 시작 위치, 쓴 비트 수)
    # 한 줄씩: 중첩 union 은 따로 처리
    body = re.sub(r'union\s*\{(.*?)\};', lambda u: '@UNION[' + u.group(1).replace('\n', ' ').replace(';', ',') + ']@;', body, flags=re.S)
    for ln in [x.strip() for x in body.split(';') if x.strip()]:
        if ln.startswith('@UNION['):
            sizes = []
            for sub in re.findall(r'struct\s+(\w+)\s+(\w+)', ln):
                sz, _ = layout(sub[0], base_text)
                sizes.append(sz)
                fields[sub[1] + '@union'] = off
            off += max(sizes)
            bitpos = None
            continue
        a = re.match(r'(u8|s8|u16|s16)\s+(\w+)\s*:\s*(\d+)$', ln)
        if a:
            w = int(a.group(3))
            if bitpos is None or bitpos[1] + w > 8:
                bitpos = (off, 0)
                off += 1
            fields[a.group(2)] = (bitpos[0], bitpos[1], w)
            bitpos = (bitpos[0], bitpos[1] + w)
            continue
        bitpos = None
        a = re.match(r'(u8|s8|u16|s16)\s+(\w+)(?:\[(\w+)\])?$', ln)
        if a:
            n = CONST.get(a.group(3), None) if a.group(3) and not a.group(3).startswith('0x') and not a.group(3).isdigit() else (int(a.group(3), 0) if a.group(3) else 1)
            fields[a.group(2)] = off
            off += SIZES[a.group(1)] * n
            continue
        a = re.match(r'struct\s+(\w+)\s+(\w+)$', ln)
        if a:
            sz, sub = layout(a.group(1), base_text)
            fields[a.group(2)] = off
            for k, v in sub.items():
                fields[a.group(2) + '.' + k] = (v + off) if isinstance(v, int) else (v[0] + off,) + v[1:]
            off += sz
            continue
        raise SystemExit('모르는 줄: ' + ln)
    return off, fields


_, EF = layout('rtw8851b_efuse', common_h)
# union 안 e (PCIe) mac_addr 위치 = union 시작
MAC_PCIE = EF['e@union']

# ---- 출력: 코드가 쓰는 상수
KCC, WW = KR_2G, REGD['RTW89_WW']
CHN = 13
fmt = lambda l: '[' + ', '.join(str(x) for x in l) + ']'
DFIR = {}
for nm in ('flat', 'sharp', 'sharp_14'):
    mm = re.search(r'__DECL_DFIR_PARAM\(' + nm + r',\s*(.*?)\);', b_c, re.S)
    DFIR[nm] = [int(x, 16) for x in re.findall(r'0x[0-9A-Fa-f]+', mm.group(1))]
    assert len(DFIR[nm]) == 8
o = ['// made in Kim.T.W. 수정일 : 2026-12-20',
     '//! 8851B 송신 세기 원본 표 (2.4 GHz 1~13 채널, 한국 규제 도메인 KCC 와 세계 공통 WW 만) — 생성된 파일, 손으로 고치지 말 것 (`tools/gen_txpwr.py`).',
     '//! 원본: 리눅스 rtw89 `rtw8851b_table.c`(by-rate `rtw89_8851b_txpwr_byrate[_type2]`, `rtw89_8851b_txpwr_lmt_2g[_type2]`, `rtw89_8851b_txpwr_lmt_ru_2g[_type2]`, tx_shape), `rtw8851b.h`(efuse 구조체), `rtw8851b.c`(기준값·DFIR),',
     '//! Copyright(c) 2022-2023 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽). 값은 **원본 단위 그대로(1/4 dB, "RF 단위")** 이다. 상한은 `txpwr.rs` 가 따로 씌운다.',
     '//! 표는 두 벌: 0 = 기본(`dflt_parms`), 1 = RFE 종류 2 (`rtw89_8851b_rfe_parms_type2`) — `rtw89_core_setup_rfe_parms` 가 efuse 의 `rfe_type == 2` 일 때만 두 번째를 고른다.',
     '', '/// 원본 단위 비트 이동: RF 단위(1/%d dB) → MAC 단위(1/%d dB)' % (1 << F['rf'], 1 << F['mac']),
     'pub const RF_TO_MAC_SHIFT: u32 = %d;' % (F['rf'] - F['mac']),
     'pub const MAC_UNITS_PER_DB: i32 = %d;' % (1 << F['mac']),
     'pub const SAR_MAC_MAX: i8 = %d;' % SAR_MAX,
     'pub const LMT_PAGE: usize = %d;' % PAGE_LMT, 'pub const LMT_RU_PAGE: usize = %d;' % PAGE_RU,
     'pub const OFF_CCK_20M: usize = %d;' % OFF['cck_20m'], 'pub const OFF_CCK_40M: usize = %d;' % OFF['cck_40m'],
     'pub const OFF_OFDM: usize = %d;' % OFF['ofdm'], 'pub const OFF_MCS_20M0: usize = %d;' % OFF['mcs_20m'],
     'pub const OFF_RU26: usize = %d;' % ROFF['ru26'], 'pub const OFF_RU52: usize = %d;' % ROFF['ru52'], 'pub const OFF_RU106: usize = %d;' % ROFF['ru106'],
     'pub const REF_VALUE: u32 = 0x%X;  // set_txpwr_ref(ref = 0) 가 BB 에 쓰는 값 (TSSI_CW|PWR_CW|REF)' % REF_VAL,
     'pub const REF_ADDR: [u32; 1] = [0x%X];' % ref_addr[0],
     'pub const REF_OFST_OFDM: u32 = %d;' % ofst_ofdm, 'pub const REF_OFST_CCK: u32 = %d;' % ofst_cck,
     'pub const TXSHAPE_OFDM_KCC: u32 = %d;  // `rtw89_get_tx_shape_idx(2G, OFDM)`, 한국 도메인' % SHAPE_OFDM,
     'pub const TXSHAPE_CCK_KCC: u32 = %d;  // 같은 CCK (0 = flat DFIR, 그 밖 = sharp)' % SHAPE_CCK,
     '/// `rtw8851b_bb_set_tx_shape_dfir` 의 8 칸 (`R_TXFIR0` 부터 4 바이트씩, 전체 마스크)',
     'pub const DFIR_FLAT: [u32; 8] = [%s];' % ', '.join('0x%08X' % x for x in DFIR['flat']),
     'pub const DFIR_SHARP: [u32; 8] = [%s];' % ', '.join('0x%08X' % x for x in DFIR['sharp']), '']
byt = lambda t, rs, n, c, s=0: [BYR[t].get((rs, s, i), 0) for i in range(n)]
o += ['/// by-rate 표 (원본 RF 단위 = 1/4 dB), 경로 A(`nss` 0) 만: [표 2][CCK 4 / OFDM 8 / MCS 12 / HEDCM 4 / 오프셋 5]']
o += ['pub const BYR_CCK: [[i8; 4]; 2] = [%s];' % ', '.join(fmt([BYR[t].get((RS['RTW89_RS_CCK'], 0, i), 0) for i in range(4)]) for t in range(2)),
      'pub const BYR_OFDM: [[i8; 8]; 2] = [%s];' % ', '.join(fmt([BYR[t].get((RS['RTW89_RS_OFDM'], 0, i), 0) for i in range(8)]) for t in range(2)),
      'pub const BYR_MCS: [[i8; 12]; 2] = [%s];' % ', '.join(fmt([BYR[t].get((RS['RTW89_RS_MCS'], 0, i), 0) for i in range(12)]) for t in range(2)),
      'pub const BYR_HEDCM: [[i8; 4]; 2] = [%s];' % ', '.join(fmt([BYR[t].get((RS['RTW89_RS_HEDCM'], 0, i), 0) for i in range(4)]) for t in range(2)),
      'pub const BYR_OFFSET: [[i8; 5]; 2] = [%s];' % ', '.join(fmt([BYR[t].get((RS['RTW89_RS_OFFSET'], 0, i), 0) for i in range(5)]) for t in range(2)), '']
# limit: 평탄 [t 2][bw 2][rs 3][bf 2][regd 2 (0 = WW, 1 = KCC)][ch 13] (ntx 0 만)
flat = []
for tt in range(2):
    for bw in range(2):
        for rs in range(3):
            for bf in range(2):
                for rg in (WW, KCC):
                    flat.append([LMTS[tt].get((bw, 0, rs, bf, rg, c), 0) for c in range(CHN)])
o += ['/// 한 줄 = 채널 1~13 (원본 RF 단위). 순서: [표 2][bw 2][rs 3 = CCK·OFDM·MCS][bf 2][도메인 2 = WW·KCC] (`ntx` 0 만 — 8851B 는 경로 하나). 0 = "표에 없음"(원본은 WW 로 대신)',
      'pub const LMT_2G_ROWS: usize = %d;' % len(flat), 'pub const LMT_2G: [[i8; %d]; LMT_2G_ROWS] = [' % CHN]
o += ['    %s,' % fmt(r) for r in flat] + ['];', '']
flat = []
for tt in range(2):
    for ru in range(3):
        for rg in (WW, KCC):
            flat.append([LMT_RUS[tt].get((ru, 0, rg, c), 0) for c in range(CHN)])
o += ['/// 순서: [표 2][ru 3 = 26·52·106][도메인 2 = WW·KCC] (`ntx` 0 만)', 'pub const LMT_RU_2G_ROWS: usize = %d;' % len(flat), 'pub const LMT_RU_2G: [[i8; %d]; LMT_RU_2G_ROWS] = [' % CHN]
o += ['    %s,' % fmt(r) for r in flat] + ['];', '']
def ef(n):
    return EF[n]


o += ['// ---- efuse 논리 지도 안 칸 위치 (`struct rtw8851b_efuse`, __packed; 이 스크립트가 헤더에서 센 값)',
      'pub const EF_CHANNEL_PLAN: usize = 0x%X;' % ef('channel_plan'),
      'pub const EF_XTAL_K: usize = 0x%X;' % ef('xtal_k'),
      'pub const EF_RFE_TYPE: usize = 0x%X;' % ef('rfe_type'),
      'pub const EF_COUNTRY: usize = 0x%X;' % ef('country_code'),
      'pub const EF_MAC_PCIE: usize = 0x%X;' % MAC_PCIE,
      'pub const EF_TX_BB_SWING_2G: usize = 0x%X;' % ef('tx_bb_swing_2g'),
      'pub const EF_THERM: [usize; 1] = [0x%X];' % ef('path_a_therm'),
      'pub const EF_TSSI_CCK: [usize; 1] = [0x%X];  // 6칸' % ef('path_a_tssi.cck_tssi'),
      'pub const EF_TSSI_MCS2G: [usize; 1] = [0x%X];  // 5칸' % ef('path_a_tssi.bw40_tssi'),
      'pub const EF_A_CCK_PWR_IDX: usize = 0x%X;  // 6칸' % ef('path_a_cck_pwr_idx'),
      'pub const EF_A_BW40_1TX_PWR_IDX: usize = 0x%X;  // 5칸' % ef('path_a_bw40_1tx_pwr_idx'),
      'pub const EF_A_PWR_DIFF: usize = 0x%X;  // 3바이트 (낮은 4비트 먼저): ofdm_1tx·bw20_1tx / bw20_2tx·bw40_2tx / cck_2tx·ofdm_2tx' % ef('path_a_ofdm_1tx_pwr_idx_diff')[0],
      'pub const EF_TSSI_CCK_N: usize = %d;' % CONST['TSSI_CCK_CH_GROUP_NUM'],
      'pub const EF_TSSI_MCS2G_N: usize = %d;' % CONST['TSSI_MCS_2G_CH_GROUP_NUM'], '']
for name in ('path_a_ofdm_1tx_pwr_idx_diff', 'path_a_bw20_1tx_pwr_idx_diff', 'path_a_bw20_2tx_pwr_idx_diff', 'path_a_bw40_2tx_pwr_idx_diff', 'path_a_cck_2tx_pwr_idx_diff', 'path_a_ofdm_2tx_pwr_idx_diff'):
    assert isinstance(EF[name], tuple)
assert EF['path_a_bw20_1tx_pwr_idx_diff'][0] == EF['path_a_ofdm_1tx_pwr_idx_diff'][0] and EF['path_a_bw40_2tx_pwr_idx_diff'][0] == EF['path_a_bw20_2tx_pwr_idx_diff'][0] == EF['path_a_ofdm_1tx_pwr_idx_diff'][0] + 1
assert EF['path_a_ofdm_2tx_pwr_idx_diff'][0] == EF['path_a_ofdm_1tx_pwr_idx_diff'][0] + 2
open('src/txpwr_data.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(o) + '\n')

# ---- 출력: 시험 전용 골든 (상한 없는 원본 값)
g = ['// made in Kim.T.W. 수정일 : 2026-12-20',
     '//! 시험 전용 골든 — 생성된 파일 (`tools/gen_txpwr.py`). 원본 `rtw89_phy_set_txpwr_byrate/offset/limit/limit_ru` + `set_txpwr_ref` 의 흐름을 파이썬이 따라가 얻은',
     '//! MAC 레지스터 값(상한 없는 "원본 그대로"). 한국(KCC), 2.4 GHz, 20 MHz, 채널 1~13, 경로 하나. 표 두 벌(0 = 기본, 1 = RFE 종류 2). 코드는 이 값에 상한을 씌워 쓴다.', '',
     'pub struct Gold { pub byrate: [u32; 7], pub offset: u32, pub limit: [u32; 10], pub ru: [u32; 6] }', '',
     'pub const GOLD_REF: u32 = 0x%X;' % REF_VAL, 'pub const GOLD: [[Gold; %d]; 2] = [' % CHN]
for tt in range(2):
    g.append('    [')
    for c in range(CHN):
        br, of, li, ru = flow_byrate(tt), flow_offset(tt), flow_limit(tt, c), flow_ru(tt, c)
        assert (len(br), len(li), len(ru)) == (7, 10, 6), (len(br), len(li), len(ru))
        g.append('        Gold { byrate: [%s], offset: 0x%X, limit: [%s], ru: [%s] },' % (', '.join('0x%08X' % x for x in br), of, ', '.join('0x%08X' % x for x in li), ', '.join('0x%08X' % x for x in ru)))
    g.append('    ],')
g += ['];', '']
open('src/txpwr_golden.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(g))
print('KR 2G regd =', KR_2G, 'ref = 0x%X' % REF_VAL, 'mac pcie = 0x%X' % MAC_PCIE, 'xtal_k = 0x%X' % EF['xtal_k'], 'country = 0x%X' % EF['country_code'], 'rfe = 0x%X' % EF['rfe_type'])
for tt in range(2):
    print('byrate words', tt, [hex(x) for x in flow_byrate(tt)])
    print('limit ch6', [hex(x) for x in flow_limit(tt, 5)])
    print('ru ch6', [hex(x) for x in flow_ru(tt, 5)])
