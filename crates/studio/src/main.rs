use studio::{Config, router};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "studio=info".into()),
        )
        .init();
    let config = Config::from_env()?;
    if config.dev_login {
        tracing::warn!("Development login enabled. Keep this server private.");
    }
    let db = sqlx::PgPool::connect(&config.database_url).await?;
    let addr = config.bind_addr;
    let app = router(db, config).await?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr,"Makria Studio listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
