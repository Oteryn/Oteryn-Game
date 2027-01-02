# Character Cyclopedia parity slice (batch 48)

Target: Tibia Global, `docs/reference/tibia-manual/interface.md:176`.
The Bevy Character window opens with Ctrl+U or its toolbar button.

- Familiars uses command 388. With capability 611, selector 136 lists the
  character's granted familiar appearances. The UI shows the server's
  ownership label. Older sessions use selector 129 and display catalogue
  entries without ownership labels. Neither reply promises that a familiar
  can currently be summoned.
- Character profile uses selector 132, showing the same confirmed identity,
  equipment and earned badges together. The separate Badges tab retains the
  complete badge requirements view. Profile refusal does not imply empty data.
- Layout, categories, statistics bars, check boxes, live search and the list or
  grid of the item summary follow `modules/game_cyclopedia/tab/character` of
  OTClient. The header opens the profile page with the equipment and the outfit.

Reference implementation inspected: `edubart/otclient` commit
`dab86e610991092fe8b2471f7de55a7c986b3cd2`,
`modules/game_outfit/outfit.lua:70-87` (server appearance choices and preview).
That revision has no Cyclopedia module. It is a client-structure reference,
not authority for Global title/familiar semantics. No OTClient code or assets
are copied.

## NEEDS-CONTRACT

No new wire codes, server data, persistence or capabilities are invented here.
The remaining Global features need accepted messages for:

- `CharacterTitlesRequest` / `CharacterTitlesResult`: unlocked title IDs and
  display names, currently selected title (including none), plus
  `SelectCharacterTitle { title_id: Option<TitleId> }` and an authoritative
  selection result. Capability 199's current selectors provide no such operation.
- `CharacterProfileDetailsResult`: target identity plus display title, outfit,
  vocation, level, world and guild membership with server-authorized visibility.
  Selector 132 currently contains only character ID, name, badges and equipment;
  independent self-stat replies must not be represented as another player's data.
- Live summon eligibility requires an authoritative availability result.
  The existing ownership record covers granted looks only.
