//! Return a small, non-executable document structure. Never send raw HTML for injection.
use pulldown_cmark::{Event, Options, Parser, Tag};
use serde_json::{Value, json};

pub(super) fn attach(row: &mut Value) {
    let text = row["text"].as_str().unwrap_or_default();
    let name = row["title"].as_str().unwrap_or_default().to_lowercase();
    if name.ends_with(".csv") && row["kind"] == "document" {
        let mut csv = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .from_reader(text.as_bytes());
        let rows: Vec<_> = csv
            .records()
            .take(201)
            .filter_map(Result::ok)
            .map(|r| r.iter().take(40).map(String::from).collect::<Vec<_>>())
            .collect();
        row["table"] = json!(rows);
    } else if (row["kind"] == "wiki"
        || name.ends_with(".md")
        || name.ends_with(".markdown")
        || !name.contains('.'))
        && text.len() <= 300_000
        && let Some(nodes) = markdown(text)
    {
        row["markdown"] = Value::Array(nodes);
    }
}

fn markdown(text: &str) -> Option<Vec<Value>> {
    let mut nodes = Vec::new();
    for event in Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH) {
        if nodes.len() >= 12000 {
            return None;
        }
        let node = match event {
            Event::Start(tag) => {
                let name = match tag {
                    Tag::Heading { level, .. } => heading_name(level),
                    Tag::Paragraph => "p",
                    Tag::BlockQuote(_) => "blockquote",
                    Tag::CodeBlock(_) => "pre",
                    Tag::Item => "li",
                    Tag::List(None) => "ul",
                    Tag::List(Some(_)) => "ol",
                    Tag::Emphasis => "em",
                    Tag::Strong => "strong",
                    Tag::Strikethrough => "del",
                    Tag::Table(_) => "table",
                    Tag::TableHead => "thead",
                    Tag::TableRow => "tr",
                    Tag::TableCell => "td",
                    Tag::Link { dest_url, .. }
                        if url::Url::parse(&dest_url)
                            .is_ok_and(|u| matches!(u.scheme(), "http" | "https")) =>
                    {
                        nodes.push(json!(["a", dest_url.as_ref()]));
                        continue;
                    }
                    _ => "span",
                };
                json!([name])
            }
            Event::End(_) => Value::Null,
            Event::Code(s) => json!(["code", s.as_ref()]),
            Event::Text(s) | Event::Html(s) | Event::InlineHtml(s) => json!(s.as_ref()),
            Event::Rule => json!(["hr"]),
            Event::HardBreak => json!(["br"]),
            Event::SoftBreak => json!("\n"),
            _ => continue,
        };
        nodes.push(node)
    }
    Some(nodes)
}
fn heading_name(level: pulldown_cmark::HeadingLevel) -> &'static str {
    ["h1", "h2", "h3", "h4", "h5", "h6"][level as usize - 1]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn markdown_is_passive() {
        let nodes = markdown(
            "# Hello\n\n[bad](javascript:alert) [ok](https://example.org/) <script>x</script>",
        )
        .unwrap();
        assert_eq!(nodes[0], json!(["h1"]));
        assert_eq!(nodes.iter().filter(|n| n[0] == "a").count(), 1);
        assert!(nodes.contains(&json!("<script>")));
    }
}
