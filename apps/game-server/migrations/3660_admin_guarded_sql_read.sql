-- ADM-G15: the guarded console endpoint only sees this projection.
DO $$
BEGIN
    IF NOT EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'oteryn_game_admin_sql_read') THEN
        BEGIN
            CREATE ROLE oteryn_game_admin_sql_read NOLOGIN NOINHERIT;
        EXCEPTION WHEN duplicate_object OR unique_violation THEN
            -- Roles are cluster-wide and another Game database may be migrating.
            NULL;
        END;
    END IF;

    IF EXISTS (
        SELECT 1 FROM pg_catalog.pg_roles
        WHERE rolname = 'oteryn_game_admin_sql_read'
          AND (rolcanlogin OR rolinherit OR rolsuper OR rolbypassrls OR rolcreaterole
               OR rolcreatedb OR rolreplication)
    ) OR EXISTS (
        SELECT 1 FROM pg_catalog.pg_auth_members m
        JOIN pg_catalog.pg_roles member ON member.oid = m.member
        JOIN pg_catalog.pg_roles target ON target.oid = m.roleid
        WHERE member.rolname = 'oteryn_game_admin_sql_read'
           OR (target.rolname = 'oteryn_game_admin_sql_read' AND NOT (
                (member.rolname = 'oteryn_game_admin_read'
                 AND NOT m.inherit_option AND NOT m.admin_option AND m.set_option)
                OR (member.rolname = current_user AND NOT m.inherit_option AND NOT m.set_option)
           ))
    ) OR EXISTS (
        WITH reader AS (
            SELECT oid FROM pg_catalog.pg_roles WHERE rolname = 'oteryn_game_admin_sql_read'
        ), expected AS (
            SELECT 'pg_catalog.pg_namespace'::regclass AS classid, oid, nspacl AS acl,
                   'USAGE'::text AS privilege_type
            FROM pg_catalog.pg_namespace WHERE nspname = 'admin_read'
            UNION ALL
            SELECT 'pg_catalog.pg_class'::regclass, oid, relacl, 'SELECT'
            FROM pg_catalog.pg_class WHERE oid = pg_catalog.to_regclass('admin_read.sql_characters')
        )
        SELECT 1 FROM pg_catalog.pg_shdepend d, reader r
        WHERE d.refobjid = r.oid AND d.refclassid = 'pg_catalog.pg_authid'::regclass
          AND d.dbid IN (0, (SELECT oid FROM pg_catalog.pg_database WHERE datname = current_database()))
          AND NOT (d.deptype = 'a' AND d.objsubid = 0 AND EXISTS (
              SELECT 1 FROM expected e WHERE e.classid = d.classid AND e.oid = d.objid
          ))
        UNION ALL
        SELECT 1 FROM expected e CROSS JOIN LATERAL pg_catalog.aclexplode(e.acl) a, reader r
        WHERE a.grantor = r.oid
           OR (a.grantee = r.oid AND (a.is_grantable OR a.privilege_type <> e.privilege_type))
    ) THEN
        RAISE EXCEPTION 'pre-existing Game SQL read role exceeds its allowed privileges'
            USING ERRCODE = '42501';
    END IF;
END $$;

CREATE OR REPLACE VIEW admin_read.sql_characters WITH (security_barrier = true) AS
SELECT r.world_id, r.character_id, r.name, p.level
FROM admin_read.character_roots r
LEFT JOIN admin_read.character_progression p USING (character_id);

REVOKE ALL ON admin_read.sql_characters FROM PUBLIC;
GRANT USAGE ON SCHEMA admin_read TO oteryn_game_admin_sql_read;
GRANT SELECT ON admin_read.sql_characters TO oteryn_game_admin_sql_read;
GRANT oteryn_game_admin_sql_read TO oteryn_game_admin_read WITH INHERIT FALSE, SET TRUE;
