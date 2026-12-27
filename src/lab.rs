//! Offline CLI for operators of a disposable test database. No web role,
//! identity, or credentials from this command are accepted by the MCP probe.
use anyhow::{Context, Result, bail, ensure};
use shiorium::{
    embedding::{Batch, OpenAi, Options, Provider},
    index::{self, Index},
    parser::{self, Limits},
    retrieval::{self, Mode, Query},
};
use sqlx::PgPool;
use std::{env, path::Path};
use uuid::Uuid;

const USAGE: &str = "lab init | web | add FILE... | work | jobs | fetch UUID | evaluate FILE | cancel UUID | retry UUID | search keyword|hybrid|vector QUERY";
pub(crate) struct Offline;
impl Provider for Offline {
    fn dimensions(&self) -> usize {
        64
    }
    fn profile(&self) -> &str {
        "local-fixture-64-v3"
    }
    async fn embed(&self, inputs: &[String]) -> Result<Batch> {
        // Deterministic feature hashing for exercising the vector transport
        // and SQL only. Do not use these scores for semantic evaluation.
        let vectors = inputs
            .iter()
            .map(|text| {
                let mut v = vec![0.; 64];
                for word in retrieval::keywords(text).0.split_whitespace() {
                    let h = parser::hash(word.to_lowercase().as_bytes());
                    v[usize::from_str_radix(&h[..2], 16).unwrap() % 64] += 1.;
                }
                if v.iter().all(|&f| f == 0.) {
                    v[0] = 1.;
                }
                v
            })
            .collect();
        Ok(Batch {
            vectors,
            billed_tokens: 0,
        })
    }
}

pub async fn run(args: Vec<String>) -> Result<()> {
    ensure!(!args.is_empty(), USAGE);
    let pool = index::connect(&env::var("SHIORIUM_TEST_DATABASE_URL")?).await?;
    let db: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&pool)
        .await?;
    ensure!(
        db == "shiorium_test",
        "lab requires dedicated database shiorium_test"
    );
    if args == ["web"] {
        ensure!(
            matches!(
                env::var("SHIORIUM_LAB_PROVIDER").as_deref(),
                Err(env::VarError::NotPresent) | Ok("offline")
            ),
            "lab web only supports the offline provider"
        );
        return crate::web::serve(pool).await;
    }
    if args == ["init"] {
        index::migrate(&pool).await?;
        let mut tx = pool.begin().await?;
        sqlx::query("INSERT INTO users(issuer,subject,can_create_library) VALUES ('urn:shiorium:lab','operator',true) ON CONFLICT DO NOTHING").execute(&mut *tx).await?;
        sqlx::query("INSERT INTO knowledge_bases(slug,name) VALUES ('local-lab','Local lab') ON CONFLICT DO NOTHING").execute(&mut *tx).await?;
        sqlx::query("INSERT INTO knowledge_base_permissions(user_id,kb_id,can_read,can_upload,can_edit,can_delete,can_manage,can_download)
            SELECT u.id,k.id,true,true,true,true,true,true FROM users u CROSS JOIN knowledge_bases k WHERE u.issuer='urn:shiorium:lab' AND u.subject='operator' AND k.slug='local-lab'
            ON CONFLICT DO NOTHING").execute(&mut *tx).await?;
        tx.commit().await?;
        println!("local-lab ready");
        return Ok(());
    }
    if args == ["jobs"] {
        let jobs: Vec<serde_json::Value> = sqlx::query_scalar(
            "SELECT to_jsonb(j)-'lease' FROM indexing_jobs j ORDER BY created_at DESC LIMIT 100",
        )
        .fetch_all(&pool)
        .await?;
        println!("{}", serde_json::to_string_pretty(&jobs)?);
        return Ok(());
    }
    match env::var("SHIORIUM_LAB_PROVIDER").as_deref() {
        Ok("openai") => run_with(pool, OpenAi::new(Options::from_env()?)?, &args).await,
        Err(_) | Ok("offline") => {
            eprintln!("OFFLINE TEST • synthetic vectors only");
            run_with(pool, Offline, &args).await
        }
        _ => bail!("SHIORIUM_LAB_PROVIDER must be offline or openai"),
    }
}
async fn run_with(pool: PgPool, provider: impl Provider, args: &[String]) -> Result<()> {
    let (user, kb): (Uuid, Uuid) = sqlx::query_as(
        "SELECT u.id,k.id FROM users u CROSS JOIN knowledge_bases k
        WHERE u.issuer='urn:shiorium:lab' AND u.subject='operator' AND k.slug='local-lab'",
    )
    .fetch_one(&pool)
    .await
    .context("run lab init first")?;
    if let [action, path] = args
        && action == "evaluate"
    {
        return evaluate(&pool, &provider, user, kb, path).await;
    }
    if let [action, mode, text] = args
        && action == "search"
    {
        let mut query = Query::new(user, text);
        query.libraries = Some(vec![kb]);
        query.mode = match mode.as_str() {
            "keyword" => Mode::Keyword,
            "vector" => Mode::Vector,
            "hybrid" => Mode::Hybrid,
            _ => bail!(USAGE),
        };
        let hits = retrieval::search(&pool, &provider, query).await?;
        println!("{}", serde_json::to_string_pretty(&hits)?);
        return Ok(());
    }
    if let [action, id] = args
        && action == "fetch"
    {
        let citation = shiorium::reading::fetch(&pool, user, id.parse()?)
            .await?
            .context("not found")?;
        println!("{}", serde_json::to_string_pretty(&citation)?);
        return Ok(());
    }
    let worker = Index {
        pool,
        provider,
        objects: index::store_from_env()?,
    };
    match args {
        [action, files @ ..] if action == "add" && !files.is_empty() => {
            let limits = match env::var("SHIORIUM_CHUNK_SETTINGS") {
                Ok(s) => serde_json::from_str(&s)?,
                Err(_) => Limits::default(),
            };
            for path in files {
                let name = Path::new(path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .context("invalid file name")?;
                let version = worker
                    .enqueue(kb, name, tokio::fs::read(path).await?, limits)
                    .await?;
                println!("{version}  {name}");
            }
        }
        [action] if action == "work" => {
            let mut failed = false;
            loop {
                match worker.work_one().await {
                    Ok(Some(id)) => println!("published {id}"),
                    Ok(None) => break,
                    Err(err) => {
                        eprintln!("worker failed: {err}");
                        failed = true;
                        break;
                    }
                }
            }
            ensure!(!failed, "see lab jobs for retry state");
        }
        [action, id] if action == "cancel" => {
            ensure!(worker.cancel(id.parse()?).await?, "cannot cancel job")
        }
        [action, id] if action == "retry" => {
            ensure!(worker.retry(id.parse()?).await?, "cannot retry job")
        }
        _ => bail!(USAGE),
    }
    Ok(())
}

#[derive(serde::Deserialize)]
struct Question {
    query: String,
    document: String,
    section: String,
}

async fn evaluate(
    pool: &PgPool,
    provider: &impl Provider,
    user: Uuid,
    kb: Uuid,
    path: &str,
) -> Result<()> {
    let questions: Vec<Question> = serde_json::from_slice(&tokio::fs::read(path).await?)?;
    ensure!(!questions.is_empty(), "empty evaluation set");
    let mut reports = Vec::new();
    for (mode, boost) in [
        (Mode::Keyword, true),
        (Mode::Vector, false),
        (Mode::Hybrid, false),
        (Mode::Hybrid, true),
    ] {
        let mut ranks = Vec::new();
        let mut elapsed = Vec::new();
        for test in &questions {
            let mut q = Query::new(user, &test.query);
            q.libraries = Some(vec![kb]);
            q.mode = mode;
            q.boost_identifiers = boost;
            let start = std::time::Instant::now();
            let hits = retrieval::search(pool, provider, q).await?;
            ensure!(
                hits.warning.is_none() && hits.actual == mode,
                "degraded evaluation is invalid"
            );
            elapsed.push(start.elapsed().as_millis());
            ranks.push(
                hits.results
                    .iter()
                    .position(|h| {
                        h.name == test.document
                            && h.section
                                .as_array()
                                .is_some_and(|a| a.iter().any(|s| s == &test.section))
                    })
                    .map(|i| i + 1),
            );
        }
        let rate = |k: usize| {
            ranks.iter().filter(|p| p.is_some_and(|i| i <= k)).count() as f64
                / questions.len() as f64
        };
        reports.push(serde_json::json!({"mode":mode,"identifier_boost":boost,
            "hit_at_1":rate(1),"hit_at_5":rate(5),"ranks":ranks,"elapsed_ms":elapsed}));
    }
    println!(
        "{}",
        serde_json::to_string_pretty(
            &serde_json::json!({"profile":provider.profile(),"count":questions.len(),"reports":reports})
        )?
    );
    Ok(())
}
