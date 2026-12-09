# P10 resting regeneration

PostgreSQL reproduced these failures on `cb75fecacb0fce140a1d111804f3f0ad32fe6ff5`.

| Base location | Expected | Actual | Fix commit |
| --- | --- | --- | --- |
| `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:356` | A write-fenced actor stays at 99 soul on second 120. | The fenced actor reached 100 soul. | `b9204adffb1f5b68b60fa8c3585e8f22dd188cc4` |
| `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:356` | A predecessor transport leaves the live actor at 99 soul on second 120. | The predecessor's tick raised the live actor to 100 soul. | `b9204adffb1f5b68b60fa8c3585e8f22dd188cc4` |
| `crates/gameplay/dispatch/src/gameplay_transport/resting_area.rs:144` | Replaying second 119 across a reconnect leaves soul at 99 until second 120. | The duplicate raised soul to 100 during second 119. | `b9204adffb1f5b68b60fa8c3585e8f22dd188cc4` |
