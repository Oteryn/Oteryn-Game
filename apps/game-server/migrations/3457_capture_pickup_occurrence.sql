-- An exact movement capture can become carried custody once across all claimants.
-- The existing immutable MINT receipt still binds the item, command, and Character.
CREATE UNIQUE INDEX game_capture_pickup_occurrence_once
    ON game_reward_claim_mint_receipts (claim_production_key)
    WHERE claim_production_key LIKE 'oteryn:capture-pickup/%';
