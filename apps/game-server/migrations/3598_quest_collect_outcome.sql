-- Preserve which receipts existed at this schema boundary. PostgreSQL keeps
-- the original fast default for existing rows after the insert default changes.
ALTER TABLE game_item_transfer_receipts
  ADD COLUMN pre_collect_outcome boolean NOT NULL DEFAULT true;
ALTER TABLE game_item_transfer_receipts
  ALTER COLUMN pre_collect_outcome SET DEFAULT false;
ALTER TABLE game_item_loop_move_receipts
  ADD COLUMN pre_collect_outcome boolean NOT NULL DEFAULT true;
ALTER TABLE game_item_loop_move_receipts
  ALTER COLUMN pre_collect_outcome SET DEFAULT false;

CREATE TABLE game_quest_collect_outcome (
  character_id uuid NOT NULL,
  game_session_id uuid NOT NULL,
  command_id numeric(20,0) NOT NULL,
  transition_key text NOT NULL CHECK (transition_key LIKE 'oteryn:quest-collection/%'),
  source smallint NOT NULL CHECK (source IN (1,2,3)),
  definition_identity bytea NOT NULL CHECK (octet_length(definition_identity) = 32),
  origin_world_id uuid,
  origin_reset_epoch numeric(20,0),
  state smallint NOT NULL DEFAULT 1 CHECK (state IN (1,2,3)),
  reason text CHECK ((state = 3) = (reason IS NOT NULL)),
  decided_at timestamptz NOT NULL DEFAULT now(),
  settled_at timestamptz CHECK ((state = 1) = (settled_at IS NULL)),
  PRIMARY KEY (character_id, game_session_id, command_id, transition_key)
);
CREATE INDEX game_quest_collect_outcome_owed
  ON game_quest_collect_outcome(character_id, decided_at) WHERE state = 1;
REVOKE ALL ON game_quest_collect_outcome FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_quest_collect_outcome TO oteryn_game_runtime;
GRANT SELECT ON game_quest_collect_outcome TO oteryn_game_control;
