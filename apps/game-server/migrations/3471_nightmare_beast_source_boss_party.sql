-- The Nightmare Beast lever has ten source stations. Other paid source levers
-- retain their existing five-Character receipt limit.
ALTER TABLE game_source_boss_admissions
    DROP CONSTRAINT game_source_boss_admissions_party_check,
    ADD CONSTRAINT game_source_boss_admissions_party_check CHECK (
        octet_length(party) BETWEEN 16 AND
            CASE WHEN boss_key = 'oteryn:boss.the_nightmare_beast' THEN 160 ELSE 80 END
        AND octet_length(party) % 16 = 0
    );

-- Historic receipts are already paid. New recoverable levers reserve the
-- cooldown while their owner stages the carrier, then claim publication.
ALTER TABLE game_source_boss_admissions
    ADD COLUMN publication_state TEXT NOT NULL DEFAULT 'published'
        CHECK (publication_state IN ('pending', 'publishing', 'published', 'abandoned'));
GRANT UPDATE (publication_state) ON game_source_boss_admissions TO oteryn_game_runtime;
