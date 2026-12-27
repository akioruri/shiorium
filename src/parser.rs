//! Ranges always refer to UTF-8 bytes of the unmodified upload. Repeated
//! headers and section context belong only to the embedding input.
use anyhow::{Result, bail, ensure};
use pulldown_cmark::{Event, Options, Parser, Tag};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{ops::Range, sync::Arc};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub target: usize,
    pub max: usize,
    pub overlap: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            target: 800,
            max: 1500,
            overlap: 100,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Chunk {
    pub section: Vec<String>,
    pub range: Range<usize>,
    pub text: String,
    pub input: String,
    pub tokens: usize,
    pub hash: String,
}
pub fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub fn tokens(s: &str) -> usize {
    tiktoken_rs::cl100k_base_singleton().count_ordinary(s)
}

#[derive(Default)]
struct Block {
    range: Range<usize>,
    section: Vec<String>,
    header: Arc<str>,
    heading: bool,
    atomic: bool,
}
fn markdown(text: &str) -> Vec<Block> {
    let mut depth = 0;
    let mut blocks = Vec::new();
    let mut path: Vec<(usize, String)> = Vec::new();
    let mut stack = Block::default();
    let mut heading = None;
    let mut title = String::new();
    for (ev, r) in Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH)
        .into_offset_iter()
    {
        match ev {
            Event::Start(tag) => {
                if depth == 0 {
                    stack = Block {
                        range: r.clone(),
                        section: path.iter().map(|p| p.1.clone()).collect(),
                        ..Default::default()
                    };
                    match tag {
                        Tag::Heading { level, .. } => {
                            stack.heading = true;
                            heading = Some(level as usize);
                            title.clear();
                        }
                        Tag::Table(_) => {
                            stack.atomic = true;
                            stack.header = text[r]
                                .split_inclusive('\n')
                                .take(2)
                                .collect::<String>()
                                .into();
                        }
                        Tag::CodeBlock(_) => {
                            stack.atomic = true;
                        }
                        _ => {}
                    }
                }
                depth += 1;
            }
            Event::End(_) => {
                depth -= 1;
                if depth == 0 {
                    if let Some(level) = heading.take() {
                        path.retain(|(n, _)| *n < level);
                        path.push((level, title.trim().to_owned()));
                        stack.section = path.iter().map(|p| p.1.clone()).collect();
                    }
                    stack.range.end = r.end;
                    blocks.push(std::mem::take(&mut stack));
                }
            }
            Event::Text(s) | Event::Code(s) if heading.is_some() => title.push_str(&s),
            _ if depth == 0 => blocks.push(Block {
                range: r,
                section: path.iter().map(|p| p.1.clone()).collect(),
                ..Default::default()
            }),
            _ => {}
        }
    }
    blocks
}

fn blocks(extension: &str, text: &str) -> Result<Vec<Block>> {
    match extension.to_ascii_lowercase().as_str() {
        "md" | "markdown" => Ok(markdown(text)),
        "csv" => {
            let mut rd = csv::ReaderBuilder::new()
                .has_headers(false)
                .from_reader(text.as_bytes());
            let mut record = csv::StringRecord::new();
            let mut out = vec![];
            let mut header: Arc<str> = Arc::from("");
            while rd.read_record(&mut record)? {
                let start = record.position().unwrap().byte() as usize;
                let end = rd.position().byte() as usize;
                out.push(Block {
                    range: start..end,
                    header: header.clone(),
                    ..Default::default()
                });
                if header.is_empty() {
                    header = Arc::from(&text[start..end]);
                }
            }
            Ok(out)
        }
        "json" | "txt" => {
            if extension.eq_ignore_ascii_case("json") {
                serde_json::from_str::<serde::de::IgnoredAny>(text)?;
            }
            let mut offset = 0;
            Ok(text
                .split_inclusive('\n')
                .map(|line| {
                    let start = offset;
                    offset += line.len();
                    Block {
                        range: start..offset,
                        ..Default::default()
                    }
                })
                .collect())
        }
        _ => bail!("unsupported file type"),
    }
}

// Bound tokenizer work on a single very long line. Never split a Unicode
// scalar. Prefer complete lines and avoid breaking a short ASCII identifier.
fn prefix_len(s: &str, limit: usize) -> usize {
    if limit == 0 {
        return 0;
    }
    let piece = &s[..s.floor_char_boundary(s.len().min(limit * 16 + 128))];
    let bpe = tiktoken_rs::cl100k_base_singleton();
    let ids = bpe.encode_ordinary(piece);
    if ids.len() <= limit {
        return piece.len();
    }
    let mut end = piece.floor_char_boundary(bpe.decode_bytes(&ids[..limit]).unwrap().len());
    while end > 0 && tokens(&piece[..end]) > limit {
        end = piece.floor_char_boundary(end - 1);
    }
    end
}
fn boundary(s: &str, end: usize) -> usize {
    if end == s.len() {
        return end;
    }
    if let Some(pos) = s[..end].rfind('\n').filter(|&p| p >= end / 2) {
        return pos + 1;
    }
    let ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    if ident(s.as_bytes()[end]) {
        let mut i = end;
        while i > 0 && ident(s.as_bytes()[i - 1]) {
            i -= 1;
        }
        if i > 0 {
            return i;
        }
    }
    end
}

fn split(text: &str, block: Block, l: Limits, out: &mut Vec<Chunk>) -> Result<()> {
    let mut start = block.range.start;
    let end = block.range.end;
    let mut last_end = start;
    while start < end {
        let mut context = String::new();
        if !block.header.is_empty()
            && start > 0
            && !text[start..end].starts_with(block.header.as_ref())
        {
            ensure!(
                tokens(&block.header) + 8 < l.max,
                "table header exceeds token budget"
            );
            context.push_str(&block.header);
        }
        let path = block.section.join(" > ");
        if !path.is_empty()
            && path.len() < l.max * 8
            && tokens(&path) + tokens(&context) + 8 < l.max / 2
        {
            context.insert_str(0, &format!("{path}\n"));
        }
        let rest = &text[start..end];
        let budget = l.max.saturating_sub(tokens(&context));
        let fits = rest.len() <= l.max * 16 && tokens(&rest_with(&context, rest)) <= l.max;
        let mut n = if fits {
            rest.len()
        } else {
            let count = prefix_len(rest, l.target.min(budget.saturating_sub(1)));
            boundary(rest, count)
        };
        if start + n <= last_end {
            start = last_end;
            ensure!(n > 0, "token budget too small");
            continue;
        }
        let mut input = rest_with(&context, &rest[..n]);
        while tokens(&input) > l.max && n > 0 {
            n = rest.floor_char_boundary(n - 1);
            input = rest_with(&context, &rest[..n]);
        }
        ensure!(start + n > last_end, "token budget too small for content");
        last_end = start + n;
        let body = &text[start..last_end];
        if !body.trim().is_empty() {
            out.push(Chunk {
                range: start..last_end,
                text: body.to_owned(),
                section: block.section.clone(),
                tokens: tokens(&input),
                hash: hash(body.as_bytes()),
                input,
            });
        }
        if last_end == end {
            break;
        }
        let advance = if l.overlap > 0 && !block.atomic && block.header.is_empty() {
            let size = tokens(body);
            if size > l.overlap {
                prefix_len(body, size - l.overlap)
            } else {
                n
            }
        } else {
            n
        };
        start += if advance == 0 { n } else { advance };
    }
    Ok(())
}
fn rest_with(context: &str, rest: &str) -> String {
    format!("{context}{rest}")
}

pub fn parse(extension: &str, text: &str, l: Limits) -> Result<Vec<Chunk>> {
    ensure!(
        l.target >= 8 && l.target <= l.max && l.max <= 8191 && l.overlap < l.target,
        "invalid token limits"
    );
    ensure!(!text.contains('\0'), "NUL in text");
    let mut out = Vec::new();
    let mut pending: Option<Block> = None;
    let mut cost = 0;
    for mut next in blocks(extension, text)? {
        let n = if next.range.len() > l.max * 16 {
            l.max + 1
        } else {
            tokens(&text[next.range.clone()])
        };
        if let Some(prev) = pending.as_mut() {
            // Collapse a chain of headings into the first body instead
            // of returning title-only matches ahead of useful paragraphs.
            if prev.heading
                && next.heading
                && next.section.starts_with(&prev.section)
                && cost + n <= l.target
            {
                next.range.start = prev.range.start;
                pending = Some(next);
                cost += n;
                continue;
            }
            if prev.heading && prev.section == next.section && next.atomic {
                // The atomic block already carries this entire heading path.
                // Merge when possible; keep oversized tables/code intact.
                if cost + n <= l.target && next.header.is_empty() {
                    next.range.start = prev.range.start;
                }
                pending = Some(next);
                cost = n;
                continue;
            }
            if prev.section == next.section
                && !prev.atomic
                && !next.atomic
                && cost + n <= l.target
                && next.range.end - prev.range.start <= l.max * 16
            {
                prev.range.end = next.range.end;
                prev.heading = false;
                cost += n;
                continue;
            }
            split(text, pending.take().unwrap(), l, &mut out)?;
        }
        pending = Some(next);
        cost = n;
    }
    if let Some(last) = pending {
        split(text, last, l, &mut out)?;
    }
    ensure!(!out.is_empty(), "empty document");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    const SMALL: Limits = Limits {
        target: 40,
        max: 60,
        overlap: 8,
    };
    #[test]
    fn markdown_structure() {
        let s = format!(
            "# 蓝图\n\n## 配置\n\n![图](test.png)\n\n```sql\nselect ITEM_CODE;\n```\n\n|name|value|\n|---|---|\n{}",
            "|ITEM_CODE|物料|\n".repeat(100)
        );
        let chunks = parse("md", &s, SMALL).unwrap();
        assert!(chunks.iter().any(|c| c.text.contains("![图](test.png)")));
        assert!(
            chunks
                .iter()
                .any(|c| c.text.contains("select ITEM_CODE;") && c.section == ["蓝图", "配置"])
        );
        for c in chunks {
            assert_eq!(c.text, s[c.range]);
            assert!(c.tokens <= SMALL.max);
            if c.text.contains("物料") {
                assert!(c.input.contains("|name|value|"));
            }
        }
    }
    #[test]
    fn formats() {
        assert!(parse("txt", &"中文🚀".repeat(200), SMALL).unwrap().len() > 1);
        assert!(parse("json", "{\"name\":1}", SMALL).is_ok());
        assert!(parse("json", "{", SMALL).is_err());
        let s = format!("id,name\n{}", "1,\"a\nb\"\n".repeat(50));
        assert!(
            parse("csv", &s, SMALL)
                .unwrap()
                .iter()
                .all(|c| c.input.starts_with("id,name"))
        );
        assert!(parse("exe", "abc", SMALL).is_err());
    }
    #[test]
    fn nested_heading_chain() {
        let chunks = parse(
            "md",
            include_str!("../fixtures/planning-v1.md"),
            Limits::default(),
        )
        .unwrap();
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].section, ["项目蓝图", "审批流程"]);
        assert!(chunks[0].text.contains("5 万元"));
    }
    #[test]
    fn long_code_and_unicode_roundtrip() {
        let text = format!("```sql\n{}```", "SELECT ITEM_CODE, '审批🚀';\n".repeat(300));
        let chunks = parse("md", &text, SMALL).unwrap();
        assert!(chunks.len() > 10);
        assert_eq!(
            chunks.iter().map(|c| c.text.as_str()).collect::<String>(),
            text
        );
        assert!(chunks.iter().all(|c| c.tokens <= SMALL.max));
    }
    #[test]
    fn large_input() {
        let text = "ITEM_CODE 物料编码\n\n".repeat(5000);
        let chunks = parse("md", &text, Limits::default()).unwrap();
        assert!(chunks.len() > 10);
        assert!(
            chunks
                .iter()
                .all(|c| c.tokens <= 1500 && c.text == text[c.range.clone()])
        );
    }
}
