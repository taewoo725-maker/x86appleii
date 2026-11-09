/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * bootrom.c - X86APPLEII 대체 Disk II 슬롯 ROM (Disk II 카드를 꽂은 슬롯 n, \SystemROMS\DISK2.ROM이 없을 때. 설계서 §13.3)
 * 0.6: 슬롯 6만이 아니라 카드가 꽂힌 슬롯 어디서나 ($Cn00 / $Cn5C / $CnF0). 아래 $C6xx는 슬롯 6일 때의 예
 *
 * Apple P5 ROM 코드를 쓰지 않고, 정해진 자리에 CPU가 오면 에뮬레이터가 그 일을 C로 해 주는 "덫" 방식이다.
 *   $C600  부팅: 슬롯·모터·드라이브 1·트랙 0, P5처럼 $0356~$03BF에 니블 표, 섹터 0을 $0800에 읽고 $0801로
 *          (블록 장치 부트처럼 블록 0의 뒷반 = 물리 섹터 2도 $0900에)
 *   $C65C  P5 약속 그대로: 섹터 ($3D)를 지금 트랙에서 ($26)에 읽고 $27·$3D를 늘려, $3D < ($0800)이면 다시,
 *          아니면 A = $3D, X = $2B로 JMP $0801  (DOS 3.3 부트 섹터가 JMP ($003E)로 이 자리를 부른다)
 *   $C6F0  ProDOS 블록 장치 드라이버: $42 명령(0 상태, 1 읽기, 2 쓰기, 3 포맷), $43 장치(비트 7 = 드라이브 2),
 *          $44/$45 버퍼, $46/$47 블록. 끝나면 C = 오류, A = 오류 번호로 RTS
 *   $C6FC~$C6FF  블록 수 280, 특성 $97(꺼낼 수 있음, 볼륨 2, 쓰기·읽기·상태), 드라이버 위치 $F0
 *          → $CnFF ≠ 0이므로 ProDOS는 이 슬롯을 블록 장치로 쓴다 (ProDOS의 Disk II 드라이버는 P5 코드를 복사하므로 피함)
 * 식별 바이트 $Cn01=$20 $Cn03=$00 $Cn05=$03 $Cn07=$3C → 자동 시작 ROM·DOS가 디스크 카드로 알아봄.
 */
#include "apple2.h"
#include <string.h>

#define HOOK_BOOT  0x00                                      /* 슬롯 ROM 안 자리 */
#define HOOK_READ  0x5C
#define HOOK_BLOCK 0xF0

void bootrom_make(uint8_t *rom)
{
    static const uint8_t id[8] = { 0xA2, 0x20, 0xA0, 0x00, 0xA2, 0x03, 0x86, 0x3C };
    memset(rom, 0xEA, 256);                                 /* 덫 자리 밖은 NOP */
    memcpy(rom, id, 8);
    rom[0x5C] = 0x60;
    rom[0xF0] = 0x60;
    rom[0xFC] = 0x18; rom[0xFD] = 0x01;                     /* 280 블록 */
    rom[0xFE] = 0x97;
    rom[0xFF] = 0xF0;
}

static void wr(Apple2 *m, uint16_t a, uint8_t v) { m->cpu.write(m, a, v); m->cpu.cycles--; }   /* 버스 쓰기 (사이클은 따로 셈) */
static uint8_t rd(Apple2 *m, uint16_t a) { uint8_t v = m->cpu.read(m, a); m->cpu.cycles--; return v; }

static void do_rts(Apple2 *m)
{
    Cpu6502 *c = &m->cpu;
    c->s++; uint16_t lo = rd(m, 0x100 | c->s);
    c->s++; uint16_t hi = rd(m, 0x100 | c->s);
    c->pc = (uint16_t)((lo | hi << 8) + 1);
    c->cycles += 6;
}

static int cur_track(const Drive *d) { int t = (d->ht + 1) / 2; return t >= NIB_TRACKS ? NIB_TRACKS - 1 : t; }

/* $C65C: 지금 트랙에서 섹터를 찾아 읽기. 못 찾으면(디스크 없음·포맷 안 됨) P5처럼 계속 찾음 */
static void hook_read(Apple2 *m, Disk2 *c, int sl)
{
    Drive *d = &c->d[c->cur];
    for (;;) {
        uint8_t buf[256];
        uint8_t sec = m->ram[0x3D];
        m->cpu.cycles += 4000;                              /* 섹터 하나 ≈ 1/8 바퀴 */
        if (!d->loaded || nib_read_phys(d->nib[cur_track(d)], NIB_TRACK_LEN, -1, sec & 15, buf, 0)) {
            m->cpu.pc = (uint16_t)(0xC000 | sl << 8 | HOOK_READ);   /* 다음 걸음에 다시 */
            return;
        }
        uint16_t dst = (uint16_t)(m->ram[0x26] | m->ram[0x27] << 8);
        for (int i = 0; i < 256; i++) wr(m, (uint16_t)(dst + i), buf[i]);
        m->ram[0x27]++;
        m->ram[0x3D]++;
        if (m->ram[0x3D] < rd(m, 0x0800)) continue;
        m->cpu.a = m->ram[0x3D];
        m->cpu.x = m->ram[0x2B];
        m->cpu.pc = 0x0801;
        return;
    }
}

/* $C600: 부팅 준비 (P5와 같은 영 페이지·표) 뒤 섹터 0 읽기 */
static void hook_boot(Apple2 *m, Disk2 *c, int sl)
{
    m->ram[0x2B] = (uint8_t)(sl << 4);                      /* 슬롯 x 16 (DOS·ProDOS 부트 코드가 씀) */
    m->ram[0x3C] = 0x03;
    c->motor = 1; c->motor_off_at = 0; c->cur = 0;
    c->d[0].ht = 0; c->d[0].spin_cycle = m->cpu.cycles;
    for (int i = 0; i < 64; i++) m->ram[0x0356 + nib_write_table[i] - 0x96] = (uint8_t)i;   /* P5의 니블 표 자리 */
    /* 블록 장치 부트 ROM처럼 블록 0의 뒷반(물리 섹터 2)도 $0900에 (ProDOS 부트 코드가 $0900~$09FF를 바로 씀).
     * DOS 3.3 부트 섹터는 $0800만 쓰므로 영향 없음. 영 페이지는 건드리지 않는다 */
    Drive *d = &c->d[0];
    uint8_t half[256];
    if (d->loaded && !nib_read_phys(d->nib[0], NIB_TRACK_LEN, -1, 2, half, 0))
        for (int i = 0; i < 256; i++) wr(m, (uint16_t)(0x0900 + i), half[i]);
    m->ram[0x26] = 0; m->ram[0x27] = 0x08; m->ram[0x3D] = 0;
    m->cpu.x = (uint8_t)(sl << 4);
    hook_read(m, c, sl);
}

/* ProDOS 블록 = .po 순서 섹터 둘. 블록 b → 트랙 b/8, ProDOS 섹터 (b%8)*2, +1 → 물리 섹터 */
static int phys_of_po(int s) { for (int p = 0; p < 16; p++) if (nib_prodos_skew[p] == s) return p; return 0; }

static int block_rw(Apple2 *m, Drive *d, int write, unsigned block, uint16_t buf)
{
    if (block >= 280) return 0x27;
    int t = (int)(block / 8);
    int s0 = (int)(block % 8) * 2;
    if (!write) {
        for (int k = 0; k < 2; k++) {
            uint8_t sec[256];
            if (nib_read_phys(d->nib[t], NIB_TRACK_LEN, t, phys_of_po(s0 + k), sec, 0)) return 0x27;
            for (int i = 0; i < 256; i++) wr(m, (uint16_t)(buf + k * 256 + i), sec[i]);
        }
        return 0;
    }
    if (d->wp) return 0x2B;
    static uint8_t trk[16][256];
    int vol = 254;
    for (int p = 0; p < 16; p++) if (nib_read_phys(d->nib[t], NIB_TRACK_LEN, t, p, trk[p], &vol)) return 0x27;
    for (int k = 0; k < 2; k++) {
        int p = phys_of_po(s0 + k);
        for (int i = 0; i < 256; i++) trk[p][i] = rd(m, (uint16_t)(buf + k * 256 + i));
    }
    const uint8_t *phys[16];
    for (int p = 0; p < 16; p++) phys[p] = trk[p];
    nib_encode_track_phys(phys, t, vol, d->nib[t]);
    d->dirty = 1;
    d->dirty_tracks |= 1ull << t;
    return 0;
}

static void hook_block(Apple2 *m, Disk2 *c)
{
    uint8_t cmd = m->ram[0x42], unit = m->ram[0x43];
    uint16_t buf = (uint16_t)(m->ram[0x44] | m->ram[0x45] << 8);
    unsigned block = (unsigned)(m->ram[0x46] | m->ram[0x47] << 8);
    Drive *d = &c->d[(unit >> 7) & 1];
    int err = 0;
    if (!d->loaded) err = 0x2F;                             /* 장치 없음 (디스크 없음) */
    else switch (cmd) {
    case 0:                                                 /* 상태: 280 블록 */
        m->cpu.x = 0x18; m->cpu.y = 0x01;
        if (d->wp) err = 0x2B;
        break;
    case 1: err = block_rw(m, d, 0, block, buf); break;
    case 2: err = block_rw(m, d, 1, block, buf); break;
    case 3: err = d->wp ? 0x2B : 0; break;
    default: err = 0x27;
    }
    c->motor = 1; c->motor_off_at = m->cpu.cycles + 1020484u / 4;   /* 표시등: 잠깐 켬 */
    c->cur = (unit >> 7) & 1;
    m->cpu.cycles += 4000;
    m->cpu.a = (uint8_t)err;
    if (err) m->cpu.p |= P_C; else m->cpu.p &= (uint8_t)~P_C;
    if (err) m->cpu.p &= (uint8_t)~P_Z; else m->cpu.p |= P_Z;
    do_rts(m);
}

/* CPU가 Disk II 카드 슬롯의 ROM 덫 자리에 오면 처리하고 1 */
int bootrom_hook(Apple2 *m)
{
    uint16_t pc = m->cpu.pc;
    int sl = (pc >> 8) & 7, k = m->slot_dsk[sl];
    if (k < 0) return 0;
    Disk2 *c = &m->dsk[k];
    if (!c->d[0].loaded) return 0;                          /* 이 카드의 ROM이 안 보임 (떠 있는 버스) */
    switch (pc & 0xFF) {
    case HOOK_BOOT: hook_boot(m, c, sl); return 1;
    case HOOK_READ: hook_read(m, c, sl); return 1;
    case HOOK_BLOCK: hook_block(m, c); return 1;
    }
    return 0;
}
