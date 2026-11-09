/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/* font.h - 화면 글꼴 (Galmuri, SIL OFL). UTF-8 문자열을 그린다. */
#ifndef MSX_FONT_H
#define MSX_FONT_H
#include <stdint.h>

typedef struct { uint32_t cp; uint32_t off; uint8_t adv, bpr; } FontGlyph;
typedef struct {
    int height, ascent, count;
    const FontGlyph *glyphs;
    const uint8_t *bits;
} UiFont;

extern const UiFont font_small;     /* Galmuri11: 줄 높이 16 */
extern const UiFont font_large;     /* Galmuri14: 줄 높이 21 */

/* UTF-8 한 글자 읽기. *s를 다음 글자로 옮긴다 */
uint32_t utf8_next(const char **s);
const FontGlyph *font_glyph(const UiFont *f, uint32_t cp);
#endif
