//! Data samples and batches on the wire: CBOR,
//! base64 over the WebSocket.

use base64::Engine as _;
use ciborium::Value;
use allez_protocol as wire;

use super::{frame, json};

/// One sample as the router keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// The publisher's `idx` in the room.
    pub owner: u16,
    /// The publisher's sequence number.
    pub seq: u32,
    /// Server time (ms) the sample was received.
    pub ts: u64,
    /// The app's payload.
    pub payload: Value,
}

/// Why a sample frame was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum SampleError {
    /// Not base64, not CBOR, or not `[0, topic_id, seq, ts, payload]`.
    Malformed,
    /// For another topic than the one sent on.
    WrongTopic,
    /// Payload over the topic's `max_bytes`.
    TooBig,
    /// Payload doesn't match the topic's schema (why).
    Invalid(String),
}

/// A decoded sample frame: `(seq, ts the sender stamped, payload)`.
pub type Decoded = (u32, u64, Value);

/// Decode a base64 CBOR sample frame for `topic_id`.
pub fn decode_sample(b64: &str, topic_id: u16, max_bytes: usize) -> Result<Decoded, SampleError> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|_| SampleError::Malformed)?;
    decode_sample_bytes(&bytes, topic_id, max_bytes)
}

/// Decode a CBOR sample frame (a data channel message) for `topic_id`.
pub fn decode_sample_bytes(bytes: &[u8], topic_id: u16, max_bytes: usize) -> Result<Decoded, SampleError> {
    let value: Value = ciborium::from_reader(bytes).map_err(|_| SampleError::Malformed)?;
    let Value::Array(items) = value else { return Err(SampleError::Malformed) };
    let [v, topic, seq, ts, payload] = <[Value; 5]>::try_from(items).map_err(|_| SampleError::Malformed)?;
    let int = |v: &Value| v.as_integer().and_then(|i| u64::try_from(i).ok());
    if int(&v) != Some(0) {
        return Err(SampleError::Malformed);
    }
    if int(&topic) != Some(u64::from(topic_id)) {
        return Err(SampleError::WrongTopic);
    }
    let seq = int(&seq).and_then(|s| u32::try_from(s).ok()).ok_or(SampleError::Malformed)?;
    if encoded_len(&payload) > max_bytes {
        return Err(SampleError::TooBig);
    }
    Ok((seq, int(&ts).unwrap_or(0), payload))
}

fn number(v: &Value) -> Option<f64> {
    match v {
        #[allow(clippy::cast_precision_loss)]
        Value::Integer(i) => Some(i128::from(*i) as f64),
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

/// A map payload's field.
fn field<'a>(payload: &'a Value, name: &str) -> Option<&'a Value> {
    let Value::Map(entries) = payload else { return None };
    entries.iter().find(|(k, _)| k.as_text() == Some(name)).map(|(_, v)| v)
}

/// Check a payload against a topic's schema.
pub fn validate(payload: &Value, schema: &allez_domain::PayloadSchema) -> Result<(), SampleError> {
    use allez_domain::FieldType;
    let bad = |why: String| Err(SampleError::Invalid(why));
    let Value::Map(entries) = payload else { return bad("payload is not a map".into()) };
    for name in &schema.required {
        if field(payload, name).is_none() {
            return bad(format!("{name} missing"));
        }
    }
    for (key, value) in entries {
        let Some(key) = key.as_text() else { return bad("a key is not a string".into()) };
        let Some((_, rule)) = schema.fields.iter().find(|(n, _)| n == key) else {
            if schema.additional {
                continue;
            }
            return bad(format!("{key} not allowed"));
        };
        let ok = match rule.kind {
            FieldType::Integer => value.is_integer(),
            FieldType::Number => number(value).is_some(),
            FieldType::String => value.is_text(),
            FieldType::Boolean => value.is_bool(),
        };
        if !ok {
            return bad(format!("{key}: wrong type"));
        }
        if let Some(n) = number(value) {
            #[allow(clippy::cast_precision_loss)]
            let milli = |m: i64| m as f64 / 1000.0;
            if rule.minimum_milli.is_some_and(|m| n < milli(m)) || rule.maximum_milli.is_some_and(|m| n > milli(m)) {
                return bad(format!("{key}: out of range"));
            }
        }
        if let (Some(max), Some(s)) = (rule.max_length, value.as_text()) {
            if s.chars().count() > max {
                return bad(format!("{key}: too long"));
            }
        }
    }
    Ok(())
}

/// Aggregates over each publisher's newest sample: `aggregate key → value`.
/// A publisher whose payload lacks the field (or isn't numeric) doesn't
/// count; an aggregate with no values is left out.
pub fn aggregates(wanted: &[allez_domain::Aggregate], latest: &[&Sample]) -> Value {
    use allez_domain::Aggregate;
    let mut out = vec![];
    for a in wanted {
        let values: Vec<(u16, f64)> = latest.iter().filter_map(|s| Some((s.owner, number(field(&s.payload, a.field())?)?))).collect();
        if values.is_empty() {
            continue;
        }
        let pick = |better: fn(f64, f64) -> bool| values.iter().map(|(_, v)| *v).reduce(|a, b| if better(b, a) { b } else { a });
        let value = match a {
            Aggregate::Min(_) => pick(|b, a| b < a).map(num),
            Aggregate::Max(_) => pick(|b, a| b > a).map(num),
            #[allow(clippy::cast_precision_loss)]
            Aggregate::Avg(_) => Some(Value::Float(values.iter().map(|(_, v)| v).sum::<f64>() / values.len() as f64)),
            Aggregate::TopN(_, n) => {
                let mut ranked = values.clone();
                ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
                Some(Value::Array(ranked.into_iter().take(usize::from(*n)).map(|(owner, v)| Value::Array(vec![owner.into(), num(v)])).collect()))
            }
        };
        if let Some(v) = value {
            out.push((Value::from(a.key()), v));
        }
    }
    Value::Map(out)
}

/// A whole number stays an integer on the wire.
fn num(v: f64) -> Value {
    #[allow(clippy::cast_possible_truncation)]
    if v.fract() == 0.0 && v.abs() < 9e15 {
        Value::Integer((v as i64).into())
    } else {
        Value::Float(v)
    }
}

/// An aggregate frame as CBOR bytes: `[0, "agg", topic_id, ts, {key: value}]`.
pub fn agg_bytes(topic_id: u16, now_ms: u64, values: &Value) -> Vec<u8> {
    let value = Value::Array(vec![Value::from(0u8), Value::from("agg"), Value::from(topic_id), Value::from(now_ms), values.clone()]);
    let mut buf = Vec::new();
    let _ = ciborium::into_writer(&value, &mut buf);
    buf
}

fn encoded_len(v: &Value) -> usize {
    let mut buf = Vec::new();
    ciborium::into_writer(v, &mut buf).map_or(usize::MAX, |()| buf.len())
}

/// A batch frame, base64: `[0, "batch", topic_id, ts, [[owner, seq, ts, payload], ...]]`.
pub fn batch(topic_id: u16, now_ms: u64, samples: &[Sample]) -> String {
    base64::engine::general_purpose::STANDARD.encode(batch_bytes(topic_id, now_ms, samples))
}

/// A batch frame as CBOR bytes (a data channel message).
pub fn batch_bytes(topic_id: u16, now_ms: u64, samples: &[Sample]) -> Vec<u8> {
    let rows = samples
        .iter()
        .map(|s| Value::Array(vec![Value::from(s.owner), Value::from(s.seq), Value::from(s.ts), s.payload.clone()]))
        .collect();
    let value = Value::Array(vec![Value::from(0u8), Value::from("batch"), Value::from(topic_id), Value::from(now_ms), Value::Array(rows)]);
    let mut buf = Vec::new();
    // Writing to a Vec can't fail.
    let _ = ciborium::into_writer(&value, &mut buf);
    buf
}

/// The declared topics, for `room.policy.data_tracks` in the join result
/// (the SDK picks each channel's reliability from `delivery`).
pub fn topic_decls(p: &allez_domain::DataPolicy) -> Option<std::collections::BTreeMap<String, wire::DataTopicDecl>> {
    use allez_domain::{Delivery, Fanout, Role};
    if p.topics().is_empty() {
        return None;
    }
    let hz = |m: u32| f64::from(m) / 1000.0;
    Some(
        p.topics()
            .iter()
            .map(|t| {
                let fanout = match t.fanout {
                    Fanout::All => "all".to_owned(),
                    Fanout::Host => "host".to_owned(),
                    Fanout::None => "none".to_owned(),
                    Fanout::Role(r) => format!("role:{}", match r { Role::Host => "host", Role::Cohost => "cohost", Role::Audience => "audience", Role::Hidden => "hidden" }),
                };
                let delivery = match t.delivery {
                    Delivery::Latest => wire::DataDelivery::Latest,
                    Delivery::Every => wire::DataDelivery::Every,
                    Delivery::Event => wire::DataDelivery::Event,
                };
                let decl = wire::DataTopicDecl {
                    schema: wire::AnyJson::default(),
                    delivery,
                    rate_in_hz: hz(t.rate_in_millihz),
                    rate_out_hz: Some(hz(t.rate_out_millihz)),
                    fanout,
                    aggregate: (!t.aggregates.is_empty()).then(|| t.aggregates.iter().map(allez_domain::Aggregate::key).collect()),
                    record: None,
                    max_bytes: i64::try_from(t.max_bytes).ok(),
                };
                (t.name.clone(), decl)
            })
            .collect(),
    )
}

/// The `data.batch` event frame.
pub fn batch_frame(topic: &str, batch_b64: String) -> String {
    frame("data.batch", None, None, json(&wire::DataBatchEvent { topic: topic.to_owned(), frame: batch_b64 }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_b64(v: &Value) -> String {
        let mut buf = Vec::new();
        ciborium::into_writer(v, &mut buf).unwrap();
        base64::engine::general_purpose::STANDARD.encode(buf)
    }

    fn hr(topic: u16, bpm: u32) -> Value {
        Value::Array(vec![0.into(), topic.into(), 7u32.into(), 0u64.into(), Value::Map(vec![("bpm".into(), bpm.into())])])
    }

    #[test]
    fn samples_decode_and_are_checked() {
        let (seq, _ts, payload) = decode_sample(&sample_b64(&hr(3, 150)), 3, 64).unwrap();
        assert_eq!(seq, 7);
        assert_eq!(payload, Value::Map(vec![("bpm".into(), 150u32.into())]));
        assert_eq!(decode_sample(&sample_b64(&hr(2, 150)), 3, 64), Err(SampleError::WrongTopic));
        assert_eq!(decode_sample(&sample_b64(&hr(3, 150)), 3, 4), Err(SampleError::TooBig));
        assert_eq!(decode_sample("not base64!", 3, 64), Err(SampleError::Malformed));
        assert_eq!(decode_sample(&sample_b64(&Value::Array(vec![0.into()])), 3, 64), Err(SampleError::Malformed));
    }

    #[test]
    fn a_batch_round_trips() {
        let s = Sample { owner: 4, seq: 9, ts: 1_000, payload: Value::Map(vec![("bpm".into(), 99u32.into())]) };
        let b = base64::engine::general_purpose::STANDARD.decode(batch(3, 2_000, &[s])).unwrap();
        let v: Value = ciborium::from_reader(b.as_slice()).unwrap();
        let expected = Value::Array(vec![0u8.into(), "batch".into(), 3u16.into(), 2_000u64.into(), Value::Array(vec![Value::Array(vec![4u16.into(), 9u32.into(), 1_000u64.into(), Value::Map(vec![("bpm".into(), 99u32.into())])])])]);
        assert_eq!(v, expected);
    }
}

#[cfg(test)]
mod m24c {
    use allez_domain::{Aggregate, FieldRule, FieldType, PayloadSchema};

    use super::*;

    fn s(owner: u16, bpm: i64) -> Sample {
        Sample { owner, seq: 1, ts: 0, payload: Value::Map(vec![("bpm".into(), bpm.into())]) }
    }

    #[test]
    fn aggregates_over_the_newest_values() {
        let (a, b, c) = (s(1, 120), s(2, 150), s(3, 90));
        let wanted = [Aggregate::Min("bpm".into()), Aggregate::Max("bpm".into()), Aggregate::Avg("bpm".into()), Aggregate::TopN("bpm".into(), 2), Aggregate::Max("kcal".into())];
        let v = aggregates(&wanted, &[&a, &b, &c]);
        let expected = Value::Map(vec![
            ("min:bpm".into(), 90.into()),
            ("max:bpm".into(), 150.into()),
            ("avg:bpm".into(), Value::Float(120.0)),
            ("topN:bpm:2".into(), Value::Array(vec![Value::Array(vec![2u16.into(), 150.into()]), Value::Array(vec![1u16.into(), 120.into()])])),
        ]);
        assert_eq!(v, expected, "kcal: nobody has it, left out");
    }

    #[test]
    fn schemas_check_types_ranges_and_fields() {
        let rule = |kind, min: Option<i64>, max: Option<i64>| FieldRule { kind, minimum_milli: min.map(|m| m * 1000), maximum_milli: max.map(|m| m * 1000), max_length: None };
        let schema = PayloadSchema { fields: vec![("bpm".into(), rule(FieldType::Integer, Some(20), Some(250)))], required: vec!["bpm".into()], additional: false };
        assert_eq!(validate(&s(1, 120).payload, &schema), Ok(()));
        assert!(validate(&s(1, 300).payload, &schema).is_err(), "over maximum");
        assert!(validate(&Value::Map(vec![("bpm".into(), "x".into())]), &schema).is_err(), "wrong type");
        assert!(validate(&Value::Map(vec![]), &schema).is_err(), "required");
        assert!(validate(&Value::Map(vec![("bpm".into(), 100.into()), ("x".into(), 1.into())]), &schema).is_err(), "additional");
        assert!(validate(&Value::from(5), &schema).is_err(), "not a map");
    }
}
