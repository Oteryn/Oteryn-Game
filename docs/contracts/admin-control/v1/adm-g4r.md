# ADM-G4 remaining node commands

This supplement records the v1 payloads and the implementation boundary at
Game commit `ac52c0586270e526d53253754d965a860103e9bf` (PR #3836).
[ADM-01](../../../architecture/ADM-01_ADMIN_CONTROL_PLANE_CONTRACT.md) governs
authorization and outcomes. [ADM-02 §8](../../../architecture/ADM-02_ADMIN_CONSOLE_DESIGN_AND_DELIVERY_PLAN.md#8-delivery-plan)
assigns the node path to ADM-G4. [ADM-03](../../../architecture/ADM-03_HOST_LIFECYCLE_CONTRACT.md)
owns host lifecycle transitions. These four operation IDs grant authority over
Game state only.

## V1 payloads and enablement

The envelope supplies the World and, if selected, its owning node. A World
is distinct from each of its Channels. The optional fields below accept JSON
null or omission. Params and result objects are closed. A dry run returns
`result: null` and carries any preview in `dry_run_preview`.

| Command | Controls and target | Closed params | Closed success result |
| --- | --- | --- | --- |
| `player.message` v1 | R2, `game.player.moderate`, World and character | `text` of 1–255 Unicode characters, optional string `preview_digest` | `delivered` boolean |
| `world.motd.set` v1 | R2, `game.world.ops`, World | `text` of 0–255 Unicode characters, optional string `preview_digest`. Empty text clears the login notice. | `text` with the same bounds |
| `world.save_now` v1 | R2, `game.world.ops`, World | Optional string `preview_digest`. An execution refuses it, because a save has no preview. | String `save_receipt_id` and `saved_at`; optional `drain_receipt` of 64 hexadecimal digits or null |
| `world.state.set` v1 | R3, `game.world.config`, World | `state` of `open`, `closed` or `maintenance`; optional boolean `kick_sessions` and optional strings `expected_revision` and `preview_digest` | `previous_state`, `state` (same three values) and unsigned 32-bit `sessions_kicked` |

R2 requires a reason. R3 also requires requester step-up within five minutes
of issuance and supports a dry run. The v1 R2 schemas retain their optional
preview field. Their Game dry-run behavior has yet to be qualified.

The base registers `world.state.set` for live execution. It is advertised
only when the environment configures the authenticated local node route and
enables the operation for that World in the Game agent policy. Platform
independently gates command submission. The other three commands are absent
from the active node registry. A matching request for one of them returns
`ADM_UNKNOWN_OPERATION` with `retryable: false`.

## Existing World admission effect

The node checks current World and Channel ownership and serializes the
operation against admissions and reconnects. The World admission change,
optional revocation of captured sessions, ledger entry and node receipt commit
in one PostgreSQL transaction. The gate applies to fresh login and reconnect
transactions across the World. An omitted `kick_sessions` has the same effect
as false. A request to kick sessions is bounded to 1,024 captured holders.

The implicit state is open with revision `"0"` until an admission row exists.
If provided, `expected_revision` must match the current admission revision.
On an execute success the envelope's `effective_revision` is the operation ID,
which becomes the stored admission revision.

The R3 dry run records a preview receipt without changing admission or revoking
sessions. Its digest binds the World, current stored revision (null for the
implicit state), requested state and the ordered pairs of captured session IDs
and generations. The envelope exposes a `world_admission` effect and, when
there are captured sessions, a `world_session_fence` effect. A supplied stale
digest refuses execution. A subsequent execution uses distinct request and
operation IDs and can carry the preview digest.

The socket can recover a completed receipt by the original operation ID,
request ID and canonical binding. Changed bindings or conflicting ID pairs
return `ADM_IDEMPOTENCY_CONFLICT`. This is Game-side recovery. Platform
submits each operation ID once and receives the retained signed result under
its original delivery. A literal replay of the signed Platform envelope can
be rejected by the agent's nonce check.

| Refusal or outcome | Retryability and meaning |
| --- | --- |
| `ADM_INVALID_PARAMS` | No. Closed payload or target validation failed. |
| `ADM_FORBIDDEN`, `ADM_CONTROL_MISSING`, `ADM_RISK_CLASS_MISMATCH` | No. Agent policy, reason, step-up or risk check failed. |
| `ADM_TARGET_NOT_FOUND`, `ADM_PRECONDITION_FAILED` | No. Route or scope mismatch, or the expected revision differs. |
| `ADM_LIMIT_EXCEEDED` | No. The requested session fence exceeds the bound. |
| `ADM_EXPIRED`, `ADM_PREVIEW_STALE`, `ADM_IDEMPOTENCY_CONFLICT` | No. Closed window, changed preview evidence, or ID reuse with a conflicting binding. |
| `ADM_BUSY`, `ADM_TARGET_UNAVAILABLE` | Yes. Contention or unavailable owner or persistence before issuance. |
| `ADM_INTERNAL` | Yes, once under ADM-01. |
| `NotIssued` | The node returned an explicit refusal code before effect commit. |
| `ReadFailed` | The outcome could not be read authoritatively. |
| `IssuedUnknown` | The operation may have committed. Recover its receipt using its original IDs and binding. |
| Committed (`completed` on the socket) | The node returned durable receipt evidence, including for a recorded dry run. |

See ADM-01 §7 for common envelope and authentication refusals.

## Shared World admission writer

The `world.state.set` socket wrapper uses
`node::world_admission::set_world_admission` for the World admission change
and optional session fence. World-wide admission stages of
`world.maintenance.control` should use the same writer. A Channel drain
still needs its Channel-scoped runtime authority and quiescence evidence.

The caller starts the PostgreSQL transaction and takes
`AdmissionFence::lock` in the admission relation order. Under that fence the
caller checks current custody and operation authority, then calls
`inspect` with the typed World ID, expected admission revision and whether
to capture session holders. The snapshot borrows that transaction. Each
wrapper owns its preview digest, authorization recheck, deadline, durable
receipt and error mapping. Append the receipt before committing through
the same transaction and roll back if any prerequisite or write fails.

## Work required before enabling new handlers

- `player.message` needs a durable publication boundary that targets the
  current character session and connection generation. A replacement
  session must never receive a message accepted for its predecessor.
- `world.motd.set` needs a World-level persistent setting read by the login
  notice path across Channels. The current wire limits notice text to 255
  UTF-8 bytes. The ADM schema counts Unicode characters, so qualification
  must cover valid multibyte text without silently truncating it.

Both depend on [GPO-0]'s current effect authorization and revocation check
at commit, environment trust, and effect ledger and delivery recovery.
GPO-0 also supplies the shared permission and revocation fence missing from
the base World admission handler. The Platform panel docs require that fence
before enabling mutations.
See the [Platform capability matrix] and [Platform operation proposal].

## `world.save_now`

The node asks every player session of its Channels for the present values and
waits until its background save holds them and everything before them. The
command answers with success only then, so `saved_at` is a moment up to which
all play of these Channels is durable. The save takes no lock of the game while
it waits and has 2.5 seconds.

- One node runs one or more Channels of a World, and one command saves all of
  them. A World with several Channels takes one command for each node, with
  `target.node_id` set, also when one node runs them all. Without `node_id` the command is
  refused with `ADM_TARGET_UNAVAILABLE` when the World has another Channel.
- `ADM_BUSY`: some values were not durable in time. Nothing was lost, and the
  command may be repeated with a new operation ID.
- `ADM_PRECONDITION_FAILED`: the database refused the play of somebody, who
  goes back to the last durable state. A dry run is refused with it too.
- `ADM_TARGET_UNAVAILABLE`: the node lost its right to write, the Channel is
  not loaded, or its background save is off while players are in the World.
  Without the background save every action is durable at once, but the
  positions of the players in the game are not.
- Creatures and corpses live in memory only and are not part of a save.

`drain_receipt` is the ADM-03 host drain receipt. It is given only when the
command names its `node_id`, a `node.drain` for the same node sealed the
present closing of the World, and no session is left. Later saves of the same
closing give the same receipt. Otherwise it is null. `node.drain` refuses a
World that another node serves too, so today only a World with one node gets
a receipt.

The [fixtures](fixtures/adm-g4r/) pin the accepted v1 command shapes.
Their payload samples are from the signed phase-2 vectors. The World
admission socket outcomes are wire examples. The fixtures for the other
commands establish codec compatibility while their Game handlers are pending.

[GPO-0]: https://github.com/Oteryn/Oteryn-Game/blob/93af12f7eb64e447d3363afd650d732a1935e59b/docs/contracts/ADMIN_CONTROL_AGENT_WIRE_RATIFICATION.md#L91-L95
[Platform capability matrix]: https://github.com/Oteryn/Oteryn-Platform/blob/ebc8a14d5e4ddee046f5994f13d4e7068c4bddd7/docs/architecture/PANELS_CAPABILITY_MATRIX.md
[Platform operation proposal]: https://github.com/Oteryn/Oteryn-Platform/blob/ebc8a14d5e4ddee046f5994f13d4e7068c4bddd7/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md
