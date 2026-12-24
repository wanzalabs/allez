//! Composed restreams: an `rtmp` egress with a layout runs as
//! a composite feeding one long-lived pusher. Fake runner.

mod support;

use std::time::Duration;

use allez_engine::egress::{EgressTarget, ProcessEvent};
use serde_json::json;
use support::composite::{get, produce, request, setup, until};
use support::Client;

const URL: &str = "rtmp://ingest.example/app/secret-key";

#[tokio::test]
async fn a_layout_makes_rtmp_a_composite_feeding_one_pusher_that_outlives_switches() {
    let (engine, _media, runner) = setup();
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut cohost = Client::connect(&engine);
    cohost.join("r", "cohost", "cohost").await;
    produce(&mut host, "video", "camera").await;
    produce(&mut cohost, "video", "camera").await;
    assert!(engine.egress_start("r", request(json!({ "type": "hls", "layout": "grid" }))).await.is_err(), "layouts are for composite and rtmp");

    // Without a layout: as before, the first host's camera.
    let plain = engine.egress_start("r", request(json!({ "type": "rtmp", "rtmp_url": URL }))).await.unwrap();
    until("the plain restream", || runner.jobs().len() == 1).await;
    assert!(matches!(&runner.jobs()[0].target, EgressTarget::Rtmp(u) if u == URL));
    engine.egress_stop("r", &plain.egress_id).await.unwrap();

    // With one: the pusher first, then a part sending to its port; reported as rtmp, with no files.
    let e = engine.egress_start("r", request(json!({ "type": "rtmp", "rtmp_url": URL, "layout": "scene", "orientation": "portrait" }))).await.unwrap();
    assert_eq!(serde_json::to_value(e.r#type).unwrap(), "rtmp");
    until("pusher and part", || runner.jobs().len() == 3).await;
    let jobs = runner.jobs();
    let EgressTarget::Push { port, url } = &jobs[1].target else { panic!("the pusher first: {:?}", jobs[1].target) };
    assert_eq!(url, URL);
    assert!(!format!("{:?}", jobs[1].target).contains("secret-key"), "the key never prints");
    let EgressTarget::Composite { live, width, height, .. } = &jobs[2].target else { panic!("then the part") };
    assert_eq!((*live, *width, *height), (Some(*port), 720, 1280));
    assert_eq!(get(&engine, &e.egress_id).await["status"], "active");

    // A scene switch: the part dies at once (no two writers), a new part
    // goes to the same port, and the pusher keeps running.
    host.ok("state.set", json!({ "key": "scene", "value": { "layout": "spotlight", "focus": "cohost" } })).await;
    until("a new part", || runner.jobs().len() == 4).await;
    assert_eq!(runner.state(2), "dropped", "the old part is killed, not left finishing");
    assert_eq!(runner.state(1), "running", "the pusher stays");
    assert!(matches!(&runner.jobs()[3].target, EgressTarget::Composite { live: Some(p), .. } if p == port));

    // The pusher dies (the ingest dropped it): the next command brings one back.
    runner.report(1, ProcessEvent::Exited { code: Some(1), detail: "connection reset".into() });
    host.ok("state.set", json!({ "key": "note", "value": 1 })).await;
    until("a new pusher", || runner.jobs().len() == 5).await;
    assert!(matches!(&runner.jobs()[4].target, EgressTarget::Push { port: p, .. } if p == port));

    // Stop: the part dies, the pusher finishes, complete with nothing to join.
    engine.egress_stop("r", &e.egress_id).await.unwrap();
    assert_eq!((runner.state(3), runner.state(4)), ("dropped", "finished"));
    let done = get(&engine, &e.egress_id).await;
    assert_eq!((done["status"].clone(), done["files"].clone()), (json!("complete"), json!([])));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(runner.joins.lock().unwrap().is_empty());
}
