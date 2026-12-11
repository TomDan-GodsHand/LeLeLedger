-- Track how each inbound raw message was parsed (custom regex rule, built-in regex, or LLM)

ALTER TABLE raw_messages ADD COLUMN parse_method TEXT;
ALTER TABLE raw_messages ADD COLUMN matched_rule TEXT;
ALTER TABLE raw_messages ADD COLUMN parsed_tx_count INTEGER NOT NULL DEFAULT 0;

CREATE INDEX IF NOT EXISTS idx_raw_messages_ledger_created
    ON raw_messages(ledger_id, created_at DESC, id DESC);
