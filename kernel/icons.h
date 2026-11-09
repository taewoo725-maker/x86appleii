/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/* icons.h - 메뉴·상태 칩·파일 선택 아이콘 (0.5.1, X86MSX 3.0 icons.h와 같은 방식) */
#ifndef A2_ICONS_H
#define A2_ICONS_H
#include <stdint.h>
enum { ICON_FDD, ICON_DRIVE, ICON_LOCK, ICON_FOLDER, ICON_FILE, ICON_PASTE, ICON_RESET, ICON_POWER, ICON_SPEED,
       ICON_MONITOR, ICON_SOUND, ICON_MUTE, ICON_JOY, ICON_KEYBOARD, ICON_CAPS, ICON_CPU, ICON_HELP, ICON_INFO,
       ICON_GEAR, ICON_POINTER, ICON_SAVE, ICON_LOAD, ICON_CAMERA, ICON_NEWDISK, ICON_HDD, ICON_CLOCK, ICON_PRINTER, ICON_COUNT };
/* 아이콘 이름 = USB의 Icons\이름.png (바꿔 쓸 수 있음) */
extern const char *const icon_name[ICON_COUNT];
/* 부드러운 아이콘 48x48, [0] 바탕 [1] 강조, 4비트 알파 두 점씩 (tools/mkicons_hd.py) */
extern const uint8_t icon_hd[ICON_COUNT][2][48 * 48 / 2];
#endif
