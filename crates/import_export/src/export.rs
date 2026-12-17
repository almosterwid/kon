use std::{
    collections::HashMap,
    io::{Cursor, Write},
};

use chrono::{DateTime, Utc};
use neurovault_core::{
    AppError, AppResult, KnowledgeGraphSnapshot, KnowledgeItem, VerificationClaim, VerificationRun,
    VerificationStatus,
};
use neurovault_graph::{ColorMode, ForceGraphEngine};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultExportBundle {
    pub exported_at: DateTime<Utc>,
    pub format_version: String,
    pub items: Vec<KnowledgeItem>,
    pub graph: KnowledgeGraphSnapshot,
    pub verification_runs: Vec<VerificationRun>,
}

/// Export full vault as JSON preserving all nodes, edges, tags, and verification history.
pub fn export_json_bundle(
    items: &[KnowledgeItem],
    graph: &KnowledgeGraphSnapshot,
    runs: &[VerificationRun],
) -> AppResult<Vec<u8>> {
    let bundle = VaultExportBundle {
        exported_at: Utc::now(),
        format_version: "neurovault-1.0".to_string(),
        items: items.to_vec(),
        graph: graph.clone(),
        verification_runs: runs.to_vec(),
    };
    serde_json::to_vec_pretty(&bundle)
        .map_err(|e| AppError::ImportExport(format!("JSON export failed: {e}")))
}

/// Export Obsidian-compatible Markdown vault as a .zip preserving YAML frontmatter,
/// [[wikilinks]], tags, and per-note verification findings.
pub fn export_obsidian_zip(
    items: &[KnowledgeItem],
    runs: &[VerificationRun],
) -> AppResult<Vec<u8>> {
    let mut claims_by_item: HashMap<Uuid, Vec<&VerificationClaim>> = HashMap::new();
    for run in runs {
        for claim in &run.claims {
            claims_by_item
                .entry(claim.knowledge_item_id)
                .or_default()
                .push(claim);
        }
    }

    let mut buffer = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut buffer);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        let mut index_md = String::from("# Kon Export — Verification Overview\n\n");
        index_md.push_str(&format!(
            "Exported at: `{}`\n\n| Note | Status | Tags | Linked |\n| --- | --- | --- | --- |\n",
            Utc::now().to_rfc3339()
        ));

        for item in items {
            let safe_name = sanitize_filename(&item.title);
            let filename = format!("{safe_name}.md");

            let mut md = String::from("---\n");
            md.push_str(&format!("title: {:?}\n", item.title));
            md.push_str(&format!(
                "verification_status: {}\n",
                item.verification_status.as_str()
            ));
            md.push_str(&format!("created_at: {}\n", item.created_at.to_rfc3339()));
            md.push_str(&format!("updated_at: {}\n", item.updated_at.to_rfc3339()));
            if let Some(ref src) = item.source_label {
                md.push_str(&format!("source: {:?}\n", src));
            }
            if let Some(ref url) = item.source_url {
                md.push_str(&format!("source_url: {:?}\n", url));
            }
            if !item.tags.is_empty() {
                md.push_str("tags:\n");
                for tag in &item.tags {
                    md.push_str(&format!("  - {tag}\n"));
                }
            }
            md.push_str("---\n\n");
            md.push_str(&item.content);
            md.push('\n');

            if let Some(claims) = claims_by_item.get(&item.id) {
                md.push_str("\n---\n\n## Verification Log\n\n");
                for c in claims {
                    md.push_str(&format!(
                        "- **[{} · {:.0}%]** {} *(checked {}, review: {})*\n",
                        c.verdict.as_str().to_uppercase(),
                        c.confidence * 100.0,
                        c.claim_text,
                        c.checked_at.format("%Y-%m-%d %H:%M UTC"),
                        c.user_decision.as_str()
                    ));
                    if !c.rationale.is_empty() {
                        md.push_str(&format!("  - Rationale: {}\n", c.rationale));
                    }
                    for cite in &c.citations {
                        md.push_str(&format!("  - Source: [{}]({})\n", cite.title, cite.url));
                    }
                }
            }

            zip.start_file(filename, options)
                .map_err(|e| AppError::ImportExport(format!("ZIP start_file error: {e}")))?;
            zip.write_all(md.as_bytes())
                .map_err(|e| AppError::ImportExport(format!("ZIP write error: {e}")))?;

            index_md.push_str(&format!(
                "| [[{}]] | {} | {} | {} |\n",
                item.title,
                item.verification_status.as_str(),
                item.tags.join(", "),
                item.linked_count
            ));
        }

        zip.start_file("_Verification_Overview.md", options)
            .map_err(|e| AppError::ImportExport(format!("ZIP index error: {e}")))?;
        zip.write_all(index_md.as_bytes())
            .map_err(|e| AppError::ImportExport(format!("ZIP index write error: {e}")))?;

        zip.finish()
            .map_err(|e| AppError::ImportExport(format!("ZIP finish error: {e}")))?;
    }

    Ok(buffer.into_inner())
}

fn sanitize_filename(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "note".to_string()
    } else {
        trimmed.chars().take(72).collect()
    }
}

/// Export items and verification summaries as CSV.
pub fn export_csv(items: &[KnowledgeItem], runs: &[VerificationRun]) -> AppResult<Vec<u8>> {
    let mut latest_check: HashMap<Uuid, DateTime<Utc>> = HashMap::new();
    for run in runs {
        for claim in &run.claims {
            latest_check
                .entry(claim.knowledge_item_id)
                .and_modify(|prev| {
                    if claim.checked_at > *prev {
                        *prev = claim.checked_at;
                    }
                })
                .or_insert(claim.checked_at);
        }
    }

    let mut wtr = csv::Writer::from_writer(Vec::new());
    wtr.write_record([
        "id",
        "title",
        "source_kind",
        "source_label",
        "source_url",
        "tags",
        "linked_count",
        "verification_status",
        "last_verified_at",
        "created_at",
        "content",
    ])
    .map_err(|e| AppError::ImportExport(e.to_string()))?;

    for item in items {
        let last_checked = latest_check
            .get(&item.id)
            .map(|d| d.to_rfc3339())
            .unwrap_or_default();
        wtr.write_record([
            item.id.to_string(),
            item.title.clone(),
            item.source_kind.as_str().to_string(),
            item.source_label.clone().unwrap_or_default(),
            item.source_url.clone().unwrap_or_default(),
            item.tags.join(", "),
            item.linked_count.to_string(),
            item.verification_status.as_str().to_string(),
            last_checked,
            item.created_at.to_rfc3339(),
            item.content.clone(),
        ])
        .map_err(|e| AppError::ImportExport(e.to_string()))?;
    }

    wtr.into_inner()
        .map_err(|e| AppError::ImportExport(e.to_string()))
}

/// Export a clean standards-compliant PDF 1.4 vault report in pure Rust.
pub fn export_pdf_report(items: &[KnowledgeItem], runs: &[VerificationRun]) -> AppResult<Vec<u8>> {
    let mut lines: Vec<String> = Vec::new();
    lines.push("KON KNOWLEDGE & VERIFICATION REPORT".to_string());
    lines.push(format!(
        "Generated: {}",
        Utc::now().format("%Y-%m-%d %H:%M UTC")
    ));
    lines.push(format!(
        "Items: {}   |   Verification Runs: {}",
        items.len(),
        runs.len()
    ));
    lines.push(
        "------------------------------------------------------------------------".to_string(),
    );

    for item in items {
        lines.push(format!(
            "[{}] {}  (links: {})",
            item.verification_status.as_str().to_uppercase(),
            ascii_safe(&item.title),
            item.linked_count
        ));
        if !item.tags.is_empty() {
            lines.push(format!("  Tags: {}", ascii_safe(&item.tags.join(", "))));
        }
        if let Some(ref src) = item.source_label {
            lines.push(format!("  Source: {}", ascii_safe(src)));
        }
        let summary = item
            .summary
            .as_deref()
            .unwrap_or(&item.content)
            .replace('\n', " ");
        for chunk in wrap_text(&ascii_safe(&summary), 86).into_iter().take(4) {
            lines.push(format!("  {chunk}"));
        }
        lines.push(String::new());
    }

    if !runs.is_empty() {
        lines.push("VERIFICATION CLAIMS LOG".to_string());
        lines.push(
            "------------------------------------------------------------------------".to_string(),
        );
        for run in runs.iter().take(12) {
            for claim in &run.claims {
                lines.push(format!(
                    "[{} {:.0}%] {}",
                    claim.verdict.as_str().to_uppercase(),
                    claim.confidence * 100.0,
                    ascii_safe(&claim.claim_text)
                ));
                lines.push(format!(
                    "  Checked: {}  |  Review: {}",
                    claim.checked_at.format("%Y-%m-%d"),
                    claim.user_decision.as_str()
                ));
            }
        }
    }

    Ok(build_simple_pdf(&lines))
}

fn ascii_safe(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '—' | '–' => '-',
            '…' => '.',
            '•' | '·' => '*',
            '’' | '‘' => '\'',
            '“' | '”' => '"',
            c if c.is_ascii() && !c.is_control() => c,
            _ => ' ',
        })
        .collect()
}

fn wrap_text(s: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        if !cur.is_empty() && cur.len() + 1 + word.len() > width {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn pdf_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)")
}

fn build_simple_pdf(lines: &[String]) -> Vec<u8> {
    let lines_per_page = 48usize;
    let pages: Vec<&[String]> = if lines.is_empty() {
        vec![&[]]
    } else {
        lines.chunks(lines_per_page).collect()
    };

    let mut objects: Vec<String> = Vec::new();
    // 1: Catalog, 2: Pages, 3: Font
    objects.push("<< /Type /Catalog /Pages 2 0 R >>".to_string());
    let mut page_refs = Vec::new();
    let first_page_obj = 4usize;
    for i in 0..pages.len() {
        page_refs.push(format!("{} 0 R", first_page_obj + i * 2));
    }
    objects.push(format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        page_refs.join(" "),
        pages.len()
    ));
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string());

    for (idx, chunk) in pages.iter().enumerate() {
        let content_obj_num = first_page_obj + idx * 2 + 1;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
            content_obj_num
        ));

        let mut stream = String::from("BT\n/F1 10 Tf\n48 750 Td\n14 TL\n");
        for (li, line) in chunk.iter().enumerate() {
            if li > 0 {
                stream.push_str("T*\n");
            }
            stream.push_str(&format!("({}) Tj\n", pdf_escape(line)));
        }
        stream.push_str("ET\n");
        objects.push(format!(
            "<< /Length {} >>\nstream\n{}endstream",
            stream.len(),
            stream
        ));
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = vec![0usize];
    for (idx, obj) in objects.iter().enumerate() {
        offsets.push(out.len());
        let entry = format!("{} 0 obj\n{}\nendobj\n", idx + 1, obj);
        out.extend_from_slice(entry.as_bytes());
    }
    let xref_pos = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets.iter().skip(1) {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            objects.len() + 1,
            xref_pos
        )
        .as_bytes(),
    );
    out
}

/// Export the knowledge graph as a crisp vector SVG using Rust Barnes-Hut layout.
pub fn export_graph_svg(graph: &KnowledgeGraphSnapshot, dark: bool) -> String {
    let width = 1200.0_f64;
    let height = 800.0_f64;
    let mut engine = ForceGraphEngine::new();
    engine.viewport.width = width;
    engine.viewport.height = height;
    engine.load_snapshot(graph);
    for _ in 0..140 {
        engine.step();
    }
    engine.fit_to_view();

    let bg = if dark { "#070B14" } else { "#F5F7FB" };
    let edge_stroke = if dark {
        "rgba(148,163,184,0.28)"
    } else {
        "rgba(51,65,85,0.25)"
    };
    let text_fill = if dark { "#E2E8F0" } else { "#0F172A" };

    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">
<rect width="100%" height="100%" fill="{bg}" />
<g stroke="{edge_stroke}" stroke-width="1.35">
"##,
        w = width as u32,
        h = height as u32
    );

    for &(s, t, _, _, _) in &engine.edges {
        let (x1, y1) = engine
            .viewport
            .world_to_screen(engine.nodes[s].x, engine.nodes[s].y);
        let (x2, y2) = engine
            .viewport
            .world_to_screen(engine.nodes[t].x, engine.nodes[t].y);
        svg.push_str(&format!(
            r#"<line x1="{x1:.1}" y1="{y1:.1}" x2="{x2:.1}" y2="{y2:.1}" />"#
        ));
        svg.push('\n');
    }
    svg.push_str("</g>\n<g>\n");

    for n in &engine.nodes {
        let (sx, sy) = engine.viewport.world_to_screen(n.x, n.y);
        let color = ForceGraphEngine::node_color(&n.node, ColorMode::Status, dark);
        let r = (n.radius * engine.viewport.zoom).clamp(4.5, 18.0);
        let safe_label = n
            .node
            .label
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        svg.push_str(&format!(
            r#"<circle cx="{sx:.1}" cy="{sy:.1}" r="{r:.1}" fill="{color}" stroke="{bg}" stroke-width="1.5" />"#
        ));
        svg.push('\n');
        svg.push_str(&format!(
            r#"<text x="{tx:.1}" y="{ty:.1}" fill="{text_fill}" font-family="Inter, -apple-system, sans-serif" font-size="11" text-anchor="middle">{safe_label}</text>"#,
            tx = sx,
            ty = sy + r + 13.0
        ));
        svg.push('\n');
    }
    svg.push_str("</g>\n</svg>");
    svg
}

/// Export the knowledge graph as a crisp raster PNG image in pure Rust.
pub fn export_graph_png(graph: &KnowledgeGraphSnapshot, dark: bool) -> AppResult<Vec<u8>> {
    let width = 1200u32;
    let height = 800u32;
    let mut engine = ForceGraphEngine::new();
    engine.viewport.width = f64::from(width);
    engine.viewport.height = f64::from(height);
    engine.load_snapshot(graph);
    for _ in 0..140 {
        engine.step();
    }
    engine.fit_to_view();

    let bg: [u8; 4] = if dark {
        [7, 11, 20, 255]
    } else {
        [245, 247, 251, 255]
    };
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for px in pixels.as_chunks_mut::<4>().0 {
        *px = bg;
    }

    let edge_color: [u8; 4] = if dark {
        [100, 125, 165, 95]
    } else {
        [71, 85, 105, 85]
    };

    for &(s, t, _, _, _) in &engine.edges {
        let (x1, y1) = engine
            .viewport
            .world_to_screen(engine.nodes[s].x, engine.nodes[s].y);
        let (x2, y2) = engine
            .viewport
            .world_to_screen(engine.nodes[t].x, engine.nodes[t].y);
        draw_line(&mut pixels, width, height, (x1, y1), (x2, y2), edge_color);
    }

    for n in &engine.nodes {
        let (sx, sy) = engine.viewport.world_to_screen(n.x, n.y);
        let r = (n.radius * engine.viewport.zoom).clamp(5.0, 20.0);
        let color = match n.node.verification_status {
            VerificationStatus::Verified => [16, 185, 129, 255],
            VerificationStatus::Disputed => [245, 158, 11, 255],
            VerificationStatus::Unchecked => [79, 139, 255, 255],
        };
        draw_circle(
            &mut pixels,
            width,
            height,
            sx,
            sy,
            r + 4.0,
            [color[0], color[1], color[2], 55],
        );
        draw_circle(&mut pixels, width, height, sx, sy, r, color);
    }

    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| AppError::ImportExport(format!("PNG header error: {e}")))?;
        writer
            .write_image_data(&pixels)
            .map_err(|e| AppError::ImportExport(format!("PNG encode error: {e}")))?;
    }
    Ok(out)
}

fn blend_pixel(buf: &mut [u8], width: u32, height: u32, x: i32, y: i32, rgba: [u8; 4]) {
    if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
        return;
    }
    let idx = ((y as u32 * width + x as u32) * 4) as usize;
    let a = f32::from(rgba[3]) / 255.0;
    let inv = 1.0 - a;
    buf[idx] = (f32::from(rgba[0]) * a + f32::from(buf[idx]) * inv) as u8;
    buf[idx + 1] = (f32::from(rgba[1]) * a + f32::from(buf[idx + 1]) * inv) as u8;
    buf[idx + 2] = (f32::from(rgba[2]) * a + f32::from(buf[idx + 2]) * inv) as u8;
    buf[idx + 3] = 255;
}

fn draw_line(
    buf: &mut [u8],
    width: u32,
    height: u32,
    start: (f64, f64),
    end: (f64, f64),
    rgba: [u8; 4],
) {
    let (x1, y1) = start;
    let (x2, y2) = end;
    let steps = ((x2 - x1).abs().max((y2 - y1).abs())).ceil() as i32;
    if steps == 0 {
        return;
    }
    for i in 0..=steps {
        let t = f64::from(i) / f64::from(steps);
        let x = (x1 + (x2 - x1) * t).round() as i32;
        let y = (y1 + (y2 - y1) * t).round() as i32;
        blend_pixel(buf, width, height, x, y, rgba);
    }
}

fn draw_circle(buf: &mut [u8], width: u32, height: u32, cx: f64, cy: f64, r: f64, rgba: [u8; 4]) {
    let ri = r.ceil() as i32;
    for dy in -ri..=ri {
        for dx in -ri..=ri {
            let d = (f64::from(dx * dx + dy * dy)).sqrt();
            if d <= r {
                blend_pixel(
                    buf,
                    width,
                    height,
                    cx.round() as i32 + dx,
                    cy.round() as i32 + dy,
                    rgba,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::*;
    use neurovault_core::{EdgeKind, GraphEdge, GraphNode, NodeKind, SourceKind};

    fn sample_item() -> KnowledgeItem {
        let now = Utc::now();
        KnowledgeItem {
            id: Uuid::new_v4(),
            user_id: Uuid::new_v4(),
            title: "Quantum Error Correction".into(),
            content: "# Quantum Error Correction\n\nSurface codes link to [[Fault Tolerance]] and #physics.".into(),
            summary: Some("Surface codes protect logical qubits.".into()),
            source_kind: SourceKind::Note,
            source_url: Some("https://example.org/qec".into()),
            source_label: Some("ArXiv".into()),
            tags: vec!["quantum".into(), "physics".into()],
            verification_status: VerificationStatus::Verified,
            linked_count: 2,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn markdown_frontmatter_and_wikilinks_roundtrip() {
        let raw = "---\ntitle: Surface Codes\ntags:\n  - quantum\n  - error-correction\nsource: Nature\n---\n# Ignored H1\nBody with [[Logical Qubit]] link.";
        let parsed = parse_markdown_note("fallback", raw);
        assert_eq!(parsed.title, "Surface Codes");
        assert_eq!(parsed.tags, vec!["quantum", "error-correction"]);
        assert_eq!(parsed.source_label.as_deref(), Some("Nature"));
        assert!(parsed.content.contains("[[Logical Qubit]]"));
    }

    #[test]
    fn obsidian_zip_export_and_reimport_preserves_content_and_tags() {
        let item = sample_item();
        let zip_bytes = export_obsidian_zip(std::slice::from_ref(&item), &[]).expect("zip export");
        let reimported = import_bytes("vault.zip", &zip_bytes).expect("zip reimport");
        assert!(reimported
            .notes
            .iter()
            .any(|n| n.title == "Quantum Error Correction"
                && n.tags.contains(&"quantum".to_string())));
    }

    #[test]
    fn json_csv_pdf_svg_png_exports_succeed() {
        let item = sample_item();
        let n1 = GraphNode {
            id: item.id,
            user_id: item.user_id,
            knowledge_item_id: Some(item.id),
            label: item.title.clone(),
            kind: NodeKind::Note,
            tags: item.tags.clone(),
            source_label: item.source_label.clone(),
            verification_status: VerificationStatus::Verified,
            degree: 1,
            summary: item.summary.clone(),
        };
        let n2 = GraphNode {
            id: Uuid::new_v4(),
            user_id: item.user_id,
            knowledge_item_id: None,
            label: "Fault Tolerance".into(),
            kind: NodeKind::Concept,
            tags: vec!["quantum".into()],
            source_label: None,
            verification_status: VerificationStatus::Unchecked,
            degree: 1,
            summary: None,
        };
        let graph = KnowledgeGraphSnapshot {
            nodes: vec![n1.clone(), n2.clone()],
            edges: vec![GraphEdge {
                id: Uuid::new_v4(),
                user_id: item.user_id,
                source_id: n1.id,
                target_id: n2.id,
                relation: "links to".into(),
                kind: EdgeKind::Wikilink,
                weight: 1.0,
            }],
        };

        let json_bytes =
            export_json_bundle(std::slice::from_ref(&item), &graph, &[]).expect("json");
        let re_json = parse_json(&json_bytes).expect("parse json");
        assert_eq!(re_json.notes.len(), 1);
        assert_eq!(re_json.edges.len(), 1);

        let csv_bytes = export_csv(std::slice::from_ref(&item), &[]).expect("csv");
        let re_csv = parse_csv(&csv_bytes, "export.csv").expect("parse csv");
        assert_eq!(re_csv.notes.len(), 1);

        let pdf_bytes = export_pdf_report(&[item], &[]).expect("pdf");
        assert!(pdf_bytes.starts_with(b"%PDF-1.4"));

        let svg = export_graph_svg(&graph, true);
        assert!(svg.contains("<svg") && svg.contains("Quantum Error Correction"));

        let png = export_graph_png(&graph, true).expect("png");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn html_and_docx_import_extract_text() {
        let html = "<html><head><title>Test Paper</title></head><body><script>evil()</script><h1>Heading</h1><p>First paragraph.</p></body></html>";
        let note = parse_html("fallback", html, "paper.html");
        assert_eq!(note.title, "Test Paper");
        assert!(note.content.contains("First paragraph."));
        assert!(!note.content.contains("evil()"));

        // Minimal synthetic DOCX zip with word/document.xml
        let mut buf = Cursor::new(Vec::new());
        {
            let mut z = ZipWriter::new(&mut buf);
            let opts = SimpleFileOptions::default();
            z.start_file("word/document.xml", opts).expect("start");
            z.write_all(
                br#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello NeuroVault DOCX</w:t></w:r></w:p></w:body></w:document>"#,
            )
            .expect("write");
            z.finish().expect("finish");
        }
        let docx_note = parse_docx("My Doc", &buf.into_inner(), "mydoc.docx").expect("docx");
        assert_eq!(docx_note.title, "My Doc");
        assert!(docx_note.content.contains("Hello NeuroVault DOCX"));
    }
}
