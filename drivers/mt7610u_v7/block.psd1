# made in Kim.T.W. 수정일 : 2026-12-19
# 블록 정의 MT7610U (tools\build_drv.ps1 이 읽음). 무선(WIFI) 종류의 USB 변형 — drvabi usbwifi 표 (옛 호스트는 표 크기·첫 칸으로 거절, Ids 의 USB: 칸도 옛 해석기는 버림).
# 자료 파일 순서가 약속: 0 = mt7610u.bin (MCU 펌웨어, linux-firmware), 1 = 펌웨어 허가 글.
@{
    Name      = 'MT7610U'
    Crate     = 'drv-mt7610u-v7'
    Bin       = 'MT7610U_v7'
    Class     = 'WIFI'
    Ids       = 'USB:0E8D:7610,USB:148F:7610,USB:13B1:003E,USB:7392:A711,USB:7392:B711,USB:7392:C711,USB:148F:761A,USB:148F:760A,USB:0B05:17D1,USB:0B05:17DB,USB:0DF6:0075,USB:0DF6:0079,USB:2019:AB31,USB:2001:3D02,USB:0586:3425,USB:07B8:7610,USB:04BB:0951,USB:057C:8502,USB:293C:5702,USB:20F4:806B,USB:2357:0123,USB:2357:010B,USB:2357:0105,USB:0E8D:7630,USB:0E8D:7650'
    Data      = @('MT7610U\mt7610u.bin', 'MT7610U\LICENCE.mediatek.txt')
    Protected = 0
    Source    = 'MT7610U_v3 + stage 3: MAC address/BSSID and RX filter, MCU calibration, 2.4 GHz channel switch from the vendor chips/mt76x0.c (generated golden table), passive and active scan of channels 1-13, open-system auth + association, software CCMP (WIV=1, wcid 0xFF) with TXINFO/TXWI and RXINFO/RXWI descriptors (layouts checked against the vendor headers by a script), failure dumps with request index and the last 3 OK requests. Not done: 5 GHz, hardware key tables, TX power/TSSI, rate adaptation. Not tested on real hardware.'
}
