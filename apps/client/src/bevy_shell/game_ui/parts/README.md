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
- There is no picture for a bare item definition id: the client has no such list. Use `Picture::Item`
  with the appearance the server sent, else `Picture::Unknown`.
- `Picture::item_key(key, count)` is the picture of a content key such as `oteryn:item.tibia.i3447`,
  whose number is the appearance; any other key is `Picture::Unknown`.
- Layers: window at most 300, question 320, combo menu 330, hover text 340.
