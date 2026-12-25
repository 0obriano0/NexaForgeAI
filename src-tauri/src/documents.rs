use quick_xml::{events::Event, name::ResolveResult, NsReader};
use std::{io::{Cursor, Read}, path::Path};

pub const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;
const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;
const MAX_PDF_PAGES: usize = 128;
const MAX_PDF_STREAM: usize = 1024 * 1024;
const MAX_DOCX_XML: usize = 8 * 1024 * 1024;
const MAX_XML_DEPTH: usize = 128;
const TEXT_LIMIT: &str = "擷取文字超過 4 MiB，請先將文件分成較小的檔案。";
const DOCX_INVALID: &str = "無法讀取 DOCX 主文件，檔案可能已損壞或加密。";

/// Returns extracted text before the caller applies its per-message limit.
pub fn extract(name: &str, bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err("附件超過 8 MiB，請先將文件分成較小的檔案。".into());
    }
    let extension = Path::new(name).extension().and_then(|s| s.to_str())
        .unwrap_or_default().to_ascii_lowercase();
    let text = match extension.as_str() {
        "pdf" => pdf(bytes)?,
        "docx" => docx(bytes)?,
        "txt" | "md" | "markdown" | "csv" | "tsv" | "log"
        | "rs" | "py" | "js" | "mjs" | "cjs" | "ts" | "jsx" | "tsx" | "vue"
        | "c" | "h" | "cc" | "cpp" | "hpp" | "cs" | "java" | "kt" | "go" | "swift"
        | "rb" | "php" | "lua" | "sql" | "ps1" | "psm1" | "sh" | "bat" | "cmd"
        | "json" | "jsonl" | "toml" | "ini" | "yaml" | "yml" | "xml" | "html" | "css" => plain(bytes)?,
        _ => return Err("不支援此附件格式。請選擇 TXT、Markdown、CSV、純文字程式碼、PDF 或 DOCX。".into()),
    };
    if text.len() > MAX_TEXT_BYTES { return Err(TEXT_LIMIT.into()); }
    if text.trim().is_empty() { return Err("附件中沒有可讀取的文字。".into()); }
    Ok(text)
}

fn plain(bytes: &[u8]) -> Result<String, String> {
    const ENCODING: &str = "純文字附件須為 UTF-8 或含 BOM 的 UTF-16。";
    let text = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let le = bytes[0] == 0xff;
        let units = bytes[2..].chunks_exact(2);
        if !units.remainder().is_empty() { return Err(ENCODING.into()); }
        char::decode_utf16(units.map(|b| {
            let pair = [b[0], b[1]];
            if le { u16::from_le_bytes(pair) } else { u16::from_be_bytes(pair) }
        })).collect::<Result<String,_>>().map_err(|_| ENCODING)?
    } else {
        std::str::from_utf8(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))
            .map_err(|_| ENCODING)?.to_owned()
    };
    if text.chars().any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t' | '\u{c}')) {
        return Err("附件含有非純文字資料。".into());
    }
    Ok(text)
}

fn pdf(bytes: &[u8]) -> Result<String, String> {
    let options = lopdf::LoadOptions {
        max_decompressed_size: Some(MAX_PDF_STREAM),
        strict: true,
        ..Default::default()
    };
    let doc = lopdf::Document::load_mem_with_options(bytes, options)
        .map_err(|_| "無法讀取 PDF，檔案可能已損壞、加密或超出解壓上限。")?;
    if doc.was_encrypted() { return Err("不支援加密的 PDF。".into()); }
    let pages: Vec<_> = doc.page_iter().take(MAX_PDF_PAGES + 1).collect();
    if pages.len() > MAX_PDF_PAGES { return Err("PDF 超過 128 頁，請先拆成較小的檔案。".into()); }
    let mut text = String::new();
    for page in 1..=pages.len() as u32 {
        for chunk in doc.extract_text_chunks_with_limit(&[page], MAX_PDF_STREAM) {
            let chunk = chunk.map_err(|_| format!("無法擷取 PDF 第 {page} 頁，內容可能損壞或超出解壓上限。"))?;
            if chunk.len() > MAX_TEXT_BYTES - text.len() { return Err(TEXT_LIMIT.into()); }
            text.push_str(&chunk);
        }
    }
    if text.trim().is_empty() {
        return Err("PDF 沒有可擷取的文字，可能是掃描影像。請先做 OCR（光學文字辨識）或改用文字版。".into());
    }
    Ok(text)
}

fn docx(bytes: &[u8]) -> Result<String, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| DOCX_INVALID)?;
    if zip.len() > 2048 { return Err("DOCX 內的項目超過 2048 個。".into()); }
    let part = zip.by_name("word/document.xml").map_err(|_| DOCX_INVALID)?;
    const XML_LIMIT: &str = "DOCX 主文件解壓後超過 8 MiB。";
    if part.size() > MAX_DOCX_XML as u64 { return Err(XML_LIMIT.into()); }
    let mut xml = Vec::new();
    part.take(MAX_DOCX_XML as u64 + 1).read_to_end(&mut xml).map_err(|_| DOCX_INVALID)?;
    if xml.len() > MAX_DOCX_XML { return Err(XML_LIMIT.into()); }
    let xml = plain(&xml).map_err(|_| DOCX_INVALID)?;
    let mut reader = NsReader::from_str(&xml);
    reader.config_mut().expand_empty_elements = true;
    let mut depth = 0;
    let mut body = None;
    let mut run = None;
    let mut text = String::new();
    loop {
        let (namespace, event) = reader.read_resolved_event().map_err(|_| DOCX_INVALID)?;
        let word = matches!(namespace, ResolveResult::Bound(ns) if
            ns.as_ref() == "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
            || ns.as_ref() == "http://purl.oclc.org/ooxml/wordprocessingml/main");
        match event {
            Event::Start(tag) => {
                depth += 1;
                if depth > MAX_XML_DEPTH { return Err("DOCX 結構超過巢狀層數上限。".into()); }
                if depth == 1 && (!word || tag.local_name().as_ref() != "document") {
                    return Err(DOCX_INVALID.into());
                }
                if word {
                    match tag.local_name().as_ref() {
                        "body" if depth == 2 => body = Some(depth),
                        "t" if body.is_some() => run = Some(depth),
                        "tab" if body.is_some() => text.push('\t'),
                        "br" | "cr" if body.is_some() => text.push('\n'),
                        _ => (),
                    }
                }
            }
            Event::End(tag) => {
                if run == Some(depth) { run = None; }
                if body == Some(depth) { body = None; }
                if word && body.is_some() && tag.local_name().as_ref() == "p" { text.push('\n'); }
                depth = depth.checked_sub(1).ok_or(DOCX_INVALID)?;
            }
            Event::Text(chunk) if run == Some(depth) => text.push_str(&chunk.xml10_content()),
            Event::CData(chunk) if run == Some(depth) => text.push_str(&chunk.xml10_content()),
            Event::GeneralRef(entity) if run == Some(depth) => {
                if let Some(ch) = entity.resolve_char_ref().map_err(|_| DOCX_INVALID)? {
                    text.push(ch);
                } else {
                    text.push_str(quick_xml::escape::resolve_xml_entity(&entity.xml10_content()).ok_or(DOCX_INVALID)?);
                }
            }
            Event::DocType(_) => return Err("DOCX XML 含有不支援的文件類型宣告。".into()),
            Event::Eof if depth == 0 => break,
            Event::Eof => return Err(DOCX_INVALID.into()),
            _ => (),
        }
        if text.len() > MAX_TEXT_BYTES { return Err(TEXT_LIMIT.into()); }
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{dictionary, Document, Object, Stream};
    use std::io::Write;

    #[test]
    fn text_preserves_content_and_rejects_binary_or_oversized_input() {
        for name in ["a.TXT", "a.md", "a.csv", "a.rs"] {
            assert_eq!(extract(name, "\u{feff}台灣,\n測試".as_bytes()).unwrap(), "台灣,\n測試");
        }
        assert_eq!(extract("utf16.txt", &[0xff, 0xfe, 0x70, 0x53]).unwrap(), "印");
        assert!(extract("binary.txt", b"a\0b").is_err());
        assert!(extract("big.txt", &vec![b'x'; MAX_FILE_BYTES + 1]).is_err());
        assert!(extract("file.exe", b"text").is_err());
    }

    fn make_docx(body: &str) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer.start_file("word/document.xml", zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)).unwrap();
        writer.write_all(body.as_bytes()).unwrap();
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn docx_reads_namespace_entities_and_paragraphs_without_external_resolution() {
        let xml = r#"<p:document xmlns:p="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><p:body><p:p><p:r><p:t>台灣 &amp; &#x6587;</p:t><p:tab/><p:t>字</p:t></p:r></p:p></p:body></p:document>"#;
        assert_eq!(extract("a.docx", &make_docx(xml)).unwrap(), "台灣 & 文\t字\n");
        assert!(extract("a.docx", &make_docx(&format!("<!DOCTYPE x SYSTEM 'file:///test'>{xml}"))).is_err());
        assert!(extract("a.docx", &make_docx(&"x".repeat(MAX_DOCX_XML + 1))).unwrap_err().contains("8 MiB"));
    }

    fn make_pdf(content: &[u8]) -> Vec<u8> {
        let mut doc = Document::with_version("1.4");
        let pages = doc.new_object_id();
        let font = doc.add_object(dictionary! {"Type"=>"Font", "Subtype"=>"Type1", "BaseFont"=>"Helvetica", "Encoding"=>"WinAnsiEncoding"});
        let mut stream = Stream::new(dictionary!{}, content.to_vec());
        stream.compress().unwrap();
        let stream = doc.add_object(stream);
        let page = doc.add_object(dictionary! {
            "Type"=>"Page", "Parent"=>pages, "MediaBox"=>vec![0.into(),0.into(),200.into(),100.into()],
            "Contents"=>stream, "Resources"=>dictionary!{"Font"=>dictionary!{"F1"=>font}}
        });
        doc.objects.insert(pages, Object::Dictionary(dictionary!{"Type"=>"Pages", "Kids"=>vec![page.into()], "Count"=>1}));
        let catalog = doc.add_object(dictionary!{"Type"=>"Catalog", "Pages"=>pages});
        doc.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn pdf_extracts_a_text_layer_and_reports_no_text_layer() {
        let text = make_pdf(b"BT /F1 10 Tf 10 20 Td (Known text) Tj ET");
        assert!(extract("a.pdf", &text).unwrap().contains("Known text"));
        let no_text = make_pdf(b"0 0 10 10 re f");
        assert!(extract("a.pdf", &no_text).unwrap_err().contains("OCR"));
    }

    #[test]
    fn rejects_pdf_page_above_decompression_budget() {
        let bytes = make_pdf(&vec![b' '; MAX_PDF_STREAM + 1]);
        assert!(bytes.len() < MAX_PDF_STREAM);
        assert!(extract("a.pdf", &bytes).unwrap_err().contains("解壓上限"));
    }
}
