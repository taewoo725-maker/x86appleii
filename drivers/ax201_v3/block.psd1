# made in Kim.T.W. 수정일 : 2026-12-19
# 블록 정의 AX201 _v2 (tools\build_drv.ps1 이 읽음). Data= 순서는 src\abi.rs 의 DATA 와 같아야 한다 (시험이 확인).
# 순서가 약속: 0·1 은 _v1 과 같다(QuZ-hr 펌웨어, 허가 글) — 같은 폴더의 _v1 도 이 Data= 를 받으므로 앞 두 칸은 바뀌면 안 된다. 2~4 는 JF 라디오(AC 9560·9461·9462) 펌웨어.
@{
    Name = 'AX201'
    Crate = 'drv-ax201-v3'
    Bin = 'AX201_v3'
    Class = 'WIFI'
    Ids = '8086:02F0,8086:06F0,8086:34F0,8086:3DF0,8086:4DF0,8086:43F0,8086:A0F0'
    Data = @('iwlwifi-QuZ-a0-hr-b0-77.ucode', 'LICENCE.iwlwifi_firmware.txt', 'iwlwifi-QuZ-a0-jf-b0-77.ucode', 'iwlwifi-Qu-b0-jf-b0-77.ucode', 'iwlwifi-Qu-c0-jf-b0-77.ucode')
    Use = @('*=iwlwifi-QuZ-a0-hr-b0-77.ucode+iwlwifi-QuZ-a0-jf-b0-77.ucode+iwlwifi-Qu-b0-jf-b0-77.ucode+iwlwifi-Qu-c0-jf-b0-77.ucode')
    Protected = 0
    Source = 'v3 = v2 + CCMP RX PN replay protection; AX201_v1 + the JF radio (Intel Wireless-AC 9560/9461/9462 on CNVi Qu/QuZ, same PCI ids): fw_index picks QuZ/Qu-b0/Qu-c0 jf-b0-77 by HW_REV + RF_ID; CRF 0x201/0x202 mapped for blank OTP. Not run on real hardware.'
}
