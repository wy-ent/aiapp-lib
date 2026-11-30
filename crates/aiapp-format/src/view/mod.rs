//! aiapp view: naming rules for view source files in a `.aiapp` package.
//!
//! The public brand is **`aiapp view`**. Canonical source extensions are:
//!
//! - `.avml` — markup (structure)
//! - `.avss` — style
//!
//! `.wxml` / `.wxss` are **compatibility aliases only** (imported from WeChat mini-program
//! projects). They still parse, but any package that ships them is flagged and should be
//! converted on import so that the canonical names are the single source of truth.
//!
//! Terminology:
//!
//! | Concept | Canonical | Extension | Legacy alias |
//! |---|---|---|---|
//! | aiapp view markup | `pages/<route>.avml` | `.avml` | `.wxml` |
//! | aiapp view style | `pages/<route>.avss` | `.avss` | `.wxss` |
//! | page route | `<route>` (relative path without extension, `/`-separated) | — | — |
//!
//! Import conversion rule: for every legacy file that has no canonical sibling, copy it to
//! the canonical name (`.wxml` → `.avml`, `.wxss` → `.avss`) and keep the original file so the
//! import stays auditable. When both exist, the canonical file wins and the legacy copy is
//! reported as shadowed.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

pub mod avml;
pub mod avss;

pub use avml::{
    components, parse as parse_markup, Attribute, Document, Element, Node, ParseError, Span,
    TextPart,
};
pub use avss::{
    parse as parse_style, rpx_to_px, Compound, Declaration, LengthUnit, Rule, Selector, StyleError,
    StyleSheet, Value, DESIGN_WIDTH_RPX,
};

/// Directory (relative to the package root) holding view source files.
pub const PAGES_DIR: &str = "pages";

/// Canonical markup extension.
pub const VIEW_EXT: &str = "avml";
/// Canonical style extension.
pub const STYLE_EXT: &str = "avss";
/// Legacy markup alias extension (imported from WeChat mini programs).
pub const LEGACY_VIEW_EXT: &str = "wxml";
/// Legacy style alias extension (imported from WeChat mini programs).
pub const LEGACY_STYLE_EXT: &str = "wxss";

/// Kind of a view source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewFileKind {
    /// Markup / structure of a page.
    Markup,
    /// Style sheet of a page.
    Style,
}

impl ViewFileKind {
    /// Canonical extension of this kind.
    pub const fn canonical_ext(self) -> &'static str {
        match self {
            ViewFileKind::Markup => VIEW_EXT,
            ViewFileKind::Style => STYLE_EXT,
        }
    }

    /// Legacy alias extension of this kind.
    pub const fn legacy_ext(self) -> &'static str {
        match self {
            ViewFileKind::Markup => LEGACY_VIEW_EXT,
            ViewFileKind::Style => LEGACY_STYLE_EXT,
        }
    }

    /// Human-readable label used in diagnostics.
    pub const fn label(self) -> &'static str {
        match self {
            ViewFileKind::Markup => "aiapp view markup",
            ViewFileKind::Style => "aiapp view style",
        }
    }
}

/// Result of normalizing an extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NormalizedExtension {
    /// File kind the extension belongs to.
    pub kind: ViewFileKind,
    /// Canonical extension (`avml` / `avss`).
    pub canonical: &'static str,
    /// Whether the input used a legacy alias (`wxml` / `wxss`).
    pub legacy_alias: bool,
}

/// Normalize an extension (with or without the leading dot, case-insensitive).
///
/// Returns `None` for extensions that are not view sources.
pub fn normalize_extension(ext: &str) -> Option<NormalizedExtension> {
    let ext = ext.trim_start_matches('.').to_ascii_lowercase();
    let (kind, legacy_alias) = match ext.as_str() {
        VIEW_EXT => (ViewFileKind::Markup, false),
        LEGACY_VIEW_EXT => (ViewFileKind::Markup, true),
        STYLE_EXT => (ViewFileKind::Style, false),
        LEGACY_STYLE_EXT => (ViewFileKind::Style, true),
        _ => return None,
    };
    Some(NormalizedExtension {
        kind,
        canonical: kind.canonical_ext(),
        legacy_alias,
    })
}

/// A file name normalized to the canonical `aiapp view` naming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalName {
    /// Path relative to `pages/` using the canonical extension.
    pub canonical: String,
    /// Page route: relative path without extension, `/`-separated.
    pub route: String,
    /// File kind (markup / style).
    pub kind: ViewFileKind,
    /// Whether the input used a legacy alias.
    pub legacy_alias: bool,
}

/// Normalize a view source file name (relative to `pages/`).
///
/// `index.wxml` → `index.avml`, `detail/index.WXSS` → `detail/index.avss`.
/// Returns `None` when the name is not a view source file.
pub fn canonicalize_file_name(name: &str) -> Option<CanonicalName> {
    let (dir, file) = match name.rfind('/') {
        Some(i) => (&name[..=i], &name[i + 1..]),
        None => ("", name),
    };
    let dot = file.rfind('.')?;
    let stem = &file[..dot];
    if stem.is_empty() {
        return None;
    }
    let normalized = normalize_extension(&file[dot + 1..])?;
    Some(CanonicalName {
        canonical: format!("{dir}{stem}.{}", normalized.canonical),
        route: format!("{dir}{stem}"),
        kind: normalized.kind,
        legacy_alias: normalized.legacy_alias,
    })
}

/// A view source file as found inside `pages/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewFile {
    /// Actual file name relative to `pages/`.
    pub source_name: String,
    /// Canonicalized file name relative to `pages/`.
    pub canonical_name: String,
    /// Whether the actual file used a legacy alias extension.
    pub legacy_alias: bool,
}

impl ViewFile {
    /// Build a view file from its name relative to `pages/`.
    pub fn from_name(name: &str) -> Option<Self> {
        let canon = canonicalize_file_name(name)?;
        Some(Self {
            source_name: name.to_string(),
            canonical_name: canon.canonical,
            legacy_alias: canon.legacy_alias,
        })
    }
}

/// A page: route + markup + optional style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageSource {
    /// Page route (relative path without extension, `/`-separated).
    pub route: String,
    /// Markup source.
    pub markup: ViewFile,
    /// Style source.
    pub style: Option<ViewFile>,
}

/// Result of scanning a `pages/` directory.
#[derive(Debug, Clone, Default)]
pub struct PageScan {
    /// Pages sorted by route.
    pub pages: Vec<PageSource>,
    /// Non-fatal naming issues (shadowed duplicates, orphan style files, ...).
    pub warnings: Vec<String>,
    /// Files still using a legacy alias extension (candidates for import conversion).
    pub legacy_files: Vec<String>,
}

/// Scan a `pages/` directory and produce normalized pages.
///
/// Only `pages/` is walked; files with other extensions are ignored.
pub fn collect_pages(pages_dir: &Path) -> io::Result<PageScan> {
    let mut names = Vec::new();
    if pages_dir.is_dir() {
        collect_file_names(pages_dir, pages_dir, &mut names)?;
    }
    names.sort();

    let mut pages: BTreeMap<String, PageSource> = BTreeMap::new();
    let mut styles: Vec<(String, CanonicalName)> = Vec::new();
    let mut legacy_files = Vec::new();
    let mut warnings = Vec::new();

    for name in &names {
        let Some(canon) = canonicalize_file_name(name) else {
            continue;
        };
        if canon.legacy_alias {
            legacy_files.push(name.clone());
        }
        let file = ViewFile {
            source_name: name.clone(),
            canonical_name: canon.canonical.clone(),
            legacy_alias: canon.legacy_alias,
        };
        match canon.kind {
            ViewFileKind::Markup => match pages.get_mut(&canon.route) {
                Some(page) if page.markup.legacy_alias && !file.legacy_alias => {
                    warnings.push(format!(
                        "`{}` supersedes legacy `{}` for page \"{}\"",
                        file.source_name, page.markup.source_name, canon.route
                    ));
                    page.markup = file;
                }
                Some(page) if !page.markup.legacy_alias && file.legacy_alias => {
                    warnings.push(format!(
                        "legacy `{}` is shadowed by canonical `{}` for page \"{}\"",
                        file.source_name, page.markup.source_name, canon.route
                    ));
                }
                Some(_) => warnings.push(format!(
                    "duplicate markup for page \"{}\": `{}`",
                    canon.route, file.source_name
                )),
                None => {
                    pages.insert(
                        canon.route.clone(),
                        PageSource {
                            route: canon.route,
                            markup: file,
                            style: None,
                        },
                    );
                }
            },
            ViewFileKind::Style => styles.push((name.clone(), canon)),
        }
    }

    for (name, canon) in styles {
        let file = ViewFile {
            source_name: name,
            canonical_name: canon.canonical.clone(),
            legacy_alias: canon.legacy_alias,
        };
        match pages.get_mut(&canon.route) {
            Some(page) if page.style.is_none() => page.style = Some(file),
            Some(page) if page.style.as_ref().is_some_and(|s| s.legacy_alias) && !file.legacy_alias => {
                warnings.push(format!(
                    "`{}` supersedes legacy `{}` for page \"{}\"",
                    file.source_name,
                    page.style.as_ref().map(|s| s.source_name.as_str()).unwrap_or(""),
                    canon.route
                ));
                page.style = Some(file);
            }
            Some(_) => warnings.push(format!(
                "duplicate style for page \"{}\": `{}`",
                canon.route, file.source_name
            )),
            None => warnings.push(format!(
                "style source `{}` has no matching page markup",
                file.source_name
            )),
        }
    }

    Ok(PageScan {
        pages: pages.into_values().collect(),
        warnings,
        legacy_files,
    })
}

/// Import conversion: copy every legacy-extension file to its canonical name.
///
/// The source file is kept (auditable), conversion is idempotent, and existing canonical
/// files are never overwritten. Returns the canonical names that were created.
pub fn convert_legacy_pages(pages_dir: &Path) -> io::Result<Vec<String>> {
    let scan = collect_pages(pages_dir)?;
    let mut created = Vec::new();
    for legacy in &scan.legacy_files {
        let Some(canon) = canonicalize_file_name(legacy) else {
            continue;
        };
        let from = pages_dir.join(legacy);
        let to = pages_dir.join(&canon.canonical);
        if to.exists() {
            continue;
        }
        fs::copy(&from, &to)?;
        created.push(canon.canonical);
    }
    Ok(created)
}

/// Recursively collect file names relative to `root`, using `/` separators.
fn collect_file_names(root: &Path, dir: &Path, out: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_file_names(root, &path, out)?;
        } else if let Ok(rel) = path.strip_prefix(root) {
            let name = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.push(name);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_pages(tag: &str) -> std::path::PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!("aiapp-view-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn extension_mapping() {
        let avml = normalize_extension("avml").unwrap();
        assert_eq!(avml.kind, ViewFileKind::Markup);
        assert_eq!(avml.canonical, "avml");
        assert!(!avml.legacy_alias);

        let legacy = normalize_extension(".WXML").unwrap();
        assert_eq!(legacy.kind, ViewFileKind::Markup);
        assert_eq!(legacy.canonical, "avml");
        assert!(legacy.legacy_alias);

        assert_eq!(normalize_extension("wxss").unwrap().canonical, "avss");
        assert_eq!(normalize_extension("avss").unwrap().kind, ViewFileKind::Style);
        assert!(normalize_extension("css").is_none());
    }

    #[test]
    fn canonical_names() {
        assert_eq!(canonicalize_file_name("index.wxml").unwrap().canonical, "index.avml");
        assert_eq!(canonicalize_file_name("index.wxml").unwrap().route, "index");
        assert_eq!(
            canonicalize_file_name("detail/index.WXSS").unwrap().canonical,
            "detail/index.avss"
        );
        assert_eq!(
            canonicalize_file_name("detail/index.avml").unwrap(),
            CanonicalName {
                canonical: "detail/index.avml".into(),
                route: "detail/index".into(),
                kind: ViewFileKind::Markup,
                legacy_alias: false,
            }
        );
        assert!(canonicalize_file_name("photo.png").is_none());
        assert!(canonicalize_file_name("index").is_none());
    }

    #[test]
    fn collect_legacy_package() {
        let dir = temp_pages("collect");
        fs::create_dir_all(dir.join("detail")).unwrap();
        fs::write(dir.join("index.wxml"), "<view/>").unwrap();
        fs::write(dir.join("index.wxss"), "view{}").unwrap();
        fs::write(dir.join("detail/index.avml"), "<view/>").unwrap();
        fs::write(dir.join("detail/index.avss"), "view{}").unwrap();
        fs::write(dir.join("photo.png"), b"\x89PNG").unwrap();

        let scan = collect_pages(&dir).unwrap();
        assert_eq!(scan.pages.len(), 2);
        assert_eq!(scan.pages[0].route, "detail/index");
        assert!(!scan.pages[0].markup.legacy_alias);
        assert_eq!(scan.pages[1].markup.canonical_name, "index.avml");
        assert!(scan.pages[1].markup.legacy_alias);
        assert_eq!(scan.legacy_files, vec!["index.wxml", "index.wxss"]);
        assert!(scan.warnings.is_empty());
    }

    #[test]
    fn canonical_wins_over_alias() {
        let dir = temp_pages("shadow");
        fs::write(dir.join("index.wxml"), "<view>legacy</view>").unwrap();
        fs::write(dir.join("index.avml"), "<view>canonical</view>").unwrap();
        fs::write(dir.join("orphan.wxss"), "view{}").unwrap();

        let scan = collect_pages(&dir).unwrap();
        assert_eq!(scan.pages.len(), 1);
        assert_eq!(scan.pages[0].markup.source_name, "index.avml");
        assert!(scan.warnings.iter().any(|w| w.contains("shadowed")));
        assert!(scan.warnings.iter().any(|w| w.contains("no matching page")));
    }

    #[test]
    fn convert_is_idempotent() {
        let dir = temp_pages("convert");
        fs::write(dir.join("index.wxml"), "<view/>").unwrap();
        fs::write(dir.join("index.wxss"), "view{}").unwrap();

        let created = convert_legacy_pages(&dir).unwrap();
        assert_eq!(created, vec!["index.avml", "index.avss"]);
        assert!(dir.join("index.wxml").exists());
        assert!(dir.join("index.avml").exists());

        let again = convert_legacy_pages(&dir).unwrap();
        assert!(again.is_empty());
    }
}
