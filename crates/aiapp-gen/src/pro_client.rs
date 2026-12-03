//! Subscription generation service client (open-source side).
//!
//! The real generator — prompt DNA, orchestration, repair loop — lives in the closed-source
//! subscription service. This module only speaks its HTTP contract and carries **no prompt**.
//!
//! Contract: `POST {AIAPP_PRO_URL}/v1/generate`
//!   request : { description, template, repair }
//!   response: { ok, source?, version?, error? }

use crate::config::{Backend, GenConfig};
use crate::GenError;

/// Prompt version is owned by the subscription service; the open repo embeds none.
pub const SYSTEM_PROMPT_VERSION: &str = "pro";

/// The open-source repo ships no prompt. Admin UIs should read the active prompt from the
/// subscription service or keep their own copy in the database.
pub fn default_system_prompt() -> &'static str {
    ""
}

/// Strip markdown code fences from generated MoonBit source.
fn strip_fences(s: &str) -> String {
    let t = s.trim();
    let t = t
        .strip_prefix("```moonbit")
        .or_else(|| t.strip_prefix("```mbt"))
        .or_else(|| t.strip_prefix("```"))
        .unwrap_or(t);
    t.strip_suffix("```").map(str::trim).unwrap_or(t).trim().to_string()
}

/// Lightweight static validation of MoonBit source (no toolchain required).
pub fn validate_source(src: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let s = src.trim();
    if s.is_empty() {
        problems.push("Generated source is empty".to_string());
        return problems;
    }
    if !s.contains("fn main") {
        problems.push("Missing entry point `fn main`".to_string());
    }
    if s.contains("```") {
        problems.push("Source still contains markdown code fences (```)".to_string());
    }
    if !balanced(s, '{', '}') {
        problems.push("Curly braces `{}` are not balanced".to_string());
    }
    if !balanced(s, '(', ')') {
        problems.push("Parentheses `()` are not balanced".to_string());
    }
    problems
}

fn balanced(s: &str, open: char, close: char) -> bool {
    let mut depth: i32 = 0;
    for c in s.chars() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth < 0 {
                return false;
            }
        }
    }
    depth == 0
}

/// Generate with the subscription service (repair rounds are executed inside the service).
pub fn generate(desc: &str, config: &GenConfig) -> Result<String, GenError> {
    generate_with_repair(desc, config, "", config.pro_repair)
}

/// Kept for API compatibility: the prompt is owned by the subscription service, so `_prompt` is ignored.
pub fn generate_with_prompt(
    desc: &str,
    config: &GenConfig,
    _prompt: &str,
) -> Result<String, GenError> {
    generate_with_repair(desc, config, _prompt, config.pro_repair)
}

/// Call the subscription service. The open side performs a single round-trip; the service owns self-healing.
pub fn generate_with_repair(
    desc: &str,
    config: &GenConfig,
    _prompt: &str,
    repair: u32,
) -> Result<String, GenError> {
    match config.backend {
        Backend::Pro => call_pro(desc, config, repair),
        Backend::OpenAi => Err(GenError::Backend(
            "openai",
            "Direct OpenAI generation has moved to the subscription service; set AIAPP_BACKEND=pro.".into(),
        )),
        Backend::Mock => Err(GenError::Backend(
            "mock",
            "The mock backend goes through the template branch in `generate_source`.".into(),
        )),
    }
}

fn call_pro(desc: &str, config: &GenConfig, repair: u32) -> Result<String, GenError> {
    let url = format!("{}/v1/generate", config.pro_url.trim_end_matches('/'));
    let payload = serde_json::json!({
        "description": desc,
        "repair": repair,
    });
    let mut req = ureq::post(&url)
        .set("Content-Type", "application/json")
        .timeout(std::time::Duration::from_secs(180));
    if !config.pro_api_key.is_empty() {
        req = req.set("X-Api-Key", &config.pro_api_key);
    }
    let resp = match req.send_json(payload) {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            let body = r.into_string().unwrap_or_default();
            return Err(GenError::Backend(
                "pro",
                format!("HTTP {code}: {}", body.chars().take(300).collect::<String>()),
            ));
        }
        Err(e) => return Err(GenError::Backend("pro", format!("request failed: {e}"))),
    };
    let body: serde_json::Value = resp
        .into_json()
        .map_err(|e| GenError::Backend("pro", format!("invalid response: {e}")))?;
    if body.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
        let source = body.get("source").and_then(|v| v.as_str()).unwrap_or_default();
        Ok(strip_fences(source))
    } else {
        Err(GenError::Backend(
            "pro",
            body.get("error").and_then(|v| v.as_str()).unwrap_or("unknown error").to_string(),
        ))
    }
}
