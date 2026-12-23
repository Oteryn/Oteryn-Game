# Shared progress

The native bindings of the War Against the Hive tasks and the Deeplings steps, in `r4_<name>.json`. The six Hive rows come first, with `action` `{"hive_task": 0}` to `{"hive_task": 5}` in order and an `active_track`; the other rows follow. `position` is `[x, y, floor]`, `tool` the source mission tool of an object use and `achievement_progress` pairs an achievement with its count. The rules stay in `quest/shared_world_progress.rs`.

A row decides transitions that saved Characters hold by definition hash, so do not change or remove a row of a published Quest.
