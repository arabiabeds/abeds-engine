using System.Net;
using System.Text;
using ArabiaBeds.Sdk.Models;
using ArabiaBeds.Sdk.Transport;
using Xunit;

namespace ArabiaBeds.Sdk.Tests;

/// <summary>
/// REST transport tests: the section 2 error envelope must land on the right typed exception, and
/// a real JSON payload must deserialize into the same DTOs the gRPC transport returns.
/// </summary>
public class RestTransportTests
{
    private static AbedsClientOptions OptionsFor(StubHandler handler) => new()
    {
        BaseUrl = "https://partners.example.test",
        ApiKey = "abeds_test_pk_7f3c1d29",
        ApiSecret = "abeds_test_sk_2b9e5a41c6d8",
        Transport = AbedsTransport.Rest,
        HttpMessageHandler = handler,
    };

    [Fact]
    public async Task Rule_violation_envelope_becomes_AbedsRuleViolationException()
    {
        var handler = new StubHandler(HttpStatusCode.UnprocessableEntity, """
        {"error":{"code":"rule_violation",
                  "message":"CHECK-IN RULE VIOLATION: check-in must be today (UTC) or later",
                  "field":"checkin",
                  "details":{"today":"2026-10-21"}}}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var ex = await Assert.ThrowsAsync<AbedsRuleViolationException>(
            () => transport.SearchByLocationAsync(new AbedsSearchRequest { Destination = "Dubai" }));

        Assert.Equal(AbedsErrorCode.RuleViolation, ex.Code);
        Assert.Equal("rule_violation", ex.WireCode);
        Assert.Equal("checkin", ex.Field);
        Assert.Equal(422, ex.HttpStatus);
        Assert.Null(ex.StatusCode);
        Assert.True(ex.IsCheckinRule);
        Assert.Equal("2026-10-21", ex.Details["today"]);
    }

    [Fact]
    public async Task Unauthorized_envelope_becomes_AbedsAuthException()
    {
        var handler = new StubHandler(HttpStatusCode.Unauthorized, """
        {"error":{"code":"unauthorized",
                  "message":"stale timestamp: request timestamp is 912s away from server time, outside the ±300s tolerance",
                  "field":"timestamp","details":{"skew_seconds":912}}}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var ex = await Assert.ThrowsAsync<AbedsAuthException>(() => transport.GetStatsAsync());

        Assert.Equal(AbedsErrorCode.Unauthorized, ex.Code);
        Assert.Equal(401, ex.HttpStatus);
        Assert.Equal("timestamp", ex.Field);
        Assert.Equal("912", ex.Details["skew_seconds"]);
        Assert.True(ex.IsStaleTimestamp);
    }

    [Fact]
    public async Task Wrong_credentials_are_not_reported_as_a_stale_timestamp()
    {
        var handler = new StubHandler(HttpStatusCode.Unauthorized, """
        {"error":{"code":"unauthorized","message":"invalid api key or signature"}}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var ex = await Assert.ThrowsAsync<AbedsAuthException>(() => transport.GetStatsAsync());

        Assert.False(ex.IsStaleTimestamp);
    }

    [Theory]
    [InlineData("conflict", AbedsErrorCode.Conflict, 409)]
    [InlineData("not_supported", AbedsErrorCode.NotSupported, 409)]
    [InlineData("not_entitled", AbedsErrorCode.NotEntitled, 403)]
    [InlineData("forbidden", AbedsErrorCode.Forbidden, 403)]
    [InlineData("rate_limited", AbedsErrorCode.RateLimited, 429)]
    public async Task Every_contract_code_parses_to_its_enum_member(string wire, AbedsErrorCode expected, int status)
    {
        var handler = new StubHandler((HttpStatusCode)status, $$$"""
        {"error":{"code":"{{{wire}}}","message":"refused"}}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var ex = await Assert.ThrowsAsync<AbedsApiException>(() => transport.GetStatsAsync());

        Assert.Equal(expected, ex.Code);
        Assert.Equal(wire, ex.WireCode);
        Assert.Equal(status, ex.HttpStatus);
    }

    [Fact]
    public async Task A_bare_409_falls_back_to_conflict()
    {
        var handler = new StubHandler(HttpStatusCode.Conflict, "");
        using var transport = new RestTransport(OptionsFor(handler));

        var ex = await Assert.ThrowsAsync<AbedsApiException>(() => transport.GetStatsAsync());

        Assert.Equal(AbedsErrorCode.Conflict, ex.Code);
    }

    [Fact]
    public async Task Not_found_envelope_becomes_a_plain_AbedsApiException()
    {
        var handler = new StubHandler(HttpStatusCode.NotFound, """
        {"error":{"code":"not_found","message":"property 999 does not exist"}}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var ex = await Assert.ThrowsAsync<AbedsApiException>(() => transport.GetPropertyAsync("999"));

        Assert.IsType<AbedsApiException>(ex);
        Assert.Equal(AbedsErrorCode.NotFound, ex.Code);
        Assert.Equal(404, ex.HttpStatus);
        Assert.Equal("property 999 does not exist", ex.Message);
        Assert.Null(ex.Field);
    }

    [Fact]
    public async Task A_non_contract_error_body_falls_back_to_the_http_status_mapping()
    {
        var handler = new StubHandler(HttpStatusCode.BadGateway, "<html>502 Bad Gateway</html>");
        using var transport = new RestTransport(OptionsFor(handler));

        var ex = await Assert.ThrowsAsync<AbedsApiException>(() => transport.GetStatsAsync());

        Assert.Equal(AbedsErrorCode.Internal, ex.Code);
        Assert.Equal(502, ex.HttpStatus);
        Assert.Contains("502", ex.Message);
    }

    [Fact]
    public async Task Every_request_carries_a_freshly_signed_authorization_header()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """
        {"total_properties":780000,"total_rooms":2660000,"total_room_tags":2660000,
         "total_regions":0,"total_hotel_mappings":702000,"total_bookings":12}
        """);
        var options = OptionsFor(handler);
        using var transport = new RestTransport(options);

        var stats = await transport.GetStatsAsync();

        Assert.Equal(780000, stats.TotalProperties);
        Assert.Equal(702000, stats.TotalHotelMappings);

        var header = Assert.Single(handler.Requests).Headers.GetValues("Authorization").Single();
        Assert.StartsWith("ABEDS apikey=abeds_test_pk_7f3c1d29,signature=", header);

        var timestamp = long.Parse(header.Split("timestamp=")[1]);
        Assert.Contains(
            $"signature={AbedsSignature.Compute(options.ApiKey, options.ApiSecret, timestamp)}",
            header);
    }

    [Fact]
    public async Task Search_deserializes_the_snake_case_payload_into_the_shared_dtos()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """
        {
          "status": "SUCCESS",
          "execution_time_ms": 412,
          "checkin_date": "2026-11-20",
          "checkout_date": "2026-11-23",
          "nights": 3,
          "currency": "USD",
          "occupancy": 2,
          "total_matched": 187,
          "returned": 1,
          "limit": 100,
          "offset": 0,
          "sort": "price_asc",
          "resolved_destination": { "kind": "region", "label": "Dubai, United Arab Emirates", "region_id": "6053839" },
          "facets": {
            "amenities": [{ "value": "Pool", "count": 74 }],
            "themes": [], "tags": [], "categories": [], "room_tags": [],
            "board_types": [{ "value": "RO", "count": 68 }, { "value": "BB", "count": 5 }],
            "refundability": [{ "value": "non_refundable", "count": 47 }],
            "price": { "min": 78.0, "max": 940.0 },
            "star": { "min": 1, "max": 5 }
          },
          "candidate_set": { "examined": 1000, "cap": 1000, "truncated": true },
          "properties": [{
            "property_id": "H0000474111",
            "name": "Grand Test Hotel",
            "city": "Dubai",
            "country_code": "AE",
            "address": "Sheikh Zayed Road",
            "star_rating": 4.5,
            "category_name": "Hotel",
            "image_url": "https://images.example/1.jpg",
            "images": [{ "url": "https://images.example/1.jpg", "caption": "Lobby", "hero": true, "category": "Lobby" }],
            "latitude": null,
            "longitude": null,
            "distance_km": 3.4,
            "min_rate_per_night": 180.5,
            "total_amount": 541.5,
            "currency": "USD",
            "refundable": true,
            "amenities": [{ "code": "1073743182", "name": "Outdoor pool", "icon": "pool" }],
            "themes": ["Beachfront"],
            "property_tags": ["Top Rated"],
            "room_tags": ["Ocean View"],
            "rooms": [{
              "room_id": "200123",
              "name": "Deluxe King, Sea View",
              "bed_summary": "1 King Bed",
              "max_occupancy": 3,
              "room_category": "Deluxe",
              "images": [], "amenities": [], "tags": ["Ocean View"],
              "rates": [{
                "rate_id": "0f3a9c2e4b7d4e1f8a6b5c3d2e1f0a9b",
                "name": "Flexible rate",
                "refundable": true,
                "refundability": "partially_refundable",
                "cancellation_policy": "Free cancellation until 48h before check-in",
                "cancel_deadline": "2026-11-18T12:00:00Z",
                "nightly_rate": 180.5,
                "total_rate": 541.5,
                "currency": "USD",
                "taxes_and_fees": 54.15,
                "total_with_taxes": 595.65,
                "includes_breakfast": true,
                "includes_wifi": true,
                "board_type": "BB",
                "board_name": "Bed & Breakfast",
                "payment_type": "PAY_LATER",
                "confirmation": "instant",
                "cancel_penalties": [
                  { "start": "2026-11-18T12:00:00Z", "end": "2026-11-20T14:00:00Z", "percent": 100, "currency": "USD" }
                ],
                "some_future_field": { "ignored": true }
              }]
            }]
          }]
        }
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var result = await transport.SearchByLocationAsync(new AbedsSearchRequest
        {
            RegionId = "6053839",
            Checkin = "2026-11-20",
            Checkout = "2026-11-23",
            ChildrenAges = new List<int> { 4, 9 },
        });

        var uri = Assert.Single(handler.Requests).RequestUri!.ToString();
        Assert.EndsWith("/client/v1/search/by-location", uri);
        var body = handler.Bodies.Single();
        Assert.Contains("\"region_id\":\"6053839\"", body);
        Assert.DoesNotContain("currency", body);
        Assert.Contains("\"children_ages\":[4,9]", body);

        Assert.Equal("SUCCESS", result.Status);
        Assert.Equal(412, result.ExecutionTimeMs);
        Assert.Equal(187, result.TotalMatched);
        Assert.Equal("6053839", result.ResolvedDestination.RegionId);
        Assert.Equal("BB", result.Facets.BoardTypes[1].Value);
        Assert.Equal(47, Assert.Single(result.Facets.Refundability).Count);
        Assert.Equal(940.0, result.Facets.Price.Max);
        Assert.Equal(1000, result.CandidateSet.Examined);
        Assert.Equal(1000, result.CandidateSet.Cap);
        Assert.True(result.CandidateSet.Truncated);

        var property = Assert.Single(result.Properties);
        Assert.Equal("H0000474111", property.PropertyId);
        Assert.Null(property.Latitude);
        Assert.Equal(4.5, property.StarRating);
        Assert.Equal(3.4, property.DistanceKm);
        Assert.Equal("https://images.example/1.jpg", property.ImageUrl);
        Assert.Equal("pool", Assert.Single(property.Amenities).Icon);

        var rate = Assert.Single(Assert.Single(property.Rooms).Rates);
        Assert.Equal("0f3a9c2e4b7d4e1f8a6b5c3d2e1f0a9b", rate.RateId);
        Assert.Equal("partially_refundable", rate.Refundability);
        Assert.Equal(595.65, rate.TotalWithTaxes);
        Assert.True(rate.IncludesBreakfast);
        Assert.Equal("BB", rate.BoardType);
        Assert.Equal("Bed & Breakfast", rate.BoardName);
        Assert.Equal("instant", rate.Confirmation);
        var penalty = Assert.Single(rate.CancelPenalties);
        Assert.Equal(100, penalty.Percent);
        Assert.Equal("2026-11-20T14:00:00Z", penalty.End);
    }

    [Fact]
    public async Task Booking_notifications_deserialize_as_property_notes_with_no_query_string()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """
        {
          "itinerary_id": "10123456789",
          "execution_time_ms": 3,
          "notifications": [
            { "notification_id": "notif_checkin_10123456789", "type": "CHECKIN_INSTRUCTION",
              "title": "Check-in details", "content": "Check-in opens at 15:00.",
              "issued_at": "2026-08-01T09:14:22Z" },
            { "notification_id": "notif_parking_10123456789", "type": "PARKING_INFO",
              "title": "Parking and transfers", "content": "Parking is reserved for Test Test.",
              "issued_at": "2026-08-01T09:14:22Z" }
          ]
        }
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var notes = await transport.GetBookingNotificationsAsync("10123456789");

        Assert.Equal("10123456789", notes.ItineraryId);
        Assert.Equal(3, notes.ExecutionTimeMs);
        Assert.Equal(2, notes.Notifications.Count);
        Assert.Equal("CHECKIN_INSTRUCTION", notes.Notifications[0].Type);
        Assert.Equal("Check-in details", notes.Notifications[0].Title);
        Assert.Equal("Check-in opens at 15:00.", notes.Notifications[0].Content);
        Assert.Equal("2026-08-01T09:14:22Z", notes.Notifications[0].IssuedAt);
        Assert.Equal("PARKING_INFO", notes.Notifications[1].Type);

        var uri = Assert.Single(handler.Requests).RequestUri!.ToString();
        Assert.EndsWith("/client/v1/bookings/10123456789/notifications", uri);
        Assert.DoesNotContain("?", uri);
    }

    [Fact]
    public async Task Cancelling_some_rooms_sends_room_indexes_and_reads_the_room_fields()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """
        {"success":true,"test_mode":false,"itinerary_id":"10123456789","status":"CONFIRMED",
         "refund_amount":200.00,"currency":"USD","execution_time_ms":1830,
         "message":"Room 2 of itinerary 10123456789 cancelled.",
         "penalty_amount":0.00,"cancelled_room_indexes":[1],
         "rooms":[{"room_index":1,"status":"CANCELLED","refund_amount":200.00,"penalty_amount":0.00,
                   "cancelled_at":"2026-11-30T09:15:00Z"}],
         "partially_cancelled":true,"active_room_count":1,"active_total_amount":100.00,
         "a_field_from_the_future":{"x":1}}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var result = await transport.CancelBookingAsync("10123456789", "Guest request", new[] { 1, 2 });

        var request = Assert.Single(handler.Requests);
        Assert.Equal(HttpMethod.Delete, request.Method);
        Assert.EndsWith("/client/v1/bookings/10123456789", request.RequestUri!.AbsolutePath);
        var query = Uri.UnescapeDataString(request.RequestUri.Query);
        Assert.Contains("room_indexes=1,2", query);
        Assert.Contains("reason=Guest request", query);
        Assert.Equal("CONFIRMED", result.Status);
        Assert.Equal(200, result.RefundAmount);
        Assert.Equal(0, result.PenaltyAmount);
        Assert.Equal(new[] { 1 }, result.CancelledRoomIndexes);
        var room = Assert.Single(result.Rooms);
        Assert.Equal(1, room.RoomIndex);
        Assert.Equal("CANCELLED", room.Status);
        Assert.Equal(200, room.RefundAmount);
        Assert.False(room.AlreadyCancelled);
        Assert.Equal("2026-11-30T09:15:00Z", room.CancelledAt);
        Assert.True(result.PartiallyCancelled);
        Assert.Equal(1, result.ActiveRoomCount);
        Assert.Equal(100, result.ActiveTotalAmount);
    }

    [Fact]
    public async Task Quoting_some_rooms_sends_room_indexes_and_reads_the_room_figures()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """
        {"itinerary_id":"10123456789","currency":"USD","penalty_amount":0.00,"refund_amount":200.00,
         "is_free_cancellation":true,"cancel_deadline":"2026-12-20T12:00:00Z","execution_time_ms":412,
         "message":"Free cancellation applies until 2026-12-20T12:00:00Z. Full refund of 200.00 USD.",
         "room_indexes":[1],
         "rooms":[{"room_index":1,"penalty_amount":0.00,"refund_amount":200.00,"is_free_cancellation":true,
                   "cancel_deadline":"2026-12-20T12:00:00Z"}]}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var quote = await transport.GetCancelPenaltiesAsync("10123456789", new[] { 1 });

        var request = Assert.Single(handler.Requests);
        Assert.EndsWith("/client/v1/bookings/10123456789/cancel-penalties", request.RequestUri!.AbsolutePath);
        Assert.Equal("?room_indexes=1", request.RequestUri.Query);
        Assert.Equal(new[] { 1 }, quote.RoomIndexes);
        var room = Assert.Single(quote.Rooms);
        Assert.Equal(200, room.RefundAmount);
        Assert.True(room.IsFreeCancellation);
        Assert.Equal("2026-12-20T12:00:00Z", room.CancelDeadline);
    }

    [Fact]
    public async Task Plain_cancel_and_quote_calls_send_no_room_indexes_and_old_json_leaves_the_new_fields_empty()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """
        {"success":true,"test_mode":false,"itinerary_id":"10123456789","status":"CANCELLED",
         "refund_amount":720.00,"currency":"USD","execution_time_ms":9,"message":"cancelled"}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var result = await transport.CancelBookingAsync("10123456789");
        var viaEmptySelection = await transport.CancelBookingAsync("10123456789", null, Array.Empty<int>());

        Assert.All(handler.Requests, r => Assert.DoesNotContain("room_indexes", r.RequestUri!.Query));
        Assert.Equal("CANCELLED", result.Status);
        Assert.Equal(720, result.RefundAmount);
        Assert.Null(result.PenaltyAmount);
        Assert.Empty(result.CancelledRoomIndexes);
        Assert.Empty(result.Rooms);
        Assert.False(result.PartiallyCancelled);
        Assert.Null(result.ActiveRoomCount);
        Assert.Null(result.ActiveTotalAmount);
        Assert.Equal(720, viaEmptySelection.RefundAmount);

        var booking = System.Text.Json.JsonSerializer.Deserialize<AbedsBooking>(
            """{"itinerary_id":"10123456789","status":"CONFIRMED","total_amount":300.00,"currency":"USD","future":1}""",
            AbedsJson.Options)!;
        Assert.Empty(booking.Rooms);
        Assert.Null(booking.ActiveTotalAmount);
    }

    [Fact]
    public async Task A_booking_read_carries_the_cancelled_room_fields()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """
        {"itinerary_id":"10123456789","status":"CONFIRMED","total_amount":300.00,"currency":"USD",
         "active_total_amount":100.00,
         "rooms":[{"room_index":0,"total_amount":100.00,"refundable":true},
                  {"room_index":1,"total_amount":200.00,"refundable":true,"status":"CANCELLED",
                   "cancelled_at":"2026-11-30T09:15:00Z","refund_amount":200.00,"penalty_amount":0.00}]}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var booking = await transport.GetBookingAsync("10123456789");

        Assert.Equal(300, booking.TotalAmount);
        Assert.Equal(100, booking.ActiveTotalAmount);
        Assert.Equal(2, booking.Rooms.Count);
        Assert.Null(booking.Rooms[0].Status);
        Assert.Null(booking.Rooms[0].RefundAmount);
        Assert.Equal("CANCELLED", booking.Rooms[1].Status);
        Assert.Equal(200, booking.Rooms[1].RefundAmount);
        Assert.Equal(0, booking.Rooms[1].PenaltyAmount);
        Assert.Equal("2026-11-30T09:15:00Z", booking.Rooms[1].CancelledAt);
    }

    [Fact]
    public async Task Cancel_penalties_deserialize_into_the_pinned_shape()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """
        {"itinerary_id":"10123456789","currency":"USD","penalty_amount":0.00,"refund_amount":720.00,
         "is_free_cancellation":true,"cancel_deadline":"2026-11-19T12:00:00Z",
         "execution_time_ms":7,"message":"Free cancellation until 2026-11-19"}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var quote = await transport.GetCancelPenaltiesAsync("10123456789");

        Assert.Equal("10123456789", quote.ItineraryId);
        Assert.Equal("USD", quote.Currency);
        Assert.Equal(0, quote.PenaltyAmount);
        Assert.Equal(720, quote.RefundAmount);
        Assert.True(quote.IsFreeCancellation);
        Assert.Equal("2026-11-19T12:00:00Z", quote.CancelDeadline);
        Assert.Equal(7, quote.ExecutionTimeMs);
    }

    [Fact]
    public async Task A_partial_update_only_serializes_the_fields_that_were_set()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """
        {"success":true,"test_mode":false,"itinerary_id":"10123456789","execution_time_ms":12,
         "message":"updated","booking":{"itinerary_id":"10123456789"}}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var updated = await transport.UpdateBookingAsync(new AbedsUpdateBookingRequest
        {
            ItineraryId = "10123456789",
            Guest = new AbedsGuestPatch { Email = "new@example.com" },
        });

        Assert.True(updated.Success);
        Assert.Equal("10123456789", updated.ItineraryId);
        Assert.Equal(12, updated.ExecutionTimeMs);

        var body = handler.Bodies.Single();
        Assert.Contains("\"email\":\"new@example.com\"", body);
        Assert.DoesNotContain("first_name", body);
        Assert.DoesNotContain("special_instructions", body);
    }

    [Fact]
    public async Task Query_parameters_are_built_from_the_query_dto()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """{"total":0,"returned":0,"limit":50,"offset":0,"properties":[]}""");
        using var transport = new RestTransport(OptionsFor(handler));

        await transport.ListPropertiesAsync(new AbedsPropertyQuery
        {
            Q = "grand",
            CountryCode = "AE",
            StarMin = 4,
            Limit = 250,
        });

        var uri = Assert.Single(handler.Requests).RequestUri!.ToString();
        Assert.Contains("/client/v1/content/properties?", uri);
        Assert.Contains("q=grand", uri);
        Assert.Contains("country_code=AE", uri);
        Assert.Contains("star_min=4", uri);
        Assert.Contains("limit=250", uri);
        Assert.DoesNotContain("offset=", uri);
        Assert.DoesNotContain("city=", uri);
    }

    [Fact]
    public async Task Property_search_posts_to_by_property()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """{"status":"SUCCESS","properties":[]}""");
        using var transport = new RestTransport(OptionsFor(handler));

        await transport.SearchByPropertyAsync(new AbedsSearchRequest
        {
            PropertyIds = new List<string> { "H0000474111" },
            Checkin = "2026-11-20",
            Checkout = "2026-11-23",
        });

        Assert.EndsWith("/client/v1/search/by-property", Assert.Single(handler.Requests).RequestUri!.ToString());
        Assert.Contains("\"property_ids\":[\"H0000474111\"]", handler.Bodies.Single());
    }

    [Fact]
    public async Task Quote_sends_the_offer_id_and_reads_the_display_and_confirmation_fields()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """
        {"prebook_token":"TEST-HOLD-abc","hold_token":"TEST-HOLD-abc","expires_in_sec":900,"expires_at":"2026-10-21T10:15:00Z",
         "property_id":"H0000474111","room_id":"322353674","rate_id":"0f3a9c2e4b7d4e1f8a6b5c3d2e1f0a9b",
         "nightly_rate":54.86,"total_rate":402.93,"currency":"AED",
         "display_total_rate":109.72,"display_currency":"USD",
         "refundable":false,"cancellation_policy":"Non-refundable.",
         "cancel_deadline":"2026-12-09T18:00:00+04:00","confirmation":"on_request",
         "test_mode":true,"execution_time_ms":40}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        using var client = new AbedsClient(OptionsFor(handler));

        var quote = await client.Bookings.QuoteAsync("0f3a9c2e4b7d4e1f8a6b5c3d2e1f0a9b");

        Assert.EndsWith("/client/v1/bookings/quote", Assert.Single(handler.Requests).RequestUri!.ToString());
        var body = handler.Bodies.Single();
        Assert.Equal("{\"rate_id\":\"0f3a9c2e4b7d4e1f8a6b5c3d2e1f0a9b\"}", body);
        Assert.Equal("0f3a9c2e4b7d4e1f8a6b5c3d2e1f0a9b", quote.RateId);

        Assert.Equal("TEST-HOLD-abc", quote.HoldToken);
        Assert.Equal("TEST-HOLD-abc", quote.PrebookToken);
        Assert.Equal("AED", quote.Currency);
        Assert.Equal(109.72, quote.DisplayTotalRate);
        Assert.Equal("USD", quote.DisplayCurrency);
        Assert.Equal("on_request", quote.Confirmation);
        Assert.Equal("2026-12-09T18:00:00+04:00", quote.CancelDeadline);
        Assert.True(quote.TestMode);
    }

    [Fact]
    public async Task Create_sends_the_hold_token_and_guest_and_omits_unset_echo_fields()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """
        {"success":true,"test_mode":true,"itinerary_id":"TEST-71234567890","booking_id":"TEST-BKG-1",
         "status":"CONFIRMED","execution_time_ms":20,"message":"ok",
         "booking":{"booking_id":"TEST-BKG-1","itinerary_id":"TEST-71234567890","status":"CONFIRMED",
                    "guest":{"first_name":"Test","last_name":"Test","email":"jane@example.com","phone":""}}}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var created = await transport.CreateBookingAsync(new AbedsCreateBookingRequest
        {
            HoldToken = "TEST-HOLD-abc",
            Guest = new AbedsGuest { FirstName = "Jane", LastName = "Doe", Email = "jane@example.com", Title = "MS", BirthDate = "1990-04-01" },
        });

        Assert.EndsWith("/client/v1/bookings", Assert.Single(handler.Requests).RequestUri!.ToString());
        var body = handler.Bodies.Single();
        Assert.Contains("\"hold_token\":\"TEST-HOLD-abc\"", body);
        Assert.Contains("\"first_name\":\"Jane\"", body);
        Assert.Contains("\"title\":\"MS\"", body);
        Assert.Contains("\"birth_date\":\"1990-04-01\"", body);
        Assert.DoesNotContain("rate_id", body);
        Assert.DoesNotContain("property_id", body);
        Assert.DoesNotContain("occupancy", body);
        Assert.DoesNotContain("currency", body);

        Assert.True(created.TestMode);
        Assert.Equal("CONFIRMED", created.Status);
        Assert.Equal("TEST-71234567890", created.Booking.ItineraryId);
    }

    [Fact]
    public async Task Property_content_reads_structured_policies_and_fees()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """
        {"property_id":"H0000474111","name":"Melody Queen","latitude":25.27073,"longitude":55.308012,
         "policies":{"know_before_you_go":["Only registered guests are allowed."],"pets":"Not allowed"},
         "fees":{"mandatory":["City tax: AED 15 per night"],"optional":["Breakfast: AED 15"]},
         "spoken_languages":[],"catalog_hotel_id":null,"execution_time_ms":2}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var property = await transport.GetPropertyAsync("H0000474111");

        Assert.Equal(25.27073, property.Latitude);
        Assert.Equal("Only registered guests are allowed.", property.Policies["know_before_you_go"][0].GetString());
        Assert.Equal("Not allowed", property.Policies["pets"].GetString());
        Assert.Equal("City tax: AED 15 per night", property.Fees["mandatory"][0].GetString());
        Assert.EndsWith("/client/v1/content/properties/H0000474111", Assert.Single(handler.Requests).RequestUri!.ToString());
    }

    [Fact]
    public async Task Webhook_journal_reads_an_object_payload_and_multi_valued_headers()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """
        {"total":1,"returned":1,"limit":50,"offset":0,"notifications":[{
          "notification_id":"n1","itinerary_id":"71234567890","event_type":"itinerary.supplier.confirm",
          "endpoint":"prod","status":"PROCESSED","property_hcn":"HCN-1","created_at":"2026-10-21T08:00:00Z",
          "raw_payload":{"event_type":"itinerary.supplier.confirm","itinerary_id":"71234567890"},
          "headers":{"Content-Type":["application/json"],"Authorization":["[redacted]"]}}]}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var page = await transport.ListNotificationsAsync(new AbedsNotificationQuery());

        var n = Assert.Single(page.Notifications);
        Assert.Equal("71234567890", n.RawPayload!.Value.GetProperty("itinerary_id").GetString());
        Assert.Equal("application/json", Assert.Single(n.Headers["Content-Type"]));
        Assert.EndsWith("/client/v1/webhooks/notifications", Assert.Single(handler.Requests).RequestUri!.ToString());
    }

    [Fact]
    public async Task Region_detail_tolerates_null_coordinates_and_reads_ancestor_references()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """
        {"region_id":"6053839","type":"city","name":"Dubai","center_latitude":null,"center_longitude":null,
         "property_count":6005,"polygon":{"type":"Polygon","coordinates":[]},
         "ancestors":[{"id":"189","type":"country"}]}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var region = await transport.GetRegionAsync("6053839", new[] { "polygon", "ancestors" });

        Assert.Null(region.CenterLatitude);
        Assert.Equal("Polygon", region.Polygon!.Value.GetProperty("type").GetString());
        var ancestor = Assert.Single(region.Ancestors);
        Assert.Equal("189", ancestor.Id);
        Assert.Equal("country", ancestor.Type);
        Assert.Contains("include=polygon%2Cancestors", Assert.Single(handler.Requests).RequestUri!.ToString());
    }

    [Fact]
    public async Task Cursor_paging_is_sent_and_next_cursor_is_read()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """{"total":2,"returned":1,"limit":1,"offset":0,"next_cursor":"1","properties":[{"property_id":"1","latitude":null}]}""");
        using var transport = new RestTransport(OptionsFor(handler));

        var page = await transport.ListPropertiesAsync(new AbedsPropertyQuery { Limit = 1, Cursor = "0" });

        Assert.Equal("1", page.NextCursor);
        Assert.Null(page.Properties[0].Latitude);
        Assert.Contains("cursor=0", Assert.Single(handler.Requests).RequestUri!.ToString());
    }

    [Fact]
    public async Task Health_and_fx_rates_are_read_from_the_client_surface()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """
        {"status":"healthy","service":"abeds-partner-api","version":"1.0.0","db":"up",
         "base":"USD","rates":{"AED":3.6725,"USD":1},"updated_at":"2026-10-21T00:02:32Z"}
        """);
        using var transport = new RestTransport(OptionsFor(handler));

        var health = await transport.GetHealthAsync();
        var fx = await transport.GetFxRatesAsync();

        Assert.Equal("healthy", health.Status);
        Assert.Equal(3.6725, fx.Rates["AED"]);
        Assert.EndsWith("/client/v1/health", handler.Requests[0].RequestUri!.ToString());
        Assert.EndsWith("/client/v1/fx-rates", handler.Requests[1].RequestUri!.ToString());
    }

    [Fact]
    public async Task Messages_default_to_a_guest_sender_and_omit_empty_fields()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """{"success":true,"message_id":"m1","itinerary_id":"71234567890","message":{}}""");
        using var transport = new RestTransport(OptionsFor(handler));

        await transport.SendMessageAsync(new AbedsSendMessageRequest { ItineraryId = "71234567890", MessageText = "Late arrival" });

        var body = handler.Bodies.Single();
        Assert.Contains("\"sender_type\":\"GUEST\"", body);
        Assert.DoesNotContain("sender_name", body);
    }

    [Fact]
    public async Task The_search_client_refuses_a_mixed_request_before_sending_it()
    {
        var handler = new StubHandler(HttpStatusCode.OK, """{"status":"SUCCESS","properties":[]}""");
        using var client = new AbedsClient(OptionsFor(handler));

        await Assert.ThrowsAsync<ArgumentException>(() => client.Search.SearchByLocationAsync(new AbedsSearchRequest
        {
            RegionId = "6053839",
            PropertyIds = new List<string> { "H0000474111" },
        }));
        await Assert.ThrowsAsync<ArgumentException>(() => client.Search.SearchByLocationAsync(new AbedsSearchRequest()));
        await Assert.ThrowsAsync<ArgumentException>(() => client.Search.SearchByPropertyAsync(new AbedsSearchRequest { RegionId = "6053839" }));
        Assert.Empty(handler.Requests);

        await client.Search.SearchByPropertyAsync(new AbedsSearchRequest { PropertyIds = new List<string> { "H0000474111" } });
        Assert.Single(handler.Requests);
    }

    /// <summary>A canned <see cref="HttpMessageHandler"/> that records what it was asked to send.</summary>
    private sealed class StubHandler : HttpMessageHandler
    {
        private readonly HttpStatusCode _status;
        private readonly string _payload;

        public StubHandler(HttpStatusCode status, string payload)
        {
            _status = status;
            _payload = payload;
        }

        public List<HttpRequestMessage> Requests { get; } = new();

        public List<string> Bodies { get; } = new();

        protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
        {
            Requests.Add(request);
            if (request.Content is not null)
            {
                Bodies.Add(await request.Content.ReadAsStringAsync(cancellationToken));
            }

            return new HttpResponseMessage(_status)
            {
                Content = new StringContent(_payload, Encoding.UTF8, "application/json"),
            };
        }
    }
}


/// <summary>The REST wire format of a quote and a booking reads into the same tax fields as gRPC.</summary>
public class RestTaxJsonTests
{
    [Fact]
    public void A_quote_reads_its_tax_lines_with_the_local_figure()
    {
        const string json = """
        {"prebook_token":"h1","hold_token":"h1","total_rate":249.23,"currency":"USD",
         "taxes_and_fees":52.31,"due_at_property":5.45,"total_with_taxes":254.68,
         "tax_lines":[
           {"kind":"tax","name":"tax_and_service_fee","amount":26.03,"currency":"USD","included":true},
           {"kind":"tax","name":"mandatory_tax","amount":5.45,"currency":"USD","included":false,
            "local_amount":20.00,"local_currency":"AED","type":"local_tax","category":"tax"}],
         "remarks":["Check-in begins at 4:00 PM."]}
        """;

        var quote = System.Text.Json.JsonSerializer.Deserialize<AbedsQuote>(json, AbedsJson.Options)!;

        Assert.Equal(2, quote.TaxLines.Count);
        Assert.Equal(20.00, quote.TaxLines[1].LocalAmount);
        Assert.Equal("AED", quote.TaxLines[1].LocalCurrency);
        Assert.Equal("local_tax", quote.TaxLines[1].Type);
        Assert.Equal("tax", quote.TaxLines[1].Category);
        Assert.False(quote.TaxLines[1].Included);
        Assert.Equal(254.68, quote.TotalWithTaxes);
        Assert.Equal(5.45, quote.DueAtProperty);
        Assert.Single(quote.Remarks);
    }

    [Fact]
    public void A_booking_reads_its_book_time_tax_lines()
    {
        const string json = """
        {"booking_id":"ABD-BKG-1","total_amount":249.23,"currency":"USD","due_at_property":5.45,
         "tax_lines":[{"kind":"fee","name":"property_fee","amount":20.83,"currency":"USD","included":true}],
         "remarks":["Photo ID required."]}
        """;

        var booking = System.Text.Json.JsonSerializer.Deserialize<AbedsBooking>(json, AbedsJson.Options)!;

        Assert.Single(booking.TaxLines);
        Assert.Equal("property_fee", booking.TaxLines[0].Name);
        Assert.Equal(5.45, booking.DueAtProperty);
        Assert.Equal(new[] { "Photo ID required." }, booking.Remarks);
    }
}
