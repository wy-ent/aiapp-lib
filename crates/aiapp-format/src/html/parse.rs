//! Minimal, dependency-free HTML parser for app view fragments (`aiapp-html/1`).
//!
//! This is not a browser parser: it only needs to be good enough for the subset in
//! `docs/spec/html-abi.md` §5. Unclosed tags are tolerated and auto-closed at EOF
//! (recorded as `W_UNCLOSED_TAG`); mismatched end tags are recorded and ignored.

use super::HtmlIssue;

/// 1-based line / column in the source fragment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pos {
    /// Line number, starting at 1.
    pub line: u32,
    /// Column number in characters, starting at 1.
    pub column: u32,
}

impl Pos {
    /// First position of a fragment.
    pub const fn start() -> Self {
        Self { line: 1, column: 1 }
    }
}

impl std::fmt::Display for Pos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.line, self.column)
    }
}

/// One attribute of an element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attr {
    /// Lower-cased attribute name.
    pub name: String,
    /// Raw value (entities are not decoded here).
    pub value: String,
    /// Position of the attribute name.
    pub pos: Pos,
}

/// Element or text node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HtmlNodeKind {
    /// An element with its attributes.
    Element {
        /// Lower-cased tag name.
        tag: String,
        /// Attributes in source order.
        attrs: Vec<Attr>,
        /// Self-closing (`<br>` / `<img/>`).
        self_closing: bool,
    },
    /// Raw text between tags.
    Text(String),
}

/// A node of the parsed fragment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlNode {
    /// Node payload.
    pub kind: HtmlNodeKind,
    /// Position where the node starts.
    pub pos: Pos,
    /// Child nodes.
    pub children: Vec<HtmlNode>,
}

impl HtmlNode {
    /// Build an element node.
    pub fn element(tag: &str, attrs: Vec<Attr>, pos: Pos) -> Self {
        Self {
            kind: HtmlNodeKind::Element {
                tag: tag.to_string(),
                attrs,
                self_closing: false,
            },
            pos,
            children: Vec::new(),
        }
    }

    /// Build a text node.
    pub fn text(text: &str, pos: Pos) -> Self {
        Self {
            kind: HtmlNodeKind::Text(text.to_string()),
            pos,
            children: Vec::new(),
        }
    }

    /// Tag name of an element.
    pub fn tag(&self) -> Option<&str> {
        match &self.kind {
            HtmlNodeKind::Element { tag, .. } => Some(tag),
            HtmlNodeKind::Text(_) => None,
        }
    }

    /// Attribute list of an element.
    pub fn attrs(&self) -> &[Attr] {
        match &self.kind {
            HtmlNodeKind::Element { attrs, .. } => attrs,
            HtmlNodeKind::Text(_) => &[],
        }
    }

    /// Value of one attribute.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs()
            .iter()
            .find(|a| a.name == name)
            .map(|a| a.value.as_str())
    }

    /// Whether the attribute is present (value may be empty).
    pub fn has_attr(&self, name: &str) -> bool {
        self.attrs().iter().any(|a| a.name == name)
    }

    /// Collapsed, entity-decoded text of this node and its descendants.
    pub fn text_content(&self) -> String {
        let mut raw = String::new();
        self.collect_text(&mut raw);
        collapse_ws(&decode_entities(&raw))
    }

    fn collect_text(&self, out: &mut String) {
        match &self.kind {
            HtmlNodeKind::Text(text) => out.push_str(text),
            HtmlNodeKind::Element { tag, .. } => {
                if tag == "br" {
                    out.push(' ');
                }
                for child in &self.children {
                    child.collect_text(out);
                }
            }
        }
    }
}

/// Tags that never have children.
pub(crate) const VOID_TAGS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// Collapse runs of whitespace into single spaces and trim.
pub fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Decode the small set of HTML entities that can appear in generated fragments.
pub fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(idx) = rest.find('&') {
        out.push_str(&rest[..idx]);
        let tail = &rest[idx..];
        let semi = tail.find(';').filter(|end| *end <= 10);
        let Some(end) = semi else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let entity = &tail[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            _ => entity
                .strip_prefix('#')
                .and_then(|num| {
                    if let Some(hex) = num.strip_prefix(['x', 'X']) {
                        u32::from_str_radix(hex, 16).ok()
                    } else {
                        num.parse::<u32>().ok()
                    }
                })
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Parse a fragment into a `#root` tree.
pub fn parse_html(src: &str) -> (HtmlNode, Vec<HtmlIssue>) {
    Parser::new(src).run()
}

struct Parser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    line_starts: Vec<usize>,
    i: usize,
    issues: Vec<HtmlIssue>,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        let mut line_starts = vec![0];
        for (idx, b) in src.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(idx + 1);
            }
        }
        Self {
            src,
            bytes: src.as_bytes(),
            line_starts,
            i: 0,
            issues: Vec::new(),
        }
    }

    fn pos(&self, at: usize) -> Pos {
        let at = at.min(self.src.len());
        let line_idx = match self.line_starts.binary_search(&at) {
            Ok(idx) => idx,
            Err(idx) => idx - 1,
        };
        let column = self.src[self.line_starts[line_idx]..at].chars().count() + 1;
        Pos {
            line: line_idx as u32 + 1,
            column: column as u32,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.i).copied()
    }

    fn at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.i + offset).copied()
    }

    fn starts_with(&self, pat: &str) -> bool {
        self.src[self.i..].starts_with(pat)
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if b.is_ascii_whitespace() {
                self.i += 1;
            } else {
                break;
            }
        }
    }

    fn parse_name(&mut self) -> String {
        let start = self.i;
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.') {
                self.i += 1;
            } else {
                break;
            }
        }
        self.src[start..self.i].to_ascii_lowercase()
    }

    fn parse_value(&mut self) -> String {
        match self.peek() {
            Some(q @ (b'"' | b'\'')) => {
                self.i += 1;
                let start = self.i;
                while let Some(b) = self.peek() {
                    if b == q {
                        let value = self.src[start..self.i].to_string();
                        self.i += 1;
                        return value;
                    }
                    self.i += 1;
                }
                self.src[start..].to_string()
            }
            _ => {
                let start = self.i;
                while let Some(b) = self.peek() {
                    if b.is_ascii_whitespace() || b == b'>' {
                        break;
                    }
                    self.i += 1;
                }
                self.src[start..self.i].to_string()
            }
        }
    }

    fn skip_to_gt(&mut self) {
        while let Some(b) = self.peek() {
            self.i += 1;
            if b == b'>' {
                break;
            }
        }
    }

    fn parse_attrs(&mut self, _tag_pos: Pos) -> (Vec<Attr>, bool) {
        let mut attrs = Vec::new();
        let mut self_closing = false;
        loop {
            self.skip_ws();
            match self.peek() {
                None => break,
                Some(b'>') => {
                    self.i += 1;
                    break;
                }
                Some(b'/') => {
                    if self.at(1) == Some(b'>') {
                        self.i += 2;
                        self_closing = true;
                        break;
                    }
                    self.i += 1;
                }
                Some(_) => {
                    let attr_pos = self.pos(self.i);
                    let name = self.parse_name();
                    if name.is_empty() {
                        self.i += 1;
                        continue;
                    }
                    self.skip_ws();
                    let value = if self.peek() == Some(b'=') {
                        self.i += 1;
                        self.skip_ws();
                        self.parse_value()
                    } else {
                        String::new()
                    };
                    attrs.push(Attr {
                        name,
                        value,
                        pos: attr_pos,
                    });
                }
            }
        }
        (attrs, self_closing)
    }

    fn close_element(&mut self, stack: &mut Vec<HtmlNode>, name: &str, pos: Pos) {
        let found = stack.iter().rposition(|n| n.tag() == Some(name));
        let Some(idx) = found else {
            self.issues.push(HtmlIssue::blocking(
                "E_BAD_HTML",
                pos,
                format!("unexpected end tag </{name}>"),
            ));
            return;
        };
        while stack.len() > idx + 1 {
            let node = stack.pop().expect("stack has a node above the match");
            let tag = node.tag().unwrap_or("?").to_string();
            self.issues.push(HtmlIssue::warning(
                "W_UNCLOSED_TAG",
                node.pos,
                format!("<{tag}> was auto-closed by its parent's end tag"),
            ));
            if let Some(parent) = stack.last_mut() {
                parent.children.push(node);
            }
        }
        let node = stack.pop().expect("matched element is on the stack");
        if let Some(parent) = stack.last_mut() {
            parent.children.push(node);
        }
    }

    fn run(mut self) -> (HtmlNode, Vec<HtmlIssue>) {
        let mut stack: Vec<HtmlNode> = vec![HtmlNode::element("#root", Vec::new(), Pos::start())];

        while self.i < self.bytes.len() {
            if self.bytes[self.i] != b'<' {
                let start = self.i;
                while self.i < self.bytes.len() && self.bytes[self.i] != b'<' {
                    self.i += 1;
                }
                let raw = &self.src[start..self.i];
                if !raw.trim().is_empty() {
                    let pos = self.pos(start);
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(HtmlNode::text(raw, pos));
                    }
                }
                continue;
            }

            if self.starts_with("<!--") {
                let rest = &self.src[self.i + 4..];
                match rest.find("-->") {
                    Some(end) => self.i += 4 + end + 3,
                    None => self.i = self.bytes.len(),
                }
                continue;
            }
            if self.starts_with("</") {
                let pos = self.pos(self.i);
                self.i += 2;
                let name = self.parse_name();
                self.skip_to_gt();
                if name.is_empty() {
                    self.issues.push(HtmlIssue::blocking(
                        "E_BAD_HTML",
                        pos,
                        "empty end tag".into(),
                    ));
                } else {
                    self.close_element(&mut stack, &name, pos);
                }
                continue;
            }
            if self.at(1) == Some(b'!') || self.at(1) == Some(b'?') {
                self.skip_to_gt();
                continue;
            }

            let pos = self.pos(self.i);
            self.i += 1;
            let name = self.parse_name();
            if name.is_empty() {
                self.issues.push(HtmlIssue::blocking(
                    "E_BAD_HTML",
                    pos,
                    "stray '<' that does not start a tag".into(),
                ));
                continue;
            }
            let (attrs, explicit_close) = self.parse_attrs(pos);
            let is_void = VOID_TAGS.contains(&name.as_str());
            let mut node = HtmlNode::element(&name, attrs, pos);
            if let HtmlNodeKind::Element { self_closing, .. } = &mut node.kind {
                *self_closing = is_void || explicit_close;
            }
            if is_void || explicit_close {
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                }
            } else {
                stack.push(node);
            }
        }

        while stack.len() > 1 {
            let node = stack.pop().expect("stack has more than the root");
            let tag = node.tag().unwrap_or("?").to_string();
            self.issues.push(HtmlIssue::warning(
                "W_UNCLOSED_TAG",
                node.pos,
                format!("<{tag}> was not closed; auto-closed at end of fragment"),
            ));
            if let Some(parent) = stack.last_mut() {
                parent.children.push(node);
            }
        }
        let root = stack.pop().expect("root remains");
        (root, self.issues)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_elements_and_text() {
        let (root, issues) = parse_html("<div class=\"a\"><p>hi</p><br></div>");
        assert!(issues.is_empty(), "{issues:?}");
        let div = &root.children[0];
        assert_eq!(div.tag(), Some("div"));
        assert_eq!(div.attr("class"), Some("a"));
        assert_eq!(div.children[0].tag(), Some("p"));
        assert_eq!(div.children[0].text_content(), "hi");
        assert_eq!(div.children[1].tag(), Some("br"));
    }

    #[test]
    fn tolerates_unclosed_and_mismatched_tags() {
        let (root, issues) = parse_html("<div><span>hi</div></p>");
        assert_eq!(root.children[0].tag(), Some("div"));
        assert!(issues.iter().any(|i| i.code == "W_UNCLOSED_TAG"));
        assert!(issues.iter().any(|i| i.code == "E_BAD_HTML"));
    }

    #[test]
    fn reports_positions() {
        let (_, issues) = parse_html("a\n  <b>x</1>");
        let issue = issues.iter().find(|i| i.code == "E_BAD_HTML").unwrap();
        assert_eq!(issue.pos.line, 2);
        assert_eq!(issue.pos.column, 7);
    }

    #[test]
    fn decodes_entities_and_collapses_whitespace() {
        assert_eq!(decode_entities("a &amp; b &#39;c&#39;"), "a & b 'c'");
        assert_eq!(collapse_ws("  a \n  b "), "a b");
    }
}
