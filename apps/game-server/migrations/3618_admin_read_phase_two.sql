-- Agent-local diagnostic alerts live beside the 0956 control-plane ledger.
-- Acknowledgement admission awaits the atomic ledger owner integration.
CREATE TABLE admin_diagnostic_alerts (
    alert_id uuid PRIMARY KEY,
    kind text NOT NULL CHECK (kind IN ('node_down','lag','disk','backup_age','error_spike')),
    opened_at timestamptz NOT NULL,
    world_id uuid NOT NULL,
    node_id uuid,
    acknowledged_at timestamptz
);
CREATE INDEX admin_diagnostic_alerts_world_page ON admin_diagnostic_alerts(world_id, alert_id);
REVOKE ALL ON admin_diagnostic_alerts FROM PUBLIC, oteryn_game_admin_agent, oteryn_game_admin_read;
GRANT SELECT ON admin_diagnostic_alerts TO oteryn_game_control;
CREATE VIEW admin_read.alerts WITH (security_barrier = true) AS
SELECT alert_id, kind, opened_at, world_id, node_id, acknowledged_at
FROM public.admin_diagnostic_alerts;
REVOKE ALL ON admin_read.alerts FROM PUBLIC;
GRANT SELECT ON admin_read.alerts TO oteryn_game_admin_read;

-- The agent can acknowledge diagnostic state, never create alerts or change scope.
GRANT SELECT ON admin_diagnostic_alerts TO oteryn_game_admin_agent;
GRANT UPDATE (acknowledged_at) ON admin_diagnostic_alerts TO oteryn_game_admin_agent;

-- Canonical production keys encode the pinned numeric item type. Unknown keys
-- remain NULL so callers declare incomplete typed coverage rather than invent ids.
CREATE VIEW admin_read.analytics_items WITH (security_barrier = true) AS
SELECT world_id, item_instance_id, definition_revision_ref, quantity,
       CASE WHEN definition_production_key ~ '^oteryn:item[.]tibia[.]i[0-9]{1,10}$'
                  AND substring(definition_production_key FROM 'i([0-9]+)$')::numeric <= 4294967295
            THEN substring(definition_production_key FROM 'i([0-9]+)$')::bigint END AS item_type_id,
       public.game_item_coin_worth(definition_production_key) AS coin_worth
FROM public.game_item_instances WHERE lifecycle=1;

CREATE VIEW admin_read.analytics_stash WITH (security_barrier = true) AS
SELECT world_id, quantity,
       CASE WHEN definition_key ~ '^oteryn:item[.]tibia[.]i[0-9]{1,10}$'
                  AND substring(definition_key FROM 'i([0-9]+)$')::numeric <= 4294967295
            THEN substring(definition_key FROM 'i([0-9]+)$')::bigint END AS item_type_id
FROM public.game_character_stash_balances WHERE quantity>0;

CREATE VIEW admin_read.analytics_gold_custody WITH (security_barrier = true) AS
SELECT world_id, quantity::numeric * coin_worth AS gold FROM admin_read.analytics_items WHERE coin_worth IS NOT NULL
UNION ALL SELECT world_id, balance::numeric FROM public.game_account_bank_balances
UNION ALL SELECT world_id, escrow_gold::numeric + held_credit_gold FROM public.game_market_offers
UNION ALL SELECT world_id, held_gold::numeric FROM public.game_coin_market_offers WHERE held_gold > 0
UNION ALL SELECT world_id, held_gold::numeric FROM public.game_coin_operations WHERE held_gold > 0
UNION ALL SELECT g.world_id, b.balance::numeric FROM public.game_guild_bank_balances b JOIN public.game_guilds g USING(guild_id)
UNION ALL SELECT c.world_id, c.amount::numeric FROM public.game_guild_disband_claims c JOIN public.game_guilds g USING(guild_id);

-- Both Character history sides, including automatic matches, share one receipt.
CREATE VIEW admin_read.analytics_market WITH (security_barrier = true) AS
SELECT DISTINCT ON (s.transaction_id) s.transaction_id, o.world_id, h.amount::numeric AS quantity,
       h.price::numeric AS price, h.occurred_at_us,
       CASE WHEN o.definition_key ~ '^oteryn:item[.]tibia[.]i[0-9]{1,10}$'
                  AND substring(o.definition_key FROM 'i([0-9]+)$')::numeric <= 4294967295
            THEN substring(o.definition_key FROM 'i([0-9]+)$')::bigint END AS item_type_id
FROM public.game_market_settlements s
JOIN public.game_market_history h USING(transaction_id)
JOIN public.game_market_offers o ON o.offer_id=h.offer_id AND o.world_id=s.world_id
WHERE s.kind IN (2,5)
ORDER BY s.transaction_id, h.character_id;

CREATE VIEW admin_read.analytics_npc WITH (security_barrier = true) AS
SELECT world_id, npc_key, side, item_units::numeric AS quantity, total_gold_units::numeric AS gold,
       occurred_at,
       CASE WHEN item_definition_production_key ~ '^oteryn:item[.]tibia[.]i[0-9]{1,10}$'
                  AND substring(item_definition_production_key FROM 'i([0-9]+)$')::numeric <= 4294967295
            THEN substring(item_definition_production_key FROM 'i([0-9]+)$')::bigint END AS item_type_id
FROM public.game_npc_trades WHERE side IN (1, 2);

-- Explicit valuation scope: equipment, backpack, depot, inbox, their descendants,
-- and Account/World bank assigned once to the lowest visible Character UUID.
CREATE VIEW admin_read.analytics_wealth WITH (security_barrier = true) AS
WITH RECURSIVE owned(character_id,world_id,item_instance_id) AS (
    SELECT character_id,world_id,item_instance_id FROM admin_read.equipment_slots
    UNION SELECT character_id,world_id,item_instance_id FROM admin_read.container_slots
    UNION SELECT character_id,world_id,item_instance_id FROM admin_read.container_entries
    UNION SELECT character_id,world_id,item_instance_id FROM admin_read.depot_locations
    UNION SELECT character_id,world_id,item_instance_id FROM admin_read.inbox_locations
), tree(character_id,world_id,item_instance_id) AS (
    SELECT * FROM owned
    UNION
    SELECT t.character_id,t.world_id,n.item_instance_id FROM tree t
    JOIN admin_read.nested_entries n ON n.world_id=t.world_id AND n.parent_item_instance_id=t.item_instance_id
), holdings AS (
    SELECT t.character_id,t.world_id,sum(i.quantity::numeric*i.coin_worth) AS gold
    FROM tree t JOIN admin_read.analytics_items i USING(world_id,item_instance_id)
    WHERE i.coin_worth IS NOT NULL GROUP BY t.character_id,t.world_id
), representatives AS (
    SELECT DISTINCT ON (account_id,world_id) account_id,world_id,character_id
    FROM admin_read.character_roots ORDER BY account_id,world_id,character_id
)
SELECT r.character_id,r.world_id,coalesce(h.gold,0)+CASE WHEN p.character_id=r.character_id THEN coalesce(b.balance,0) ELSE 0 END AS gold
FROM admin_read.character_roots r
LEFT JOIN holdings h USING(character_id,world_id)
LEFT JOIN representatives p USING(account_id,world_id)
LEFT JOIN public.game_account_bank_balances b USING(account_id,world_id);

REVOKE ALL ON admin_read.analytics_items, admin_read.analytics_stash,
    admin_read.analytics_gold_custody, admin_read.analytics_market,
    admin_read.analytics_npc, admin_read.analytics_wealth FROM PUBLIC;
GRANT SELECT ON admin_read.analytics_items, admin_read.analytics_stash,
    admin_read.analytics_gold_custody, admin_read.analytics_market,
    admin_read.analytics_npc, admin_read.analytics_wealth TO oteryn_game_admin_read;
