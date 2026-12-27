//! One character from main-island arrival through both independent missions and the ferry.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;

use super::{
    classic_quests_fixtures::{install_positions, talk},
    explorer_society_journey_fixtures::relocate,
    quest_journey_document_fixtures::Action,
    questpc7_outfit_items_fixtures::quantity,
    questpc8_magic_sword_fixtures::raise_level,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::{
    quest::world_callbacks::Position,
    tutorial::{FORCEFIELD_ARRIVAL, ISLET_TEMPLE, TutorialEvent, TutorialStep},
};
use oteryn_protocol_oteryn::world_object::UseDisposition;

#[test]
fn newhaven_both_missions_and_departure() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let started = std::time::Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "newhaven-quest",
        256 << 20,
        scenario,
    )?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED newhaven-quest duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn xp(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT total_experience FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn stage(h: &Harness) -> TestResult<i16> {
    Ok(sqlx::query_scalar(
        "SELECT stage FROM game_character_viola WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "newhaven_quest", false, false).await?;
        let result:TestResult=async{
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activated) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("generation")?;
        let native = generation.native_gameplay().ok_or("native")?;
        let doc = super::quest_journey_document_fixtures::load("newhaven_quest")?;
        let book: serde_json::Value = serde_json::from_str(include_str!("../../../../../../content/quests/viola-book.json"))?;
        let chest:Position = serde_json::from_value(book["position"].clone())?;
        let routes: serde_json::Value = serde_json::from_str(include_str!("../../../../../../content/npcs/newhaven-routes.json"))?;
        let (anna, route, (x,y,z), level):(String,String,(u16,u16,i8),u32) = serde_json::from_value(routes["departures"][0].clone())?;
        let destination=Position{x,y,floor:-z};
        let mut points=doc.map_points()?;
        points.extend([(chest.x,chest.y),(x,y)]);
        let world = super::qc_pinned_world::world_near(native,&points)?;
        let cells = world
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activated.frame_binding().digest(),
            world.map_revision_digest(),
            ISLET_TEMPLE,
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: FORCEFIELD_ARRIVAL.0,
                    y: FORCEFIELD_ARRIVAL.1,
                    floor: FORCEFIELD_ARRIVAL.2,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        owner.movement_cells = (&cells).into();
        owner.active_generation = Some(generation);
        let mut admitted = deps.admitted;
        admitted.first_entry = crate::gameplay_transport::connection::FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "fence")?
            .ok_or("fence")?;
        admitted.item_fence = Some(fence.item_fence());
        deps.bind_lease(fence.item_fence()).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice()).bind(generation.identity().client_artifact_digest().as_slice()).bind(activated.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence.item_fence(),
                generation.identity().server_artifact_digest(),
                fresh.operation(),
            )
            .await
            .map_err(debug)?;
        let template = crate::durability::starter_grant::StarterTemplate {
            definition: crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: "oteryn:item.tibia.i2854".into(),
                revision_ref: "definition-r1".into(),
            },
            ..crate::durability::starter_grant::StarterTemplate::main()
        };
        h.root
            .grant_starter_items(
                &authority,
                &h.node,
                &fence.item_fence(),
                &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                &template,
            )
            .await
            .map_err(debug)?;
        owner.admit_progression_session(&mut admitted).await;
        deps.initialize(&owner).await;
 owner.admit_quest_session(&admitted).await;
 native.install_companion_policies(&mut *owner.runtime.lock().await).map_err(debug)?;
 let island=owner.tutorial_event(fence,TutorialEvent::Forcefield).await.map_err(|()|"arrival")?.ok_or("island transition")?;
 assert_eq!(island.progress.step,TutorialStep::Island);
 assert!(island.progress.hunting);
 raise_level(&owner,&admitted,doc.level.ok_or("starting level")?,201).await?;
 let guard=doc.talks_to().into_iter().next().ok_or("guard")?;
 let viola=crate::gameplay_transport::npc_command::VIOLA;
 let g=doc.npc_cell(guard)?;
 let v=doc.npc_cell(viola)?;
 let a=doc.npc_cell(&anna)?;
 let [gustavo,librarian,ferry]=install_positions(&owner,&admitted,[guard,viola,&anna],[g,v,a]).await?;
 let beside=|p:Position|Position{x:p.x-1,..p};
 let mut credit=0;
 let mut reward_xp=None;
 for step in &doc.steps {
 match &step.action{
 Action::Walk(cell,reach)=>relocate(&owner,&admitted,if *reach==0{*cell}else{beside(*cell)}).await?,
 Action::Talk{text,reply,..}=>{
 let before=xp(&h).await?;
 let command=100+credit;
 talk(&mut owner,&admitted,gustavo,command,"hi").await?;
 assert_eq!(talk(&mut owner,&admitted,gustavo,command+1,text).await?,[reply.as_str()]);
 if credit==0{assert_eq!(quantity(&h,52732).await?,0);}
 else{
 assert_eq!(credit,20);
 assert_eq!(quantity(&h,52732).await?,1);
 assert_eq!(xp(&h).await?,before+800);
 assert_eq!(talk(&mut owner,&admitted,gustavo,command+2,text).await?,[doc.again.as_deref().ok_or("thanks")?]);
 assert_eq!(quantity(&h,52732).await?,1);
 assert_eq!(xp(&h).await?,before+800);
 reward_xp=Some(before+800);
 }
 }
 Action::Kill(creature,count)=>{
 for _ in 0..*count {
 credit+=1;
 super::creature_death_fixtures::death(&owner,&admitted,creature,1000+credit).await?;
 }
 }
 _=>return Err("unexpected Newhaven action".into())
 }
 if let Some(tracks)=&step.tracks{
 for (key,value) in tracks{
 let held:i64=sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2").bind(id(41).as_slice()).bind(key).fetch_one(&h.pool).await?;
 assert_eq!(held,*value,"{key}");
 }
 }
 }
 let before=reward_xp.ok_or("missing Gustavo report")?;
 relocate(&owner,&admitted,beside(v)).await?;
 talk(&mut owner,&admitted,librarian,200,"hi").await?;
 talk(&mut owner,&admitted,librarian,201,"mission").await?;
 talk(&mut owner,&admitted,librarian,202,"yes").await?;
 assert_eq!(stage(&h).await?,1);
 talk(&mut owner,&admitted,librarian,203,"mission").await?;
 assert!(talk(&mut owner,&admitted,librarian,204,"yes").await?.join(" ").contains("Have you found"));
 assert_eq!(stage(&h).await?,1);
 assert_eq!(quantity(&h,3572).await?,0);
 assert_eq!(xp(&h).await?,before);
 relocate(&owner,&admitted,beside(chest)).await?;
 let target=super::reward_journey_fixtures::object(&world,crate::map::overlay::TilePos{x:chest.x,y:chest.y,floor:chest.floor},serde_json::from_value(book["appearance"].clone())?,None)?;
 assert_eq!(super::quest_callbacks_fixtures::wire_uses(&owner,admitted,&[1,2],&target).await?,[UseDisposition::Committed,UseDisposition::NothingToUse]);
 assert_eq!(quantity(&h,51977).await?,1);
 relocate(&owner,&admitted,beside(v)).await?;
 talk(&mut owner,&admitted,librarian,205,"hi").await?;
 talk(&mut owner,&admitted,librarian,206,"mission").await?;
 talk(&mut owner,&admitted,librarian,207,"yes").await?;
 assert_eq!(stage(&h).await?,2);
 assert_eq!(quantity(&h,51977).await?,0);
 assert_eq!(quantity(&h,3572).await?,1);
 assert_eq!(xp(&h).await?,before+800);
 assert!(talk(&mut owner,&admitted,librarian,208,"mission").await?.join(" ").contains("already helped"));
 assert_eq!(quantity(&h,3572).await?,1);
 assert_eq!(xp(&h).await?,before+800);

 // Prepare only any remaining training needed for the ferry.
 let current:i64=sqlx::query_scalar("SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
 if current<i64::from(level){raise_level(&owner,&admitted,level,202).await?;}
 relocate(&owner,&admitted,beside(a)).await?;
 talk(&mut owner,&admitted,ferry,300,"hi").await?;
 talk(&mut owner,&admitted,ferry,301,"passage").await?;
 talk(&mut owner,&admitted,ferry,302,"yes").await?;
 assert_eq!(super::l6_paradox_native_fixtures::at(&owner,&admitted).await?,destination);
 let arrived:String=sqlx::query_scalar("SELECT route FROM game_newhaven_travel_receipts WHERE arrived_at IS NOT NULL").fetch_one(&h.pool).await?;
 assert_eq!(arrived,route);
 let departed:(i16,bool,bool)=sqlx::query_as("SELECT step,hunting,corruptor FROM game_character_tutorial WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
 assert_eq!(departed,(3,false,false));
 Ok(())
 }.await;
        h.cleanup().await?;
        result
    })
}
