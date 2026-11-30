//! Semantic tree extraction from sanitised HTML fragments (spec §9).
//!
//! The same structure is used by the agent (tool routing), accessibility and the
//! market reviewer, so it is derived from the sanitised tree instead of being
//! maintained by the app.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::parse::{HtmlNode, HtmlNodeKind};
use super::sanitize::SanitizedView;

/// One action exposed by a semantic node (`data-action` / `data-args`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SemanticAction {
    /// Action name passed to `aiapp_on_action`.
    pub name: String,
    /// Arguments (always a JSON object; empty when the app omitted `data-args`).
    #[serde(default)]
    pub args: serde_json::Value,
}

/// Node of the semantic tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SemanticNode {
    /// Role (`screen` / `heading` / `button` / `list` / `item` / `checkbox` ...).
    pub role: String,
    /// Accessible name when one can be derived.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// State such as `{"checked": true}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<serde_json::Value>,
    /// Available actions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<SemanticAction>,
    /// Children.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<SemanticNode>,
}

impl SemanticNode {
    /// Serialize to pretty JSON (the shape in spec §9).
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("semantic tree is serialisable")
    }

    /// Number of nodes including this one.
    pub fn count(&self) -> usize {
        1 + self.children.iter().map(SemanticNode::count).sum::<usize>()
    }

    /// Depth-first search of the first node matching a role.
    pub fn find_role(&self, role: &str) -> Option<&SemanticNode> {
        if self.role == role {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find_role(role))
    }
}

/// Build the semantic tree of a sanitised view.
pub fn semantic_tree(view: &SanitizedView) -> SemanticNode {
    let mut labels = BTreeMap::new();
    collect_labels(&view.root, &mut labels);

    let mut children = Vec::new();
    for child in &view.root.children {
        if let Some(node) = build(child, &labels) {
            children.push(node);
        }
    }

    let name = find_heading(&children).or_else(|| view.root.attr("title").map(str::to_string));

    SemanticNode {
        role: "screen".into(),
        name,
        state: None,
        actions: Vec::new(),
        children,
    }
}

fn find_heading(nodes: &[SemanticNode]) -> Option<String> {
    for node in nodes {
        if node.role == "heading" {
            if let Some(name) = &node.name {
                return Some(name.clone());
            }
        }
        if let Some(found) = find_heading(&node.children) {
            return Some(found);
        }
    }
    None
}

fn collect_labels(node: &HtmlNode, out: &mut BTreeMap<String, String>) {
    if node.tag() == Some("label") {
        if let Some(for_id) = node.attr("for") {
            let text = node.text_content();
            if !text.is_empty() {
                out.insert(for_id.to_string(), text);
            }
        }
    }
    for child in &node.children {
        collect_labels(child, out);
    }
}

fn build(node: &HtmlNode, labels: &BTreeMap<String, String>) -> Option<SemanticNode> {
    let tag = node.tag()?;
    let role = role_for(node)?;
    let name = name_for(node, tag, labels);

    let actions = actions_for(node);
    let state = state_for(node, tag);

    let mut children = Vec::new();
    for child in &node.children {
        if let Some(child) = build(child, labels) {
            children.push(child);
        }
    }

    if role == "group" && name.is_none() && actions.is_empty() && children.is_empty() {
        return None;
    }

    Some(SemanticNode {
        role: role.into(),
        name,
        state,
        actions,
        children,
    })
}

fn role_for(node: &HtmlNode) -> Option<&'static str> {
    let tag = node.tag()?;
    Some(match tag {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "heading",
        "button" => "button",
        "a" if node.attr("href").is_some() => "link",
        "input" => match node
            .attr("type")
            .unwrap_or("text")
            .to_ascii_lowercase()
            .as_str()
        {
            "checkbox" => "checkbox",
            "radio" => "radio",
            "text" | "password" | "number" | "search" | "email" | "tel" => "textbox",
            _ => "textbox",
        },
        "textarea" => "textbox",
        "select" => "combobox",
        "option" => "option",
        "ul" | "ol" => "list",
        "li" => "item",
        "img" => "image",
        "table" => "table",
        "th" => "columnheader",
        "td" => "cell",
        "nav" => "navigation",
        "main" => "main",
        "header" => "banner",
        "footer" => "contentinfo",
        "aside" => "complementary",
        "p" => "text",
        "div" | "section" | "style" | "svg" => "group",
        _ => return None,
    })
}

fn name_for(node: &HtmlNode, tag: &str, labels: &BTreeMap<String, String>) -> Option<String> {
    if let Some(label) = node.attr("aria-label").filter(|s| !s.trim().is_empty()) {
        return Some(label.trim().to_string());
    }
    match tag {
        // Containers never take their name from descendants (that would repeat the
        // whole screen); only an explicit title applies.
        "div" | "section" | "ul" | "ol" | "style" | "svg" | "nav" | "main" | "header"
        | "footer" | "aside" => node.attr("title").map(|s| s.trim().to_string()),
        "img" => node
            .attr("alt")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        "input" | "textarea" => {
            let by_id = node.attr("id").and_then(|id| labels.get(id));
            by_id
                .cloned()
                .or_else(|| node.attr("placeholder").map(|s| s.trim().to_string()))
                .or_else(|| node.attr("value").map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
        }
        "table" => first_row_text(node),
        _ => {
            let text = node.text_content();
            if text.is_empty() {
                node.attr("title").map(|s| s.trim().to_string())
            } else {
                Some(text)
            }
        }
    }
}

fn first_row_text(table: &HtmlNode) -> Option<String> {
    fn find(node: &HtmlNode) -> Option<String> {
        if node.tag() == Some("tr") {
            let cells: Vec<String> = node
                .children
                .iter()
                .filter(|c| matches!(c.tag(), Some("th") | Some("td")))
                .map(|c| c.text_content())
                .filter(|t| !t.is_empty())
                .collect();
            if !cells.is_empty() {
                return Some(cells.join(" / "));
            }
        }
        node.children.iter().find_map(find)
    }
    find(table)
}

fn actions_for(node: &HtmlNode) -> Vec<SemanticAction> {
    let Some(name) = node.attr("data-action").filter(|s| !s.trim().is_empty()) else {
        return Vec::new();
    };
    let args = node
        .attr("data-args")
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| serde_json::json!({}));
    vec![SemanticAction {
        name: name.trim().to_string(),
        args,
    }]
}

fn state_for(node: &HtmlNode, tag: &str) -> Option<serde_json::Value> {
    match tag {
        "input" => match node
            .attr("type")
            .unwrap_or("text")
            .to_ascii_lowercase()
            .as_str()
        {
            "checkbox" | "radio" => {
                Some(serde_json::json!({ "checked": node.has_attr("checked") }))
            }
            _ => node
                .attr("value")
                .map(|v| serde_json::json!({ "value": v })),
        },
        "textarea" => Some(serde_json::json!({ "value": node.text_content() })),
        "option" => Some(serde_json::json!({ "selected": node.has_attr("selected") })),
        _ => None,
    }
}

/// Serialize a sanitised view directly to the semantic-tree JSON.
pub fn semantic_json(view: &SanitizedView) -> String {
    semantic_tree(view).to_json()
}

/// `true` when the fragment has no element with a `data-action`.
pub fn is_inert(view: &SanitizedView) -> bool {
    fn walk(node: &HtmlNode) -> bool {
        if node.attr("data-action").is_some() {
            return true;
        }
        node.children.iter().any(walk)
    }
    !walk(&view.root)
}

/// `true` when every text node is plain (used by tests to make sure nothing was lost).
pub fn text_nodes(node: &HtmlNode) -> usize {
    match &node.kind {
        HtmlNodeKind::Text(_) => 1,
        HtmlNodeKind::Element { .. } => node.children.iter().map(text_nodes).sum(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::sanitize::{sanitize_html, HtmlLimits, ViewPolicy};

    fn tree(src: &str) -> SemanticNode {
        let view = sanitize_html(src, &HtmlLimits::default(), &ViewPolicy::local_only());
        semantic_tree(&view)
    }

    #[test]
    fn todo_screen_matches_spec_example() {
        let root = tree(
            "<div class=\"page\"><h1>我的待办</h1><ul><li data-action=\"toggle\" data-args='{\"id\":\"a1\"}'>完成周报</li></ul><button data-action=\"add\">新增待办</button></div>",
        );
        assert_eq!(root.role, "screen");
        assert_eq!(root.name.as_deref(), Some("我的待办"));
        assert!(
            root.children[0].name.is_none(),
            "containers must not inherit descendant text"
        );

        let list = root.find_role("list").expect("list");
        let item = &list.children[0];
        assert_eq!(item.role, "item");
        assert_eq!(item.name.as_deref(), Some("完成周报"));
        assert_eq!(item.actions[0].name, "toggle");
        assert_eq!(item.actions[0].args["id"], "a1");

        let button = root.find_role("button").expect("button");
        assert_eq!(button.name.as_deref(), Some("新增待办"));
        assert_eq!(button.actions[0].name, "add");
    }

    #[test]
    fn form_controls_expose_state_and_names() {
        let root = tree(
            "<label for=\"done\">已完成</label><input id=\"done\" type=\"checkbox\" checked><input type=\"text\" placeholder=\"标题\">",
        );
        let checkbox = root.find_role("checkbox").expect("checkbox");
        assert_eq!(checkbox.name.as_deref(), Some("已完成"));
        assert_eq!(checkbox.state.as_ref().unwrap()["checked"], true);

        let textbox = root.find_role("textbox").expect("textbox");
        assert_eq!(textbox.name.as_deref(), Some("标题"));
    }

    #[test]
    fn images_use_alt_and_json_roundtrips() {
        let root = tree("<img src=\"resources/a.png\" alt=\"封面\">");
        let image = root.find_role("image").expect("image");
        assert_eq!(image.name.as_deref(), Some("封面"));
        assert!(root.to_json().contains("\"role\": \"image\""));
        assert!(root.count() >= 2);
    }
}
