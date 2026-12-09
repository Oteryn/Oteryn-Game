# ADD-0066

- **NOT FIXED** `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/command.rs:1325`. For a locked door outside reach with every approach blocked, Crystal 201189f8 returns “There is no way.” (`src/game/game.cpp:4219-4243` and `src/utils/tools.cpp:1449-1450`). The live dispatch test receives `08 05 78 02`, which presents “Too far away.” An exact message would require the wire to distinguish an unreachable route from an out-of-range target.
