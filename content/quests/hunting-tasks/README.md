# Hunting tasks

The regional hunts of the Killing in the Name of journal, one row per task, in `r4_<name>.json`. `key` names the task, `source_track` the donor storage, `phase` and `count` its tracks, `quota` the kills, `report_to` the NPC and `creatures` the counted creatures. A native kill counter is built per creature, in the order written. The per-task journal stages stay in `quest/grizzly_adams/regional_tasks.rs`.

A row decides transitions that saved Characters hold by definition hash, so do not change or remove a row of a published Quest.
