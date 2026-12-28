# made in Kim.T.W. 수정일 : 2026-12-19
# 드라이버 블록 QCA6174 _v2 정의 (tools\build_drv.ps1 이 읽음). 자료 파일 이름은 펌웨어 폴더(무선랜에 관한 모든것\펌웨어) 기준 — 블록 폴더 안에도 같은 하위 폴더(ATH10K_QCA6174\)로 들어간다.
# 순서가 약속: 0 = firmware-6.bin, 1 = board-2.bin (드라이버가 이 둘만 씀), 그 뒤는 펌웨어 허가 글.
# 자료 파일: linux-firmware ath10k/QCA6174/hw3.0 의 진짜 QCA6174 파일 (firmware-6.bin = WLAN.RM.4.4.1-00309, board-2.bin = device=003e 항목들).
#   _v1 은 QCA9377 파일(ATH10K\)을 가리켰다. 블록 폴더 하나에는 Data= 가 하나라서, 폴더의 BLOCK.INI 는 가장 새 판(이 _v2)의 Data 로 적힌다
#   (같은 폴더의 _v1 도 이 파일을 받는다 — _v1 의 바이트는 그대로).
@{
    Name      = 'QCA6174'
    Crate     = 'drv-qca6174-v2'
    Bin       = 'QCA6174_v2'
    Class     = 'WIFI'
    Ids       = '168C:003E,168C:0041'
    Data      = @('ATH10K_QCA6174\firmware-6.bin', 'ATH10K_QCA6174\board-2.bin', 'ATH10K_QCA6174\LICENCE.atheros_firmware.txt', 'ATH10K_QCA6174\LICENSE.QualcommAtheros_ath10k.txt', 'ATH10K_QCA6174\notice_ath10k_firmware-6.txt')
    Protected = 0
    Source    = 'QCA6174_v1 + fixes for the real QCA6174 hw3.0 firmware (chip rev check, firmware IE check, board-2 fallback); no QCA6174 real-hardware run yet'
}
