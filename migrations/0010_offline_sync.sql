ALTER TABLE transactions ADD COLUMN client_uuid TEXT;
ALTER TABLE transactions ADD COLUMN version INTEGER NOT NULL DEFAULT 1;

CREATE UNIQUE INDEX IF NOT EXISTS idx_transactions_ledger_client_uuid
    ON transactions(ledger_id, client_uuid)
    WHERE client_uuid IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_transactions_ledger_updated
    ON transactions(ledger_id, updated_at);
