# Wave 1 dropped coverage

All paths in this section are under `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

| File | Test | Expected and observed |
| --- | --- | --- |
| `f_c11_battle_instinct.rs` (deleted) | `battle_instinct_skill_display_increases_club_sword_axe_and_shielding_only` | Expected Fist to remain at 10. General Skill Display returned 11. The producer applies the melee bonus to the slice that includes Fist. |
| `f_c11_battle_instinct.rs` (deleted) | `framed_battle_instinct_survives_resume_and_expires_at_premium_loss` | Expected the predecessor admission to fail the Battle Instinct query after generation 2 resumed. The owner still returned a projection for it. |
| `f_c15_native_hunting.rs` | `native_hunt_shows_tier_crossing_in_reply_checkpoint_and_readmission` | Expected the pre-checkpoint GeneralStats reply to show 5 XP and 840 stamina minutes. The reply showed 5 XP and 842 minutes while the live actor held 840. The character query reads the durable snapshot. |
| `f_i09_native_rotate.rs` | `native_house_rotate_after_guest_access_is_revoked_leaves_placement_unchanged` | Expected a typed Rotate Rejected disposition after confirming the guest grant was revoked. The command was rejected and the body failed the Rotate decoder with Malformed. |
