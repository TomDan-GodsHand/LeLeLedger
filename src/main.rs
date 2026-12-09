mod api;
mod models;
#[cfg(feature = "server")]
mod server;
mod ui;

fn main() {
    #[cfg(feature = "server")]
    {
        let _ = dotenvy::dotenv();
        tracing_subscriber::fmt()
            .with_env_filter(
                tracing_subscriber::EnvFilter::try_from_default_env()
                    .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,leleledger=debug")),
            )
            .init();

        // Handle CLI flags (--version, --migrate-only, --create-api-token, --list-api-tokens)
        let args: Vec<String> = std::env::args().skip(1).collect();
        if !args.is_empty()
            && matches!(
                args[0].as_str(),
                "--version" | "-V" | "--migrate-only" | "--create-api-token" | "--list-api-tokens"
            )
        {
            let rt = tokio::runtime::Runtime::new().expect("failed to build tokio runtime");
            if let Err(err) = rt.block_on(server::cli::handle_cli_args()) {
                eprintln!("错误: {err}");
                std::process::exit(1);
            }
            return;
        }

        dioxus::serve(|| async move {
            let pool = server::db::init_global_db()
                .await
                .map_err(|e| std::io::Error::other(e.to_string()))?;
            server::imap_sync::spawn_background_imap_worker(pool);

            let dioxus_router = dioxus::server::router(ui::App);
            let api_router = dioxus::server::axum::Router::new().route(
                "/api/health",
                dioxus::server::axum::routing::get(|| async {
                    let body = serde_json::json!({
                        "status": "ok",
                        "version": models::APP_VERSION,
                    });
                    (
                        [(http::header::CACHE_CONTROL, "no-store")],
                        dioxus::server::axum::Json(body),
                    )
                }),
            );

            Ok(dioxus_router
                .merge(api_router)
                .merge(server::rest_api::build_rest_router())
                .merge(server::mcp::build_mcp_router()))
        });
    }

    #[cfg(not(feature = "server"))]
    {
        dioxus::launch(ui::App);
    }
}
