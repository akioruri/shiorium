mod lab;
mod web;
use anyhow::{Context, Result};
use shiorium::probe;

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .init();
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("personal") => shiorium::personal::run(args.collect()).await?,
        Some("lab") => lab::run(args.collect()).await?,
        Some("probe") => {
            let app = probe::Config::from_env()?;
            let listener = tokio::net::TcpListener::bind(app.bind).await?;
            tracing::info!(address=%listener.local_addr()?,"Shiorium Phase 0");
            axum::serve(listener, probe::router(app)?)
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await?;
        }
        Some("test-token") => {
            let sub = args.next().context("usage: shiorium test-token SUBJECT")?;
            println!("{}", probe::Config::from_env()?.test_token(&sub)?);
        }
        _ => anyhow::bail!("usage: shiorium personal | probe | test-token SUBJECT | lab"),
    }
    Ok(())
}
