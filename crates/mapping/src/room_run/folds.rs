//! The rooms that one supplier lists several times.

use abeds_db::canonical_merges::Entity;
use abeds_db::mapping_proposals::{self, Found};
use abeds_db::room_candidates::{self, Group};
use abeds_db::{Error, Result};
use abeds_matching::room::{RoomProposal, RoomRow, Survivors, board_variants, candidates, same_names, similar_names};
use laravel::task;

use super::report::{GroupLine, PairLine, write};
use super::{Folded, PAGE, Progress, RoomRun, RoomRunTally, RoomStep, row};
use crate::automatic::{self, Purpose};

/// Why two names are not near enough to each other.
const BELOW: &str = "below";

/// The hotels of some suppliers, a page after the other.
struct Pages<'a> {
    suppliers: &'a [String],
    after: String,
    left: i64,
}

/// The rooms of one hotel of a supplier.
struct Property {
    id: String,
    rooms: Vec<RoomRow>,
}

impl RoomRun {
    pub(super) async fn fold(
        &self,
        purpose: &mut Purpose<'_>,
        tally: &mut RoomRunTally,
        progress: Progress<'_>,
    ) -> Result<()> {
        let folds = &self.folds;
        let mut pages = self.pages(&folds.by_rate_code);
        while let Some(hotels) = pages.next().await? {
            let groups = room_candidates::rate_code_groups(&hotels).await?;
            tally.by_rate_code.hotels += hotels.len();
            self.groups("rate_code_group", groups, purpose, &mut tally.by_rate_code)
                .await?;
            progress("by_rate_code", RoomStep::Fold(&tally.by_rate_code));
        }
        let mut pages = self.pages(&folds.identical);
        while let Some(hotels) = pages.next().await? {
            let groups = room_candidates::identical_groups(&hotels).await?;
            tally.identical.hotels += hotels.len();
            self.groups("identical_group", groups, purpose, &mut tally.identical)
                .await?;
            progress("identical", RoomStep::Fold(&tally.identical));
        }
        let mut pages = self.pages(&folds.by_name);
        while let Some(hotels) = pages.next().await? {
            self.names(&hotels, purpose, &mut tally.by_name).await?;
            progress("by_name", RoomStep::Fold(&tally.by_name));
        }
        let mut pages = self.pages(&folds.by_board);
        while let Some(hotels) = pages.next().await? {
            let mut groups = Vec::new();
            for property in properties(&hotels).await? {
                let candidates = candidates(&property.rooms);
                let variants = board_variants(&candidates).into_iter();
                groups.extend(variants.map(|group| Group {
                    hotel_id: property.hotel_id().to_owned(),
                    property_id: property.id.clone(),
                    name: group.name,
                    room_ids: group.room_ids.into_iter().map(str::to_owned).collect(),
                }));
            }
            tally.by_board.hotels += hotels.len();
            self.groups("board_group", groups, purpose, &mut tally.by_board).await?;
            progress("by_board", RoomStep::Fold(&tally.by_board));
        }
        Ok(())
    }

    fn pages<'a>(&self, suppliers: &'a [String]) -> Pages<'a> {
        Pages {
            suppliers,
            after: String::new(),
            left: self.folds.limit.unwrap_or(i64::MAX),
        }
    }

    async fn groups(
        &self,
        kind: &'static str,
        groups: Vec<Group>,
        purpose: &mut Purpose<'_>,
        folded: &mut Folded,
    ) -> Result<()> {
        folded.groups += groups.len();
        if let Purpose::DryRun(file) = purpose {
            for group in &groups {
                let line = GroupLine {
                    kind,
                    hotel_id: &group.hotel_id,
                    property_id: &group.property_id,
                    name: &group.name,
                    room_ids: group.room_ids.iter().map(String::as_str).collect(),
                };
                write(*file, &line)?;
                folded.merges.merged += 1;
                folded.absorbed += group.room_ids.len() - 1;
            }
            return Ok(());
        }
        let merge = async |group: Group| Ok::<_, Error>(automatic::merge_rooms(&group.room_ids).await);
        for merged in task::map(groups, self.workers, merge).await? {
            folded.merges.count(merged.as_ref().err().copied());
            folded.absorbed += merged.map_or(0, |merge| merge.absorbed.len());
        }
        Ok(())
    }

    /// Folds the rooms with one name, and then those with nearly one name.
    async fn names(&self, hotels: &[String], purpose: &mut Purpose<'_>, folded: &mut Folded) -> Result<()> {
        folded.hotels += hotels.len();
        let properties = properties(hotels).await?;
        let similar_from = self.folds.similar_from;
        if let Purpose::DryRun(file) = purpose {
            for property in &properties {
                let candidates = candidates(&property.rooms);
                for group in same_names(&candidates) {
                    folded.groups += 1;
                    folded.merges.merged += 1;
                    folded.absorbed += group.room_ids.len() - 1;
                    let line = GroupLine {
                        kind: "name_group",
                        hotel_id: property.hotel_id(),
                        property_id: &property.id,
                        name: &group.name,
                        room_ids: group.room_ids,
                    };
                    write(*file, &line)?;
                }
                for pair in similar_names(&candidates) {
                    let is_enough = pair.score >= similar_from;
                    folded.pairs += 1;
                    folded.absorbed += usize::from(is_enough);
                    folded.merges.count((!is_enough).then_some(BELOW));
                    write(*file, &PairLine::of(&pair, is_enough, is_enough))?;
                }
            }
            return Ok(());
        }
        let merge = async |property: Property| Ok::<_, Error>(property.fold_names(similar_from).await);
        for of_property in task::map(properties, self.workers, merge).await? {
            folded.add(of_property);
        }
        Ok(())
    }
}

impl Pages<'_> {
    async fn next(&mut self) -> Result<Option<Vec<String>>> {
        if self.left <= 0 || self.suppliers.is_empty() {
            return Ok(None);
        }
        let page = room_candidates::next_properties(self.suppliers, &self.after, self.left.min(PAGE)).await?;
        self.left -= PAGE;
        Ok(page.last().cloned().map(|last| {
            self.after = last;
            page
        }))
    }
}

async fn properties(ids: &[String]) -> Result<Vec<Property>> {
    let mut properties: Vec<Property> = Vec::new();
    for mut room in room_candidates::of_properties(ids).await? {
        let id = std::mem::take(&mut room.property_id);
        match properties.last_mut() {
            Some(property) if property.id == id => property.rooms.push(row(room)),
            _ => properties.push(Property {
                id,
                rooms: vec![row(room)],
            }),
        }
    }
    Ok(properties)
}

impl Property {
    /// The hotel of ours that it belongs to.
    fn hotel_id(&self) -> &str {
        &self.rooms[0].canonical_hotel_id
    }

    async fn fold_names(&self, similar_from: f64) -> Folded {
        let mut folded = Folded::default();
        let mut survivors = Survivors::default();
        let candidates = candidates(&self.rooms);
        for group in same_names(&candidates) {
            folded.groups += 1;
            let ids: Vec<String> = group.room_ids.iter().map(|id| (*id).to_owned()).collect();
            let merged = automatic::merge_rooms(&ids).await;
            folded.merges.count(merged.as_ref().err().copied());
            if let Ok(merge) = merged {
                folded.absorbed += merge.absorbed.len();
                for absorbed in &merge.absorbed {
                    survivors.absorbed(absorbed, &merge.survivor_id);
                }
            }
        }
        for pair in similar_names(&candidates) {
            folded.pairs += 1;
            if pair.score < similar_from {
                folded.merges.count(Some(BELOW));
                continue;
            }
            // A room can have two names, and then the first fold may have made one room of the two already.
            let Some((a, b)) = survivors.pair(pair.id_a, pair.id_b) else {
                continue;
            };
            let reason = merge_pair(&pair, (a.min(b), a.max(b))).await;
            folded.absorbed += usize::from(reason.is_none());
            folded.merges.count(reason);
        }
        folded
    }
}

/// The pair goes through the queue like any other, so that it can be looked up later why the two are one.
async fn merge_pair(pair: &RoomProposal<'_>, (id_a, id_b): (&str, &str)) -> Option<&'static str> {
    let found = Found {
        id_a,
        id_b,
        score: pair.score,
        signals: pair.signals.iter().map(|signal| signal.label()).collect(),
    };
    match mapping_proposals::propose(Entity::Room, &[found]).await {
        Ok(()) => automatic::merge(Entity::Room, (id_a, id_b)).await,
        Err(error) => Some(automatic::failed(&error, &[id_a, id_b])),
    }
}

impl Folded {
    fn add(&mut self, other: Self) {
        self.hotels += other.hotels;
        self.groups += other.groups;
        self.pairs += other.pairs;
        self.absorbed += other.absorbed;
        self.merges.add(other.merges);
    }
}
