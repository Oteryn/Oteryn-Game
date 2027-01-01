# Depot locker Inbox container V1

Capability 694 requires capabilities 14, 62, and 511. The character opens their received mail while beside a depot locker. The locker does not accept item moves into the Inbox or into a delivered parcel.

## Request

Command 6467 has an empty payload.

## Reply

The command uses the existing ContainerViewOutcome result of command 21. A successful open returns outcome 1 (Opened) followed by a domain 14 delta of type 1 containing the open Inbox view and server-assigned handles for its current page. The view contains the view ID, container handle, optional parent handle, page capacity, and standard item entries. A session that also selects 606 can navigate Inbox pages with command 6375.

Use command 21 Open with a delivered parcel's handle to see its direct contents in domain 14. Use command 6246 with a delivered letter's handle to read its stored text. The letter is read-only while in the Inbox. Withdraw a whole Inbox root into the main backpack with command 9 by using the row handle as the source and MainBackpack as the destination. The server rechecks locker reach, session generation, and custody before the write.

The client marks the unique newly opened root on a successful Inbox
projection as locked for insertion. Its delivered parcels share the lock
through their parent handle, including when a parcel replaces the root in
the same window. Locked slots have a red border. The marker is discarded
once no open view refers to the root. The server still validates all moves.
