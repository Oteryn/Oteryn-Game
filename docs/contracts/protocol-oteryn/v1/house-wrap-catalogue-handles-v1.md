# House wrap catalogue handles V1

Capability 737 requires World Map View V1 (18) and House Furniture Wrap V1
(207). It extends the accepted furniture catalogue reply to command 402. In each tag-7 entry, append
`item_handle` (u64 big endian) immediately after the UTF-8 name. Zero means
the item has no handle in the recipient's current item view. A nonzero value
is the existing session ItemHandle for this instance. The page and payload
bounds remain eight entries and 2048 bytes. A decoder rejects duplicate
nonzero handles. See [House furniture wrap V1](house-furniture-wrap-v1.md#result).

Use the shape selected during capability negotiation. Peers without 737
receive the original entry layout. The extension never allocates a handle.
It joins the existing House-authorized page with the handles already issued
by the connection's item view. An item absent from that view can still
appear in the existing catalogue with a zero handle.

Match a clicked handle to a current catalogue entry before issuing the
existing UUID/revision mutation. A handle absent from the page cannot select
an entry on that page. The House owner still verifies the session, property,
ACL, custody and item revision when committing.
