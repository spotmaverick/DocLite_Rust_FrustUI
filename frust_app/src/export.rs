use std::fs;
use std::path::{Path, PathBuf};

use crate::markdown::{
    document_html_blocks, escape_rtf_text, runs_plain_text, Block, BlockKind, Document, Run,
};
use crate::model::PageSetup;

pub fn standalone_html(doc: &Document, title: &str) -> String {
    crate::export_rich::html(doc, title, &PageSetup::default(), None, false)
}

pub fn standalone_html_for(
    doc: &Document,
    title: &str,
    page: &PageSetup,
    base_dir: Option<&Path>,
) -> String {
    crate::export_rich::html(doc, title, page, base_dir, false)
}

/// Print-ready HTML: `@page` follows the document page setup so the browser's
/// print engine paginates at A4 (or the chosen size) with the configured
/// margins, and the sheet gives up its screen chrome.
pub fn standalone_print_html(doc: &Document, title: &str, page: &PageSetup) -> String {
    crate::export_rich::html(doc, title, page, None, true)
}

pub fn standalone_print_html_for(
    doc: &Document,
    title: &str,
    page: &PageSetup,
    base_dir: Option<&Path>,
) -> String {
    crate::export_rich::html(doc, title, page, base_dir, true)
}

#[allow(dead_code)]
fn build_html(doc: &Document, title: &str, page_rule: &str) -> String {
    let body = document_html_blocks(doc);
    format!(
        r#"<!DOCTYPE html>
<html lang="zh-CN"><head><meta charset="utf-8"><title>{title}</title>
<style>
html,body{{margin:0;padding:0;background:#eef1f5;color:#1f2328;}}
body{{font-family:'Microsoft YaHei','Segoe UI',sans-serif;font-size:15.5px;line-height:1.72;}}
.sheet{{width:820px;max-width:96%;margin:24px auto;background:#fff;box-shadow:0 2px 14px rgba(15,23,42,.12);padding:72px 88px 88px;border-radius:2px;}}
h1{{font-size:30px;line-height:1.35;margin:4px 0 16px;}}
h2{{font-size:23px;line-height:1.4;margin:24px 0 12px;}}
h3{{font-size:19px;margin:20px 0 10px;}}
h4,h5,h6{{font-size:16px;margin:16px 0 8px;}}
p{{margin:0 0 13px;}}
ul{{padding-left:30px;margin:0 0 14px;}}
li{{margin:0 0 5px;}}
blockquote{{margin:4px 0 16px;padding:9px 16px;border-left:3px solid #2b579a;background:#fafbfc;color:#5f6b7a;}}
code{{font-family:Consolas,monospace;font-size:.87em;background:#f6f8fa;border:1px solid #e3e6ea;border-radius:3px;padding:1px 4px;}}
pre.code{{font-family:Consolas,monospace;font-size:12.5px;line-height:1.6;background:#f6f8fa;border:1px solid #e3e6ea;border-radius:6px;padding:13px 15px;overflow-x:auto;white-space:pre;}}
table{{border-collapse:collapse;table-layout:fixed;width:100%;font-size:14px;margin:6px 0 18px;}}
th,td{{border:1px solid #dfe3e8;padding:7px 10px;vertical-align:top;}}
th{{background:#f1f4f9;font-weight:600;}}
hr{{border:0;border-top:1px solid #dfe3e8;margin:20px 0;}}
a{{color:#1a5fb4;}}
.math-inline{{font-style:italic;font-family:Georgia,'Cambria Math',serif;}}
.math-block{{text-align:center;font-family:Georgia,'Cambria Math',serif;font-size:18px;margin:10px 0 16px;}}
.mermaid-block{{border:1px solid #e3e6ea;border-radius:8px;background:#f6f8fa;padding:10px;margin:10px 0 18px;}}
.mermaid-label{{font-size:11.5px;color:#5f6b7a;font-weight:600;margin-bottom:8px;}}
.mermaid-raw{{font-size:11px;color:#5f6b7a;white-space:pre-wrap;}}
.image-placeholder{{display:inline-block;border:1px dashed #dfe3e8;border-radius:4px;padding:2px 8px;color:#5f6b7a;font-size:12px;}}
{page_rule}
@media print{{
html,body{{background:#fff;}}
.sheet{{box-shadow:none;margin:0;max-width:none;width:auto;padding:0;border-radius:0;}}
thead{{display:table-header-group;}}
tfoot{{display:table-footer-group;}}
h1,h2,h3,h4{{break-after:avoid;page-break-after:avoid;}}
pre.code,table,blockquote,.mermaid-block,.math-block{{break-inside:avoid;page-break-inside:avoid;}}
tr{{break-inside:avoid;page-break-inside:avoid;}}
img{{break-inside:avoid;page-break-inside:avoid;max-width:100%;}}
p,h1,h2,h3,h4,h5,h6{{orphans:3;widows:2;}}
}}
</style></head><body><div class="sheet">
{body}</div></body></html>"#,
    )
}

pub fn plain_text(doc: &Document) -> String {
    let mut out = String::new();
    for block in &doc.blocks {
        match &block.kind {
            BlockKind::Heading { runs, .. }
            | BlockKind::Paragraph { runs }
            | BlockKind::Quote { runs } => {
                out.push_str(&runs_plain_text(runs));
                out.push_str("\n\n");
            }
            BlockKind::List { items, ordered, .. } => {
                for (index, item) in items.iter().enumerate() {
                    if *ordered {
                        out.push_str(&format!("{}. ", index + 1));
                    } else {
                        out.push_str("• ");
                    }
                    out.push_str(&runs_plain_text(&item.runs));
                    out.push('\n');
                }
                out.push('\n');
            }
            BlockKind::Code { text, .. } => {
                out.push_str(text);
                out.push_str("\n\n");
            }
            BlockKind::Table(table) => {
                for row in std::iter::once(&table.header).chain(table.rows.iter()) {
                    for (col, cell) in row.iter().enumerate() {
                        if col > 0 {
                            out.push_str(" | ");
                        }
                        out.push_str(&runs_plain_text(cell));
                    }
                    out.push('\n');
                }
                out.push('\n');
            }
            BlockKind::Math { latex, .. } => {
                out.push_str(latex);
                out.push_str("\n\n");
            }
            BlockKind::Image { alt, .. } => {
                out.push_str(alt);
                out.push_str("\n\n");
            }
            BlockKind::Mermaid { code } => {
                out.push_str(code);
                out.push_str("\n\n");
            }
            BlockKind::Rule => out.push_str("\u{2014}\u{2014}\u{2014}\n\n"),
            BlockKind::RawHtml { html } => {
                out.push_str(html);
                out.push_str("\n\n");
            }
        }
    }
    out.trim_end().to_string()
}

fn rtf_escape(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\n' => out.push_str("\\line "),
            c if (c as u32) < 128 => out.push(c),
            c => {
                let code = c as u32;
                if code <= 0xffff {
                    out.push_str(&format!("\\u{}{}", code as i32, "?"));
                } else {
                    let v = code - 0x10000;
                    let hi = 0xd800 + (v >> 10);
                    let lo = 0xdc00 + (v & 0x3ff);
                    out.push_str(&format!("\\u{}{}\\u{}{}", hi as i32, "?", lo as i32, "?"));
                }
            }
        }
    }
    out
}

fn rtf_runs(runs: &[Run]) -> String {
    let mut out = String::new();
    for run in runs {
        let mut prefix = String::new();
        let mut suffix = String::new();
        if run.style.bold {
            prefix.push_str("\\b ");
            suffix.push_str("\\b0 ");
        }
        if run.style.italic {
            prefix.push_str("\\i ");
            suffix.push_str("\\i0 ");
        }
        if run.style.strike {
            prefix.push_str("\\strike ");
            suffix.push_str("\\strike0 ");
        }
        if run.style.code {
            prefix.push_str("{\\f1 ");
            suffix.push_str("}");
        }
        if run.style.sup {
            prefix.push_str("{\\super ");
            suffix.push_str("}");
        }
        if run.style.sub {
            prefix.push_str("{\\sub ");
            suffix.push_str("}");
        }
        out.push_str(&prefix);
        out.push_str(&rtf_escape(&run.text));
        out.push_str(&suffix);
    }
    out
}

pub fn rtf(doc: &Document) -> String {
    rtf_for(doc, &PageSetup::default(), None)
}

pub fn rtf_for(doc: &Document, page: &PageSetup, base_dir: Option<&Path>) -> String {
    crate::export_rich::rtf(doc, page, base_dir)
}

#[allow(dead_code)]
fn legacy_rtf(doc: &Document) -> String {
    let mut out = String::new();
    out.push_str(
        "{\\rtf1\\ansi\\deff0{\\fonttbl{\\f0 Microsoft YaHei;}{\\f1 Consolas;}}\\fs30\r\n",
    );
    for block in &doc.blocks {
        match &block.kind {
            BlockKind::Heading { level, runs } => {
                let fs = match level {
                    1 => 60,
                    2 => 46,
                    3 => 38,
                    _ => 32,
                };
                out.push_str(&format!("\\pard\\sa240\\sb240\\b\\fs{} ", fs));
                out.push_str(&rtf_runs(runs));
                out.push_str("\\b0\\par\r\n");
            }
            BlockKind::Paragraph { runs } => {
                out.push_str("\\pard\\sa260\\fs30 ");
                out.push_str(&rtf_runs(runs));
                out.push_str("\\par\r\n");
            }
            BlockKind::Quote { runs } => {
                out.push_str("\\pard\\li720\\sa260\\cf2\\fs28 ");
                out.push_str(&rtf_runs(runs));
                out.push_str("\\par\r\n");
            }
            BlockKind::List { items, ordered, .. } => {
                for (index, item) in items.iter().enumerate() {
                    let marker = if *ordered {
                        format!("{}. ", index + 1)
                    } else {
                        "• ".to_string()
                    };
                    out.push_str(&format!(
                        "\\pard\\li{} \\sa100\\fs30 {}{}\\par\r\n",
                        360 + item.level * 360,
                        rtf_escape(&marker),
                        rtf_runs(&item.runs)
                    ));
                }
            }
            BlockKind::Code { text, .. } => {
                out.push_str("\\pard\\f1\\fs25\\sa240 ");
                out.push_str(&rtf_escape(text));
                out.push_str("\\f0\\par\r\n");
            }
            BlockKind::Table(table) => {
                let cols = table.header.len().max(1);
                let cell_w = (9000 / cols) as i32;
                for row in std::iter::once(&table.header).chain(table.rows.iter()) {
                    out.push('{');
                    for cell in row {
                        out.push_str(&format!(
                            "\\trowd\\cellx{} \\intbl {} \\cell",
                            cell_w,
                            rtf_runs(cell)
                        ));
                    }
                    out.push_str("\\row}\r\n");
                }
                out.push_str("\\pard\\sa240\r\n");
            }
            BlockKind::Rule => {
                out.push_str("\\pard\\par\\pard\\brdrb\\brdrs\\brdrw10\\par\r\n");
            }
            BlockKind::Math { latex, .. } => {
                out.push_str("\\pard\\qc\\i\\fs32 ");
                out.push_str(&rtf_escape(latex));
                out.push_str("\\i0\\par\r\n");
            }
            BlockKind::Image { alt, .. } => {
                out.push_str("\\pard\\sa240 ");
                out.push_str(&rtf_escape(&format!("[{}]", alt)));
                out.push_str("\\par\r\n");
            }
            BlockKind::Mermaid { code } => {
                out.push_str("\\pard\\sa240\\f1\\fs25 ");
                out.push_str(&rtf_escape(code));
                out.push_str("\\f0\\par\r\n");
            }
            BlockKind::RawHtml { html } => {
                out.push_str("\\pard\\sa240\\f1\\fs25 ");
                out.push_str(&rtf_escape(html));
                out.push_str("\\f0\\par\r\n");
            }
        }
    }
    out.push('}');
    out
}

// ---------------------------------------------------------------------------
// Minimal OOXML document
// ---------------------------------------------------------------------------

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn docx_runs(runs: &[Run]) -> String {
    let mut out = String::new();
    for run in runs {
        let mut props = String::new();
        if run.style.bold {
            props.push_str("<w:b/>");
        }
        if run.style.italic {
            props.push_str("<w:i/>");
        }
        if run.style.strike {
            props.push_str("<w:strike/>");
        }
        if run.style.code {
            props.push_str("<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\"/>");
        }
        let body: String = run
            .text
            .chars()
            .map(|c| match c {
                '&' => "&amp;".to_string(),
                '<' => "&lt;".to_string(),
                '>' => "&gt;".to_string(),
                '\n' => "<w:br/>".to_string(),
                c => c.to_string(),
            })
            .collect();
        if props.is_empty() {
            out.push_str(&format!(
                "<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                body
            ));
        } else {
            out.push_str(&format!(
                "<w:r><w:rPr>{}</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                props, body
            ));
        }
    }
    out
}

fn docx_table(table: &crate::markdown::TableBlock) -> String {
    let cols = table.header.len().max(1);
    let mut out = String::new();
    out.push_str("<w:tbl><w:tblPr><w:tblW w:w=\"5000\" w:type=\"pct\"/><w:tblBorders>");
    for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
        out.push_str(&format!(
            "<w:{} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"DFE3E8\"/>",
            side
        ));
    }
    out.push_str("</w:tblBorders></w:tblPr>");
    for row in std::iter::once(&table.header).chain(table.rows.iter()) {
        out.push_str("<w:tr>");
        for cell in row {
            out.push_str(&format!(
                "<w:tc><w:tcPr><w:tcW w:w=\"{}\" w:type=\"pct\"/></w:tcPr><w:p>{}</w:p></w:tc>",
                (100 / cols) as i32,
                docx_runs(cell)
            ));
        }
        out.push_str("</w:tr>");
    }
    out.push_str("</w:tbl>");
    out
}

pub fn docx(doc: &Document) -> Vec<u8> {
    docx_for(doc, &PageSetup::default(), None)
}

pub fn docx_for(doc: &Document, page: &PageSetup, base_dir: Option<&Path>) -> Vec<u8> {
    crate::export_rich::docx(doc, page, base_dir)
}

pub(crate) fn zip_store_local(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    zip_store(files)
}

#[allow(dead_code)]
fn legacy_docx(doc: &Document) -> Vec<u8> {
    let mut document = String::new();
    document.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>");
    document.push_str("<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>");
    for block in &doc.blocks {
        match &block.kind {
            BlockKind::Heading { level, runs } => {
                let size = match level {
                    1 => 60,
                    2 => 46,
                    3 => 38,
                    _ => 32,
                };
                document.push_str(&format!(
                    "<w:p><w:pPr><w:spacing w:before=\"240\" w:after=\"120\"/></w:pPr><w:r><w:rPr><w:b/><w:sz w:val=\"{}\"/></w:rPr><w:t>{}</w:t></w:r></w:p>",
                    size,
                    xml_escape(&runs_plain_text(runs))
                ));
            }
            BlockKind::Paragraph { runs } => {
                document.push_str(&format!(
                    "<w:p><w:pPr><w:spacing w:after=\"200\"/></w:pPr>{}</w:p>",
                    docx_runs(runs)
                ));
            }
            BlockKind::Quote { runs } => {
                document.push_str(&format!(
                    "<w:p><w:pPr><w:ind w:left=\"720\"/><w:pBdr><w:left w:val=\"single\" w:sz=\"18\" w:color=\"2B579A\"/></w:pBdr></w:pPr>{}</w:p>",
                    docx_runs(runs)
                ));
            }
            BlockKind::List { items, ordered, .. } => {
                for (index, item) in items.iter().enumerate() {
                    let marker = if *ordered {
                        format!("{}. ", index + 1)
                    } else {
                        "• ".to_string()
                    };
                    document.push_str(&format!(
                        "<w:p><w:pPr><w:ind w:left=\"{}\"/></w:pPr><w:r><w:t>{}</w:t></w:r>{}</w:p>",
                        360 + item.level * 360,
                        xml_escape(&marker),
                        docx_runs(&item.runs)
                    ));
                }
            }
            BlockKind::Code { text, .. } => {
                document.push_str(&format!(
                    "<w:p><w:pPr><w:spacing w:after=\"200\"/></w:pPr><w:r><w:rPr><w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\"/><w:sz w:val=\"24\"/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
                    xml_escape(text)
                ));
            }
            BlockKind::Table(table) => document.push_str(&docx_table(table)),
            BlockKind::Rule => {
                document.push_str("<w:p><w:pPr><w:pBdr><w:bottom w:val=\"single\" w:sz=\"6\" w:color=\"DFE3E8\"/></w:pBdr></w:pPr></w:p>");
            }
            BlockKind::Math { latex, .. } => {
                document.push_str(&format!(
                    "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:i/><w:t>{}</w:t></w:r></w:p>",
                    xml_escape(latex)
                ));
            }
            BlockKind::Image { alt, .. } => {
                document.push_str(&format!(
                    "<w:p><w:r><w:t>{}</w:t></w:r></w:p>",
                    xml_escape(alt)
                ));
            }
            BlockKind::Mermaid { code } => {
                document.push_str(&format!(
                    "<w:p><w:r><w:rPr><w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\"/></w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r></w:p>",
                    xml_escape(code)
                ));
            }
            BlockKind::RawHtml { html } => {
                document.push_str(&format!(
                    "<w:p><w:r><w:t>{}</w:t></w:r></w:p>",
                    xml_escape(html)
                ));
            }
        }
        let _ = &block.align;
    }
    document.push_str("<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\"/></w:sectPr>");
    document.push_str("</w:body></w:document>");

    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;

    let files = vec![
        (
            "[Content_Types].xml".to_string(),
            content_types.as_bytes().to_vec(),
        ),
        ("_rels/.rels".to_string(), rels.as_bytes().to_vec()),
        ("word/document.xml".to_string(), document.into_bytes()),
    ];
    zip_store(&files)
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xffff_ffff;
    for byte in data {
        crc ^= *byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn zip_store(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for (name, data) in files {
        let name_bytes = name.as_bytes();
        let offset = out.len() as u32;
        let crc = crc32(data);
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

// ---------------------------------------------------------------------------
// HTML -> PDF through Microsoft Edge when available
// ---------------------------------------------------------------------------

fn find_edge() -> Option<PathBuf> {
    let candidates = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
    ];
    for candidate in candidates {
        let path = PathBuf::from(candidate);
        if path.exists() {
            return Some(path);
        }
    }
    None
}

// Browser jobs must never write directly to the user's existing PDF.
// A private directory on the destination volume also makes the final rename
// independent of the system temporary directory's drive.
struct PdfWorkDir(PathBuf);

impl PdfWorkDir {
    fn new(parent: &Path) -> std::io::Result<Self> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".doclite-pdf-{}-{stamp}-{id}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        }
    }
}

impl Drop for PdfWorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// A lightweight check for an apparently complete browser-generated PDF, not
// a general PDF parser. Avoid reading the entire export just to check markers.
fn pdf_has_end_markers(path: &Path) -> std::io::Result<bool> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = fs::File::open(path)?;
    let len = file.metadata()?.len();
    if len < 12 {
        return Ok(false);
    }
    let mut header = [0; 5];
    file.read_exact(&mut header)?;
    if &header != b"%PDF-" {
        return Ok(false);
    }
    let tail_len = len.min(1024) as usize;
    file.seek(SeekFrom::End(-(tail_len as i64)))?;
    let mut tail = vec![0; tail_len];
    file.read_exact(&mut tail)?;
    let end = tail.iter().rposition(|b| !b.is_ascii_whitespace());
    Ok(end.is_some_and(|i| tail[..=i].ends_with(b"%%EOF")))
}

pub fn export_pdf(html: &str, pdf_path: &Path) -> Result<(), String> {
    let Some(browser) = find_edge() else {
        return Err("Microsoft Edge was not found".to_string());
    };
    export_pdf_with(html, pdf_path, 40, |mode, profile, candidate, url| {
        std::process::Command::new(&browser)
            .args([mode, "--disable-gpu", "--no-pdf-header-footer", "--no-first-run", "--disable-extensions"])
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg(format!("--print-to-pdf={}", candidate.display()))
            .arg(url)
            .spawn()
            .and_then(|mut child| child.wait())
    })
}

fn export_pdf_with(
    html: &str,
    pdf_path: &Path,
    polls: usize,
    mut run: impl FnMut(&str, &Path, &Path, &str) -> std::io::Result<std::process::ExitStatus>,
) -> Result<(), String> {
    let parent = pdf_path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    // Chromium needs an absolute output path even when the CLI target is relative.
    let parent = std::path::absolute(parent).map_err(|e| e.to_string())?;
    let staging = PdfWorkDir::new(&parent).map_err(|e| e.to_string())?;
    let job = PdfWorkDir::new(&std::env::temp_dir()).map_err(|e| e.to_string())?;
    let html_path = job.0.join("document.html");
    fs::write(&html_path, html).map_err(|e| e.to_string())?;
    let url = format!("file:///{}", html_path.to_string_lossy().replace('\\', "/"));
    let mut errors = Vec::new();

    // Edge's launcher may exit before the PDF lands. The old headless mode
    // remains a fallback, but must not reuse either the output or the profile.
    for (i, mode) in ["--headless=new", "--headless"].into_iter().enumerate() {
        let candidate = staging.0.join(format!("candidate-{i}.pdf"));
        let profile = job.0.join(format!("profile-{i}"));
        match run(mode, &profile, &candidate, &url) {
            Ok(status) if status.success() => {
                for attempt in 0..=polls {
                    if pdf_has_end_markers(&candidate).unwrap_or(false) {
                        // Same-volume rename replaces an existing destination on
                        // Windows and Unix, or fails without first deleting it.
                        return fs::rename(&candidate, pdf_path)
                            .map_err(|e| format!("Could not replace PDF: {e}"));
                    }
                    if attempt < polls {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                }
                errors.push(format!("{mode}: no complete PDF written"));
            }
            Ok(status) => errors.push(format!("{mode}: exit {:?}", status.code())),
            Err(err) => errors.push(format!("{mode}: {err}")),
        }
    }
    Err(errors.join("; "))
}

#[cfg(windows)]
#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        hwnd: *mut core::ffi::c_void,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
    ) -> *mut core::ffi::c_void;
}

#[cfg(windows)]
fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    text.encode_wide().chain(std::iter::once(0)).collect()
}

/// Hand the built PDF to the system print handler, which shows the printing
/// application's own dialog (Chromium/Edge print preview by default) instead of
/// silently writing a file.
#[cfg(windows)]
pub fn print_pdf(pdf_path: &Path) -> Result<(), String> {
    if !pdf_path.exists() {
        return Err(format!("missing print file: {}", pdf_path.display()));
    }
    let operation = wide(std::ffi::OsStr::new("print"));
    let file = wide(pdf_path.as_os_str());
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    let code = result as isize;
    if code <= 32 {
        Err(format!("ShellExecuteW(print) failed with code {code}"))
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn print_pdf(_pdf_path: &Path) -> Result<(), String> {
    Err("printing is only supported on Windows".to_string())
}

// ---------------------------------------------------------------------------
// Reading and writing markdown files
// ---------------------------------------------------------------------------
#[derive(Clone)]
pub struct FileInfo {
    pub path: String,
    pub name: String,
    pub encoding: String,
    pub bom: bool,
    pub eol: String,
}

fn decode_utf16(bytes: &[u8], little: bool) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|chunk| {
            if little {
                u16::from_le_bytes([chunk[0], chunk[1]])
            } else {
                u16::from_be_bytes([chunk[0], chunk[1]])
            }
        })
        .collect();
    String::from_utf16_lossy(&units)
}

#[cfg(windows)]
fn decode_gb18030(bytes: &[u8]) -> String {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MultiByteToWideChar(
            code_page: u32,
            flags: u32,
            input: *const i8,
            input_len: i32,
            output: *mut u16,
            output_len: i32,
        ) -> i32;
    }
    if bytes.is_empty() {
        return String::new();
    }
    unsafe {
        let required = MultiByteToWideChar(
            54936,
            0,
            bytes.as_ptr() as *const i8,
            bytes.len() as i32,
            std::ptr::null_mut(),
            0,
        );
        if required <= 0 {
            return String::from_utf8_lossy(bytes).to_string();
        }
        let mut wide = vec![0u16; required as usize];
        let written = MultiByteToWideChar(
            54936,
            0,
            bytes.as_ptr() as *const i8,
            bytes.len() as i32,
            wide.as_mut_ptr(),
            required,
        );
        String::from_utf16_lossy(&wide[..written.max(0) as usize])
    }
}

#[cfg(not(windows))]
fn decode_gb18030(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).to_string()
}

#[cfg(windows)]
fn encode_gb18030(text: &str) -> Vec<u8> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn WideCharToMultiByte(
            code_page: u32,
            flags: u32,
            input: *const u16,
            input_len: i32,
            output: *mut i8,
            output_len: i32,
            default_char: *const i8,
            used_default_char: *mut i32,
        ) -> i32;
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    if wide.is_empty() {
        return Vec::new();
    }
    unsafe {
        let required = WideCharToMultiByte(
            54936,
            0,
            wide.as_ptr(),
            wide.len() as i32,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            std::ptr::null_mut(),
        );
        if required <= 0 {
            return text.as_bytes().to_vec();
        }
        let mut bytes = vec![0i8; required as usize];
        let written = WideCharToMultiByte(
            54936,
            0,
            wide.as_ptr(),
            wide.len() as i32,
            bytes.as_mut_ptr(),
            required,
            std::ptr::null(),
            std::ptr::null_mut(),
        );
        bytes.truncate(written.max(0) as usize);
        bytes.into_iter().map(|byte| byte as u8).collect()
    }
}

#[cfg(not(windows))]
fn encode_gb18030(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

fn detect_eol(text: &str) -> String {
    let crlf = text.matches("\r\n").count();
    let chars: Vec<char> = text.chars().collect();
    let lf = chars
        .iter()
        .enumerate()
        .filter(|(index, ch)| **ch == '\n' && (*index == 0 || chars[*index - 1] != '\r'))
        .count();
    let cr = chars
        .iter()
        .enumerate()
        .filter(|(index, ch)| **ch == '\r' && chars.get(*index + 1) != Some(&'\n'))
        .count();
    if crlf > 0 && crlf >= lf && crlf >= cr {
        "CRLF"
    } else if cr > lf && cr > crlf {
        "CR"
    } else {
        "LF"
    }
    .to_string()
}

pub fn read_document(path: &Path) -> Result<(FileInfo, String), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "document.md".to_string());
    let (mut text, encoding, bom) = if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        (
            String::from_utf8_lossy(&bytes[3..]).to_string(),
            "utf-8".to_string(),
            true,
        )
    } else if bytes.starts_with(&[0xff, 0xfe]) {
        (
            decode_utf16(&bytes[2..], true),
            "utf-16le".to_string(),
            true,
        )
    } else if bytes.starts_with(&[0xfe, 0xff]) {
        (
            decode_utf16(&bytes[2..], false),
            "utf-16be".to_string(),
            true,
        )
    } else {
        match std::str::from_utf8(&bytes) {
            Ok(text) => (text.to_string(), "utf-8".to_string(), false),
            Err(_) => (decode_gb18030(&bytes), "gb18030".to_string(), false),
        }
    };
    let eol = detect_eol(&text);
    text = text.replace("\r\n", "\n").replace('\r', "\n");
    let info = FileInfo {
        path: path.to_string_lossy().to_string(),
        name: file_name,
        encoding,
        bom,
        eol,
    };
    Ok((info, text))
}

pub fn write_document(
    path: &Path,
    text: &str,
    encoding: &str,
    bom: bool,
    eol: &str,
) -> Result<(), String> {
    let mut text_out = text.to_string();
    if eol == "CRLF" {
        text_out = text_out.replace('\n', "\r\n");
    } else if eol == "CR" {
        text_out = text_out.replace('\n', "\r");
    }
    let bytes: Vec<u8> = match encoding {
        "utf-16le" => {
            let mut bytes = if bom { vec![0xff, 0xfe] } else { Vec::new() };
            for unit in text_out.encode_utf16() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            bytes
        }
        "utf-16be" => {
            let mut bytes = if bom { vec![0xfe, 0xff] } else { Vec::new() };
            for unit in text_out.encode_utf16() {
                bytes.extend_from_slice(&unit.to_be_bytes());
            }
            bytes
        }
        "gb18030" => encode_gb18030(&text_out),
        _ => {
            let mut bytes = if bom {
                vec![0xef, 0xbb, 0xbf]
            } else {
                Vec::new()
            };
            bytes.extend_from_slice(text_out.as_bytes());
            bytes
        }
    };
    fs::write(path, bytes).map_err(|e| e.to_string())
}

pub fn write_export(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|e| e.to_string())
}

pub fn document_blocks_text(blocks: &[Block]) -> String {
    document_html_blocks(&Document {
        blocks: blocks.to_vec(),
        source: String::new(),
    })
}

pub fn escape_rtf_text_local(text: &str) -> String {
    escape_rtf_text(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown;

    fn document() -> Document {
        markdown::parse("# 标题\n\n正文 **粗体** 与 *斜体*。\n\n- 项目一\n- 项目二\n\n| 列 A | 列 B |\n| --- | :---: |\n| 值 1 | 值 2 |\n\n~~~ts\nconst x = 1;\n~~~\n")
    }

    #[test]
    fn export_formats_are_written() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-exports");
        std::fs::create_dir_all(&dir).unwrap();
        let doc = document();
        let html = standalone_html(&doc, "测试文档");
        std::fs::write(dir.join("sample.html"), html.as_bytes()).unwrap();
        let txt = plain_text(&doc);
        std::fs::write(dir.join("sample.txt"), txt.as_bytes()).unwrap();
        let rtf_text = rtf(&doc);
        std::fs::write(dir.join("sample.doc"), rtf_text.as_bytes()).unwrap();
        let docx_bytes = docx(&doc);
        std::fs::write(dir.join("sample.docx"), &docx_bytes).unwrap();
        assert!(docx_bytes.len() > 2000, "docx is {}", docx_bytes.len());
        assert!(html.contains("<h1"), "html has heading");
        assert!(txt.contains("粗体"), "txt keeps text");
        assert!(rtf_text.starts_with(r"{\rtf1"));
    }

    const OLD_PDF: &[u8] = b"%PDF-1.7\nprevious export\n%%EOF\n";
    const NEW_PDF: &[u8] = b"%PDF-1.7\nnew export\n%%EOF\n";

    fn pdf_status(code: u32) -> std::process::ExitStatus {
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            std::process::ExitStatus::from_raw((code << 8) as i32)
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::ExitStatusExt;
            std::process::ExitStatus::from_raw(code)
        }
    }

    #[test]
    fn pdf_export_preserves_old_file_when_browser_cannot_start() {
        let dir = PdfWorkDir::new(&std::env::temp_dir()).unwrap();
        let target = dir.0.join("existing.pdf");
        fs::write(&target, OLD_PDF).unwrap();
        let result = export_pdf_with("<p>new</p>", &target, 0, |_, _, _, _| {
            Err(std::io::Error::new(std::io::ErrorKind::NotFound, "browser missing"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&target).unwrap(), OLD_PDF);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[test]
    fn pdf_export_preserves_old_file_when_output_is_missing_or_incomplete() {
        let dir = PdfWorkDir::new(&std::env::temp_dir()).unwrap();
        let target = dir.0.join("existing.pdf");
        fs::write(&target, OLD_PDF).unwrap();
        for bytes in [None, Some(b"".as_slice()), Some(b"not a pdf"), Some(b"%PDF-1.7\npartial")] {
            let result = export_pdf_with("<p>new</p>", &target, 0, |_, _, candidate, _| {
                if let Some(bytes) = bytes {
                    fs::write(candidate, bytes)?;
                }
                Ok(pdf_status(0))
            });
            assert!(result.is_err());
            assert_eq!(fs::read(&target).unwrap(), OLD_PDF);
            assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
        }
    }

    #[test]
    fn pdf_export_does_not_publish_output_from_failed_process() {
        let dir = PdfWorkDir::new(&std::env::temp_dir()).unwrap();
        let target = dir.0.join("existing.pdf");
        fs::write(&target, OLD_PDF).unwrap();
        let result = export_pdf_with("<p>new</p>", &target, 0, |_, _, candidate, _| {
            fs::write(candidate, NEW_PDF)?;
            Ok(pdf_status(1))
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&target).unwrap(), OLD_PDF);
    }

    #[test]
    fn pdf_export_fallback_replaces_old_file_only_with_its_own_output() {
        let dir = PdfWorkDir::new(&std::env::temp_dir()).unwrap();
        let target = dir.0.join("报告 final.pdf");
        fs::write(&target, OLD_PDF).unwrap();
        let mut first = None;
        export_pdf_with("<p>new</p>", &target, 0, |mode, profile, candidate, _| {
            assert_eq!(fs::read(&target).unwrap(), OLD_PDF);
            if mode == "--headless=new" {
                fs::write(candidate, b"%PDF-1.7 partial")?;
                first = Some((candidate.to_owned(), profile.to_owned()));
            } else {
                let (previous, previous_profile) = first.as_ref().unwrap();
                assert_ne!(previous, candidate);
                assert_ne!(previous_profile, profile);
                fs::write(candidate, NEW_PDF)?;
            }
            Ok(pdf_status(0))
        }).unwrap();
        assert_eq!(fs::read(&target).unwrap(), NEW_PDF);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[test]
    fn pdf_export_does_not_accept_late_output_from_first_attempt() {
        let dir = PdfWorkDir::new(&std::env::temp_dir()).unwrap();
        let target = dir.0.join("existing.pdf");
        fs::write(&target, OLD_PDF).unwrap();
        let mut first = None;
        let result = export_pdf_with("<p>new</p>", &target, 0, |mode, _, candidate, _| {
            if mode == "--headless=new" {
                first = Some(candidate.to_owned());
            } else {
                fs::write(first.as_ref().unwrap(), NEW_PDF)?;
                assert!(!candidate.exists());
            }
            Ok(pdf_status(0))
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&target).unwrap(), OLD_PDF);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[test]
    fn pdf_export_creates_new_file_and_reports_failed_replacement() {
        let dir = PdfWorkDir::new(&std::env::temp_dir()).unwrap();
        let target = dir.0.join("new.pdf");
        let run = |_: &str, _: &Path, candidate: &Path, _: &str| {
            fs::write(candidate, NEW_PDF)?;
            Ok(pdf_status(0))
        };
        export_pdf_with("<p>new</p>", &target, 0, run).unwrap();
        assert_eq!(fs::read(&target).unwrap(), NEW_PDF);

        let blocked = dir.0.join("blocked.pdf");
        fs::create_dir(&blocked).unwrap();
        fs::write(blocked.join("keep"), OLD_PDF).unwrap();
        assert!(export_pdf_with("<p>new</p>", &blocked, 0, run).is_err());
        assert_eq!(fs::read(blocked.join("keep")).unwrap(), OLD_PDF);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn pdf_export_preserves_locked_target() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = PdfWorkDir::new(&std::env::temp_dir()).unwrap();
        let target = dir.0.join("locked.pdf");
        fs::write(&target, OLD_PDF).unwrap();
        // Allow other readers, but deny delete/rename while the file is open.
        let lock = fs::OpenOptions::new().read(true).share_mode(1).open(&target).unwrap();
        let result = export_pdf_with("<p>new</p>", &target, 0, |_, _, candidate, _| {
            fs::write(candidate, NEW_PDF)?;
            Ok(pdf_status(0))
        });
        assert!(result.is_err());
        drop(lock);
        assert_eq!(fs::read(&target).unwrap(), OLD_PDF);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn pdf_via_edge_works() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-exports");
        std::fs::create_dir_all(&dir).unwrap();
        let doc = document();
        let html = standalone_html(&doc, "测试文档");
        let html_path = dir.join("sample-pdf.html");
        std::fs::write(&html_path, html.as_bytes()).unwrap();
        let pdf_path = dir.join("sample.pdf");
        fs::write(&pdf_path, OLD_PDF).unwrap();
        let result = export_pdf(&html, &pdf_path);
        assert!(result.is_ok(), "pdf export failed: {:?}", result);
        let len = std::fs::metadata(&pdf_path).map(|m| m.len()).unwrap_or(0);
        assert!(len > 1000, "pdf too small: {}", len);
        assert!(pdf_has_end_markers(&pdf_path).unwrap());
    }

    #[test]
    fn core_sup_sub_and_alignment_round_trip() {
        use markdown_editor_core::TextAlign;
        use markdown_editor_core::markdown;
        let source = "x^2^ H~2~O\n\n<!-- align:center -->\n居中\n\n<!-- align:justify -->\n两端对齐\n";
        let doc = markdown::parse(source);
        assert!(doc.blocks[0].styles.iter().any(|s| s.superscript));
        assert!(doc.blocks[0].styles.iter().any(|s| s.subscript));
        assert_eq!(doc.blocks[1].align, TextAlign::Center);
        assert_eq!(doc.blocks[2].align, TextAlign::Justify);
        assert_eq!(markdown::serialize(&doc), source);
    }

    #[test]
    fn save_round_trip() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-exports");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("roundtrip.md");
        write_document(&path, "# Hello\n\n世界\n", "utf-8", true, "CRLF").unwrap();
        let (info, text) = read_document(&path).unwrap();
        assert_eq!(text, "# Hello\n\n世界\n");
        assert!(info.bom);
        assert_eq!(info.eol, "CRLF");
    }

    #[test]
    fn gb18030_read_and_save_match_electron() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-exports");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("gb18030.md");
        let original = b"# \xce\xc4\xb5\xb5\r\n";
        std::fs::write(&path, original).unwrap();
        let (info, text) = read_document(&path).unwrap();
        assert_eq!(info.encoding, "gb18030");
        assert_eq!(info.eol, "CRLF");
        assert_eq!(text, "# 文档\n");
        write_document(&path, &text, &info.encoding, info.bom, &info.eol).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}


