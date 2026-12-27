//! The queue of the pairs of hotels, with what somebody needs to decide about a pair: the two hotels, where they are, how
//! the pair ranks among its rivals, and every member of both with what the matching run found about it.

use std::collections::{BTreeMap, HashMap};

use abeds_db::Result;
use abeds_db::hotel_proposals::{self, Evidence, Filter, Hotel, Member, Members, Pair, Ranking, Sort};
use abeds_db::mapping_proposals::Proposal;
use abeds_foundation::json;
use abeds_matching::EvidenceClass;
use abeds_matching::geo::Point;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::{beside_each_other, invalid, is_false, one_of};

/// What an operator narrows the queue by, in the words of the pages. An empty text and a zero narrow nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Selection<'a> {
    /// The two suppliers of the run that found a pair, as `source/target`.
    pub leg: &'a str,
    /// The strongest reason for a pair.
    pub class: &'a str,
    /// How a pair ranks among its rivals, and what the other members of the two hotels say.
    pub mutual: &'a str,
    pub members: &'a str,
    pub min_score: f64,
    /// Only pairs whose names are less alike than this.
    pub name_below: f64,
}

impl<'a> Selection<'a> {
    pub(crate) fn filter(self, status: &'a str) -> Result<Filter<'a>> {
        let class = if self.class.is_empty() {
            None
        } else {
            let class = EvidenceClass::parse(self.class);
            Some(class.ok_or_else(|| invalid("class", "unknown evidence class"))?)
        };
        Ok(Filter {
            status,
            leg: self.leg,
            signal: class.and_then(EvidenceClass::signal),
            other_signals: class.map(EvidenceClass::stronger).unwrap_or_default(),
            ranking: one_of("mutual", self.mutual, &Ranking::ALL, Ranking::name)?,
            members: one_of("members", self.members, &Members::ALL, Members::name)?,
            min_score: self.min_score,
            name_below: self.name_below,
        })
    }
}

#[derive(Debug, Serialize)]
pub struct HotelQueue {
    /// How many pairs the filter lets through.
    pub total: u64,
    pub returned: usize,
    pub offset: u64,
    pub proposals: Vec<HotelProposal>,
    pub facets: Facets,
}

#[derive(Debug, Serialize)]
pub struct HotelProposal {
    id: i64,
    entity_type: String,
    score: f64,
    signals: Vec<String>,
    /// The strongest of the signals.
    class: &'static str,
    status: String,
    #[serde(serialize_with = "json::whole_seconds")]
    created_at: Timestamp,
    #[serde(flatten, serialize_with = "beside_each_other")]
    sides: [Side; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    distance_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    evidence: Option<ShownEvidence>,
}

/// One hotel of a pair. One that is gone has nothing but its id.
#[derive(Debug, Serialize)]
struct Side {
    id: String,
    name: String,
    city: String,
    country: String,
    /// What the hotel itself says; 0 and 0 when it says nothing.
    latitude: f64,
    longitude: f64,
    star_rating: f64,
    /// Those of its first member.
    supplier: String,
    prop_code: String,
    effective_location: Location,
    members: Vec<SideMember>,
}

/// Where a hotel is put on the map.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Location {
    #[serde(skip_serializing_if = "Option::is_none")]
    latitude: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    longitude: Option<f64>,
    source: &'static str,
    label: String,
}

#[derive(Debug, Serialize)]
struct SideMember {
    #[serde(flatten)]
    member: Member,
    #[serde(rename = "distance_to_other_m", skip_serializing_if = "Option::is_none")]
    distance_m: Option<f64>,
    /// The run found the pair by this member.
    #[serde(skip_serializing_if = "is_false")]
    anchor: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    checks: Vec<Check>,
}

/// How a member compares with one of the other hotel's.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Check {
    /// The supplier and its code, as `supplier:code`.
    other: String,
    other_property: String,
    score: f64,
    #[serde(skip_serializing_if = "is_nothing")]
    distance_m: f64,
    #[serde(skip_serializing_if = "is_false")]
    anchor: bool,
    /// Why the two cannot be the same hotel.
    #[serde(skip_serializing_if = "String::is_empty")]
    veto: String,
    #[serde(skip_serializing_if = "is_false")]
    corroborated: bool,
}

#[derive(Debug, Serialize)]
struct ShownEvidence {
    leg: String,
    /// Which of the two hotels the run searched from.
    source_side: char,
    reached: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    rank: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    margin: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rev_rank: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rev_margin: Option<f64>,
    mutual: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    veto: Option<String>,
    #[serde(serialize_with = "json::whole_seconds")]
    annotated_at: Timestamp,
    detail: Box<RawValue>,
}

/// How many pairs of the status each value of a filter lets through, whatever the other filters say.
#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Facets {
    legs: BTreeMap<String, i64>,
    classes: BTreeMap<&'static str, i64>,
    mutual: BTreeMap<String, i64>,
    members: BTreeMap<String, i64>,
}

/// The part of the stored evidence that is about the members.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Detail {
    source_id: String,
    members: Vec<MemberPair>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct MemberPair {
    source_property: String,
    target_property: String,
    source_member: String,
    target_member: String,
    anchor: bool,
    score: f64,
    distance_m: f64,
    veto: String,
    corroborated: bool,
}

/// One page of the pairs with a status. Without a `sort` the best score comes first.
pub async fn hotel_queue(
    status: &str,
    selection: Selection<'_>,
    sort: &str,
    offset: u64,
    limit: u64,
) -> Result<HotelQueue> {
    let filter = selection.filter(status)?;
    let sort = one_of("sort", sort, &Sort::ALL, Sort::name)?.unwrap_or_default();
    let proposals = hotel_proposals::page(&filter, sort, offset, limit).await?;
    let ids: Vec<i64> = proposals.iter().map(|proposal| proposal.id).collect();
    let pairs = hotel_proposals::pairs(&ids).await?;
    let mut pairs: HashMap<i64, Pair> = pairs.into_iter().map(|pair| (pair.id, pair)).collect();

    let hotel_ids: Vec<&str> = proposals.iter().flat_map(|pair| [&*pair.id_a, &*pair.id_b]).collect();
    let mut members: HashMap<String, Vec<Member>> = HashMap::new();
    for member in hotel_proposals::members(&hotel_ids).await? {
        members.entry(member.hotel_id.clone()).or_default().push(member);
    }

    let proposals = proposals.into_iter().filter_map(|proposal| {
        let pair = pairs.remove(&proposal.id)?;
        Some(HotelProposal::new(proposal, pair, &members))
    });
    let proposals: Vec<HotelProposal> = proposals.collect();
    Ok(HotelQueue {
        total: hotel_proposals::count(&filter).await?,
        returned: proposals.len(),
        offset,
        proposals,
        facets: Facets::of(status).await?,
    })
}

impl HotelProposal {
    fn new(proposal: Proposal, pair: Pair, members: &HashMap<String, Vec<Member>>) -> Self {
        let detail = pair.evidence.as_ref().map(|evidence| evidence.detail.get());
        let detail: Detail = detail
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or_default();
        let (at_a, at_b) = (Location::of(pair.a.as_ref()), Location::of(pair.b.as_ref()));
        let side = |id: &str, hotel: Option<Hotel>, at: &Location, other: &Location| {
            let members = members.get(id).map_or(&[][..], Vec::as_slice);
            Side::new(id, hotel, at.clone(), members, |member| {
                SideMember::new(member.clone(), other, &detail.checks_of(id, &member.property_id))
            })
        };
        Self {
            class: EvidenceClass::of(&proposal.signals).label(),
            sides: [
                side(&proposal.id_a, pair.a, &at_a, &at_b),
                side(&proposal.id_b, pair.b, &at_b, &at_a),
            ],
            distance_m: pair.distance_m,
            evidence: pair
                .evidence
                .map(|evidence| ShownEvidence::new(evidence, &proposal.id_b)),
            id: proposal.id,
            entity_type: proposal.entity_type,
            score: proposal.score,
            signals: proposal.signals,
            status: proposal.status,
            created_at: proposal.created_at,
        }
    }
}

impl Side {
    fn new(
        id: &str,
        hotel: Option<Hotel>,
        effective_location: Location,
        members: &[Member],
        shown: impl Fn(&Member) -> SideMember,
    ) -> Self {
        let first = members.first();
        let hotel = hotel.unwrap_or_default();
        Self {
            id: id.to_owned(),
            name: hotel.name,
            city: hotel.city,
            country: hotel.country_code,
            latitude: hotel.latitude.unwrap_or_default(),
            longitude: hotel.longitude.unwrap_or_default(),
            star_rating: hotel.star_rating,
            supplier: first.map(|member| member.supplier.clone()).unwrap_or_default(),
            prop_code: first.map(|member| member.code.clone()).unwrap_or_default(),
            effective_location,
            members: members.iter().map(shown).collect(),
        }
    }
}

impl Location {
    /// The hotel's own position, or else the centre of its city.
    fn of(hotel: Option<&Hotel>) -> Self {
        let named = |parts: &[&str]| {
            let parts: Vec<&str> = parts.iter().copied().filter(|part| !part.is_empty()).collect();
            parts.join(", ")
        };
        let (at, source, label) = match hotel {
            Some(Hotel {
                name,
                city,
                country_code,
                latitude: Some(latitude),
                longitude: Some(longitude),
                ..
            }) if Point::new(*latitude, *longitude).is_some() => (
                Some((*latitude, *longitude)),
                "hotel",
                named(&[name, city, country_code]),
            ),
            Some(Hotel {
                city,
                country_code,
                centre_latitude: Some(latitude),
                centre_longitude: Some(longitude),
                ..
            }) => (
                Some((*latitude, *longitude)),
                "city_center",
                format!("City centre: {}", named(&[city, country_code])),
            ),
            _ => (None, "unavailable", "Location unavailable".to_owned()),
        };
        Self {
            latitude: at.map(|(latitude, _)| latitude),
            longitude: at.map(|(_, longitude)| longitude),
            source,
            label,
        }
    }

    fn point(&self) -> Option<Point> {
        Point::new(self.latitude?, self.longitude?)
    }
}

impl SideMember {
    fn new(member: Member, other: &Location, checks: &[Check]) -> Self {
        let at = member.latitude.zip(member.longitude);
        let at = at.and_then(|(latitude, longitude)| Point::new(latitude, longitude));
        Self {
            distance_m: at.zip(other.point()).map(|(at, other)| at.distance_m(other)),
            anchor: checks.iter().any(|check| check.anchor),
            checks: checks.to_vec(),
            member,
        }
    }
}

impl Detail {
    /// What was found about a member of one of the two hotels, seen from its side.
    fn checks_of(&self, hotel_id: &str, property_id: &str) -> Vec<Check> {
        let is_source = self.source_id == hotel_id;
        let checks = self.members.iter().cloned().filter_map(|pair| {
            let (own, other_property, other) = if is_source {
                (pair.source_property, pair.target_property, pair.target_member)
            } else {
                (pair.target_property, pair.source_property, pair.source_member)
            };
            (own == property_id).then_some(Check {
                other,
                other_property,
                score: pair.score,
                distance_m: pair.distance_m,
                anchor: pair.anchor,
                veto: pair.veto,
                corroborated: pair.corroborated,
            })
        });
        checks.collect()
    }
}

impl ShownEvidence {
    fn new(evidence: Evidence, id_b: &str) -> Self {
        Self {
            source_side: if evidence.source_id == id_b { 'b' } else { 'a' },
            leg: evidence.leg,
            reached: evidence.reached,
            rank: evidence.rank,
            margin: evidence.margin,
            rev_rank: evidence.rev_rank,
            rev_margin: evidence.rev_margin,
            mutual: evidence.mutual,
            veto: evidence.member_veto,
            annotated_at: evidence.annotated_at,
            detail: evidence.detail,
        }
    }
}

impl Facets {
    async fn of(status: &str) -> Result<Self> {
        let mut facets = Self::default();
        for group in hotel_proposals::groups(status).await? {
            let class = EvidenceClass::of(&group.signals).label();
            *facets.classes.entry(class).or_default() += group.pairs;
            *facets.mutual.entry(group.ranking).or_default() += group.pairs;
            if !group.leg.is_empty() {
                *facets.legs.entry(group.leg).or_default() += group.pairs;
            }
            if !group.members.is_empty() {
                *facets.members.entry(group.members).or_default() += group.pairs;
            }
        }
        Ok(facets)
    }
}

fn is_nothing(distance: &f64) -> bool {
    *distance == 0.0
}
