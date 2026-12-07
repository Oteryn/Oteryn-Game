-- ADM-02 offline emergency authority. Provision membership only for the
-- authenticated control login used by the root ops CLI.
DO $$
DECLARE
    group_oid oid;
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
    IF EXISTS (
        WITH expected(relation, privilege) AS (
            VALUES ('admin_command_ledger'::regclass::oid, 'INSERT'),
                   ('admin_node_receipts'::regclass::oid, 'INSERT'),
                   ('admin_world_admission'::regclass::oid, 'INSERT'),
                   ('admin_world_admission'::regclass::oid, 'UPDATE')
        )
        SELECT 1 FROM pg_shdepend
        WHERE refclassid = 'pg_authid'::regclass AND refobjid = group_oid
          AND dbid IN (0, (SELECT oid FROM pg_database WHERE datname = current_database()))
          AND NOT (deptype = 'a' AND classid = 'pg_class'::regclass AND objsubid = 0
                   AND EXISTS (SELECT 1 FROM expected WHERE relation = objid))
        UNION ALL
        SELECT 1 FROM pg_class c
        CROSS JOIN LATERAL aclexplode(c.relacl) a
        WHERE c.oid IN (SELECT relation FROM expected)
          AND (a.grantor = group_oid OR (a.grantee = group_oid AND
              (a.is_grantable OR NOT EXISTS (SELECT 1 FROM expected
                  WHERE relation = c.oid AND privilege = a.privilege_type))))
    ) THEN
        RAISE EXCEPTION 'offline admin group has an unexpected privilege' USING ERRCODE = '42501';
    END IF;
END $$;

GRANT INSERT ON admin_command_ledger, admin_node_receipts TO oteryn_game_offline_admin;
GRANT INSERT, UPDATE ON admin_world_admission TO oteryn_game_offline_admin;

CREATE INDEX IF NOT EXISTS game_runtime_scope_assignments_world_idx ON game_runtime_scope_assignments (world_id);
