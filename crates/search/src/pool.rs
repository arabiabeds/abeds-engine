//! The offers of one supplier call, in one compact copy.
//!
//! A search holds its offers for as long as a later page or a quote may ask for them, so their size
//! decides what a held search costs. The pool therefore keeps a few long lists instead of many
//! small allocations per offer:
//!
//! ```text
//! texts         every distinct text once, end to end; a row names it by number
//! rows          one row of fixed size per offer, in arrival order
//! penalties, tax_lines, remarks, beds, room_indexes, states
//!               the variable parts of all rows, end to end; a row stores where its part ends
//! by_hotel      row numbers, grouped by hotel
//! by_id         rows and their further bed options, by the hash of their id
//! ```
//!
//! [`PoolBuilder`] fills the lists; a finished [`Pool`] never changes. An [`Offer`] is put together
//! again only when it is read.

use std::hash::BuildHasher;

use hashbrown::{DefaultHashBuilder, HashTable};
use jiff::Timestamp;

use crate::catalogue::Candidates;
use crate::offer::{BedOption, Board, CancelPenalty, Confirmation, Offer, Refundability, TaxLine};
use crate::text::lower_case;

/// The offers of one supplier call, each kept once: what pages are built from and what a quote looks
/// its offer up in. Every distinct text is stored once and a row names it by number, so an
/// offer takes tens of bytes instead of the kilobytes its expanded forms take.
pub struct Pool {
    /// Random, and the first half of every id minted for this pool.
    key: u64,
    texts: Texts,
    /// In the order the offers arrived.
    rows: Vec<Row>,
    penalties: Vec<PenaltyRow>,
    tax_lines: Vec<TaxRow>,
    remarks: Vec<TextId>,
    beds: Vec<BedRow>,
    room_indexes: Vec<u8>,
    /// The supplier's own state of every offer and of its further bed options, end to end.
    states: Vec<u8>,
    /// Row numbers grouped by hotel.
    by_hotel: Vec<u32>,
    /// The hotels with offers, in the order of the candidates. A call covers a few of a search's hotels, so
    /// the others take no place.
    hotels: Vec<HotelRows>,
    /// Holds places only; the ids themselves are in `texts`.
    by_id: HashTable<Handle>,
    /// Used for the ids and for the builder's table of known texts.
    hasher: DefaultHashBuilder,
}

/// What an id names: a row, and which of its bed options. 0 is the default bed, which is the offer
/// itself.
#[derive(Clone, Copy)]
struct Handle {
    row: u32,
    bed: u32,
}

/// A hotel of the pool and the end of its part of `by_hotel`.
struct HotelRows {
    /// Its place among the candidates.
    hotel: u32,
    /// Its own id, for a quote: by then the candidates are gone.
    id: TextId,
    end: u32,
}

/// An offer looked up by its id.
#[derive(Debug, PartialEq)]
pub struct Found<'a> {
    pub offer: Offer<'a>,
    /// Our own hotel behind the offer's property.
    pub hotel_id: &'a str,
    /// Which of the offer's bed options the id names; 0 for the offer's own id. A bed option is the
    /// same rate at the same price and terms.
    pub bed: usize,
    /// What the supplier needs to quote the offer with this bed.
    pub state: &'a [u8],
}

/// The number of a text in `Texts`.
type TextId = u32;

struct Row {
    total_amount: f64,
    supplier_code: TextId,
    property_id: TextId,
    source_room_id: TextId,
    room_name: TextId,
    rate_id: TextId,
    offer_id: TextId,
    currency: TextId,
    board_name: TextId,
    ends: Ends,
    /// In seconds since 1970; `i64::MAX` when the supplier does not say.
    expires_at: i64,
    refundable: bool,
    refundability: Option<Refundability>,
    confirmation: Option<Confirmation>,
    board: Option<Board>,
}

/// Where a row's part of each shared list ends. It starts where the previous row's ends, so rows
/// are never removed or reordered.
#[derive(Clone, Copy, Default)]
struct Ends {
    penalties: u32,
    tax_lines: u32,
    remarks: u32,
    beds: u32,
    room_indexes: u32,
    states: u32,
}

struct PenaltyRow {
    amount: f64,
    percent: f64,
    start: TextId,
    end: TextId,
    currency: TextId,
    nights: u32,
}

struct TaxRow {
    amount: f64,
    local_amount: f64,
    kind: TextId,
    name: TextId,
    description: TextId,
    currency: TextId,
    local_currency: TextId,
    tax_type: TextId,
    category: TextId,
    included: bool,
}

struct BedRow {
    rate_id: TextId,
    description: TextId,
    /// Where the state of this bed ends. It starts where the previous bed's ends, and the first one
    /// is the offer's own.
    state_end: u32,
}

impl Pool {
    /// Appends the offers of the `hotel`-th candidate in the order in which they arrived,
    /// only those of `suppliers` when it names any. That order is part of the answer: the first of
    /// two equal offers wins.
    pub(crate) fn offers<'a>(&'a self, hotel: usize, suppliers: &[String], into: &mut Vec<Offer<'a>>) {
        let Ok(at) = self.hotels.binary_search_by_key(&hotel, |rows| rows.hotel as usize) else {
            return;
        };
        let is_wanted = |row: usize| {
            suppliers.is_empty() || suppliers.contains(&lower_case(self.texts.get(self.rows[row].supplier_code)))
        };
        let rows = self.rows_of(at).iter().map(|&row| row as usize);
        into.extend(rows.filter(|&row| is_wanted(row)).map(|row| self.offer(row)));
    }

    /// The suppliers of every hotel's offers, by the hotel's place among the candidates. A pair can come
    /// more than once.
    pub(crate) fn suppliers(&self) -> impl Iterator<Item = (&str, u32)> {
        self.hotels
            .iter()
            .enumerate()
            .flat_map(|(at, &HotelRows { hotel, .. })| {
                let codes = self
                    .rows_of(at)
                    .iter()
                    .map(|&row| self.rows[row as usize].supplier_code);
                let codes = codes.scan(None, |last, code| {
                    Some((last.replace(code) != Some(code)).then_some(code))
                });
                let named = codes.flatten().map(|code| self.texts.get(code));
                named.filter(|code| !code.is_empty()).map(move |code| (code, hotel))
            })
    }

    /// The property and the room of every offer. The same pair comes again when an offer of another
    /// room was between its offers.
    pub(crate) fn offered(&self) -> impl Iterator<Item = (&str, &str)> {
        let rooms = self
            .rows
            .chunk_by(|a, b| (a.property_id, a.source_room_id) == (b.property_id, b.source_room_id));
        rooms.map(|rows| {
            (
                self.texts.get(rows[0].property_id),
                self.texts.get(rows[0].source_room_id),
            )
        })
    }

    /// The offer or bed option with this id, and the state it was registered with.
    pub fn find(&self, id: &str) -> Option<Found<'_>> {
        let is_it = |&handle: &Handle| self.id(handle) == id;
        let &Handle { row, bed } = self.by_id.find(self.hasher.hash_one(id), is_it)?;
        let (row, bed) = (row as usize, bed as usize);
        let from = self.starts(row);
        let beds = range(&self.beds, from.beds, self.rows[row].ends.beds);
        let start = bed.checked_sub(1).map_or(from.states, |bed| beds[bed].state_end);
        let end = beds.get(bed).map_or(self.rows[row].ends.states, |bed| bed.state_end);
        let place = self.by_hotel.iter().position(|&other| other as usize == row)?;
        let hotel = self.hotels.partition_point(|rows| rows.end as usize <= place);
        Some(Found {
            offer: self.offer(row),
            hotel_id: self.texts.get(self.hotels[hotel].id),
            bed,
            state: range(&self.states, start, end),
        })
    }

    fn id(&self, handle: Handle) -> &str {
        let row = &self.rows[handle.row as usize];
        let id = match handle.bed {
            0 => row.offer_id,
            bed => self.beds[(self.starts(handle.row as usize).beds + bed) as usize].rate_id,
        };
        self.texts.get(id)
    }

    /// The rows of the hotel at this place in `hotels`.
    fn rows_of(&self, at: usize) -> &[u32] {
        let start = at.checked_sub(1).map_or(0, |at| self.hotels[at].end);
        range(&self.by_hotel, start, self.hotels[at].end)
    }

    /// Whether a text can be the id of an offer: 32 hex digits. A supplier's own code never looks
    /// like that.
    pub fn is_id(text: &str) -> bool {
        Self::key_of(text).is_some()
    }

    /// The key in an id that [`PoolBuilder::new_id`] minted; `None` for any other text.
    pub(crate) fn key_of(id: &str) -> Option<u64> {
        let is_minted = id.len() == 32 && id.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        is_minted.then(|| u64::from_str_radix(&id[..16], 16).ok())?
    }

    pub(crate) fn key(&self) -> u64 {
        self.key
    }

    /// How many ids a client can quote: one per offer and one per further bed option.
    pub(crate) fn ids(&self) -> usize {
        self.by_id.len()
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    fn starts(&self, row: usize) -> Ends {
        row.checked_sub(1).map_or_else(Ends::default, |row| self.rows[row].ends)
    }

    /// Puts an offer together again: new lists, but texts borrowed from the pool.
    fn offer(&self, index: usize) -> Offer<'_> {
        let (row, from) = (&self.rows[index], self.starts(index));
        let text = |id| self.texts.get(id);
        let penalties = range(&self.penalties, from.penalties, row.ends.penalties);
        let tax_lines = range(&self.tax_lines, from.tax_lines, row.ends.tax_lines);
        let remarks = range(&self.remarks, from.remarks, row.ends.remarks);
        let beds = range(&self.beds, from.beds, row.ends.beds);
        Offer {
            supplier_code: text(row.supplier_code),
            property_id: text(row.property_id),
            source_room_id: text(row.source_room_id),
            room_name: text(row.room_name),
            rate_id: text(row.rate_id),
            offer_id: text(row.offer_id),
            refundable: row.refundable,
            refundability: row.refundability,
            total_amount: row.total_amount,
            currency: text(row.currency),
            confirmation: row.confirmation,
            board: row.board,
            board_name: text(row.board_name),
            expires_at: Timestamp::from_second(row.expires_at).ok(),
            cancel_penalties: penalties
                .iter()
                .map(|p| CancelPenalty {
                    start: text(p.start),
                    end: text(p.end),
                    amount: p.amount,
                    percent: p.percent,
                    nights: p.nights,
                    currency: text(p.currency),
                })
                .collect(),
            tax_lines: tax_lines
                .iter()
                .map(|line| TaxLine {
                    kind: text(line.kind),
                    name: text(line.name),
                    description: text(line.description),
                    amount: line.amount,
                    currency: text(line.currency),
                    included: line.included,
                    local_amount: line.local_amount,
                    local_currency: text(line.local_currency),
                    tax_type: text(line.tax_type),
                    category: text(line.category),
                })
                .collect(),
            remarks: remarks.iter().map(|&id| text(id)).collect(),
            room_indexes: range(&self.room_indexes, from.room_indexes, row.ends.room_indexes).to_vec(),
            bed_options: beds
                .iter()
                .map(|bed| BedOption {
                    rate_id: text(bed.rate_id),
                    description: text(bed.description),
                })
                .collect(),
        }
    }
}

/// Where entry `index` starts in a list of ends.
fn before(ends: &[u32], index: usize) -> u32 {
    index.checked_sub(1).map_or(0, |index| ends[index])
}

fn range<T>(all: &[T], from: u32, to: u32) -> &[T] {
    &all[from as usize..to as usize]
}

/// Collects the offers of one supplier call. It holds the tables that only collecting needs;
/// [`finish`](Self::finish) drops them.
pub struct PoolBuilder<'c> {
    pool: Pool,
    candidates: &'c Candidates,
    /// The hotel of every row, by its place among the candidates.
    hotels: Vec<u32>,
    /// Finds the number of a text that is already stored.
    known: HashTable<TextId>,
}

impl<'c> PoolBuilder<'c> {
    pub fn new(candidates: &'c Candidates) -> Self {
        Self {
            pool: Pool {
                key: random(),
                texts: Texts::default(),
                rows: Vec::new(),
                penalties: Vec::new(),
                tax_lines: Vec::new(),
                remarks: Vec::new(),
                beds: Vec::new(),
                room_indexes: Vec::new(),
                states: Vec::new(),
                by_hotel: Vec::new(),
                hotels: Vec::new(),
                by_id: HashTable::new(),
                hasher: DefaultHashBuilder::default(),
            },
            candidates,
            hotels: Vec::new(),
            known: HashTable::new(),
        }
    }

    /// A new id for an offer or a bed option of this pool. It says which pool to look in, so an offer
    /// is found without asking every pool. The other half is random, so an id cannot be guessed from
    /// another one.
    pub fn new_id(&self) -> String {
        format!("{:016x}{:016x}", self.pool.key, random())
    }

    /// Keeps an offer and the supplier states its quotes need: the offer's own first, then one for
    /// each further bed option.
    ///
    /// An offer for a property we did not ask for is dropped, and so is one with an amount that is no
    /// number: it can neither be compared nor shown, and in Go it fails the whole answer.
    ///
    /// # Panics
    ///
    /// When there is not one state per bed option, or not one for an offer without any. A bed that
    /// is quoted with another one's state would book the wrong bed.
    pub fn add(&mut self, offer: &Offer, states: &[&[u8]]) {
        assert_eq!(states.len(), offer.bed_options.len().max(1), "one state per bed option");
        let Some(&hotel) = self.candidates.hotel_of.get(offer.property_id) else {
            return;
        };
        if !has_numbers(offer) {
            return;
        }
        for penalty in &offer.cancel_penalties {
            let row = PenaltyRow {
                amount: penalty.amount,
                percent: penalty.percent,
                start: self.text(penalty.start),
                end: self.text(penalty.end),
                currency: self.text(penalty.currency),
                nights: penalty.nights,
            };
            self.pool.penalties.push(row);
        }
        for line in &offer.tax_lines {
            let row = TaxRow {
                amount: line.amount,
                local_amount: line.local_amount,
                kind: self.text(line.kind),
                name: self.text(line.name),
                description: self.text(line.description),
                currency: self.text(line.currency),
                local_currency: self.text(line.local_currency),
                tax_type: self.text(line.tax_type),
                category: self.text(line.category),
                included: line.included,
            };
            self.pool.tax_lines.push(row);
        }
        for remark in &offer.remarks {
            let remark = self.text(remark);
            self.pool.remarks.push(remark);
        }
        for (bed, state) in offer.bed_options.iter().zip(states) {
            self.pool.states.extend_from_slice(state);
            let row = BedRow {
                rate_id: self.text(bed.rate_id),
                description: self.text(bed.description),
                state_end: number(self.pool.states.len()),
            };
            self.pool.beds.push(row);
        }
        if offer.bed_options.is_empty() {
            self.pool.states.extend_from_slice(states[0]);
        }
        self.pool.room_indexes.extend_from_slice(&offer.room_indexes);
        // The row comes last: its `ends` close the parts pushed above.
        let row = Row {
            total_amount: offer.total_amount,
            supplier_code: self.text(offer.supplier_code),
            property_id: self.text(offer.property_id),
            source_room_id: self.text(offer.source_room_id),
            room_name: self.text(offer.room_name),
            rate_id: self.text(offer.rate_id),
            offer_id: self.text(offer.offer_id),
            currency: self.text(offer.currency),
            board_name: self.text(offer.board_name),
            ends: Ends {
                penalties: number(self.pool.penalties.len()),
                tax_lines: number(self.pool.tax_lines.len()),
                remarks: number(self.pool.remarks.len()),
                beds: number(self.pool.beds.len()),
                room_indexes: number(self.pool.room_indexes.len()),
                states: number(self.pool.states.len()),
            },
            expires_at: offer.expires_at.map_or(i64::MAX, Timestamp::as_second),
            refundable: offer.refundable,
            refundability: offer.refundability,
            confirmation: offer.confirmation,
            board: offer.board,
        };
        self.pool.rows.push(row);
        self.hotels.push(hotel);
    }

    /// Groups the offers by hotel and gives back the memory only the collecting needed.
    pub fn finish(mut self) -> Pool {
        let mut rows: Vec<u32> = (0..number(self.hotels.len())).collect();
        // A stable sort, so that a hotel's offers stay in their order of arrival.
        rows.sort_by_key(|&row| self.hotels[row as usize]);
        let mut end = 0;
        while let Some(&first) = rows.get(end) {
            let hotel = self.hotels[first as usize];
            end += rows[end..].partition_point(|&row| self.hotels[row as usize] == hotel);
            let id = self.text(&self.candidates.hotels[hotel as usize].hotel_id);
            let end = number(end);
            self.pool.hotels.push(HotelRows { hotel, id, end });
        }
        let mut pool = self.pool;
        pool.by_hotel = rows;

        // The first bed option is the offer itself.
        let handles = (0..pool.rows.len()).flat_map(|row| {
            let beds = pool.rows[row].ends.beds - pool.starts(row).beds;
            (0..beds.max(1)).map(move |bed| Handle { row: number(row), bed })
        });
        // An empty id names nothing: test mode has no offer ids.
        let handles: Vec<Handle> = handles.filter(|&handle| !pool.id(handle).is_empty()).collect();
        let mut by_id = HashTable::with_capacity(handles.len());
        for handle in handles {
            // Ids are never given out twice, so nothing looks for an equal one.
            let hash = |&handle: &Handle| pool.hasher.hash_one(pool.id(handle));
            by_id.insert_unique(hash(&handle), handle, hash);
        }
        pool.by_id = by_id;
        // A list that grew by doubling can be almost half empty.
        pool.texts.bytes.shrink_to_fit();
        pool.texts.ends.shrink_to_fit();
        pool.rows.shrink_to_fit();
        pool.penalties.shrink_to_fit();
        pool.tax_lines.shrink_to_fit();
        pool.remarks.shrink_to_fit();
        pool.beds.shrink_to_fit();
        pool.room_indexes.shrink_to_fit();
        pool.states.shrink_to_fit();
        pool.hotels.shrink_to_fit();
        pool
    }

    /// The number of a text, storing it the first time.
    fn text(&mut self, text: &str) -> TextId {
        let Pool { texts, hasher, .. } = &mut self.pool;
        let hash = hasher.hash_one(text);
        if let Some(&id) = self.known.find(hash, |&id| texts.get(id) == text) {
            return id;
        }
        let id = texts.push(text);
        self.known.insert_unique(hash, id, |&id| hasher.hash_one(texts.get(id)));
        id
    }
}

fn random() -> u64 {
    getrandom::u64().expect("the system has random numbers")
}

fn has_numbers(offer: &Offer) -> bool {
    let penalties = offer.cancel_penalties.iter().flat_map(|p| [p.amount, p.percent]);
    let taxes = offer.tax_lines.iter().flat_map(|line| [line.amount, line.local_amount]);
    let mut amounts = penalties.chain(taxes).chain([offer.total_amount]);
    amounts.all(f64::is_finite)
}

/// Texts end to end, named by their position: one allocation for all of them instead of one each.
#[derive(Default)]
struct Texts {
    bytes: String,
    ends: Vec<u32>,
}

impl Texts {
    fn get(&self, id: TextId) -> &str {
        &self.bytes[before(&self.ends, id as usize) as usize..self.ends[id as usize] as usize]
    }

    fn push(&mut self, text: &str) -> TextId {
        self.bytes.push_str(text);
        self.ends.push(number(self.bytes.len()));
        number(self.ends.len() - 1)
    }
}

/// A search is bounded far below this; passing it is a bug, never a wrong offer.
fn number(length: usize) -> u32 {
    u32::try_from(length).expect("a search holds less than 4 GB")
}

#[cfg(test)]
mod tests {
    use hashbrown::HashMap;

    use super::*;

    fn offer<'a>(property_id: &'a str, offer_id: &'a str) -> Offer<'a> {
        Offer {
            property_id,
            offer_id,
            supplier_code: "Juniper",
            total_amount: 120.5,
            currency: "EUR",
            refundable: true,
            refundability: Some(Refundability::PartiallyRefundable),
            confirmation: Some(Confirmation::OnRequest),
            board: Some(Board::HalfBoard),
            expires_at: Some(Timestamp::from_second(1_800_000_000).unwrap()),
            cancel_penalties: vec![CancelPenalty {
                start: "2027-01-01T00:00:00Z",
                amount: 20.0,
                ..Default::default()
            }],
            tax_lines: vec![
                TaxLine {
                    kind: "tax",
                    amount: 3.0,
                    included: true,
                    ..Default::default()
                };
                2
            ],
            remarks: vec!["Late arrival: call the hotel"],
            room_indexes: vec![1, 2],
            bed_options: vec![
                BedOption {
                    rate_id: offer_id,
                    description: "1 King Bed",
                },
                BedOption {
                    rate_id: "twin",
                    description: "2 Twin Beds",
                },
            ],
            ..Default::default()
        }
    }

    fn plain<'a>(property_id: &'a str, offer_id: &'a str) -> Offer<'a> {
        Offer {
            property_id,
            offer_id,
            supplier_code: "expedia",
            ..Default::default()
        }
    }

    fn hotel(id: &str) -> crate::catalogue::Candidate {
        crate::catalogue::Candidate {
            hotel_id: id.into(),
            ..Default::default()
        }
    }

    fn pool(offers: &[(Offer, &[&[u8]])]) -> Pool {
        let candidates = Candidates {
            hotels: ["H1", "H2", "H3"].map(hotel).into(),
            hotel_of: [("jp:1", 0), ("jp:3", 2), ("ex:3", 2)]
                .map(|(property, hotel)| (property.into(), hotel))
                .into(),
            fallback_of: HashMap::new(),
        };
        let mut builder = PoolBuilder::new(&candidates);
        for (offer, states) in offers {
            builder.add(offer, states);
        }
        builder.finish()
    }

    fn offers<'a>(pool: &'a Pool, hotel: usize, suppliers: &[&str]) -> Vec<Offer<'a>> {
        let suppliers: Vec<String> = suppliers.iter().map(|&code| code.into()).collect();
        let mut offers = Vec::new();
        pool.offers(hotel, &suppliers, &mut offers);
        offers
    }

    #[test]
    fn every_offer_comes_back_unchanged_under_its_hotel() {
        let pool = pool(&[
            (offer("jp:3", "a"), &[b"state a", b"twin of a"]),
            (plain("jp:1", "b"), &[b""]),
            (plain("unknown", "x"), &[b"dropped"]),
            (
                Offer {
                    total_amount: f64::NAN,
                    ..plain("jp:1", "y")
                },
                &[b"dropped"],
            ),
            (plain("ex:3", "c"), &[b"state c"]),
        ]);
        assert_eq!(offers(&pool, 0, &[]), [plain("jp:1", "b")]);
        assert_eq!(offers(&pool, 1, &[]), []);
        assert_eq!(offers(&pool, 2, &[]), [offer("jp:3", "a"), plain("ex:3", "c")]);
        assert_eq!(offers(&pool, 2, &["juniper"]), [offer("jp:3", "a")]);
        assert_eq!(offers(&pool, 2, &["other"]), []);
        let suppliers: Vec<_> = pool.suppliers().collect();
        assert_eq!(suppliers, [("expedia", 0), ("Juniper", 2), ("expedia", 2)]);
    }

    #[test]
    fn an_offer_is_found_by_its_own_id_and_by_each_bed() {
        let pool = pool(&[
            (plain("jp:1", "b"), &[b"state b"]),
            (offer("jp:3", "a"), &[b"state a", b"twin of a"]),
            (plain("ex:3", ""), &[b"no id"]),
            (plain("ex:3", "c"), &[b""]),
        ]);
        let found = |id| {
            pool.find(id)
                .map(|found| (found.hotel_id, found.offer.offer_id, found.bed, found.state))
        };
        assert_eq!(found("a"), Some(("H3", "a", 0, &b"state a"[..])));
        assert_eq!(found("twin"), Some(("H3", "a", 1, &b"twin of a"[..])));
        assert_eq!(found("b"), Some(("H1", "b", 0, &b"state b"[..])));
        assert_eq!(found("c"), Some(("H3", "c", 0, &b""[..])));
        assert_eq!(found("x"), None);
        assert_eq!(found(""), None);
    }

    #[test]
    fn a_minted_id_names_its_pool() {
        let candidates = Candidates::default();
        let (a, b) = (PoolBuilder::new(&candidates), PoolBuilder::new(&candidates));
        assert_eq!(Pool::key_of(&a.new_id()), Some(a.pool.key));
        assert_ne!(Pool::key_of(&b.new_id()), Some(a.pool.key));
        assert_ne!(a.new_id(), a.new_id());
        for other in [
            "",
            "x",
            "0000000000000000000000000000000G",
            &"é".repeat(16),
            &"0".repeat(33),
        ] {
            assert_eq!(Pool::key_of(other), None, "{other}");
        }
    }
}
