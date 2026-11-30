-- GOLD-FEE-ACT-2, type-2 audit activation decision §1.1, §1.2 and §1.6.
-- Rollout order: deploy V2-capable (GOLD-FEE-ACT-1 or later) code to every node
-- first and verify no older node is running. Then apply this migration.
-- SQLx wraps these statements in one transaction. The exclusive fence waits for
-- V1 writers before inserting the activation row and releases at commit.
SET LOCAL lock_timeout = '5s';
SELECT pg_advisory_xact_lock(5716249083224801603);

INSERT INTO game_type2_audit_activation (id, activated_at)
VALUES (1, now())
ON CONFLICT (id) DO NOTHING;
