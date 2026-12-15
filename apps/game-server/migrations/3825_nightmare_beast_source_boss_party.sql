-- The Nightmare Beast and Pale Worm levers have ten source stations. Other paid source levers
-- retain their existing five-Character receipt limit.
ALTER TABLE game_source_boss_admissions
    DROP CONSTRAINT game_source_boss_admissions_party_check,
    ADD CONSTRAINT game_source_boss_admissions_party_check CHECK (
        octet_length(party) BETWEEN 16 AND
            CASE WHEN boss_key IN ('oteryn:boss.the_nightmare_beast', 'oteryn:boss.the_pale_worm')
                THEN 160 ELSE 80 END
        AND octet_length(party) % 16 = 0
    );
