# made in Kim.T.W. 수정일 : 2026-12-20
# 8852BT 송신 세기 시험 골든: 펌웨어 파일(rtw8852bt_fw.bin)의 송신 세기 요소(id 9·10·13·16)를 파이썬이 따로 읽고,
# 리눅스 fw.c(`rtw89_fw_recognize_txpwr_from_elm`·`rtw89_fw_load_*`)·phy.c(`rtw89_phy_set_txpwr_*`) 의 규칙을 따라가 RFE 별 레지스터 값을 src/txpwr_golden.rs 로 만든다.
# 상한 없는 "원본 그대로" 값 (코드는 이 위에 상한을 씌운다). 러스트 쪽(`txpwr.rs`)과 코드를 나누지 않으려고 표 만들기는 사전(dict)으로 따로 짰다.
# 쓰기: python -I tools/gen_txpwr_bt.py <rtw8852bt_fw.bin> > src/txpwr_golden.rs   (크레이트 폴더에서; 상수는 src/txpwr_data.rs 에서 읽음)
import re, struct, sys
sys.stdout.reconfigure(encoding="utf-8", newline="\n")

fw = open(sys.argv[1], 'rb').read()
data_rs = open('src/txpwr_data.rs', encoding='utf-8').read()


def const(name):
    return int(re.search(r'pub const ' + name + r': \w+ = (-?\d+);', data_rs).group(1))


PAGE, RPAGE = const('LMT_PAGE'), const('LMT_RU_PAGE')
O = {k: const(k) for k in ('OFF_CCK_20M', 'OFF_CCK_40M', 'OFF_OFDM', 'OFF_MCS_20M0', 'OFF_RU26', 'OFF_RU52', 'OFF_RU106')}
SHIFT = const('RF_TO_MAC_SHIFT')
SAR = const('SAR_MAC_MAX')

# ---- 요소 읽기 (fw.c)
nr = fw[1]
sh, sz = struct.unpack_from('<II', fw, 16 + (nr - 1) * 16 + 4)
off = (sh + sz + 15) & ~15
els = []
while off + 32 < len(fw):
    i, size = struct.unpack_from('<II', fw, off)
    aid = struct.unpack_from('<H', fw, off + 12)[0]
    rfe, esz = fw[off + 26], fw[off + 27]
    num = struct.unpack_from('<I', fw, off + 28)[0]
    els.append(dict(id=i, size=size, aid=aid, rfe=rfe, esz=esz, num=num, body=fw[off + 32:off + 32 + size]))
    off = (off + 32 + size + 15) & ~15


def conf(eid, want):  # rtw89_fw_recognize_txpwr_from_elm
    cur = None
    for e in els:
        if e['id'] != eid or e['aid'] != 0:
            continue
        if e['rfe'] == want or (e['rfe'] == 0 and (cur is None or cur['rfe'] == 0)):
            cur = e
    return cur


def entries(c):
    if c is None:
        return []
    return [c['body'][k * c['esz']:(k + 1) * c['esz']] for k in range(min(c['num'], len(c['body']) // c['esz']))]


def s8(v):
    return v - 256 if v > 127 else v


def pad(raw, n):
    assert all(b == 0 for b in raw[n:])
    return list(raw[:n]) + [0] * (n - len(raw))


KCC, WW = 6, 0
CCK, OFDM, MCS, HEDCM, OFFS = 0, 1, 2, 3, 4


def tables(want):
    byr, lmt, ru, shape = {}, {}, {}, 0
    for raw in entries(conf(9, want)):
        f = pad(raw, 11)
        band, nss, rs, shf, ln = f[:5]
        data = struct.unpack('<I', bytes(f[5:9]))[0]
        if band != 0 or f[9] != 0 or f[10] != 0:
            continue
        for k in range(ln):
            byr[(rs, nss, shf + k)] = s8((data >> (8 * k)) & 0xFF)
    for raw in entries(conf(10, want)):
        bw, nt, rs, bf, regd, ch, v = pad(raw, 7)
        lmt[(bw, nt, rs, bf, regd, ch)] = s8(v)
    for raw in entries(conf(13, want)):
        r, nt, regd, ch, v = pad(raw, 5)
        ru[(r, nt, regd, ch)] = s8(v)
    for raw in entries(conf(16, want)):
        band, rs, regd, v, r6 = pad(raw, 5)
        if band == 0 and rs == OFDM and regd == KCC and r6 == 0:
            shape = v
    return byr, lmt, ru, shape


def le32(b):
    return sum((x & 0xFF) << (8 * i) for i, x in enumerate(b))


def gold(want, ch):
    byr, lmt, ru, shape = tables(want)
    mac = lambda v: v >> SHIFT
    words = []
    for nss in range(2):
        for rs, n in ((CCK, 4), (OFDM, 8), (MCS, 12), (HEDCM, 4)):
            if nss >= {CCK: 1, OFDM: 1, MCS: 4, HEDCM: 2}[rs]:
                continue
            v = [mac(byr.get((rs, nss, i), 0)) for i in range(n)]
            words += [le32(v[k:k + 4]) for k in range(0, n, 4)]
    offv = [mac(byr.get((OFFS, 0, i), 0)) for i in range(5)]
    offw = sum((x & 0xF) << (4 * i) for i, x in enumerate(offv))
    c = ch - 1

    def lm(bw, nt, rs, bf):
        v = lmt.get((bw, nt, rs, bf, KCC, c), 0) or lmt.get((bw, nt, rs, bf, WW, c), 0)
        return min(mac(min(v, 127)), SAR)

    def lr(r, nt):
        v = ru.get((r, nt, KCC, c), 0) or ru.get((r, nt, WW, c), 0)
        return min(mac(min(v, 127)), SAR)

    lw, rw = [], []
    for nt in range(2):
        pg = [0] * PAGE
        for bf in range(2):
            pg[O['OFF_CCK_20M'] + bf] = lm(0, nt, 0, bf)
            pg[O['OFF_CCK_40M'] + bf] = lm(1, nt, 0, bf)
            pg[O['OFF_OFDM'] + bf] = lm(0, nt, 1, bf)
            pg[O['OFF_MCS_20M0'] + bf] = lm(0, nt, 2, bf)
        lw += [le32(pg[k:k + 4]) for k in range(0, PAGE, 4)]
        rp = [0] * RPAGE
        rp[O['OFF_RU26']], rp[O['OFF_RU52']], rp[O['OFF_RU106']] = lr(0, nt), lr(1, nt), lr(2, nt)
        rw += [le32(rp[k:k + 4]) for k in range(0, RPAGE, 4)]
    assert (len(words), len(lw), len(rw)) == (11, 20, 12), (len(words), len(lw), len(rw))
    return words, offw, lw, rw, shape, offv


RFES = [0, 5, 11, 12, 200]
print('// made in Kim.T.W. 수정일 : 2026-12-20')
print('// 시험 전용 골든 — 생성 파일 (tools/gen_txpwr_bt.py). 펌웨어 요소를 파이썬이 따로 읽어 얻은 레지스터 값 (상한 없는 원본 그대로). 한국(KCC), 2.4 GHz, 20 MHz, 채널 1~13.')
print('')
print('pub struct Gold { pub byrate: [u32; 11], pub offset: u32, pub limit: [u32; 20], pub ru: [u32; 12], pub shape: u32 }')
print('/// RFE 번호 (efuse 값) — 0 = 기본 요소, 5·200 = 맞는 요소가 없어 기본으로, 11·12 = 맞는 요소')
print('pub const GOLD_RFES: [u8; %d] = [%s];' % (len(RFES), ', '.join(map(str, RFES))))
print('/// 요소 id 9·10·13·16 중 고른 요소의 RFE 번호 (같은 순서). 없으면 255')
print('pub const GOLD_PICK: [[u8; 4]; %d] = [%s];' % (len(RFES), ', '.join('[%s]' % ', '.join(str(conf(i, r)['rfe'] if conf(i, r) else 255) for i in (9, 10, 13, 16)) for r in RFES)))
print('pub const GOLD: [[Gold; 13]; %d] = [' % len(RFES))
for r in RFES:
    print('    [')
    for ch in range(1, 14):
        w, o, l, ru, sh_, ov = gold(r, ch)
        print('        Gold { byrate: [%s], offset: 0x%X, limit: [%s], ru: [%s], shape: %d },' % (', '.join('0x%08X' % x for x in w), o, ', '.join('0x%08X' % x for x in l), ', '.join('0x%08X' % x for x in ru), sh_))
    print('    ],')
print('];')
sys.stderr.write('offset values per RFE: %s\n' % [(r, gold(r, 6)[5]) for r in RFES])
sys.stderr.write('byrate ch6 rfe0: %s\n' % [hex(x) for x in gold(0, 6)[0]])
