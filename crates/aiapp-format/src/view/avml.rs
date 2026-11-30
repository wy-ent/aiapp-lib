//! aiapp view markup (`.avml`) parser.
//!
//! The parser turns markup into a structural AST: elements (with attributes), text
//! (split into literals and `{{ }}` bindings), and comments (dropped). It validates
//! tag nesting and the component whitelist, and reports every failure with an error
//! code plus a 1-based `line:column` location.
//!
//! This parser runs **at build time only** (see PLAN §2): the packaged `view.plan.json`
//! is what the runtime executes, so no parser needs to ship to devices.
//!
//! Binding expressions are kept verbatim in the AST; evaluation belongs to `expr`
//! (task A4). Directives (`wx:for` / `wx:if` / `wx:elif` / `wx:else` / `wx:key`) are
//! kept as ordinary attributes and exposed through [`Element::directive`].

use std::fmt;

/// Component whitelist: only these tags may appear in `aiapp view` markup.
///
/// Anything else fails validation, so generated and hand-written pages stay within
/// what both renderer backends (A: WebView, B: native) can draw.
pub mod components {
    /// Allowed element names.
    pub const WHITELIST: &[&str] = &[
        // Layout / structure
        "view",
        "text",
        "block",
        "slot",
        // Scrolling & paging
        "scroll-view",
        "swiper",
        "swiper-item",
        "movable-area",
        "movable-view",
        // Media
        "image",
        "video",
        "audio",
        "camera",
        "canvas",
        "map",
        "rich-text",
        // Form controls
        "button",
        "input",
        "textarea",
        "switch",
        "slider",
        "form",
        "label",
        "checkbox",
        "checkbox-group",
        "radio",
        "radio-group",
        "picker",
        "picker-view",
        "picker-view-column",
        // Navigation / feedback
        "navigator",
        "icon",
        "progress",
        // Platform-provided components
        "ad-slot",
        "native-webview",
        // Compatibility alias for WeChat mini programs
        "web-view",
    ];

    /// Whether `name` is an allowed component.
    pub fn is_known(name: &str) -> bool {
        WHITELIST.contains(&name)
    }
}

/// 1-based source location (start of the construct).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    /// 1-based line number.
    pub line: usize,
    /// 1-based column number, counted in `char`s.
    pub column: usize,
}

impl fmt::Display for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.column)
    }
}

/// Parse error: a stable code plus a source location and a human-readable message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// Stable error code, e.g. `AVML_UNCLOSED_TAG`.
    pub code: &'static str,
    /// Where the problem starts.
    pub span: Span,
    /// Human-readable description.
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}: {}", self.code, self.span, self.message)
    }
}

impl std::error::Error for ParseError {}

/// One piece of text: either literal characters or a `{{ expression }}` binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextPart {
    /// Literal text, rendered as-is.
    Literal(String),
    /// Binding expression (verbatim, without the surrounding braces).
    Binding(String),
}

impl TextPart {
    /// The literal content, when this part is not a binding.
    pub fn as_literal(&self) -> Option<&str> {
        match self {
            TextPart::Literal(s) => Some(s),
            TextPart::Binding(_) => None,
        }
    }

    /// The binding expression, when this part is a binding.
    pub fn as_binding(&self) -> Option<&str> {
        match self {
            TextPart::Binding(s) => Some(s),
            TextPart::Literal(_) => None,
        }
    }
}

/// An element attribute. Boolean attributes have no parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attribute {
    /// Attribute name (`class`, `wx:for`, `bindtap`, ...).
    pub name: String,
    /// Value parts; empty for boolean attributes.
    pub parts: Vec<TextPart>,
    /// Location of the attribute name.
    pub span: Span,
}

impl Attribute {
    /// A boolean attribute (`disabled`, `wx:else`, ...).
    pub fn is_boolean(&self) -> bool {
        self.parts.is_empty()
    }

    /// Whether the value contains at least one `{{ }}` binding.
    pub fn is_bound(&self) -> bool {
        self.parts.iter().any(|p| p.as_binding().is_some())
    }

    /// The full value when it is purely literal.
    pub fn static_value(&self) -> Option<String> {
        if self.is_bound() {
            return None;
        }
        Some(self.parts.iter().filter_map(|p| p.as_literal()).collect())
    }
}

/// An element node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    /// Tag name.
    pub name: String,
    /// Attributes in source order.
    pub attrs: Vec<Attribute>,
    /// Child nodes.
    pub children: Vec<Node>,
    /// Location of the opening `<`.
    pub span: Span,
}

impl Element {
    /// Look up an attribute by name.
    pub fn attr(&self, name: &str) -> Option<&Attribute> {
        self.attrs.iter().find(|a| a.name == name)
    }

    /// Look up a directive attribute (`wx:for`, `wx:if`, `wx:elif`, `wx:else`, `wx:key`).
    pub fn directive(&self, name: &str) -> Option<&Attribute> {
        self.attr(name)
    }

    /// The literal value of an attribute, if present and static.
    pub fn static_attr(&self, name: &str) -> Option<String> {
        self.attr(name).and_then(Attribute::static_value)
    }

    /// All child elements (ignoring text nodes).
    pub fn child_elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            Node::Text(_) => None,
        })
    }
}

/// A node in the markup tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    /// An element.
    Element(Element),
    /// Text content, split into literals and bindings.
    Text(Vec<TextPart>),
}

/// A parsed markup document (the children of an implicit root).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Document {
    /// Top-level nodes in source order.
    pub nodes: Vec<Node>,
}

impl Document {
    /// Top-level elements (ignoring text nodes).
    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.nodes.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            Node::Text(_) => None,
        })
    }
}

/// Parse markup into a [`Document`].
///
/// Comments are dropped, text is split into literals and bindings, and every element
/// is checked against [`components::WHITELIST`].
pub fn parse(source: &str) -> Result<Document, ParseError> {
    let mut parser = Parser::new(source);
    let nodes = parser.parse_nodes(None)?;
    Ok(Document { nodes })
}

/// Parse a page's markup (same as [`parse`]; kept for call-site readability).
pub fn parse_page(source: &str) -> Result<Document, ParseError> {
    parse(source)
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    column: usize,
}

impl Parser {
    fn new(source: &str) -> Self {
        Self {
            chars: source.chars().collect(),
            pos: 0,
            line: 1,
            column: 1,
        }
    }

    fn eof(&self) -> bool {
        self.pos >= self.chars.len()
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn span(&self) -> Span {
        Span {
            line: self.line,
            column: self.column,
        }
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.chars.get(self.pos).copied()?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Some(c)
    }

    fn starts_with(&self, s: &str) -> bool {
        s.chars()
            .enumerate()
            .all(|(offset, c)| self.chars.get(self.pos + offset).copied() == Some(c))
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, c: char, code: &'static str) -> Result<(), ParseError> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(self.error(code, format!("expected `{c}`")))
        }
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.bump();
        }
    }

    fn error(&self, code: &'static str, message: String) -> ParseError {
        ParseError {
            code,
            span: self.span(),
            message,
        }
    }

    fn error_at(&self, span: Span, code: &'static str, message: String) -> ParseError {
        ParseError {
            code,
            span,
            message,
        }
    }

    /// Parse a sequence of nodes; when `until` is set, stop after its closing tag.
    fn parse_nodes(&mut self, until: Option<&str>) -> Result<Vec<Node>, ParseError> {
        let mut nodes = Vec::new();
        loop {
            if self.eof() {
                return match until {
                    Some(name) => Err(self.error(
                        "AVML_UNCLOSED_TAG",
                        format!("element `<{name}>` is never closed"),
                    )),
                    None => Ok(nodes),
                };
            }
            if self.starts_with("<!--") {
                self.skip_comment()?;
                continue;
            }
            if self.starts_with("</") {
                let span = self.span();
                self.bump();
                self.bump();
                self.skip_ws();
                let name = self.read_name("AVML_INVALID_END_TAG")?;
                self.skip_ws();
                self.expect('>', "AVML_INVALID_END_TAG")?;
                return match until {
                    Some(expected) if expected == name => Ok(nodes),
                    Some(expected) => Err(self.error_at(
                        span,
                        "AVML_MISMATCHED_END_TAG",
                        format!("closing `</{name}>` does not match `<{expected}>`"),
                    )),
                    None => Err(self.error_at(
                        span,
                        "AVML_UNEXPECTED_END_TAG",
                        format!("unexpected closing tag `</{name}>`"),
                    )),
                };
            }
            if self.starts_with("<") {
                nodes.push(Node::Element(self.parse_element()?));
            } else {
                nodes.push(self.parse_text()?);
            }
        }
    }

    fn skip_comment(&mut self) -> Result<(), ParseError> {
        let start = self.span();
        for _ in 0..4 {
            self.bump();
        }
        loop {
            if self.eof() {
                return Err(self.error_at(
                    start,
                    "AVML_UNCLOSED_COMMENT",
                    "comment is never closed".into(),
                ));
            }
            if self.starts_with("-->") {
                for _ in 0..3 {
                    self.bump();
                }
                return Ok(());
            }
            self.bump();
        }
    }

    fn parse_element(&mut self) -> Result<Element, ParseError> {
        let span = self.span();
        self.expect('<', "AVML_INVALID_TAG")?;
        let name = self.read_name("AVML_INVALID_TAG")?;
        if !components::is_known(&name) {
            return Err(self.error_at(
                span,
                "AVML_UNKNOWN_COMPONENT",
                format!("`<{name}>` is not in the aiapp view component whitelist"),
            ));
        }

        let mut attrs: Vec<Attribute> = Vec::new();
        let mut self_closing = false;
        loop {
            self.skip_ws();
            if self.eof() {
                return Err(self.error_at(
                    span,
                    "AVML_UNCLOSED_TAG",
                    format!("`<{name}>` is never closed"),
                ));
            }
            if self.starts_with("/>") {
                self.bump();
                self.bump();
                self_closing = true;
                break;
            }
            if self.eat('>') {
                break;
            }
            let attr_span = self.span();
            let attr_name = self.read_attr_name()?;
            self.skip_ws();
            let parts = if self.eat('=') {
                self.skip_ws();
                self.read_attr_value(&name, &attr_name)?
            } else {
                Vec::new()
            };
            if attrs.iter().any(|a| a.name == attr_name) {
                return Err(self.error_at(
                    attr_span,
                    "AVML_DUPLICATE_ATTRIBUTE",
                    format!("attribute `{attr_name}` is declared twice on `<{name}>`"),
                ));
            }
            attrs.push(Attribute {
                name: attr_name,
                parts,
                span: attr_span,
            });
        }

        let children = if self_closing {
            Vec::new()
        } else {
            self.parse_nodes(Some(&name))?
        };

        Ok(Element {
            name,
            attrs,
            children,
            span,
        })
    }

    fn parse_text(&mut self) -> Result<Node, ParseError> {
        let mut parts = Vec::new();
        let mut literal = String::new();
        while !self.eof() && !self.starts_with("<") {
            if self.starts_with("{{") {
                if !literal.is_empty() {
                    parts.push(TextPart::Literal(std::mem::take(&mut literal)));
                }
                parts.push(TextPart::Binding(self.read_binding()?));
            } else if let Some(c) = self.bump() {
                literal.push(c);
            }
        }
        if !literal.is_empty() {
            parts.push(TextPart::Literal(literal));
        }
        Ok(Node::Text(parts))
    }

    fn read_attr_value(
        &mut self,
        element: &str,
        attr: &str,
    ) -> Result<Vec<TextPart>, ParseError> {
        let open = self.span();
        let quote = match self.peek() {
            Some(c @ ('"' | '\'')) => {
                self.bump();
                Some(c)
            }
            _ => None,
        };
        let mut parts = Vec::new();
        let mut literal = String::new();
        loop {
            if self.eof() {
                return match quote {
                    Some(q) => Err(self.error_at(
                        open,
                        "AVML_UNCLOSED_ATTR_VALUE",
                        format!("value of `{attr}` on `<{element}>` is missing its closing `{q}`"),
                    )),
                    None => break,
                };
            }
            let c = self.peek().expect("checked eof above");
            if let Some(q) = quote {
                if c == q {
                    self.bump();
                    break;
                }
            } else if c.is_whitespace() || c == '>' {
                break;
            }
            if self.starts_with("{{") {
                if !literal.is_empty() {
                    parts.push(TextPart::Literal(std::mem::take(&mut literal)));
                }
                parts.push(TextPart::Binding(self.read_binding()?));
            } else {
                literal.push(self.bump().expect("peeked above"));
            }
        }
        if !literal.is_empty() {
            parts.push(TextPart::Literal(literal));
        }
        Ok(parts)
    }

    /// Read `{{ expression }}` (consuming both braces) and return the trimmed expression.
    fn read_binding(&mut self) -> Result<String, ParseError> {
        let start = self.span();
        self.bump();
        self.bump();
        let mut expr = String::new();
        let mut quote: Option<char> = None;
        loop {
            if self.eof() {
                return Err(self.error_at(
                    start,
                    "AVML_UNCLOSED_BINDING",
                    "binding `{{` is never closed".into(),
                ));
            }
            let c = self.peek().expect("checked eof above");
            if let Some(q) = quote {
                expr.push(c);
                self.bump();
                if c == '\\' {
                    if let Some(next) = self.peek() {
                        expr.push(next);
                        self.bump();
                    }
                } else if c == q {
                    quote = None;
                }
                continue;
            }
            if c == '"' || c == '\'' || c == '`' {
                quote = Some(c);
                expr.push(c);
                self.bump();
                continue;
            }
            if self.starts_with("}}") {
                self.bump();
                self.bump();
                break;
            }
            expr.push(c);
            self.bump();
        }
        let expr = expr.trim().to_string();
        if expr.is_empty() {
            return Err(self.error_at(
                start,
                "AVML_EMPTY_BINDING",
                "binding `{{}}` has no expression".into(),
            ));
        }
        Ok(expr)
    }

    fn read_name(&mut self, code: &'static str) -> Result<String, ParseError> {
        let start = self.span();
        let mut name = String::new();
        while let Some(c) = self.peek() {
            let ok = if name.is_empty() {
                c.is_ascii_alphabetic()
            } else {
                c.is_ascii_alphanumeric() || c == '-'
            };
            if !ok {
                break;
            }
            name.push(c);
            self.bump();
        }
        if name.is_empty() {
            return Err(self.error_at(start, code, "expected a tag name".into()));
        }
        Ok(name)
    }

    fn read_attr_name(&mut self) -> Result<String, ParseError> {
        let start = self.span();
        let mut name = String::new();
        while let Some(c) = self.peek() {
            let ok = if name.is_empty() {
                c.is_ascii_alphabetic() || c == '_' || c == ':' || c == '@'
            } else {
                c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '@' | '.' | '-')
            };
            if !ok {
                break;
            }
            name.push(c);
            self.bump();
        }
        if name.is_empty() {
            return Err(self.error_at(
                start,
                "AVML_INVALID_ATTR",
                "expected an attribute name".into(),
            ));
        }
        Ok(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(src: &str) -> Document {
        parse(src).unwrap_or_else(|e| panic!("expected parse to succeed, got {e}"))
    }

    #[test]
    fn sample_01_simple_view_text() {
        let doc = parse_ok("<view class=\"card\"><text>Hello</text></view>");
        assert_eq!(doc.nodes.len(), 1);
        let root = &doc.nodes[0];
        let Node::Element(root) = root else { panic!("expected element") };
        assert_eq!(root.name, "view");
        assert_eq!(root.static_attr("class").as_deref(), Some("card"));
        let child = root.child_elements().next().unwrap();
        assert_eq!(child.name, "text");
        assert_eq!(child.children, vec![Node::Text(vec![TextPart::Literal("Hello".into())])]);
    }

    #[test]
    fn sample_02_nested_layout() {
        let doc = parse_ok(
            "<view><view><view><text>x</text></view></view></view>",
        );
        let mut el = match &doc.nodes[0] {
            Node::Element(e) => e,
            _ => panic!("expected element"),
        };
        let mut depth = 1;
        while let Some(child) = el.child_elements().next() {
            el = child;
            depth += 1;
        }
        assert_eq!(depth, 4);
    }

    #[test]
    fn sample_03_self_closing_and_boolean_attrs() {
        let doc = parse_ok("<image src=\"/a.png\" mode=\"aspectFill\"/><button disabled>Go</button>");
        assert_eq!(doc.elements().count(), 2);
        let image = doc.elements().next().unwrap();
        assert_eq!(image.static_attr("src").as_deref(), Some("/a.png"));
        let button = doc.elements().nth(1).unwrap();
        assert!(button.attr("disabled").unwrap().is_boolean());
    }

    #[test]
    fn sample_04_attribute_binding() {
        let doc = parse_ok("<view class=\"card {{active ? 'on' : 'off'}}\"/>");
        let el = doc.elements().next().unwrap();
        let class = el.attr("class").unwrap();
        assert!(class.is_bound());
        assert_eq!(
            class.parts,
            vec![
                TextPart::Literal("card ".into()),
                TextPart::Binding("active ? 'on' : 'off'".into()),
            ]
        );
    }

    #[test]
    fn sample_05_text_mixed_bindings() {
        let doc = parse_ok("<text>Hello {{name}}, you have {{count}} items</text>");
        let text = doc.elements().next().unwrap();
        assert_eq!(
            text.children,
            vec![Node::Text(vec![
                TextPart::Literal("Hello ".into()),
                TextPart::Binding("name".into()),
                TextPart::Literal(", you have ".into()),
                TextPart::Binding("count".into()),
                TextPart::Literal(" items".into()),
            ])]
        );
    }

    #[test]
    fn sample_06_wx_for() {
        let doc = parse_ok("<view wx:for=\"{{items}}\" wx:key=\"id\"><text>{{item.title}}</text></view>");
        let el = doc.elements().next().unwrap();
        assert_eq!(
            el.directive("wx:for").unwrap().parts,
            vec![TextPart::Binding("items".into())]
        );
        assert_eq!(el.static_attr("wx:key").as_deref(), Some("id"));
    }

    #[test]
    fn sample_07_conditional_chain() {
        let doc = parse_ok(
            "<view><text wx:if=\"{{ok}}\">a</text><text wx:elif=\"{{maybe}}\">b</text><text wx:else>c</text></view>",
        );
        let root = doc.elements().next().unwrap();
        let texts: Vec<&Element> = root.child_elements().collect();
        assert_eq!(texts.len(), 3);
        assert!(texts[0].directive("wx:if").is_some());
        assert!(texts[1].directive("wx:elif").is_some());
        assert!(texts[2].directive("wx:else").is_some());
    }

    #[test]
    fn sample_08_comments_are_dropped() {
        let doc = parse_ok("<view><!-- note --><text>x</text></view>");
        let root = doc.elements().next().unwrap();
        assert_eq!(root.child_elements().count(), 1);
    }

    #[test]
    fn sample_09_multiline_and_object_literal_binding() {
        let src = "<view\n  class=\"box\"\n  data-config=\"{{ {a: 1, b: '}}'} }}\"\n>\n  <text>line one\nline two</text>\n</view>";
        let doc = parse_ok(src);
        let root = doc.elements().next().unwrap();
        assert_eq!(root.span.line, 1);
        assert_eq!(root.static_attr("class").as_deref(), Some("box"));
        let text = root.child_elements().next().unwrap();
        let Node::Text(parts) = &text.children[0] else {
            panic!("expected text node")
        };
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].as_literal(), Some("line one\nline two"));
    }

    #[test]
    fn sample_10_whitelisted_platform_components() {
        let doc = parse_ok("<ad-slot unit=\"home\"/><native-webview src=\"resources/x.html\"/>");
        let names: Vec<&str> = doc.elements().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["ad-slot", "native-webview"]);
    }

    #[test]
    fn error_unclosed_tag() {
        let err = parse("<view><text>x</view>").unwrap_err();
        assert_eq!(err.code, "AVML_MISMATCHED_END_TAG");
        assert_eq!(err.span.line, 1);
        assert_eq!(err.span.column, 14);
    }

    #[test]
    fn error_unknown_component() {
        let err = parse("<div>hi</div>").unwrap_err();
        assert_eq!(err.code, "AVML_UNKNOWN_COMPONENT");
        assert_eq!(err.span, Span { line: 1, column: 1 });
    }

    #[test]
    fn error_unclosed_binding() {
        let err = parse("<text>{{name</text>").unwrap_err();
        assert_eq!(err.code, "AVML_UNCLOSED_BINDING");
    }

    #[test]
    fn error_unexpected_end_tag() {
        let err = parse("</view>").unwrap_err();
        assert_eq!(err.code, "AVML_UNEXPECTED_END_TAG");
        assert_eq!(err.span.column, 1);
    }

    #[test]
    fn error_duplicate_attribute() {
        let err = parse("<view class=\"a\" class=\"b\"/>").unwrap_err();
        assert_eq!(err.code, "AVML_DUPLICATE_ATTRIBUTE");
        assert_eq!(err.span.column, 17);
    }
}
