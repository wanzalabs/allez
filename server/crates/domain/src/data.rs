//! Declared data topics: how samples are delivered, how fast,
//! and to whom.

use std::time::Duration;

use crate::access::Role;

/// How a topic's samples reach subscribers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// Only the newest sample per publisher matters; batched.
    Latest,
    /// Every sample, in order; batched (or at once).
    Every,
    /// Rare and important: at once, and kept for late joiners.
    Event,
}

/// Who may receive a topic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fanout {
    /// Everyone allowed to subscribe.
    All,
    /// Hosts only.
    Host,
    /// One role, and hosts.
    Role(Role),
    /// Nobody (server-side use: aggregates, recording).
    None,
}

impl Fanout {
    /// Parse the wire form: `all`, `host`, `role:<role>`, `none`.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "all" => Self::All,
            "host" => Self::Host,
            "none" => Self::None,
            _ => Self::Role(match s.strip_prefix("role:")? {
                "host" => Role::Host,
                "cohost" => Role::Cohost,
                "audience" => Role::Audience,
                "hidden" => Role::Hidden,
                _ => return None,
            }),
        })
    }

    /// Whether someone with `role` may receive the topic's samples.
    pub fn allows(self, role: Role) -> bool {
        match self {
            Self::All => true,
            Self::Host => role == Role::Host,
            Self::Role(r) => role == r || role == Role::Host,
            Self::None => false,
        }
    }
}

/// A summary of each publisher's newest value of a `latest` topic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Aggregate {
    /// Smallest `field`.
    Min(String),
    /// Largest `field`.
    Max(String),
    /// Mean of `field`.
    Avg(String),
    /// The `n` publishers with the largest `field`.
    TopN(String, u8),
}

impl Aggregate {
    /// Parse the wire form (`min:bpm`, `topN:bpm:5`); `latest` and unknown
    /// forms give `None`.
    pub fn parse(s: &str) -> Option<Self> {
        let mut parts = s.split(':');
        let (kind, field) = (parts.next()?, parts.next()?.to_owned());
        Some(match (kind, parts.next()) {
            ("min", None) => Self::Min(field),
            ("max", None) => Self::Max(field),
            ("avg", None) => Self::Avg(field),
            ("topN", Some(n)) => Self::TopN(field, n.parse().ok().filter(|n| *n > 0)?),
            _ => return None,
        })
    }

    /// The wire form, used as its key in aggregate frames.
    pub fn key(&self) -> String {
        match self {
            Self::Min(f) => format!("min:{f}"),
            Self::Max(f) => format!("max:{f}"),
            Self::Avg(f) => format!("avg:{f}"),
            Self::TopN(f, n) => format!("topN:{f}:{n}"),
        }
    }

    /// The payload field it reads.
    pub fn field(&self) -> &str {
        match self {
            Self::Min(f) | Self::Max(f) | Self::Avg(f) | Self::TopN(f, _) => f,
        }
    }
}

/// The type a payload field must have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldType {
    /// A whole number.
    Integer,
    /// Any number.
    Number,
    /// Text.
    String,
    /// True or false.
    Boolean,
}

/// Rules for one payload field. Bounds are in thousandths, so the policy
/// stays `Eq` (a bound of 1.5 is 1500).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldRule {
    /// Its type.
    pub kind: FieldType,
    /// Smallest allowed number, in thousandths.
    pub minimum_milli: Option<i64>,
    /// Largest allowed number, in thousandths.
    pub maximum_milli: Option<i64>,
    /// Longest allowed string, in characters.
    pub max_length: Option<usize>,
}

/// What a topic's payloads must look like (a JSON Schema subset): a map
/// with these fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PayloadSchema {
    /// Rules per field.
    pub fields: Vec<(String, FieldRule)>,
    /// Fields that must be present.
    pub required: Vec<String>,
    /// Whether fields without a rule are allowed.
    pub additional: bool,
}

/// One declared topic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataTopic {
    /// The topic's name (its key in the policy).
    pub name: String,
    /// How samples are delivered.
    pub delivery: Delivery,
    /// Samples a publisher may send per second.
    pub rate_in_millihz: u32,
    /// Batches per second to subscribers; 0 = at once.
    pub rate_out_millihz: u32,
    /// Who may receive it.
    pub fanout: Fanout,
    /// Largest payload (CBOR bytes).
    pub max_bytes: usize,
    /// Summaries sent with each batch (`latest` topics).
    pub aggregates: Vec<Aggregate>,
    /// What payloads must look like; `None` accepts anything.
    pub schema: Option<PayloadSchema>,
    /// Samples go into recordings' `data.jsonl`.
    pub record: bool,
}

impl DataTopic {
    /// Whether the topic sends aggregates (`latest` topics with some).
    pub fn has_aggregates(&self) -> bool {
        self.delivery == Delivery::Latest && !self.aggregates.is_empty()
    }

    /// Time between batches, `None` for at once.
    pub fn batch_every(&self) -> Option<Duration> {
        (self.rate_out_millihz > 0 && self.delivery != Delivery::Event).then(|| Duration::from_secs_f64(1000.0 / f64::from(self.rate_out_millihz)))
    }

    /// Samples per second allowed in.
    pub fn rate_in_hz(&self) -> f64 {
        f64::from(self.rate_in_millihz) / 1000.0
    }
}

/// The room's data topics, sorted by name; a topic's index is its
/// `topic_id` on the wire.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DataPolicy {
    topics: Vec<DataTopic>,
}

impl DataPolicy {
    /// From declared topics (any order).
    pub fn new(mut topics: Vec<DataTopic>) -> Self {
        topics.sort_by(|a, b| a.name.cmp(&b.name));
        topics.dedup_by(|a, b| a.name == b.name);
        Self { topics }
    }

    /// A topic and its id.
    pub fn topic(&self, name: &str) -> Option<(u16, &DataTopic)> {
        let i = self.topics.iter().position(|t| t.name == name)?;
        Some((u16::try_from(i).ok()?, &self.topics[i]))
    }

    /// Every topic, in `topic_id` order.
    pub fn topics(&self) -> &[DataTopic] {
        &self.topics
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn topic(name: &str) -> DataTopic {
        DataTopic { name: name.into(), delivery: Delivery::Latest, rate_in_millihz: 4000, rate_out_millihz: 1000, fanout: Fanout::All, max_bytes: 128, aggregates: vec![], schema: None, record: false }
    }

    #[test]
    fn ids_follow_names_and_fanout_parses() {
        let p = DataPolicy::new(vec![topic("score"), topic("hr")]);
        assert_eq!(p.topic("hr").map(|(i, _)| i), Some(0));
        assert_eq!(p.topic("score").map(|(i, _)| i), Some(1));
        assert!(p.topic("nope").is_none());
        assert_eq!(p.topics()[0].batch_every(), Some(Duration::from_secs(1)));
        assert_eq!(Fanout::parse("role:audience"), Some(Fanout::Role(Role::Audience)));
        assert_eq!(Fanout::parse("role:nobody"), None);
        assert!(Fanout::Role(Role::Audience).allows(Role::Host));
        assert!(!Fanout::Host.allows(Role::Cohost));
        assert!(!Fanout::None.allows(Role::Host));
        assert_eq!(Aggregate::parse("topN:bpm:5"), Some(Aggregate::TopN("bpm".into(), 5)));
        assert_eq!(Aggregate::parse("avg:bpm").map(|a| a.key()).as_deref(), Some("avg:bpm"));
        assert_eq!(Aggregate::parse("latest"), None);
        assert_eq!(Aggregate::parse("topN:bpm:0"), None);
    }
}
