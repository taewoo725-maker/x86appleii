#!/usr/bin/env python3
# 만든이: KimTaeWoo
# 도와준이: Lee.J.H
"""mkicons_hd.py - X86APPLEII 0.5.1 아이콘 (X86MSX 3.0 mkicons_hd.py와 같은 방식). kernel/icons_hd.c와 assets/icons/*.png를 만든다.
아이콘마다 48x48 알파 두 장: [0] 바탕 그림(상태 색), [1] 강조(밝은 색, 불·릴·손잡이 등).
화면에서는 원하는 크기로 줄여(면적 평균) 카드 색 위에 섞어 그린다. 차례는 kernel/icons.h의 ICON_*와 같다."""
import os, math
from PIL import Image, ImageDraw, ImageFont
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
N, K = 48, 8
SZ = N * K
CJK = '/usr/share/fonts/opentype/noto/NotoSansCJK-Black.ttc'
INTER = '/usr/share/fonts/opentype/inter/Inter-Black.otf'

class Ic:
    def __init__(s):
        s.m = Image.new('L', (SZ, SZ), 0); s.a = Image.new('L', (SZ, SZ), 0)
        s.dm = ImageDraw.Draw(s.m); s.da = ImageDraw.Draw(s.a)
def P(*v): return [int(round(x * K)) for x in v]
def rr(d, x0, y0, x1, y1, r, f=255): d.rounded_rectangle(P(x0, y0, x1, y1), radius=int(r * K), fill=f)
def rect(d, x0, y0, x1, y1, f=255): d.rectangle(P(x0, y0, x1, y1), fill=f)
def circ(d, cx, cy, r, f=255): d.ellipse(P(cx - r, cy - r, cx + r, cy + r), fill=f)
def poly(d, pts, f=255): d.polygon([tuple(P(x, y)) for x, y in pts], fill=f)
def line(d, pts, w, f=255):
    d.line([tuple(P(x, y)) for x, y in pts], fill=f, width=int(w * K), joint='curve')
    for x, y in (pts[0], pts[-1]): circ(d, x, y, w / 2, f)
def text(d, s, cx, cy, size, font, f=0):
    ft = ImageFont.truetype(font, int(size * K))
    b = d.textbbox((0, 0), s, font=ft)
    d.text((cx * K - (b[0] + b[2]) / 2, cy * K - (b[1] + b[3]) / 2), s, font=ft, fill=f)

def keycap(ic):                                     # 키 모양: 바깥 몸통 + 윗면
    rr(ic.dm, 3, 5, 45, 45, 9)
    rr(ic.dm, 7, 8, 41, 37, 6, 0)                   # 윗면 테두리 (살짝 빈 자리)
    rr(ic.dm, 9, 10, 39, 35, 5)
def led(ic, cx=38, cy=14, r=3.6):
    circ(ic.dm, cx, cy, r + 2, 0); circ(ic.da, cx, cy, r)


def caps(ic):
    keycap(ic)
    poly(ic.dm, [(24, 13), (33, 23), (28, 23), (28, 30), (20, 30), (20, 23), (15, 23)], 0)
    led(ic, 37, 16, 2.6)
def fdd(ic):                                        # 5.25인치 플로피: 네모 + 가운데 구멍 + 헤드 창 + 인덱스 구멍 + 쓰기 금지 홈
    rr(ic.dm, 4, 4, 44, 44, 3)
    rect(ic.dm, 4, 12, 6.5, 17, 0)                   # 쓰기 금지 홈
    circ(ic.dm, 24, 22, 8.5, 0); circ(ic.da, 24, 22, 7); circ(ic.da, 24, 22, 3.6, 0)   # 허브
    rr(ic.dm, 20.5, 31, 27.5, 43, 3.5, 0)            # 헤드 창
    rr(ic.da, 22, 32.5, 26, 41.5, 2)
    circ(ic.dm, 33, 22, 1.6, 0)                      # 인덱스 구멍
    rr(ic.da, 8, 7, 18, 11, 1)                       # 라벨
def drive(ic):                                      # Disk II 드라이브: 상자 + 디스크 넣는 틈 + 문 + 불
    rr(ic.dm, 2, 9, 46, 39, 4)
    rr(ic.dm, 6, 13, 42, 26, 2.5, 0)                 # 앞판 홈
    rr(ic.da, 8, 18.5, 40, 21.5, 1.5)                # 틈
    rr(ic.dm, 20, 28, 28, 35, 2, 0); rr(ic.da, 21.5, 29.5, 26.5, 33.5, 1.2)   # 문 손잡이
    circ(ic.dm, 38, 32, 3, 0); circ(ic.da, 38, 32, 2)                         # 사용 중 불
def lock(ic):                                       # 쓰기 금지: 자물쇠
    line(ic.dm, [(15, 23), (15, 15), (17, 9.5), (24, 6.5), (31, 9.5), (33, 15), (33, 23)], 5)
    rr(ic.dm, 8, 21, 40, 44, 5)
    circ(ic.da, 24, 30.5, 3.6); rr(ic.da, 22.4, 31, 25.6, 38, 1.2)
def folder(ic):
    rr(ic.dm, 3, 9, 22, 20, 3)
    rr(ic.dm, 3, 13, 45, 41, 4)
    rr(ic.da, 3, 19, 45, 41, 4)
def file_(ic):
    poly(ic.dm, [(9, 3), (29, 3), (39, 13), (39, 45), (9, 45)])
    rr(ic.dm, 9, 3, 39, 45, 3)
    poly(ic.dm, [(28, 2), (40, 2), (40, 14)], 0)
    poly(ic.dm, [(28, 3), (28, 14), (39, 14)], 0)
    poly(ic.da, [(29, 4), (29, 13), (38, 13)])
    for y in (21, 27, 33, 39): rr(ic.da, 14, y, 34 if y < 39 else 26, y + 2.4, 1.2)
def paste(ic):                                      # 붙여넣기: 클립보드
    rr(ic.dm, 7, 7, 41, 45, 4)
    rr(ic.dm, 11, 12, 37, 41, 2, 0)
    for y in (17, 23, 29, 35): rr(ic.da, 15, y, 33 if y < 35 else 26, y + 2.6, 1.3)
    rr(ic.dm, 15, 3, 33, 12, 3); rr(ic.da, 17.5, 5, 30.5, 10, 2)
def reset(ic):                                      # 리셋: 돌아가는 화살표
    pts = [(24 + 16 * math.cos(math.radians(a)), 25 + 16 * math.sin(math.radians(a))) for a in range(-60, 241, 6)]
    line(ic.dm, pts, 5.5)
    poly(ic.da, [(31, 4), (36, 15.5), (23.5, 15)])
    line(ic.da, [(31.5, 9), (32.5, 11.5)], 3)
def power(ic):                                      # 전원 기호
    pts = [(24 + 17 * math.cos(math.radians(a)), 26 + 17 * math.sin(math.radians(a))) for a in range(-55, 236, 5)]
    line(ic.dm, pts, 5.5)
    line(ic.da, [(24, 4), (24, 24)], 5.5)
def speed(ic):                                      # 속도계
    pts = [(24 + 19 * math.cos(math.radians(a)), 30 + 19 * math.sin(math.radians(a))) for a in range(180, 361, 6)]
    line(ic.dm, pts, 5)
    for a in (200, 240, 300, 340):
        r = math.radians(a); line(ic.dm, [(24 + 12 * math.cos(r), 30 + 12 * math.sin(r)), (24 + 14 * math.cos(r), 30 + 14 * math.sin(r))], 2.4)
    line(ic.da, [(24, 30), (35, 17)], 4)
    circ(ic.da, 24, 30, 4.5)
    rr(ic.dm, 10, 37, 38, 41, 2)
def monitor(ic):                                    # 모니터: 브라운관 + 화면
    rr(ic.dm, 3, 5, 45, 37, 5)
    rr(ic.dm, 7, 9, 41, 31, 3, 0)
    rr(ic.da, 9, 11, 39, 29, 2)
    for y in (15, 20, 25): rect(ic.da, 12, y, 28 if y != 20 else 33, y + 1.6, 0)   # 글자 줄
    poly(ic.dm, [(18, 37), (30, 37), (33, 43), (15, 43)])
def speaker(ic):
    rr(ic.dm, 4, 17, 14, 31, 2)
    poly(ic.dm, [(12, 17), (25, 7), (25, 41), (12, 31)])
def sound(ic):
    speaker(ic)
    for r in (8, 14):
        pts = [(25 + r * math.cos(math.radians(a)), 24 + r * math.sin(math.radians(a))) for a in range(-50, 51, 5)]
        line(ic.da, pts, 3.6)
def mute(ic):
    speaker(ic)
    line(ic.da, [(31, 17), (43, 31)], 4); line(ic.da, [(43, 17), (31, 31)], 4)
def joy(ic):                                        # 조이스틱: 받침 + 막대 + 공 + 단추
    rr(ic.dm, 5, 33, 43, 44, 4)
    rr(ic.dm, 21.8, 14, 26.2, 36, 2)
    circ(ic.da, 24, 12, 7.5)
    circ(ic.dm, 36, 31, 3.5); circ(ic.da, 36, 31, 2.5)
def keyboard(ic):
    rr(ic.dm, 2, 11, 46, 38, 5)
    for r, (y, n, x0) in enumerate(((15, 9, 6), (21.5, 9, 7.8), (28, 8, 9.6))):
        for i in range(n): rr(ic.dm, x0 + i * 4.2, y, x0 + i * 4.2 + 2.9, y + 3.8, 0.7, 0)
    rr(ic.dm, 14, 33, 34, 35.6, 0.8, 0)
    rr(ic.da, 14.6, 33.4, 33.4, 35.2, 0.6)
def cpu(ic):                                        # 6502 칩
    rr(ic.dm, 7, 8, 41, 40, 4)
    for i in range(5):
        y = 11 + i * 6.4
        rr(ic.dm, 2, y, 7.5, y + 3, 1); rr(ic.dm, 40.5, y, 46, y + 3, 1)
    circ(ic.dm, 12.5, 13, 2, 0)
    text(ic.da, '6502', 24, 25, 10.5, INTER, 255)
    text(ic.dm, '6502', 24, 25, 10.5, INTER, 0)
def circle_mark(ic, ch):
    circ(ic.dm, 24, 24, 21); circ(ic.dm, 24, 24, 17.5, 0)
    text(ic.da, ch, 24, 24.5, 24, INTER, 255)
def help_(ic): circle_mark(ic, '?')
def info(ic): circle_mark(ic, 'i')
def gear(ic):
    teeth = 8
    pts = []
    for i in range(teeth * 4):
        a = (i / (teeth * 4)) * 2 * math.pi
        rad = 20 if (i % 4) in (0, 1) else 15
        a2 = a + (math.pi / (teeth * 4)) * (0.35 if (i % 4) in (0, 2) else -0.35)
        pts.append((24 + rad * math.cos(a2), 24 + rad * math.sin(a2)))
    poly(ic.dm, pts)
    circ(ic.dm, 24, 24, 7.5, 0); circ(ic.da, 24, 24, 4.5)
def pointer(ic):
    pts = [(4, 3), (4, 38), (13, 30), (19, 44), (25, 41), (19, 28), (31, 28)]
    poly(ic.dm, pts); line(ic.dm, pts + [pts[0]], 4)
    poly(ic.da, pts)
def tray(ic):                                       # 받침 상자 (저장·불러오기)
    line(ic.dm, [(6, 28), (6, 42), (42, 42), (42, 28)], 5)
def save(ic):                                       # 상태 저장: 상자로 들어가는 화살표
    tray(ic)
    rr(ic.da, 20.5, 4, 27.5, 22, 2)
    poly(ic.da, [(12, 19), (36, 19), (24, 33)])
def load(ic):                                       # 상태 불러오기: 상자에서 나오는 화살표
    tray(ic)
    rr(ic.da, 20.5, 15, 27.5, 34, 2)
    poly(ic.da, [(12, 18), (36, 18), (24, 4)])
def camera(ic):                                     # 화면 저장: 사진기
    rr(ic.dm, 3, 13, 45, 41, 6)
    rr(ic.dm, 15, 7, 31, 15, 3)
    circ(ic.dm, 24, 27, 10.5, 0); circ(ic.da, 24, 27, 8); circ(ic.da, 24, 27, 4, 0)
    circ(ic.da, 38, 19, 2.2)
def newdisk(ic):                                    # 새 디스크: 플로피 + 더하기
    rr(ic.dm, 4, 8, 38, 44, 3)
    circ(ic.dm, 21, 24, 7.5, 0); circ(ic.dm, 21, 24, 3.2)
    rr(ic.dm, 17.5, 32, 24.5, 42, 3, 0)
    circ(ic.dm, 37, 11, 10.5, 0)
    rr(ic.da, 34.5, 2, 39.5, 20, 2); rr(ic.da, 28, 8.5, 46, 13.5, 2)
def hdd(ic):                                        # 하드 디스크: 납작한 상자 + 원판 + 머리 팔 + 불
    rr(ic.dm, 3, 7, 45, 41, 5)
    circ(ic.dm, 21, 22, 12.5, 0); circ(ic.da, 21, 22, 11); circ(ic.da, 21, 22, 3, 0)
    line(ic.dm, [(36, 12), (25, 24)], 3.2)
    circ(ic.dm, 36, 12, 3)
    rr(ic.dm, 7, 35, 41, 37.5, 1, 0)
    circ(ic.da, 39, 31, 2.2)
def clock(ic):                                      # 시계 카드: 시계 얼굴 + 바늘
    circ(ic.dm, 24, 24, 20.5); circ(ic.dm, 24, 24, 17, 0)
    for k in range(12):
        a = math.radians(k * 30); r0 = 13.5 if k % 3 else 11.5
        line(ic.dm, [(24 + r0 * math.sin(a), 24 - r0 * math.cos(a)), (24 + 15.5 * math.sin(a), 24 - 15.5 * math.cos(a))], 1.6)
    line(ic.da, [(24, 24), (24, 12)], 3.2); line(ic.da, [(24, 24), (32, 28)], 3.2)
    circ(ic.da, 24, 24, 2.8)
def printer(ic):                                    # 프린터: 몸통 + 종이 + 나오는 종이
    rr(ic.da, 13, 4, 35, 18, 1.5)
    rr(ic.dm, 3, 16, 45, 36, 5)
    rr(ic.dm, 11, 28, 37, 44, 1.5, 0); rr(ic.da, 13, 30, 35, 44, 1)
    for y in (34, 38): rect(ic.dm, 16, y, 32, y + 1.2)
    circ(ic.dm, 39, 22, 2, 0)

ORDER = [('FDD', fdd), ('DRIVE', drive), ('LOCK', lock), ('FOLDER', folder), ('FILE', file_), ('PASTE', paste),
         ('RESET', reset), ('POWER', power), ('SPEED', speed), ('MONITOR', monitor), ('SOUND', sound), ('MUTE', mute),
         ('JOY', joy), ('KEYBOARD', keyboard), ('CAPS', caps), ('CPU', cpu), ('HELP', help_), ('INFO', info),
         ('GEAR', gear), ('POINTER', pointer), ('SAVE', save), ('LOAD', load), ('CAMERA', camera), ('NEWDISK', newdisk), ('HDD', hdd), ('CLOCK', clock), ('PRINTER', printer)]
# PNG 색 (바탕, 강조). 없으면 밝은 글자색 + Apple 초록
COLORS = {'FOLDER': ((214, 158, 30), (253, 184, 39)), 'FILE': ((200, 210, 204), (97, 187, 70)), 'POINTER': ((4, 6, 5), (255, 255, 255)),
          'POWER': ((232, 240, 234), (226, 56, 62)), 'MUTE': ((232, 240, 234), (226, 56, 62)), 'SOUND': ((232, 240, 234), (0, 157, 220)),
          'SPEED': ((232, 240, 234), (253, 184, 39)), 'JOY': ((232, 240, 234), (150, 61, 151)), 'LOCK': ((232, 240, 234), (253, 184, 39)),
          'FDD': ((90, 100, 94), (232, 240, 234)), 'NEWDISK': ((90, 100, 94), (97, 187, 70)), 'HDD': ((150, 160, 154), (232, 240, 234)), 'CLOCK': ((232, 240, 234), (253, 184, 39)), 'CAMERA': ((232, 240, 234), (0, 157, 220)), 'PASTE': ((214, 158, 30), (232, 240, 234))}
PNGNAME = {}

def main():
    enum = open(os.path.join(ROOT, 'kernel', 'icons.h'), encoding='utf-8').read().split('enum {')[1].split('}')[0]
    names = [e.strip()[5:] for e in enum.replace('\n', ' ').split(',') if e.strip().startswith('ICON_') and 'COUNT' not in e]
    assert names == [n for n, _ in ORDER], names
    out = os.path.join(ROOT, 'kernel', 'icons_hd.c')
    prev = Image.new('RGB', (len(ORDER) * 56, 112), (20, 27, 23))
    with open(out, 'w', encoding='utf-8') as f:
        f.write('/* icons_hd.c - tools/mkicons_hd.py가 만든 아이콘 (48x48 알파 2장: 바탕, 강조) */\n#include <stdint.h>\n#include "icons.h"\n\n')
        f.write('const uint8_t icon_hd[ICON_COUNT][2][48 * 48 / 2] = {   /* 4비트 알파, 한 바이트에 두 점 (앞 점 = 아래 4비트) */\n')
        for k, (n, fn) in enumerate(ORDER):
            ic = Ic(); fn(ic)
            m = ic.m.resize((N, N), Image.BOX); a = ic.a.resize((N, N), Image.BOX)
            f.write(f'    {{ /* {n} */\n')
            for L in (m, a):
                b = L.tobytes(); q = [(v * 15 + 127) // 255 for v in b]
                f.write('      {' + ','.join(str(q[i] | q[i + 1] << 4) for i in range(0, len(q), 2)) + '},\n')
            f.write('    },\n')
            # 3.0: USB Icons 폴더용 PNG (48x48, 투명 배경, 바탕 = 밝은 글자색, 강조 = 노랑) — 사용자가 바꿔 쓸 수 있음
            png = Image.new('RGBA', (N, N), (0, 0, 0, 0))
            M_, A_ = COLORS.get(n, ((232, 240, 234), (97, 187, 70)))
            for yy in range(N):
                for xx in range(N):
                    am = m.getpixel((xx, yy)) / 255; aa = a.getpixel((xx, yy)) / 255
                    oa = aa + am * (1 - aa)
                    if oa <= 0: continue
                    c = tuple(int(round((A_[i] * aa + M_[i] * am * (1 - aa)) / oa)) for i in range(3))
                    png.putpixel((xx, yy), c + (int(round(oa * 255)),))
            png.save(os.path.join(ROOT, 'assets', 'icons', PNGNAME.get(n, n) + '.png'))
            for row, (mc, ac) in enumerate((((230, 234, 242), (251, 191, 36)), ((136, 146, 166), (82, 93, 115)))):
                for yy in range(N):
                    for xx in range(N):
                        am = ((m.getpixel((xx, yy)) * 15 + 127) // 255) / 15; aa = ((a.getpixel((xx, yy)) * 15 + 127) // 255) / 15
                        c = [22, 28, 41]
                        c = [c[i] * (1 - am) + mc[i] * am for i in range(3)]
                        c = [c[i] * (1 - aa) + ac[i] * aa for i in range(3)]
                        prev.putpixel((k * 56 + 4 + xx, row * 56 + 4 + yy), tuple(int(v) for v in c))
        f.write('};\n')
    prev.save(os.path.join(os.environ.get('TMPDIR', '/tmp'), 'icons_preview.png'))
    print('wrote', out)
main()
