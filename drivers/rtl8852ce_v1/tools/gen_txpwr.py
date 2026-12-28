# made in Kim.T.W. 수정일 : 2026-12-20
# 송신 세기 표 만들기: 리눅스 rtw89 의 8852C 송신 세기 원본(by-rate·limit·limit_ru 표, 한국 규제 도메인 값, efuse 구조체 칸 위치, 기준값 식)을 읽어
#   src/txpwr_data.rs  (실제 코드가 쓰는 상수: 2.4 GHz 1~13 채널만)
#   src/txpwr_golden.rs (시험 전용: 원본 함수 `rtw89_phy_set_txpwr_*` 의 흐름을 파이썬이 따라가 얻은 레지스터 값 — 상한 없는 "원본 그대로" 값)
# 을 만든다. 5 GHz·6 GHz·40 MHz 이상은 만들지 않는다 (마스터님 결정: 5 GHz 는 아주 나중).
# 쓰는 법 (크레이트 폴더에서):  python -I tools/gen_txpwr.py "<rtw89 소스 폴더>"
# 원본: Linux rtw89 (SPDX GPL-2.0 OR BSD-3-Clause, Copyright(c) 2019-2022 Realtek Corporation) — BSD-3-Clause 쪽으로 옮김.
import re, sys, os

src = sys.argv[1]


def rd(n):
    return open(os.path.join(src, n), encoding='utf-8', errors='replace').read()


core_h, table_c, common_h, common_c, b_c, phy_h, regd_c, reg_h = (
    rd('core.h'), rd('rtw8852c_table.c'), rd('rtw8852c.h'), rd('rtw8852c.c'), rd('rtw8852c.c'), rd('phy.h'), rd('regd.c'), rd('reg.h'))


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
RF_PATHS = 2  # rtw8852c.c: .rf_path_num = 2
assert re.search(r'\.rf_path_num\s*=\s*2', b_c)


def rf_to_mac(v):
    return v >> (F['rf'] - F['mac'])


def dbm_to_mac_clamp(d):
    return max(-64, min(63, d << F['mac']))


# ---- by-rate 표 (원본 rtw89_phy_load_txpwr_byrate 를 따라 함: desc.ofdma = 0, 대역 0 = 2G)
body = re.search(r'rtw89_8852c_txpwr_byrate\[\] = \{(.*?)\n\};', table_c, re.S).group(1)
byr = {}  # (rs, nss, idx) -> s8
for band, nss, rs, shf, ln, data in re.findall(r'\{\s*(\d+),\s*(\d+),\s*(\d+),\s*(\d+),\s*(\d+),\s*(0x[0-9a-fA-F]+),?\s*\}', body):
    band, nss, rs, shf, ln, data = int(band), int(nss), int(rs), int(shf), int(ln), int(data, 16)
    if band != 0:
        continue
    for i in range(ln):
        v = (data >> (8 * i)) & 0xff
        byr[(rs, nss, shf + i)] = v - 256 if v > 127 else v
assert len(re.findall(r'\{\s*\d+,', body)) == len(re.findall(r'\{\s*(\d+),\s*(\d+),\s*(\d+),\s*(\d+),\s*(\d+),\s*(0x[0-9a-fA-F]+),?\s*\}', body))


def byrate(rs, nss, idx):  # 원본 rtw89_phy_read_txpwr_byrate (대역 2G, bw 0) → 맥 단위
    return rf_to_mac(byr.get((rs, nss, idx), 0))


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


LMT = desig(r'rtw89_8852c_txpwr_lmt_2g')      # [bw][ntx][rs][bf][regd][ch]
LMT_RU = desig(r'rtw89_8852c_txpwr_lmt_ru_2g')  # [ru][ntx][regd][ch]
assert all(len(k) == 6 for k in LMT) and all(len(k) == 4 for k in LMT_RU)
TXSHAPE = desig(r'rtw89_8852c_tx_shape_lmt')  # [band][rs][regd]
SHAPE_CCK = TXSHAPE.get((0, RS['RTW89_RS_CCK'], KR_2G), 0)
SHAPE_OFDM = TXSHAPE.get((0, RS['RTW89_RS_OFDM'], KR_2G), 0)


def lmt_read(bw, ntx, rs, bf, chi):  # 원본 rtw89_phy_read_txpwr_limit (대역 2G, 안테나 이득·SAR·TPE 없음)
    v = LMT.get((bw, ntx, rs, bf, KR_2G, chi), 0)
    if v == 0:
        v = LMT.get((bw, ntx, rs, bf, REGD['RTW89_WW'], chi), 0)
    lmt = rf_to_mac(min(v, 127))
    cstr = dbm_to_mac_clamp(127)
    return min(lmt, SAR_MAX, cstr)


def ru_read(ru, ntx, chi):  # 원본 rtw89_phy_read_txpwr_limit_ru
    v = LMT_RU.get((ru, ntx, KR_2G, chi), 0)
    if v == 0:
        v = LMT_RU.get((ru, ntx, REGD['RTW89_WW'], chi), 0)
    return min(rf_to_mac(min(v, 127)), SAR_MAX, dbm_to_mac_clamp(127))


def le32(bs):
    return sum((b & 0xff) << (8 * i) for i, b in enumerate(bs))


# ---- 원본 흐름 (한 채널 = 20 MHz 2.4 GHz)
RS_IDX_NUM = {RS['RTW89_RS_CCK']: RATE_NUM['RTW89_RATE_CCK_NUM'], RS['RTW89_RS_OFDM']: RATE_NUM['RTW89_RATE_OFDM_NUM'],
              RS['RTW89_RS_MCS']: RATE_NUM['RTW89_RATE_MCS_NUM_AX'], RS['RTW89_RS_HEDCM']: RATE_NUM['RTW89_RATE_HEDCM_NUM']}
RS_NSS_NUM = {RS['RTW89_RS_CCK']: 1, RS['RTW89_RS_OFDM']: 1, RS['RTW89_RS_MCS']: NSS['RTW89_NSS_NUM'], RS['RTW89_RS_HEDCM']: NSS['RTW89_NSS_HEDCM_NUM']}


def flow_byrate():
    words = []
    for nss in range(RF_PATHS):
        for rs in (RS['RTW89_RS_CCK'], RS['RTW89_RS_OFDM'], RS['RTW89_RS_MCS'], RS['RTW89_RS_HEDCM']):
            if nss >= RS_NSS_NUM[rs]:
                continue
            v = []
            for idx in range(RS_IDX_NUM[rs]):
                v.append(byrate(rs, nss, idx))
                if (idx + 1) % 4 == 0:
                    words.append(le32(v))
                    v = []
    return words


def flow_offset():
    v = [byrate(RS['RTW89_RS_OFFSET'], 0, i) for i in range(OFS['RTW89_RATE_OFFSET_NUM_AX'])]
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


def flow_limit(chi):
    words = []
    for ntx in range(RF_PATHS):
        page = [0] * PAGE_LMT  # memset 0
        for bf in range(2):
            page[OFF['cck_20m'] + bf] = lmt_read(BW20, ntx, RS['RTW89_RS_CCK'], bf, chi)
            page[OFF['cck_40m'] + bf] = lmt_read(BW40, ntx, RS['RTW89_RS_CCK'], bf, chi)
            page[OFF['ofdm'] + bf] = lmt_read(BW20, ntx, RS['RTW89_RS_OFDM'], bf, chi)
            page[OFF['mcs_20m'] + bf] = lmt_read(BW20, ntx, RS['RTW89_RS_MCS'], bf, chi)  # mcs_20m[0][bf]
        for j in range(0, PAGE_LMT, 4):
            words.append(le32(page[j:j + 4]))
    return words


def flow_ru(chi):
    words = []
    for ntx in range(RF_PATHS):
        page = [0] * PAGE_RU
        page[ROFF['ru26']] = ru_read(RU['RTW89_RU26'], ntx, chi)
        page[ROFF['ru52']] = ru_read(RU['RTW89_RU52'], ntx, chi)
        page[ROFF['ru106']] = ru_read(RU['RTW89_RU106'], ntx, chi)
        for j in range(0, PAGE_RU, 4):
            words.append(le32(page[j:j + 4]))
    return words


# ---- efuse 구조체 칸 위치 (rtw8852c.h, __packed)
CONST = {'ETH_ALEN': 6, 'RTW89_EFUSE_SN_LEN': 5, 'RTW89_EFUSE_UUID_LEN': 16}
for n in ('TSSI_CCK_CH_GROUP_NUM', 'TSSI_MCS_2G_CH_GROUP_NUM', 'TSSI_MCS_5G_CH_GROUP_NUM', 'TSSI_MCS_6G_CH_GROUP_NUM'):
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


_, EF = layout('rtw8852c_efuse', common_h)
# union 안 e (PCIe) mac_addr 위치 = union 시작
MAC_PCIE = EF['e@union']



# ---- 기준값 (rtw8852c_bb_cal_txpwr_ref · rtw8852c_set_txpwr_ref, ref = 0, 안테나 이득 차이 = 0)
def fn_body(text, name):
    m = re.search(r'\n(?:static\s+)?(?:u32|void)\s*\n?\s*' + name + r'\(.*?\n\}\n', text, re.S)
    return m.group(0)


cal_c = fn_body(b_c, 'rtw8852c_bb_cal_txpwr_ref')
ref_fn = fn_body(b_c, 'rtw8852c_set_txpwr_ref')
base0 = int(re.search(r'u8 base_cw_0db = (0x[0-9a-fA-F]+);', cal_c).group(1), 16)
tssi16 = int(re.search(r'u16 tssi_16dbm_cw = (0x[0-9a-fA-F]+);', cal_c).group(1), 16)
assert 'FIELD_GET(GENMASK(2, 0), pwr_s10_3)' in cal_c and 'FIELD_GET(GENMASK(8, 3), pwr_s10_3)' in cal_c
assert 'clamp_t(s16, rf_pwr_cw, 15, 63)' in cal_c and '(pwr_cw << 9)' in cal_c and '(tssi_ofst_cw << 18)' in cal_c and 'ref & GENMASK(8, 0)' in cal_c
assert '(ref << 1) + (s16)(base_cw_0db << 3) - pwr_ofst_decrease' in cal_c
ref_addr = [int(x, 16) for x in re.search(r'addr\[RF_PATH_NUM_8852C\] = \{(0x\w+),\s*(0x\w+)\}', ref_fn).groups()]
ref_mask = int(re.search(r'const u32 mask = (0x[0-9A-Fa-f]+);', ref_fn).group(1), 16)
ofst_ofdm = int(re.search(r'ofst_ofdm = (0x\w+);', ref_fn).group(1), 16)
ofst_cck = int(re.search(r'ofst_cck = (0x\w+);', ref_fn).group(1), 16)
assert (ref_addr, ref_mask, ofst_ofdm, ofst_cck) == ([0x5800, 0x7800], 0x7FFFFFF, 4, 8)
assert 'R_AX_PWR_RATE_CTRL,\n\t\t\t\t     GENMASK(27, 10), 0x0)' in ref_fn
assert 'ofst_dec[RF_PATH_A] = pwr_ofst > 0 ? 0 : abs(pwr_ofst);' in ref_fn and 'ofst_dec[RF_PATH_B] = pwr_ofst > 0 ? pwr_ofst : 0;' in ref_fn


def cal_ref(ref, dec):
    s10_3 = (ref << 1) + (base0 << 3) - dec
    bb = s10_3 & 7
    rf = (s10_3 >> 3) & 0x3f  # GENMASK(8, 3)
    rf = max(15, min(63, rf))
    pwr_cw = (rf << 3) | bb
    tssi = ((tssi16 + (ref << 1) - (16 << 3)) - dec) & 0xffffffff
    return (((tssi << 18) | (pwr_cw << 9) | (ref & 0x1ff)) & 0xffffffff) & ref_mask


REF_VAL = cal_ref(0, 0)  # 경로 A·B 둘 다 (pwr_ofst = 0 → 줄이는 값 0)

# ---- SAR: 원본은 SAR 설정이 없으면 RTW89_SAR_TXPWR_MAC_MAX 를 RF 단위로 바꿔 TXPWRB_MAX 에 쓴다 (경로 A: R_TXPWRB, B: R_P1_TXPWRB)
R_TXPWRB = int(re.search(r'#define R_TXPWRB\s+(0x[0-9A-Fa-f]+)', reg_h).group(1), 16)
R_P1_TXPWRB = int(re.search(r'#define R_P1_TXPWRB\s+(0x[0-9A-Fa-f]+)', reg_h).group(1), 16)

def bit_masks(name):
    m = re.search(r'#define\s+' + name + r'\s+GENMASK\((\d+),\s*(\d+)\)', reg_h)
    return int(m.group(1)), int(m.group(2))


TXPWRB_HI, TXPWRB_LO = bit_masks('B_TXPWRB_MAX')
assert (TXPWRB_HI, TXPWRB_LO) == (8, 0) and (R_TXPWRB, R_P1_TXPWRB) == (0x56CC, 0x76CC)
SAR_RF = (SAR_MAX << (F['rf'] - F['mac'])) & 0x1ff

# ---- tx shape: DFIR 표 (2.4 GHz 1~13 채널: tx_shape_cck == 0 이면 flat, 아니면 sharp) · 밴드엣지 · DAC 보정
dfir_src = re.search(r'static void rtw8852c_bb_set_tx_shape_dfir.*?\n\}\n', b_c, re.S).group(0)


def dfir(name):
    m = re.search(r'__DECL_DFIR_(?:PARAM|ADDR)\(' + name + r',(.*?)\);', dfir_src, re.S)
    v = [int(x, 16) for x in re.findall(r'0x[0-9A-Fa-f]+', m.group(1))]
    assert len(v) == 8
    return v


DF_FLAT, DF_SHARP, DF_ADDR = dfir('flat'), dfir('sharp'), dfir('filter')
assert '#define __DFIR_CFG_MASK 0xffffff' in dfir_src and 'param = tx_shape_idx == 0 ? param_flat : param_sharp;' in dfir_src and 'if (ch > 14)' in dfir_src
assert SHAPE_CCK in (0, 1) and SHAPE_OFDM in (0, 1)
# 밴드엣지: tx_shape_ofdm 의 값이 곧 `rtw89_tssi_bandedge_cfg` (0 = FLAT)
assert SHAPE_OFDM == 0, '한국 OFDM tx shape 이 FLAT 이 아님 — 이 생성기는 FLAT 만 안다'
BANDEDGE_FLAT_CFG = 0
assert enum_of(phy_h, 'rtw89_tssi_bandedge_cfg')['RTW89_TSSI_BANDEDGE_FLAT'] == 0 and enum_of(phy_h, 'rtw89_tssi_sbw_idx')['RTW89_TSSI_SBW20'] == 0
phy_c = rd('phy.c')


def regdef_list(name):
    m = re.search(name + r'\[[A-Z_0-9]+\] = \{(.*?)\n\};', phy_c, re.S)
    return [(int(a, 16), int(b, 16)) for a, b in re.findall(r'\{(0x[0-9A-Fa-f]+),\s*(0x[0-9A-Fa-f]+)\}', m.group(1))]


BE_REGS_FLAT = regdef_list('rtw89_tssi_bandedge_regs_flat')
FAST_FLAT = regdef_list('rtw89_tssi_fastmode_regs_flat')
assert len(BE_REGS_FLAT) == 15 and len(FAST_FLAT) == 4
m = re.search(r'rtw89_8852c_tssi_dbw_table = \{\s*\.data\[RTW89_TSSI_BANDEDGE_FLAT\] = \{([^}]*)\}', table_c)
FLAT_DATA = [int(x, 0) for x in re.findall(r'0x[0-9A-Fa-f]+|\b\d+\b', m.group(1))]
assert len(FLAT_DATA) == 15 and all(x == 0 for x in FLAT_DATA)
BANDEDGE_CFG_ADDR = int(re.search(r'#define R_AX_BANDEDGE_CFG\s+(0x[0-9A-Fa-f]+)', reg_h).group(1), 16)
assert bit_masks('B_AX_BANDEDGE_CFG_IDX_MASK') == (31, 30) and BANDEDGE_CFG_ADDR == 0xD94C
DAC = [(int(re.search(r'#define R_P%d_DAC_COMP_POST_DPD_EN\s+(0x[0-9A-Fa-f]+)' % p, reg_h).group(1), 16)) for p in (0, 1)]
assert DAC == [0x58F8, 0x78F8] and 'BIT(31)' in re.search(r'#define B_P0_DAC_COMP_POST_DPD_EN\s+(.*)', reg_h).group(1)

# ---- init_txpwr_unit (rtw8852c_init_txpwr_unit, phy 0): 쓰기 3 + UL-TB 오프셋(0) + TSSI 제어 초기화
iu = re.search(r'rtw8852c_init_txpwr_unit\(.*?\n\}\n', b_c, re.S).group(0)
IU_WR = [(a, int(v, 16)) for a, v in re.findall(r'rtw89_mac_txpwr_write32\(rtwdev, phy_idx, (R_AX_\w+), (0x[0-9a-fA-F]+)\)', iu)]
IU_WR = [(int(re.search(r'#define ' + a + r'\s+(0x[0-9A-Fa-f]+)', reg_h).group(1), 16), v) for a, v in IU_WR]
assert [a for a, _ in IU_WR] == [0xD248, 0xD220, 0xD240], IU_WR
ini = re.search(r'ctrl_ini\[\] = \{(.*?)\};', b_c, re.S).group(1)
TSSI_INI = [(int(a, 16), int(b, 16)) for a, b in re.findall(r'\{(0x[0-9A-Fa-f]+),\s*(0x[0-9A-Fa-f]+)\}', ini)]
assert len(TSSI_INI) == 6
TSSI_HEAD = int(re.search(r'#define R_AX_TSSI_CTRL_HEAD\s+(0x\w+)', reg_h).group(1), 16)
TSSI_TAIL = int(re.search(r'#define R_AX_TSSI_CTRL_TAIL\s+(0x\w+)', reg_h).group(1), 16)
UL_1T = int(re.search(r'#define R_AX_PWR_UL_TB_1T\s+(0x\w+)', reg_h).group(1), 16)
UL_2T = int(re.search(r'#define R_AX_PWR_UL_TB_2T\s+(0x\w+)', reg_h).group(1), 16)
assert (TSSI_HEAD, TSSI_TAIL, UL_1T, UL_2T) == (0xD908, 0xD95C, 0xD28C, 0xD290)
# rtw8852c_set_txpwr_ul_tb_offset(pw_ofst = 0): val_1t = 0, 2TX = max(0 - 3, -32) << 2 = -12 (s8) → 마스크 칸에 0xF4
UL_VAL_1T, UL_VAL_2T = 0, (max(0 - 3, -32) << 2) & 0xff
assert 'val_1t = pw_ofst << 2;' in b_c and 'pw_ofst_2tx = max(pw_ofst - 3, -32);' in b_c and 'val_2t = pw_ofst_2tx << 2;' in b_c

# ---- 출력: 코드가 쓰는 상수
KCC, WW = KR_2G, REGD['RTW89_WW']
CHN = 13
fmt = lambda l: '[' + ', '.join(str(x) for x in l) + ']'
hx = lambda l: '[' + ', '.join('0x%X' % x for x in l) + ']'
o = ['// made in Kim.T.W. 수정일 : 2026-12-20',
     '//! 8852C 송신 세기 원본 표 (2.4 GHz 1~13 채널, 한국 규제 도메인 KCC 와 세계 공통 WW 만) — 생성된 파일, 손으로 고치지 말 것 (`tools/gen_txpwr.py`).',
     '//! 원본: 리눅스 rtw89 `rtw8852c_table.c`(by-rate `rtw89_8852c_txpwr_byrate`, `rtw89_8852c_txpwr_lmt_2g`, `rtw89_8852c_txpwr_lmt_ru_2g`, tx_shape, tssi_dbw), `rtw8852c.c`, `rtw8852c.h`(efuse 구조체),',
     '//! Copyright(c) 2019-2022 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽). 값은 **원본 단위 그대로(1/4 dB, "RF 단위")** 이다. 상한은 `txpwr.rs` 가 따로 씌운다.',
     '', '/// 원본 단위 비트 이동: RF 단위(1/%d dB) → MAC 단위(1/%d dB)' % (1 << F['rf'], 1 << F['mac']),
     'pub const RF_TO_MAC_SHIFT: u32 = %d;' % (F['rf'] - F['mac']),
     'pub const MAC_UNITS_PER_DB: i32 = %d;' % (1 << F['mac']),
     'pub const SAR_MAC_MAX: i8 = %d;' % SAR_MAX,
     'pub const LMT_PAGE: usize = %d;' % PAGE_LMT, 'pub const LMT_RU_PAGE: usize = %d;' % PAGE_RU,
     'pub const OFF_CCK_20M: usize = %d;' % OFF['cck_20m'], 'pub const OFF_CCK_40M: usize = %d;' % OFF['cck_40m'],
     'pub const OFF_OFDM: usize = %d;' % OFF['ofdm'], 'pub const OFF_MCS_20M0: usize = %d;' % OFF['mcs_20m'],
     'pub const OFF_RU26: usize = %d;' % ROFF['ru26'], 'pub const OFF_RU52: usize = %d;' % ROFF['ru52'], 'pub const OFF_RU106: usize = %d;' % ROFF['ru106'],
     'pub const REF_VALUE: u32 = 0x%X;  // set_txpwr_ref(ref = 0, 안테나 차이 0) 가 두 경로에 쓰는 값 (마스크 0x%X)' % (REF_VAL, ref_mask),
     'pub const REF_MASK: u32 = 0x%X;' % ref_mask,
     'pub const REF_ADDR: [u32; 2] = [0x%X, 0x%X];' % tuple(ref_addr),
     'pub const REF_OFST_OFDM: u32 = %d;' % ofst_ofdm, 'pub const REF_OFST_CCK: u32 = %d;' % ofst_cck,
     'pub const TXSHAPE_OFDM_KCC: u32 = %d;  // `rtw89_get_tx_shape_idx(2G, OFDM)`, 한국 도메인 (= 밴드엣지 FLAT)' % SHAPE_OFDM,
     'pub const TXSHAPE_CCK_KCC: u32 = %d;  // 같은 CCK (0 = DFIR flat, 1 = sharp)' % SHAPE_CCK,
     'pub const DFIR_MASK: u32 = 0xFFFFFF;', 'pub const DFIR_ADDR: [u32; 8] = %s;' % hx(DF_ADDR),
     'pub const DFIR_FLAT: [u32; 8] = %s;' % hx(DF_FLAT), 'pub const DFIR_SHARP: [u32; 8] = %s;' % hx(DF_SHARP),
     'pub const DAC_COMP_ADDR: [u32; 2] = %s;  // 각각 비트 31 을 1 로' % hx(DAC),
     'pub const TXPWRB_ADDR: [u32; 2] = %s;  // B_TXPWRB_MAX = 비트 8..0' % hx([R_TXPWRB, R_P1_TXPWRB]),
     'pub const TXPWRB_MASK: u32 = 0x1FF;',
     'pub const SAR_RF_DEFAULT: u32 = %d;  // SAR 설정이 없을 때 원본이 쓰는 값 (RF 단위)' % SAR_RF,
     'pub const BANDEDGE_REGS_FLAT: [(u32, u32); 15] = [%s];' % ', '.join('(0x%X, 0x%X)' % x for x in BE_REGS_FLAT),
     'pub const BANDEDGE_FLAT_DATA: [u32; 15] = %s;' % fmt(FLAT_DATA),
     'pub const FASTMODE_REGS_FLAT: [(u32, u32); 4] = [%s];' % ', '.join('(0x%X, 0x%X)' % x for x in FAST_FLAT),
     'pub const BANDEDGE_CFG_ADDR: u32 = 0x%X;  // 마스크 비트 31..30 에 FLAT(0)' % BANDEDGE_CFG_ADDR,
     'pub const IU_WRITES: [(u32, u32); 3] = [%s];  // init_txpwr_unit 의 첫 세 쓰기' % ', '.join('(0x%X, 0x%08X)' % x for x in IU_WR),
     'pub const IU_UL_TB_1T: u32 = 0x%X;' % UL_1T, 'pub const IU_UL_TB_2T: u32 = 0x%X;' % UL_2T,
     'pub const IU_UL_VAL_1T: u32 = %d;' % UL_VAL_1T, 'pub const IU_UL_VAL_2T: u32 = 0x%X;  // (max(0-3,-32))<<2 = -12' % UL_VAL_2T,
     'pub const IU_TSSI_HEAD: u32 = 0x%X;' % TSSI_HEAD, 'pub const IU_TSSI_TAIL: u32 = 0x%X;' % TSSI_TAIL,
     'pub const IU_TSSI_INI: [(u32, u32); 6] = [%s];' % ', '.join('(0x%X, 0x%08X)' % x for x in TSSI_INI), '']
cck = [byr.get((RS['RTW89_RS_CCK'], 0, i), 0) for i in range(4)]
ofdm = [byr.get((RS['RTW89_RS_OFDM'], 0, i), 0) for i in range(8)]
mcs = [[byr.get((RS['RTW89_RS_MCS'], n, i), 0) for i in range(12)] for n in range(2)]
hed = [[byr.get((RS['RTW89_RS_HEDCM'], n, i), 0) for i in range(4)] for n in range(2)]
off5 = [byr.get((RS['RTW89_RS_OFFSET'], 0, i), 0) for i in range(5)]
o += ['/// by-rate 표 (원본 RF 단위 = 1/4 dB): CCK 4, OFDM 8, MCS(1SS·2SS) 12, HEDCM(1SS·2SS) 4, 오프셋 5',
      'pub const BYR_CCK: [i8; 4] = %s;' % fmt(cck), 'pub const BYR_OFDM: [i8; 8] = %s;' % fmt(ofdm),
      'pub const BYR_MCS: [[i8; 12]; 2] = [%s, %s];' % (fmt(mcs[0]), fmt(mcs[1])),
      'pub const BYR_HEDCM: [[i8; 4]; 2] = [%s, %s];' % (fmt(hed[0]), fmt(hed[1])),
      'pub const BYR_OFFSET: [i8; 5] = %s;' % fmt(off5), '']
flat = []
for bw in range(2):
    for ntx in range(2):
        for rs in range(3):
            for bf in range(2):
                for rg in (WW, KCC):
                    flat.append([LMT.get((bw, ntx, rs, bf, rg, c), 0) for c in range(CHN)])
o += ['/// 한 줄 = 채널 1~13 (원본 RF 단위). 순서: [bw 2][ntx 2][rs 3 = CCK·OFDM·MCS][bf 2][도메인 2 = WW·KCC]. 0 = "표에 없음"(원본은 WW 로 대신)',
      'pub const LMT_2G_ROWS: usize = %d;' % len(flat), 'pub const LMT_2G: [[i8; %d]; LMT_2G_ROWS] = [' % CHN]
o += ['    %s,' % fmt(r) for r in flat] + ['];', '']
flat = []
for ru in range(3):
    for ntx in range(2):
        for rg in (WW, KCC):
            flat.append([LMT_RU.get((ru, ntx, rg, c), 0) for c in range(CHN)])
o += ['/// 순서: [ru 3 = 26·52·106][ntx 2][도메인 2 = WW·KCC]', 'pub const LMT_RU_2G_ROWS: usize = %d;' % len(flat), 'pub const LMT_RU_2G: [[i8; %d]; LMT_RU_2G_ROWS] = [' % CHN]
o += ['    %s,' % fmt(r) for r in flat] + ['];', '']


def ef(n):
    return EF[n]


tssi_cck_n, tssi_mcs_n = CONST['TSSI_CCK_CH_GROUP_NUM'], CONST['TSSI_MCS_2G_CH_GROUP_NUM']
o += ['// ---- efuse 논리 지도 안 칸 위치 (`struct rtw8852c_efuse`, __packed; 이 스크립트가 헤더에서 센 값)',
      'pub const EF_CHANNEL_PLAN: usize = 0x%X;' % ef('channel_plan'),
      'pub const EF_XTAL_K: usize = 0x%X;' % ef('xtal_k'),
      'pub const EF_RFE_TYPE: usize = 0x%X;' % ef('rfe_type'),
      'pub const EF_COUNTRY: usize = 0x%X;' % ef('country_code'),
      'pub const EF_MAC_PCIE: usize = 0x%X;' % MAC_PCIE,
      'pub const EF_TX_BB_SWING_2G: usize = 0x%X;' % ef('tx_bb_swing_2g'),
      'pub const EF_THERM: [usize; 2] = [0x%X, 0x%X];' % (ef('path_a_therm'), ef('path_b_therm')),
      'pub const EF_TSSI_CCK: [usize; 2] = [0x%X, 0x%X];  // 각 %d칸' % (ef('path_a_tssi.cck_tssi'), ef('path_b_tssi.cck_tssi'), tssi_cck_n),
      'pub const EF_TSSI_MCS2G: [usize; 2] = [0x%X, 0x%X];  // 각 %d칸' % (ef('path_a_tssi.bw40_tssi'), ef('path_b_tssi.bw40_tssi'), tssi_mcs_n),
      'pub const EF_TSSI_CCK_N: usize = %d;' % tssi_cck_n,
      'pub const EF_TSSI_MCS2G_N: usize = %d;' % tssi_mcs_n, '']
open('src/txpwr_data.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(o) + '\n')

# ---- 출력: 시험 전용 골든 (상한 없는 원본 값)
g = ['// made in Kim.T.W. 수정일 : 2026-12-20',
     '//! 시험 전용 골든 — 생성된 파일 (`tools/gen_txpwr.py`). 원본 `rtw89_phy_set_txpwr_byrate/offset/limit/limit_ru` 의 흐름을 파이썬이 따라가 얻은',
     '//! MAC 레지스터 값(상한 없는 "원본 그대로"). 한국(KCC), 2.4 GHz, 20 MHz, 채널 1~13. 코드는 이 값에 상한을 씌워 쓴다.', '',
     'pub struct Gold { pub byrate: [u32; 11], pub offset: u32, pub limit: [u32; 20], pub ru: [u32; 12] }', '',
     'pub const GOLD_REF: u32 = 0x%X;' % REF_VAL, 'pub const GOLD: [Gold; %d] = [' % CHN]
for c in range(CHN):
    br, of, li, ru = flow_byrate(), flow_offset(), flow_limit(c), flow_ru(c)
    assert (len(br), len(li), len(ru)) == (11, 20, 12)
    g.append('    Gold { byrate: [%s], offset: 0x%X, limit: [%s], ru: [%s] },' % (', '.join('0x%08X' % x for x in br), of, ', '.join('0x%08X' % x for x in li), ', '.join('0x%08X' % x for x in ru)))
g += ['];', '']
open('src/txpwr_golden.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(g))
print('KR 2G regd =', KR_2G, 'ref = 0x%X' % REF_VAL, 'mac pcie = 0x%X' % MAC_PCIE, 'xtal_k = 0x%X' % EF['xtal_k'], 'country = 0x%X' % EF['country_code'], 'rfe = 0x%X' % EF['rfe_type'])
print('byrate words', [hex(x) for x in flow_byrate()])
print('shape cck/ofdm', SHAPE_CCK, SHAPE_OFDM, 'sar_rf', SAR_RF)
