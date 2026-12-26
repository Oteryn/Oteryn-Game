# Mechanic tables

The facts of the native quest mechanics (which object, item, track, position and order), in `r4_<name>.json` files. The rules stay in the Rust module of each mechanic. Use lowercase ASCII letters, digits, and underscores in the filename stem. Files are read in name order, and rows in the order written.

```json
{
  "schema": 1,
  "rows": [
    { "kind": "ready_object", "callback": "oteryn:quest-callback/<name>", "appearance": 1949 },
    { "kind": "key_list", "list": "threatened_dreams_npcs", "keys": ["oteryn:npc.<name>"] }
  ]
}
```

| `kind` | Row | Module under `quest/` |
|---|---|---|
| `carried_step` | a step that takes one carried item: the success and missing destinations, the forcefield object, the native exit where one is kept | `carried_step.rs` |
| `shared_switch` | a lever group of one shared World counter, with its native `bindings` | `shared_switches.rs` |
| `shared_gate` | a step gate that needs `required` pulls of the switch `counter_recipe` | `shared_switches.rs` |
| `step_hazard` | optional damage when stepping on a tile selected by position or appearance, with a chance and a vocation override | `step_hazards.rs` |
| `overlord_altar` | an altar, its corpse, the eight charged cells and the summoned creature | `elemental_spheres.rs`, `elemental_arrival.rs` |
| `rotten_essence` | an essence item, its storage track and transition | `rotten_blood.rs` |
| `rotten_flame` | the flame and pillar that an essence burns; `storage` is the track of an essence | `rotten_blood/flames.rs` |
| `rottin_wall` | a broken wall and its repaired appearance | `rottin_walls.rs` |
| `lion_object` | an `amphora` or `flower` placement of Lion's Rock | `source_world_objects.rs` |
| `lion_trial` | a trial: its flag, offering, statue and pagoda | `lions_rock.rs` |
| `ready_object` | the appearance that a callback needs on its source object | `source_world_objects.rs` |
| `koshei_statue` | a catacomb statue and the appearance that opens the sundial | `koshei_amulet.rs` |
| `fire_feathered_orb` | an orb, the item it takes and the track it sets | `fire_feathered_native.rs` |
| `light_vessel` | a light: its empty and filled vessel, whether it needs the night, its charge effect and its two fillings | `threatened_dreams.rs` |
| `key_list` | one of the named lists in `quest/mechanic_tables.rs` | the module that reads the list |

A position is `{ "x", "y", "floor" }` with a negative floor below ground, except `flame` and `pillar`: those are the source's own `[x, y, z]`.

The order of the rows is part of the behaviour: a Rotten Blood flame, a Lion's Rock trial, a fire-feathered orb and a `lion_object` are addressed by their number, and a definition hash that saved Characters hold depends on the keys. Do not change, reorder or remove a published row.

An unknown kind, field or list, a key with a wrong prefix, a list written twice or missing, a kind without rows, a wrong number of numbered rows and a flame without its essence are refused with the file or directory name when the server starts.
