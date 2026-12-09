# M09 PostgreSQL findings

- `crates/gameplay/dispatch/src/gameplay_transport/item_craft.rs:701` selected sewer nails by location alone. At draw 10,000 with both bait types carried, the ordinary rod returned `NothingToUse` instead of `Committed` with one worm spent and one fish minted. Fixed and verified against PostgreSQL in `06a3110410c67ff43061c007b4d8377a346a193c`.
