# made in Kim.T.W. 수정일 : 2026-12-20
# src/layout.rs 만들기: 리눅스 rtw89 헤더(`core.h`·`pci.h`)의 구조체에서 멤버 크기를 **세어** 보내기 서술자(TXWD)·받기 서술자·BD 의 바이트 크기를 상수로 적는다.
# 8852B 점검에서 WD 정보 칸을 24 바이트인데 20 으로 세어 접속 프레임이 하나도 안 나갈 뻔했던 일(RTW89.md §6-3)을 막으려고, 손으로 센 값이 아니라 스크립트가 센 값을 쓴다.
# 시험(`tests_s3.rs`)은 이 스크립트와 따로, 러스트로 헤더를 다시 읽어 같은 값인지 비교하고, 가짜 칩의 칸 위치도 그 값(헤더에서 센 값)으로 놓는다.
# 쓰는 법 (크레이트 폴더에서): python -I tools/gen_layout.py "<rtw89 소스 폴더>"
import re, sys, os
src = sys.argv[1]
def rd(n):
    return open(os.path.join(src, n), encoding='utf-8', errors='replace').read()
SIZES = {'__le64': 8, 'u64': 8, '__le32': 4, 'u32': 4, 's32': 4, '__le16': 2, 'u16': 2, 's16': 2, 'u8': 1, 's8': 1, '__u8': 1}
def struct_size(text, name):
    m = re.search(r'struct\s+' + name + r'\s*\{(.*?)\n\}\s*(__packed)?\s*;', text, re.S)
    assert m, name
    total = 0
    n = 0
    for raw in m.group(1).split('\n'):
        l = re.sub(r'/\*.*?\*/', '', raw).strip()
        if not l or l.startswith('#'):
            continue
        mm = re.match(r'^(\w+)\s+(\w+)(?:\[(\d+)\])?\s*;$', l)
        assert mm and mm.group(1) in SIZES, (name, l)
        total += SIZES[mm.group(1)] * int(mm.group(3) or 1)
        n += 1
    return total, n
core, pci = rd('core.h'), rd('pci.h')
items = [
    ('TXWD_BODY_V1', core, 'rtw89_txwd_body_v1'),
    ('TXWD_BODY', core, 'rtw89_txwd_body'),
    ('TXWD_INFO', core, 'rtw89_txwd_info'),
    ('RXDESC_SHORT', core, 'rtw89_rxdesc_short'),
    ('RXDESC_LONG', core, 'rtw89_rxdesc_long'),
    ('PCI_TX_BD_32', pci, 'rtw89_pci_tx_bd_32'),
    ('PCI_TX_WP_INFO', pci, 'rtw89_pci_tx_wp_info'),
    ('PCI_TX_ADDR_INFO_32', pci, 'rtw89_pci_tx_addr_info_32'),
    ('PCI_TX_ADDR_INFO_32_V1', pci, 'rtw89_pci_tx_addr_info_32_v1'),
    ('PCI_RX_BD_32', pci, 'rtw89_pci_rx_bd_32'),
    ('PCI_RPP_FMT', pci, 'rtw89_pci_rpp_fmt'),
]
out = ['// made in Kim.T.W. 수정일 : 2026-12-20',
       '//! 원본 헤더(`core.h`·`pci.h`)의 구조체 크기 — 생성된 파일, 손으로 고치지 말 것 (`tools/gen_layout.py`가 멤버를 세어 적은 값).',
       '//! 원본: 리눅스 rtw89, Copyright(c) 2019-2022 Realtek Corporation, SPDX GPL-2.0 OR BSD-3-Clause (BSD-3-Clause 쪽).', '']
for cname, text, sname in items:
    sz, n = struct_size(text, sname)
    out.append('/// `struct %s`: 멤버 %d 개, %d 바이트' % (sname, n, sz))
    out.append('pub const %s_BYTES: usize = %d;' % (cname, sz))
    print(sname, n, sz)
m = re.search(r'#define\s+RTW89_PCI_TXWD_PAGE_SIZE\s+(\d+)', pci)
out.append('/// `RTW89_PCI_TXWD_PAGE_SIZE`: 리눅스가 WD 한 칸에 잡는 크기')
out.append('pub const PCI_TXWD_PAGE_SIZE: usize = %s;' % m.group(1))
m = re.search(r'#define\s+RTW89_TXADDR_INFO_NR_V1\s+(\d+)', pci)
out.append('/// `RTW89_TXADDR_INFO_NR_V1`: 8852C 는 `fill_txaddr_info_v1` 이라 주소 정보를 최대 이만큼 늘어놓는다')
out.append('pub const TXADDR_INFO_NR_V1: usize = %s;' % m.group(1))
out.append('')
open('src/layout.rs', 'w', encoding='utf-8', newline='\n').write('\n'.join(out))
