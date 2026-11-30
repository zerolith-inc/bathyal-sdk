use std::path::PathBuf;

use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;

#[derive(Deserialize)]
struct WebhookFixtures {
    header: String,
    algorithm: String,
    vectors: Vec<WebhookVector>,
}

#[derive(Deserialize)]
struct WebhookVector {
    name: String,
    #[allow(dead_code)]
    kind: String,
    valid: bool,
    secret: String,
    body: String,
    signature: String,
}

fn verify_signature(secret: &str, body: &str, signature: &str) -> bool {
    let Some(hex_digest) = signature.strip_prefix("sha256=") else {
        return false;
    };
    if hex_digest.len() != 64
        || !hex_digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return false;
    }
    let mut provided = [0u8; 32];
    for (idx, chunk) in hex_digest.as_bytes().chunks_exact(2).enumerate() {
        let Ok(s) = std::str::from_utf8(chunk) else {
            return false;
        };
        let Ok(byte) = u8::from_str_radix(s, 16) else {
            return false;
        };
        provided[idx] = byte;
    }
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
    mac.update(body.as_bytes());
    mac.verify_slice(&provided).is_ok()
}

#[test]
fn webhook_fixture_vectors_match_hmac_sha256() {
    let fixture_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/webhook.json");
    let raw = std::fs::read_to_string(&fixture_path).expect("read fixtures/webhook.json");
    let fixtures: WebhookFixtures =
        serde_json::from_str(&raw).expect("parse fixtures/webhook.json");

    assert_eq!(fixtures.header, "X-Signature");
    assert_eq!(fixtures.algorithm, "HMAC-SHA256");
    assert!(fixtures.vectors.len() >= 8);

    for vector in &fixtures.vectors {
        serde_json::from_str::<serde_json::Value>(&vector.body)
            .unwrap_or_else(|e| panic!("vector {} body is invalid JSON: {e}", vector.name));
        let ok = verify_signature(&vector.secret, &vector.body, &vector.signature);
        assert_eq!(
            ok, vector.valid,
            "vector {} expected valid={}, got {}",
            vector.name, vector.valid, ok
        );
    }
}
