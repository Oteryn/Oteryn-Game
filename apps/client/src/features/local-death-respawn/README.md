# Death acknowledgement

Zero-health own-vitals events retain a death notice, including when healthy
respawn vitals arrive before the next frame. The window shows the reference
text. Ok or Enter closes it at once and play goes on as soon as the server has
restored health; Cancel or Escape uses the normal logout path. With Auto
Reconnect on, the window accepts by itself after two seconds. The details below
are shown in the HUD afterwards.

Capability 742 identifies a committed death with a UUIDv7 on its lethal
vitals delta. The client queries after respawn and displays a receipt only
when its occurrence matches that ID. A UUIDv8 identifies a Tibiadrome defeat,
which has its own outcome and needs no receipt query. A lethal delta without
an ID has a neutral outcome.

Command 664 supplies retained history at admission and protection details
for a known committed death when capability 584 is absent. With 584 the
client uses command 6331 for death type, consumed blessings, and experience
lost. Capability 692 adds item and skill losses. The client can retry a failed
report once on a later vitals update while the death waits for the respawn. A reply
that arrives after Ok displays its details in the HUD. Query failures
appear alongside confirmed details.

Item names use the available Cyclopedia lookup, with the production key as a
fallback. An empty item list displays “No items lost”.

The retained dialog and explicit acknowledgement follow the structure of
edubart/otclient at
`dab86e610991092fe8b2471f7de55a7c986b3cd2`,
`modules/game_playerdeath/playerdeath.lua`, `openWindow`, inspected 2026-11-15.
See `docs/reference/tibia-manual/characters.md`, section 5.1.11, for the
Tibia death and temple respawn flow.
