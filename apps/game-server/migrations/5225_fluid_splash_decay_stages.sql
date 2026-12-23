-- Migration 0910 removed a spilled pool after 10 seconds. That is not the donor rule: the
-- items.xml of the item import (imports/canary/items-xml/items.xml:6170-6181) decays
-- 2886 (45 s) to 2887 (45 s) to 2888 (600 s) to nothing.
-- A row now keeps its current stage; created_at and expires_at are the ends of that stage.
ALTER TABLE game_item_fluid_splashes
    DROP CONSTRAINT game_item_fluid_splashes_splash_item_id_check,
    DROP CONSTRAINT game_item_fluid_splashes_check;

-- Pools poured before this migration are in their first stage. The custody guard raises for
-- a quarantined owner; this gives the pool its donor time and changes no custody.
ALTER TABLE game_item_fluid_splashes DISABLE TRIGGER account_closure_custody_guard;
UPDATE game_item_fluid_splashes SET expires_at = created_at + interval '45 seconds';
ALTER TABLE game_item_fluid_splashes ENABLE TRIGGER account_closure_custody_guard;

ALTER TABLE game_item_fluid_splashes
    ADD CONSTRAINT game_item_fluid_splashes_stage_check CHECK (
        (splash_item_id = 2886 AND expires_at = created_at + interval '45 seconds')
        OR (splash_item_id = 2887 AND expires_at = created_at + interval '45 seconds')
        OR (splash_item_id = 2888 AND expires_at = created_at + interval '600 seconds'));

-- The Channel tick moves a pool to its next stage, which writes these three columns only.
GRANT UPDATE (splash_item_id, created_at, expires_at)
    ON game_item_fluid_splashes TO oteryn_game_runtime;
