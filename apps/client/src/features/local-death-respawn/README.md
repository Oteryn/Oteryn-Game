# Death acknowledgement

Zero-health own-vitals events retain a death notice, including when healthy
respawn vitals arrive before the next frame. After the server restores health,
Continue or Enter acknowledges the death locally. Leave uses the normal logout
path.

With capability 584 selected, the client sends command 6331 for each observed
death after the server confirms the temple respawn. The death screen
shows the server's experience lost, the names of blessings consumed, and the
reported death type (PvE, PvP, or Unknown). The occurrence key in the reply
keeps the previous death's receipt out of the current notice. An empty report
omits loss details. If the report fails, the screen shows what happened and
keeps Continue and Leave available. The client can retry once on a later vitals
update while the death screen is open. At admission, command 664 supplies the
baseline.
With capability 584 selected, a retained receipt from 664 is followed by 6331.
With capability 382 alone, the death screen shows protection details and
explains that exact experience, skill and item losses are unavailable.

With capability 692 selected, command 6331 also reports committed skill and
item losses. The death screen shows item quantities and main backpack drops,
and skill levels and progress lost. Historical skill progress may be unknown.
Item names use the available Cyclopedia lookup, with the production key as a
fallback. An empty item list displays “No items lost”.

The retained dialog and explicit acknowledgement follow the structure of
edubart/otclient at
`dab86e610991092fe8b2471f7de55a7c986b3cd2`,
`modules/game_playerdeath/playerdeath.lua`, `openWindow`, inspected 2026-11-15.
See `docs/reference/tibia-manual/characters.md`, section 5.1.11, for the
Tibia death and temple respawn flow.
