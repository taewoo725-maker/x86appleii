// made in Kim.T.W. 수정일 : 2026-12-19
//! 9000(AC9260) 수신 보조: **A-MSDU 풀기 · 중복 걸러내기 · 수신 재정렬(리오더)**. 칩·버스에 손대지 않는 순수 계산이라 호스트에서 그대로 시험한다.
//!
//! 근거(리눅스 `mvm/rxmq.c`, 필드 위치·비트·순서 같은 사실만 보고 자체 코드로 만듦):
//! - 9000 하드웨어는 A-MSDU 를 **스스로 풀어** 서브프레임마다 MPDU 하나로 올리고(설명자 `MFLG2_AMSDU`·`amsdu_info` 의 번호/마지막 깃발),
//!   802.11 머리를 그대로 복사해 주므로 소프트웨어가 QoS 의 A-MSDU 비트를 지우고 주소 3·4 를 **바이트 뒤집어** 되돌린다 (`iwl_mvm_flip_address`).
//! - 같은 서브프레임 번호 규칙으로 중복 재전송을 거른다 (`iwl_mvm_is_dup`): 재시도 깃발 + 같은 순서번호 + 서브프레임 번호가 안 커졌으면 버림, 번호가 커졌으면 같은 PN 허용.
//! - 재정렬(`iwl_mvm_reorder`/`iwl_mvm_release_frames`): 설명자 `reorder_data` 의 BAID·SN·NSSN·OLD_SN. **그러나 이 사본의 `iwl_mvm_reorder` 는 9000 에서 맨 앞에서 `return false` 한다**
//!   (리눅스는 9000 에서 재정렬을 안 씀). 그래서 여기 재정렬은 지시에 따라 만들되 기본으로 꺼 두고(`Iwl9::reord_on`), 켜도 BAID 가 유효해야 돌아간다 (우리는 BA 세션을 열지 않으므로 BAID 는 늘 0x7f).
//!
//! 리눅스 사본에 **없어서 대조 못 한 것**: ① QoS 제어의 A-MSDU 비트(0x0080 의 낮은 바이트 bit 7, `IEEE80211_QOS_CTL_A_MSDU_PRESENT` 정의 파일 `linux/ieee80211.h` 가 없음 → 802.11 표준값) ②
//! 소프트웨어 풀기의 서브프레임 모양(DA 6 · SA 6 · 길이 2(큰 바이트 먼저) · 본문 · 4 바이트 맞춤 빈칸, 표준) ③ "서브프레임 DA 가 RFC1042 머리면 A-MSDU 통째로 버림"(FragAttacks, 기억).
//!
//! 소프트웨어 A-MSDU 는 서브프레임 하나라도 나쁘면 전체를 버린다(리눅스 방식).
//!
//! 단순화(리눅스와 다른 곳): 재정렬 저장소는 **하나뿐**(한 BAID 만, 다른 BAID 는 저장 중이면 건너뜀), 윈도우 64 이지만 **저장 칸은 16 개**(꽉 차면 가장 앞을 먼저 내보냄),
//! 서브프레임 하나가 칸보다 크면 저장 안 하고 바로 내보냄, 시간 초과(100 ms) 시 저장된 것을 순서대로 모두 내보냄(리눅스는 NSSN 알림·타이머). 할당 없음·고정 크기·한 번에 최대 64 걸음.

/// 설명자 안 위치 (리눅스 `iwl_rx_mpdu_desc`; 시험이 헤더 golden 과 대조)
pub const OFF_MFLG2: usize = 3;
pub const OFF_AMSDU_INFO: usize = 4;
pub const OFF_STATUS: usize = 12;
pub const OFF_REORDER: usize = 16;
pub const AMSDU_SUB_IDX_MASK: u8 = 0x7f;
pub const AMSDU_LAST: u8 = 0x80;
pub const MFLG2_AMSDU: u8 = 0x40;
pub const REORDER_NSSN_MASK: u32 = 0x0000_0fff;
pub const REORDER_SN_MASK: u32 = 0x00ff_f000;
pub const REORDER_SN_SHIFT: u32 = 12;
pub const REORDER_BAID_MASK: u32 = 0x7f00_0000;
pub const REORDER_BAID_SHIFT: u32 = 24;
pub const REORDER_OLD_SN: u32 = 0x8000_0000;
pub const INVALID_BAID: u8 = 0x7f;
pub const STATUS_DUPLICATE: u32 = 1 << 22;
/// QoS 제어 첫 바이트의 A-MSDU 있음 비트 (802.11 표준; 리눅스 사본엔 정의 없음)
pub const QOS_AMSDU: u8 = 0x80;

/// 설명자에서 뽑은 A-MSDU·재정렬 정보
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct RxMeta {
    pub hw_amsdu: bool,
    pub sub_idx: u8,
    pub last_sub: bool,
    pub status: u32,
    pub reorder: u32,
}

impl RxMeta {
    pub const fn baid(&self) -> u8 {
        ((self.reorder & REORDER_BAID_MASK) >> REORDER_BAID_SHIFT) as u8
    }
    pub const fn sn(&self) -> u16 {
        ((self.reorder & REORDER_SN_MASK) >> REORDER_SN_SHIFT) as u16
    }
    pub const fn nssn(&self) -> u16 {
        (self.reorder & REORDER_NSSN_MASK) as u16
    }
}

/// 설명자(앞 20 바이트 이상)에서 읽는다. 짧으면 아무 정보 없음(기본값)
pub fn parse_meta(d: &[u8]) -> RxMeta {
    if d.len() < OFF_REORDER + 4 {
        return RxMeta::default();
    }
    let u32at = |o: usize| u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]);
    RxMeta {
        hw_amsdu: d[OFF_MFLG2] & MFLG2_AMSDU != 0,
        sub_idx: d[OFF_AMSDU_INFO] & AMSDU_SUB_IDX_MASK,
        last_sub: d[OFF_AMSDU_INFO] & AMSDU_LAST != 0,
        status: u32at(OFF_STATUS),
        reorder: u32at(OFF_REORDER),
    }
}

// ------------------------------------------------------------------ 하드웨어가 푼 서브프레임의 머리 되돌리기
/// 6 바이트 주소를 거꾸로 (`iwl_mvm_flip_address`)
pub fn flip_addr(a: &mut [u8]) {
    if a.len() >= 6 {
        a[..6].reverse();
    }
}

/// 하드웨어가 푼 서브프레임 머리를 되돌린다: QoS 의 A-MSDU 비트 지우기, 주소 3 뒤집기, 4 주소 프레임이면 주소 4 도.
/// QoS 데이터가 아니거나 머리가 짧으면 `false` (리눅스는 경고만 하고 계속하지만 우리는 버린다).
pub fn fix_hw_amsdu_header(h: &mut [u8]) -> bool {
    if h.len() < 26 || h[0] & 0x88 != 0x88 {
        return false;
    }
    let a4 = h[1] & 3 == 3;
    let qc = if a4 { 30 } else { 24 };
    if h.len() < qc + 1 || (a4 && h.len() < 31) {
        return false;
    }
    h[qc] &= !QOS_AMSDU;
    flip_addr(&mut h[16..22]);
    if a4 {
        flip_addr(&mut h[24..30]);
    }
    true
}

// ------------------------------------------------------------------ 중복 걸러내기
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dup {
    /// 통과. `same_pn` = 앞 서브프레임과 같은 PN 을 허용해야 함
    Pass { same_pn: bool },
    Drop,
}

/// TID 0~7 + 비QoS(8) 마다 마지막 (순서 번호 필드, 서브프레임 번호). 처음엔 아무것도 본 적 없음.
pub struct DupFilter {
    seq: [u16; 9],
    sub: [u8; 9],
    seen: [bool; 9],
}

impl DupFilter {
    pub const fn new() -> Self {
        Self { seq: [0; 9], sub: [0; 9], seen: [false; 9] }
    }
    pub fn reset(&mut self) {
        *self = Self::new();
    }
    fn slot(tid: usize) -> Option<usize> {
        match tid {
            0..=7 => Some(tid),
            16 => Some(8), // `wpa::rx_tid` 가 비QoS 에 돌려주는 값
            _ => None,
        }
    }
    /// 검사만 한다(기억을 바꾸지 않음) — 복호가 성공한 뒤에 [`commit`](Self::commit) 해야 가짜 프레임이 기억을 못 건드린다.
    /// `tid` 8~15 는 리눅스처럼 버린다. 멀티캐스트·제어·널 프레임은 부르지 말 것(리눅스가 거르지 않음).
    pub fn check(&self, tid: usize, retry: bool, seq_ctrl: u16, sub_idx: u8, amsdu: bool) -> Dup {
        let Some(s) = Self::slot(tid) else { return Dup::Drop };
        if !self.seen[s] || self.seq[s] != seq_ctrl {
            return Dup::Pass { same_pn: false };
        }
        if retry && self.sub[s] >= sub_idx {
            return Dup::Drop;
        }
        Dup::Pass { same_pn: amsdu && sub_idx > self.sub[s] }
    }
    pub fn commit(&mut self, tid: usize, seq_ctrl: u16, sub_idx: u8) {
        if let Some(s) = Self::slot(tid) {
            self.seq[s] = seq_ctrl;
            self.sub[s] = sub_idx;
            self.seen[s] = true;
        }
    }
}

impl Default for DupFilter {
    fn default() -> Self {
        Self::new()
    }
}

// ------------------------------------------------------------------ 본문 → 이더넷 기록
/// 기록 한 개 = 길이(2, 작은 바이트 먼저) + 이더넷 프레임. 한 이더넷 프레임의 최대 크기(수신 큐 칸과 같음)
pub const ETH_MAX: usize = 1536;
/// 기록 덩이 최대: 입력 본문(≤ 2400)보다 기록이 커질 수 있는 일반 프레임(+8)을 담는다
pub const REC_BYTES: usize = 2432;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct RecOut {
    pub bytes: usize,
    pub frames: u16,
    /// 버린 서브프레임(또는 통째로 버린 프레임) 수
    pub bad: u16,
}

pub struct RecCtx<'a> {
    pub mac: &'a [u8; 6],
    /// 그룹주소(멀티캐스트) 프레임을 받는 중인가 (그룹 키를 받았음)
    pub bcq: bool,
    /// 키가 있는데 암호 안 걸린 프레임이면 EAPOL 만 허용
    pub eapol_only: bool,
    /// 하드웨어가 푼 서브프레임: DA(주소 1)는 내 주소거나 멀티캐스트(그룹 키 있을 때), SA 는 유니캐스트이고 내 주소가 아니어야 함
    pub hw_sub: bool,
}

fn ethertype_ok(t: [u8; 2]) -> bool {
    t == [0x08, 0x00] || t == [0x08, 0x06] || t == [0x88, 0x8E]
}

fn put_rec(out: &mut [u8], pos: &mut usize, da: &[u8], sa: &[u8], et: [u8; 2], body: &[u8]) -> bool {
    let n = 14 + body.len();
    if n > ETH_MAX || *pos + 2 + n > out.len() {
        return false;
    }
    let p = *pos;
    out[p..p + 2].copy_from_slice(&(n as u16).to_le_bytes());
    out[p + 2..p + 8].copy_from_slice(da);
    out[p + 8..p + 14].copy_from_slice(sa);
    out[p + 14..p + 16].copy_from_slice(&et);
    out[p + 16..p + 2 + n].copy_from_slice(body);
    *pos += 2 + n;
    true
}

/// 복호된 본문 `pl` 을 이더넷 기록으로 만든다. `hdr` = (필요하면 되돌린) 802.11 머리 — 주소 1 이 DA, 주소 3 이 SA (AP → 우리 방향).
/// `amsdu` 가 참이면 본문은 A-MSDU(표준 서브프레임 열), 아니면 LLC/SNAP 한 개. 어떤 입력에도 패닉·무한 반복 없음.
pub fn build_records(hdr: &[u8], pl: &[u8], amsdu: bool, ctx: &RecCtx, out: &mut [u8]) -> RecOut {
    let mut r = RecOut::default();
    if hdr.len() < 22 {
        r.bad = 1;
        return r;
    }
    let mut pos = 0usize;
    if !amsdu {
        let (da, sa) = (&hdr[4..10], &hdr[16..22]);
        let strict_ok = !ctx.hw_sub || ((da == ctx.mac || (da[0] & 1 != 0 && ctx.bcq)) && sa[0] & 1 == 0);
        let ok = strict_ok
            && pl.len() >= 8
            && pl[0] == 0xAA
            && pl[1] == 0xAA
            && pl[2] == 3
            && ethertype_ok([pl[6], pl[7]])
            && !(ctx.eapol_only && [pl[6], pl[7]] != [0x88, 0x8E])
            && sa != ctx.mac
            && put_rec(out, &mut pos, da, sa, [pl[6], pl[7]], &pl[8..]);
        if ok {
            r.frames = 1;
        } else {
            r.bad = 1;
        }
        r.bytes = pos;
        return r;
    }
    let mut at = 0usize;
    while pl.len() - at >= 14 {
        let da = &pl[at..at + 6];
        let sa = &pl[at + 6..at + 12];
        let len = usize::from(pl[at + 12]) << 8 | usize::from(pl[at + 13]);
        // FragAttacks: 서브프레임 DA 자리에 RFC1042(또는 bridge-tunnel) 머리가 오면 A-MSDU 통째로 버린다.
        // (리눅스는 길이 칸이 AARP·IPX 일 때 예외를 두지만, 길이가 그 값이면 서브프레임이 2400 바이트 한도를 넘어 어차피 '길이 밖'이라 우리는 예외가 없다)
        if da == [0xAA, 0xAA, 0x03, 0x00, 0x00, 0x00] || da == [0xAA, 0xAA, 0x03, 0x00, 0x00, 0xF8] {
            return RecOut { bytes: 0, frames: 0, bad: 1 };
        }
        // 길이가 프레임 밖이면 A-MSDU 전체를 버린다
        if len > pl.len() - at - 14 {
            return RecOut { bytes: 0, frames: 0, bad: 1 };
        }
        let sub = &pl[at + 14..at + 14 + len];
        let to_us = da == ctx.mac || (da[0] & 1 != 0 && ctx.bcq);
        let ok = to_us
            && sub.len() >= 8
            && sub[0] == 0xAA
            && sub[1] == 0xAA
            && sub[2] == 3
            && ethertype_ok([sub[6], sub[7]])
            && !(ctx.eapol_only && [sub[6], sub[7]] != [0x88, 0x8E])
            && sa[0] & 1 == 0
            && sa != ctx.mac
            && put_rec(out, &mut pos, da, sa, [sub[6], sub[7]], &sub[8..]);
        if !ok {
            // 서브프레임 하나라도 나쁘면 A-MSDU 전체를 버린다 (리눅스 방식: 나쁜 것을 건너뛰고 나머지를 믿지 않는다)
            return RecOut { bytes: 0, frames: 0, bad: 1 };
        }
        r.frames += 1;
        at = (at + 14 + len + 3) & !3; // 서브프레임은 4 바이트 맞춤 (마지막은 빈칸 없어도 됨)
        if at >= pl.len() {
            break;
        }
    }
    r.bytes = pos;
    r
}

/// 기록 덩이를 한 기록씩 나눠 준다 (모양이 어긋나면 거기서 멈춤)
pub struct Recs<'a>(pub &'a [u8]);

impl<'a> Iterator for Recs<'a> {
    type Item = &'a [u8];
    fn next(&mut self) -> Option<&'a [u8]> {
        if self.0.len() < 2 {
            return None;
        }
        let n = usize::from(u16::from_le_bytes([self.0[0], self.0[1]]));
        if self.0.len() < 2 + n {
            self.0 = &[];
            return None;
        }
        let r = &self.0[2..2 + n];
        self.0 = &self.0[2 + n..];
        Some(r)
    }
}

// ------------------------------------------------------------------ 수신 재정렬
pub const WIN: usize = 64;
pub const POOL: usize = 16;
pub const POOL_BYTES: usize = 1536;
pub const REORD_TIMEOUT_MS: u32 = 100;
const EMPTY: u8 = 0xFF;
/// 도착했지만 내보낼 기록이 없는 순서 번호 (구멍이 아님)
const NONE_BODY: u8 = 0xFE;

/// 12 비트 순서 번호가 `a < b` (리눅스 `ieee80211_sn_less`)
pub const fn sn_less(a: u16, b: u16) -> bool {
    (a.wrapping_sub(b) & 0xFFF) > 0x800
}

/// 내보내는 곳: 기록 덩이(하나 이상의 기록)를 받는다
pub trait Sink {
    fn deliver(&mut self, recs: &[u8]);
}

/// 프레임 하나의 순서 정보 (설명자 `reorder_data`·`status` 에서)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Seq {
    pub baid: u8,
    pub sn: u16,
    pub nssn: Option<u16>,
    pub old_sn: bool,
    pub dup: bool,
}

impl Seq {
    pub const fn new(baid: u8, sn: u16, nssn: Option<u16>, old_sn: bool, dup: bool) -> Self {
        Self { baid, sn, nssn, old_sn, dup }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Take {
    /// 바로 내보냄(순서대로 도착했거나 윈도우 앞이라)
    Delivered,
    /// 저장함 (나중에 내보냄)
    Stored,
    /// 중복·오래됨이라 버림
    Dropped,
    /// 재정렬 대상이 아님 — 호출한 쪽이 그냥 내보내야 함
    Bypass,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct ReordStats {
    pub delivered: u32,
    pub stored: u32,
    pub dropped: u32,
    pub bypass: u32,
    pub timeout_flush: u32,
    pub oversize: u32,
    pub pool_full: u32,
    pub slid: u32,
}

pub struct Reorder {
    valid: bool,
    owner: u8,
    head: u16,
    num: u8,
    t0: u32,
    slot: [u8; WIN],
    plen: [u16; POOL],
    used: u16,
    pool: [[u8; POOL_BYTES]; POOL],
    pub st: ReordStats,
}

impl Reorder {
    pub const fn new() -> Self {
        Self { valid: false, owner: 0, head: 0, num: 0, t0: 0, slot: [EMPTY; WIN], plen: [0; POOL], used: 0, pool: [[0; POOL_BYTES]; POOL], st: ReordStats { delivered: 0, stored: 0, dropped: 0, bypass: 0, timeout_flush: 0, oversize: 0, pool_full: 0, slid: 0 } }
    }
    pub fn reset(&mut self) {
        self.valid = false;
        self.num = 0;
        self.used = 0;
        self.slot = [EMPTY; WIN];
    }
    pub fn stored(&self) -> usize {
        usize::from(self.num)
    }
    pub fn head(&self) -> u16 {
        self.head
    }

    fn take_out(&mut self, sn: u16, now: u32, sink: &mut dyn Sink) {
        let i = usize::from(sn) % WIN;
        let s = self.slot[i];
        if s == EMPTY {
            return;
        }
        self.slot[i] = EMPTY;
        self.num = self.num.saturating_sub(1);
        if s != NONE_BODY {
            let p = usize::from(s);
            let n = usize::from(self.plen[p]);
            sink.deliver(&self.pool[p][..n]);
            self.used &= !(1 << p);
            self.st.delivered += 1;
        }
        self.t0 = now; // 앞으로 나아갔으니 시간 초과 시계를 다시
    }

    /// 머리를 `target` 앞까지 옮기며 저장된 것을 순서대로 내보낸다 (`iwl_mvm_release_frames`). 최대 `WIN` 걸음
    fn release_to(&mut self, target: u16, now: u32, sink: &mut dyn Sink) {
        let dist = usize::from(target.wrapping_sub(self.head) & 0xFFF);
        if dist == 0 || dist >= 0x800 {
            return;
        }
        for i in 0..dist.min(WIN) {
            self.take_out(self.head.wrapping_add(i as u16) & 0xFFF, now, sink);
        }
        self.head = target & 0xFFF;
    }

    fn release_run(&mut self, now: u32, sink: &mut dyn Sink) {
        let mut n = 0;
        while n < WIN && self.slot[usize::from(self.head) % WIN] != EMPTY {
            self.take_out(self.head, now, sink);
            self.head = (self.head + 1) & 0xFFF;
            n += 1;
        }
    }

    /// 프레임(기록 덩이 `recs`, 비어 있어도 됨 — 번호만 소비) 하나를 넣는다.
    /// `baid` 가 0x7f 면 [`Take::Bypass`]. `old_sn`·`dup` = 설명자의 BA_OLD_SN·DUPLICATE. `nssn` = 설명자의 다음 번호(없으면 `None`).
    pub fn input(&mut self, now: u32, q: Seq, recs: &[u8], sink: &mut dyn Sink) -> Take {
        let Seq { baid, sn, nssn, old_sn, dup } = q;
        if baid == INVALID_BAID {
            self.st.bypass += 1;
            return Take::Bypass;
        }
        if self.valid && self.owner != baid {
            if self.num > 0 {
                self.st.bypass += 1;
                return Take::Bypass; // 저장소는 하나뿐 — 다른 BAID 는 재정렬 안 함
            }
            self.valid = false;
        }
        let sn = sn & 0xFFF;
        if !self.valid {
            if old_sn {
                self.st.bypass += 1;
                return Take::Bypass;
            }
            self.valid = true;
            self.owner = baid;
            self.head = sn;
            self.num = 0;
            self.used = 0;
            self.slot = [EMPTY; WIN];
        }
        if dup || old_sn {
            self.st.dropped += 1;
            return Take::Dropped;
        }
        // 오래된 번호
        if sn_less(sn, self.head) {
            self.st.dropped += 1;
            return Take::Dropped;
        }
        // 윈도우 밖 앞쪽: 윈도우를 밀어 번호가 맨 끝 칸이 되게 (밀려난 것은 순서대로 내보냄)
        if usize::from(sn.wrapping_sub(self.head) & 0xFFF) >= WIN {
            let nh = (sn + 1).wrapping_sub(WIN as u16) & 0xFFF;
            self.release_to(nh, now, sink);
            self.st.slid += 1;
        }
        // 저장된 것이 없고 NSSN 보다 앞이면 바로 (`iwl_mvm_reorder`). NSSN 이 없으면 머리를 기준으로 (이 시점에 `sn` 은 머리 이상이라 해당 없음)
        let nssn = nssn.map_or(self.head, |n| n & 0xFFF);
        if self.num == 0 && sn_less(sn, nssn) {
            self.head = nssn;
            return self.direct(recs, sink);
        }
        if self.num == 0 && sn == self.head {
            self.head = (self.head + 1) & 0xFFF;
            return self.direct(recs, sink);
        }
        let i = usize::from(sn) % WIN;
        if self.slot[i] != EMPTY {
            self.st.dropped += 1;
            return Take::Dropped; // 이미 그 번호가 저장됨
        }
        if recs.is_empty() {
            self.slot[i] = NONE_BODY;
        } else if recs.len() > POOL_BYTES {
            // 칸보다 큼: 앞의 것을 먼저 비우고 바로 내보낸다 (순서 약간 어긋남을 감수)
            self.st.oversize += 1;
            self.release_to(sn, now, sink);
            self.head = (sn + 1) & 0xFFF;
            return self.direct(recs, sink);
        } else {
            if self.used == u16::MAX {
                // 저장 칸이 꽉 참: 가장 앞 저장 번호까지 내보내 한 칸 이상 비운다
                self.st.pool_full += 1;
                let mut k = 0;
                while k < WIN && self.slot[usize::from(self.head.wrapping_add(k as u16) & 0xFFF) % WIN] == EMPTY {
                    k += 1;
                }
                self.release_to(self.head.wrapping_add(k as u16 + 1) & 0xFFF, now, sink);
                if sn_less(sn, self.head) {
                    return self.direct(recs, sink); // 머리가 우리 번호를 지나갔다
                }
            }
            let p = (0..POOL).find(|&p| self.used & (1 << p) == 0).unwrap_or(0);
            self.used |= 1 << p;
            self.pool[p][..recs.len()].copy_from_slice(recs);
            self.plen[p] = recs.len() as u16;
            self.slot[i] = p as u8;
        }
        if self.num == 0 {
            self.t0 = now;
        }
        self.num += 1;
        self.st.stored += 1;
        self.release_run(now, sink);
        self.release_to(nssn, now, sink);
        // NSSN 으로 머리가 건너뛴 자리에 연속된 것이 있으면 바로 (구멍이 없으므로 기다릴 이유가 없다 — 리눅스는 다음 입력까지 둔다)
        self.release_run(now, sink);
        if self.slot[i] == EMPTY { Take::Delivered } else { Take::Stored }
    }

    fn direct(&mut self, recs: &[u8], sink: &mut dyn Sink) -> Take {
        if !recs.is_empty() {
            sink.deliver(recs);
        }
        self.st.delivered += 1;
        Take::Delivered
    }

    /// 시간 초과 시 저장된 것을 순서대로 모두 내보내고 머리를 그 뒤로 (구멍 때문에 영영 막히지 않게)
    pub fn tick(&mut self, now: u32, sink: &mut dyn Sink) {
        if !self.valid || self.num == 0 || now.wrapping_sub(self.t0) < REORD_TIMEOUT_MS {
            return;
        }
        self.st.timeout_flush += 1;
        let mut last = None;
        for i in 0..WIN {
            let sn = self.head.wrapping_add(i as u16) & 0xFFF;
            if self.slot[usize::from(sn) % WIN] != EMPTY {
                self.take_out(sn, now, sink);
                last = Some(sn);
            }
        }
        if let Some(l) = last {
            self.head = (l + 1) & 0xFFF;
        }
        self.num = 0;
    }
}

impl Default for Reorder {
    fn default() -> Self {
        Self::new()
    }
}
