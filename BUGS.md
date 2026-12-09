# ADD-0031 bugs

- `crates/gameplay/dispatch/src/gameplay_transport/resume.rs:1422` — Expected the first new-generation STEP after a lost forcefield reply to carry no tutorial notice. It carried the prior connection’s `Hint(2)`. Fixed in `87d4495072a2688be44ff0d8191a97bd33d948d7`.

- `apps/client/src/play/mailbox/operations.rs:90` — Expected the client tutorial history to be empty after disconnect. The composed hole replay left its status hint visible in the ended session. Fixed in `6235da46da9dcdd04c18d1be9ddcfeeea9675b6a`.
