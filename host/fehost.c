/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/* fehost.c - 프런트엔드(kernel/fe.c)를 PC에서 돌려 보는 시험 (0.5.1): 해상도를 골라 메뉴 화면을 PPM으로
 *
 * 사용법: fehost 루트폴더 너비 높이 [동작...]
 *   f:N      N프레임 진행
 *   k:XX     스캔 코드(16진) 누름+뗌, e:XX = E0 확장 키
 *   shot:파일.ppm
 * "0:\DISKS\A.DSK" 같은 경로는 루트폴더/DISKS/A.DSK로. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <dirent.h>
#include <sys/stat.h>
#include <time.h>
#include "../kernel/fe.h"

static char root[512];
static uint32_t W, H;
static uint8_t *fb;

static void map(const char *p, char *out, int max)
{
    if (p[0] && p[1] == ':') p += 2;
    snprintf(out, max, "%s/", root);
    int n = (int)strlen(out);
    for (; *p && n < max - 1; p++) { if (*p == '\\') { if (n && out[n - 1] == '/') continue; out[n++] = '/'; } else out[n++] = *p; }
    out[n] = 0;
}
static uint32_t ms(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return (uint32_t)(t.tv_sec * 1000 + t.tv_nsec / 1000000); }
static int list_dir(const char *path, FeDirEntry *o, int max)
{
    if (!path[0]) { memset(o, 0, sizeof *o); strcpy(o->name, "0: USB"); strcpy(o->key, "0:"); o->is_dir = 1; return 1; }
    char p[600]; map(path, p, sizeof p);
    DIR *d = opendir(p); if (!d) return -1;
    struct dirent *e; int n = 0;
    while ((e = readdir(d)) && n < max) {
        if (e->d_name[0] == '.') continue;
        char f[1200]; snprintf(f, sizeof f, "%s/%s", p, e->d_name);
        struct stat st; if (stat(f, &st)) continue;
        memset(&o[n], 0, sizeof o[n]);
        snprintf(o[n].name, sizeof o[n].name, "%s", e->d_name);
        snprintf(o[n].key, sizeof o[n].key, "%s", e->d_name);           /* 2.9.4: 긴 이름은 key에 (실제 USB와 같게) */
        o[n].is_dir = S_ISDIR(st.st_mode); o[n].size = (uint32_t)st.st_size;
        struct tm *m = localtime(&st.st_mtime); o[n].year = (uint16_t)(m->tm_year + 1900); o[n].mon = (uint8_t)(m->tm_mon + 1); o[n].day = (uint8_t)m->tm_mday; o[n].hour = (uint8_t)m->tm_hour; o[n].min = (uint8_t)m->tm_min;
        n++;
    }
    closedir(d);
    return n;
}
static int read_file(const char *path, uint8_t *buf, uint32_t max, uint32_t *size)
{
    char p[600]; map(path, p, sizeof p);
    FILE *f = fopen(p, "rb"); if (!f) return -1;
    fseek(f, 0, SEEK_END); long n = ftell(f); fseek(f, 0, SEEK_SET);
    *size = (uint32_t)n;
    size_t r = fread(buf, 1, n < (long)max ? (size_t)n : max, f); (void)r;
    fclose(f); return 0;
}
static int write_file(const char *path, const uint8_t *d, uint32_t len)
{
    char p[600]; map(path, p, sizeof p);
    FILE *f = fopen(p, "wb"); if (!f) return -1; fwrite(d, 1, len, f); fclose(f);   /* 0.8: 모든 파일 (상태·PNG·새 디스크) */
    return 0;
}
static int create(const char *path, int is_dir)
{
    char p[600]; map(path, p, sizeof p);
    struct stat st;
    if (!stat(p, &st)) return S_ISDIR(st.st_mode) == (is_dir != 0) ? 0 : -1;
    if (is_dir) return mkdir(p, 0755);
    FILE *f = fopen(p, "wb"); if (!f) return -1; fclose(f); return 0;
}
/* 0.9 하드 디스크 (u = 0/1) */
static FILE *hdf[2];
static long hds[2];
static int hd_open(int u, const char *path, uint32_t *secs) { char p[600]; map(path, p, sizeof p); if (hdf[u]) fclose(hdf[u]); hdf[u] = fopen(p, "r+b"); if (!hdf[u]) return -1; fseek(hdf[u], 0, SEEK_END); hds[u] = ftell(hdf[u]) / 512; *secs = (uint32_t)hds[u]; return 0; }
static void hd_close(int u) { if (hdf[u]) fclose(hdf[u]); hdf[u] = 0; }
static int hd_read(int u, uint32_t s, uint8_t *b) { if (!hdf[u] || s >= hds[u]) return -1; fseek(hdf[u], (long)s * 512, SEEK_SET); return fread(b, 1, 512, hdf[u]) == 512 ? 0 : -1; }
static int hd_write(int u, uint32_t s, const uint8_t *b) { if (!hdf[u] || s >= hds[u]) return -1; fseek(hdf[u], (long)s * 512, SEEK_SET); return fwrite(b, 1, 512, hdf[u]) == 512 ? 0 : -1; }
static void hd_flush(int u) { if (hdf[u]) fflush(hdf[u]); }
static int make_file(const char *path, uint32_t size, const uint8_t *pre, uint32_t plen, void (*pr)(int)) { (void)pr; char p[600]; map(path, p, sizeof p); FILE *f = fopen(p, "wb"); if (!f) return -1; fwrite(pre, 1, plen, f); if (size > plen) { fseek(f, (long)size - 1, SEEK_SET); fputc(0, f); } fclose(f); return 0; }
static int del(const char *path) { char p[600]; map(path, p, sizeof p); return remove(p); }
static int now6(int t[6]) { time_t x = time(0); struct tm *m = localtime(&x); t[0] = m->tm_year + 1900; t[1] = m->tm_mon + 1; t[2] = m->tm_mday; t[3] = m->tm_hour; t[4] = m->tm_min; t[5] = m->tm_sec; return 0; }

/* 2.4 마우스 시험: m:dx,dy,dz,단추 = 다음 프레임에 그만큼 (단추는 그 프레임 동안 눌림) */
static int m_dx, m_dy, m_dz, m_b;
static int mouse_read(int *dx, int *dy, int *dz, int *b, char *name, int max)
{
    *dx = m_dx; *dy = m_dy; *dz = m_dz; *b = m_b; m_dx = m_dy = m_dz = 0;
    if (max > 0) snprintf(name, (size_t)max, "fehost");
    return 1;
}
static void shot(const char *fn)
{
    FILE *f = fopen(fn, "wb");
    fprintf(f, "P6\n%u %u\n255\n", W, H);
    for (uint32_t i = 0; i < W * H; i++) { uint8_t *p = fb + i * 4; fputc(p[0], f); fputc(p[1], f); fputc(p[2], f); }
    fclose(f);
}

int main(int argc, char **argv)
{
    if (argc < 4) { fprintf(stderr, "fehost root w h [f:N k:XX e:XX shot:x.ppm]\n"); return 1; }
    snprintf(root, sizeof root, "%s", argv[1]);
    W = (uint32_t)atoi(argv[2]); H = (uint32_t)atoi(argv[3]);
    fb = calloc(W * H, 4);
    FeDisplay D = { fb, W * 4, W, H, 4, 0, 1, 1, 0 };
    FePlatform P; memset(&P, 0, sizeof P);
    P.ms = ms; P.list_dir = list_dir; P.read_file = read_file; P.write_file = write_file;
    P.create = create; P.delete_file = del; P.now = now6;
    P.hd_open = hd_open; P.hd_close = hd_close; P.hd_read = hd_read; P.hd_write = hd_write; P.hd_flush = hd_flush; P.make_file = make_file;
    P.mouse_read = mouse_read;
    P.scratch_size = 16u << 20; P.scratch = calloc(1, P.scratch_size);
    fe_init(&D, &P);
    fe_start();
    for (int i = 4; i < argc; i++) {
        const char *a = argv[i];
        if (!strncmp(a, "f:", 2)) { int n = atoi(a + 2); while (n--) fe_frame(); }
        else if (!strncmp(a, "k:", 2) || !strncmp(a, "e:", 2)) {
            int c = (int)strtol(a + 2, 0, 16);
            if (a[0] == 'e') fe_push_key(0xE0);
            fe_push_key((uint8_t)c);
            if (a[0] == 'e') fe_push_key(0xE0);
            fe_push_key((uint8_t)(c | 0x80));
            fe_frame();
        } else if (!strncmp(a, "p:", 2)) { fe_push_key((uint8_t)strtol(a + 2, 0, 16)); fe_frame(); }          /* 누름만 */
        else if (!strncmp(a, "r:", 2)) { fe_push_key((uint8_t)(strtol(a + 2, 0, 16) | 0x80)); fe_frame(); }  /* 뗌만 */
        else if (!strncmp(a, "ms:", 3)) { int n = atoi(a + 3); struct timespec t = { n / 1000, (n % 1000) * 1000000L }; nanosleep(&t, 0); }
        else if (!strncmp(a, "shot:", 5)) shot(a + 5);
        else if (!strncmp(a, "m:", 2)) { sscanf(a + 2, "%d,%d,%d,%d", &m_dx, &m_dy, &m_dz, &m_b); fe_frame(); m_b = 0; fe_frame(); }   /* 움직이고 (누르면) 떼기 */
        else if (!strncmp(a, "mv:", 3)) { sscanf(a + 3, "%d,%d", &m_dx, &m_dy); fe_frame(); }
    }
    return 0;
}
