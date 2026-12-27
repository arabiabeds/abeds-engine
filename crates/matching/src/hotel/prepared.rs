//! One property as the scorer reads it: its fields in comparable form and what the page and the
//! catalogue know about it.

use super::address::Address;
use super::building::Building;
use super::candidate::Candidate;
use super::country::Country;
use super::images;
use super::name::Name;
use super::phone::Phone;
use super::place::PlaceRef;
use super::scorer::Scorer;
use crate::room_list::RoomKey;
use crate::text::normalize_name;

/// What the scorer reads of a candidate whichever other it is paired with, worked out once.
/// Evidence that is empty or `None` was not found and counts neither way.
#[derive(Debug)]
pub(super) struct Prepared<'a> {
    pub candidate: &'a Candidate,
    pub name: Name,
    /// Normalised.
    pub city: String,
    pub country: Option<Country>,
    pub address: Address,
    /// Kept when it is not usable too: a neighbour contests a pair with whatever number it has.
    pub phone: Phone,
    /// Whether the number says anything about a pair: plausible, and no switchboard.
    pub phone_usable: bool,
    /// The position is one the supplier stamps on properties it could not locate.
    pub suspect: bool,
    /// Only the hashes that can identify a photograph.
    pub images: Vec<u64>,
    pub places: &'a [PlaceRef],
    pub building: Option<&'a Building>,
    pub rooms: &'a [RoomKey],
}

impl<'a> Prepared<'a> {
    pub(super) fn new(scorer: &Scorer<'a>, candidate: &'a Candidate) -> Self {
        let Scorer {
            catalogue, evidence, ..
        } = scorer;
        let id = &candidate.property_id;
        // Evidence is kept by property id, so a candidate without one has none.
        let evidence = evidence.filter(|_| !id.is_empty());
        let phone = Phone::new(&candidate.phone);
        let shared = |key: &str| catalogue.is_some_and(|catalogue| catalogue.shared_phones.contains(key));
        let suspect = |catalogue: &super::Catalogue| {
            candidate
                .position
                .is_some_and(|point| catalogue.suspect_coords.contains(&point.key()))
        };
        let photos = evidence.and_then(|evidence| evidence.images.get(id));
        let generic = catalogue.map(|catalogue| &catalogue.generic_images);
        Self {
            candidate,
            name: Name::new(&candidate.name),
            city: normalize_name(&candidate.city),
            country: Country::new(&candidate.country_code),
            address: Address::parse(&candidate.address),
            phone_usable: phone.is_plausible() && !phone.key().is_some_and(shared),
            phone,
            suspect: catalogue.is_some_and(suspect),
            images: photos.map_or_else(Vec::new, |hashes| images::telling(hashes, generic)),
            places: evidence
                .and_then(|evidence| evidence.places.get(id))
                .map_or(&[], Vec::as_slice),
            building: evidence
                .and_then(|evidence| evidence.buildings.get(id))
                .filter(|building| !building.id.is_empty()),
            rooms: evidence
                .and_then(|evidence| evidence.rooms.get(id))
                .map_or(&[], Vec::as_slice),
        }
    }
}
