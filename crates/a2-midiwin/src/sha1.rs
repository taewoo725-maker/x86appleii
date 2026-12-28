// made in Kim.T.W. 수정일 : 2026-12-27


/// 소문자 16진 40자 (9.0.23 `sha1_hex`)
pub type Hex = [u8; 40];

fn rol(v: u32, n: u32) -> u32 {
    v.rotate_left(n)
}

fn block(h: &mut [u32; 5], p: &[u8]) {
    let mut w = [0u32; 80];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([p[4 * i], p[4 * i + 1], p[4 * i + 2], p[4 * i + 3]]);
    }
    for i in 16..80 {
        w[i] = rol(w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16], 1);
    }
    let [mut a, mut b, mut c, mut d, mut e] = *h;
    for (i, wi) in w.iter().enumerate() {
        let (f, k) = match i {
            0..=19 => ((b & c) | (!b & d), 0x5A82_7999u32),
            20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
            40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
            _ => (b ^ c ^ d, 0xCA62_C1D6),
        };
        let t = rol(a, 5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
        e = d;
        d = c;
        c = rol(b, 30);
        b = a;
        a = t;
    }
    h[0] = h[0].wrapping_add(a);
    h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c);
    h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e);
}

/// 데이터의 SHA-1 (소문자 16진 40자)
pub fn sha1_hex(data: &[u8]) -> Hex {
    let mut h = [0x6745_2301u32, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut i = 0;
    while i + 64 <= data.len() {
        block(&mut h, &data[i..i + 64]);
        i += 64;
    }
    let mut tail = [0u8; 128];
    let r = data.len() - i;
    tail[..r].copy_from_slice(&data[i..]);
    tail[r] = 0x80;
    let n = if r + 1 + 8 <= 64 { 64 } else { 128 };
    let bits = (data.len() as u64).wrapping_mul(8);
    for k in 0..8 {
        tail[n - 1 - k] = (bits >> (8 * k)) as u8;
    }
    block(&mut h, &tail[..64]);
    if n == 128 {
        block(&mut h, &tail[64..]);
    }
    const HX: &[u8; 16] = b"0123456789abcdef";
    let mut out = [0u8; 40];
    for k in 0..20 {
        let b = (h[k / 4] >> (24 - 8 * (k % 4))) as u8;
        out[2 * k] = HX[usize::from(b >> 4)];
        out[2 * k + 1] = HX[usize::from(b & 15)];
    }
    out
}

