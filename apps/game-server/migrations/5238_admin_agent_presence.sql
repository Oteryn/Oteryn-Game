-- ADM-01 admin.agent.list: each agent records its own accepted heartbeat, so that
-- one agent can list the agents that serve the same Worlds.
CREATE TABLE public.admin_agent_presence (
    agent_id text PRIMARY KEY CHECK (octet_length(agent_id) BETWEEN 1 AND 128),
    owner_epoch bigint NOT NULL CHECK (owner_epoch >= 0),
    build_revision text NOT NULL,
    catalog_digest text NOT NULL,
    worlds text[] NOT NULL,
    last_heartbeat timestamptz NOT NULL
);
REVOKE ALL ON public.admin_agent_presence FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON public.admin_agent_presence TO oteryn_game_admin_agent;

CREATE VIEW admin_read.agent_presence WITH (security_barrier = true) AS
SELECT agent_id, build_revision, catalog_digest, worlds, last_heartbeat
  FROM public.admin_agent_presence;
REVOKE ALL ON admin_read.agent_presence FROM PUBLIC;
GRANT SELECT ON admin_read.agent_presence TO oteryn_game_admin_read;
