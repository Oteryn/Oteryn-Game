//! Equipment-gated STEP over the retained source geometry and authored catalogue.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug, id},
    quest_world_callbacks_fixtures::{local, scenario, wire},
};
use crate::map::{floor, overlay::TilePos};
use oteryn_gameplay_quests::quest::{sea_serpent, world_callbacks::Position};
use oteryn_protocol_oteryn::{
    chat::ChatLine,
    world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
        encode_step_intent,
    },
};

#[derive(Clone, Copy)]
pub(super) struct Dive {
    pub(super) start: Position,
    trigger: Position,
    landing: Position,
    direction: StepDirection,
    sea_serpent: bool,
}

pub(super) fn dive(name: &str) -> Option<Dive> {
    let pos = |x, y, floor| Position { x, y, floor };
    // Crystal's Sea Serpent config and Troll Sabotage action 50365. The
    // destination is independent of the loaded callback's teleport field.
    let (start, trigger, landing, direction, sea_serpent) = match name {
        "sea-serpent-dive-north" => (
            pos(31938, 31042, -6),
            pos(31938, 31041, -6),
            pos(31938, 31041, -8),
            StepDirection::North,
            true,
        ),
        "sea-serpent-dive-south" => (
            pos(31939, 31049, -6),
            pos(31939, 31050, -6),
            pos(31912, 31187, -9),
            StepDirection::South,
            true,
        ),
        "troll-sabotage/dive-north" => (
            pos(33235, 31748, -7),
            pos(33234, 31748, -7),
            pos(33247, 31771, -8),
            StepDirection::West,
            false,
        ),
        _ => return None,
    };
    Some(Dive {
        start,
        trigger,
        landing,
        direction,
        sea_serpent,
    })
}

pub(super) fn run(name: &'static str, dive: Dive) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        scenario(name, dive.trigger, false)
    })
}

impl Dive {
    pub(super) fn world(
        self,
        native: &crate::content::native_gameplay::NativeGameplayState,
    ) -> TestResult<crate::map::boot::BundleWorld> {
        let tile = |p: Position| TilePos {
            x: p.x,
            y: p.y,
            floor: p.floor,
        };
        super::source_world_crop::compiled_step_passage(
            [tile(self.start), tile(self.trigger), tile(self.landing)],
            native,
        )
    }

    pub(super) async fn exercise(
        self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: &mut AdmittedSession,
        h: &Harness,
    ) -> TestResult {
        let actor = admitted.runtime_actor.ok_or("diver actor")?;
        let session = admitted.game_session_id;
        owner.states.chat.admit(session, "Diver", owner.owner_now());
        let step = async |owner: &ComposedFreshAdmission<'_, '_, '_>,
                          admitted: &mut AdmittedSession,
                          expected,
                          message: Option<&str>|
               -> TestResult {
            let command = admitted.continuity.next_command_id;
            let reply = wire(
                owner,
                admitted,
                command,
                COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                encode_step_intent(self.direction),
            )
            .await?;
            assert_eq!(
                decode_step_result(&reply).map_err(debug)?,
                StepDisposition::Moved
            );
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                local(expected),
            );
            let feedback = owner.states.chat.drain(session);
            if let Some(message) = message {
                assert!(
                    feedback.iter().any(
                        |line| matches!(line, ChatLine::Private { text, .. } if text == message)
                    ),
                    "{feedback:?}"
                );
            } else {
                assert!(feedback.is_empty(), "{feedback:?}");
            }
            Ok(())
        };

        let access = self
            .sea_serpent
            .then_some("You are not yet at the right spot.");
        let helmet_required = self
            .sea_serpent
            .then_some("You have to wear a helmet of the deep.");
        step(owner, admitted, self.start, access).await?;
        if self.sea_serpent {
            super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
                h,
                owner,
                admitted,
                &[(sea_serpent::TRACKS[4].into(), 1)],
                125,
            )
            .await?;
        }
        let item = id(112);
        // Place a helmet in the wrong slot before testing each accepted head item.
        let helmets: &[_] = if self.sea_serpent {
            &[5460, 11585, 13995]
        } else {
            &[5460]
        };
        let definition = |helmet| format!("oteryn:item.tibia.i{helmet}");
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',1,1,encode($1,'hex')::uuid)")
            .bind(item.as_slice()).bind(admitted.world_id.as_bytes().as_slice()).bind(definition(helmets[0]))
            .execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,5,encode($3,'hex')::uuid,encode($3,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(admitted.world_id.as_bytes().as_slice()).bind(item.as_slice())
            .execute(&mut *tx).await?;
        tx.commit().await?;
        step(owner, admitted, self.start, helmet_required).await?;

        for (index, &helmet) in helmets.iter().enumerate() {
            if index > 0 {
                // Restage the same admitted actor so every accepted helmet enters by STEP.
                let map = owner.bundle_map().ok_or("retained dive map")?;
                let doors = floor::BundleDoors(&map.facts);
                let mut runtime = owner.runtime.lock().await;
                let expected = runtime.read_actor_position(actor).map_err(debug)?;
                let proof = floor::prepare_quest_callback_teleport_facing(
                    &runtime,
                    owner.movement_cells(),
                    actor,
                    session,
                    expected,
                    local(self.start),
                    false,
                    &doors,
                    None,
                )
                .map_err(debug)?;
                runtime.commit_source_step(proof).map_err(debug)?;
            }
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE game_character_equipment_slots SET slot=1 WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(item.as_slice()).execute(&mut *tx).await?;
            sqlx::query("UPDATE game_item_instances SET definition_production_key=$2 WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(item.as_slice()).bind(definition(helmet)).execute(&mut *tx).await?;
            tx.commit().await?;
            step(owner, admitted, self.landing, None).await?;
        }
        eprintln!("PG_EXECUTED retained dive at {:?}", self.trigger);
        Ok(())
    }
}
