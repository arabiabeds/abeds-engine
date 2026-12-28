using System.Net;
using System.Runtime.CompilerServices;
using System.Text;
using ArabiaBeds.Sdk.Mapping;
using ArabiaBeds.Sdk.Models;
using ArabiaBeds.Sdk.Transport;
using Google.Protobuf;
using Grpc.Core;
using Grpc.Net.Client;
using Xunit;
using Pb = ArabiaBeds.Sdk.Grpc;

namespace ArabiaBeds.Sdk.Tests;

/// <summary>Progressive search: the event mapper, the accumulator, and every transport's stream behaviour.</summary>
public class SearchStreamTests
{
    private static AbedsClientOptions Options(AbedsTransport transport = AbedsTransport.Rest) => new()
    {
        BaseUrl = "https://partners.example.test",
        ApiKey = "abeds_test_pk_7f3c1d29",
        ApiSecret = "abeds_test_sk_2b9e5a41c6d8",
        Transport = transport,
    };

    private static AbedsPropertyAvailability Hotel(string id, double rate, string name = "") => new()
    {
        PropertyId = id,
        Name = string.IsNullOrEmpty(name) ? "Hotel " + id : name,
        MinRatePerNight = rate,
    };

    private static AbedsSearchStreamEvent Event(
        int revision,
        string[] ordered,
        AbedsPropertyAvailability[]? upserts = null,
        string[]? removed = null,
        bool complete = false,
        AbedsSearchResult? summary = null) => new()
    {
        Revision = revision,
        Complete = complete,
        Properties = (upserts ?? Array.Empty<AbedsPropertyAvailability>()).ToList(),
        RemovedPropertyIds = (removed ?? Array.Empty<string>()).ToList(),
        OrderedPropertyIds = ordered.ToList(),
        Summary = summary,
        SuppliersTotal = 3,
        SuppliersAnswered = revision,
        TotalMatched = ordered.Length,
    };

    // ------------------------------------------------------------ mapper

    [Fact]
    public void The_event_maps_every_field_and_reuses_the_property_mapper()
    {
        var proto = new Pb.SearchStreamEvent
        {
            Revision = 4,
            Complete = true,
            PartialResults = true,
            Properties = { new Pb.PropertyAvailability { PropertyId = "H0000000001", Name = "Grand", MinRatePerNight = 99.5, Currency = "USD" } },
            RemovedPropertyIds = { "H0000000009" },
            OrderedPropertyIds = { "H0000000001", "H0000000002" },
            Summary = new Pb.SearchResponse { Status = "SUCCESS", Currency = "USD", TotalMatched = 7, Returned = 2, Sort = "price_asc" },
            SuppliersTotal = 5,
            SuppliersAnswered = 4,
            TotalMatched = 7,
        };

        var e = ProtoMapper.ToModel(proto);

        Assert.Equal(4, e.Revision);
        Assert.True(e.Complete);
        Assert.True(e.PartialResults);
        var p = Assert.Single(e.Properties);
        Assert.Equal("H0000000001", p.PropertyId);
        Assert.Equal("Grand", p.Name);
        Assert.Equal(99.5, p.MinRatePerNight);
        Assert.Equal(new[] { "H0000000009" }, e.RemovedPropertyIds);
        Assert.Equal(new[] { "H0000000001", "H0000000002" }, e.OrderedPropertyIds);
        Assert.NotNull(e.Summary);
        Assert.Equal("SUCCESS", e.Summary!.Status);
        Assert.Equal(7, e.Summary.TotalMatched);
        Assert.Empty(e.Summary.Properties);
        Assert.Equal(5, e.SuppliersTotal);
        Assert.Equal(4, e.SuppliersAnswered);
        Assert.Equal(7, e.TotalMatched);
    }

    [Fact]
    public void An_event_without_a_summary_maps_to_a_null_summary()
    {
        var e = ProtoMapper.ToModel(new Pb.SearchStreamEvent { Revision = 1 });

        Assert.Null(e.Summary);
        Assert.False(e.Complete);
        Assert.Empty(e.Properties);
    }

    // ------------------------------------------------------------ accumulator

    [Fact]
    public void The_accumulator_upserts_removes_and_reorders_by_property_id()
    {
        var acc = new AbedsSearchStreamAccumulator();

        acc.Apply(Event(1, new[] { "A", "B" }, new[] { Hotel("A", 100), Hotel("B", 120) }));
        Assert.Equal(new[] { "A", "B" }, acc.Properties.Select(p => p.PropertyId));
        Assert.Equal(1, acc.Revision);

        // A later supplier undercuts B (replace, never merge), C arrives first, A drops out.
        acc.Apply(Event(2, new[] { "C", "B" }, new[] { Hotel("C", 90), Hotel("B", 95, "Hotel B renamed") }, new[] { "A" }));
        Assert.Equal(new[] { "C", "B" }, acc.Properties.Select(p => p.PropertyId));
        var b = acc.Properties[1];
        Assert.Equal(95, b.MinRatePerNight);
        Assert.Equal("Hotel B renamed", b.Name);

        // A pure reorder carries no upserts at all.
        acc.Apply(Event(3, new[] { "B", "C" }));
        Assert.Equal(new[] { "B", "C" }, acc.Properties.Select(p => p.PropertyId));
        Assert.Equal(3, acc.SuppliersAnswered);
        Assert.False(acc.IsComplete);
        Assert.Null(acc.Result);
    }

    [Fact]
    public void A_skipped_revision_number_is_not_an_error()
    {
        var acc = new AbedsSearchStreamAccumulator();
        acc.Apply(Event(1, new[] { "A" }, new[] { Hotel("A", 100) }));
        acc.Apply(Event(5, new[] { "A", "B" }, new[] { Hotel("B", 110) }));

        Assert.Equal(5, acc.Revision);
        Assert.Equal(2, acc.Properties.Count);
    }

    [Fact]
    public void A_revision_that_does_not_increase_is_rejected_and_changes_nothing()
    {
        var acc = new AbedsSearchStreamAccumulator();
        acc.Apply(Event(2, new[] { "A" }, new[] { Hotel("A", 100) }));

        Assert.Throws<InvalidOperationException>(() => acc.Apply(Event(2, new[] { "A", "B" }, new[] { Hotel("B", 1) })));
        Assert.Throws<InvalidOperationException>(() => acc.Apply(Event(1, Array.Empty<string>())));
        Assert.Throws<InvalidOperationException>(() => acc.Apply(Event(3, new[] { "ghost" })));

        Assert.Equal(2, acc.Revision);
        Assert.Equal(new[] { "A" }, acc.Properties.Select(p => p.PropertyId));
    }

    [Fact]
    public void The_final_fold_equals_the_unary_answer_and_nothing_applies_after_it()
    {
        var unary = new AbedsSearchResult
        {
            Status = "SUCCESS",
            Currency = "USD",
            CheckinDate = "2026-12-20",
            CheckoutDate = "2026-12-22",
            Nights = 2,
            Occupancy = 2,
            TotalMatched = 2,
            Returned = 2,
            Limit = 100,
            Sort = "price_asc",
            ResolvedDestination = new AbedsResolvedDestination { Kind = "region", Label = "Dubai", RegionId = "6053839" },
            CandidateSet = new AbedsCandidateSet { Examined = 2, Cap = 1000 },
            Properties = { Hotel("C", 90), Hotel("B", 95) },
        };
        var summary = new AbedsSearchResult
        {
            Status = unary.Status,
            Currency = unary.Currency,
            CheckinDate = unary.CheckinDate,
            CheckoutDate = unary.CheckoutDate,
            Nights = unary.Nights,
            Occupancy = unary.Occupancy,
            TotalMatched = unary.TotalMatched,
            Returned = unary.Returned,
            Limit = unary.Limit,
            Sort = unary.Sort,
            ResolvedDestination = unary.ResolvedDestination,
            CandidateSet = unary.CandidateSet,
        };

        var acc = new AbedsSearchStreamAccumulator();
        acc.Apply(Event(1, new[] { "B" }, new[] { Hotel("B", 120) }));
        acc.Apply(Event(2, new[] { "C", "B" }, new[] { Hotel("C", 90), Hotel("B", 95) }));
        acc.Apply(Event(3, new[] { "C", "B" }, complete: true, summary: summary));

        Assert.True(acc.IsComplete);
        var result = acc.Result!;
        Assert.Equal(unary.TotalMatched, result.TotalMatched);
        Assert.Equal(unary.Returned, result.Returned);
        Assert.Equal(unary.Sort, result.Sort);
        Assert.Equal(unary.Currency, result.Currency);
        Assert.Equal(unary.ResolvedDestination.RegionId, result.ResolvedDestination.RegionId);
        Assert.Equal(unary.CandidateSet.Cap, result.CandidateSet.Cap);
        Assert.Equal(unary.Properties.Select(p => (p.PropertyId, p.MinRatePerNight)), result.Properties.Select(p => (p.PropertyId, p.MinRatePerNight)));
        Assert.Throws<InvalidOperationException>(() => acc.Apply(Event(4, new[] { "C" })));
    }

    [Fact]
    public void A_complete_event_without_a_summary_is_rejected()
    {
        var acc = new AbedsSearchStreamAccumulator();

        Assert.Throws<InvalidOperationException>(() => acc.Apply(Event(1, Array.Empty<string>(), complete: true)));
        Assert.False(acc.IsComplete);
    }

    // ------------------------------------------------------------ REST

    [Fact]
    public async Task Rest_yields_the_events_of_the_real_stream()
    {
        var handler = new JsonStub(
            ": keep-alive\n\n" +
            "event: revision\nid: 1\ndata: {\"revision\":1,\"complete\":true,\"partial_results\":true,\"properties\":[{\"property_id\":\"H1\",\"name\":\"One\",\"min_rate_per_night\":10},{\"property_id\":\"H2\",\"name\":\"Two\",\"min_rate_per_night\":20}],\"removed_property_ids\":[],\"ordered_property_ids\":[\"H1\",\"H2\"],\"summary\":{\"status\":\"SUCCESS\",\"currency\":\"USD\",\"total_matched\":2,\"returned\":2,\"limit\":100,\"sort\":\"price_asc\",\"properties\":[]},\"suppliers_total\":2,\"suppliers_answered\":2,\"total_matched\":2}\n\n");
        var options = Options();
        options.HttpMessageHandler = handler;
        using var client = new AbedsClient(options);

        var events = new List<AbedsSearchStreamEvent>();
        await foreach (var e in client.Search.SearchStreamAsync(new AbedsSearchRequest { Destination = "Dubai" }))
        {
            events.Add(e);
        }

        var only = Assert.Single(events);
        Assert.True(only.Complete);
        Assert.Equal(1, only.Revision);
        Assert.True(only.PartialResults);
        Assert.Equal(2, only.SuppliersAnswered);
        Assert.Equal(new[] { "H1", "H2" }, only.OrderedPropertyIds);
        Assert.Equal(2, only.Properties.Count);
        Assert.EndsWith("/client/v1/search/by-location/stream", Assert.Single(handler.Uris).ToString());

        var acc = new AbedsSearchStreamAccumulator();
        acc.Apply(only);
        Assert.Equal(new[] { "H1", "H2" }, acc.Result!.Properties.Select(p => p.PropertyId));
        Assert.Equal(2, acc.Result.TotalMatched);
        Assert.Equal("price_asc", acc.Result.Sort);
    }

    [Fact]
    public async Task Rest_routes_a_property_search_to_by_property_and_the_client_validates_the_request()
    {
        var handler = new JsonStub(
            "event: revision\ndata: {\"revision\":1,\"complete\":true,\"summary\":{\"status\":\"SUCCESS\",\"properties\":[]}}\n\n");
        var options = Options();
        options.HttpMessageHandler = handler;
        using var client = new AbedsClient(options);

        await foreach (var _ in client.Search.SearchStreamAsync(new AbedsSearchRequest { PropertyIds = new List<string> { "H1" } }))
        {
        }

        Assert.EndsWith("/client/v1/search/by-property/stream", Assert.Single(handler.Uris).ToString());
        Assert.Throws<ArgumentException>(() => client.Search.SearchStreamAsync(new AbedsSearchRequest()));
        Assert.Throws<ArgumentException>(() => client.Search.SearchStreamAsync(
            new AbedsSearchRequest { RegionId = "1", PropertyIds = new List<string> { "H1" } }));
    }

    [Fact]
    public async Task Rest_errors_surface_as_the_same_typed_exception_as_the_unary_search()
    {
        var options = Options();
        options.HttpMessageHandler = new JsonStub("""{"error":{"code":"unauthorized","message":"bad key"}}""", HttpStatusCode.Unauthorized);
        using var client = new AbedsClient(options);

        await Assert.ThrowsAsync<AbedsAuthException>(async () =>
        {
            await foreach (var _ in client.Search.SearchStreamAsync(new AbedsSearchRequest { Destination = "Dubai" }))
            {
            }
        });
    }

    // ------------------------------------------------------------ fallback

    [Fact]
    public async Task A_stream_that_fails_to_connect_before_its_first_event_falls_back_and_latches()
    {
        var primary = new StreamFake(AbedsTransport.Grpc) { FailBeforeFirst = new AbedsTransportUnavailableException("refused", StatusCode.Unavailable) };
        var secondary = new StreamFake(AbedsTransport.Rest) { Script = { Event(1, new[] { "A" }, new[] { Hotel("A", 1) }, complete: true, summary: new AbedsSearchResult()) } };
        var fallbacks = 0;
        using var transport = new FallbackTransport(primary, secondary, _ => fallbacks++);

        var events = await Collect(transport.SearchStreamAsync(new AbedsSearchRequest { Destination = "Dubai" }));

        Assert.Single(events);
        Assert.True(events[0].Complete);
        Assert.Equal(1, primary.Starts);
        Assert.Equal(1, secondary.Starts);
        Assert.Equal(1, fallbacks);
        Assert.True(transport.HasFallenBack);

        // Latched: the next stream goes straight to the secondary.
        await Collect(transport.SearchStreamAsync(new AbedsSearchRequest { Destination = "Dubai" }));
        Assert.Equal(1, primary.Starts);
        Assert.Equal(2, secondary.Starts);
    }

    [Fact]
    public async Task A_stream_that_already_yielded_an_event_is_never_restarted_on_the_other_transport()
    {
        var primary = new StreamFake(AbedsTransport.Grpc)
        {
            Script = { Event(1, new[] { "A" }, new[] { Hotel("A", 1) }) },
            FailAfterScript = new AbedsTransportUnavailableException("connection lost", StatusCode.Unavailable),
        };
        var secondary = new StreamFake(AbedsTransport.Rest) { Script = { Event(1, Array.Empty<string>(), complete: true, summary: new AbedsSearchResult()) } };
        using var transport = new FallbackTransport(primary, secondary);

        var seen = new List<AbedsSearchStreamEvent>();
        await Assert.ThrowsAsync<AbedsTransportUnavailableException>(async () =>
        {
            await foreach (var e in transport.SearchStreamAsync(new AbedsSearchRequest { Destination = "Dubai" }))
            {
                seen.Add(e);
            }
        });

        Assert.Single(seen);
        Assert.Equal(0, secondary.Starts);
        Assert.False(transport.HasFallenBack);
    }

    [Fact]
    public async Task A_server_side_error_before_the_first_event_is_not_retried_on_the_other_transport()
    {
        var primary = new StreamFake(AbedsTransport.Grpc) { FailBeforeFirst = new AbedsRuleViolationException("CHECK-IN RULE VIOLATION", "checkin") };
        var secondary = new StreamFake(AbedsTransport.Rest);
        using var transport = new FallbackTransport(primary, secondary);

        await Assert.ThrowsAsync<AbedsRuleViolationException>(() => Collect(transport.SearchStreamAsync(new AbedsSearchRequest { Destination = "Dubai" })));

        Assert.Equal(0, secondary.Starts);
        Assert.False(transport.HasFallenBack);
    }

    [Fact]
    public async Task Cancelling_ends_a_fallback_stream_with_OperationCanceledException()
    {
        var primary = new StreamFake(AbedsTransport.Grpc) { Script = { Event(1, Array.Empty<string>()) }, BlockAfterScript = true };
        using var transport = new FallbackTransport(primary, new StreamFake(AbedsTransport.Rest));
        using var cts = new CancellationTokenSource();

        var seen = 0;
        await Assert.ThrowsAnyAsync<OperationCanceledException>(async () =>
        {
            await foreach (var _ in transport.SearchStreamAsync(new AbedsSearchRequest { Destination = "Dubai" }, cts.Token))
            {
                seen++;
                cts.Cancel();
            }
        });

        Assert.Equal(1, seen);
    }

    // ------------------------------------------------------------ gRPC

    [Fact]
    public async Task Grpc_streams_the_events_in_order_with_the_credentials_attached()
    {
        var handler = new GrpcStreamStub(
            new Pb.SearchStreamEvent { Revision = 1, Properties = { new Pb.PropertyAvailability { PropertyId = "H1", Name = "One" } }, OrderedPropertyIds = { "H1" }, SuppliersTotal = 2, SuppliersAnswered = 1, PartialResults = true },
            new Pb.SearchStreamEvent { Revision = 3, Complete = true, OrderedPropertyIds = { "H1" }, Summary = new Pb.SearchResponse { Status = "SUCCESS", TotalMatched = 1, Returned = 1 }, SuppliersTotal = 2, SuppliersAnswered = 2 });
        using var channel = GrpcChannel.ForAddress("http://grpc.example.test", new GrpcChannelOptions { HttpHandler = handler });
        using var grpc = new GrpcTransport(Options(AbedsTransport.Grpc), channel);

        var acc = new AbedsSearchStreamAccumulator();
        var revisions = new List<int>();
        await foreach (var e in grpc.SearchStreamAsync(new AbedsSearchRequest { Destination = "Dubai", Checkin = "2026-12-20", Checkout = "2026-12-22" }))
        {
            revisions.Add(e.Revision);
            acc.Apply(e);
        }

        Assert.Equal(new[] { 1, 3 }, revisions);
        Assert.True(acc.IsComplete);
        Assert.Equal("One", acc.Result!.Properties.Single().Name);
        Assert.EndsWith("/abeds.v1.SearchService/SearchStream", handler.Path);
        Assert.Equal("Dubai", Pb.SearchRequest.Parser.ParseFrom(handler.Body).Destination);
        Assert.StartsWith("ABEDS apikey=abeds_test_pk_7f3c1d29,", handler.Authorization);
    }

    [Fact]
    public async Task Grpc_a_status_error_surfaces_as_the_typed_exception_of_the_unary_search()
    {
        var handler = new GrpcStreamStub { Status = StatusCode.InvalidArgument, StatusDetail = "checkin must not be in the past" };
        using var channel = GrpcChannel.ForAddress("http://grpc.example.test", new GrpcChannelOptions { HttpHandler = handler });
        using var grpc = new GrpcTransport(Options(AbedsTransport.Grpc), channel);

        var ex = await Assert.ThrowsAsync<AbedsApiException>(() => Collect(grpc.SearchStreamAsync(new AbedsSearchRequest { Destination = "Dubai" })));

        Assert.Equal(AbedsErrorCode.InvalidRequest, ex.Code);
        Assert.Equal(StatusCode.InvalidArgument, ex.StatusCode);
    }

    [Fact]
    public async Task Grpc_a_stream_that_ends_without_a_complete_event_is_an_error_not_a_result()
    {
        var handler = new GrpcStreamStub(new Pb.SearchStreamEvent { Revision = 1 });
        using var channel = GrpcChannel.ForAddress("http://grpc.example.test", new GrpcChannelOptions { HttpHandler = handler });
        using var grpc = new GrpcTransport(Options(AbedsTransport.Grpc), channel);

        var seen = new List<AbedsSearchStreamEvent>();
        await Assert.ThrowsAsync<AbedsApiException>(async () =>
        {
            await foreach (var e in grpc.SearchStreamAsync(new AbedsSearchRequest { Destination = "Dubai" }))
            {
                seen.Add(e);
            }
        });

        Assert.Single(seen);
    }

    [Fact]
    public async Task Grpc_a_cancelled_token_ends_the_stream_with_OperationCanceledException()
    {
        var handler = new GrpcStreamStub(new Pb.SearchStreamEvent { Revision = 1, Complete = true, Summary = new Pb.SearchResponse() });
        using var channel = GrpcChannel.ForAddress("http://grpc.example.test", new GrpcChannelOptions { HttpHandler = handler });
        using var grpc = new GrpcTransport(Options(AbedsTransport.Grpc), channel);
        using var cts = new CancellationTokenSource();
        cts.Cancel();

        await Assert.ThrowsAnyAsync<OperationCanceledException>(
            () => Collect(grpc.SearchStreamAsync(new AbedsSearchRequest { Destination = "Dubai" }, cts.Token)));
    }

    // ------------------------------------------------------------ 1.0 / 1.1 compatibility

    [Fact]
    public async Task A_custom_transport_without_streaming_keeps_working_through_the_default_interface_method()
    {
        var t = new UnaryOnlyTransport();
        using var client = new AbedsClient(Options(), t);

        var events = await Collect(client.Search.SearchStreamAsync(new AbedsSearchRequest { PropertyIds = new List<string> { "H1" } }));

        var only = Assert.Single(events);
        Assert.True(only.Complete);
        Assert.Equal(new[] { "H1" }, only.OrderedPropertyIds);
        Assert.Equal("by-property", t.Called);
    }

    // ------------------------------------------------------------ helpers

    private static async Task<List<AbedsSearchStreamEvent>> Collect(IAsyncEnumerable<AbedsSearchStreamEvent> source)
    {
        var list = new List<AbedsSearchStreamEvent>();
        await foreach (var e in source)
        {
            list.Add(e);
        }

        return list;
    }

    private sealed class JsonStub : HttpMessageHandler
    {
        private readonly string _payload;
        private readonly HttpStatusCode _status;

        public JsonStub(string payload, HttpStatusCode status = HttpStatusCode.OK)
        {
            _payload = payload;
            _status = status;
        }

        public List<Uri> Uris { get; } = new();

        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
        {
            Uris.Add(request.RequestUri!);
            return Task.FromResult(new HttpResponseMessage(_status)
            {
                Content = new StringContent(_payload, Encoding.UTF8, "application/json"),
            });
        }
    }

    /// <summary>Answers a SearchStream call with the given events, then the configured status.</summary>
    private sealed class GrpcStreamStub : HttpMessageHandler
    {
        private readonly Pb.SearchStreamEvent[] _events;

        public GrpcStreamStub(params Pb.SearchStreamEvent[] events) => _events = events;

        public StatusCode Status { get; set; } = StatusCode.OK;

        public string StatusDetail { get; set; } = "";

        public string Path { get; private set; } = "";

        public byte[] Body { get; private set; } = Array.Empty<byte>();

        public string Authorization { get; private set; } = "";

        protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
        {
            var framed = await request.Content!.ReadAsByteArrayAsync(cancellationToken);
            Body = framed[5..];
            Path = request.RequestUri!.AbsolutePath;
            Authorization = request.Headers.TryGetValues("authorization", out var v) ? v.First() : "";

            using var ms = new MemoryStream();
            foreach (var e in _events)
            {
                var payload = e.ToByteArray();
                ms.WriteByte(0);
                ms.WriteByte((byte)(payload.Length >> 24));
                ms.WriteByte((byte)(payload.Length >> 16));
                ms.WriteByte((byte)(payload.Length >> 8));
                ms.WriteByte((byte)payload.Length);
                ms.Write(payload);
            }

            var response = new HttpResponseMessage(HttpStatusCode.OK)
            {
                Version = new Version(2, 0),
                Content = new ByteArrayContent(ms.ToArray()),
            };
            response.Content.Headers.ContentType = new System.Net.Http.Headers.MediaTypeHeaderValue("application/grpc");
            response.TrailingHeaders.Add("grpc-status", ((int)Status).ToString());
            if (StatusDetail.Length > 0)
            {
                response.TrailingHeaders.Add("grpc-message", Uri.EscapeDataString(StatusDetail));
            }

            return response;
        }
    }

    /// <summary>A transport double whose stream plays a script, then optionally fails or blocks.</summary>
    private sealed class StreamFake : IAbedsTransport
    {
        public StreamFake(AbedsTransport kind) => Kind = kind;

        public AbedsTransport Kind { get; }

        public List<AbedsSearchStreamEvent> Script { get; } = new();

        public AbedsApiException? FailBeforeFirst { get; set; }

        public AbedsApiException? FailAfterScript { get; set; }

        public bool BlockAfterScript { get; set; }

        public int Starts { get; private set; }

        public async IAsyncEnumerable<AbedsSearchStreamEvent> SearchStreamAsync(
            AbedsSearchRequest request,
            [EnumeratorCancellation] CancellationToken cancellationToken = default)
        {
            Starts++;
            await Task.Yield();
            if (FailBeforeFirst is not null)
            {
                throw FailBeforeFirst;
            }

            foreach (var e in Script)
            {
                yield return e;
            }

            if (FailAfterScript is not null)
            {
                throw FailAfterScript;
            }

            if (BlockAfterScript)
            {
                await Task.Delay(Timeout.Infinite, cancellationToken);
            }
        }

        public void Dispose()
        {
        }

        public Task<AbedsPropertyPage> ListPropertiesAsync(AbedsPropertyQuery query, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsPropertyDetail> GetPropertyAsync(string propertyId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsRoomList> ListRoomsAsync(string propertyId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsStats> GetStatsAsync(CancellationToken cancellationToken = default) => throw new NotSupportedException();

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

        public Task<AbedsCancelBookingResult> CancelBookingAsync(string itineraryId, string? reason = null, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsCancelPenalties> GetCancelPenaltiesAsync(string itineraryId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsBookingNotificationList> GetBookingNotificationsAsync(string itineraryId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsMessageList> ListMessagesAsync(string itineraryId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsSendMessageResult> SendMessageAsync(AbedsSendMessageRequest request, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsNotificationPage> ListNotificationsAsync(AbedsNotificationQuery query, CancellationToken cancellationToken = default) => throw new NotSupportedException();
    }

    /// <summary>A transport written before streaming existed: unary search only.</summary>
    private sealed class UnaryOnlyTransport : IAbedsTransport
    {
        public AbedsTransport Kind => AbedsTransport.Rest;

        public string Called { get; private set; } = "";

        public Task<AbedsSearchResult> SearchByLocationAsync(AbedsSearchRequest request, CancellationToken cancellationToken = default)
        {
            Called = "by-location";
            return Task.FromResult(new AbedsSearchResult { Status = "SUCCESS" });
        }

        public Task<AbedsSearchResult> SearchByPropertyAsync(AbedsSearchRequest request, CancellationToken cancellationToken = default)
        {
            Called = "by-property";
            return Task.FromResult(new AbedsSearchResult { Status = "SUCCESS", Properties = { Hotel("H1", 1) } });
        }

        public void Dispose()
        {
        }

        public Task<AbedsPropertyPage> ListPropertiesAsync(AbedsPropertyQuery query, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsPropertyDetail> GetPropertyAsync(string propertyId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsRoomList> ListRoomsAsync(string propertyId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsStats> GetStatsAsync(CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsRegionPage> ListRegionsAsync(AbedsRegionQuery query, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsRegionDetail> GetRegionAsync(string regionId, IEnumerable<string>? include = null, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsAutocompleteResult> AutocompleteAsync(string q, int limit = 0, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsQuote> QuoteAsync(AbedsQuoteRequest request, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsCreateBookingResult> CreateBookingAsync(AbedsCreateBookingRequest request, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsBookingPage> ListBookingsAsync(AbedsBookingQuery query, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsBooking> GetBookingAsync(string itineraryId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsUpdateBookingResult> UpdateBookingAsync(AbedsUpdateBookingRequest request, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsCancelBookingResult> CancelBookingAsync(string itineraryId, string? reason = null, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsCancelPenalties> GetCancelPenaltiesAsync(string itineraryId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsBookingNotificationList> GetBookingNotificationsAsync(string itineraryId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsMessageList> ListMessagesAsync(string itineraryId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsSendMessageResult> SendMessageAsync(AbedsSendMessageRequest request, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsNotificationPage> ListNotificationsAsync(AbedsNotificationQuery query, CancellationToken cancellationToken = default) => throw new NotSupportedException();
    }
}
