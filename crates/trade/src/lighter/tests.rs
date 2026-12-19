//! Checked against Lighter's own Go library: `vectors.json` was written by it
//! (lighter-go and poseidon_crypto, with a fixed nonce in place of a random one
//! and a fixed time), and every hash, key, signature and transaction here must
//! come out the same, byte for byte.

use super::curve::{is_canonical, public_key, scalar_from_bytes, scalar_from_random, scalar_to_bytes, sign};
use super::field::{from_bytes5, to_bytes5};
use super::json::{Json, parse};
use super::poseidon::hash_to_fp5;
use super::{call, hex, run, unhex};

fn vectors() -> Json {
    parse(include_bytes!("vectors.json")).unwrap()
}

fn s(j: &Json) -> String {
    match j {
        Json::Str(s) => String::from_utf8(s.clone()).unwrap(),
        _ => panic!("not a string"),
    }
}

fn arr(j: &Json) -> &[Json] {
    match j {
        Json::Arr(a) => a,
        _ => panic!("not an array"),
    }
}

fn b40(h: &str) -> [u8; 40] {
    unhex(h.as_bytes()).unwrap().try_into().unwrap()
}

#[test]
fn poseidon_as_lighter() {
    let v = vectors();
    for case in arr(v.get("poseidon").unwrap()) {
        let input: Vec<u64> = arr(case.get("in").unwrap()).iter().map(|x| s(x).parse().unwrap()).collect();
        assert_eq!(hex(&to_bytes5(&hash_to_fp5(&input))), s(case.get("out").unwrap()), "{} inputs", input.len());
    }
}

#[test]
fn auth_message_hash_as_lighter() {
    let v = vectors();
    for case in arr(v.get("authHash").unwrap()) {
        let m = s(case.get("msg").unwrap());
        let limbs: Vec<u64> = m.as_bytes().chunks(8).map(|c| {
            let mut b = [0u8; 8];
            b[..c.len()].copy_from_slice(c);
            u64::from_le_bytes(b)
        }).collect();
        assert_eq!(hex(&to_bytes5(&hash_to_fp5(&limbs))), s(case.get("out").unwrap()), "{m:?}");
    }
}

#[test]
fn keys_and_signatures_as_lighter() {
    let v = vectors();
    for case in arr(v.get("keys").unwrap()) {
        let sk = scalar_from_bytes(&b40(&s(case.get("raw").unwrap())));
        assert_eq!(hex(&scalar_to_bytes(&sk)), s(case.get("sk").unwrap()));
        assert_eq!(hex(&to_bytes5(&public_key(&sk))), s(case.get("pk").unwrap()));
        let k = scalar_from_bytes(&b40(&s(case.get("k").unwrap())));
        let msg = from_bytes5(&b40(&s(case.get("msg").unwrap())));
        assert_eq!(hex(&sign(&msg, &sk, &k)), s(case.get("sig").unwrap()));
    }
}

#[test]
fn requests_as_lighter() {
    let v = vectors();
    let Some(Json::Num(now)) = v.get("nowMs") else { panic!() };
    for case in arr(v.get("requests").unwrap()) {
        let req = s(case.get("req").unwrap());
        let k = scalar_from_bytes(&b40(&s(case.get("k").unwrap())));
        let got = parse(run(req.as_bytes(), *now as i64, &k).as_bytes()).unwrap();
        let want = case.get("out").unwrap();
        let Json::Obj(fields) = want else { panic!() };
        let Json::Obj(got_fields) = &got else { panic!() };
        assert_eq!(fields.len(), got_fields.len(), "{req}");
        for (name, w) in fields {
            let name = std::str::from_utf8(name).unwrap();
            let g = got.get(name).unwrap_or_else(|| panic!("{req}: no {name}"));
            match (w, g) {
                (Json::Str(a), Json::Str(b)) => assert_eq!(String::from_utf8_lossy(b), String::from_utf8_lossy(a), "{req}: {name}"),
                (Json::Num(a), Json::Num(b)) => assert_eq!(b, a, "{req}: {name}"),
                _ => panic!("{req}: {name} differs in kind"),
            }
        }
    }
}

#[test]
fn random_nonce_is_a_scalar() {
    for fill in [0u8, 0x5a, 0xff] {
        let k = scalar_from_random(&[fill; 80]);
        assert!(is_canonical(&k));
    }
    // A signed order with a random nonce: a valid transaction, its hash the same as with any nonce.
    let v = vectors();
    let case = &arr(v.get("requests").unwrap())[3];
    let req = s(case.get("req").unwrap());
    let out = parse(call(req.as_bytes(), 1765400123456, &[7; 80]).as_bytes()).unwrap();
    assert_eq!(s(out.get("txHash").unwrap()), s(case.get("out").unwrap().get("txHash").unwrap()));
}

#[test]
fn generate_gives_a_key_and_its_public_key() {
    let out = parse(call(br#"{"op":"generate"}"#, 0, &[42; 80]).as_bytes()).unwrap();
    let private = s(out.get("privateKey").unwrap());
    let public = s(out.get("publicKey").unwrap());
    let sk = scalar_from_bytes(&b40(&private[2..]));
    assert_eq!(public, format!("0x{}", hex(&to_bytes5(&public_key(&sk)))));
    // And the key signs: an auth token for it.
    let auth = format!(r#"{{"op":"auth","key":"{private}","account":3,"apiKey":4,"deadline":99}}"#);
    let token = s(parse(call(auth.as_bytes(), 0, &[1; 80]).as_bytes()).unwrap().get("authToken").unwrap());
    assert!(token.starts_with("99:3:4:") && token.len() == 7 + 160);
}

#[test]
fn refusals() {
    let err = |r: &str| s(parse(call(r.as_bytes(), 0, &[0; 80]).as_bytes()).unwrap().get("error").unwrap());
    assert_eq!(err(r#"{"op":"order"}"#), "empty private key");
    assert_eq!(err(r#"{"op":"order","key":"0x1234"}"#), "invalid private key length. expected: 40 got: 2");
    let key = format!("0x{}", "11".repeat(40));
    assert_eq!(err(&format!(r#"{{"op":"withdraw","key":"{key}"}}"#)), "no such operation: \"withdraw\"");
    assert_eq!(err(&format!(r#"{{"op":"order","key":"{key}","apiKey":300}}"#)), "apiKey is out of range");
    assert_eq!(err(&format!(r#"{{"op":"changePubKey","key":"{key}","pubKey":"0x00"}}"#)), "a public key is 40 bytes, not 1");
    assert_eq!(err("not json"), "the request is not JSON the signer reads");
}
