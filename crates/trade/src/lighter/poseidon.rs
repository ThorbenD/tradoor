//! Poseidon2 over Goldilocks (width 12, rate 8, 8 full and 22 partial rounds,
//! x^7), the hash Lighter signs: a sponge that overwrites the rate with each
//! eight inputs and has no padding.

use super::field::{Fp5, add, mul, reduce};
use super::poseidon_consts::{DIAG, EXTERNAL, INTERNAL};

const WIDTH: usize = 12;
const RATE: usize = 8;

fn sbox(x: u64) -> u64 {
    let x2 = mul(x, x);
    let x3 = mul(x2, x);
    mul(mul(x3, x3), x)
}

/// The external layer: M4 on each four, then each column's sum added in.
fn external(s: &mut [u64; WIDTH]) {
    for c in s.chunks_exact_mut(4) {
        let t0 = add(c[0], c[1]);
        let t1 = add(c[2], c[3]);
        let t2 = add(t0, t1);
        let t3 = add(t2, c[1]);
        let t4 = add(t2, c[3]);
        let t5 = add(c[0], c[0]);
        let t6 = add(c[2], c[2]);
        c[0] = add(t3, t0);
        c[1] = add(t6, t3);
        c[2] = add(t1, t4);
        c[3] = add(t5, t4);
    }
    let mut sums = [0u64; 4];
    for (i, x) in s.iter().enumerate() {
        sums[i % 4] = add(sums[i % 4], *x);
    }
    for (i, x) in s.iter_mut().enumerate() {
        *x = add(*x, sums[i % 4]);
    }
}

/// The internal layer: each element times its diagonal entry, plus the sum of all.
fn internal(s: &mut [u64; WIDTH]) {
    let sum = s.iter().fold(0, |a, x| add(a, *x));
    for (x, d) in s.iter_mut().zip(DIAG) {
        *x = add(mul(*x, d), sum);
    }
}

fn full_rounds(s: &mut [u64; WIDTH], rounds: &[[u64; WIDTH]]) {
    for rc in rounds {
        for (x, c) in s.iter_mut().zip(rc) {
            *x = sbox(add(*x, *c));
        }
        external(s);
    }
}

pub(super) fn permute(s: &mut [u64; WIDTH]) {
    external(s);
    full_rounds(s, &EXTERNAL[..4]);
    for c in INTERNAL {
        s[0] = sbox(add(s[0], c));
        internal(s);
    }
    full_rounds(s, &EXTERNAL[4..]);
}

/// `N` outputs of the inputs (taken mod p), as Lighter's `HashNToMNoPad`.
fn hash<const N: usize>(input: &[u64]) -> [u64; N] {
    let mut s = [0u64; WIDTH];
    for chunk in input.chunks(RATE) {
        for (x, v) in s.iter_mut().zip(chunk) {
            *x = reduce(*v);
        }
        permute(&mut s);
    }
    let mut out = [0u64; N];
    let mut i = 0;
    loop {
        for x in &s[..RATE] {
            out[i] = *x;
            i += 1;
            if i == N {
                return out;
            }
        }
        permute(&mut s);
    }
}

/// A hash as an element of GF(p^5): what a transaction's fields are signed as.
pub(super) fn hash_to_fp5(input: &[u64]) -> Fp5 {
    hash::<5>(input)
}

/// A four-element hash, as a grouped order's legs are hashed.
pub(super) fn hash_four(input: &[u64]) -> [u64; 4] {
    hash::<4>(input)
}

/// Two four-element hashes into one.
pub(super) fn two_to_one(a: &[u64; 4], b: &[u64; 4]) -> [u64; 4] {
    hash_four(&[a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]])
}
