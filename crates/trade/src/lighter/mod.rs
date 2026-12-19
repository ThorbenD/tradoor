//! Lighter's signing, in Rust: what tradoor's order system signs on Lighter and
//! nothing more. Ported from Lighter's own Go library (elliottech/lighter-go and
//! poseidon_crypto, Apache-2.0), which it is checked against byte for byte: the
//! vectors in `vectors.json` were written by that library.
//!
//! A key is a scalar of the curve ECgFp5; a transaction's fields are hashed with
//! Poseidon2 over Goldilocks into GF(p^5) and signed with Schnorr. It signs a new
//! API key's registration (ChangePubKey, which the owner's wallet signs too), an
//! auth token for reading the account, orders, grouped orders (an entry with its
//! take profit and stop), cancels, changes and leverage. It has no way to sign a
//! transfer or a withdrawal: those are simply not here.
//!
//! One call, JSON in and JSON out, as the Go signer had: `{op, ...fields}` in,
//! `{txType, txInfo, txHash, messageToSign?}` or `{privateKey, publicKey}` or
//! `{authToken}` out, or `{error}`. It reaches no network and keeps no key; the
//! caller hands it the time and fresh random bytes.

mod curve;
mod field;
mod json;
mod poseidon;
mod poseidon_consts;

use curve::{Scalar, public_key, scalar_from_bytes, scalar_from_random, scalar_to_bytes, sign};
use field::{Fp5, from_bytes5, to_bytes5};
use json::{Json, Writer};
use poseidon::{hash_four, hash_to_fp5, two_to_one};

const TX_CHANGE_PUB_KEY: u8 = 8;
const TX_CREATE_ORDER: u8 = 14;
const TX_CANCEL_ORDER: u8 = 15;
const TX_CANCEL_ALL: u8 = 16;
const TX_MODIFY_ORDER: u8 = 17;
const TX_UPDATE_LEVERAGE: u8 = 20;
const TX_GROUPED: u8 = 28;
/// The attribute a cancel-all names its one market with.
const ATTR_CANCEL_ALL_MARKET: u64 = 5;
/// No market: the attribute's value that leaves it out of the hash.
const NIL_MARKET: i64 = 255;

/// Signs a request. `now_ms` is the time (a transaction expires ten minutes
/// on, less a second; an order without an expiry gets 28 days, an auth token 7
/// hours); `random` makes the signature's nonce, or a new key.
pub fn call(req: &[u8], now_ms: i64, random: &[u8; 80]) -> String {
    run(req, now_ms, &scalar_from_random(random))
}

/// As `call`, with the nonce (or the new key) given.
fn run(req: &[u8], now_ms: i64, k: &Scalar) -> String {
    let mut w = Writer::new();
    match json::parse(req).and_then(|mut r| {
        let out = handle(&r, now_ms, k);
        r.wipe();
        out
    }) {
        Ok(fields) => fields(&mut w),
        Err(e) => w.str("error", &e),
    }
    w.finish()
}

type Reply = Box<dyn FnOnce(&mut Writer)>;

/// An integer field, 0 when missing, refused outside `min..=max`.
fn int(r: &Json, name: &str, min: i64, max: i64) -> Result<i64, String> {
    match r.get(name) {
        None | Some(Json::Null) => Ok(0),
        Some(Json::Num(n)) if *n >= min as i128 && *n <= max as i128 => Ok(*n as i64),
        Some(Json::Num(_)) => Err(format!("{name} is out of range")),
        Some(_) => Err(format!("{name} is not a number")),
    }
}

const U8: i64 = u8::MAX as i64;
const U16: i64 = u16::MAX as i64;
const U32: i64 = u32::MAX as i64;

fn hex(b: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push(D[(x >> 4) as usize] as char);
        s.push(D[(x & 15) as usize] as char);
    }
    s
}

fn unhex(s: &[u8]) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    };
    s.chunks(2).map(|p| Some(digit(p[0])? << 4 | digit(p[1])?)).collect()
}

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

/// The private key a request carries: hex, `0x` or not, forty bytes.
fn key(r: &Json) -> Result<Scalar, String> {
    let s = match r.get("key") {
        Some(Json::Str(s)) => s.as_slice(),
        _ => b"",
    };
    if s.len() < 2 {
        return Err("empty private key".into());
    }
    let s = s.strip_prefix(b"0x").unwrap_or(s);
    let mut b = unhex(s).ok_or("the private key is not hex")?;
    if b.len() != 40 {
        return Err(format!("invalid private key length. expected: 40 got: {}", b.len()));
    }
    let k = scalar_from_bytes(b.as_slice().try_into().unwrap());
    b.fill(0);
    Ok(k)
}

/// The fields every transaction starts and ends with, around its own.
struct Common {
    chain: i64,
    account: i64,
    api_key: i64,
    nonce: i64,
    expired_at: i64,
}

/// One order's fields, in the order Lighter hashes and writes them.
fn order(o: Option<&Json>, now_ms: i64) -> Result<[i64; 10], String> {
    let none = Json::Obj(Vec::new());
    let o = o.unwrap_or(&none);
    let expiry = int(o, "expiry", i64::MIN, i64::MAX)?;
    Ok([
        int(o, "market", i64::MIN, i64::MAX)?,
        int(o, "clientOrder", i64::MIN, i64::MAX)?,
        int(o, "base", i64::MIN, i64::MAX)?,
        int(o, "price", 0, U32)?,
        int(o, "ask", 0, U8)?,
        int(o, "type", 0, U8)?,
        int(o, "tif", 0, U8)?,
        int(o, "reduce", 0, U8)?,
        int(o, "trigger", 0, U32)?,
        // Below zero for the usual 28 days; 0 for an IOC order, which takes none.
        if expiry < 0 { now_ms + 28 * 24 * 3_600_000 } else { expiry },
    ])
}

const ORDER_NAMES: [&str; 10] = ["MarketIndex", "ClientOrderIndex", "BaseAmount", "Price", "IsAsk", "Type", "TimeInForce", "ReduceOnly", "TriggerPrice", "OrderExpiry"];

fn write_order(w: &mut Writer, o: &[i64; 10]) {
    for (n, v) in ORDER_NAMES.iter().zip(o) {
        w.num(n, *v);
    }
}

/// A transaction signed: its type, its JSON, its hash in hex.
fn transaction(c: &Common, ty: u8, own: &[u64], body: impl FnOnce(&mut Writer), attribute: Option<i64>, sk: &Scalar, k: &Scalar) -> (u8, String, String, Fp5) {
    let mut elems = vec![c.chain as u64, ty as u64, c.nonce as u64, c.expired_at as u64, c.account as u64, c.api_key as u64];
    elems.extend_from_slice(own);
    let mut hash = hash_to_fp5(&elems);
    if let Some(m) = attribute.filter(|m| *m != NIL_MARKET) {
        // Attributes sorted by type and padded to four (type, value) pairs, hashed, then hashed with the transaction's.
        let attrs = hash_to_fp5(&[ATTR_CANCEL_ALL_MARKET, m as u64, 0, 0, 0, 0, 0, 0]);
        let mut both = [0u64; 10];
        both[..5].copy_from_slice(&hash);
        both[5..].copy_from_slice(&attrs);
        hash = hash_to_fp5(&both);
    }
    let sig = sign(&hash, sk, k);
    let mut w = Writer::new();
    w.num("AccountIndex", c.account);
    w.num("ApiKeyIndex", c.api_key);
    body(&mut w);
    w.num("ExpiredAt", c.expired_at);
    w.num("Nonce", c.nonce);
    w.str("Sig", &base64(&sig));
    match attribute {
        None => w.raw("L2TxAttributes", "null"),
        Some(m) => {
            let mut a = Writer::new();
            a.num("5", m);
            w.raw("L2TxAttributes", &a.finish());
        }
    }
    (ty, w.finish(), hex(&to_bytes5(&hash)), hash)
}

fn handle(r: &Json, now_ms: i64, k: &Scalar) -> Result<Reply, String> {
    let op = match r.get("op") {
        Some(Json::Str(s)) => String::from_utf8_lossy(s).into_owned(),
        _ => String::new(),
    };
    if op == "generate" {
        // The nonce's randomness is the new key.
        let private = format!("0x{}", hex(&scalar_to_bytes(k)));
        let public = format!("0x{}", hex(&to_bytes5(&public_key(k))));
        return Ok(Box::new(move |w: &mut Writer| {
            w.str("privateKey", &private);
            w.str("publicKey", &public);
        }));
    }
    let mut sk = key(r)?;
    let c = Common {
        chain: int(r, "chain", 0, U32)?,
        account: int(r, "account", i64::MIN, i64::MAX)?,
        api_key: int(r, "apiKey", 0, U8)?,
        nonce: int(r, "nonce", i64::MIN, i64::MAX)?,
        expired_at: now_ms + 10 * 60_000 - 1_000,
    };
    let signed = match op.as_str() {
        "auth" => {
            let mut deadline = int(r, "deadline", i64::MIN, i64::MAX)?;
            if deadline <= 0 {
                deadline = now_ms.div_euclid(1000) + 7 * 3600;
            }
            let message = format!("{deadline}:{}:{}", c.account, c.api_key);
            // The message's bytes as little-endian eight-byte limbs, the last padded with zeros.
            let limbs: Vec<u64> = message.as_bytes().chunks(8).map(|ch| {
                let mut b = [0u8; 8];
                b[..ch.len()].copy_from_slice(ch);
                u64::from_le_bytes(b)
            }).collect();
            let sig = sign(&hash_to_fp5(&limbs), &sk, k);
            sk.fill(0);
            let token = format!("{message}:{}", hex(&sig));
            return Ok(Box::new(move |w: &mut Writer| w.str("authToken", &token)));
        }
        "changePubKey" => {
            let s = match r.get("pubKey") {
                Some(Json::Str(s)) => s.as_slice(),
                _ => b"",
            };
            let b = s.strip_prefix(b"0x").and_then(unhex).ok_or("the public key is not 0x and hex")?;
            let pk: [u8; 40] = b.as_slice().try_into().map_err(|_| format!("a public key is 40 bytes, not {}", b.len()))?;
            let e = from_bytes5(&pk);
            let tx = transaction(&c, TX_CHANGE_PUB_KEY, &e, |w| {
                w.str("PubKey", &base64(&pk));
                w.str("L1Sig", "");
            }, None, &sk, k);
            // What the owner's wallet signs, beside it (personal_sign): numbers as sixteen hex digits.
            let h16 = |v: u64| format!("0x{:016x}", v);
            let message = format!(
                "Register Lighter Account\n\npubkey: 0x{}\nnonce: {}\naccount index: {}\napi key index: {}\nOnly sign this message for a trusted client!",
                hex(&pk),
                h16(c.nonce as u64),
                h16(c.account as u64),
                h16(c.api_key as u64)
            );
            (tx, Some(message))
        }
        "order" => {
            let o = order(r.get("order"), now_ms)?;
            (transaction(&c, TX_CREATE_ORDER, &o.map(|v| v as u64), |w| write_order(w, &o), None, &sk, k), None)
        }
        "grouped" => {
            let list = match r.get("orders") {
                Some(Json::Arr(a)) => a.iter().map(|o| order(Some(o), now_ms)).collect::<Result<Vec<_>, _>>()?,
                _ => Vec::new(),
            };
            if list.is_empty() || list.len() > 3 {
                return Err("a group has one to three orders".into());
            }
            let grouping = int(r, "grouping", 0, U8)?;
            // Each leg hashed to four elements, then folded two into one.
            let mut agg = hash_four(&list[0].map(|v| v as u64));
            for o in &list[1..] {
                agg = two_to_one(&agg, &hash_four(&o.map(|v| v as u64)));
            }
            let own = [grouping as u64, agg[0], agg[1], agg[2], agg[3]];
            let tx = transaction(&c, TX_GROUPED, &own, |w| {
                w.num("GroupingType", grouping);
                w.array("Orders", list.iter(), |w, o| write_order(w, o));
            }, None, &sk, k);
            (tx, None)
        }
        "cancel" => {
            let (m, i) = (int(r, "market", i64::MIN, i64::MAX)?, int(r, "index", i64::MIN, i64::MAX)?);
            (transaction(&c, TX_CANCEL_ORDER, &[m as u64, i as u64], |w| {
                w.num("MarketIndex", m);
                w.num("Index", i);
            }, None, &sk, k), None)
        }
        "cancelAll" => {
            let tif = int(r, "cancelTif", 0, U8)?;
            let time = int(r, "cancelTime", i64::MIN, i64::MAX)?;
            let market = int(r, "cancelMarket", i64::MIN, i64::MAX)?;
            (transaction(&c, TX_CANCEL_ALL, &[tif as u64, time as u64], |w| {
                w.num("TimeInForce", tif);
                w.num("Time", time);
            }, (market >= 0).then_some(market), &sk, k), None)
        }
        "modify" => {
            let f = [int(r, "market", i64::MIN, i64::MAX)?, int(r, "index", i64::MIN, i64::MAX)?, int(r, "base", i64::MIN, i64::MAX)?, int(r, "price", 0, U32)?, int(r, "trigger", 0, U32)?];
            (transaction(&c, TX_MODIFY_ORDER, &f.map(|v| v as u64), |w| {
                for (n, v) in ["MarketIndex", "Index", "BaseAmount", "Price", "TriggerPrice"].iter().zip(f) {
                    w.num(n, v);
                }
            }, None, &sk, k), None)
        }
        "leverage" => {
            let f = [int(r, "market", i64::MIN, i64::MAX)?, int(r, "fraction", 0, U16)?, int(r, "marginMode", 0, U8)?];
            (transaction(&c, TX_UPDATE_LEVERAGE, &f.map(|v| v as u64), |w| {
                w.num("MarketIndex", f[0]);
                w.num("InitialMarginFraction", f[1]);
                w.num("MarginMode", f[2]);
            }, None, &sk, k), None)
        }
        _ => {
            sk.fill(0);
            return Err(format!("no such operation: \"{op}\""));
        }
    };
    sk.fill(0);
    let ((ty, info, hash, _), message) = signed;
    Ok(Box::new(move |w: &mut Writer| {
        if let Some(m) = &message {
            w.str("messageToSign", m);
        }
        w.str("txHash", &hash);
        w.str("txInfo", &info);
        w.num("txType", ty as i64);
    }))
}

#[cfg(test)]
mod tests;
