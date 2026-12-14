LOCK TABLE game_account_social_profiles, game_account_friends IN ACCESS EXCLUSIVE MODE;

-- Collapse historical world profiles to a single account profile. A unique active
-- selection survives; conflicting selections require the account to select again.
WITH profiles AS (
    SELECT p.account_id, (array_agg(p.world_id ORDER BY p.world_id))[1] AS keep_world,
           min(p.tokens) AS tokens, max(p.rate_at) AS rate_at,
           CASE WHEN count(DISTINCT c.character_id) = 1
                THEN (array_agg(c.character_id) FILTER (WHERE c.character_id IS NOT NULL))[1]
           END AS main_character
    FROM game_account_social_profiles p
    LEFT JOIN game_character_roots c ON c.character_id = p.main_character
        AND c.account_id = p.account_id AND c.world_id = p.world_id AND c.lifecycle = 1
    GROUP BY p.account_id
)
UPDATE game_account_social_profiles p
SET tokens = profiles.tokens, rate_at = profiles.rate_at, main_character = profiles.main_character
FROM profiles
WHERE p.account_id = profiles.account_id AND p.world_id = profiles.keep_world;

DELETE FROM game_account_social_profiles p
USING game_account_social_profiles keep
WHERE p.account_id = keep.account_id AND p.world_id > keep.world_id;

ALTER TABLE game_account_social_profiles DROP COLUMN world_id;
ALTER TABLE game_account_social_profiles
    ADD PRIMARY KEY (account_id),
    ADD COLUMN public_main BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN share_groups SMALLINT[] NOT NULL DEFAULT ARRAY[1,2,3]::smallint[]
        CHECK (cardinality(share_groups) <= 3
               AND array_position(share_groups, NULL) IS NULL
               AND share_groups <@ ARRAY[1,2,3]::smallint[]);

-- Keep the earliest accepted relationship, or the earliest pending one when
-- neither was accepted. Duplicate pending invitations do not imply consent.
-- Handles for discarded rows cascade; receipts and handle counters survive.
WITH ranked AS (
    SELECT id, row_number() OVER (
        PARTITION BY left_account, right_account ORDER BY accepted DESC, id
    ) AS rank
    FROM game_account_friends
)
DELETE FROM game_account_friends f USING ranked
WHERE f.id = ranked.id AND ranked.rank > 1;

ALTER TABLE game_account_friends DROP COLUMN world_id;
ALTER TABLE game_account_friends
    ADD UNIQUE (left_account, right_account),
    ADD COLUMN left_group SMALLINT NOT NULL DEFAULT 2 CHECK (left_group BETWEEN 1 AND 3),
    ADD COLUMN right_group SMALLINT NOT NULL DEFAULT 2 CHECK (right_group BETWEEN 1 AND 3);
CREATE INDEX game_account_friends_right ON game_account_friends(right_account);

CREATE TABLE game_account_friend_invitation_blocks (
    account_id UUID NOT NULL REFERENCES game_character_account_guards(account_id),
    blocked_account_id UUID NOT NULL REFERENCES game_character_account_guards(account_id),
    PRIMARY KEY (account_id, blocked_account_id),
    CHECK (account_id <> blocked_account_id)
);
CREATE INDEX game_account_friend_invitation_blocks_blocked
    ON game_account_friend_invitation_blocks(blocked_account_id);
REVOKE ALL ON game_account_friend_invitation_blocks FROM PUBLIC;
GRANT SELECT, INSERT, DELETE ON game_account_friend_invitation_blocks TO oteryn_game_runtime;
GRANT SELECT ON game_account_friend_invitation_blocks TO oteryn_game_control;
