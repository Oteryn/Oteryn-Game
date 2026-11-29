//! Live Citizen outfit commit, separate locked-addon refusals and fresh-admission capture.
use super::full_row_s06::own_binding;
use super::*;
use oteryn_dev_client::{
    DevClientSession, EntityDetail, SessionEvent, native_session::AppearanceUpdate,
};
use oteryn_protocol_oteryn::appearance;

const CITIZEN: &str = "oteryn:content.outfit.citizen_outfits";
const FEMALE_CITIZEN_LOOK: u32 = 136;

struct Observed {
    files: Vec<(String, Vec<u8>)>,
    expected: String,
}

fn citizen(catalogue: &appearance::Catalogue) -> TestResult {
    let option = catalogue
        .outfits
        .iter()
        .find(|option| option.key == CITIZEN)
        .ok_or("step=citizen outfit absent")?;
    if option.permitted_addons != 0 || option.look_type != FEMALE_CITIZEN_LOOK {
        return Err(format!(
            "step=citizen expected zero addons and female Citizen look, got {option:?}"
        )
        .into());
    }
    Ok(())
}

fn require_committed_binding(
    binding: &appearance::Binding,
    expected: &appearance::Look,
    selection_revision: u64,
) -> TestResult {
    require_look(&binding.look, expected)?;
    if binding.selection_revision != Some(selection_revision) {
        return Err(format!(
            "expected visible binding selection revision {selection_revision}, got {:?}",
            binding.selection_revision
        )
        .into());
    }
    Ok(())
}

fn visible_look(client: &mut DevClientSession) -> TestResult<appearance::Look> {
    let own = *client
        .world_entities()
        .ok_or("own entity set absent")?
        .own_identity();
    client
        .session_mut()
        .visible_appearances()
        .into_iter()
        .find(|visible| visible.entity.entity.identity == own)
        .and_then(|visible| visible.look)
        .ok_or_else(|| "own visible appearance absent".into())
}

fn peer_look(
    observer: &mut DevClientSession,
    actor: appearance::EntityRef,
) -> Option<appearance::Look> {
    observer
        .session_mut()
        .visible_appearances()
        .into_iter()
        .find(|visible| visible.entity.entity == actor)
        .and_then(|visible| visible.look)
}

async fn require_peer_look(
    observer: &mut DevClientSession,
    actor: appearance::EntityRef,
    prior: Option<&appearance::Look>,
    expected: &appearance::Look,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut seen_expected = false;
    loop {
        for event in observer.take_events() {
            let mut check_binding = |binding: &appearance::Binding| -> TestResult {
                if binding.entity == actor {
                    if &binding.look == expected {
                        seen_expected = true;
                    } else if seen_expected || prior != Some(&binding.look) {
                        return Err(format!(
                            "unexpected peer appearance in transition: {binding:?}"
                        )
                        .into());
                    }
                }
                Ok(())
            };
            match event {
                SessionEvent::Appearance(delta) => {
                    if let AppearanceUpdate::Mappings(mappings) = delta.value {
                        if mappings.forgets.contains(&actor) {
                            return Err(
                                "peer actor appearance was forgotten during transition".into()
                            );
                        }
                        for binding in &mappings.upserts {
                            check_binding(binding)?;
                        }
                    }
                }
                SessionEvent::GatedSnapshotReplaced(delta)
                    if delta.value.domain_id == appearance::STATE_DOMAIN_APPEARANCE =>
                {
                    let snapshot = appearance::Snapshot::decode(&delta.value.payload)
                        .map_err(|error| format!("peer appearance replacement decode {error:?}"))?;
                    for binding in &snapshot.bindings {
                        check_binding(binding)?;
                    }
                }
                SessionEvent::WorldSpatialEntities(delta) if delta.value.leave.contains(&actor) => {
                    return Err("peer actor disappeared during appearance transition".into());
                }
                _ => {}
            }
        }
        let observed = peer_look(observer, actor);
        if observed.as_ref() == Some(expected) && (prior.is_none() || seen_expected) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=peer-appearance actor={actor:?} expected={expected:?} observed={observed:?}"
            )
            .into());
        }
        observer.service_liveness(Duration::from_millis(25)).await?;
    }
}

fn require_look(observed: &appearance::Look, expected: &appearance::Look) -> TestResult {
    if observed != expected {
        return Err(format!("expected own visible look {expected:?}, got {observed:?}").into());
    }
    Ok(())
}

fn raw_snapshot(client: &mut DevClientSession) -> TestResult<(Vec<u8>, appearance::Snapshot)> {
    let state = client
        .session_mut()
        .gated_snapshot(appearance::STATE_DOMAIN_APPEARANCE)
        .ok_or("step=snapshot appearance domain missing")?;
    let payload = state.payload.clone();
    let decoded = appearance::Snapshot::decode(&payload)
        .map_err(|error| format!("step=snapshot decode {error:?}"))?;
    Ok((payload, decoded))
}

struct CapturedReply {
    status: CommandStatus,
    command_id: u64,
    server_sequence: u64,
    payload: Vec<u8>,
    request_payload: Vec<u8>,
}

async fn change(
    client: &mut DevClientSession,
    request: &appearance::Change,
) -> TestResult<CapturedReply> {
    let payload = request
        .encode()
        .map_err(|error| format!("appearance change encode: {error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            appearance::CAPABILITY_APPEARANCE_V1,
            appearance::COMMAND_TYPE_APPEARANCE_CHANGE,
            &payload,
        )
        .await?;
    Ok(CapturedReply {
        status: reply.status,
        command_id: reply.command_id,
        server_sequence: reply.server_sequence,
        payload: reply.payload,
        request_payload: payload,
    })
}

fn content_revision() -> TestResult<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("content/cosmetics/outfits/authoring.json");
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
    value["document"]["content_revision"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "step=input missing content revision".into())
}

fn observe_commit_look(
    binding: &appearance::Binding,
    prior: &appearance::Binding,
    expected: &appearance::Look,
    committed: u64,
    published: &mut bool,
) -> TestResult {
    if binding.entity != prior.entity {
        return Ok(());
    }
    if binding.look == *expected && binding.selection_revision == Some(committed) {
        *published = true;
    } else if *published
        || binding.look != prior.look
        || binding.selection_revision != prior.selection_revision
    {
        return Err("unexpected intermediate actor appearance".into());
    }
    Ok(())
}

async fn commit_observed(
    client: &mut DevClientSession,
    state: &mut appearance::Snapshot,
    request: &appearance::Change,
    expected_look: &appearance::Look,
    label: &str,
) -> TestResult<Observed> {
    client.session_mut().capture_next_appearance_catalogue();
    let commit = change(client, request).await?;
    let committed = match appearance::ChangeResult::decode(&commit.payload) {
        Ok(appearance::ChangeResult::Committed(value))
            if commit.status == CommandStatus::Accepted =>
        {
            value
        }
        observed => {
            return Err(format!(
                "step={label} status={:?} result={observed:?}",
                commit.status
            )
            .into());
        }
    };
    let prior_root = state.catalogue.root_revision;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let prior_binding = own_binding(client, state)?.clone();
    let mut published = false;
    let mut observed_update = None;
    loop {
        for event in client.take_events() {
            require_no_item_publications(std::iter::once(&event))?;
            if let SessionEvent::Appearance(delta) = event {
                if let AppearanceUpdate::Catalogue(catalogue) = &delta.value {
                    if catalogue.root_revision != committed
                        || catalogue
                            .selected
                            .as_ref()
                            .map(|selected| (&selected.selection, selected.revision))
                            != Some((&request.selection, committed))
                    {
                        return Err(
                            "step=select first catalogue publication differs from commit".into(),
                        );
                    }
                    if catalogue.context != state.catalogue.context
                        || catalogue.outfits != state.catalogue.outfits
                        || catalogue.mounts != state.catalogue.mounts
                        || catalogue.palette != state.catalogue.palette
                        || catalogue.content_revision != state.catalogue.content_revision
                    {
                        return Err("step=select changed unrelated catalogue fields".into());
                    }
                    if observed_update.is_some() {
                        return Err("step=select duplicate committed catalogue event".into());
                    }
                    let raw = client
                        .session_mut()
                        .take_captured_appearance_catalogue()
                        .ok_or("step=select missing original catalogue payload")?;
                    if (raw.server_sequence, raw.base_revision, raw.new_revision)
                        != (
                            delta.server_sequence,
                            delta.base_revision,
                            delta.new_revision,
                        )
                    {
                        return Err("step=select captured catalogue sequence mismatch".into());
                    }
                    observed_update = Some(raw);
                }
                if let AppearanceUpdate::Mappings(mappings) = &delta.value {
                    if mappings.forgets.contains(&prior_binding.entity) {
                        return Err("commit forgot the actor appearance".into());
                    }
                    for binding in &mappings.upserts {
                        observe_commit_look(
                            binding,
                            &prior_binding,
                            expected_look,
                            committed,
                            &mut published,
                        )?;
                    }
                }
                full_row_s06::apply_appearance(state, delta.value);
            }
        }
        if published && observed_update.is_some() && visible_look(client)? == *expected_look {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step=select missing live catalogue event or exact visible look".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
    let raw = observed_update.ok_or("missing live catalogue event")?;
    let (sequence, base, new, delta) = (
        raw.server_sequence,
        raw.base_revision,
        raw.new_revision,
        raw.payload,
    );
    citizen(&state.catalogue)?;
    if state.catalogue.selected.as_ref().map(|s| &s.selection) != Some(&request.selection)
        || state.catalogue.root_revision != committed
        || committed <= prior_root
    {
        return Err("step=select the catalogue does not show the committed selection".into());
    }

    let selected_revision = state
        .catalogue
        .selected
        .as_ref()
        .ok_or("committed selection absent")?
        .revision;
    let binding = own_binding(client, state)?;
    require_committed_binding(binding, expected_look, selected_revision)?;
    if binding.root_revision != committed {
        return Err("step=select visible binding root revision differs from commit".into());
    }

    let files = vec![
        (format!("s06-{label}-event.bin"), delta),
        (format!("s06-{label}.bin"), commit.payload),
        (format!("s06-{label}-request.bin"), commit.request_payload),
    ];
    let expected = format!(
        "{label}_revision={committed}\n{label}_id={}\n{label}_sequence={}\n{label}_status={:?}\n{label}_event_sequence={sequence}\n{label}_event_base={base}\n{label}_event_new={new}\n",
        commit.command_id, commit.server_sequence, commit.status,
    );
    Ok(Observed { files, expected })
}

fn actor_appearance_ref(detail: EntityDetail) -> Option<u32> {
    match detail {
        EntityDetail::Actor { appearance_ref, .. }
        | EntityDetail::ActorWithIcons { appearance_ref, .. } => Some(appearance_ref),
        _ => None,
    }
}

fn check_peer_refusal_events(
    events: impl IntoIterator<Item = SessionEvent>,
    actor: appearance::EntityRef,
    expected_ref: u32,
    expected: &appearance::Look,
) -> TestResult {
    let matches_binding = |binding: &appearance::Binding| {
        binding.entity == actor
            && binding.appearance_ref == expected_ref
            && &binding.look == expected
    };
    for event in events {
        let changed = match event {
            SessionEvent::Appearance(delta) => match delta.value {
                AppearanceUpdate::Mappings(mappings) => {
                    mappings.forgets.contains(&actor)
                        || mappings
                            .upserts
                            .iter()
                            .any(|binding| binding.entity == actor && !matches_binding(binding))
                }
                AppearanceUpdate::Catalogue(_) => false,
            },
            SessionEvent::GatedSnapshotReplaced(delta)
                if delta.value.domain_id == appearance::STATE_DOMAIN_APPEARANCE =>
            {
                let snapshot = appearance::Snapshot::decode(&delta.value.payload)
                    .map_err(|error| format!("peer appearance replacement decode {error:?}"))?;
                !snapshot.bindings.iter().any(matches_binding)
            }
            SessionEvent::WorldSpatialEntities(delta) => {
                delta.value.leave.contains(&actor)
                    || delta
                        .value
                        .enter
                        .iter()
                        .chain(&delta.value.update)
                        .any(|entity| {
                            entity.entity == actor
                                && actor_appearance_ref(entity.detail) != Some(expected_ref)
                        })
            }
            _ => false,
        };
        if changed {
            return Err("peer appearance changed in a refusal frame".into());
        }
    }
    Ok(())
}

fn require_no_item_publications<'a>(
    events: impl IntoIterator<Item = &'a SessionEvent>,
) -> TestResult {
    for event in events {
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::InventoryCapacity(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::ContainerViews(_)
        ) {
            return Err(format!("appearance command caused an item publication: {event:?}").into());
        }
    }
    Ok(())
}

pub(super) fn require_unchanged_actor(
    client: &mut DevClientSession,
    expected: &appearance::Snapshot,
    binding: &appearance::Binding,
    step: &str,
) -> TestResult {
    for event in client.take_events() {
        let changed = match event {
            SessionEvent::Inventory(_)
            | SessionEvent::InventoryCapacity(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::ContainerViews(_) => true,
            SessionEvent::Appearance(delta) => match delta.value {
                AppearanceUpdate::Catalogue(catalogue) => catalogue != expected.catalogue,
                AppearanceUpdate::Mappings(mappings) => {
                    mappings.forgets.contains(&binding.entity)
                        || mappings
                            .upserts
                            .iter()
                            .any(|updated| updated.entity == binding.entity && *updated != *binding)
                }
            },
            SessionEvent::GatedSnapshotReplaced(delta)
                if delta.value.domain_id == appearance::STATE_DOMAIN_APPEARANCE =>
            {
                let snapshot = appearance::Snapshot::decode(&delta.value.payload)
                    .map_err(|error| format!("step={step} replacement decode {error:?}"))?;
                snapshot.catalogue != expected.catalogue
                    || own_binding(client, &snapshot)? != binding
            }
            spatial @ SessionEvent::WorldSpatialEntities(_) => {
                check_peer_refusal_events(
                    [spatial],
                    binding.entity,
                    binding.appearance_ref,
                    &binding.look,
                )?;
                false
            }
            _ => false,
        };
        if changed {
            return Err(format!(
                "step={step} unexpected appearance, inventory or container publication"
            )
            .into());
        }
    }
    Ok(())
}

async fn admission_publications(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1;
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_INVENTORY_CAPACITY_V1)
    {
        return Err("step=admission inventory capacity capability not selected".into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let mut capacity = false;
        for event in client.take_events() {
            if let SessionEvent::InventoryCapacity(delta) = event {
                if capacity || delta.server_sequence != 1 {
                    return Err("step=admission expected exactly one initial capacity publication at sequence 1".into());
                }
                capacity = true;
            }
        }
        if capacity {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step=admission initial capacity publication missing".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

async fn flow(clients: &SeamClients<'_>) -> TestResult<Observed> {
    let mut observer = connect_character(clients, 0x68, 0).await?;
    let mut client = connect_world(clients, 0x69).await?;
    if !client
        .selected_capabilities()
        .contains(&appearance::CAPABILITY_APPEARANCE_V1)
    {
        return Err("step=admission appearance capability not selected".into());
    }
    admission_publications(&mut client).await?;
    let (before_bytes, before) = raw_snapshot(&mut client)?;
    citizen(&before.catalogue)?;
    let actor = own_binding(&client, &before)?.entity;
    let before_look = visible_look(&mut client)?;
    require_peer_look(&mut observer, actor, None, &before_look).await?;
    let colours = match before
        .catalogue
        .selected
        .as_ref()
        .map(|s| s.selection.colours)
    {
        Some([4, 3, 2, 1]) => [1, 2, 3, 4],
        _ => [4, 3, 2, 1],
    };
    let selection = appearance::Selection {
        outfit_key: CITIZEN.to_owned(),
        colours,
        addons: 0,
        mount_key: None,
    };
    let expected_look = appearance::Look::Outfit {
        look_type: FEMALE_CITIZEN_LOOK,
        colours,
        addons: 0,
    };
    if before_look == expected_look {
        return Err("step=select visible look already equals target".into());
    }
    let revision = content_revision()?;
    let request = appearance::Change {
        context: before.catalogue.context,
        expected_root_revision: before.catalogue.root_revision,
        prior: before.catalogue.selected.clone(),
        selection: selection.clone(),
        content_revision: revision.clone(),
    };
    let mut after = before.clone();
    let mut first =
        commit_observed(&mut client, &mut after, &request, &expected_look, "commit").await?;
    require_peer_look(&mut observer, actor, Some(&before_look), &expected_look).await?;
    evidence("S06_CLIENT_CHECK peer=exact-appearance-after-commit");
    let binding = own_binding(&client, &after)?.clone();
    let control = appearance::Change {
        context: after.catalogue.context,
        expected_root_revision: after.catalogue.root_revision,
        prior: after.catalogue.selected.clone(),
        selection: appearance::Selection {
            colours: [5, 6, 7, 8],
            ..selection.clone()
        },
        content_revision: revision.clone(),
    };
    first.files.push(("s06-before.bin".into(), before_bytes));
    let files = &mut first.files;
    let mut refusals = String::new();
    let peer_ref = observer
        .world_entities()
        .and_then(|entities| entities.get(&actor))
        .and_then(|entity| actor_appearance_ref(entity.detail))
        .ok_or("peer actor appearance reference missing")?;
    check_peer_refusal_events(observer.take_events(), actor, peer_ref, &expected_look)?;
    for addon in [1, 2] {
        let mut refusal = control.clone();
        refusal.selection.addons = addon;
        let refused = change(&mut client, &refusal).await?;
        evidence(&format!(
            "S06_CLIENT_CHECK addon={addon} command_id={} server_sequence={} status={:?} result={:?}",
            refused.command_id,
            refused.server_sequence,
            refused.status,
            appearance::ChangeResult::decode(&refused.payload)
        ));
        if refused.status != CommandStatus::Rejected
            || appearance::ChangeResult::decode(&refused.payload)
                != Ok(appearance::ChangeResult::AddonNotAuthorized(addon))
        {
            return Err(format!(
                "step=refusal addon={addon} status={:?} expected Rejected",
                refused.status
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(500)).await?;
        require_unchanged_actor(&mut client, &after, &binding, "refusal")?;
        require_look(&visible_look(&mut client)?, &expected_look)
            .map_err(|error| format!("step=refusal addon={addon} {error}"))?;
        observer
            .service_liveness(Duration::from_millis(500))
            .await?;
        check_peer_refusal_events(observer.take_events(), actor, peer_ref, &expected_look)
            .map_err(|error| format!("step=refusal addon={addon} {error}"))?;
        if peer_look(&mut observer, actor).as_ref() != Some(&expected_look) {
            return Err(format!("step=refusal addon={addon} changed peer look").into());
        }
        files.push((format!("s06-refusal-{addon}.bin"), refused.payload));
        files.push((
            format!("s06-refused-request-{addon}.bin"),
            refused.request_payload,
        ));
        use std::fmt::Write as _;
        writeln!(
            refusals,
            "refusal_{addon}_id={}\nrefusal_{addon}_sequence={}\nrefusal_{addon}_status={:?}",
            refused.command_id, refused.server_sequence, refused.status
        )?;
        evidence(&format!(
            "S06_CLIENT_CHECK addon={addon} status=Rejected visible-look=unchanged"
        ));
    }
    let control_look = appearance::Look::Outfit {
        look_type: FEMALE_CITIZEN_LOOK,
        colours: control.selection.colours,
        addons: 0,
    };
    let second =
        commit_observed(&mut client, &mut after, &control, &control_look, "control").await?;
    require_peer_look(&mut observer, actor, Some(&expected_look), &control_look).await?;
    evidence("S06_CLIENT_CHECK valid-control=committed peer=exact-appearance-after-control");
    files.extend(second.files);
    let selected_revision = after
        .catalogue
        .selected
        .as_ref()
        .ok_or("control selection absent")?
        .revision;
    let session = client.join_snapshot().game_session_id;
    let control_binding = own_binding(&client, &after)?.clone();
    harness_support::asserted_logout(&mut client, clients.url).await?;
    require_unchanged_actor(&mut client, &after, &control_binding, "logout")?;
    let mut fresh = connect_world(clients, 0x6a).await?;
    let durable_root =
        full_row_s06::assert_stored_selection(clients, 1, &control, selected_revision).await?;
    let mut expected_catalogue = after.catalogue;
    expected_catalogue.root_revision = durable_root;
    let (_, persisted) = raw_snapshot(&mut fresh)?;
    if fresh.join_snapshot().game_session_id == session || persisted.catalogue != expected_catalogue
    {
        return Err(format!(
            "step=relog new_session={} expected={expected_catalogue:?} observed={:?}",
            fresh.join_snapshot().game_session_id != session,
            persisted.catalogue,
        )
        .into());
    }
    citizen(&persisted.catalogue)?;
    let persisted_binding = own_binding(&fresh, &persisted)?;
    if persisted_binding.root_revision != durable_root {
        return Err("step=relog visible binding has an unexpected root revision".into());
    }
    require_committed_binding(persisted_binding, &control_look, selected_revision)
        .map_err(|error| format!("step=relog {error}"))?;
    require_look(&visible_look(&mut fresh)?, &control_look)
        .map_err(|error| format!("step=relog {error}"))?;
    evidence("S06_CLIENT_CHECK relog=exact-catalogue-and-visible-look");
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    harness_support::asserted_logout(&mut observer, clients.url).await?;
    first.expected = format!(
        "session={}\n{}{refusals}{}",
        uuid_text(session.as_bytes()),
        first.expected,
        second.expected,
    );
    Ok(first)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let (Ok(root), Ok(run)) = (
        std::env::var("NODE_BOOT_S06_CAPTURE_DIR"),
        std::env::var("NODE_BOOT_S06_CAPTURE_RUN"),
    ) else {
        evidence("e2e_all scenario=S06.client status=FAIL evidence=capture-directory-missing");
        return;
    };
    let root = Path::new(&root);
    if run.is_empty() || root.file_name().and_then(|name| name.to_str()) != Some(run.as_str()) {
        evidence("e2e_all scenario=S06.client status=FAIL evidence=capture-run-mismatch");
        return;
    }
    match verdict::indexed_timeout(Duration::from_secs(120), flow(clients)).await {
        Ok(Ok(mut observed)) => {
            observed.files.push((
                "s06-expected.txt".into(),
                format!("run={run}\n{}", observed.expected).into_bytes(),
            ));
            use sha2::{Digest as _, Sha256};
            for (name, bytes) in observed.files {
                let written = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(root.join(&name))
                    .and_then(|mut file| std::io::Write::write_all(&mut file, &bytes));
                if let Err(error) = written {
                    evidence(&format!(
                        "S06_CLIENT_CAPTURE_WRITE_ERROR file={name} error={error}"
                    ));
                    evidence(
                        "e2e_all scenario=S06.client status=FAIL evidence=capture-write-failed",
                    );
                    return;
                }
                let digest: String = Sha256::digest(&bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                evidence(&format!(
                    "S06_CAPTURE_FILE run={run} file={name} sha256={digest}"
                ));
            }
            evidence(&format!(
                "e2e_capture scenario=S06.client status=CAPTURED evidence=run-{run}"
            ));
        }
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=S06.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=S06.client status=FAIL evidence=timeout_120s"),
    }
}

#[test]
fn s06_citizen_entitlement_and_visible_look_guards_reject_false_positives() -> TestResult {
    let mut catalogue = appearance::Catalogue {
        content_revision: None,
        context: appearance::Context {
            content_generation: [1; 32],
            cosmetics_digest: [2; 32],
        },
        root_revision: 1,
        selected: None,
        palette: Vec::new(),
        outfits: vec![appearance::OutfitOption {
            key: CITIZEN.into(),
            look_type: FEMALE_CITIZEN_LOOK,
            permitted_addons: 0,
        }],
        mounts: Vec::new(),
    };
    citizen(&catalogue)?;
    catalogue.outfits[0].look_type = 128;
    assert!(
        citizen(&catalogue).is_err(),
        "female fixture accepted the male Citizen look"
    );
    catalogue.outfits[0].look_type = FEMALE_CITIZEN_LOOK;
    for invalid in [1, 2, 3] {
        catalogue.outfits[0].permitted_addons = invalid;
        assert!(
            citizen(&catalogue).is_err(),
            "advertised locked addon {invalid}"
        );
    }
    let expected = appearance::Look::Outfit {
        look_type: FEMALE_CITIZEN_LOOK,
        colours: [4, 3, 2, 1],
        addons: 0,
    };
    require_look(&expected, &expected)?;
    for wrong in [
        appearance::Look::Outfit {
            look_type: FEMALE_CITIZEN_LOOK,
            colours: [4, 3, 2, 1],
            addons: 1,
        },
        appearance::Look::Outfit {
            look_type: FEMALE_CITIZEN_LOOK,
            colours: [0; 4],
            addons: 0,
        },
        appearance::Look::Outfit {
            look_type: 128,
            colours: [4, 3, 2, 1],
            addons: 0,
        },
        appearance::Look::EmptyOutfit,
    ] {
        assert!(require_look(&wrong, &expected).is_err());
    }
    Ok(())
}

#[test]
fn s06_refusal_rejects_a_transient_peer_look() -> TestResult {
    use oteryn_dev_client::AppliedDelta;

    let actor = appearance::EntityRef {
        identity: [1; 16],
        generation: 1,
    };
    let context = appearance::Context {
        content_generation: [2; 32],
        cosmetics_digest: [3; 32],
    };
    let look = |addons| appearance::Look::Outfit {
        look_type: FEMALE_CITIZEN_LOOK,
        colours: [4, 3, 2, 1],
        addons,
    };
    let mapping = |sequence, addons| {
        SessionEvent::Appearance(AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence - 1,
            new_revision: sequence,
            value: AppearanceUpdate::Mappings(appearance::Mappings {
                context,
                upserts: vec![appearance::Binding {
                    context,
                    appearance_ref: 4,
                    entity: actor,
                    root_revision: 1,
                    condition_revision: 1,
                    owner_time_us: 1,
                    look: look(addons),
                    selection_revision: Some(1),
                    forge_stacks: None,
                }],
                forgets: Vec::new(),
            }),
        })
    };

    let get_binding = |event| match event {
        SessionEvent::Appearance(delta) => match delta.value {
            AppearanceUpdate::Mappings(mappings) => mappings.upserts.into_iter().next(),
            _ => None,
        },
        _ => None,
    };
    let baseline = get_binding(mapping(2, 0)).ok_or("missing baseline")?;
    let forbidden = get_binding(mapping(3, 1)).ok_or("missing forbidden mapping")?;
    let mut published = false;
    assert!(observe_commit_look(&forbidden, &baseline, &look(0), 2, &mut published).is_err());
    let capacity = SessionEvent::InventoryCapacity(AppliedDelta {
        server_sequence: 2,
        base_revision: 1,
        new_revision: 2,
        value: oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity {
            capacity: 100,
            free: 90,
        },
    });
    assert!(require_no_item_publications([&capacity]).is_err());

    let spatial = |appearance_ref| {
        use oteryn_protocol_oteryn::world_spatial_entities as spatial;
        let position = ActorPosition {
            x: 1,
            y: 1,
            floor: 7,
        };
        SessionEvent::WorldSpatialEntities(AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: spatial::WorldSpatialEntitiesDelta {
                content_generation: context.content_generation,
                actor_position: position,
                enter: Vec::new(),
                update: vec![spatial::WorldSpatialEntity {
                    motion: None,
                    display_name: None,
                    kind: spatial::EntityKind::Player,
                    entity: actor,
                    position,
                    detail: EntityDetail::Actor {
                        direction: StepDirection::West,
                        appearance_ref,
                        health_percent: 100,
                    },
                }],
                leave: Vec::new(),
            },
        })
    };
    check_peer_refusal_events([spatial(4)], actor, 4, &look(0))?;
    assert!(check_peer_refusal_events([spatial(5), spatial(4)], actor, 4, &look(0)).is_err());

    check_peer_refusal_events([mapping(2, 0)], actor, 4, &look(0))?;
    for addon in [1, 2] {
        assert!(
            check_peer_refusal_events([mapping(2, addon), mapping(3, 0)], actor, 4, &look(0))
                .is_err()
        );
    }
    Ok(())
}
