//! ECgFp5, the curve Lighter's keys are on (Pornin's y^2 = x(x^2 + 2x + 263z)
//! over GF(p^5), with its complete (x, z, u, t) formulas), its scalars modulo
//! the group's order n, and the Schnorr signature Lighter signs with.

use super::field::{Fp5, ONE5, ZERO5, add5, double5, inv5, mul5, square5, sub5};
use super::poseidon::hash_to_fp5;

/// A scalar: five little-endian 64-bit limbs, below n.
pub(super) type Scalar = [u64; 5];

const N: Scalar = [0xE80F_D996_948B_FFE1, 0xE888_5C39_D724_A09C, 0x7FFF_FFE6_CFB8_0639, 0x7FFF_FFF1_0000_0016, 0x7FFF_FFFD_8000_0007];
/// -1/n mod 2^64.
const N0I: u64 = 0xD78B_EF72_057B_7BDF;
/// 2^640 mod n.
const R2: Scalar = [0xA010_01DC_E33D_C739, 0x6C32_28D3_3F62_ACCF, 0xD1D7_96CC_91CF_8525, 0xAADF_FF5D_1574_C1D8, 0x4ACA_13B2_8CA2_51F5];

fn add_inner(a: &Scalar, b: &Scalar) -> Scalar {
    let mut r = [0u64; 5];
    let mut c = 0u128;
    for i in 0..5 {
        let z = a[i] as u128 + b[i] as u128 + c;
        r[i] = z as u64;
        c = z >> 64;
    }
    r
}

/// a - b, and whether it went below zero.
fn sub_inner(a: &Scalar, b: &Scalar) -> (Scalar, bool) {
    let mut r = [0u64; 5];
    let mut borrow = false;
    for i in 0..5 {
        let (d, b1) = a[i].overflowing_sub(b[i]);
        let (d, b2) = d.overflowing_sub(borrow as u64);
        r[i] = d;
        borrow = b1 | b2;
    }
    (r, borrow)
}

/// A 320-bit number mod n: it is below 3n, so two subtractions at most.
pub(super) fn scalar_reduce(mut s: Scalar) -> Scalar {
    for _ in 0..2 {
        let (r, below) = sub_inner(&s, &N);
        if !below {
            s = r;
        }
    }
    s
}

#[cfg(test)]
pub(super) fn is_canonical(s: &Scalar) -> bool {
    sub_inner(s, &N).1
}

fn scalar_sub(a: &Scalar, b: &Scalar) -> Scalar {
    let (r, below) = sub_inner(a, b);
    if below { add_inner(&r, &N) } else { r }
}

/// a·b/2^320 mod n (Montgomery), as Lighter's `MontyMul`.
fn monty(a: &Scalar, b: &Scalar) -> Scalar {
    let mut r = [0u64; 5];
    for &m in b {
        let f = a[0].wrapping_mul(m).wrapping_add(r[0]).wrapping_mul(N0I);
        let (mut c1, mut c2) = (0u64, 0u64);
        for j in 0..5 {
            let z = a[j] as u128 * m as u128 + r[j] as u128 + c1 as u128;
            c1 = (z >> 64) as u64;
            let z = f as u128 * N[j] as u128 + (z as u64) as u128 + c2 as u128;
            c2 = (z >> 64) as u64;
            if j > 0 {
                r[j - 1] = z as u64;
            }
        }
        r[4] = c1.wrapping_add(c2);
    }
    let (r2, below) = sub_inner(&r, &N);
    if below { r } else { r2 }
}

fn scalar_mul(a: &Scalar, b: &Scalar) -> Scalar {
    monty(&monty(a, &R2), b)
}

/// Forty little-endian bytes as a scalar, reduced mod n.
pub(super) fn scalar_from_bytes(b: &[u8; 40]) -> Scalar {
    let mut s = [0u64; 5];
    for i in 0..5 {
        s[i] = u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap());
    }
    scalar_reduce(s)
}

pub(super) fn scalar_to_bytes(s: &Scalar) -> [u8; 40] {
    let mut out = [0u8; 40];
    for i in 0..5 {
        out[i * 8..i * 8 + 8].copy_from_slice(&s[i].to_le_bytes());
    }
    out
}

/// A scalar from 80 random bytes: the first forty below 2^319 if that is below n
/// (it nearly always is), else the next forty, else the first reduced. Uniform but
/// for chances of 2^-31 and less.
pub(super) fn scalar_from_random(r: &[u8; 80]) -> Scalar {
    for half in r.chunks_exact(40) {
        let mut b: [u8; 40] = half.try_into().unwrap();
        b[39] &= 0x7f;
        let s = scalar_from_bytes(&b);
        if scalar_to_bytes(&s) == b {
            return s;
        }
    }
    scalar_from_bytes(r[..40].try_into().unwrap())
}

#[derive(Clone, Copy)]
struct Point {
    x: Fp5,
    z: Fp5,
    u: Fp5,
    t: Fp5,
}

const NEUTRAL: Point = Point { x: ZERO5, z: ONE5, u: ZERO5, t: ONE5 };
const GENERATOR: Point = Point {
    x: [12883135586176881569, 4356519642755055268, 5248930565894896907, 2165973894480315022, 2448410071095648785],
    z: ONE5,
    u: ONE5,
    t: [4, 0, 0, 0, 0],
};
const B: Fp5 = [0, 263, 0, 0, 0];
const B2: Fp5 = [0, 2 * 263, 0, 0, 0];
const B4: Fp5 = [0, 4 * 263, 0, 0, 0];
const FOUR: Fp5 = [4, 0, 0, 0, 0];

impl Point {
    fn add(&self, q: &Point) -> Point {
        let t1 = mul5(&self.x, &q.x);
        let t2 = mul5(&self.z, &q.z);
        let t3 = mul5(&self.u, &q.u);
        let t4 = mul5(&self.t, &q.t);
        let t5 = sub5(&mul5(&add5(&self.x, &self.z), &add5(&q.x, &q.z)), &add5(&t1, &t2));
        let t6 = sub5(&mul5(&add5(&self.u, &self.t), &add5(&q.u, &q.t)), &add5(&t3, &t4));
        let t7 = add5(&t1, &mul5(&t2, &B));
        let t8 = mul5(&t4, &t7);
        let t9 = mul5(&t3, &add5(&mul5(&t5, &B2), &double5(&t7)));
        let t10 = mul5(&add5(&t4, &double5(&t3)), &add5(&t5, &t7));
        Point {
            x: mul5(&sub5(&t10, &t8), &B),
            z: sub5(&t8, &t9),
            u: mul5(&t6, &sub5(&mul5(&t2, &B), &t1)),
            t: add5(&t8, &t9),
        }
    }

    fn double(&self) -> Point {
        let t1 = mul5(&self.z, &self.t);
        let t2 = mul5(&t1, &self.t);
        let x1 = square5(&t2);
        let z1 = mul5(&t1, &self.u);
        let t3 = square5(&self.u);
        let w1 = sub5(&t2, &mul5(&t3, &double5(&add5(&self.x, &self.z))));
        let t4 = square5(&z1);
        let z = square5(&w1);
        Point {
            x: mul5(&t4, &B4),
            z,
            u: sub5(&square5(&add5(&w1, &z1)), &add5(&t4, &z)),
            t: sub5(&double5(&x1), &add5(&mul5(&t4, &FOUR), &z)),
        }
    }

    /// The point's one-element encoding, w = t/u (0 for the neutral point).
    fn encode(&self) -> Fp5 {
        mul5(&self.t, &inv5(&self.u))
    }
}

/// Selects without branching on the secret index: every entry is read.
fn pick(table: &[Point; 16], i: u64) -> Point {
    let mut out = NEUTRAL;
    for (j, p) in table.iter().enumerate() {
        let mask = 0u64.wrapping_sub((j as u64 == i) as u64);
        for (o, s) in [(&mut out.x, &p.x), (&mut out.z, &p.z), (&mut out.u, &p.u), (&mut out.t, &p.t)] {
            for k in 0..5 {
                o[k] ^= mask & (o[k] ^ s[k]);
            }
        }
    }
    out
}

/// s·G, four bits at a time from the top.
fn mul_generator(s: &Scalar) -> Point {
    let mut table = [NEUTRAL; 16];
    for i in 1..16 {
        table[i] = table[i - 1].add(&GENERATOR);
    }
    let mut acc = NEUTRAL;
    for i in (0..80).rev() {
        acc = acc.double().double().double().double();
        acc = acc.add(&pick(&table, (s[i / 16] >> ((i % 16) * 4)) & 0xf));
    }
    acc
}

/// A private key's public key: the encoding of sk·G.
pub(super) fn public_key(sk: &Scalar) -> Fp5 {
    mul_generator(sk).encode()
}

/// A 320-bit number made of an element's five canonical limbs, mod n.
fn scalar_from_fp5(e: &Fp5) -> Scalar {
    scalar_reduce(*e)
}

/// Lighter's Schnorr signature of a hashed message with the nonce `k`: r = k·G
/// encoded, e = Poseidon2(r, message) as a scalar, s = k - e·sk; 80 bytes, s then e.
pub(super) fn sign(msg: &Fp5, sk: &Scalar, k: &Scalar) -> [u8; 80] {
    let r = public_key(k);
    let mut pre = [0u64; 10];
    pre[..5].copy_from_slice(&r);
    pre[5..].copy_from_slice(msg);
    let e = scalar_from_fp5(&hash_to_fp5(&pre));
    let s = scalar_sub(k, &scalar_mul(&e, sk));
    let mut out = [0u8; 80];
    out[..40].copy_from_slice(&scalar_to_bytes(&s));
    out[40..].copy_from_slice(&scalar_to_bytes(&e));
    out
}
