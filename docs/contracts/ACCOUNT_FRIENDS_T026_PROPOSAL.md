# T026 Game-native account Friends contract

Account Friends is an explicit relationship between accounts across Worlds.
Character VIP continues to use its own consent and World-scoped list. Account
Friends uses capability 43 and the existing bounded VIP envelope.

| Command | Operation | Input |
|---|---|---|
| 48 | 13 select main | No fields. Select the authenticated acting character. Free for the first choice only: while the account has a main character, another one is refused with code 10. A later change is the Store service `store:main-character-change`. |
| 48 | 14 invite account | `text` is an active character name in the global namespace. The sender needs Premium. |
| 49 | 15 accept account invitation | `number` is a session-bound friend handle. |
| 48 | 16 withdraw / revoke | `number` is a session-bound friend handle. |
| 50 | 17 query account Friends | Optional `number` is an after-handle cursor. |
| 49 | 18 reject account invitation | `number` is a session-bound friend handle. |
| 48 | 19 set main disclosure | `number` is 0 for selected groups or 1 for public. `groups` is the distinct set of groups that can see the main character in group mode. Empty means private. |
| 48 | 20 move friend to group | `number` is an accepted friendship handle. `groups` contains exactly one group. |
| 48 | 21 set invitation block | `text` is an active character name. `number` is 1 to block invitations from that account or 0 to unblock. |
| 50 | 22 look up public main | `text` is an active character name. The view has `public_main_character`, a display name or null. |

Group numbers are 1 Close Friends, 2 Friends and 3 Contacts. Each participant
manages their own grouping, with new friendships defaulting to Friends.
Public disclosure applies to all viewers. Group disclosure requires acceptance
and checks the group assigned by the account disclosing its main. Existing
disclosure defaults to all three accepted groups and no public visibility.
Public lookup returns null for an unknown or private target, even for friends
who can see the main character through group disclosure. The main character
must still belong to the disclosing account and remain active and attached.

The receiver must explicitly accept. Reciprocal invitations do not accept a
pending relationship. Either participant can revoke. Blocking an account
refuses new incoming invitations with code 10 and cancels its pending inbound
invitation, if any. It leaves accepted friendships in place. Unblocking never
restores a cancelled invitation. An account can block up to 200 senders.

Operation 17 retains `account_friends` rows (`handle`, `name`, `state`,
`main_character`), the owner's `main_character`, and `next_friend`. Its additive
fields are `group` in each row and `public_main` and `share_groups` at the top
level. Pages contain at most 25 rows. New invitations fail conservatively when
the combined pair reaches 200 participating relationships. Rejected or revoked
relationships disappear and their handles cannot select a replacement. No
AccountId, ChannelId or raw relation ID is exposed.

Writes reprove session generation, lease, scope, node and recovery fences.
The acting World and Channel still identify the current session. Ownership
is read from the fenced actor. Participant account guards are locked in stable
order. Account writes use a 20-token bucket refilling one token per three
seconds and durable immutable command receipts. Replay returns the original
result without repeating an edit. Query handles are tied to the acting
character and GameSession and allocated monotonically.

Migration 3567 merges legacy World profiles and relationships. A single active
main selection survives. An account with conflicting selections must select
again. Duplicate relationships prefer an accepted row, then lowest relation
ID. Discarded handles expire and command receipts are retained.

The native client opens Account Friends with Ctrl+Alt+F. Successful changes
refresh the authoritative query. Public lookup is available by name in the
same form. The client checks for the presence of the disclosure fields
before submitting the new operations.
