use super::*;
use crate::retrieval::SEGMENTER;
use sqlx::{Postgres, Transaction};
use std::collections::{HashMap, HashSet};

pub(super) fn normalize(tags: Vec<String>) -> Result<Vec<String>> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in tags {
        let tag = raw.trim();
        if tag.is_empty() || !seen.insert(tag.to_lowercase()) {
            continue;
        }
        ensure!(
            tag.chars().count() <= 64
                && !tag.contains([',', '，'])
                && !tag.chars().any(char::is_control),
            "input: 标签最多 64 字，不能包含逗号或控制字符"
        );
        out.push(tag.to_owned());
    }
    ensure!(out.len() <= 32, "input: 最多 32 个标签");
    Ok(out)
}

// Bounded local extraction keeps uploads independent of model latency and availability.
pub(super) fn extract(title: &str, body: &str) -> Vec<String> {
    let stem = title.rsplit_once('.').map_or(title, |x| x.0);
    let mut scores = HashMap::new();
    let mut position = 0;
    // Split ASCII identifiers independently so ITEM_CODE stays a single tag.
    const STOP: &[&str] = &[
        "the",
        "of",
        "is",
        "to",
        "an",
        "or",
        "and",
        "in",
        "for",
        "on",
        "with",
        "from",
        "this",
        "that",
        "are",
        "as",
        "by",
        "it",
        "https",
        "http",
        "com",
        "www",
        "not",
        "null",
        "进行",
        "可以",
        "需要",
        "使用",
        "包括",
        "通过",
        "文档",
        "文件",
        "测试",
        "未命名",
        "内容",
        "说明",
        "新建",
        "幻灯片",
        "原文",
        "补充",
    ];
    let mut add = |word: &str, weight: usize| {
        if !(2..=32).contains(&word.chars().count()) || !word.chars().any(char::is_alphabetic) {
            return;
        }
        let key = word.to_lowercase();
        if STOP.contains(&key.as_str())
            || key
                .strip_prefix('v')
                .is_some_and(|v| v.bytes().all(|b| b.is_ascii_digit()))
        {
            return;
        }
        let entry = scores
            .entry(key)
            .or_insert_with(|| (0, position, word.to_owned()));
        entry.0 += weight;
        position += 1;
    };
    let body = &body[..body.floor_char_boundary(64000)];
    let headings = body
        .lines()
        .filter_map(|line| {
            line.strip_prefix('#')?
                .trim_start_matches('#')
                .strip_prefix(' ')
        })
        .take(32)
        .collect::<Vec<_>>()
        .join(" ");
    for (text, weight) in [(headings.as_str(), 2), (stem, 2), (body, 1)] {
        for token in SEGMENTER.tag(text, false) {
            let word = token.word;
            if !word.is_ascii()
                && word.chars().all(char::is_alphanumeric)
                // Some domain nouns (e.g. 合同) have an adjective entry in Jieba.
                && (token.tag.starts_with('n') || matches!(token.tag, "vn" | "v")
                    || (weight > 1 && matches!(token.tag,"a"|"b"|"an")))
            {
                add(word, weight);
            }
        }
        for word in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
            add(word.trim_matches('_'), weight);
        }
    }
    let mut ranked: Vec<_> = scores.into_values().collect();
    ranked.sort_by_key(|(score, pos, _)| (std::cmp::Reverse(*score), *pos));
    ranked.into_iter().take(3).map(|x| x.2).collect()
}

pub(super) async fn refresh(
    tx: &mut Transaction<'_, Postgres>,
    kb: Uuid,
    versions: Option<Vec<Uuid>>,
) -> Result<()> {
    let keys: Option<Vec<String>> = if let Some(ids) = versions {
        Some(sqlx::query_scalar("SELECT DISTINCT lower(tag) FROM revisions r CROSS JOIN LATERAL unnest(r.tags) tag WHERE r.id=ANY($1)").bind(ids).fetch_all(&mut **tx).await?)
    } else {
        None
    };
    schedule(tx, kb, keys).await?;
    Ok(())
}

pub(super) async fn schedule(
    tx: &mut Transaction<'_, Postgres>,
    kb: Uuid,
    keys: Option<Vec<String>>,
) -> Result<u64> {
    sqlx::query("UPDATE wiki_tasks SET state='superseded',draft=NULL WHERE destination=$1 AND tag_key IS NOT NULL AND ($2::text[] IS NULL OR tag_key=ANY($2)) AND state IN ('queued','review','failed')")
        .bind(kb).bind(&keys).execute(&mut **tx).await?;
    let result = sqlx::query(include_str!("tag_tasks.sql"))
        .bind(kb)
        .bind(keys)
        .execute(&mut **tx)
        .await?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifiers_and_headings() {
        let fields = extract("fields.md", include_str!("../../fixtures/fields.md"));
        assert!(fields.contains(&"ITEM_CODE".to_owned()), "{fields:?}");
        assert!(!fields.iter().any(|t| matches!(t.as_str(), "ITEM" | "CODE")));
        let planning = extract(
            "planning-v1.md",
            include_str!("../../fixtures/planning-v1.md"),
        );
        assert!(planning.contains(&"审批".to_owned()), "{planning:?}");
        assert!(!planning.iter().any(|t| t == "v1"));
    }
    #[test]
    fn labels_are_stable() {
        assert_eq!(
            normalize(vec![" ERP ".into(), "erp".into(), " ".into()]).unwrap(),
            ["ERP"]
        );
        assert!(normalize(vec!["a,b".into()]).is_err());
        assert!(extract("合同.md", "合同归档").contains(&"合同".to_owned()));
        let tags = extract("采购审批.md", "采购审批流程，采购合同审批");
        assert!(tags.contains(&"采购".to_string()), "{tags:?}");
        assert_eq!(extract("123.txt", "ERP erp ERP"), ["ERP"]);
    }
}
