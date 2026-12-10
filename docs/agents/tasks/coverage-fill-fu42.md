# Coverage fill fu42

Base is staging at `cbda133873ae8ebf815207b29a9815c526ad3902`. Dispatch compilation and PostgreSQL execution are reserved for CI.

| Finding | Test filter | Expected regression signal |
| --- | --- | --- |
| A. Repeated NPC balance reply | `repeated_balance_commands_deliver_two_identical_npc_replies` | The peer verifies two separate balance commands. The old transcript shows one line and leaves the hidden NPC tab read. The fixed transcript shows both lines and marks the hidden tab unread. |
| B1. Hidden Chat receipt | `hidden_chat_preserves_sell_all_receipt_at_exit` | The toolbar hides Chat while Server Log and status messages remain enabled. The old presenter drains the sale and training receipts. The exit status must contain the sale amount and the training receipt exactly once. |
| B2. Store History during admission | `store_history_hotkey_is_atomic_across_first_scope_reset`, `store_history_hotkey_with_home_selects_history` | The queued cap 586 path formerly landed on Catalogue. The History page must remain selected while Recent and Banners are followed by Purchase History, with the original legacy request order also covered. The immediate hotkey must select History for idle and busy Home loads. |
| B3. Hireling checkout ACK at exit | `hireling_answers_leave_an_honest_checkout_summary_without_notification`, `s6fu1_answered_hireling_checkout_survives_exit` | A modal ACK followed by disconnect has no purchase disposition. The old summary directs the player to Purchase History. The fixed summary states the unknown outcome for either select button and is empty after Cancel. |
| B4. Forced disconnect after Sleep ACK | `force_disconnect_after_sleep_ack_keeps_training_confirmation` | Force Disconnect previously ran after LoggedOut had already claimed the terminal state. The test pauses between receipt observation and terminal publication. It requires Force Disconnect to claim LogoutUnconfirmed and the exit summary to retain the training confirmation. |
| C. Challenge hotkey caller | `challenge_hotkey_reports_cast_and_refusal_while_monster_movement_stays_authoritative` in `oteryn-client --test f_c17d_wire` | Leaving the slot unbound must time out waiting for a wire cast. The bind-and-press path sends cast index 9 twice, reports success and mana refusal, and retains the exact mana, rat positions, and absent combat target. |
