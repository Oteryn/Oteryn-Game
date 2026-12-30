# Client presentation audit

DIFFERENT 7 · UNSURE 17 · PARTIAL 13 · OK 61 · MISSING 12

Static review of CrystalServer `201189f871d23597b82caf88fd611454a2ddefb8` against Oteryn `bc1bfab206f7`. No execution. The donor is a server. Its packets establish available facts but leave frame timing and widget layout open. OK covers the named result only. NONE means no exact assertion identified in client_phases. Conditional fallbacks do not establish missing content in a live installation. OTCR features require that donor extension. Coverage is incomplete for individual windows, refusals and protocol domains outside the presentation and server-message enums.

## Gaps by cause

### Backpack slot treated as storage

- CLIENT `apps/client/src/bevy_shell/game_ui/inventory.rs:159` **Drag equipped backpack onto ground** — Matching main backpack handle returns None before movement.
- CLIENT `crates/client-ui/src/features/0012-item-equip-drop/state.rs:48` **Equip a new backpack in slot 3** — Backpack cell represents a container destination without a backpack equipment target.

### Local facing overrides server direction

- CLIENT `apps/client/src/features/0006-world-spatial-entities/scene.rs:320` **Local facing on entry** — Own sprite uses local facing initialized south at play/construction.rs:53 even when the snapshot supplies another direction.
- CLIENT `apps/client/src/features/0006-world-spatial-entities/scene.rs:321` **Server turns own stationary player** — The sprite reads self.facing. Confirmed steps derive it from displacement at features/0013-paced-movement/protocol.rs:81.
- CLIENT `apps/client/src/features/0502-actor-motion/scene.rs:145` **NPC stops facing a different direction from its last step** — An unchanged reported direction loses to the step heading indefinitely until a turn.
- CLIENT `apps/client/src/features/0502-actor-motion/scene.rs:145` **Another player turns during a step** — New direction waits for the glide to finish.
- CLIENT `apps/client/src/features/0502-actor-motion/scene.rs:145` **Monster turns during a step** — Movement heading masks a fresh turn until arrival.
- CLIENT `apps/client/src/features/0502-actor-motion/scene.rs:145` **NPC turns during a step** — Even a changed direction waits until the glide ends.

### Presentation events lose information or artwork

- CLIENT `apps/client/src/features/0023-presentation/view/methods.rs:270` **Magic effect with unresolved artwork** — Fallback lasts half the cue and draws a square in a limited palette or eight sparks for IDs 29 through 31.
- CLIENT `apps/client/src/features/0023-presentation/protocol.rs:72` **Retain simultaneous effects and text** — Only the last 64 visuals survive before polling even though the wire accepts 1024 events.
- CLIENT `apps/client/src/features/0023-presentation/visual.rs:68` **Projectile with unresolved artwork** — All missing missiles become a yellow 3 by 3 pixel dot.
- CLIENT `apps/client/src/features/0023-presentation/visual.rs:139` **Spell incantation without a selected catalogue or matching cast index** — The received spell has no text lookup and methods.rs:339 draws nothing.
- CLIENT `apps/client/src/features/0023-presentation/protocol.rs:21` **Positional sound** — Position sent by spell_presentation_publisher.rs:334 disappears from SoundCue. Playback cannot locate the tile.
- CLIENT `apps/client/src/features/0023-presentation/protocol.rs:25` **Bursts of transient sound** — Once 128 pending entries are occupied more transient IDs are discarded.

### Appearance and lighting substitutions

- CLIENT `apps/client/src/features/0006-world-spatial-entities/scene.rs:357` **Starter outfits 128 and 136 with four zero indices and no addons** — When no selection exists and palette has at least 133 entries the local view substitutes 95 39 49 116.
- CLIENT `apps/client/src/features/0006-world-spatial-entities/cache.rs:198` **Mount with unresolved artwork** — Rider appears on foot. Affected live IDs unknown.
- CLIENT `apps/client/src/features/0006-world-spatial-entities/cache.rs:152` **Actor disguised as an item** — Look::Item misses the outfit match and yields a marker. Ground item drawing is restricted to objects.
- CLIENT `apps/client/src/features/0019-world-light/view.rs:72` **Zero personal light in darkness with world light below 64 or underground** — Client replaces zero level with 2 and zero colour with 215.

### Fields absent from the server protocol

- SERVER `crates/protocol-oteryn/src/appearance.rs:31` **Choose four separate mount colours from 0 through 132** — Selection carries only a mount key. The renderer passes no mount palette at cache.rs:205.
- SERVER `crates/protocol-oteryn/src/appearance.rs:31` **Random owned mount while mounted** — No random flag accompanies the selected key. Donor game.cpp:6553 chooses an owned mount.
- SERVER `crates/protocol-oteryn/src/appearance.rs:27` **OTCR wing selection** — No wing field in the outfit request.
- SERVER `crates/protocol-oteryn/src/appearance.rs:27` **OTCR aura selection** — No aura field in the outfit request.
- SERVER `crates/protocol-oteryn/src/appearance.rs:27` **OTCR outfit effect selection** — No effect field in the selection.
- SERVER `crates/protocol-oteryn/src/appearance.rs:27` **OTCR shader selection** — No shader name in the selection.
- SERVER `crates/protocol-oteryn/src/world_spatial_entities.rs:144` **OTCR creature shader** — Neither actor variant conveys a shader.
- SERVER `crates/protocol-oteryn/src/world_spatial_entities.rs:144` **OTCR attached effects at first sight** — No attached effect list in the actor detail.
- SERVER `crates/protocol-oteryn/src/presentation.rs:148` **OTCR attach an effect during play** — No persistent attachment event in presentation.
- SERVER `crates/protocol-oteryn/src/presentation.rs:148` **OTCR detach an effect** — No removal event for an attachment.
- SERVER `crates/protocol-oteryn/src/world_spatial_entities.rs:144` **Creature speech indicator including hirelings** — No bubble type in actor detail. Local speech text needs an actual utterance.
- SERVER `crates/protocol-oteryn/src/presentation.rs:181` **Secondary sound with independent source** — Both IDs use the same source. Separate source volume classification is lost.
- SERVER `crates/protocol-oteryn/src/presentation.rs:148` **Server-triggered music ID** — Only ambient and transient cues exist here. Local title music cannot represent the donor music command.
- SERVER `crates/protocol-oteryn/src/chat.rs:73` **Monster yell distinct from ordinary monster speech** — MonsterSay is the only monster mode. Source speech uses it even for yell-range delivery.

### Unverified behaviour

- CLIENT `apps/client/src/features/0006-world-spatial-entities/scene.rs:321` **Blocked walk restores authoritative direction** — No separate cancel direction found in the drawing path.
- CLIENT `apps/client/src/features/0013-paced-movement/protocol.rs:122` **Prediction correction without jerk** — A mismatched prediction clears the walk. Donor supplies no frame interpolation specification.
- CLIENT `apps/client/src/features/0006-world-spatial-entities/scene.rs:375` **Smooth movement at high zoom** — Remote sprite offsets round to whole source pixels. Actual judder unverified.
- CLIENT `apps/client/src/features/0502-actor-motion/scene.rs:106` **NPC step without motion metadata** — Client substitutes 250 ms. Live occurrence unverified.
- CLIENT `apps/client/src/features/0502-actor-motion/scene.rs:73` **Player walking without motion metadata** — No gait or idle elapsed time on this path. Negotiated availability unverified.
- CLIENT `apps/client/src/features/0006-world-spatial-entities/cache.rs:161` **Idle cycle timing** — Asset phases use elapsed time. Donor server gives no frame schedule.
- SERVER `crates/protocol-oteryn/src/appearance.rs:29` **Clamp head body legs and feet to 132** — Four indices exist but identical out-of-range handling unverified.
- CLIENT `apps/client/src/bevy_shell/game_ui/outfit.rs:218` **Open outfit window with no catalogue** — Open panel refreshes its gallery. Empty catalogue behaviour unverified.
- CLIENT `apps/client/src/features/0023-presentation/view/methods.rs:344` **Projectile across floors** — Both ends must be on the viewed floor. Donor modern packet encodes only XY displacement.
- CLIENT `apps/client/src/bevy_shell/audio/title.rs:30` **Disable login music on server request** — Local phase and focus drive the title worker. Explicit command parity unclear.
- CLIENT `apps/client/src/bevy_shell/speech_bubbles/logic.rs:53` **Speech duration and wrapping** — Client uses 275 px and 60 ms per character with a 3 second minimum doubled for yells. Donor supplies no layout.
- CLIENT `apps/client/src/bevy_shell/game_ui/inventory/view.rs:249` **Main backpack before opening a container view** — Preview sizes rows by occupied entries. Actual open container uses another path.
- CLIENT `apps/client/src/bevy_shell/game_ui/hotkeys.rs:53` **Hotkey use on self** — Self target is configurable. End-to-end use feedback unverified.
- CLIENT `apps/client/src/bevy_shell/game_ui/hotkeys.rs:54` **Hotkey use on current target** — Target mode exists. Missing target feedback unverified.
- CLIENT `apps/client/src/bevy_shell/game_ui/hotkeys.rs:55` **Hotkey crosshair use** — Cursor and cursor-position modes exist. Target completion unverified.
- CLIENT `apps/client/src/bevy_shell/game_ui/hotkeys.rs:41` **Hotkey text send versus insert** — Binding stores send flag. Donor does not define key handling.
- CLIENT `apps/client/src/bevy_shell/game_ui/feature_forms.rs:135` **Empty text window on open** — Generic form projection alone cannot establish every window receives content.

## OK without an exact qualification assertion

- Stationary remote player facing — `apps/client/src/features/0006-world-spatial-entities/scene.rs:324`
- Stationary monster facing — `apps/client/src/features/0006-world-spatial-entities/scene.rs:325`
- Stationary NPC before first step — `apps/client/src/features/0006-world-spatial-entities/scene.rs:325`
- Chain adjacent confirmed steps — `apps/client/src/features/0013-paced-movement/protocol.rs:135`
- Chain remote steps — `apps/client/src/features/0502-actor-motion/scene.rs:120`
- Floor change — `apps/client/src/features/0502-actor-motion/scene.rs:116`
- Nonadjacent relocation — `crates/client-simulation/src/walk.rs:28`
- Confirmed walk duration — `apps/client/src/features/0013-paced-movement/protocol.rs:116`
- Switch outfit frames while walking — `apps/client/src/features/0006-world-spatial-entities/cache.rs:161`
- Four independent rider colours — `apps/client/src/features/0006-world-spatial-entities/cache.rs:193`
- Outfit addons — `apps/client/src/features/0006-world-spatial-entities/cache.rs:215`
- Mounted appearance with known artwork — `apps/client/src/features/0006-world-spatial-entities/cache.rs:201`
- Invisible empty outfit — `apps/client/src/features/0006-world-spatial-entities/cache.rs:149`
- Magic effect with resolved artwork — `apps/client/src/features/0023-presentation/view/methods.rs:263`
- Same-floor projectile with resolved art — `apps/client/src/features/0023-presentation/visual.rs:66`
- Secondary damage number — `apps/client/src/features/0023-presentation/view/methods.rs:245`
- Resolved incantation — `apps/client/src/features/0023-presentation/visual.rs:88`
- Two sound IDs — `apps/client/src/features/0023-presentation/protocol.rs:24`
- Ambient loop change — `apps/client/src/features/0023-presentation/protocol.rs:35`
- Say locally — `apps/client/src/bevy_shell/speech_bubbles/logic.rs:66`
- Whisper locally — `apps/client/src/bevy_shell/speech_bubbles/logic.rs:66`
- Yell locally — `apps/client/src/bevy_shell/speech_bubbles/logic.rs:67`
- Monster speech — `apps/client/src/bevy_shell/speech_bubbles/logic.rs:74`
- Magic light — `apps/client/src/features/0023-presentation/scene_lights.rs:31`
- Missile light — `apps/client/src/features/0023-presentation/scene_lights.rs:35`
- Equipment slot refresh — `apps/client/src/bevy_shell/game_ui/inventory/view.rs:227`
- Inventory snapshot unavailable — `apps/client/src/bevy_shell/game_ui/inventory/view.rs:229`
- Drop on a different slot — `apps/client/src/bevy_shell/game_ui/inventory/world_drag.rs:365`
- Drop back on the same item — `apps/client/src/bevy_shell/game_ui/inventory/world_drag.rs:362`
- Drop onto ground — `apps/client/src/bevy_shell/game_ui/inventory/world_drag.rs:368`
- Choose stack amount — `apps/client/src/bevy_shell/game_ui/inventory/world_drag.rs:395`
- Close container from menu — `apps/client/src/bevy_shell/game_ui/inventory/actions.rs:454`
- Navigate to parent — `apps/client/src/bevy_shell/game_ui/inventory/actions.rs:460`
- Rotate carried item — `apps/client/src/bevy_shell/game_ui/inventory/actions.rs:339`
- Context action on a carried item — `apps/client/src/bevy_shell/game_ui/inventory/actions.rs:426`
- Open container separately — `apps/client/src/bevy_shell/game_ui/inventory/actions.rs:294`
- Status text — `apps/client/src/bevy_shell/text_messages.rs:95`
- Warning — `apps/client/src/bevy_shell/text_messages.rs:104`
- Advancement — `apps/client/src/bevy_shell/text_messages.rs:107`
- Boss defeat notice — `apps/client/src/bevy_shell/text_messages.rs:108`
- Party loot notification — `apps/client/src/features/0007-chat/console.rs:596`
- Leader kill notice — `apps/client/src/bevy_shell/game_ui/feature_dialogs/banner_queue.rs:158`
- Empty open container — `apps/client/src/bevy_shell/game_ui/inventory/view/slots.rs:520`
- Paged container — `apps/client/src/bevy_shell/game_ui/inventory/view/slots.rs:477`
- Container occupancy — `apps/client/src/bevy_shell/game_ui/inventory/view/slots.rs:391`
- Blessings button — `apps/client/src/bevy_shell/game_ui/inventory/view.rs:444`
- Store inbox access — `apps/client/src/bevy_shell/game_ui/inventory/view.rs:449`
- Head slot 1 — `crates/client-ui/src/features/0012-item-equip-drop/state.rs:46`
- Neck slot 2 — `crates/client-ui/src/features/0012-item-equip-drop/state.rs:47`
- Backpack slot 3 — `crates/client-ui/src/features/0012-item-equip-drop/state.rs:48`
- Armour slot 4 — `crates/client-ui/src/features/0012-item-equip-drop/state.rs:49`
- Right-hand slot 5 — `crates/client-ui/src/features/0012-item-equip-drop/state.rs:50`
- Left-hand slot 6 — `crates/client-ui/src/features/0012-item-equip-drop/state.rs:51`
- Legs slot 7 — `crates/client-ui/src/features/0012-item-equip-drop/state.rs:52`
- Feet slot 8 — `crates/client-ui/src/features/0012-item-equip-drop/state.rs:53`
- Ring slot 9 — `crates/client-ui/src/features/0012-item-equip-drop/state.rs:54`
- Ammunition slot 10 — `crates/client-ui/src/features/0012-item-equip-drop/state.rs:55`
