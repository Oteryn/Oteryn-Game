-- Keep the exact ordered Character UUIDs for each larger source party.
ALTER TABLE game_source_boss_admissions
    DROP CONSTRAINT game_source_boss_admissions_party_check,
    ADD CONSTRAINT game_source_boss_admissions_party_check CHECK (
        octet_length(party) BETWEEN 16 AND
            CASE
                WHEN boss_key = 'oteryn:boss.the_first_dragon' THEN 240
                WHEN boss_key IN ('oteryn:boss.the_nightmare_beast',
                                  'oteryn:boss.the_scourge_of_oblivion',
                                  'oteryn:boss.king_zelos') THEN 160
                ELSE 80
            END
        AND octet_length(party) % 16 = 0
    );

-- Historic receipts are already paid. New recoverable levers reserve the
-- cooldown while their owner stages the carrier, then claim publication.
ALTER TABLE game_source_boss_admissions
    ADD COLUMN publication_state TEXT NOT NULL DEFAULT 'published'
        CHECK (publication_state IN ('pending', 'publishing', 'published', 'abandoned'));
GRANT UPDATE (publication_state) ON game_source_boss_admissions TO oteryn_game_runtime;
