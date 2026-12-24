//! Against AWS's published example, and a real S3 server where there is one:
//! `ALLEZ_TEST_STORAGE_URL`, `…_KEY_ID` and `…_SECRET`.

use super::*;

/// The real one, or `None`: these tests say so and pass.
pub fn real() -> Option<Bucket> {
    let var = |name: &str| std::env::var(format!("ALLEZ_TEST_STORAGE_{name}")).ok();
    let Some(url) = var("URL") else {
        eprintln!("skipped: no ALLEZ_TEST_STORAGE_URL");
        return None;
    };
    Some(Bucket::new(&url, "us-east-1", &var("KEY_ID").unwrap(), &var("SECRET").unwrap()).unwrap())
}

#[test]
fn a_link_is_signed_as_amazon_says() {
    // docs.aws.amazon.com/AmazonS3/latest/API/sigv4-query-string-auth.html
    let bucket = Bucket::new("https://examplebucket.s3.amazonaws.com", "us-east-1", "AKIAIOSFODNN7EXAMPLE", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY").unwrap();
    let link = bucket.link_at("test.txt", Duration::from_secs(86_400), 1_369_353_600);
    assert!(link.starts_with("https://examplebucket.s3.amazonaws.com/test.txt?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request&X-Amz-Date=20130524T000000Z&"), "{link}");
    assert!(link.ends_with("&X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"), "{link}");
    assert!(!format!("{bucket:?}").contains("wJalr"), "the secret stays out of logs");
}

#[test]
fn settings_and_words_are_checked() {
    for bad in ["bucket", "ftp://x/b", "https://user:pass@x/b", "https://x/b?a=1"] {
        assert!(Bucket::new(bad, "r", "k", "s").is_err(), "{bad}");
    }
    assert_eq!(stamp(1_798_249_527), "20261226T014527Z");
    let odd = "Fri & Sat/ünï 100% ✓";
    assert_eq!(decode(&encode(odd, false)), odd);
    assert_eq!(encode("p_1/eg_2/a b.webm", true), "p_1/eg_2/a%20b.webm");
    assert_eq!(tag("<R><Code>NoSuchKey</Code></R>", "Code").as_deref(), Some("NoSuchKey"));
}

#[tokio::test]
async fn files_come_back_as_they_went() {
    let Some(bucket) = real() else { return };
    // Small parts, the smallest S3 allows: three of them, the last one short.
    let bucket = bucket.with_part(5 * 1024 * 1024);
    let dir = std::env::temp_dir().join(format!("allez-s3-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut n: u32 = 7;
    let mut bytes = |len: usize| -> Vec<u8> {
        (0..len)
            .map(|_| {
                n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                n.to_be_bytes()[1]
            })
            .collect()
    };
    let room = "Fri & Sat/ünï 100%";
    // One that's exactly two parts too, and an empty one.
    for (name, len) in [("small one.webm", 1_000), ("big.mp4", 11 * 1024 * 1024 + 3), ("even.mp4", 10 * 1024 * 1024), ("empty.jsonl", 0)] {
        let (file, sent) = (dir.join(name), bytes(len));
        std::fs::write(&file, &sent).unwrap();
        let key = format!("p_test/eg_{}/{name}", std::process::id());
        bucket.put(&key, &file, "video/webm", room).await.unwrap();
        assert_eq!(bucket.room_of(&key).await.unwrap().as_deref(), Some(room));
        let got = reqwest::get(bucket.link(&key, Duration::from_secs(60))).await.unwrap();
        assert_eq!((got.status().as_u16(), got.headers()["content-type"].to_str().unwrap()), (200, "video/webm"));
        assert!(got.bytes().await.unwrap() == sent, "{name}");
        // The link is for that object only.
        let other = bucket.link(&key, Duration::from_secs(60)).replace("p_test", "p_other");
        assert_eq!(reqwest::get(other).await.unwrap().status().as_u16(), 403);
    }
    assert_eq!(bucket.room_of("p_test/none").await.unwrap(), None);
    // A wrong key is said at once, not tried again and again.
    let wrong = Bucket { secret: "wrong".into(), ..bucket };
    let begun = std::time::Instant::now();
    let error = wrong.put("p_test/x", &dir.join("small one.webm"), "video/webm", "r").await.unwrap_err().to_string();
    assert!(error.contains("403") && error.contains("SignatureDoesNotMatch"), "{error}");
    assert!(begun.elapsed() < Duration::from_secs(2));
    std::fs::remove_dir_all(&dir).unwrap();
}
