-- Historical test DATA, not auction/acquisition qualification. HOUSE-1a makes
-- the property authoritative; its anchor and Account/World slot must agree at
-- commit. Bind World, house key and owner Character as $1, $2 and $3.
-- Content activation may already have registered the key as a vacant property
-- with its anchor (migration 4261). Such a row is taken over as an exact
-- successor: revision, ownership generation and anchor revision advance by one
-- with a new receipt, as the transition and anchor triggers require. Without a
-- registration the property is inserted. Any other row at this key still
-- reaches the PK constraint.
WITH taken AS (
    UPDATE game_house_properties AS vacant
    SET state = 3, rent_gold = 0, content_digest = decode(repeat('07', 32), 'hex'),
        owner_character_id = owner.character_id, owner_account_id = owner.account_id,
        ownership_generation = vacant.ownership_generation + 1,
        revision = vacant.revision + 1,
        acquisition_receipt_ref = game_character_uuid_v7(),
        paid_until = statement_timestamp() + interval '30 days'
    FROM game_character_roots AS owner
    WHERE owner.character_id = encode($3, 'hex')::uuid
      AND vacant.world_id = encode($1, 'hex')::uuid AND vacant.house_key = $2
      AND vacant.kind = 'private_house' AND vacant.state = 1
      AND vacant.owner_character_id IS NULL AND vacant.acquisition_receipt_ref IS NULL
      AND vacant.ownership_generation = 1 AND vacant.revision = 1
    RETURNING vacant.*
), anchored AS (
    UPDATE game_house_ownership AS anchor
    SET owner_character_id = taken.owner_character_id,
        ownership_revision = taken.ownership_generation,
        acquisition_receipt_ref = taken.acquisition_receipt_ref
    FROM taken
    WHERE anchor.world_id = taken.world_id AND anchor.house_key = taken.house_key
), property AS (
    INSERT INTO game_house_properties (
        world_id, house_key, kind, state, rent_gold, content_digest,
        owner_character_id, owner_account_id, acquisition_receipt_ref, paid_until
    )
    SELECT encode($1, 'hex')::uuid, $2, 'private_house', 3, 0,
        decode(repeat('07', 32), 'hex'), character_id, account_id,
        game_character_uuid_v7(), statement_timestamp() + interval '30 days'
    FROM game_character_roots AS owner
    WHERE owner.character_id = encode($3, 'hex')::uuid
      -- A registered vacant property is handled by the takeover above.
      AND NOT EXISTS (
          SELECT 1 FROM game_house_properties AS registered
          WHERE registered.world_id = encode($1, 'hex')::uuid AND registered.house_key = $2
            AND registered.kind = 'private_house' AND registered.state = 1
            AND registered.owner_character_id IS NULL
            AND registered.acquisition_receipt_ref IS NULL
            AND registered.ownership_generation = 1 AND registered.revision = 1
      )
      -- Reuse only the exact fixture and its intact ownership and slot.
      -- Any different property at this key still reaches the PK constraint.
      AND NOT EXISTS (
          SELECT 1 FROM game_house_properties AS existing
          JOIN game_house_ownership AS anchor USING (world_id, house_key)
          JOIN game_account_housing_slots AS housing USING (world_id, house_key)
          WHERE existing.world_id = encode($1, 'hex')::uuid AND existing.house_key = $2
            AND existing.kind = 'private_house' AND existing.state = 3
            AND existing.rent_gold = 0 AND existing.content_digest = decode(repeat('07', 32), 'hex')
            AND existing.owner_character_id = owner.character_id
            AND existing.owner_account_id = owner.account_id
            -- Revision 1 was inserted here; revision 2 was taken over.
            AND existing.ownership_generation IN (1, 2)
            AND existing.revision = existing.ownership_generation
            AND existing.acl_revision = 1 AND existing.content_fence_operation IS NULL
            AND existing.paid_until > statement_timestamp()
            AND anchor.owner_character_id = owner.character_id
            AND anchor.ownership_revision = existing.ownership_generation
            AND anchor.acquisition_receipt_ref = existing.acquisition_receipt_ref
            AND housing.account_id = owner.account_id
      )
    RETURNING *
), slot AS (
    INSERT INTO game_account_housing_slots (account_id, world_id, house_key)
    SELECT owner_account_id, world_id, house_key FROM property
    UNION ALL
    SELECT owner_account_id, world_id, house_key FROM taken
)
INSERT INTO game_house_ownership (
    world_id, house_key, owner_character_id, ownership_revision, acquisition_receipt_ref
)
SELECT world_id, house_key, owner_character_id, ownership_generation, acquisition_receipt_ref
FROM property;
