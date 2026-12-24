//! Composite egress with a fake runner: who is in the
//! grid, a new part when someone joins or leaves, layers by tile size,
//! stop joining the parts, room end.

mod support;

use std::time::Duration;

use allez_engine::egress::{EgressTarget, ProcessEvent, SavedFile};
use serde_json::{json, Value};
use support::composite::{drawn, get, layer_of, media_lines, produce, request, setup, until};
use support::Client;

#[tokio::test]
async fn one_grid_a_new_part_per_change_and_one_joined_file() {
    let (engine, media, runner) = setup();
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let cam = produce(&mut host, "video", "camera").await;
    produce(&mut host, "audio", "microphone").await;
    assert_eq!(layer_of(&mut host, &cam).await, "r0", "no viewer yet");

    let e = engine.egress_start("r", request(json!({ "type": "composite", "include_data": true }))).await.unwrap();
    let id = e.egress_id.clone();
    assert_eq!(serde_json::to_value(e.r#type).unwrap(), "composite");

    // One process: the camera tiled, the microphone mixed, on a 720p canvas.
    until("a part", || runner.jobs().len() == 1).await;
    let job = &runner.jobs()[0];
    assert_eq!(job.target, EgressTarget::Composite { name: "composite-1.mkv".into(), width: 1280, height: 720, tiles: vec![(0, 0, 1280, 720)], live: None });
    assert_eq!(media_lines(&job.sdp), (1, 1));
    assert_eq!(layer_of(&mut host, &cam).await, "r2", "a lone tile fills the canvas: top layer");
    until("taps resumed", || media.taps().iter().all(|t| t.resumed)).await;
    assert_eq!(get(&engine, &id).await["status"], "active");
    runner.report(0, ProcessEvent::Started { at_ms: 1_000 });

    // A co-host joins with a camera: a new part with two tiles, each held at r1.
    let mut cohost = Client::connect(&engine);
    cohost.join("r", "cohost", "cohost").await;
    produce(&mut cohost, "video", "camera").await;
    until("second part", || runner.jobs().len() == 2).await;
    assert_eq!(runner.state(0), "finished", "the old part writes what it holds");
    let job = &runner.jobs()[1];
    assert_eq!((job.target.clone(), media_lines(&job.sdp)), (EgressTarget::Composite { name: "composite-2.mkv".into(), width: 1280, height: 720, tiles: vec![(20, 188, 610, 342), (650, 188, 610, 342)], live: None }, (2, 1)));
    // Lowering waits out the layer hold, so look past interim changes.
    while layer_of(&mut host, &cam).await != "r1" {}
    runner.saved(0, 4_000);
    runner.report(1, ProcessEvent::Started { at_ms: 5_500 });

    // Pausing a camera keeps the grid: the runner fills the gap.
    host.ok("media.pause", json!({ "track_id": cam })).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(runner.jobs().len(), 2, "no restart on pause");

    // Stop: the part finishes, then the parts are joined into one file.
    let stopped = serde_json::to_value(engine.egress_stop("r", &id).await.unwrap()).unwrap();
    assert_eq!(stopped["status"], "stopping");
    assert_eq!(runner.state(1), "finished");
    assert!(runner.joins.lock().unwrap().is_empty(), "the last part isn't saved yet");
    runner.saved(1, 6_000);
    until("join asked", || runner.joins.lock().unwrap().len() == 1).await;
    let (parts, name, duration, hook) = runner.joins.lock().unwrap()[0].clone();
    assert_eq!((parts, name.as_str(), duration), (vec!["composite-1.mkv".to_owned(), "composite-2.mkv".to_owned()], "composite.mp4", 10_000));
    assert_eq!(get(&engine, &id).await["status"], "stopping", "until joined");
    hook(ProcessEvent::Saved(Some(SavedFile { bytes: 77, duration_ms: 10_000 })));
    until("complete", || runner.written(&id).manifest.lock().unwrap().contains("\"complete\"")).await;
    let done = get(&engine, &id).await;
    let file = &done["files"][0];
    assert_eq!((file["kind"].clone(), file["bytes"].clone(), file["duration_ms"].clone(), file["started_at"].clone()), (json!("mp4"), json!(77), json!(10_000), json!(1_000)));
    assert!(file["url"].as_str().unwrap().ends_with(&format!("/egress/{id}/files/composite.mp4")));
    assert_eq!(done["files"][1]["kind"], "data");

    // The timeline: where each part begins in server time and in the file.
    let lines = runner.written(&id).data.lock().unwrap().clone();
    let parts: Vec<Value> = lines.iter().map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|l| l["type"] == "part").collect();
    assert_eq!(parts.iter().map(|p| (p["ts"].clone(), p["media_ms"].clone())).collect::<Vec<_>>(), [(json!(1_000), json!(0)), (json!(5_500), json!(4_000))]);
}

#[tokio::test]
async fn portrait_only_whom_it_is_asked_and_an_empty_room_records_nothing() {
    let (engine, _media, runner) = setup();
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut cohost = Client::connect(&engine);
    cohost.join("r", "cohost", "cohost").await;
    let e = engine.egress_start("r", request(json!({ "type": "composite", "orientation": "portrait", "tracks": ["cohost"] }))).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(runner.jobs().is_empty(), "nothing to composite yet");
    assert_eq!(get(&engine, &e.egress_id).await["status"], "starting");
    produce(&mut host, "video", "camera").await;
    produce(&mut cohost, "video", "camera").await;
    until("a part", || runner.jobs().len() == 1).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let job = &runner.jobs()[0];
    assert_eq!((job.target.clone(), media_lines(&job.sdp)), (EgressTarget::Composite { name: "composite-1.mkv".into(), width: 720, height: 1280, tiles: vec![(0, 0, 720, 1280)], live: None }, (1, 0)));
    assert_eq!(runner.jobs().len(), 1, "the host isn't asked for");

    // Stopped before any media: complete, with no file.
    engine.egress_stop("r", &e.egress_id).await.unwrap();
    runner.report(0, ProcessEvent::Saved(None));
    until("complete", || runner.written(&e.egress_id).manifest.lock().unwrap().contains("\"complete\"")).await;
    assert_eq!(get(&engine, &e.egress_id).await["files"], json!([]));
    assert!(runner.joins.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_ended_room_joins_its_parts() {
    let (engine, _media, runner) = setup();
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    produce(&mut host, "video", "camera").await;
    let e = engine.egress_start("r", request(json!({ "type": "composite" }))).await.unwrap();
    until("a part", || runner.jobs().len() == 1).await;
    host.ok("room.end", json!({})).await;
    until("finishing", || runner.state(0) == "finished").await;
    drop(host);
    tokio::time::sleep(Duration::from_millis(300)).await;
    runner.saved(0, 3_000);
    until("join asked", || runner.joins.lock().unwrap().len() == 1).await;
    let hook = runner.joins.lock().unwrap()[0].3.clone();
    hook(ProcessEvent::Saved(Some(SavedFile { bytes: 9, duration_ms: 3_000 })));
    let written = runner.written(&e.egress_id);
    until("complete", || written.manifest.lock().unwrap().contains("\"complete\"")).await;
    let manifest: Value = serde_json::from_str(&written.manifest.lock().unwrap()).unwrap();
    assert!(manifest.get("error").is_none(), "{manifest}");
    assert_eq!(manifest["files"][0]["bytes"], 9);
}

#[tokio::test]
async fn spotlight_and_screen_layouts_draw_the_main_video_big_at_the_top_layer() {
    let (engine, media, runner) = setup();
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut cohost = Client::connect(&engine);
    cohost.join("r", "cohost", "cohost").await;
    let guest_cam = produce(&mut cohost, "video", "camera").await;
    let host_cam = produce(&mut host, "video", "camera").await;
    assert!(engine.egress_start("r", request(json!({ "type": "composite", "layout": "solo" }))).await.is_err(), "unknown layouts are refused");

    // Spotlight: the first host big, drawn first; the guest in the strip beside.
    let spot = engine.egress_start("r", request(json!({ "type": "composite", "layout": "spotlight" }))).await.unwrap();
    until("a part", || runner.jobs().len() == 1).await;
    let job = runner.jobs()[0].clone();
    let EgressTarget::Composite { tiles, .. } = &job.target else { panic!("composite") };
    assert_eq!(tiles, &vec![(20, 94, 948, 532), (988, 284, 272, 152)]);
    assert_eq!(drawn(&job.sdp, &media.taps()), [host_cam.clone(), guest_cam.clone()]);
    while layer_of(&mut host, &host_cam).await != "r2" {}
    while layer_of(&mut cohost, &guest_cam).await != "r0" {}
    engine.egress_stop("r", &spot.egress_id).await.unwrap();

    // Presentation: the guest's screen big; the cameras in the strip, the presenter's first.
    let screen = produce(&mut cohost, "video", "screen").await;
    engine.egress_start("r", request(json!({ "type": "composite", "layout": "screen" }))).await.unwrap();
    until("the screen layout's part", || runner.jobs().len() == 2).await;
    let job = runner.jobs()[1].clone();
    let EgressTarget::Composite { tiles, .. } = &job.target else { panic!("composite") };
    assert_eq!(tiles, &vec![(20, 94, 948, 532), (988, 198, 272, 152), (988, 370, 272, 152)]);
    assert_eq!(drawn(&job.sdp, &media.taps()), [screen, guest_cam, host_cam]);
}

#[tokio::test]
async fn a_scene_composite_follows_the_hosts_scene_key() {
    let (engine, media, runner) = setup();
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut cohost = Client::connect(&engine);
    cohost.join("r", "cohost", "cohost").await;
    let host_cam = produce(&mut host, "video", "camera").await;
    let guest_cam = produce(&mut cohost, "video", "camera").await;
    engine.egress_start("r", request(json!({ "type": "composite", "layout": "scene" }))).await.unwrap();

    // No scene yet: a grid.
    until("a part", || runner.jobs().len() == 1).await;
    assert!(matches!(&runner.jobs()[0].target, EgressTarget::Composite { tiles, .. } if tiles == &vec![(20, 188, 610, 342), (650, 188, 610, 342)]));

    // The host spotlights the guest: a new part, the guest big, the host in the strip.
    let rev = host.ok("state.set", json!({ "key": "scene", "value": { "layout": "spotlight", "focus": "cohost" } })).await["rev"].clone();
    until("the spotlight part", || runner.jobs().len() == 2).await;
    assert_eq!(runner.state(0), "finished");
    let job = runner.jobs()[1].clone();
    assert!(matches!(&job.target, EgressTarget::Composite { tiles, .. } if tiles == &vec![(20, 94, 948, 532), (988, 284, 272, 152)]));
    assert_eq!(drawn(&job.sdp, &media.taps()), [guest_cam.clone(), host_cam.clone()]);

    // The same scene written again (compare-and-set on its revision): no restart.
    host.ok("state.set", json!({ "key": "scene", "value": { "layout": "spotlight", "focus": "cohost" }, "if_rev": rev })).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(runner.jobs().len(), 2, "unchanged picture, same part");

    // Garbage falls back to the grid rather than breaking the recording.
    host.ok("state.delete", json!({ "key": "scene" })).await;
    host.ok("state.set", json!({ "key": "scene", "value": { "layout": "solo" } })).await;
    until("back to a grid", || runner.jobs().len() == 3).await;
    assert!(matches!(&runner.jobs()[2].target, EgressTarget::Composite { tiles, .. } if tiles.len() == 2 && tiles[0] == (20, 188, 610, 342)));
}
