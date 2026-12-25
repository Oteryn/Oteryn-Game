//! Helmets on hotkeys, pressed before anything is saved. A press answered from memory chooses the
//! item that the stored owner would choose, a repeated command never undoes its own press, and
//! the save keeps the words of the press in the receipt.
use super::full_world_support::*;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::memory_cast_fixtures::Owner;
use super::worn_gear_fixtures::*;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::with_single_stalled_commit_response;
use crate::gameplay_transport::ReceiptOutcome;
use crate::gameplay_transport::channel_journal::RunEnd;
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::hotkey_equip::{execute, from_memory, pressed};
use crate::gameplay_transport::session_ingress::SessionCommandStream;
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::hotkey_equip::Request;
use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;

#[test]
fn a_hotkey_changes_the_helmet_from_memory_and_is_saved_once_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let stack = scenario_thread::LARGE_STACK_BYTES;
    scenario_thread::run_with_stack("hotkey-from-memory", stack, scenario)
}

fn scenario() -> TestResult {
    world_scenario!(
        "hotkey_from_memory",
        |h,
         _request,
         seal,
         authority,
         world_id,
         native,
         world,
         cells,
         room,
         pin,
         deps,
         actor,
         session,
         owner,
         fence,
         admitted| {
            seed_helmets(&h).await?;
            let names = [named(native, STEEL)?, named(native, BRASS)?];
            let outcome = press_helmets(&h, &owner, actor, (fence, admitted), names).await;
            drop(owner);
            drop(authority);
            drop(seal);
            // A failed check still removes its database.
            let cleanup = h.cleanup().await;
            outcome?;
            cleanup
        }
    )
}

fn named(native: &NativeGameplayState, (_, key, _): (u8, &str, i64)) -> TestResult<Request> {
    let definition = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", key, "definition-r1"))
        .ok_or("helmet ref")?;
    Ok(Request { definition })
}

async fn press_helmets(
    h: &Harness,
    owner: &Owner<'_, '_, '_>,
    actor: ExactActorRef,
    (fence, admitted): (CurrentCharacterItemFence, AdmittedSession),
    [steel, brass]: [Request; 2],
) -> TestResult {
    let session = fence.game_session_id;
    let player = (actor, session);
    let command = |command_id| UseCommand {
        game_session_id: session,
        command_id,
        item_fence: Some(fence),
    };
    let press = |number, request, tier| pressed(owner, actor, command(number), request, true, tier);
    let moved = Some(ItemMoveOutcome::Moved);

    // Without a list every press belongs to its transaction.
    assert_eq!(press(1, steel, None).await, None);
    remember(owner, session).await?;

    // The live stream has reserved command 1, and nobody has seen it before.
    let mut stream =
        SessionCommandStream::open(Some(&owner.states.command_ingress), &admitted).ok_or("open")?;
    let continuity = &admitted.continuity;
    let (generation, sequence) = (continuity.connection_generation, continuity.server_sequence);
    assert!(stream.begin(1, generation, sequence, false).is_ok());
    let first = || from_memory(owner, actor, command(1), steel, true, None);
    assert_eq!(first().await, moved);
    let worn = |head: Option<([u8; 16], u64)>| head.map(|head| head.0);
    assert_eq!(worn(on_head(owner, player).await?), Some(id(STEEL.0)));
    // Its answer was lost and it comes again. It takes nothing off.
    assert_eq!(first().await, moved);
    assert_eq!(worn(on_head(owner, player).await?), Some(id(STEEL.0)));
    // An owner may have seen this one, so its receipt is asked first.
    assert_eq!(
        from_memory(owner, actor, command(2), steel, true, None).await,
        None
    );
    drop(stream);

    // Another helmet takes the place of the worn one. The same key again takes it off.
    assert_eq!(press(3, brass, None).await, moved);
    assert_eq!(worn(on_head(owner, player).await?), Some(id(BRASS.0)));
    assert_eq!(press(4, brass, None).await, moved);
    assert_eq!(on_head(owner, player).await?, None);
    // No helmet has this tier, so the owner says no in its own words.
    assert_eq!(press(5, steel, Some(1)).await, None);
    assert_eq!(press(5, steel, Some(0)).await, moved);
    assert_eq!(worn(on_head(owner, player).await?), Some(id(STEEL.0)));
    // A client without carried selection.
    assert_eq!(
        pressed(owner, actor, command(6), steel, false, None).await,
        moved
    );
    assert_eq!(press(7, brass, None).await, moved);
    let head = on_head(owner, player).await?.ok_or("a helmet")?;
    assert_eq!(head.0, id(BRASS.0));

    // A process that ends now gives both helmets back.
    assert_eq!(saved(h).await?, (0, 1));
    assert_eq!(stored(h, STEEL.0).await?.ordinal, Some(STEEL.2));
    assert_eq!(stored(h, BRASS.0).await?.ordinal, Some(BRASS.2));

    // The session ends. The answer to the first COMMIT is lost, and the repeat finds it.
    let stop = CancellationToken::new();
    let ((end, released), lost) = with_single_stalled_commit_response(0, async {
        tokio::join!(owner.run_list_saver(&stop), async {
            let left = owner.leave_list([fence], Duration::from_secs(60)).await;
            let released = left.is_some();
            drop(left);
            stop.cancel();
            released
        })
    })
    .await;
    assert_eq!(end, RunEnd::Saved);
    assert!(lost, "a save reached COMMIT");
    assert!(released, "every press is saved");
    assert_eq!(saved(h).await?, (6, 7), "each press once");
    let place = stored(h, BRASS.0).await?;
    assert_eq!((place.slot, place.ordinal), (Some(HEAD), None));
    assert_eq!(place.state_revision, i64::try_from(head.1)?);
    let place = stored(h, STEEL.0).await?;
    assert_eq!(place.slot, None);
    assert!(
        place.ordinal > Some(BRASS.2),
        "it came back behind the rest"
    );

    // The receipt has the words of the press and the item that memory chose.
    let (slot, item): (String, String) = sqlx::query_as(
        "SELECT convert_from(intent,'UTF8')::jsonb->'intent'->'Hotkey'->>'slot', \
                convert_from(intent,'UTF8')::jsonb->'resolved'->'Move'->>'item' \
           FROM game_character_equipment_receipts WHERE command_id=1",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(slot, "1");
    assert_eq!(serde_json::from_str::<[u8; 16]>(&item)?, id(STEEL.0));
    // A repeat that meets the stored owner finds that receipt and changes nothing.
    assert!(matches!(
        execute(owner, actor, command(1), steel, true, None).await,
        Ok(ReceiptOutcome::Committed(ItemMoveOutcome::Moved))
    ));
    assert_eq!(saved(h).await?, (6, 7));
    Ok(())
}
