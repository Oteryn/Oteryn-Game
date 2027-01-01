//! Local preview controls for the signed-in character's gallery.
use super::*;
use crate::bevy_shell::ui::sheet;
use oteryn_client_runtime::cyclopedia_character::gallery::Kind as EntryKind;
use oteryn_client_ui::cyclopedia_character::{Gallery as GalleryModel, Intent as GalleryIntent};

#[derive(Clone)]
pub enum Action {
    Ownership,
    Title,
    Familiar(u32),
    FamiliarVisibility,
    Page(GalleryIntent),
}

#[derive(Default)]
pub struct Gallery {
    pub all: bool,
    pub(super) title_visible: bool,
    title: Option<&'static str>,
    model: GalleryModel,
    opening: Option<u64>,
    familiar: Option<u32>,
}
impl Gallery {
    pub(super) fn set_familiar(&mut self, look: Option<u32>) {
        self.familiar = look;
    }
    pub(super) fn attach_title(&self, commands: &mut Commands, skin: &Skins, picture: Entity) {
        if self.title_visible
            && let Some(title) = self.title
        {
            let label = commands
                .spawn(source::button_caption(title, skin.font.clone()))
                .try_insert(sheet::styled(
                    "outfit.preview.title",
                    Node {
                        position_type: PositionType::Absolute,
                        ..default()
                    },
                ))
                .id();
            commands.entity(picture).add_child(label);
        }
    }
    pub(super) fn refresh(&mut self, link: &crate::play::PlayLink) -> bool {
        let title = link
            .character_info_panel()
            .own_titles
            .and_then(|titles| titles.selected)
            .map(|title| title.name());
        let (model, opening) = link.outfit_gallery();
        let changed = self.title != title || self.model != model || self.opening != opening;
        self.title = title;
        self.model = model;
        self.opening = opening;
        changed
    }
}

pub fn activate(action: &Action, link: &crate::play::PlayLink, state: &mut State) {
    let gallery = &mut state.gallery;
    match action {
        Action::Ownership => gallery.all = !gallery.all,
        Action::Title => {
            gallery.title_visible = !gallery.title_visible;
            if gallery.title_visible && link.character_info_panel().own_titles.is_none() {
                link.request_own_character_title();
            }
        }
        Action::Page(intent @ (GalleryIntent::GalleryNext | GalleryIntent::GalleryPrevious)) => {
            if let Some(opening) = gallery.opening {
                link.outfit_gallery_page(opening, &gallery.model, *intent);
            }
        }
        Action::Page(intent) => {
            link.outfit_gallery_request(*intent);
        }
        Action::Familiar(look) => {
            if !gallery.model.page.as_ref().is_some_and(|page| {
                page.entries
                    .iter()
                    .any(|e| e.kind == EntryKind::Familiar && e.look_type == *look)
            }) {
                return;
            }
            gallery.familiar = Some(*look);
            state.playback.layers.familiar = Some(*look);
        }
        Action::FamiliarVisibility => {
            state.playback.layers.familiar = if state.playback.layers.familiar.is_some() {
                None
            } else {
                gallery.familiar
            };
        }
    }
    state.dirty = true;
}

pub(super) fn build(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    generation: u64,
    state: &State,
    panel: &Panel,
) {
    let gallery = &state.gallery;
    let mut control = |label: &str, action| {
        button(
            commands,
            skin,
            root,
            generation,
            Kind::Gallery(action),
            label,
        );
    };
    control(
        if gallery.all {
            "Show owned appearances"
        } else {
            "Show all appearances"
        },
        Action::Ownership,
    );
    control(
        if gallery.title_visible {
            "Hide title"
        } else {
            "Show title"
        },
        Action::Title,
    );
    if let Some(page) = &gallery.model.page {
        if page.offset > 0 {
            control(
                "Previous gallery page",
                Action::Page(GalleryIntent::GalleryPrevious),
            );
        }
        if usize::from(page.offset) + page.entries.len() < usize::from(page.total) {
            control(
                "Next gallery page",
                Action::Page(GalleryIntent::GalleryNext),
            );
        }
        for entry in page
            .entries
            .iter()
            .filter(|entry| entry.kind == EntryKind::Familiar)
        {
            control(
                &format!("{} {}", caption("Preview"), appearance_name(&entry.key)),
                Action::Familiar(entry.look_type),
            );
        }
    } else {
        control(
            if gallery.model.owned_selected {
                "Browse owned appearances"
            } else {
                "Browse familiars"
            },
            Action::Page(GalleryIntent::Appearances),
        );
    }
    if gallery.familiar.is_some() {
        control(
            if state.playback.layers.familiar.is_some() {
                "Hide familiar"
            } else {
                "Show familiar"
            },
            Action::FamiliarVisibility,
        );
    }
    if gallery.model.owned_selected && gallery.model.page.is_some() {
        let filters = commands
            .spawn(sheet::styled(
                "outfit.gallery.sources",
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    ..default()
                },
            ))
            .id();
        commands.entity(root).add_child(filters);
        for (source, name) in GalleryModel::source_filters() {
            let label = if gallery.model.outfit_source == source {
                format!(
                    "{}: {} ({})",
                    caption("Source"),
                    caption(name),
                    caption("selected")
                )
            } else {
                format!("{}: {}", caption("Source"), caption(name))
            };
            button(
                commands,
                skin,
                filters,
                generation,
                Kind::Gallery(Action::Page(GalleryIntent::GallerySource(source))),
                &label,
            );
        }
    }
    let mut label = |value: String| {
        let entity = commands
            .spawn(source::button_caption(value, skin.font.clone()))
            .id();
        commands.entity(root).add_child(entity);
    };
    if let Some(page) = &gallery.model.page {
        if gallery.model.owned_selected && page.total == 0 {
            label(caption("No owned appearances found").into());
        }
        for entry in &page.entries {
            if search::matches(&entry.key, &state.search)
                && let Some(ownership) = gallery.model.ownership_label(entry)
            {
                let localized = ownership
                    .split_once(" · ")
                    .map(|(owned, sources)| {
                        format!(
                            "{} · {}",
                            caption(owned),
                            sources
                                .split(", ")
                                .map(caption)
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    })
                    .unwrap_or(ownership);
                label(format!("{} ({localized})", appearance_name(&entry.key)));
            }
        }
    }
    if gallery.all
        && let Some(catalogue) = &panel.catalogue
    {
        if let Some(metadata) = state
            .metadata
            .as_ref()
            .filter(|m| m.digest == catalogue.context.cosmetics_digest)
        {
            let locked_outfits = metadata
                .outfits
                .iter()
                .filter(|key| !catalogue.outfits.iter().any(|owned| owned.key == ***key));
            let locked_mounts = metadata
                .mounts
                .keys()
                .filter(|key| !catalogue.mounts.contains(key));
            for key in locked_outfits
                .chain(locked_mounts)
                .filter(|key| search::matches(key, &state.search))
            {
                label(format!(
                    "{} ({})",
                    appearance_name(key),
                    caption("not owned")
                ));
            }
        } else {
            label(caption("Full appearance catalogue unavailable").into());
        }
    }
}

impl State {
    pub(super) fn reset_gallery(&mut self) {
        self.gallery = Default::default();
        self.familiar = Default::default();
        self.preset = None;
        self.preset_riding = None;
        self.preset_refusal = None;
        self.mount_tab = false;
        self.familiar_tab = false;
        self.presets_tab = false;
        self.show_bars = false;
        self.playback = Default::default();
        self.rendered = None;
    }
}

#[cfg(test)]
#[test]
fn outfit_owned_familiar_is_saved_and_reloaded()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tests::owned_familiar_is_saved_and_reloaded()
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_client_runtime::cyclopedia_character::gallery::{
        Entry, PAGE_SIZE, Page,
        owned::{self, Source},
    };
    use oteryn_session::{Admission, Session, read_frame, test_support::wire, write_frame};
    use std::time::Duration;

    type Error = Box<dyn std::error::Error + Send + Sync>;
    const DEADLINE: Duration = Duration::from_secs(5);

    fn id(marker: u8) -> [u8; 16] {
        let mut id = [marker; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        id
    }

    async fn accept(peer: &mut tokio::io::DuplexStream, caps: &[u32]) -> Result<(), Error> {
        read_frame(peer).await?;
        write_frame(
            peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&id(1))?,
                world_id: wire::WorldId::decode(&id(2))?,
                channel_id: wire::ChannelId::decode(&id(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: caps,
            })?,
        )
        .await?;
        let spatial = wire::world_spatial::encode_world_spatial(
            &wire::world_spatial::WorldSpatialObservation {
                content_generation: [17; 32],
                actor_position: wire::world_spatial::ActorPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                },
            },
        );
        let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
            .map_err(|error| format!("{error:?}"))?;
        let domains = [
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 1,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
        ];
        for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
            write_frame(peer, &frame).await?;
        }
        Ok(())
    }

    fn click(app: &mut App, name: &str) -> Result<(), Error> {
        let button = app
            .world_mut()
            .query::<(&Text, &ChildOf)>()
            .iter(app.world())
            .find_map(|(caption, parent)| (caption.0 == name).then_some(parent.parent()))
            .ok_or_else(|| format!("missing gallery button {name}"))?;
        app.world_mut().trigger(Activate { entity: button });
        Ok(())
    }

    fn visible(app: &mut App, name: &str) -> bool {
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|caption| caption.0 == name)
    }

    async fn exchange(
        peer: &mut tokio::io::DuplexStream,
        expected: &[u8],
        payload: &[u8],
    ) -> Result<(), Error> {
        let frame = read_frame(peer).await?;
        let request = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(request.command_type, 388);
        assert_eq!(request.payload, expected);
        write_frame(
            peer,
            &wire::encode_command_result(
                1,
                request.command_id,
                request.command_id,
                wire::CommandStatus::Accepted,
                payload,
            )?,
        )
        .await?;
        Ok(())
    }

    async fn scenario(owned: bool) -> Result<(), Error> {
        let caps: &[u32] = if owned { &[199, 611] } else { &[199] };
        let (client, mut peer) = tokio::io::duplex(64 * 1024);
        let (session, accepted) = tokio::join!(
            Session::admit(
                client,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id: wire::CharacterId::decode(&id(4))?,
                    admission_material: b"grant",
                    client_build_id: "owned-gallery-test",
                    supported_capabilities: &[199, 611],
                    deadline: DEADLINE,
                },
            ),
            accept(&mut peer, caps)
        );
        accepted?;
        let (link, commands, outbox) = crate::play::play_channel();
        let mut owner = HostOwner::new(None).map_err(|error| error.to_string())?;
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
            link,
        });
        let task = tokio::spawn(crate::play::run_session(session?, commands, outbox.clone()));
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .init_resource::<ButtonInput<KeyCode>>()
            .insert_non_send(owner)
            .add_systems(Startup, crate::bevy_shell::ui::setup);
        super::super::super::modal::install(&mut app);
        super::super::install(&mut app);

        wait_for_gallery(&mut app, |panel| panel.selected).await?;
        outbox.bevy_outfit_test_panel(Panel {
            open: true,
            selected: true,
            ..Default::default()
        });
        app.update();
        click(&mut app, "Browse familiars").or_else(|err| {
            if owned {
                click(&mut app, "Browse owned appearances")
            } else {
                Err(err)
            }
        })?;
        let page = |offset, total, count| Page {
            offset,
            total,
            entries: (0..count)
                .map(|i| Entry {
                    kind: EntryKind::Outfit,
                    key: format!("outfit-{}", usize::from(offset) + i),
                    look_type: 128,
                })
                .collect(),
        };
        if owned {
            let total = PAGE_SIZE as u16 + 1;
            let owned_page = |gallery: Page| {
                owned::Page {
                    sources: vec![
                        Source::Starter as u8 | Source::Quest as u8;
                        gallery.entries.len()
                    ],
                    gallery,
                }
                .encode()
                .map_err(|error| format!("{error:?}"))
            };
            let mut unfiltered = page(0, total + 1, PAGE_SIZE);
            unfiltered.entries[1].key = "store-only".into();
            let mut sources = vec![Source::Starter as u8 | Source::Quest as u8; PAGE_SIZE];
            sources[1] = Source::Store as u8;
            let unfiltered = owned::Page {
                gallery: unfiltered,
                sources,
            }
            .encode()
            .map_err(|error| format!("{error:?}"))?;
            exchange(&mut peer, &[136, 0, 0, 0], &unfiltered).await?;
            wait_for_gallery(&mut app, |p| p.gallery.page.is_some()).await?;
            assert!(visible(&mut app, "outfit-0 (Owned · Starter, Quest)"));

            assert!(visible(&mut app, "store-only (Owned · Store)"));
            click(&mut app, "Source: Quest")?;
            let quest = Source::Quest as u8;
            exchange(
                &mut peer,
                &[136, 0, 0, quest],
                &owned_page(page(0, total, PAGE_SIZE))?,
            )
            .await?;
            wait_for_gallery(&mut app, |p| !p.pending).await?;
            assert!(visible(&mut app, "Source: Quest (selected)"));
            assert!(!visible(&mut app, "store-only (Owned · Store)"));

            click(&mut app, "Next gallery page")?;
            let offset = PAGE_SIZE as u16;
            let [lo, hi] = offset.to_le_bytes();
            exchange(
                &mut peer,
                &[136, lo, hi, quest],
                &owned_page(page(offset, total, 1))?,
            )
            .await?;
            wait_for_gallery(&mut app, |p| !p.pending).await?;
            assert!(visible(
                &mut app,
                &format!("outfit-{offset} (Owned · Starter, Quest)")
            ));
            assert!(!visible(&mut app, "Next gallery page"));

            click(&mut app, "Previous gallery page")?;
            exchange(
                &mut peer,
                &[136, 0, 0, quest],
                &owned_page(page(0, total, PAGE_SIZE))?,
            )
            .await?;
            wait_for_gallery(&mut app, |p| !p.pending).await?;
            assert!(visible(&mut app, "outfit-0 (Owned · Starter, Quest)"));
        } else {
            let legacy = page(0, 1, 1)
                .encode()
                .map_err(|error| format!("{error:?}"))?;
            assert_eq!(
                legacy,
                b"\x81\x00\x00\x01\x00\x01\x01\x80\x00\x00\x00\x08outfit-0"
            );
            exchange(&mut peer, &[129, 0, 0], &legacy).await?;
            wait_for_gallery(&mut app, |p| p.gallery.page.is_some()).await?;
            assert!(!visible(&mut app, "Source: Quest"));
            assert!(!visible(&mut app, "outfit-0 (Owned · Starter, Quest)"));
        }
        task.abort();
        Ok(())
    }

    pub(super) fn owned_familiar_is_saved_and_reloaded() -> Result<(), Error> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(async { tokio::time::timeout(DEADLINE, familiar_scenario()).await? })
            })?
            .join()
            .map_err(|_| "familiar test thread failed")?
    }

    async fn familiar_scenario() -> Result<(), Error> {
        use oteryn_protocol_oteryn::appearance::familiar::{self, Choice, View};

        let (mut app, outbox, mut peer, task) = familiar_editor().await?;
        click(&mut app, "Familiar")?;
        app.update();
        assert!(visible(&mut app, "Loading owned familiars…"));
        let mut view = View {
            root_revision: 4,
            choices: vec![Choice {
                key: "forest-familiar".into(),
                look_type: 18,
            }],
            selected: None,
        };
        familiar_exchange(&mut peer, familiar::QUERY, &[], &view).await?;
        wait_for_caption(&mut app, "forest-familiar").await;
        click(&mut app, "forest-familiar")?;
        app.update();
        click(&mut app, "OK")?;
        view.root_revision += 1;
        view.selected = Some(Choice {
            key: view.choices[0].key.clone(),
            look_type: view.choices[0].look_type,
        });
        familiar_exchange(
            &mut peer,
            familiar::CHANGE,
            &serde_json::to_vec(&familiar::Change {
                root_revision: view.root_revision - 1,
                key: view.choices[0].key.clone(),
            })?,
            &view,
        )
        .await?;
        wait_for_caption(&mut app, "forest-familiar (saved)").await;
        let cancel = app
            .world_mut()
            .query::<(Entity, &super::super::Action)>()
            .iter(app.world())
            .find_map(|(entity, action)| matches!(action.kind, Kind::Close).then_some(entity))
            .ok_or("outfit cancel button")?;
        app.world_mut().trigger(Activate { entity: cancel });
        app.update();
        assert!(
            !visible(&mut app, "forest-familiar (saved)"),
            "outfit closed"
        );
        open_familiar_editor(&mut app, &outbox);
        click(&mut app, "Familiar")?;
        app.update();
        assert!(
            visible(&mut app, "Loading owned familiars…"),
            "reopening issues a fresh query"
        );
        familiar_exchange(&mut peer, familiar::QUERY, &[], &view).await?;
        wait_for_caption(&mut app, "forest-familiar (saved)").await;
        task.abort();

        let (mut app, _, mut peer, task) = familiar_editor().await?;
        click(&mut app, "Familiar")?;
        familiar_exchange(&mut peer, familiar::QUERY, &[], &view).await?;
        wait_for_caption(&mut app, "forest-familiar (saved)").await;
        task.abort();
        Ok(())
    }

    async fn familiar_editor() -> Result<
        (
            App,
            crate::play::Outbox,
            tokio::sync::mpsc::UnboundedReceiver<FamiliarRequest>,
            tokio::task::JoinHandle<()>,
        ),
        Error,
    > {
        let (requests, peer) = tokio::sync::mpsc::unbounded_channel();
        let (link, commands, outbox) = crate::play::play_channel();
        let mut owner = HostOwner::new(None).map_err(|error| error.to_string())?;
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
            link,
        });
        let task = tokio::spawn(crate::play::run_session(
            FamiliarPeer(requests),
            commands,
            outbox.clone(),
        ));
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .init_resource::<ButtonInput<KeyCode>>()
            .insert_non_send(owner)
            .add_systems(Startup, crate::bevy_shell::ui::setup);
        super::super::super::modal::install(&mut app);
        super::super::install(&mut app);

        wait_for_gallery(&mut app, |panel| panel.selected).await?;
        open_familiar_editor(&mut app, &outbox);
        Ok((app, outbox, peer, task))
    }

    fn open_familiar_editor(app: &mut App, outbox: &crate::play::Outbox) {
        outbox.bevy_outfit_test_panel(Panel {
            open: true,
            selected: true,
            ..Default::default()
        });
        app.update();
    }

    async fn wait_for_caption(app: &mut App, caption: &str) {
        while !visible(app, caption) {
            tokio::task::yield_now().await;
            app.update();
        }
    }

    type FamiliarRequest = (
        oteryn_client_runtime::raw_feature::FeatureCommand,
        tokio::sync::oneshot::Sender<Vec<u8>>,
    );

    struct FamiliarPeer(tokio::sync::mpsc::UnboundedSender<FamiliarRequest>);

    impl crate::play::Stepper for FamiliarPeer {
        fn feature_selected(&self, capability: u32) -> bool {
            [
                25,
                199,
                oteryn_protocol_oteryn::appearance::familiar::CAPABILITY_FAMILIAR_APPEARANCE_V1,
            ]
            .contains(&capability)
        }

        async fn feature(
            &mut self,
            command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        ) -> Result<oteryn_session::GatedCommandResult, oteryn_session::SessionError> {
            let (respond, reply) = tokio::sync::oneshot::channel();
            self.0
                .send((command.clone(), respond))
                .map_err(|_| oteryn_session::SessionError::SessionUnusable)?;
            Ok(oteryn_session::GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: oteryn_session::CommandStatus::Accepted,
                payload: reply
                    .await
                    .map_err(|_| oteryn_session::SessionError::SessionUnusable)?,
            })
        }

        async fn serve(&mut self, duration: Duration) -> Result<(), oteryn_session::SessionError> {
            tokio::time::sleep(duration).await;
            Ok(())
        }

        fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
            Vec::new()
        }

        async fn step(
            &mut self,
            _: oteryn_session::StepDirection,
        ) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
            Err(oteryn_session::SessionError::SessionUnusable)
        }

        async fn combat(
            &mut self,
            _: crate::combat_input::CombatCommand,
        ) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
            Err(oteryn_session::SessionError::SessionUnusable)
        }

        async fn logout(
            &mut self,
        ) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
            Ok(None)
        }
    }

    async fn familiar_exchange(
        peer: &mut tokio::sync::mpsc::UnboundedReceiver<FamiliarRequest>,
        kind: u32,
        payload: &[u8],
        view: &oteryn_protocol_oteryn::appearance::familiar::View,
    ) -> Result<(), Error> {
        let (request, reply) = peer.recv().await.ok_or("familiar session ended")?;
        assert_eq!(
            request.capability,
            oteryn_protocol_oteryn::appearance::familiar::CAPABILITY_FAMILIAR_APPEARANCE_V1
        );
        assert_eq!(request.kind, kind);
        assert_eq!(request.payload, payload);
        reply
            .send(view.encode().ok_or("valid familiar view")?)
            .map_err(|_| "familiar request ended")?;
        Ok(())
    }

    async fn wait_for_gallery(
        app: &mut App,
        ready: impl Fn(&oteryn_client_ui::cyclopedia_character::CyclopediaCharacterPanel) -> bool,
    ) -> Result<(), Error> {
        loop {
            let owner = app.world().non_send::<HostOwner>();
            let panel = owner
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .cyclopedia_character_panel();
            if ready(&panel) {
                app.update();
                return Ok(());
            }
            tokio::task::yield_now().await;
        }
    }

    fn run(owned: bool) -> Result<(), Error> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(async { tokio::time::timeout(DEADLINE, scenario(owned)).await? })
            })?
            .join()
            .map_err(|_| "gallery test thread failed")?
    }

    #[test]
    fn gap_0611_owned_gallery_filters_pages_and_labels_server_ownership() -> Result<(), Error> {
        run(true)
    }

    #[test]
    fn gap_0611_legacy_gallery_keeps_selector_129_bytes() -> Result<(), Error> {
        run(false)
    }
}
