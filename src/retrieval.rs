use jieba_rs::Jieba;
use std::sync::LazyLock;
pub(crate) static SEGMENTER: LazyLock<Jieba> = LazyLock::new(Jieba::new);
pub fn keywords(text: &str) -> (String, Vec<String>) {
    let words: Vec<_> = SEGMENTER
        .cut_for_search(text, false)
        .into_iter()
        .map(|t| t.word)
        .filter(|s| s.chars().any(char::is_alphanumeric))
        .collect();
    let mut ids: Vec<_> = text
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
        .filter(|s| s.len() >= 2 && s.bytes().any(|b| b.is_ascii_alphanumeric()))
        .map(str::to_ascii_lowercase)
        .collect();
    ids.sort();
    ids.dedup();
    (words.join(" "), ids)
}
pub(crate) fn query_keywords(text: &str) -> (String, Vec<String>) {
    let (words, mut ids) = keywords(text);
    // Do not apply identifier weighting to ordinary English sentences.
    ids.retain(|id| {
        id.contains(['_', '-'])
            || id.bytes().any(|b| b.is_ascii_digit())
            || text
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|term| {
                    term.eq_ignore_ascii_case(id) && term.bytes().all(|b| b.is_ascii_uppercase())
                })
    });
    (words, ids)
}

use crate::embedding::{Provider, valid_vector};
use anyhow::{Result, ensure};
use pgvector::Vector;
use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Keyword,
    Vector,
    Hybrid,
}

pub struct Query<'a> {
    pub user: Uuid,
    pub text: &'a str,
    pub mode: Mode,
    pub limit: i32,
    pub libraries: Option<Vec<Uuid>>,
    pub documents: Option<Vec<Uuid>>,
    pub section: Option<String>,
    pub neighbors: bool,
    pub boost_identifiers: bool,
}
impl<'a> Query<'a> {
    pub fn new(user: Uuid, text: &'a str) -> Self {
        Self {
            user,
            text,
            mode: Mode::Hybrid,
            limit: 10,
            libraries: None,
            documents: None,
            section: None,
            neighbors: false,
            boost_identifiers: true,
        }
    }
}

#[derive(sqlx::FromRow, Serialize, Debug)]
pub struct Hit {
    pub id: Uuid,
    pub kb_id: Uuid,
    pub document_id: Uuid,
    pub name: String,
    pub version_id: Uuid,
    pub section: serde_json::Value,
    pub body: String,
    pub ordinal: i32,
    pub byte_start: i64,
    pub byte_end: i64,
    pub score: f64,
    pub cosine_similarity: Option<f64>,
    pub keyword_rank: Option<i64>,
    pub vector_rank: Option<i64>,
    pub neighbors: serde_json::Value,
}
#[derive(Serialize, Debug)]
pub struct Results {
    pub requested: Mode,
    pub actual: Mode,
    pub warning: Option<&'static str>,
    pub results: Vec<Hit>,
}

pub async fn search(pool: &PgPool, provider: &impl Provider, q: Query<'_>) -> Result<Results> {
    let text = q.text.trim();
    ensure!(
        !text.is_empty() && text.len() <= 4096 && (1..=100).contains(&q.limit),
        "invalid query"
    );
    let mut actual = q.mode;
    let mut warning = None;
    // Check before sending query text outside the service. The final query
    // checks again after the network round trip, including on fallback.
    let permitted:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users u JOIN knowledge_base_permissions p ON p.user_id=u.id
        WHERE u.id=$1 AND NOT u.disabled AND NOT u.suspended AND p.can_read AND ($2::uuid[] IS NULL OR p.kb_id=ANY($2)))")
        .bind(q.user).bind(&q.libraries).fetch_one(pool).await?;
    ensure!(permitted, "no authorized knowledge base");
    let query_vector = if q.mode == Mode::Keyword {
        None
    } else {
        match provider.embed(&[text.to_owned()]).await {
            Ok(mut b)
                if b.vectors.len() == 1 && valid_vector(&b.vectors[0], provider.dimensions()) =>
            {
                Some(Vector::from(b.vectors.remove(0)))
            }
            _ if q.mode == Mode::Hybrid => {
                actual = Mode::Keyword;
                warning = Some("embedding_unavailable");
                None
            }
            _ => anyhow::bail!("vector search unavailable"),
        }
    };
    let (words, ids) = query_keywords(text);
    let mut context = words
        .split_whitespace()
        .filter(|s| s.chars().all(char::is_alphanumeric) && s.chars().count() >= 2)
        .filter(|s| {
            !ids.iter()
                .any(|id| id.split(['_', '-']).any(|p| p.eq_ignore_ascii_case(s)))
        })
        .take(32)
        .collect::<Vec<_>>()
        .join(" | ");
    // Jieba may split an unfamiliar Chinese technical term into single
    // characters. Keep adjacent pairs as phrases, not independent boosts.
    let parts: Vec<_> = words.split_whitespace().take(64).collect();
    for pair in parts.windows(2) {
        if pair.iter().all(|word| {
            word.chars().count() == 1 && word.chars().all(|ch| matches!(ch, '一'..='鿿'))
        }) {
            if !context.is_empty() {
                context.push_str(" | ");
            }
            context.push_str(&format!("({} <-> {})", pair[0], pair[1]));
        }
    }
    let words = words
        .split_whitespace()
        .filter(|s| s.chars().all(char::is_alphanumeric))
        .take(64)
        .collect::<Vec<_>>()
        .join(" | ");
    let results = sqlx::query_as::<_, Hit>(include_str!("search.sql"))
        .bind(q.user)
        .bind(q.libraries)
        .bind(q.documents)
        .bind(q.section)
        .bind(query_vector)
        .bind(provider.profile())
        .bind(text)
        .bind(words)
        .bind(ids)
        .bind(actual != Mode::Vector)
        .bind(q.limit)
        .bind(q.neighbors)
        .bind(q.boost_identifiers)
        .bind(context)
        .fetch_all(pool)
        .await?;
    Ok(Results {
        requested: q.mode,
        actual,
        warning,
        results,
    })
}
