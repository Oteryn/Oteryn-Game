use super::qengine_rewards_fixtures::talk;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult, fixture::Harness};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::guild_intent::GuildReply;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{hazard, npc_service::NpcIntentDisposition};

pub(super) const NAME: &str = "qengine-rewards-gnomadness-ripptor";
// The published placement matches Crystal world-npc.xml:3254–3255.
pub(super) const GNOMADNESS_CELL: Position = Position {
    x: 33527,
    y: 32865,
    floor: -14,
};
const MOUNT: &str = "oteryn:content.mount.noxious_ripptor";

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let [npc] = super::classic_quests_fixtures::install_positions(
        owner,
        admitted,
        ["oteryn:npc.gnomadness"],
        [GNOMADNESS_CELL],
    )
    .await?;
    assert_eq!(
        talk(owner, admitted, npc, 100, "hi").await?,
        NpcIntentDisposition::Ok
    );
    let mut hazard_admission = *admitted;
    hazard_admission.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[hazard::CAPABILITY_HAZARD_V1],
    )
    .ok_or("hazard capability")?;

    for level in 1_u8..=5 {
        let selected = owner
            .hazard_wire(
                hazard_admission,
                200 + u64::from(level),
                hazard::COMMAND_TYPE_HAZARD,
                &[level],
            )
            .await;
        assert!(
            matches!(selected, GuildReply::Payload(ref bytes) if bytes.as_slice() == [level, level])
        );
        if level == 5 {
            talk(owner, admitted, npc, 101, "mount").await?;
            assert_eq!(grants(h).await?, (0, 0), "hazard five is insufficient");
        }
        super::soul_war_fixtures::kill(
            owner,
            &h.pool,
            admitted.game_session_id,
            level,
            "oteryn:creature.the_primal_menace",
            true,
        )
        .await?;
    }
    let state = owner
        .hazard_wire(hazard_admission, 206, hazard::COMMAND_TYPE_HAZARD, &[])
        .await;
    assert!(matches!(state, GuildReply::Payload(ref bytes) if bytes.as_slice() == [6, 5]));
    eprintln!("POSTGRES_DATABASE_READY gnomadness_ripptor unlocked=6 selected=5");
    assert_eq!(
        talk(owner, admitted, npc, 102, "mount").await?,
        NpcIntentDisposition::Ok
    );
    assert_eq!(
        grants(h).await?,
        (1, 1),
        "the mount and achievement commit together"
    );
    let appearance = owner
        .appearance_observation(
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
            vec![],
        )
        .await
        .ok_or("appearance after Gnomadness reward")?;
    assert!(
        appearance
            .catalogue
            .mounts
            .iter()
            .any(|mount| mount == MOUNT)
    );

    assert_eq!(
        talk(owner, admitted, npc, 103, "mount").await?,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(
        grants(h).await?,
        (1, 1),
        "a new request cannot claim the reward twice"
    );
    Ok(())
}

async fn grants(h: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT
          (SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE unlock_key=$1),
          (SELECT count(*) FROM game_account_achievements WHERE achievement_key=$2)",
    )
    .bind(oteryn_gameplay_quests::quest::reward_callbacks::mount_grant_key(MOUNT))
    .bind("oteryn:achievement/ripp_ripp_hooray")
    .fetch_one(&h.pool)
    .await?)
}
