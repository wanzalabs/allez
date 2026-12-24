//! Usage records to a console's Postgres. The contract, for any
//! console: a function `allez_record_usage(records jsonb)` that takes an
//! array of records and ignores an `id` it already has.

use std::path::PathBuf;

use anyhow::Result;
use allez_engine::events::{UsageRecord, UsageSink};

use crate::outbox::{self, Destination, Outbox};

/// Usage on its way to the console.
#[derive(Debug)]
pub struct UsageDb(Outbox<UsageRecord>);

impl UsageSink for UsageDb {
    fn record(&self, record: UsageRecord) {
        self.0.send(record);
    }
}

/// Start sending: what an earlier run left in `spool` first.
pub fn start(database: tokio_postgres::Config, spool: PathBuf) -> Result<UsageDb> {
    outbox::start(Destination { database, function: "allez_record_usage", spool, what: "usage" }).map(UsageDb)
}

/// Two sinks as one.
#[derive(Debug)]
pub struct Both<A, B>(pub A, pub B);

impl<A: UsageSink, B: UsageSink> UsageSink for Both<A, B> {
    fn record(&self, record: UsageRecord) {
        self.0.record(record.clone());
        self.1.record(record);
    }
}

#[cfg(test)]
#[path = "usage_db_tests.rs"]
mod tests;
