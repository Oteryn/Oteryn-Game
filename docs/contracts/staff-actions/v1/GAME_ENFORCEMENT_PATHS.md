# GPO-15 Game enforcement paths

## Paths at the ADM-G4 base

| Entry point | Durable decision and admission |
| --- | --- |
| `staff.ban` / `staff.unban` | Platform catalogs and validates the signed profile structurally. Game has no ADM executor or result variant at the pinned base. |
| `sanction.ban.account` / `sanction.ban.character` / `sanction.revoke` | The agent calls `decide_admin_enforcement` in the transaction that journals the signed result. Migration 3624 adds account and character profiles to `game_platform_enforcement_streams`, checks both at durable session insertion, and marks captured sessions security-revoked. Platform disables dispatch of the ADM account-ban form and its account lift. |
| Platform Game Enforcement command stream | Migration 2835 and the deciding owner share stream rows and immutable receipts. The frozen Platform command decoder carries MUTE and JAIL. Platform also issues native security revocations on a separate stream, which fences captured sessions and old security generations. The account sanction projection from migration 2800 is a player-facing history feed. |
| In-game signed GM `Action::Ban` / `Action::Unban` | The staff transaction writes `game_staff_bans` and captures sessions in `game_staff_disconnects`. The original target is a Character, but the restriction and disconnect query use its entire account. |

Before this change, composed fresh admission and resume use
`staff_account_banned`, which checks both the account enforcement profile and
the legacy staff table. The fresh-session INSERT trigger also checks character
enforcement. Live status reads both ban stores. The account sanction projection
has no admission reader.

## Native staff decision and admission

The signed native ban and unban continue to commit their operation, receipt
evidence and session captures under the current issuer generation and admission
relation locks. Migration 3671 installs the actual restriction in the existing
enforcement store in that transaction. The subject is the signed Character in
its existing World. The native environment and operation ID identify its
enforcement stream. The backfill scopes each legacy ban to its original signed
Character and retains its expiry and lift history. Previously captured sessions
retain their disconnect evidence. Admission assumes one Game database per
deployment environment. Native unban lifts matching native decisions, while
other sanctions retain their own decision revisions.

Fresh admission, resume and live status check the same account/Character
enforcement predicate. Migration 3624's INSERT guard remains the durable
backstop. Unban advances the native stream to revoked without releasing
captured sessions. A repeated signed request uses its historical result and
cannot reapply the effect. Changing the signed request under the same operation
ID cannot reuse the effect.

## Remaining ADM and Platform integration

The 2026-12-07 owner decision sets R3 for warning, notation, namelock,
temporary ban and unban, and R4 for permanent ban. These tiers apply to the
future negotiated ADM profile. The pinned v1 profile remains the compatibility
reference for existing members.

GPO-0 owns the negotiated closed result revision, effect authorization, approval,
preview and ledger APIs. The Platform consumer must support the matched revision
and the account ban snapshot/replay frames before advertising staff commands.
Game must journal an account request as pending and defer its enforcement to an
authoritative Platform stream decision. The frozen MUTE/JAIL decoder and native
security-revocation stream do not carry that account ban state or lift. Legacy
ADM account enforcement rows and their retirement require the Platform cutover.
Platform never resends an operation ID. The Game result journal must replay the
retained signed result under its original delivery binding. Dry runs keep a
null result.
