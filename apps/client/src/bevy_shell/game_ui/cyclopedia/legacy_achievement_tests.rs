use super::*;

#[test]
fn legacy_character_achievement_refresh_coalesces() -> TestResult {
    run("Refresh")
}

#[test]
fn legacy_character_achievement_next_coalesces() -> TestResult {
    run("Next")
}

#[test]
fn legacy_character_achievement_previous_coalesces() -> TestResult {
    run("Previous")
}

fn run(control: &'static str) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let scenario = || -> TestResult {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(async {
                        tokio::time::timeout(Duration::from_secs(5), exercise(control)).await?
                    })
            };
            scenario().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "legacy achievement controls thread panicked")??;
    Ok(())
}

async fn exercise(control: &str) -> TestResult {
    let (mut app, mut peer, worker) = start(&[199]).await?;
    activate(&mut app, "Achievements")?;
    let first = page_command(&mut peer, 0).await?;
    let (id, page) = if control == "Refresh" {
        (first, 0)
    } else {
        peer.accept_page(first, 0, "Explorer", true).await?;
        let second = page_command(&mut peer, 1).await?;
        wait_for_page(&mut app, 0).await;
        if control == "Next" {
            // The catalogue has requested page 1 and the footer still shows page 0.
            (second, 1)
        } else {
            peer.accept_page(second, 1, "Explorer", true).await?;
            let third = page_command(&mut peer, 2).await?;
            peer.accept_page(third, 2, "Explorer", false).await?;
            wait_for_page(&mut app, 2).await;
            activate(&mut app, control)?;
            (page_command(&mut peer, 1).await?, 1)
        }
    };
    activate(&mut app, control)?;
    click(&mut app, Kind::Tab(Tab::Badges))?;
    peer.accept_page(id, page, "Explorer", true).await?;
    let (_, kind, _) = peer.command().await?;
    assert_eq!(kind, 387, "Badges must follow {control}");
    assert_eq!(confirmed_page(&app), Some(u32::from(page)));
    drop(peer);
    worker.await?;
    Ok(())
}

async fn page_command(peer: &mut Peer, page: u8) -> WireResult<u64> {
    let (id, kind, payload) = peer.command().await?;
    assert_eq!(kind, 388);
    assert_eq!(payload, AchievementRequest { page, target: None }.encode());
    Ok(id)
}

fn confirmed_page(app: &App) -> Option<u32> {
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()?
        .link
        .cyclopedia_character_panel()
        .achievements
        .page
        .map(|page| page.page)
}

async fn wait_for_page(app: &mut App, page: u32) {
    while confirmed_page(app) != Some(page) {
        tokio::task::yield_now().await;
    }
    app.update();
}
