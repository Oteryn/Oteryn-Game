-- The offline placement executor uses the Game control credential.
GRANT EXECUTE ON FUNCTION game_admin_lock_effect_attempt(jsonb,text),
    game_character_lock_placement_policy(numeric,text),
    game_character_placement_has_closed_attempt(uuid,text)
    TO oteryn_game_control;
GRANT INSERT (operation_id,reservation_ref,old_revision,new_revision)
    ON game_character_placement_commits TO oteryn_game_control;
GRANT INSERT ON game_character_channel_transfers, game_character_pending_channel_placements,
    game_character_world_transfers TO oteryn_game_control;
GRANT UPDATE (world_id,character_revision) ON game_character_roots TO oteryn_game_control;

-- The shared portfolio and recovery fences take row locks as the control role.
GRANT UPDATE (account_id) ON game_character_account_guards TO oteryn_game_control;
GRANT UPDATE (reconciled_at) ON game_character_recovery_admissions TO oteryn_game_control;

-- Preview and execution authorize, journal and retain the exact CLI delivery.
GRANT EXECUTE ON FUNCTION game_admin_authorize_effect(jsonb,jsonb,boolean),
    game_admin_store_effect_preview(jsonb,text,jsonb),
    game_admin_record_effect_attempt(jsonb,text,jsonb),
    game_admin_session_assignment_key(uuid,uuid,text,uuid),
    game_runtime_scope_assignment_observation_valid(bytea) TO oteryn_game_control;
GRANT INSERT (ledger_id,request_id,admin_operation_id,operation,operation_version,params_digest,
    canonical_request,signer_key_id,admin_id,risk_class,target,status,effects,started_at,finished_at,
    agent_id) ON admin_command_ledger TO oteryn_game_control;
GRANT INSERT (operation_id,request_id,binding,receipt) ON admin_node_receipts TO oteryn_game_control;

-- Root updates evaluate the name expressions and the deferred progression checks.
GRANT EXECUTE ON FUNCTION game_character_is_name(text), game_character_name_key(text),
    game_character_wheel_consistency(uuid) TO oteryn_game_control;
GRANT UPDATE (character_revision) ON game_character_progression_state TO oteryn_game_control;
GRANT SELECT ON game_character_hazard_revision_chain_rotten_blood_arena,
    game_character_hazard_revision_chain_rotten_blood, game_character_hazard_revision_chain_soul_war,
    game_character_hazard_revision_chain_primal, game_character_hazard_revision_chain,
    game_character_atelier_revision_chain TO oteryn_game_control;
GRANT SELECT (character_id,original_character_revision,committed_character_revision,level_before,
    level_after,experience_before,experience_after,profile_revision,ruleset_revision,content_revision,
    simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision)
    ON game_character_atelier_receipts, game_character_hazard_receipts, game_character_prey_receipts,
    game_character_primal_hazard_receipts, game_character_rotten_blood_receipts,
    game_character_soul_war_receipts TO oteryn_game_control;

-- World placement reads transfer obligations and the admission and native-source fences.
GRANT SELECT (character_id) ON game_character_pending_arrivals, game_character_prey_expansions
    TO oteryn_game_control;
GRANT SELECT (character_id,slot_account_id,purchase_id) ON game_prey_expansion_purchases
    TO oteryn_game_control;
GRANT SELECT (character_id,session_state) ON game_durability_reconnect_sessions TO oteryn_game_control;
GRANT SELECT (account_id,presence_character_id) ON game_durability_admission_account_guards
    TO oteryn_game_control;
-- Rebinding an existing Character uses the admission store's whole-row read and upsert.
GRANT SELECT, INSERT, UPDATE ON game_durability_admission_character_guards TO oteryn_game_control;
GRANT SELECT (registration_id,source_authority), UPDATE (registration_id)
    ON game_durability_native_source_registration TO oteryn_game_control;
GRANT SELECT (registration_id,source_authority,floor_subject,operation,source_revision,
    decision_identity,observed_at,semantic_facts), UPDATE (registration_id)
    ON game_durability_native_source_floors TO oteryn_game_control;

-- The offline executor resolves terminal refusals against the exact registered delivery.
GRANT SELECT ON admin_effect_attempts TO oteryn_game_runtime;
GRANT EXECUTE ON FUNCTION game_admin_reconcile_local_effect(jsonb,text,bigint,text)
    TO oteryn_game_control, oteryn_game_runtime;
