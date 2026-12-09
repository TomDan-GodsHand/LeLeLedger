-- Add include_in_stats flag to transactions (1 = included in monthly stats, 0 = excluded)
ALTER TABLE transactions ADD COLUMN include_in_stats INTEGER NOT NULL DEFAULT 1;
