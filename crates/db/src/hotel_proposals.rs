//! The queue of the pairs of hotels: what it is narrowed and sorted by, how much it holds of what, and the two hotels of a
//! pair with all their members.
//!
//! With most pairs the matching run also stores its evidence: how the pair ranks among the other candidates of its two
//! hotels, and what their other members say about each other. An older pair has none.

use jiff::Timestamp;
use laravel::Result;
use laravel::db::{self, AssertSqlSafe, Builder, col};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use abeds_foundation::json;

use crate::canonical_merges::{Entity, HOTELS_SHARE_A_SUPPLIER};
use crate::mapping_proposals::{PENDING, PROPOSAL, Proposal, SUPERSEDED, with_status};
use crate::text_array::TextArray;

/// How a pair ranks among the candidates of its two hotels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ranking {
    /// Each of the two is clearly the best candidate of the other one.
    Mutual,
    NotMutual,
    /// A run that looked for the pair again did not find it.
    Unreached,
    /// Nobody has looked yet.
    Unannotated,
}

/// What the other members of the two hotels say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Members {
    /// Two of them cannot be the same hotel.
    Veto,
    Corroborated,
    /// None of them objects.
    Clean,
    /// At least one of the two hotels has several members.
    Cluster,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Best,
    Worst,
    /// The pairs that hardly lead over the next candidate come first.
    Closest,
    Clearest,
}

impl Ranking {
    pub const ALL: [Self; 4] = [Self::Mutual, Self::NotMutual, Self::Unreached, Self::Unannotated];

    pub fn name(self) -> &'static str {
        match self {
            Self::Mutual => "mutual",
            Self::NotMutual => "not_mutual",
            Self::Unreached => "unreached",
            Self::Unannotated => "unannotated",
        }
    }
}

impl Members {
    pub const ALL: [Self; 4] = [Self::Veto, Self::Corroborated, Self::Clean, Self::Cluster];

    pub fn name(self) -> &'static str {
        match self {
            Self::Veto => "veto",
            Self::Corroborated => "corroborated",
            Self::Clean => "clean",
            Self::Cluster => "cluster",
        }
    }
}

impl Sort {
    pub const ALL: [Self; 4] = [Self::Best, Self::Worst, Self::Closest, Self::Clearest];

    pub fn name(self) -> &'static str {
        match self {
            Self::Best => "score",
            Self::Worst => "score_asc",
            Self::Closest => "margin_asc",
            Self::Clearest => "margin_desc",
        }
    }
}

/// What the queue is narrowed by. An empty text, an empty list and a zero filter nothing.
#[derive(Clone, Debug, Default)]
pub struct Filter<'a> {
    pub status: &'a str,
    /// The two suppliers of the run that found the pair, as `source/target`.
    pub leg: &'a str,
    /// A signal the pair carries, and signals it does not carry.
    pub signal: Option<&'a str>,
    pub other_signals: Vec<&'a str>,
    pub ranking: Option<Ranking>,
    pub members: Option<Members>,
    pub min_score: f64,
    /// Only pairs whose names are less alike than this.
    pub name_below: f64,
}

impl Filter<'_> {
    fn pairs(&self) -> Builder {
        let mut pairs = with_evidence(self.status);
        if !self.leg.is_empty() {
            pairs = pairs.filter(col("e.leg").eq(self.leg));
        }
        if let Some(signal) = self.signal {
            pairs = pairs.filter(db::raw!("jsonb_exists(p.signals, {signal})"));
        }
        if !self.other_signals.is_empty() {
            let others = TextArray(&self.other_signals);
            pairs = pairs.filter(db::raw!("jsonb_exists_any(p.signals, {others}::text[]) IS NOT TRUE"));
        }
        if self.min_score > 0.0 {
            let min_score = self.min_score;
            pairs = pairs.filter(db::raw!("p.score >= {min_score}::float8"));
        }
        if self.name_below > 0.0 {
            // The first pair of members is the one the run found the two hotels by.
            let name_below = self.name_below;
            pairs = pairs.filter(db::raw!(
                "similarity(
                     (SELECT lower(name) FROM own_portal.properties
                      WHERE property_id = e.detail -> 'members' -> 0 ->> 'source_property'),
                     (SELECT lower(name) FROM own_portal.properties
                      WHERE property_id = e.detail -> 'members' -> 0 ->> 'target_property')) < {name_below}::real"
            ));
        }
        if let Some(ranking) = self.ranking {
            pairs = pairs.filter(match ranking {
                Ranking::Mutual => db::raw!("e.mutual"),
                Ranking::NotMutual => db::raw!("e.reached AND NOT e.mutual"),
                Ranking::Unreached => db::raw!("NOT e.reached"),
                Ranking::Unannotated => db::raw!("e.id_a IS NULL"),
            });
        }
        if let Some(members) = self.members {
            pairs = pairs.filter(match members {
                Members::Veto => {
                    db::raw!("e.member_veto IS NOT NULL OR jsonb_exists(p.signals, 'member_veto')")
                }
                Members::Corroborated => db::raw!("e.corroborated > 0 AND e.member_veto IS NULL"),
                Members::Clean => {
                    db::raw!("e.member_veto IS NULL AND jsonb_exists(p.signals, 'member_veto') IS NOT TRUE")
                }
                Members::Cluster => db::raw!("jsonb_exists(p.signals, 'cluster')"),
            });
        }
        pairs
    }
}

fn with_evidence(status: &str) -> Builder {
    with_status(Entity::Hotel, status).left_join(
        "own_portal.mapping_proposal_evidence as e",
        col("e.entity_type").eq(col("p.entity_type"))
            & col("e.id_a").eq(col("p.id_a"))
            & col("e.id_b").eq(col("p.id_b")),
    )
}

pub async fn count(filter: &Filter<'_>) -> Result<u64> {
    filter.pairs().count().await
}

pub async fn page(filter: &Filter<'_>, sort: Sort, offset: u64, limit: u64) -> Result<Vec<Proposal>> {
    let mut pairs = filter.pairs().select([db::raw!(AssertSqlSafe(PROPOSAL))]);
    // PostgreSQL puts what is missing last, which is where a pair without evidence belongs in both directions.
    pairs = match sort {
        Sort::Best => pairs.order_by(col("p.score").desc()),
        Sort::Worst => pairs.order_by("p.score"),
        Sort::Closest => pairs
            .order_by(db::raw!("least(e.margin, e.rev_margin)"))
            .order_by(col("p.score").desc()),
        Sort::Clearest => pairs
            .order_by(db::raw!("-least(e.margin, e.rev_margin)"))
            .order_by(col("p.score").desc()),
    };
    pairs.order_by("p.id").offset(offset).limit(limit).get().await
}

/// Takes the pairs out of the queue that name a hotel which is gone, on behalf of `by`, and tells how many there were.
/// Nobody can decide about them any more.
pub async fn retire_gone(filter: &Filter<'_>, by: &str) -> Result<u64> {
    let gone: Vec<i64> = filter
        .pairs()
        .left_join("own_portal.hotels as a", col("a.hotel_id").eq(col("p.id_a")))
        .left_join("own_portal.hotels as b", col("b.hotel_id").eq(col("p.id_b")))
        .filter(db::raw!("(a.hotel_id IS NULL OR b.hotel_id IS NULL)"))
        .pluck("p.id")
        .await?;
    if gone.is_empty() {
        return Ok(0);
    }
    db::query!(
        "UPDATE own_portal.mapping_proposals
         SET status = {SUPERSEDED}, decided_by = {by}, decided_at = now()
         WHERE id IN ({...gone}) AND status = {PENDING}"
    )
    .update()
    .await
}

/// What time it is for [`store_evidence`].
pub async fn evidence_clock() -> Result<Timestamp> {
    let now = db::query!("SELECT now()").scalar().await?;
    now.ok_or_else(|| laravel::Error::msg("the database has no time"))
}

/// Takes the pairs out of the queue that a run of these legs would have found and has not found since `since`, on behalf
/// of `by`. A pair without evidence stays: nobody knows which leg it is from.
pub async fn retire_unseen(legs: &[String], since: Timestamp, by: &str) -> Result<u64> {
    let legs = TextArray(legs);
    db::query!(
        "UPDATE own_portal.mapping_proposals p
         SET status = {SUPERSEDED}, decided_by = {by}, decided_at = now()
         FROM own_portal.mapping_proposal_evidence e
         WHERE e.entity_type = p.entity_type AND e.id_a = p.id_a AND e.id_b = p.id_b
           AND p.entity_type = 'hotel' AND p.status = {PENDING}
           AND e.leg = ANY({legs}::text[]) AND e.annotated_at < {since}"
    )
    .update()
    .await
}

/// Writes down why a run believes what it does about some pairs, in place of what an earlier one has written.
///
/// Each of `evidence` is the document that an operator is shown. The columns beside it, which the queue is sorted and
/// narrowed by, are read out of it.
pub async fn store_evidence(evidence: &[impl Serialize], run_id: Option<i64>) -> Result<()> {
    let evidence = json::to_raw(&evidence)?.get().to_owned();
    db::query!(
        r#"INSERT INTO own_portal.mapping_proposal_evidence
               (entity_type, id_a, id_b, leg, source_id, reached, score, rev_score, evidence_class, rank, margin, rev_rank,
                rev_margin, rev_checked, mutual, member_veto, corroborated, secondary, detail, run_id, annotated_at)
           SELECT 'hotel', least(e.source_id COLLATE "C", e.target_id), greatest(e.source_id COLLATE "C", e.target_id),
                  e.leg, e.source_id, e.reached, e.score, coalesce(e.rev_score, 0), e.class, nullif(e.rank, 0), e.margin,
                  e.rev_rank, coalesce(e.rev_margin, 0), e.rev_checked, e.mutual, e.veto, e.corroborated, e.secondary,
                  detail, {run_id}, now()
           FROM jsonb_array_elements({evidence}::text::jsonb) AS detail
           CROSS JOIN LATERAL jsonb_to_record(detail) AS e (
               leg text, source_id text, target_id text, reached bool, score float8, rev_score float8, class text, rank int,
               margin float8, rev_rank int, rev_margin float8, rev_checked bool, mutual bool, veto text, corroborated int,
               secondary int)
           ON CONFLICT (entity_type, id_a, id_b) DO UPDATE
              SET leg = excluded.leg, source_id = excluded.source_id, reached = excluded.reached, score = excluded.score,
                  rev_score = excluded.rev_score, evidence_class = excluded.evidence_class, rank = excluded.rank,
                  margin = excluded.margin, rev_rank = excluded.rev_rank, rev_margin = excluded.rev_margin,
                  rev_checked = excluded.rev_checked, mutual = excluded.mutual, member_veto = excluded.member_veto,
                  corroborated = excluded.corroborated, secondary = excluded.secondary, detail = excluded.detail,
                  run_id = excluded.run_id, annotated_at = excluded.annotated_at"#
    )
    .statement()
    .await?;
    Ok(())
}

/// The properties of all hotels that are in a waiting pair with at least the score `from`, by their ids. With a country only
/// those in it.
pub async fn waiting_properties(from: f64, country_code: Option<&str>) -> Result<Vec<String>> {
    db::query!(
        "SELECT DISTINCT m.property_id
         FROM own_portal.mapping_proposals w
         CROSS JOIN LATERAL unnest(ARRAY[w.id_a, w.id_b]) AS side (hotel_id)
         JOIN own_portal.hotel_members m ON m.hotel_id = side.hotel_id
         JOIN own_portal.properties p ON p.property_id = m.property_id
         WHERE w.entity_type = 'hotel' AND w.status = {PENDING} AND w.score >= {from}
           AND ({country_code}::text IS NULL OR p.country_code = {country_code})
         ORDER BY m.property_id"
    )
    .select_as()
    .await
}

/// The pairs that can become one hotel as they are now, the best score first. One that would give a hotel two members of
/// one supplier is passed over: however many of them the queue starts with, whoever takes the pairs from here comes to
/// those behind them.
pub async fn mergeable(filter: &Filter<'_>, limit: u64) -> Result<Vec<i64>> {
    filter
        .pairs()
        .filter(!db::raw!(AssertSqlSafe(HOTELS_SHARE_A_SUPPLIER)))
        .order_by(col("p.score").desc())
        .order_by("p.id")
        .limit(limit)
        .pluck("p.id")
        .await
}

/// How many pairs have the same signals and the same evidence.
#[derive(Clone, Debug, PartialEq, db::FromRow)]
pub struct Group {
    /// Empty when nobody has looked for the evidence yet.
    pub leg: String,
    #[db(json)]
    pub signals: Vec<String>,
    /// The name of a [`Ranking`].
    pub ranking: String,
    /// The name of what [`Members`] say, the most serious one first. Empty when there is nothing to say.
    pub members: String,
    pub pairs: i64,
}

/// Everything with a status, for the numbers beside the filters.
pub async fn groups(status: &str) -> Result<Vec<Group>> {
    db::query!(
        "SELECT coalesce(e.leg, '') AS leg, coalesce(p.signals, '[]') AS signals,
                CASE WHEN e.id_a IS NULL THEN 'unannotated'
                     WHEN NOT e.reached THEN 'unreached'
                     WHEN e.mutual THEN 'mutual'
                     ELSE 'not_mutual' END AS ranking,
                CASE WHEN e.member_veto IS NOT NULL OR jsonb_exists(p.signals, 'member_veto') THEN 'veto'
                     WHEN e.corroborated > 0 THEN 'corroborated'
                     WHEN jsonb_exists(p.signals, 'cluster') THEN 'cluster'
                     ELSE '' END AS members,
                count(*) AS pairs
         FROM own_portal.mapping_proposals p
         LEFT JOIN own_portal.mapping_proposal_evidence e
                ON e.entity_type = p.entity_type AND e.id_a = p.id_a AND e.id_b = p.id_b
         WHERE p.entity_type = 'hotel' AND p.status = {status}
         GROUP BY 1, 2, 3, 4"
    )
    .select_as()
    .await
}

/// What is known about a pair beside the proposal itself.
#[derive(Clone, Debug, db::FromRow)]
pub struct Pair {
    pub id: i64,
    /// Missing when the hotel became part of another one.
    #[db(json)]
    pub a: Option<Hotel>,
    #[db(json)]
    pub b: Option<Hotel>,
    /// Between the two places, on the globe as it is and not on a ball.
    pub distance_m: Option<f64>,
    #[db(json)]
    pub evidence: Option<Evidence>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Hotel {
    pub name: String,
    pub city: String,
    pub country_code: String,
    pub star_rating: f64,
    /// 0 and 0 together mean that the position is unknown.
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    /// The centre of its city, looked up only for a hotel without a position. Missing when no city, or more than one, has
    /// this name in the country.
    pub centre_latitude: Option<f64>,
    pub centre_longitude: Option<f64>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Evidence {
    pub leg: String,
    /// The hotel whose candidates the run went through.
    pub source_id: String,
    pub reached: bool,
    pub rank: Option<i32>,
    /// How far the pair leads over the next candidate, or stays behind the best one.
    pub margin: Option<f64>,
    /// The same from the side of the other hotel.
    pub rev_rank: Option<i32>,
    pub rev_margin: Option<f64>,
    pub mutual: bool,
    pub member_veto: Option<String>,
    pub detail: Box<RawValue>,
    pub annotated_at: Timestamp,
}

/// The pairs behind these proposals, in no particular order.
pub async fn pairs(ids: &[i64]) -> Result<Vec<Pair>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    db::query!(
        "WITH hotel AS (
             SELECT h.hotel_id, coalesce(h.name, '') AS name, coalesce(h.city, '') AS city,
                    coalesce(h.country_code, '') AS country_code, coalesce(h.star_rating, 0) AS star_rating,
                    h.latitude, h.longitude, c.latitude AS centre_latitude, c.longitude AS centre_longitude,
                    CASE WHEN abs(h.latitude) + abs(h.longitude) > 0 THEN ST_MakePoint(h.longitude, h.latitude)
                         ELSE ST_MakePoint(c.longitude, c.latitude) END::geography AS place
             FROM own_portal.hotels h
             LEFT JOIN LATERAL (
                 SELECT min(coalesce(o.center_latitude, g.center_latitude)) AS latitude,
                        min(coalesce(o.center_longitude, g.center_longitude)) AS longitude
                 FROM own_portal.regions g
                 LEFT JOIN own_portal.region_overrides o ON o.region_id = g.region_id
                 WHERE (abs(h.latitude) + abs(h.longitude) > 0) IS NOT TRUE
                   AND g.region_id IN (
                           SELECT region_id FROM own_portal.regions
                           WHERE lower(name) = lower(btrim(h.city))
                           UNION ALL
                           SELECT region_id FROM own_portal.region_overrides
                           WHERE lower(btrim(name)) = lower(btrim(h.city)))
                   AND g.type = 'city'
                   AND lower(btrim(coalesce(o.name, g.name))) = lower(btrim(h.city))
                   AND lower(btrim(coalesce(o.country_code, g.country_code))) = lower(nullif(btrim(h.country_code), ''))
                   AND abs(coalesce(o.center_latitude, g.center_latitude))
                       + abs(coalesce(o.center_longitude, g.center_longitude)) > 0
                 HAVING count(*) = 1
             ) c ON TRUE
             WHERE h.hotel_id IN (SELECT unnest(ARRAY[id_a, id_b])
                                  FROM own_portal.mapping_proposals WHERE id IN ({...ids}))
         )
         SELECT p.id, to_jsonb(a) AS a, to_jsonb(b) AS b, ST_Distance(a.place, b.place) AS distance_m,
                to_jsonb(e) AS evidence
         FROM own_portal.mapping_proposals p
         LEFT JOIN hotel a ON a.hotel_id = p.id_a
         LEFT JOIN hotel b ON b.hotel_id = p.id_b
         LEFT JOIN own_portal.mapping_proposal_evidence e
                ON e.entity_type = p.entity_type AND e.id_a = p.id_a AND e.id_b = p.id_b
         WHERE p.id IN ({...ids})"
    )
    .select_as()
    .await
}

/// A supplier's hotel in a hotel of ours. What the supplier does not say about it comes from our hotel.
#[derive(Clone, Debug, PartialEq, Serialize, db::FromRow)]
pub struct Member {
    #[serde(skip)]
    pub hotel_id: String,
    pub property_id: String,
    pub supplier: String,
    pub code: String,
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub address: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub city: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub country: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub postal_code: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub phone: String,
    /// Missing when the position is unknown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latitude: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub longitude: Option<f64>,
}

/// The members of these hotels of ours, those of one hotel in the order of their ids.
pub async fn members(hotel_ids: &[&str]) -> Result<Vec<Member>> {
    let hotel_ids = TextArray(hotel_ids);
    db::query!(
        "SELECT m.hotel_id, p.property_id, coalesce(s.code, '') AS supplier, coalesce(p.supplier_code, '') AS code,
                coalesce(nullif(p.name, ''), h.name, '') AS name, coalesce(p.address_line1, '') AS address,
                coalesce(nullif(p.city, ''), h.city, '') AS city,
                coalesce(nullif(p.country_code, ''), h.country_code, '') AS country,
                coalesce(p.postal_code, '') AS postal_code, coalesce(p.phone, '') AS phone,
                CASE WHEN abs(place.latitude) + abs(place.longitude) > 0 THEN place.latitude::float8 END AS latitude,
                CASE WHEN abs(place.latitude) + abs(place.longitude) > 0 THEN place.longitude::float8 END AS longitude
         FROM own_portal.hotel_members m
         JOIN own_portal.hotels h ON h.hotel_id = m.hotel_id
         JOIN own_portal.properties p ON p.property_id = m.property_id
         JOIN own_portal.suppliers s ON s.id = p.supplier_id
         CROSS JOIN LATERAL (
             SELECT CASE WHEN p.latitude + p.longitude IS NULL THEN h.latitude ELSE p.latitude END AS latitude,
                    CASE WHEN p.latitude + p.longitude IS NULL THEN h.longitude ELSE p.longitude END AS longitude
         ) place
         WHERE m.hotel_id = ANY({hotel_ids}::text[])
         ORDER BY m.hotel_id, p.property_id"
    )
    .select_as()
    .await
}
