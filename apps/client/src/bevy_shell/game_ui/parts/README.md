# Parts of the large windows

Every function takes `commands` and, where it draws text or skins, `skins`; it adds its node under
`parent` and returns the entity to `.observe(...)`. A part keeps its own selection or value, starts
from what it is given and sends an event for the player's change only.

| Part | Call (`c` = commands, `s` = skins, `p` = parent) | Event on the returned entity |
|---|---|---|
| Picture | `picture(c, s, p, &Picture, size)` | none, the pointer passes through |
| Tile | `tile(c, s, p, Tile { picture, size, count, selected, disabled, hover, button })` | `Activate` with `button: true` |
| Rows, grid | `list(c, p, ListSpec { cells, count, selected, remember })` | `ValueChange<usize>`, `Opened` (double click), `FillCell` |
| Combo box | `combo(c, s, p, options, selected, width)` | `ValueChange<usize>` |
| Tabs | `tabs(c, s, p, &[(Picture, "caption")], TabsSpec { selected, width, height, icon })` | `ValueChange<usize>` |
| Search | `search(c, s, p, SearchSpec { text, width, max, rest })` | `ValueChange<String>` |
| Amount | `amount(c, s, p, AmountSpec { min, max, value, step, total: Arc::new(\|n\| text) })` | `ValueChange<u32>` |
| Question | `ask(c, s, owner, title, message)` | `Answer { owner, yes }` on `owner` |
| Check box | `check_box(c, s, p, label, checked)` | `ValueChange<bool>` |
| Progress bar | `progress(c, s, p, (value, max), text, color)` | none; change `Progress` |
| Hover text | component `HoverText(String)` on any node | none |
| Scroll bar | `scrollbar(c, p, area)` | none |

```rust
let list = list(commands, page, ListSpec {
    cells: Cells::Rows(36.), count: state.rows.len(), selected: None, remember: None,
});
commands.entity(list).observe(fill).observe(choose);

fn fill(event: On<FillCell>, state: Res<State>, skins: Res<Skins>, mut commands: Commands) {
    if let Some(row) = state.rows.get(event.index) {
        let tile_spec = Tile { picture: Picture::Item { appearance: row.look, count: 1 }, ..default() };
        tile(&mut commands, &skins, event.cell, tile_spec);
    }
}
fn choose(event: On<ValueChange<usize>>, guard: ModalGuard, mut state: ResMut<State>) {
    if guard.allows(event.source) { state.selected = Some(event.value); }
}
// After a search, without building the list again:
fn searched(mut lists: Query<&mut List>, /* ... */) { list.show(new_count, None); }
```

Rules:

- `Cells::Rows(height)` is a list, `Cells::Tiles(size)` a grid. Only visible cells exist: draw a row
  in `FillCell`, never keep its cell. A tile inside a cell has `button: false`; give a cell one
  `HoverText` at most. The parent of a list is a flex column with a definite height.
- A window that rebuilds while the player types keeps the `search` and `amount` entities and moves
  them with `add_child` before it despawns their old parent. Better: only `List::show`.
- `rest` is zero for a list the client holds and about 350 ms where a search asks the server.
- `ask` takes an owner that outlives the question, normally the window's root. Enter is Yes, Escape
  is No; no answer comes when the owner is gone. Combo and question results arrive in `Last`, when
  `ModalGuard` allows the window again.
- `ValueChange<u32>` with `is_final: false` comes while the slider moves; ask the server on the final one.
- `Picture::item_key(key, count)` is the picture of an item key: `PlayLink` looks the key up in the
  client's item catalogue, and the number of `oteryn:item.tibia.i3447` is its appearance. An
  Oteryn-only key is `Picture::Unknown`. For a numeric definition use
  `PlayLink::definition_appearance`, better the appearance the server sent.
- `Picture::Shadow` draws the black outline of a creature the player has not met.
- Layers: window at most 300, question 320, combo menu 330, hover text 340.

## The player's own pictures

With `OTERYN_LOCAL_ART=<folder>` the client reads interface pictures from a folder of the player's
own. The repository holds only their names and sizes. A missing file or another size keeps the
built-in look, so never test for the folder yourself.

- The shared frames, buttons, check boxes, scroll bars, sliders, combo boxes, separators and
  progress bars change by themselves (`local_art/skin.rs`). So do small buttons whose caption is only
  a sign (`x`, `+`, `-`, `=` up to 13 pixels; `<`, `>`, `X` at 20x20) and fixed check boxes
  (`local_art/controls.rs`).
- A symbol in a window's caption: `parts::caption_icon`. The sidebar's icons are named by the key of
  their slot in `hud/own_icons.rs`; `small-<key>` is the 12x12 symbol of a title bar.
- A part of your own window: add `Dress::Groove` to the line between two parts, `Dress::Progress` to
  the fill of a bar, `Dress::Back(art)` for one picture behind a node, `Dress::Filled(art)` for a fill
  whose picture is as wide as the whole bar. Add `RadioMark` to the mark of a radio row, and
  `ButtonArt` to a button that has an up and a down picture of its own: with both present it takes
  their size and hides its caption.
- One picture in place of a button's caption or of a small built-in drawing: add `controls::Sign`, with
  the cell of a strip, the picture of the disabled button or `mirrored` where needed.
- A colour for a button: add `ButtonColor::Blue` (to the Store), `Green` (accept, collect) or `Gold`
  (costs a special currency) to the button entity. Without the folder it stays grey.
- An icon: `Picture::Local(LocalPicture::whole("images/charm-points.png", 12, 12), Box::new(fallback))`.
  One cell of a strip: `LocalPicture { cell: Some([32 * n, 0, 32, 32]), ..LocalPicture::whole(..) }`.
  It is never drawn larger than its own size. With `Picture::None` as fallback an absent picture
  takes no room.
  `Picture::Letters` and `Picture::Swatch` are plain fallbacks; `parts::icon` puts a small picture
  before a text.
- `parts::exact` draws a picture that is not square in its own size; `parts::over` lets one replace a
  node that the window has built itself.
- A button whose words become a picture: add `parts::Symbol { pictures: [usable, unusable], size, hover }`.
  With both pictures the words move to the hover text and the button takes `size`.
- Tests: `parts::probe::install(app, folder)`, then `probe::cells(app, art)` lists the shown cells.

Pictures for the windows that do not use them yet (under `images/`, `.png` left out; `*` stands for
the listed or obvious rest of the name, check the exact file):

| Window | Pictures and sizes |
|---|---|
| Cyclopedia | `icon-magicalarchive-` `additionalinfo`, `combatstats`, `runeinfo` 32x32; `icon-character-` `battleresults-recentdeaths`, `battleresults-recentpvpkills`, `generalstats-defence`, `-misc`, `-offence`, `-overview` 13x13 |
| Bestiary | `monster-classifications` 1408x64 (22 cells); `monster-icon-` `melee`, `ranged`, `spellcaster`, `noattack` 9x9; `icon-star-` `active`, `inactive` 9x10; `indicator_soulcore` 20x20 |
| Charms | `border_charmgrades` 48x48; `indicator_charmpoints` 20x20 |
| Bosstiary | `boostedbosspodestal` 69x72; `skin/classic/icon-bosstiarytracker` 15x14 |
| Wheel | in `skillwheel/`: `backdrop_skillwheel`, `backdrop_skillwheel_front_` `knight`, `paladin`, `sorc`, `druid`, `monk` 522x522; `backdrop_skillwheel_largebonus_front0_TL` to `front3_BR` 178x178; `icons-skillwheel-` `largeperks` 544x34, `mediumperks` 1860x30, `smallperks` 208x16, `basicmods` 1470x30, `suprememods` 3990x35, `sockets` 612x39; `icon-gematelier`, `icon-fragmentworkshop`, `icon-gem-socketed` 32x32; `icon-fragments-lesser`, `icon-fragments-greater` 12x12; `icon-modgrade1` 6x6, `2` 10x9, `3` 10x10, `4` 12x12. `icon-skillwheel-large` 26x26 |
| Proficiency | in `proficiency/`: `icons-weaponmastery` 704x32; `icons-weaponmastery-` `elementalPiercing`, `criticalHitChanceElement`, `criticalExtraDamageElement`, `homingMissile` 224x32, `damagaAgainstBestiary` 672x32, `offensiveBonusSkill` 256x32, `gainExtraDamageAutoAttack`, `gainExtraDamageSpells`, `gainExtraHealingSpells` 288x32; `icon-weaponsmastery-specializedMagicLevel` 224x32; `icon-masterylevel-0` to `7`, from `1` also `-silver`, `-gold` 190x84; `border-weaponmasterytreeicons-` `active`, `inactive` 38x38; `icon-star-tiny-` `silver`, `gold` 5x5 |
| Forge | `icon-fusion` 28x26, `icon-transfer` 27x22, `icon-conversion` 21x27, `icon-history` 28x23; `icon-currency-dust` 9x6, `icon-currency-sliver`, `icon-currency-exaltedcore` 9x9; `tiers-strip` 90x8, `tiers-strip-big` 180x16 (10 cells) |
| Store | `store-flag-new`, `store-flag-sale` 28x28, `store-flag-expires` 10x15; `icon-store-home`, `icon-store-search-result` 13x13; `transaction-history-logo` 63x60; `premium/premium-icons-32x32` 1152x32, `premium/premium-icons-20x20` 720x20 (36 cells); `button-featured-offers-` `left-highlight`, `right-highlight` 16x29 |
| Market | `icon-marketchest` 29x30, `icon-depot` 31x24, `icon-inbox` 30x25, `icon-supplystash` 32x32 |
| Highscores | `button-highscores-up`, `-down`, `button-leaderboard-up`, `-down` 20x20; `skin/classic/icons-vocations` 45x9 (5 cells) |
