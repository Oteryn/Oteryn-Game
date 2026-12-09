# Client test coverage

- Base SHA `bde1d5c5f6d22531482dc2eaa6ad156f3fe912a4` (`staging`)
- Test PostgreSQL **on**
- Wall time **13m 55s**
- Line coverage **85.19%** (94,140/110,507)
- Function coverage **83.85%** (10,328/12,317)

The Linux run used the default package features and the retained Cloud toolchain (Rust 1.100.0, LLVM 23.1.5, cargo-llvm-cov 0.9.4). The startup script’s publication check requires the repository pin, Rust 1.100.1, which was unavailable in this environment. PostgreSQL snapshot validation succeeded before publication. Scope consists of LCOV source records for the ten workspace members below. The report excludes `tests/`, `tests.rs`, `*_tests.rs`, `test_support` (including `test-support`), `lifted_tests`, `postgres_tests`, and `authority_cases`. Line and function percentages sum LLVM's per-file LCOV totals (`LH/LF` and `FNH/FNF`).

Cargo finished the remaining test targets after failures. One child process wrote a profile without owner read permission, which caused the initial LLVM merge to crash. The recovered LCOV export used `cargo llvm-cov report --failure-mode all` and included 148 of 149 raw profiles. LLVM rejected one truncated 512-byte child-process profile.

## Coverage by package

| Workspace path | Package | Line coverage | Function coverage | Covered / total functions |
| --- | --- | ---: | ---: | ---: |
| `apps/client` | `oteryn-client` | 84.72% | 81.65% | 6,237 / 7,639 |
| `crates/client-runtime` | `oteryn-client-runtime` | 77.20% | 78.09% | 278 / 356 |
| `crates/client-ui` | `oteryn-client-ui` | 85.99% | 88.30% | 3,229 / 3,657 |
| `crates/client-ui-bevy` | `oteryn-client-ui-bevy` | 93.68% | 100.00% | 24 / 24 |
| `crates/client-domain` | `oteryn-client-domain` | 90.70% | 83.33% | 5 / 6 |
| `crates/client-simulation` | `oteryn-client-simulation` | 98.51% | 98.31% | 58 / 59 |
| `crates/client-assets` | `oteryn-client-assets` | 88.02% | 81.19% | 177 / 218 |
| `crates/input-actions` | `oteryn-input-actions` | 88.48% | 86.81% | 125 / 144 |
| `crates/input-platform` | `oteryn-input-platform` | 94.09% | 88.37% | 38 / 43 |
| `crates/renderer` | `oteryn-renderer` | 91.25% | 91.81% | 157 / 171 |

## Coverage by source file

Uncovered counts use zero-hit `FNDA` symbols, including individual generic instantiations. LLVM can group instantiations in the package function totals.

| Source file | Line coverage | Uncovered functions |
| --- | ---: | ---: |
| `apps/client/src/play/mailbox/logout/initialize.rs` | 71.00% | 6,125 |
| `apps/client/src/play/stepper.rs` | 42.78% | 5,750 |
| `apps/client/src/features/0081-npc-shop/protocol.rs` | 89.67% | 3,401 |
| `apps/client/src/features/0037-depot/protocol.rs` | 24.27% | 1,339 |
| `apps/client/src/features/0062-stash/prices.rs` | 83.23% | 914 |
| `apps/client/src/features/0011-world-interaction/protocol.rs` | 77.12% | 833 |
| `apps/client/src/play/activity_scope.rs` | 98.04% | 755 |
| `apps/client/src/play/session_loop.rs` | 58.82% | 711 |
| `apps/client/src/features/0017-attack/protocol.rs` | 92.54% | 670 |
| `apps/client/src/features/0043-vip/protocol.rs` | 92.36% | 574 |
| `apps/client/src/play/session_adapter.rs` | 64.47% | 498 |
| `apps/client/src/play/mailbox/logout.rs` | 91.09% | 413 |
| `apps/client/src/features/0152-item-forge/world_open.rs` | 89.76% | 388 |
| `apps/client/src/features/0014-container-tree/protocol.rs` | 67.42% | 385 |
| `apps/client/src/features/0063-market/protocol.rs` | 95.18% | 289 |
| `apps/client/src/features/0147-exiva-settings/protocol.rs` | 95.00% | 288 |
| `apps/client/src/features/0040-guild/protocol.rs` | 97.14% | 285 |
| `apps/client/src/features/0062-stash/preflight.rs` | 89.74% | 273 |
| `apps/client/src/features/0605-actor-live-state/protocol.rs` | 61.15% | 227 |
| `apps/client/src/features/0059-house-move-out/protocol.rs` | 91.89% | 198 |
| `apps/client/src/play/skills_stats.rs` | 25.49% | 198 |
| `apps/client/src/features/0152-item-forge/protocol.rs` | 85.71% | 197 |
| `apps/client/src/features/0064-target-move/protocol.rs` | 91.67% | 193 |
| `crates/client-runtime/src/features/0011-world-interaction/state.rs` | 73.37% | 193 |
| `apps/client/src/features/0003-npc-service/protocol.rs` | 77.42% | 191 |
| `apps/client/src/features/0004-item-view-move/protocol.rs` | 94.85% | 183 |
| `apps/client/src/play/session_loop/scope_transition.rs` | 93.75% | 158 |
| `apps/client/src/features/0025-appearance/protocol.rs` | 80.84% | 115 |
| `apps/client/src/play/session_stepper.rs` | 100.00% | 107 |
| `apps/client/src/features/0087-pvp-expert/protocol.rs` | 80.81% | 100 |
| `apps/client/src/play/session_initialize.rs` | 99.67% | 100 |
| `apps/client/src/features/0008-achievement-notices/protocol.rs` | 100.00% | 98 |
| `apps/client/src/features/0062-stash/protocol.rs` | 95.56% | 98 |
| `crates/client-runtime/src/features/0017-attack/protocol.rs` | 8.62% | 91 |
| `apps/client/src/device_login/revocation_journal.rs` | 87.90% | 84 |
| `apps/client/src/features/0067-bestiary-charm-progression/protocol.rs` | 73.33% | 79 |
| `apps/client/src/device_login/revocation_journal/sign_out.rs` | 81.15% | 70 |
| `crates/client-ui/src/features/0014-container-tree/state/pages.rs` | 65.91% | 70 |
| `apps/client/src/features/0148-wheel-allocation/presets.rs` | 69.20% | 65 |
| `apps/client/src/play/mailbox/logout/feature_decoders.rs` | 82.04% | 64 |
| `apps/client/src/features/0007-chat/console.rs` | 91.93% | 62 |
| `apps/client/src/features/local-spell-action-bar/assignments.rs` | 88.40% | 60 |
| `apps/client/src/features/0067-bestiary-charm-progression/input/catalogue.rs` | 47.59% | 56 |
| `apps/client/src/features/local-spell-action-bar/view.rs` | 78.61% | 56 |
| `apps/client/src/device_login/vault_secret_service.rs` | 79.61% | 54 |
| `apps/client/src/features/0014-container-tree/input.rs` | 50.83% | 54 |
| `apps/client/src/features/local-account-services/test_server/http.rs` | 95.65% | 52 |
| `apps/client/src/features/local-reference-preferences/screenshot_backlog.rs` | 75.39% | 52 |
| `crates/client-runtime/src/features/0081-npc-shop/protocol.rs` | 62.18% | 50 |
| `apps/client/src/features/local-world-view/world.rs` | 95.45% | 49 |
| `apps/client/src/play/resource_hud.rs` | 86.28% | 47 |
| `apps/client/src/features/0017-attack/editor.rs` | 88.37% | 46 |
| `crates/client-ui/src/features/0063-market/state/details.rs` | 58.55% | 46 |
| `crates/client-ui/src/features/0010-analyser/state/party.rs` | 58.07% | 45 |
| `apps/client/src/features/0010-analyser/input.rs` | 67.06% | 44 |
| `crates/client-runtime/src/features/0037-depot/protocol.rs` | 78.08% | 43 |
| `apps/client/src/features/local-reference-preferences/settings_actions.rs` | 91.92% | 42 |
| `apps/client/src/features/0199-cyclopedia-character/input.rs` | 82.44% | 41 |
| `crates/client-runtime/src/features/0224-boss-rewards/protocol.rs` | 88.55% | 41 |
| `apps/client/src/features/local-reference-preferences/store.rs` | 95.00% | 40 |
| `apps/client/src/device_login/attempt.rs` | 95.67% | 39 |
| `apps/client/src/device_login.rs` | 85.08% | 38 |
| `apps/client/src/features/local-reference-preferences/screenshot_pvp.rs` | 5.56% | 38 |
| `crates/client-ui/src/features/0067-bestiary-charm-progression/state/selector.rs` | 81.89% | 38 |
| `apps/client/src/features/local-coin-shop/controller.rs` | 92.51% | 37 |
| `apps/client/src/native_entry.rs` | 93.31% | 37 |
| `apps/client/src/native_entry/config.rs` | 93.66% | 37 |
| `crates/client-ui/src/features/0049-house/view.rs` | 89.52% | 36 |
| `crates/client-ui/src/features/0148-wheel-allocation/settings.rs` | 74.72% | 36 |
| `apps/client/src/features/0011-world-interaction/input.rs` | 84.58% | 35 |
| `crates/client-ui/src/features/0010-analyser/protocol.rs` | 74.32% | 35 |
| `apps/client/src/crash_report/local_log.rs` | 82.16% | 34 |
| `apps/client/src/features/local-account-services/mod.rs` | 90.65% | 34 |
| `crates/client-ui/src/features/0081-npc-shop/state.rs` | 95.22% | 34 |
| `crates/renderer/src/batch.rs` | 97.30% | 34 |
| `apps/client/src/cast_watch/mod.rs` | 47.66% | 33 |
| `apps/client/src/features/0040-guild/view.rs` | 58.76% | 33 |
| `apps/client/src/features/0049-house/input.rs` | 83.80% | 33 |
| `crates/input-platform/src/adapter.rs` | 95.44% | 33 |
| `apps/client/src/crash_report.rs` | 62.40% | 32 |
| `apps/client/src/features/0006-world-spatial-entities/cache.rs` | 95.56% | 32 |
| `apps/client/src/features/local-death-respawn/protocol.rs` | 98.25% | 32 |
| `apps/client/src/features/local-minimap/state.rs` | 95.38% | 32 |
| `apps/client/src/native_entry/authorize.rs` | 89.95% | 32 |
| `apps/client/src/play/hud_layout.rs` | 88.48% | 32 |
| `crates/client-assets/src/tibia_graphics.rs` | 85.76% | 32 |
| `apps/client/src/features/0004-item-view-move/input.rs` | 72.29% | 31 |
| `apps/client/src/features/0097-character-info/view.rs` | 21.74% | 31 |
| `apps/client/src/features/0274-loyalty-skills/layout.rs` | 60.00% | 31 |
| `apps/client/src/device_login/vault.rs` | 79.17% | 30 |
| `apps/client/src/features/0287-actor-spell-catalog/book.rs` | 88.89% | 30 |
| `apps/client/src/play/subarea.rs` | 5.13% | 30 |
| `apps/client/src/features/local-reference-preferences/bar_hotkeys.rs` | 87.93% | 29 |
| `apps/client/src/features/local-spell-action-bar/input.rs` | 85.68% | 29 |
| `apps/client/src/reentry/device.rs` | 93.84% | 29 |
| `crates/client-runtime/src/features/local-spell-action-bar/protocol.rs` | 93.15% | 29 |
| `apps/client/src/features/0016-quest-log/input.rs` | 48.65% | 28 |
| `apps/client/src/features/0067-bestiary-charm-progression/input/selector.rs` | 85.11% | 28 |
| `apps/client/src/features/0150-house-podium/protocol.rs` | 84.89% | 28 |
| `apps/client/src/features/0195-weapon-proficiency/registered.rs` | 83.65% | 28 |
| `apps/client/src/features/0199-cyclopedia-character/protocol.rs` | 87.09% | 28 |
| `apps/client/src/lib.rs` | 73.00% | 28 |
| `crates/client-runtime/src/features/0049-house/protocol.rs` | 96.99% | 28 |
| `apps/client/src/features/0043-vip/account.rs` | 88.20% | 27 |
| `apps/client/src/features/0195-weapon-proficiency/receipt.rs` | 92.11% | 27 |
| `apps/client/src/features/0287-actor-spell-catalog/archive.rs` | 98.68% | 27 |
| `apps/client/src/features/local-minimap/transfer.rs` | 89.27% | 27 |
| `apps/client/src/updater.rs` | 30.86% | 27 |
| `crates/client-runtime/src/features/0040-guild/protocol.rs` | 63.64% | 27 |
| `crates/client-ui/src/features/0007-chat/state.rs` | 93.68% | 27 |
| `crates/client-ui/src/features/0037-depot/view.rs` | 87.50% | 27 |
| `crates/client-ui/src/features/0154-store/protocol.rs` | 88.82% | 27 |
| `crates/client-ui/src/features/0199-cyclopedia-character/protocol/prepared.rs` | 81.75% | 27 |
| `crates/input-actions/src/semantic.rs` | 75.85% | 27 |
| `apps/client/src/features/0154-store/input.rs` | 65.84% | 26 |
| `apps/client/src/features/local-spell-action-bar/item_actions.rs` | 89.95% | 26 |
| `apps/client/src/package_integrity.rs` | 92.80% | 26 |
| `crates/client-ui/src/features/0010-analyser/state/party_import.rs` | 92.96% | 26 |
| `crates/client-ui/src/features/0010-analyser/view.rs` | 93.83% | 26 |
| `crates/client-ui/src/features/0067-bestiary-charm-progression/view.rs` | 86.67% | 26 |
| `crates/client-ui/src/features/0199-cyclopedia-character/protocol/decode.rs` | 97.93% | 26 |
| `apps/client/src/features/0042-party/input.rs` | 76.80% | 25 |
| `apps/client/src/features/0195-weapon-proficiency/input.rs` | 66.16% | 25 |
| `apps/client/src/features/0230-browse-field/protocol.rs` | 97.22% | 25 |
| `apps/client/src/features/0500-server-info/protocol.rs` | 85.71% | 25 |
| `crates/client-runtime/src/features/0060-player-trade/protocol.rs` | 8.00% | 25 |
| `crates/client-ui/src/features/0068-imbue/state/equipment_tracker.rs` | 82.14% | 25 |
| `crates/client-ui/src/features/0199-cyclopedia-character/state/gallery.rs` | 82.20% | 25 |
| `apps/client/src/features/0062-stash/exchange.rs` | 89.26% | 24 |
| `apps/client/src/features/0117-boss-encounter/input.rs` | 87.01% | 24 |
| `apps/client/src/features/0134-party-skull/pvp_status.rs` | 98.26% | 24 |
| `apps/client/src/features/0250-hireling-management/view.rs` | 68.67% | 24 |
| `apps/client/src/features/local-reference-preferences/performance.rs` | 98.06% | 24 |
| `apps/client/src/features/local-reference-preferences/screenshot.rs` | 83.51% | 24 |
| `crates/client-assets/src/sheets.rs` | 82.20% | 24 |
| `crates/client-runtime/src/features/0043-vip/protocol.rs` | 76.92% | 24 |
| `crates/renderer/src/world.rs` | 94.74% | 24 |
| `apps/client/src/features/0023-presentation/state.rs` | 91.91% | 23 |
| `apps/client/src/features/local-minimap/state/markers.rs` | 88.97% | 23 |
| `apps/client/src/map.rs` | 90.76% | 23 |
| `crates/client-ui/src/components/bulletin.rs` | 87.50% | 23 |
| `crates/client-ui/src/features/0009-highscores/view.rs` | 94.67% | 23 |
| `crates/client-ui/src/features/0057-cyclopedia-map/view/region_atlas.rs` | 97.79% | 23 |
| `crates/client-ui/src/features/0098-quick-loot/view.rs` | 88.00% | 23 |
| `crates/renderer/src/lib.rs` | 74.72% | 23 |
| `apps/client/src/features/0011-world-interaction/scene.rs` | 96.15% | 22 |
| `apps/client/src/features/0015-item-use/input.rs` | 87.70% | 22 |
| `apps/client/src/features/0042-party/registered.rs` | 85.07% | 22 |
| `apps/client/src/features/0170-arena/view.rs` | 50.39% | 22 |
| `apps/client/src/play/tests_marker_scope.rs` | 94.10% | 22 |
| `crates/client-ui/src/features/0081-npc-shop/state/options.rs` | 80.25% | 22 |
| `crates/client-ui/src/features/0595-combat-occurrences/protocol.rs` | 21.79% | 22 |
| `apps/client/src/atomic_file.rs` | 91.38% | 21 |
| `apps/client/src/features/0003-npc-service/input.rs` | 63.89% | 21 |
| `apps/client/src/features/0017-attack/metadata.rs` | 98.18% | 21 |
| `apps/client/src/features/0017-attack/preferences.rs` | 97.42% | 21 |
| `apps/client/src/features/0042-party/protocol.rs` | 95.54% | 21 |
| `apps/client/src/features/0062-stash/input.rs` | 78.41% | 21 |
| `apps/client/src/features/0115-mail/form.rs` | 60.00% | 21 |
| `apps/client/src/features/0132-inspection/input.rs` | 52.22% | 21 |
| `apps/client/src/features/local-coin-shop/mod.rs` | 88.44% | 21 |
| `apps/client/src/features/local-native-login/mod.rs` | 93.48% | 21 |
| `apps/client/src/features/local-world-view/view.rs` | 89.47% | 21 |
| `apps/client/src/reentry.rs` | 95.24% | 21 |
| `crates/client-runtime/src/lib.rs` | 87.93% | 21 |
| `crates/client-ui/src/features/0063-market/state.rs` | 84.68% | 21 |
| `apps/client/src/features/0179-hotkey-equip/view.rs` | 19.18% | 20 |
| `apps/client/src/features/local-account-services/history.rs` | 98.81% | 20 |
| `apps/client/src/features/local-reference-preferences/chat_context.rs` | 97.42% | 20 |
| `crates/client-ui/src/features/0001-bestiary-charms/view.rs` | 94.44% | 20 |
| `crates/client-ui/src/features/0250-hireling-management/view.rs` | 100.00% | 20 |
| `apps/client/src/features/0010-analyser/input/party_import.rs` | 57.55% | 19 |
| `apps/client/src/features/0063-market/input.rs` | 92.50% | 19 |
| `apps/client/src/features/0068-imbue/input.rs` | 72.44% | 19 |
| `apps/client/src/features/0148-wheel-allocation/gem_presentation.rs` | 58.51% | 19 |
| `apps/client/src/features/0154-store/receipt.rs` | 93.51% | 19 |
| `apps/client/src/features/0197-cyclopedia-tracker/input.rs` | 44.55% | 19 |
| `apps/client/src/features/0232-team-finder-members/input.rs` | 83.67% | 19 |
| `apps/client/src/features/local-minimap/view.rs` | 87.94% | 19 |
| `apps/client/src/features/local-reference-preferences/shortcuts.rs` | 99.19% | 19 |
| `crates/client-runtime/src/features/0182-daily-reward/protocol.rs` | 60.00% | 19 |
| `crates/client-ui/src/features/0042-party/state.rs` | 90.00% | 19 |
| `crates/client-ui/src/features/0618-actor-cooldown-deltas/view.rs` | 88.89% | 19 |
| `apps/client/src/features/0017-attack/input.rs` | 94.67% | 18 |
| `apps/client/src/features/0076-player-report/protocol.rs` | 54.22% | 18 |
| `apps/client/src/features/0080-chat-private-channel/view.rs` | 20.78% | 18 |
| `apps/client/src/features/0132-inspection/input/catalogue.rs` | 66.85% | 18 |
| `apps/client/src/features/0148-wheel-allocation/tibia_codes.rs` | 0.00% | 18 |
| `apps/client/src/features/0276-condition-status/protocol.rs` | 57.69% | 18 |
| `apps/client/src/features/0384-mechanics-status/protocol.rs` | 57.69% | 18 |
| `apps/client/src/features/local-account-achievements/view.rs` | 5.73% | 18 |
| `apps/client/src/features/local-account-services/controller.rs` | 88.94% | 18 |
| `apps/client/src/features/local-reference-preferences/store/publication.rs` | 98.04% | 18 |
| `crates/client-runtime/src/combat.rs` | 64.86% | 18 |
| `crates/client-runtime/src/features/0063-market/protocol.rs` | 0.00% | 18 |
| `crates/client-runtime/src/features/0068-imbue/protocol.rs` | 0.00% | 18 |
| `crates/client-runtime/src/features/0072-task-board/protocol.rs` | 50.85% | 18 |
| `crates/client-ui/src/components/console_display.rs` | 85.48% | 18 |
| `crates/client-ui/src/components/modal_dialogs.rs` | 95.78% | 18 |
| `crates/client-ui/src/features/0042-party/protocol.rs` | 88.16% | 18 |
| `crates/client-ui/src/features/0049-house/state.rs` | 70.15% | 18 |
| `crates/client-ui/src/features/0057-cyclopedia-map/view/atlas.rs` | 80.95% | 18 |
| `crates/client-ui/src/features/0067-bestiary-charm-progression/state/browser.rs` | 77.78% | 18 |
| `crates/client-ui/src/features/0199-cyclopedia-character/state/items.rs` | 84.11% | 18 |
| `apps/client/src/cast_watch/picture.rs` | 64.84% | 17 |
| `apps/client/src/features/0039-timed-item/input.rs` | 85.00% | 17 |
| `apps/client/src/features/0076-player-report/input.rs` | 84.96% | 17 |
| `apps/client/src/features/0099-guildhall/input.rs` | 86.51% | 17 |
| `apps/client/src/features/0259-chat-public-channels/view.rs` | 5.26% | 17 |
| `apps/client/src/features/local-minimap/scene.rs` | 98.34% | 17 |
| `apps/client/src/features/local-reference-preferences/bindings.rs` | 94.98% | 17 |
| `apps/client/src/features/local-reference-preferences/store/item_keys.rs` | 90.55% | 17 |
| `crates/client-assets/src/window.rs` | 90.30% | 17 |
| `crates/client-runtime/src/features/0011-world-interaction/protocol.rs` | 84.16% | 17 |
| `crates/client-ui/src/features/0009-highscores/protocol.rs` | 78.44% | 17 |
| `crates/client-ui/src/features/0010-analyser/state/bosses.rs` | 83.75% | 17 |
| `crates/client-ui/src/features/0010-analyser/state/tracking.rs` | 90.21% | 17 |
| `crates/client-ui/src/features/0148-wheel-allocation/protocol.rs` | 92.59% | 17 |
| `crates/client-ui/src/features/0148-wheel-allocation/view.rs` | 93.01% | 17 |
| `apps/client/src/features/0016-quest-log/protocol.rs` | 83.46% | 16 |
| `apps/client/src/features/0016-quest-log/view.rs` | 53.73% | 16 |
| `apps/client/src/features/0060-player-trade/input.rs` | 54.26% | 16 |
| `apps/client/src/features/0512-channel-switch/input.rs` | 97.52% | 16 |
| `apps/client/src/features/local-reference-preferences/miscellaneous.rs` | 87.41% | 16 |
| `apps/client/src/play/capture_test_support.rs` | 4.32% | 16 |
| `crates/client-runtime/src/features/0140-prey/protocol.rs` | 35.71% | 16 |
| `crates/client-simulation/src/movement.rs` | 100.00% | 16 |
| `crates/client-simulation/src/scene.rs` | 100.00% | 16 |
| `crates/client-ui/src/features/0016-quest-log/state.rs` | 76.47% | 16 |
| `crates/client-ui/src/features/0067-bestiary-charm-progression/state/charm_browser.rs` | 80.00% | 16 |
| `apps/client/src/device_login/revocation_intent.rs` | 86.27% | 15 |
| `apps/client/src/features/0019-world-light/scene.rs` | 94.77% | 15 |
| `apps/client/src/features/0097-character-info/protocol.rs` | 86.08% | 15 |
| `apps/client/src/features/0147-exiva-settings/view.rs` | 41.89% | 15 |
| `apps/client/src/features/local-premium/mod.rs` | 88.60% | 15 |
| `apps/client/src/updater/install.rs` | 86.42% | 15 |
| `crates/client-runtime/src/connection.rs` | 91.23% | 15 |
| `crates/client-runtime/src/features/0014-container-tree/protocol.rs` | 54.55% | 15 |
| `crates/client-ui-bevy/src/lib.rs` | 96.39% | 15 |
| `crates/client-ui/src/features/0067-bestiary-charm-progression/state.rs` | 75.00% | 15 |
| `crates/input-actions/src/physical.rs` | 93.38% | 15 |
| `apps/client/src/bulletin.rs` | 67.57% | 14 |
| `apps/client/src/features/0055-guild-bank/protocol.rs` | 88.44% | 14 |
| `apps/client/src/features/0081-npc-shop/input.rs` | 96.33% | 14 |
| `apps/client/src/features/0225-boss-difficulty/view.rs` | 14.55% | 14 |
| `apps/client/src/features/local-coin-shop/launcher.rs` | 93.33% | 14 |
| `apps/client/src/features/local-native-login/persistence.rs` | 61.40% | 14 |
| `apps/client/src/features/local-reference-preferences/session_options.rs` | 91.46% | 14 |
| `apps/client/src/features/local-spell-action-bar/hotkeys.rs` | 89.23% | 14 |
| `apps/client/src/features/local-spell-action-bar/item_cooldowns.rs` | 93.57% | 14 |
| `apps/client/src/native_entry/topology.rs` | 70.37% | 14 |
| `apps/client/src/play/tests_marker_scope/wire_handoff.rs` | 93.97% | 14 |
| `apps/client/src/screenshots.rs` | 86.61% | 14 |
| `crates/client-assets/src/appearance_methods_1.rs` | 89.52% | 14 |
| `crates/client-runtime/src/features/0004-item-view-move/protocol.rs` | 71.88% | 14 |
| `crates/client-ui/src/features/0001-bestiary-charms/protocol.rs` | 99.02% | 14 |
| `apps/client/src/features/0009-highscores/protocol.rs` | 76.80% | 13 |
| `apps/client/src/features/0013-paced-movement/protocol.rs` | 88.19% | 13 |
| `apps/client/src/features/0023-presentation/view/methods.rs` | 95.85% | 13 |
| `apps/client/src/features/0057-cyclopedia-map/protocol.rs` | 85.80% | 13 |
| `apps/client/src/features/0103-guild-war/protocol.rs` | 92.39% | 13 |
| `apps/client/src/features/0182-daily-reward/input.rs` | 63.53% | 13 |
| `apps/client/src/features/0199-cyclopedia-character/view/sanctions.rs` | 28.57% | 13 |
| `apps/client/src/features/0445-house-furniture-rotation/view.rs` | 13.95% | 13 |
| `apps/client/src/features/0451-personal-map-marks/protocol.rs` | 95.29% | 13 |
| `apps/client/src/features/local-death-respawn/view.rs` | 99.23% | 13 |
| `apps/client/src/features/local-premium/game_play.rs` | 74.55% | 13 |
| `apps/client/src/native_entry/world_info.rs` | 66.07% | 13 |
| `crates/client-ui/src/features/0037-depot/protocol.rs` | 83.78% | 13 |
| `crates/client-ui/src/features/0605-actor-live-state/state.rs` | 96.23% | 13 |
| `apps/client/src/features/0006-world-spatial-entities/scene.rs` | 96.46% | 12 |
| `apps/client/src/features/0049-house/input/ownership.rs` | 86.36% | 12 |
| `apps/client/src/features/0057-cyclopedia-map/input/exchange.rs` | 93.80% | 12 |
| `apps/client/src/features/0068-imbue/input/tracker.rs` | 70.13% | 12 |
| `apps/client/src/features/0098-quick-loot/input.rs` | 57.78% | 12 |
| `apps/client/src/features/0115-mail/protocol.rs` | 92.73% | 12 |
| `apps/client/src/features/0132-inspection/input/related.rs` | 0.00% | 12 |
| `apps/client/src/features/0207-house-furniture-wrap/view.rs` | 21.43% | 12 |
| `apps/client/src/features/0277-rest-status/protocol.rs` | 69.81% | 12 |
| `apps/client/src/features/0278-battle-instinct-status/protocol.rs` | 72.41% | 12 |
| `apps/client/src/features/0280-party-effects/protocol.rs` | 58.46% | 12 |
| `apps/client/src/features/local-character-selection/mod.rs` | 97.75% | 12 |
| `apps/client/src/features/local-minimap/input.rs` | 55.00% | 12 |
| `apps/client/src/features/local-reference-preferences/preference_validation.rs` | 88.48% | 12 |
| `apps/client/src/play/tests_audit.rs` | 92.86% | 12 |
| `apps/client/src/play/tests_marker_scope/wire_handoff/server_details.rs` | 94.14% | 12 |
| `apps/client/src/play/wire_frame.rs` | 98.58% | 12 |
| `crates/client-assets/src/catalog.rs` | 73.74% | 12 |
| `crates/client-assets/src/world.rs` | 82.00% | 12 |
| `crates/client-runtime/src/cursor_spell.rs` | 0.00% | 12 |
| `crates/client-runtime/src/features/0016-quest-log/protocol.rs` | 78.95% | 12 |
| `crates/client-runtime/src/features/0233-player-typing/protocol.rs` | 0.00% | 12 |
| `crates/client-runtime/src/raw_feature.rs` | 32.43% | 12 |
| `crates/client-ui/src/features/0060-player-trade/state/picker.rs` | 97.16% | 12 |
| `crates/client-ui/src/features/0067-bestiary-charm-progression/state/catalogue.rs` | 78.50% | 12 |
| `crates/client-ui/src/features/0199-cyclopedia-character/view.rs` | 90.39% | 12 |
| `crates/client-ui/src/features/0447-imbuement-details/protocol.rs` | 55.04% | 12 |
| `apps/client/src/features/0013-paced-movement/input.rs` | 97.53% | 11 |
| `apps/client/src/features/0014-container-tree/input/bulk.rs` | 91.67% | 11 |
| `apps/client/src/features/0025-appearance/view/memorial.rs` | 54.41% | 11 |
| `apps/client/src/features/0055-guild-bank/input.rs` | 89.71% | 11 |
| `apps/client/src/features/0057-cyclopedia-map/input/atlas.rs` | 65.57% | 11 |
| `apps/client/src/features/0063-market/protocol/details.rs` | 58.51% | 11 |
| `apps/client/src/features/0067-bestiary-charm-progression/input.rs` | 86.52% | 11 |
| `apps/client/src/features/0115-mail/input.rs` | 82.19% | 11 |
| `apps/client/src/features/0154-store/protocol.rs` | 68.89% | 11 |
| `apps/client/src/features/0207-house-furniture-wrap/protocol.rs` | 73.64% | 11 |
| `apps/client/src/features/0287-actor-spell-catalog/view.rs` | 63.64% | 11 |
| `apps/client/src/features/0290-cast-control/view.rs` | 5.36% | 11 |
| `apps/client/src/features/0381-potion-durations/protocol.rs` | 60.29% | 11 |
| `apps/client/src/features/0450-server-modal/protocol/exchange.rs` | 96.40% | 11 |
| `apps/client/src/features/0502-actor-motion/protocol.rs` | 24.07% | 11 |
| `apps/client/src/features/local-account-achievements/protocol.rs` | 90.73% | 11 |
| `apps/client/src/features/local-account-services/status_lookup.rs` | 100.00% | 11 |
| `apps/client/src/features/local-reference-preferences/custom_dispatch.rs` | 88.62% | 11 |
| `apps/client/src/features/local-reference-preferences/frames.rs` | 98.52% | 11 |
| `apps/client/src/features/local-reference-preferences/profile_contexts.rs` | 94.12% | 11 |
| `apps/client/src/features/local-spell-action-bar/amount.rs` | 90.62% | 11 |
| `apps/client/src/play/mailbox/logout/registry.rs` | 92.56% | 11 |
| `apps/client/src/play/mailbox/operations.rs` | 99.58% | 11 |
| `apps/client/src/play/tests_additional.rs` | 87.76% | 11 |
| `crates/client-ui/src/features/0016-quest-log/state/tracker.rs` | 94.01% | 11 |
| `crates/client-ui/src/features/0016-quest-log/view/list.rs` | 63.95% | 11 |
| `crates/client-ui/src/features/0057-cyclopedia-map/state.rs` | 97.18% | 11 |
| `crates/client-ui/src/features/0152-item-forge/state/selection.rs` | 87.68% | 11 |
| `crates/client-ui/src/features/0154-store/protocol/extensions.rs` | 41.46% | 11 |
| `crates/client-ui/src/features/0154-store/state/browser.rs` | 65.80% | 11 |
| `crates/client-ui/src/features/0513-social-channel/protocol.rs` | 100.00% | 11 |
| `crates/client-ui/src/features/0600-player-status/state.rs` | 96.77% | 11 |
| `apps/client/src/about.rs` | 92.50% | 10 |
| `apps/client/src/features/0025-appearance/input.rs` | 88.71% | 10 |
| `apps/client/src/features/0039-timed-item/view.rs` | 75.76% | 10 |
| `apps/client/src/features/0067-bestiary-charm-progression/input/charm_browser.rs` | 76.84% | 10 |
| `apps/client/src/features/0081-npc-shop/weights.rs` | 0.00% | 10 |
| `apps/client/src/features/0082-creature-push/input.rs` | 92.54% | 10 |
| `apps/client/src/features/0097-character-info/input.rs` | 74.32% | 10 |
| `apps/client/src/features/0115-mail/view.rs` | 26.09% | 10 |
| `apps/client/src/features/0117-boss-encounter/view.rs` | 27.59% | 10 |
| `apps/client/src/features/0150-house-podium/view.rs` | 72.37% | 10 |
| `apps/client/src/features/0154-store/input/gift.rs` | 90.30% | 10 |
| `apps/client/src/features/0165-hireling/view.rs` | 82.61% | 10 |
| `apps/client/src/features/0182-daily-reward/view.rs` | 33.33% | 10 |
| `apps/client/src/features/0450-server-modal/protocol/bridge.rs` | 80.46% | 10 |
| `apps/client/src/features/local-account-services/session.rs` | 100.00% | 10 |
| `apps/client/src/features/local-character-selection/training.rs` | 98.75% | 10 |
| `apps/client/src/features/local-reference-preferences/capture_backlog.rs` | 97.87% | 10 |
| `apps/client/src/features/local-reference-preferences/profiles.rs` | 95.92% | 10 |
| `apps/client/src/features/local-reference-preferences/ui_geometry.rs` | 94.12% | 10 |
| `apps/client/src/features/local-spell-action-bar/layout.rs` | 91.24% | 10 |
| `apps/client/src/features/local-spell-action-bar/protocol.rs` | 94.33% | 10 |
| `apps/client/src/input.rs` | 97.10% | 10 |
| `apps/client/src/native_entry/admitted.rs` | 100.00% | 10 |
| `apps/client/src/play/tests_audit_resources.rs` | 85.40% | 10 |
| `apps/client/src/play/tests_marker_scope/cyclopedia_lifecycle.rs` | 82.26% | 10 |
| `apps/client/src/play/tests_marker_scope/wire_handoff/house_scope.rs` | 93.40% | 10 |
| `crates/client-assets/src/store.rs` | 84.35% | 10 |
| `crates/client-runtime/src/features/0042-party/protocol.rs` | 63.25% | 10 |
| `crates/client-runtime/src/features/0064-target-move/protocol.rs` | 100.00% | 10 |
| `crates/client-runtime/src/features/0148-wheel-allocation/protocol.rs` | 87.41% | 10 |
| `crates/client-runtime/src/features/0165-hireling/protocol.rs` | 100.00% | 10 |
| `crates/client-simulation/src/world.rs` | 100.00% | 10 |
| `crates/client-ui/src/features/0007-chat/state/clear.rs` | 16.33% | 10 |
| `crates/client-ui/src/features/0011-world-interaction/input.rs` | 95.17% | 10 |
| `crates/client-ui/src/features/0025-appearance/state.rs` | 86.67% | 10 |
| `crates/client-ui/src/features/0040-guild/mod.rs` | 85.04% | 10 |
| `crates/client-ui/src/features/0072-task-board/state/fights.rs` | 90.20% | 10 |
| `crates/client-ui/src/features/0147-exiva-settings/view.rs` | 81.25% | 10 |
| `crates/client-ui/src/features/0195-weapon-proficiency/view/presentation.rs` | 92.52% | 10 |
| `crates/client-ui/src/features/0224-boss-rewards/view.rs` | 97.06% | 10 |
| `crates/client-ui/src/features/0605-actor-live-state/view.rs` | 0.00% | 10 |
| `apps/client/src/features/0006-world-spatial-entities/view.rs` | 96.43% | 9 |
| `apps/client/src/features/0014-container-tree/input/bulk_exchange.rs` | 96.12% | 9 |
| `apps/client/src/features/0039-timed-item/protocol.rs` | 90.83% | 9 |
| `apps/client/src/features/0054-training/input.rs` | 92.19% | 9 |
| `apps/client/src/features/0099-guildhall/view.rs` | 84.62% | 9 |
| `apps/client/src/features/0134-party-skull/protocol.rs` | 92.68% | 9 |
| `apps/client/src/features/0224-boss-rewards/view.rs` | 92.31% | 9 |
| `apps/client/src/features/0230-browse-field/up.rs` | 60.00% | 9 |
| `apps/client/src/features/0250-hireling-management/input/configuration.rs` | 79.82% | 9 |
| `apps/client/src/features/0279-skill-progress/protocol.rs` | 98.63% | 9 |
| `apps/client/src/features/0287-actor-spell-catalog/input.rs` | 96.47% | 9 |
| `apps/client/src/features/0291-cast-chat/view.rs` | 9.68% | 9 |
| `apps/client/src/features/0512-channel-switch/exchange.rs` | 87.95% | 9 |
| `apps/client/src/features/local-reference-preferences/action_bar.rs` | 97.78% | 9 |
| `apps/client/src/features/local-reference-preferences/boss_capture.rs` | 83.82% | 9 |
| `apps/client/src/features/local-reference-preferences/help.rs` | 83.87% | 9 |
| `apps/client/src/features/local-web-links/mod.rs` | 84.31% | 9 |
| `apps/client/src/scene.rs` | 97.47% | 9 |
| `crates/client-ui/src/features/0007-chat/view.rs` | 89.60% | 9 |
| `crates/client-ui/src/features/0014-container-tree/state.rs` | 98.61% | 9 |
| `crates/client-ui/src/features/0057-cyclopedia-map/view/geometry.rs` | 68.69% | 9 |
| `crates/client-ui/src/features/0117-boss-encounter/protocol.rs` | 75.27% | 9 |
| `crates/client-ui/src/features/0152-item-forge/state/resource_dialog.rs` | 82.07% | 9 |
| `crates/client-ui/src/features/0154-store/state/coin_history.rs` | 81.91% | 9 |
| `crates/client-ui/src/features/0199-cyclopedia-character/protocol.rs` | 90.78% | 9 |
| `crates/client-ui/src/features/0199-cyclopedia-character/protocol/blessings.rs` | 89.66% | 9 |
| `crates/client-ui/src/features/0488-cyclopedia-death-details/protocol.rs` | 59.52% | 9 |
| `apps/client/src/build_info.rs` | 87.61% | 8 |
| `apps/client/src/features/0004-item-view-move/state.rs` | 100.00% | 8 |
| `apps/client/src/features/0006-world-spatial-entities/cache_outfits.rs` | 96.80% | 8 |
| `apps/client/src/features/0006-world-spatial-entities/cache_visuals.rs` | 93.55% | 8 |
| `apps/client/src/features/0008-achievement-notices/view.rs` | 50.00% | 8 |
| `apps/client/src/features/0037-depot/input.rs` | 29.09% | 8 |
| `apps/client/src/features/0049-house/input/exchange.rs` | 80.41% | 8 |
| `apps/client/src/features/0053-world-event/view.rs` | 32.00% | 8 |
| `apps/client/src/features/0054-training/exchange.rs` | 90.20% | 8 |
| `apps/client/src/features/0055-guild-bank/view.rs` | 86.36% | 8 |
| `apps/client/src/features/0057-cyclopedia-map/input.rs` | 85.71% | 8 |
| `apps/client/src/features/0063-market/protocol/hands.rs` | 0.00% | 8 |
| `apps/client/src/features/0064-target-move/input.rs` | 91.13% | 8 |
| `apps/client/src/features/0072-task-board/input.rs` | 80.00% | 8 |
| `apps/client/src/features/0072-task-board/view.rs` | 64.29% | 8 |
| `apps/client/src/features/0076-player-report/bug.rs` | 72.32% | 8 |
| `apps/client/src/features/0081-npc-shop/view.rs` | 57.89% | 8 |
| `apps/client/src/features/0086-house-transfer/exchange.rs` | 90.00% | 8 |
| `apps/client/src/features/0098-quick-loot/view.rs` | 37.50% | 8 |
| `apps/client/src/features/0117-boss-encounter/view/portraits.rs` | 69.77% | 8 |
| `apps/client/src/features/0132-inspection/view.rs` | 47.83% | 8 |
| `apps/client/src/features/0134-party-skull/input.rs` | 76.56% | 8 |
| `apps/client/src/features/0150-house-podium/input.rs` | 95.06% | 8 |
| `apps/client/src/features/0151-daily-boost/view.rs` | 29.63% | 8 |
| `apps/client/src/features/0168-animus-mastery/view.rs` | 33.33% | 8 |
| `apps/client/src/features/0182-daily-reward/returner_exchange.rs` | 94.67% | 8 |
| `apps/client/src/features/0197-cyclopedia-tracker/view.rs` | 27.59% | 8 |
| `apps/client/src/features/0199-cyclopedia-character/input/controls.rs` | 96.12% | 8 |
| `apps/client/src/features/0233-player-typing/input.rs` | 44.19% | 8 |
| `apps/client/src/features/0240-chat-party-room/protocol.rs` | 83.33% | 8 |
| `apps/client/src/features/0240-chat-party-room/view.rs` | 40.00% | 8 |
| `apps/client/src/features/0290-cast-control/input.rs` | 72.55% | 8 |
| `apps/client/src/features/0445-house-furniture-rotation/protocol.rs` | 84.00% | 8 |
| `apps/client/src/features/0451-personal-map-marks/scene.rs` | 98.17% | 8 |
| `apps/client/src/features/0502-actor-motion/scene.rs` | 100.00% | 8 |
| `apps/client/src/features/local-lens-help/view.rs` | 84.91% | 8 |
| `apps/client/src/features/local-reference-preferences/status_order.rs` | 93.33% | 8 |
| `apps/client/src/features/local-world-view/protocol.rs` | 100.00% | 8 |
| `apps/client/src/main.rs` | 63.53% | 8 |
| `apps/client/src/window_layout.rs` | 81.36% | 8 |
| `crates/client-runtime/src/features/0062-stash/protocol.rs` | 73.33% | 8 |
| `crates/client-runtime/src/features/0289-cast-view/protocol.rs` | 82.35% | 8 |
| `crates/client-ui-bevy/src/frames.rs` | 91.41% | 8 |
| `crates/client-ui/src/components/localization/mod.rs` | 79.66% | 8 |
| `crates/client-ui/src/features/0010-analyser/input.rs` | 85.29% | 8 |
| `crates/client-ui/src/features/0063-market/state/coins.rs` | 60.67% | 8 |
| `crates/client-ui/src/features/0063-market/state/details_shortcut.rs` | 31.67% | 8 |
| `crates/client-ui/src/features/0064-target-move/input.rs` | 100.00% | 8 |
| `crates/client-ui/src/features/0081-npc-shop/mod.rs` | 89.68% | 8 |
| `crates/client-ui/src/features/0098-quick-loot/protocol/destinations.rs` | 0.00% | 8 |
| `crates/client-ui/src/features/0117-boss-encounter/input/slots.rs` | 90.00% | 8 |
| `crates/client-ui/src/features/0154-store/state/gift.rs` | 75.10% | 8 |
| `crates/client-ui/src/features/local-spell-action-bar/view/cooldown.rs` | 98.25% | 8 |
| `crates/input-actions/src/router.rs` | 93.18% | 8 |
| `apps/client/src/features/0007-chat/input.rs` | 93.18% | 7 |
| `apps/client/src/features/0010-analyser/protocol.rs` | 72.97% | 7 |
| `apps/client/src/features/0057-cyclopedia-map/view.rs` | 77.42% | 7 |
| `apps/client/src/features/0080-chat-private-channel/input.rs` | 89.47% | 7 |
| `apps/client/src/features/0086-house-transfer/input.rs` | 96.67% | 7 |
| `apps/client/src/features/0140-prey/input.rs` | 54.29% | 7 |
| `apps/client/src/features/0179-hotkey-equip/preferences.rs` | 100.00% | 7 |
| `apps/client/src/features/0207-house-furniture-wrap/input.rs` | 75.76% | 7 |
| `apps/client/src/features/0233-touch-controls/state.rs` | 100.00% | 7 |
| `apps/client/src/features/0445-house-furniture-rotation/input.rs` | 65.91% | 7 |
| `apps/client/src/features/0512-channel-switch/view.rs` | 81.08% | 7 |
| `apps/client/src/features/local-premium/game.rs` | 86.87% | 7 |
| `apps/client/src/features/local-reference-preferences/special.rs` | 75.00% | 7 |
| `apps/client/src/features/local-reference-preferences/utility_actions.rs` | 95.00% | 7 |
| `apps/client/src/play/mailbox/events.rs` | 93.81% | 7 |
| `apps/client/src/play/mailbox/logout/worker.rs` | 91.67% | 7 |
| `apps/client/src/play/tests_marker_scope/presentation_gate.rs` | 95.34% | 7 |
| `apps/client/src/play/tick.rs` | 91.72% | 7 |
| `apps/client/src/traffic.rs` | 93.22% | 7 |
| `crates/client-runtime/src/features/local-spell-action-bar/bar.rs` | 98.98% | 7 |
| `crates/client-ui/src/components/login_queue.rs` | 97.22% | 7 |
| `crates/client-ui/src/components/notifications.rs` | 94.59% | 7 |
| `crates/client-ui/src/features/0003-npc-service/mod.rs` | 93.88% | 7 |
| `crates/client-ui/src/features/0017-attack/state/metadata.rs` | 84.34% | 7 |
| `crates/client-ui/src/features/0049-house/state/ownership.rs` | 85.71% | 7 |
| `crates/client-ui/src/features/0099-guildhall/state.rs` | 97.30% | 7 |
| `crates/client-ui/src/features/0132-inspection/protocol.rs` | 71.30% | 7 |
| `crates/client-ui/src/features/0132-inspection/protocol/catalogue.rs` | 89.76% | 7 |
| `crates/client-ui/src/features/0140-prey/view.rs` | 70.00% | 7 |
| `crates/client-ui/src/features/0148-wheel-allocation/state.rs` | 97.63% | 7 |
| `crates/client-ui/src/features/0148-wheel-allocation/state/gems/atlas.rs` | 98.86% | 7 |
| `crates/client-ui/src/features/0195-weapon-proficiency/protocol.rs` | 91.27% | 7 |
| `crates/client-ui/src/features/0195-weapon-proficiency/view.rs` | 76.30% | 7 |
| `crates/client-ui/src/features/0199-cyclopedia-character/state.rs` | 92.70% | 7 |
| `crates/client-ui/src/features/0233-player-typing/protocol.rs` | 78.33% | 7 |
| `crates/client-ui/src/features/0287-actor-spell-catalog/state.rs` | 100.00% | 7 |
| `crates/client-ui/src/features/0289-cast-view/input.rs` | 73.33% | 7 |
| `crates/client-ui/src/features/0611-cyclopedia-owned-gallery/protocol.rs` | 84.62% | 7 |
| `crates/client-ui/src/features/local-spell-action-bar/input.rs` | 87.50% | 7 |
| `apps/client/src/features/0007-chat/lists.rs` | 82.89% | 6 |
| `apps/client/src/features/0023-presentation/actor_hud.rs` | 98.97% | 6 |
| `apps/client/src/features/0023-presentation/icons.rs` | 85.29% | 6 |
| `apps/client/src/features/0051-staff/view.rs` | 87.50% | 6 |
| `apps/client/src/features/0054-training/protocol.rs` | 91.43% | 6 |
| `apps/client/src/features/0054-training/view.rs` | 86.05% | 6 |
| `apps/client/src/features/0059-house-move-out/input.rs` | 95.65% | 6 |
| `apps/client/src/features/0059-house-move-out/view.rs` | 90.62% | 6 |
| `apps/client/src/features/0060-player-trade/protocol.rs` | 72.22% | 6 |
| `apps/client/src/features/0086-house-transfer/view.rs` | 87.10% | 6 |
| `apps/client/src/features/0087-pvp-expert/input.rs` | 90.91% | 6 |
| `apps/client/src/features/0103-guild-war/input.rs` | 94.23% | 6 |
| `apps/client/src/features/0103-guild-war/view.rs` | 86.67% | 6 |
| `apps/client/src/features/0146-container-sort/input.rs` | 94.64% | 6 |
| `apps/client/src/features/0148-wheel-allocation/input.rs` | 87.50% | 6 |
| `apps/client/src/features/0149-raid-schedule/input.rs` | 92.86% | 6 |
| `apps/client/src/features/0149-raid-schedule/view.rs` | 86.67% | 6 |
| `apps/client/src/features/0152-item-forge/controller.rs` | 58.03% | 6 |
| `apps/client/src/features/0154-store/coin_shop.rs` | 88.98% | 6 |
| `apps/client/src/features/0154-store/native.rs` | 92.31% | 6 |
| `apps/client/src/features/0165-hireling/input.rs` | 86.36% | 6 |
| `apps/client/src/features/0197-cyclopedia-tracker/protocol.rs` | 94.34% | 6 |
| `apps/client/src/features/0233-touch-controls/input.rs` | 89.57% | 6 |
| `apps/client/src/features/0579-familiar-appearance/protocol.rs` | 0.00% | 6 |
| `apps/client/src/features/local-reference-preferences/arcs.rs` | 97.35% | 6 |
| `apps/client/src/features/local-reference-preferences/character_scope.rs` | 86.54% | 6 |
| `apps/client/src/features/local-reference-preferences/control_input.rs` | 95.16% | 6 |
| `apps/client/src/features/local-reference-preferences/defaults.rs` | 100.00% | 6 |
| `apps/client/src/features/local-world-object-overlay/state.rs` | 100.00% | 6 |
| `apps/client/src/play/admission_scene_test.rs` | 90.32% | 6 |
| `apps/client/src/play/tests_audit/logout/consumer_api/review_regressions.rs` | 96.12% | 6 |
| `apps/client/src/play/window_controls.rs` | 76.47% | 6 |
| `crates/client-assets/src/sound.rs` | 95.24% | 6 |
| `crates/client-ui/src/features/0010-analyser/state/drop_alerts.rs` | 55.10% | 6 |
| `crates/client-ui/src/features/0037-depot/state.rs` | 66.67% | 6 |
| `crates/client-ui/src/features/0062-stash/view.rs` | 92.65% | 6 |
| `crates/client-ui/src/features/0063-market/view.rs` | 90.00% | 6 |
| `crates/client-ui/src/features/0068-imbue/input.rs` | 50.00% | 6 |
| `crates/client-ui/src/features/0098-quick-loot/input.rs` | 36.36% | 6 |
| `crates/client-ui/src/features/0117-boss-encounter/view.rs` | 88.48% | 6 |
| `crates/client-ui/src/features/0132-inspection/state.rs` | 96.67% | 6 |
| `crates/client-ui/src/features/0148-wheel-allocation/state/diagram/mod.rs` | 85.11% | 6 |
| `crates/client-ui/src/features/0148-wheel-allocation/state/gems/review.rs` | 94.37% | 6 |
| `crates/client-ui/src/features/0197-cyclopedia-tracker/view.rs` | 62.07% | 6 |
| `crates/client-ui/src/features/0199-cyclopedia-character/input.rs` | 97.06% | 6 |
| `crates/client-ui/src/features/0199-cyclopedia-character/view/profile.rs` | 92.00% | 6 |
| `crates/client-ui/src/features/0232-team-finder-members/state.rs` | 86.96% | 6 |
| `crates/client-ui/src/features/0287-actor-spell-catalog/protocol.rs` | 91.76% | 6 |
| `crates/client-ui/src/features/0483-gem-atelier/protocol.rs` | 92.21% | 6 |
| `crates/client-ui/src/features/0483-gem-atelier/state.rs` | 95.52% | 6 |
| `crates/client-ui/src/features/0502-actor-motion/mod.rs` | 86.67% | 6 |
| `crates/client-ui/src/features/0513-social-channel/view.rs` | 83.33% | 6 |
| `crates/client-ui/src/features/0605-actor-live-state/protocol.rs` | 0.00% | 6 |
| `crates/client-ui/src/features/0667-highscores-loyalty/protocol.rs` | 42.86% | 6 |
| `crates/client-ui/src/features/local-spell-action-bar/view.rs` | 99.04% | 6 |
| `crates/input-actions/src/text.rs` | 66.67% | 6 |
| `apps/client/src/combat_input.rs` | 33.33% | 5 |
| `apps/client/src/crash_report/redaction.rs` | 100.00% | 5 |
| `apps/client/src/device_login/commerce.rs` | 100.00% | 5 |
| `apps/client/src/features/0010-analyser/view.rs` | 97.30% | 5 |
| `apps/client/src/features/0017-attack/view.rs` | 100.00% | 5 |
| `apps/client/src/features/0023-presentation/protocol.rs` | 96.67% | 5 |
| `apps/client/src/features/0023-presentation/view.rs` | 92.31% | 5 |
| `apps/client/src/features/0023-presentation/visual.rs` | 96.48% | 5 |
| `apps/client/src/features/0049-house/state/ownership.rs` | 63.79% | 5 |
| `apps/client/src/features/0063-market/input/coins.rs` | 80.39% | 5 |
| `apps/client/src/features/0068-imbue/protocol.rs` | 81.25% | 5 |
| `apps/client/src/features/0083-channel-list/view.rs` | 100.00% | 5 |
| `apps/client/src/features/0092-zones-nologout/state.rs` | 89.74% | 5 |
| `apps/client/src/features/0151-daily-boost/input.rs` | 66.67% | 5 |
| `apps/client/src/features/0154-store/native/assets.rs` | 90.35% | 5 |
| `apps/client/src/features/0170-arena/input.rs` | 50.00% | 5 |
| `apps/client/src/features/0179-hotkey-equip/native.rs` | 88.89% | 5 |
| `apps/client/src/features/0195-weapon-proficiency/view.rs` | 64.71% | 5 |
| `apps/client/src/features/0225-boss-difficulty/native.rs` | 100.00% | 5 |
| `apps/client/src/features/0230-browse-field/input.rs` | 76.00% | 5 |
| `apps/client/src/features/0240-chat-party-room/input.rs` | 64.00% | 5 |
| `apps/client/src/features/0451-personal-map-marks/caption_font.rs` | 86.67% | 5 |
| `apps/client/src/features/local-cursor-spells/input.rs` | 90.91% | 5 |
| `apps/client/src/features/local-reference-preferences/capture_options.rs` | 97.01% | 5 |
| `apps/client/src/features/local-reference-preferences/panel_sync.rs` | 94.74% | 5 |
| `apps/client/src/features/local-spell-action-bar/multiaction.rs` | 95.83% | 5 |
| `apps/client/src/features/local-spell-action-bar/readiness.rs` | 93.48% | 5 |
| `apps/client/src/play/ordered_step.rs` | 97.40% | 5 |
| `apps/client/src/play/session_adapter/own_actor.rs` | 100.00% | 5 |
| `apps/client/src/support_delivery.rs` | 91.30% | 5 |
| `apps/client/src/tutorial_overlay.rs` | 83.67% | 5 |
| `crates/client-simulation/src/walk.rs` | 98.72% | 5 |
| `crates/client-ui/src/components/console_filters.rs` | 89.53% | 5 |
| `crates/client-ui/src/features/0001-bestiary-charms/state.rs` | 100.00% | 5 |
| `crates/client-ui/src/features/0008-achievement-notices/state.rs` | 100.00% | 5 |
| `crates/client-ui/src/features/0010-analyser/state/measurements.rs` | 93.33% | 5 |
| `crates/client-ui/src/features/0049-house/protocol.rs` | 100.00% | 5 |
| `crates/client-ui/src/features/0062-stash/protocol.rs` | 92.41% | 5 |
| `crates/client-ui/src/features/0076-player-report/state/reasons.rs` | 93.33% | 5 |
| `crates/client-ui/src/features/0115-mail/input/context.rs` | 100.00% | 5 |
| `crates/client-ui/src/features/0152-item-forge/protocol/reply.rs` | 79.29% | 5 |
| `crates/client-ui/src/features/0154-store/input.rs` | 95.12% | 5 |
| `crates/client-ui/src/features/0195-weapon-proficiency/state.rs` | 91.55% | 5 |
| `crates/client-ui/src/features/0199-cyclopedia-character/view/protection.rs` | 96.55% | 5 |
| `crates/client-ui/src/features/0233-player-typing/input.rs` | 78.05% | 5 |
| `crates/client-ui/src/features/0279-skill-progress/view.rs` | 95.00% | 5 |
| `crates/client-ui/src/features/0290-cast-control/mod.rs` | 93.40% | 5 |
| `crates/client-ui/src/features/0384-mechanics-status/view.rs` | 82.69% | 5 |
| `crates/client-ui/src/features/0497-sanction-record/view.rs` | 93.10% | 5 |
| `crates/client-ui/src/features/0512-channel-switch/view.rs` | 94.40% | 5 |
| `crates/input-platform/src/error.rs` | 17.65% | 5 |
| `apps/client/src/device_login/revocation_journal/lock.rs` | 100.00% | 4 |
| `apps/client/src/device_login/test_server.rs` | 93.84% | 4 |
| `apps/client/src/features/0006-world-spatial-entities/cache_graphics.rs` | 100.00% | 4 |
| `apps/client/src/features/0011-world-interaction/state.rs` | 92.68% | 4 |
| `apps/client/src/features/0014-container-tree/state.rs` | 100.00% | 4 |
| `apps/client/src/features/0025-appearance/mount_binding.rs` | 86.27% | 4 |
| `apps/client/src/features/0031-tutorial-notices/protocol.rs` | 100.00% | 4 |
| `apps/client/src/features/0040-guild/input.rs` | 88.00% | 4 |
| `apps/client/src/features/0043-vip/input.rs` | 86.36% | 4 |
| `apps/client/src/features/0051-staff/protocol.rs` | 83.12% | 4 |
| `apps/client/src/features/0072-task-board/input/soulseals.rs` | 92.86% | 4 |
| `apps/client/src/features/0072-task-board/protocol.rs` | 100.00% | 4 |
| `apps/client/src/features/0086-house-transfer/protocol.rs` | 85.51% | 4 |
| `apps/client/src/features/0098-quick-loot/protocol.rs` | 86.92% | 4 |
| `apps/client/src/features/0099-guildhall/protocol.rs` | 86.67% | 4 |
| `apps/client/src/features/0140-prey/protocol.rs` | 90.00% | 4 |
| `apps/client/src/features/0149-raid-schedule/protocol.rs` | 94.29% | 4 |
| `apps/client/src/features/0152-item-forge/input.rs` | 57.14% | 4 |
| `apps/client/src/features/0179-hotkey-equip/input.rs` | 85.48% | 4 |
| `apps/client/src/features/0250-hireling-management/protocol.rs` | 90.48% | 4 |
| `apps/client/src/features/0259-chat-public-channels/input.rs` | 87.50% | 4 |
| `apps/client/src/features/0285-store-purchase-history/input.rs` | 44.44% | 4 |
| `apps/client/src/features/0290-cast-control/protocol.rs` | 93.62% | 4 |
| `apps/client/src/features/0291-cast-chat/input.rs` | 64.15% | 4 |
| `apps/client/src/features/local-account-achievements/input.rs` | 93.94% | 4 |
| `apps/client/src/features/local-reference-preferences/custom_actions.rs` | 100.00% | 4 |
| `apps/client/src/features/local-reference-preferences/store/rebase.rs` | 97.85% | 4 |
| `apps/client/src/play/mailbox/logout/ordered.rs` | 94.74% | 4 |
| `apps/client/src/updater/launcher.rs` | 91.43% | 4 |
| `crates/client-assets/src/wheel_planner.rs` | 0.00% | 4 |
| `crates/client-runtime/src/features/0287-actor-spell-catalog/state.rs` | 69.23% | 4 |
| `crates/client-ui/src/features/0009-highscores/state.rs` | 97.37% | 4 |
| `crates/client-ui/src/features/0010-analyser/view/experience.rs` | 89.66% | 4 |
| `crates/client-ui/src/features/0017-attack/view.rs` | 0.00% | 4 |
| `crates/client-ui/src/features/0021-logout/input.rs` | 88.89% | 4 |
| `crates/client-ui/src/features/0025-appearance/state/memorial.rs` | 100.00% | 4 |
| `crates/client-ui/src/features/0063-market/input.rs` | 97.92% | 4 |
| `crates/client-ui/src/features/0063-market/protocol.rs` | 77.67% | 4 |
| `crates/client-ui/src/features/0117-boss-encounter/view/browser.rs` | 86.07% | 4 |
| `crates/client-ui/src/features/0148-wheel-allocation/state/diagram/view.rs` | 74.36% | 4 |
| `crates/client-ui/src/features/0151-daily-boost/view.rs` | 98.06% | 4 |
| `crates/client-ui/src/features/0152-item-forge/protocol.rs` | 87.97% | 4 |
| `crates/client-ui/src/features/0153-depot-search/input.rs` | 0.00% | 4 |
| `crates/client-ui/src/features/0182-daily-reward/state/details.rs` | 88.71% | 4 |
| `crates/client-ui/src/features/0197-cyclopedia-tracker/input.rs` | 0.00% | 4 |
| `crates/client-ui/src/features/0199-cyclopedia-character/state/protection.rs` | 76.47% | 4 |
| `crates/client-ui/src/features/0240-chat-party-room/input.rs` | 0.00% | 4 |
| `crates/client-ui/src/features/0250-hireling-management/protocol.rs` | 84.68% | 4 |
| `crates/client-ui/src/features/0285-store-purchase-history/state.rs` | 95.00% | 4 |
| `crates/client-ui/src/features/0287-actor-spell-catalog/view.rs` | 94.20% | 4 |
| `crates/client-ui/src/features/0290-cast-control/input.rs` | 0.00% | 4 |
| `crates/client-ui/src/features/0291-cast-chat/input.rs` | 0.00% | 4 |
| `crates/client-ui/src/features/0291-cast-chat/protocol.rs` | 84.75% | 4 |
| `crates/client-ui/src/features/0486-analyser-hit-attribution/protocol.rs` | 100.00% | 4 |
| `crates/client-ui/src/features/0501-trade-details/protocol.rs` | 92.73% | 4 |
| `crates/client-ui/src/features/local-minimap/view.rs` | 98.63% | 4 |
| `crates/client-ui/src/features/local-spell-action-bar/state.rs` | 57.58% | 4 |
| `crates/renderer/src/error.rs` | 0.00% | 4 |
| `crates/renderer/src/graphics.rs` | 60.00% | 4 |
| `apps/client/src/bin/oteryn-launcher.rs` | 89.67% | 3 |
| `apps/client/src/features/0003-npc-service/view.rs` | 100.00% | 3 |
| `apps/client/src/features/0019-world-light/protocol.rs` | 85.71% | 3 |
| `apps/client/src/features/0019-world-light/view.rs` | 97.33% | 3 |
| `apps/client/src/features/0021-logout/protocol.rs` | 94.74% | 3 |
| `apps/client/src/features/0023-presentation/device.rs` | 100.00% | 3 |
| `apps/client/src/features/0023-presentation/resources.rs` | 97.20% | 3 |
| `apps/client/src/features/0023-presentation/ui_sound.rs` | 78.26% | 3 |
| `apps/client/src/features/0025-appearance/view/preview.rs` | 93.57% | 3 |
| `apps/client/src/features/0025-appearance/view/preview_pixels.rs` | 91.49% | 3 |
| `apps/client/src/features/0026-world-weather/protocol.rs` | 66.67% | 3 |
| `apps/client/src/features/0031-tutorial-notices/view.rs` | 87.76% | 3 |
| `apps/client/src/features/0036-chat-guild-room/input.rs` | 100.00% | 3 |
| `apps/client/src/features/0042-party/view.rs` | 100.00% | 3 |
| `apps/client/src/features/0043-vip/view.rs` | 95.45% | 3 |
| `apps/client/src/features/0068-imbue/view.rs` | 92.86% | 3 |
| `apps/client/src/features/0076-player-report/violation.rs` | 71.74% | 3 |
| `apps/client/src/features/0080-chat-private-channel/protocol.rs` | 100.00% | 3 |
| `apps/client/src/features/0146-container-sort/protocol.rs` | 96.97% | 3 |
| `apps/client/src/features/0148-wheel-allocation/wheel_presentation.rs` | 69.23% | 3 |
| `apps/client/src/features/0153-depot-search/input.rs` | 47.83% | 3 |
| `apps/client/src/features/0154-store/view.rs` | 50.00% | 3 |
| `apps/client/src/features/0168-animus-mastery/input.rs` | 80.00% | 3 |
| `apps/client/src/features/0182-daily-reward/protocol.rs` | 100.00% | 3 |
| `apps/client/src/features/0224-boss-rewards/input.rs` | 85.71% | 3 |
| `apps/client/src/features/0233-touch-controls/view.rs` | 97.87% | 3 |
| `apps/client/src/features/0259-chat-public-channels/protocol.rs` | 98.51% | 3 |
| `apps/client/src/features/0274-loyalty-skills/input.rs` | 95.83% | 3 |
| `apps/client/src/features/0274-loyalty-skills/view.rs` | 86.36% | 3 |
| `apps/client/src/features/0350-item-effects/protocol.rs` | 100.00% | 3 |
| `apps/client/src/features/0450-server-modal/view.rs` | 87.14% | 3 |
| `apps/client/src/features/0504-tutorial-vocation/protocol.rs` | 90.00% | 3 |
| `apps/client/src/features/local-reference-preferences/binding_validation.rs` | 96.63% | 3 |
| `apps/client/src/features/local-reference-preferences/localization.rs` | 100.00% | 3 |
| `apps/client/src/features/local-reference-preferences/projection.rs` | 98.21% | 3 |
| `apps/client/src/features/local-reference-preferences/tooltips.rs` | 96.88% | 3 |
| `apps/client/src/features/local-world-object-overlay/protocol.rs` | 95.45% | 3 |
| `apps/client/src/hud_error.rs` | 53.12% | 3 |
| `apps/client/src/native_entry/challenge.rs` | 97.67% | 3 |
| `apps/client/src/play/mailbox/activity_scope.rs` | 97.09% | 3 |
| `apps/client/src/play/tests_audit/logout.rs` | 95.65% | 3 |
| `apps/client/src/play/tests_audit/logout/consumer_api/legacy.rs` | 95.38% | 3 |
| `apps/client/src/play/tests_audit/logout/consumer_api/lifecycle.rs` | 98.12% | 3 |
| `crates/client-runtime/src/features/0287-actor-spell-catalog/protocol.rs` | 91.57% | 3 |
| `crates/client-ui/src/features/0004-item-view-move/state.rs` | 100.00% | 3 |
| `crates/client-ui/src/features/0008-achievement-notices/view.rs` | 93.10% | 3 |
| `crates/client-ui/src/features/0009-highscores/mod.rs` | 100.00% | 3 |
| `crates/client-ui/src/features/0010-analyser/state/items.rs` | 96.84% | 3 |
| `crates/client-ui/src/features/0014-container-tree/protocol.rs` | 66.67% | 3 |
| `crates/client-ui/src/features/0043-vip/mod.rs` | 96.05% | 3 |
| `crates/client-ui/src/features/0057-cyclopedia-map/state/atlas.rs` | 100.00% | 3 |
| `crates/client-ui/src/features/0063-market/state/coins/presentation.rs` | 57.69% | 3 |
| `crates/client-ui/src/features/0068-imbue/mod.rs` | 96.45% | 3 |
| `crates/client-ui/src/features/0072-task-board/input.rs` | 84.38% | 3 |
| `crates/client-ui/src/features/0072-task-board/mod.rs` | 94.44% | 3 |
| `crates/client-ui/src/features/0072-task-board/view.rs` | 91.07% | 3 |
| `crates/client-ui/src/features/0072-task-board/view/soulseals.rs` | 90.48% | 3 |
| `crates/client-ui/src/features/0080-chat-private-channel/protocol.rs` | 83.87% | 3 |
| `crates/client-ui/src/features/0080-chat-private-channel/view.rs` | 88.68% | 3 |
| `crates/client-ui/src/features/0098-quick-loot/protocol.rs` | 71.05% | 3 |
| `crates/client-ui/src/features/0117-boss-encounter/view/catalogue.rs` | 94.59% | 3 |
| `crates/client-ui/src/features/0134-party-skull/state.rs` | 82.54% | 3 |
| `crates/client-ui/src/features/0152-item-forge/protocol/preview.rs` | 75.56% | 3 |
| `crates/client-ui/src/features/0154-store/view.rs` | 86.82% | 3 |
| `crates/client-ui/src/features/0179-hotkey-equip/input.rs` | 100.00% | 3 |
| `crates/client-ui/src/features/0179-hotkey-equip/protocol.rs` | 89.39% | 3 |
| `crates/client-ui/src/features/0182-daily-reward/state.rs` | 100.00% | 3 |
| `crates/client-ui/src/features/0199-cyclopedia-character/protocol/augments.rs` | 85.71% | 3 |
| `crates/client-ui/src/features/0225-boss-difficulty/input.rs` | 75.00% | 3 |
| `crates/client-ui/src/features/0230-browse-field/protocol.rs` | 94.55% | 3 |
| `crates/client-ui/src/features/0276-condition-status/view.rs` | 80.00% | 3 |
| `crates/client-ui/src/features/0287-actor-spell-catalog/state/metadata.rs` | 100.00% | 3 |
| `crates/client-ui/src/features/0371-diagonal-movement/input.rs` | 90.91% | 3 |
| `crates/client-ui/src/features/0504-tutorial-vocation/view.rs` | 100.00% | 3 |
| `crates/client-ui/src/features/0508-inventory-capacity/protocol.rs` | 100.00% | 3 |
| `crates/client-ui/src/features/0576-party-membership-notices/protocol.rs` | 100.00% | 3 |
| `crates/client-ui/src/features/0584-death-and-blessings/protocol.rs` | 50.00% | 3 |
| `crates/client-ui/src/features/0592-party-revoke/protocol.rs` | 85.71% | 3 |
| `crates/client-ui/src/features/local-account-achievements/state/catalog.rs` | 92.00% | 3 |
| `crates/renderer/src/name_text.rs` | 76.47% | 3 |
| `crates/renderer/src/resources.rs` | 89.25% | 3 |
| `apps/client/src/features/0004-item-view-move/view.rs` | 0.00% | 2 |
| `apps/client/src/features/0009-highscores/input.rs` | 90.91% | 2 |
| `apps/client/src/features/0023-presentation/mixer.rs` | 85.42% | 2 |
| `apps/client/src/features/0037-depot/view.rs` | 100.00% | 2 |
| `apps/client/src/features/0049-house/state.rs` | 98.44% | 2 |
| `apps/client/src/features/0051-staff/input.rs` | 88.00% | 2 |
| `apps/client/src/features/0053-world-event/input.rs` | 81.25% | 2 |
| `apps/client/src/features/0057-cyclopedia-map/input/raid_warnings.rs` | 25.00% | 2 |
| `apps/client/src/features/0064-target-move/view.rs` | 100.00% | 2 |
| `apps/client/src/features/0083-channel-list/protocol.rs` | 100.00% | 2 |
| `apps/client/src/features/0092-zones-nologout/view.rs` | 96.00% | 2 |
| `apps/client/src/features/0115-mail/view/dialog_preferences.rs` | 88.89% | 2 |
| `apps/client/src/features/0147-exiva-settings/input.rs` | 82.35% | 2 |
| `apps/client/src/features/0148-wheel-allocation/view.rs` | 100.00% | 2 |
| `apps/client/src/features/0165-hireling/protocol.rs` | 100.00% | 2 |
| `apps/client/src/features/0200-team-finder-leader/input.rs` | 100.00% | 2 |
| `apps/client/src/features/0224-boss-rewards/protocol.rs` | 100.00% | 2 |
| `apps/client/src/features/0225-boss-difficulty/input.rs` | 66.67% | 2 |
| `apps/client/src/features/0250-hireling-management/input.rs` | 84.21% | 2 |
| `apps/client/src/features/0291-cast-chat/protocol.rs` | 55.56% | 2 |
| `apps/client/src/features/0450-server-modal/view/native.rs` | 92.70% | 2 |
| `apps/client/src/features/0462-support-intake/input.rs` | 95.40% | 2 |
| `apps/client/src/features/0512-channel-switch/protocol.rs` | 100.00% | 2 |
| `apps/client/src/features/0667-highscores-loyalty-v2/protocol.rs` | 0.00% | 2 |
| `apps/client/src/features/local-game-notifications/input.rs` | 75.00% | 2 |
| `apps/client/src/features/local-game-notifications/state.rs` | 94.59% | 2 |
| `apps/client/src/features/local-minimap/state/viewport.rs` | 96.55% | 2 |
| `apps/client/src/features/local-reference-preferences/basic.rs` | 100.00% | 2 |
| `apps/client/src/features/local-reference-preferences/diagnostics_options.rs` | 50.00% | 2 |
| `apps/client/src/features/local-reference-preferences/gameplay.rs` | 94.52% | 2 |
| `apps/client/src/features/local-reference-preferences/minimap_transfer.rs` | 93.75% | 2 |
| `apps/client/src/features/local-reference-preferences/presentation.rs` | 96.30% | 2 |
| `apps/client/src/native_entry/coin_shop_entry.rs` | 96.88% | 2 |
| `apps/client/src/play/mailbox.rs` | 93.44% | 2 |
| `apps/client/src/play/mailbox/diagonal.rs` | 30.00% | 2 |
| `apps/client/src/play/tests_audit/logout/consumer_api/stash.rs` | 97.69% | 2 |
| `apps/client/src/play/tests_marker_scope/wire_handoff/reply_order.rs` | 98.36% | 2 |
| `apps/client/src/updater/login.rs` | 72.73% | 2 |
| `crates/client-assets/src/effects.rs` | 100.00% | 2 |
| `crates/client-domain/src/lib.rs` | 100.00% | 2 |
| `crates/client-domain/src/movement.rs` | 86.67% | 2 |
| `crates/client-runtime/src/features/local-account-achievements/mod.rs` | 0.00% | 2 |
| `crates/client-runtime/src/hotkey_equip.rs` | 68.18% | 2 |
| `crates/client-ui-bevy/src/presentation.rs` | 91.43% | 2 |
| `crates/client-ui/src/components/guide.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0007-chat/state/extensions.rs` | 97.09% | 2 |
| `crates/client-ui/src/features/0009-highscores/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0012-item-equip-drop/state.rs` | 96.00% | 2 |
| `crates/client-ui/src/features/0013-paced-movement/input.rs` | 83.72% | 2 |
| `crates/client-ui/src/features/0014-container-tree/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0016-quest-log/input.rs` | 93.33% | 2 |
| `crates/client-ui/src/features/0025-appearance/state/memorial_panel.rs` | 60.87% | 2 |
| `crates/client-ui/src/features/0049-house/view/ownership.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0051-staff/input.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0053-world-event/view.rs` | 95.24% | 2 |
| `crates/client-ui/src/features/0057-cyclopedia-map/view.rs` | 96.30% | 2 |
| `crates/client-ui/src/features/0060-player-trade/input.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0060-player-trade/mod.rs` | 91.26% | 2 |
| `crates/client-ui/src/features/0060-player-trade/protocol.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0062-stash/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0072-task-board/view/shop_names.rs` | 80.77% | 2 |
| `crates/client-ui/src/features/0072-task-board/view/tree.rs` | 79.86% | 2 |
| `crates/client-ui/src/features/0081-npc-shop/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0097-character-info/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0117-boss-encounter/state.rs` | 72.73% | 2 |
| `crates/client-ui/src/features/0132-inspection/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0140-prey/state.rs` | 94.59% | 2 |
| `crates/client-ui/src/features/0147-exiva-settings/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0151-daily-boost/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0152-item-forge/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0153-depot-search/protocol.rs` | 93.33% | 2 |
| `crates/client-ui/src/features/0170-arena/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0179-hotkey-equip/view.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0182-daily-reward/protocol.rs` | 95.24% | 2 |
| `crates/client-ui/src/features/0182-daily-reward/state/returner.rs` | 98.39% | 2 |
| `crates/client-ui/src/features/0195-weapon-proficiency/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0197-cyclopedia-tracker/protocol.rs` | 85.45% | 2 |
| `crates/client-ui/src/features/0197-cyclopedia-tracker/state.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0199-cyclopedia-character/protocol/achievements.rs` | 78.76% | 2 |
| `crates/client-ui/src/features/0207-house-furniture-wrap/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0224-boss-rewards/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0225-boss-difficulty/view.rs` | 47.22% | 2 |
| `crates/client-ui/src/features/0230-browse-field/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0232-team-finder-members/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0232-team-finder-members/protocol.rs` | 76.83% | 2 |
| `crates/client-ui/src/features/0240-chat-party-room/protocol.rs` | 87.27% | 2 |
| `crates/client-ui/src/features/0258-vip-presence/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0274-loyalty-skills/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0276-condition-status/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0277-rest-status/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0278-battle-instinct-status/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0279-skill-progress/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0279-skill-progress/state.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0280-party-effects/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0285-store-purchase-history/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0287-actor-spell-catalog/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0292-cast-consent/protocol.rs` | 85.71% | 2 |
| `crates/client-ui/src/features/0350-item-effects/view.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0372-native-creature-icons/protocol.rs` | 95.35% | 2 |
| `crates/client-ui/src/features/0381-potion-durations/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0383-party-member-effects/view.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0384-mechanics-status/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0445-house-furniture-rotation/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0448-weapon-proficiency-state/protocol.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0450-server-modal/protocol.rs` | 97.30% | 2 |
| `crates/client-ui/src/features/0461-party-list/protocol.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0461-party-list/view.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0470-imbuement-scroll-catalogue/protocol.rs` | 91.04% | 2 |
| `crates/client-ui/src/features/0474-task-board-weekly-results/protocol.rs` | 91.67% | 2 |
| `crates/client-ui/src/features/0490-server-modal-input/protocol.rs` | 89.36% | 2 |
| `crates/client-ui/src/features/0492-boss-difficulty-pity/protocol.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0495-chat-channel-participants/protocol.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0496-chat-line-sequence/protocol.rs` | 92.00% | 2 |
| `crates/client-ui/src/features/0498-highscores-loyalty/protocol.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0500-server-info/protocol.rs` | 91.38% | 2 |
| `crates/client-ui/src/features/0500-server-info/view.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0504-tutorial-vocation/protocol.rs` | 86.96% | 2 |
| `crates/client-ui/src/features/0510-container-manual-sort/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0512-channel-switch/protocol.rs` | 97.35% | 2 |
| `crates/client-ui/src/features/0514-corpse-container-48/state.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0590-player-trade-artwork/protocol.rs` | 98.18% | 2 |
| `crates/client-ui/src/features/0590-player-trade-artwork/view.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0600-player-status/protocol.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0600-player-status/view.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0604-offline-training-choice/view.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/0606-container-pages/protocol.rs` | 0.00% | 2 |
| `crates/client-ui/src/features/0609-bestiary-quick-loot/protocol.rs` | 93.33% | 2 |
| `crates/client-ui/src/features/0616-pvp-situation-id/protocol.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/local-minimap/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/local-reference-preferences/input.rs` | 100.00% | 2 |
| `crates/client-ui/src/features/local-spell-action-bar/view/assign_dialog.rs` | 100.00% | 2 |
| `crates/input-actions/src/error.rs` | 0.00% | 2 |
| `crates/renderer/src/sprite_batch.rs` | 92.86% | 2 |
| `apps/client/src/device_login/revocation_tests/journal_recovery.rs` | 97.18% | 1 |
| `apps/client/src/features/0006-world-spatial-entities/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/0007-chat/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/0008-achievement-notices/input.rs` | 85.71% | 1 |
| `apps/client/src/features/0009-highscores/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0012-item-equip-drop/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0015-item-use/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/0021-logout/input.rs` | 100.00% | 1 |
| `apps/client/src/features/0023-presentation/input.rs` | 93.55% | 1 |
| `apps/client/src/features/0023-presentation/view/floors.rs` | 91.18% | 1 |
| `apps/client/src/features/0025-appearance/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0031-tutorial-notices/input.rs` | 85.71% | 1 |
| `apps/client/src/features/0036-chat-guild-room/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/0042-party/registered_fixtures.rs` | 64.44% | 1 |
| `apps/client/src/features/0049-house/controller.rs` | 75.00% | 1 |
| `apps/client/src/features/0049-house/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0053-world-event/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/0060-player-trade/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0062-stash/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0063-market/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0067-bestiary-charm-progression/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0076-player-report/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0082-creature-push/protocol.rs` | 93.75% | 1 |
| `apps/client/src/features/0087-pvp-expert/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0098-quick-loot/state.rs` | 81.82% | 1 |
| `apps/client/src/features/0117-boss-encounter/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/0140-prey/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0146-container-sort/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0148-wheel-allocation/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/0151-daily-boost/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/0152-item-forge/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0153-depot-search/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/0153-depot-search/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0168-animus-mastery/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/0170-arena/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/0170-arena/scene.rs` | 97.78% | 1 |
| `apps/client/src/features/0179-hotkey-equip/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/0195-weapon-proficiency/protocol.rs` | 96.55% | 1 |
| `apps/client/src/features/0199-cyclopedia-character/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0199-cyclopedia-character/view/blessings.rs` | 100.00% | 1 |
| `apps/client/src/features/0225-boss-difficulty/protocol.rs` | 96.97% | 1 |
| `apps/client/src/features/0230-browse-field/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0233-player-typing/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/0233-player-typing/view.rs` | 100.00% | 1 |
| `apps/client/src/features/0233-touch-controls/promoted.rs` | 100.00% | 1 |
| `apps/client/src/features/0258-vip-presence/input.rs` | 96.00% | 1 |
| `apps/client/src/features/0258-vip-presence/view.rs` | 85.71% | 1 |
| `apps/client/src/features/0274-loyalty-skills/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/0450-server-modal/protocol.rs` | 94.59% | 1 |
| `apps/client/src/features/0509-guild-emblem/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/local-account-services/test_server/coins/provider.rs` | 90.91% | 1 |
| `apps/client/src/features/local-character-selection/native.rs` | 100.00% | 1 |
| `apps/client/src/features/local-game-notifications/view.rs` | 100.00% | 1 |
| `apps/client/src/features/local-movement-spells/input.rs` | 87.50% | 1 |
| `apps/client/src/features/local-movement-spells/protocol.rs` | 100.00% | 1 |
| `apps/client/src/features/local-native-login/refusal.rs` | 58.82% | 1 |
| `apps/client/src/features/local-reference-preferences/graphics.rs` | 93.75% | 1 |
| `apps/client/src/features/local-reference-preferences/pages.rs` | 100.00% | 1 |
| `apps/client/src/features/local-reference-preferences/scene_hud.rs` | 100.00% | 1 |
| `apps/client/src/features/local-reference-preferences/settings.rs` | 95.35% | 1 |
| `apps/client/src/features/local-reference-preferences/sync.rs` | 100.00% | 1 |
| `apps/client/src/native_entry/challenge/e2e_n06.rs` | 92.78% | 1 |
| `apps/client/src/play/audit_c02.rs` | 98.18% | 1 |
| `apps/client/src/play/construction.rs` | 100.00% | 1 |
| `apps/client/src/play/input.rs` | 100.00% | 1 |
| `apps/client/src/play/session_loop/feature_result.rs` | 65.45% | 1 |
| `apps/client/src/play/tests_audit/logout/consumer_api/party.rs` | 97.13% | 1 |
| `apps/client/src/play/tests_audit/logout/consumer_api/terminal.rs` | 97.46% | 1 |
| `apps/client/src/play/tests_audit/logout/exchange_transitions.rs` | 98.50% | 1 |
| `apps/client/src/play/tests_marker_scope/guild_projection.rs` | 97.14% | 1 |
| `crates/client-assets/src/error.rs` | 35.71% | 1 |
| `crates/client-runtime/src/features/0009-highscores/protocol.rs` | 100.00% | 1 |
| `crates/client-runtime/src/features/0012-item-equip-drop/protocol.rs` | 100.00% | 1 |
| `crates/client-runtime/src/features/0016-quest-log/state.rs` | 96.00% | 1 |
| `crates/client-runtime/src/features/0117-boss-encounter/protocol.rs` | 93.47% | 1 |
| `crates/client-runtime/src/features/0117-boss-encounter/protocol/rewards.rs` | 89.74% | 1 |
| `crates/client-simulation/src/lib.rs` | 89.19% | 1 |
| `crates/client-ui/src/features/0007-chat/protocol.rs` | 93.05% | 1 |
| `crates/client-ui/src/features/0007-chat/state/channel_dialog.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0008-achievement-notices/protocol.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0010-analyser/state/kills.rs` | 88.64% | 1 |
| `crates/client-ui/src/features/0011-world-interaction/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0012-item-equip-drop/protocol.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0014-container-tree/state/bulk.rs` | 96.00% | 1 |
| `crates/client-ui/src/features/0015-item-use/input.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0015-item-use/view.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0016-quest-log/view.rs` | 78.12% | 1 |
| `crates/client-ui/src/features/0031-tutorial-notices/protocol.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0039-timed-item/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0043-vip/protocol.rs` | 70.25% | 1 |
| `crates/client-ui/src/features/0049-house/view/map.rs` | 97.50% | 1 |
| `crates/client-ui/src/features/0051-staff/view.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0055-guild-bank/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0057-cyclopedia-map/protocol.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0059-house-move-out/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0060-player-trade/view.rs` | 93.33% | 1 |
| `crates/client-ui/src/features/0062-stash/state.rs` | 71.43% | 1 |
| `crates/client-ui/src/features/0064-target-move/view.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0072-task-board/protocol.rs` | 90.32% | 1 |
| `crates/client-ui/src/features/0072-task-board/state/status.rs` | 74.07% | 1 |
| `crates/client-ui/src/features/0076-player-report/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0082-creature-push/mod.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0087-pvp-expert/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0087-pvp-expert/view.rs` | 88.89% | 1 |
| `crates/client-ui/src/features/0097-character-info/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0098-quick-loot/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0103-guild-war/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0115-mail/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0134-party-skull/view.rs` | 83.87% | 1 |
| `crates/client-ui/src/features/0146-container-sort/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0146-container-sort/view.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0148-wheel-allocation/state/diagram/graph.rs` | 96.84% | 1 |
| `crates/client-ui/src/features/0149-raid-schedule/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0152-item-forge/state/exaltation.rs` | 97.30% | 1 |
| `crates/client-ui/src/features/0152-item-forge/view.rs` | 87.50% | 1 |
| `crates/client-ui/src/features/0168-animus-mastery/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0170-arena/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0182-daily-reward/state/returner_wire.rs` | 83.87% | 1 |
| `crates/client-ui/src/features/0200-team-finder-leader/view.rs` | 61.54% | 1 |
| `crates/client-ui/src/features/0207-house-furniture-wrap/protocol.rs` | 82.76% | 1 |
| `crates/client-ui/src/features/0207-house-furniture-wrap/view.rs` | 83.33% | 1 |
| `crates/client-ui/src/features/0230-browse-field/view.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0258-vip-presence/view.rs` | 85.71% | 1 |
| `crates/client-ui/src/features/0277-rest-status/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0288-ambient-sound/view.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0289-cast-view/view.rs` | 78.57% | 1 |
| `crates/client-ui/src/features/0292-cast-consent/view.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0381-potion-durations/state.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0381-potion-durations/view.rs` | 55.56% | 1 |
| `crates/client-ui/src/features/0382-death-protection/view.rs` | 91.67% | 1 |
| `crates/client-ui/src/features/0383-party-member-effects/protocol.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0445-house-furniture-rotation/mod.rs` | 97.14% | 1 |
| `crates/client-ui/src/features/0446-house-container-capacity/view.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0449-spellbook-details/protocol.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0450-server-modal/view.rs` | 87.50% | 1 |
| `crates/client-ui/src/features/0451-personal-map-marks/protocol.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0462-support-intake/protocol.rs` | 87.50% | 1 |
| `crates/client-ui/src/features/0463-action-bar-cooldowns/protocol.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0480-spell-aim-mode/input.rs` | 94.44% | 1 |
| `crates/client-ui/src/features/0483-gem-atelier/view.rs` | 94.12% | 1 |
| `crates/client-ui/src/features/0491-imbuement-success-chance/protocol.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0499-item-appearance/protocol.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0503-blessings-dialog/protocol.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0505-server-modal-defaults/protocol.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0506-holdings-search/protocol.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0507-highscores-catalogue/protocol.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0511-item-inscription-read/protocol.rs` | 100.00% | 1 |
| `crates/client-ui/src/features/0511-item-inscription-read/view.rs` | 90.91% | 1 |
| `crates/client-ui/src/features/0615-boss-defeated/protocol.rs` | 92.86% | 1 |
| `crates/client-ui/src/features/0753-store-paid-awaiting-delivery/protocol.rs` | 100.00% | 1 |
| `crates/renderer/src/lighting.rs` | 98.16% | 1 |
| `apps/client/src/device_login/revocation_tests/sign_out.rs` | 98.47% | 0 |
| `apps/client/src/features/0007-chat/export_policy.rs` | 100.00% | 0 |
| `apps/client/src/features/0007-chat/view.rs` | 100.00% | 0 |
| `apps/client/src/features/0010-analyser/input/bosses.rs` | 85.19% | 0 |
| `apps/client/src/features/0012-item-equip-drop/protocol.rs` | 100.00% | 0 |
| `apps/client/src/features/0023-presentation/scene.rs` | 98.53% | 0 |
| `apps/client/src/features/0023-presentation/scene_lights.rs` | 100.00% | 0 |
| `apps/client/src/features/0023-presentation/view/numbers.rs` | 83.33% | 0 |
| `apps/client/src/features/0025-appearance/preview.rs` | 94.12% | 0 |
| `apps/client/src/features/0026-world-weather/view.rs` | 100.00% | 0 |
| `apps/client/src/features/0057-cyclopedia-map/view/actions.rs` | 70.97% | 0 |
| `apps/client/src/features/0057-cyclopedia-map/view/analytics.rs` | 100.00% | 0 |
| `apps/client/src/features/0057-cyclopedia-map/view/items.rs` | 89.19% | 0 |
| `apps/client/src/features/0092-zones-nologout/protocol.rs` | 100.00% | 0 |
| `apps/client/src/features/0115-mail/panel_lifecycle.rs` | 100.00% | 0 |
| `apps/client/src/features/0134-party-skull/view.rs` | 100.00% | 0 |
| `apps/client/src/features/0148-wheel-allocation/gem_surface.rs` | 100.00% | 0 |
| `apps/client/src/features/0148-wheel-allocation/wheel_surface.rs` | 92.31% | 0 |
| `apps/client/src/features/0150-house-podium/preview.rs` | 96.97% | 0 |
| `apps/client/src/features/0152-item-forge/legacy_native.rs` | 78.57% | 0 |
| `apps/client/src/features/0152-item-forge/lifecycle.rs` | 100.00% | 0 |
| `apps/client/src/features/0152-item-forge/preview_grid.rs` | 100.00% | 0 |
| `apps/client/src/features/0153-depot-search/native.rs` | 93.28% | 0 |
| `apps/client/src/features/0195-weapon-proficiency/native.rs` | 88.76% | 0 |
| `apps/client/src/features/0199-cyclopedia-character/native.rs` | 95.10% | 0 |
| `apps/client/src/features/0199-cyclopedia-character/view/augment_input.rs` | 62.50% | 0 |
| `apps/client/src/features/0199-cyclopedia-character/view/target.rs` | 84.62% | 0 |
| `apps/client/src/features/0258-vip-presence/protocol.rs` | 100.00% | 0 |
| `apps/client/src/features/0287-actor-spell-catalog/book_detail.rs` | 99.03% | 0 |
| `apps/client/src/features/0287-actor-spell-catalog/preferences.rs` | 100.00% | 0 |
| `apps/client/src/features/0287-actor-spell-catalog/protocol.rs` | 100.00% | 0 |
| `apps/client/src/features/local-account-services/native.rs` | 61.11% | 0 |
| `apps/client/src/features/local-account-services/test_server/coins/events.rs` | 93.55% | 0 |
| `apps/client/src/features/local-account-services/test_server/coins/mod.rs` | 96.77% | 0 |
| `apps/client/src/features/local-account-services/test_server/coins/transport.rs` | 100.00% | 0 |
| `apps/client/src/features/local-account-services/test_server/mod.rs` | 97.00% | 0 |
| `apps/client/src/features/local-account-services/test_server/premium.rs` | 100.00% | 0 |
| `apps/client/src/features/local-minimap/native.rs` | 100.00% | 0 |
| `apps/client/src/features/local-minimap/state/background_save.rs` | 100.00% | 0 |
| `apps/client/src/features/local-reference-preferences/chords.rs` | 98.04% | 0 |
| `apps/client/src/features/local-reference-preferences/game_window.rs` | 100.00% | 0 |
| `apps/client/src/features/local-reference-preferences/screenshot_fixture.rs` | 97.14% | 0 |
| `apps/client/src/launcher/package_status.rs` | 76.67% | 0 |
| `apps/client/src/play/end.rs` | 100.00% | 0 |
| `apps/client/src/play/mailbox/own_identity.rs` | 100.00% | 0 |
| `apps/client/src/play/preferences.rs` | 100.00% | 0 |
| `apps/client/src/play/refusal_details.rs` | 100.00% | 0 |
| `apps/client/src/play/tests_audit/logout/consumer_api.rs` | 99.19% | 0 |
| `apps/client/src/play/tests_audit/logout/consumer_api/admission.rs` | 98.28% | 0 |
| `apps/client/src/play/tests_audit/logout/consumer_api/core.rs` | 99.80% | 0 |
| `apps/client/src/play/tests_audit/logout/consumer_api/proficiency.rs` | 99.30% | 0 |
| `apps/client/src/play/tests_audit/logout/continuations.rs` | 97.14% | 0 |
| `apps/client/src/play/tests_marker_scope/connection_handoff.rs` | 97.09% | 0 |
| `crates/client-assets/src/appearance.rs` | 97.18% | 0 |
| `crates/client-assets/src/appearance_entry.rs` | 95.74% | 0 |
| `crates/client-assets/src/appearance_tests_1.rs` | 100.00% | 0 |
| `crates/client-assets/src/tibia_graphics/fixture.rs` | 100.00% | 0 |
| `crates/client-assets/src/visual.rs` | 97.73% | 0 |
| `crates/client-runtime/src/features/0015-item-use/protocol.rs` | 95.06% | 0 |
| `crates/client-runtime/src/features/0031-tutorial-notices/protocol.rs` | 87.10% | 0 |
| `crates/client-runtime/src/features/local-spell-action-bar/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0003-npc-service/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0004-item-view-move/mod.rs` | 97.50% | 0 |
| `crates/client-ui/src/features/0007-chat/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0007-chat/state/presentation.rs` | 94.74% | 0 |
| `crates/client-ui/src/features/0008-achievement-notices/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0010-analyser/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0010-analyser/state/display.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0010-analyser/state/report.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0014-container-tree/view.rs` | 85.19% | 0 |
| `crates/client-ui/src/features/0015-item-use/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0016-quest-log/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0017-attack/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0017-attack/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0019-world-light/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0019-world-light/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0025-appearance/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0025-appearance/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0025-appearance/view.rs` | 87.88% | 0 |
| `crates/client-ui/src/features/0026-world-weather/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0026-world-weather/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0031-tutorial-notices/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0031-tutorial-notices/view.rs` | 90.00% | 0 |
| `crates/client-ui/src/features/0036-chat-guild-room/protocol.rs` | 92.31% | 0 |
| `crates/client-ui/src/features/0036-chat-guild-room/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0037-depot/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0039-timed-item/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0039-timed-item/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0039-timed-item/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0040-guild/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0042-party/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0042-party/view.rs` | 96.55% | 0 |
| `crates/client-ui/src/features/0049-house/view/ownership_date.rs` | 91.36% | 0 |
| `crates/client-ui/src/features/0051-staff/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0053-world-event/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0053-world-event/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0054-training/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0054-training/protocol.rs` | 96.30% | 0 |
| `crates/client-ui/src/features/0054-training/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0054-training/view.rs` | 87.50% | 0 |
| `crates/client-ui/src/features/0055-guild-bank/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0055-guild-bank/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0055-guild-bank/view.rs` | 88.89% | 0 |
| `crates/client-ui/src/features/0057-cyclopedia-map/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0059-house-move-out/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0059-house-move-out/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0059-house-move-out/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0064-target-move/protocol.rs` | 95.45% | 0 |
| `crates/client-ui/src/features/0067-bestiary-charm-progression/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0067-bestiary-charm-progression/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0067-bestiary-charm-progression/view/illustration.rs` | 66.67% | 0 |
| `crates/client-ui/src/features/0068-imbue/view.rs` | 89.86% | 0 |
| `crates/client-ui/src/features/0072-task-board/protocol/talisman.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0075-server-save-countdown/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0076-player-report/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0076-player-report/protocol.rs` | 80.56% | 0 |
| `crates/client-ui/src/features/0076-player-report/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0080-chat-private-channel/input.rs` | 97.30% | 0 |
| `crates/client-ui/src/features/0083-channel-list/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0083-channel-list/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0086-house-transfer/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0086-house-transfer/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0086-house-transfer/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0086-house-transfer/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0087-pvp-expert/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0087-pvp-expert/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0097-character-info/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0097-character-info/state/titles.rs` | 87.23% | 0 |
| `crates/client-ui/src/features/0097-character-info/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0099-guildhall/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0099-guildhall/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0099-guildhall/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0103-guild-war/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0103-guild-war/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0103-guild-war/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0104-forge-creature/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0104-forge-creature/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0115-mail/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0115-mail/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0115-mail/view.rs` | 88.89% | 0 |
| `crates/client-ui/src/features/0117-boss-encounter/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0117-boss-encounter/input/chains.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0117-boss-encounter/protocol/auxiliary.rs` | 91.40% | 0 |
| `crates/client-ui/src/features/0132-inspection/mod.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0132-inspection/view.rs` | 83.00% | 0 |
| `crates/client-ui/src/features/0134-party-skull/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0134-party-skull/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0140-prey/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0140-prey/protocol.rs` | 93.65% | 0 |
| `crates/client-ui/src/features/0146-container-sort/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0146-container-sort/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0147-exiva-settings/mod.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0147-exiva-settings/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0147-exiva-settings/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0148-wheel-allocation/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0148-wheel-allocation/state/gems/mod.rs` | 95.52% | 0 |
| `crates/client-ui/src/features/0148-wheel-allocation/state/gems/view.rs` | 81.51% | 0 |
| `crates/client-ui/src/features/0148-wheel-allocation/view/catalogue.rs` | 11.11% | 0 |
| `crates/client-ui/src/features/0149-raid-schedule/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0149-raid-schedule/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0149-raid-schedule/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0150-house-podium/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0150-house-podium/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0150-house-podium/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0150-house-podium/view.rs` | 97.37% | 0 |
| `crates/client-ui/src/features/0151-daily-boost/protocol.rs` | 96.67% | 0 |
| `crates/client-ui/src/features/0152-item-forge/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0153-depot-search/view.rs` | 91.07% | 0 |
| `crates/client-ui/src/features/0154-store/protocol/service_requests.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0165-hireling/mod.rs` | 95.31% | 0 |
| `crates/client-ui/src/features/0168-animus-mastery/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0168-animus-mastery/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0168-animus-mastery/view.rs` | 87.80% | 0 |
| `crates/client-ui/src/features/0170-arena/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0170-arena/view.rs` | 72.88% | 0 |
| `crates/client-ui/src/features/0182-daily-reward/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0182-daily-reward/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0199-cyclopedia-character/protocol/stamina.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0199-cyclopedia-character/view/augments.rs` | 82.43% | 0 |
| `crates/client-ui/src/features/0200-team-finder-leader/protocol.rs` | 89.66% | 0 |
| `crates/client-ui/src/features/0224-boss-rewards/protocol.rs` | 72.29% | 0 |
| `crates/client-ui/src/features/0224-boss-rewards/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0225-boss-difficulty/protocol.rs` | 81.82% | 0 |
| `crates/client-ui/src/features/0232-team-finder-members/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0233-player-typing/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0233-player-typing/view.rs` | 93.33% | 0 |
| `crates/client-ui/src/features/0240-chat-party-room/view.rs` | 85.71% | 0 |
| `crates/client-ui/src/features/0250-hireling-management/input.rs` | 77.78% | 0 |
| `crates/client-ui/src/features/0258-vip-presence/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0259-chat-public-channels/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0259-chat-public-channels/protocol.rs` | 79.07% | 0 |
| `crates/client-ui/src/features/0259-chat-public-channels/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0259-chat-public-channels/view.rs` | 75.47% | 0 |
| `crates/client-ui/src/features/0272-atelier-resources/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0274-loyalty-skills/mod.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0274-loyalty-skills/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0274-loyalty-skills/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0274-loyalty-skills/view.rs` | 93.55% | 0 |
| `crates/client-ui/src/features/0276-condition-status/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0276-condition-status/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0277-rest-status/mod.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0277-rest-status/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0277-rest-status/view.rs` | 71.43% | 0 |
| `crates/client-ui/src/features/0278-battle-instinct-status/mod.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0278-battle-instinct-status/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0278-battle-instinct-status/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0278-battle-instinct-status/view.rs` | 83.33% | 0 |
| `crates/client-ui/src/features/0279-skill-progress/mod.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0279-skill-progress/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0280-party-effects/mod.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0280-party-effects/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0280-party-effects/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0280-party-effects/view.rs` | 87.27% | 0 |
| `crates/client-ui/src/features/0285-store-purchase-history/protocol.rs` | 97.30% | 0 |
| `crates/client-ui/src/features/0285-store-purchase-history/view.rs` | 93.18% | 0 |
| `crates/client-ui/src/features/0288-ambient-sound/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0289-cast-view/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0291-cast-chat/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0330-staff-tools/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0330-staff-tools/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0330-staff-tools/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0350-item-effects/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0370-skill-display/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0371-diagonal-movement/view.rs` | 85.71% | 0 |
| `crates/client-ui/src/features/0381-potion-durations/mod.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0381-potion-durations/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0382-death-protection/mod.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0382-death-protection/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0384-mechanics-status/mod.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0384-mechanics-status/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0384-mechanics-status/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0445-house-furniture-rotation/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0445-house-furniture-rotation/view.rs` | 76.47% | 0 |
| `crates/client-ui/src/features/0446-house-container-capacity/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0451-personal-map-marks/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0470-imbuement-scroll-catalogue/view.rs` | 96.88% | 0 |
| `crates/client-ui/src/features/0479-store-cosmetic-tokens/mod.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0485-hotkey-equip-upgrade-tier/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0487-cyclopedia-character-vocation/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0489-house-podium-flags/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0493-chat-private-echo/protocol.rs` | 90.91% | 0 |
| `crates/client-ui/src/features/0494-chat-joined-channels/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0497-sanction-record/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0504-tutorial-vocation/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0509-guild-emblem/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0512-channel-switch/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0593-potion-utterance/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0603-cyclopedia-movement-speed/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0604-offline-training-choice/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0617-chat-system-message/protocol.rs` | 92.86% | 0 |
| `crates/client-ui/src/features/0618-actor-cooldown-deltas/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0692-death-outcome/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0733-gem-reshape-choice/protocol.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/0738-cyclopedia-character-achievement-filter/protocol.rs` | 94.52% | 0 |
| `crates/client-ui/src/features/local-account-achievements/input.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/local-account-achievements/protocol.rs` | 98.33% | 0 |
| `crates/client-ui/src/features/local-account-achievements/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/local-account-achievements/view.rs` | 86.21% | 0 |
| `crates/client-ui/src/features/local-lens-help/state.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/local-lens-help/view.rs` | 100.00% | 0 |
| `crates/client-ui/src/features/local-spell-action-bar/protocol.rs` | 100.00% | 0 |
| `crates/input-actions/src/lib.rs` | 98.63% | 0 |
| `crates/input-platform/src/audit_regressions.rs` | 98.81% | 0 |
| `crates/renderer/src/ambient.rs` | 100.00% | 0 |
| `crates/renderer/src/weather.rs` | 100.00% | 0 |

## Uncovered functions

Showing **1,500 of 35,860** uncovered function symbols after excluding 0 derive- or macro-generated symbols. Files are ordered by the uncovered counts in the source-file table.

### `apps/client/src/play/mailbox/logout/initialize.rs`

```text
apps/client/src/play/mailbox/logout/initialize.rs:7 <oteryn_client::play::mailbox::Outbox>::initialize_exchange_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#0}>
apps/client/src/play/mailbox/logout/initialize.rs:7 <oteryn_client::play::mailbox::Outbox>::initialize_exchange_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#1}>
apps/client/src/play/mailbox/logout/initialize.rs:7 <oteryn_client::play::mailbox::Outbox>::initialize_exchange_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#2}>
apps/client/src/play/mailbox/logout/initialize.rs:7 <oteryn_client::play::mailbox::Outbox>::initialize_exchange_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#3}>
apps/client/src/play/mailbox/logout/initialize.rs:7 <oteryn_client::play::mailbox::Outbox>::initialize_exchange_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#4}>
apps/client/src/play/mailbox/logout/initialize.rs:7 <oteryn_client::play::mailbox::Outbox>::initialize_exchange_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#5}>
apps/client/src/play/mailbox/logout/initialize.rs:7 <oteryn_client::play::mailbox::Outbox>::initialize_exchange_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#6}>
apps/client/src/play/mailbox/logout/initialize.rs:17 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#0}>
apps/client/src/play/mailbox/logout/initialize.rs:17 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#1}>
apps/client/src/play/mailbox/logout/initialize.rs:17 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#2}>
apps/client/src/play/mailbox/logout/initialize.rs:17 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#3}>
apps/client/src/play/mailbox/logout/initialize.rs:17 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#4}>
apps/client/src/play/mailbox/logout/initialize.rs:17 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#5}>
apps/client/src/play/mailbox/logout/initialize.rs:17 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#6}>
apps/client/src/play/mailbox/logout/initialize.rs:23 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#0}>::{closure#0}
apps/client/src/play/mailbox/logout/initialize.rs:23 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#1}>::{closure#0}
apps/client/src/play/mailbox/logout/initialize.rs:23 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#2}>::{closure#0}
apps/client/src/play/mailbox/logout/initialize.rs:23 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#3}>::{closure#0}
apps/client/src/play/mailbox/logout/initialize.rs:23 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#4}>::{closure#0}
apps/client/src/play/mailbox/logout/initialize.rs:23 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#5}>::{closure#0}
apps/client/src/play/mailbox/logout/initialize.rs:23 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#6}>::{closure#0}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0043_vip::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0043_vip::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0043_vip::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0043_vip::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0043_vip::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0043_vip::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0043_vip::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0053_world_event::world_event_shell_query_crosses_the_session_loop::{closure#0}::Features>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0053_world_event::world_event_shell_query_crosses_the_session_loop::{closure#0}::Features>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0053_world_event::world_event_shell_query_crosses_the_session_loop::{closure#0}::Features>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0053_world_event::world_event_shell_query_crosses_the_session_loop::{closure#0}::Features>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0053_world_event::world_event_shell_query_crosses_the_session_loop::{closure#0}::Features>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0053_world_event::world_event_shell_query_crosses_the_session_loop::{closure#0}::Features>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0053_world_event::world_event_shell_query_crosses_the_session_loop::{closure#0}::Features>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0054_training::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0054_training::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0054_training::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0054_training::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0054_training::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0054_training::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0054_training::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0055_guild_bank::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0055_guild_bank::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0055_guild_bank::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0055_guild_bank::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0055_guild_bank::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0055_guild_bank::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0055_guild_bank::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0057_cyclopedia_map::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0057_cyclopedia_map::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0057_cyclopedia_map::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0057_cyclopedia_map::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0057_cyclopedia_map::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0057_cyclopedia_map::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0057_cyclopedia_map::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0059_house_move_out::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0059_house_move_out::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0059_house_move_out::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0059_house_move_out::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0059_house_move_out::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0059_house_move_out::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0059_house_move_out::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0060_player_trade::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0060_player_trade::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0060_player_trade::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0060_player_trade::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0060_player_trade::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0060_player_trade::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0060_player_trade::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0062_stash::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0062_stash::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0062_stash::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0062_stash::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0062_stash::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0062_stash::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0062_stash::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::details::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::details::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::details::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::details::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::details::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::details::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::details::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0067_bestiary_charm_progression::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0067_bestiary_charm_progression::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0067_bestiary_charm_progression::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0067_bestiary_charm_progression::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0067_bestiary_charm_progression::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0067_bestiary_charm_progression::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0067_bestiary_charm_progression::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0068_imbue::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0068_imbue::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0068_imbue::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0068_imbue::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0068_imbue::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0068_imbue::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0068_imbue::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0072_task_board::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0072_task_board::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0072_task_board::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0072_task_board::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0072_task_board::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0072_task_board::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0072_task_board::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0076_player_report::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0076_player_report::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0076_player_report::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0076_player_report::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0076_player_report::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0076_player_report::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0076_player_report::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0080_chat_private_channel::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0080_chat_private_channel::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0080_chat_private_channel::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0080_chat_private_channel::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0080_chat_private_channel::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0080_chat_private_channel::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0080_chat_private_channel::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0081_npc_shop::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0081_npc_shop::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0081_npc_shop::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0081_npc_shop::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0081_npc_shop::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0081_npc_shop::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0081_npc_shop::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0086_house_transfer::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0086_house_transfer::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0086_house_transfer::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0086_house_transfer::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0086_house_transfer::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0086_house_transfer::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0086_house_transfer::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0087_pvp_expert::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0087_pvp_expert::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0087_pvp_expert::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0087_pvp_expert::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0087_pvp_expert::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0087_pvp_expert::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0087_pvp_expert::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0097_character_info::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0097_character_info::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0097_character_info::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0097_character_info::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0097_character_info::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0097_character_info::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0097_character_info::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0098_quick_loot::peer::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0098_quick_loot::peer::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0098_quick_loot::peer::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0098_quick_loot::peer::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0098_quick_loot::peer::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0098_quick_loot::peer::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0098_quick_loot::peer::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0099_guildhall::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0099_guildhall::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0099_guildhall::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0099_guildhall::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0099_guildhall::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0099_guildhall::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0099_guildhall::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0103_guild_war::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0103_guild_war::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0103_guild_war::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0103_guild_war::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0103_guild_war::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0103_guild_war::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0103_guild_war::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0115_mail::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0115_mail::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0115_mail::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0115_mail::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0115_mail::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0115_mail::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0115_mail::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::activity::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::activity::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::activity::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::activity::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::activity::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::activity::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::activity::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::slots::SlotPeer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::slots::SlotPeer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::slots::SlotPeer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::slots::SlotPeer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::slots::SlotPeer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::slots::SlotPeer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::slots::SlotPeer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0134_party_skull::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0134_party_skull::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0134_party_skull::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0134_party_skull::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0134_party_skull::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0134_party_skull::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0134_party_skull::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::existing_actions::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::existing_actions::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::existing_actions::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::existing_actions::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::existing_actions::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::existing_actions::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::existing_actions::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0146_container_sort::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0146_container_sort::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0146_container_sort::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0146_container_sort::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0146_container_sort::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0146_container_sort::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0146_container_sort::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0147_exiva_settings::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0147_exiva_settings::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0147_exiva_settings::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0147_exiva_settings::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0147_exiva_settings::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0147_exiva_settings::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0147_exiva_settings::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::gem_presentation::Live>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::gem_presentation::Live>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::gem_presentation::Live>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::gem_presentation::Live>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::gem_presentation::Live>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::gem_presentation::Live>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::gem_presentation::Live>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::wheel_presentation::Live>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::wheel_presentation::Live>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::wheel_presentation::Live>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::wheel_presentation::Live>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::wheel_presentation::Live>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::wheel_presentation::Live>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::wheel_presentation::Live>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0149_raid_schedule::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0149_raid_schedule::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0149_raid_schedule::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0149_raid_schedule::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0149_raid_schedule::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0149_raid_schedule::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0149_raid_schedule::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0150_house_podium::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0150_house_podium::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0150_house_podium::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0150_house_podium::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0150_house_podium::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0150_house_podium::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0150_house_podium::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0151_daily_boost::cl25j_feature_commands_cross_the_session_loop::{closure#0}::Features>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0151_daily_boost::cl25j_feature_commands_cross_the_session_loop::{closure#0}::Features>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0151_daily_boost::cl25j_feature_commands_cross_the_session_loop::{closure#0}::Features>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0151_daily_boost::cl25j_feature_commands_cross_the_session_loop::{closure#0}::Features>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0151_daily_boost::cl25j_feature_commands_cross_the_session_loop::{closure#0}::Features>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0151_daily_boost::cl25j_feature_commands_cross_the_session_loop::{closure#0}::Features>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0151_daily_boost::cl25j_feature_commands_cross_the_session_loop::{closure#0}::Features>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::exaltation_session::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::exaltation_session::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::exaltation_session::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::exaltation_session::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::exaltation_session::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::exaltation_session::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::exaltation_session::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::preview_session::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::preview_session::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::preview_session::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::preview_session::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::preview_session::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::preview_session::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::preview_session::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::resource_session::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::resource_session::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::resource_session::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::resource_session::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::resource_session::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::resource_session::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::resource_session::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::browser::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::browser::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::browser::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::browser::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::browser::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::browser::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::browser::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::cosmetic_tokens::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::cosmetic_tokens::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::cosmetic_tokens::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::cosmetic_tokens::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::cosmetic_tokens::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::cosmetic_tokens::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::cosmetic_tokens::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0165_hireling::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0165_hireling::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0165_hireling::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0165_hireling::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0165_hireling::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0165_hireling::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0165_hireling::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0168_animus_mastery::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0168_animus_mastery::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0168_animus_mastery::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0168_animus_mastery::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0168_animus_mastery::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0168_animus_mastery::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0168_animus_mastery::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::arena_controls_cross_the_session_loop::{closure#0}::Features>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::arena_controls_cross_the_session_loop::{closure#0}::Features>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::arena_controls_cross_the_session_loop::{closure#0}::Features>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::arena_controls_cross_the_session_loop::{closure#0}::Features>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::arena_controls_cross_the_session_loop::{closure#0}::Features>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::arena_controls_cross_the_session_loop::{closure#0}::Features>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::arena_controls_cross_the_session_loop::{closure#0}::Features>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::hazard_play::play::{closure#0}::Server>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::hazard_play::play::{closure#0}::Server>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::hazard_play::play::{closure#0}::Server>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::hazard_play::play::{closure#0}::Server>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::hazard_play::play::{closure#0}::Server>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::hazard_play::play::{closure#0}::Server>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::hazard_play::play::{closure#0}::Server>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::tibiadrome_controls_cross_session_and_preserve_server_authority::{closure#0}::Server>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::tibiadrome_controls_cross_session_and_preserve_server_authority::{closure#0}::Server>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::tibiadrome_controls_cross_session_and_preserve_server_authority::{closure#0}::Server>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::tibiadrome_controls_cross_session_and_preserve_server_authority::{closure#0}::Server>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::tibiadrome_controls_cross_session_and_preserve_server_authority::{closure#0}::Server>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::tibiadrome_controls_cross_session_and_preserve_server_authority::{closure#0}::Server>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::tibiadrome_controls_cross_session_and_preserve_server_authority::{closure#0}::Server>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::details::DetailsPeer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::details::DetailsPeer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::details::DetailsPeer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::details::DetailsPeer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::details::DetailsPeer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::details::DetailsPeer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::details::DetailsPeer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::shaping_recovery::SelectOnCatalogue>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::shaping_recovery::SelectOnCatalogue>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::shaping_recovery::SelectOnCatalogue>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::shaping_recovery::SelectOnCatalogue>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::shaping_recovery::SelectOnCatalogue>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::shaping_recovery::SelectOnCatalogue>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::shaping_recovery::SelectOnCatalogue>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::achievements::AchievementRoomReturn>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::achievements::AchievementRoomReturn>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::achievements::AchievementRoomReturn>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::achievements::AchievementRoomReturn>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::achievements::AchievementRoomReturn>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::achievements::AchievementRoomReturn>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::achievements::AchievementRoomReturn>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::item_summary::inbox_receives_superseded_stash_reply::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::item_summary::inbox_receives_superseded_stash_reply::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::item_summary::inbox_receives_superseded_stash_reply::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::item_summary::inbox_receives_superseded_stash_reply::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::item_summary::inbox_receives_superseded_stash_reply::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::item_summary::inbox_receives_superseded_stash_reply::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::item_summary::inbox_receives_superseded_stash_reply::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::navigation::gap_cl1_session_loop_delivers_combat_modifiers_and_stamina::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::navigation::gap_cl1_session_loop_delivers_combat_modifiers_and_stamina::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::navigation::gap_cl1_session_loop_delivers_combat_modifiers_and_stamina::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::navigation::gap_cl1_session_loop_delivers_combat_modifiers_and_stamina::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::navigation::gap_cl1_session_loop_delivers_combat_modifiers_and_stamina::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::navigation::gap_cl1_session_loop_delivers_combat_modifiers_and_stamina::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::navigation::gap_cl1_session_loop_delivers_combat_modifiers_and_stamina::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0207_house_furniture_wrap::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0207_house_furniture_wrap::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0207_house_furniture_wrap::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0207_house_furniture_wrap::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0207_house_furniture_wrap::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0207_house_furniture_wrap::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0207_house_furniture_wrap::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0224_boss_rewards::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0224_boss_rewards::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0224_boss_rewards::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0224_boss_rewards::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0224_boss_rewards::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0224_boss_rewards::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0224_boss_rewards::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0230_browse_field::feedback::RemovalPeer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0230_browse_field::feedback::RemovalPeer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0230_browse_field::feedback::RemovalPeer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0230_browse_field::feedback::RemovalPeer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0230_browse_field::feedback::RemovalPeer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0230_browse_field::feedback::RemovalPeer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0230_browse_field::feedback::RemovalPeer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0233_player_typing::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0233_player_typing::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0233_player_typing::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0233_player_typing::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0233_player_typing::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0233_player_typing::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0233_player_typing::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0250_hireling_management::hireling_management_crosses_the_real_session_loop::{closure#0}::Features>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0250_hireling_management::hireling_management_crosses_the_real_session_loop::{closure#0}::Features>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0250_hireling_management::hireling_management_crosses_the_real_session_loop::{closure#0}::Features>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0250_hireling_management::hireling_management_crosses_the_real_session_loop::{closure#0}::Features>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0250_hireling_management::hireling_management_crosses_the_real_session_loop::{closure#0}::Features>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0250_hireling_management::hireling_management_crosses_the_real_session_loop::{closure#0}::Features>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0250_hireling_management::hireling_management_crosses_the_real_session_loop::{closure#0}::Features>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0259_chat_public_channels::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0259_chat_public_channels::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0259_chat_public_channels::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0259_chat_public_channels::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0259_chat_public_channels::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0259_chat_public_channels::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0259_chat_public_channels::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0274_loyalty_skills::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0274_loyalty_skills::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0274_loyalty_skills::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0274_loyalty_skills::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0274_loyalty_skills::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0274_loyalty_skills::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0274_loyalty_skills::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0445_house_furniture_rotation::session_delivers_furniture_catalogue_and_rotation_replies::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0445_house_furniture_rotation::session_delivers_furniture_catalogue_and_rotation_replies::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0445_house_furniture_rotation::session_delivers_furniture_catalogue_and_rotation_replies::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0445_house_furniture_rotation::session_delivers_furniture_catalogue_and_rotation_replies::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0445_house_furniture_rotation::session_delivers_furniture_catalogue_and_rotation_replies::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0445_house_furniture_rotation::session_delivers_furniture_catalogue_and_rotation_replies::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0445_house_furniture_rotation::session_delivers_furniture_catalogue_and_rotation_replies::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_account_achievements::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_account_achievements::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_account_achievements::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_account_achievements::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_account_achievements::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_account_achievements::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_account_achievements::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_movement_spells::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_movement_spells::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_movement_spells::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_movement_spells::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_movement_spells::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_movement_spells::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_movement_spells::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::performance_tests::MeasuredPeer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::performance_tests::MeasuredPeer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::performance_tests::MeasuredPeer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::performance_tests::MeasuredPeer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::performance_tests::MeasuredPeer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::performance_tests::MeasuredPeer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::performance_tests::MeasuredPeer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::server_resources_reach_hud::Resources>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::server_resources_reach_hud::Resources>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::server_resources_reach_hud::Resources>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::server_resources_reach_hud::Resources>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::server_resources_reach_hud::Resources>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::server_resources_reach_hud::Resources>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::server_resources_reach_hud::Resources>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::t175_t176_confirmed_conditions_reach_independent_hud_and_status_displays::Resources>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::t175_t176_confirmed_conditions_reach_independent_hud_and_status_displays::Resources>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::t175_t176_confirmed_conditions_reach_independent_hud_and_status_displays::Resources>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::t175_t176_confirmed_conditions_reach_independent_hud_and_status_displays::Resources>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::t175_t176_confirmed_conditions_reach_independent_hud_and_status_displays::Resources>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::t175_t176_confirmed_conditions_reach_independent_hud_and_status_displays::Resources>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::t175_t176_confirmed_conditions_reach_independent_hud_and_status_displays::Resources>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_status_flows::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_status_flows::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_status_flows::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_status_flows::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_status_flows::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_status_flows::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_status_flows::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::AutomaticQueryHandoff>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::AutomaticQueryHandoff>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::AutomaticQueryHandoff>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::AutomaticQueryHandoff>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::AutomaticQueryHandoff>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::AutomaticQueryHandoff>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::AutomaticQueryHandoff>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::presentation_gate::Destination>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::presentation_gate::Destination>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::presentation_gate::Destination>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::presentation_gate::Destination>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::presentation_gate::Destination>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::presentation_gate::Destination>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::presentation_gate::Destination>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Dropper>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Dropper>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Dropper>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Dropper>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Dropper>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Dropper>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Dropper>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Recorder>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Recorder>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Recorder>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Recorder>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Recorder>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Recorder>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Recorder>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<staff_nx1::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<staff_nx1::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<staff_nx1::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<staff_nx1::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<staff_nx1::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<staff_nx1::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<staff_nx1::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<support_delivery::Peer>::{closure#0}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<support_delivery::Peer>::{closure#1}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<support_delivery::Peer>::{closure#2}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<support_delivery::Peer>::{closure#3}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<support_delivery::Peer>::{closure#4}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<support_delivery::Peer>::{closure#5}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:25 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<support_delivery::Peer>::{closure#6}>::{closure#1}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0043_vip::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0043_vip::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0043_vip::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0043_vip::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0043_vip::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0043_vip::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0043_vip::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0053_world_event::world_event_shell_query_crosses_the_session_loop::{closure#0}::Features>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0053_world_event::world_event_shell_query_crosses_the_session_loop::{closure#0}::Features>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0053_world_event::world_event_shell_query_crosses_the_session_loop::{closure#0}::Features>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0053_world_event::world_event_shell_query_crosses_the_session_loop::{closure#0}::Features>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0053_world_event::world_event_shell_query_crosses_the_session_loop::{closure#0}::Features>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0053_world_event::world_event_shell_query_crosses_the_session_loop::{closure#0}::Features>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0053_world_event::world_event_shell_query_crosses_the_session_loop::{closure#0}::Features>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0054_training::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0054_training::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0054_training::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0054_training::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0054_training::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0054_training::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0054_training::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0055_guild_bank::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0055_guild_bank::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0055_guild_bank::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0055_guild_bank::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0055_guild_bank::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0055_guild_bank::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0055_guild_bank::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0057_cyclopedia_map::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0057_cyclopedia_map::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0057_cyclopedia_map::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0057_cyclopedia_map::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0057_cyclopedia_map::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0057_cyclopedia_map::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0057_cyclopedia_map::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0059_house_move_out::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0059_house_move_out::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0059_house_move_out::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0059_house_move_out::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0059_house_move_out::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0059_house_move_out::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0059_house_move_out::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0060_player_trade::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0060_player_trade::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0060_player_trade::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0060_player_trade::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0060_player_trade::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0060_player_trade::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0060_player_trade::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0062_stash::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0062_stash::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0062_stash::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0062_stash::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0062_stash::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0062_stash::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0062_stash::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::details::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::details::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::details::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::details::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::details::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::details::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0063_market::details::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0067_bestiary_charm_progression::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0067_bestiary_charm_progression::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0067_bestiary_charm_progression::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0067_bestiary_charm_progression::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0067_bestiary_charm_progression::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0067_bestiary_charm_progression::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0067_bestiary_charm_progression::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0068_imbue::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0068_imbue::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0068_imbue::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0068_imbue::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0068_imbue::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0068_imbue::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0068_imbue::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0072_task_board::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0072_task_board::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0072_task_board::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0072_task_board::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0072_task_board::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0072_task_board::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0072_task_board::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0076_player_report::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0076_player_report::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0076_player_report::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0076_player_report::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0076_player_report::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0076_player_report::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0076_player_report::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0080_chat_private_channel::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0080_chat_private_channel::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0080_chat_private_channel::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0080_chat_private_channel::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0080_chat_private_channel::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0080_chat_private_channel::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0080_chat_private_channel::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0081_npc_shop::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0081_npc_shop::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0081_npc_shop::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0081_npc_shop::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0081_npc_shop::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0081_npc_shop::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0081_npc_shop::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0086_house_transfer::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0086_house_transfer::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0086_house_transfer::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0086_house_transfer::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0086_house_transfer::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0086_house_transfer::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0086_house_transfer::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0087_pvp_expert::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0087_pvp_expert::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0087_pvp_expert::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0087_pvp_expert::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0087_pvp_expert::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0087_pvp_expert::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0087_pvp_expert::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0097_character_info::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0097_character_info::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0097_character_info::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0097_character_info::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0097_character_info::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0097_character_info::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0097_character_info::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0098_quick_loot::peer::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0098_quick_loot::peer::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0098_quick_loot::peer::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0098_quick_loot::peer::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0098_quick_loot::peer::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0098_quick_loot::peer::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0098_quick_loot::peer::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0099_guildhall::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0099_guildhall::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0099_guildhall::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0099_guildhall::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0099_guildhall::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0099_guildhall::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0099_guildhall::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0103_guild_war::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0103_guild_war::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0103_guild_war::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0103_guild_war::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0103_guild_war::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0103_guild_war::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0103_guild_war::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0115_mail::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0115_mail::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0115_mail::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0115_mail::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0115_mail::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0115_mail::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0115_mail::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::activity::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::activity::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::activity::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::activity::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::activity::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::activity::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::activity::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::slots::SlotPeer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::slots::SlotPeer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::slots::SlotPeer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::slots::SlotPeer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::slots::SlotPeer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::slots::SlotPeer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0117_boss_encounter::slots::SlotPeer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0134_party_skull::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0134_party_skull::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0134_party_skull::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0134_party_skull::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0134_party_skull::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0134_party_skull::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0134_party_skull::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::existing_actions::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::existing_actions::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::existing_actions::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::existing_actions::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::existing_actions::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::existing_actions::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0140_prey::existing_actions::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0146_container_sort::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0146_container_sort::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0146_container_sort::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0146_container_sort::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0146_container_sort::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0146_container_sort::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0146_container_sort::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0147_exiva_settings::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0147_exiva_settings::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0147_exiva_settings::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0147_exiva_settings::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0147_exiva_settings::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0147_exiva_settings::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0147_exiva_settings::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::gem_presentation::Live>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::gem_presentation::Live>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::gem_presentation::Live>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::gem_presentation::Live>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::gem_presentation::Live>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::gem_presentation::Live>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::gem_presentation::Live>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::wheel_presentation::Live>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::wheel_presentation::Live>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::wheel_presentation::Live>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::wheel_presentation::Live>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::wheel_presentation::Live>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::wheel_presentation::Live>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0148_wheel_allocation::wheel_presentation::Live>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0149_raid_schedule::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0149_raid_schedule::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0149_raid_schedule::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0149_raid_schedule::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0149_raid_schedule::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0149_raid_schedule::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0149_raid_schedule::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0150_house_podium::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0150_house_podium::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0150_house_podium::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0150_house_podium::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0150_house_podium::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0150_house_podium::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0150_house_podium::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0151_daily_boost::cl25j_feature_commands_cross_the_session_loop::{closure#0}::Features>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0151_daily_boost::cl25j_feature_commands_cross_the_session_loop::{closure#0}::Features>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0151_daily_boost::cl25j_feature_commands_cross_the_session_loop::{closure#0}::Features>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0151_daily_boost::cl25j_feature_commands_cross_the_session_loop::{closure#0}::Features>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0151_daily_boost::cl25j_feature_commands_cross_the_session_loop::{closure#0}::Features>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0151_daily_boost::cl25j_feature_commands_cross_the_session_loop::{closure#0}::Features>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0151_daily_boost::cl25j_feature_commands_cross_the_session_loop::{closure#0}::Features>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::exaltation_session::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::exaltation_session::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::exaltation_session::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::exaltation_session::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::exaltation_session::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::exaltation_session::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::exaltation_session::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::preview_session::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::preview_session::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::preview_session::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::preview_session::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::preview_session::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::preview_session::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::preview_session::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::resource_session::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::resource_session::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::resource_session::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::resource_session::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::resource_session::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::resource_session::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0152_item_forge::resource_session::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::browser::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::browser::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::browser::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::browser::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::browser::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::browser::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::browser::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::cosmetic_tokens::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::cosmetic_tokens::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::cosmetic_tokens::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::cosmetic_tokens::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::cosmetic_tokens::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::cosmetic_tokens::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0154_store::cosmetic_tokens::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0165_hireling::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0165_hireling::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0165_hireling::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0165_hireling::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0165_hireling::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0165_hireling::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0165_hireling::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0168_animus_mastery::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0168_animus_mastery::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0168_animus_mastery::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0168_animus_mastery::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0168_animus_mastery::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0168_animus_mastery::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0168_animus_mastery::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::arena_controls_cross_the_session_loop::{closure#0}::Features>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::arena_controls_cross_the_session_loop::{closure#0}::Features>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::arena_controls_cross_the_session_loop::{closure#0}::Features>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::arena_controls_cross_the_session_loop::{closure#0}::Features>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::arena_controls_cross_the_session_loop::{closure#0}::Features>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::arena_controls_cross_the_session_loop::{closure#0}::Features>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::arena_controls_cross_the_session_loop::{closure#0}::Features>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::hazard_play::play::{closure#0}::Server>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::hazard_play::play::{closure#0}::Server>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::hazard_play::play::{closure#0}::Server>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::hazard_play::play::{closure#0}::Server>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::hazard_play::play::{closure#0}::Server>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::hazard_play::play::{closure#0}::Server>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::hazard_play::play::{closure#0}::Server>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::tibiadrome_controls_cross_session_and_preserve_server_authority::{closure#0}::Server>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::tibiadrome_controls_cross_session_and_preserve_server_authority::{closure#0}::Server>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::tibiadrome_controls_cross_session_and_preserve_server_authority::{closure#0}::Server>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::tibiadrome_controls_cross_session_and_preserve_server_authority::{closure#0}::Server>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::tibiadrome_controls_cross_session_and_preserve_server_authority::{closure#0}::Server>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::tibiadrome_controls_cross_session_and_preserve_server_authority::{closure#0}::Server>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0170_arena::tibiadrome_controls_cross_session_and_preserve_server_authority::{closure#0}::Server>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::details::DetailsPeer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::details::DetailsPeer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::details::DetailsPeer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::details::DetailsPeer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::details::DetailsPeer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::details::DetailsPeer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0182_daily_reward::details::DetailsPeer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::shaping_recovery::SelectOnCatalogue>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::shaping_recovery::SelectOnCatalogue>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::shaping_recovery::SelectOnCatalogue>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::shaping_recovery::SelectOnCatalogue>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::shaping_recovery::SelectOnCatalogue>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::shaping_recovery::SelectOnCatalogue>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0195_weapon_proficiency::live_state::shaping_recovery::SelectOnCatalogue>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::achievements::AchievementRoomReturn>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::achievements::AchievementRoomReturn>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::achievements::AchievementRoomReturn>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::achievements::AchievementRoomReturn>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::achievements::AchievementRoomReturn>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::achievements::AchievementRoomReturn>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::achievements::AchievementRoomReturn>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::item_summary::inbox_receives_superseded_stash_reply::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::item_summary::inbox_receives_superseded_stash_reply::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::item_summary::inbox_receives_superseded_stash_reply::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::item_summary::inbox_receives_superseded_stash_reply::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::item_summary::inbox_receives_superseded_stash_reply::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::item_summary::inbox_receives_superseded_stash_reply::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::item_summary::inbox_receives_superseded_stash_reply::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::navigation::gap_cl1_session_loop_delivers_combat_modifiers_and_stamina::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::navigation::gap_cl1_session_loop_delivers_combat_modifiers_and_stamina::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::navigation::gap_cl1_session_loop_delivers_combat_modifiers_and_stamina::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::navigation::gap_cl1_session_loop_delivers_combat_modifiers_and_stamina::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::navigation::gap_cl1_session_loop_delivers_combat_modifiers_and_stamina::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::navigation::gap_cl1_session_loop_delivers_combat_modifiers_and_stamina::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0199_cyclopedia_character::navigation::gap_cl1_session_loop_delivers_combat_modifiers_and_stamina::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0207_house_furniture_wrap::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0207_house_furniture_wrap::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0207_house_furniture_wrap::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0207_house_furniture_wrap::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0207_house_furniture_wrap::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0207_house_furniture_wrap::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0207_house_furniture_wrap::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0224_boss_rewards::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0224_boss_rewards::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0224_boss_rewards::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0224_boss_rewards::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0224_boss_rewards::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0224_boss_rewards::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0224_boss_rewards::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0230_browse_field::feedback::RemovalPeer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0230_browse_field::feedback::RemovalPeer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0230_browse_field::feedback::RemovalPeer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0230_browse_field::feedback::RemovalPeer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0230_browse_field::feedback::RemovalPeer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0230_browse_field::feedback::RemovalPeer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0230_browse_field::feedback::RemovalPeer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0233_player_typing::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0233_player_typing::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0233_player_typing::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0233_player_typing::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0233_player_typing::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0233_player_typing::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0233_player_typing::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0250_hireling_management::hireling_management_crosses_the_real_session_loop::{closure#0}::Features>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0250_hireling_management::hireling_management_crosses_the_real_session_loop::{closure#0}::Features>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0250_hireling_management::hireling_management_crosses_the_real_session_loop::{closure#0}::Features>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0250_hireling_management::hireling_management_crosses_the_real_session_loop::{closure#0}::Features>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0250_hireling_management::hireling_management_crosses_the_real_session_loop::{closure#0}::Features>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0250_hireling_management::hireling_management_crosses_the_real_session_loop::{closure#0}::Features>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0250_hireling_management::hireling_management_crosses_the_real_session_loop::{closure#0}::Features>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0259_chat_public_channels::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0259_chat_public_channels::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0259_chat_public_channels::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0259_chat_public_channels::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0259_chat_public_channels::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0259_chat_public_channels::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0259_chat_public_channels::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0274_loyalty_skills::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0274_loyalty_skills::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0274_loyalty_skills::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0274_loyalty_skills::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0274_loyalty_skills::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0274_loyalty_skills::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0274_loyalty_skills::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0445_house_furniture_rotation::session_delivers_furniture_catalogue_and_rotation_replies::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0445_house_furniture_rotation::session_delivers_furniture_catalogue_and_rotation_replies::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0445_house_furniture_rotation::session_delivers_furniture_catalogue_and_rotation_replies::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0445_house_furniture_rotation::session_delivers_furniture_catalogue_and_rotation_replies::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0445_house_furniture_rotation::session_delivers_furniture_catalogue_and_rotation_replies::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0445_house_furniture_rotation::session_delivers_furniture_catalogue_and_rotation_replies::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0445_house_furniture_rotation::session_delivers_furniture_catalogue_and_rotation_replies::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_account_achievements::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_account_achievements::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_account_achievements::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_account_achievements::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_account_achievements::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_account_achievements::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_account_achievements::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_movement_spells::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_movement_spells::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_movement_spells::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_movement_spells::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_movement_spells::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_movement_spells::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_movement_spells::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::performance_tests::MeasuredPeer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::performance_tests::MeasuredPeer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::performance_tests::MeasuredPeer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::performance_tests::MeasuredPeer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::performance_tests::MeasuredPeer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::performance_tests::MeasuredPeer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::performance_tests::MeasuredPeer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::server_resources_reach_hud::Resources>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::server_resources_reach_hud::Resources>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::server_resources_reach_hud::Resources>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::server_resources_reach_hud::Resources>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::server_resources_reach_hud::Resources>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::server_resources_reach_hud::Resources>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::server_resources_reach_hud::Resources>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::t175_t176_confirmed_conditions_reach_independent_hud_and_status_displays::Resources>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::t175_t176_confirmed_conditions_reach_independent_hud_and_status_displays::Resources>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::t175_t176_confirmed_conditions_reach_independent_hud_and_status_displays::Resources>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::t175_t176_confirmed_conditions_reach_independent_hud_and_status_displays::Resources>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::t175_t176_confirmed_conditions_reach_independent_hud_and_status_displays::Resources>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::t175_t176_confirmed_conditions_reach_independent_hud_and_status_displays::Resources>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_reference_preferences::t175_t176_confirmed_conditions_reach_independent_hud_and_status_displays::Resources>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_status_flows::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_status_flows::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_status_flows::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_status_flows::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_status_flows::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_status_flows::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_local_status_flows::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::AutomaticQueryHandoff>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::AutomaticQueryHandoff>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::AutomaticQueryHandoff>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::AutomaticQueryHandoff>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::AutomaticQueryHandoff>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::AutomaticQueryHandoff>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::AutomaticQueryHandoff>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::presentation_gate::Destination>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::presentation_gate::Destination>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::presentation_gate::Destination>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::presentation_gate::Destination>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::presentation_gate::Destination>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::presentation_gate::Destination>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::marker_scope::presentation_gate::Destination>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Dropper>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Dropper>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Dropper>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Dropper>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Dropper>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Dropper>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Dropper>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Recorder>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Recorder>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Recorder>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Recorder>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Recorder>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Recorder>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::wire_frame::tests::Recorder>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<oteryn_client::traffic::Counting<tokio_rustls::client::TlsStream<tokio::net::tcp::stream::TcpStream>>>>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_session::Session<tokio::io::util::mem::DuplexStream>>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<staff_nx1::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<staff_nx1::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<staff_nx1::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<staff_nx1::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<staff_nx1::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<staff_nx1::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<staff_nx1::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<support_delivery::Peer>::{closure#0}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<support_delivery::Peer>::{closure#1}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<support_delivery::Peer>::{closure#2}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<support_delivery::Peer>::{closure#3}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<support_delivery::Peer>::{closure#4}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<support_delivery::Peer>::{closure#5}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:27 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<support_delivery::Peer>::{closure#6}>::{closure#2}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0025_appearance::view::memorial::tests::Peer>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0063_market::input::coins::tests::Peer>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::feature_0450_server_modal::protocol::tests::Peer>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::refusal_details::driver_tests::Peer>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Fake>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::HandoffPeer>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::Pushing>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0007_chat::Peer>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0008_achievement_notices::Peer>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0009_highscores::HighscoresPeer>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::Peer>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk::Peer>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0014_container_tree::bulk_session::BulkSession>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0025_appearance::Peer>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0031_tutorial_notices::NoticePeer>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0036_chat_guild_room::Peer>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#3}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#4}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#5}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0039_timed_item::Peer>::{closure#6}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#0}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#1}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#2}>::{closure#3}
apps/client/src/play/mailbox/logout/initialize.rs:34 <oteryn_client::play::mailbox::logout::ExchangeRegistry>::initialize_panels::<oteryn_client::play::session_initialize::initialize<oteryn_client::play::tests::feature_0040_guild::Peer>::{closure#3}>::{closure#3}
```

## Failed tests

**41 failed**, 3,158 passed, and 0 ignored.

- `browser::empty_directory_stays_offline_without_oauth` · `thread 'browser::empty_directory_stays_offline_without_oauth' (23398) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::eligible_character_issues_ticket_for_confirmed_pair` · `thread 'browser::eligible_character_issues_ticket_for_confirmed_pair' (23397) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::directory_owner_labels_never_supply_the_playable_roster` · `thread 'browser::directory_owner_labels_never_supply_the_playable_roster' (23396) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::character_refresh_revalidates_pair_before_ticket` · `thread 'browser::character_refresh_revalidates_pair_before_ticket' (23395) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::empty_owner_roster_can_create_without_ticket` · `thread 'browser::empty_owner_roster_can_create_without_ticket' (23399) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::failed_callback_never_reaches_ticket` · `thread 'browser::failed_callback_never_reaches_ticket' (23400) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::failed_exchange_never_reads_roster_or_tickets` · `thread 'browser::failed_exchange_never_reads_roster_or_tickets' (23401) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::fresh_entry_starts_with_anonymous_directory` · `thread 'browser::fresh_entry_starts_with_anonymous_directory' (23402) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::invalid_character_action_cannot_issue_ticket` · `thread 'browser::invalid_character_action_cannot_issue_ticket' (23403) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::invalid_pair_cannot_start_auth` · `thread 'browser::invalid_pair_cannot_start_auth' (23404) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::oauth_success_reads_separate_owner_roster` · `thread 'browser::oauth_success_reads_separate_owner_roster' (23405) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::owner_roster_failure_never_issues_ticket` · `thread 'browser::owner_roster_failure_never_issues_ticket' (23406) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::post_auth_channel_removed_blocks_ticket` · `thread 'browser::post_auth_channel_removed_blocks_ticket' (23408) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::owner_roster_is_followed_by_bearer_directory` · `thread 'browser::owner_roster_is_followed_by_bearer_directory' (23407) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::post_auth_roster_mismatch_blocks_ticket` · `thread 'browser::post_auth_roster_mismatch_blocks_ticket' (23411) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::post_auth_pair_filters_playable_roster` · `thread 'browser::post_auth_pair_filters_playable_roster' (23410) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::public_200_presents_worlds_and_channels` · `thread 'browser::public_200_presents_worlds_and_channels' (23412) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::post_auth_directory_failure_blocks_both_ticket_routes` · `thread 'browser::post_auth_directory_failure_blocks_both_ticket_routes' (23409) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::public_decode_failure_blocks_all_auth` · `thread 'browser::public_decode_failure_blocks_all_auth' (23415) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::public_empty_blocks_device_and_browser` · `thread 'browser::public_empty_blocks_device_and_browser' (23416) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::reentry_retry_fetches_directory_again` · `thread 'browser::reentry_retry_fetches_directory_again' (23421) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::return_from_services_rechecks_before_game_oauth` · `thread 'browser::return_from_services_rechecks_before_game_oauth' (23422) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::terminal_ticket_refusal_does_not_fallback` · `thread 'browser::terminal_ticket_refusal_does_not_fallback' (23423) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::three_channels_select_then_emits_oauth_start` · `thread 'browser::three_channels_select_then_emits_oauth_start' (23424) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::ticket_handoff_preserves_selected_channel` · `thread 'browser::ticket_handoff_preserves_selected_channel' (23428) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::unavailable_directory_stays_offline_without_oauth` · `thread 'browser::unavailable_directory_stays_offline_without_oauth' (23432) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::valid_callback_exchanges_code_after_selection` · `thread 'browser::valid_callback_exchanges_code_after_selection' (23433) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::validated_pair_precedes_browser_handoff` · `thread 'browser::validated_pair_precedes_browser_handoff' (23434) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `device::cancel_and_late_replies_cannot_advance_entry` · `thread 'device::cancel_and_late_replies_cannot_advance_entry' (23435) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `device::device_roster_failure_rechecks_before_oauth` · `thread 'device::device_roster_failure_rechecks_before_oauth' (23436) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::device_terminal_refusal_does_not_open_browser` · `thread 'device::device_terminal_refusal_does_not_open_browser' (23437) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::device_ticket_failure_rechecks_before_oauth` · `thread 'device::device_ticket_failure_rechecks_before_oauth' (23442) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::enrollment_recovery_rechecks_before_second_oauth` · `thread 'device::enrollment_recovery_rechecks_before_second_oauth' (23443) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::gateway_device_rejection_rechecks_before_replacement_ticket` · `thread 'device::gateway_device_rejection_rechecks_before_replacement_ticket' (23447) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::gateway_grant_must_match_confirmed_pair` · `thread 'device::gateway_grant_must_match_confirmed_pair' (23450) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `device::return_from_manage_account_waits_for_character_choice` · `thread 'device::return_from_manage_account_waits_for_character_choice' (23461) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::remembered_success_revalidates_without_browser` · `thread 'device::remembered_success_revalidates_without_browser' (23459) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::validated_pair_precedes_device_roster` · `thread 'device::validated_pair_precedes_device_roster' (23465) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::neither_ticket_route_can_bypass_any_entry_gate` · `thread 'device::neither_ticket_route_can_bypass_any_entry_gate' (23452) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `crash_delivery_reports_durable_success_and_retention` · `Error: "no command"`
- `survey_delivery_reports_durable_success_and_retention` · `Error: "no command"`
