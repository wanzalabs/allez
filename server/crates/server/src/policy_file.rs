//! Room policies (`RoomPolicy` in the room schema) into the domain's:
//! `ALLEZ_POLICY` (every room's default) and `POST /v0/rooms` (one
//! room's own). Fields the server doesn't enforce yet are refused, not
//! ignored, and so are unknown names and values out of range (`settings`).

use anyhow::{bail, Context, Result};
use allez_domain as dom;
use allez_protocol as wire;

use crate::settings;

/// Default payload limit when a topic declares none.
const DEFAULT_MAX_BYTES: usize = 512;

/// Read a policy file.
pub fn read(path: &str) -> Result<wire::RoomPolicy> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
    parse(&text).with_context(|| format!("policy {path}"))
}

/// A `RoomPolicy` someone wrote, checked.
pub fn parse(json: &str) -> Result<wire::RoomPolicy> {
    let given: serde_json::Value = serde_json::from_str(json).context("not JSON")?;
    settings::check(&given, "room.schema.json", "RoomPolicy")?;
    serde_json::from_value(given).context("not a room policy")
}

/// `p` over `base`: the fields `p` sets replace `base`'s.
pub fn room_policy(p: &wire::RoomPolicy, base: &dom::Policy) -> Result<dom::Policy> {
    let unsupported: Vec<&str> = [
        ("auto_accept_cohost", p.auto_accept_cohost.is_some()),
        ("presence_full_limit", p.presence_full_limit.is_some()),
        ("chat_store", p.chat_store == Some(false)),
        ("single_session", p.single_session == Some(false)),
        ("state_schema", p.state_schema.is_some()),
    ]
    .into_iter()
    .filter_map(|(name, set)| set.then_some(name))
    .collect();
    if !unsupported.is_empty() {
        bail!("not supported yet: {}", unsupported.join(", "));
    }
    let n = |v: i64, what: &str| usize::try_from(v).with_context(|| format!("{what}: {v}"));
    let mut out = base.clone();
    if let Some(v) = p.max_participants {
        out.limits.max_participants = n(v, "max_participants")?;
    }
    if let Some(v) = p.max_cohosts {
        out.cohost.max_cohosts = n(v, "max_cohosts")?;
        out.limits.max_publishers = out.cohost.max_cohosts + 1;
    }
    if let Some(mode) = p.cohost_mode {
        out.cohost.mode = match mode {
            wire::CohostMode::Closed => dom::CohostMode::Closed,
            wire::CohostMode::InviteOnly => dom::CohostMode::InviteOnly,
            wire::CohostMode::RequestApprove => dom::CohostMode::RequestApprove,
            wire::CohostMode::Open => dom::CohostMode::Open,
        };
    }
    if let Some(v) = p.invite_timeout_ms {
        out.cohost.invite_timeout_ms = u64::try_from(v).context("invite_timeout_ms")?;
    }
    if let Some(v) = p.chat_history {
        out.chat.tail = n(v, "chat_history")?;
        out.chat.keep = out.chat.keep.max(out.chat.tail);
    }
    if let Some(v) = p.empty_timeout_ms {
        out.empty_timeout_ms = Some(u64::try_from(v).context("empty_timeout_ms")?);
    }
    if let Some(r) = &p.recording {
        out.recording = recording(r, base.recording.as_ref())?;
    }
    if let Some(decls) = &p.data_tracks {
        let mut topics = vec![];
        for (name, decl) in decls {
            topics.push(topic(name, decl).with_context(|| format!("data topic {name}"))?);
        }
        out.data = dom::DataPolicy::new(topics);
    }
    Ok(out)
}

fn recording(r: &wire::RecordingPolicy, base: Option<&dom::RecordingPolicy>) -> Result<Option<dom::RecordingPolicy>> {
    if r.auto == Some(false) {
        return Ok(None);
    }
    let mut out = match (r.auto, base) {
        (_, Some(base)) => base.clone(),
        (Some(_), None) => dom::RecordingPolicy::default(),
        (None, None) => bail!("recording needs auto: true (or start one over the Server API)"),
    };
    if let Some(who) = r.who {
        out.who = match who {
            wire::RecordingWho::Everyone => dom::Recorded::Everyone,
            wire::RecordingWho::Hosts => dom::Recorded::Hosts,
        };
    }
    if let Some(name) = &r.layout {
        if allez_engine::layout::Layout::parse(name, None).is_none() {
            bail!("recording layouts: grid, spotlight, screen, scene (follow the room's scene)");
        }
        out.layout = Some(name.clone());
    }
    if let Some(o) = r.orientation {
        out.orientation = Some(match o {
            wire::Orientation::Portrait => dom::Orientation::Portrait,
            wire::Orientation::Landscape => dom::Orientation::Landscape,
        });
    }
    out.include_data = r.include_data.unwrap_or(out.include_data);
    Ok(Some(out))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn millihz(hz: f64) -> u32 {
    (hz * 1000.0).round().clamp(0.0, f64::from(u32::MAX)) as u32
}

fn topic(name: &str, d: &wire::DataTopicDecl) -> Result<dom::DataTopic> {
    let Some(fanout) = dom::Fanout::parse(&d.fanout) else { bail!("fanout {} (all, host, role:<role>, none)", d.fanout) };
    let delivery = match d.delivery {
        wire::DataDelivery::Latest => dom::Delivery::Latest,
        wire::DataDelivery::Every => dom::Delivery::Every,
        wire::DataDelivery::Event => dom::Delivery::Event,
    };
    let max_bytes = match d.max_bytes {
        Some(n) => usize::try_from(n).context("max_bytes")?,
        None => DEFAULT_MAX_BYTES,
    };
    let mut aggregates = vec![];
    for a in d.aggregate.iter().flatten() {
        match dom::Aggregate::parse(a) {
            Some(agg) => aggregates.push(agg),
            None if a == "latest" => {}
            None => bail!("aggregate {a}"),
        }
    }
    if !aggregates.is_empty() && delivery != dom::Delivery::Latest {
        tracing::warn!(topic = name, "aggregates apply to latest topics only; ignored");
        aggregates.clear();
    }
    let schema = payload_schema(&serde_json::to_value(&d.schema)?).context("schema")?;
    Ok(dom::DataTopic { name: name.to_owned(), delivery, rate_in_millihz: millihz(d.rate_in_hz), rate_out_millihz: millihz(d.rate_out_hz.unwrap_or(0.0)), fanout, max_bytes, aggregates, schema, record: d.record.unwrap_or(false) })
}

/// Refuse JSON Schema words that wouldn't be enforced; notes are fine.
fn only(schema: &serde_json::Map<String, serde_json::Value>, enforced: &[&str]) -> Result<()> {
    const NOTES: [&str; 7] = ["$schema", "$id", "$comment", "title", "description", "examples", "default"];
    match schema.keys().find(|k| !enforced.contains(&k.as_str()) && !NOTES.contains(&k.as_str())) {
        Some(word) => bail!("{word} is not supported (only {})", enforced.join(", ")),
        None => Ok(()),
    }
}

/// The JSON Schema subset payloads may declare: an object with
/// typed `properties` (`minimum` / `maximum` / `maxLength`), `required`,
/// `additionalProperties`. An empty or absent schema accepts anything.
fn payload_schema(v: &serde_json::Value) -> Result<Option<dom::PayloadSchema>> {
    let Some(obj) = v.as_object().filter(|o| !o.is_empty()) else { return Ok(None) };
    if obj.get("type").is_some_and(|t| t != "object") {
        bail!("only type: object is supported");
    }
    #[allow(clippy::cast_possible_truncation)]
    let milli = |v: Option<&serde_json::Value>| v.and_then(serde_json::Value::as_f64).map(|n| (n * 1000.0).round() as i64);
    let mut fields = vec![];
    only(obj, &["type", "properties", "required", "additionalProperties"])?;
    for (name, rule) in obj.get("properties").and_then(serde_json::Value::as_object).into_iter().flatten() {
        let kind = match rule.get("type").and_then(serde_json::Value::as_str) {
            Some("integer") => dom::FieldType::Integer,
            Some("number") => dom::FieldType::Number,
            Some("string") => dom::FieldType::String,
            Some("boolean") => dom::FieldType::Boolean,
            other => bail!("{name}: type {other:?} (integer, number, string, boolean)"),
        };
        only(rule.as_object().context("not an object")?, &["type", "minimum", "maximum", "maxLength"]).with_context(|| name.clone())?;
        let max_length = rule.get("maxLength").and_then(serde_json::Value::as_u64).and_then(|n| usize::try_from(n).ok());
        fields.push((name.clone(), dom::FieldRule { kind, minimum_milli: milli(rule.get("minimum")), maximum_milli: milli(rule.get("maximum")), max_length }));
    }
    let required = obj.get("required").and_then(serde_json::Value::as_array).into_iter().flatten().filter_map(|r| r.as_str().map(str::to_owned)).collect();
    let additional = obj.get("additionalProperties").and_then(serde_json::Value::as_bool).unwrap_or(true);
    Ok(Some(dom::PayloadSchema { fields, required, additional }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_room_policy_overrides_the_default_and_refuses_what_it_cant_enforce() {
        let base = dom::Policy::default();
        let p: wire::RoomPolicy = serde_json::from_value(serde_json::json!({ "max_participants": 50, "max_cohosts": 3, "cohost_mode": "closed", "chat_history": 500, "empty_timeout_ms": 600_000 })).unwrap();
        let out = room_policy(&p, &base).unwrap();
        assert_eq!((out.limits.max_participants, out.cohost.max_cohosts, out.limits.max_publishers), (50, 3, 4));
        assert_eq!((out.cohost.mode, out.chat.tail, out.empty_timeout_ms), (dom::CohostMode::Closed, 500, Some(600_000)));
        assert_eq!(out.state, base.state, "unset fields keep the default");
        let refused: wire::RoomPolicy = serde_json::from_value(serde_json::json!({ "auto_accept_cohost": true, "chat_store": false })).unwrap();
        let e = room_policy(&refused, &base).unwrap_err().to_string();
        assert!(e.contains("auto_accept_cohost") && e.contains("chat_store"), "{e}");
        let fine: wire::RoomPolicy = serde_json::from_value(serde_json::json!({ "chat_store": true, "single_session": true })).unwrap();
        assert!(room_policy(&fine, &base).is_ok(), "what the server does anyway is fine");
    }

    #[test]
    fn a_policy_file_with_a_mistake_is_refused() {
        assert_eq!(parse(r#"{"max_participants": 5}"#).unwrap().max_participants, Some(5));
        assert_eq!(parse(r#"{"max_participant": 5}"#).unwrap_err().to_string(), "max_participant is not a known field (did you mean max_participants?)");
        assert!(format!("{:#}", parse(r#"{"cohost_mode": "opne"}"#).unwrap_err()).contains("opne"));
    }

    #[test]
    fn a_payload_rule_that_wouldnt_be_enforced_is_refused() {
        let with = |schema: serde_json::Value| payload_schema(&schema).map_err(|e| format!("{e:#}"));
        assert!(with(serde_json::json!({ "title": "Heart rate", "type": "object", "properties": { "bpm": { "type": "integer", "minimum": 0, "description": "beats" } }, "required": ["bpm"] })).is_ok());
        assert!(with(serde_json::json!({ "properties": { "name": { "type": "string", "minLength": 2 } } })).unwrap_err().starts_with("name: minLength is not supported"));
        assert!(with(serde_json::json!({ "propertes": {} })).unwrap_err().starts_with("propertes is not supported"));
    }

    #[test]
    fn a_recording_policy_is_laid_over_the_default_too() {
        let over = |r: serde_json::Value, base: &dom::Policy| room_policy(&serde_json::from_value(serde_json::json!({ "recording": r })).unwrap(), base);
        let none = dom::Policy::default();
        let hosts = over(serde_json::json!({ "auto": true, "who": "hosts", "orientation": "portrait" }), &none).unwrap();
        assert_eq!(hosts.recording, Some(dom::RecordingPolicy { who: dom::Recorded::Hosts, layout: None, orientation: Some(dom::Orientation::Portrait), include_data: false }));
        let grid = over(serde_json::json!({ "layout": "grid" }), &hosts).unwrap().recording.unwrap();
        assert_eq!((grid.who, grid.layout.as_deref()), (dom::Recorded::Hosts, Some("grid")), "the rest stays");
        assert_eq!(over(serde_json::json!({ "auto": false }), &hosts).unwrap().recording, None, "a room can turn it off");
        assert!(over(serde_json::json!({ "auto": true, "layout": "grid-host-large" }), &none).is_err());
        assert!(over(serde_json::json!({ "who": "hosts" }), &none).unwrap_err().to_string().contains("auto: true"), "it wouldn't record");
    }
}
