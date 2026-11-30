//! Unified app package manifest (`aiapp.json`) format.
//!
//! Every `.aiapp` app carries a manifest declaring its metadata, required permissions, host SDK version,
//! etc. It is the "face" of the platform's unified app package format. Fields and evolution follow
//! `docs/ARCHITECTURE.md`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Current manifest file version.
pub const MANIFEST_VERSION: u32 = 1;

/// Default UI framework id for packages that ship `pages/`.
pub const UI_FRAMEWORK_VIEW: &str = "aiapp-view";

/// View ABI of apps whose `view()` returns an HTML fragment (see `docs/spec/html-abi.md`).
pub const ABI_HTML_V1: &str = "aiapp-html/1";

/// Default view size limits (bytes) from the HTML ABI spec.
pub const DEFAULT_VIEW_BYTES: usize = 256 * 1024;
/// Default state size limit (bytes) from the HTML ABI spec.
pub const DEFAULT_STATE_BYTES: usize = 64 * 1024;

/// How the app renders its `view()` output.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum UiMode {
    /// Default: `view(state) -> String` (HTML fragment) rendered in an isolated WebView.
    #[default]
    Html,
    /// `view(state) -> UiNode`: native tree rendering (cars / OS); see PLAN §2.1.
    Tree,
    /// Both tracks are provided; the host picks one by device capability.
    Both,
}

impl UiMode {
    /// Manifest spelling of this mode.
    pub const fn as_str(self) -> &'static str {
        match self {
            UiMode::Html => "html",
            UiMode::Tree => "tree",
            UiMode::Both => "both",
        }
    }

    /// Whether the app can run on a WebView-only host.
    pub const fn supports_html(self) -> bool {
        !matches!(self, UiMode::Tree)
    }
}

/// wasm export names used by the view ABI.
///
/// The spec spells this object as `entry`; in manifest v1 `entry` already means
/// the wasm file name, so the export table lives in `exports` instead.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewExports {
    /// Called once at mount.
    #[serde(default = "default_init_export")]
    pub init: String,
    /// Called with an action JSON payload.
    #[serde(default = "default_action_export")]
    pub action: String,
    /// Called to produce the HTML fragment.
    #[serde(default = "default_view_export")]
    pub view: String,
}

impl Default for ViewExports {
    fn default() -> Self {
        Self {
            init: default_init_export(),
            action: default_action_export(),
            view: default_view_export(),
        }
    }
}

impl ViewExports {
    /// All export names, for duplicate checks.
    pub fn names(&self) -> [&str; 3] {
        [&self.init, &self.action, &self.view]
    }
}

fn default_init_export() -> String {
    "aiapp_init".to_string()
}
fn default_action_export() -> String {
    "aiapp_on_action".to_string()
}
fn default_view_export() -> String {
    "aiapp_view".to_string()
}
fn default_abi() -> String {
    ABI_HTML_V1.to_string()
}

/// Size limits enforced by the host (spec §4 / §11).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViewLimits {
    /// Maximum size of one `view()` output.
    #[serde(default = "default_view_bytes")]
    pub view_bytes: usize,
    /// Maximum size of the serialized state.
    #[serde(default = "default_state_bytes")]
    pub state_bytes: usize,
}

impl Default for ViewLimits {
    fn default() -> Self {
        Self {
            view_bytes: DEFAULT_VIEW_BYTES,
            state_bytes: DEFAULT_STATE_BYTES,
        }
    }
}

fn default_view_bytes() -> usize {
    DEFAULT_VIEW_BYTES
}
fn default_state_bytes() -> usize {
    DEFAULT_STATE_BYTES
}

/// Screen orientation the host is allowed to use.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
    /// Follow the device; both orientations allowed.
    #[default]
    Any,
    /// Portrait only.
    Portrait,
    /// Landscape only.
    Landscape,
}

impl Orientation {
    /// Manifest spelling of this orientation.
    pub const fn as_str(self) -> &'static str {
        match self {
            Orientation::Any => "any",
            Orientation::Portrait => "portrait",
            Orientation::Landscape => "landscape",
        }
    }
}

/// Logic-layer ABI (see PLAN §9, L0–L3).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum LogicAbi {
    /// L0: `init` / `on-action`, JSON state in / out; the only ABI that supports session transfer.
    #[default]
    #[serde(rename = "aiapp-v1")]
    AiappV1,
    /// L1: WASI Preview 2, pure computation only; apps on this ABI are marked as not transferable.
    #[serde(rename = "wasi-preview2")]
    WasiPreview2,
}

impl LogicAbi {
    /// Manifest spelling of this ABI.
    pub const fn as_str(self) -> &'static str {
        match self {
            LogicAbi::AiappV1 => "aiapp-v1",
            LogicAbi::WasiPreview2 => "wasi-preview2",
        }
    }

    /// Whether apps compiled against this ABI can take part in session transfer.
    pub const fn supports_transfer(self) -> bool {
        matches!(self, LogicAbi::AiappV1)
    }
}

/// Performance tier declared by the app (see PLAN §13).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PerfLevel {
    /// Runs on any supported device.
    #[default]
    Basic,
    /// Needs a smooth profile (≥512MB or weak GPU).
    Smooth,
    /// Needs GPU + signed native extensions; audits treat this as a red line.
    Intense,
}

impl PerfLevel {
    /// Manifest spelling of this tier.
    pub const fn as_str(self) -> &'static str {
        match self {
            PerfLevel::Basic => "basic",
            PerfLevel::Smooth => "smooth",
            PerfLevel::Intense => "intense",
        }
    }
}

/// UI block of the manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UiConfig {
    /// View framework id (`aiapp-view`); empty when the app has no UI.
    #[serde(default = "default_ui_framework")]
    pub framework: String,
    /// UI track: `html` (default) / `tree` / `both`.
    #[serde(default)]
    pub mode: UiMode,
    /// Allowed orientation.
    #[serde(default)]
    pub orientation: Orientation,
    /// Optional form-factor specific layouts (`phone` / `tv` / `car` → page route).
    #[serde(default)]
    pub layouts: BTreeMap<String, String>,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            framework: default_ui_framework(),
            mode: UiMode::default(),
            orientation: Orientation::Any,
            layouts: BTreeMap::new(),
        }
    }
}

/// Logic-layer block of the manifest.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LogicConfig {
    /// ABI the WASM entry is compiled against.
    #[serde(default)]
    pub abi: LogicAbi,
}

fn default_ui_framework() -> String {
    UI_FRAMEWORK_VIEW.to_string()
}

/// Unified app package manifest.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppManifest {
    /// Manifest format version (currently 1).
    #[serde(default = "default_manifest_version")]
    pub manifest_version: u32,
    /// Unique app id, e.g. `app_12345678`.
    pub app_id: String,
    /// App name.
    pub name: String,
    /// Semantic version number, e.g. `0.1.0`.
    pub version: String,
    /// App description (the user's natural-language description).
    pub description: String,
    /// App category (tool / office / entertainment / game / family / life / industry / other).
    #[serde(default)]
    pub category: String,
    /// Template type (minimal / todo / image-filter / pomodoro / memory-game / tv-movies).
    #[serde(default)]
    pub template: String,
    /// Minimum required host SDK version (WIT contract version, see `wit::WIT_VERSION`).
    pub host_sdk_version: String,
    /// Runtime permission declarations (`storage` / `notifications` / `network`, etc.),
    /// granted on demand by the host, similar to the Android permission model.
    #[serde(default)]
    pub permissions: Vec<String>,
    /// Capability groups / prefixes the app may use (`vehicle.*`, `media`, `voice`, `ai`).
    /// Missing groups make the app degrade gracefully instead of failing.
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// Target platform list (web / android / ios / desktop / tv / car ...).
    #[serde(default)]
    pub platforms: Vec<String>,
    /// UI configuration (framework / orientation / per-form-factor layouts).
    #[serde(default)]
    pub ui: UiConfig,
    /// View ABI id (`aiapp-html/1`); independent from `logic.abi` (wasm call convention).
    #[serde(default = "default_abi")]
    pub abi: String,
    /// Export names required by the view ABI (spec spells this object as `entry`).
    #[serde(default)]
    pub exports: ViewExports,
    /// View / state size limits enforced by the host.
    #[serde(default)]
    pub limits: ViewLimits,
    /// Logic-layer configuration (ABI).
    #[serde(default)]
    pub logic: LogicConfig,
    /// Declared performance tier.
    #[serde(default)]
    pub perf: PerfLevel,
    /// WASM entry file name (default `main.wasm`).
    #[serde(default = "default_wasm_entry")]
    pub entry: String,
    /// Creation time (RFC 3339).
    pub created_at: String,
}

fn default_manifest_version() -> u32 {
    MANIFEST_VERSION
}
fn default_wasm_entry() -> String {
    "main.wasm".to_string()
}

/// Declared permission constants (each corresponds to a capability in the WIT interface).
pub mod permissions {
    /// Local data read/write (`save-data` / `load-data`).
    pub const STORAGE: &str = "storage";
    /// System notifications (`show-notification`).
    pub const NOTIFICATIONS: &str = "notifications";
    /// Network access (`http-request`).
    pub const NETWORK: &str = "network";
    /// Location (`get-location`).
    pub const LOCATION: &str = "location";
    /// Camera / gallery (`take-photo`).
    pub const CAMERA: &str = "camera";
    /// Native push (`get-push-token`).
    pub const PUSH: &str = "push";
}

impl AppManifest {
    /// Build a manifest from a description / template / slug.
    pub fn new(desc: &str, template: &str, slug: &str) -> Self {
        use std::time::{SystemTime, UNIX_EPOCH};
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let hash = now.wrapping_mul(2654435761).to_string();
        let app_id = format!("app_{}", &hash[..8.min(hash.len())]);
        Self {
            manifest_version: MANIFEST_VERSION,
            app_id,
            name: slug.replace('_', " "),
            version: "0.1.0".into(),
            description: desc.to_string(),
            category: crate::manifest::default_category(template),
            template: template.to_string(),
            host_sdk_version: format!(">={}", crate::wit::WIT_VERSION),
            permissions: default_permissions(template),
            capabilities: Vec::new(),
            platforms: vec!["web".into()],
            ui: UiConfig::default(),
            abi: default_abi(),
            exports: ViewExports::default(),
            limits: ViewLimits::default(),
            logic: LogicConfig::default(),
            perf: PerfLevel::default(),
            entry: "main.wasm".into(),
            created_at: now_to_rfc3339(now),
        }
    }

    /// Serialize to a formatted JSON string.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("Failed to serialize AppManifest")
    }

    /// Parse from a JSON string.
    pub fn from_json(s: &str) -> Result<Self, String> {
        serde_json::from_str(s).map_err(|e| format!("Manifest parse failed: {e}"))
    }

    /// Whether the given permission is declared.
    pub fn has_permission(&self, perm: &str) -> bool {
        self.permissions.iter().any(|p| p == perm)
    }
}

/// Derive the default category from a template (tool is the general fallback).
pub fn default_category(template: &str) -> String {
    match template {
        "todo" => "tool".to_string(),
        "image-filter" => "tool".to_string(),
        "pomodoro" => "tool".to_string(),
        "memory-game" => "family".to_string(),
        "tv-movies" => "entertainment".to_string(),
        "audio-sim" => "entertainment".to_string(),
        _ => "tool".to_string(),
    }
}

/// Return the default permission declarations for a template.
pub fn default_permissions(template: &str) -> Vec<String> {
    match template {
        // Apps that need to persist data request the storage permission by default
        "todo" | "image-filter" | "pomodoro" | "memory-game" | "tv-movies" => {
            vec![permissions::STORAGE.into()]
        }
        _ => vec![],
    }
}

fn now_to_rfc3339(secs: u64) -> String {
    let days = secs / 86400;
    let remaining = secs % 86400;
    let h = remaining / 3600;
    let m = (remaining % 3600) / 60;
    let s = remaining % 60;
    let (year, month, day) = days_to_date(days as u32);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", year, month, day, h, m, s)
}

/// Convert UNIX epoch days to a calendar date.
fn days_to_date(mut days: u32) -> (u32, u32, u32) {
    let mut y = 1970u32;
    let mut m = 1u32;
    loop {
        let dim = days_in_month(y, m);
        if days < dim {
            break;
        }
        days -= dim;
        m += 1;
        if m > 12 {
            m = 1;
            y += 1;
        }
    }
    (y, m, days + 1)
}

fn days_in_month(y: u32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_json() {
        let m = AppManifest::new("My Todo", "todo", "my_todo");
        let json = m.to_json();
        let parsed = AppManifest::from_json(&json).unwrap();
        assert_eq!(parsed.app_id, m.app_id);
        assert_eq!(parsed.category, "tool");
        assert!(parsed.has_permission(permissions::STORAGE));
    }

    #[test]
    fn default_categories() {
        assert_eq!(default_category("memory-game"), "family");
        assert_eq!(default_category("tv-movies"), "entertainment");
        assert_eq!(default_category("unknown"), "tool");
    }

    #[test]
    fn legacy_manifest_defaults_new_fields() {
        let legacy = r#"{
            "appId": "app_1",
            "name": "Old",
            "version": "0.1.0",
            "description": "old package",
            "hostSdkVersion": ">=0.1.0",
            "createdAt": "2026-01-01T00:00:00Z"
        }"#;
        let m = AppManifest::from_json(legacy).unwrap();
        assert_eq!(m.ui.framework, UI_FRAMEWORK_VIEW);
        assert_eq!(m.ui.orientation, Orientation::Any);
        assert!(m.ui.layouts.is_empty());
        assert!(m.capabilities.is_empty());
        assert_eq!(m.logic.abi, LogicAbi::AiappV1);
        assert_eq!(m.perf, PerfLevel::Basic);
        assert_eq!(m.abi, ABI_HTML_V1);
        assert_eq!(m.ui.mode, UiMode::Html);
        assert_eq!(m.exports.init, "aiapp_init");
        assert_eq!(m.limits.view_bytes, DEFAULT_VIEW_BYTES);
    }

    #[test]
    fn html_abi_fields_roundtrip() {
        let mut m = AppManifest::new("Demo", "minimal", "demo");
        m.ui.mode = UiMode::Tree;
        m.abi = "aiapp-tree/1".into();
        m.exports.view = "view".into();
        m.limits.view_bytes = 1024;

        let json = m.to_json();
        assert!(json.contains("\"mode\": \"tree\""));
        let parsed = AppManifest::from_json(&json).unwrap();
        assert_eq!(parsed.ui.mode, UiMode::Tree);
        assert_eq!(parsed.abi, "aiapp-tree/1");
        assert_eq!(parsed.exports.view, "view");
        assert_eq!(parsed.limits.view_bytes, 1024);
        assert_eq!(parsed.limits.state_bytes, DEFAULT_STATE_BYTES);
        assert!(!parsed.ui.mode.supports_html());
        assert!(UiMode::Both.supports_html());
        assert!(!UiMode::Tree.supports_html());
        assert_eq!(parsed.exports.names().len(), 3);
    }

    #[test]
    fn ui_logic_and_perf_roundtrip() {
        let mut m = AppManifest::new("Demo", "minimal", "demo");
        m.ui.orientation = Orientation::Landscape;
        m.ui.layouts.insert("car".into(), "pages/car".into());
        m.capabilities = vec!["vehicle.*".into()];
        m.logic.abi = LogicAbi::WasiPreview2;
        m.perf = PerfLevel::Smooth;

        let json = m.to_json();
        assert!(json.contains("\"wasi-preview2\""));
        let parsed = AppManifest::from_json(&json).unwrap();
        assert_eq!(parsed.ui.orientation, Orientation::Landscape);
        assert_eq!(parsed.ui.layouts.get("car").map(String::as_str), Some("pages/car"));
        assert_eq!(parsed.capabilities, vec!["vehicle.*".to_string()]);
        assert_eq!(parsed.logic.abi, LogicAbi::WasiPreview2);
        assert_eq!(parsed.perf, PerfLevel::Smooth);
    }
}
