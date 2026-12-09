-- Optional per-ledger OpenAI-compatible LLM fallback parser config
CREATE TABLE IF NOT EXISTS llm_configs (
    ledger_id INTEGER PRIMARY KEY REFERENCES ledgers(id) ON DELETE CASCADE,
    is_enabled INTEGER NOT NULL DEFAULT 0,
    base_url TEXT NOT NULL DEFAULT 'https://api.deepseek.com/v1',
    model TEXT NOT NULL DEFAULT 'deepseek-chat',
    api_key_encrypted TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL
);
