-- Track inbound channel kind (email / webhook / test) on raw_messages for dedicated history views

ALTER TABLE raw_messages ADD COLUMN source_kind TEXT NOT NULL DEFAULT '';

UPDATE raw_messages
SET source_kind = 'email'
WHERE source_id IS NOT NULL AND source_kind = '';

UPDATE raw_messages
SET source_kind = COALESCE(
    (SELECT CASE
        WHEN t.source = 'email' THEN 'email'
        WHEN t.source = 'webhook' THEN 'webhook'
        ELSE 'test'
     END
     FROM transactions t
     WHERE t.raw_message_id = raw_messages.id
     LIMIT 1),
    'webhook'
)
WHERE source_id IS NULL AND source_kind = '';

CREATE INDEX IF NOT EXISTS idx_raw_messages_ledger_kind_id
    ON raw_messages(ledger_id, source_kind, id DESC);
