//! What a run changes: the queue, the evidence beside it, and the hotels that it merges.

use std::collections::HashSet;
use std::io::Write;

use abeds_db::canonical_merges::Entity;
use abeds_db::mapping_proposals::{self, Found};
use abeds_db::{Result, hotel_proposals};
use abeds_matching::{Hold, HotelPolicy, HotelProposal};
use laravel::db;

use super::Tally;
use super::report::{Decision, Evidence};
use crate::automatic::{self, RUN};

/// How many pairs one statement writes. Each brings a few kilobytes of evidence.
const CHUNK: usize = 1_000;
/// Why a pair stays two that is good enough: the pass has merged one of the two already, so what it knows about that hotel
/// is out of date. The next pass looks at it again.
pub(super) const TOUCHED: &str = "touched";

pub(super) struct Ledger<'a> {
    policy: &'a HotelPolicy,
    /// The hotels that this pass has merged. Each may take part in one merge: a second one could give a hotel two members
    /// of one supplier, and the scores of its pairs are those of the hotel as it was.
    touched: HashSet<String>,
    pub(super) tally: Tally,
}

impl<'a> Ledger<'a> {
    pub(super) fn new(policy: &'a HotelPolicy) -> Self {
        Self {
            policy,
            touched: HashSet::new(),
            tally: Tally::default(),
        }
    }

    /// Merges what earlier runs have left in the queue and what is good enough by now.
    pub(super) async fn decide_queue(&mut self) -> Result<()> {
        self.retire().await?;
        let Some(lowest) = self.policy.merge_from else {
            return Ok(());
        };
        for pair in mapping_proposals::pending_from(Entity::Hotel, lowest).await? {
            let reason = self.settle((&pair.id_a, &pair.id_b), pair.score, &pair.signals).await;
            self.tally.queue.count(reason);
        }
        if self.tally.queue.merged > 0 {
            self.retire().await?;
        }
        Ok(())
    }

    /// Puts the pairs of a page into the queue with their evidence, and merges those that are beyond doubt.
    pub(super) async fn enter(&mut self, leg: &str, pairs: &[HotelProposal], run_id: Option<i64>) -> Result<()> {
        for pairs in pairs.chunks(CHUNK) {
            let found = Vec::from_iter(pairs.iter().map(found));
            let evidence = Vec::from_iter(pairs.iter().map(|pair| Evidence::of(pair, leg)));
            db::transaction(async |_| {
                mapping_proposals::propose(Entity::Hotel, &found).await?;
                hotel_proposals::store_evidence(&evidence, run_id).await
            })
            .await?;
        }
        self.tally.sweep.proposed += pairs.len();

        let before = self.tally.sweep.merges.merged;
        for pair in best_first(pairs) {
            let reason = self.settle(pair.ids(), pair.score.total, &pair.signals()).await;
            self.tally.sweep.merges.count(reason);
        }
        if self.tally.sweep.merges.merged > before {
            self.retire().await?;
        }
        Ok(())
    }

    /// Writes a line for every pair of a page, with what would have become of it, and changes nothing.
    pub(super) fn rehearse(&mut self, leg: &str, pairs: &[HotelProposal], file: &mut dyn Write) -> Result<()> {
        self.tally.sweep.proposed += pairs.len();
        for pair in best_first(pairs) {
            let reason = self.why_not(pair.ids(), pair.score.total, &pair.signals());
            if reason.is_none() {
                self.touch(pair.ids());
            }
            serde_json::to_writer(&mut *file, &Decision::of(pair, leg, self.policy, reason))?;
            file.write_all(b"\n")?;
            self.tally.sweep.merges.count(reason);
        }
        Ok(file.flush()?)
    }

    /// Merges a pair, or tells why it stays two.
    async fn settle(&mut self, ids: (&str, &str), score: f64, signals: &[impl AsRef<str>]) -> Option<&'static str> {
        let reason = match self.why_not(ids, score, signals) {
            None => automatic::merge(Entity::Hotel, ids).await,
            held => held,
        };
        if reason.is_none() {
            self.touch(ids);
        }
        reason
    }

    fn why_not(&self, (a, b): (&str, &str), score: f64, signals: &[impl AsRef<str>]) -> Option<&'static str> {
        let is_touched = self.touched.contains(a) || self.touched.contains(b);
        let hold = self.policy.hold(score, signals).map(Hold::label);
        hold.or(is_touched.then_some(TOUCHED))
    }

    fn touch(&mut self, (a, b): (&str, &str)) {
        self.touched.extend([a.to_owned(), b.to_owned()]);
    }

    /// Takes the pairs out of the queue that a merge has settled or made impossible.
    async fn retire(&mut self) -> Result<()> {
        self.tally.sweep.superseded += mapping_proposals::retire_stale(Entity::Hotel, RUN).await?;
        Ok(())
    }
}

/// Of two pairs with a hotel in common the better one is merged.
fn best_first(pairs: &[HotelProposal]) -> Vec<&HotelProposal> {
    let mut pairs = Vec::from_iter(pairs);
    pairs.sort_by(|a, b| b.score.total.total_cmp(&a.score.total));
    pairs
}

fn found(pair: &HotelProposal) -> Found<'_> {
    let (id_a, id_b) = pair.ids();
    Found {
        id_a,
        id_b,
        score: pair.score.total,
        signals: pair.signals(),
    }
}
