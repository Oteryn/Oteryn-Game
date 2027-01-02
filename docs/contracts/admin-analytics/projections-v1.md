# Game admin analytics projection purposes

ADM-G8 consumes the Game-local projections registered under
`admin_analytics_projections` in the Game event foundation registry. Their
purpose is Game-admin analytics and aggregate operational diagnostics.
These projections derive from typed committed rows and spool events. The
canonical ANL audit envelopes keep their existing purpose, retention and
access policy.

| Projection | Stored dimensions and purpose |
| --- | --- |
| Activity spool | Session, death and level observations pair with World, Channel and producer scope. The worker removes operational actor and session identifiers and issues epoch-scoped actor IDs. Activity metrics disclose aggregate counts and elapsed durations. |
| Kills and loot | Kills per World, UTC day and creature, and dropped units per World, UTC day, creature and item, from the minute counts of the spool. The counts have no actor or session. Loot counts when it drops, so what nobody took is included. |
| Item custody flow | Signed quantity delta per World and canonical definition across live instances and virtual stash balances. Net deltas capture supply changes in the recorded custody scope. A move within that scope can produce cancelling rows. |
| Currency flow | World, source, direction and total gold units, from authoritative movement rows. Source, sink and transfer classifications remain distinct. |
| Market execution | World, canonical definition, quantity and execution unit price. An execution is keyed by settlement, including when two character history sides exist. |

The corpse and loot of an ordinary kill that nobody touches is never stored, so
the item custody flow does not see it. The loot counts do.

Durable projections begin when Game control enables prospective capture. The
producer's transaction commits each projected row with the source change.
The analytics writer can acknowledge exact committed rows. The analytics
reader sees aggregate results through the restricted rollup schema. The
analytics map and case holds are private. Production collection is subject
to the Game privacy and deployment approvals.

Session, death and level facts expire after 90 UTC days. An open session is
eligible for expiry when its last known observation is outside that window.
Economy facts expire after 400 UTC days. Active World/time holds suspend
expiry of matching raw facts, mappings needed by those facts, and matching
rollups. Placement and release record the authorizing actor, reason and
timestamps. After release ordinary expiry resumes. Minute and hour rollups
retain seven and 400 UTC days respectively. Daily rollups retain non-identity
aggregates. Source acknowledgements and ingest receipts retain replay
identifiers for deduplication. Re-link access and any investigation exports
require the separate audited procedures defined by ADM-01.
