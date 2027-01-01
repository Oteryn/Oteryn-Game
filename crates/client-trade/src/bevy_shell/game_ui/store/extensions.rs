//! Store Home banner rotation and field-local name validation feedback.
use super::*;
use oteryn_client_runtime::cui3::store::browse::Banners;
use std::time::Duration;

pub(super) fn register_art(app: &mut App) {
    if app
        .world()
        .contains_resource::<bevy::asset::io::embedded::EmbeddedAssetRegistry>()
    {
        bevy::asset::embedded_asset!(app, "home-banners.png");
    }
}

#[derive(Component)]
pub struct Banner {
    data: Banners,
    image: Entity,
    /// Since when the shown picture stands; none until the next frame starts its time.
    since: Option<Duration>,
    index: usize,
    active: Option<usize>,
}
/// An arrow at a side of the banner; `forward` is the right one.
#[derive(Component, Clone, Copy)]
pub struct BannerStep {
    pub(super) banner: Entity,
    pub forward: bool,
}

impl Banner {
    pub fn new(data: Banners, image: Entity) -> Self {
        Self {
            data,
            image,
            since: None,
            index: 0,
            active: None,
        }
    }
}

pub(super) fn rotate_banners(
    time: Option<Res<Time<Real>>>,
    assets: Option<Res<AssetServer>>,
    mut banners: Query<(&mut Banner, &mut Text)>,
    mut images: Query<(&mut ImageNode, &mut Node)>,
) {
    let now = time.as_deref().map_or(Duration::ZERO, Time::elapsed);
    for (mut banner, mut caption) in &mut banners {
        let delay = Duration::from_secs(u64::from(banner.data.delay_seconds.max(1)));
        let since = *banner.since.get_or_insert(now);
        let turns = now.saturating_sub(since).as_secs() / delay.as_secs();
        if turns > 0 {
            let count = banner.data.images.len().max(1);
            banner.index = (banner.index + turns as usize) % count;
            banner.since = Some(since + delay * turns as u32);
        }
        let index = banner.index;
        let Ok((mut image, mut node)) = images.get_mut(banner.image) else {
            continue;
        };
        if banner.active != Some(index) {
            // Map protocol keys to the two original illustrations in the embedded sheet.
            let (title, top) = match banner.data.images.get(index).map_or("", String::as_str) {
                "home/banner_armouredarcher.png" => ("Armoured Archer", Some(0.)),
                "home/banner_podiumoftenacity.png" => ("Podium of Tenacity", Some(512.)),
                _ => (tr!("Promotional artwork unavailable"), None),
            };
            caption.0 = title.into();
            image.rect = top.map(|top| Rect::new(12., top, 1524., top + 504.));
            image.image = top
                .zip(assets.as_deref())
                .map_or_else(Handle::default, |(_, assets)| {
                    bevy::asset::load_embedded_asset!(assets, "home-banners.png")
                });
            banner.active = Some(index);
        }
        let loaded = image.rect.is_some()
            && assets
                .as_deref()
                .is_some_and(|assets| assets.is_loaded_with_dependencies(image.image.id()));
        let display = if loaded { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
}

/// A click on an arrow shows the neighbouring banner and gives it its full time.
pub fn step_banner(
    event: On<Activate>,
    steps: Query<&BannerStep>,
    mut banners: Query<&mut Banner>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(step) = steps.get(event.entity) else {
        return;
    };
    let Ok(mut banner) = banners.get_mut(step.banner) else {
        return;
    };
    let count = banner.data.images.len().max(1);
    let by = if step.forward { 1 } else { count - 1 };
    banner.index = (banner.index + by) % count;
    banner.since = None;
}

/// The gift of a finished purchase; holds the place of its picture.
#[derive(Component)]
pub struct Gift(pub(super) Entity);
/// The edge of one picture of the strip.
pub(super) const GIFT: u32 = 108;

/// `onParseStoreGetPurchaseStatus`: a click opens the gift.
pub(super) fn click_gift(event: On<Activate>, mut state: ResMut<State>, guard: ModalGuard) {
    if guard.allows(event.entity) && state.opening.is_none() {
        state.opening = Some(Timer::from_seconds(2., TimerMode::Once));
    }
}
/// A new picture of the opening gift each 120 ms; after two seconds the Store comes back.
pub(super) fn open_gift(
    time: Option<Res<Time<Real>>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    mut gifts: Query<(&Gift, &mut Node)>,
    mut images: Query<(&ChildOf, &mut ImageNode)>,
) {
    let Some((gift, mut node)) = gifts.iter_mut().next() else {
        if state.opening.is_some() {
            state.opening = None;
        }
        return;
    };
    let mut step = 0;
    if let Some(opening) = &mut state.opening {
        opening.tick(time.map_or(Duration::ZERO, |time| time.delta()));
        step = (opening.elapsed().as_millis() / 120).min(11) as u32;
    }
    for (parent, mut image) in &mut images {
        if parent.parent() != gift.0 {
            continue;
        }
        // Without its picture the gift is not there.
        if node.display != Display::Flex {
            node.display = Display::Flex;
        }
        let at = Vec2::new((step * GIFT) as f32, 0.);
        let rect = Some(Rect::from_corners(at, at + Vec2::splat(GIFT as f32)));
        if image.rect != rect {
            image.rect = rect;
        }
    }
    if state.opening.as_ref().is_some_and(Timer::is_finished)
        && let Some(key) = state.key
    {
        let values = state.fields.clone();
        let kind = Kind::Dismiss;
        actions::perform(&owner, &mut state, Action { key, kind }, values);
    }
}

#[derive(Component)]
pub(super) struct NameFeedback;

pub(super) fn name_feedback(
    state: Res<State>,
    fields: Query<(&Field, &EditableText)>,
    mut feedback: Query<&mut Text, With<NameFeedback>>,
) {
    use store::NameInputStatus;
    let Some(snapshot) = &state.seen else {
        return;
    };
    let Some((_, text)) = fields.iter().find(|(field, _)| field.0 == NEW_NAME) else {
        return;
    };
    let status = snapshot
        .store
        .name_input
        .as_ref()
        .and_then(|(name, status)| (text.value() == name.as_str()).then_some(*status));
    let label = match status {
        Some(NameInputStatus::Checking) => tr!("Checking name syntax…"),
        Some(NameInputStatus::Valid) => tr!("Name syntax is valid"),
        Some(NameInputStatus::Invalid) => tr!("Name has invalid syntax"),
        Some(NameInputStatus::TooLong) => tr!("Name must fit within 128 UTF-8 bytes"),
        Some(NameInputStatus::Unavailable) => tr!("Name validation is unavailable"),
        None => "",
    };
    for mut text in &mut feedback {
        if text.0 != label {
            text.0 = label.into();
        }
    }
}
