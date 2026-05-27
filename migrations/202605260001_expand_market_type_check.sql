ALTER TABLE markets
    DROP CONSTRAINT IF EXISTS markets_market_type_check;

ALTER TABLE markets
    ADD CONSTRAINT markets_market_type_check
    CHECK (market_type IN ('binary', 'multi_outcome', 'neg_risk'));

ALTER TABLE markets
    DROP CONSTRAINT IF EXISTS markets_outcome_count_check;

ALTER TABLE markets
    ADD CONSTRAINT markets_outcome_count_check
    CHECK (
        (market_type = 'binary' AND outcome_count = 2)
        OR (market_type IN ('multi_outcome', 'neg_risk') AND outcome_count BETWEEN 3 AND 256)
    );

ALTER TABLE markets
    DROP CONSTRAINT IF EXISTS markets_outcomes_length_check;

ALTER TABLE markets
    ADD CONSTRAINT markets_outcomes_length_check
    CHECK (array_length(outcomes, 1) = outcome_count);
