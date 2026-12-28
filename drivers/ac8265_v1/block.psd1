# made in Kim.T.W. 수정일 : 2026-12-19
# 드라이버 블록 AC8265 정의 (tools\build_drv.ps1 이 읽음). 자료 파일은 무선랜에 관한 모든것\펌웨어\IWLWIFI\ 에서 블록 폴더로 미리 옮겨 둔다 (보고서 참조)
# 칩마다 펌웨어 하나만 읽는다 (파일 하나가 2.4 MB): 24FD(8265·8275) = iwlwifi-8265-36, 24F3~24F6(8260·4165) = iwlwifi-8000C-36
@{
    Name = 'AC8265'
    Crate = 'drv-ac8265-v1'
    Bin = 'AC8265_v1'
    Class = 'WIFI'
    Ids = '8086:24F3,8086:24F4,8086:24F5,8086:24F6,8086:24FD'
    Data = @('iwlwifi-8265-36.ucode', 'iwlwifi-8000C-36.ucode', 'LICENCE.iwlwifi_firmware.txt')
    Use = @('8086:24FD=iwlwifi-8265-36.ucode', '*=iwlwifi-8000C-36.ucode')
    Protected = 0
    Source = 'new 8000-family iwl8 driver (secure CPU1/CPU2 load, paging, extended NVM) on top of the 7000-family driver of 2026-12-18; stage 1 = chip bring-up only (no UMAC scan yet), not yet run on real hardware'
}
