ALTER TABLE markets
    ADD COLUMN IF NOT EXISTS market_metadata JSONB;
