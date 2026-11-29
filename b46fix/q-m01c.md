Reasoning effort: high. Single agent, no subagents.

Task q-m01c: player bundle steps are paced by the tile's stored ground speed instead of the Engineering 150 source, with a walk-safe fallback, and ADR-0021 records the switch. This is a contract change (coordinator GO 2026-11-29); it gets an effort-high review.
BASE origin/staging daebf3ea4ce0aa3449471d0e22f81192da42fc9f (verify with git rev-parse). Branch claude/happy-davinci-ijz3wy-q-m01c from BASE. Commit (author blakinio <75369544+blakinio@users.noreply.github.com>) and `git push origin claude/happy-davinci-ijz3wy-q-m01c`: no PR, no force, no other branch. If you cannot push, give the full diff (`git diff --cached --binary` of all changes), its md5 and its base64 (`base64 -w0`) in a ```b64 block.

Why: Tibia Global and Crystal both pace a step by the ground item's waypoints/speed. White marble (appearance 409, waypoints=100, official 15.30 client archive and Crystal) takes 400 ms at base speed today 550 ms because the server paces with the Engineering 150. S7 lane q-m01 measured it (M01.client).

Client evidence (S6, read on origin/staging; the client needs no change):
- Local step and prewalk glide for the server's StepOutcome.step_wait_ms: apps/client/src/features/0013-paced-movement/protocol.rs:74-100, input.rs:18-37.
- Remote and own actor glide for motion.step_duration_ms: apps/client/src/features/0502-actor-motion/scene.rs:84, apps/client/src/features/local-world-view/view.rs:293-306.
- A fixed 150 is only the client fallback when step_wait_ms == 0: protocol.rs:10-14, crates/client-simulation/src/movement.rs:14.
- Tile ground_speed in the client feeds only the minimap walkable flag: apps/client/src/features/local-minimap/state.rs:336.

Step 1: apply this diff from S7's commit 60c9f7a3 (md5 of the diff text cf2231af3ce09f0e1fd379b4f97cf4e1; it applies cleanly to BASE with `git apply`):
```diff
diff --git a/crates/gameplay/dispatch/src/gameplay_transport/actor_movement.rs b/crates/gameplay/dispatch/src/gameplay_transport/actor_movement.rs
index 2563db71d09..066c5796845 100644
--- a/crates/gameplay/dispatch/src/gameplay_transport/actor_movement.rs
+++ b/crates/gameplay/dispatch/src/gameplay_transport/actor_movement.rs
@@ -309,7 +309,7 @@ pub(in crate::gameplay_transport) fn prewalk_forecast(
             if proof.destination() != onto {
                 return 0;
             }
-            duration_onto(&EngineeringGroundSpeed, onto, speed, direction)
+            duration_onto(&proof, onto, speed, direction)
         } else if source {
             let Ok(proof) = crate::movement::source_floor_change::prepare_source_step(
                 runtime, cells, actor, session, expected, direction,
@@ -637,7 +637,7 @@ fn bundle_step(
     if blocking.blocks(cell(onto)) {
         return Err(MovementError::Blocked);
     }
-    let duration = duration_onto(&EngineeringGroundSpeed, onto, speed, direction)?;
+    let duration = duration_onto(&proof, onto, speed, direction)?;
     runtime
         .commit_source_step(proof)
         .map(|snapshot| (snapshot, duration))
diff --git a/crates/gameplay/dispatch/src/gameplay_transport/world_map.rs b/crates/gameplay/dispatch/src/gameplay_transport/world_map.rs
index 660aed2047b..aee688df18c 100644
--- a/crates/gameplay/dispatch/src/gameplay_transport/world_map.rs
+++ b/crates/gameplay/dispatch/src/gameplay_transport/world_map.rs
@@ -345,9 +345,8 @@ fn plan_with_house<F: MapFacts>(
         };
         let overlay = overlays.as_ref().and_then(|tiles| tiles[index]);
         let start = pool.len();
-        let stored =
+        let ground_speed =
             view::compose_into(source.overlay.base(), overlay, source.facts, pos, &mut pool)?;
-        let ground_speed = crate::map::boot::view_ground_speed(pos, stored);
         append_house(pos, &mut pool);
         *slot = Slot {
             start,
diff --git a/crates/gameplay/dispatch/src/gameplay_transport/world_map_tests.rs b/crates/gameplay/dispatch/src/gameplay_transport/world_map_tests.rs
index 3c9bda7fcf9..ca43ed981f1 100644
--- a/crates/gameplay/dispatch/src/gameplay_transport/world_map_tests.rs
+++ b/crates/gameplay/dispatch/src/gameplay_transport/world_map_tests.rs
@@ -992,10 +992,9 @@ fn a_diagonal_step_sends_at_most_31_tiles_per_floor_and_matches_a_fresh_snapshot
     assert_eq!(fixture.step(tp(31, 31, -7)), None);
 }
 
-/// §2.4: until MAP-CLIENT-1 the view sends the Engineering 150 speed the server paces with,
-/// not the bundle's stored ground speed.
+/// Domain 17 publishes the same ground speed the bundle step uses.
 #[test]
-fn the_view_sends_the_engineering_ground_speed_not_the_stored_one() {
+fn the_view_sends_the_stored_ground_speed() {
     let mut fixture = Fixture::with_ground_speed(vec![(ACTOR, vec![item(GRASS)])], 220);
     assert_eq!(
         fixture
@@ -1007,7 +1006,7 @@ fn the_view_sends_the_engineering_ground_speed_not_the_stored_one() {
         220
     );
     fixture.join(ACTOR);
-    assert_eq!(fixture.client_tile(ACTOR).expect("tile").ground_speed, 150);
+    assert_eq!(fixture.client_tile(ACTOR).expect("tile").ground_speed, 220);
 }
 
 #[test]
diff --git a/crates/gameplay/world/src/map/boot.rs b/crates/gameplay/world/src/map/boot.rs
index 7926136d876..0f5ec83758b 100644
--- a/crates/gameplay/world/src/map/boot.rs
+++ b/crates/gameplay/world/src/map/boot.rs
@@ -19,7 +19,7 @@ use crate::content::{
     NativeEntryMovementCells,
 };
 use crate::foundation::{ChannelId, RuntimeScopeRefV1, WorldId};
-use crate::movement::speed::{EngineeringGroundSpeed, GroundSpeedSource};
+use crate::movement::speed::GroundSpeedSource;
 use oteryn_gameplay_content::content::{ProjectV2SpawnEligibility, ProjectV2SpawnPeriod};
 use oteryn_gameplay_entities::carrier::ActivationSpawnPoint;
 use oteryn_world_bundle::bundle;
@@ -577,23 +577,6 @@ fn scan(
     Ok((facts, blocked, floors))
 }
 
-/// The one ground speed switch point of a bundle World (§2.4): the server paces every step with
-/// the Engineering 150 source until MAP-CLIENT-1, not the bundle's stored ground speed.
-fn ground_speed(pos: TilePos) -> u16 {
-    EngineeringGroundSpeed.ground_speed(LogicalCell {
-        x: i32::from(pos.x),
-        y: i32::from(pos.y),
-        z: -i32::from(pos.floor),
-    })
-}
-
-/// The ground speed domain 17 sends for `pos`, whose base ground stores `stored` (0 without a
-/// ground item): the speed the server paces with ([`ground_speed`]), so server and client stay
-/// on the Engineering 150 source until MAP-CLIENT-1; 0 without a ground item.
-pub fn view_ground_speed(pos: TilePos, stored: u16) -> u16 {
-    if stored == 0 { 0 } else { ground_speed(pos) }
-}
-
 /// A tile a player can enter: its ground is walkable and no entry blocks it.
 fn enterable(base: &WorldBase, blocked: &BTreeSet<TilePos>, pos: TilePos) -> bool {
     base.tile(pos.x, pos.y, pos.floor)
@@ -833,10 +816,9 @@ impl BundleWorld {
             && !self.map.facts.doors().blocks(pos)
     }
 
-    /// The ground speed a step onto `pos` uses. This is the one switch point: Engineering 150
-    /// until the map's own ground speed is served (MAP-CLIENT-1).
+    /// The ground speed of the currently composed tile.
     pub fn ground_speed(&self, pos: TilePos) -> u16 {
-        ground_speed(pos)
+        self.map.ground_speed_at(pos)
     }
 
     /// The Channel's movement cells over this bundle: `entry`'s scope in the bundle's frame and
@@ -880,7 +862,27 @@ pub struct BundleMap {
     pub spell_tiles: Arc<BundleSpellTiles>,
 }
 
+impl GroundSpeedSource for BundleMap {
+    fn ground_speed(&self, cell: LogicalCell) -> u16 {
+        tile_pos(cell).map_or(0, |pos| self.ground_speed_at(pos))
+    }
+}
+
 impl BundleMap {
+    // Match domain 17: active phase ground takes precedence over the base tile.
+    fn ground_speed_at(&self, pos: TilePos) -> u16 {
+        use super::view::MapFacts;
+        match self.facts.phase_tile(pos) {
+            Ok(Some(tile)) => tile.ground_speed,
+            Ok(None) => self
+                .overlay
+                .base()
+                .tile(pos.x, pos.y, pos.floor)
+                .map_or(0, |tile| tile.stored_ground_speed()),
+            Err(_) => 0,
+        }
+    }
+
     fn bind_phase_owner(self) -> Result<Arc<Self>, BootRefusal> {
         let map = Arc::new(self);
         if !map
diff --git a/crates/gameplay/world/src/map/floor.rs b/crates/gameplay/world/src/map/floor.rs
index fde00751d8a..7710b3a96ab 100644
--- a/crates/gameplay/world/src/map/floor.rs
+++ b/crates/gameplay/world/src/map/floor.rs
@@ -538,8 +538,12 @@ pub fn resolve_teleport_arrival(
 
 /// The floor table of the bundle `cells` run over; `None` on a fixture or source World.
 pub fn table_of(cells: &NativeEntryMovementCells) -> Option<&FloorTable> {
+    bundle_map(cells).map(|map| &map.floors)
+}
+
+fn bundle_map(cells: &NativeEntryMovementCells) -> Option<&super::boot::BundleMap> {
     match cells.index() {
-        NativeMovementCollisionIndex::Bundle(index) => Some(&index.map().floors),
+        NativeMovementCollisionIndex::Bundle(index) => Some(index.map()),
         _ => None,
     }
 }
@@ -866,6 +870,13 @@ fn destination(
     ))
 }
 
+impl crate::movement::speed::GroundSpeedSource for BundleStepProof<'_> {
+    fn ground_speed(&self, cell: LogicalCell) -> u16 {
+        use crate::movement::speed::GroundSpeedSource;
+        bundle_map(self.cells).map_or(0, |map| GroundSpeedSource::ground_speed(map, cell))
+    }
+}
+
 impl BundleStepProof<'_> {
     /// Canary pacifies after any intermediate floor change or successful teleport.
     pub const fn starts_stairhop(&self) -> bool {
```

Acceptance (red first, then green; keep the red output):
1. Walk-safe fallback (MUST): a step is never refused because the stored ground speed is 0. In BundleMap::ground_speed_at (crates/gameplay/world/src/map/boot.rs, added by the diff), a walkable tile whose composed ground speed is 0 (no base ground item, a ground item without waypoints, or a phase_tile error) returns 150 (the former Engineering value; cite movement::speed::EngineeringGroundSpeed). Domain 17 keeps sending what the client draws: send the same value the server paces with, so a tile that paces at 150 is not shown as non-walkable on the minimap. State which choice you made for the view and why.
   Test: bundle_step_on_tile_without_stored_ground_speed_walks_at_150 through the real bundle step caller (actor_movement.rs bundle_step / the dispatch walk path): red on the diff alone (NotQualified), green after.
2. Pacing test: bundle_step_on_white_marble_takes_400ms_at_base_speed through the real step path, using a fixture tile with stored ground speed 100 (no hand-typed duration: compute the expected value from the same speed table the server uses, and assert it equals 400 ms for the base speed you use, citing the table).
3. Non-zero durations: a test that every moved step through the dispatch walk path returns StepOutcome.step_wait_ms > 0 and the actor-motion step_duration_ms > 0, for a tile with stored speed 100, one with 150 and one without a stored speed.
4. world_map_tests.rs: the diff changes the pinned 150 to 220. Do not hand-type it: assert against the fixture tile's own stored ground speed read from the fixture (so the test pins "view sends the stored speed", not a literal).
5. ADR-0021: amend docs/architecture/ADR-0021-world-map-runtime-loading.md lines 59-61 ("Production keeps the 150 source until MAP-CLIENT-1 switches server and client together") with one dated paragraph: 2026-11-29, coordinator decision; the server now paces from the map source; the client already paces from the server's step durations (cite the S6 file:lines above), so the switch is server-only; tiles without a stored speed fall back to 150. Also update the comment in boot.rs that referred to the switch point.
6. Grep the dispatch and game-server tests for step-timing pins that assumed 150 on a non-150 tile (e.g. 550 ms, 150) and list each with file:line; update only those numbers, by computation from the stored speed, never loosened.

Owned paths: crates/gameplay/world/src/map/boot.rs, crates/gameplay/world/src/map/floor.rs, crates/gameplay/dispatch/src/gameplay_transport/actor_movement.rs, world_map.rs, world_map_tests.rs, the timing tests found in 6, one new test module if needed (auto-mounted dirs for PG cases, Ok(()) without OTERYN_TEST_POSTGRES_ADMIN_URL), and ADR-0021. Nothing else: no client files, no wire change, no migration, no capability.

Checks: cargo fmt --check; cargo check -p oteryn-gameplay-world --tests; cargo check -p oteryn-gameplay-dispatch --tests (default and --features qualification-clock); quick tests: cargo test -p oteryn-gameplay-world --lib map, cargo test -p oteryn-gameplay-dispatch --lib world_map, plus the new tests. PostgreSQL runs: "deferred: needs cargo test".
No stubs, no todo!/unimplemented!, no #[ignore], no loosened assertions. Do not hold the runtime lock across an unrelated .await.

Final reply: branch, pushed SHA, BASE; diff stat; file:line per criterion; the red outputs; check outputs; the list from 6; anything not done. Never end a turn with only a status; end only after a push or a verbatim hard blocker.
