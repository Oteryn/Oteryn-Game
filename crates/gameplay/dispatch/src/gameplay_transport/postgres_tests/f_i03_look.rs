use super::fixture::{Harness, debug, id, run};
use super::{
    Dependencies, TestResult, antidup, arena_match_fixtures::fixture as arena,
    death_ml_loss_composed_fixtures::production_generation_with_pin, item_look_fixtures,
    prepare_current_session, reset,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::{
    COMMAND_TYPE_ITEM_LOOK_INTENT, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::item_view::SessionItemView;
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use crate::spell::{ManaCost, SpellBook, Vocation};
use oteryn_protocol_oteryn::item_look::{
    ItemLookIntent, ItemLookRefusal, ItemLookResult, ItemLookSelection, ItemLookTarget,
    decode_item_look_result_for, encode_item_look_intent_for,
};
use oteryn_protocol_oteryn::item_view::{
    ItemHandle, STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_snapshot_chunk,
    encode_client_command,
};
use tokio::io::{AsyncWriteExt, DuplexStream};

const EXTENDED: ItemLookSelection = ItemLookSelection { extended: true };
const INSCRIPTION: &str = "For Ada\nFrom the arena keeper";

#[test]
fn look_reopens_persisted_inscription_and_formats_each_vocations_spellbook() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| run(scenario).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "I03 LOOK scenario panicked")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED look_reopens_persisted_inscription_and_formats_each_vocations_spellbook"
    );
    Ok(())
}

async fn scenario(admin: String) -> TestResult {
    reset();
    let harness = Harness::create_with_admission_seed(admin, "f_i03_look", true, false).await?;
    prepare_current_session(&harness).await?;
    item_look_fixtures::seed_main_backpack(
        &harness,
        &[
            ("oteryn:item.tibia.i5805", 1),
            ("oteryn:item.tibia.i6120", 1),
        ],
    )
    .await?;
    let mut inscription = harness.pool.begin().await?;
    sqlx::query(
        "INSERT INTO game_item_text_revisions(item_instance_id,last_revision)
         VALUES(encode($1,'hex')::uuid,1)",
    )
    .bind(id(71).as_slice())
    .execute(&mut *inscription)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_texts(item_instance_id,text,written_at,text_revision)
         VALUES(encode($1,'hex')::uuid,$2,now(),1)",
    )
    .bind(id(71).as_slice())
    .bind(INSCRIPTION)
    .execute(&mut *inscription)
    .await?;
    inscription.commit().await?;

    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    // Fixture costs make percent and fixed mana visible in the same level group.
    let mut spells = std::mem::take(&mut deps.spells.spells);
    for spell in &mut spells {
        match spell.name.as_str() {
            "Cure Poison" => {
                spell.vocations = [Vocation::Knight].into();
                spell.level = 14;
                spell.mana = ManaCost::PercentOfMaximum(15);
            }
            "Intense Healing" => {
                spell.vocations = [Vocation::Druid].into();
                spell.level = 20;
                spell.mana = ManaCost::PercentOfMaximum(25);
            }
            "Light Healing" => {
                spell.vocations = [Vocation::Knight, Vocation::Druid].into();
                spell.level = 8;
                spell.mana = ManaCost::Fixed(20);
            }
            _ => {
                spell.vocations = [Vocation::Knight].into();
                spell.level = 8;
                spell.mana = ManaCost::Fixed(10);
            }
        }
    }
    deps.spells = SpellBook::new(spells).map_err(debug)?;
    let (controller, pin) = production_generation_with_pin(deps.admitted.world_id, "content-1")?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let index = native.item_index().ok_or("item index")?;
    let (bytes, pins) = arena::bundle(native)?;
    let world = arena::boot_world(&deps, native, &bytes, &pins)?;
    arena::runtime(&mut deps, active, &pin, &world)?;
    let cells = world
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let goblet = index
        .definition_ref("Item", "oteryn:item.tibia.i5805", "definition-r1")
        .ok_or("goblet definition")?;
    let book = index
        .definition_ref("Item", "oteryn:item.tibia.i6120", "definition-r1")
        .ok_or("spellbook definition")?;

    let before_look = antidup::totals(&harness.pool).await?;

    // Crystal 201189f8 data/scripts/actions/items/spellbook.lua:1-20,29-48.
    // The fixture gives both vocations a low-level spell and a higher percent-mana spell.
    for (vocation, expected) in [
        (Some(Vocation::Knight), ItemLookResult::Text(
            "Spells for Level 8\n  exura - Light Healing : 20\n  exura infir - Magic Patch : 10\n\nSpells for Level 14\n  exana pox - Cure Poison : 15%\n\n".into()
        )),
        (Some(Vocation::Druid), ItemLookResult::Text(
            "Spells for Level 8\n  exura - Light Healing : 20\n\nSpells for Level 20\n  exura gran - Intense Healing : 25%\n\n".into()
        )),
        (None, ItemLookResult::Refused(ItemLookRefusal::NotAvailable)),
    ] {
        let (current, _) = FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = item_fence_of(current);
        admitted.controller.as_mut().ok_or("controller")?.transport =
            current.current_transport().ok_or("current transport")?;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(), &[4, 6, 18, 28]
        ).ok_or("LOOK selection")?;
        if let Some(vocation) = vocation {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            states.initialize(
                &runtime, deps.actor, admitted.game_session_id,
                crate::spell::cast::CharacterCastFacts {
                    vocation,
                    ..crate::gameplay_transport::actor_spell::tests::FACTS
                },
                (0, 0), owner.owner_now(),
            ).ok_or("spell state")?;
        }
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let exchange = async {
            let (goblet, book) = handles(&mut client, goblet.get(), book.get()).await?;
            let mut wire = Wire { client: &mut client, next: 1 };
            let text = wire.look(ItemLookTarget::Item(goblet)).await?;
            let ItemLookResult::Text(text) = text else {
                return Err(format!("inscription LOOK refused: {text:?}").into());
            };
            assert_eq!(text.lines().skip_while(|line| *line != "For Ada").collect::<Vec<_>>(),
                ["For Ada", "From the arena keeper"]);
            if vocation.is_none() {
                // Drop the first result at the transport boundary, then resend the
                // same command id and target after the item leaves the backpack.
                let original = wire.next - 1;
                assert_eq!(
                    wire.look_with_id(original, ItemLookTarget::Item(goblet), CommandStatus::DuplicateReplay).await?,
                    ItemLookResult::Text(text)
                );
                // Change fixture custody while keeping the authored text available in PG.
                let mut fixture_edit = harness.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role = replica")
                    .execute(&mut *fixture_edit)
                    .await?;
                let removed = sqlx::query(
                    "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
                )
                .bind(id(71).as_slice())
                .execute(&mut *fixture_edit)
                .await?;
                assert_eq!(removed.rows_affected(), 1);
                fixture_edit.commit().await?;
                let before_retry = antidup::totals(&harness.pool).await?;
                assert_eq!(
                    wire.look_with_id(original, ItemLookTarget::Item(goblet), CommandStatus::DuplicateReplay).await?,
                    ItemLookResult::Refused(ItemLookRefusal::NotAvailable)
                );
                assert_eq!(
                    wire.look(ItemLookTarget::Item(goblet)).await?,
                    ItemLookResult::Refused(ItemLookRefusal::NotAvailable)
                );
                assert_eq!(antidup::totals(&harness.pool).await?, before_retry);
            }
            let shown = wire.look(ItemLookTarget::Item(book)).await?;
            if let (ItemLookResult::Text(shown), ItemLookResult::Text(spells)) = (&shown, &expected) {
                // The ordinary description comes first, the spells of the vocation follow.
                let item = shown.strip_suffix(spells.as_str()).ok_or("spell list")?;
                assert!(item.starts_with("You see ") && item.ends_with('\n'), "{item}");
            } else {
                assert_eq!(shown, expected);
            }
            let forged = ItemHandle::new(u64::MAX).ok_or("forged handle")?;
            assert_eq!(wire.look(ItemLookTarget::Item(forged)).await?,
                ItemLookResult::Refused(ItemLookRefusal::NotAvailable));
            // A duplicate of the same request retains its refusal without taking another
            // LOOK slot. The boundary below still permits ten distinct commands.
            assert_eq!(wire.look_with_id(wire.next - 1, ItemLookTarget::Item(forged), CommandStatus::DuplicateReplay).await?,
                ItemLookResult::Refused(ItemLookRefusal::NotAvailable));
            assert_eq!(wire.look(ItemLookTarget::Creature(EntityRef { identity: id(99), generation: 1 })).await?,
                ItemLookResult::Refused(ItemLookRefusal::NotVisible));
            while wire.next <= 10 {
                assert_eq!(wire.look(ItemLookTarget::Item(forged)).await?,
                    ItemLookResult::Refused(ItemLookRefusal::NotAvailable));
            }
            assert_eq!(wire.look(ItemLookTarget::Item(book)).await?,
                ItemLookResult::Refused(ItemLookRefusal::RateLimited));
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        serve_exchange(&owner, &mut server, admitted, exchange).await?;
        if vocation.is_some() {
            assert_eq!(antidup::totals(&harness.pool).await?, before_look);
        }
        if vocation == Some(Vocation::Knight) {
            let successor = pending_inscription_rejects_superseded_generation(&harness, &owner, admitted).await?;
            drop(owner);
            deps.admitted.game_session_id = successor;
            arena::runtime(&mut deps, active, &pin, &world)?;
        }
    }
    drop(authority);
    drop(seal);
    harness.cleanup().await
}

async fn pending_inscription_rejects_superseded_generation(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult<crate::foundation::GameSessionId> {
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let session = admitted.game_session_id;
    let inventory = owner
        .observe_character_inventory(actor, session)
        .await
        .ok_or("inventory")?;
    let key = inventory
        .entries
        .iter()
        .find(|entry| entry.appearance_id == 5805)
        .ok_or("inscription entry")?
        .key;
    let mut views = SessionItemView::resume(Default::default());
    views.snapshot(inventory, None).map_err(debug)?;
    let handle = views.table().handle(&key).ok_or("inscription handle")?;

    let runtime = owner.runtime.lock().await;
    let request =
        std::pin::pin!(owner.look_item(actor, session, admitted.item_fence, &views, handle));
    let mut request = request;
    assert!(
        std::future::poll_fn(|cx| std::task::Poll::Ready(request.as_mut().poll(cx)))
            .await
            .is_pending()
    );
    let successor = antidup::relogin(harness, admitted).await?;
    drop(runtime);
    let reply = tokio::time::timeout(std::time::Duration::from_secs(10), request).await?;
    assert_eq!(
        reply.result,
        ItemLookResult::Refused(ItemLookRefusal::NotAvailable)
    );
    Ok(successor)
}

async fn serve_exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    server: &mut DuplexStream,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    exchange: impl Future<Output = TestResult>,
) -> TestResult {
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::select! {
            result = exchange => result,
            end = serve_admitted(server, admitted, owner, IDLE_LIVENESS) =>
                Err(format!("LOOK connection ended before reply: {end:?}").into()),
        }
    })
    .await?
}

async fn handles(
    client: &mut DuplexStream,
    goblet: u32,
    book: u32,
) -> TestResult<(ItemHandle, ItemHandle)> {
    let (mut inscription, mut spellbook) = (None, None);
    loop {
        let frame = item_look_fixtures::read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::SnapshotChunk {
            let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
            for domain in domains {
                if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                    let inventory = decode_character_inventory(domain.payload).map_err(debug)?;
                    for entry in inventory.entries {
                        match entry.item_definition_ref.get() {
                            id if id == goblet => inscription = Some(entry.handle),
                            id if id == book => spellbook = Some(entry.handle),
                            _ => {}
                        }
                    }
                }
            }
        }
        if envelope.message_type() == MessageType::SnapshotCommit {
            return Ok((
                inscription.ok_or("inscription handle")?,
                spellbook.ok_or("spellbook handle")?,
            ));
        }
    }
}

struct Wire<'a> {
    client: &'a mut DuplexStream,
    next: u64,
}

impl Wire<'_> {
    async fn look(&mut self, target: ItemLookTarget) -> TestResult<ItemLookResult> {
        let command_id = self.next;
        self.next += 1;
        self.look_with_id(command_id, target, CommandStatus::Accepted)
            .await
    }

    async fn look_with_id(
        &mut self,
        command_id: u64,
        target: ItemLookTarget,
        status: CommandStatus,
    ) -> TestResult<ItemLookResult> {
        let payload =
            encode_item_look_intent_for(ItemLookIntent { target }, EXTENDED).map_err(debug)?;
        let frame = encode_client_command(
            1,
            &ClientCommandValue {
                command_id,
                command_type: COMMAND_TYPE_ITEM_LOOK_INTENT,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        self.client.write_u32(u32::try_from(frame.len())?).await?;
        self.client.write_all(&frame).await?;
        loop {
            let frame = item_look_fixtures::read_frame(self.client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let result = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(result.command_id, command_id);
                assert_eq!(result.status, status);
                let looked =
                    decode_item_look_result_for(result.payload, EXTENDED).map_err(debug)?;
                if matches!(looked, ItemLookResult::Text(_)) {
                    eprintln!("I03_CAPTURE {:?}", result.payload);
                }
                return Ok(looked);
            }
        }
    }
}
