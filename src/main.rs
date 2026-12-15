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
const CACHE_NAME = 'leleledger-offline-v5';
const STATIC_PREFIXES = ['/assets/', '/wasm/', '/pwa-icon.png', '/pwa-icon-192.png', '/manifest.webmanifest', '/offline-store.js'];

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches.open(CACHE_NAME)
      .then((cache) => cache.addAll(['/offline-store.js', '/manifest.webmanifest', '/pwa-icon-192.png']).catch(() => {}))
      .then(() => self.skipWaiting())
  );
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

  // App Shell navigation: Network-First with Cache Fallback so PWA boots offline
  if (req.mode === 'navigate') {
    event.respondWith(
      fetch(req)
        .then((resp) => {
          if (resp && resp.status === 200 && resp.type === 'basic') {
            const clone = resp.clone();
            caches.open(CACHE_NAME).then((cache) => cache.put('/', clone));
          }
          return resp;
        })
        .catch(() => caches.match('/').then((cached) => cached || caches.match(req)))
    );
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

            let offline_store_js: &'static str = r#"
(function () {
  if (window.__leleOffline) return;
  const DB_NAME = 'leleledger_offline_v1';
  const DB_VER = 1;
  let dbPromise = null;

  function openDb() {
    if (dbPromise) return dbPromise;
    dbPromise = new Promise((resolve, reject) => {
      if (typeof indexedDB === 'undefined') {
        reject(new Error('IndexedDB unavailable'));
        return;
      }
      const req = indexedDB.open(DB_NAME, DB_VER);
      req.onupgradeneeded = (ev) => {
        const db = ev.target.result;
        if (!db.objectStoreNames.contains('meta')) {
          db.createObjectStore('meta', { keyPath: 'key' });
        }
        if (!db.objectStoreNames.contains('snapshots')) {
          db.createObjectStore('snapshots', { keyPath: 'ledger_id' });
        }
        if (!db.objectStoreNames.contains('outbox')) {
          const os = db.createObjectStore('outbox', { keyPath: 'op_id' });
          os.createIndex('by_ledger', 'ledger_id', { unique: false });
        }
      };
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error || new Error('openDb failed'));
    });
    return dbPromise;
  }

  function withStore(storeName, mode, fn) {
    return openDb().then(
      (db) =>
        new Promise((resolve, reject) => {
          const tx = db.transaction(storeName, mode);
          const store = tx.objectStore(storeName);
          let result;
          try {
            result = fn(store);
          } catch (e) {
            reject(e);
            return;
          }
          if (result && typeof result.onsuccess !== 'undefined') {
            result.onsuccess = () => resolve(result.result);
            result.onerror = () => reject(result.error);
          } else {
            tx.oncomplete = () => resolve(result);
            tx.onerror = () => reject(tx.error);
          }
        })
    );
  }

  function genUuid() {
    if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
      return crypto.randomUUID();
    }
    return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, function (c) {
      const r = (Math.random() * 16) | 0;
      const v = c === 'x' ? r : (r & 0x3) | 0x8;
      return v.toString(16);
    });
  }

  async function getMeta(key) {
    try {
      const row = await withStore('meta', 'readonly', (s) => s.get(key));
      return row ? row.value : null;
    } catch (_) {
      return null;
    }
  }

  async function setMeta(key, value) {
    try {
      await withStore('meta', 'readwrite', (s) => s.put({ key, value }));
      return true;
    } catch (_) {
      return false;
    }
  }

  async function getSnapshot(ledgerId) {
    try {
      const row = await withStore('snapshots', 'readonly', (s) => s.get(Number(ledgerId)));
      return row || null;
    } catch (_) {
      return null;
    }
  }

  async function saveSnapshot(snapshot) {
    if (!snapshot || typeof snapshot.ledger_id !== 'number') return false;
    try {
      if (snapshot.is_incremental) {
        const existing = await getSnapshot(snapshot.ledger_id);
        if (existing && Array.isArray(existing.transactions)) {
          const byId = new Map();
          for (const t of existing.transactions) byId.set(t.id, t);
          for (const t of snapshot.transactions || []) byId.set(t.id, t);
          snapshot.transactions = Array.from(byId.values()).sort((a, b) =>
            (b.occurred_at_utc || '').localeCompare(a.occurred_at_utc || '') || (b.id - a.id)
          );
        }
        snapshot.is_incremental = false;
      }
      await withStore('snapshots', 'readwrite', (s) => s.put(snapshot));
      return true;
    } catch (_) {
      return false;
    }
  }

  async function listOutbox(ledgerId) {
    try {
      const all = await withStore('outbox', 'readonly', (s) => s.getAll());
      const items = (all || []).filter((x) => ledgerId == null || Number(x.ledger_id) === Number(ledgerId));
      items.sort((a, b) => (a.created_at_ms || 0) - (b.created_at_ms || 0));
      return items;
    } catch (_) {
      return [];
    }
  }

  async function putOutbox(item) {
    try {
      await withStore('outbox', 'readwrite', (s) => s.put(item));
      return true;
    } catch (_) {
      return false;
    }
  }

  async function removeOutbox(opId) {
    try {
      await withStore('outbox', 'readwrite', (s) => s.delete(opId));
      return true;
    } catch (_) {
      return false;
    }
  }

  async function getStats(ledgerId) {
    const snap = await getSnapshot(ledgerId);
    const ops = await listOutbox(ledgerId);
    const txCount = snap && Array.isArray(snap.transactions) ? snap.transactions.length : 0;
    const pendingCount = ops.filter((o) => o.status !== 'conflict').length;
    const conflictCount = ops.filter((o) => o.status === 'conflict').length;
    const approxBytes = snap ? new Blob([JSON.stringify(snap)]).size : 0;
    return {
      tx_count: txCount,
      pending_count: pendingCount,
      conflict_count: conflictCount,
      synced_at_utc: snap ? (snap.synced_at_utc || '') : '',
      approx_kb: Math.max(0, Math.round(approxBytes / 1024))
    };
  }

  async function exportSnapshotDownload(ledgerId) {
    const snap = await getSnapshot(ledgerId);
    if (!snap) return false;
    const blob = new Blob([JSON.stringify(snap, null, 2)], { type: 'application/json;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    const dateStr = new Date().toISOString().slice(0, 10);
    a.href = url;
    a.download = 'leleledger-backup-L' + ledgerId + '-' + dateStr + '.json';
    document.body.appendChild(a);
    a.click();
    setTimeout(() => {
      document.body.removeChild(a);
      URL.revokeObjectURL(url);
    }, 500);
    return true;
  }

  function pickJsonFileText() {
    return new Promise((resolve) => {
      const inp = document.createElement('input');
      inp.type = 'file';
      inp.accept = '.json,application/json';
      inp.onchange = () => {
        const file = inp.files && inp.files[0];
        if (!file) { resolve(''); return; }
        const reader = new FileReader();
        reader.onload = () => resolve(String(reader.result || ''));
        reader.onerror = () => resolve('');
        reader.readAsText(file);
      };
      inp.click();
    });
  }

  window.__leleOffline = {
    genUuid,
    getMeta,
    setMeta,
    getSnapshot,
    saveSnapshot,
    listOutbox,
    putOutbox,
    removeOutbox,
    getStats,
    exportSnapshotDownload,
    pickJsonFileText
  };
})();
"#;

            let api_router = dioxus::server::axum::Router::new()
                .route(
                    "/offline-store.js",
                    dioxus::server::axum::routing::get(move || async move {
                        (
                            [
                                (http::header::CONTENT_TYPE, "application/javascript; charset=utf-8"),
                                (http::header::CACHE_CONTROL, "public, max-age=3600"),
                            ],
                            offline_store_js,
                        )
                    }),
                )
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
