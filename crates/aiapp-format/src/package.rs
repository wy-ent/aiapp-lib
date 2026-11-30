//! `.aiapp` package packaging / parsing.
//!
//! A `.aiapp` package is a directory (or later compressed into a single file); its structure is described in `lib.rs`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::manifest::AppManifest;
use crate::view::{self, PageSource};
use crate::{MANIFEST_FILE, PAGES_DIR, RESOURCES_DIR, WASM_FILE, WIT_DIR};

/// Packaging / parsing error.
#[derive(Debug, thiserror::Error)]
pub enum PackageError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Manifest missing or invalid: {0}")]
    BadManifest(String),
    #[error("WASM entry missing: {0}")]
    MissingWasm(String),
    #[error("Package directory does not exist: {0}")]
    MissingDir(String),
}

/// A parsed `.aiapp` package (in-memory state).
#[derive(Debug, Clone)]
pub struct AiappPackage {
    /// Manifest.
    pub manifest: AppManifest,
    /// WASM bytecode.
    pub wasm: Vec<u8>,
    /// The directory the package is in (if any).
    pub dir: Option<PathBuf>,
    /// Resource files (relative path → contents).
    pub resources: Vec<(String, Vec<u8>)>,
    /// View pages parsed from `pages/` (empty when the package has no UI).
    pub pages: Vec<PageSource>,
    /// Non-fatal view naming issues (legacy extensions, shadowed duplicates, ...).
    pub page_warnings: Vec<String>,
}

impl AiappPackage {
    /// Package a project directory into a `.aiapp` directory (consistent with the `aiapp-build` artifact convention).
    ///
    /// The input project directory should contain `aiapp.json` and the compiled `main.wasm`;
    /// the output is `<parent>/<name>.aiapp/`.
    pub fn package(project_dir: &Path) -> Result<PathBuf, PackageError> {
        let manifest_path = project_dir.join(MANIFEST_FILE);
        if !manifest_path.is_file() {
            return Err(PackageError::BadManifest(
                "aiapp.json is missing from the project directory".into(),
            ));
        }
        let project_name = project_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "app".into());
        let aiapp_dir = project_dir
            .parent()
            .map(|p| p.join(format!("{project_name}.aiapp")))
            .unwrap_or_else(|| PathBuf::from(format!("{project_name}.aiapp")));
        if aiapp_dir.exists() {
            fs::remove_dir_all(&aiapp_dir)?;
        }
        fs::create_dir_all(&aiapp_dir)?;
        fs::copy(&manifest_path, aiapp_dir.join(MANIFEST_FILE))?;

        let wasm_src = project_dir.join(WASM_FILE);
        if wasm_src.is_file() {
            fs::copy(&wasm_src, aiapp_dir.join(WASM_FILE))?;
        }

        // Package the WIT interface definition (a bundled copy, so the package is self-contained).
        let wit_dir = aiapp_dir.join(WIT_DIR);
        fs::create_dir_all(&wit_dir)?;
        fs::write(wit_dir.join("app-host.wit"), crate::wit::APP_HOST_WIT)?;

        // Package the resources directory (if present in the project).
        let src_res = project_dir.join(RESOURCES_DIR);
        if src_res.is_dir() {
            let dst_res = aiapp_dir.join(RESOURCES_DIR);
            copy_dir(&src_res, &dst_res)?;
        }

        // Package the view sources (UI lives in the package, never in the host).
        let src_pages = project_dir.join(PAGES_DIR);
        if src_pages.is_dir() {
            let dst_pages = aiapp_dir.join(PAGES_DIR);
            copy_dir(&src_pages, &dst_pages)?;
            // Import conversion: normalize legacy aliases (`.wxml`/`.wxss`) to `.avml`/`.avss`
            // inside the packaged copy, keeping the originals for auditability.
            view::convert_legacy_pages(&dst_pages)?;
        }

        Ok(aiapp_dir)
    }

    /// Parse a `.aiapp` package from its directory.
    pub fn parse(package_dir: &Path) -> Result<Self, PackageError> {
        if !package_dir.is_dir() {
            return Err(PackageError::MissingDir(package_dir.display().to_string()));
        }
        let manifest_json = fs::read_to_string(package_dir.join(MANIFEST_FILE))
            .map_err(|_| PackageError::BadManifest("aiapp.json is missing".into()))?;
        let manifest = AppManifest::from_json(&manifest_json)
            .map_err(PackageError::BadManifest)?;

        let wasm_path = package_dir.join(&manifest.entry);
        let wasm = fs::read(&wasm_path).map_err(|_| {
            PackageError::MissingWasm(format!("Missing entry file {}", manifest.entry))
        })?;

        let mut resources = Vec::new();
        let res_dir = package_dir.join(RESOURCES_DIR);
        if res_dir.is_dir() {
            collect_dir(&res_dir, &res_dir, &mut resources)?;
        }

        // View sources: `.avml`/`.avss` are canonical, `.wxml`/`.wxss` parse as aliases.
        let mut pages = Vec::new();
        let mut page_warnings = Vec::new();
        let pages_dir = package_dir.join(PAGES_DIR);
        if pages_dir.is_dir() {
            let scan = view::collect_pages(&pages_dir)?;
            pages = scan.pages;
            page_warnings = scan.warnings;
        }

        Ok(AiappPackage {
            manifest,
            wasm,
            dir: Some(package_dir.to_path_buf()),
            resources,
            pages,
            page_warnings,
        })
    }
}

/// Recursively copy a directory.
fn copy_dir(src: &Path, dst: &Path) -> Result<(), std::io::Error> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// Recursively collect resource files (relative path → contents).
fn collect_dir(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) -> Result<(), std::io::Error> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_dir(root, &path, out)?;
        } else {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .into_owned();
            out.push((rel, fs::read(&path)?));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal parsable package with one page using the given markup extension.
    fn write_package(tag: &str, markup_ext: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!("aiapp-pkg-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(PAGES_DIR)).unwrap();

        let manifest = AppManifest::new("demo", "minimal", "demo_app");
        fs::write(dir.join(MANIFEST_FILE), manifest.to_json()).unwrap();
        fs::write(dir.join(WASM_FILE), b"\0asm\x01\0\0\0").unwrap();
        fs::write(dir.join(PAGES_DIR).join(format!("index.{markup_ext}")), "<view/>").unwrap();
        fs::write(dir.join(PAGES_DIR).join("index.avss"), "view{}").unwrap();
        dir
    }

    #[test]
    fn parses_canonical_and_legacy_pages() {
        for ext in ["avml", "wxml"] {
            let dir = write_package(&format!("parse-{ext}"), ext);
            let pkg = AiappPackage::parse(&dir).unwrap();
            assert_eq!(pkg.pages.len(), 1, "markup ext: {ext}");
            let page = &pkg.pages[0];
            assert_eq!(page.route, "index");
            assert_eq!(page.markup.canonical_name, "index.avml");
            assert_eq!(page.markup.legacy_alias, ext == "wxml");
            assert_eq!(page.style.as_ref().unwrap().canonical_name, "index.avss");
            assert!(pkg.page_warnings.is_empty(), "{:?}", pkg.page_warnings);
        }
    }

    #[test]
    fn package_without_pages_still_parses() {
        let mut dir = std::env::temp_dir();
        dir.push(format!("aiapp-pkg-nopages-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let manifest = AppManifest::new("demo", "minimal", "demo_app");
        fs::write(dir.join(MANIFEST_FILE), manifest.to_json()).unwrap();
        fs::write(dir.join(WASM_FILE), b"\0asm\x01\0\0\0").unwrap();

        let pkg = AiappPackage::parse(&dir).unwrap();
        assert!(pkg.pages.is_empty());
    }

    #[test]
    fn packaging_copies_and_normalizes_pages() {
        let project = write_package("pack-wxml", "wxml");
        let packed = AiappPackage::package(&project).unwrap();
        assert!(packed.join(PAGES_DIR).join("index.avml").is_file());
        assert!(packed.join(PAGES_DIR).join("index.wxml").is_file());

        let pkg = AiappPackage::parse(&packed).unwrap();
        assert_eq!(pkg.pages.len(), 1);
        assert!(!pkg.pages[0].markup.legacy_alias);
    }
}
