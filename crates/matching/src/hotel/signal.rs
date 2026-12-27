//! The names of the evidence a score rests on.

/// A piece of evidence the scorer found. Stored with a proposal by its label.
///
/// A signal says what was seen, not what it did to the score: it stays when a later cap overturns
/// it, and [`SameBuilding`](Self::SameBuilding) fires whether or not it raised anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Signal {
    /// A code a supplier declares names the other record.
    ExternalCode,
    /// A code read out of one record's content names the other.
    SourceRef,
    Giata,
    /// The name score is high enough to act on. Below that the name still counts in the blend.
    Name,
    /// The names agree once transliteration variants are folded.
    TranslitName,
    Distance,
    /// The house numbers agree; the streets may differ.
    Address,
    /// The cities are one by their names, or by what earlier merges have shown.
    City,
    Country,
    PostalCode,
    Star,
    Phone,
    /// A distinctive word both names carry settles the pair.
    Conclusive,
    /// One name at one door.
    IdenticalNameClose,
    /// The names agree once a trailing chain name is cut.
    BrandSuffix,
    /// Strong names at one door, with one house number and street.
    AddressCorroborated,
    /// One number, at most 2 km apart, whatever the names say.
    PhoneCorroborated,
    /// One name and one number, up to a city apart.
    IdenticalNamePhone,
    /// Enough shared photographs for a merge.
    ImageMatch,
    /// One shared photograph, or several of a doubtful pair.
    ImageMatchWeak,
    /// Google resolves both to one place, and every guard holds.
    PlaceSame,
    /// One place, from a source we trust less or where a guard does not hold.
    PlaceSameWeak,
    /// Both lie in one footprint.
    SameBuilding,
    /// The shared footprint raised the score.
    SameBuildingName,
    /// Google resolves the two to two places.
    PlaceConflict,
    /// The room lists match, and every guard holds.
    RoomsMatch,
    /// The room lists match, but a guard does not hold.
    RoomsMatchWeak,
    /// The names number two different units.
    UnitConflict,
    /// A side has no position.
    NoCoordinates,
    /// A side sits on a position its supplier stamps on what it could not locate.
    SuspectCoordinates,
}

impl Signal {
    /// The stored name. The rows already written carry it, so it is never changed.
    pub fn label(self) -> &'static str {
        match self {
            Self::ExternalCode => "external_code",
            Self::SourceRef => "source_ref",
            Self::Giata => "giata",
            Self::Name => "name",
            Self::TranslitName => "translit_name",
            Self::Distance => "distance",
            Self::Address => "address",
            Self::City => "city",
            Self::Country => "country",
            Self::PostalCode => "postal_code",
            Self::Star => "star",
            Self::Phone => "phone",
            Self::Conclusive => "conclusive",
            Self::IdenticalNameClose => "identical_name_close",
            Self::BrandSuffix => "brand_suffix",
            Self::AddressCorroborated => "address_corroborated",
            Self::PhoneCorroborated => "phone_corroborated",
            Self::IdenticalNamePhone => "identical_name_phone",
            Self::ImageMatch => "image_match",
            Self::ImageMatchWeak => "image_match_weak",
            Self::PlaceSame => "place_same",
            Self::PlaceSameWeak => "place_same_weak",
            Self::SameBuilding => "same_building",
            Self::SameBuildingName => "same_building_name",
            Self::PlaceConflict => "place_conflict",
            Self::RoomsMatch => "rooms_match",
            Self::RoomsMatchWeak => "rooms_match_weak",
            Self::UnitConflict => "unit_conflict",
            Self::NoCoordinates => "no_coordinates",
            Self::SuspectCoordinates => "suspect_coordinates",
        }
    }
}
