# House guild access lists

Capability 515 requires House capability 49. Command 6252 replaces the guild selectors for one House guest or subowner list under the current ACL revision.

## Request

The protobuf envelope uses field 8 for the House target (field 1 World UUID and field 2 House key), and field 4 for the replacement message.

| Replacement field | Type | Meaning |
|---|---|---|
| 1 | varint | Guest (1) or subowner (2) |
| 2 | varint | Expected House ACL revision |
| 3 | repeated UTF-8 string | Up to 100 selectors, each up to 100 bytes |

`@Guild` grants the selected role to current members of that guild in the House's World. `Rank@Guild` selects a current named rank. The server resolves it to the rank identity when the rule is saved. A rename preserves access and deleting the rank drops it. The server checks live guild membership at access time. The House owner can edit either list. A subowner can edit the guest list. An empty replacement clears the guild selectors for the selected list. Character entries remain independently editable through command 56.

## Result

The existing House result envelope carries the disposition in field 1 and the committed ACL revision in field 2. A stale revision returns Conflict. Invalid selectors and denied edits return Rejected.

### Door lists

A session that selects capability 515 can send the optional guild selector message
in field 4 of the existing command 56 door action. It uses the same selector syntax
and limits within the command 56 payload bound. The server replaces the character entries and guild selectors in one
ACL revision. An omitted message preserves the existing guild selectors. An empty
message clears them. Only the House owner may edit a door list.

### Reading a list

Capability 752 requires 515. When selected, command 57 includes field 2 of
`HouseAclSnapshotV1` in a successful guest, subowner, or door ACL reply. It carries
the active guild selectors for the current ownership generation in lexical order,
using the current guild and rank names. An empty message means there are no
active selectors. The reply pairs the selectors with the direct members and ACL
revision for edits through commands 56 and 6252. The server refuses the extended
read if an active rule cannot be represented in the editor syntax.

Sessions without 752 receive the legacy snapshot with field 2 absent. Resume
retains the original capability selection.

### Ordered rules

Set replacement field 4 to true on command 6252, or field 2 inside the door selector message. The list accepts up to 100 lines and 1999 characters including line separators. Blank lines and lines beginning with `#` are comments. The first matching rule wins. A leading `!` denies access, `?` matches one character, and `*` matches any sequence. Guild and rank selectors retain their saved identities. Direct character entries apply when no rule matches.

With capability 752, set field 6 to true on an ACL query to read the lines and the ordered flag in result field 6. This preserves the original order, spelling and comments. Ordinary reads continue to expose active legacy selectors.
