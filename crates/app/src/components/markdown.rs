use dioxus::prelude::*;
use pulldown_cmark::{html, Options, Parser};

pub fn render_markdown_html(source: &str) -> String {
    let transformed = transform_wikilinks(source);
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);

    let parser = Parser::new_ext(&transformed, opts);
    let mut html_out = String::new();
    html::push_html(&mut html_out, parser);
    html_out
}

fn encode_query_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn transform_wikilinks(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 48);
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'[' && bytes[i + 1] == b'[' {
            if let Some(rel_end) = input[i + 2..].find("]]") {
                let inner = &input[i + 2..i + 2 + rel_end];
                let target = inner.split('|').next().unwrap_or(inner).trim();
                let display = inner.split('|').next_back().unwrap_or(inner).trim();
                let safe_display = display
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;");
                let href = format!("/graph?q={}", encode_query_component(target));
                out.push_str(&format!(
                    "<a class=\"nv-wikilink\" href=\"{href}\" title=\"Jump to {safe_display} in Knowledge Graph\">[[{safe_display}]]</a>"
                ));
                i = i + 2 + rel_end + 2;
                continue;
            }
        }
        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

#[component]
pub fn MarkdownPreview(content: String) -> Element {
    let html_str = render_markdown_html(&content);
    rsx! {
        div {
            class: "nv-prose",
            dangerous_inner_html: "{html_str}",
        }
    }
}
