use super::{
    Dependencies, TestResult,
    charm_progression_fixtures::seed,
    death_ml_loss_composed_fixtures::production_generation_with_pin,
    fixture::{Harness, debug, id, run},
    guild_wire_fixtures::exchange,
    prepare_current_session,
};
use crate::domain::bestiary::BestiaryRace;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::charm_progression::{
    self as wire, CharmProgressionAction, CharmProgressionOutcome, CharmProgressionReply,
};
use std::num::NonZeroU32;

async fn exchange_payload(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let ordinal = admitted.continuity.next_command_id;
    exchange(
        owner,
        admitted,
        ordinal,
        wire::COMMAND_TYPE_CHARM_PROGRESSION,
        payload,
    )
    .await
}

async fn reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    action: CharmProgressionAction,
) -> TestResult<CharmProgressionReply> {
    let payload = wire::encode_charm_progression_request(&action).map_err(debug)?;
    let (status, bytes) = exchange_payload(owner, admitted, &payload).await?;
    assert_eq!(status, CommandStatus::Accepted, "{action:?}");
    wire::decode_charm_progression_reply(&bytes).map_err(debug)
}

// TibiaWiki Template:Bestiary Table and each named creature's Bestiary panel.
// Chocolate Blob (1), Corrupted Skeleton (5), Infernoid Blob (15),
// Infernal Frog (25), Gloom Maw (50), a challenging race (100), Iks Ahpututu (50).
const EXPECTED_THRESHOLDS: [(&str, [u32; 3]); 7] = [
    ("chocolate_blob", [5, 10, 25]),
    ("corrupted_skeleton", [10, 100, 250]),
    ("infernoid_blob", [25, 250, 500]),
    ("infernal_frog", [50, 500, 1_000]),
    ("gloom_maw", [100, 1_000, 2_500]),
    ("", [200, 2_000, 5_000]),
    ("iks_ahpututu", [2, 3, 5]),
];

type Grades = (&'static str, &'static str, &'static str, [u32; 3], [u32; 3]);

// TibiaWiki Charms, Major Charms and Minor Charms, and Tibia news #8140.
// Values are hundredths of a percent.
const EXPECTED_GRADES: [Grades; 25] = {
    let major = "Charm Points";
    let minor = "Minor Charm Echoes";
    let chance = "trigger chance";
    let bonus = "effect bonus";
    let echoes = [100, 150, 225];
    let ordinary_minor = [600, 900, 1_200];
    let ordinary_major = [500, 1_000, 1_100];
    [
        ("Adrenaline Burst", minor, chance, echoes, ordinary_minor),
        ("Bless", minor, bonus, echoes, ordinary_minor),
        (
            "Carnage",
            major,
            chance,
            [600, 900, 3_000],
            [1_000, 2_000, 2_200],
        ),
        ("Cleanse", minor, chance, echoes, ordinary_minor),
        ("Cripple", minor, chance, echoes, ordinary_minor),
        ("Curse", major, chance, [360, 540, 1_800], ordinary_major),
        (
            "Divine Wrath",
            major,
            chance,
            [600, 900, 3_000],
            ordinary_major,
        ),
        ("Dodge", major, chance, [240, 360, 1_200], ordinary_major),
        ("Enflame", major, chance, [400, 600, 2_000], ordinary_major),
        ("Fatal Hold", minor, chance, echoes, [3_000, 4_500, 6_000]),
        ("Freeze", major, chance, [320, 480, 1_600], ordinary_major),
        ("Gut", minor, bonus, echoes, ordinary_minor),
        (
            "Low Blow",
            major,
            bonus,
            [800, 1_200, 4_000],
            [400, 800, 900],
        ),
        ("Numb", minor, chance, echoes, ordinary_minor),
        ("Overflux", major, chance, [600, 900, 3_000], ordinary_major),
        (
            "Overpower",
            major,
            chance,
            [600, 900, 3_000],
            ordinary_major,
        ),
        ("Parry", major, chance, [400, 600, 2_000], ordinary_major),
        ("Poison", major, chance, [240, 360, 1_200], ordinary_major),
        (
            "Savage Blow",
            major,
            bonus,
            [800, 1_200, 4_000],
            [2_000, 4_000, 4_400],
        ),
        ("Scavenge", minor, bonus, echoes, [6_000, 9_000, 12_000]),
        ("Vampiric Embrace", minor, bonus, echoes, [160, 240, 320]),
        (
            "Void Inversion",
            minor,
            chance,
            echoes,
            [2_000, 3_000, 4_000],
        ),
        ("Void's Call", minor, bonus, echoes, [80, 120, 160]),
        ("Wound", major, chance, [240, 360, 1_200], ordinary_major),
        ("Zap", major, chance, [320, 480, 1_600], ordinary_major),
    ]
};

#[test]
fn p01_wire_catalogue_preserves_source_thresholds_and_every_charm_grade() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "bestiary and charm catalogue case panicked")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED p01_wire_catalogue_preserves_source_thresholds_and_every_charm_grade"
    );
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "p01_catalogue_parity", true, false).await?;
        prepare_current_session(&harness).await?;
        let races = crate::gameplay_transport::charm_progression::canonical_races()
            .ok_or("canonical Bestiary")?;
        let completed = EXPECTED_THRESHOLDS
            .iter()
            .map(|(name, thresholds)| {
                races
                    .iter()
                    .find(|race| {
                        if name.is_empty() {
                            race.final_kill_threshold() == thresholds[2]
                        } else {
                            race.key().strip_prefix("oteryn:creature.") == Some(*name)
                        }
                    })
                    .ok_or_else(|| format!("missing bestiary race {name}"))
            })
            .collect::<Result<Vec<&BestiaryRace>, _>>()?;
        seed(&harness, &completed).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) = production_generation_with_pin(world, "content-1")?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let dependencies = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = dependencies.owner(&harness, &authority);
        owner.active_generation = generation.active();
        dependencies.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(dependencies.actor)
            .map_err(debug)?;
        let current = crate::gameplay_transport::character_gameplay_fence::current(
            &owner,
            dependencies.admitted.game_session_id,
            false,
        )
        .await
        .ok_or("current fence")?;
        let mut admitted = dependencies.admitted;
        admitted.item_fence = Some(current.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                dependencies.actor,
                admitted.game_session_id,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(current.character_id.as_bytes())
                        .map_err(debug)?,
                    current.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        let offer = crate::gameplay_transport::charm_progression::offered(
            PRODUCTION_OFFERED_CAPABILITIES,
            owner.charm_progression_available(),
        );
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            &offer,
            &[1, wire::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1],
        )
        .ok_or("selection")?;

        let query = reply(&owner, &mut admitted, CharmProgressionAction::Query).await?;
        assert_eq!(query.outcome, CharmProgressionOutcome::Query);
        assert_eq!(query.charms.charm_points_available, 246);
        assert_eq!(query.charms.minor_charm_echoes_available, 0);
        for ((name, thresholds), race) in EXPECTED_THRESHOLDS.iter().zip(&completed) {
            let index = races.iter().filter(|row| row.key() < race.key()).count() + 1;
            let index = NonZeroU32::new(u32::try_from(index)?).ok_or("race index")?;
            let shown = query
                .bestiary
                .iter()
                .find(|row| row.race == index)
                .ok_or("seeded race in wire snapshot")?;
            assert_eq!(shown.kill_thresholds, *thresholds, "{name}");
            assert_eq!(shown.kill_count, thresholds[2], "{name}");
            assert_eq!(shown.unlocked_stage(), 3, "{name}");
        }

        let mut cards = std::collections::BTreeMap::new();
        let mut after = 0;
        loop {
            let request = wire::catalogue::encode_charm_request(after).map_err(debug)?;
            let (status, payload) = exchange_payload(&owner, &mut admitted, &request).await?;
            assert_eq!(status, CommandStatus::Accepted);
            let page = wire::catalogue::decode_page(&payload).map_err(debug)?;
            for card in page.cards {
                assert!(
                    cards.insert(card.name.clone(), card).is_none(),
                    "duplicate charm in catalogue"
                );
            }
            let Some(next) = page.next else { break };
            assert!(next > after);
            after = next;
        }
        assert_eq!(cards.len(), EXPECTED_GRADES.len());
        for (name, currency, label, costs, values) in EXPECTED_GRADES {
            let card = cards
                .get(name)
                .ok_or_else(|| format!("missing {name} grade data"))?;
            let stage_lines: Vec<_> = card
                .detail
                .lines()
                .filter(|line| line.starts_with("Stage "))
                .collect();
            let expected = std::array::from_fn::<_, 3, _>(|index| {
                let [cost, value] = [costs[index], values[index]];
                format!(
                    "Stage {}: {cost} {currency}; {label} {}.{:02}%",
                    index + 1,
                    value / 100,
                    value % 100
                )
            });
            assert_eq!(stage_lines, expected, "{name}");
        }
        Ok(())
    })
}
