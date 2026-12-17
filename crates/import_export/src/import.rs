use std::io::{Cursor, Read};

use neurovault_core::{validation::sanitize_tags, AppError, AppResult, SourceKind};
use neurovault_firecrawl::WebEvidenceClient;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use quick_xml::{events::Event as XmlEvent, Reader as XmlReader};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zip::ZipArchive;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportedNote {
    pub title: String,
    pub content: String,
    pub tags: Vec<String>,
    pub source_kind: SourceKind,
    pub source_url: Option<String>,
    pub source_label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportedEdge {
    pub source_label: String,
    pub target_label: String,
    pub relation: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportPayload {
    pub notes: Vec<ImportedNote>,
    pub edges: Vec<ImportedEdge>,
}

#[derive(Debug, Deserialize, Default)]
struct ObsidianFrontmatter {
    title: Option<String>,
    #[serde(default)]
    tags: FrontmatterTags,
    source: Option<String>,
    url: Option<String>,
    source_url: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(untagged)]
enum FrontmatterTags {
    #[default]
    None,
    List(Vec<String>),
    Single(String),
}

impl FrontmatterTags {
    fn into_vec(self) -> Vec<String> {
        match self {
            Self::None => Vec::new(),
            Self::List(v) => v,
            Self::Single(s) => s
                .split(|c: char| c == ',' || c.is_whitespace())
                .map(ToString::to_string)
                .collect(),
        }
    }
}

pub fn import_bytes(filename: &str, bytes: &[u8]) -> AppResult<ImportPayload> {
    let ext = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let stem = filename
        .rsplit('/')
        .next()
        .unwrap_or(filename)
        .rsplit('\\')
        .next()
        .unwrap_or(filename)
        .trim_end_matches(&format!(".{ext}"))
        .to_string();

    match ext.as_str() {
        "md" | "markdown" => {
            let text = String::from_utf8_lossy(bytes);
            Ok(ImportPayload {
                notes: vec![parse_markdown_note(&stem, &text)],
                edges: Vec::new(),
            })
        }
        "txt" => {
            let text = String::from_utf8_lossy(bytes).trim().to_string();
            if text.is_empty() {
                return Err(AppError::ImportExport("Text file is empty".into()));
            }
            Ok(ImportPayload {
                notes: vec![ImportedNote {
                    title: if stem.is_empty() { "Imported Text".into() } else { stem },
                    content: text,
                    tags: vec!["imported".into()],
                    source_kind: SourceKind::File,
                    source_url: None,
                    source_label: Some(filename.to_string()),
                }],
                edges: Vec::new(),
            })
        }
        "html" | "htm" => {
            let text = String::from_utf8_lossy(bytes);
            Ok(ImportPayload {
                notes: vec![parse_html(&stem, &text, filename)],
                edges: Vec::new(),
            })
        }
        "csv" => parse_csv(bytes, filename),
        "json" => parse_json(bytes),
        "docx" => Ok(ImportPayload {
            notes: vec![parse_docx(&stem, bytes, filename)?],
            edges: Vec::new(),
        }),
        "pdf" => Ok(ImportPayload {
            notes: vec![parse_pdf(&stem, bytes, filename)?],
            edges: Vec::new(),
        }),
        "zip" => parse_obsidian_zip(bytes),
        _ => Err(AppError::ImportExport(format!(
            "Unsupported file extension '.{ext}'. Supported: .md, .zip, .txt, .pdf, .docx, .html, .csv, .json"
        ))),
    }
}

pub async fn import_url(url: &str, client: &dyn WebEvidenceClient) -> AppResult<ImportedNote> {
    let doc = client.scrape(url).await?;
    let content = if doc.markdown.trim().is_empty() {
        doc.description
            .clone()
            .unwrap_or_else(|| format!("Captured link: {}", doc.url))
    } else {
        doc.markdown
    };
    Ok(ImportedNote {
        title: doc.title,
        content,
        tags: vec!["web-clip".into()],
        source_kind: SourceKind::Link,
        source_url: Some(doc.url.clone()),
        source_label: Some(extract_host(&doc.url)),
    })
}

fn extract_host(url: &str) -> String {
    url.trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or("Web")
        .to_string()
}

pub fn parse_markdown_note(fallback_title: &str, raw: &str) -> ImportedNote {
    let normalized = raw.replace("\r\n", "\n");
    let (frontmatter, body) = split_yaml_frontmatter(&normalized);
    let fm: ObsidianFrontmatter = frontmatter
        .and_then(|y| serde_yaml::from_str(y).ok())
        .unwrap_or_default();

    // Extract first H1 heading via pulldown-cmark if frontmatter title is absent
    let mut heading_title: Option<String> = None;
    let mut in_h1 = false;
    let mut buf = String::new();
    for ev in Parser::new(body) {
        match ev {
            Event::Start(Tag::Heading {
                level: pulldown_cmark::HeadingLevel::H1,
                ..
            }) => {
                in_h1 = true;
                buf.clear();
            }
            Event::Text(t) | Event::Code(t) if in_h1 => buf.push_str(&t),
            Event::End(TagEnd::Heading(pulldown_cmark::HeadingLevel::H1)) => {
                in_h1 = false;
                if heading_title.is_none() && !buf.trim().is_empty() {
                    heading_title = Some(buf.trim().to_string());
                }
            }
            _ => {}
        }
    }

    let title = fm
        .title
        .or(heading_title)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if fallback_title.trim().is_empty() {
                "Untitled Markdown Note".to_string()
            } else {
                fallback_title.to_string()
            }
        });

    let tags = sanitize_tags(&fm.tags.into_vec());
    let source_url = fm.source_url.or(fm.url);
    let source_label = fm
        .source
        .or_else(|| Some("Obsidian / Markdown".to_string()));

    ImportedNote {
        title,
        content: body.trim().to_string(),
        tags,
        source_kind: SourceKind::Import,
        source_url,
        source_label,
    }
}

fn split_yaml_frontmatter(input: &str) -> (Option<&str>, &str) {
    if let Some(rest) = input.strip_prefix("---\n") {
        if let Some(end_idx) = rest.find("\n---\n") {
            let yaml = &rest[..end_idx];
            let body = &rest[end_idx + 5..];
            return (Some(yaml), body);
        }
    }
    (None, input)
}

fn parse_obsidian_zip(bytes: &[u8]) -> AppResult<ImportPayload> {
    let cursor = Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor)
        .map_err(|e| AppError::ImportExport(format!("Invalid ZIP archive: {e}")))?;

    let mut notes = Vec::new();
    for i in 0..archive.len() {
        let mut file = archive
            .by_index(i)
            .map_err(|e| AppError::ImportExport(format!("ZIP read error: {e}")))?;
        if file.is_dir() {
            continue;
        }
        let name = file.name().to_string();
        if !name.to_ascii_lowercase().ends_with(".md") || name.contains("__MACOSX") {
            continue;
        }
        let mut content = String::new();
        file.read_to_string(&mut content)
            .map_err(|e| AppError::ImportExport(format!("Failed reading {name}: {e}")))?;
        let stem = name
            .rsplit('/')
            .next()
            .unwrap_or(&name)
            .trim_end_matches(".md");
        notes.push(parse_markdown_note(stem, &content));
    }

    if notes.is_empty() {
        return Err(AppError::ImportExport(
            "ZIP archive did not contain any .md files".into(),
        ));
    }
    Ok(ImportPayload {
        notes,
        edges: Vec::new(),
    })
}

pub fn parse_html(fallback_title: &str, html: &str, filename: &str) -> ImportedNote {
    let title = regex::Regex::new(r"(?is)<title[^>]*>(.*?)</title>")
        .ok()
        .and_then(|re| re.captures(html))
        .and_then(|c| c.get(1))
        .map(|m| decode_html_entities(m.as_str().trim()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if fallback_title.is_empty() {
                "Imported HTML Document".to_string()
            } else {
                fallback_title.to_string()
            }
        });

    // Strip script/style blocks then tags
    let no_scripts = regex::Regex::new(r"(?is)<(script|style)[^>]*>.*?</(script|style)>")
        .map(|re| re.replace_all(html, " ").into_owned())
        .unwrap_or_else(|_| html.to_string());
    let with_breaks = regex::Regex::new(r"(?i)</(p|div|h1|h2|h3|h4|li|br|tr)>")
        .map(|re| re.replace_all(&no_scripts, "\n").into_owned())
        .unwrap_or(no_scripts);
    let stripped = regex::Regex::new(r"(?s)<[^>]+>")
        .map(|re| re.replace_all(&with_breaks, " ").into_owned())
        .unwrap_or(with_breaks);

    let cleaned = decode_html_entities(&stripped)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");

    ImportedNote {
        title,
        content: if cleaned.is_empty() {
            "(Empty HTML document)".to_string()
        } else {
            cleaned
        },
        tags: vec!["html-import".into()],
        source_kind: SourceKind::File,
        source_url: None,
        source_label: Some(filename.to_string()),
    }
}

fn decode_html_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

pub fn parse_csv(bytes: &[u8], filename: &str) -> AppResult<ImportPayload> {
    let mut reader = csv::ReaderBuilder::new().flexible(true).from_reader(bytes);
    let headers: Vec<String> = reader
        .headers()
        .map_err(|e| AppError::ImportExport(format!("Invalid CSV headers: {e}")))?
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();

    let title_idx = headers
        .iter()
        .position(|h| matches!(h.as_str(), "title" | "name" | "topic" | "subject"));
    let content_idx = headers.iter().position(|h| {
        matches!(
            h.as_str(),
            "content" | "body" | "note" | "notes" | "text" | "summary"
        )
    });
    let tags_idx = headers.iter().position(|h| h == "tags" || h == "tag");
    let url_idx = headers
        .iter()
        .position(|h| matches!(h.as_str(), "source_url" | "url" | "link"));

    let mut notes = Vec::new();
    for (row_i, rec_res) in reader.records().enumerate() {
        let rec = rec_res.map_err(|e| AppError::ImportExport(format!("CSV row error: {e}")))?;
        let title = title_idx
            .and_then(|i| rec.get(i))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("CSV Entry {}", row_i + 1));

        let content = content_idx
            .and_then(|i| rec.get(i))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| {
                headers
                    .iter()
                    .enumerate()
                    .filter_map(|(i, h)| rec.get(i).map(|v| format!("- **{h}**: {v}")))
                    .collect::<Vec<_>>()
                    .join("\n")
            });

        let tags = tags_idx
            .and_then(|i| rec.get(i))
            .map(|raw| {
                sanitize_tags(
                    &raw.split([',', ';', '|'])
                        .map(ToString::to_string)
                        .collect::<Vec<_>>(),
                )
            })
            .unwrap_or_else(|| vec!["csv-import".into()]);

        let source_url = url_idx
            .and_then(|i| rec.get(i))
            .map(str::trim)
            .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
            .map(ToString::to_string);

        notes.push(ImportedNote {
            title,
            content,
            tags,
            source_kind: SourceKind::Import,
            source_url,
            source_label: Some(filename.to_string()),
        });
    }

    if notes.is_empty() {
        return Err(AppError::ImportExport("CSV file contained no rows".into()));
    }
    Ok(ImportPayload {
        notes,
        edges: Vec::new(),
    })
}

pub fn parse_json(bytes: &[u8]) -> AppResult<ImportPayload> {
    let val: Value = serde_json::from_slice(bytes)
        .map_err(|e| AppError::ImportExport(format!("Invalid JSON file: {e}")))?;

    let mut notes = Vec::new();
    let mut edges = Vec::new();

    // Support NeuroVault full export bundle (`items` + `graph.edges`) or array of note objects
    let items_arr = val
        .get("items")
        .and_then(|v| v.as_array())
        .or_else(|| val.get("notes").and_then(|v| v.as_array()))
        .or_else(|| val.as_array());

    if let Some(arr) = items_arr {
        for (idx, item) in arr.iter().enumerate() {
            let title = item
                .get("title")
                .or_else(|| item.get("label"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let content = item
                .get("content")
                .or_else(|| item.get("body"))
                .or_else(|| item.get("summary"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if title.is_empty() && content.is_empty() {
                continue;
            }
            let tags: Vec<String> = item
                .get("tags")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(ToString::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let source_url = item
                .get("source_url")
                .and_then(|v| v.as_str())
                .map(ToString::to_string);
            let source_label = item
                .get("source_label")
                .and_then(|v| v.as_str())
                .map(ToString::to_string)
                .or_else(|| Some("JSON Import".to_string()));

            notes.push(ImportedNote {
                title: if title.is_empty() {
                    format!("JSON Item {}", idx + 1)
                } else {
                    title.to_string()
                },
                content: if content.is_empty() {
                    title.to_string()
                } else {
                    content.to_string()
                },
                tags: sanitize_tags(&tags),
                source_kind: SourceKind::Import,
                source_url,
                source_label,
            });
        }
    }

    // Reconstruct edges by node label if graph bundle is present
    if let (Some(g_nodes), Some(g_edges)) = (
        val.pointer("/graph/nodes").and_then(|v| v.as_array()),
        val.pointer("/graph/edges").and_then(|v| v.as_array()),
    ) {
        let mut id_label = std::collections::HashMap::new();
        for n in g_nodes {
            if let (Some(id), Some(label)) = (
                n.get("id").and_then(|v| v.as_str()),
                n.get("label").and_then(|v| v.as_str()),
            ) {
                id_label.insert(id.to_string(), label.to_string());
            }
        }
        for e in g_edges {
            if let (Some(s), Some(t)) = (
                e.get("source_id").and_then(|v| v.as_str()),
                e.get("target_id").and_then(|v| v.as_str()),
            ) {
                if let (Some(sl), Some(tl)) = (id_label.get(s), id_label.get(t)) {
                    let relation = e
                        .get("relation")
                        .and_then(|v| v.as_str())
                        .unwrap_or("relates to")
                        .to_string();
                    edges.push(ImportedEdge {
                        source_label: sl.clone(),
                        target_label: tl.clone(),
                        relation,
                    });
                }
            }
        }
    }

    if notes.is_empty() {
        return Err(AppError::ImportExport(
            "JSON did not contain any recognizable notes or items".into(),
        ));
    }

    Ok(ImportPayload { notes, edges })
}

pub fn parse_docx(fallback_title: &str, bytes: &[u8], filename: &str) -> AppResult<ImportedNote> {
    let cursor = Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor)
        .map_err(|e| AppError::ImportExport(format!("Invalid DOCX archive: {e}")))?;
    let mut doc_xml = archive
        .by_name("word/document.xml")
        .map_err(|_| AppError::ImportExport("DOCX missing word/document.xml".into()))?;
    let mut xml = String::new();
    doc_xml
        .read_to_string(&mut xml)
        .map_err(|e| AppError::ImportExport(format!("Failed reading DOCX XML: {e}")))?;

    let mut reader = XmlReader::from_str(&xml);
    let mut paragraphs = Vec::new();
    let mut current = String::new();
    let mut in_text = false;

    loop {
        match reader.read_event() {
            Ok(XmlEvent::Start(e)) => {
                if e.local_name().as_ref() == b"t" {
                    in_text = true;
                }
            }
            Ok(XmlEvent::Text(t)) if in_text => {
                if let Ok(decoded) = t.unescape() {
                    current.push_str(&decoded);
                }
            }
            Ok(XmlEvent::End(e)) => match e.local_name().as_ref() {
                b"t" => in_text = false,
                b"p" => {
                    let trimmed = current.trim();
                    if !trimmed.is_empty() {
                        paragraphs.push(trimmed.to_string());
                    }
                    current.clear();
                }
                _ => {}
            },
            Ok(XmlEvent::Eof) => break,
            Err(e) => {
                return Err(AppError::ImportExport(format!("DOCX XML parse error: {e}")));
            }
            _ => {}
        }
    }

    if paragraphs.is_empty() {
        return Err(AppError::ImportExport(
            "DOCX contained no readable text".into(),
        ));
    }

    let title = if fallback_title.trim().is_empty() {
        paragraphs[0].chars().take(80).collect()
    } else {
        fallback_title.to_string()
    };

    Ok(ImportedNote {
        title,
        content: paragraphs.join("\n\n"),
        tags: vec!["docx-import".into()],
        source_kind: SourceKind::File,
        source_url: None,
        source_label: Some(filename.to_string()),
    })
}

pub fn parse_pdf(fallback_title: &str, bytes: &[u8], filename: &str) -> AppResult<ImportedNote> {
    let doc = lopdf::Document::load_mem(bytes)
        .map_err(|e| AppError::ImportExport(format!("Failed parsing PDF: {e}")))?;
    let pages: Vec<u32> = doc.get_pages().keys().copied().collect();
    let text = doc
        .extract_text(&pages)
        .unwrap_or_default()
        .trim()
        .to_string();

    if text.is_empty() {
        return Err(AppError::ImportExport(
            "PDF contained no extractable text layer".into(),
        ));
    }

    Ok(ImportedNote {
        title: if fallback_title.trim().is_empty() {
            "Imported PDF Document".into()
        } else {
            fallback_title.to_string()
        },
        content: text,
        tags: vec!["pdf-import".into()],
        source_kind: SourceKind::File,
        source_url: None,
        source_label: Some(filename.to_string()),
    })
}
