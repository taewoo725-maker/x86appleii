/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * apple2.c - Apple II / II+ 기계 (설계서 §4, §7). 0.3 범위
 *
 *   메모리  $0000~$BFFF RAM 48 KB, $D000~$FFFF ROM 12 KB, $C000~$C0FF 소프트 스위치, $C100~$CFFF 슬롯 ROM(0.3: 비어 있음)
 *   스위치  $C000 키, $C010 스트로브, $C030 스피커, $C050~$C057 화면, $C058~$C05F 애넌시에이터,
 *           $C061~$C063 버튼, $C064~$C067 패들, $C070 패들 시작
 *   시간    프레임 = 262줄 x 65사이클. 줄마다 CPU를 65사이클 돌리고 표시 줄이면 그 순간 스위치로 그린다.
 *   ROM     \SystemROMS\APPLE2P.ROM (0.5.1부터, 예전 \ROMS도 읽음) (12 KB, 또는 16/20/32 KB면 끝 12 KB). 없으면 대체 ROM(src/altrom.c, 자체 제작)
 *   0.4     슬롯 0 Language Card 16 KB, 슬롯 6 Disk II (\SystemROMS\DISK2.ROM 256바이트가 있을 때)
 *   0.6     슬롯 0~7을 기종 설정 파일로: \INI\<기종>\machine.ini 의 Slot0=LanguageCard, Slot4=Mockingboard,
 *           Slot6=DiskII … (파일이 없으면 Slot0=LanguageCard, Slot6=DiskII). 카드가 꽂힌 슬롯만 그 장치가 보인다:
 *           $C080+16n = 슬롯 n의 장치 선택(DEVSEL), $Cn00~$CnFF = 슬롯 n의 ROM/장치(IOSEL)
 */
#include "apple2.h"
#include <string.h>
#include <stddef.h>

Apple2 a2;

/* 대체 ROM (tools/altrom.s → src/altrom.c) */
extern const uint8_t a2_altrom[0x3000];
void bootrom_make(uint8_t *rom);                            /* 대체 Disk II 슬롯 ROM (src/bootrom.c) */
int bootrom_hook(Apple2 *m);

/* ------------------------------------------------------------------ */
/* 버스                                                                 */
/* ------------------------------------------------------------------ */
static void spk_toggle(Apple2 *m)
{
    m->spk ^= 1;
    if (m->ntog < A2_MAX_TOGGLES) m->tog[m->ntog++] = (uint32_t)(m->cpu.cycles - m->frame_start);
}

/* 패들: $C070 뒤 11 x 값 사이클 동안 비트 7 = 1 (값 255 ≈ 2.8 ms) */
static uint8_t paddle_bit(Apple2 *m, int n)
{
    uint64_t dt = m->cpu.cycles - m->paddle_t0;
    return dt < (uint64_t)m->paddle[n] * 11u ? 0x80 : 0;
}

/* Language Card 스위치 ($C080 + n): 비트 3 = 뱅크 1/2, 비트 0·1 = 읽기 RAM/ROM과 쓰기 허용.
 *   n&3: 0 RAM 읽기·쓰기 금지, 1 ROM 읽기·쓰기 허용, 2 ROM 읽기·쓰기 금지, 3 RAM 읽기·쓰기 허용
 *   쓰기 허용은 홀수 주소를 연속 두 번 "읽어야" 켜진다 (쓰기 접근은 미리 단계를 지움, 짝수 주소는 끔) */
static void lc_switch(Apple2 *m, uint8_t lo, int write)
{
    m->lc_bank2 = !(lo & 8);
    m->lc_read = (lo & 3) == 0 || (lo & 3) == 3;
    if (lo & 1) {
        if (!write) { if (m->lc_prewrite) m->lc_wren = 1; m->lc_prewrite = 1; }
        else m->lc_prewrite = 0;
    } else { m->lc_wren = 0; m->lc_prewrite = 0; }
}

static uint8_t floating_bus(Apple2 *m);
static void hdd_cmd(Apple2 *m);
/* 1.2.1 플로피 먼저: 자동 시작 ROM이 슬롯을 내려가며 찾는 중($00 = 0, $01 = $Cn)이고 하드 디스크보다 아래 슬롯
 * Disk II의 드라이브 1에 디스크가 있으면, 하드 디스크는 부팅을 사양해 그 플로피로 넘어가게 한다. PR#7은 그대로 하드 디스크 */
static int floppy_first = 1;
static int floppy_waiting(Apple2 *m)
{
    if (!floppy_first || m->ram[0] != 0 || m->ram[1] != 0xC0 + m->hdd_slot) return 0;
    for (int i = 0; i < m->ndsk; i++) if (m->dsk_slot[i] < m->hdd_slot && m->dsk[i].d[0].loaded) return 1;
    return 0;
}
static void clock_read(Apple2 *m);
static void mouse_fn(Apple2 *m, int f, uint8_t a);

/* ------------------------------------------------------------------ */
/* 2.0 Apple //c 전용 I/O (Apple IIc Technical Reference, MAME apple2e.cpp 참고)                         */
/*   $C015/$C017 읽기 = 마우스 X0/Y0 인터럽트 (읽으면 IRQ 내림), $C019 = VBL 인터럽트 대기,                    */
/*   $C02x = ROM 뱅크 바꿈, $C040~$C043 = XY·VBL 허용, X0·Y0 모서리, $C048 = 마우스 인터럽트 지움,               */
/*   $C058~$C05F = IOUDIS 꺼짐이면 마우스·VBL 스위치 (켜짐이면 ][e처럼 애넌시에이터·더블 HiRes),                 */
/*   $C060 = 40/80 스위치, $C063 = 마우스 단추(뒤집힘), $C066/$C067 = 마우스 X1/Y1 (방향),                     */
/*   $C07x = VBL 인터럽트 지움 + 패들, $C07E/$C07F 쓰기 = IOUDIS 켬/끔, 읽기 = IOUDIS / 더블 HiRes 상태,         */
/*   $C098~$C09B = 직렬 포트 1 (프린터, 6551), $C0A8~$C0AB = 직렬 포트 2 (모뎀), $C0E0 = 내장 Disk II           */
/* CPU IRQ 비트: 8 = VBL, 16 = 마우스 XY                                                                  */
/* ------------------------------------------------------------------ */
#define IRQ_IIC_VBL 8
#define IRQ_IIC_XY  16
static uint8_t paddle_bit(Apple2 *m, int n);
static uint8_t acia_io(Apple2 *m, int port, int reg, int write, uint8_t v)
{
    switch (reg) {
    case 0:                                                     /* 데이터: 보내면 포트 1은 프린터 버퍼로, 받을 것은 없음 */
        if (write && port == 0 && m->prn_n < (int)sizeof m->prn_buf) m->prn_buf[m->prn_n++] = v;
        return 0;
    case 1:                                                     /* 상태: 비트 4 보낼 수 있음, DCD·DSR 들어옴(0), 받은 것 없음. 쓰면 프로그램 리셋 */
        if (write) { m->acia_cmd[port] &= 0xE0; return 0; }
        return 0x10;
    case 2: if (write) m->acia_cmd[port] = v; return m->acia_cmd[port];
    default: if (write) m->acia_ctl[port] = v; return m->acia_ctl[port];
    }
}
static int iic_io(Apple2 *m, uint8_t lo, int write, uint8_t v, uint8_t *r)
{
    uint8_t k = m->kbd & 0x7F;
    switch (lo) {
    case 0x15: if (!write) { m->cpu.irq &= (uint8_t)~IRQ_IIC_XY; *r = (uint8_t)(k | (m->xirq ? 0x80 : 0)); return 1; } return 0;
    case 0x17: if (!write) { m->cpu.irq &= (uint8_t)~IRQ_IIC_XY; *r = (uint8_t)(k | (m->yirq ? 0x80 : 0)); return 1; } return 0;
    case 0x19: if (!write) { *r = (uint8_t)(k | ((m->cpu.irq & IRQ_IIC_VBL) ? 0x80 : 0)); return 1; } return 0;
    case 0x40: *r = m->xymask ? 0x80 : 0; return 1;
    case 0x41: *r = m->vblmask ? 0x80 : 0; return 1;
    case 0x42: *r = m->x0edge ? 0x80 : 0; return 1;
    case 0x43: *r = m->y0edge ? 0x80 : 0; return 1;
    case 0x48: m->xirq = m->yirq = 0; m->cpu.irq &= (uint8_t)~IRQ_IIC_XY; *r = 0; return 1;
    case 0x60: case 0x68: *r = m->sw4080 ? 0x80 : 0; return 1;
    case 0x63: case 0x6B: *r = m->ms_btn ? 0 : 0x80; return 1;
    case 0x66: case 0x6E: *r = m->mx1 ? 0x80 : 0; return 1;
    case 0x67: case 0x6F: *r = m->my1 ? 0x80 : 0; return 1;
    case 0x64: case 0x6C: *r = paddle_bit(m, 0); return 1;
    case 0x65: case 0x6D: *r = paddle_bit(m, 1); return 1;
    }
    if ((lo & 0xF0) == 0x20) { m->romsw ^= 1; *r = 0; return 1; }
    if ((lo & 0xF0) == 0x40) { *r = 0; return 1; }
    if (lo >= 0x58 && lo <= 0x5F && !m->ioudis) {
        switch (lo) {
        case 0x58: m->xymask = 0; break;
        case 0x59: m->xymask = 1; break;
        case 0x5A: m->vblmask = 0; m->cpu.irq &= (uint8_t)~IRQ_IIC_VBL; break;
        case 0x5B: m->vblmask = 1; break;
        case 0x5C: m->x0edge = 0; break;
        case 0x5D: m->x0edge = 1; break;
        case 0x5E: m->y0edge = 0; break;
        case 0x5F: m->y0edge = 1; break;
        }
        *r = 0; return 1;
    }
    if ((lo & 0xF0) == 0x70) {
        m->cpu.irq &= (uint8_t)~IRQ_IIC_VBL;
        m->paddle_t0 = m->cpu.cycles;
        if (lo >= 0x78) {
            if (write) { m->ioudis = !(lo & 1); *r = 0; }
            else *r = (lo & 1) ? (m->dhires ? 0x80 : 0) : (m->ioudis ? 0x80 : 0);
        } else *r = 0;
        return 1;
    }
    if (lo >= 0x90 && lo < 0xE0) {                              /* 슬롯 1~5 자리: 직렬 포트 2개만 */
        if (lo >= 0x98 && lo <= 0x9B) *r = acia_io(m, 0, lo & 3, write, v);
        else if (lo >= 0xA8 && lo <= 0xAB) *r = acia_io(m, 1, lo & 3, write, v);
        else *r = 0;
        return 1;
    }
    return 0;
}
/* 줄마다: 쌓인 마우스 움직임을 한 칸씩 직교 신호로 (X0/Y0가 뒤집힐 때 고른 모서리면 인터럽트) */
static void iic_mouse_step(Apple2 *m)
{
    int irq = 0;
    if (m->mcount_x && !(m->xymask && m->xirq)) {             /* 펌웨어가 앞 인터럽트를 받은 뒤에 다음 칸 (움직임을 잃지 않게) */
        if (m->mcount_x < 0) { m->mcount_x++; m->mx1 = 0; } else { m->mcount_x--; m->mx1 = 1; }
        if ((m->mx0 && m->x0edge) || (!m->mx0 && !m->x0edge)) { if (m->xymask) { m->xirq = 1; irq = 1; } }
        m->mx0 ^= 1;
    }
    if (m->mcount_y && !(m->xymask && m->yirq)) {
        if (m->mcount_y < 0) { m->mcount_y++; m->my1 = 1; } else { m->mcount_y--; m->my1 = 0; }
        if ((m->my0 && m->y0edge) || (!m->my0 && !m->y0edge)) { if (m->xymask) { m->yirq = 1; irq = 1; } }
        m->my0 ^= 1;
    }
    if (irq) m->cpu.irq |= IRQ_IIC_XY;
}

/* $C0xx 접근 (읽기·쓰기 공통으로 동작하는 스위치) */
static uint8_t io_access(Apple2 *m, uint16_t a, int write, uint8_t v)
{
    (void)v;
    uint8_t lo = a & 0xFF;
    if (m->model == A2M_IIC) { uint8_t r; if (iic_io(m, lo, write, v, &r)) return r; }
    if (A2_IS_E(m) && lo < 0x20) {                    /* 1.1 IIe: $C000~$C00F 쓰기 = MMU·IOU 스위치, $C011~$C01F = 상태 */
        if (lo < 0x10) {
            if (!write) { if (m->kbd & 0x80) m->kbd_seen = 1; return m->kbd; }
            int on = lo & 1;
            switch (lo >> 1) {
            case 0: m->s80store = (uint8_t)on; break;
            case 1: m->ramrd = (uint8_t)on; break;
            case 2: m->ramwrt = (uint8_t)on; break;
            case 3: m->intcxrom = (uint8_t)on; break;
            case 4: m->altzp = (uint8_t)on; break;
            case 5: m->slotc3rom = (uint8_t)on; break;
            case 6: m->col80 = (uint8_t)on; break;
            case 7: m->altchar = (uint8_t)on; break;
            }
            return 0;
        }
        uint8_t k = m->kbd & 0x7F, f = 0;
        switch (lo) {
        case 0x10: m->kbd &= 0x7F; return (uint8_t)(k | (m->akd ? 0x80 : 0));   /* 스트로브 지움, 비트 7 = 아무 키나 눌림 */
        case 0x11: f = m->lc_bank2; break;
        case 0x12: f = m->lc_read; break;
        case 0x13: f = m->ramrd; break;
        case 0x14: f = m->ramwrt; break;
        case 0x15: f = m->intcxrom; break;
        case 0x16: f = m->altzp; break;
        case 0x17: f = m->slotc3rom; break;
        case 0x18: f = m->s80store; break;
        case 0x19: f = (uint8_t)(((m->cpu.cycles - m->frame_start) % A2_CYCLES_FRAME) < 192u * A2_CYCLES_LINE); break;   /* 1 = 화면 그리는 중, 0 = 수직 귀선 */
        case 0x1A: f = m->text; break;
        case 0x1B: f = m->mixed; break;
        case 0x1C: f = m->page2; break;
        case 0x1D: f = m->hires; break;
        case 0x1E: f = m->altchar; break;
        case 0x1F: f = m->col80; break;
        }
        return (uint8_t)(k | (f ? 0x80 : 0));
    }
    switch (lo >> 4) {
    case 0x0: if (m->kbd & 0x80) m->kbd_seen = 1; return m->kbd;   /* $C000 키 (2.9.4: 읽었음 표시) */
    case 0x1: m->kbd &= 0x7F; return m->kbd;                    /* $C010 스트로브 지움 */
    case 0x2: return 0;                                         /* $C020 카세트 출력 */
    case 0x3: spk_toggle(m); return 0;                          /* $C030 스피커 */
    case 0x4: return 0;
    case 0x5:
        switch (lo & 0x0F) {
        case 0x0: m->text = 0; break;
        case 0x1: m->text = 1; break;
        case 0x2: m->mixed = 0; break;
        case 0x3: m->mixed = 1; break;
        case 0x4: m->page2 = 0; break;
        case 0x5: m->page2 = 1; break;
        case 0x6: m->hires = 0; break;
        case 0x7: m->hires = 1; break;
        default: m->an[(lo >> 1) & 3] = lo & 1;                 /* $C058~$C05F */
            if ((lo & 0x0E) == 0x0E && A2_IS_E(m)) m->dhires = !(lo & 1);   /* IIe: $C05E = 더블 HiRes 켬, $C05F = 끔 */
            break;
        }
        return 0;
    case 0x6:
        switch (lo & 7) {
        case 1: case 2: case 3: return m->button[(lo & 7) - 1] ? 0x80 : 0;
        case 4: case 5: case 6: case 7: return paddle_bit(m, (lo & 7) - 4);
        default: return 0;                                      /* $C060 카세트 입력 */
        }
    case 0x7: m->paddle_t0 = m->cpu.cycles; return 0;           /* $C070 패들 시작 */
    default: {                                                  /* $C080~$C0FF: 슬롯 0~7의 장치 선택 */
        int sl = (lo >> 4) - 8;
        switch (m->slot[sl]) {
        case CARD_LANGUAGE: lc_switch(m, lo, write); return 0;
        case CARD_DISK2: return disk2_io(&m->dsk[m->slot_dsk[sl]], lo & 15, write, v, m->cpu.cycles);
        case CARD_SAM:                                          /* S.A.M.: 쓰면 DAC, 읽으면 떠 있는 버스 (OpenEmulator SAMDACCard) */
            if (write) { m->sam_val = v; if (m->nsam < A2_SAM_EV) { m->sam_t[m->nsam] = (uint32_t)(m->cpu.cycles - m->frame_start); m->sam_v[m->nsam++] = v; } }
            return floating_bus(m);
        case CARD_PRINTER:                                      /* 프린터: $C0n0 쓰기 = 한 바이트 */
            if (write && (lo & 15) == 0 && m->prn_n < (int)sizeof m->prn_buf) m->prn_buf[m->prn_n++] = v;
            return floating_bus(m);
        case CARD_MOUSE:                                        /* 마우스: $C0n0~7 쓰기 = 함수, $C0n8 = 결과 (비트 0 → C) */
            if (write && (lo & 15) < 8) mouse_fn(m, lo & 7, v);
            if ((lo & 15) == 8) return m->ms_result;
            return floating_bus(m);
        case CARD_CLOCK:                                        /* 시계 카드: $C0n0 쓰기 = $0200에 시각 */
            if (write && (lo & 15) == 0) clock_read(m);
            return floating_bus(m);
        case CARD_HDD:                                          /* 하드 디스크 카드 (hdd.h) */
            switch (lo & 15) {
            case 0: if (write) hdd_cmd(m); return m->hdd.err;
            case 4: if (write) { if (floppy_waiting(m)) m->hdd.err = 0x28; else hdd_cmd(m); } return m->hdd.err;
            case 1: return m->hdd.err;
            case 2: return m->hdd.x;
            case 3: return m->hdd.y;
            }
            return floating_bus(m);
        default: return floating_bus(m);                        /* 빈 슬롯 */
        }
    }
    }
    return 0;
}

/* 떠 있는 버스 (설계서 §4.5): 비디오 회로가 이 사이클에 읽는 바이트. 줄 = 프레임 안 사이클 / 65, 가로 = 나머지 - 25 (40 표시 사이클).
 * 귀선 구간은 그 줄 앞쪽 주소 (근사) */
static uint8_t floating_bus(Apple2 *m)
{
    uint32_t t = (uint32_t)((m->cpu.cycles - m->frame_start) % A2_CYCLES_FRAME);
    int line = (int)(t / A2_CYCLES_LINE), h = (int)(t % A2_CYCLES_LINE) - 25;
    if (h < 0) h = 0;
    if (line >= 192) line = line % 192;
    int textmode = m->text || (m->mixed && line >= 160);
    uint16_t a;
    if (!textmode && m->hires)
        a = (uint16_t)(0x2000 + (m->page2 ? 0x2000 : 0) + (line & 7) * 0x400 + ((line >> 3) & 7) * 0x80 + (line >> 6) * 0x28 + h);
    else {
        int row = line >> 3;
        a = (uint16_t)(0x0400 + (m->page2 ? 0x400 : 0) + (row & 7) * 0x80 + (row >> 3) * 0x28 + h);
    }
    return m->ram[a];
}

static inline uint8_t *lc_ptr(Apple2 *m, uint16_t a)
{
    uint8_t *b = (A2_IS_E(m) && m->altzp) ? m->aux_lc : m->lc_ram;   /* IIe: ALTZP면 보조 메모리의 LC */
    if (a >= 0xE000) return &b[8192 + (a - 0xE000)];
    return &b[(m->lc_bank2 ? 4096 : 0) + (a - 0xD000)];
}
/* 1.1 IIe: $0000~$BFFF가 어느 64K인지 (ALTZP, RAMRD/RAMWRT, 80STORE + PAGE2) */
static inline int iie_aux(const Apple2 *m, uint16_t a, int write)
{
    if (a < 0x200) return m->altzp;
    if (m->s80store && ((a >= 0x400 && a < 0x800) || (m->hires && a >= 0x2000 && a < 0x4000))) return m->page2;
    return write ? m->ramwrt : m->ramrd;
}
static uint8_t slot_rom_read(Apple2 *m, uint16_t a);

static uint8_t bus_read(void *ctx, uint16_t a)
{
    Apple2 *m = ctx;
    if (m->model == A2M_IIC) {                                  /* 2.0 //c: 슬롯 없음, $C100~$FFFF는 늘 내장 ROM (뱅크 2개) */
        if (a < 0xC000) return iie_aux(m, a, 0) ? m->aux[a] : m->ram[a];
        if (a < 0xC100) return io_access(m, a, 0, 0);
        if (a >= 0xD000 && m->lc_read) return *lc_ptr(m, a);
        if (m->romsw && m->iic_rom32) return m->rom2[a - 0xC000];
        return a >= 0xD000 ? m->rom[a - 0xD000] : m->cxrom[a - 0xC000];
    }
    if (A2_IS_E(m)) {                                 /* 1.1 IIe */
        if (a < 0xC000) return iie_aux(m, a, 0) ? m->aux[a] : m->ram[a];
        if (a >= 0xD000) return m->lc_read ? *lc_ptr(m, a) : m->rom[a - 0xD000];
        if (a < 0xC100) return io_access(m, a, 0, 0);
        if (a == 0xCFFF) { m->c8_slot = 0; m->intc8rom = 0; }
        if (a < 0xC800) {
            int sl = (a >> 8) & 7;
            if (m->intcxrom) return m->cxrom[a - 0xC000];
            if (sl == 3 && !m->slotc3rom) { m->intc8rom = 1; return m->cxrom[a - 0xC000]; }   /* 슬롯 3 = 내장 80열 펌웨어 */
            return slot_rom_read(m, a);
        }
        if (m->intcxrom || m->intc8rom) return m->cxrom[a - 0xC000];
        return floating_bus(m);
    }
    if (a < 0xC000) return m->ram[a];
    if (a >= 0xD000) return (m->lc_on && m->lc_read) ? *lc_ptr(m, a) : m->rom[a - 0xD000];
    if (a < 0xC100) return io_access(m, a, 0, 0);
    if (a == 0xCFFF) m->c8_slot = 0;                            /* $CFFF: 모든 카드의 확장 ROM 끔 (OpenEmulator AppleIISlotController) */
    if (a < 0xC800) return slot_rom_read(m, a);
    return floating_bus(m);                                     /* $C800~$CFFF = 떠 있는 버스 */
}

/* $Cn00~$CnFF: 슬롯 n의 ROM·장치 */
static uint8_t slot_rom_read(Apple2 *m, uint16_t a)
{
    {
        int sl = (a >> 8) & 7;
        m->c8_slot = sl;                                        /* 이 카드의 $C800 확장 ROM 켬 (지금 카드들은 확장 ROM이 없음) */
        switch (m->slot[sl]) {
        case CARD_DISK2:
            /* 대체 부트 ROM은 그 카드의 드라이브 1에 디스크가 있을 때만 보인다 (없으면 자동 시작 ROM이 디스크 대신 BASIC으로 감) */
            if (m->has_disk == 1 || m->dsk[m->slot_dsk[sl]].d[0].loaded) return m->disk_rom[a & 0xFF];
            break;
        case CARD_MOCKING: return mb_read(&m->mb, (uint8_t)a, m->cpu.cycles, m->frame_start);
        case CARD_HDD: return m->hdd.rom[a & 0xFF];
        case CARD_CLOCK: return m->clock_rom[a & 0xFF];
        case CARD_PRINTER: return m->prn_rom[a & 0xFF];
        case CARD_MOUSE: return m->mouse_rom[a & 0xFF];
        }
    }
    return floating_bus(m);                                     /* 빈 슬롯 ROM, $C800~$CFFF = 떠 있는 버스 */
}

static void bus_write(void *ctx, uint16_t a, uint8_t v)
{
    Apple2 *m = ctx;
    if (A2_IS_E(m)) {                                 /* 1.1 IIe */
        if (a < 0xC000) { if (iie_aux(m, a, 1)) m->aux[a] = v; else m->ram[a] = v; return; }
        if (a < 0xC100) { io_access(m, a, 1, v); return; }
        if (m->model == A2M_IIC) { if (a >= 0xD000 && m->lc_wren) *lc_ptr(m, a) = v; return; }
        if (a == 0xCFFF) { m->c8_slot = 0; m->intc8rom = 0; }
        if (a < 0xC800) {
            int sl = (a >> 8) & 7;
            if (m->intcxrom || (sl == 3 && !m->slotc3rom)) { if (sl == 3) m->intc8rom = 1; return; }
            m->c8_slot = sl;
            if (m->slot[sl] == CARD_MOCKING) mb_write(&m->mb, (uint8_t)a, v, m->cpu.cycles, m->frame_start);
            return;
        }
        if (a >= 0xD000 && m->lc_wren) *lc_ptr(m, a) = v;
        return;
    }
    if (a < 0xC000) { m->ram[a] = v; return; }
    if (a < 0xC100) { io_access(m, a, 1, v); return; }
    if (a == 0xCFFF) m->c8_slot = 0;
    if (a < 0xC800) { m->c8_slot = (a >> 8) & 7; if (m->slot[(a >> 8) & 7] == CARD_MOCKING) mb_write(&m->mb, (uint8_t)a, v, m->cpu.cycles, m->frame_start); return; }
    if (a >= 0xD000 && m->lc_on && m->lc_wren) *lc_ptr(m, a) = v;
}

/* ------------------------------------------------------------------ */
/* 하드 디스크 카드 명령 (0.9, hdd.h): 0페이지 $42~$47을 읽어 바로 실행 (DMA처럼 한 번에)            */
/* ------------------------------------------------------------------ */
static EmuBlockRead blk_rd;
static EmuBlockWrite blk_wr;
static uint8_t mem_load(Apple2 *m, uint16_t a)                /* 스위치를 건드리지 않는 읽기 (I/O 자리는 0) */
{
    if (a < 0xC000) return (A2_IS_E(m) && iie_aux(m, a, 0)) ? m->aux[a] : m->ram[a];
    if (a >= 0xD000) return (m->lc_on && m->lc_read) ? *lc_ptr(m, a) : m->rom[a - 0xD000];
    return 0;
}
static void mem_store(Apple2 *m, uint16_t a, uint8_t v)
{
    if (a < 0xC000) { if (A2_IS_E(m) && iie_aux(m, a, 1)) m->aux[a] = v; else m->ram[a] = v; }
    else if (a >= 0xD000 && m->lc_on && m->lc_wren) *lc_ptr(m, a) = v;
}
static void hdd_cmd(Apple2 *m)
{
    uint8_t cmd = m->ram[0x42], unit = m->ram[0x43];
    uint16_t buf = (uint16_t)(m->ram[0x44] | m->ram[0x45] << 8);
    uint32_t blk = (uint32_t)(m->ram[0x46] | m->ram[0x47] << 8);
    int u = unit >> 7;
    HddUnit *h = &m->hdd.u[u];
    static uint8_t tmp[512];
    m->hdd.x = m->hdd.y = 0;
    if (!h->loaded) { m->hdd.err = 0x28; return; }               /* 장치 없음 */
    m->hdd.led_until[u] = m->cpu.cycles + 102048;                 /* 0.1초 */
    switch (cmd) {
    case 0: {                                                   /* STATUS: 블록 수 */
        uint32_t n = h->blocks > 65535 ? 65535 : h->blocks;
        m->hdd.x = (uint8_t)n; m->hdd.y = (uint8_t)(n >> 8);
        m->hdd.err = 0;                                         /* 쓰기 금지는 WRITE에서 $2B로 알림 */
        break;
    }
    case 1:                                                     /* READ */
        if (blk >= h->blocks) { m->hdd.err = 0x2D; break; }
        if (!blk_rd || blk_rd(u, blk, tmp)) { m->hdd.err = 0x27; break; }
        for (int i = 0; i < 512; i++) mem_store(m, (uint16_t)(buf + i), tmp[i]);
        m->hdd.err = 0;
        break;
    case 2:                                                     /* WRITE */
        if (h->wp) { m->hdd.err = 0x2B; break; }
        if (blk >= h->blocks) { m->hdd.err = 0x2D; break; }
        for (int i = 0; i < 512; i++) tmp[i] = mem_load(m, (uint16_t)(buf + i));
        m->hdd.err = (!blk_wr || blk_wr(u, blk, tmp)) ? 0x27 : 0;
        break;
    case 3: m->hdd.err = h->wp ? 0x2B : 0; break;               /* FORMAT: 할 일 없음 */
    default: m->hdd.err = 0x01; break;                          /* 모르는 명령 */
    }
}

/* 시계 카드 (1.0): ThunderClock 문자열 "MM,WW,DD,HH,MM,SS" (WW = 요일 0 일요일) + CR, 비트 7 켬, $0200부터 */
static int (*clock_now)(int t[6]);
static void clock_read(Apple2 *m)
{
    int t[6] = { 2026, 1, 1, 0, 0, 0 };
    if (!clock_now || clock_now(t)) { t[0] = 2026; t[1] = 1; t[2] = 1; t[3] = t[4] = t[5] = 0; }
    int y = t[0], mo = t[1], d = t[2];                          /* 요일: Sakamoto */
    static const int k[12] = { 0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4 };
    int yy = mo < 3 ? y - 1 : y, wd = (yy + yy / 4 - yy / 100 + yy / 400 + k[(mo - 1) % 12] + d) % 7;
    int v[6] = { mo, wd, d, t[3], t[4], t[5] }, p = 0x200;
    for (int i = 0; i < 6; i++) {
        m->ram[p++] = (uint8_t)(0x80 | ('0' + v[i] / 10 % 10));
        m->ram[p++] = (uint8_t)(0x80 | ('0' + v[i] % 10));
        m->ram[p++] = (uint8_t)(i < 5 ? 0xAC : 0x8D);           /* ',' 또는 CR */
    }
}
static void a_set_clock(int (*now)(int t[6])) { clock_now = now; }

/* ------------------------------------------------------------------ */
/* 1.2 마우스 카드 (Apple Mouse 약속): 화면 구멍 X $0478+n/$0578+n, Y $04F8+n/$05F8+n, 상태 $0778+n, 방식 $07F8+n      */
/*   상태 비트 7 지금 단추, 6 지난번 단추, 5 움직임, 3 VBL 인터럽트, 2 단추 인터럽트, 1 움직임 인터럽트              */
/*   방식 비트 0 켬, 1 움직이면 인터럽트, 2 단추면 인터럽트, 3 VBL마다 인터럽트. 인터럽트 = CPU IRQ 비트 2          */
/* ------------------------------------------------------------------ */
static void ms_hole(Apple2 *m, int base, int v) { m->ram[base + m->mouse_slot] = (uint8_t)v; }
static void ms_put(Apple2 *m)
{
    ms_hole(m, 0x478, m->ms_x & 255); ms_hole(m, 0x578, (m->ms_x >> 8) & 255);
    ms_hole(m, 0x4F8, m->ms_y & 255); ms_hole(m, 0x5F8, (m->ms_y >> 8) & 255);
    ms_hole(m, 0x778, m->ms_status); ms_hole(m, 0x7F8, m->ms_mode);
}
static void ms_apply(Apple2 *m)                                 /* 쌓인 움직임을 위치로 (경계 안) */
{
    if (m->ms_dx || m->ms_dy) m->ms_moved = 1;
    m->ms_x += m->ms_dx; m->ms_y += m->ms_dy; m->ms_dx = m->ms_dy = 0;
    for (int ax = 0; ax < 2; ax++) {
        int32_t *p = ax ? &m->ms_y : &m->ms_x;
        if (*p < m->ms_min[ax]) *p = m->ms_min[ax];
        if (*p > m->ms_max[ax]) *p = m->ms_max[ax];
    }
}
static void mouse_fn(Apple2 *m, int f, uint8_t a)
{
    m->ms_result = 0;
    switch (f) {
    case 0: m->ms_mode = a & 0x0F; if (!(m->ms_mode & 1)) { m->ms_irq = 0; m->cpu.irq &= (uint8_t)~4; } ms_hole(m, 0x7F8, m->ms_mode); break;   /* SETMOUSE */
    case 1:                                                     /* SERVEMOUSE: 우리 인터럽트면 C = 0 */
        if (m->ms_irq) { m->ms_status = (uint8_t)((m->ms_status & 0xF1) | m->ms_irq); m->ms_irq = 0; m->cpu.irq &= (uint8_t)~4; ms_hole(m, 0x778, m->ms_status); }
        else m->ms_result = 1;
        break;
    case 2: {                                                   /* READMOUSE: 위치·상태를 화면 구멍에 */
        ms_apply(m);
        uint8_t st = (uint8_t)((m->ms_btn ? 0x80 : 0) | (m->ms_last_btn ? 0x40 : 0) | (m->ms_moved ? 0x20 : 0) | (m->ms_status & 0x0E));
        m->ms_last_btn = m->ms_btn; m->ms_moved = 0;
        m->ms_status = st & 0xF1;                               /* 인터럽트 비트는 읽으면 지움 */
        ms_put(m); ms_hole(m, 0x778, st);
        break;
    }
    case 3: m->ms_x = m->ms_y = 0; ms_apply(m); ms_put(m); break;   /* CLEARMOUSE */
    case 4:                                                     /* POSMOUSE: 화면 구멍의 위치로 */
        m->ms_x = m->ram[0x478 + m->mouse_slot] | m->ram[0x578 + m->mouse_slot] << 8;
        m->ms_y = m->ram[0x4F8 + m->mouse_slot] | m->ram[0x5F8 + m->mouse_slot] << 8;
        if (m->ms_x & 0x8000) m->ms_x -= 0x10000;
        if (m->ms_y & 0x8000) m->ms_y -= 0x10000;
        break;
    case 5: {                                                   /* CLAMPMOUSE: A 0 = X, 1 = Y. 최소 $0478/$0578, 최대 $04F8/$05F8 (슬롯 0 자리) */
        int ax = a & 1;
        int32_t lo = m->ram[0x478] | m->ram[0x578] << 8, hi = m->ram[0x4F8] | m->ram[0x5F8] << 8;
        if (lo & 0x8000) lo -= 0x10000;
        if (hi & 0x8000) hi -= 0x10000;
        m->ms_min[ax] = lo; m->ms_max[ax] = hi;
        ms_apply(m); ms_put(m);
        break;
    }
    case 6: m->ms_x = m->ms_min[0]; m->ms_y = m->ms_min[1]; ms_put(m); break;   /* HOMEMOUSE */
    case 7:                                                     /* INITMOUSE */
        m->ms_min[0] = m->ms_min[1] = 0; m->ms_max[0] = m->ms_max[1] = 1023;
        m->ms_x = m->ms_y = 0; m->ms_dx = m->ms_dy = 0; m->ms_mode = 0; m->ms_status = 0; m->ms_irq = 0; m->ms_moved = 0;
        m->cpu.irq &= (uint8_t)~4;
        ms_put(m);
        break;
    }
}
/* 프레임마다 (VBL): 인터럽트 방식이면 IRQ */
static void mouse_vbl(Apple2 *m)
{
    if (m->mouse_slot < 0 || !(m->ms_mode & 1)) return;
    uint8_t i = 0;
    if (m->ms_mode & 8) i |= 8;
    if ((m->ms_mode & 2) && (m->ms_dx || m->ms_dy)) i |= 2;
    if ((m->ms_mode & 4) && m->ms_btn != m->ms_last_btn) i |= 4;
    if (i) { m->ms_irq |= i; m->cpu.irq |= 4; }
}
static int a_mouse_input(int dx, int dy, int buttons)
{
    if (a2.model == A2M_IIC) { a2.mcount_x += dx * 2; a2.mcount_y += dy * 2;   /* 인터럽트는 두 칸에 한 번 → PC 1칸 = //c 1칸 */ a2.ms_btn = (uint8_t)(buttons & 1); return 1; }   /* //c 내장 마우스 */
    if (a2.mouse_slot < 0) return 0;
    a2.ms_dx += dx; a2.ms_dy += dy; a2.ms_btn = (uint8_t)(buttons & 1);
    return 1;
}
static int a_printer_take(uint8_t *out, int max)
{
    int n = a2.prn_n < max ? a2.prn_n : max;
    memcpy(out, a2.prn_buf, (size_t)n);
    memmove(a2.prn_buf, a2.prn_buf + n, (size_t)(a2.prn_n - n));
    a2.prn_n -= n;
    return n;
}

/* 시험용: 텍스트 페이지 1의 글자 (화면 코드 → ASCII) */
uint8_t a2_text_char(int row, int col)
{
    uint8_t c = a2.ram[0x0400 + (row & 7) * 0x80 + (row >> 3) * 0x28 + col] & 0x3F;
    return (uint8_t)(c < 0x20 ? c + 0x40 : c);
}

uint8_t a2_mem_peek(const Apple2 *m, uint16_t a)
{
    if (a < 0xC000) return m->ram[a];
    if (a >= 0xD000) return m->rom[a - 0xD000];
    return 0;
}

/* ------------------------------------------------------------------ */
/* 적재·리셋                                                            */
/* ------------------------------------------------------------------ */
static void make_charrom(Apple2 *m)
{
    for (int i = 0; i < 64; i++) {
        int ascii = i < 0x20 ? 0x40 + i : i;                    /* 화면 코드 & $3F → 글자 */
        for (int r = 0; r < 8; r++)
            m->charrom[i * 8 + r] = r < 7 ? (uint8_t)(a2_font5x7[ascii - 0x20][r] << 1) : 0;
    }
}

static char st_msg[128];
static void key_feed(Apple2 *m);

/* ------------------------------------------------------------------ */
/* 슬롯 구성 (0.6): machine.ini 읽기                                     */
/* ------------------------------------------------------------------ */
static const char *const card_name[CARD_COUNT] = { "", "Language Card", "Disk II", "Mockingboard", "S.A.M.", "Hard Disk", "Clock", "Printer", "Mouse" };
static char slot_msg[96];                                   /* 설정 파일 문제 (상태 줄) */

static int lc_eq(const char *a, const char *b)               /* 대소문자·빈칸·'-'·'_' 무시하고 같은가 */
{
    for (;;) {
        while (*a == ' ' || *a == '-' || *a == '_') a++;
        while (*b == ' ' || *b == '-' || *b == '_') b++;
        char x = *a, y = *b;
        if (x >= 'A' && x <= 'Z') x += 32;
        if (y >= 'A' && y <= 'Z') y += 32;
        if (x != y) return 0;
        if (!x) return 1;
        a++; b++;
    }
}

static int card_of(const char *v)
{
    if (!*v || lc_eq(v, "empty") || lc_eq(v, "none")) return CARD_NONE;
    if (lc_eq(v, "languagecard") || lc_eq(v, "lc") || lc_eq(v, "16k")) return CARD_LANGUAGE;
    if (lc_eq(v, "diskii") || lc_eq(v, "disk2") || lc_eq(v, "disk")) return CARD_DISK2;
    if (lc_eq(v, "mockingboard") || lc_eq(v, "mb")) return CARD_MOCKING;
    if (lc_eq(v, "sam") || lc_eq(v, "s.a.m.") || lc_eq(v, "samdac")) return CARD_SAM;
    if (lc_eq(v, "harddisk") || lc_eq(v, "hdd") || lc_eq(v, "hdv") || lc_eq(v, "prodosblock")) return CARD_HDD;
    if (lc_eq(v, "clock") || lc_eq(v, "thunderclock") || lc_eq(v, "rtc")) return CARD_CLOCK;
    if (lc_eq(v, "printer") || lc_eq(v, "parallel") || lc_eq(v, "grappler")) return CARD_PRINTER;
    if (lc_eq(v, "mouse") || lc_eq(v, "applemouse")) return CARD_MOUSE;
    return -1;
}

static void slot_problem(const char *t, int sl)
{
    if (slot_msg[0]) return;
    int k = 0;
    const char *p = "machine.ini: ";
    while (*p) slot_msg[k++] = *p++;
    while (*t && k < 80) slot_msg[k++] = *t++;
    if (sl >= 0) { slot_msg[k++] = ' '; slot_msg[k++] = 'S'; slot_msg[k++] = (char)('0' + sl); }
    slot_msg[k] = 0;
}

static void slots_config(const char *dir, EmuReadFn rd)
{
    static uint8_t ini[4096];
    uint8_t want[8] = { CARD_LANGUAGE, 0, 0, 0, 0, 0, CARD_DISK2, 0 };   /* 파일이 없을 때: II+ 기본 */
    uint8_t conn[8][2];
    memset(conn, 1, sizeof conn);                           /* 드라이브는 기본으로 둘 다 연결 */
    slot_msg[0] = 0;
    char path[160];
    int k = 0;
    for (const char *p = dir; p && *p && k < 140; p++) path[k++] = *p;
    const char *f = "\\machine.ini";
    for (const char *p = f; *p; p++) path[k++] = *p;
    path[k] = 0;
    uint32_t sz = 0;
    if (dir && dir[0] && rd && !rd(path, ini, sizeof ini - 1, &sz)) {
        if (sz > sizeof ini - 1) sz = sizeof ini - 1;
        ini[sz] = 0;
        memset(want, 0, sizeof want);
        char *q = (char *)ini;
        while (*q) {
            char *line = q;
            while (*q && *q != '\n' && *q != '\r') q++;
            if (*q) *q++ = 0;
            char *c = line;
            while (*c && *c != ';' && *c != '#') c++;
            *c = 0;                                             /* ; 뒤는 설명 */
            while (*line == ' ' || *line == '\t') line++;
            if ((line[0] | 32) != 's' || (line[1] | 32) != 'l' || (line[2] | 32) != 'o' || (line[3] | 32) != 't') continue;
            if (line[4] < '0' || line[4] > '7') continue;
            int sl = line[4] - '0';
            char *v = line + 5;
            int drv = -1;                                       /* SlotN.Drive1 / SlotN.Drive2 (0.7: 카드의 드라이브 포트) */
            if (*v == '.' && (v[1] | 32) == 'd' && (v[2] | 32) == 'r' && (v[3] | 32) == 'i' && (v[4] | 32) == 'v' && (v[5] | 32) == 'e' && (v[6] == '1' || v[6] == '2')) { drv = v[6] - '1'; v += 7; }
            while (*v == ' ' || *v == '\t') v++;
            if (*v != '=') continue;
            v++;
            while (*v == ' ' || *v == '\t') v++;
            char *e = v + strlen(v);
            while (e > v && (e[-1] == ' ' || e[-1] == '\t')) *--e = 0;
            if (drv >= 0) {                                     /* DiskII = 드라이브 있음, Empty = 없음 */
                if (lc_eq(v, "diskii") || lc_eq(v, "disk2") || lc_eq(v, "diskiidrive")) conn[sl][drv] = 1;
                else if (!*v || lc_eq(v, "empty") || lc_eq(v, "none")) conn[sl][drv] = 0;
                else slot_problem("모르는 드라이브", sl);
                continue;
            }
            int cd = card_of(v);
            if (cd < 0) { slot_problem("모르는 카드", sl); continue; }
            if (cd == CARD_LANGUAGE && sl != 0) { slot_problem("Language Card는 슬롯 0에만", sl); continue; }
            if (sl == 0 && cd != CARD_LANGUAGE && cd != CARD_NONE) { slot_problem("슬롯 0에는 Language Card만", sl); continue; }
            want[sl] = (uint8_t)cd;
        }
    }
    a2.ndsk = 0;
    a2.mb_slot = -1;
    a2.sam_slot = -1;
    a2.hdd_slot = -1;
    a2.clock_slot = -1;
    a2.prn_slot = a2.mouse_slot = -1;
    for (int sl = 0; sl < 8; sl++) {
        a2.slot_dsk[sl] = -1;
        int cd = want[sl];
        if (cd == CARD_DISK2 && a2.ndsk >= A2_MAX_DISK2) { slot_problem("Disk II는 2장까지", sl); cd = CARD_NONE; }
        if (cd == CARD_MOCKING && a2.mb_slot >= 0) { slot_problem("Mockingboard는 1장만", sl); cd = CARD_NONE; }
        if (cd == CARD_SAM && a2.sam_slot >= 0) { slot_problem("S.A.M.은 1장만", sl); cd = CARD_NONE; }
        if (cd == CARD_HDD && a2.hdd_slot >= 0) { slot_problem("하드 디스크 카드는 1장만", sl); cd = CARD_NONE; }
        if (cd == CARD_HDD) { a2.hdd_slot = sl; hdd_make_rom(a2.hdd.rom, sl); }
        if (cd == CARD_CLOCK && a2.clock_slot >= 0) { slot_problem("시계 카드는 1장만", sl); cd = CARD_NONE; a2.slot[sl] = CARD_NONE; }
        if (cd == CARD_CLOCK) { a2.clock_slot = sl; clock_make_rom(a2.clock_rom, sl); }
        if ((cd == CARD_PRINTER && a2.prn_slot >= 0) || (cd == CARD_MOUSE && a2.mouse_slot >= 0)) { slot_problem("프린터·마우스 카드는 1장씩", sl); cd = CARD_NONE; }
        if (cd == CARD_PRINTER) { a2.prn_slot = sl; printer_make_rom(a2.prn_rom, sl); }
        if (cd == CARD_MOUSE) { a2.mouse_slot = sl; mouse_make_rom(a2.mouse_rom, sl); }
        a2.slot[sl] = (uint8_t)cd;
        if (cd == CARD_MOCKING) a2.mb_slot = sl;
        if (cd == CARD_SAM) a2.sam_slot = sl;
    }
    /* 디스크 카드 번호: 슬롯 번호가 큰 쪽부터 (자동 시작 ROM이 7 → 1로 찾으므로 부팅하는 카드가 드라이브 1·2) */
    for (int sl = 7; sl >= 1; sl--)
        if (a2.slot[sl] == CARD_DISK2) {
            a2.slot_dsk[sl] = (int8_t)a2.ndsk; a2.dsk_slot[a2.ndsk] = sl; disk2_init(&a2.dsk[a2.ndsk]);
            a2.dsk_conn[a2.ndsk][0] = conn[sl][0]; a2.dsk_conn[a2.ndsk][1] = conn[sl][1];
            a2.ndsk++;
        }
    if (a2.model == A2M_IIC) {                                  /* 2.0 //c: 슬롯이 없음. 본체에 Disk II(슬롯 6 자리, 드라이브 1 내장 + 2 바깥), 직렬 포트 1 = 프린터 */
        memset(a2.slot, 0, sizeof a2.slot);
        a2.ndsk = 0; a2.mb_slot = a2.sam_slot = a2.hdd_slot = a2.clock_slot = a2.mouse_slot = -1;
        for (int sl = 0; sl < 8; sl++) a2.slot_dsk[sl] = -1;
        a2.slot[6] = CARD_DISK2; a2.slot_dsk[6] = 0; a2.dsk_slot[0] = 6; disk2_init(&a2.dsk[0]); a2.dsk[0].iwm = 1;
        a2.dsk_conn[0][0] = a2.dsk_conn[0][1] = 1;
        a2.ndsk = 1;
        a2.prn_slot = 1;
        slot_msg[0] = 0;
    }
    a2.lc_on = a2.slot[0] == CARD_LANGUAGE;
    if (A2_IS_E(&a2)) { a2.slot[0] = CARD_LANGUAGE; a2.lc_on = 1; }   /* IIe: Language Card는 본체에 */
}

/* 1.1 기종: 기종 폴더 이름 끝 (…\APPLE2EE = Enhanced //e, …\APPLE2E = //e, 그 밖 = ][+) */
static int ends_ci(const char *s, const char *e)
{
    int n = 0, k = 0;
    while (s[n]) n++;
    while (e[k]) k++;
    if (k > n) return 0;
    for (int i = 0; i < k; i++) { char a = s[n - k + i], b = e[i]; if (a >= 'A' && a <= 'Z') a += 32; if (a != b) return 0; }
    return 1;
}
static int model_of(const char *dir)
{
    if (!dir) return A2M_PLUS;
    if (ends_ci(dir, "apple2c")) return A2M_IIC;
    if (ends_ci(dir, "\\apple2") || ends_ci(dir, "/apple2")) return A2M_II;
    if (ends_ci(dir, "apple2ee")) return A2M_IIEE;
    if (ends_ci(dir, "apple2e")) return A2M_IIE;
    return A2M_PLUS;
}
static void str_copy(char *d, int n, const char *s) { int k = 0; for (; s[k] && k < n - 1; k++) d[k] = s[k]; d[k] = 0; }
static void str_add(char *d, int n, const char *s) { int k = 0; while (d[k]) k++; for (; *s && k < n - 1; s++) d[k++] = *s; d[k] = 0; }
/* ------------------------------------------------------------------ */
/* 2.2 ROM 판 (기종마다 처음 판·개량 판) — 파일 이름이 아니라 내용으로 고름           */
/*   ][  : $FFFC 리셋 = $FF59 처음 모니터, $FA62 + $E000 = 20 00 F0(Integer BASIC) 자동 시작 모니터   */
/*   ][+ : $FA62 + Applesoft ($E000 = 4C 28 F1)                                              */
/*   //e : $FBB3 = $06, $FBC0 = $EA 원판 / $E0 Enhanced                                       */
/*   //c : $FBB3 = $06, $FBC0 = $00, $FBBF = 판 ($FF = 255, 0, 3, 4)                           */
/* ------------------------------------------------------------------ */
static int rom_var_req = -1;                                    /* EMU_OPT_ROMVAR: -1 자동 */
static int cpu_req;                                             /* EMU_OPT_CPU: 0 기종 기본, 1 6502, 2 65C02 */
static const char *const var_ii[] = { "처음 모니터 (1977, 자동 시작 없음)", "자동 시작 모니터 (1979, Integer BASIC)", 0 };
static const char *const var_plus[] = { "Applesoft · 자동 시작 모니터", "내장 대체 ROM (Apple ROM 없이)", 0 };
static const char *const var_e[] = { "원판 //e (1983 · 6502)", "Enhanced //e (1985 · 65C02 · MouseText)", 0 };
static const char *const var_c[] = { "ROM 255 (1984 처음 판 · 16 KB)", "ROM 0 (1985 · UniDisk 3.5 · 32 KB)", "ROM 3 (1986 · 메모리 확장 · 32 KB)", "ROM 4 (1988 · 32 KB)", 0 };
static int fam_of(int m) { return m == A2M_IIEE ? A2M_IIE : m; }
static const char *const *var_list(int m)
{
    switch (fam_of(m)) { case A2M_II: return var_ii; case A2M_IIE: return var_e; case A2M_IIC: return var_c; default: return var_plus; }
}
static int var_count(int m) { const char *const *l = var_list(m); int n = 0; while (l[n]) n++; return n; }
static uint8_t rimg[0x8000];                                    /* 찾은 ROM: ][·][+ = $D000~$FFFF 12 KB, //e = $C000~$FFFF 16 KB, //c = 32 KB */
static uint32_t rimg_n;
static char rsrc[64];                                           /* 읽은 곳 (상태 줄) */

static int rom_read(EmuReadFn rd, const char *name, uint8_t *buf, uint32_t max, uint32_t *sz)
{
    char path[80];
    if (name[0] == '0' && name[1] == ':') str_copy(path, sizeof path, name);
    else { str_copy(path, sizeof path, "0:\\SystemROMS\\"); str_add(path, sizeof path, name); }
    *sz = 0;
    return rd ? rd(path, buf, max, sz) : -1;
}
static void src_name(const char *name)
{
    if (name[0] == '0' && name[1] == ':') str_copy(rsrc, sizeof rsrc, name + 2);
    else { str_copy(rsrc, sizeof rsrc, "\\SystemROMS\\"); str_add(rsrc, sizeof rsrc, name); }
}
/* 한 파일 분류: 판 번호 (기종은 *fam), 모르면 -1 */
static int rom_kind(const uint8_t *b, uint32_t sz, int *fam)
{
    if (sz == 16384 || sz == 32768) {
        if (b[0x3BB3] == 0x06 && b[0x3BC0] == 0x00) {           /* //c (32 KB면 앞 = 뱅크 1) */
            uint8_t v = b[0x3BBF];
            *fam = A2M_IIC;
            if (v == 0xFF) return 0;
            if (sz != 32768) return -1;                         /* ROM 0·3·4의 앞 16 KB만 있는 것 (뱅크 2가 없음) */
            return v == 0x00 ? 1 : v == 0x03 ? 2 : v == 0x04 ? 3 : -1;
        }
        const uint8_t *t = b + sz - 16384;
        if (t[0x3BB3] == 0x06) {
            *fam = A2M_IIE;
            return t[0x3BC0] == 0xEA ? 0 : t[0x3BC0] == 0xE0 ? 1 : -1;
        }
    }
    if (sz == 12288 || sz == 16384 || sz == 20480 || sz == 32768) {
        const uint8_t *t = b + sz - 0x3000;
        uint16_t rst = (uint16_t)(t[0x2FFC] | t[0x2FFD] << 8);
        if (rst == 0xFF59) { *fam = A2M_II; return 0; }
        if (rst == 0xFA62) {
            if (t[0x1000] == 0x20 && t[0x1001] == 0x00 && t[0x1002] == 0xF0) { *fam = A2M_II; return 1; }
            *fam = A2M_PLUS; return 0;
        }
    }
    return -1;
}
/* 한 파일 이름들 (SystemROMS). 0.5.0까지의 \ROMS 폴더도 */
static const char *const one_files[] = {
    "APPLE2.ROM", "APPLE2O.ROM", "APPLE.ROM", "APPLE2_ORIGINAL.ROM", "APPLE2A.ROM", "APPLE2_.ROM",
    "APPLE2P.ROM", "APPLE2PLUS.ROM", "Apple2_Plus.rom", "APPLE2+.ROM",
    "APPLE2E.ROM", "APPLE2EE.ROM", "APPLE2EU.ROM", "Apple2e.rom", "Apple2e_Enhanced.rom",
    "APPLE2C.ROM", "APPLE2CO.ROM", "APPLE2C_ROM255.ROM", "APPLE2C_ROM0.ROM", "APPLE2C_ROM3.ROM", "APPLE2C_ROM4.ROM",
    "342-0445-B.bin", "342-0445-A.bin", "342-0033-A.bin", "3420033a.256", "342-0272-A.bin", "3420272A.BIN", "a2c.128",
    "0:\\ROMS\\APPLE2P.ROM", "0:\\ROMS\\APPLE2PLUS.ROM", "0:\\ROMS\\APPLE2.ROM", 0
};
/* 2.2.1 프런트엔드가 알려 준 \SystemROMS 파일 이름 (12~32 KB인 것) */
#define ROM_EXTRA_MAX 64
static char rom_extra[ROM_EXTRA_MAX][64];
static int rom_extra_n;
static void a_set_rom_files(const char *const *names, int n)
{
    rom_extra_n = 0;
    for (int i = 0; i < n && rom_extra_n < ROM_EXTRA_MAX; i++) if (names[i] && names[i][0]) str_copy(rom_extra[rom_extra_n++], 64, names[i]);
}
static const char *rom_name_at(int i) { return i < (int)(sizeof one_files / sizeof one_files[0]) - 1 ? one_files[i] : i - (int)(sizeof one_files / sizeof one_files[0] - 1) < rom_extra_n ? rom_extra[i - (int)(sizeof one_files / sizeof one_files[0] - 1)] : 0; }
/* 칩 하나 (2 KB 341-xxxx 또는 8 KB 342-xxxx): 여러 이름 꼴. tag = "D0" 같은 주소 꼬리표 */
static int chip_read(EmuReadFn rd, int part, int num, const char *tag, uint8_t *buf, uint32_t max, uint32_t want)
{
    static const char hx[] = "0123456789";
    char n4[5] = { hx[num / 1000 % 10], hx[num / 100 % 10], hx[num / 10 % 10], hx[num % 10], 0 };
    const char *pre = part == 341 ? "341" : "342";
    char lo[3] = { 0, 0, 0 };
    if (tag) { lo[0] = (char)(tag[0] | 0x20); lo[1] = (char)(tag[1] >= 'A' ? tag[1] | 0x20 : tag[1]); }
    char nm[8][32];
    int k = 0;
    str_copy(nm[k], 32, pre); str_add(nm[k], 32, "-"); str_add(nm[k], 32, n4); str_add(nm[k++], 32, "-00.bin");     /* OpenEmulator 341-0001-00.bin */
    if (tag) { str_copy(nm[k], 32, pre); str_add(nm[k], 32, "-"); str_add(nm[k], 32, n4); str_add(nm[k], 32, "-"); str_add(nm[k], 32, tag); str_add(nm[k++], 32, ".bin"); }   /* 341-0011-D0.bin */
    str_copy(nm[k], 32, pre); str_add(nm[k], 32, "-"); str_add(nm[k], 32, n4); str_add(nm[k++], 32, "-A.bin");      /* 342-0135-A.bin */
    str_copy(nm[k], 32, pre); str_add(nm[k], 32, "-"); str_add(nm[k], 32, n4); str_add(nm[k++], 32, "-B.bin");
    str_copy(nm[k], 32, pre); str_add(nm[k], 32, "-"); str_add(nm[k], 32, n4); str_add(nm[k++], 32, ".bin");
    if (tag) { str_copy(nm[k], 32, pre); str_add(nm[k], 32, n4 + 1); str_add(nm[k], 32, lo); str_add(nm[k++], 32, ".bin"); }   /* ROMS.ZIP 341011d0.bin */
    str_copy(nm[k], 32, pre); str_add(nm[k], 32, n4); str_add(nm[k++], 32, "A.BIN");                               /* ROMS.ZIP 3420135A.BIN */
    for (int i = 0; i < k; i++) {
        uint32_t sz = 0;
        if (!rom_read(rd, nm[i], buf, max, &sz) && sz == want) { str_copy(rsrc, sizeof rsrc, "\\SystemROMS\\"); str_add(rsrc, sizeof rsrc, nm[i]); return 0; }
    }
    return -1;
}
/* 판 하나 찾기 → rimg. 성공 0 */
static int rom_find(int model, int var, EmuReadFn rd, uint8_t *buf, uint32_t max)
{
    int fam = fam_of(model);
    if (var < 0 || var >= var_count(model)) return -1;
    if (fam == A2M_PLUS && var == 1) { memcpy(rimg, a2_altrom, 0x3000); rimg_n = 0x3000; str_copy(rsrc, sizeof rsrc, "내장 (src/altrom.c)"); return 0; }
    for (int i = 0; rom_name_at(i) && rd; i++) {                /* 알려진 이름, 그다음 폴더의 모든 ROM 크기 파일 (2.2.1) */
        uint32_t sz = 0;
        int f = -1;
        const char *nm = rom_name_at(i);
        if (rom_read(rd, nm, buf, max, &sz) || sz > max) continue;
        if (rom_kind(buf, sz, &f) != var || f != fam) continue;
        if (fam == A2M_IIC) { memcpy(rimg, buf, sz); if (sz == 16384) memcpy(rimg + 0x4000, buf, 0x4000); rimg_n = sz; }
        else if (fam == A2M_IIE) { memcpy(rimg, buf + sz - 0x4000, 0x4000); rimg_n = 0x4000; }
        else { memcpy(rimg, buf + sz - 0x3000, 0x3000); rimg_n = 0x3000; }
        src_name(nm);
        return 0;
    }
    if (!rd) return -1;
    if (fam == A2M_II) {                                        /* Integer BASIC 341-0001~0003 + 모니터 341-0004(처음) / 341-0020(자동 시작), $D000 341-0016 Programmer's Aid (있으면) */
        static const char *const tg[3] = { "E0", "E8", "F0" };
        memset(rimg, 0xFF, 0x2000);
        for (int i = 0; i < 3; i++) { if (chip_read(rd, 341, 1 + i, tg[i], buf, max, 2048)) return -1; memcpy(rimg + 0x1000 + i * 2048, buf, 2048); }
        if (chip_read(rd, 341, var ? 20 : 4, "F8", buf, max, 2048)) return -1;
        memcpy(rimg + 0x2800, buf, 2048);
        if (!chip_read(rd, 341, 16, "D0", buf, max, 2048)) memcpy(rimg, buf, 2048);
        rimg_n = 0x3000;
        str_copy(rsrc, sizeof rsrc, var ? "\\SystemROMS\\341-0001~0003 + 341-0020 (칩)" : "\\SystemROMS\\341-0001~0004 (칩)");
        return 0;
    }
    if (fam == A2M_PLUS) {                                      /* Applesoft 341-0011~0015 + 자동 시작 모니터 341-0020 */
        static const char *const tg[6] = { "D0", "D8", "E0", "E8", "F0", "F8" };
        for (int i = 0; i < 6; i++) { if (chip_read(rd, 341, i < 5 ? 11 + i : 20, tg[i], buf, max, 2048)) return -1; memcpy(rimg + i * 2048, buf, 2048); }
        rimg_n = 0x3000;
        str_copy(rsrc, sizeof rsrc, "\\SystemROMS\\341-0011~0020 (칩 6개)");
        return 0;
    }
    if (fam == A2M_IIE) {                                       /* CD 8 KB ($C000~$DFFF) + EF 8 KB */
        if (chip_read(rd, 342, var ? 304 : 135, 0, buf, max, 8192)) return -1;
        memcpy(rimg, buf, 0x2000);
        if (chip_read(rd, 342, var ? 303 : 134, 0, buf, max, 8192)) return -1;
        memcpy(rimg + 0x2000, buf, 0x2000);
        rimg_n = 0x4000;
        str_copy(rsrc, sizeof rsrc, var ? "\\SystemROMS\\342-0304 + 342-0303 (칩)" : "\\SystemROMS\\342-0135 + 342-0134 (칩)");
        return 0;
    }
    return -1;
}
/* 자동: 기종마다 고르는 차례 */
static int rom_auto(int model, EmuReadFn rd, uint8_t *buf, uint32_t max)
{
    static const int8_t o_ii[] = { 0, 1, -1 }, o_plus[] = { 0, 1, -1 }, o_c[] = { 1, 0, 3, 2, -1 };
    int fam = fam_of(model);
    const int8_t *o = fam == A2M_II ? o_ii : fam == A2M_IIC ? o_c : o_plus;
    for (int i = 0; o[i] >= 0; i++) if (!rom_find(model, o[i], rd, buf, max)) return o[i];
    return -1;
}
static uint32_t a_rom_probe(const char *dir, EmuReadFn rd)
{
    static uint8_t pb[32768];
    int m = model_of(dir);
    uint32_t mask = 0;
    char keep[64];
    str_copy(keep, sizeof keep, rsrc);
    for (int v = 0; v < var_count(m); v++) if (!rom_find(m, v, rd, pb, sizeof pb)) mask |= 1u << v;
    str_copy(rsrc, sizeof rsrc, keep);
    return mask;
}
static const char *a_rom_var_name(const char *dir, int v) { int m = model_of(dir); return v >= 0 && v < var_count(m) ? var_list(m)[v] : 0; }
static int a_rom_var(void) { return a2.romvar; }
static int a_cpu_type(void) { return a2.cpu.model; }
static void set_msg(const char *a, const char *b, const char *c)
{
    str_copy(st_msg, 100, a); str_add(st_msg, 100, b); if (c) { str_add(st_msg, 100, " · "); str_add(st_msg, 100, c); }
}
static void err_msg(char *err, int errlen, const char *m) { if (errlen > 0) str_copy(err, errlen, m); }

/* //e 글자 ROM (없으면 본체 글꼴로, MouseText 없음) */
static void iie_charrom(EmuReadFn rd, uint8_t *buf, uint32_t max, int en)
{
    const char *vid = en ? "342-0265-A.bin" : "342-0133-A.bin", *vone = en ? "APPLE2EE_VIDEO.ROM" : "APPLE2E_VIDEO.ROM";
    uint32_t sz = 0;
    if (rd && ((!rom_read(rd, vid, buf, max, &sz) && sz == 4096) || (!rom_read(rd, vone, buf, max, &sz) && sz == 4096))) { memcpy(a2.vidrom, buf, 4096); a2.has_charrom = 1; return; }
    /* 2.2.1: 진짜 ROM과 같은 배치 — $00~$3F 반전 대문자, $40~$5F MouseText(Enhanced·//c, 바둑판 $56·$57만) / 반전 대문자(원판),
     * $60~$7F 반전 소문자, $80~$DF 정상 대문자·기호, $E0~$FF 정상 소문자 ($FF = 바둑판 커서) */
    for (int c = 0; c < 256; c++)
        for (int r = 0; r < 8; r++) {
            int g = c & 0x7F, inv = c < 0x80;
            uint8_t bits = 0;
            if (c >= 0x40 && c < 0x60 && en) bits = (c == 0x56 || c == 0x57) && r < 7 ? (uint8_t)((r & 1) ? 0x0A : 0x15) : 0;   /* MouseText (그림 없음) */
            else if (g >= 0x60) bits = r < 7 ? a2_font5x7_lc[g - 0x60][r] : 0;
            else { int ascii = (g & 0x3F) < 0x20 ? 0x40 + (g & 0x3F) : (g & 0x3F); bits = r < 7 ? a2_font5x7[ascii - 0x20][r] : 0; }
            if (c >= 0x40 && c < 0x60 && en) inv = 0;
            uint8_t rev = 0;
            for (int k = 0; k < 5; k++) if (bits & (0x10 >> k)) rev |= (uint8_t)(1 << (k + 1));   /* 5점을 7점 칸 가운데로, 비트 0 = 왼쪽 */
            a2.vidrom[c * 8 + r] = inv ? rev : (uint8_t)~rev;   /* 롬 값은 뒤집혀 있음 (화면 = ~값) */
        }
}

/* 2.2.1 ROM을 못 찾았을 때: 폴더에서 찾은 ROM 파일과 그 종류를 알림 글 끝에 */
static void rom_report(EmuReadFn rd, uint8_t *buf, uint32_t max, char *err, int errlen)
{
    static const char *const fn[] = { "][+", "//e", "", "//c", "][" };
    static const char *const vn[5][4] = { { "", "" }, { " 원판", " Enhanced" }, { "", "" }, { " ROM 255", " ROM 0", " ROM 3", " ROM 4" }, { " 처음", " 자동 시작" } };
    int any = 0;
    for (int i = 0; rom_name_at(i) && rd; i++) {
        uint32_t sz = 0;
        int f = -1;
        const char *nm = rom_name_at(i);
        int dup = 0;
        for (int j = 0; j < i; j++) { const char *a = rom_name_at(j), *b = nm; while (*a && ((*a | 0x20) == (*b | 0x20))) { a++; b++; } if (!*a && !*b) dup = 1; }
        if (dup || rom_read(rd, nm, buf, max, &sz) || sz > max) continue;
        int v = rom_kind(buf, sz, &f);
        str_add(err, errlen, any ? ", " : " · SystemROMS에 있는 것: ");
        any = 1;
        str_add(err, errlen, nm); str_add(err, errlen, " = ");
        if (f < 0 || v < 0) str_add(err, errlen, f == A2M_IIC ? "//c 앞 절반뿐(못 씀)" : "모르는 ROM");
        else { str_add(err, errlen, fn[f]); str_add(err, errlen, vn[f][v]); }
    }
    if (!any) str_add(err, errlen, " · SystemROMS에 Apple ROM 파일이 없음");
}

static int a_load(const char *dir, EmuReadFn rd, char *err, int errlen)
{
    static uint8_t buf[32768];
    memset(&a2, 0, sizeof a2);
    make_charrom(&a2);
    a2.model = model_of(dir);
    int fam = fam_of(a2.model), var;
    const char *note = 0;
    if (fam == A2M_IIE) {                                       /* //e: 판 = 기종 폴더 (APPLE2E 원판, APPLE2EE Enhanced) */
        var = a2.model == A2M_IIEE;
        if (rom_find(a2.model, var, rd, buf, sizeof buf)) {
            err_msg(err, errlen, var ? "Enhanced //e ROM이 없음 (342-0304 + 342-0303 또는 APPLE2E.ROM)"
                                     : "원판 //e ROM이 없음 (342-0135 + 342-0134 또는 APPLE2EU.ROM)");
            rom_report(rd, buf, sizeof buf, err, errlen);
            return -1;
        }
    } else {
        var = rom_var_req;
        if (var >= 0 && rom_find(a2.model, var, rd, buf, sizeof buf)) { var = -1; note = "고른 판의 ROM이 없어 자동으로"; }
        if (var < 0) var = rom_auto(a2.model, rd, buf, sizeof buf);
        if (var < 0) {
            err_msg(err, errlen, fam == A2M_IIC ? "//c ROM이 없음 (APPLE2C.ROM)"
                                                : "Apple ][ ROM이 없음 (341-0001~0004 또는 APPLE2O.ROM)");
            rom_report(rd, buf, sizeof buf, err, errlen);
            return -1;
        }
    }
    a2.romvar = var;
    const char *vn = var_list(a2.model)[var];
    if (fam == A2M_IIC) {                                       /* 2.0 //c: 앞 16 KB = 뱅크 1, 뒤 = 뱅크 2 */
        memcpy(a2.cxrom, rimg, 0x1000); memcpy(a2.rom, rimg + 0x1000, 0x3000); memcpy(a2.rom2, rimg + 0x4000, 0x4000);
        a2.iic_rom32 = rimg_n == 32768;
        set_msg("Apple //c  ROM ", rsrc, vn);
    } else if (fam == A2M_IIE) {
        memcpy(a2.cxrom, rimg, 0x1000); memcpy(a2.rom, rimg + 0x1000, 0x3000);
        set_msg(var ? "Apple //e Enhanced  ROM " : "Apple //e  ROM ", rsrc, 0);
    } else {
        memcpy(a2.rom, rimg, 0x3000);
        set_msg(fam == A2M_II ? "Apple ][  ROM " : "Apple ][+  ROM ", rsrc, var_count(a2.model) > 1 && !(fam == A2M_PLUS && var == 0) ? vn : 0);
    }
    if (note) { str_add(st_msg, 120, " ("); str_add(st_msg, 120, note); str_add(st_msg, 120, ")"); }
    a2.has_rom = !(fam == A2M_PLUS && var == 1);
    if (A2_IS_E(&a2)) iie_charrom(rd, buf, sizeof buf, a2.model != A2M_IIE);
    else {                                                      /* 0.7.1 문자 ROM (341-0036, 2 KB: 글자 x 8줄, 비트 6 = 왼쪽 점. 앞 512바이트 = 64글자) */
        static const char *const cnames[] = { "APPLE2P_CHAR.ROM", "341-0036.bin", "3410036.BIN", "CHAR.ROM", 0 };
        for (int i = 0; cnames[i] && rd; i++) {
            uint32_t sz = 0;
            if (rom_read(rd, cnames[i], buf, sizeof buf, &sz) || sz < 512 || sz > 4096) continue;
            for (int j = 0; j < 512; j++) a2.charrom[j] = buf[j] & 0x7F;
            a2.has_charrom = 1;
            break;
        }
    }
    /* Disk II 부트 ROM (P5, 256바이트) */
    static const char *const dnames[] = { "0:\\SystemROMS\\DISK2.ROM", "0:\\SystemROMS\\DISKII.ROM", "0:\\SystemROMS\\P5.ROM", "0:\\SystemROMS\\341-0027.ROM", "0:\\SystemROMS\\341-0027.bin",
                                          "0:\\ROMS\\DISK2.ROM", "0:\\ROMS\\P5.ROM", 0 };
    slots_config(dir, rd);
    for (int i = 0; dnames[i] && rd && a2.ndsk && a2.model != A2M_IIC; i++) {
        uint32_t sz = 0;
        if (rd(dnames[i], buf, sizeof buf, &sz) || sz != 256) continue;
        memcpy(a2.disk_rom, buf, 256);
        a2.has_disk = 1;
        break;
    }
    if (!a2.has_disk && a2.ndsk && a2.model != A2M_IIC) {                          /* 없으면 대체 슬롯 ROM (src/bootrom.c: P5 약속 + ProDOS 블록 장치) */
        bootrom_make(a2.disk_rom);
        a2.has_disk = 2;
        int k = 0;
        while (st_msg[k]) k++;
        const char *p = ", 대체 디스크 ROM";
        while (*p && k < 94) st_msg[k++] = *p++;
        st_msg[k] = 0;
    }
    a2.upper_only = !A2_IS_E(&a2);                       /* IIe는 소문자가 있음 */
    for (int i = 0; i < 4; i++) a2.paddle[i] = 255;            /* 조이스틱 없음 */
    if (a2.model == A2M_IIC) a2.has_disk = 1;                  /* //c: 디스크 부트 코드는 본체 ROM ($C600) */
    int cpu = (a2.model == A2M_IIEE || a2.model == A2M_IIC) ? CPU_65C02 : CPU_6502;   /* 2.2: 기종 기본 CPU, 기기 구성 → CPU 탭으로 바꿈 */
    if (cpu_req == 1) cpu = CPU_6502;
    if (cpu_req == 2) cpu = CPU_65C02;
    cpu_init(&a2.cpu, cpu, bus_read, bus_write, &a2);
    return 0;
}

static void a_reset(int cold)
{
    if (cold) {
        /* 전원 켤 때 RAM: 페이지마다 $00/$FF 줄무늬 (실기와 비슷), 자동 시작 ROM이 콜드 스타트하게 $3F4를 깸 */
        for (int i = 0; i < 0xC000; i++) a2.ram[i] = (i & 2) ? 0xFF : 0x00;
        a2.ram[0x3F4] = 0;
        a2.text = 1; a2.mixed = 0; a2.page2 = 0; a2.hires = 0;
        a2.kbd = 0;
        a2.kq_n = 0;
        memset(a2.lc_ram, 0, sizeof a2.lc_ram);
        a2.lc_read = 0; a2.lc_bank2 = 1; a2.lc_wren = 1; a2.lc_prewrite = 0;   /* 켤 때: ROM 읽기, RAM 쓰기, 뱅크 2 */
    }
    if (A2_IS_E(&a2)) {                                 /* IIe 리셋: MMU·IOU 스위치 끔, LC = ROM 읽기·뱅크 2 */
        a2.s80store = a2.ramrd = a2.ramwrt = a2.intcxrom = a2.altzp = a2.slotc3rom = a2.col80 = a2.altchar = a2.intc8rom = 0;
        a2.dhires = 0; a2.an[3] = 1;
        a2.lc_read = 0; a2.lc_bank2 = 1; a2.lc_wren = 1; a2.lc_prewrite = 0;
        if (cold) { for (int i = 0; i < 0xC000; i++) a2.aux[i] = (i & 2) ? 0xFF : 0x00; memset(a2.aux_lc, 0, sizeof a2.aux_lc); }
    }
    if (a2.model == A2M_IIC) {                                  /* //c: 내장 ROM 늘 켬. 켤 때 ROM 뱅크 1, IOUDIS 켬, 마우스·VBL 인터럽트 끔 */
        a2.intcxrom = 1;
        if (cold) { a2.romsw = 0; a2.ioudis = 1; a2.mcount_x = a2.mcount_y = 0; }
        a2.vblmask = a2.xymask = a2.x0edge = a2.y0edge = a2.xirq = a2.yirq = 0;
        a2.acia_cmd[0] = a2.acia_cmd[1] = 0;
        Disk2 *iwm = &a2.dsk[0];                                /* IWM은 리셋 선을 받음: 모터 끔, 모드·Q6·Q7 지움 */
        iwm->motor = 0; iwm->motor_off_at = 0; iwm->iwm_mode = 0; iwm->q6 = iwm->q7 = 0; iwm->writing = 0;
    }
    if (a2.mb_slot >= 0) mb_reset(&a2.mb, a2.cpu.cycles);   /* 리셋 선이 카드에도 감 */
    a2.cpu.irq = 0;
    cpu_reset(&a2.cpu);
}

/* ------------------------------------------------------------------ */
/* 한 프레임                                                            */
/* ------------------------------------------------------------------ */
static void a_run_frame(void)
{
    Apple2 *m = &a2;
    m->frame_start = m->cpu.cycles;
    m->spk_frame_start = m->spk;
    m->ntog = 0;
    if (m->mb_slot >= 0) { mb_frame_begin(&m->mb, m->samp_fx); m->mb.active = 0; }
    m->nsam = 0;
    m->sam_frame_start = m->sam_val;
    m->frames++;
    m->flash = (m->frames / 16) & 1;                           /* 약 1.9 Hz */
    mouse_vbl(m);
    if (m->kbd & 0x80) m->kq_age++;
    for (int line = 0; line < A2_LINES; line++) {
        m->line = line;
        if ((line & 15) == 0) key_feed(m);
        if (m->model == A2M_IIC) {                              /* //c: 줄마다 마우스, 192줄(수직 귀선 시작)에 VBL 인터럽트 */
            iic_mouse_step(m);
            if (line == 192 && m->vblmask) m->cpu.irq |= IRQ_IIC_VBL;
        }
        uint64_t until = m->frame_start + (uint64_t)(line + 1) * A2_CYCLES_LINE;
        int trap = 0;
        if (m->has_disk == 2) for (int i = 0; i < m->ndsk; i++) trap |= m->dsk[i].d[0].loaded;
        while (m->cpu.cycles < until) {
            uint64_t stop = until;
            if (m->mb_slot >= 0) {                              /* Mockingboard 타이머: 다음 사건에서 멈춰 IRQ 선을 맞춤 */
                if (mb_advance(&m->mb, m->cpu.cycles)) m->cpu.irq |= 1; else m->cpu.irq &= (uint8_t)~1;
                uint64_t ev = mb_next_event(&m->mb, m->cpu.cycles);
                if (ev < stop - m->cpu.cycles) stop = m->cpu.cycles + ev;
            }
            if (trap) {                                         /* 대체 슬롯 ROM 덫 (디스크 카드 슬롯의 $Cn00 쪽) */
                while (m->cpu.cycles < stop) {
                    uint16_t pc = m->cpu.pc;
                    if (pc >= 0xC100 && pc < 0xC800 && m->slot[(pc >> 8) & 7] == CARD_DISK2 && bootrom_hook(m)) continue;
                    cpu_step(&m->cpu);
                }
            } else cpu_run(&m->cpu, stop);
        }
        if (m->mb_slot >= 0) { if (mb_advance(&m->mb, m->cpu.cycles)) m->cpu.irq |= 1; else m->cpu.irq &= (uint8_t)~1; }
        if (line < 192) a2_video_line(m, line);
    }
}

static const uint8_t *a_frame(void) { return &a2.fb[0][0]; }

/* 스피커 → 48 kHz: 표본 하나(약 21.26사이클) 안에서 막이 높았던 비율 → 진폭.
 * 본체는 실수 연산을 안 쓰므로 시간은 사이클 x 65536 고정 소수점 */
#define SAMP_FX 1393298LL                                      /* 1,020,484.32 / 48,000 x 65536 */
static int a_audio(int16_t *out, int max)
{
    Apple2 *m = &a2;
    int64_t total = (int64_t)(m->cpu.cycles - m->frame_start) << 16;
    int ti = 0, level = m->spk_frame_start, n = 0;
    int64_t t = m->samp_fx, t_first = m->samp_fx;                                    /* 이번 프레임 첫 표본의 시작 (0 이하: 앞 프레임에서 이어짐) */
    while (t + SAMP_FX <= total && n < max) {
        int64_t end = t + SAMP_FX, hi = 0, pos = t;
        while (ti < m->ntog && ((int64_t)m->tog[ti] << 16) < end) {
            int64_t tt = (int64_t)m->tog[ti] << 16;
            if (tt > pos) { if (level) hi += tt - pos; pos = tt; }
            level ^= 1;
            ti++;
        }
        if (level) hi += end - pos;
        out[n++] = (int16_t)((int32_t)(hi >> 8) * 12000 / (int32_t)(SAMP_FX >> 8) - 6000);   /* 32비트 나눗셈 */
        t = end;
    }
    m->samp_fx = t - total;
    if (m->mb_slot >= 0) mb_mix(&m->mb, m->cpu.cycles, m->frame_start, out, n);
    if (m->sam_slot >= 0) {                                     /* S.A.M. DAC: 표본 구간 안의 값을 시간으로 평균 */
        int si = 0;
        int32_t cur = m->sam_frame_start;
        int64_t ts = t_first;
        for (int i = 0; i < n; i++) {
            int64_t end = ts + SAMP_FX, pos = ts, acc = 0;
            while (si < m->nsam && ((int64_t)m->sam_t[si] << 16) < end) {
                int64_t tt = (int64_t)m->sam_t[si] << 16;
                if (tt > pos) { acc += (tt - pos) * cur; pos = tt; }
                cur = m->sam_v[si++];
            }
            acc += (end - pos) * cur;
            int32_t avg = (int32_t)(acc >> 8) / (int32_t)(SAMP_FX >> 8);          /* 0~255 (32비트 나눗셈) */
            int32_t v = out[i] + (avg - 128) * 48;
            out[i] = (int16_t)(v > 32767 ? 32767 : v < -32768 ? -32768 : v);
            ts = end;
        }
    }
    return n;
}

/* 키: 래치가 비어 있으면 바로, 아니면 줄에 세워 두고 프로그램이 $C010으로 지우면 다음 키를 넣는다
 * (빠르게 친 키·붙여넣기가 사라지지 않게). 줄이 가득 차면(32개) 새 키를 버림 */
static void a_key(int ascii)
{
    if (ascii & EMU_KEY_REPEAT) {                               /* 2.9.4: 키보드 자동 반복은 줄에 세우지 않음 — 래치가 비었을 때만 (실제 Apple처럼).
                                                                 * 줄에 쌓이면 손을 뗀 뒤에도 계속 들어가 키가 눌린 채로 보였음 (X86MSX 4.0.14와 같은 문제) */
        ascii &= 0x7F;
        if (a2.upper_only && ascii >= 'a' && ascii <= 'z') ascii -= 32;
        if (!(a2.kbd & 0x80) && !a2.kq_n) { a2.kbd = (uint8_t)(ascii | 0x80); a2.kq_age = 0; a2.kbd_seen = 0; }
        a2.akd = 1;
        return;
    }
    if (a2.upper_only && ascii >= 'a' && ascii <= 'z') ascii -= 32;
    a2.akd = 1;                                                 /* 2.9.4: IIe AKD = 키가 눌려 있음 */
    if (!(a2.kbd & 0x80) && !a2.kq_n) { a2.kbd = (uint8_t)(ascii | 0x80); a2.kq_age = 0; a2.kbd_seen = 0; return; }
    if (a2.kq_n < (int)sizeof a2.kq) a2.kq[a2.kq_n++] = (uint8_t)ascii;
}
static void key_feed(Apple2 *m)
{
    if (!m->kq_n) return;
    if (m->kbd & 0x80) return;
    m->kbd = (uint8_t)(m->kq[0] | 0x80);
    m->kq_age = 0;
    m->kbd_seen = 0;
    memmove(m->kq, m->kq + 1, (size_t)--m->kq_n);
}
/* 2.9.4: PC 키를 뗌. 프로그램이 이미 읽었는데 지우지 않은 키만 지움 (아직 안 읽은 키 = 빨리 친 키는 그대로).
 * 키를 지우는 명령을 없앤 디스크(예: Karateka 2인용 해킹판, $6EA9가 NOP)에서 손을 떼도 키가 계속 눌린 것으로 보이던 문제. IIe의 AKD도 뗌 */
static void a_key_up(void)
{
    a2.akd = 0;
    if ((a2.kbd & 0x80) && a2.kbd_seen) a2.kbd &= 0x7F;
}
static void a_special(int what, int down)
{
    if (what == EMU_SP_RESET && down) a_reset(0);
    else if (what == EMU_SP_OPEN_APPLE) a2.button[0] = (uint8_t)down;
    else if (what == EMU_SP_SOLID_APPLE) a2.button[1] = (uint8_t)down;
}
static void a_paddle(int n, int v, int b)
{
    if (n < 0 || n > 3) return;
    a2.paddle[n] = (uint8_t)(v < 0 ? 0 : v > 255 ? 255 : v);
    if (n < 3) a2.button[n] = (uint8_t)b;
}
/* 드라이브 번호 d: 디스크 카드 d/2의 드라이브 d%2 (카드 0 = 슬롯 번호가 가장 큰 Disk II) */
static Disk2 *ctl_of(int d) { return d >= 0 && d / 2 < a2.ndsk ? &a2.dsk[d / 2] : 0; }
static uint32_t a_leds(void)
{
    uint32_t b = 0;
    for (int i = 0; i < a2.ndsk; i++) b |= disk2_active(&a2.dsk[i], a2.cpu.cycles) << (i * 2);
    return b;
}

static void a_set_block_io(EmuBlockRead rd, EmuBlockWrite wr) { blk_rd = rd; blk_wr = wr; }
static int a_hdd_count(void) { return a2.hdd_slot >= 0 ? HDD_UNITS : 0; }
static int a_hdd_slot(void) { return a2.hdd_slot; }
static int a_hdd_insert(int u, uint32_t blocks, const char *name, int wp)
{
    if (a2.hdd_slot < 0) return -2;
    if (u < 0 || u >= HDD_UNITS || !blocks) return -1;
    HddUnit *h = &a2.hdd.u[u];
    h->loaded = 1; h->blocks = blocks; h->wp = wp;
    int k = 0;
    for (; name && name[k] && k < (int)sizeof h->name - 1; k++) h->name[k] = name[k];
    h->name[k] = 0;
    return 0;
}
static void a_hdd_eject(int u) { if (u >= 0 && u < HDD_UNITS) memset(&a2.hdd.u[u], 0, sizeof a2.hdd.u[u]); }
static const char *a_hdd_name(int u) { return a2.hdd_slot >= 0 && u >= 0 && u < HDD_UNITS && a2.hdd.u[u].loaded ? a2.hdd.u[u].name : 0; }
static uint32_t a_hdd_leds(void)
{
    uint32_t b = 0;
    for (int u = 0; u < HDD_UNITS; u++) if (a2.hdd.u[u].loaded && a2.cpu.cycles < a2.hdd.led_until[u]) b |= 1u << u;
    return b;
}
static void a_hdd_set_wp(int u, int wp) { if (u >= 0 && u < HDD_UNITS) a2.hdd.u[u].wp = wp; }

static int a_media_busy(void)
{
    for (int i = 0; i < a2.ndsk; i++) if (disk2_busy(&a2.dsk[i], a2.cpu.cycles)) return 1;
    return 0;
}

static int ends_with(const char *s, const char *e)
{
    int n = 0, k = 0;
    while (s[n]) n++;
    while (e[k]) k++;
    if (k > n) return 0;
    for (int i = 0; i < k; i++) {
        char a = s[n - k + i], b = e[i];
        if (a >= 'A' && a <= 'Z') a += 32;
        if (a != b) return 0;
    }
    return 1;
}
static int a_media_connected(int drive) { return ctl_of(drive) && a2.dsk_conn[drive / 2][drive & 1]; }
static int a_media_insert(int drive, const uint8_t *data, uint32_t size, const char *name, int wp)
{
    Disk2 *c = ctl_of(drive);
    if (!c) return -2;
    if (!a2.dsk_conn[drive / 2][drive & 1]) return -3;           /* 드라이브 포트가 비어 있음 */
    if (size >= 12 && data[0] == 'W' && data[1] == 'O' && data[2] == 'Z') return disk2_insert_woz(c, drive & 1, data, size, wp, name);   /* 1.0 WOZ */
    return disk2_insert(c, drive & 1, data, size, ends_with(name, ".po") ? ORDER_PRODOS : ORDER_DOS, wp, name);
}
static void a_media_eject(int drive) { Disk2 *c = ctl_of(drive); if (c) disk2_eject(c, drive & 1); }
static int a_media_dirty(int drive) { Disk2 *c = ctl_of(drive); return c && c->d[drive & 1].loaded && c->d[drive & 1].dirty; }
static int a_media_save(int drive, uint8_t *out, uint32_t max)
{
    Disk2 *c = ctl_of(drive);
    if (!c) return -1;
    int n = disk2_save(c, drive & 1, out, max);
    if (n > 0) c->d[drive & 1].dirty = 0;
    return n;
}
static void a_set_option(int opt, int v)
{
    if (opt >= EMU_OPT_WP_BASE && opt < EMU_OPT_WP_BASE + 2 * A2_MAX_DISK2) { Disk2 *c = ctl_of(opt - EMU_OPT_WP_BASE); if (c) c->d[(opt - EMU_OPT_WP_BASE) & 1].wp = v; return; }
    switch (opt) {
    case EMU_OPT_MONO: a2.mono = v; break;
    case EMU_OPT_WP0: a_set_option(EMU_OPT_WP_BASE, v); break;
    case EMU_OPT_WP1: a_set_option(EMU_OPT_WP_BASE + 1, v); break;
    case EMU_OPT_UPPER: a2.upper_only = (uint8_t)v; break;
    case EMU_OPT_FLOPPY_FIRST: floppy_first = v != 0; break;
    case EMU_OPT_ROMVAR: rom_var_req = v; break;                 /* 2.2: 다음 load부터 */
    case EMU_OPT_CPU: cpu_req = v >= 0 && v <= 2 ? v : 0; break;
    }
}
static int a_key_room(void) { return (int)sizeof a2.kq - a2.kq_n - ((a2.kbd & 0x80) ? 1 : 0); }
static const char *a_media_name(int drive) { Disk2 *c = ctl_of(drive); return c && c->d[drive & 1].loaded ? c->d[drive & 1].name : 0; }
static int a_media_count(void) { return a2.ndsk * 2; }
static int a_media_slot(int drive) { return drive >= 0 && drive / 2 < a2.ndsk ? a2.dsk_slot[drive / 2] : -1; }
static const char *a_slot_card(int sl)
{
    static const char *const iic[8] = { "Language Card", "Printer", "", "", "Mouse", "", "Disk II", "" };   /* //c: 본체에 든 장치 (직렬 1 = 프린터, 마우스) */
    if (sl < 0 || sl > 7) return "";
    return a2.model == A2M_IIC ? iic[sl] : card_name[a2.slot[sl]];
}
static const char *a_status(void)
{
    static char t[256];
    int k = 0;
    for (const char *p = st_msg; *p && k < 200; p++) t[k++] = *p;
    for (const char *p = slot_msg[0] ? "  [" : ""; *p; p++) t[k++] = *p;
    for (const char *p = slot_msg; *p && k < 250; p++) t[k++] = *p;
    if (slot_msg[0]) t[k++] = ']';
    t[k] = 0;
    return t;
}

/* ------------------------------------------------------------------ */
/* 상태 저장 (0.8): Apple2 구조체를 그대로, 빼는 곳만 빼고                  */
/*   빼는 곳: ROM 3개(지금 USB의 ROM을 씀), 디스크 니블(파일에서 다시 넣음), 화면 버퍼(다음 프레임에 다시 그림)  */
/*   그래서 같은 빌드(구조체 크기·배치)에서만 불러온다                                                       */
/* ------------------------------------------------------------------ */
#define ST_MAGIC 0x54533241u                                    /* "A2ST" */
#define ST_VER   1
typedef struct { uint32_t magic, ver, struct_size, body; } A2StHead;
typedef struct { uint32_t off, len; } StSkip;
static int st_skips(StSkip *k)
{
    int n = 0;
    k[n].off = offsetof(Apple2, rom);     k[n++].len = sizeof a2.rom + sizeof a2.charrom + sizeof a2.cxrom + sizeof a2.vidrom + sizeof a2.rom2;   /* ROM 5개는 붙어 있음 */
    k[n].off = offsetof(Apple2, disk_rom); k[n++].len = sizeof a2.disk_rom;
    for (int c = 0; c < A2_MAX_DISK2; c++)
        for (int d = 0; d < 2; d++) { k[n].off = (uint32_t)((const uint8_t *)a2.dsk[c].d[d].nib - (const uint8_t *)&a2); k[n++].len = sizeof a2.dsk[c].d[d].nib + sizeof a2.dsk[c].d[d].woz; }   /* nib, woz는 붙어 있음 */
    k[n].off = offsetof(Apple2, fb);      k[n++].len = sizeof a2.fb;
    return n;
}
/* 구조체 안 자리 → 저장 내용 안 자리 (빼는 곳이 아닌 필드만) */
static uint32_t st_map(const StSkip *k, int n, uint32_t off)
{
    uint32_t m = off;
    for (int i = 0; i < n; i++) if (k[i].off + k[i].len <= off) m -= k[i].len;
    return m;
}
static uint32_t st_body(void)
{
    StSkip k[8];
    int n = st_skips(k);
    uint32_t b = sizeof(Apple2);
    for (int i = 0; i < n; i++) b -= k[i].len;
    return b;
}
static uint32_t a_state_size(void) { return (uint32_t)sizeof(A2StHead) + st_body(); }
static int a_state_save(uint8_t *out, uint32_t max)
{
    uint32_t total = a_state_size();
    if (max < total) return -1;
    A2StHead h = { ST_MAGIC, ST_VER, (uint32_t)sizeof(Apple2), st_body() };
    memcpy(out, &h, sizeof h);
    StSkip k[8];
    int n = st_skips(k);
    uint32_t pos = 0, o = sizeof h;
    const uint8_t *src = (const uint8_t *)&a2;
    for (int i = 0; i <= n; i++) {
        uint32_t end = i < n ? k[i].off : (uint32_t)sizeof(Apple2);
        memcpy(out + o, src + pos, end - pos); o += end - pos;
        if (i < n) pos = k[i].off + k[i].len;
    }
    return (int)o;
}
static int a_state_load(const uint8_t *in, uint32_t size)
{
    A2StHead h;
    if (size < sizeof h) return -1;
    memcpy(&h, in, sizeof h);
    if (h.magic != ST_MAGIC) return -1;
    if (h.ver != ST_VER || h.struct_size != sizeof(Apple2) || h.body != st_body() || size != sizeof h + h.body) return -2;
    StSkip k[8];
    int n = st_skips(k);
    /* 저장된 기기 구성이 지금과 같은지 (프런트엔드가 먼저 machine.ini를 맞춤) */
    const uint8_t *body = in + sizeof h;
    if (memcmp(body + st_map(k, n, offsetof(Apple2, slot)), a2.slot, sizeof a2.slot) ||
        memcmp(body + st_map(k, n, offsetof(Apple2, dsk_conn)), a2.dsk_conn, sizeof a2.dsk_conn) ||
        memcmp(body + st_map(k, n, offsetof(Apple2, romvar)), &a2.romvar, sizeof a2.romvar)) return -3;   /* 2.2: ROM 판도 같아야 */
    /* 지금 기계에서 지켜야 할 것: CPU 버스 함수, ROM 유무, 디스크 파일 정보, 프런트엔드 설정 */
    Cpu6502 live_cpu = a2.cpu;
    int iic_rom32 = a2.iic_rom32;
    int has_rom = a2.has_rom, has_charrom = a2.has_charrom, has_disk = a2.has_disk, mono = a2.mono;
    uint8_t upper = a2.upper_only;
    HddUnit hu[HDD_UNITS];
    memcpy(hu, a2.hdd.u, sizeof hu);
    struct { int loaded, wp, order, is_nib; char name[64]; WozMeta wm; } dv[A2_MAX_DISK2][2];
    for (int c = 0; c < A2_MAX_DISK2; c++)
        for (int d = 0; d < 2; d++) {
            Drive *x = &a2.dsk[c].d[d];
            dv[c][d].loaded = x->loaded; dv[c][d].wp = x->wp; dv[c][d].order = x->order; dv[c][d].is_nib = x->is_nib; dv[c][d].wm = x->wm;
            memcpy(dv[c][d].name, x->name, sizeof dv[c][d].name);
        }
    /* 덮어쓰기 (빼는 곳은 지금 것이 남음) */
    {
        uint32_t pos = 0, o = sizeof h;
        uint8_t *dst = (uint8_t *)&a2;
        for (int i = 0; i <= n; i++) {
            uint32_t end = i < n ? k[i].off : (uint32_t)sizeof(Apple2);
            memcpy(dst + pos, in + o, end - pos); o += end - pos;
            if (i < n) pos = k[i].off + k[i].len;
        }
    }
    a2.cpu.read = live_cpu.read; a2.cpu.write = live_cpu.write; a2.cpu.ctx = live_cpu.ctx;
    a2.iic_rom32 = iic_rom32;
    a2.has_rom = has_rom; a2.has_charrom = has_charrom; a2.has_disk = has_disk; a2.mono = mono; a2.upper_only = upper;
    for (int c = 0; c < A2_MAX_DISK2; c++)
        for (int d = 0; d < 2; d++) {
            Drive *x = &a2.dsk[c].d[d];
            x->loaded = dv[c][d].loaded; x->wp = dv[c][d].wp; x->order = dv[c][d].order; x->is_nib = dv[c][d].is_nib; x->wm = dv[c][d].wm;
            if (x->wm.on) { int tt = x->wm.tmap[x->ht * 2 > 159 ? 159 : x->ht * 2]; uint32_t len = tt != 0xFF ? x->wm.bits[tt] : 51200; if (!len || x->bitpos >= len) x->bitpos = 0; }
            memcpy(x->name, dv[c][d].name, sizeof x->name);
            x->dirty = 0; x->dirty_tracks = 0;
            if (x->ht < 0 || x->ht > 68) x->ht = 0;
            if (x->pos >= NIB_TRACK_LEN) x->pos = 0;
            x->last_read_pos = 0;
        }
    memcpy(a2.hdd.u, hu, sizeof hu);                           /* 하드 디스크 = 지금 넣은 파일 */
    for (int u = 0; u < HDD_UNITS; u++) a2.hdd.led_until[u] = 0;
    a2.kq_n = 0;
    for (int i = 0; i < 3; i++) a2.button[i] = 0;
    return 0;
}

const EmuCore core_apple2 = {
    .name = "Apple ][+",
    .load = a_load, .reset = a_reset, .run_frame = a_run_frame,
    .frame_ns = 16688154u,
    .frame = a_frame, .audio = a_audio, .key = a_key, .key_up = a_key_up, .special = a_special,
    .paddle = a_paddle, .leds = a_leds, .status = a_status,
    .media_insert = a_media_insert, .media_eject = a_media_eject, .media_dirty = a_media_dirty,
    .media_save = a_media_save, .media_name = a_media_name,
    .set_option = a_set_option, .key_room = a_key_room,
    .media_count = a_media_count, .media_slot = a_media_slot, .slot_card = a_slot_card, .media_connected = a_media_connected,
    .media_busy = a_media_busy,
    .set_block_io = a_set_block_io, .hdd_count = a_hdd_count, .hdd_slot = a_hdd_slot, .hdd_insert = a_hdd_insert, .hdd_eject = a_hdd_eject,
    .hdd_name = a_hdd_name, .hdd_leds = a_hdd_leds, .hdd_set_wp = a_hdd_set_wp, .set_clock = a_set_clock,
    .printer_take = a_printer_take, .mouse_input = a_mouse_input, .state_size = a_state_size, .state_save = a_state_save, .state_load = a_state_load,
    .rom_probe = a_rom_probe, .set_rom_files = a_set_rom_files, .rom_var_name = a_rom_var_name, .rom_var = a_rom_var, .cpu_type = a_cpu_type,
};
