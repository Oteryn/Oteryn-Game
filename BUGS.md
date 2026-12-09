# W15c defects

- `crates/gameplay/dispatch/src/gameplay_transport/npc_command/grizzly.rs:671` at the task base. After PostgreSQL commits a Grizzly report and the command acknowledgment is lost, the resumed connection should send the original reward dialogue once. The PostgreSQL test replayed the accepted result but received no dialogue. Fix commit `ae87a2b9b861bd157aa36688fd8135ead55b7628` retains the committed reply until its domain acknowledgment. Green verification is pending.
