-- Extend the existing immutable, control-published World policy.
-- 4 = Retro Open PvP, 5 = Retro Hardcore PvP.
ALTER TABLE game_spell_field_world_policies
    DROP CONSTRAINT game_spell_field_world_policies_world_type_check,
    ADD CONSTRAINT game_spell_field_world_policies_world_type_check
        CHECK (world_type IN (1, 2, 3, 4, 5));
