-- A source death witness replaces the exclusive principal only for its selected
-- Bakragore child. The immutable MINT guard already proves the witness at creation.
CREATE FUNCTION game_bakragore_corpse_loot_proven(p_corpse UUID, p_child UUID)
RETURNS BOOLEAN LANGUAGE sql STABLE STRICT AS $proof$
    SELECT EXISTS (
        SELECT 1
          FROM game_source_corpse_mints w
          JOIN game_item_mint_receipts body ON body.transaction_id=w.transaction_id
          JOIN game_item_mint_receipts child ON child.item_instance_id=p_child
         WHERE w.item_instance_id=p_corpse AND body.item_instance_id=p_corpse
           AND body.loot_purpose_key='CORPSE_MATERIALIZATION' AND body.draw_ordinal=0
           AND body.corpse_top_damage_character_id IS NULL AND body.materialized_at IS NOT NULL
           AND w.created_xact_id=body.created_xact_id AND child.created_xact_id=body.created_xact_id
           AND child.destination_parent_item_instance_id=p_corpse AND child.destination_ordinal=1
           AND child.loot_table_family='Loot' AND child.loot_table_production_key='oteryn:loot.creature.bakragore'
           AND child.loot_table_revision_ref='definition-r1' AND child.draw_ordinal=0
           AND (child.death_world_id,child.death_scope_key,child.death_scope_ownership_generation,
                child.death_actor_local_id,child.death_actor_local_generation)
               = (body.death_world_id,body.death_scope_key,body.death_scope_ownership_generation,
                  body.death_actor_local_id,body.death_actor_local_generation)
           AND convert_from(w.proof,'UTF8')::jsonb->>'creature_key'='oteryn:creature.bakragore'
           AND child.loot_purpose_key='oteryn:item.tibia.i' ||
               (convert_from(w.proof,'UTF8')::jsonb#>>'{bakragore_loot,source_item}')
    )
$proof$;

REVOKE ALL ON FUNCTION game_bakragore_corpse_loot_proven(UUID, UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_bakragore_corpse_loot_proven(UUID, UUID) TO oteryn_game_runtime;

DO $migration$
DECLARE
    body TEXT;
    old_transfer CONSTANT TEXT := $old$OR corpse_top IS NULL OR corpse_materialized IS NULL$old$;
    new_transfer CONSTANT TEXT := $new$OR corpse_materialized IS NULL
           OR (corpse_top IS NULL AND NOT game_bakragore_corpse_loot_proven(
                corpse_ev.parent_item_instance_id, NEW.source_item_instance_id))$new$;
    old_window CONSTANT TEXT := $old$IF NEW.character_id IS DISTINCT FROM corpse_top$old$;
    new_window CONSTANT TEXT := $new$IF corpse_top IS NOT NULL AND NEW.character_id IS DISTINCT FROM corpse_top$new$;
    old_corpse_scope CONSTANT TEXT := 'corpse_ev.channel_id = v.channel_id';
    new_corpse_scope CONSTANT TEXT :=
        '(corpse_ev.scope_kind,corpse_ev.channel_id,corpse_ev.instance_id) IS NOT DISTINCT FROM (v.scope_kind,v.channel_id,v.instance_id)';
    old_quick_scope CONSTANT TEXT := 'cg.channel_id=r.channel_id';
    new_quick_scope CONSTANT TEXT :=
        '(cg.scope_kind,cg.channel_id,cg.instance_id) IS NOT DISTINCT FROM (r.scope_kind,r.channel_id,r.instance_id)';
    old_quick CONSTANT TEXT := $old$(floor(extract(epoch FROM clock_timestamp())*1000)::bigint >= cr.materialized_at + 10000
                OR cr.corpse_top_damage_character_id=r.character_id
                OR EXISTS(SELECT 1 FROM game_party_members a JOIN game_party_members b USING(party_id)
                    WHERE a.character_id=cr.corpse_top_damage_character_id AND b.character_id=r.character_id))$old$;
    new_quick CONSTANT TEXT := $new$(CASE WHEN cr.corpse_top_damage_character_id IS NULL THEN
                  game_bakragore_corpse_loot_proven(cr.item_instance_id, NEW.item_instance_id)
                ELSE r.scope_kind=1 AND $new$ || old_quick || $new$ END)$new$;
BEGIN
    EXECUTE format('ALTER FUNCTION game_bakragore_corpse_loot_proven(uuid,uuid) SET search_path = pg_catalog,%I,pg_temp', current_schema());

    body := pg_get_functiondef('game_item_transfer_consistency_guard()'::regprocedure);
    IF strpos(body,old_transfer)=0 OR strpos(body,old_window)=0 OR strpos(body,old_corpse_scope)=0 THEN
        RAISE EXCEPTION 'missing corpse TRANSFER rights guard';
    END IF;
    body := replace(body,old_corpse_scope,new_corpse_scope);
    EXECUTE replace(replace(body,old_transfer,new_transfer),old_window,new_window);

    body := pg_get_functiondef('game_item_loop_line_admit()'::regprocedure);
    IF strpos(body,old_quick)=0 OR strpos(body,old_quick_scope)=0 THEN
        RAISE EXCEPTION 'missing quick loot rights guard';
    END IF;
    EXECUTE replace(replace(body,old_quick_scope,new_quick_scope),old_quick,new_quick);
END
$migration$;
