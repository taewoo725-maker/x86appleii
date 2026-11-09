/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * apple2.h - Apple II / II+ 기계 (설계서 §4, §5, §7). 0.3: 메모리·소프트 스위치·비디오·키보드·스피커·패들
 */
#ifndef APPLE2_H
#define APPLE2_H
#include <stdint.h>
#include "cpu6502.h"
#include "emucore.h"
#include "disk2.h"
#include "mockingboard.h"
#include "hdd.h"

#define A2_CYCLES_LINE   65
#define A2_LINES         262
#define A2_CYCLES_FRAME  (A2_CYCLES_LINE * A2_LINES)        /* 17,030 */
#define A2_CLOCK_HZ_X100 102048432u                         /* 1,020,484.32 Hz */
#define A2_MAX_TOGGLES   8192
#define A2_MAX_DISK2     2

/* 기종 (1.1) */
enum { A2M_PLUS, A2M_IIE, A2M_IIEE, A2M_IIC, A2M_II };   /* Apple ][+, Apple //e, Apple //e Enhanced, 2.0 Apple //c, 2.1 Apple ][ (Integer BASIC) */
#define A2_IS_E(m) ((m)->model >= A2M_IIE && (m)->model <= A2M_IIC)   /* //e 계열 (보조 메모리·MMU): //e, Enhanced //e, //c */

/* 슬롯 카드 (0.6) */
enum { CARD_NONE, CARD_LANGUAGE, CARD_DISK2, CARD_MOCKING, CARD_SAM, CARD_HDD, CARD_CLOCK, CARD_PRINTER, CARD_MOUSE, CARD_COUNT };
#define A2_SAM_EV 4096

typedef struct {
    Cpu6502 cpu;
    int model;                      /* 1.1: A2M_* */
    uint8_t ram[0xC000];            /* 48 KB */
    uint8_t rom[0x3000];            /* $D000~$FFFF 12 KB */
    uint8_t charrom[2048];          /* 문자 ROM (없으면 본체 글꼴로 만듦) */
    uint8_t cxrom[0x1000];          /* 1.1 IIe: 내부 ROM $C000~$CFFF (슬롯 3 80열 펌웨어·$C800 등) */
    uint8_t vidrom[4096];           /* 1.1 IIe: 글자 ROM (342-0133 / 342-0265, 앞 2 KB = 글자 256개 x 8줄, 비트 0 = 왼쪽, 뒤집힌 값) */
    uint8_t rom2[0x4000];           /* 2.0 //c: 32 KB ROM의 뒤 뱅크 ($C000~$FFFF, $C028로 바꿈) */
    int has_rom;                    /* 0 = Apple ROM 없음 → 대체 ROM */
    int iic_rom32;                  /* 2.0 //c: ROM이 32 KB (뱅크 2개) */
    int romvar;                     /* 2.2: 쓰는 ROM 판 (기종마다 번호, src/apple2.c var_*) */
    int has_charrom;                /* 0.7.1: 진짜 문자 ROM(341-0036)을 읽었음 */
    /* 슬롯 0~7 (0.6, \INI\<기종>\machine.ini SlotN=): 꽂은 카드 */
    uint8_t slot[8];                /* CARD_* */
    int8_t slot_dsk[8];             /* Disk II 카드면 컨트롤러 번호 (dsk[]), 아니면 -1 */
    /* Language Card (슬롯 0, 16 KB): [0,4K) 뱅크 1 $D000, [4K,8K) 뱅크 2 $D000, [8K,16K) $E000~$FFFF */
    int lc_on;
    uint8_t lc_ram[16384];
    uint8_t lc_read, lc_bank2, lc_wren, lc_prewrite;
    /* Disk II 카드 (최대 2장 = 드라이브 4대). has_disk: 0 카드 없음, 1 진짜 P5 ROM, 2 대체 슬롯 ROM */
    int has_disk;
    uint8_t disk_rom[256];
    Disk2 dsk[A2_MAX_DISK2];
    int ndsk;
    int dsk_slot[A2_MAX_DISK2];
    uint8_t dsk_conn[A2_MAX_DISK2][2];  /* 0.7: 카드의 드라이브 포트에 Disk II 드라이브가 연결됨 (SlotN.Drive1=) */
    int c8_slot;                    /* 0.7: $C800~$CFFF 확장 ROM을 쓰는 슬롯 (마지막 $Cn00 접근, $CFFF 접근이면 0) */
    /* S.A.M. DAC 카드 (0.7, OpenEmulator SAMDACCard): $C0n0~$C0nF에 쓰면 8비트 소리 */
    int sam_slot;                   /* -1 = 없음 */
    uint8_t sam_val, sam_frame_start;
    uint32_t sam_t[A2_SAM_EV];
    uint8_t sam_v[A2_SAM_EV];
    int nsam;
    /* Mockingboard (최대 1장) */
    int mb_slot;                    /* -1 = 없음 */
    Mockingboard mb;
    /* 하드 디스크 카드 (0.9, 최대 1장, 2대) */
    int hdd_slot;                   /* -1 = 없음 */
    Hdd hdd;
    /* 시계 카드 (1.0, 최대 1장) */
    int clock_slot;                 /* -1 = 없음 */
    uint8_t clock_rom[256];
    /* 1.2 프린터 카드 (출력은 프런트엔드가 \PRINTER 파일로), 마우스 카드 */
    int prn_slot, mouse_slot;
    uint8_t prn_rom[256], mouse_rom[256];
    uint8_t prn_buf[4096];
    int prn_n;
    int32_t ms_x, ms_y, ms_min[2], ms_max[2];   /* 마우스 위치·경계 */
    int32_t ms_dx, ms_dy;                       /* 프런트엔드가 준 움직임 (아직 안 읽음) */
    uint8_t ms_btn, ms_last_btn, ms_mode, ms_status, ms_irq, ms_result, ms_moved;
    /* 1.1 IIe 보조 메모리 (확장 80열 카드 64 KB)와 MMU·IOU 스위치 */
    uint8_t aux[0xC000];
    uint8_t aux_lc[16384];
    uint8_t s80store, ramrd, ramwrt, intcxrom, altzp, slotc3rom, col80, altchar, intc8rom, dhires, akd;
    /* 2.0 //c: ROM 뱅크, IOU 사용 금지(IOUDIS), VBL·마우스 인터럽트, 마우스 직교 신호(X0/X1·Y0/Y1), 직렬 포트(6551) 2개 */
    uint8_t romsw, ioudis, vblmask, xymask, x0edge, y0edge, xirq, yirq, mx0, my0, mx1, my1, sw4080;
    int32_t mcount_x, mcount_y;     /* 아직 직교 신호로 내보내지 않은 마우스 움직임 */
    uint8_t acia_cmd[2], acia_ctl[2];
    /* 소프트 스위치 */
    uint8_t text, mixed, page2, hires;
    uint8_t an[4];
    /* 키보드 */
    uint8_t kbd;                    /* 비트 7 = 새 키 */
    uint8_t upper_only;             /* II+: 소문자 → 대문자 */
    uint8_t kq[32];                 /* 키 미리 받기: 프로그램이 앞 키를 가져가면($C010) 다음 키를 래치에 */
    uint8_t kbd_seen;               /* 2.9.4: 래치의 키를 프로그램이 $C000으로 읽었음 (구조체 빈자리, 크기 그대로) */
    int kq_n;
    uint32_t kq_age;                /* 래치의 키가 안 읽힌 채 지난 프레임 수 */
    /* 버튼·패들 */
    uint8_t button[3];
    uint8_t paddle[4];
    uint64_t paddle_t0;
    /* 스피커: 이 프레임의 토글 시각 (프레임 시작 사이클 기준) */
    uint32_t tog[A2_MAX_TOGGLES];
    int ntog;
    uint8_t spk;                    /* 지금 막 상태 */
    uint8_t spk_frame_start;        /* 프레임 시작 때 상태 */
    uint64_t frame_start;
    /* 화면 */
    uint8_t fb[EMU_SCREEN_H][EMU_SCREEN_W];
    uint32_t frames;
    int flash;                      /* 깜빡임 상태 */
    int mono;                       /* 단색 모니터: HiRes·LoRes를 색 대신 점으로 */
    int line;                       /* 지금 그리는 줄 (0~261) */
    /* 소리 표본 */
    int64_t samp_fx;                /* 다음 표본 시작 (프레임 시작 기준, 사이클 x 65536) */
} Apple2;

extern Apple2 a2;
extern const EmuCore core_apple2;
extern const uint8_t a2_font5x7[64][7];
extern const uint8_t a2_font5x7_lc[32][7];   /* 2.2.1 소문자 $60~$7F */

void a2_video_line(Apple2 *m, int y);          /* video.c: 표시 줄 y(0~191)를 지금 스위치로 */
uint8_t a2_mem_peek(const Apple2 *m, uint16_t a);
#endif
