# made in Kim.T.W. 수정일 : 2026-12-20
# 블록 정의 RTL8852CE (tools\build_drv.ps1 이 읽음). 자료 파일 순서가 약속: 0 = rtw8852c_fw.bin (펌웨어 묶음, linux-firmware 의 구판 0.27.56.14 — fw-1 은 2 MiB 한도를 넘어 못 씀), 1 = 펌웨어 허가 글.
@{
    Name      = 'RTL8852CE'
    Crate     = 'drv-rtl8852ce-v1'
    Bin       = 'RTL8852CE_v1'
    Class     = 'WIFI'
    Ids       = '10EC:C852'
    Data      = @('RTW89\rtw8852c_fw.bin', 'RTW89\LICENCE.rtlwifi_firmware.txt')
    Protected = 0
    Source    = 'new rtw89 block (Linux rtw89 GPL-2.0 OR BSD-3-Clause, BSD-3-Clause taken): stage 1 only - power on, PCIe pre-init, H2C/FWDL firmware download, efuse; scan/connect not yet; no real RTL8852CE run yet; 8852C BB/RF tables, RFK, TX power not implemented'
}
