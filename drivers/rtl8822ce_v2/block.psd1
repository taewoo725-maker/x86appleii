# made in Kim.T.W. 수정일 : 2026-12-19
# 드라이버 블록 RTL8822CE _v2 정의 (tools\build_drv.ps1 이 읽음). _v1 은 build_drv.ps1 의 표에 있다 (얼린 보호 판).
@{
    Name      = 'RTL8822CE'
    Crate     = 'drv-rtl8822ce-v2'
    Bin       = 'RTL8822CE_v2'
    Class     = 'WIFI'
    Ids       = '10EC:C822'
    Data      = @('rtw8822c_fw.bin', 'rtw8822c_phy.bin')
    Protected = 0
    Source    = 'v2 = RTL8822CE_v1 (frozen rtw driver from commit c7f71f17) + CCMP RX PN replay protection (wpa::RxPnWindow); chip register/DMA/firmware order unchanged'
}
