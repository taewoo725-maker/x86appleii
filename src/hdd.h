/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * hdd.h - 하드 디스크 카드 (0.9, 설계서 §21): ProDOS 블록 장치, 한 카드에 하드 디스크 2대 (AppleWin "Hard disk" 카드와 같은 방식)
 *
 *   $Cn00~$CnFF  카드 ROM (X86APPLEII가 만든 256바이트, Apple 코드 아님): 부팅 = 블록 0 → $0800, JMP $0801 (X = 슬롯 x 16)
 *                $CnFF = 드라이버 입구 ($CnE0), $CnFE = $17 (2대·읽기·쓰기·상태), $CnFC~FD = 0 (블록 수는 STATUS로)
 *   $C0n0 쓰기   명령 실행: 0페이지 $42 명령(0 STATUS, 1 READ, 2 WRITE, 3 FORMAT), $43 장치(비트 7 = 2번), $44~45 버퍼, $46~47 블록
 *   $C0n1 읽기   결과 (0 성공, $27 입출력 오류, $28 장치 없음, $2B 쓰기 금지, $2D 블록 번호 틀림)
 *   $C0n2~n3     STATUS의 블록 수 (X, Y)
 * 이미지 파일은 프런트엔드가 블록 단위로 읽고 쓴다 (EmuBlockRead/Write). 메모리에 올리지 않으므로 32 MB까지.
 */
#ifndef HDD_H
#define HDD_H
#include <stdint.h>

#define HDD_UNITS 2
typedef struct { int loaded, wp; uint32_t blocks; char name[64]; } HddUnit;
typedef struct {
    HddUnit u[HDD_UNITS];
    uint8_t err, x, y;
    uint64_t led_until[HDD_UNITS];      /* 이 사이클까지 사용 중 표시 */
    uint8_t rom[256];
} Hdd;

void hdd_make_rom(uint8_t *rom, int slot);
/* 1.0 시계 카드 (ThunderClock 호환 약속만, 직접 짠 ROM): $Cn00 서명 08·28·58·70, $Cn08 읽기 = $0200에 "MM,WW,DD,HH,MM,SS" + CR, $Cn0B 방식 */
void clock_make_rom(uint8_t *rom, int slot);
/* 1.2 프린터 카드 (병렬, 직접 짠 ROM): PR#n → 글자마다 $Cn00 (A = 글자) → STA $C0n0으로 기계에 넘기고 JMP $FDF0(화면에도) */
void printer_make_rom(uint8_t *rom, int slot);
/* 1.2 마우스 카드 (Apple Mouse 약속, 직접 짠 ROM): 서명 $Cn05=$38 $Cn07=$18 $Cn0B=$01 $Cn0C=$20 $CnFB=$D6,
 * 입구 표 $Cn12~$Cn19 (SET, SERVE, READ, CLEAR, POS, CLAMP, HOME, INIT) → STA $C0n0+번호 → LDA $C0n8 → LSR(C = 결과) → RTS */
void mouse_make_rom(uint8_t *rom, int slot);
#endif
