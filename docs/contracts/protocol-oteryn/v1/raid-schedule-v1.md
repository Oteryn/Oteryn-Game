# Raid Schedule V1

Bundle-booted Worlds offer capability 149 for channel raid queries and
announcement controls. Subscribe and notice ack also require the live
server-message stream, selected through capability 92. The game node's raid
scheduler owns raid firing, waves and cleanup.

The Halloween Hare's October 31 window follows the Europe/Berlin 06:00 save
day through the next save. Bundle nodes hold save-anchored raids until the
bundle reset path can qualify House metadata and commit a save. This gate also
applies to Worlds with an active epoch retained from a previous boot.

## Query

Empty payload. Asks for the current channel's raid schedule as seen by the
admitted session. A malformed query returns `Rejected` with the existing
`NotPossible` refusal detail when capability 66 was selected. The rejection
payload is empty for other sessions.

## Query result

Protobuf-style fields: raid key (1, UTF-8), running (2, bool), committed action
count (3, uint32), and active durable creature count (4, uint32). All fields are
absent when no firing has run on the admitted channel.

## Subscribe

One byte: 0 unsubscribes, 1 subscribes the admitted session to raid
announcements on its channel. Each new connection starts subscribed.
Unsubscribing discards its queued raid announcements and leaves other server
messages available. Resubscribing applies to future publications.

## Subscribe result

One byte: the resulting subscription state.

## Notice ack

At most 16 bytes identifying a delivered raid notice. The identifier is the
domain 57 delta's new revision encoded as eight big-endian bytes. The server
retains up to 16 unacknowledged raid notice revisions for the current connection
and evicts the oldest on overflow. Acknowledgement consumes a known revision
from that connection's delivery history.

## Notice ack result

One byte: 1 when the notice was known, 0 otherwise. Other identifier lengths
within the request limit are unknown.
