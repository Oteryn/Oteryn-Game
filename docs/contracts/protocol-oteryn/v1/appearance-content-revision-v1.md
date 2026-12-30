# APPEARANCE_CONTENT_REVISION_V1

Capability 804 requires `APPEARANCE_V1` (25). It adds state domain 105 with one snapshot type
and no delta or command. `appearance_v1.proto#ContentRevision` is its payload: the
`content_generation` and `cosmetics_digest` of the appearance context and the
`content_revision` text (1 to 128 bytes, no control characters).

The server takes the context and the revision from the same admitted cosmetics content as the
catalogue in domain 21, and sends domain 105 in every Channel and House join snapshot that
carries domain 21. The content cannot change within a connection. A client puts the received
`content_revision` into field 6 of `Change` (command 25); the server still refuses a command
whose revision is not that of the active content.

The composed appearance path offers 804 whenever it offers 25. A peer that does not select 804
receives no domain 105, and domain 21 is unchanged for every peer.
