using ArabiaBeds.Sdk.Mapping;
using ArabiaBeds.Sdk.Models;
using Xunit;
using Pb = ArabiaBeds.Sdk.Grpc;

namespace ArabiaBeds.Sdk.Tests;

/// <summary>
/// Protobuf-to-DTO mapping tests. The search response is the deepest message in the contract, so
/// it is mapped fully populated and checked field by field.
/// </summary>
public class ProtoMapperTests
{
    private static Pb.SearchResponse BuildPopulatedSearchResponse() => new()
    {
        Status = "SUCCESS",
        ExecutionTimeMs = 412,
        CheckinDate = "2026-11-20",
        CheckoutDate = "2026-11-23",
        Nights = 3,
        Currency = "USD",
        Occupancy = 2,
        TotalMatched = 187,
        Returned = 1,
        Limit = 100,
        Offset = 0,
        Sort = "price_asc",
        ResolvedDestination = new Pb.ResolvedDestination
        {
            Kind = "region",
            Label = "Dubai, United Arab Emirates",
            RegionId = "6053839",
        },
        Facets = new Pb.Facets
        {
            Amenities = { new Pb.FacetValue { Value = "Pool", Count = 74 } },
            Themes = { new Pb.FacetValue { Value = "Beachfront", Count = 12 } },
            Price = new Pb.FacetRange { Min = 78.0, Max = 940.0 },
            Star = new Pb.FacetRange { Min = 1, Max = 5 },
        },
        CandidateSet = new Pb.CandidateSet { Examined = 1000, Cap = 1000, Truncated = true },
        Properties =
        {
            new Pb.PropertyAvailability
            {
                PropertyId = "12345",
                Name = "Grand Test Hotel",
                City = "Dubai",
                CountryCode = "AE",
                Address = "Sheikh Zayed Road",
                StarRating = 4.5,
                CategoryName = "Hotel",
                ImageUrl = "https://images.example/1.jpg",
                Images =
                {
                    new Pb.Image { Url = "https://images.example/1.jpg", Caption = "Lobby", Hero = true, Category = "Lobby" },
                    new Pb.Image { Url = "https://images.example/2.jpg", Caption = "Pool" },
                },
                Latitude = 25.2048,
                Longitude = 55.2708,
                DistanceKm = 3.4,
                MinRatePerNight = 180.5,
                TotalAmount = 541.5,
                Currency = "USD",
                Refundable = true,
                Amenities = { new Pb.Amenity { Code = "1073743182", Name = "Outdoor pool", Icon = "pool" } },
                Themes = { "Beachfront" },
                PropertyTags = { "Top Rated" },
                RoomTags = { "Ocean View" },
                Rooms =
                {
                    new Pb.RoomAvailability
                    {
                        RoomId = "200123",
                        Name = "Deluxe King, Sea View",
                        BedSummary = "1 King Bed",
                        MaxOccupancy = 3,
                        RoomCategory = "Deluxe",
                        Images = { new Pb.Image { Url = "https://images.example/room.jpg", Caption = "Room" } },
                        Amenities = { new Pb.Amenity { Code = "2001", Name = "Free WiFi", Icon = "wifi" } },
                        Tags = { "Ocean View" },
                        Rates =
                        {
                            new Pb.RatePlan
                            {
                                RateId = "rate_refundable_1",
                                Name = "Flexible rate",
                                Refundable = true,
                                Refundability = "refundable",
                                CancelPenalties =
                                {
                                    new Pb.CancelPenalty { Start = "2026-11-18T12:00:00Z", Percent = 100, Currency = "USD" },
                                },
                                CancellationPolicy = "Free cancellation until 48h before check-in",
                                CancelDeadline = "2026-11-18T12:00:00Z",
                                NightlyRate = 180.5,
                                TotalRate = 541.5,
                                Currency = "USD",
                                TaxesAndFees = 54.15,
                                TotalWithTaxes = 595.65,
                                IncludesBreakfast = true,
                                IncludesWifi = true,
                                BoardType = "BB",
                                BoardName = "Bed & Breakfast",
                                PaymentType = "PAY_LATER",
                            },
                            new Pb.RatePlan
                            {
                                RateId = "rate_nonref_1",
                                Refundable = false,
                                NightlyRate = 150.0,
                                TotalRate = 450.0,
                                Currency = "USD",
                            },
                        },
                    },
                },
            },
        },
    };

    [Fact]
    public void SearchResponse_maps_every_level_of_the_response()
    {
        var result = ProtoMapper.ToModel(BuildPopulatedSearchResponse());

        Assert.Equal("SUCCESS", result.Status);
        Assert.Equal(412, result.ExecutionTimeMs);
        Assert.Equal("2026-11-20", result.CheckinDate);
        Assert.Equal("2026-11-23", result.CheckoutDate);
        Assert.Equal(3, result.Nights);
        Assert.Equal("USD", result.Currency);
        Assert.Equal(2, result.Occupancy);
        Assert.Equal(187, result.TotalMatched);
        Assert.Equal(1, result.Returned);
        Assert.Equal(100, result.Limit);
        Assert.Equal(0, result.Offset);
        Assert.Equal("price_asc", result.Sort);

        Assert.Equal("region", result.ResolvedDestination.Kind);
        Assert.Equal("Dubai, United Arab Emirates", result.ResolvedDestination.Label);
        Assert.Equal("6053839", result.ResolvedDestination.RegionId);

        var amenityFacet = Assert.Single(result.Facets.Amenities);
        Assert.Equal("Pool", amenityFacet.Value);
        Assert.Equal(74, amenityFacet.Count);
        Assert.Equal(78.0, result.Facets.Price.Min);
        Assert.Equal(940.0, result.Facets.Price.Max);
        Assert.Equal(5, result.Facets.Star.Max);

        Assert.Equal(1000, result.CandidateSet.Examined);
        Assert.Equal(1000, result.CandidateSet.Cap);
        Assert.True(result.CandidateSet.Truncated);

        var property = Assert.Single(result.Properties);
        Assert.Equal("12345", property.PropertyId);
        Assert.Equal("Grand Test Hotel", property.Name);
        Assert.Equal("Dubai", property.City);
        Assert.Equal("AE", property.CountryCode);
        Assert.Equal(4.5, property.StarRating);
        Assert.Equal("https://images.example/1.jpg", property.ImageUrl);
        Assert.Equal(2, property.Images.Count);
        Assert.True(property.Images[0].Hero);
        Assert.Equal("Lobby", property.Images[0].Category);
        Assert.Equal(25.2048, property.Latitude);
        Assert.Equal(3.4, property.DistanceKm);
        Assert.Equal(180.5, property.MinRatePerNight);
        Assert.Equal(541.5, property.TotalAmount);
        Assert.True(property.Refundable);
        Assert.Equal("pool", Assert.Single(property.Amenities).Icon);
        Assert.Equal(new[] { "Beachfront" }, property.Themes);
        Assert.Equal(new[] { "Top Rated" }, property.PropertyTags);
        Assert.Equal(new[] { "Ocean View" }, property.RoomTags);

        var room = Assert.Single(property.Rooms);
        Assert.Equal("200123", room.RoomId);
        Assert.Equal("1 King Bed", room.BedSummary);
        Assert.Equal(3, room.MaxOccupancy);
        Assert.Equal("wifi", Assert.Single(room.Amenities).Icon);
        Assert.Equal(2, room.Rates.Count);

        var flexible = room.Rates[0];
        Assert.Equal("rate_refundable_1", flexible.RateId);
        Assert.True(flexible.Refundable);
        Assert.Equal("2026-11-18T12:00:00Z", flexible.CancelDeadline);
        Assert.Equal(180.5, flexible.NightlyRate);
        Assert.Equal(54.15, flexible.TaxesAndFees);
        Assert.Equal(595.65, flexible.TotalWithTaxes);
        Assert.True(flexible.IncludesBreakfast);
        Assert.Equal("BB", flexible.BoardType);
        Assert.Equal("Bed & Breakfast", flexible.BoardName);
        Assert.Equal("PAY_LATER", flexible.PaymentType);
        Assert.Equal("refundable", flexible.Refundability);
        Assert.Equal(100, Assert.Single(flexible.CancelPenalties).Percent);

        Assert.False(room.Rates[1].Refundable);
    }

    [Fact]
    public void Absent_distance_km_maps_to_null_not_zero()
    {
        var response = new Pb.SearchResponse
        {
            Properties = { new Pb.PropertyAvailability { PropertyId = "1" } },
        };

        var property = Assert.Single(ProtoMapper.ToModel(response).Properties);

        Assert.Null(property.DistanceKm);
    }

    [Fact]
    public void Property_policies_and_fees_become_json_values()
    {
        var detail = ProtoMapper.ToModel(new Pb.PropertyDetail
        {
            PropertyId = "1",
            Policies = { ["pets"] = "Not allowed" },
            Fees = { ["mandatory"] = "[\"City tax\",\"Cleaning fee\"]" },
        });

        Assert.Equal("Not allowed", detail.Policies["pets"].GetString());
        Assert.Equal("Cleaning fee", detail.Fees["mandatory"][1].GetString());
    }

    [Fact]
    public void Quote_request_carries_the_offer_id_and_the_quote_maps_its_display_pair()
    {
        var request = ProtoMapper.ToProto(new AbedsQuoteRequest { RateId = "r1" });
        Assert.Equal("r1", request.RateId);
        Assert.Equal("", request.OfferId);
        Assert.Equal("", request.Currency);
        Assert.Equal(0, request.Occupancy);

        var legacy = ProtoMapper.ToModel(new Pb.RatePlan { OfferId = "r2" });
        Assert.Equal("r2", legacy.RateId);
        Assert.Equal("r3", ProtoMapper.ToModel(new Pb.RatePlan { RateId = "r3", OfferId = "r3" }).RateId);

        var quote = ProtoMapper.ToModel(new Pb.QuoteResponse
        {
            HoldToken = "TEST-HOLD-1",
            DisplayTotalRate = 109.72,
            DisplayCurrency = "USD",
        });
        Assert.Equal(109.72, quote.DisplayTotalRate);
        Assert.Equal("USD", quote.DisplayCurrency);
        Assert.True(quote.TestMode);
    }

    [Fact]
    public void Webhook_notification_payload_and_headers_map_to_json_and_lists()
    {
        var n = ProtoMapper.ToModel(new Pb.Notification
        {
            RawPayload = "{\"itinerary_id\":\"71234567890\"}",
            Headers = { ["Content-Type"] = "application/json" },
        });

        Assert.Equal("71234567890", n.RawPayload!.Value.GetProperty("itinerary_id").GetString());
        Assert.Equal("application/json", Assert.Single(n.Headers["Content-Type"]));
        Assert.Null(ProtoMapper.ToModel(new Pb.Notification()).RawPayload);
    }

    [Fact]
    public void SearchRequest_keeps_absent_filter_bounds_absent()
    {
        var request = ProtoMapper.ToProto(new AbedsSearchRequest
        {
            Destination = "Dubai",
            Checkin = "2026-11-20",
            Checkout = "2026-11-23",
            Occupancy = 2,
            ChildrenAges = new List<int> { 5 },
            Rooms = 1,
            Currency = "USD",
            Sort = "price_asc",
            Limit = 250,
            Geo = new AbedsGeoPoint { Latitude = 25.2048, Longitude = 55.2708, RadiusKm = 15 },
            Filters = new AbedsSearchFilters
            {
                PriceMin = 80,
                RefundableOnly = true,
                Amenities = new List<string> { "Pool", "Spa" },
                BoardTypes = new List<string> { "BB", "HB" },
                Refundability = new List<string> { "refundable" },
            },
        });

        Assert.Equal("Dubai", request.Destination);
        Assert.Equal(250, request.Limit);
        Assert.NotNull(request.Geo);
        Assert.Equal(15, request.Geo.RadiusKm);

        Assert.Equal(new[] { 5 }, request.ChildrenAges);
        Assert.True(request.ShowBestRateOnly);
        Assert.True(request.Filters.HasPriceMin);
        Assert.Equal(80, request.Filters.PriceMin);
        Assert.False(request.Filters.HasPriceMax);
        Assert.False(request.Filters.HasStarMin);
        Assert.Equal(new[] { "BB", "HB" }, request.Filters.BoardTypes);
        Assert.Equal(new[] { "refundable" }, request.Filters.Refundability);
        Assert.True(request.Filters.RefundableOnly);
        Assert.False(request.Filters.HasBreakfastIncluded);
        Assert.Equal(new[] { "Pool", "Spa" }, request.Filters.Amenities);
    }

    [Fact]
    public void GuestPatch_only_carries_the_fields_that_were_set()
    {
        var patch = ProtoMapper.ToProto(new AbedsGuestPatch { Email = "new@example.com" });

        Assert.True(patch.HasEmail);
        Assert.Equal("new@example.com", patch.Email);
        Assert.False(patch.HasFirstName);
        Assert.False(patch.HasLastName);
        Assert.False(patch.HasPhone);
    }

    [Fact]
    public void SendMessageResponse_maps_a_missing_auto_reply_to_null()
    {
        var withReply = ProtoMapper.ToModel(new Pb.SendMessageResponse
        {
            Success = true,
            MessageId = "msg-1",
            Message = new Pb.Message { MessageId = "msg-1", SenderType = "GUEST", MessageText = "Hi" },
            AutoReply = new Pb.Message { MessageId = "msg-2", SenderType = "PROPERTY", MessageText = "Welcome" },
        });

        Assert.NotNull(withReply.AutoReply);
        Assert.Equal("PROPERTY", withReply.AutoReply!.SenderType);

        var withoutReply = ProtoMapper.ToModel(new Pb.SendMessageResponse
        {
            Success = true,
            Message = new Pb.Message { MessageId = "msg-1" },
        });

        Assert.Null(withoutReply.AutoReply);
    }

    [Fact]
    public void Booking_maps_guest_and_hcn()
    {
        var booking = ProtoMapper.ToModel(new Pb.Booking
        {
            BookingId = "ABD-BKG-1",
            ItineraryId = "10123456789",
            Status = "CONFIRMED",
            TotalAmount = 595.65,
            Currency = "USD",
            Refundable = true,
            Nights = 3,
            Occupancy = 2,
            Hcn = "HCN-7781",
            Guest = new Pb.Guest { FirstName = "Test", LastName = "Test", Email = "test@example.com", Phone = "+97150" },
        });

        Assert.Equal("ABD-BKG-1", booking.BookingId);
        Assert.Equal("HCN-7781", booking.Hcn);
        Assert.Equal("Test", booking.Guest.FirstName);
        Assert.Equal("test@example.com", booking.Guest.Email);
        Assert.Equal(595.65, booking.TotalAmount);
    }

    [Fact]
    public void A_missing_candidate_set_maps_to_an_empty_one_never_null()
    {
        var result = ProtoMapper.ToModel(new Pb.SearchResponse { Status = "SUCCESS" });

        Assert.NotNull(result.CandidateSet);
        Assert.Equal(0, result.CandidateSet.Examined);
        Assert.False(result.CandidateSet.Truncated);
    }

    [Fact]
    public void A_room_cancellation_response_maps_every_new_field_and_honours_presence()
    {
        var partial = new Pb.CancelBookingResponse
        {
            Success = true,
            ItineraryId = "10123456789",
            Status = "CONFIRMED",
            RefundAmount = 200,
            Currency = "USD",
            PenaltyAmount = 0,
            PartiallyCancelled = true,
            ActiveRoomCount = 1,
            ActiveTotalAmount = 100,
        };
        partial.CancelledRoomIndexes.Add(1);
        partial.Rooms.Add(new Pb.RoomCancellation
        {
            RoomIndex = 1,
            Status = "CANCELLED",
            RefundAmount = 200,
            PenaltyAmount = 0,
            AlreadyCancelled = true,
            CancelledAt = "2026-11-30T09:15:00Z",
        });

        var mapped = ProtoMapper.ToModel(partial);

        Assert.Equal(0, mapped.PenaltyAmount);           // present and zero is not absent
        Assert.Equal(new[] { 1 }, mapped.CancelledRoomIndexes);
        var room = Assert.Single(mapped.Rooms);
        Assert.Equal(1, room.RoomIndex);
        Assert.Equal(200, room.RefundAmount);
        Assert.True(room.AlreadyCancelled);
        Assert.Equal("2026-11-30T09:15:00Z", room.CancelledAt);
        Assert.True(mapped.PartiallyCancelled);
        Assert.Equal(1, mapped.ActiveRoomCount);
        Assert.Equal(100, mapped.ActiveTotalAmount);

        var whole = ProtoMapper.ToModel(new Pb.CancelBookingResponse { Success = true, Status = "CANCELLED", RefundAmount = 720 });
        Assert.Null(whole.PenaltyAmount);
        Assert.Null(whole.ActiveRoomCount);
        Assert.Null(whole.ActiveTotalAmount);
        Assert.Empty(whole.Rooms);
        Assert.Empty(whole.CancelledRoomIndexes);
    }

    [Fact]
    public void A_room_quote_and_a_cancelled_booking_room_map_their_new_fields()
    {
        var quote = new Pb.CancelPenaltiesResponse { ItineraryId = "10123456789", RefundAmount = 200 };
        quote.RoomIndexes.Add(1);
        quote.Rooms.Add(new Pb.RoomPenalty { RoomIndex = 1, RefundAmount = 200, IsFreeCancellation = true, CancelDeadline = "2026-12-20T12:00:00Z" });
        var q = ProtoMapper.ToModel(quote);
        Assert.Equal(new[] { 1 }, q.RoomIndexes);
        Assert.True(Assert.Single(q.Rooms).IsFreeCancellation);

        var booking = new Pb.Booking { ItineraryId = "10123456789", TotalAmount = 300, ActiveTotalAmount = 100 };
        booking.Rooms.Add(new Pb.BookingRoom { RoomIndex = 0, TotalAmount = 100 });
        booking.Rooms.Add(new Pb.BookingRoom { RoomIndex = 1, TotalAmount = 200, Status = "CANCELLED", CancelledAt = "2026-11-30T09:15:00Z", RefundAmount = 200, PenaltyAmount = 0 });
        var b = ProtoMapper.ToModel(booking);
        Assert.Equal(100, b.ActiveTotalAmount);
        Assert.Null(b.Rooms[0].Status);
        Assert.Null(b.Rooms[0].RefundAmount);
        Assert.Equal("CANCELLED", b.Rooms[1].Status);
        Assert.Equal(200, b.Rooms[1].RefundAmount);
        Assert.Equal(0, b.Rooms[1].PenaltyAmount);

        Assert.Null(ProtoMapper.ToModel(new Pb.Booking { ItineraryId = "x" }).ActiveTotalAmount);
    }

    [Fact]
    public void CancelPenalties_maps_the_pinned_rest_shape()
    {
        var quote = ProtoMapper.ToModel(new Pb.CancelPenaltiesResponse
        {
            ItineraryId = "10123456789",
            Currency = "USD",
            PenaltyAmount = 0,
            RefundAmount = 720,
            IsFreeCancellation = true,
            CancelDeadline = "2026-11-19T12:00:00Z",
            ExecutionTimeMs = 7,
            Message = "Free cancellation until 2026-11-19",
        });

        Assert.Equal("10123456789", quote.ItineraryId);
        Assert.Equal("USD", quote.Currency);
        Assert.Equal(0, quote.PenaltyAmount);
        Assert.Equal(720, quote.RefundAmount);
        Assert.True(quote.IsFreeCancellation);
        Assert.Equal("2026-11-19T12:00:00Z", quote.CancelDeadline);
        Assert.Equal(7, quote.ExecutionTimeMs);
        Assert.Equal("Free cancellation until 2026-11-19", quote.Message);
    }

    [Fact]
    public void Booking_notifications_are_property_notes_not_the_webhook_journal()
    {
        var notes = ProtoMapper.ToModel(new Pb.GetBookingNotificationsResponse
        {
            ItineraryId = "10123456789",
            ExecutionTimeMs = 3,
            Notifications =
            {
                new Pb.PropertyNotification
                {
                    NotificationId = "notif_checkin_10123456789",
                    Type = "CHECKIN_INSTRUCTION",
                    Title = "Check-in details",
                    Content = "Check-in opens at 15:00.",
                    IssuedAt = "2026-08-01T09:14:22Z",
                },
                new Pb.PropertyNotification
                {
                    NotificationId = "notif_hcn_10123456789",
                    Type = "KEY_CODE",
                    Title = "Property confirmation number",
                    Content = "The property confirmed this stay under reference HCN-7781.",
                    IssuedAt = "2026-08-01T09:14:22Z",
                },
            },
        });

        Assert.Equal("10123456789", notes.ItineraryId);
        Assert.Equal(3, notes.ExecutionTimeMs);
        Assert.Equal(2, notes.Notifications.Count);

        var first = notes.Notifications[0];
        Assert.Equal("notif_checkin_10123456789", first.NotificationId);
        Assert.Equal("CHECKIN_INSTRUCTION", first.Type);
        Assert.Equal("Check-in details", first.Title);
        Assert.Equal("Check-in opens at 15:00.", first.Content);
        Assert.Equal("2026-08-01T09:14:22Z", first.IssuedAt);
        Assert.Equal("KEY_CODE", notes.Notifications[1].Type);

        // The two notification families are separate types on purpose.
        Assert.All(
            notes.Notifications,
            n => Assert.Contains(n.Type, new[] { "CHECKIN_INSTRUCTION", "PARKING_INFO", "KEY_CODE" }));
    }

    [Fact]
    public void UpdateBookingResponse_echoes_the_itinerary_id()
    {
        var result = ProtoMapper.ToModel(new Pb.UpdateBookingResponse
        {
            Success = true,
            TestMode = false,
            ItineraryId = "10123456789",
            ExecutionTimeMs = 12,
            Booking = new Pb.Booking { ItineraryId = "10123456789", Status = "CONFIRMED" },
            Message = "updated",
        });

        Assert.True(result.Success);
        Assert.False(result.TestMode);
        Assert.Equal("10123456789", result.ItineraryId);
        Assert.Equal(12, result.ExecutionTimeMs);
        Assert.Equal("CONFIRMED", result.Booking.Status);
        Assert.Equal("updated", result.Message);
    }

    [Fact]
    public void RegionDetail_maps_the_include_expansions()
    {
        var detail = ProtoMapper.ToModel(new Pb.RegionDetail
        {
            RegionId = "6053839",
            Name = "Dubai",
            NameFull = "Dubai, United Arab Emirates",
            PropertyCount = 4200,
            Polygon = "{\"type\":\"Polygon\",\"coordinates\":[]}",
            PropertyIds = { "1", "2" },
            Ancestors = { new Pb.Region { RegionId = "189", Type = "country", Name = "United Arab Emirates" } },
        });

        Assert.Equal("6053839", detail.RegionId);
        Assert.Equal(4200, detail.PropertyCount);
        Assert.Equal("Polygon", detail.Polygon!.Value.GetProperty("type").GetString());
        Assert.Equal(2, detail.PropertyIds.Count);
        var ancestor = Assert.Single(detail.Ancestors);
        Assert.Equal("189", ancestor.Id);
        Assert.Equal("country", ancestor.Type);

        Assert.Null(ProtoMapper.ToModel(new Pb.RegionDetail { RegionId = "1" }).Polygon);
    }

    private static Pb.TaxLine[] RoveTaxLines() =>
    [
        new Pb.TaxLine { Kind = "tax", Name = "tax_and_service_fee", Amount = 26.03, Currency = "USD", Included = true },
        new Pb.TaxLine { Kind = "fee", Name = "property_fee", Amount = 20.83, Currency = "USD", Included = true },
        new Pb.TaxLine
        {
            Kind = "tax", Name = "mandatory_tax", Amount = 5.45, Currency = "USD", Included = false,
            LocalAmount = 20.00, LocalCurrency = "AED", Type = "local_tax", Category = "tax",
        },
    ];

    private static void AssertRoveTaxLines(List<AbedsTaxLine> lines)
    {
        Assert.Equal(3, lines.Count);
        Assert.Equal("tax_and_service_fee", lines[0].Name);
        Assert.True(lines[0].Included);
        Assert.Equal(26.03, lines[0].Amount);
        Assert.False(lines[2].Included);
        Assert.Equal("mandatory_tax", lines[2].Name);
        Assert.Equal(5.45, lines[2].Amount);
        Assert.Equal(20.00, lines[2].LocalAmount);
        Assert.Equal("AED", lines[2].LocalCurrency);
        Assert.Equal("local_tax", lines[2].Type);
        Assert.Equal("tax", lines[2].Category);
        Assert.Equal("", lines[0].Type);
    }

    [Fact]
    public void Quote_maps_the_suppliers_taxes_and_remarks()
    {
        var pb = new Pb.QuoteResponse
        {
            HoldToken = "hold-1", PrebookToken = "hold-1", TotalRate = 249.23, Currency = "USD",
            TaxesAndFees = 52.31, DueAtProperty = 5.45, TotalWithTaxes = 254.68,
        };
        pb.TaxLines.AddRange(RoveTaxLines());
        pb.Remarks.Add("Check-in begins at 4:00 PM.");

        var quote = ProtoMapper.ToModel(pb);

        AssertRoveTaxLines(quote.TaxLines);
        Assert.Equal(52.31, quote.TaxesAndFees);
        Assert.Equal(5.45, quote.DueAtProperty);
        Assert.Equal(254.68, quote.TotalWithTaxes);
        Assert.Equal(new[] { "Check-in begins at 4:00 PM." }, quote.Remarks);
    }

    [Fact]
    public void Booking_maps_its_book_time_taxes_and_remarks()
    {
        var pb = new Pb.Booking { BookingId = "ABD-BKG-1", ItineraryId = "1059", TotalAmount = 249.23, Currency = "USD", DueAtProperty = 5.45 };
        pb.TaxLines.AddRange(RoveTaxLines());
        pb.Remarks.Add("Photo ID required.");

        var booking = ProtoMapper.ToModel(pb);

        AssertRoveTaxLines(booking.TaxLines);
        Assert.Equal(5.45, booking.DueAtProperty);
        Assert.Equal(new[] { "Photo ID required." }, booking.Remarks);
    }

    [Fact]
    public void A_quote_and_a_booking_without_taxes_map_to_empty_lists()
    {
        Assert.Empty(ProtoMapper.ToModel(new Pb.QuoteResponse()).TaxLines);
        Assert.Empty(ProtoMapper.ToModel(new Pb.Booking()).TaxLines);
        Assert.Empty(ProtoMapper.ToModel(new Pb.Booking()).Remarks);
    }
}
