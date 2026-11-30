//! `.aiapp` package validation: checks package integrity and permission legality before deployment / going live.

use crate::manifest::{permissions, AppManifest};
use crate::wit::HOST_CAPABILITIES;
use crate::MANIFEST_FILE;

/// Validation report: `ok` is whether everything passed, `errors` is the error list, `warnings` the warnings.
#[derive(Debug, Clone, Default)]
pub struct ValidationReport {
    pub ok: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

impl ValidationReport {
    fn push_err(&mut self, msg: String) {
        self.errors.push(msg);
        self.ok = false;
    }
}

/// The known set of legal permissions (declaring an unregistered permission is flagged as a risk warning).
fn known_permissions() -> Vec<&'static str> {
    HOST_CAPABILITIES
        .iter()
        .map(|(name, _)| *name)
        .chain([permissions::NETWORK])
        .collect()
}

/// Validate the manifest itself.
pub fn validate_manifest(manifest: &AppManifest) -> ValidationReport {
    let mut report = ValidationReport { ok: true, ..Default::default() };

    if manifest.app_id.is_empty() {
        report.push_err("app_id must not be empty".into());
    }
    if manifest.name.is_empty() {
        report.push_err("name must not be empty".into());
    }
    if manifest.version.is_empty() {
        report.push_err("version must not be empty".into());
    }
    if manifest.entry.is_empty() {
        report.push_err("entry must not be empty".into());
    }
    // View ABI (docs/spec/html-abi.md): html mode must declare the HTML ABI and a full export table.
    let names = manifest.exports.names();
    if names.iter().any(|n| n.is_empty()) {
        report.push_err("exports.init/action/view must not be empty".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    for name in names {
        if !name.is_empty() && !seen.insert(name) {
            report.push_err(format!("duplicate view export name \"{name}\""));
        }
    }
    if manifest.ui.mode.supports_html() && manifest.abi != crate::manifest::ABI_HTML_V1 {
        report.push_err(format!(
            "E_ABI: ui.mode={} requires abi=\"{}\" (found \"{}\")",
            manifest.ui.mode.as_str(),
            crate::manifest::ABI_HTML_V1,
            manifest.abi
        ));
    }
    if manifest.ui.mode == crate::manifest::UiMode::Tree {
        report.warnings.push(
            "ui.mode=tree: the tree ABI is not finalized yet; only car/OS hosts should call it".into(),
        );
    }
    if manifest.limits.view_bytes == 0 || manifest.limits.state_bytes == 0 {
        report.push_err("limits.viewBytes / limits.stateBytes must be greater than 0".into());
    }
    let known = known_permissions();
    for p in &manifest.permissions {
        if !known.contains(&p.as_str()) {
            report.warnings.push(format!("Permission \"{p}\" is not registered in the standard capability set; the host may refuse to grant it"));
        }
    }
    // Declares permissions but is missing storage (a common omission for data-storing apps)
    if !manifest.permissions.is_empty() && !manifest.has_permission(permissions::STORAGE) {
        report
            .warnings
            .push("The app declares permissions but does not include storage; persisted data may be unavailable".into());
    }
    report
}

/// Validate an entire package directory (manifest + entry WASM present + manifest validation).
pub fn validate_package(dir: &std::path::Path) -> ValidationReport {
    let mut report = ValidationReport { ok: true, ..Default::default() };

    let manifest_path = dir.join(MANIFEST_FILE);
    if !manifest_path.is_file() {
        report.push_err(format!("Missing {MANIFEST_FILE}"));
        return report;
    }
    let manifest = match std::fs::read_to_string(&manifest_path) {
        Ok(s) => match AppManifest::from_json(&s) {
            Ok(m) => m,
            Err(e) => {
                report.push_err(format!("Manifest parse failed: {e}"));
                return report;
            }
        },
        Err(e) => {
            report.push_err(format!("Failed to read manifest: {e}"));
            return report;
        }
    };

    let wasm_path = dir.join(&manifest.entry);
    if !wasm_path.is_file() {
        report.push_err(format!("Missing entry file {}", manifest.entry));
    }

    let manifest_report = validate_manifest(&manifest);
    report.ok = report.ok && manifest_report.ok;
    report.errors.extend(manifest_report.errors);
    report.warnings.extend(manifest_report.warnings);

    // The entry must be WASM bytecode (starts with the magic `\0asm`)
    if let Ok(bytes) = std::fs::read(&wasm_path) {
        let magic_ok = bytes.get(0..4) == Some(b"\0asm");
        if !magic_ok {
            report.push_err(format!("{} is not valid WASM bytecode", manifest.entry));
        }
    }

    // View sources: canonical naming is `.avml`/`.avss`; legacy aliases parse but are flagged.
    let pages_dir = dir.join(crate::PAGES_DIR);
    if pages_dir.is_dir() {
        match crate::view::collect_pages(&pages_dir) {
            Ok(scan) => {
                report.warnings.extend(scan.warnings);
                for legacy in &scan.legacy_files {
                    let canonical = crate::view::canonicalize_file_name(legacy)
                        .map(|c| c.canonical)
                        .unwrap_or_else(|| legacy.clone());
                    report.warnings.push(format!(
                        "view source `pages/{legacy}` uses a legacy extension; normalize to `pages/{canonical}` on import"
                    ));
                }
                // Parse markup and styles so syntax / subset violations surface here with
                // file:line:column instead of at render time.
                for page in &scan.pages {
                    let markup_path = pages_dir.join(&page.markup.source_name);
                    match std::fs::read_to_string(&markup_path) {
                        Ok(source) => {
                            if let Err(e) = crate::view::avml::parse(&source) {
                                report.push_err(format!(
                                    "pages/{}:{}:{}: {} {}",
                                    page.markup.source_name,
                                    e.span.line,
                                    e.span.column,
                                    e.code,
                                    e.message
                                ));
                            }
                        }
                        Err(e) => report.push_err(format!(
                            "pages/{}: failed to read markup: {e}",
                            page.markup.source_name
                        )),
                    }
                    if let Some(style) = &page.style {
                        let style_path = pages_dir.join(&style.source_name);
                        match std::fs::read_to_string(&style_path) {
                            Ok(source) => {
                                match crate::view::avss::parse(&source) {
                                    Ok(sheet) => report.warnings.extend(
                                        sheet
                                            .warnings
                                            .into_iter()
                                            .map(|w| format!("pages/{}: {w}", style.source_name)),
                                    ),
                                    Err(e) => report.push_err(format!(
                                        "pages/{}:{}:{}: {} {}",
                                        style.source_name,
                                        e.span.line,
                                        e.span.column,
                                        e.code,
                                        e.message
                                    )),
                                }
                            }
                            Err(e) => report.push_err(format!(
                                "pages/{}: failed to read style: {e}",
                                style.source_name
                            )),
                        }
                    }
                }
            }
            Err(e) => report.push_err(format!("failed to scan pages/: {e}")),
        }
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_pkg(tag: &str, markup: &str, style: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!("aiapp-validate-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(crate::PAGES_DIR)).unwrap();
        let manifest = AppManifest::new("demo", "minimal", "demo_app");
        std::fs::write(dir.join(crate::MANIFEST_FILE), manifest.to_json()).unwrap();
        std::fs::write(dir.join(crate::WASM_FILE), b"\0asm\x01\0\0\0").unwrap();
        std::fs::write(dir.join(crate::PAGES_DIR).join("index.avml"), markup).unwrap();
        std::fs::write(dir.join(crate::PAGES_DIR).join("index.avss"), style).unwrap();
        dir
    }

    #[test]
    fn clean_package_passes() {
        let dir = temp_pkg(
            "clean",
            "<view class=\"box\"><text>{{title}}</text></view>",
            ".box { padding: 24rpx; display: flex; }",
        );
        let report = validate_package(&dir);
        assert!(report.ok, "{:?}", report.errors);
    }

    #[test]
    fn reports_markup_error_with_location() {
        let dir = temp_pkg("bad-markup", "<view><text></view>", ".box { display: flex; }");
        let report = validate_package(&dir);
        assert!(!report.ok);
        assert!(
            report.errors.iter().any(|e| e.contains("pages/index.avml:1:")
                && e.contains("AVML_MISMATCHED_END_TAG")),
            "{:?}",
            report.errors
        );
    }

    #[test]
    fn reports_style_error_with_location() {
        let dir = temp_pkg("bad-style", "<view class=\"box\"/>", ".box { float: left; }");
        let report = validate_package(&dir);
        assert!(!report.ok);
        assert!(
            report.errors.iter().any(|e| e.contains("pages/index.avss:1:")
                && e.contains("AVSS_UNSUPPORTED_PROPERTY")),
            "{:?}",
            report.errors
        );
    }
}
