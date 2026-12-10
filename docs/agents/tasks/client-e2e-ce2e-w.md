# Client E2E coverage for the W mechanics

Base `6b1ab3d8ea7fcce052221075f289ea1d6731a564`. The client cases use the native client runtime and UI reducers over the composed dispatch connection with a disposable PostgreSQL fixture. Cargo formatting and the source shard inventory can run in Cloud. Dispatch compilation, the database runs with and without the admin route, the bundle gate and integration evidence are pending CI.

| Mechanic | Status | Evidence |
| --- | --- | --- |
| w13 | Covered, unverified, needs CI | `client_e2e_w13_daily_boost_and_unavailable_pools` checks the visible boost selection and refusal against the persisted reset-epoch selection. |
| w19a | Covered, unverified, needs CI | `client_e2e_w19a_music_box_reward_and_consumed_source_refusal` checks the awarded inventory, consumed source refusal, and craft receipt. |
| w21 | Covered, unverified, needs CI | `client_e2e_w21_difficulty_draft_and_profile_refusal` checks the visible difficulty draft, profile refusal, and durable draft row. |
| w19c | Covered, unverified, needs CI | `client_e2e_w19c_rocket_effect_and_spent_rocket_refusal` checks both client effects, the retired rocket, and refusal of another use. |
| w19e | Covered, unverified, needs CI | `client_e2e_w19e_anniversary_gift_and_consumed_source_refusal` checks all eight anniversary outputs in the client inventory and the durable craft, then refuses use of the consumed source. |
| w20a | Covered, unverified, needs CI | `client_e2e_w20a_daylight_transition_and_unavailable_clock` checks visible clock and ambient RGB, stream close when the clock is unavailable, and the admitted generation row. |
