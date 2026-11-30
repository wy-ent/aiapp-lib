//! HTML view ABI support: static validation, sanitising and semantic-tree extraction.
//!
//! The normative definition is `docs/spec/html-abi.md` (`aiapp-html/1`). Apps built in
//! `ui.mode = "html"` return an HTML fragment from `view()`; this module is the single
//! implementation used by package validation, the market reviewer and every host, so the
//! allowlist cannot drift between platforms.
//!
//! ```text
//! fragment ──parse──▶ tree ──sanitize──▶ [clean html | issues] ──semantic──▶ tree json
//! ```

pub mod parse;
pub mod sanitize;
pub mod semantic;

pub use parse::{collapse_ws, decode_entities, parse_html, Attr, HtmlNode, HtmlNodeKind, Pos};
pub use sanitize::{
    css_is_safe, sanitize_html, HtmlIssue, HtmlLimits, SanitizedView, ViewPolicy, ALLOWED_ATTRS,
    ALLOWED_TAGS, FORBIDDEN_TAGS,
};
pub use semantic::{semantic_json, semantic_tree, SemanticAction, SemanticNode};

use crate::manifest::ViewLimits;

impl From<ViewLimits> for HtmlLimits {
    fn from(limits: ViewLimits) -> Self {
        Self {
            max_bytes: limits.view_bytes,
            max_nodes: sanitize::MAX_NODES,
            max_depth: sanitize::MAX_DEPTH,
        }
    }
}
