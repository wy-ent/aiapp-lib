//! Static validation + sanitising of `view()` HTML fragments (spec §5 / §11).

use std::collections::BTreeSet;

use super::parse::{parse_html, HtmlNode, HtmlNodeKind, Pos, VOID_TAGS};

/// Hard cap on emitted nodes (spec §4.3).
pub const MAX_NODES: usize = 5000;
/// Hard cap on nesting depth (spec §4.3).
pub const MAX_DEPTH: usize = 32;

/// Tags an app may emit (spec §5.1, plus `style` for the inline stylesheet that
/// `style-src 'unsafe-inline'` already permits, and static SVG children).
pub const ALLOWED_TAGS: &[&str] = &[
    "div",
    "span",
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "li",
    "a",
    "button",
    "input",
    "textarea",
    "select",
    "option",
    "img",
    "picture",
    "source",
    "table",
    "thead",
    "tbody",
    "tr",
    "th",
    "td",
    "section",
    "header",
    "footer",
    "main",
    "nav",
    "aside",
    "label",
    "strong",
    "em",
    "code",
    "pre",
    "hr",
    "br",
    "style",
    "svg",
    "g",
    "path",
    "circle",
    "rect",
    "line",
    "polyline",
    "polygon",
    "ellipse",
    "defs",
    "lineargradient",
    "stop",
];

/// Attributes an app may emit (spec §5.1); `data-*` / `aria-*` are always allowed.
pub const ALLOWED_ATTRS: &[&str] = &[
    "class",
    "id",
    "style",
    "role",
    "title",
    "alt",
    "src",
    "href",
    "width",
    "height",
    "type",
    "value",
    "placeholder",
    "disabled",
    "checked",
    "name",
    "for",
    "colspan",
    "rowspan",
    "viewbox",
    "fill",
    "stroke",
    "stroke-width",
    "d",
    "xmlns",
    "preserveaspectratio",
    "x",
    "y",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "points",
    "offset",
    "stop-color",
    "data-preserve-scroll",
    "data-focus-key",
];

/// Tags that are rejected outright, with a more specific audit reason (spec §5.2).
pub const FORBIDDEN_TAGS: &[&str] = &[
    "script", "iframe", "object", "embed", "base", "meta", "link", "form", "frame", "frameset",
    "applet", "noscript", "template", "portal", "video", "audio", "canvas",
];

/// Size limits enforced while sanitising.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HtmlLimits {
    /// Maximum fragment size in bytes.
    pub max_bytes: usize,
    /// Maximum number of nodes.
    pub max_nodes: usize,
    /// Maximum nesting depth.
    pub max_depth: usize,
}

impl Default for HtmlLimits {
    fn default() -> Self {
        Self {
            max_bytes: crate::manifest::DEFAULT_VIEW_BYTES,
            max_nodes: MAX_NODES,
            max_depth: MAX_DEPTH,
        }
    }
}

/// Where resources may point (spec §5.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewPolicy {
    /// Hosts allowed for `src` / `href` / `url()` (`example.com` matches subdomains).
    pub allowed_domains: Vec<String>,
    /// Whether relative paths (`resources/...`) are allowed.
    pub allow_relative: bool,
}

impl Default for ViewPolicy {
    fn default() -> Self {
        Self {
            allowed_domains: Vec::new(),
            allow_relative: true,
        }
    }
}

impl ViewPolicy {
    /// Policy that only accepts local resources.
    pub fn local_only() -> Self {
        Self::default()
    }

    /// Whether an external host is whitelisted.
    pub fn allows_domain(&self, host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        self.allowed_domains.iter().any(|d| {
            let d = d.trim().to_ascii_lowercase();
            !d.is_empty() && (host == d || host.ends_with(&format!(".{d}")))
        })
    }
}

/// One finding produced by the sanitizer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlIssue {
    /// Code from spec §10 (`E_*`) or a warning code (`W_*`).
    pub code: &'static str,
    /// Human-readable explanation.
    pub message: String,
    /// Source position.
    pub pos: Pos,
    /// Whether the host must refuse / strip (errors) or only warn.
    pub blocking: bool,
}

impl HtmlIssue {
    /// Blocking issue.
    pub fn blocking(code: &'static str, pos: Pos, message: String) -> Self {
        Self {
            code,
            message,
            pos,
            blocking: true,
        }
    }

    /// Non-blocking audit warning.
    pub fn warning(code: &'static str, pos: Pos, message: String) -> Self {
        Self {
            code,
            message,
            pos,
            blocking: false,
        }
    }
}

impl std::fmt::Display for HtmlIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let level = if self.blocking { "error" } else { "warn" };
        write!(f, "{}: {}: {} {}", self.pos, level, self.code, self.message)
    }
}

/// Result of sanitising one fragment.
#[derive(Debug, Clone)]
pub struct SanitizedView {
    /// Re-serialised HTML built only from allowed nodes / attributes.
    pub html: String,
    /// Sanitised tree (source for the semantic tree).
    pub root: HtmlNode,
    /// Every finding, in source order.
    pub issues: Vec<HtmlIssue>,
    /// Whether the fragment was cut by a limit.
    pub truncated: bool,
    /// Emitted node count.
    pub nodes: usize,
    /// Maximum depth reached.
    pub depth: usize,
    /// Input size in bytes.
    pub bytes: usize,
}

impl SanitizedView {
    /// Whether the fragment is publishable (no blocking issue, no truncation).
    pub fn ok(&self) -> bool {
        !self.truncated && !self.issues.iter().any(|i| i.blocking)
    }

    /// Blocking issues only.
    pub fn errors(&self) -> impl Iterator<Item = &HtmlIssue> {
        self.issues.iter().filter(|i| i.blocking)
    }

    /// Warnings only.
    pub fn warnings(&self) -> impl Iterator<Item = &HtmlIssue> {
        self.issues.iter().filter(|i| !i.blocking)
    }
}

/// Validate and sanitise a `view()` output fragment.
pub fn sanitize_html(src: &str, limits: &HtmlLimits, policy: &ViewPolicy) -> SanitizedView {
    let mut issues = Vec::new();
    let mut bytes = src.len();
    let mut truncated = false;

    let input = if src.len() > limits.max_bytes {
        let cut = floor_char_boundary(src, limits.max_bytes);
        bytes = cut;
        truncated = true;
        issues.push(HtmlIssue::blocking(
            "E_VIEW_TOO_LARGE",
            Pos::start(),
            format!("view exceeded {} bytes and was truncated", limits.max_bytes),
        ));
        &src[..cut]
    } else {
        src
    };

    let (root, parse_issues) = parse_html(input);
    issues.extend(parse_issues);

    let mut sanitizer = Sanitizer {
        limits,
        policy,
        issues,
        truncated,
        nodes: 0,
        depth: 1,
        budget_hit: false,
    };
    let root = sanitizer.clean(&root, 1);
    let root = root.unwrap_or_else(|| HtmlNode::element("#root", Vec::new(), Pos::start()));

    let mut html = String::new();
    render(&root, &mut html);

    SanitizedView {
        html,
        root,
        issues: sanitizer.issues,
        truncated: sanitizer.truncated,
        nodes: sanitizer.nodes,
        depth: sanitizer.depth,
        bytes,
    }
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

struct Sanitizer<'a> {
    limits: &'a HtmlLimits,
    policy: &'a ViewPolicy,
    issues: Vec<HtmlIssue>,
    truncated: bool,
    nodes: usize,
    depth: usize,
    budget_hit: bool,
}

impl Sanitizer<'_> {
    fn over_budget(&mut self, pos: Pos) {
        if !self.budget_hit {
            self.budget_hit = true;
            self.truncated = true;
            self.issues.push(HtmlIssue::blocking(
                "E_VIEW_TOO_LARGE",
                pos,
                format!(
                    "view exceeded {} nodes; remaining content was dropped",
                    self.limits.max_nodes
                ),
            ));
        }
    }

    fn clean(&mut self, node: &HtmlNode, depth: usize) -> Option<HtmlNode> {
        if self.budget_hit {
            return None;
        }
        self.depth = self.depth.max(depth);
        if depth > self.limits.max_depth {
            self.truncated = true;
            self.issues.push(HtmlIssue::blocking(
                "E_VIEW_TOO_LARGE",
                node.pos,
                format!("nesting deeper than {} was dropped", self.limits.max_depth),
            ));
            return None;
        }
        self.nodes += 1;
        if self.nodes > self.limits.max_nodes {
            self.over_budget(node.pos);
            return None;
        }

        match &node.kind {
            HtmlNodeKind::Text(_) => Some(node.clone()),
            HtmlNodeKind::Element { tag, attrs, .. } => {
                if tag == "#root" {
                    let mut root = node.clone();
                    root.children = self.clean_children(node, depth);
                    return Some(root);
                }
                if FORBIDDEN_TAGS.contains(&tag.as_str()) {
                    self.issues.push(HtmlIssue::blocking(
                        "E_BAD_HTML",
                        node.pos,
                        format!("<{tag}> is not allowed in a view fragment"),
                    ));
                    return None;
                }
                if !ALLOWED_TAGS.contains(&tag.as_str()) {
                    self.issues.push(HtmlIssue::blocking(
                        "E_BAD_HTML",
                        node.pos,
                        format!("unknown tag <{tag}> was stripped"),
                    ));
                    return None;
                }

                let mut kept = Vec::new();
                for attr in attrs {
                    if let Some(a) = self.clean_attr(tag, attr) {
                        kept.push(a);
                    }
                }

                if tag == "img"
                    && !kept
                        .iter()
                        .any(|a| a.name == "alt" || a.name == "aria-label")
                {
                    self.issues.push(HtmlIssue::warning(
                        "W_MISSING_ALT",
                        node.pos,
                        "img without alt / aria-label".into(),
                    ));
                }
                if tag == "input"
                    && !kept
                        .iter()
                        .any(|a| a.name == "aria-label" || a.name == "id")
                {
                    self.issues.push(HtmlIssue::warning(
                        "W_INPUT_NO_LABEL",
                        node.pos,
                        "input without aria-label or id/label".into(),
                    ));
                }
                if tag == "style" {
                    let css = node.text_content();
                    if let Err(reason) = css_is_safe(&css, self.policy) {
                        self.issues.push(HtmlIssue::blocking(
                            "E_BAD_HTML",
                            node.pos,
                            format!("<style> rejected: {reason}"),
                        ));
                        return None;
                    }
                }
                if tag == "a" && kept.iter().any(|a| a.name == "href") {
                    // Links never navigate by default; the app must emit an openLink action.
                    if !kept.iter().any(|a| a.name == "data-action") {
                        self.issues.push(HtmlIssue::warning(
                            "W_LINK_WITHOUT_ACTION",
                            node.pos,
                            "a[href] without data-action will not navigate".into(),
                        ));
                    }
                }

                let mut cleaned = HtmlNode::element(tag, kept, node.pos);
                cleaned.children = self.clean_children(node, depth);
                Some(cleaned)
            }
        }
    }

    fn clean_children(&mut self, node: &HtmlNode, depth: usize) -> Vec<HtmlNode> {
        let mut out = Vec::new();
        for child in &node.children {
            if let Some(cleaned) = self.clean(child, depth + 1) {
                out.push(cleaned);
            }
        }
        out
    }

    fn clean_attr(&mut self, tag: &str, attr: &super::Attr) -> Option<super::Attr> {
        let name = attr.name.as_str();
        if is_event_attr(name) {
            self.issues.push(HtmlIssue::blocking(
                "E_BAD_HTML",
                attr.pos,
                format!("event handler attribute `{name}` was stripped"),
            ));
            return None;
        }
        let is_custom = name.starts_with("data-") || name.starts_with("aria-");
        if !is_custom && !ALLOWED_ATTRS.contains(&name) {
            self.issues.push(HtmlIssue::blocking(
                "E_BAD_HTML",
                attr.pos,
                format!("attribute `{name}` is not allowed"),
            ));
            return None;
        }

        match name {
            "style" => match css_is_safe(&attr.value, self.policy) {
                Ok(()) => Some(attr.clone()),
                Err(reason) => {
                    self.issues.push(HtmlIssue::blocking(
                        "E_BAD_HTML",
                        attr.pos,
                        format!("inline style rejected: {reason}"),
                    ));
                    None
                }
            },
            "href" | "src" => match self.check_url(&attr.value) {
                UrlCheck::Ok => Some(attr.clone()),
                UrlCheck::Blocked(code, reason) => {
                    self.issues
                        .push(HtmlIssue::blocking(code, attr.pos, reason));
                    None
                }
            },
            "data-action" => {
                if attr.value.trim().is_empty() {
                    self.issues.push(HtmlIssue::blocking(
                        "E_ACTION_ARGS",
                        attr.pos,
                        "data-action must not be empty".into(),
                    ));
                    None
                } else {
                    Some(attr.clone())
                }
            }
            "data-args" => match serde_json::from_str::<serde_json::Value>(&attr.value) {
                Ok(serde_json::Value::Object(map))
                    if map.values().all(|v| {
                        v.is_string() || v.is_number() || v.is_boolean() || v.is_null()
                    }) =>
                {
                    Some(attr.clone())
                }
                _ => {
                    self.issues.push(HtmlIssue::blocking(
                        "E_ACTION_ARGS",
                        attr.pos,
                        "data-args must be a JSON object with scalar values".into(),
                    ));
                    None
                }
            },
            "type" if tag == "input" => {
                let ty = attr.value.to_ascii_lowercase();
                if [
                    "checkbox", "radio", "text", "password", "number", "search", "email", "tel",
                ]
                .contains(&ty.as_str())
                {
                    Some(attr.clone())
                } else {
                    self.issues.push(HtmlIssue::blocking(
                        "E_BAD_HTML",
                        attr.pos,
                        format!("input type `{ty}` is not allowed in v1"),
                    ));
                    None
                }
            }
            _ => Some(attr.clone()),
        }
    }

    fn check_url(&self, raw: &str) -> UrlCheck {
        let url = raw.trim();
        let lower = url.to_ascii_lowercase();
        if lower.is_empty() {
            return UrlCheck::Ok;
        }
        if lower.starts_with('#') {
            return UrlCheck::Ok;
        }
        if lower.starts_with("javascript:") || lower.starts_with("data:text/html") {
            return UrlCheck::Blocked("E_BAD_URL", format!("URL scheme rejected: {url}"));
        }
        if lower.starts_with("data:") {
            return UrlCheck::Ok;
        }
        let host = if let Some(rest) = lower.strip_prefix("https://") {
            rest
        } else if let Some(rest) = lower.strip_prefix("http://") {
            rest
        } else if let Some(rest) = lower.strip_prefix("//") {
            rest
        } else {
            if !self.policy.allow_relative {
                return UrlCheck::Blocked("E_BAD_URL", format!("relative URL not allowed: {url}"));
            }
            return UrlCheck::Ok;
        };
        let host = host.split(['/', '?', '#']).next().unwrap_or("");
        let host = host.rsplit('@').next().unwrap_or(host);
        let host = host.split(':').next().unwrap_or(host);
        if self.policy.allows_domain(host) {
            UrlCheck::Ok
        } else {
            UrlCheck::Blocked(
                "E_EXTERNAL_URL",
                format!("external host `{host}` is not in permissions.network.domains"),
            )
        }
    }
}

enum UrlCheck {
    Ok,
    Blocked(&'static str, String),
}

fn is_event_attr(name: &str) -> bool {
    // `onclick`, `onerror`, ... — the prefix check is enough, the allowlist already
    // excludes anything starting with `on`.
    let bytes = name.as_bytes();
    bytes.len() > 2 && bytes[0] == b'o' && bytes[1] == b'n' && bytes[2].is_ascii_alphabetic()
}

/// CSS safety check for `style` attributes and `<style>` blocks (spec §5.2).
pub fn css_is_safe(css: &str, policy: &ViewPolicy) -> Result<(), String> {
    let lower = css.to_ascii_lowercase();
    if lower.contains("@import") {
        return Err("@import is not allowed".into());
    }
    for token in ["expression(", "behavior:", "-moz-binding", "javascript:"] {
        if lower.contains(token) {
            return Err(format!("`{token}` is not allowed"));
        }
    }
    let mut rest = lower.as_str();
    while let Some(idx) = rest.find("url(") {
        let after = &rest[idx + 4..];
        let end = after.find(')').unwrap_or(after.len());
        let raw = after[..end].trim().trim_matches(['"', '\'']).to_string();
        let host = raw
            .strip_prefix("https://")
            .or_else(|| raw.strip_prefix("http://"))
            .or_else(|| raw.strip_prefix("//"));
        match host {
            Some(h) => {
                let h = h.split(['/', '?', '#']).next().unwrap_or("");
                if !policy.allows_domain(h) {
                    return Err(format!("external resource `{h}` is not whitelisted"));
                }
            }
            None => {
                let trimmed = raw.trim();
                if trimmed.starts_with("data:image/") {
                    // inline images are fine
                } else if trimmed.starts_with("javascript:")
                    || trimmed.starts_with("data:text/html")
                {
                    return Err("unsafe url() scheme".into());
                } else if !policy.allow_relative
                    && !trimmed.is_empty()
                    && !trimmed.starts_with("data:")
                    && !trimmed.starts_with('#')
                {
                    return Err(format!("relative url() not allowed: {trimmed}"));
                }
            }
        }
        rest = &after[end.min(after.len())..];
    }
    Ok(())
}

fn render(node: &HtmlNode, out: &mut String) {
    match &node.kind {
        HtmlNodeKind::Text(text) => escape_text(text, out),
        HtmlNodeKind::Element {
            tag,
            attrs,
            self_closing,
        } => {
            if tag == "#root" {
                for child in &node.children {
                    render(child, out);
                }
                return;
            }
            out.push('<');
            out.push_str(tag);
            for attr in attrs {
                out.push(' ');
                out.push_str(&attr.name);
                if !attr.value.is_empty() {
                    out.push_str("=\"");
                    escape_attr(&attr.value, out);
                    out.push('"');
                }
            }
            out.push('>');
            let void = *self_closing || VOID_TAGS.contains(&tag.as_str());
            if !void {
                if tag == "style" {
                    // CSS is not HTML text: emit it verbatim so `>` / `&` survive.
                    for child in &node.children {
                        if let HtmlNodeKind::Text(text) = &child.kind {
                            out.push_str(text);
                        }
                    }
                } else {
                    for child in &node.children {
                        render(child, out);
                    }
                }
                out.push_str("</");
                out.push_str(tag);
                out.push('>');
            }
        }
    }
}

fn escape_text(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
}

fn escape_attr(value: &str, out: &mut String) {
    for c in value.chars() {
        match c {
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
}

/// Convenience: collect blocking issue codes (used by tests / CLI).
pub fn blocking_codes(view: &SanitizedView) -> BTreeSet<&'static str> {
    view.errors().map(|i| i.code).collect()
}

/// Convenience: whether the fragment contains any interactive element.
pub fn has_actions(view: &SanitizedView) -> bool {
    fn walk(node: &HtmlNode) -> bool {
        if node.attr("data-action").is_some() {
            return true;
        }
        node.children.iter().any(walk)
    }
    walk(&view.root)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sanitize(src: &str) -> SanitizedView {
        sanitize_html(src, &HtmlLimits::default(), &ViewPolicy::local_only())
    }

    #[test]
    fn clean_fragment_roundtrips() {
        let view = sanitize(
            "<div class=\"page\"><h1>我的待办</h1><ul><li data-action=\"toggle\" data-args='{\"id\":\"a1\"}'>完成周报</li></ul><button data-action=\"add\">新增</button></div>",
        );
        assert!(view.ok(), "{:?}", view.issues);
        assert!(view.html.contains("<h1>我的待办</h1>"));
        assert!(view.html.contains("data-action=\"toggle\""));
        assert_eq!(view.nodes, 9);
        assert!(view.depth >= 3);
    }

    #[test]
    fn strips_scripts_and_event_handlers() {
        let view = sanitize("<div onclick=\"alert(1)\"><script>alert(1)</script><img src=\"x.png\" onerror=\"alert(1)\" alt=\"x\"></div>");
        assert!(!view.ok());
        assert_eq!(blocking_codes(&view).len(), 1);
        assert!(view.issues.iter().any(|i| i.code == "E_BAD_HTML"));
        assert!(!view.html.contains("script"));
        assert!(!view.html.contains("onclick"));
        assert!(!view.html.contains("onerror"));
    }

    #[test]
    fn blocks_unsafe_and_external_urls() {
        let policy = ViewPolicy {
            allowed_domains: vec!["cdn.example.com".into()],
            allow_relative: true,
        };
        let view = sanitize_html(
            "<a href=\"javascript:alert(1)\">x</a><img src=\"https://evil.test/a.png\" alt=\"a\"><img src=\"https://cdn.example.com/a.png\" alt=\"b\">",
            &HtmlLimits::default(),
            &policy,
        );
        assert!(view.issues.iter().any(|i| i.code == "E_BAD_URL"));
        assert!(view.issues.iter().any(|i| i.code == "E_EXTERNAL_URL"));
        assert!(!view.html.contains("javascript:"));
        assert!(!view.html.contains("evil.test"));
        assert!(view.html.contains("cdn.example.com"));
    }

    #[test]
    fn rejects_bad_action_args() {
        let view = sanitize("<button data-action=\"go\" data-args=\"not-json\">go</button>");
        assert!(view.issues.iter().any(|i| i.code == "E_ACTION_ARGS"));
        assert!(!view.html.contains("data-args"));
        assert!(view.html.contains("data-action=\"go\""));
    }

    #[test]
    fn truncates_oversized_views() {
        let limits = HtmlLimits {
            max_bytes: 64,
            ..HtmlLimits::default()
        };
        let src = format!("<div>{}</div>", "x".repeat(200));
        let view = sanitize_html(&src, &limits, &ViewPolicy::local_only());
        assert!(view.truncated);
        assert!(view.issues.iter().any(|i| i.code == "E_VIEW_TOO_LARGE"));
        assert_eq!(view.bytes, 64);
    }

    #[test]
    fn limits_node_count_and_depth() {
        let limits = HtmlLimits {
            max_nodes: 3,
            ..HtmlLimits::default()
        };
        let view = sanitize_html(
            "<div><p><span>a</span></p></div>",
            &limits,
            &ViewPolicy::local_only(),
        );
        assert!(view.truncated);
        assert!(view.nodes <= limits.max_nodes + 1);

        let deep = "<div>".repeat(40) + &"</div>".repeat(40);
        let view = sanitize(&deep);
        assert!(view.issues.iter().any(|i| i.code == "E_VIEW_TOO_LARGE"));
    }

    #[test]
    fn rejects_css_escapes() {
        let view = sanitize("<style>@import url(https://evil.test/x.css);</style><div style=\"background:url(javascript:x)\">a</div>");
        assert!(
            view.issues
                .iter()
                .filter(|i| i.code == "E_BAD_HTML")
                .count()
                >= 2
        );
        assert!(!view.html.contains("@import"));
        assert!(!view.html.contains("javascript:"));
    }

    #[test]
    fn allows_whitelisted_css_urls() {
        let policy = ViewPolicy {
            allowed_domains: vec!["cdn.example.com".into()],
            allow_relative: true,
        };
        let view = sanitize_html(
            "<style>.a{background:url(https://cdn.example.com/bg.png)}</style>",
            &HtmlLimits::default(),
            &policy,
        );
        assert!(view.ok(), "{:?}", view.issues);
    }

    #[test]
    fn spec_example_passes() {
        let src = "<div class=\"page\"><h1>我的待办</h1><ul><li data-action=\"toggle\" data-args='{\"id\":\"a1\"}'>完成周报</li></ul><button data-action=\"add\">新增待办</button></div>";
        let view = sanitize(src);
        assert!(view.ok(), "{:?}", view.issues);
        assert!(has_actions(&view));
    }
}
