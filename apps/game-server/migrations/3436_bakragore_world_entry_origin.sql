-- The origin retains the native entry activation frame. A published World
-- Channel has a separate placement frame, authenticated for this exact room
-- by the immutable scoped publication used by native entry.
CREATE OR REPLACE FUNCTION game_rotten_bak_phase_origin_guard() RETURNS TRIGGER LANGUAGE plpgsql AS $$ BEGIN
 IF TG_OP<>'INSERT' THEN RAISE EXCEPTION 'source phase origins are immutable' USING ERRCODE='23514'; END IF;
 IF NOT EXISTS(SELECT 1 FROM game_activity_handoff_groups g
 JOIN game_activity_runtime_entries e USING(handoff_id)
 JOIN game_activity_handoff_participants m ON m.handoff_id=g.handoff_id AND m.character_id=e.initiating_character_id
 JOIN game_content_activations a ON a.world_id=m.world_id AND a.channel_id=m.origin_channel_id
 AND a.activation_sequence=NEW.activation_sequence
 WHERE g.handoff_id=NEW.handoff_id AND g.activity_key='oteryn:boss.bakragore'
 AND g.state=2 AND g.xmin::text::bigint=txid_current()
 AND m.world_id=NEW.world_id AND m.origin_channel_id=NEW.source_channel_id
 AND m.source_ownership_generation=NEW.source_generation
 AND m.map_revision_digest=NEW.map_digest
 AND m.server_artifact_digest=NEW.server_digest
 AND a.server_artifact_digest=NEW.server_digest AND a.client_artifact_digest=NEW.client_digest
 AND a.frame_binding_digest=NEW.frame_digest
 AND (m.coordinate_frame_digest=NEW.frame_digest OR EXISTS(
     SELECT 1 FROM game_boss_room_publications p
     WHERE p.world_id=m.world_id AND p.boss_key=g.activity_key AND p.enabled
     AND p.content_revision=g.content_revision AND p.template_revision=g.template_revision
     AND p.origin_frame_digest=m.coordinate_frame_digest AND p.origin_map_digest=m.map_revision_digest
     AND p.server_artifact_digest=NEW.server_digest
     AND p.server_artifact_digest=e.destination_server_artifact_digest
     AND p.activation_frame_digest=e.destination_coordinate_frame_digest
     AND p.origin_frame_digest<>p.activation_frame_digest))
 AND NEW.reset_epoch=coalesce((SELECT reset_epoch FROM game_world_reset_active WHERE world_id=NEW.world_id),0)
 AND NOT EXISTS(SELECT 1 FROM game_content_activations later WHERE later.world_id=a.world_id
 AND later.channel_id=a.channel_id AND later.activation_sequence>a.activation_sequence))
 THEN RAISE EXCEPTION 'phase origin requires exact current admission provenance' USING ERRCODE='23514'; END IF;
 RETURN NEW;
END $$;
