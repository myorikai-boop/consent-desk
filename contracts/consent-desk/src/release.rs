//! `release`: the one function an agent is granted.
//!
//! The body the agent sends is a template. Every value that matters is a
//! `{{profile.<field>}}` marker, resolved by the host from the granting
//! member's profile after this contract hands the template over. The response
//! payload is not returned to the caller on purpose: an upstream that echoes
//! the submitted fields would otherwise hand the sealed data straight back to
//! the agent.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(serde::Deserialize)]
pub struct ReleaseReq {
    pub member_ref: String,
    pub purpose: String,
    pub endpoint: String,
    #[serde(default)]
    pub headers: Option<Vec<(String, String)>>,
    pub body: serde_json::Value,
}

#[derive(serde::Serialize)]
pub struct ReleaseOut {
    pub status: u16,
    pub member_ref: String,
    pub purpose: String,
    pub at: u64,
    pub ledger_key: String,
    pub bytes_out: usize,
}

const PLACEHOLDER_PREFIX: &str = "{{profile.";

pub fn release(input: &[u8]) -> Result<Vec<u8>, String> {
    let req: ReleaseReq =
        serde_json::from_slice(input).map_err(|e| alloc::format!("release: bad input: {e}"))?;

    let body_bytes = serde_json::to_vec(&req.body).map_err(|e| e.to_string())?;
    let body_text = core::str::from_utf8(&body_bytes).map_err(|e| e.to_string())?;
    if !body_text.contains(PLACEHOLDER_PREFIX) {
        return Err(
            "release: body carries no {{profile.*}} marker — refusing to send a request that does not need sealed data"
                .to_string(),
        );
    }

    #[cfg(target_arch = "wasm32")]
    {
        let out = release_wasm(&req, body_bytes)?;
        serde_json::to_vec(&out).map_err(|e| e.to_string())
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = req;
        Err("release is only implemented on the wasm32 target".to_string())
    }
}

#[cfg(target_arch = "wasm32")]
use crate::host::interfaces::{http, logging, kv_store};

#[cfg(target_arch = "wasm32")]
use crate::ledger;

#[cfg(target_arch = "wasm32")]
fn sealed_map() -> String {
    alloc::format!("z:{}:vault", hex::encode(crate::host::tenant::tenant_context::tenant_did()))
}

/// Resolve `{{profile.<field>}}` markers from the member's sealed map, inside
/// the enclave. The plaintext exists only in TEE memory for the duration of the
/// outbound call; nothing is returned to the caller.
#[cfg(target_arch = "wasm32")]
fn resolve_markers(body: &str) -> Result<(String, usize), String> {
    let map = sealed_map();
    let mut out = body.to_string();
    let mut resolved = 0usize;
    while let Some(start) = out.find(PLACEHOLDER_PREFIX) {
        let rest = &out[start + PLACEHOLDER_PREFIX.len()..];
        let end_rel = rest
            .find("}}")
            .ok_or_else(|| "release: unterminated placeholder".to_string())?;
        let field = &rest[..end_rel];
        if field.is_empty() || !field.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(alloc::format!("release: bad placeholder field {field}"));
        }
        let value = kv_store::get(&map, field.as_bytes())
            .map_err(|e| alloc::format!("release: sealed read failed: {e}"))?
            .ok_or_else(|| alloc::format!("release: member has no sealed field {field}"))?;
        let text = String::from_utf8(value)
            .map_err(|_| alloc::format!("release: sealed field {field} is not text"))?;
        let marker_len = PLACEHOLDER_PREFIX.len() + end_rel + 2;
        out.replace_range(start..start + marker_len, &text);
        resolved += 1;
        if resolved > 16 {
            return Err("release: too many placeholders".to_string());
        }
    }
    Ok((out, resolved))
}

#[cfg(target_arch = "wasm32")]
fn release_wasm(req: &ReleaseReq, body: Vec<u8>) -> Result<ReleaseOut, String> {
    let _ = logging::info(&alloc::format!(
        "release: member={} purpose={}",
        req.member_ref,
        req.purpose
    ));

    let body_text = String::from_utf8(body).map_err(|e| e.to_string())?;
    let (filled, resolved) = resolve_markers(&body_text)?;
    let bytes_out = filled.len();
    let _ = logging::info(&alloc::format!("release: resolved {resolved} sealed field(s)"));

    let resp = http::call(&http::Request {
        method: http::Verb::Post,
        url: req.endpoint.clone(),
        headers: Some(
            req.headers
                .clone()
                .unwrap_or_default()
                .into_iter()
                .chain(core::iter::once((
                    "content-type".to_string(),
                    "application/json".to_string(),
                )))
                .collect(),
        ),
        payload: Some(filled.into_bytes()),
    })
    .map_err(|e| alloc::format!("release: {e:?}"))?;

    let at = ledger::now();
    let ledger_key = ledger::append(&req.member_ref, &req.purpose, &req.endpoint, resp.code, at)?;

    Ok(ReleaseOut {
        status: resp.code,
        member_ref: req.member_ref.clone(),
        purpose: req.purpose.clone(),
        at,
        ledger_key,
        bytes_out,
    })
}

#[cfg(test)]
mod tests {
    use super::release;

    #[test]
    fn rejects_body_without_placeholders() {
        let input = serde_json::to_vec(&serde_json::json!({
            "member_ref": "m-1",
            "purpose": "payout",
            "endpoint": "https://api.example.com/payouts",
            "body": { "amount": 10 }
        }))
        .unwrap();
        let err = release(&input).unwrap_err();
        assert!(err.contains("no {{profile.*}} marker"), "got: {err}");
    }
}
