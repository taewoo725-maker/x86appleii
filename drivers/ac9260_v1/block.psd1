# made in Kim.T.W. 수정일 : 2026-12-19
# 드라이버 블록 AC9260 정의 (tools\build_drv.ps1 이 읽음). 자료 파일은 무선랜에 관한 모든것\펌웨어\IWLWIFI\ 에서 블록 폴더로 미리 옮겨 둔다 (AC8265 와 같은 방식, LICENCE 같이)
# 펌웨어 둘 다 읽는다 (각 약 1.5 MB, 합 3 MB): 리눅스는 PCI 번호가 아니라 칩의 MAC 종류(`CSR_HW_REV` 의 종류 칸 PU=0x31·TH=0x32)로 파일을 고른다 → 드라이버가 칩에서 읽은 값으로 고른다.
# 34·38 판은 2.6 MB 라 쓰지 않는다 (docs\드라이버 설계방안\Intel9000.md §4).
@{
    Name = 'AC9260'
    Crate = 'drv-ac9260-v1'
    Bin = 'AC9260_v1'
    Class = 'WIFI'
    Ids = '8086:2526,8086:271B,8086:271C,8086:30DC,8086:31DC,8086:9DF0,8086:A370'
    Data = @('iwlwifi-9000-pu-b0-jf-b0-46.ucode', 'iwlwifi-9260-th-b0-jf-b0-46.ucode', 'LICENCE.iwlwifi_firmware.txt')
    Protected = 0
    Source = 'new old-9000-family iwl9 driver (multi-queue RX (RFH) + secure CPU1/CPU2 load + paging + extended NVM + api-46 mvm command set) derived from the 8000-family driver AC8265_v1 of 2026-12-19; host fake-chip tests only, never run on real hardware'
}
