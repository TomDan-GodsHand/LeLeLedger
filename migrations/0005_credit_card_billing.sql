-- Credit card repayment reminder and annual fee / waiver settings
-- Monetary amounts strictly stored as INTEGER cents (i64).
ALTER TABLE accounts ADD COLUMN repayment_reminder_days INTEGER;
ALTER TABLE accounts ADD COLUMN repayment_reminder_time TEXT;
ALTER TABLE accounts ADD COLUMN annual_fee_cents INTEGER;
ALTER TABLE accounts ADD COLUMN annual_fee_waiver_tx_count INTEGER;
