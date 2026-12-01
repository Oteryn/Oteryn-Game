use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use super::fixture::{Harness, id};

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use crate::durability::character_authority::ReconciledCharacterAuthority;

use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};

use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

pub(super) const PREFIX: &str = "oteryn:quest-progress/quest/u8_6/afathers_burden/";

const MATERIALS: [(&str, &str, u32); 8] = [
    ("strong sinew", "sinew", 11548),
    ("exquisite wood", "wood", 11547),
    ("spectral cloth", "cloth", 11546),
    ("exquisite silk", "silk", 11545),
    ("magic crystal", "crystal", 11552),
    ("mystic root", "root", 11551),
    ("old iron", "iron", 11549),
    ("flexible dragon scale", "scale", 11550),
];

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    tereban: EntityRef,
) -> TestResult {
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let character = admitted.item_fence.ok_or("corpse reward item fence")?.character_id;
    if owner.root.read_character_backpack(owner.character, character).await?.is_none() {
        super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    }
    let mut initial_xp = experience(h).await?;
    for (index, (keyword, track, source)) in MATERIALS.into_iter().enumerate() {
        let command = 2700 + u64::try_from(index)? * 10;
        super::classic_quests_fixtures::talk(owner, admitted, tereban, command, keyword).await?;
        let missing =
            super::classic_quests_fixtures::talk(owner, admitted, tereban, command + 1, "yes")
                .await?;
        assert!(!missing.is_empty(), "source missing-material reply");
        assert_eq!(
            super::classic_quests_fixtures::progress(
                owner,
                admitted,
                authority,
                &format!("{PREFIX}{track}")
            )
            .await?,
            1
        );
        let corpse = match track {
            "sinew" => Some(("oteryn:creature.heoni", "oteryn:item.tibia.i11590", source)),
            "scale" => Some((
                "oteryn:creature.glitterscale",
                "oteryn:item.tibia.i11589",
                source,
            )),
            _ => None,
        };
        if let Some(corpse) = corpse {
            let before = experience(h).await?;
            claim_material(owner, admitted, h, corpse, command + 10_000).await?;
            initial_xp += experience(h).await? - before;
        } else {
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|()| "fence")?
                .ok_or("fence")?;
            super::quest_world_callbacks_fixtures::input_item(
                owner,
                fence.item_fence(),
                &Offering {
                    position: Position {
                        x: 33293,
                        y: 31677,
                        floor: -15,
                    },
                    item: format!("oteryn:item.tibia.i{source}"),
                    count: 1,
                },
                300 + u64::try_from(index)?,
                true,
            )
            .await?;
        }
        let handed_in: Vec<u8> = sqlx::query_scalar(
            "SELECT uuid_send(i.item_instance_id) FROM game_item_container_entries e
             JOIN game_item_instances i USING (item_instance_id)
             WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1
               AND i.definition_production_key=$2",
        )
        .bind(id(41).as_slice())
        .bind(format!("oteryn:item.tibia.i{source}"))
        .fetch_one(&h.pool)
        .await?;
        super::classic_quests_fixtures::talk(owner, admitted, tereban, command + 2, "no").await?;
        super::classic_quests_fixtures::talk(owner, admitted, tereban, command + 3, keyword)
            .await?;
        super::classic_quests_fixtures::talk(owner, admitted, tereban, command + 4, "yes").await?;
        assert_eq!(
            super::classic_quests_fixtures::progress(
                owner,
                admitted,
                authority,
                &format!("{PREFIX}{track}")
            )
            .await?,
            2
        );
        assert_eq!(
            super::classic_quests_fixtures::progress(
                owner,
                admitted,
                authority,
                &format!("{PREFIX}progress")
            )
            .await?,
            i64::try_from(index + 1)?
        );
        assert_eq!(
            experience(h).await?,
            initial_xp + 2500 * i64::try_from(index + 1)?
        );
        let retired: bool = sqlx::query_scalar(
            "SELECT lifecycle=2 FROM game_item_instances
             WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(&handed_in)
        .fetch_one(&h.pool)
        .await?;
        assert!(retired, "the handed-in instance must be retired");
        assert_eq!(
            carried(h, source).await?,
            0,
            "material must be consumed atomically"
        );
        super::classic_quests_fixtures::talk(owner, admitted, tereban, command + 5, keyword)
            .await?;
        assert_eq!(
            super::classic_quests_fixtures::progress(
                owner,
                admitted,
                authority,
                &format!("{PREFIX}progress")
            )
            .await?,
            i64::try_from(index + 1)?
        );
    }
    super::classic_quests_fixtures::talk(owner, admitted, tereban, 2800, "mission").await?;
    assert_eq!(
        super::classic_quests_fixtures::progress(
            owner,
            admitted,
            authority,
            &format!("{PREFIX}status")
        )
        .await?,
        2
    );
    let expected = initial_xp + 28_000;
    let actual: (i64, i64) = sqlx::query_as("SELECT (SELECT total_experience FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid),(SELECT count(*) FROM game_item_instances WHERE lifecycle=1 AND definition_production_key='oteryn:item.tibia.i11701')")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(actual, (expected, 1));
    super::classic_quests_fixtures::talk(owner, admitted, tereban, 2801, "mission").await?;
    let again: (i64, i64) = sqlx::query_as("SELECT (SELECT total_experience FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid),(SELECT count(*) FROM game_item_instances WHERE lifecycle=1 AND definition_production_key='oteryn:item.tibia.i11701')")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(again, actual, "completed quest must not grant twice");
    Ok(())
}

async fn experience(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT total_experience FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn claim_material(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    source: (&str, &str, u32),
    command: u64,
) -> TestResult {
    let (creature, body, material) = source;
    use crate::gameplay_transport::item_view::ItemKey;
    use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};

    let actor = admitted.runtime_actor.ok_or("hunter")?;
    let position = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(|error| format!("{error:?}"))?
        .position();
    let corpse_cell = Position {
        x: u16::try_from(position.x)?,
        y: u16::try_from(position.y)?,
        floor: -i8::try_from(position.floor)?,
    };
    super::questpc7_goblin_fixtures::stalker_death(owner, admitted, creature, corpse_cell, command)
        .await?;
    let corpse: sqlx::types::Uuid = sqlx::query_scalar(
        "SELECT i.item_instance_id FROM game_item_instances i
         JOIN game_item_ground_locations g USING (item_instance_id,world_id)
         WHERE i.definition_production_key=$1 AND i.lifecycle=1 AND octet_length(g.corpse_ref)>0",
    )
    .bind(body)
    .fetch_one(&h.pool)
    .await?;
    let corpse = ItemKey::Instance(*corpse.as_bytes());
    if creature == "oteryn:creature.heoni" {
    let recover = true;
    let original = if recover {
        admitted.continuity.next_command_id
    } else {
        command + 1
    };
    let mut delivery = if recover {
        Some(hold_corpse_use(owner, admitted)?)
    } else {
        None
    };
    for (offset, expected) in [
        (1, UseDisposition::Committed),
        (1, UseDisposition::Committed),
        (2, UseDisposition::NothingToUse),
    ] {
        let item_fence = owner.current_quest_fence(admitted.game_session_id)
            .await.map_err(|()| "corpse use fence")?.map(|fence| fence.item_fence());
        let outcome = FreshAdmissionAuthority::use_quest_corpse(
            owner,
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                item_fence,
                command_id: if offset == 1 { original } else { command + offset },
            },
            corpse,
        )
        .await
        .map_err(|()| "corpse reward USE")?
        .ok_or("corpse reward owner")?;
        assert_eq!(outcome.disposition, expected);
        if let Some(delivery) = delivery.take() {
            delivery.recover(owner, admitted).await?;
        }
        assert_eq!(carried(h, material).await?, 1);
    }
        return Ok(());
    }
    let mut view =
        crate::gameplay_transport::item_view::SessionItemView::resume(Default::default())
            .with_map_view();
    let handle = view
        .map_view(&[corpse], |table| Ok(table.handle(&corpse)))
        .map_err(super::fixture::debug)?
        .ok_or("corpse handle")?;
    let mut items = Some(view);
    let intent = UseIntent {
        target: UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    };
    for (expected, attempts) in [
        (UseDisposition::Committed, 2),
        (UseDisposition::NothingToUse, 1),
    ] {
        let actual = super::quest_world_callbacks_fixtures::wire_item_use(
            owner, admitted, &mut items, &intent, attempts,
        )
        .await?;
        assert_eq!(actual, expected);
        assert_eq!(carried(h, material).await?, 1);
    }
    Ok(())
}

pub(super) struct CorpseUseDelivery {
    stream: crate::gameplay_transport::session_ingress::SessionCommandStream,
    reference: crate::foundation::CommandRef,
}

pub(super) fn hold_corpse_use(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<CorpseUseDelivery> {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};
    use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget, encode_item_use_intent};
    let original = admitted.continuity.next_command_id;
    let ingress = &owner.states.command_ingress;
    let mut stream = SessionCommandStream::open(Some(ingress), admitted)
        .ok_or("corpse USE stream")?;
    assert!(matches!(stream.begin(
        original, admitted.continuity.connection_generation,
        admitted.continuity.server_sequence, false,
    ), Ok(CommandAction::Execute)));
    let reference = CommandRef::new(admitted.game_session_id,
        CommandId::new(original).map_err(super::fixture::debug)?);
    let wire = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None, use_with_map_item: None, use_with_position: None,
    }).map_err(super::fixture::debug)?;
    ingress.remember_use_wire(reference, &wire).ok_or("original corpse USE")?;
    Ok(CorpseUseDelivery { stream, reference })
}

impl CorpseUseDelivery {
    pub(super) async fn recover(
        self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        admitted: &AdmittedSession,
    ) -> TestResult {
        drop(self.stream);
        assert!(owner.states.command_ingress.pending_reconciliation(self.reference));
        owner.recover_pending_use_receipt(admitted).await.ok_or("recover corpse USE")?;
        assert!(owner.states.command_ingress.original_terminalized(self.reference));
        Ok(())
    }
}

async fn carried(h: &Harness, item: u32) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(i.quantity),0)::bigint
         FROM game_item_container_entries e
         JOIN game_item_instances i USING (item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1
           AND i.definition_production_key=$2",
    )
    .bind(id(41).as_slice())
    .bind(format!("oteryn:item.tibia.i{item}"))
    .fetch_one(&h.pool)
    .await?)
}
