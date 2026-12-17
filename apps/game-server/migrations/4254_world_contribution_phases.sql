-- Extend the staging resource lists from 3955 with the shared Awash pump fuel.
ALTER TABLE game_world_change_tallies
    DROP CONSTRAINT game_world_change_tallies_resource_check,
    ADD CHECK (resource IN ('awash_coal','coal','corpses','medicine','votes'));
ALTER TABLE game_world_change_contributions
    DROP CONSTRAINT game_world_change_contributions_resource_check,
    ADD CHECK (resource IN ('awash_coal','coal','corpses','medicine','votes'));

-- The save decision is immutable. Live contributions remain in the existing ledger.
CREATE TABLE game_world_contribution_days (
    world_id UUID NOT NULL,
    reset_epoch NUMERIC(20,0) NOT NULL,
    ship_carry BIGINT NOT NULL CHECK (ship_carry BETWEEN 0 AND 200),
    ship_saves_remaining SMALLINT NOT NULL CHECK (ship_saves_remaining BETWEEN 0 AND 7),
    pump_carry BIGINT NOT NULL CHECK (pump_carry BETWEEN 0 AND 201),
    awash_drained BOOLEAN NOT NULL,
    PRIMARY KEY (world_id, reset_epoch),
    FOREIGN KEY (world_id, reset_epoch) REFERENCES game_world_change_days
);

CREATE TRIGGER game_world_contribution_days_immutable BEFORE UPDATE OR DELETE
    ON game_world_contribution_days FOR EACH ROW EXECUTE FUNCTION game_world_reset_history_immutable();

REVOKE ALL ON game_world_contribution_days FROM PUBLIC;
GRANT SELECT, INSERT ON game_world_contribution_days TO oteryn_game_runtime;
GRANT SELECT ON game_world_contribution_days TO oteryn_game_control;

-- Preserve the active staging day's Steamship decision even if its first
-- operation after upgrade is reset finalization. Earlier days keep their ledger.
INSERT INTO game_world_contribution_days
    (world_id, reset_epoch, ship_carry, ship_saves_remaining, pump_carry, awash_drained)
SELECT a.world_id, a.reset_epoch,
       CASE WHEN COALESCE(t.tally, 0) < 200 THEN COALESCE(t.tally, 0)::bigint ELSE 0 END,
       CASE WHEN COALESCE(t.tally, 0) >= 200 THEN 7 ELSE 0 END,
       0, false
FROM game_world_reset_active a
JOIN game_world_change_days d USING (world_id, reset_epoch)
LEFT JOIN game_world_change_tallies t ON t.world_id = a.world_id
    AND t.reset_epoch = a.reset_epoch - 1 AND t.resource = 'coal'
WHERE a.reset_epoch > 0;
