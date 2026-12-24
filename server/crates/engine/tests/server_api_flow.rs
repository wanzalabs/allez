//! Rooms over the Server API: the server reads a room,
//! removes anyone (the host too), and ends it, acting as itself.

mod support;

use allez_engine::EngineError;
use serde_json::json;
use support::{engine, fast_config, token, Client};

#[tokio::test]
async fn reads_a_live_room() {
    let engine = engine(fast_config());
    assert!(matches!(engine.room_info("r").await, Err(EngineError::NotFound(_))), "not live");
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let camera = host.publish_camera().await;
    Client::connect(&engine).join("r", "co", "cohost").await;
    Client::connect(&engine).join("r", "v1", "audience").await;
    Client::connect(&engine).join("r", "v2", "audience").await;

    let info = serde_json::to_value(engine.room_info("r").await.unwrap()).unwrap();
    assert_eq!((info["room"]["id"].clone(), info["room"]["status"].clone()), (json!("r"), json!("live")));
    assert!(info["room"]["started_at"].as_i64().is_some() && info["room"]["policy"].is_object());
    assert_eq!(info["counts"], json!({ "viewers": 2, "cohosts": 1 }));
    assert_eq!(info["tracks"][0]["track_id"], camera);
    assert_eq!(info["egress"], json!([]));
}

#[tokio::test]
async fn removes_anyone_the_host_too_and_bans() {
    let engine = engine(fast_config());
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;

    engine.room_kick("r", "viewer", Some("spam".into()), Some(60_000)).await.unwrap();
    assert_eq!(viewer.closed().await, 4003);
    assert_eq!(viewer.event("room.kicked").await["reason"], "spam");
    assert_eq!(host.event("participant.left").await["reason"], "kicked");
    let (kind, reply) = Client::connect(&engine).join_with(token("r", "viewer", "audience"), "d-viewer", None).await;
    assert_eq!((kind.as_str(), reply["reason"].as_str()), ("error", Some("banned")));

    assert!(matches!(engine.room_kick("r", "nobody", None, None).await, Err(EngineError::Domain(allez_domain::DomainError::NotInRoom(_)))));
    engine.room_kick("r", "host", None, None).await.unwrap();
    assert_eq!(host.closed().await, 4003, "the server may remove the host");
}

#[tokio::test]
async fn ends_a_room_for_everyone() {
    let engine = engine(fast_config());
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    engine.room_end("r").await.unwrap();
    for c in [&mut host, &mut viewer] {
        assert_eq!(c.closed().await, 4010);
        assert_eq!(c.event("room.ended").await["reason"], "api");
    }
    assert!(engine.room_end("missing").await.is_err());
}

#[tokio::test]
async fn the_server_writes_state_all_or_nothing() {
    let engine = engine(fast_config());
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    engine.room_state_patch("r", vec![("agenda".into(), json!({ "step": 1 })), ("title".into(), json!("Live"))], vec![]).await.unwrap();
    let mut changed = [viewer.event("state.changed").await, viewer.event("state.changed").await];
    changed.sort_by_key(|c| c["key"].as_str().unwrap().to_owned());
    assert_eq!((changed[0]["key"].clone(), changed[0]["value"].clone(), changed[0]["by"].clone()), (json!("agenda"), json!({ "step": 1 }), json!("server")));
    assert_eq!(changed[1]["value"], "Live");

    // Over the limits: nothing changes.
    let big = "x".repeat(9 * 1024);
    let too_big = engine.room_state_patch("r", vec![("title".into(), json!("New")), ("notes".into(), json!(big))], vec![]).await;
    assert!(matches!(too_big, Err(EngineError::Domain(allez_domain::DomainError::StateTooLarge))));
    assert!(matches!(engine.room_state_patch("r", vec![("Bad-Key".into(), json!(1))], vec![]).await, Err(EngineError::BadRequest(_))));
    // A delete (missing keys ignored) and a set together.
    let null = engine.room_state_patch("r", vec![("title".into(), json!("New")), ("agenda".into(), json!(null))], vec![]).await;
    assert!(matches!(null, Err(EngineError::BadRequest(m)) if m.contains("agenda") && m.contains("delete")), "and nothing of that patch happened");
    engine.room_state_patch("r", vec![("title".into(), json!("Ended"))], vec!["agenda".into(), "missing".into()]).await.unwrap();
    let deleted = viewer.event("state.changed").await;
    assert_eq!((deleted["key"].clone(), deleted["value"].clone()), (json!("agenda"), json!(null)));
    assert_eq!(viewer.event("state.changed").await["value"], "Ended", "the oversized patch never applied");

    // A late joiner sees the server as the writer.
    let mut late = Client::connect(&engine);
    let joined = late.join("r", "late", "audience").await;
    assert_eq!(joined["snapshot"]["state"]["title"]["by"], "server");
}

#[tokio::test]
async fn the_server_publishes_data_as_its_own_sender() {
    use base64::Engine as _;
    let mut config = fast_config();
    config.policy.data = allez_domain::DataPolicy::new(vec![allez_domain::DataTopic {
        name: "score".into(),
        delivery: allez_domain::Delivery::Every,
        rate_in_millihz: 1_000,
        rate_out_millihz: 0,
        fanout: allez_domain::Fanout::All,
        max_bytes: 64,
        aggregates: vec![],
        schema: None,
        record: false,
    }]);
    let engine = engine(config);
    let mut viewer = Client::connect(&engine);
    viewer.join("r", "viewer", "audience").await;
    viewer.ok("data.subscribe", json!({ "topic": "score" })).await;

    // Over the topic's rate (1/s) on purpose: the server isn't limited.
    let sent = engine.room_data("r", "score", vec![(None, json!({ "home": 1 })), (Some(5), json!({ "home": 2 }))]).await.unwrap();
    assert_eq!(sent, 2);
    let mut owners = vec![];
    while owners.len() < 2 {
        let batch = viewer.event("data.batch").await;
        let bytes = base64::engine::general_purpose::STANDARD.decode(batch["frame"].as_str().unwrap()).unwrap();
        let v: ciborium::Value = ciborium::from_reader(bytes.as_slice()).unwrap();
        let ciborium::Value::Array(items) = v else { panic!("batch") };
        let ciborium::Value::Array(rows) = &items[4] else { panic!("rows") };
        for row in rows {
            let ciborium::Value::Array(f) = row else { panic!("row") };
            owners.push(u16::try_from(f[0].as_integer().unwrap()).unwrap());
        }
    }
    assert_eq!(owners, [allez_domain::SERVER_IDX; 2]);

    assert!(matches!(engine.room_data("r", "nope", vec![(None, json!({}))]).await, Err(EngineError::NotFound(_) | EngineError::BadRequest(_))));
    let huge = engine.room_data("r", "score", vec![(None, json!({ "text": "y".repeat(100) }))]).await;
    assert!(matches!(huge, Err(EngineError::BadRequest(_))), "the topic's size limit applies");
}

#[tokio::test]
async fn a_created_room_has_its_own_policy() {
    let engine = engine(fast_config());
    let mut policy = engine.default_policy(&allez_domain::ProjectId::default_project());
    policy.limits.max_participants = 2;
    let created = serde_json::to_value(engine.room_create("r", policy.clone()).await.unwrap()).unwrap();
    assert_eq!((created["room"]["status"].clone(), created["room"]["policy"]["max_participants"].clone()), (json!("live"), json!(2)));
    assert!(matches!(engine.room_create("r", policy).await, Err(EngineError::Conflict(_))), "already live");

    let joined = Client::connect(&engine).join("r", "host", "host").await;
    assert_eq!(joined["room"]["policy"]["max_participants"], 2, "the join reports the room's own policy");
    Client::connect(&engine).join("r", "v1", "audience").await;
    let (kind, reply) = Client::connect(&engine).join_with(token("r", "v2", "audience"), "d-v2", None).await;
    assert_eq!((kind.as_str(), reply["code"].as_str()), ("error", Some("room_full")));
}

#[tokio::test]
async fn without_auto_create_only_created_rooms_can_be_joined() {
    let mut config = fast_config();
    config.auto_create = false;
    let engine = engine(config);
    let (kind, reply) = Client::connect(&engine).join_with(token("r", "host", "host"), "d-host", None).await;
    assert_eq!((kind.as_str(), reply["code"].as_str()), ("error", Some("not_found")));

    let mut policy = engine.default_policy(&allez_domain::ProjectId::default_project());
    policy.empty_timeout_ms = Some(150);
    engine.room_create("r", policy).await.unwrap();
    let mut host = Client::connect(&engine);
    host.join("r", "host", "host").await;
    engine.room_end("r").await.unwrap();
    assert_eq!(host.closed().await, 4010);
    engine.room_create("r", engine.default_policy(&allez_domain::ProjectId::default_project())).await.expect("an ended room may be created again");

    // A created room that stays empty closes after its own timeout.
    let mut quick = engine.default_policy(&allez_domain::ProjectId::default_project());
    quick.empty_timeout_ms = Some(150);
    engine.room_create("q", quick).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    assert!(matches!(engine.room_info("q").await, Err(EngineError::NotFound(_))));
}
