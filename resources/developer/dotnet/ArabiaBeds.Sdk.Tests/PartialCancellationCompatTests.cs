using System.Net;
using System.Text;
using ArabiaBeds.Sdk.Mapping;
using ArabiaBeds.Sdk.Models;
using ArabiaBeds.Sdk.Transport;
using Google.Protobuf;
using Grpc.Net.Client;
using Xunit;
using Pb = ArabiaBeds.Sdk.Grpc;

namespace ArabiaBeds.Sdk.Tests;

/// <summary>
/// SDK 1.1.0 (partial cancellation) keeps every 1.0.0 call working: the existing BookingsClient
/// calls resolve to the same transport methods, a custom transport written against 1.0.0 keeps
/// working through the default interface methods, the wire forms are what the contract says, and
/// a 1.0.0-era JSON answer deserialises with the new fields left empty.
/// </summary>
public class PartialCancellationCompatTests
{
    private static AbedsClientOptions Options() => new()
    {
        BaseUrl = "https://partners.example.test",
        ApiKey = "abeds_test_pk_7f3c1d29",
        ApiSecret = "abeds_test_sk_2b9e5a41c6d8",
        Transport = AbedsTransport.Rest,
    };

    [Fact]
    public async Task Existing_BookingsClient_calls_resolve_to_the_1_0_transport_methods()
    {
        var t = new RecordingTransport();
        using var client = new AbedsClient(Options(), t);

        await client.Bookings.CancelAsync("IT");
        await client.Bookings.CancelAsync("IT", "r");
        await client.Bookings.CancelAsync("IT", "r", default);
        await client.Bookings.CancelAsync("IT", null, CancellationToken.None);
        await client.Bookings.CancelAsync("IT", reason: "r", cancellationToken: CancellationToken.None);
        await client.Bookings.GetCancelPenaltiesAsync("IT");
        await client.Bookings.GetCancelPenaltiesAsync("IT", default);
        await client.Bookings.GetCancelPenaltiesAsync("IT", CancellationToken.None);

        Assert.Equal(
            new[] { "cancel:IT:", "cancel:IT:r", "cancel:IT:r", "cancel:IT:", "cancel:IT:r", "quote:IT", "quote:IT", "quote:IT" },
            t.Calls);
    }

    [Fact]
    public async Task A_1_0_custom_transport_keeps_working_and_refuses_a_selection_it_cannot_honour()
    {
        IAbedsTransport t = new RecordingTransport();

        // An empty or null selection is the 1.0 call, through the default interface method.
        await t.CancelBookingAsync("IT", "r", Array.Empty<int>());
        await t.CancelBookingAsync("IT", null, (IReadOnlyList<int>)null!);
        await t.GetCancelPenaltiesAsync("IT", Array.Empty<int>());
        await t.GetCancelPenaltiesAsync("IT", (IReadOnlyList<int>)null!);
        Assert.Equal(new[] { "cancel:IT:r", "cancel:IT:", "quote:IT", "quote:IT" }, ((RecordingTransport)t).Calls);

        // A selection is never silently widened to the whole booking.
        await Assert.ThrowsAsync<NotSupportedException>(() => t.CancelBookingAsync("IT", null, new[] { 1 }));
        await Assert.ThrowsAsync<NotSupportedException>(() => t.GetCancelPenaltiesAsync("IT", new[] { 1 }));
        Assert.Equal(4, ((RecordingTransport)t).Calls.Count);

        using var client = new AbedsClient(Options(), t);
        await Assert.ThrowsAsync<NotSupportedException>(() => client.Bookings.CancelAsync("IT", null, new[] { 0 }));
        await client.Bookings.CancelAsync("IT", "r", Array.Empty<int>());
        Assert.Equal("cancel:IT:r", ((RecordingTransport)t).Calls[^1]);
    }

    [Fact]
    public async Task Fallback_does_not_swallow_a_refused_selection_or_try_the_other_transport()
    {
        var primary = new RecordingTransport(AbedsTransport.Grpc);
        var secondary = new RecordingTransport(AbedsTransport.Rest);
        using var fallback = new FallbackTransport(primary, secondary);

        await Assert.ThrowsAsync<NotSupportedException>(() => fallback.CancelBookingAsync("IT", null, new[] { 1 }));
        await Assert.ThrowsAsync<NotSupportedException>(() => fallback.GetCancelPenaltiesAsync("IT", new[] { 1 }));
        Assert.Empty(secondary.Calls);

        // An empty selection through the fallback is the 1.0 call on the primary.
        await fallback.CancelBookingAsync("IT", "r", Array.Empty<int>());
        Assert.Equal(new[] { "cancel:IT:r" }, primary.Calls);
        Assert.Empty(secondary.Calls);
    }

    [Fact]
    public async Task Rest_sends_room_indexes_as_one_encoded_comma_list_and_nothing_without_a_selection()
    {
        var handler = new Stub("""{"success":true,"status":"CONFIRMED","refund_amount":1}""");
        var o = Options();
        o.HttpMessageHandler = handler;
        using var rest = new RestTransport(o);

        await rest.CancelBookingAsync("IT", null, new[] { 1, 2 });
        await rest.GetCancelPenaltiesAsync("IT", new[] { 0, 2 });
        await rest.CancelBookingAsync("IT", "Guest request", null!);
        await rest.CancelBookingAsync("IT", "Guest request");
        await rest.GetCancelPenaltiesAsync("IT", Array.Empty<int>());
        await rest.GetCancelPenaltiesAsync("IT");

        Assert.Equal("?room_indexes=1%2C2", handler.Uris[0].Query);
        Assert.Equal("?room_indexes=0%2C2", handler.Uris[1].Query);
        Assert.Equal(handler.Uris[3].PathAndQuery, handler.Uris[2].PathAndQuery);
        Assert.Equal("/client/v1/bookings/IT?reason=Guest%20request", handler.Uris[3].PathAndQuery);
        Assert.Equal(handler.Uris[5].PathAndQuery, handler.Uris[4].PathAndQuery);
        Assert.Equal("/client/v1/bookings/IT/cancel-penalties", handler.Uris[5].PathAndQuery);
    }

    [Fact]
    public void A_1_0_era_answer_deserialises_with_the_new_fields_empty_and_unknown_fields_ignored()
    {
        var penalties = System.Text.Json.JsonSerializer.Deserialize<AbedsCancelPenalties>(
            """{"itinerary_id":"IT","currency":"USD","penalty_amount":50,"refund_amount":250,"is_free_cancellation":false,"cancel_deadline":"2099-02-20T00:00:00Z","execution_time_ms":3,"message":"m","later":{"x":[1]}}""",
            AbedsJson.Options)!;
        Assert.Equal(250, penalties.RefundAmount);
        Assert.Empty(penalties.RoomIndexes);
        Assert.Empty(penalties.Rooms);

        // A 1.0-era booking read with the v1 room fields that 1.0 never mapped.
        var booking = System.Text.Json.JsonSerializer.Deserialize<AbedsBooking>(
            """
            {"itinerary_id":"IT","status":"CONFIRMED","total_amount":300.05,"currency":"USD","room_count":2,
             "rooms":[{"room_index":0,"room_id":"R1","rate_id":"rt","rate_plan_id":"x","board_type":"BB","adults":2,"children_ages":[4],
                       "nightly_amount":50,"total_amount":100,"refundable":true,"refundability":"refundable","cancellation_policy":"free",
                       "cancel_deadline":"2099-02-20T00:00:00Z","cancel_penalties":[{"start":"a","amount":1}],"tax_lines":[],"remarks":["r"],
                       "guests":[{"first_name":"A","last_name":"B"}]}]}
            """,
            AbedsJson.Options)!;
        var room = Assert.Single(booking.Rooms);
        Assert.Equal(new[] { 4 }, room.ChildrenAges);
        Assert.Null(room.Status);
        Assert.Null(room.CancelledAt);
        Assert.Null(room.RefundAmount);
        Assert.Null(room.PenaltyAmount);
        Assert.Null(booking.ActiveTotalAmount);

        // A room cancellation without the omitempty fields.
        var cancel = System.Text.Json.JsonSerializer.Deserialize<AbedsCancelBookingResult>(
            """{"success":true,"status":"CONFIRMED","penalty_amount":0,"rooms":[{"room_index":1,"status":"CANCELLED","refund_amount":5,"penalty_amount":0}],"active_room_count":0}""",
            AbedsJson.Options)!;
        Assert.Equal(0, cancel.PenaltyAmount);
        Assert.Equal(0, cancel.ActiveRoomCount);
        Assert.False(Assert.Single(cancel.Rooms).AlreadyCancelled);
        Assert.Equal("", cancel.Rooms[0].CancelledAt);
    }

    [Fact]
    public void ProtoMapper_reads_a_present_zero_as_zero_and_an_absent_figure_as_null()
    {
        var room = ProtoMapper.ToModel(new Pb.BookingRoom { RoomIndex = 1, Status = "CANCELLED", RefundAmount = 0, PenaltyAmount = 0 });
        Assert.Equal(0, room.RefundAmount);
        Assert.Equal(0, room.PenaltyAmount);
        var live = ProtoMapper.ToModel(new Pb.BookingRoom { RoomIndex = 0, TotalAmount = 10 });
        Assert.Null(live.RefundAmount);
        Assert.Null(live.PenaltyAmount);
        Assert.Null(live.Status);

        var done = ProtoMapper.ToModel(new Pb.CancelBookingResponse { Status = "CANCELLED", ActiveRoomCount = 0, ActiveTotalAmount = 0 });
        Assert.Equal(0, done.ActiveRoomCount);
        Assert.Equal(0, done.ActiveTotalAmount);
        Assert.Null(done.PenaltyAmount);

        var quote = ProtoMapper.ToModel(new Pb.CancelPenaltiesResponse { ItineraryId = "IT", RefundAmount = 1 });
        Assert.Empty(quote.RoomIndexes);
        Assert.Empty(quote.Rooms);
    }

    [Fact]
    public async Task Grpc_sends_the_selection_as_field_3_and_a_1_0_call_encodes_exactly_as_before()
    {
        var handler = new GrpcStub();
        using var channel = GrpcChannel.ForAddress("http://grpc.example.test", new GrpcChannelOptions { HttpHandler = handler });
        var o = Options();
        o.Transport = AbedsTransport.Grpc;
        using var grpc = new GrpcTransport(o, channel);

        await grpc.CancelBookingAsync("IT", "r", new[] { 1, 2 });
        await grpc.CancelBookingAsync("IT", "r");
        await grpc.CancelBookingAsync("IT", "r", Array.Empty<int>());
        await grpc.GetCancelPenaltiesAsync("IT", new[] { 0 });
        await grpc.GetCancelPenaltiesAsync("IT");

        var c1 = Pb.CancelBookingRequest.Parser.ParseFrom(handler.Bodies[0]);
        Assert.Equal(new[] { 1, 2 }, c1.RoomIndexes);
        Assert.Equal("IT", c1.ItineraryId);
        // The 1.0 call and an empty selection put exactly fields 1 and 2 on the wire.
        var old = new Pb.CancelBookingRequest { ItineraryId = "IT", Reason = "r" }.ToByteArray();
        Assert.Equal(old, handler.Bodies[1]);
        Assert.Equal(old, handler.Bodies[2]);
        Assert.Equal(new[] { 0 }, Pb.GetCancelPenaltiesRequest.Parser.ParseFrom(handler.Bodies[3]).RoomIndexes);
        Assert.Equal(new Pb.GetCancelPenaltiesRequest { ItineraryId = "IT" }.ToByteArray(), handler.Bodies[4]);
        Assert.EndsWith("/abeds.v1.BookingService/Cancel", handler.Paths[0]);
        Assert.EndsWith("/abeds.v1.BookingService/GetCancelPenalties", handler.Paths[3]);
    }

    /// <summary>Answers every gRPC call with an empty message of the method's response type.</summary>
    private sealed class GrpcStub : HttpMessageHandler
    {
        public List<byte[]> Bodies { get; } = new();

        public List<string> Paths { get; } = new();

        protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
        {
            var framed = await request.Content!.ReadAsByteArrayAsync(cancellationToken);
            Bodies.Add(framed[5..]);
            Paths.Add(request.RequestUri!.AbsolutePath);
            IMessage reply = request.RequestUri.AbsolutePath.EndsWith("/Cancel", StringComparison.Ordinal)
                ? new Pb.CancelBookingResponse { Success = true, Status = "CANCELLED" }
                : new Pb.CancelPenaltiesResponse { ItineraryId = "IT" };
            var payload = reply.ToByteArray();
            var frame = new byte[5 + payload.Length];
            frame[1] = (byte)(payload.Length >> 24);
            frame[2] = (byte)(payload.Length >> 16);
            frame[3] = (byte)(payload.Length >> 8);
            frame[4] = (byte)payload.Length;
            payload.CopyTo(frame, 5);
            var response = new HttpResponseMessage(HttpStatusCode.OK)
            {
                Version = new Version(2, 0),
                Content = new ByteArrayContent(frame),
            };
            response.Content.Headers.ContentType = new System.Net.Http.Headers.MediaTypeHeaderValue("application/grpc");
            response.TrailingHeaders.Add("grpc-status", "0");
            return response;
        }
    }

    private sealed class Stub : HttpMessageHandler
    {
        private readonly string _payload;

        public Stub(string payload) => _payload = payload;

        public List<Uri> Uris { get; } = new();

        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
        {
            Uris.Add(request.RequestUri!);
            return Task.FromResult(new HttpResponseMessage(HttpStatusCode.OK)
            {
                Content = new StringContent(_payload, Encoding.UTF8, "application/json"),
            });
        }
    }

    /// <summary>A transport written against SDK 1.0.0: it implements only the 1.0 members.</summary>
    private sealed class RecordingTransport : IAbedsTransport
    {
        public RecordingTransport(AbedsTransport kind = AbedsTransport.Rest) => Kind = kind;

        public AbedsTransport Kind { get; }

        public List<string> Calls { get; } = new();

        public Task<AbedsCancelBookingResult> CancelBookingAsync(string itineraryId, string? reason = null, CancellationToken cancellationToken = default)
        {
            Calls.Add($"cancel:{itineraryId}:{reason}");
            return Task.FromResult(new AbedsCancelBookingResult { ItineraryId = itineraryId, Status = "CANCELLED" });
        }

        public Task<AbedsCancelPenalties> GetCancelPenaltiesAsync(string itineraryId, CancellationToken cancellationToken = default)
        {
            Calls.Add($"quote:{itineraryId}");
            return Task.FromResult(new AbedsCancelPenalties { ItineraryId = itineraryId });
        }

        public Task<AbedsStats> GetStatsAsync(CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public void Dispose()
        {
        }

        public Task<AbedsPropertyPage> ListPropertiesAsync(AbedsPropertyQuery query, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsPropertyDetail> GetPropertyAsync(string propertyId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsRoomList> ListRoomsAsync(string propertyId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsRegionPage> ListRegionsAsync(AbedsRegionQuery query, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsRegionDetail> GetRegionAsync(string regionId, IEnumerable<string>? include = null, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsAutocompleteResult> AutocompleteAsync(string q, int limit = 0, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsSearchResult> SearchByLocationAsync(AbedsSearchRequest request, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsSearchResult> SearchByPropertyAsync(AbedsSearchRequest request, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsQuote> QuoteAsync(AbedsQuoteRequest request, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsCreateBookingResult> CreateBookingAsync(AbedsCreateBookingRequest request, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsBookingPage> ListBookingsAsync(AbedsBookingQuery query, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsBooking> GetBookingAsync(string itineraryId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsUpdateBookingResult> UpdateBookingAsync(AbedsUpdateBookingRequest request, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsBookingNotificationList> GetBookingNotificationsAsync(string itineraryId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsMessageList> ListMessagesAsync(string itineraryId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsSendMessageResult> SendMessageAsync(AbedsSendMessageRequest request, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsNotificationPage> ListNotificationsAsync(AbedsNotificationQuery query, CancellationToken cancellationToken = default) => throw new NotSupportedException();
    }
}
