# Client presentation audit

DIFFERENT 10 · UNSURE 1 · PARTIAL 17 · OK 69 · MISSING 13

Static review of CrystalServer `201189f871d23597b82caf88fd611454a2ddefb8` against Oteryn `bc1bfab206f7`. No execution. The donor is a server. Its packets establish available facts but leave frame timing and widget layout open. OK covers the named result only. NONE means no exact assertion identified in client_phases. Conditional fallbacks do not establish missing content in a live installation. OTCR features require that donor extension. Coverage is incomplete for individual windows, refusals and protocol domains outside the presentation and server-message enums.

## Second review

The shared protocol finding survived a search for independent readers and publishers. The outfit request in `crates/protocol-oteryn/src/appearance.rs:27` and mount motion at `crates/protocol-oteryn/src/actor_motion.rs:26` carry neither separate mount dyes nor the OTCR wing, aura, effect and shader choices. RandomMount in `crates/gameplay/items/src/item_cosmetics.rs:243` draws from item rewards. It cannot select among the rider’s owned mounts on demand.

Actor variants at `crates/protocol-oteryn/src/world_spatial_entities.rs:144` carry icons but no shader, attachment list or speech indicator. Chat at `crates/protocol-oteryn/src/chat.rs:69` carries utterances with one monster mode. Presentation at `crates/protocol-oteryn/src/presentation.rs:148` has transient effects and ambient sound but no attach, detach or music-ID command. The title worker stops independently on admission. The two-cue publisher at `crates/gameplay/dispatch-core/src/gameplay_transport/spell_presentation_publisher.rs:334` uses one source for both IDs.

For client-only timing and controls, OK records the specific behaviour implemented. CrystalServer does not establish identical frame schedules, key bindings or text layout. The correction finding describes a code-level snap. Its perceptibility depends on how far prediction advanced.

## Gaps by cause

### Backpack slot and preview

- CLIENT `apps/client/src/bevy_shell/game_ui/inventory/view.rs:241` **Main backpack before opening a container view** — Before a container view opens, an empty backpack has no preview and a populated one gets only entries.len() cells at line 294. Open views reserve capacity at view/slots.rs:520.
- CLIENT `apps/client/src/bevy_shell/game_ui/inventory.rs:159` **Drag equipped backpack onto ground** — Matching main backpack handle returns None before movement.
- CLIENT `crates/client-ui/src/features/0012-item-equip-drop/state.rs:48` **Equip a new backpack in slot 3** — Backpack cell represents a container destination without a backpack equipment target.

### Movement prediction, facing and optional motion data

- CLIENT `apps/client/src/features/0006-world-spatial-entities/scene.rs:320` **Local facing on entry** — Own sprite uses local facing initialized south at play/construction.rs:53 even when the snapshot supplies another direction.
- CLIENT `apps/client/src/features/0006-world-spatial-entities/scene.rs:321` **Server turns own stationary player** — The sprite reads self.facing. Confirmed steps derive it from displacement at features/0013-paced-movement/protocol.rs:81.
- CLIENT `apps/client/src/features/0013-paced-movement/protocol.rs:104` **Blocked walk restores authoritative direction** — Input sets facing before acknowledgement at input.rs:72. Blocked steps restore position and clear glide only. StepResult in crates/protocol-oteryn/src/world_spatial.rs:104 carries no cancel direction.
- CLIENT `apps/client/src/features/0502-actor-motion/scene.rs:145` **NPC stops facing a different direction from its last step** — An unchanged reported direction loses to the step heading indefinitely until a turn.
- CLIENT `apps/client/src/features/0502-actor-motion/scene.rs:145` **Another player turns during a step** — New direction waits for the glide to finish.
- CLIENT `apps/client/src/features/0502-actor-motion/scene.rs:145` **Monster turns during a step** — Movement heading masks a fresh turn until arrival.
- CLIENT `apps/client/src/features/0502-actor-motion/scene.rs:145` **NPC turns during a step** — Even a changed direction waits until the glide ends.
- CLIENT `apps/client/src/features/0013-paced-movement/protocol.rs:104` **Prediction correction without jerk** — Rejected prewalk immediately places the actor back at origin and clears the glide. A differing accepted destination also cancels prediction at line 122. No interpolated correction.
- CLIENT `apps/client/src/features/0502-actor-motion/scene.rs:106` **NPC step without motion metadata** — Without negotiated actor motion, adjacent NPC translations use 250 ms regardless of speed. The offer depends on capabilities 6, 13 and 25 at crates/gameplay/dispatch-items/src/gameplay_transport/appearance_change/offer.rs:63.
- CLIENT `apps/client/src/features/0502-actor-motion/scene.rs:73` **Player walking without motion metadata** — Without actor motion the player clock returns zero elapsed time and no gait before sampling even the own walk. Camera glide remains separate. Negotiation gate is connection/serve/setup.rs:617.

### Presentation events lose information or artwork

- CLIENT `apps/client/src/features/0023-presentation/view/methods.rs:270` **Magic effect with unresolved artwork** — Fallback lasts half the cue and draws a square in a limited palette or eight sparks for IDs 29 through 31.
- CLIENT `apps/client/src/features/0023-presentation/protocol.rs:72` **Retain simultaneous effects and text** — Only the last 64 visuals survive before polling even though the wire accepts 1024 events.
- CLIENT `apps/client/src/features/0023-presentation/visual.rs:68` **Projectile with unresolved artwork** — All missing missiles become a yellow 3 by 3 pixel dot.
- CLIENT `apps/client/src/features/0023-presentation/scene.rs:22` **Projectile across floors** — Native publisher connection/serve/native_cues.rs:478 preserves both floors. Wire validation accepts them independently. Both view/methods.rs:344 and view/floors.rs:17 exclude differing floors. Donor forwards from source with XY displacement.
- CLIENT `apps/client/src/features/0023-presentation/visual.rs:139` **Spell incantation without a selected catalogue or matching cast index** — The received spell has no text lookup and methods.rs:339 draws nothing.
- CLIENT `apps/client/src/features/0023-presentation/protocol.rs:21` **Positional sound** — Position sent by spell_presentation_publisher.rs:334 disappears from SoundCue. Playback cannot locate the tile.
- CLIENT `apps/client/src/features/0023-presentation/protocol.rs:25` **Bursts of transient sound** — Once 128 pending entries are occupied more transient IDs are discarded.

### Outfit catalogue, appearance and lighting

- CLIENT `apps/client/src/features/0006-world-spatial-entities/scene.rs:357` **Starter outfits 128 and 136 with four zero indices and no addons** — When no selection exists and palette has at least 133 entries the local view substitutes 95 39 49 116.
- CLIENT `apps/client/src/features/0006-world-spatial-entities/cache.rs:198` **Mount with unresolved artwork** — Rider appears on foot. Affected live IDs unknown.
- CLIENT `apps/client/src/features/0006-world-spatial-entities/cache.rs:152` **Actor disguised as an item** — Look::Item misses the outfit match and yields a marker. Ground item drawing is restricted to objects.
- CLIENT `apps/client/src/features/0025-appearance/protocol.rs:48` **Clamp head body legs and feet to 132** — Out-of-palette indices reject the draft with a palette warning. Donor clamps each index above 132 to 132. The normal picker only offers catalogue entries.
- CLIENT `apps/client/src/bevy_shell/game_ui/outfit.rs:569` **Open outfit window with no catalogue** — Opening at features/0025-appearance/input.rs:82 is unconditional. Missing snapshot sets Invalid appearance catalogue at protocol.rs:203. Preview shows feedback at outfit.rs:860 but no palette or mount choices.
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

### Frame capture required

- CLIENT `apps/client/src/features/0006-world-spatial-entities/scene.rs:375` **Smooth movement at high zoom** — Remote offsets round before display. In the straight street outside Thais depot, use two players on foot in citizen outfits with no speed items. At maximum zoom record the stationary observer at 60 fps while the other walks east ten tiles. Compare sprite feet and nameplate frame by frame. Expect continuous forward motion without backward jumps or a growing separation.

## OK without an exact qualification assertion

- Stationary remote player facing — `apps/client/src/features/0006-world-spatial-entities/scene.rs:324`
- Stationary monster facing — `apps/client/src/features/0006-world-spatial-entities/scene.rs:325`
- Stationary NPC before first step — `apps/client/src/features/0006-world-spatial-entities/scene.rs:325`
- Chain adjacent confirmed steps — `apps/client/src/features/0013-paced-movement/protocol.rs:135`
- Chain remote steps — `apps/client/src/features/0502-actor-motion/scene.rs:120`
- Floor change — `apps/client/src/features/0502-actor-motion/scene.rs:116`
- Nonadjacent relocation — `crates/client-simulation/src/walk.rs:28`
- Confirmed walk duration — `apps/client/src/features/0013-paced-movement/protocol.rs:116`
- Idle cycle timing follows the selected outfit asset — `apps/client/src/features/0006-world-spatial-entities/cache_outfits.rs:149`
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
- Login music stops on admission — `apps/client/src/bevy_shell/audio/title.rs:43`
- Say locally — `apps/client/src/bevy_shell/speech_bubbles/logic.rs:66`
- Whisper locally — `apps/client/src/bevy_shell/speech_bubbles/logic.rs:66`
- Yell locally — `apps/client/src/bevy_shell/speech_bubbles/logic.rs:67`
- Monster speech — `apps/client/src/bevy_shell/speech_bubbles/logic.rs:74`
- Local speech wraps and expires — `apps/client/src/bevy_shell/speech_bubbles/logic.rs:53`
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
- Hotkey use on self — `apps/client/src/features/local-reference-preferences/custom_dispatch.rs:375`
- Hotkey use on current target — `apps/client/src/features/local-reference-preferences/custom_dispatch.rs:340`
- Hotkey crosshair use — `apps/client/src/features/local-reference-preferences/custom_dispatch.rs:367`
- Hotkey text send versus insert — `apps/client/src/features/local-reference-preferences/custom_dispatch.rs:247`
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
- Empty text window on open — `apps/client/src/features/0115-mail/input.rs:177`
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
