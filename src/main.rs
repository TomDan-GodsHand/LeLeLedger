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
            let pwa_icon_bytes: &'static [u8] = include_bytes!("../assets/favicon.png");
            let pwa_icon_192_bytes: &'static [u8] = include_bytes!("../assets/pwa-icon-192.png");
            let pwa_sw_js: &'static str = r#"
const CACHE_NAME = 'leleledger-static-v4';
const STATIC_PREFIXES = ['/assets/', '/pwa-icon.png', '/pwa-icon-192.png', '/manifest.webmanifest'];

self.addEventListener('install', (event) => {
  self.skipWaiting();
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches.keys().then((keys) =>
      Promise.all(keys.filter((k) => k !== CACHE_NAME).map((k) => caches.delete(k)))
    ).then(() => self.clients.claim())
  );
});

self.addEventListener('fetch', (event) => {
  const req = event.request;
  if (req.method !== 'GET') return;
  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;
  // Never cache dynamic APIs, server functions, or MCP endpoints
  if (url.pathname.startsWith('/api/') || url.pathname.startsWith('/mcp') || url.pathname.startsWith('/openapi/')) {
    return;
  }
  const isStatic = STATIC_PREFIXES.some((p) => url.pathname.startsWith(p));
  if (!isStatic) return;

  event.respondWith(
    caches.match(req).then((cached) => {
      if (cached) return cached;
      return fetch(req).then((resp) => {
        if (resp && resp.status === 200 && resp.type === 'basic') {
          const clone = resp.clone();
          caches.open(CACHE_NAME).then((cache) => cache.put(req, clone));
        }
        return resp;
      });
    })
  );
});

self.addEventListener('push', (event) => {
  let data = {
    title: 'LeLeLedger 新通知',
    body: '自动记账识别到新账单，点击查看',
    url: '/?view=pending',
    tag: 'leleledger-auto'
  };
  try {
    if (event.data) {
      const parsed = event.data.json();
      if (parsed && typeof parsed === 'object') {
        data = Object.assign(data, parsed);
      }
    }
  } catch (_) {
    if (event.data) {
      try { data.body = event.data.text(); } catch (_) {}
    }
  }
  event.waitUntil(
    self.registration.showNotification(data.title, {
      body: data.body,
      icon: '/pwa-icon.png',
      badge: '/pwa-icon.png',
      tag: data.tag,
      renotify: true,
      data: { url: data.url || '/' }
    })
  );
});

self.addEventListener('notificationclick', (event) => {
  event.notification.close();
  const targetUrl = (event.notification && event.notification.data && event.notification.data.url) || '/';
  event.waitUntil(
    self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then((clientList) => {
      for (const client of clientList) {
        if (client.url.startsWith(self.location.origin) && 'focus' in client) {
          if ('navigate' in client) {
            return client.navigate(targetUrl).then((c) => (c ? c.focus() : client.focus())).catch(() => client.focus());
          }
          return client.focus();
        }
      }
      if (self.clients.openWindow) {
        return self.clients.openWindow(targetUrl);
      }
    })
  );
});
"#;

            let api_router = dioxus::server::axum::Router::new()
                .route(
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
                )
                .route(
                    "/manifest.webmanifest",
                    dioxus::server::axum::routing::get(|| async {
                        let manifest = serde_json::json!({
                            "id": "/",
                            "name": "LeLeLedger 乐乐记账",
                            "short_name": "乐乐记账",
                            "description": "自托管个人与家庭自动记账应用",
                            "start_url": "/",
                            "scope": "/",
                            "display": "standalone",
                            "orientation": "portrait",
                            "theme_color": "#2563EB",
                            "background_color": "#F8FAFC",
                            "icons": [
                                {
                                    "src": "/pwa-icon-192.png",
                                    "sizes": "192x192",
                                    "type": "image/png",
                                    "purpose": "any"
                                },
                                {
                                    "src": "/pwa-icon.png",
                                    "sizes": "512x512",
                                    "type": "image/png",
                                    "purpose": "any"
                                },
                                {
                                    "src": "/pwa-icon.png",
                                    "sizes": "512x512",
                                    "type": "image/png",
                                    "purpose": "maskable"
                                }
                            ]
                        });
                        (
                            [
                                (http::header::CONTENT_TYPE, "application/manifest+json; charset=utf-8"),
                                (http::header::CACHE_CONTROL, "public, max-age=3600"),
                            ],
                            manifest.to_string(),
                        )
                    }),
                )
                .route(
                    "/pwa-icon-192.png",
                    dioxus::server::axum::routing::get(move || async move {
                        (
                            [
                                (http::header::CONTENT_TYPE, "image/png"),
                                (http::header::CACHE_CONTROL, "public, max-age=86400"),
                            ],
                            pwa_icon_192_bytes,
                        )
                    }),
                )
                .route(
                    "/pwa-icon.png",
                    dioxus::server::axum::routing::get(move || async move {
                        (
                            [
                                (http::header::CONTENT_TYPE, "image/png"),
                                (http::header::CACHE_CONTROL, "public, max-age=86400"),
                            ],
                            pwa_icon_bytes,
                        )
                    }),
                )
                .route(
                    "/sw.js",
                    dioxus::server::axum::routing::get(move || async move {
                        (
                            [
                                (http::header::CONTENT_TYPE, "application/javascript; charset=utf-8"),
                                (http::header::CACHE_CONTROL, "no-store, no-cache, must-revalidate"),
                            ],
                            pwa_sw_js,
                        )
                    }),
                );

            Ok(dioxus_router
                .merge(api_router)
                .merge(server::export::build_export_router())
                .merge(server::realtime::build_realtime_router())
                .merge(server::rest_api::build_rest_router())
                .merge(server::mcp::build_mcp_router()))
        });
    }

    #[cfg(not(feature = "server"))]
    {
        dioxus::launch(ui::App);
    }
}
