-- A private item for each admitted fighter does not entitle a player
-- below the normal contribution threshold to the rest of the boss loot.
ALTER TABLE game_boss_reward_deaths
    ADD COLUMN party_item text CHECK (party_item IS NULL OR
        (boss_key,party_item)=('oteryn:creature.brokul','oteryn:item.tibia.i28702'));
DO $party$
DECLARE
    body text := pg_get_functiondef('game_boss_reward_death_complete()'::regprocedure);
    anchor constant text := 'IF c.eligible IS DISTINCT FROM (c.character_id=ANY(recipients)) THEN';
BEGIN
    IF (length(body)-length(replace(body,anchor,''))) / length(anchor) <> 1 THEN
        RAISE EXCEPTION 'boss reward participant guard changed';
    END IF;
    EXECUTE replace(body, anchor, $guard$
        IF NEW.party_item IS NOT NULL AND NEW.settlement_outcome <> 2 THEN
            IF (SELECT count(*) FROM game_boss_reward_items i
                WHERE (i.character_id,i.world_id,i.death_id)=(c.character_id,c.world_id,c.death_id)
                AND i.definition_production_key=NEW.party_item AND i.quantity=1
                AND i.parent_item_ordinal IS NULL) <> 1
                OR (NOT (c.character_id=ANY(recipients)) AND c.item_count<>1) THEN
                RAISE EXCEPTION 'invalid party reward' USING ERRCODE='23514';
            END IF;
        END IF;
        IF c.eligible IS DISTINCT FROM (NEW.party_item IS NOT NULL OR c.character_id=ANY(recipients)) THEN
    $guard$);
END $party$;

-- A quest mint carries the lifetime in the locked callback plan. A charged
-- recipe consumes that timed input and creates a distinct expiring output.
DO $migration$
DECLARE body text; start_at int;
BEGIN
    body := pg_get_functiondef('game_spell_item_temporal_schedule_proven()'::regprocedure);
    start_at := regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
    IF start_at=0 THEN RAISE EXCEPTION 'missing absolute item timer proof'; END IF;
    EXECUTE overlay(body placing E'BEGIN\n' || $proof$
    IF NEW.source_ordinal=1 AND NEW.created_xact_id=pg_current_xact_id()
       AND NEW.definition_family='Item' AND EXISTS (
         SELECT FROM game_item_instances i
         WHERE i.item_instance_id=NEW.item_instance_id AND i.quantity=1 AND i.lifecycle=1
           AND (i.minted_transaction_id,i.definition_family,i.definition_production_key,i.definition_revision_ref)
             =(NEW.source_transaction_id,NEW.definition_family,NEW.definition_production_key,NEW.definition_revision)
    ) AND (
        (NEW.target_family IS NULL AND EXISTS (
            SELECT FROM game_quest_reward_sources s JOIN game_reward_claim_mint_receipts r
            ON r.transaction_id=s.mint_transaction_id
            WHERE r.transaction_id=NEW.source_transaction_id AND r.item_instance_id=NEW.item_instance_id
             AND r.created_xact_id=pg_current_xact_id() AND s.created_xact_id=r.created_xact_id
             AND (s.character_id,s.cause_id,s.cause_ordinal)=(r.character_id,r.game_session_id,r.command_id)
             AND s.plan #>> '{give,item}'=NEW.definition_production_key
             AND s.plan #>> '{world_callback,effects,reward_lifetime_ms}'=NEW.duration_millis::text
             AND r.claim_revision_ref='sha256:'||encode(NEW.content_digest,'hex')
             AND NEW.expires_at_unix_ms=r.occurred_at+NEW.duration_millis
        )) OR ((NEW.definition_production_key,NEW.target_family,NEW.target_production_key)
               =('oteryn:item.tibia.i28708','Item','oteryn:item.tibia.i27847') AND EXISTS (
            SELECT FROM game_item_craft_records r
            JOIN game_spell_item_temporal_schedules src ON src.item_instance_id=r.source_item_instance_id
            WHERE r.recipe='oteryn:quest-craft/secret-library/bony-rod'
              AND src.definition_production_key='oteryn:item.tibia.i28709'
              AND r.transaction_id=NEW.source_transaction_id AND r.created_xact_id=pg_current_xact_id()
              AND src.target_family IS NULL AND src.content_digest=NEW.content_digest
              AND src.duration_millis=NEW.duration_millis AND src.expires_at_unix_ms>r.occurred_at
              AND r.outputs->0->>'item'=NEW.item_instance_id::text AND jsonb_array_length(r.outputs)=1
              AND r.outputs->0->>'key'=NEW.definition_production_key
              AND NEW.expires_at_unix_ms=r.occurred_at+NEW.duration_millis
        ))
    ) THEN RETURN NULL; END IF;
$proof$ from start_at for 5);
END $migration$;
-- These short-lived tools move like the scarab cheese: the deadline stays with the
-- instance. A rod that lost its charge keeps its finished schedule under the charged key.
DO $movement$
DECLARE
    body text := pg_get_functiondef('game_item_loop_line_admit()'::regprocedure);
    anchor constant text := 'AND p.definition_production_key=''oteryn:item.tibia.i169'')';
BEGIN
    IF (length(body)-length(replace(body,anchor,''))) / length(anchor) <> 1 THEN
        RAISE EXCEPTION 'missing absolute Item timer movement exception';
    END IF;
    EXECUTE replace(body,anchor,$keys$AND p.definition_production_key IN ('oteryn:item.tibia.i169',
                                'oteryn:item.tibia.i27867','oteryn:item.tibia.i27868',
                                'oteryn:item.tibia.i27869','oteryn:item.tibia.i28708',
                                'oteryn:item.tibia.i28709'))$keys$);
END $movement$;

CREATE INDEX game_quest_passage_item_deadline
    ON game_quest_passage_windows(world_id,transition_key,expires_ms)
    WHERE transition_key LIKE 'charge/%';

-- Extend only the verified physical death receipt path. The same definition
-- from a different mint cause does not become a movable corpse.
DO $body$
DECLARE
    source text := pg_get_functiondef('game_item_plain_corpse_source(uuid)'::regprocedure);
    anchor text := '''oteryn:item.tibia.i11590'',';
BEGIN
    IF (length(source)-length(replace(source,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'plain body provenance changed';
    END IF;
    EXECUTE replace(source,anchor,anchor||'''oteryn:item.tibia.i28488'',');
END $body$;
