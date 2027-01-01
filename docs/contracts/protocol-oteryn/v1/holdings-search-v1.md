# Holdings search V1

Capability 506 requires 199 and extends command 388 with selector 135.
Request: selector:u8, offset:u16le, location:u8 (0 all, 1 inventory,
2 depot, 3 stash, 4 inbox, 5 Store Inbox), search_length:u8 and UTF-8 search (0..96 bytes,
no NUL or line breaks). Search is trimmed and case insensitive, matching
an item key or its name in the active authoritative item content.
Location and search constrain the full fenced custody snapshot before its
count and ordered 24-row page. The legacy offset and total bounds remain.
Reply: selector:u8, legacy_page_length:u16le, the complete selector-130 page,
then one name per row (length:u16le, UTF-8 bytes, 1..512 bytes, no NUL or line
breaks). Names align exactly with page rows. An unknown content key retains
its key as its label. Trailing bytes and malformed fields are rejected.
Unselected connections retain selector 130 and unchanged legacy bytes.

Store Inbox filters by current inbox custody linked to a committed delivery
for the same character, account and world, excluding restore conflicts.
Contents of a nested bag inherit its root location. Store quantities are
included in the inbox total. The four quantity buckets remain unchanged.
A label can include the Store subset and counts grouped by positive item
tier within the 512-byte limit. Search uses the original definition name
or key. All location filters select definitions before paging and preserve
the totals for those definitions across all locations.
