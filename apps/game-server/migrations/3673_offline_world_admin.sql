-- ADM-02 offline emergency authority. Provision membership only for the
-- authenticated control login used by the root ops CLI.
DO $$
DECLARE
    group_oid oid;
    allowed record;
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'oteryn_game_offline_admin') THEN
        BEGIN
            CREATE ROLE oteryn_game_offline_admin NOLOGIN NOINHERIT;
        EXCEPTION WHEN duplicate_object OR unique_violation THEN
            NULL;
        END;
    END IF;
    SELECT oid INTO STRICT group_oid FROM pg_roles
    WHERE rolname = 'oteryn_game_offline_admin'
      AND NOT (rolcanlogin OR rolinherit OR rolsuper OR rolbypassrls OR rolcreaterole
               OR rolcreatedb OR rolreplication);
    IF EXISTS (SELECT 1 FROM pg_auth_members WHERE member = group_oid) THEN
        RAISE EXCEPTION 'offline admin group is a member of another role' USING ERRCODE = '42501';
    END IF;
    -- The emergency role has only the privileges exercised by the existing
    -- position, terminal lifecycle, enforcement and ADM receipt writers.
    CREATE TEMP TABLE offline_admin_grants ON COMMIT DROP AS
        SELECT object_name, attribute_name, object_kind, privileges,
               CASE WHEN object_kind='FUNCTION' THEN 'pg_proc'::regclass ELSE 'pg_class'::regclass END AS classid,
               CASE WHEN object_kind='FUNCTION' THEN object_name::regprocedure::oid ELSE object_name::regclass::oid END AS objid,
               COALESCE(attnum, 0) AS objsubid
        FROM (VALUES
            ('admin_command_claims', NULL, 'TABLE', 'INSERT'),
            ('admin_command_ledger', NULL, 'TABLE', 'INSERT'),
            ('admin_node_receipts', NULL, 'TABLE', 'INSERT'),
            ('admin_world_admission', NULL, 'TABLE', 'INSERT, UPDATE'),
            ('game_activity_handoff_groups', NULL, 'TABLE', 'SELECT'),
            ('game_activity_handoff_participants', NULL, 'TABLE', 'SELECT'),
            ('game_activity_runtime_entries', NULL, 'TABLE', 'SELECT'),
            ('game_activity_runtime_placements', NULL, 'TABLE', 'SELECT'),
            ('game_activity_runtime_returns', NULL, 'TABLE', 'SELECT'),
            ('game_character_last_positions', NULL, 'TABLE', 'INSERT, UPDATE'),
            ('game_character_pending_arrivals', NULL, 'TABLE', 'SELECT'),
            ('game_character_pending_respawns', NULL, 'TABLE', 'SELECT'),
            ('game_character_tutorial', NULL, 'TABLE', 'SELECT'),
            ('game_durability_admission_account_guards', NULL, 'TABLE', 'SELECT, INSERT, UPDATE'),
            ('game_durability_admission_character_guards', NULL, 'TABLE', 'SELECT, INSERT, UPDATE'),
            ('game_durability_admission_lifecycle_receipts', NULL, 'TABLE', 'INSERT'),
            ('game_durability_fresh_admission_receipts', NULL, 'TABLE', 'SELECT'),
            ('game_durability_reconnect_attempts', NULL, 'TABLE', 'SELECT'),
            ('game_durability_reconnect_sessions', NULL, 'TABLE', 'SELECT'),
            ('game_durability_session_use_ledgers', NULL, 'TABLE', 'SELECT'),
            ('game_durability_session_use_memberships', NULL, 'TABLE', 'SELECT'),
            ('game_durability_transport_ref_reservations', NULL, 'TABLE', 'SELECT'),
            ('game_journal_export_settings', NULL, 'TABLE', 'SELECT'),
            ('game_parties', NULL, 'TABLE', 'UPDATE, DELETE'),
            ('game_party_members', NULL, 'TABLE', 'UPDATE, DELETE'),
            ('game_party_membership_notices', NULL, 'TABLE', 'SELECT, INSERT, UPDATE'),
            ('game_platform_enforcement_configuration', NULL, 'TABLE', 'SELECT'),
            ('game_platform_enforcement_conflicts', NULL, 'TABLE', 'INSERT'),
            ('game_platform_enforcement_receipts', NULL, 'TABLE', 'SELECT, INSERT, UPDATE'),
            ('game_platform_enforcement_result_outbox', NULL, 'TABLE', 'INSERT'),
            ('game_platform_enforcement_result_outbox_delivery_position_seq', NULL, 'SEQUENCE', 'USAGE'),
            ('game_platform_enforcement_streams', NULL, 'TABLE', 'SELECT, INSERT, UPDATE'),
            ('game_svargrond_pit_leases', NULL, 'TABLE', 'SELECT, DELETE'),
            ('game_character_recovery_admissions', 'reconciled_at', 'COLUMN', 'UPDATE'),
            ('game_character_roots', 'character_id', 'COLUMN', 'UPDATE'),
            ('game_durability_reconnect_attempts', 'state', 'COLUMN', 'UPDATE'),
            ('game_durability_reconnect_sessions', 'session_state', 'COLUMN', 'UPDATE'),
            ('game_durability_reconnect_sessions', 'current_transport_ref', 'COLUMN', 'UPDATE'),
            ('game_durability_reconnect_sessions', 'prepared_attempt_ref', 'COLUMN', 'UPDATE'),
            ('game_durability_reconnect_sessions', 'boss_achievement_explicit_logout', 'COLUMN', 'UPDATE'),
            ('game_activity_session_origin_valid(uuid,uuid)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_admin_enforcement_fence(uuid,bigint,uuid,uuid)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_admin_enforcement_generation()', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_admin_enforcement_target(uuid,uuid,uuid[],boolean)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_enqueue_party_membership_notice(uuid,uuid,smallint)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_party_remove_with_succession(uuid,uuid)', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_platform_enforcement_now_ms()', NULL, 'FUNCTION', 'EXECUTE'),
            ('game_security_session_revoked(uuid)', NULL, 'FUNCTION', 'EXECUTE')
        ) AS grants(object_name, attribute_name, object_kind, privileges)
        LEFT JOIN pg_attribute ON attrelid=to_regclass(CASE WHEN object_kind <> 'FUNCTION' THEN object_name END)
                              AND attname=attribute_name AND NOT attisdropped;
    IF EXISTS (
        SELECT 1 FROM pg_shdepend s
        WHERE s.refclassid = 'pg_authid'::regclass AND s.refobjid = group_oid
          AND s.dbid IN (0, (SELECT oid FROM pg_database WHERE datname = current_database()))
          AND NOT (s.deptype = 'a' AND EXISTS (SELECT 1 FROM offline_admin_grants a
                     WHERE (a.classid, a.objid, a.objsubid) = (s.classid, s.objid, s.objsubid)))
        UNION ALL
        SELECT 1 FROM offline_admin_grants g
        LEFT JOIN pg_class c ON g.classid='pg_class'::regclass AND c.oid=g.objid AND g.objsubid=0
        LEFT JOIN pg_attribute t ON g.classid='pg_class'::regclass AND t.attrelid=g.objid AND t.attnum=g.objsubid
        LEFT JOIN pg_proc p ON g.classid='pg_proc'::regclass AND p.oid=g.objid
        CROSS JOIN LATERAL aclexplode(COALESCE(c.relacl,t.attacl,p.proacl)) a
        WHERE a.grantor = group_oid OR (a.grantee = group_oid AND
              (a.is_grantable OR a.privilege_type <> ALL (string_to_array(g.privileges, ', '))))
    ) THEN
        RAISE EXCEPTION 'offline admin group has an unexpected privilege' USING ERRCODE = '42501';
    END IF;
    FOR allowed IN SELECT * FROM offline_admin_grants LOOP
        IF allowed.object_kind = 'COLUMN' THEN
            EXECUTE format('GRANT %s (%I) ON TABLE %I TO oteryn_game_offline_admin',
                           allowed.privileges, allowed.attribute_name, allowed.object_name);
        ELSE
            EXECUTE format('GRANT %s ON %s %s TO oteryn_game_offline_admin',
                           allowed.privileges, allowed.object_kind, allowed.object_name);
        END IF;
    END LOOP;
END $$;

CREATE INDEX IF NOT EXISTS game_runtime_scope_assignments_world_idx ON game_runtime_scope_assignments (world_id);
