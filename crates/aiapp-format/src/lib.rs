//! aiapp-format: the authoritative definition of the unified app package format (`.aiapp`).
//!
//! A `.aiapp` package = manifest (`aiapp.json`) + WASM bytecode (`main.wasm`)
//! + WIT interface definition (`wit/`, the communication contract between the app and the host)
//! + resource files (`resources/`).
//!
//! ```text
//! <name>.aiapp/
//!   aiapp.json      # manifest: metadata / permission declarations / entry / WIT version
//!   main.wasm       # business logic (MoonBit → WASM bytecode)
//!   pages/          # optional UI: aiapp view sources (`*.avml` markup + `*.avss` style)
//!   wit/
//!     app-host.wit  # app–host communication contract (WIT interface)
//!   resources/      # optional resources (images, styles, etc.)
//! ```
//!
//! This crate only handles the format (description / packaging / parsing / validation), not execution;
//! execution is handled by `aiapp-engine` (lightweight runtime).

pub mod html;
pub mod manifest;
pub mod package;
pub mod validate;
pub mod view;
pub mod wit;

pub use html::{
    HtmlIssue, HtmlLimits, SanitizedView, SemanticNode, ViewPolicy, sanitize_html, semantic_json,
    semantic_tree,
};
pub use manifest::{
    ABI_HTML_V1, AppManifest, LogicAbi, LogicConfig, Orientation, PerfLevel, UiConfig, UiMode,
    ViewExports, ViewLimits, UI_FRAMEWORK_VIEW,
};
pub use package::{AiappPackage, PackageError};
pub use validate::{ValidationReport, validate_package};
pub use view::{
    PageScan, PageSource, ViewFile, ViewFileKind, convert_legacy_pages, normalize_extension,
    PAGES_DIR,
};
pub use view::parse_markup;
pub use view::avml::{
    components, Attribute, Document, Element, Node, ParseError, Span, TextPart,
};
pub use view::parse_style;
pub use view::avss::{
    Compound, Declaration, LengthUnit, Rule, Selector, StyleError, StyleSheet, Value,
    DESIGN_WIDTH_RPX, rpx_to_px,
};
pub use wit::{APP_HOST_WIT, HOST_CAPABILITIES, WIT_VERSION};

/// Manifest file name of a `.aiapp` package.
pub const MANIFEST_FILE: &str = "aiapp.json";
/// WASM entry file name of a `.aiapp` package.
pub const WASM_FILE: &str = "main.wasm";
/// WIT interface directory of a `.aiapp` package.
pub const WIT_DIR: &str = "wit";
/// Resources directory of a `.aiapp` package.
pub const RESOURCES_DIR: &str = "resources";
