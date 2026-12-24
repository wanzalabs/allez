//! From a folder to the bucket, with real media (ffmpeg) and a real S3
//! server where there is one (`s3_tests`).

use super::*;
use crate::{outbox, pg};

fn folder(root: &Path, id: &str, status: &str, files: &serde_json::Value) -> PathBuf {
    let dir = root.join(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(OWNER_FILE), r#"{"project":"p_rec","room":"the lobby"}"#).unwrap();
    let kind = if files.to_string().contains("composite") { "composite" } else { "track" };
    let ended = (status == "complete").then_some(9_000);
    let mut egress = serde_json::json!({ "egress_id": id, "room_id": "the lobby", "type": kind, "status": status, "started_at": 1_000, "files": files });
    if let Some(ended) = ended {
        egress["ended_at"] = ended.into();
    }
    std::fs::write(dir.join("recording.json"), egress.to_string()).unwrap();
    dir
}

fn url(id: &str, name: &str) -> String {
    format!("/v0/rooms/the lobby/egress/{id}/files/{name}")
}

/// `secs` of a test picture, cut off as a kill would.
fn film(dir: &Path, name: &str, codec: &[&str], secs: u32) {
    let source = format!("testsrc=d={secs}:s=160x120:r=10");
    let ok = std::process::Command::new("ffmpeg").args(["-loglevel", "error", "-y", "-f", "lavfi", "-i", &source, "-c:v"]).args(codec).args(["-g", "10", "-cluster_time_limit", "200", "-f", "matroska", name]).current_dir(dir).status().unwrap().success();
    assert!(ok);
    let bytes = std::fs::read(dir.join(name)).unwrap();
    std::fs::write(dir.join(name), &bytes[..bytes.len() - 40]).unwrap();
}

fn reports(spool: &Path) -> Vec<Report> {
    outbox::waiting(spool).iter().flat_map(|f| serde_json::from_slice::<Vec<Report>>(&std::fs::read(f).unwrap()).unwrap()).collect()
}

fn outbox_to_nowhere(spool: PathBuf) -> Arc<Outbox<Report>> {
    let database = pg::config("URL", "postgres://me@127.0.0.1:1/none").unwrap();
    Arc::new(outbox::start(outbox::Destination { database, function: "f", spool, what: "recordings" }).unwrap())
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..600 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never: {what}");
}

#[tokio::test]
async fn finished_and_cut_off_recordings_are_stored() {
    let Some(bucket) = crate::s3::tests::real() else { return };
    let root = std::env::temp_dir().join(format!("allez-recordings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (egress, spool) = (root.join("egress"), root.join("spool"));
    let id = |n: u32| format!("eg_{}{n}", std::process::id());
    let vp8 = ["libvpx", "-deadline", "realtime"];
    let h264 = ["libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"];
    // 1: finished as it should.
    let one = folder(&egress, &id(1), "complete", &serde_json::json!([{ "url": url(&id(1), "camera-t1.webm"), "kind": "track", "user_id": "ann", "source": "camera", "duration_ms": 8_000, "bytes": 5 }, { "url": url(&id(1), "data.jsonl"), "kind": "data" }, { "url": url(&id(1), "gone.webm"), "kind": "track" }]));
    std::fs::write(one.join("camera-t1.webm"), "video").unwrap();
    std::fs::write(one.join("data.jsonl"), "{}\n").unwrap();
    // 2: cut off, one track done and one not.
    let two = folder(&egress, &id(2), "active", &serde_json::json!([{ "url": url(&id(2), "camera-t2.webm"), "kind": "track", "user_id": "bo", "source": "camera" }]));
    film(&two, "camera-t2.part.mkv", &vp8, 3);
    // 3: a composite cut off in its third part, which holds nothing yet.
    let three = folder(&egress, &id(3), "active", &serde_json::json!([{ "url": url(&id(3), "composite.mp4"), "kind": "mp4" }]));
    film(&three, "composite-1.mkv", &h264, 2);
    film(&three, "composite-2.mkv", &h264, 3);
    std::fs::write(three.join("composite-3.mkv"), "").unwrap();
    // 4: cut off before anything came.
    folder(&egress, &id(4), "starting", &serde_json::json!([]));
    // 5: a live stream's folder is left alone.
    std::fs::create_dir_all(egress.join("eg_hls")).unwrap();

    let mut runner = FfmpegRunner::new("ffmpeg".into(), egress.clone());
    runner.buckets = Buckets::new(Some(bucket.clone()));
    start(Store { runner, reports: Some(outbox_to_nowhere(spool.clone())) });
    until("all stored", || (1..=4).all(|n| !egress.join(id(n)).exists())).await;
    assert!(egress.join("eg_hls").exists());

    // The last word on each.
    let last = |n: u32| reports(&spool).into_iter().rfind(|r| r.id == id(n)).unwrap();
    let files = |r: &Report| r.files.iter().map(|f| (f.name.clone(), f.bytes.unwrap())).collect::<Vec<_>>();
    let first = last(1);
    assert_eq!((first.project.as_str(), first.room.as_str(), first.storage, first.error.clone(), first.ended_ms), ("p_rec", "the lobby", Storage::Stored, None, Some(9_000)));
    assert_eq!(files(&first), [("camera-t1.webm".to_owned(), 5), ("data.jsonl".to_owned(), 3)]);
    assert_eq!((first.files[0].user_id.as_deref(), first.files[0].source.as_deref(), first.files[0].duration_ms), (Some("ann"), Some("camera"), Some(8_000)));
    for (n, name, from, to) in [(2, "camera-t2.webm", 2_500, 3_100), (3, "composite.mp4", 4_500, 5_100)] {
        let r = last(n);
        assert_eq!((r.status, r.storage, r.error.as_deref()), (wire::EgressStatus::Complete, Storage::Stored, Some(salvage::CUT_OFF)));
        assert!(r.ended_ms.unwrap() > 1_000);
        assert_eq!(r.files.len(), 1);
        let length = r.files[0].duration_ms.unwrap();
        assert!(r.files[0].name == name && (from..=to).contains(&length), "{:?}", r.files);
        // What's in the bucket plays from start to end.
        let got = reqwest::get(bucket.link(&format!("p_rec/{}/{name}", id(n)), Duration::from_secs(60))).await.unwrap().bytes().await.unwrap();
        let back = root.join(name);
        std::fs::write(&back, &got).unwrap();
        let plays = i64::try_from(crate::compositor::length(Path::new("ffmpeg"), &back).await.unwrap()).unwrap();
        assert!((plays - length).abs() < 200, "{name}: {plays} of {length}");
    }
    let nothing = last(4);
    assert_eq!((nothing.storage, nothing.files.len(), nothing.error.as_deref()), (Storage::None, 0, Some(salvage::CUT_OFF)));
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test]
async fn what_cant_be_stored_yet_stays() {
    let root = std::env::temp_dir().join(format!("allez-recordings-off-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = folder(&root, "eg_1", "complete", &serde_json::json!([{ "url": url("eg_1", "camera-t1.webm"), "kind": "track" }]));
    std::fs::write(dir.join("camera-t1.webm"), "video").unwrap();
    // Port 1: nobody answers.
    let mut runner = FfmpegRunner::new("ffmpeg".into(), root.clone());
    runner.buckets = Buckets::new(Some(crate::s3::Bucket::new("http://127.0.0.1:1/b", "r", "k", "s").unwrap()));
    let store = Store { runner, reports: None };
    let (owner, place) = (read::<Owner>(&dir.join(OWNER_FILE)).unwrap(), store.runner.buckets.of("default").unwrap());
    assert_eq!(store.folders(), [dir.clone()]);
    let error = store.store(&dir, &owner, &place).await.unwrap_err();
    assert_eq!(why(&error, &place), "storage not reached: connect");
    assert_eq!(std::fs::read_to_string(dir.join("camera-t1.webm")).unwrap(), "video");
    assert_eq!(store.folders(), [dir.clone()]);
    // One being made isn't touched; nor is one whose last file is being finished.
    let status = |s: &str| folder(&root, "eg_1", s, &serde_json::json!([]));
    assert!(store.ready(&dir, false));
    std::fs::write(dir.join("camera-t2.part.mkv"), "").unwrap();
    assert!(!store.ready(&dir, false));
    std::fs::remove_file(dir.join("camera-t2.part.mkv")).unwrap();
    status("active");
    assert!(!store.ready(&dir, false) && store.ready(&dir, true));
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test]
async fn a_console_hears_how_each_output_goes() {
    let spool = std::env::temp_dir().join(format!("allez-recordings-spool-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&spool);
    let sink = Reports { out: outbox_to_nowhere(spool.clone()), buckets: Buckets::new(Some(crate::s3::Bucket::new("http://127.0.0.1:1/b", "r", "k", "s").unwrap())) };
    for kind in ["composite", "hls"] {
        let egress = serde_json::from_value(serde_json::json!({ "egress_id": format!("eg_{kind}"), "room_id": "lobby", "type": kind, "status": "active", "started_at": 5, "playback_url": "/hls/secret/index.m3u8" })).unwrap();
        sink.send(&ProjectId::new("p_ann"), "rs_1", wire::WebhookEvent { id: "ev".into(), r#type: wire::WebhookType::EgressStarted, created_at: 6, app: "p_ann".into(), data: wire::WebhookEventData::Egress(egress) });
    }
    until("both told", || reports(&spool).len() == 2).await;
    let all = reports(&spool);
    assert_eq!(all.iter().map(|r| (r.id.as_str(), r.session.as_deref(), r.storage)).collect::<Vec<_>>(), [("eg_composite", Some("rs_1"), Storage::Pending), ("eg_hls", Some("rs_1"), Storage::None)]);
    assert!(!serde_json::to_string(&all).unwrap().contains("secret"), "no playback address");
    std::fs::remove_dir_all(&spool).unwrap();
}

#[tokio::test]
async fn one_without_a_bucket_isnt_kept_forever() {
    let root = std::env::temp_dir().join(format!("allez-recordings-homeless-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (egress, spool) = (root.join("egress"), root.join("spool"));
    let dir = folder(&egress, "eg_1", "complete", &serde_json::json!([{ "url": url("eg_1", "camera-t1.webm"), "kind": "track" }]));
    std::fs::write(dir.join("camera-t1.webm"), "video").unwrap();
    let store = Store { runner: FfmpegRunner::new("ffmpeg".into(), egress), reports: Some(outbox_to_nowhere(spool.clone())) };
    let owner = read::<Owner>(&dir.join(OWNER_FILE)).unwrap();
    assert!(!store.homeless(&dir, &owner, HOMELESS) && dir.exists());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(store.homeless(&dir, &owner, Duration::from_millis(20)) && !dir.exists());
    until("told", || !reports(&spool).is_empty()).await;
    let last = reports(&spool).pop().unwrap();
    assert_eq!((last.status, last.storage, last.files.len()), (wire::EgressStatus::Failed, Storage::None, 0));
    assert!(last.error.unwrap().contains("no bucket"));
    std::fs::remove_dir_all(&root).unwrap();
}
