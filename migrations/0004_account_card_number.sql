-- Store full bank card number encrypted (AES-256-GCM) for debit/credit cards
ALTER TABLE accounts ADD COLUMN card_number_encrypted TEXT;
