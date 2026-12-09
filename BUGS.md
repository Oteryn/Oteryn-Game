# I15 production findings

- `crates/gameplay/dispatch/src/gameplay_transport/equipment_move.rs:965`. After a lost equip acknowledgement and successful replay, five damage should leave HP and MP at `(1000, 92)`. The hit left them at `(995, 102)` because receipt recovery skipped the equipment refresh. Fixed in `ebc88bd4d7789a954f48e0d8bb2d093f3911862d`.
