ALTER TABLE market_events
    ADD COLUMN IF NOT EXISTS matchup JSONB;
