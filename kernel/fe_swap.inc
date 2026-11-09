/* 만든이: KimTaeWoo
 * 도와준이: Lee.J.H */
/*
 * fe_swap.inc - 2.7.8 "다음 디스크"(F3·F4): 같은 게임의 다음 면·장.
 * (2.7.7 안내 팝업, 2.7.9~2.7.10 "디스크를 바꾸라는 글이 나오면 파일 고르기 열기"는 사용자 요청으로 2.7.11에서 뺌.)
 * fe.c 안에서 fe_grow.inc 뒤에 include 한다.
 */
/* ================================================================== */
/* 2.7.8 "다음 디스크" (F3 / F4): 같은 게임의 다음 면·다음 장                */
/*   이름에서 "side a/b…", "side 1/2…", "disk 1/2…", "disk a/b…"를 찾아 하나 올림        */
/*   (뒤쪽 것부터: "Disk 1 of 3 Side A" → Side B → Disk 2 Side A …, 끝이면 처음으로).    */
/*   짝이 없으면 같은 폴더의 다음 파일. 게임마다 폴더가 따로면 위 폴더에서 같은 규칙의 폴더. */
/* ================================================================== */
typedef struct { int pos, len; char kind; } SetTok;          /* kind 'a' 글자, '1' 숫자 */
static int set_tokens(const char *n, SetTok *t, int max)
{
    int k = 0;
    for (int i = 0; n[i] && k < max; i++) {
        const char *w = 0;
        if ((lower_ch(n[i]) == 's' && lower_ch(n[i + 1]) == 'i' && lower_ch(n[i + 2]) == 'd' && lower_ch(n[i + 3]) == 'e') ||
            (lower_ch(n[i]) == 'd' && lower_ch(n[i + 1]) == 'i' && lower_ch(n[i + 2]) == 's' && lower_ch(n[i + 3]) == 'k')) w = n + i;
        if (!w || (i > 0 && ((n[i - 1] >= 'a' && n[i - 1] <= 'z') || (n[i - 1] >= 'A' && n[i - 1] <= 'Z')))) continue;
        int p = i + 4;
        if (n[p] != ' ' && n[p] != '_' && n[p] != '-') continue;
        p++;
        char c = (char)lower_ch(n[p]);
        if (c >= 'a' && c <= 'h' && !((lower_ch(n[p + 1]) >= 'a' && lower_ch(n[p + 1]) <= 'z'))) { t[k].pos = p; t[k].len = 1; t[k].kind = 'a'; k++; }
        else if (c >= '0' && c <= '9') { int l = 0; while (n[p + l] >= '0' && n[p + l] <= '9' && l < 2) l++; if (!(n[p + l] >= '0' && n[p + l] <= '9')) { t[k].pos = p; t[k].len = l; t[k].kind = '1'; k++; } }
        i = p;
    }
    return k;
}
static void set_put(char *s, int max, const SetTok *t, int v)    /* 토큰 자리에 값 v (0부터) */
{
    char num[4];
    if (t->kind == 'a') { int up = s[t->pos] >= 'A' && s[t->pos] <= 'Z'; num[0] = (char)((up ? 'A' : 'a') + v); num[1] = 0; }
    else { num[0] = 0; int x = v + 1; if (x >= 10) { num[0] = (char)('0' + x / 10); num[1] = (char)('0' + x % 10); num[2] = 0; } else { num[0] = (char)('0' + x); num[1] = 0; } }
    char rest[300]; str_cpy(rest, sizeof rest, s + t->pos + t->len);
    s[t->pos] = 0;
    str_cat(s, max, num); str_cat(s, max, rest);
    (void)max;
}
static int set_val(const char *s, const SetTok *t) { return t->kind == 'a' ? lower_ch(s[t->pos]) - 'a' : (t->len == 2 ? (s[t->pos] - '0') * 10 + s[t->pos + 1] - '0' : s[t->pos] - '0') - 1; }

/* name의 다음 후보들을 차례로 cb에 (cb가 1을 돌려주면 그만) */
static int set_next_cands(const char *name, int (*cb)(const char *cand, void *ctx), void *ctx)
{
    SetTok t[4];
    int k = set_tokens(name, t, 4);
    if (!k) return 0;
    for (int j = k - 1; j >= 0; j--) {                           /* 뒤쪽 토큰을 하나 올리고 그 뒤 토큰은 처음 값 */
        char c[300]; str_cpy(c, sizeof c, name);
        SetTok tt[4]; int kk = set_tokens(c, tt, 4);
        if (kk != k) return 0;
        for (int m = k - 1; m > j; m--) { set_put(c, sizeof c, &tt[m], 0); kk = set_tokens(c, tt, 4); }
        set_put(c, sizeof c, &tt[j], set_val(c, &tt[j]) + 1);
        if (cb(c, ctx)) return 1;
    }
    char c[300]; str_cpy(c, sizeof c, name);                    /* 마지막이면 처음 (side a / disk 1) */
    SetTok tt[4];
    for (int m = k - 1; m >= 0; m--) { int kk = set_tokens(c, tt, 4); if (kk != k) return 0; set_put(c, sizeof c, &tt[m], 0); }
    if (strcmp(c, name) && cb(c, ctx)) return 1;
    return 0;
}

typedef struct { int n; char found[256]; int dirs; } SetFind;
static int set_cb_file(const char *cand, void *ctx)
{
    SetFind *f = ctx;
    for (int i = 0; i < f->n; i++) {
        const char *nm = ch_list[i].key[0] ? ch_list[i].key : ch_list[i].name;
        if (ch_list[i].is_dir != f->dirs) continue;
        if (ch_same(nm, cand)) { str_cpy(f->found, sizeof f->found, nm); return 1; }
        if (!f->dirs) {                                          /* 확장자가 달라도 (.woz ↔ .dsk) */
            int la = (int)strlen(nm), lb = (int)strlen(cand), da = la, db = lb;
            while (da > 0 && nm[da - 1] != '.') da--;
            while (db > 0 && cand[db - 1] != '.') db--;
            if (da && db && da == db) { int ok = 1; for (int q = 0; q < da - 1; q++) if (lower_ch(nm[q]) != lower_ch(cand[q])) { ok = 0; break; } if (ok) { str_cpy(f->found, sizeof f->found, nm); return 1; } }
        }
    }
    return 0;
}

/* 드라이브 d의 다음 디스크 자리: dir = 폴더, name = 그 안의 파일 (게임마다 폴더면 위 폴더와 다음 폴더 이름 → 2).
 * 못 찾으면 0, 파일이면 1, 폴더면 2 */
static int disk_next_name(int d, char *dir, int dmax, char *name, int nmax)
{
    const char *cur = dpath[d];
    if (!cur[0] || !P.list_dir) return 0;
    int k = (int)strlen(cur);
    while (k > 0 && cur[k - 1] != '\\') k--;
    str_cpy(dir, dmax, cur); if (k > 0) dir[k - 1] = 0;
    const char *base = cur + k;
    SetFind f; f.found[0] = 0; f.dirs = 0;
    f.n = P.list_dir(dir, ch_list, CH_MAX - 1);
    if (f.n <= 0) return 0;
    if (set_next_cands(base, set_cb_file, &f)) { str_cpy(name, nmax, f.found); return 1; }   /* 같은 폴더에 다음 면·장 */
    int files = 0;
    for (int i = 0; i < f.n; i++) if (!ch_list[i].is_dir) files++;
    int m = (int)strlen(dir);
    while (m > 0 && dir[m - 1] != '\\') m--;
    if (files == 1 && m > 0) {                                   /* 게임마다 폴더: 위 폴더에서 다음 면·장 폴더 */
        char up[512]; str_cpy(up, sizeof up, dir); up[m - 1] = 0;
        SetFind g; g.found[0] = 0; g.dirs = 1;
        g.n = P.list_dir(up, ch_list, CH_MAX - 1);
        if (g.n > 0 && set_next_cands(dir + m, set_cb_file, &g)) { str_cpy(dir, dmax, up); str_cpy(name, nmax, g.found); return 2; }
        return 0;
    }
    int best = -1, first = -1;                                   /* 같은 폴더의 다음 파일 (이름순, 끝이면 처음) */
    FeDirEntry cu; memset(&cu, 0, sizeof cu); str_cpy(cu.key, sizeof cu.key, base);
    for (int i = 0; i < f.n; i++) {
        const char *nm = ch_list[i].key[0] ? ch_list[i].key : ch_list[i].name;
        if (ch_list[i].is_dir || !is_disk_name(nm)) continue;
        if (first < 0 || disk_before(&ch_list[i], &ch_list[first])) first = i;
        if (disk_before(&cu, &ch_list[i]) && !ch_same(nm, base) && (best < 0 || disk_before(&ch_list[i], &ch_list[best]))) best = i;
    }
    if (best < 0) best = first;
    if (best < 0) return 0;
    const char *nm = ch_list[best].key[0] ? ch_list[best].key : ch_list[best].name;
    if (ch_same(nm, base)) return 0;
    str_cpy(name, nmax, nm);
    return 1;
}

static int disk_next_set(int d)
{
    if (!drive_ok(d)) return 0;
    if (is_zip(dpath[d]) && dz_total[d] > 1) {                  /* 2.9.2: zip 안에 디스크가 여러 장이면 그 안의 다음 장 (끝이면 처음) */
        char zp[512]; str_cpy(zp, sizeof zp, dpath[d]);
        dz_want = (dz_idx[d] + 1) % dz_total[d];
        if (!disk_insert_path(d, zp)) settings_save();
        return 1;
    }
    char dir[512], name[256], path[512];
    int r = disk_next_name(d, dir, sizeof dir, name, sizeof name);
    if (!r) return 0;
    str_cpy(path, sizeof path, dir); str_cat(path, sizeof path, "\\"); str_cat(path, sizeof path, name);
    if (r == 2) {                                                /* 그 폴더 안의 디스크 */
        int n2 = P.list_dir(path, ch_list, CH_MAX - 1), other = -1;
        for (int i = 0; i < n2; i++) if (!ch_list[i].is_dir && is_disk_name(ch_list[i].key[0] ? ch_list[i].key : ch_list[i].name)) { other = i; break; }
        if (other < 0) return 0;
        str_cat(path, sizeof path, "\\"); str_cat(path, sizeof path, ch_list[other].key[0] ? ch_list[other].key : ch_list[other].name);
    }
    disk_save(d);
    if (!disk_insert_path(d, path)) settings_save();
    return 1;
}
