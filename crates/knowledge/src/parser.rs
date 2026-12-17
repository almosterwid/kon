use regex::Regex;
use std::sync::OnceLock;

fn wikilink_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\[\[([^\]\|#]+)(?:#[^\]\|]+)?(?:\|[^\]]+)?\]\]")
            .unwrap_or_else(|_| unreachable!("static wikilink regex is valid"))
    })
}

fn inline_tag_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:^|\s)#([a-zA-Z][a-zA-Z0-9_\-/]{1,36})")
            .unwrap_or_else(|_| unreachable!("static tag regex is valid"))
    })
}

pub fn extract_wikilinks(markdown: &str) -> Vec<String> {
    let mut links = Vec::new();
    for cap in wikilink_regex().captures_iter(markdown) {
        if let Some(m) = cap.get(1) {
            let target = m.as_str().trim().to_string();
            if !target.is_empty() && !links.contains(&target) {
                links.push(target);
            }
        }
    }
    links
}

pub fn extract_inline_tags(markdown: &str) -> Vec<String> {
    let mut tags = Vec::new();
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('#') && trimmed.contains(' ') {
            // Skip Markdown headings like "# Heading"
            continue;
        }
        for cap in inline_tag_regex().captures_iter(line) {
            if let Some(m) = cap.get(1) {
                let tag = m.as_str().to_ascii_lowercase();
                if !tags.contains(&tag) {
                    tags.push(tag);
                }
            }
        }
    }
    tags
}

pub fn summarize_markdown(markdown: &str, max_chars: usize) -> String {
    let mut parts = Vec::new();
    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with("---")
            || trimmed.starts_with("```")
        {
            continue;
        }
        let cleaned = trimmed
            .trim_start_matches("- ")
            .trim_start_matches("* ")
            .replace("[[", "")
            .replace("]]", "");
        if !cleaned.is_empty() {
            parts.push(cleaned);
        }
        if parts.join(" ").len() >= max_chars {
            break;
        }
    }
    let joined = parts.join(" ");
    if joined.chars().count() <= max_chars {
        joined
    } else {
        let cut: String = joined.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{}…", cut.trim_end())
    }
}
