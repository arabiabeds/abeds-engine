//! The gRPC messages against the bytes of protobuf-go.

#[path = "v1_goldens.rs"]
mod goldens;

use std::collections::BTreeMap;

use abeds_partner_api::pb;
use prost::Message;
use serde::Deserialize;

const UNKNOWN_FIELD_SIZE: usize = 4;

fn recoded<M: Message + Default>(bytes: &[u8]) -> Vec<u8> {
    M::decode(bytes).unwrap().encode_to_vec()
}

fn same_message<M: Message + Default + PartialEq>(left: &[u8], right: &[u8]) -> bool {
    M::decode(left).unwrap() == M::decode(right).unwrap()
}

struct Codec {
    recode: fn(&[u8]) -> Vec<u8>,
    same: fn(&[u8], &[u8]) -> bool,
}

macro_rules! codecs {
    ($($message:ident),* $(,)?) => {
        BTreeMap::from([$((
            stringify!($message),
            Codec { recode: recoded::<pb::$message>, same: same_message::<pb::$message> },
        )),*])
    };
}

#[rustfmt::skip]
fn codecs() -> BTreeMap<&'static str, Codec> {
    codecs![
        Amenity, AutocompleteItem, AutocompleteRequest, AutocompleteResponse, BedOption, Booking,
        BookingRoom, CancelBookingRequest, CancelBookingResponse, CancelPenaltiesResponse,
        CancelPenalty, CandidateSet, CheckinTerms, CheckoutTerms, CreateBookingRequest,
        CreateBookingResponse, Error, FacetRange, FacetValue, Facets, GeoPoint,
        GetBookingNotificationsRequest, GetBookingNotificationsResponse, GetBookingRequest,
        GetCancelPenaltiesRequest, GetPropertyRequest, GetRegionRequest, GetStatsRequest, Guest,
        GuestPatch, Image, ListBookingsRequest, ListBookingsResponse, ListMessagesRequest,
        ListMessagesResponse, ListNotificationsRequest, ListNotificationsResponse,
        ListPropertiesRequest, ListPropertiesResponse, ListRegionsRequest, ListRegionsResponse,
        ListRoomsRequest, ListRoomsResponse, Message, Notification, PropertyAvailability,
        PropertyDetail, PropertyNotification, PropertySummary, QuoteRequest, QuoteResponse, QuoteRoom,
        RatePlan, Region, RegionDetail, ResolvedDestination, RoomAvailability, RoomCancellation,
        RoomDetail, RoomGuest, RoomGuests, RoomOccupancy, RoomPenalty, SearchFilters, SearchRequest,
        SearchResponse, SearchStreamEvent, SendMessageRequest, SendMessageResponse, Stats, TaxLine,
        TermsLink, UpdateBookingRequest, UpdateBookingResponse,
    ]
}

#[derive(Deserialize)]
struct Row {
    r#type: String,
    kind: String,
    hex: String,
}

#[test]
fn every_message_type_is_listed() {
    let descriptors = prost_types::FileDescriptorSet::decode(pb::DESCRIPTOR).unwrap();
    let mut declared: Vec<String> = descriptors
        .file
        .iter()
        .filter(|file| file.package() == "abeds.v1")
        .flat_map(|file| file.message_type.iter().map(|message| message.name().to_owned()))
        .collect();
    declared.sort();
    assert_eq!(declared, codecs().into_keys().collect::<Vec<_>>());
}

/// Four kinds of random message. `plain` has at most one entry in a map.
#[test]
fn random_messages() {
    let codecs = codecs();
    let mut compared = BTreeMap::<String, usize>::new();
    for row in goldens::json_lines::<Row>("grpc_messages.jsonl.gz") {
        let codec = &codecs[row.r#type.as_str()];
        let bytes = hex::decode(&row.hex).unwrap();
        let written = (codec.recode)(&bytes);
        let context = format!(
            "{} {}\n go   {}\n rust {}",
            row.kind,
            row.r#type,
            row.hex,
            hex::encode(&written)
        );
        match row.kind.as_str() {
            "plain" | "maps" => assert_eq!(written, bytes, "{context}"),
            // prost leaves out -0.0 and an empty map key or value.
            "edges" => assert!((codec.same)(&written, &bytes), "{context}"),
            // The field a newer client added stands last. protobuf-go keeps it, prost drops it.
            "unknown" => assert_eq!(written, bytes[..bytes.len() - UNKNOWN_FIELD_SIZE], "{context}"),
            kind => panic!("unknown kind {kind}"),
        }
        *compared.entry(row.kind).or_default() += 1;
    }
    let expected = [("edges", 740), ("maps", 740), ("plain", 2960), ("unknown", 222)];
    assert!(
        compared
            .iter()
            .map(|(kind, count)| (kind.as_str(), *count))
            .eq(expected)
    );
}

fn sample_booking() -> pb::Booking {
    let text = String::from;
    pb::Booking {
        booking_id: text("BKG-1"),
        itinerary_id: text("IT-1"),
        property_id: text("H0000000001"),
        property_name: text("Hotel"),
        room_id: text("R1"),
        room_name: text("Deluxe"),
        checkin_date: text("2099-03-01"),
        checkout_date: text("2099-03-04"),
        nights: 3,
        occupancy: 3,
        status: text("CONFIRMED"),
        total_amount: 300.05,
        currency: text("USD"),
        refundable: true,
        guest: Some(pb::Guest {
            first_name: text("Ada"),
            last_name: text("Lovelace"),
            email: text("a@b.c"),
            phone: text("+90 555"),
            ..Default::default()
        }),
        special_instructions: text("late"),
        hcn: text("HCN-9"),
        created_at: text("2026-11-01T10:00:00Z"),
        updated_at: text("2026-11-02T10:00:00Z"),
        tax_lines: vec![pb::TaxLine {
            kind: text("tax"),
            name: text("city_tax"),
            amount: 5.5,
            currency: text("USD"),
            local_amount: 20.0,
            local_currency: text("AED"),
            ..Default::default()
        }],
        due_at_property: 5.5,
        remarks: vec![text("no smoking")],
        room_count: 2,
        rooms: vec![
            pb::BookingRoom {
                room_id: text("R1"),
                room_name: text("Deluxe"),
                rate_id: text("rt"),
                board_type: text("BB"),
                adults: 2,
                total_amount: 100.0,
                refundable: true,
                ..Default::default()
            },
            second_room(),
        ],
        client_reference: text("ref-1"),
        ..Default::default()
    }
}

fn second_room() -> pb::BookingRoom {
    pb::BookingRoom {
        room_index: 1,
        room_id: "R2".into(),
        room_name: "Twin".into(),
        rate_id: "rt2".into(),
        board_type: "RO".into(),
        adults: 1,
        children_ages: vec![4, 7],
        total_amount: 200.05,
        ..Default::default()
    }
}

/// The Go service always sends a guest, an empty one too.
fn empty_booking() -> pb::Booking {
    pb::Booking {
        guest: Some(pb::Guest::default()),
        ..Default::default()
    }
}

/// The answers whose bytes the Go service recorded, built here from the same values.
#[test]
fn booking_answers() {
    let booking = sample_booking();
    let built = [
        ("booking", booking.encode_to_vec()),
        ("booking_room", second_room().encode_to_vec()),
        ("booking_zero", empty_booking().encode_to_vec()),
        (
            "cancel_full",
            pb::CancelBookingResponse {
                success: true,
                itinerary_id: "IT-1".into(),
                status: "CANCELLED".into(),
                refund_amount: 250.5,
                currency: "USD".into(),
                message: "Itinerary IT-1 cancelled.".into(),
                ..Default::default()
            }
            .encode_to_vec(),
        ),
        (
            "cancel_penalties",
            pb::CancelPenaltiesResponse {
                itinerary_id: "IT-1".into(),
                currency: "USD".into(),
                penalty_amount: 50.0,
                refund_amount: 250.0,
                cancel_deadline: "2099-02-20T00:00:00Z".into(),
                execution_time_ms: 12,
                message: "A penalty applies.".into(),
                ..Default::default()
            }
            .encode_to_vec(),
        ),
        (
            "cancel_penalties_zero",
            pb::CancelPenaltiesResponse::default().encode_to_vec(),
        ),
        ("cancel_zero", pb::CancelBookingResponse::default().encode_to_vec()),
        (
            "create",
            pb::CreateBookingResponse {
                success: true,
                itinerary_id: "IT-1".into(),
                booking_id: "BKG-1".into(),
                status: "CONFIRMED".into(),
                booking: Some(booking.clone()),
                ..Default::default()
            }
            .encode_to_vec(),
        ),
        (
            "list",
            pb::ListBookingsResponse {
                total: 2,
                returned: 2,
                limit: 10,
                bookings: vec![
                    booking.clone(),
                    pb::Booking {
                        itinerary_id: "IT-2".into(),
                        room_count: 1,
                        ..empty_booking()
                    },
                ],
                ..Default::default()
            }
            .encode_to_vec(),
        ),
        (
            "update",
            pb::UpdateBookingResponse {
                success: true,
                itinerary_id: "IT-1".into(),
                booking: Some(booking),
                message: "ok".into(),
                ..Default::default()
            }
            .encode_to_vec(),
        ),
    ];

    let recorded: BTreeMap<String, String> = serde_json::from_str(&goldens::read("grpc_main_wire.json")).unwrap();
    let built: BTreeMap<String, String> = built
        .into_iter()
        .map(|(name, bytes)| (name.to_owned(), hex::encode(bytes)))
        .collect();
    assert_eq!(built, recorded);
}
