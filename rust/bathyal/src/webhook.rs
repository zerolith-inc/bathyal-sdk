use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::error::BathyalError;
use crate::models::WebhookHit;

/// Verifies a Bathyal webhook `X-Signature` header (`sha256=<lowercase hex>`)
/// using HMAC-SHA256 keyed by the UTF-8 bytes of `secret` in constant time.
pub fn verify_webhook_signature(raw_body: &[u8], signature_header: &str, secret: &str) -> bool {
    let Some(hex_digest) = signature_header.strip_prefix("sha256=") else {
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

    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(raw_body);
    mac.verify_slice(&provided).is_ok()
}

/// Verifies the webhook signature first, then deserializes the payload into [`WebhookHit`].
pub fn parse_webhook_hit(
    raw_body: &[u8],
    signature_header: &str,
    secret: &str,
) -> Result<WebhookHit, BathyalError> {
    if !verify_webhook_signature(raw_body, signature_header, secret) {
        return Err(BathyalError::WebhookSignature {
            message: "Invalid Bathyal webhook signature".into(),
        });
    }

    serde_json::from_slice::<WebhookHit>(raw_body).map_err(|err| BathyalError::BadResponse {
        status: None,
        message: format!("Failed to parse webhook hit payload: {err}"),
        request_id: None,
    })
}
