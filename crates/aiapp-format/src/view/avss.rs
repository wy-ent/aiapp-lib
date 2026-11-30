//! aiapp view style (`.avss`) parser.
//!
//! Parses a **portable subset** of CSS shared by both renderer backends (PLAN §5):
//! class / tag / descendant selectors, whitelisted properties, `rpx` lengths and CSS
//! variables. Anything outside the subset — `float`, `grid`, pseudo-classes,
//! pseudo-elements, `@media`, `calc()` — is rejected with an error code instead of
//! silently degrading, so a style sheet that validates on the WebView backend (A)
//! also renders on the native backend (B).
//!
//! `rpx` follows the mini-program convention: 750rpx spans the viewport width, so
//! [`LengthUnit::to_px`] needs the actual viewport width at render time.

use std::collections::BTreeMap;
use std::fmt;

use super::avml::Span;

/// Design width used by `rpx` (750rpx = viewport width).
pub const DESIGN_WIDTH_RPX: f32 = 750.0;

/// Properties allowed by the portable style subset (v1).
pub const SUPPORTED_PROPERTIES: &[&str] = &[
    // Layout
    "display",
    "flex",
    "flex-direction",
    "flex-wrap",
    "flex-flow",
    "flex-grow",
    "flex-shrink",
    "flex-basis",
    "justify-content",
    "align-items",
    "align-self",
    "align-content",
    "gap",
    "row-gap",
    "column-gap",
    // Box model
    "width",
    "height",
    "min-width",
    "min-height",
    "max-width",
    "max-height",
    "margin",
    "margin-top",
    "margin-right",
    "margin-bottom",
    "margin-left",
    "padding",
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
    // Positioning
    "position",
    "top",
    "right",
    "bottom",
    "left",
    "z-index",
    "overflow",
    "overflow-x",
    "overflow-y",
    // Paint
    "background",
    "background-color",
    "background-image",
    "background-size",
    "background-position",
    "background-repeat",
    "border",
    "border-width",
    "border-style",
    "border-color",
    "border-radius",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "box-shadow",
    "opacity",
    "visibility",
    // Text
    "color",
    "font-size",
    "font-weight",
    "font-family",
    "font-style",
    "line-height",
    "text-align",
    "text-overflow",
    "white-space",
    "letter-spacing",
    "word-break",
    // Motion
    "transform",
    "transform-origin",
    "transition",
];

/// Properties explicitly rejected (they cannot render identically on both backends).
pub const REJECTED_PROPERTIES: &[&str] = &[
    "float",
    "clear",
    "grid",
    "grid-area",
    "grid-column",
    "grid-row",
    "grid-template",
    "grid-template-areas",
    "grid-template-columns",
    "grid-template-rows",
    "grid-gap",
    "filter",
    "backdrop-filter",
    "animation",
    "content",
];

/// Length unit accepted in the style subset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LengthUnit {
    /// CSS pixel.
    Px,
    /// Responsive pixel: 750rpx = viewport width.
    Rpx,
    /// Percentage of the parent box.
    Percent,
    /// Root font size multiple.
    Rem,
    /// Local font size multiple.
    Em,
    /// Viewport width percentage.
    Vw,
    /// Viewport height percentage.
    Vh,
}

impl LengthUnit {
    /// Manifest / source spelling of the unit.
    pub const fn as_str(self) -> &'static str {
        match self {
            LengthUnit::Px => "px",
            LengthUnit::Rpx => "rpx",
            LengthUnit::Percent => "%",
            LengthUnit::Rem => "rem",
            LengthUnit::Em => "em",
            LengthUnit::Vw => "vw",
            LengthUnit::Vh => "vh",
        }
    }

    /// Convert to pixels when the unit is resolvable without layout context.
    ///
    /// `Percent` / `Rem` / `Em` / `Vw` / `Vh` need parent or viewport context and return
    /// `None`; `Rpx` needs only the viewport width.
    pub fn to_px(self, value: f32, viewport_width_px: f32) -> Option<f32> {
        match self {
            LengthUnit::Px => Some(value),
            LengthUnit::Rpx => Some(value * viewport_width_px / DESIGN_WIDTH_RPX),
            LengthUnit::Percent | LengthUnit::Rem | LengthUnit::Em | LengthUnit::Vw | LengthUnit::Vh => {
                None
            }
        }
    }
}

/// A parsed property value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A single length with its unit.
    Length {
        /// Numeric part.
        value: f32,
        /// Unit.
        unit: LengthUnit,
    },
    /// A unitless number (`opacity: .5`, `z-index: 3`, `line-height: 1.4`).
    Number(f32),
    /// A `var(--name)` reference.
    Variable(String),
    /// Anything else, kept verbatim (shorthands, colors, keyword lists).
    Raw(String),
}

/// One `property: value` declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct Declaration {
    /// Property name, lower-cased (custom properties keep their original case).
    pub property: String,
    /// Parsed value.
    pub value: Value,
    /// Whether the declaration carried `!important`.
    pub important: bool,
    /// Location of the property name.
    pub span: Span,
}

impl Declaration {
    /// The resolved pixel value when the declaration is a single length.
    ///
    /// Unitless `0` resolves to `0px`.
    pub fn length_px(&self, viewport_width_px: f32) -> Option<f32> {
        match &self.value {
            Value::Length { value, unit } => unit.to_px(*value, viewport_width_px),
            Value::Number(n) if *n == 0.0 => Some(0.0),
            Value::Number(_) | Value::Variable(_) | Value::Raw(_) => None,
        }
    }

    /// Whether this is a CSS custom property (`--name`).
    pub fn is_custom_property(&self) -> bool {
        self.property.starts_with("--")
    }
}

/// One compound selector segment (a tag and/or a set of classes).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Compound {
    /// Optional tag name (`view`, `text`, `page`, ...).
    pub tag: Option<String>,
    /// Class names attached to this compound.
    pub classes: Vec<String>,
    /// Whether the segment was `*`.
    pub universal: bool,
}

/// A selector: descendant-separated compounds, or the `:root` variable host.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Selector {
    /// Left-to-right compounds (`.a .b` → `[.a, .b]`).
    pub compounds: Vec<Compound>,
    /// Whether this is the `:root` selector (used to declare variables).
    pub root: bool,
}

impl Selector {
    /// Specificity `(classes, tags)`; higher wins. `:root` is treated as a class.
    pub fn specificity(&self) -> (u16, u16) {
        if self.root {
            return (1, 0);
        }
        let classes: u16 = self.compounds.iter().map(|c| c.classes.len() as u16).sum();
        let tags: u16 = self.compounds.iter().filter(|c| c.tag.is_some()).count() as u16;
        (classes, tags)
    }
}

/// A rule: one or more selectors sharing a declaration block.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    /// Selectors (comma separated in source).
    pub selectors: Vec<Selector>,
    /// Declarations in source order.
    pub declarations: Vec<Declaration>,
    /// Location of the rule's first selector.
    pub span: Span,
}

/// A parsed style sheet.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StyleSheet {
    /// Rules in source order.
    pub rules: Vec<Rule>,
    /// Custom properties declared anywhere in the sheet (`--name` → raw value).
    pub variables: BTreeMap<String, String>,
    /// Non-fatal issues, e.g. `var(--missing)` with no declaration in this sheet.
    pub warnings: Vec<String>,
}

/// Style parse / validation error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleError {
    /// Stable error code, e.g. `AVSS_UNSUPPORTED_PROPERTY`.
    pub code: &'static str,
    /// Where the problem starts.
    pub span: Span,
    /// Human-readable description.
    pub message: String,
}

impl fmt::Display for StyleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}: {}", self.code, self.span, self.message)
    }
}

impl std::error::Error for StyleError {}

/// Parse a style sheet, failing on the first construct outside the portable subset.
pub fn parse(source: &str) -> Result<StyleSheet, StyleError> {
    let mut s = Scanner::new(source);
    let mut sheet = StyleSheet::default();

    loop {
        s.skip_ws_and_comments()?;
        if s.eof() {
            break;
        }
        if s.peek() == Some('@') {
            let span = s.span();
            let name = s.read_at_rule_name();
            return Err(s.error_at(
                span,
                "AVSS_UNSUPPORTED_AT_RULE",
                format!("`@{name}` is not part of the portable style subset"),
            ));
        }

        let rule_span = s.span();
        let selector_src = s.read_until_open_brace()?;
        let selector_src = selector_src.trim();
        if selector_src.is_empty() {
            return Err(s.error_at(
                rule_span,
                "AVSS_EMPTY_SELECTOR",
                "rule has no selector".into(),
            ));
        }
        let selectors = parse_selectors(selector_src, rule_span)?;
        s.expect('{', "AVSS_UNCLOSED_BLOCK")?;

        let mut rule = Rule {
            selectors,
            declarations: Vec::new(),
            span: rule_span,
        };

        loop {
            s.skip_ws_and_comments()?;
            if s.eof() {
                return Err(s.error_at(
                    rule_span,
                    "AVSS_UNCLOSED_BLOCK",
                    "rule block is never closed".into(),
                ));
            }
            if s.eat('}') {
                break;
            }
            if s.eat(';') {
                continue;
            }
            let decl_span = s.span();
            let raw_prop = s.read_until_any(&[':', ';', '}'])?;
            let prop = raw_prop.trim().to_string();
            if prop.is_empty() {
                return Err(s.error_at(
                    decl_span,
                    "AVSS_INVALID_DECLARATION",
                    "declaration has no property".into(),
                ));
            }
            if prop.contains('{') {
                return Err(s.error_at(
                    decl_span,
                    "AVSS_NESTED_RULE",
                    "nested rules are not part of the portable style subset".into(),
                ));
            }
            s.skip_ws_and_comments()?;
            if !s.eat(':') {
                return Err(s.error_at(
                    decl_span,
                    "AVSS_INVALID_DECLARATION",
                    format!("declaration `{prop}` is missing `:`"),
                ));
            }
            let raw_value = s.read_declaration_value()?;
            let (value_src, important) = split_important(&raw_value);
            let value_src = value_src.trim();
            if value_src.is_empty() {
                return Err(s.error_at(
                    decl_span,
                    "AVSS_EMPTY_VALUE",
                    format!("`{prop}` has no value"),
                ));
            }
            let declaration = build_declaration(prop, value_src, important, decl_span)?;
            if declaration.is_custom_property() {
                sheet
                    .variables
                    .insert(declaration.property.clone(), value_src.to_string());
            } else if let Value::Variable(name) = &declaration.value {
                if !sheet.variables.contains_key(name) {
                    sheet.warnings.push(format!(
                        "`var({name})` is not declared in this style sheet; the host must provide it"
                    ));
                }
            }
            rule.declarations.push(declaration);
            s.skip_ws_and_comments()?;
            s.eat(';');
        }

        sheet.rules.push(rule);
    }

    Ok(sheet)
}

/// Convert an `rpx` value to pixels for a given viewport width.
pub fn rpx_to_px(rpx: f32, viewport_width_px: f32) -> f32 {
    LengthUnit::Rpx.to_px(rpx, viewport_width_px).unwrap_or(0.0)
}

/// Parse a comma-separated selector list.
pub fn parse_selectors(source: &str, span: Span) -> Result<Vec<Selector>, StyleError> {
    let mut selectors = Vec::new();
    for part in source.split(',') {
        selectors.push(parse_selector(part.trim(), span)?);
    }
    if selectors.is_empty() {
        return Err(StyleError {
            code: "AVSS_EMPTY_SELECTOR",
            span,
            message: "rule has no selector".into(),
        });
    }
    Ok(selectors)
}

fn parse_selector(source: &str, span: Span) -> Result<Selector, StyleError> {
    if source.is_empty() {
        return Err(StyleError {
            code: "AVSS_EMPTY_SELECTOR",
            span,
            message: "empty selector in selector list".into(),
        });
    }
    if source == ":root" {
        return Ok(Selector {
            compounds: Vec::new(),
            root: true,
        });
    }
    if source.contains(':') {
        return Err(unsupported_selector(
            span,
            source,
            "pseudo-classes and pseudo-elements are not supported (only `:root`)",
        ));
    }
    if let Some(c) = source
        .chars()
        .find(|c| matches!(c, '[' | ']' | '>' | '+' | '~' | '#'))
    {
        return Err(unsupported_selector(
            span,
            source,
            &format!("combinator / selector token `{c}` is not supported"),
        ));
    }

    let mut compounds = Vec::new();
    for part in source.split_whitespace() {
        compounds.push(parse_compound(part, span)?);
    }
    if compounds.is_empty() {
        return Err(StyleError {
            code: "AVSS_EMPTY_SELECTOR",
            span,
            message: "rule has no selector".into(),
        });
    }
    Ok(Selector {
        compounds,
        root: false,
    })
}

fn parse_compound(source: &str, span: Span) -> Result<Compound, StyleError> {
    let chars: Vec<char> = source.chars().collect();
    let mut i = 0;
    let mut compound = Compound::default();

    if chars.get(i) == Some(&'*') {
        compound.universal = true;
        i += 1;
    } else if chars.get(i).is_some_and(|c| c.is_ascii_alphabetic() || *c == '_') {
        let start = i;
        while chars
            .get(i)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        {
            i += 1;
        }
        compound.tag = Some(chars[start..i].iter().collect());
    }

    while i < chars.len() {
        if chars[i] != '.' {
            return Err(unsupported_selector(
                span,
                source,
                "only tag, class and descendant selectors are supported",
            ));
        }
        i += 1;
        let start = i;
        while chars
            .get(i)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        {
            i += 1;
        }
        if start == i {
            return Err(unsupported_selector(span, source, "empty class name"));
        }
        compound.classes.push(chars[start..i].iter().collect());
    }

    if compound.tag.is_none() && compound.classes.is_empty() && !compound.universal {
        return Err(unsupported_selector(span, source, "empty selector segment"));
    }
    Ok(compound)
}

fn unsupported_selector(span: Span, source: &str, why: &str) -> StyleError {
    StyleError {
        code: "AVSS_UNSUPPORTED_SELECTOR",
        span,
        message: format!("selector `{source}` is not portable: {why}"),
    }
}

fn split_important(raw: &str) -> (&str, bool) {
    let trimmed = raw.trim_end();
    if let Some(head) = trimmed.strip_suffix("!important") {
        (head, true)
    } else if let Some(head) = trimmed
        .strip_suffix("!IMPORTANT")
        .or_else(|| trimmed.strip_suffix("!Important"))
    {
        (head, true)
    } else {
        (trimmed, false)
    }
}

fn build_declaration(
    prop: String,
    raw_value: &str,
    important: bool,
    span: Span,
) -> Result<Declaration, StyleError> {
    if prop.starts_with("--") {
        if prop.len() == 2 {
            return Err(StyleError {
                code: "AVSS_INVALID_DECLARATION",
                span,
                message: "custom property needs a name after `--`".into(),
            });
        }
        return Ok(Declaration {
            property: prop,
            value: Value::Raw(raw_value.to_string()),
            important,
            span,
        });
    }

    let property = prop.to_ascii_lowercase();
    if REJECTED_PROPERTIES.contains(&property.as_str()) {
        return Err(StyleError {
            code: "AVSS_UNSUPPORTED_PROPERTY",
            span,
            message: format!("`{property}` is not part of the portable style subset"),
        });
    }
    if !SUPPORTED_PROPERTIES.contains(&property.as_str()) {
        return Err(StyleError {
            code: "AVSS_UNSUPPORTED_PROPERTY",
            span,
            message: format!("`{property}` is not in the supported property whitelist"),
        });
    }
    if raw_value.contains("calc(") {
        return Err(StyleError {
            code: "AVSS_CALC_NOT_ALLOWED",
            span,
            message: "`calc()` is not part of the portable style subset".into(),
        });
    }

    let value = parse_value(raw_value, span)?;
    validate_keyword_value(&property, raw_value, span)?;

    Ok(Declaration {
        property,
        value,
        important,
        span,
    })
}

fn validate_keyword_value(property: &str, raw: &str, span: Span) -> Result<(), StyleError> {
    let value = raw.trim().to_ascii_lowercase();
    let allowed: Option<&[&str]> = match property {
        "display" => Some(&["flex", "inline-flex", "block", "inline-block", "none"]),
        "position" => Some(&["relative", "absolute", "fixed"]),
        "overflow" | "overflow-x" | "overflow-y" => Some(&["visible", "hidden", "auto", "scroll"]),
        _ => None,
    };
    if let Some(allowed) = allowed {
        if !allowed.contains(&value.as_str()) {
            return Err(StyleError {
                code: "AVSS_UNSUPPORTED_VALUE",
                span,
                message: format!("`{property}: {value}` is not in the portable value whitelist"),
            });
        }
    }
    Ok(())
}

fn parse_value(source: &str, span: Span) -> Result<Value, StyleError> {
    let source = source.trim();
    if source.starts_with("var(") {
        let inner = source
            .strip_prefix("var(")
            .and_then(|s| s.strip_suffix(')'))
            .ok_or_else(|| StyleError {
                code: "AVSS_INVALID_VALUE",
                span,
                message: format!("malformed variable reference `{source}`"),
            })?;
        let name = inner.trim();
        if !name.starts_with("--") || name.len() == 2 {
            return Err(StyleError {
                code: "AVSS_INVALID_VALUE",
                span,
                message: format!("`var()` expects a `--name`, got `{name}`"),
            });
        }
        return Ok(Value::Variable(name.to_string()));
    }
    if let Some((value, unit)) = parse_length(source) {
        return Ok(Value::Length { value, unit });
    }
    if let Ok(n) = source.parse::<f32>() {
        return Ok(Value::Number(n));
    }
    Ok(Value::Raw(source.to_string()))
}

fn parse_length(source: &str) -> Option<(f32, LengthUnit)> {
    const UNITS: &[(&str, LengthUnit)] = &[
        ("rpx", LengthUnit::Rpx),
        ("px", LengthUnit::Px),
        ("rem", LengthUnit::Rem),
        ("em", LengthUnit::Em),
        ("vw", LengthUnit::Vw),
        ("vh", LengthUnit::Vh),
        ("%", LengthUnit::Percent),
    ];
    for (suffix, unit) in UNITS {
        if let Some(num) = source.strip_suffix(suffix) {
            if let Ok(value) = num.trim().parse::<f32>() {
                return Some((value, *unit));
            }
        }
    }
    None
}

struct Scanner {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    column: usize,
}

impl Scanner {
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

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, c: char, code: &'static str) -> Result<(), StyleError> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(self.error(code, format!("expected `{c}`")))
        }
    }

    fn starts_with(&self, s: &str) -> bool {
        s.chars()
            .enumerate()
            .all(|(offset, c)| self.chars.get(self.pos + offset).copied() == Some(c))
    }

    fn error(&self, code: &'static str, message: String) -> StyleError {
        StyleError {
            code,
            span: self.span(),
            message,
        }
    }

    fn error_at(&self, span: Span, code: &'static str, message: String) -> StyleError {
        StyleError {
            code,
            span,
            message,
        }
    }

    fn skip_ws_and_comments(&mut self) -> Result<(), StyleError> {
        loop {
            while self.peek().is_some_and(char::is_whitespace) {
                self.bump();
            }
            if self.starts_with("/*") {
                let start = self.span();
                self.bump();
                self.bump();
                loop {
                    if self.eof() {
                        return Err(self.error_at(
                            start,
                            "AVSS_UNCLOSED_COMMENT",
                            "comment is never closed".into(),
                        ));
                    }
                    if self.starts_with("*/") {
                        self.bump();
                        self.bump();
                        break;
                    }
                    self.bump();
                }
                continue;
            }
            return Ok(());
        }
    }

    fn read_at_rule_name(&mut self) -> String {
        self.bump();
        let mut name = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == '-' {
                name.push(c);
                self.bump();
            } else {
                break;
            }
        }
        name
    }

    fn read_until_open_brace(&mut self) -> Result<String, StyleError> {
        let start = self.span();
        let mut out = String::new();
        loop {
            match self.peek() {
                None => {
                    return Err(self.error_at(
                        start,
                        "AVSS_UNCLOSED_BLOCK",
                        "rule has no `{` block".into(),
                    ))
                }
                Some('{') => return Ok(out),
                Some('}') => {
                    return Err(self.error_at(
                        start,
                        "AVSS_INVALID_SELECTOR",
                        "unexpected `}` before a rule block".into(),
                    ))
                }
                Some(c) => {
                    out.push(c);
                    self.bump();
                }
            }
        }
    }

    fn read_until_any(&mut self, stops: &[char]) -> Result<String, StyleError> {
        let start = self.span();
        let mut out = String::new();
        loop {
            match self.peek() {
                None => {
                    return Err(self.error_at(
                        start,
                        "AVSS_UNCLOSED_BLOCK",
                        "rule block is never closed".into(),
                    ))
                }
                Some(c) if stops.contains(&c) => return Ok(out),
                Some(c) => {
                    out.push(c);
                    self.bump();
                }
            }
        }
    }

    fn read_declaration_value(&mut self) -> Result<String, StyleError> {
        let start = self.span();
        let mut out = String::new();
        let mut depth = 0usize;
        let mut quote: Option<char> = None;
        loop {
            match self.peek() {
                None => {
                    return Err(self.error_at(
                        start,
                        "AVSS_UNCLOSED_BLOCK",
                        "rule block is never closed".into(),
                    ))
                }
                Some(c) => {
                    if let Some(q) = quote {
                        out.push(c);
                        self.bump();
                        if c == q {
                            quote = None;
                        }
                        continue;
                    }
                    match c {
                        '"' | '\'' => {
                            quote = Some(c);
                            out.push(c);
                            self.bump();
                        }
                        '(' => {
                            depth += 1;
                            out.push(c);
                            self.bump();
                        }
                        ')' => {
                            depth = depth.saturating_sub(1);
                            out.push(c);
                            self.bump();
                        }
                        ';' | '}' if depth == 0 => return Ok(out),
                        _ => {
                            out.push(c);
                            self.bump();
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(src: &str) -> StyleSheet {
        parse(src).unwrap_or_else(|e| panic!("expected style to parse, got {e}"))
    }

    #[test]
    fn parses_basic_rule() {
        let sheet = parse_ok("view { width: 100px; display: flex; }");
        assert_eq!(sheet.rules.len(), 1);
        let rule = &sheet.rules[0];
        assert_eq!(rule.selectors[0].compounds[0].tag.as_deref(), Some("view"));
        assert_eq!(rule.declarations.len(), 2);
        assert_eq!(
            rule.declarations[0].value,
            Value::Length {
                value: 100.0,
                unit: LengthUnit::Px
            }
        );
    }

    #[test]
    fn parses_selector_list_and_descendant() {
        let sheet = parse_ok(".card, .card .title text { color: #333; }");
        let rule = &sheet.rules[0];
        assert_eq!(rule.selectors.len(), 2);
        assert_eq!(rule.selectors[0].specificity(), (1, 0));
        let descendant = &rule.selectors[1];
        assert_eq!(descendant.compounds.len(), 3);
        assert_eq!(descendant.compounds[1].classes, vec!["title".to_string()]);
        assert_eq!(descendant.compounds[1].tag, None);
        assert_eq!(descendant.specificity(), (2, 1));
    }

    #[test]
    fn parses_compound_selector() {
        let sheet = parse_ok(".card.active { opacity: .5; }");
        let compound = &sheet.rules[0].selectors[0].compounds[0];
        assert_eq!(compound.classes, vec!["card".to_string(), "active".to_string()]);
        assert_eq!(
            sheet.rules[0].declarations[0].value,
            Value::Number(0.5)
        );
    }

    #[test]
    fn converts_rpx_to_px() {
        let sheet = parse_ok(".box { width: 100rpx; height: 750rpx; }");
        let decls = &sheet.rules[0].declarations;
        assert_eq!(decls[0].length_px(375.0), Some(50.0));
        assert_eq!(decls[1].length_px(375.0), Some(375.0));
        assert_eq!(rpx_to_px(100.0, 750.0), 100.0);
        assert_eq!(decls[0].length_px(414.0), Some(55.2));
    }

    #[test]
    fn keeps_unresolvable_units() {
        let sheet = parse_ok(".box { width: 50%; height: 2rem; }");
        let decls = &sheet.rules[0].declarations;
        assert_eq!(decls[0].length_px(375.0), None);
        assert_eq!(decls[1].length_px(375.0), None);
    }

    #[test]
    fn parses_variables() {
        let sheet = parse_ok(":root { --brand: #ff6600; } .btn { color: var(--brand); }");
        assert_eq!(sheet.rules.len(), 2);
        assert!(sheet.rules[0].selectors[0].root);
        assert_eq!(
            sheet.variables.get("--brand").map(String::as_str),
            Some("#ff6600")
        );
        assert_eq!(
            sheet.rules[1].declarations[0].value,
            Value::Variable("--brand".to_string())
        );
        assert!(sheet.warnings.is_empty());
    }

    #[test]
    fn warns_on_missing_variable() {
        let sheet = parse_ok(".btn { color: var(--missing); }");
        assert_eq!(sheet.warnings.len(), 1);
        assert!(sheet.warnings[0].contains("--missing"));
    }

    #[test]
    fn rejects_float() {
        let err = parse("view { float: left; }").unwrap_err();
        assert_eq!(err.code, "AVSS_UNSUPPORTED_PROPERTY");
    }

    #[test]
    fn rejects_grid_display() {
        let err = parse("view { display: grid; }").unwrap_err();
        assert_eq!(err.code, "AVSS_UNSUPPORTED_VALUE");
    }

    #[test]
    fn rejects_pseudo_class() {
        let err = parse(".btn:hover { opacity: .8; }").unwrap_err();
        assert_eq!(err.code, "AVSS_UNSUPPORTED_SELECTOR");
    }

    #[test]
    fn rejects_at_rule() {
        let err = parse("@media (min-width: 600px) { .a { color: red; } }").unwrap_err();
        assert_eq!(err.code, "AVSS_UNSUPPORTED_AT_RULE");
    }

    #[test]
    fn rejects_calc() {
        let err = parse(".a { width: calc(100% - 20px); }").unwrap_err();
        assert_eq!(err.code, "AVSS_CALC_NOT_ALLOWED");
    }

    #[test]
    fn rejects_unclosed_block() {
        let err = parse(".a { width: 10px;").unwrap_err();
        assert_eq!(err.code, "AVSS_UNCLOSED_BLOCK");
        assert_eq!(err.span.line, 1);
    }

    #[test]
    fn strips_important() {
        let sheet = parse_ok(".a { color: red !important; }");
        let decl = &sheet.rules[0].declarations[0];
        assert!(decl.important);
        assert_eq!(decl.value, Value::Raw("red".into()));
    }
}
