-- World cutover: a reset whose target tuple differs from the active epoch.
-- `oteryn-game-ops world-reset cutover` publishes it with the schema-owner
-- credential; the node of the new release retires Ground and activates it.

-- The source House ids of a bundle and their catalogue keys, retired ones
-- included. NULL for evidence imported before this migration.
ALTER TABLE game_world_reset_bundle_house_catalogues
 ADD COLUMN house_keys JSONB CHECK (jsonb_typeof(house_keys)='object');

-- The evidence stays immutable except for one fill of missing House keys.
CREATE FUNCTION game_world_reset_house_catalogue_immutable() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF TG_OP='UPDATE' AND OLD.house_keys IS NULL AND NEW.house_keys IS NOT NULL
  AND (NEW.bundle_digest,NEW.house_tiles)=(OLD.bundle_digest,OLD.house_tiles) THEN RETURN NEW; END IF;
 RAISE EXCEPTION 'World reset history is immutable' USING ERRCODE='23514';
END $$;
DROP TRIGGER game_world_reset_bundle_house_catalogues_immutable ON game_world_reset_bundle_house_catalogues;
CREATE TRIGGER game_world_reset_bundle_house_catalogues_immutable
 BEFORE UPDATE OR DELETE ON game_world_reset_bundle_house_catalogues
 FOR EACH ROW EXECUTE FUNCTION game_world_reset_house_catalogue_immutable();

-- One row per held House and reason that stops a cutover to the bundle p_target.
-- p_kinds maps every House key of the release to its kind and p_base_entries maps
-- a placement key to its base entry in p_target. Activation passes NULL for both:
-- the release's kinds and the installed decorations cannot change in between.
CREATE FUNCTION game_world_reset_house_moves(p_world UUID,p_target BYTEA,p_kinds JSONB,p_base_entries JSONB)
RETURNS TABLE(house_key TEXT,reason TEXT) LANGUAGE sql STABLE AS $$
 WITH target AS MATERIALIZED (
  SELECT k.value AS house_key,
   int4send((t.value->>1)::int)||int4send((t.value->>2)::int)||int2send((t.value->>0)::smallint) AS spatial_position
  FROM (SELECT f.value FROM game_world_reset_bundle_house_catalogues c
    CROSS JOIN LATERAL jsonb_array_elements(c.house_tiles) f WHERE c.bundle_digest=p_target) t
  JOIN (SELECT f.key,f.value FROM game_world_reset_bundle_house_catalogues c
    CROSS JOIN LATERAL jsonb_each_text(c.house_keys) f WHERE c.bundle_digest=p_target) k ON k.key=t.value->>3
 ), held AS MATERIALIZED (
  SELECT o.house_key,o.owner_character_id IS NULL AND o.owner_guild_id IS NULL AND p.state=1 AS vacant
  FROM game_world_reset_held_houses(p_world) h(house_key)
  JOIN game_house_ownership o ON (o.world_id,o.house_key)=(p_world,h.house_key)
  LEFT JOIN game_house_properties p ON (p.world_id,p.house_key)=(p_world,h.house_key)
 ), present AS MATERIALIZED (
  SELECT h.house_key,h.vacant FROM held h
  WHERE EXISTS(SELECT 1 FROM target t WHERE t.house_key=h.house_key)
   AND (p_kinds IS NULL OR p_kinds ? h.house_key)
 ), moved AS (
  SELECT DISTINCT d.house_key FROM (
   (SELECT t.house_key,t.spatial_position FROM game_house_tiles t JOIN present USING(house_key) WHERE t.world_id=p_world
    EXCEPT SELECT t.house_key,t.spatial_position FROM target t)
   UNION ALL
   (SELECT t.house_key,t.spatial_position FROM target t JOIN present USING(house_key)
    EXCEPT SELECT t.house_key,t.spatial_position FROM game_house_tiles t WHERE t.world_id=p_world)
  ) d
 )
 SELECT h.house_key,'absent or retired in the target' FROM held h
  WHERE NOT EXISTS(SELECT 1 FROM present p WHERE p.house_key=h.house_key)
 UNION ALL
 SELECT p.house_key,CASE WHEN p.vacant THEN 'vacant, installed tiles differ' ELSE 'installed tiles differ' END
  FROM present p JOIN moved USING(house_key)
 UNION ALL
 SELECT DISTINCT l.house_key,'an interior item is outside the House in the target'
  FROM game_item_house_interior_locations l
  WHERE l.world_id=p_world AND NOT EXISTS(SELECT 1 FROM target t
   WHERE (t.house_key,t.spatial_position)=(l.house_key,l.spatial_position))
 UNION ALL
 SELECT DISTINCT d.house_key,'an installed decoration has no equal base entry in the target'
  FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch)
  JOIN game_house_base_decorations d ON (d.world_id,d.bundle_digest)=(e.world_id,e.target_digest)
  JOIN held h ON h.house_key=d.house_key
  LEFT JOIN game_house_base_decoration_receipts r
   ON (r.world_id,r.house_key,r.bundle_digest,r.placement_key,r.before_revision)
     =(d.world_id,d.house_key,d.bundle_digest,d.placement_key,0)
  WHERE a.world_id=p_world AND e.target_digest<>p_target AND p_base_entries IS NOT NULL
   AND p_base_entries->>d.placement_key::text IS DISTINCT FROM r.before_key
 UNION ALL
 -- The rows game_content_record_activation_with_houses would leave behind.
 SELECT p.house_key,'its kind changes while it is not vacant or its auction is open'
  FROM game_house_properties p
  WHERE p.world_id=p_world AND p_kinds->>p.house_key<>p.kind AND NOT (p.state=1 AND NOT EXISTS(
   SELECT 1 FROM game_house_auctions a WHERE (a.world_id,a.house_key)=(p.world_id,p.house_key)
    AND (NOT a.settled OR EXISTS(SELECT 1 FROM game_house_bids b WHERE b.auction_id=a.auction_id AND b.state=1))))
 ORDER BY 1,2;
$$;

-- Kind 4 carries an installed decoration of the previous bundle to the next one.
ALTER TABLE game_house_base_decoration_receipts DROP CONSTRAINT game_house_base_decoration_receipts_event_kind_check;
ALTER TABLE game_house_base_decoration_receipts ADD CONSTRAINT game_house_base_decoration_receipts_event_kind_check
 CHECK (event_kind IN (1,2,3,4));

CREATE FUNCTION game_world_reset_carry_decorations(p_world UUID,p_source BYTEA,p_target BYTEA)
RETURNS VOID LANGUAGE plpgsql AS $$
DECLARE d RECORD; receipt UUID;
BEGIN
 FOR d IN
  SELECT s.house_key,s.placement_key,s.definition_key,s.decay_deadline_ms,latest.game_session_id,latest.character_id,
   n.revision AS old_revision,n.decay_deadline_ms AS old_deadline,coalesce(n.definition_key,base.before_key) AS before_key
  FROM game_house_base_decorations s
  JOIN game_world_reset_held_houses(p_world) h(house_key) ON h.house_key=s.house_key
  JOIN game_house_base_decoration_receipts latest ON latest.transaction_id=s.last_transaction_id
  LEFT JOIN (SELECT DISTINCT r.house_key,r.placement_key,r.before_key FROM game_house_base_decoration_receipts r
   WHERE r.world_id=p_world AND r.bundle_digest=p_source AND r.before_revision=0) base
   ON (base.house_key,base.placement_key)=(s.house_key,s.placement_key)
  LEFT JOIN game_house_base_decorations n
   ON (n.world_id,n.house_key,n.bundle_digest,n.placement_key)=(s.world_id,s.house_key,p_target,s.placement_key)
  WHERE s.world_id=p_world AND s.bundle_digest=p_source
   AND (n.definition_key,n.decay_deadline_ms) IS DISTINCT FROM (s.definition_key,s.decay_deadline_ms)
  ORDER BY s.house_key,s.placement_key
 LOOP
  INSERT INTO game_house_base_decoration_receipts(game_session_id,event_kind,character_id,world_id,house_key,bundle_digest,
   placement_key,before_key,after_key,before_revision,before_deadline_ms,after_deadline_ms,intent)
  VALUES(d.game_session_id,4,d.character_id,p_world,d.house_key,p_target,d.placement_key,d.before_key,d.definition_key,
   coalesce(d.old_revision,0),d.old_deadline,d.decay_deadline_ms,p_source) RETURNING transaction_id INTO receipt;
  IF d.old_revision IS NOT NULL THEN
   UPDATE game_house_base_decorations SET definition_key=d.definition_key,decay_deadline_ms=d.decay_deadline_ms,
    revision=revision+1,last_transaction_id=receipt
   WHERE (world_id,house_key,bundle_digest,placement_key)=(p_world,d.house_key,p_target,d.placement_key);
  ELSE
   INSERT INTO game_house_base_decorations(world_id,house_key,bundle_digest,placement_key,definition_key,revision,
    decay_deadline_ms,last_transaction_id)
   VALUES(p_world,d.house_key,p_target,d.placement_key,d.definition_key,1,d.decay_deadline_ms,receipt);
  END IF;
 END LOOP;
END $$;

DO $$ DECLARE p RECORD; body TEXT; installed OID; BEGIN
 FOR p IN SELECT * FROM (VALUES
  -- A bundle epoch may move to another bundle with complete evidence.
  ('game_world_reset_house_catalogue_matches',
   $q$e.target_digest = p_target
              AND e.map_revision = p_map$q$,
   $q$(e.target_digest = p_target AND e.map_revision = p_map
               OR e.target_digest <> p_target AND e.target_digest <> e.server_digest
                  AND EXISTS (SELECT 1 FROM game_world_reset_bundle_house_catalogues k
                              WHERE k.bundle_digest = p_target AND k.house_keys IS NOT NULL))$q$),
  -- Held Houses may stay when the target keeps each of them in place.
  ('game_world_reset_house_matches',
   $q$   AND NOT EXISTS(SELECT 1 FROM game_world_reset_held_houses(p_world))
   AND NOT EXISTS(SELECT 1 FROM game_item_house_interior_locations WHERE world_id=p_world))$q$,
   $q$   AND NOT EXISTS(SELECT 1 FROM game_world_reset_house_moves(p_world,p_target,NULL,NULL)))$q$),
  -- An unchanged target still publishes on a live World.
  ('game_world_reset_publish',
   $q$ IF p_target IS NULL OR p_revision IS NULL OR p_revision<1$q$,
   $q$ IF (e.target_digest,e.map_revision,e.server_digest,e.client_digest,e.frame_digest)
  IS DISTINCT FROM (p_target,p_map,p_server,p_client,p_frame) THEN
  LOCK TABLE game_house_base_decorations IN SHARE MODE;
  IF EXISTS(SELECT 1 FROM game_runtime_scope_assignments a JOIN game_durability_admission_runtime_guards g USING(scope_key)
   WHERE a.world_id=p_world AND a.scope_kind=1 AND g.ready) THEN
   RAISE EXCEPTION 'World cutover refused: a Channel of the World is ready' USING ERRCODE='23514';
  END IF;
  IF EXISTS(SELECT 1 FROM game_item_ground_locations WHERE world_id=p_world AND scope_kind=2) THEN
   RAISE EXCEPTION 'World cutover refused: an Instance of the World holds Ground items' USING ERRCODE='23514';
  END IF;
  -- Only the content that opened an activity returns its players, and the sweep of a retiring World ends no such session.
  IF EXISTS(SELECT 1 FROM game_durability_reconnect_sessions WHERE world_id=p_world AND session_state<>3
   AND runtime_scope_kind=2 AND runtime_scope_house_key IS NULL) THEN
   RAISE EXCEPTION 'World cutover refused: a Character is still in an Instance of the World' USING ERRCODE='23514';
  END IF;
 END IF;
 IF p_target IS NULL OR p_revision IS NULL OR p_revision<1$q$),
  ('game_world_reset_activate',
   $q$ RETURN 'NEW_EPOCH';$q$,
   $q$ IF e.target_digest<>p_target THEN
  PERFORM game_world_reset_carry_decorations(p_world,e.target_digest,p_target);
 END IF;
 RETURN 'NEW_EPOCH';$q$),
  ('game_house_base_decoration_state_guard',
   $q$ ELSE
  spec:=game_house_base_decay_spec(r.after_key);$q$,
   $q$ ELSIF r.event_kind=4 THEN
  IF NOT EXISTS(SELECT 1 FROM game_house_base_decorations s
   WHERE (s.world_id,s.house_key,s.bundle_digest,s.placement_key,s.definition_key)
     =(NEW.world_id,NEW.house_key,r.intent,NEW.placement_key,NEW.definition_key)
    AND s.bundle_digest<>NEW.bundle_digest AND s.decay_deadline_ms IS NOT DISTINCT FROM NEW.decay_deadline_ms)
  THEN RAISE EXCEPTION 'invalid House base decoration carry' USING ERRCODE='23514'; END IF;
 ELSE
  spec:=game_house_base_decay_spec(r.after_key);$q$),
  -- The area pools move with the epoch that this transaction activates.
  ('game_cyclopedia_pool_guard',
   $q$    OR NEW.bundle_digest<>OLD.bundle_digest OR NEW.catalogue_digest<>OLD.catalogue_digest THEN$q$,
   $q$    OR ((NEW.bundle_digest,NEW.catalogue_digest)<>(OLD.bundle_digest,OLD.catalogue_digest) AND (NEW.pool<>OLD.pool OR NOT EXISTS(
     SELECT 1 FROM game_world_reset_active a JOIN game_world_reset_epochs e USING(world_id,reset_epoch)
     WHERE a.world_id=NEW.world_id AND e.target_digest=NEW.bundle_digest AND e.xmin=pg_current_xact_id()::xid))) THEN$q$)
 ) AS patch(name,old,new) LOOP
  SELECT f.oid INTO STRICT installed FROM pg_proc f
   WHERE f.proname=p.name AND f.pronamespace=current_schema()::regnamespace;
  body:=pg_get_functiondef(installed);
  IF length(body)-length(replace(body,p.old,''))<>length(p.old) THEN
   RAISE EXCEPTION 'unexpected installed definition of %',p.name;
  END IF;
  EXECUTE replace(body,p.old,p.new);
 END LOOP;
END $$;

DO $$ DECLARE f TEXT; BEGIN
 FOREACH f IN ARRAY ARRAY[
  'game_world_reset_house_catalogue_immutable()',
  'game_world_reset_house_moves(uuid,bytea,jsonb,jsonb)',
  'game_world_reset_carry_decorations(uuid,bytea,bytea)'] LOOP
  EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',f,current_schema());
  EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',f);
 END LOOP;
END $$;

-- The node finishes a published reset with its own role. Only the schema owner
-- can publish one, and activation still needs that job, the caller's current
-- registration, a finished drain and empty Ground.
GRANT EXECUTE ON FUNCTION game_world_reset_activate(uuid,numeric,bytea,bytea,text,bytea,bytea,bytea,uuid,numeric)
 TO oteryn_game_runtime;
