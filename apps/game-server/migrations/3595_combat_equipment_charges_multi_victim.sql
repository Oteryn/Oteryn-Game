-- Keep the exact swing grouping from 3333 and admit a second group only when
-- both victims' harm receipts belong to the same native spell and transaction.
-- The deferred game_pvp_swing_charge_proven trigger still proves each
-- charge, victim session and timed write independently.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_item_timed_state_write_consistency_guard()'::regprocedure);
    swing_join CONSTANT TEXT :=
        'JOIN game_pvp_swing_charge_writes b USING(game_session_id,command_id,ordinal,victim,victim_session)';
    spell_join CONSTANT TEXT := $join$JOIN game_pvp_swing_charge_writes b ON (a.game_session_id, a.command_id) = (b.game_session_id, b.command_id)
    AND (
        (a.ordinal, a.victim, a.victim_session) = (b.ordinal, b.victim, b.victim_session)
        OR (
            a.victim <> b.victim AND a.victim_session <> b.victim_session AND a.ordinal <> b.ordinal
            AND EXISTS (
                SELECT 1
                FROM game_spell_item_receipts cast_receipt
                JOIN game_character_pvp_harm first_harm USING (game_session_id, command_id, created_xact_id)
                JOIN game_character_pvp_harm second_harm USING (game_session_id, command_id, created_xact_id)
                WHERE (cast_receipt.game_session_id, cast_receipt.command_id, cast_receipt.created_xact_id)
                      = (a.game_session_id, a.command_id, pg_current_xact_id())
                  AND cast_receipt.cause_kind = 0 AND cast_receipt.swing_ordinal IS NULL
                  AND cast_receipt.spell_family = 'Spell' AND cast_receipt.caster_lease_generation IS NOT NULL
                  AND cast_receipt.character_id = first_harm.attacker
                  AND first_harm.attacker = second_harm.attacker
                  AND first_harm.binding = second_harm.binding
                  AND (first_harm.ordinal, first_harm.victim) = (a.ordinal, a.victim)
                  AND (second_harm.ordinal, second_harm.victim) = (b.ordinal, b.victim)
                  AND first_harm.field_occurrence = ''::bytea
                  AND second_harm.field_occurrence = ''::bytea
            )
        )
    )$join$;
BEGIN
    IF strpos(body, spell_join) > 0 THEN
        RETURN;
    END IF;
    IF strpos(body, swing_join) = 0 THEN
        RAISE EXCEPTION 'missing PvP combat charge write proof from 3333';
    END IF;
    -- pg_get_functiondef yields CREATE OR REPLACE with the current body and
    -- settings, so intervening timed-item checks and privileges are preserved.
    EXECUTE replace(body, swing_join, spell_join);
END
$migration$;
