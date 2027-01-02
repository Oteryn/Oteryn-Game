# Action/cooldown presentation

The cooldown strip uses `PlayLink::cooldown_bar_icons`, independently of action-row
visibility. It retains observed/catalogued groups, renders a shrinking white line,
uses inactive group artwork at expiry, removes expired individual spells, and
clears session icons on disconnect. Options' existing cooldown-bar checkbox hides
it. Local action activation never manufactures a cooldown.

Reference: Tibia manual `interface.md` §3.8; edubart/otclient at
`dab86e610991092fe8b2471f7de55a7c986b3cd2`,
`modules/game_cooldown/{cooldown.lua,cooldown.otui}`. The four classic group
rectangles use the operator-supplied `--ui-assets` sheet
`images/game/spells/cooldowns.png` (20×20 cells, inactive row 0, active row 1).
No reference artwork is copied into this change. Other groups and spells keep
complete server/catalogue labels rather than inventing an image mapping.

Action slots reuse inventory artwork for carried objects, including the projected
stack count and subtype. Spell slots draw from the bundled 32×32 sheet using
the generated [spell cells](../../../spell/icon_cells.rs). Spoken spells match
name and incantation in the live catalogue. Catalogue rune casts match item ID
through OTClient's explicit rune index. Spell captions remain visible until the
sheet loads and the verified cell fits.

The [OTClient parity audit](../../../../../../docs/architecture/reviews/OTCLIENT-PARITY-2026-11-08.md)
pins `opentibiabr/otclient@245549611949c294a6b307604dfb69ffa9037936`.
Its `data/images/game/spells/spell-icons-32x32.png` is identical to the bundled PNG.
Its `modules/gamelib/spells.lua` defines the zero-based `clientId` used in the
same sheet. The October 9 reference catalogue supplies corroborating spell
identities for renamed spells and shared cells. Its capture coordinates use a
different atlas. Regenerate with
`python3 apps/client/build_support/generate_spell_icons.py /path/to/spells.lua`.
The generator verifies both the source index and the sheet digests.

The HUD condition strip `images/game/states/player-state-flags.png` (41 cells of 9×9) is an
unchanged copy of `data/images/game/states/player-state-flags.png` from
`opentibiabr/otclient@bce8cd213cf2e309137f3be5d4431a562626971c`, under the MIT licence kept in
[OTCLIENT-LICENSE.txt](../OTCLIENT-LICENSE.txt). Conditions without a cell use Oteryn's own
glyphs from [condition_art.rs](../hud/condition_art.rs).

Transport limitation: accepted `ActorCooldownsV1` is domain 20 of capability 23.
The capability remains unoffered and the candidate cooldown publisher has no
production caller at this base. This change does not enable the combined
presentation capability or claim to close that separate server transport batch.
