# M09 PostgreSQL findings

- `crates/gameplay/dispatch/src/gameplay_transport/item_craft.rs:701` selected sewer nails by location alone. At draw 10,000 with both bait types carried, the ordinary rod returned `NothingToUse` instead of `Committed` with one worm spent and one fish minted. Fixed and verified against PostgreSQL in `06a3110410c67ff43061c007b4d8377a346a193c`.

- `crates/gameplay/durability/src/durability/item_craft.rs:1143` omitted achievement progress after durable corpse skinning. Both the competing-command and interrupted-settlement tests committed one leather and observed Skin Deep at 499 instead of 500. Both passed against PostgreSQL with the fix in `eaf0d01c4b3553020c4044e723c14e5fa69918dd`, reaching 500 exactly once.

- `crates/gameplay/dispatch/src/gameplay_transport/item_craft.rs:512` returned an unresolved command when an unsupported tool or target reached the Ground sculpture check. The skinning wire test expected `NothingToUse` and observed `command_receipt_unresolved` followed by early EOF. The PostgreSQL capture and replay passed with fix `8ea8e3d78d10a5e91405b2eac6b5c88adfc27897`, returning `NothingToUse` for the wrong stake and spent corpse.
