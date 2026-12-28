# made in Kim.T.W. 수정일 : 2026-12-18
# 드라이버 블록 RTL8723DE 정의 (tools\build_drv.ps1 이 읽음)
@{
    Name      = 'RTL8723DE'
    Crate     = 'drv-rtl8723de-v2'
    Bin       = 'RTL8723DE_v2'
    Class     = 'WIFI'
    Ids       = '10EC:D723'
    Data      = @('rtw8723d_fw.bin', 'rtw8723d_phy.bin')
    Protected = 0
    Source    = 'v2 = v1 + CCMP RX PN replay protection; frozen built-in rtw driver (rust/crates/wifi rtw*.rs) at commit 4cb55aba, 2026-12-18 (this block not yet run on a real RTL8723DE)'
}
