/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * emucore.h - 프런트엔드(kernel/fe.c)와 기계 코어(src/) 사이의 약속 (설계서 §8.2)
 *
 * 코어는 하드웨어와 무관하다: 화면은 560x192 색 번호 버퍼, 소리는 48 kHz 모노 16비트, 파일은 콜백으로 읽는다.
 * 같은 코어가 레거시·UEFI 본체와 호스트 시험(host/a2run.c)에서 그대로 돈다.
 */
#ifndef EMUCORE_H
#define EMUCORE_H
#include <stdint.h>

#define EMU_SCREEN_W   560          /* Apple II 화면: 280 HiRes 화소 x 2점 (80열·DHGR는 560점 그대로) */
#define EMU_SCREEN_H   192
#define EMU_AUDIO_RATE 48000

/* 색 번호: 0~15 LoRes 16색 (fe가 RGB·DAC로 바꿈). 16~255는 아직 쓰지 않음 */
enum {
    EC_BLACK, EC_MAGENTA, EC_DARK_BLUE, EC_PURPLE, EC_DARK_GREEN, EC_GRAY1, EC_MED_BLUE, EC_LIGHT_BLUE,
    EC_BROWN, EC_ORANGE, EC_GRAY2, EC_PINK, EC_GREEN, EC_YELLOW, EC_AQUA, EC_WHITE
};

/* 설정 (set_option) */
enum { EMU_OPT_MONO = 1, EMU_OPT_WP0, EMU_OPT_WP1, EMU_OPT_UPPER, EMU_OPT_FLOPPY_FIRST, EMU_OPT_ROMVAR, EMU_OPT_CPU, EMU_OPT_WP_BASE = 16 };   /* WP_BASE + 드라이브 = 쓰기 금지 (0.6). FLOPPY_FIRST (1.2.1): 자동 시작 때 하드 디스크보다 드라이브 1 먼저. 2.2: ROMVAR = 다음 load의 ROM 판(-1 자동), CPU = 0 기종 기본 / 1 6502 / 2 65C02 (다음 load부터) */

/* 특수 키 (special) */
enum { EMU_SP_RESET = 1, EMU_SP_OPEN_APPLE, EMU_SP_SOLID_APPLE };

/* 0.9 하드 디스크: 프런트엔드가 이미지 파일의 512바이트 블록을 읽고 씀. 성공 0 */
typedef int (*EmuBlockRead)(int unit, uint32_t block, uint8_t *buf512);
typedef int (*EmuBlockWrite)(int unit, uint32_t block, const uint8_t *buf512);

/* 파일 읽기 콜백: 성공 0, *size = 실제 크기 */
typedef int (*EmuReadFn)(const char *path, uint8_t *buf, uint32_t max, uint32_t *size);

#define EMU_KEY_REPEAT 0x100                               /* 2.9.4: key()에 붙이면 자동 반복 (줄에 세우지 않음) */
typedef struct {
    const char *name;                                       /* "Apple ][+" 등 */
    int  (*load)(const char *machine_dir, EmuReadFn rd, char *err, int errlen);   /* ROM 읽기, 기계 조립. 성공 0 */
    void (*reset)(int cold);                                /* 0 = Ctrl+Reset, 1 = 전원 다시 */
    void (*run_frame)(void);                                /* 한 프레임 (Apple II: 17,030 사이클) */
    uint32_t frame_ns;                                      /* 한 프레임 실제 길이 (나노초) */
    const uint8_t *(*frame)(void);                          /* EMU_SCREEN_W x EMU_SCREEN_H 색 번호 */
    int  (*audio)(int16_t *out, int max);                   /* 이번 프레임 표본 수 (48 kHz 모노) */
    void (*key)(int ascii);                                 /* 눌린 글자 (0x00~0x7F), | EMU_KEY_REPEAT = 키보드 자동 반복 (2.9.4) */
    void (*key_up)(void);                                   /* 모든 키를 뗌 (IIe AKD) */
    void (*special)(int what, int down);                    /* EMU_SP_* */
    void (*paddle)(int n, int value, int button);           /* n 0~3, value 0~255 */
    uint32_t (*leds)(void);                                 /* 비트 d = 드라이브 d가 도는 중 */
    const char *(*status)(void);                            /* 상태 줄 짧은 글 (없으면 NULL) */
    /* 매체 (0.4: 5.25 드라이브 0/1). 없으면 NULL */
    int  (*media_insert)(int drive, const uint8_t *data, uint32_t size, const char *name, int wp);   /* 성공 0 */
    void (*media_eject)(int drive);
    int  (*media_dirty)(int drive);                         /* 되돌려 쓸 내용이 있음 */
    int  (*media_save)(int drive, uint8_t *out, uint32_t max);   /* 원래 형식으로, 크기 (실패 -1) */
    const char *(*media_name)(int drive);                   /* 넣은 이미지 이름, 없으면 NULL */
    void (*set_option)(int opt, int value);                 /* EMU_OPT_* (0.5) */
    int  (*key_room)(void);                                 /* 키를 더 받을 수 있는 수 (붙여넣기용) */
    /* 0.6 슬롯: 드라이브 수(디스크 카드 x 2), 드라이브가 꽂힌 슬롯, 슬롯 0~7의 카드 이름("" = 비어 있음). 없으면 NULL */
    int  (*media_count)(void);
    int  (*media_slot)(int drive);
    const char *(*slot_card)(int slot);
    int  (*media_connected)(int drive);                     /* 0.7: 드라이브 포트에 드라이브가 있음 */
    /* 0.8 상태 저장: 기계 상태를 out에 (크기, 실패 -1). 디스크 내용·ROM은 넣지 않는다 (디스크는 파일에서 다시 넣음).
     * 불러오기: 0 성공, -1 형식이 아님, -2 다른 빌드, -3 기기 구성(슬롯·드라이브 포트)이 다름 */
    uint32_t (*state_size)(void);
    int  (*state_save)(uint8_t *out, uint32_t max);
    int  (*state_load)(const uint8_t *in, uint32_t size);
    int  (*media_busy)(void);                               /* 0.8.1: 프로그램이 지금 디스크를 쓰는 중 (디스크 가속용) */
    /* 0.9 하드 디스크 카드: 대수(카드가 없으면 0), 카드 슬롯, 넣기(블록 수만, 내용은 블록 콜백으로), 빼기, 이름, 사용 중(비트 = 대), 쓰기 금지 */
    void (*set_block_io)(EmuBlockRead rd, EmuBlockWrite wr);
    int  (*hdd_count)(void);
    int  (*hdd_slot)(void);
    int  (*hdd_insert)(int unit, uint32_t blocks, const char *name, int wp);
    void (*hdd_eject)(int unit);
    const char *(*hdd_name)(int unit);
    uint32_t (*hdd_leds)(void);
    void (*hdd_set_wp)(int unit, int wp);
    /* 1.0 시계 카드: 프런트엔드의 PC 시계 (년 월 일 시 분 초, 실패 -1) */
    void (*set_clock)(int (*now)(int t[6]));
    /* 1.2 프린터 카드: 쌓인 출력 바이트를 가져감 (가져간 수). 마우스 카드: PC 마우스 움직임·단추 (카드가 없으면 0 반환) */
    int  (*printer_take)(uint8_t *out, int max);
    int  (*mouse_input)(int dx, int dy, int buttons);
    /* 2.2 ROM 판·CPU: 기종 폴더의 판들 중 ROM이 있는 것(비트 = 판 번호), 판 이름(없는 번호면 NULL), 지금 쓰는 판, 지금 CPU (CPU_6502 0 / CPU_65C02 1) */
    uint32_t (*rom_probe)(const char *machine_dir, EmuReadFn rd);
    const char *(*rom_var_name)(const char *machine_dir, int v);
    int  (*rom_var)(void);
    int  (*cpu_type)(void);
    /* 2.2.1 \SystemROMS의 파일 이름들 (프런트엔드가 폴더를 읽어 줌): 이름이 어떻든 내용으로 판을 찾음 */
    void (*set_rom_files)(const char *const *names, int n);
} EmuCore;

/* 지금 쓸 수 있는 코어 */
extern const EmuCore core_test;                             /* 0.1 빈 기계 (색 막대 + 키 소리 + CPU 자체 시험) */
extern const EmuCore core_apple2;                           /* 0.3 Apple ][+ */

#endif
