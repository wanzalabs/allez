//! What people write by hand (Server API requests, a room's policy) against
//! the protocol's own schema (`protocol/schema/v0`): names it doesn't have and values out
//! of its ranges are refused, saying which and why. Reading JSON into the
//! generated types drops unknown names and knows no ranges, so a misspelled
//! limit would simply not be there.
//!
//! Types and enums are left to those types, whose errors are clear. An error
//! never quotes text it refuses: that may be a stream key, and it's logged.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use anyhow::{bail, Result};
use serde_json::{Map, Value};

static SCHEMAS: LazyLock<[(&str, Value); 3]> = LazyLock::new(|| {
    let read = |text| serde_json::from_str(text).expect("the protocol's schemas are JSON");
    [
        ("room.schema.json", read(include_str!("../../../../protocol/schema/v0/room.schema.json"))),
        ("common.schema.json", read(include_str!("../../../../protocol/schema/v0/common.schema.json"))),
        ("server_api.schema.json", read(include_str!("../../../../protocol/schema/v0/server_api.schema.json"))),
    ]
});

/// `given` as the definition `name` of the schema `file`.
pub fn check(given: &Value, file: &'static str, name: &str) -> Result<()> {
    let (file, schema) = resolve(file, &format!("#/definitions/{name}"));
    value(given, schema, file, "")
}

/// Where a `$ref` in `file` leads.
fn resolve(file: &'static str, to: &str) -> (&'static str, &'static Value) {
    let (other, path) = to.split_once('#').unwrap_or((to, ""));
    let wanted = if other.is_empty() { file } else { other };
    SCHEMAS.iter().find(|(f, _)| *f == wanted).and_then(|(f, s)| Some((*f, s.pointer(path)?))).unwrap_or((file, &Value::Null))
}

fn value(given: &Value, schema: &'static Value, file: &'static str, at: &str) -> Result<()> {
    if let Some(to) = schema["$ref"].as_str() {
        // People's and rooms' ids are the app's own: tokens may carry any
        // (`auth0|1`), so the schema's pattern for them isn't a rule here.
        if to.ends_with("#/definitions/Id") {
            return Ok(());
        }
        let (file, schema) = resolve(file, to);
        return value(given, schema, file, at);
    }
    match given {
        Value::Object(fields) => object(fields, schema, file, at),
        Value::Array(items) => {
            if let Some(max) = schema["maxItems"].as_u64().filter(|m| items.len() as u64 > *m) {
                bail!("{at}: {} items, at most {max}", items.len());
            }
            items.iter().enumerate().try_for_each(|(i, item)| value(item, &schema["items"], file, &format!("{at}[{i}]")))
        }
        Value::Number(n) => {
            let beyond = |limit: &str, wrong: fn(f64, f64) -> bool| schema.get(limit).filter(|l| n.as_f64().zip(l.as_f64()).is_some_and(|(n, l)| wrong(n, l)));
            if let Some(min) = beyond("minimum", |n, l| n < l) {
                bail!("{at}: {n} is less than {min}");
            }
            if let Some(max) = beyond("maximum", |n, l| n > l) {
                bail!("{at}: {n} is more than {max}");
            }
            Ok(())
        }
        Value::String(s) => text(s, schema, at),
        Value::Null | Value::Bool(_) => Ok(()),
    }
}

fn object(fields: &Map<String, Value>, schema: &'static Value, file: &'static str, at: &str) -> Result<()> {
    // Whatever the app likes: a sample's payload, a state value.
    if schema.get("properties").or(schema.get("additionalProperties")).is_none() {
        return Ok(());
    }
    let known = schema["properties"].as_object();
    let others = &schema["additionalProperties"];
    for (name, v) in fields {
        let short: String = name.chars().take(LONGEST).collect();
        let path = if at.is_empty() { short } else { format!("{at}.{short}") };
        if let Some(schema) = known.and_then(|k| k.get(name)) {
            value(v, schema, file, &path)?;
        } else if others == &Value::Bool(false) {
            let near = known.into_iter().flat_map(Map::keys).filter(|_| name.len() <= LONGEST).map(|k| (distance(k, name), k)).min().filter(|(d, _)| *d <= 2);
            match near {
                Some((_, k)) => bail!("{path} is not a known field (did you mean {k}?)"),
                None => bail!("{path} is not a known field"),
            }
        } else {
            if let Some(to) = schema["propertyNames"]["$ref"].as_str() {
                text(name, resolve(file, to).1, &path)?;
            }
            value(v, others, file, &path)?;
        }
    }
    Ok(())
}

/// How much of a name an error repeats.
const LONGEST: usize = 64;

fn text(s: &str, schema: &'static Value, at: &str) -> Result<()> {
    if let Some(max) = schema["maxLength"].as_u64().filter(|m| s.chars().count() as u64 > *m) {
        bail!("{at}: longer than {max} characters");
    }
    if let Some(pattern) = schema["pattern"].as_str() {
        if !matches(pattern, s)? {
            bail!("{at} doesn't match {pattern}");
        }
    }
    Ok(())
}

/// The schemas' patterns, compiled once.
fn matches(pattern: &'static str, s: &str) -> Result<bool> {
    static COMPILED: LazyLock<Mutex<HashMap<&'static str, regex::Regex>>> = LazyLock::new(Mutex::default);
    if let Some(r) = COMPILED.lock().unwrap_or_else(PoisonError::into_inner).get(pattern) {
        return Ok(r.is_match(s));
    }
    let r = regex::Regex::new(pattern)?;
    let is = r.is_match(s);
    COMPILED.lock().unwrap_or_else(PoisonError::into_inner).insert(pattern, r);
    Ok(is)
}

/// How many letters to add, drop or change to get from `a` to `b`.
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.chars().count()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.chars().enumerate() {
            let change = corner + usize::from(x != y);
            corner = row[j + 1];
            row[j + 1] = change.min(corner + 1).min(row[j] + 1);
        }
    }
    row[row.len() - 1]
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn policy(v: &Value) -> Result<(), String> {
        check(v, "room.schema.json", "RoomPolicy").map_err(|e| e.to_string())
    }

    #[test]
    fn the_schemas_are_read_through_their_references() {
        for (name, file) in [("RoomPolicy", "room.schema.json"), ("CreateRoomRequest", "server_api.schema.json")] {
            assert_eq!(resolve(file, &format!("#/definitions/{name}")).1["additionalProperties"], false, "{name}");
        }
        assert_eq!(resolve("room.schema.json", "common.schema.json#/definitions/Orientation").0, "common.schema.json");
    }

    #[test]
    fn misspelled_names_are_refused_with_the_likely_one() {
        assert_eq!(policy(&json!({ "max_participant": 50 })).unwrap_err(), "max_participant is not a known field (did you mean max_participants?)");
        assert_eq!(policy(&json!({ "empty_timeout_s": 2 })).unwrap_err(), "empty_timeout_s is not a known field (did you mean empty_timeout_ms?)");
        assert_eq!(policy(&json!({ "colour": 2 })).unwrap_err(), "colour is not a known field");
        assert_eq!(policy(&json!({ "recording": { "auto": true, "whoo": "hosts" } })).unwrap_err(), "recording.whoo is not a known field (did you mean who?)");
        let e = policy(&json!({ "data_tracks": { "hr": { "recrod": true } } })).unwrap_err();
        assert!(e.starts_with("data_tracks.hr.recrod is not a known field"), "{e}");
    }

    #[test]
    fn values_out_of_range_are_refused_with_the_limit() {
        for (given, says) in [
            (json!({ "max_participants": 0 }), "max_participants: 0 is less than 1"),
            (json!({ "max_participants": 10_000_000 }), "max_participants: 10000000 is more than 100000"),
            (json!({ "max_cohosts": 1000 }), "max_cohosts: 1000 is more than 50"),
            (json!({ "invite_timeout_ms": 1 }), "invite_timeout_ms: 1 is less than 5000"),
            (json!({ "chat_history": 501 }), "chat_history: 501 is more than 500"),
            (json!({ "data_tracks": { "hr": { "rate_in_hz": 0 } } }), "data_tracks.hr.rate_in_hz: 0 is less than 0.01"),
            (json!({ "data_tracks": { "hr": { "max_bytes": 5000 } } }), "data_tracks.hr.max_bytes: 5000 is more than 4096"),
            (json!({ "data_tracks": { "hr": { "aggregate": ["min:a", "min:a", "min:a", "min:a", "min:a", "min:a", "min:a", "min:a", "min:a"] } } }), "data_tracks.hr.aggregate: 9 items, at most 8"),
            (json!({ "data_tracks": { "hr": { "aggregate": ["min:A"] } } }), "data_tracks.hr.aggregate[0] doesn't match"),
            (json!({ "data_tracks": { "BAD": {} } }), "data_tracks.BAD doesn't match ^[a-z0-9_]{1,32}$"),
        ] {
            let e = policy(&given).unwrap_err();
            assert!(e.starts_with(says), "{e}");
        }
    }

    #[test]
    fn requests_are_checked_but_ids_and_payloads_are_the_apps_own() {
        let request = |name: &str, v: Value| check(&v, "server_api.schema.json", name).map_err(|e| e.to_string());
        for (name, good) in [
            ("EgressStartRequest", json!({ "type": "track", "tracks": ["auth0|1", "a+b@example.com"], "include_data": true })),
            ("CreateRoomRequest", json!({ "room_id": "a/b#1" })),
            ("DataPublishRequest", json!({ "samples": [{ "ts": 0, "payload": { "Any Name": { "minimum": -1 } } }] })),
            ("StatePatchRequest", json!({ "set": { "pinned": { "Any Name": [null, -1] }, "off": null }, "delete": ["old_1"] })),
            ("KickRequest", json!({ "reason": null, "ban_ms": 604_800_000 })),
        ] {
            assert_eq!(request(name, good.clone()), Ok(()), "{good}");
        }
        assert_eq!(request("StatePatchRequest", json!({ "set": { "Pinned": 1 } })).unwrap_err(), "set.Pinned doesn't match ^[a-z0-9_]{1,32}$");
        assert_eq!(request("KickRequest", json!({ "ban_ms": 604_800_001 })).unwrap_err(), "ban_ms: 604800001 is more than 604800000");
        assert_eq!(request("DataPublishRequest", json!({ "samples": [{ "payload": {} }, { "payload": {}, "tss": 5 }] })).unwrap_err(), "samples[1].tss is not a known field (did you mean ts?)");
    }

    #[test]
    fn a_stream_key_isnt_repeated_and_a_long_name_is_cut() {
        let start = |v: Value| check(&v, "server_api.schema.json", "EgressStartRequest").unwrap_err().to_string();
        assert_eq!(start(json!({ "type": "rtmp", "rtmp_url": "http://live.example/app/SECRET" })), "rtmp_url doesn't match ^rtmps?://");
        assert_eq!(start(json!({ "type": "rtmp", "rtmpurl": "rtmp://live.example/app/SECRET" })), "rtmpurl is not a known field (did you mean rtmp_url?)");
        assert_eq!(start(json!({ "x".repeat(1_000_000): 1 })), format!("{} is not a known field", "x".repeat(64)));
    }

    #[test]
    fn the_edges_and_everything_real_are_fine() {
        for good in [
            json!({}),
            json!({ "max_cohosts": null, "max_participants": 1 }),
            json!({ "max_participants": 100_000, "max_cohosts": 0, "invite_timeout_ms": 5000, "chat_history": 500, "empty_timeout_ms": 0, "cohost_mode": "open", "auto_create": false }),
            json!({ "recording": { "auto": true, "who": "hosts", "layout": "scene", "orientation": "portrait", "include_data": true } }),
            json!({ "data_tracks": { "gps_1": { "delivery": "latest", "rate_in_hz": 0.01, "rate_out_hz": 60, "fanout": "role:host", "record": true, "max_bytes": 4096, "aggregate": ["latest", "topN:bpm:10"],
                "schema": { "type": "object", "properties": { "Any Name": { "type": "integer", "minimum": 0 } }, "additionalProperties": false } } } }),
        ] {
            assert_eq!(policy(&good), Ok(()), "{good}");
        }
    }
}
