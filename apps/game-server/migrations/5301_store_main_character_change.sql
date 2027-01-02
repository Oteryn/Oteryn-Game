-- The Store's Main Character Change. The free command only makes the first choice.
ALTER TABLE game_store_service_purchases DROP CONSTRAINT game_store_service_purchase_effect;
ALTER TABLE game_store_service_purchases
    ADD CONSTRAINT game_store_service_purchase_effect CHECK ((kind='PREY_WILDCARDS' AND amount IN (5,20) AND reset_epoch IS NULL AND cardinality(blessing_keys)=0)
        OR (kind='XP_BOOST' AND amount BETWEEN 1 AND 5 AND reset_epoch IS NOT NULL AND cardinality(blessing_keys)=0)
        OR (kind='BLESSINGS' AND amount IN (1,5) AND reset_epoch IS NULL
            AND cardinality(blessing_keys) IN (1,8) AND array_position(blessing_keys,NULL) IS NULL)
        OR (kind IN ('WEEKLY_TASK_EXPANSION','TEMPLE_TELEPORT','MAIN_CHARACTER_CHANGE')
            AND amount=1 AND reset_epoch IS NULL AND cardinality(blessing_keys)=0)
        OR (kind='INSTANT_REWARD_ACCESS' AND amount IN (1,30) AND reset_epoch IS NULL AND cardinality(blessing_keys)=0)
        OR (kind='PREMIUM_TIME' AND amount IN (30,90,180,360) AND reset_epoch IS NULL AND cardinality(blessing_keys)=0));
CREATE UNIQUE INDEX game_store_main_character_change_pending
    ON game_store_service_purchases(character_id) WHERE operation_id IS NULL AND kind='MAIN_CHARACTER_CHANGE';
