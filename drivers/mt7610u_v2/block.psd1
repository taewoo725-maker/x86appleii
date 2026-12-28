# made in Kim.T.W. 수정일 : 2026-12-19
# 블록 정의 MT7610U (tools\build_drv.ps1 이 읽음). 무선(WIFI) 종류의 USB 변형 — drvabi usbwifi 표 (옛 호스트는 표 크기·첫 칸으로 거절, Ids 의 USB: 칸도 옛 해석기는 버림).
# 자료 파일 순서가 약속: 0 = mt7610u.bin (MCU 펌웨어, linux-firmware), 1 = 펌웨어 허가 글.
@{
    Name      = 'MT7610U'
    Crate     = 'drv-mt7610u-v2'
    Bin       = 'MT7610U_v2'
    Class     = 'WIFI'
    Ids       = 'USB:0E8D:7610,USB:148F:7610,USB:13B1:003E,USB:7392:A711,USB:7392:B711,USB:7392:C711,USB:148F:761A,USB:148F:760A,USB:0B05:17D1,USB:0B05:17DB,USB:0DF6:0075,USB:0DF6:0079,USB:2019:AB31,USB:2001:3D02,USB:0586:3425,USB:07B8:7610,USB:04BB:0951,USB:057C:8502,USB:293C:5702,USB:20F4:806B,USB:2357:0123,USB:2357:010B,USB:2357:0105,USB:0E8D:7630,USB:0E8D:7650'
    Data      = @('MT7610U\mt7610u.bin', 'MT7610U\LICENCE.mediatek.txt')
    Protected = 0
    Source    = 'MT7610U_v1 + fix for the first real dongle run (1219h test PC 1: code 70 Usb(-1) after the firmware reset request timed out and used up the call budget): the DEV_MODE firmware reset is sent once, last in its step, result ignored like the MediaTek vendor RTUSBVenderReset; USB failures now log phase, request, value, index, length, error cause and the last OK phases. Base: probe/power/firmware/USB DMA (Linux mt76 ISC order, vendor cross-check) + MAC/BBP/RF init from the MediaTek vendor driver (GPL-2.0-or-later); scan/connect not yet; no real dongle run yet'
}
