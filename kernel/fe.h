/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * fe.h - X86APPLEII 공통 프런트엔드 (UEFI 전용, 2.9.9에서 레거시 BIOS 본체 kmain.c 없앰)
 *
 * 플랫폼(uefi/main.c)과 프런트엔드(kernel/fe.c) 사이의 약속. X86MSX 3.0.3의 fe.h에서
 * MSX 의존(MSX *, 매퍼 종류)만 걷어냈고 FePlatform은 그대로다 (설계서 §1, §8.2).
 *
 * 화면: Apple II 화면(560x384)을 4:3으로 가운데에, 아래쪽에 상태 줄.
 * 키: 플랫폼이 스캔 코드 세트 1 바이트를 fe_push_key()로 넣으면 단축키 → 기계(EmuCore) 순으로 처리.
 * 시간: 플랫폼은 매 프레임 fe_frame()을 부르고, fe_speed_pct()와 fe_frame_ns()에 맞춰 기다린다.
 */
#ifndef FE_H
#define FE_H
#include <stdint.h>

typedef struct {
    uint8_t *fb;                /* 선형 프레임 버퍼 */
    uint32_t pitch;             /* 줄당 바이트 */
    uint32_t w, h;
    int bpp;                    /* 1 (8비트 팔레트) 또는 4 (32비트) */
    int bgr;                    /* bpp 4일 때 1이면 B,G,R,x 순서 */
    uint32_t scale_x, scale_y;  /* 280x192 기준 정수 배율 (진단 표시용; 실제 배치는 fe가 계산) */
    uint32_t mm_h;              /* 화면 세로 실제 크기(mm, EDID). 모르면 0 */
} FeDisplay;

/* 탐색기 항목 (플랫폼이 채움) */
typedef struct {
    char name[64];              /* 표시 이름 (UTF-8) */
    char key[256];              /* 2.7.1: 256 (긴 한글 이름). 경로로 쓸 이름 (UTF-8, 비어 있으면 name). 드라이브는 "0:" 같은 값 */
    uint8_t is_dir;
    uint32_t size;
    uint16_t year;              /* 0이면 날짜 모름 */
    uint8_t mon, day, hour, min;
} FeDirEntry;

typedef struct {
    uint32_t (*ms)(void);                                   /* 밀리초 단위 단조 시간 */
    void (*reboot)(void);
    void (*poweroff)(void);                                 /* 없으면 NULL (재부팅으로 대신) */
    void (*audio)(const int16_t *s, int n, int volume, int mute);   /* 없으면 NULL */
    int (*info)(char (*lines)[64], int max);                /* 진단 화면 내용 */
    void (*mouse_use)(int usb, int touchpad);               /* 2.9.3 마우스 설정: usb 0/1, touchpad 0 끔 1 켬 2 자동(USB 마우스가 없을 때만). 없으면 NULL */
    int (*hp_state)(void);                                  /* 2.9.1 (X86MSX 4.0.34): 이어폰 꽂힘 1 / 빠짐 0 / 모름 -1. 없으면 NULL */
    /* 폴더 목록: path ""는 최상위(드라이브 목록). 항목 수, 실패 -1 */
    int (*list_dir)(const char *path, FeDirEntry *out, int max);
    /* 3.0.2 디스크 파일 복사: 확장자를 가리지 않고 모든 파일. 없으면 list_dir를 씀 */
    int (*list_dir_all)(const char *path, FeDirEntry *out, int max);
    /* 파일을 buf에 최대 max바이트 읽기. *size = 실제 파일 크기. 성공 0 */
    int (*read_file)(const char *path, uint8_t *buf, uint32_t max, uint32_t *size);
    /* 이미 있는 파일을 len바이트로 다시 쓰기 (크기가 달라도 됨). 성공 0. 없으면 NULL */
    int (*write_file)(const char *path, const uint8_t *data, uint32_t len);
    /* 새 빈 파일(is_dir 0)이나 폴더(1) 만들기, 이미 있으면 성공. 부모 폴더는 있어야 함. 성공 0, 없으면 NULL (2.9) */
    int (*create)(const char *path, int is_dir);
    /* 3.0.2 파일 지우기 (폴더 안 됨). 성공 0, 없으면 NULL */
    int (*delete_file)(const char *path);
    /* 소리 출력 장치 고르기 (0 자동, 1 아날로그, 2 HDMI). status에 결과. 성공 0, 없으면 NULL */
    int (*audio_select)(int pref, char *status, int len);
    void (*flush)(void);                                    /* 뒤 버퍼를 지금 화면에 (UEFI Blt). 없으면 NULL */
    const char *browse_note;                                /* 탐색기 안내 (없으면 NULL) */
    void (*set_palette)(void);                              /* 8비트 모드: vdp_palette를 DAC에 (없으면 NULL) */
    /* USB 전체 용량 사용: 현재 파티션·디스크 크기(바이트). 지원 안 하면 NULL 또는 -1 */
    int (*grow_query)(uint64_t *part_bytes, uint64_t *disk_bytes);
    /* 실행: 0 성공(다시 시작 필요), 1 이미 전체 크기, -1 실패 */
    int (*grow_run)(void (*progress)(int percent, const char *what), char *err, int errlen);
    /* 하드 디스크 이미지 (2.8): 파일을 열어 두고 512바이트 섹터 단위로 읽고 쓴다 (이미지 전체를 메모리에 올리지 않음).
     * 한 번에 하나. open 성공 0 (*sectors = 파일 크기 / 512), read·write 성공 0, flush는 쓴 내용을 장치에. 없으면 NULL */
    /* 0.9 X86APPLEII: u = 0/1 (하드 디스크 카드의 1·2번), 두 파일을 함께 열어 둘 수 있음 */
    int (*hd_open)(int u, const char *path, uint32_t *sectors);
    void (*hd_close)(int u);
    int (*hd_read)(int u, uint32_t lba, uint8_t *buf512);
    int (*hd_write)(int u, uint32_t lba, const uint8_t *buf512);
    void (*hd_flush)(int u);
    int (*sound_diag)(char (*lines)[64], int max);          /* 소리 진단 화면 내용 (2.8.1). 없으면 NULL */
    int (*pad_read)(int idx, char *name, int max);          /* USB 게임패드 idx의 PAD_* 비트, 없으면 -1 (2.13). 없으면 NULL */
    int (*now)(int t[6]);                                   /* PC 시계: 년 월 일 시 분 초, 실패 -1 (2.14). 없으면 NULL */
    /* 3.0 PC 마우스: 지난 호출 뒤 움직인 양(오른쪽·아래가 +), 휠(위로 굴리면 +), 지금 버튼(비트 0 왼쪽, 1 오른쪽, 2 가운데).
     * 마우스 개수를 돌려줌 (0 = 없음). name에 장치 설명. 없으면 NULL */
    int (*mouse_read)(int *dx, int *dy, int *dz, int *buttons, char *name, int max);
    /* 3.0.2 큰 파일 만들기 (하드 디스크 이미지): size 바이트, 앞부분 prefix(plen), 나머지는 0이거나 빈 자리.
     * progress(0~100)를 가끔 부른다. 이미 있으면 실패. 성공 0. 없으면 NULL */
    int (*make_file)(const char *path, uint32_t size, const uint8_t *prefix, uint32_t plen, void (*progress)(int pct));
    uint8_t *scratch;                                       /* 상태 저장·소리 녹음용 큰 작업 메모리 (2.10, 없으면 NULL) */
    uint32_t scratch_size;
} FePlatform;

void fe_init(const FeDisplay *d, const FePlatform *p);
/* 기종 적재와 설정 복원 (HD Audio 초기화 뒤 한 번). 실패하면 fe_fatal로 멈춤 */
void fe_start(void);
void fe_set_status_text(const char *wc, const char *snd);
void fe_set_usb_text(const char *usb);
void fe_set_speed(int speed_pct, int busy_pct);         /* 측정한 실제 속도 */

void fe_push_key(uint8_t c);                            /* 인터럽트에서 불러도 됨 */
void fe_frame(void);
int  fe_speed_pct(void);                                /* 목표 속도 %. 0 = 최대 속도(기다리지 않음) */
uint32_t fe_frame_ns(void);                             /* 한 프레임 길이 (나노초, Apple II NTSC = 16,688,154) */

/* 8비트 화면 DAC 0~31에 넣을 32색 ([32][3]: 16색 + 스캔라인용 어두운 16색), DAC 224~255 장식 색 ([32][3]) */
const uint8_t *fe_palette_rgb(void);
const uint8_t *fe_ui_rgb(void);
void fe_fatal(const char *msg, const char *detail);
/* 지난번 이후 그린 줄 범위 [*y0, *y1). 없으면 *y1 <= *y0. 가져가면 비움 (UEFI GOP Blt 갱신용) */
void fe_take_dirty(uint32_t *y0, uint32_t *y1);
void fe_fill(uint32_t x, uint32_t y, uint32_t w, uint32_t h, uint8_t c);
uint32_t fe_text(uint32_t x, uint32_t y, const char *utf8, uint8_t fg, uint8_t bg);   /* 그린 폭 반환 */
#endif
