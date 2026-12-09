# W10 defects

- `crates/gameplay/dispatch/src/gameplay_transport/hazard.rs:68` rejected an unlocked level 2 selection inside the admitted Primal Instance. Expected an accepted `[2, 2]` reply and a durable selection of 2. The Channel-only comparison returned `Rejected` with an empty payload because an Instance binding has no Channel ID. Fixed in `0d08a99514cc2bef3b712052b9830feab6542d7c`.
