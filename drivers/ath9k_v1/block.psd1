# made in Kim.T.W. 수정일 : 2026-12-19
# 드라이버 블록 ATH9K 정의 (tools\build_drv.ps1 이 읽음). 리눅스 ath9k (ISC) 를 옮긴 것 — 펌웨어 파일이 없다(호스트가 MAC·기저대역을 직접 움직임).
# 실제 칩에서 돌려 본 적 없음: 가짜 칩 시험만 통과 (설계 문서 docs\드라이버 설계방안\ATH9K.md).
@{
    Name      = 'ATH9K'
    Crate     = 'drv-ath9k-v1'
    Bin       = 'ATH9K_v1'
    Class     = 'WIFI'
    Ids       = '168C:0036'
    Data      = @()
    Protected = 0
    Source    = 'Linux ath9k v6.6.60 (ISC) port, AR9565, mock-tested only (not run on a real chip)'
}
