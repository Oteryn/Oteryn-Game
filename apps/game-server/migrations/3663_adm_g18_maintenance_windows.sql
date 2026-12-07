-- Game control appoints database-wide maintenance windows. The migration
-- owner checks the current row, while this receipt keeps the window valid
-- through the same commit as the schema effects.
CREATE TABLE admin_g18_maintenance_windows (
    window_id text PRIMARY KEY CHECK (window_id ~ '^[A-Za-z0-9_-]{1,128}$'),
    database_id text NOT NULL CHECK (database_id ~ '^[A-Za-z0-9_-]{1,128}$'),
    opens_at timestamptz NOT NULL,
    closes_at timestamptz NOT NULL CHECK (closes_at > opens_at)
);

CREATE TABLE admin_g18_migration_window_receipts (
    operation_id uuid PRIMARY KEY,
    window_id text NOT NULL REFERENCES admin_g18_maintenance_windows(window_id),
    closes_at timestamptz NOT NULL
);
CREATE INDEX admin_g18_migration_window_receipts_window
    ON admin_g18_migration_window_receipts(window_id);

CREATE FUNCTION game_admin_g18_migration_window_at_commit() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public AS $$
BEGIN
    IF clock_timestamp() >= NEW.closes_at THEN
        RAISE EXCEPTION 'ADM-G18 maintenance window expired'
            USING ERRCODE = 'AD001';
    END IF;
    RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER game_admin_g18_migration_window_at_commit
    AFTER INSERT ON admin_g18_migration_window_receipts
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION game_admin_g18_migration_window_at_commit();

REVOKE ALL ON admin_g18_maintenance_windows, admin_g18_migration_window_receipts FROM PUBLIC;
REVOKE ALL ON FUNCTION game_admin_g18_migration_window_at_commit() FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON admin_g18_maintenance_windows TO oteryn_game_control;
GRANT SELECT ON admin_g18_migration_window_receipts TO oteryn_game_control;
