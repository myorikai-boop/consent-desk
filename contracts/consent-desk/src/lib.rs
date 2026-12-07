//! z-consent-desk v0.1.0 — sealed execution for agent requests that need PII.
//!
//! Two exports:
//!   * `release` — the agent's request. The body carries `{{profile.<field>}}`
//!     markers; the host fills them inside the enclave and performs the call.
//!     The contract never sees the plaintext, so a prompt-injected agent has
//!     nothing to exfiltrate.
//!   * `ledger` — reads back the tenant's own consent ledger so members and
//!     operators can see what was asked for, by whom and with what outcome.
#![warn(clippy::style)]
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

extern crate alloc;

pub const CONTRACT_VERSION: &str = "0.1.0";

wit_bindgen::generate!({
    world: "consent-desk",
    path: "wit",
    additional_derives: [
        serde::Deserialize,
        serde::Serialize,
    ],
    generate_all,
});

mod ledger;
mod release;

/// Errors are reported inside a JSON envelope rather than as a failed result:
/// a non-JSON or failed return reaches the caller as an opaque node 500, and an
/// operator debugging a refusal deserves the actual sentence.
#[cfg(target_arch = "wasm32")]
fn err_json(msg: &str) -> alloc::vec::Vec<u8> {
    serde_json::to_vec(&serde_json::json!({ "ok": false, "error": msg }))
        .unwrap_or_else(|_| b"{\"ok\":false,\"error\":\"unprintable\"}".to_vec())
}

#[cfg(target_arch = "wasm32")]
fn wrap(kind: &str, res: Result<alloc::vec::Vec<u8>, alloc::string::String>) -> alloc::vec::Vec<u8> {
    match res {
        Ok(v) => v,
        Err(e) => {
            let _ = kind;
            err_json(&e)
        }
    }
}

struct Component;

#[cfg(target_arch = "wasm32")]
impl exports::z::consent_desk::contracts::Guest for Component {
    fn release(
        req: exports::z::consent_desk::contracts::GenericInput,
    ) -> Result<alloc::vec::Vec<u8>, alloc::string::String> {
        match req.input.ok_or_else(|| alloc::string::String::from("release: missing input")) {
            Ok(input) => Ok(wrap("release", release::release(&input))),
            Err(e) => Ok(err_json(&e)),
        }
    }

    fn ledger(
        req: exports::z::consent_desk::contracts::GenericInput,
    ) -> Result<alloc::vec::Vec<u8>, alloc::string::String> {
        match req.input.ok_or_else(|| alloc::string::String::from("ledger: missing input")) {
            Ok(input) => Ok(wrap("ledger", ledger::ledger(&input))),
            Err(e) => Ok(err_json(&e)),
        }
    }
}

#[cfg(target_arch = "wasm32")]
export!(Component);

#[cfg(test)]
mod tests {
    use super::CONTRACT_VERSION;

    #[test]
    fn contract_version_is_semver() {
        let parts: Vec<&str> = CONTRACT_VERSION.split('.').collect();
        assert_eq!(parts.len(), 3);
        for part in parts {
            assert!(part.parse::<u32>().is_ok());
        }
    }
}
