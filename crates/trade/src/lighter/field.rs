//! The Goldilocks field, integers modulo p = 2^64 - 2^32 + 1, and its degree-5
//! extension GF(p^5) = GF(p)[x] / (x^5 - 3), the field Lighter's curve lives in.
//!
//! Every value here is kept canonical (below p). Lighter's Go library lets limbs
//! run past p and reduces them late; the results are the same numbers mod p,
//! which is all a hash or a point is made of.

pub(super) const P: u64 = 0xffff_ffff_0000_0001;
/// 2^64 mod p.
const EPS: u64 = 0xffff_ffff;

/// A u64 as a field element: Go hands a negative int64 in as its two's complement.
pub(super) fn reduce(x: u64) -> u64 {
    if x >= P { x - P } else { x }
}

pub(super) fn add(a: u64, b: u64) -> u64 {
    let (s, c) = a.overflowing_add(b);
    // a + b - 2^64 + (2^64 mod p): cannot overflow, both being below p.
    let s = if c { s.wrapping_add(EPS) } else { s };
    reduce(s)
}

pub(super) fn sub(a: u64, b: u64) -> u64 {
    let (d, borrow) = a.overflowing_sub(b);
    if borrow { d.wrapping_sub(EPS) } else { d }
}

pub(super) fn mul(a: u64, b: u64) -> u64 {
    let x = a as u128 * b as u128;
    let (lo, hi) = (x as u64, (x >> 64) as u64);
    let (hh, hl) = (hi >> 32, hi & EPS);
    // x = lo + hl·2^64 + hh·2^96, and 2^96 ≡ -1, 2^64 ≡ 2^32 - 1.
    let (t0, borrow) = lo.overflowing_sub(hh);
    let t0 = if borrow { t0.wrapping_sub(EPS) } else { t0 };
    let (r, c) = t0.overflowing_add(hl * EPS);
    reduce(if c { r.wrapping_add(EPS) } else { r })
}

pub(super) fn pow(mut a: u64, mut e: u64) -> u64 {
    let mut r = 1;
    while e > 0 {
        if e & 1 == 1 {
            r = mul(r, a);
        }
        a = mul(a, a);
        e >>= 1;
    }
    r
}

/// 1/a, or 0 for 0.
pub(super) fn inv(a: u64) -> u64 {
    pow(a, P - 2)
}

/// An element of GF(p^5): a0 + a1·x + … + a4·x^4.
pub(super) type Fp5 = [u64; 5];

pub(super) const ZERO5: Fp5 = [0; 5];
pub(super) const ONE5: Fp5 = [1, 0, 0, 0, 0];
const W: u64 = 3;
/// A primitive fifth root of unity: x^p = ROOT·x, the Frobenius map's step.
const ROOT: u64 = 1_041_288_259_238_279_555;

pub(super) fn add5(a: &Fp5, b: &Fp5) -> Fp5 {
    [add(a[0], b[0]), add(a[1], b[1]), add(a[2], b[2]), add(a[3], b[3]), add(a[4], b[4])]
}

pub(super) fn sub5(a: &Fp5, b: &Fp5) -> Fp5 {
    [sub(a[0], b[0]), sub(a[1], b[1]), sub(a[2], b[2]), sub(a[3], b[3]), sub(a[4], b[4])]
}

pub(super) fn double5(a: &Fp5) -> Fp5 {
    add5(a, a)
}

/// Each limb times a base-field number.
pub(super) fn scale5(a: &Fp5, k: u64) -> Fp5 {
    [mul(a[0], k), mul(a[1], k), mul(a[2], k), mul(a[3], k), mul(a[4], k)]
}

/// A sum of products in 128 bits and how many times it overflowed, reduced once:
/// 2^128 ≡ -2^32 (mod p).
fn reduce_wide(x: u128, carries: u64) -> u64 {
    let (lo, hi) = (x as u64, (x >> 64) as u64);
    let (hh, hl) = (hi >> 32, hi & EPS);
    let (t0, borrow) = lo.overflowing_sub(hh);
    let t0 = if borrow { t0.wrapping_sub(EPS) } else { t0 };
    let (r, c) = t0.overflowing_add(hl * EPS);
    let r = reduce(if c { r.wrapping_add(EPS) } else { r });
    sub(r, mul(carries, 1 << 32))
}

pub(super) fn mul5(a: &Fp5, b: &Fp5) -> Fp5 {
    // Schoolbook, with x^5 = 3 folding the high half back: c_k = Σ_{i+j=k} a_i·b_j + 3·Σ_{i+j=k+5} a_i·b_j.
    // Each sum is kept in 128 bits with its overflows counted, and reduced once.
    let mut out = [0u64; 5];
    for k in 0..5 {
        let (mut low, mut lc, mut high, mut hc) = (0u128, 0u64, 0u128, 0u64);
        for i in 0..5 {
            if i <= k {
                let (s, o) = low.overflowing_add(a[i] as u128 * b[k - i] as u128);
                low = s;
                lc += o as u64;
            } else {
                let (s, o) = high.overflowing_add(a[i] as u128 * b[k + 5 - i] as u128);
                high = s;
                hc += o as u64;
            }
        }
        let h = reduce_wide(high, hc);
        out[k] = add(reduce_wide(low, lc), add(h, add(h, h)));
    }
    out
}

pub(super) fn square5(a: &Fp5) -> Fp5 {
    mul5(a, a)
}

/// x^(p^count), the Frobenius map applied `count` times.
fn frobenius(x: &Fp5, count: u32) -> Fp5 {
    let z0 = pow(ROOT, count as u64);
    let mut z = 1;
    let mut out = [0u64; 5];
    for i in 0..5 {
        out[i] = mul(x[i], z);
        z = mul(z, z0);
    }
    out
}

/// 1/a, or 0 for 0: the norm down to GF(p) through the Frobenius map, one base-field inverse.
pub(super) fn inv5(a: &Fp5) -> Fp5 {
    if *a == ZERO5 {
        return ZERO5;
    }
    let d = frobenius(a, 1);
    let e = mul5(&d, &frobenius(&d, 1));
    let f = mul5(&e, &frobenius(&e, 2));
    // a·f lies in GF(p): only its constant term is needed.
    let g = add(mul(a[0], f[0]), mul(W, add(add(mul(a[1], f[4]), mul(a[2], f[3])), add(mul(a[3], f[2]), mul(a[4], f[1])))));
    scale5(&f, inv(g))
}

/// Forty bytes, five little-endian limbs, as Lighter writes an element (each canonical).
pub(super) fn to_bytes5(a: &Fp5) -> [u8; 40] {
    let mut out = [0u8; 40];
    for i in 0..5 {
        out[i * 8..i * 8 + 8].copy_from_slice(&a[i].to_le_bytes());
    }
    out
}

/// Forty bytes as an element, each limb taken mod p (Lighter takes them as they are).
pub(super) fn from_bytes5(b: &[u8; 40]) -> Fp5 {
    let mut out = [0u64; 5];
    for i in 0..5 {
        out[i] = reduce(u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap()));
    }
    out
}
