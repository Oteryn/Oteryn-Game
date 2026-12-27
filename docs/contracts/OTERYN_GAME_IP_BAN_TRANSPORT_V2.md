# Game IP ban transport v2 (`oteryn.enforcement.ip-ban.v2`)

Platform decides an IP ban, Game applies it to admission. The wire is Platform's amendment of
2026-11-29 to `OTERYN_GAME_ENFORCEMENT_TRANSPORT_V1.md`; v1 (mute, jail) does not change. Part A's
encoding, bounds, error classes and field order hold except where the types in
`crates/gameplay/durability/src/durability/platform_streams/ip_ban_wire.rs` differ. The fixtures in
`fixtures/game-ip-ban-wire-v2/` are synthetic (documentation address ranges) and are replaced by
Platform's own evidence A1-A4 when it is delivered.

## Turning it on

Off by default in three places, and all three must be set:

1. The node: `OTERYN_PLATFORM_IP_BAN_ENABLED=true` and two client certificates of their own,
   `OTERYN_PLATFORM_IP_BAN_READER_CLIENT_IDENTITY_PEM` and
   `OTERYN_PLATFORM_IP_BAN_RESULTS_CLIENT_IDENTITY_PEM`. A missing one fails the start.
2. The database: `UPDATE game_platform_ip_ban_configuration SET enabled=true,
   supported_policy_revision=<n>, clock_uncertainty_ms=<n>`. The last value is the proven bound
   between the clocks of the database and of Platform (0-5000, default 1000).
3. The network: players must connect to the node directly.

**Never enable it behind a proxy, a tunnel or a load balancer.** The only evidence is the peer
address of the accepted TCP socket. Forwarding headers and client statements are never read, so
behind a proxy all players share one address and one ban closes the World.

## Admission

Every bootstrap, resume, and recovery of a House or Activity transfer asks twice: once early, and
again inside the transaction that commits it (`game_ip_ban_admits`). The answer is yes only when

- the connection has a trusted peer address;
- the projection is proven complete by a checkpoint of the current recovery generation;
- that checkpoint is at most 30 seconds old, with the clock bound added; and
- no active ban names the address. A ban starts early and ends late by the clock bound.

Otherwise the client gets the ordinary silent refusal, never the reason. When Platform cannot be
reached for 30 seconds, nobody can log in or resume until it answers again; players inside go on
playing. A ban never ends a running session, and a refused resume leaves the session resumable from
another address until its normal grace ends. Observers of a cast are not admissions.

One host is one address: IPv4-mapped IPv6 is folded into IPv4, and IPv6 is matched exactly, without
prefixes.

## The journal

The node polls every 5 seconds from `v2:<epoch>:<position>`. The cursor and the checkpoint move only
after every command of the page has a durable receipt. A page that contradicts the stored journal
(shorter, a gap, another epoch) withdraws the proof at once.

A new epoch means that Platform was restored. After the restore review an operator lets Game read
the new journal from its start:

```sql
UPDATE game_platform_ip_ban_state SET stream_position=0, reconcile_cursor=NULL,
  checkpoint_position=NULL, checkpoint_complete_ms=NULL, checkpoint_generation=NULL;
```

After a Game recovery the checkpoint of the earlier generation does not count and the next page
proves the new one. Decided receipts stay; when Platform reports an operation as `PENDING`, Game
attests the same facts for the current generation.

## Results

Results go out in order and stay until the exact acknowledgement. A refused one (`404`, `409`) is
held for an operator and never sent again. `EXPIRE` answers `ACCEPTED_PENDING` while the ban can
still run and `EXPIRED` once its end is certain. No result claims an effect on a live session.

## Alarms

The `enforcement_alarm` event carries these reasons, once per standing cause: `ip_ban_transport`,
`ip_ban_configuration`, `ip_ban_missing`, `ip_ban_conflict`, `ip_ban_defect`, `ip_ban_store`,
`ip_ban_gap`, `ip_ban_epoch`, `ip_ban_clock`, `ip_ban_result_refused`, `ip_ban_drift`. No log,
metric, audit row or export contains an address.
