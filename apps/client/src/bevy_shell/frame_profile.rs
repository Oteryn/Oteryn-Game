//! Opt-in wall times between schedule boundaries, including the pacing wait.
use bevy::prelude::*;
use std::time::Instant;

#[derive(Resource)]
pub(super) struct Samples {
    start: Instant,
    last: Instant,
    times: [f64; 6],
    frames: Vec<f64>,
    focused: bool,
    single: [u64; 6],
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<Previous>();
    #[cfg(feature = "system-profile")]
    super::ui_churn::install(app);
    let now = Instant::now();
    app.insert_resource(Samples {
        start: now,
        last: now,
        times: [0.; 6],
        frames: Vec::with_capacity(120),
        focused: false,
        single: [0; 6],
    })
    .add_systems(First, begin)
    .add_systems(PreUpdate, mark::<0>.before(super::poll_owner))
    .add_systems(PreUpdate, mark::<1>.after(super::poll_owner))
    .add_systems(PostUpdate, mark::<2>.before(bevy::ui::UiSystems::Layout))
    .add_systems(Last, mark::<3>.before(super::frame_pacing::pace))
    .add_systems(Last, mark::<4>.after(super::frame_pacing::pace));
}

fn mark<const I: usize>(mut s: ResMut<Samples>) {
    let now = Instant::now();
    let elapsed = now.duration_since(s.last).as_secs_f64() * 1000.;
    s.times[I] += elapsed;
    s.single[I] = (elapsed * 1000.) as u64;
    s.last = now;
}

#[derive(Resource, Default)]
pub(super) struct Previous(pub [u64; 6], pub Option<Instant>);
pub(super) fn begin(
    mut prev: ResMut<Previous>,
    mut s: ResMut<Samples>,
    windows: Query<&Window, With<bevy::window::PrimaryWindow>>,
    owner: NonSend<super::owner::HostOwner>,
) {
    let now = Instant::now();
    let focused = windows.iter().next().is_some_and(|w| w.focused);
    #[cfg(feature = "system-profile")]
    super::system_profile::advance(focused, owner.play.is_some());
    let elapsed = now.duration_since(s.start).as_secs_f64() * 1000.;
    let outside = now.duration_since(s.last).as_secs_f64() * 1000.;
    prev.1 = Some(now);
    prev.0 = s.single;
    prev.0[5] = (outside * 1000.) as u64;
    if focused != s.focused || owner.play.is_none() {
        s.frames.clear();
        s.times = [0.; 6];
        s.focused = focused;
    } else {
        s.times[5] += outside;
        s.frames.push(elapsed);
        if s.frames.len() == 120 {
            s.frames.sort_by(f64::total_cmp);
            let avg = s.frames.iter().sum::<f64>() / 120.;
            let [pre, owner_ms, update, layout, pace, other] = s.times.map(|v| v / 120.);
            if std::env::var("OTERYN_FRAME_PROFILE").as_deref() == Ok("1") {
                eprintln!(
                    "frame_profile focus={focused} fps={:.1} p50={:.2} p95={:.2} pre={pre:.2} owner={owner_ms:.2} update={update:.2} layout_post={layout:.2} pace={pace:.2} outside={other:.2}",
                    1000. / avg,
                    s.frames[59],
                    s.frames[113]
                );
            }
            s.frames.clear();
            s.times = [0.; 6];
        }
    }
    s.start = now;
    s.last = now;
}
