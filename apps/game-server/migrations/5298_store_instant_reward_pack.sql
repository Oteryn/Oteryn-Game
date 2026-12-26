-- Thirty Instant Reward Accesses bought as one Store service. Each daily claim
-- burns one numbered access of a purchase; a single access keeps number 1.
ALTER TABLE game_store_service_purchases DROP CONSTRAINT game_store_service_purchase_effect;
ALTER TABLE game_store_service_purchases
    ADD CONSTRAINT game_store_service_purchase_effect CHECK ((kind='PREY_WILDCARDS' AND amount IN (5,20) AND reset_epoch IS NULL AND cardinality(blessing_keys)=0)
        OR (kind='XP_BOOST' AND amount BETWEEN 1 AND 5 AND reset_epoch IS NOT NULL AND cardinality(blessing_keys)=0)
        OR (kind='BLESSINGS' AND amount IN (1,5) AND reset_epoch IS NULL
            AND cardinality(blessing_keys) IN (1,8) AND array_position(blessing_keys,NULL) IS NULL)
        OR (kind='WEEKLY_TASK_EXPANSION' AND amount=1 AND reset_epoch IS NULL AND cardinality(blessing_keys)=0)
        OR (kind='INSTANT_REWARD_ACCESS' AND amount IN (1,30) AND reset_epoch IS NULL AND cardinality(blessing_keys)=0)
        OR (kind='PREMIUM_TIME' AND amount IN (30,90,180,360) AND reset_epoch IS NULL AND cardinality(blessing_keys)=0));

ALTER TABLE game_store_reward_access_uses
    ADD COLUMN ordinal smallint NOT NULL DEFAULT 1 CHECK (ordinal BETWEEN 1 AND 30),
    DROP CONSTRAINT game_store_reward_access_uses_pkey,
    ADD PRIMARY KEY (purchase_id, ordinal);

CREATE OR REPLACE FUNCTION game_store_reward_access_use_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM public.game_store_service_purchases p
        JOIN public.game_character_daily_reward_claims c ON c.transaction_id=NEW.claim_id
        WHERE p.purchase_id=NEW.purchase_id AND p.operation_id IS NOT NULL AND p.kind='INSTANT_REWARD_ACCESS'
          AND NEW.ordinal<=p.amount
          AND p.character_id=c.character_id AND p.world_id=c.world_id AND c.xmin=pg_current_xact_id()::xid
    ) THEN
        RAISE EXCEPTION 'Instant Reward Access needs its same-transaction daily claim' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
