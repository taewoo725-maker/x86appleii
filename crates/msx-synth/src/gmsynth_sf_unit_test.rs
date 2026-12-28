// made in Kim.T.W. 수정일 : 2026-11-28
// SoundFont(SF2) 방식 단위 시험 — gmsynth_sf_test.rs 끝에서 `include!` 된다. 손으로 만든 작은 SF2 (글꼴 파일 없이 항상 돈다).

type Gen = (u16, u16);

/// 발생기 (번호, 값)
fn gn(op: usize, v: i32) -> Gen {
    (op as u16, v as i16 as u16)
}
/// 범위 발생기 (키·세기)
fn gr(op: usize, lo: u32, hi: u32) -> Gen {
    (op as u16, (lo | hi << 8) as u16)
}

struct TSample {
    data: Vec<i16>,
    ls: u32,
    le: u32,
    rate: u32,
    root: u8,
    corr: i8,
    typ: u16,
}

fn tsample(data: Vec<i16>) -> TSample {
    let n = data.len() as u32;
    TSample { data, ls: 0, le: n, rate: 48000, root: 60, corr: 0, typ: 1 }
}

struct TInst {
    global: Vec<Gen>,
    zones: Vec<(Vec<Gen>, usize)>,
}

struct TPreset {
    bank: u16,
    prog: u16,
    global: Vec<Gen>,
    zones: Vec<(Vec<Gen>, usize)>,
}

fn put16(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&(x as u16).to_le_bytes());
}
fn put32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn name20(v: &mut Vec<u8>, s: &str) {
    let mut b = [0u8; 20];
    b[..s.len()].copy_from_slice(s.as_bytes());
    v.extend_from_slice(&b);
}
fn chunk(tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut v = tag.to_vec();
    put32(&mut v, data.len() as u32);
    v.extend_from_slice(data);
    if data.len() & 1 != 0 {
        v.push(0);
    }
    v
}
fn list(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut d = kind.to_vec();
    d.extend_from_slice(body);
    chunk(b"LIST", &d)
}

/// 프리셋·악기·표본 표로 SF2 바이트열을 만든다 (표본 사이에 0 표본 46 개, 끝 칸 EOP·EOI·EOS 를 붙임)
fn build_sf2(presets: &[TPreset], insts: &[TInst], samples: &[TSample]) -> Vec<u8> {
    let mut smpl = Vec::new();
    let mut shdr = Vec::new();
    let mut cur = 0u32;
    for (i, s) in samples.iter().enumerate() {
        for &x in &s.data {
            smpl.extend_from_slice(&x.to_le_bytes());
        }
        let n = s.data.len() as u32;
        name20(&mut shdr, &format!("S{i}"));
        put32(&mut shdr, cur);
        put32(&mut shdr, cur + n);
        put32(&mut shdr, cur + s.ls);
        put32(&mut shdr, cur + s.le);
        put32(&mut shdr, s.rate);
        shdr.push(s.root);
        shdr.push(s.corr as u8);
        put16(&mut shdr, 0);
        put16(&mut shdr, u32::from(s.typ));
        smpl.extend_from_slice(&[0u8; 92]);
        cur += n + 46;
    }
    name20(&mut shdr, "EOS");
    shdr.extend_from_slice(&[0u8; 26]);
    let (mut phdr, mut pbag, mut pgen) = (Vec::new(), Vec::new(), Vec::new());
    let (mut npb, mut npg) = (0u32, 0u32);
    for p in presets {
        name20(&mut phdr, "P");
        put16(&mut phdr, u32::from(p.prog));
        put16(&mut phdr, u32::from(p.bank));
        put16(&mut phdr, npb);
        phdr.extend_from_slice(&[0u8; 12]);
        let mut zs: Vec<(Vec<Gen>, Option<usize>)> = Vec::new();
        if !p.global.is_empty() {
            zs.push((p.global.clone(), None));
        }
        for (g, i) in &p.zones {
            zs.push((g.clone(), Some(*i)));
        }
        for (g, inst) in zs {
            put16(&mut pbag, npg);
            put16(&mut pbag, 0);
            npb += 1;
            for (op, v) in g {
                put16(&mut pgen, u32::from(op));
                put16(&mut pgen, u32::from(v));
                npg += 1;
            }
            if let Some(i) = inst {
                put16(&mut pgen, 41);
                put16(&mut pgen, i as u32);
                npg += 1;
            }
        }
    }
    name20(&mut phdr, "EOP");
    put16(&mut phdr, 0);
    put16(&mut phdr, 0);
    put16(&mut phdr, npb);
    phdr.extend_from_slice(&[0u8; 12]);
    put16(&mut pbag, npg);
    put16(&mut pbag, 0);
    pgen.extend_from_slice(&[0u8; 4]);
    let (mut inst, mut ibag, mut igen) = (Vec::new(), Vec::new(), Vec::new());
    let (mut nib, mut nig) = (0u32, 0u32);
    for it in insts {
        name20(&mut inst, "I");
        put16(&mut inst, nib);
        let mut zs: Vec<(Vec<Gen>, Option<usize>)> = Vec::new();
        if !it.global.is_empty() {
            zs.push((it.global.clone(), None));
        }
        for (g, s) in &it.zones {
            zs.push((g.clone(), Some(*s)));
        }
        for (g, smp) in zs {
            put16(&mut ibag, nig);
            put16(&mut ibag, 0);
            nib += 1;
            for (op, v) in g {
                put16(&mut igen, u32::from(op));
                put16(&mut igen, u32::from(v));
                nig += 1;
            }
            if let Some(s) = smp {
                put16(&mut igen, 53);
                put16(&mut igen, s as u32);
                nig += 1;
            }
        }
    }
    name20(&mut inst, "EOI");
    put16(&mut inst, nib);
    put16(&mut ibag, nig);
    put16(&mut ibag, 0);
    igen.extend_from_slice(&[0u8; 4]);
    let mut pd = Vec::new();
    pd.extend(chunk(b"phdr", &phdr));
    pd.extend(chunk(b"pbag", &pbag));
    pd.extend(chunk(b"pmod", &[0u8; 10]));
    pd.extend(chunk(b"pgen", &pgen));
    pd.extend(chunk(b"inst", &inst));
    pd.extend(chunk(b"ibag", &ibag));
    pd.extend(chunk(b"imod", &[0u8; 10]));
    pd.extend(chunk(b"igen", &igen));
    pd.extend(chunk(b"shdr", &shdr));
    let mut body = b"sfbk".to_vec();
    body.extend(list(b"INFO", &chunk(b"ifil", &[2, 0, 1, 0])));
    body.extend(list(b"sdta", &chunk(b"smpl", &smpl)));
    body.extend(list(b"pdta", &pd));
    let mut out = b"RIFF".to_vec();
    put32(&mut out, body.len() as u32);
    out.extend(body);
    out
}

fn leak(v: Vec<u8>) -> &'static [u8] {
    Box::leak(v.into_boxed_slice())
}

/// 프리셋 하나(뱅크 0·프로그램 0)·악기 하나·표본 하나짜리
fn one_zone_sf2(s: TSample, igens: Vec<Gen>) -> Vec<u8> {
    build_sf2(&[TPreset { bank: 0, prog: 0, global: vec![], zones: vec![(vec![], 0)] }], &[TInst { global: vec![], zones: vec![(igens, 0)] }], &[s])
}

fn looped(v: i16, n: usize) -> TSample {
    let mut s = tsample(vec![v; n]);
    s.ls = 4;
    s.le = n as u32 - 4;
    s
}

/// 시험 장비: 인스턴스 0 이 SoundFont 방식 (칸 0), 리버브·코러스 보내기 0, 음량 재기 끝냄
struct Rig {
    g: Box<Gm5>,
    l: Vec<i32>,
    r: Vec<i32>,
}

impl Rig {
    fn new(sf: &'static [u8]) -> Rig {
        let mut g = Box::new(Gm5::new());
        assert_eq!(g.load_sf2(0, sf), 0);
        g.set_mode(0, GmMode::Sf2);
        assert_eq!(g.mode(0), GmMode::Sf2);
        let mut rg = Rig { g, l: vec![0; 4096], r: vec![0; 4096] };
        rg.cc(0, 91, 0);
        rg.cc(0, 93, 0);
        for _ in 0..9 {
            rg.run(100);
        }
        rg
    }
    fn m3(&mut self, s: u8, a: u8, b: u8) {
        for x in [s, a, b] {
            self.g.midi(0, x);
        }
    }
    fn on(&mut self, key: u8) {
        self.m3(0x90, key, 127);
    }
    fn off(&mut self, key: u8) {
        self.m3(0x80, key, 0);
    }
    fn cc(&mut self, ch: u8, n: u8, v: u8) {
        self.m3(0xB0 | ch, n, v);
    }
    fn prog(&mut self, ch: u8, p: u8) {
        self.g.midi(0, 0xC0 | ch);
        self.g.midi(0, p);
    }
    fn nrpn(&mut self, ch: u8, lo: u8, v: u8) {
        self.cc(ch, 99, 1);
        self.cc(ch, 98, lo);
        self.cc(ch, 6, v);
    }
    /// 드럼 파트(채널 2 = 파트 2)로: GS 기계로 바꾸고 리듬 파트 SysEx 를 보냄
    fn drum_part2(&mut self) {
        self.g.set_sf(0, 0, true);
        self.g.set_mode(0, GmMode::Sf2);
        self.cc(1, 91, 0);
        for x in [0xF0u8, 0x41, 0x10, 0x42, 0x12, 0x40, 0x12, 0x15, 0x02, 0x33, 0xF7] {
            self.g.midi(0, x);
        }
    }
    /// n 표본 그리고 (왼쪽 최대 크기, 오른쪽 최대 크기)
    fn run(&mut self, n: usize) -> (i32, i32) {
        let (mut pl, mut pr) = (0, 0);
        let mut left = n;
        while left > 0 {
            let k = left.min(4096);
            self.g.render(0, &mut self.l[..k], &mut self.r[..k]);
            pl = pl.max(self.l[..k].iter().map(|x| x.abs()).max().unwrap());
            pr = pr.max(self.r[..k].iter().map(|x| x.abs()).max().unwrap());
            left -= k;
        }
        // 음량 맞춤(trim)을 뺀 크기 — 글꼴마다 맞춤 값이 달라서 비교가 흔들리지 않게
        let t = i64::from(self.g.trim(0).max(1));
        ((i64::from(pl) * 256 / t) as i32, (i64::from(pr) * 256 / t) as i32)
    }
    fn voices(&self) -> usize {
        self.g.voices(0)
    }
}

/// 음 하나를 치고 n 표본 뒤에도 울리는지
fn alive_after(sf: &'static [u8], key: u8, n: usize) -> bool {
    let mut r = Rig::new(sf);
    r.on(key);
    r.run(n);
    r.voices() == 1
}

/// 루프 방식(sampleModes 1) 발생기를 앞에 붙임
fn lz(mut v: Vec<Gen>) -> Vec<Gen> {
    v.insert(0, gn(54, 1));
    v
}

fn ramp(n: usize) -> Vec<i16> {
    (0..n).map(|i| (i * 5) as i16).collect()
}

#[test]
fn sf2_load_and_presets() {
    big_stack(|| {
        let sf = leak(one_zone_sf2(tsample(vec![1000; 500]), vec![]));
        let mut g = Box::new(Gm5::new());
        assert_eq!(g.sf2_presets(0), 0);
        assert_eq!(g.load_sf2(0, sf), 0);
        assert_eq!(g.sf2_presets(0), 1);
        assert_eq!(g.sf2_presets(1), 0, "칸은 따로");
        // SoundFont 방식은 칸에 파일이 있어야 하고, 없으면 FM
        g.set_mode(0, GmMode::Sf2);
        assert_eq!(g.mode(0), GmMode::Sf2);
        g.set_mode(1, GmMode::Mt32); // 롬이 없으면 SoundFont
        assert_eq!(g.mode(1), GmMode::Sf2);
        g.set_sf(2, 1, false); // 칸 1 에는 아직 없음
        g.set_mode(2, GmMode::Sf2);
        assert_eq!(g.mode(2), GmMode::Fm);
        g.set_mode(3, GmMode::Sc55);
        assert_eq!(g.mode(3), GmMode::Sf2);
        assert_eq!(g.load_sf2(1, sf), 0);
        g.set_mode(2, GmMode::Off);
        g.set_mode(2, GmMode::Sf2);
        assert_eq!(g.mode(2), GmMode::Sf2);
        // 소리가 난다
        for x in [0x90u8, 60, 100] {
            g.midi(0, x);
        }
        assert_eq!(g.voices(0), 1);
        // 내리면 그 칸을 쓰던 SoundFont 목소리가 꺼진다 (다른 칸은 그대로)
        for x in [0x90u8, 60, 100] {
            g.midi(2, x);
        }
        assert_eq!(g.voices(2), 1);
        g.unload_sf2(0);
        assert_eq!(g.sf2_presets(0), 0);
        assert_eq!(g.voices(0), 0);
        assert_eq!(g.voices(2), 1);
        // 방식은 SoundFont 로 남지만 소리는 FM 으로 난다
        assert_eq!(g.mode(0), GmMode::Sf2);
        for x in [0x90u8, 62, 100] {
            g.midi(0, x);
        }
        assert_eq!(g.voices(0), 1);
        assert_eq!(g.inst[0].v.iter().filter(|v| v.on != 0 && v.kind == 0).count(), 1);
        // 잘못된 파일을 올리면 -1 이고 칸이 비며, 그 칸의 목소리도 꺼진다
        assert_eq!(g.load_sf2(1, b"not a soundfont at all"), -1);
        assert_eq!(g.sf2_presets(1), 0);
        assert_eq!(g.voices(2), 0);
    });
}

#[test]
fn sf2_pitch_follows_key_and_rate() {
    big_stack(|| {
        let sf = leak(one_zone_sf2(tsample(ramp(2400)), vec![]));
        // 뿌리 건반(60) 은 표본 2400 개 = 2400 표본 뒤에 끝남
        assert!(alive_after(sf, 60, 2300));
        assert!(!alive_after(sf, 60, 2450));
        // 한 옥타브 위는 절반, 아래는 두 배
        assert!(alive_after(sf, 72, 1100));
        assert!(!alive_after(sf, 72, 1300));
        assert!(alive_after(sf, 48, 4600));
        assert!(!alive_after(sf, 48, 4900));
        // 표본률 24 kHz 면 두 배 느리게
        let mut s = tsample(ramp(2400));
        s.rate = 24000;
        let sf = leak(one_zone_sf2(s, vec![]));
        assert!(alive_after(sf, 60, 4600));
        assert!(!alive_after(sf, 60, 4900));
        // 표본 머리의 뿌리 건반 번호와 미세 보정 (센트, 부호 있음)
        let mut s = tsample(ramp(2400));
        s.root = 72;
        let sf = leak(one_zone_sf2(s, vec![]));
        assert!(alive_after(sf, 72, 2300) && !alive_after(sf, 72, 2450));
        let mut s = tsample(ramp(2400));
        s.corr = -100; // 반음 낮춤 → 더 오래
        let sf = leak(one_zone_sf2(s, vec![]));
        assert!(alive_after(sf, 60, 2500) && !alive_after(sf, 60, 2700));
        // 발생기: 거친 조율 +12 = 한 옥타브 위, scaleTuning 0 = 건반 무관, overridingRootKey, keynum, 미세 조율
        let sf = leak(one_zone_sf2(tsample(ramp(2400)), vec![gn(51, 12)]));
        assert!(alive_after(sf, 60, 1100) && !alive_after(sf, 60, 1300));
        let sf = leak(one_zone_sf2(tsample(ramp(2400)), vec![gn(56, 0)]));
        assert!(alive_after(sf, 100, 2300) && !alive_after(sf, 20, 2450));
        let sf = leak(one_zone_sf2(tsample(ramp(2400)), vec![gn(58, 72)]));
        assert!(alive_after(sf, 60, 4600) && !alive_after(sf, 60, 4900));
        let sf = leak(one_zone_sf2(tsample(ramp(2400)), vec![gn(46, 72)]));
        assert!(alive_after(sf, 20, 1100) && !alive_after(sf, 20, 1300));
        let sf = leak(one_zone_sf2(tsample(ramp(2400)), vec![gn(52, -1200)]));
        assert!(alive_after(sf, 60, 4600) && !alive_after(sf, 60, 4900));
    });
}

#[test]
fn sf2_bend_and_range() {
    big_stack(|| {
        let sf = leak(one_zone_sf2(tsample(ramp(2400)), vec![]));
        let mut r = Rig::new(sf);
        r.m3(0xE0, 127, 127); // 휨 위로 끝 (±2 반음)
        r.on(60);
        r.run(2200);
        assert_eq!(r.voices(), 0, "2 반음 위로 휘면 2400/1.122 = 2138 표본에 끝남");
        let mut r = Rig::new(sf);
        r.on(60);
        r.run(1200);
        r.m3(0xE0, 0, 0); // 도중에 아래로 끝
        r.run(1150);
        assert_eq!(r.voices(), 1);
        r.run(400);
        assert_eq!(r.voices(), 0);
        // 휨 범위 RPN 0 = 12 반음
        let mut r = Rig::new(sf);
        r.cc(0, 101, 0);
        r.cc(0, 100, 0);
        r.cc(0, 6, 12);
        r.m3(0xE0, 127, 127);
        r.on(60);
        r.run(1250);
        assert_eq!(r.voices(), 0, "한 옥타브 위 = 1200 표본");
        // 음높이 상한: 건반 127 은 4800 센트(+4 옥타브)에서 막힘 → 표본 16 배속
        let mut r = Rig::new(sf);
        r.on(127);
        r.run(100);
        assert_eq!(r.voices(), 1, "상한이 없으면 2400/2^(67/12) = 50 표본에 끝남");
        r.run(100);
        assert_eq!(r.voices(), 0);
    });
}

#[test]
fn sf2_loop_and_release() {
    big_stack(|| {
        let data: Vec<i16> = (0..1000).map(|i| ((i * 37) % 2000) as i16 - 1000).collect();
        let mk = |modes: i32| {
            let mut s = tsample(data.clone());
            s.ls = 100;
            s.le = 900;
            leak(one_zone_sf2(s, vec![gn(54, modes), gn(38, -2400)]))
        };
        // 모드 0: 끝나면 사라짐, 모드 1: 계속, 모드 3: 누르는 동안만 루프
        let (m0, m1, m3) = (mk(0), mk(1), mk(3));
        assert!(!alive_after(m0, 60, 1100));
        assert!(alive_after(m1, 60, 10000));
        assert!(alive_after(m3, 60, 10000));
        for (sf, name) in [(m1, "m1"), (m3, "m3")] {
            let mut r = Rig::new(sf);
            r.on(60);
            r.run(3000);
            r.off(60);
            r.run(5000);
            // 릴리스 −2400 타임센트 = 0.25 초 = 12000 표본. 모드 3 은 놓으면 루프를 멈추고 표본 끝에서 끝남
            assert_eq!(r.voices(), if name == "m3" { 0 } else { 1 }, "{name}");
            r.run(10000);
            assert_eq!(r.voices(), 0, "{name}");
        }
        // 잘못된 루프(끝이 시작 앞, 표본 밖)는 루프 없음으로
        let mut s = tsample(data.clone());
        s.ls = 500;
        s.le = 400;
        assert!(!alive_after(leak(one_zone_sf2(s, vec![gn(54, 1)])), 60, 1100));
        let mut s = tsample(data.clone());
        s.ls = 100;
        s.le = 1000;
        assert!(alive_after(leak(one_zone_sf2(s, vec![gn(54, 1)])), 60, 1100), "루프 끝 = 표본 끝은 허용");
        let mut s = tsample(data.clone());
        s.ls = 100;
        s.le = 1000;
        assert!(!alive_after(leak(one_zone_sf2(s, vec![gn(54, 1), gn(3, 5)])), 60, 1100), "발생기로 루프 끝이 표본 밖이 되면 루프 없음");
        let mut s = tsample(data.clone());
        s.ls = 100;
        s.le = 900;
        assert!(!alive_after(leak(one_zone_sf2(s, vec![gn(54, 1), gn(2, -101)])), 60, 1100), "루프 시작이 표본 시작 앞이면 루프 없음");
        let mut s = tsample(data.clone());
        s.ls = 100;
        s.le = 101;
        assert!(!alive_after(leak(one_zone_sf2(s, vec![gn(54, 1)])), 60, 1100), "루프 길이 1 이하는 루프 없음");
        let mut s = tsample(data);
        s.ls = 100;
        s.le = 102;
        assert!(alive_after(leak(one_zone_sf2(s, vec![gn(54, 1)])), 60, 5000), "루프 길이 2 는 루프");
    });
}

#[test]
fn sf2_zone_selection_by_key_and_velocity() {
    big_stack(|| {
        let short = tsample(vec![3000; 600]);
        let long = tsample(vec![3000; 3000]);
        let sf = leak(build_sf2(
            &[TPreset { bank: 0, prog: 0, global: vec![], zones: vec![(vec![], 0)] }],
            &[TInst { global: vec![gn(56, 0)], zones: vec![(vec![gr(43, 0, 59)], 0), (vec![gr(43, 60, 127), gr(44, 0, 99)], 1), (vec![gr(43, 60, 127), gr(44, 100, 127)], 0)] }],
            &[short, long],
        ));
        assert!(!alive_after(sf, 50, 700));
        assert!(alive_after(sf, 50, 500));
        // 키 70, 세기 127 → 세 번째 구역(짧은 표본), 세기 90 → 두 번째 구역(긴 표본)
        let mut r = Rig::new(sf);
        r.on(70);
        r.run(700);
        assert_eq!(r.voices(), 0);
        let mut r = Rig::new(sf);
        r.m3(0x90, 70, 90);
        r.run(700);
        assert_eq!(r.voices(), 1);
        r.run(2500);
        assert_eq!(r.voices(), 0);
        // 프리셋 구역이 키 범위를 막으면 소리 없음
        let sf = leak(build_sf2(
            &[TPreset { bank: 0, prog: 0, global: vec![], zones: vec![(vec![gr(43, 0, 59)], 0)] }],
            &[TInst { global: vec![], zones: vec![(vec![], 0)] }],
            &[tsample(vec![3000; 600])],
        ));
        let mut r = Rig::new(sf);
        r.on(70);
        assert_eq!(r.voices(), 0);
        r.on(50);
        assert_eq!(r.voices(), 1);
    });
}

#[test]
fn sf2_preset_lookup_gs_bank_and_drums() {
    big_stack(|| {
        let z = |bank: u16, i: usize| TPreset { bank, prog: 0, global: vec![], zones: vec![(vec![], i)] };
        let insts: Vec<TInst> = (0..3).map(|i| TInst { global: vec![], zones: vec![(vec![gn(56, 0)], i)] }).collect();
        let sf = leak(build_sf2(&[z(0, 0), z(8, 1), z(128, 2)], &insts, &[tsample(vec![3000; 3000]), tsample(vec![3000; 600]), tsample(vec![3000; 1500])]));
        // GM 기계: 뱅크 9 는 없으니 뱅크 0 (긴 표본)
        let mut r = Rig::new(sf);
        r.cc(0, 0, 9);
        r.on(60);
        r.run(1000);
        assert_eq!(r.voices(), 1);
        r.run(2500);
        assert_eq!(r.voices(), 0);
        // GS 기계: 뱅크 9 → 윗 음색 8 (짧은 표본)
        let mut r = Rig::new(sf);
        r.g.set_sf(0, 0, true);
        r.g.set_mode(0, GmMode::Sf2);
        r.cc(0, 91, 0);
        r.cc(0, 0, 9);
        r.on(60);
        r.run(1000);
        assert_eq!(r.voices(), 0);
        // 프로그램이 없으면 같은 뱅크 프로그램 0 → 뱅크 0 프로그램 0
        let mut r = Rig::new(sf);
        r.prog(0, 33);
        r.on(60);
        r.run(1000);
        assert_eq!(r.voices(), 1);
        // 뱅크 8 을 정확히 고르면 (GM 기계도) 짧은 표본
        let mut r = Rig::new(sf);
        r.cc(0, 0, 8);
        r.on(60);
        r.run(1000);
        assert_eq!(r.voices(), 0);
        // 드럼 파트(채널 10)는 뱅크 128 (프로그램 없으면 0)
        let mut r = Rig::new(sf);
        r.prog(9, 17);
        r.m3(0x99, 40, 100);
        assert_eq!(r.voices(), 1);
        r.run(1400);
        assert_eq!(r.voices(), 1);
        r.run(300);
        assert_eq!(r.voices(), 0);
        // 뱅크 128 이 없는 글꼴: 드럼은 소리 없음, 보통 파트는 프로그램 0
        let sf2 = leak(one_zone_sf2(tsample(vec![3000; 600]), vec![]));
        let mut r = Rig::new(sf2);
        r.m3(0x99, 40, 100);
        assert_eq!(r.voices(), 0);
        r.m3(0x90, 40, 100);
        assert_eq!(r.voices(), 1);
    });
}

#[test]
fn sf2_generators_pan_attenuation_envelope() {
    big_stack(|| {
        let flat = || looped(10000, 400);
        // 좌우: −500 이면 오른쪽 0, +500 이면 왼쪽 0 (리버브·코러스 보내기 0)
        let mut r = Rig::new(leak(one_zone_sf2(flat(), lz(vec![gn(17, -500)]))));
        r.on(60);
        let (pl, pr) = r.run(500);
        assert!(pl > 1000 && pr == 0, "{pl} {pr}");
        let mut r = Rig::new(leak(one_zone_sf2(flat(), lz(vec![gn(17, 500)]))));
        r.on(60);
        let (pl, pr) = r.run(500);
        assert!(pr > 1000 && pl == 0, "{pl} {pr}");
        let mut r = Rig::new(leak(one_zone_sf2(flat(), lz(vec![]))));
        r.on(60);
        let (pl, pr) = r.run(500);
        assert!(pl > 1000 && (pl - pr).abs() <= 1, "가운데 {pl} {pr}");
        // 감쇠: 500 cB × 0.4 = 200 cB → ×0.1
        let mut r = Rig::new(leak(one_zone_sf2(flat(), lz(vec![gn(48, 500)]))));
        r.on(60);
        let (ql, _) = r.run(500);
        assert!((ql * 10 - pl).abs() < pl / 20, "{ql} {pl}");
        // 세기 발생기가 건반 세기를 덮어씀 (127 → 40: 크기가 작아짐)
        let mut r = Rig::new(leak(one_zone_sf2(flat(), lz(vec![gn(47, 40)]))));
        r.on(60);
        let (vl, _) = r.run(500);
        assert!(vl < pl / 5, "{vl} {pl}");
        // 디케이·서스테인: 빠르게 서스테인 200 cB 로 내려가 머묾 → ×0.1
        let mut r = Rig::new(leak(one_zone_sf2(flat(), lz(vec![gn(36, -4800), gn(37, 200)]))));
        r.on(60);
        let (p0, _) = r.run(48);
        r.run(6000);
        let (p2, _) = r.run(500);
        assert!(p0 > 1000, "{p0}");
        let ratio = p2 as f64 / pl as f64;
        assert!((0.08..0.125).contains(&ratio), "{p2} {pl} {ratio}");
        // 지연: 4800 표본 동안 조용
        let mut r = Rig::new(leak(one_zone_sf2(flat(), lz(vec![gn(33, -3986)]))));
        r.on(60);
        let (d0, _) = r.run(4700);
        assert_eq!(d0, 0);
        let (d1, _) = r.run(500);
        assert!(d1 > 1000, "{d1}");
        // 어택 0.1 초: 앞쪽은 작고 뒤로 갈수록 커짐
        let mut r = Rig::new(leak(one_zone_sf2(flat(), lz(vec![gn(34, -3986)]))));
        r.on(60);
        let (a0, _) = r.run(480);
        r.run(3800);
        let (a1, _) = r.run(500);
        assert!(a0 < a1 / 5 && a1 > 1000, "{a0} {a1}");
        // 어택 중에 놓으면 지금 크기에서 내려감 (소리가 갑자기 커지지 않음)
        let mut r = Rig::new(leak(one_zone_sf2(flat(), lz(vec![gn(34, 1200), gn(38, -1200)]))));
        r.on(60);
        r.run(2000);
        r.off(60);
        let (b0, _) = r.run(100);
        assert!(b0 < 1000, "{b0}");
        // 유지(hold) 시간 동안은 디케이가 시작되지 않음
        let mut r = Rig::new(leak(one_zone_sf2(flat(), lz(vec![gn(35, -3986), gn(36, -4800), gn(37, 600)]))));
        r.on(60);
        let (h0, _) = r.run(4700);
        r.run(8000);
        let (h2, _) = r.run(500);
        assert!(h0 > pl - pl / 10 && h2 < h0 / 20, "{h0} {h2}");
        // 배타 묶음 (하이햇 등): 같은 묶음의 새 음이 앞 음을 끊음
        let mut r = Rig::new(leak(one_zone_sf2(flat(), lz(vec![gn(57, 3)]))));
        r.on(60);
        r.run(200);
        r.on(61);
        r.run(200);
        assert_eq!(r.voices(), 1);
        let mut r = Rig::new(leak(one_zone_sf2(flat(), lz(vec![]))));
        r.on(60);
        r.run(200);
        r.on(61);
        r.run(200);
        assert_eq!(r.voices(), 2);
        // 같은 음을 다시 치면 앞의 것이 놓임 (릴리스 중이라 아직 2 개)
        let mut r = Rig::new(leak(one_zone_sf2(flat(), lz(vec![gn(38, 1200)]))));
        r.on(60);
        r.run(200);
        r.on(60);
        r.run(200);
        assert_eq!(r.voices(), 2);
        // 서스테인 페달: 놓아도 계속 → 페달 떼면 릴리스
        let mut r = Rig::new(leak(one_zone_sf2(flat(), lz(vec![gn(38, -4800)]))));
        r.cc(0, 64, 127);
        r.on(60);
        r.run(200);
        r.off(60);
        r.run(5000);
        assert_eq!(r.voices(), 1);
        r.cc(0, 64, 0);
        r.run(5000);
        assert_eq!(r.voices(), 0);
    });
}

#[test]
fn sf2_offsets_and_bad_sample_references() {
    big_stack(|| {
        // 시작·끝 오프셋 (표본 단위) 과 coarse (32768 단위)
        let sf = leak(one_zone_sf2(tsample(ramp(2400)), vec![gn(0, 1200)]));
        assert!(alive_after(sf, 60, 1100) && !alive_after(sf, 60, 1300));
        let sf = leak(one_zone_sf2(tsample(ramp(2400)), vec![gn(1, -1200)]));
        assert!(alive_after(sf, 60, 1100) && !alive_after(sf, 60, 1300));
        let sf = leak(one_zone_sf2(tsample(ramp(2400)), vec![gn(4, 1)]));
        let mut r = Rig::new(sf);
        r.on(60);
        assert_eq!(r.voices(), 0, "시작이 표본 밖");
        let sf = leak(one_zone_sf2(tsample(ramp(2400)), vec![gn(0, 2398)]));
        let mut r = Rig::new(sf);
        r.on(60);
        assert_eq!(r.voices(), 0, "시작 + 2 >= 끝");
        let sf = leak(one_zone_sf2(tsample(ramp(2400)), vec![gn(12, 1)]));
        assert!(alive_after(sf, 60, 2300), "끝이 표본 수로 잘림");
        // 롬 표본, 표본 번호·악기 번호가 범위 밖
        let mut s = tsample(ramp(2400));
        s.typ = 0x8001;
        let mut r = Rig::new(leak(one_zone_sf2(s, vec![])));
        r.on(60);
        assert_eq!(r.voices(), 0);
        let sf = build_sf2(&[TPreset { bank: 0, prog: 0, global: vec![], zones: vec![(vec![], 0)] }], &[TInst { global: vec![], zones: vec![(vec![], 5)] }], &[tsample(ramp(2400))]);
        let mut r = Rig::new(leak(sf));
        r.on(60);
        assert_eq!(r.voices(), 0);
        let sf = build_sf2(&[TPreset { bank: 0, prog: 0, global: vec![], zones: vec![(vec![], 7)] }], &[TInst { global: vec![], zones: vec![(vec![], 0)] }], &[tsample(ramp(2400))]);
        let mut r = Rig::new(leak(sf));
        r.on(60);
        assert_eq!(r.voices(), 0);
        // 프리셋 전역 구역은 모든 구역에 더해짐 (거친 조율 +12 → 한 옥타브 위)
        let sf = leak(build_sf2(&[TPreset { bank: 0, prog: 0, global: vec![gn(51, 12)], zones: vec![(vec![], 0)] }], &[TInst { global: vec![], zones: vec![(vec![], 0)] }], &[tsample(ramp(2400))]));
        assert!(alive_after(sf, 60, 1100) && !alive_after(sf, 60, 1300));
        // 프리셋 구역에서 더해질 때 악기 구역 값과 합쳐짐 (악기 +12, 프리셋 +12 → 두 옥타브 위)
        let sf = leak(build_sf2(&[TPreset { bank: 0, prog: 0, global: vec![], zones: vec![(vec![gn(51, 12)], 0)] }], &[TInst { global: vec![], zones: vec![(vec![gn(51, 12)], 0)] }], &[tsample(ramp(2400))]));
        assert!(alive_after(sf, 60, 500) && !alive_after(sf, 60, 700));
        // 악기 전역 구역도 (스케일 0)
        let sf = leak(build_sf2(&[TPreset { bank: 0, prog: 0, global: vec![], zones: vec![(vec![], 0)] }], &[TInst { global: vec![gn(56, 0)], zones: vec![(vec![], 0)] }], &[tsample(ramp(2400))]));
        assert!(alive_after(sf, 100, 2300) && !alive_after(sf, 100, 2450));
        // 구역이 하나도 없는 프리셋·악기는 소리 없음
        let sf = build_sf2(&[TPreset { bank: 0, prog: 0, global: vec![], zones: vec![] }], &[TInst { global: vec![], zones: vec![] }], &[tsample(vec![1; 100])]);
        assert_eq!(Gm5::new().load_sf2(0, leak(sf)), -1, "구역 없는 프리셋만 있으면 pbag 가 모자라 오류");
        let sf = build_sf2(&[TPreset { bank: 0, prog: 0, global: vec![], zones: vec![(vec![], 0)] }], &[TInst { global: vec![], zones: vec![] }], &[tsample(vec![1; 100])]);
        assert_eq!(Gm5::new().load_sf2(0, leak(sf)), -1, "구역 없는 악기만 있으면 ibag 가 모자라 오류");
    });
}

#[test]
fn sf2_gs_nrpn_filter_and_envelope() {
    big_stack(|| {
        // 나이퀴스트 소리 (+A, −A 번갈아) : 차단 주파수를 내리면 크게 줄어듦
        let nyq = || {
            let mut s = tsample((0..400).map(|i| if i & 1 == 0 { 12000 } else { -12000 }).collect());
            s.ls = 4;
            s.le = 396;
            s
        };
        let sf = leak(one_zone_sf2(nyq(), vec![gn(54, 1)]));
        let mut r = Rig::new(sf);
        r.on(60);
        r.run(300);
        let (open, _) = r.run(300);
        assert!(open > 3000, "{open}");
        let mut r = Rig::new(sf);
        r.nrpn(0, 0x20, 0); // 차단 −3840 센트
        r.on(60);
        r.run(300);
        let (closed, _) = r.run(300);
        assert!(closed * 5 < open, "{closed} {open}");
        // 울리는 중에 바꿔도 바로 먹음, 되돌리면 다시 열림
        let mut r = Rig::new(sf);
        r.on(60);
        r.run(300);
        r.nrpn(0, 0x20, 0);
        r.run(300);
        let (c2, _) = r.run(300);
        assert!(c2 * 5 < open, "{c2} {open}");
        r.nrpn(0, 0x20, 127);
        let (o2, _) = r.run(300);
        assert!(o2 > 3000, "{o2}");
        // 발생기 initialFilterFc 로도: 낮은 차단 센트 (4000 → 약 130 Hz)
        let sf = leak(one_zone_sf2(nyq(), vec![gn(54, 1), gn(8, 4000)]));
        let mut r = Rig::new(sf);
        r.on(60);
        r.run(300);
        let (low, _) = r.run(300);
        assert!(low * 20 < open, "{low} {open}");
        // 공명(Q): 차단 근처의 소리는 Q 를 높이면 커짐
        let mut s = tsample((0..400).map(|i| ((i as f64 * 0.35).sin() * 8000.0) as i16).collect());
        s.ls = 4;
        s.le = 396;
        let sf = leak(one_zone_sf2(s, vec![gn(54, 1), gn(8, 6000)]));
        let mut a = Rig::new(sf);
        a.on(60);
        a.run(800);
        let (qa, _) = a.run(800);
        let mut b = Rig::new(sf);
        b.nrpn(0, 0x21, 127);
        b.on(60);
        b.run(800);
        let (qb, _) = b.run(800);
        assert_ne!(qa, qb, "공명 값이 소리를 바꿈");
        // GS NRPN 어택: 127 이면 느리게 (앞쪽이 작음)
        let flat = || looped(10000, 400);
        let sf = leak(one_zone_sf2(flat(), lz(vec![gn(34, 0)])));
        let mut a = Rig::new(sf);
        a.on(60);
        let (slow, _) = a.run(200);
        let mut b = Rig::new(sf);
        b.nrpn(0, 0x63, 0);
        b.on(60);
        let (fast, _) = b.run(200);
        assert!(fast > slow * 5, "{slow} {fast}");
        // 릴리스 NRPN: 127 이면 놓은 뒤에도 오래 울림
        let sf = leak(one_zone_sf2(flat(), lz(vec![gn(38, -4800)])));
        let mut a = Rig::new(sf);
        a.on(60);
        a.run(300);
        a.off(60);
        a.run(4000);
        assert_eq!(a.voices(), 0);
        let mut b = Rig::new(sf);
        b.nrpn(0, 0x66, 127);
        b.on(60);
        b.run(300);
        b.off(60);
        b.run(4000);
        assert_eq!(b.voices(), 1);
        // 디케이 NRPN: 127 이면 서스테인으로 내려가는 데 오래 걸림
        let sf = leak(one_zone_sf2(flat(), lz(vec![gn(36, -4800), gn(37, 600)])));
        let mut a = Rig::new(sf);
        a.on(60);
        a.run(6000);
        let (da, _) = a.run(200);
        let mut b = Rig::new(sf);
        b.nrpn(0, 0x64, 127);
        b.on(60);
        b.run(6000);
        let (db, _) = b.run(200);
        assert!(db > da * 5, "{da} {db}");
        // GS SysEx 파트 설정 40 1x 32(차단) 도 같은 값을 바꿈
        let sf = leak(one_zone_sf2(nyq(), vec![gn(54, 1)]));
        let mut r = Rig::new(sf);
        r.g.set_sf(0, 0, true);
        r.g.set_mode(0, GmMode::Sf2);
        r.cc(0, 91, 0);
        for b in [0xF0u8, 0x41, 0x10, 0x42, 0x12, 0x40, 0x11, 0x32, 0, 0x33, 0xF7] {
            r.g.midi(0, b);
        }
        r.on(60);
        r.run(300);
        let (g0, _) = r.run(300);
        assert!(g0 * 5 < open, "{g0}");
    });
}

#[test]
fn sf2_drum_part_nrpn_level_pan_pitch() {
    big_stack(|| {
        let sf = leak(one_zone_sf2(looped(10000, 400), vec![]));
        let (mut a, mut b) = (Rig::new(sf), Rig::new(sf));
        a.drum_part2();
        b.drum_part2();
        assert_eq!(a.g.drums(0) & 2, 2);
        // 뱅크 128 이 없는 글꼴이라 드럼 파트는 소리가 없다 → 프리셋 128:0 을 가진 글꼴로
        let _ = (a, b);
        let z = |bank: u16| TPreset { bank, prog: 0, global: vec![], zones: vec![(vec![], 0)] };
        let sf = leak(build_sf2(&[z(0), z(128)], &[TInst { global: vec![], zones: vec![(vec![gn(54, 1)], 0)] }], &[looped(10000, 400)]));
        let (mut a, mut b, mut c) = (Rig::new(sf), Rig::new(sf), Rig::new(sf));
        for r in [&mut a, &mut b, &mut c] {
            r.drum_part2();
        }
        // 드럼 악기 레벨 NRPN 1A (건반 60) : 64 로 → 크기 (64/127)^2
        b.cc(1, 99, 0x1A);
        b.cc(1, 98, 60);
        b.cc(1, 6, 64);
        a.m3(0x91, 60, 127);
        b.m3(0x91, 60, 127);
        let (pa, _) = a.run(500);
        let (pb, _) = b.run(500);
        assert!(pa > 1000);
        let ratio = pb as f64 / pa as f64;
        assert!((0.23..0.29).contains(&ratio), "{pa} {pb} {ratio}");
        // 드럼 악기 좌우 NRPN 1C: 127 → 오른쪽이 더 큼
        c.cc(1, 99, 0x1C);
        c.cc(1, 98, 60);
        c.cc(1, 6, 127);
        c.m3(0x91, 60, 127);
        let (pl, pr) = c.run(500);
        assert!(pr > pl * 5, "{pl} {pr}");
        // 드럼 음높이 NRPN 18: +12 반음 → 짧아짐
        let mut s = tsample(ramp(2400));
        s.ls = 0;
        let sf = leak(build_sf2(&[z(0), z(128)], &[TInst { global: vec![], zones: vec![(vec![gn(56, 100)], 0)] }], &[s]));
        let mut d = Rig::new(sf);
        d.drum_part2();
        d.cc(1, 99, 0x18);
        d.cc(1, 98, 60);
        d.cc(1, 6, 76);
        d.m3(0x91, 60, 127);
        d.run(1250);
        assert_eq!(d.voices(), 0, "한 옥타브 위");
        let mut e = Rig::new(sf);
        e.drum_part2();
        e.m3(0x91, 60, 127);
        e.run(1250);
        assert_eq!(e.voices(), 1);
    });
}

// ---------------------------------------------------------------- 큰 파일 방식

static MEM_FONTS: Mutex<Vec<&'static [u8]>> = Mutex::new(Vec::new());

/// 메모리의 바이트열을 큰 파일 방식의 "파일"로 등록하고 읽기 함수 인자(ctx)를 돌려줌
fn mem_font(b: &'static [u8]) -> usize {
    let mut g = MEM_FONTS.lock().unwrap();
    g.push(b);
    g.len() - 1
}

fn rd_mem(ctx: usize, off: u32, buf: &mut [u8]) -> i32 {
    let f = MEM_FONTS.lock().unwrap()[ctx];
    if off as usize + buf.len() > f.len() {
        return -1;
    }
    buf.copy_from_slice(&f[off as usize..off as usize + buf.len()]);
    0
}

fn pool(n: usize) -> &'static mut [u8] {
    Box::leak(vec![0u8; n].into_boxed_slice())
}

fn pdta_len(b: &[u8]) -> usize {
    let mut o = 12usize;
    while o + 12 <= b.len() {
        let sz = u32::from_le_bytes([b[o + 4], b[o + 5], b[o + 6], b[o + 7]]) as usize;
        if &b[o..o + 4] == b"LIST" && &b[o + 8..o + 12] == b"pdta" {
            return sz;
        }
        o += 8 + sz + (sz & 1);
    }
    0
}

#[test]
fn sf2_stream_same_as_memory() {
    big_stack(|| {
        let data: Vec<i16> = (0..3000).map(|i| ((i * 13) % 4000) as i16 - 2000).collect();
        let mut s = tsample(data);
        s.ls = 100;
        s.le = 2900;
        let b = leak(one_zone_sf2(s, vec![gn(54, 1), gn(38, -2400)]));
        let ctx = mem_font(b);
        let mut a = Box::new(Gm5::new());
        let mut c = Box::new(Gm5::new());
        assert_eq!(a.load_sf2(0, b), 0);
        assert_eq!(c.load_sf2_stream(0, rd_mem, ctx, b.len() as u32, pool(pdta_len(b) + (1 << 20) + 4096)), 0);
        assert_eq!(c.sf2_presets(0), 1);
        let (mut l1, mut r1, mut l2, mut r2) = (vec![0; 777], vec![0; 777], vec![0; 777], vec![0; 777]);
        for g in [&mut a, &mut c] {
            g.set_mode(0, GmMode::Sf2);
            for x in [0x90u8, 50, 90, 0x90, 64, 120, 0x90, 70, 60] {
                g.midi(0, x);
            }
        }
        let mut sound = false;
        for k in 0..30 {
            if k == 10 {
                for g in [&mut a, &mut c] {
                    for x in [0x80u8, 50, 0, 0x80, 64, 0] {
                        g.midi(0, x);
                    }
                }
            }
            a.render(0, &mut l1, &mut r1);
            c.render(0, &mut l2, &mut r2);
            assert!(l1 == l2 && r1 == r2, "block {k}");
            assert_eq!(a.voices(0), c.voices(0));
            sound |= l1.iter().any(|&x| x != 0);
        }
        assert!(sound);
        // 풀이 pdta + 1 MiB 보다 작으면 -1, 파일 크기가 모자라거나 머리가 틀려도 -1
        let n = pdta_len(b);
        assert_eq!(a.load_sf2_stream(1, rd_mem, ctx, b.len() as u32, pool(n + (1 << 20) - 1)), -1);
        assert_eq!(a.sf2_presets(1), 0);
        assert_eq!(a.load_sf2_stream(1, rd_mem, ctx, 8, pool(n + (2 << 20))), -1);
        let cut = mem_font(leak(b[..b.len() - 3].to_vec()));
        assert_eq!(a.load_sf2_stream(1, rd_mem, cut, b.len() as u32 - 3, pool(n + (2 << 20))), -1, "pdta 가 파일 밖으로 나감");
        let bad = mem_font(leak(b"RIFF\x20\0\0\0WAVEfmt ".to_vec()));
        assert_eq!(a.load_sf2_stream(1, rd_mem, bad, 20, pool(n + (2 << 20))), -1);
        // 읽기 함수가 실패하면 -1
        fn rd_fail(_c: usize, _o: u32, _b: &mut [u8]) -> i32 {
            -1
        }
        assert_eq!(a.load_sf2_stream(1, rd_fail, 0, b.len() as u32, pool(n + (2 << 20))), -1);
        assert_eq!(a.sf2_presets(1), 0);
    });
}

/// 캐시가 모자라면 오래된 샘플을 밀어내고, 그 샘플을 쓰던 목소리(같은 칸을 쓰는 다른 인스턴스 것도)는 꺼진다.
#[test]
fn sf2_stream_eviction_kills_voices_of_all_instances() {
    big_stack(|| {
        // 표본 둘 (각 300000 표본 = 캐시 600016 바이트): 캐시 약 1 MiB 에는 하나만 들어감
        let mk = |v: i16| {
            let mut s = tsample(vec![v; 300_000]);
            s.ls = 100;
            s.le = 299_900;
            s
        };
        let sf = build_sf2(
            &[TPreset { bank: 0, prog: 0, global: vec![], zones: vec![(vec![], 0)] }, TPreset { bank: 0, prog: 1, global: vec![], zones: vec![(vec![], 1)] }],
            &[TInst { global: vec![], zones: vec![(vec![gn(54, 1)], 0)] }, TInst { global: vec![], zones: vec![(vec![gn(54, 1)], 1)] }],
            &[mk(1000), mk(2000)],
        );
        let b = leak(sf);
        let ctx = mem_font(b);
        let mut g = Box::new(Gm5::new());
        assert_eq!(g.load_sf2_stream(0, rd_mem, ctx, b.len() as u32, pool(pdta_len(b) + (1 << 20) + 16)), 0);
        for i in 0..3 {
            g.set_mode(i, GmMode::Sf2);
        }
        g.set_sf(2, 1, false); // 인스턴스 2 는 다른 칸 (비어 있음)
        // 음량 맞춤을 먼저 끝냄 (맞추는 동안의 시험음이 캐시를 밀어내므로)
        let (mut l, mut r) = (vec![0; 100], vec![0; 100]);
        for _ in 0..10 {
            g.render(0, &mut l, &mut r);
            g.render(1, &mut l, &mut r);
        }
        let play = |g: &mut Gm5, i: usize, prog: u8| {
            for x in [0xC0u8, prog, 0x90, 60, 100] {
                g.midi(i, x);
            }
        };
        play(&mut g, 0, 0);
        play(&mut g, 1, 0); // 같은 샘플 (캐시 적중)
        assert_eq!((g.voices(0), g.voices(1)), (1, 1));
        g.render(0, &mut l, &mut r);
        // 인스턴스 0 이 다른 샘플을 치면 앞 샘플이 밀려남 → 인스턴스 1 의 목소리도, 자기의 앞 목소리도 꺼진다
        play(&mut g, 0, 1);
        assert_eq!(g.voices(1), 0, "다른 인스턴스의 목소리");
        assert_eq!(g.voices(0), 1, "자기의 앞 목소리는 꺼지고 새 목소리만");
        let (mut a, mut b2) = (0i32, 0i32);
        for _ in 0..5 {
            g.render(0, &mut l, &mut r);
            a = a.max(l.iter().map(|x| x.abs()).max().unwrap());
        }
        for _ in 0..5 {
            g.render(1, &mut l, &mut r);
            b2 = b2.max(l.iter().map(|x| x.abs()).max().unwrap());
        }
        assert!(a > 0);
        assert_eq!(b2, 0);
        // 칸을 안 쓰는 인스턴스(FM) 는 영향 없음
        g.set_mode(2, GmMode::Fm);
        for x in [0x90u8, 60, 100] {
            g.midi(2, x);
        }
        play(&mut g, 0, 0);
        assert_eq!(g.voices(2), 1);
        // 메모리 방식은 둘 다 산다
        let mut m = Box::new(Gm5::new());
        assert_eq!(m.load_sf2(0, b), 0);
        for i in 0..2 {
            m.set_mode(i, GmMode::Sf2);
            play(&mut m, i, 0);
        }
        play(&mut m, 0, 1);
        assert_eq!((m.voices(0), m.voices(1)), (2, 1));
    });
}

// ---------------------------------------------------------------- 망가진 파일

/// 어떤 바이트열이어도 오류 코드(-1)나 정상 적재로 끝나고, 적재되면 쳐 보아도 멈추지 않는다
fn poke(b: &'static [u8], stream: bool) -> i32 {
    let mut g = Box::new(Gm5::new());
    let rc = if stream {
        let ctx = mem_font(b);
        g.load_sf2_stream(0, rd_mem, ctx, b.len() as u32, pool(pdta_len(b).min(1 << 20) + (1 << 20) + 64))
    } else {
        g.load_sf2(0, b)
    };
    if rc == 0 {
        assert!(g.sf2_presets(0) > 0);
        g.set_mode(0, GmMode::Sf2);
        g.set_sf(1, 0, true);
        g.set_mode(1, GmMode::Sf2);
        for i in 0..2 {
            for p in [0u8, 1, 7, 40] {
                for (st, key) in [(0x90u8, 60u8), (0x99, 38), (0x90, 0), (0x90, 127)] {
                    for x in [0xC0 | (st & 15), p, st, key, 100] {
                        g.midi(i, x);
                    }
                }
            }
        }
        let (mut l, mut r) = (vec![0; 700], vec![0; 700]);
        for _ in 0..6 {
            g.render(0, &mut l, &mut r);
            g.render(1, &mut l, &mut r);
        }
        for x in [0xB0u8, 123, 0, 0xB9, 123, 0] {
            g.midi(0, x);
            g.midi(1, x);
        }
        g.render(0, &mut l, &mut r);
    }
    rc
}

struct Xs(u64);
impl Xs {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn mutate(base: &[u8], lo: usize, hi: usize, x: &mut Xs) -> Vec<u8> {
    let mut v = base.to_vec();
    let kind = x.next() % 5;
    let k = 1 + (x.next() % 6) as usize;
    for _ in 0..k {
        let pos = lo + (x.next() as usize) % (hi - lo);
        match kind {
            0 => v[pos] = x.next() as u8,
            1 => v[pos] ^= 1 << (x.next() % 8),
            2 => {
                let w = [0u32, 0xFFFF_FFFF, 1, 0x7FFF_FFFF, 0x8000_0000, x.next() as u32][(x.next() % 6) as usize];
                let p4 = pos.min(v.len() - 4);
                v[p4..p4 + 4].copy_from_slice(&w.to_le_bytes());
            }
            3 => v[pos] = 0xFF,
            _ => v[pos] = 0,
        }
    }
    if x.next().is_multiple_of(4) {
        let cut = lo + (x.next() as usize) % (v.len() - lo);
        v.truncate(cut.max(1));
    }
    v
}

/// 작은 SF2 의 모든 길이로 자른 것과 수천 가지 변조 — 멈추지 않고 오류 코드만
#[test]
fn sf2_malformed_never_panics_tiny() {
    big_stack(|| {
        let base = build_sf2(
            &[
                TPreset { bank: 0, prog: 0, global: vec![gn(51, 0)], zones: vec![(vec![gr(43, 0, 127)], 0)] },
                TPreset { bank: 128, prog: 0, global: vec![], zones: vec![(vec![], 1)] },
            ],
            &[TInst { global: vec![gn(56, 100)], zones: vec![(vec![gn(54, 1), gn(8, 5000), gn(38, -2400)], 0), (vec![gn(57, 2)], 1)] }, TInst { global: vec![], zones: vec![(vec![], 1)] }],
            &[looped(7000, 800), tsample(vec![500; 300])],
        );
        let mut oks = 0;
        for cut in 0..=base.len() {
            let b = leak(base[..cut].to_vec());
            if poke(b, false) == 0 {
                oks += 1;
            }
        }
        assert_eq!(oks, 1, "온전한 파일만 올라감");
        assert_eq!(poke(leak(base.clone()), true), 0);
        for cut in (0..base.len()).step_by(97) {
            poke(leak(base[..cut].to_vec()), true);
        }
        let mut x = Xs(0x1234_5678_9ABC_DEF1);
        let mut loaded = 0;
        for it in 0..4000 {
            let m = leak(mutate(&base, 0, base.len(), &mut x));
            if poke(m, false) == 0 {
                loaded += 1;
            }
            if it % 100 == 0 {
                poke(m, true);
            }
        }
        assert!(loaded > 100, "변조해도 상당수는 올라가서 쳐 봄: {loaded}");
    });
}

/// 최상위 LIST `kind` 의 (시작, 전체 길이)
fn list_span(d: &[u8], kind: &[u8; 4]) -> (usize, usize) {
    let mut o = 12usize;
    while o + 12 <= d.len() {
        let sz = u32::from_le_bytes([d[o + 4], d[o + 5], d[o + 6], d[o + 7]]) as usize;
        if &d[o..o + 4] == b"LIST" && &d[o + 8..o + 12] == kind {
            return (o, 8 + sz + (sz & 1));
        }
        o += 8 + sz + (sz & 1);
    }
    panic!("no LIST");
}

/// 진짜 글꼴(TimGM6mb)의 pdta(악기 표)는 그대로, 표본은 앞 256 KiB 만 남긴 작은 판 (파일이 없으면 None)
fn reduced_real() -> Option<Vec<u8>> {
    let d = sf_file(0)?;
    let (io, il) = list_span(d, b"INFO");
    let (so, _) = list_span(d, b"sdta");
    let (po, pl) = list_span(d, b"pdta");
    let _ = so;
    let smpl_off = {
        // sdta LIST 머리 12 바이트 + smpl 덩어리 머리 8 바이트 (TimGM6mb 는 smpl 이 첫 덩어리)
        let (so, _) = list_span(d, b"sdta");
        assert_eq!(&d[so + 12..so + 16], b"smpl");
        so + 20
    };
    let mut body = b"sfbk".to_vec();
    body.extend_from_slice(&d[io..io + il]);
    body.extend(list(b"sdta", &chunk(b"smpl", &d[smpl_off..smpl_off + (256 << 10)])));
    body.extend_from_slice(&d[po..po + pl]);
    let mut out = b"RIFF".to_vec();
    put32(&mut out, body.len() as u32);
    out.extend(body);
    Some(out)
}

/// 진짜 글꼴(TimGM6mb)의 머리·pdta 를 변조 (파일이 없으면 건너뜀)
#[test]
fn sf2_malformed_never_panics_real() {
    big_stack(|| {
        let Some(d) = reduced_real() else {
            eprintln!("sf2_malformed_never_panics_real: skipped (TimGM6mb.sf2 not found)");
            return;
        };
        assert_eq!(poke(leak(d.clone()), false), 0);
        let (po, pl) = list_span(&d, b"pdta");
        let mut x = Xs(0xDEAD_BEEF_1357_9BDF);
        let mut loaded = 0;
        for it in 0..300 {
            let (lo, hi) = if it & 1 == 0 { (0, 140) } else { (po, po + pl) };
            let m = leak(mutate(&d, lo, hi, &mut x));
            if poke(m, false) == 0 {
                loaded += 1;
            }
        }
        assert!(loaded > 30, "{loaded}");
        for _ in 0..20 {
            let m = leak(mutate(&d, po, po + pl, &mut x));
            poke(m, true);
        }
        for cut in [0usize, 11, 12, 100, 5_000, 100_000, po - 1, po + 50, po + pl - 9, po + pl - 1] {
            poke(leak(d[..cut.min(d.len())].to_vec()), false);
        }
    });
}
