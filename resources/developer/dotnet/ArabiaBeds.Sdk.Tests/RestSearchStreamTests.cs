using System.Net;
using System.Runtime.CompilerServices;
using System.Text;
using System.Threading.Channels;
using ArabiaBeds.Sdk.Models;
using ArabiaBeds.Sdk.Transport;
using Grpc.Core;
using Xunit;

namespace ArabiaBeds.Sdk.Tests;

/// <summary>
/// The REST transport's Server-Sent Events reader (<c>POST /client/v1/search/by-*/stream</c>): framing,
/// errors, truncation, timeout vs cancellation, routing and the gRPC-to-REST fallback.
/// </summary>
public class RestSearchStreamTests
{
    private const string Complete1 =
        "{\"revision\":1,\"complete\":true,\"partial_results\":false,\"properties\":[{\"property_id\":\"H1\",\"name\":\"One\",\"min_rate_per_night\":10}]," +
        "\"removed_property_ids\":[],\"ordered_property_ids\":[\"H1\"],\"summary\":{\"status\":\"SUCCESS\",\"total_matched\":1,\"returned\":1,\"properties\":[]}," +
        "\"suppliers_total\":2,\"suppliers_answered\":2,\"total_matched\":1}";

    private static AbedsClientOptions Options(HttpMessageHandler handler, TimeSpan? timeout = null)
    {
        var o = new AbedsClientOptions
        {
            BaseUrl = "https://partners.example.test",
            ApiKey = "abeds_test_pk_7f3c1d29",
            ApiSecret = "abeds_test_sk_2b9e5a41c6d8",
            Transport = AbedsTransport.Rest,
            HttpMessageHandler = handler,
        };
        if (timeout is not null)
        {
            o.Timeout = timeout.Value;
        }

        return o;
    }

    private static async Task<List<AbedsSearchStreamEvent>> Collect(IAsyncEnumerable<AbedsSearchStreamEvent> source, List<AbedsSearchStreamEvent>? into = null)
    {
        var list = into ?? new List<AbedsSearchStreamEvent>();
        await foreach (var e in source)
        {
            list.Add(e);
        }

        return list;
    }

    private static readonly AbedsSearchRequest Dubai = new() { Destination = "Dubai", Checkin = "2099-01-10", Checkout = "2099-01-12" };

    // ------------------------------------------------------------ framing

    [Fact]
    public async Task Multi_line_data_comments_ids_unknown_events_and_empty_frames_are_read_per_the_SSE_rules()
    {
        var body =
            ": a comment line, ignored\n\n" +
            "event: ping\ndata: {\"anything\":true}\n\n" +          // an unknown event is skipped
            "event: revision\n\n" +                                  // no data: nothing is dispatched
            "event: revision\nid: 1\n" +
            "data: {\"revision\":1,\"complete\":false,\"partial_results\":true,\n" +  // JSON split over data lines
            "data:\"properties\":[{\"property_id\":\"H1\",\"name\":\"One\"}],\"ordered_property_ids\":[\"H1\"],\n" + // no space after the colon
            "data: \"suppliers_total\":2,\"suppliers_answered\":1}\n" +
            "retry: 1000\n" +                                        // an unknown field is ignored
            "\n" +
            "event: revision\nid: 2\ndata: " + Complete1.Replace("\"revision\":1", "\"revision\":2") + "\n\n";
        var handler = new SseStub(body);
        using var client = new AbedsClient(Options(handler));

        var events = await Collect(client.Search.SearchStreamAsync(Dubai));

        Assert.Equal(new[] { 1, 2 }, events.Select(e => e.Revision));
        Assert.True(events[0].PartialResults);
        Assert.False(events[0].Complete);
        Assert.Equal("H1", Assert.Single(events[0].Properties).PropertyId);
        Assert.Equal(1, events[0].SuppliersAnswered);
        Assert.Empty(events[0].RemovedPropertyIds); // absent array: an empty list, never null
        Assert.True(events[1].Complete);
        Assert.False(events[1].PartialResults);
    }

    [Fact]
    public async Task CRLF_and_CR_line_endings_are_accepted()
    {
        foreach (var eol in new[] { "\r\n", "\r" })
        {
            var body = ": c" + eol + eol + "event: revision" + eol + "id: 1" + eol + "data: " + Complete1 + eol + eol;
            using var client = new AbedsClient(Options(new SseStub(body)));

            var only = Assert.Single(await Collect(client.Search.SearchStreamAsync(Dubai)));

            Assert.True(only.Complete);
            Assert.Equal("SUCCESS", only.Summary!.Status);
        }
    }

    [Fact]
    public async Task Nothing_after_the_complete_event_is_read()
    {
        var body = "event: revision\ndata: " + Complete1 + "\n\nevent: revision\ndata: {not json\n\n";
        using var client = new AbedsClient(Options(new SseStub(body)));

        var only = Assert.Single(await Collect(client.Search.SearchStreamAsync(Dubai)));

        Assert.True(only.Complete);
    }

    [Fact]
    public async Task The_request_is_a_signed_POST_that_accepts_an_event_stream()
    {
        var handler = new SseStub("event: revision\ndata: " + Complete1 + "\n\n");
        using var client = new AbedsClient(Options(handler));

        await Collect(client.Search.SearchStreamAsync(new AbedsSearchRequest { PropertyIds = new List<string> { "H1", "H2" } }));
        await Collect(client.Search.SearchStreamAsync(Dubai));

        Assert.Equal(2, handler.Requests.Count);
        Assert.EndsWith("/client/v1/search/by-property/stream", handler.Requests[0].Uri);
        Assert.EndsWith("/client/v1/search/by-location/stream", handler.Requests[1].Uri);
        Assert.All(handler.Requests, r =>
        {
            Assert.Equal("POST", r.Method);
            Assert.Contains("text/event-stream", r.Accept);
            Assert.StartsWith("ABEDS apikey=abeds_test_pk_7f3c1d29,", r.Authorization);
        });
        Assert.Contains("\"property_ids\":[\"H1\",\"H2\"]", handler.Requests[0].Body);
        Assert.Contains("\"destination\":\"Dubai\"", handler.Requests[1].Body);
    }

    // ------------------------------------------------------------ errors

    [Fact]
    public async Task An_error_event_after_revisions_is_the_typed_exception_of_its_envelope()
    {
        var body =
            "event: revision\nid: 1\ndata: {\"revision\":1,\"properties\":[],\"ordered_property_ids\":[]}\n\n" +
            "event: error\ndata: {\"error\":{\"code\":\"internal\",\"message\":\"the search took too long to complete\"}}\n\n";
        using var client = new AbedsClient(Options(new SseStub(body)));
        var seen = new List<AbedsSearchStreamEvent>();

        var ex = await Assert.ThrowsAsync<AbedsApiException>(() => Collect(client.Search.SearchStreamAsync(Dubai), seen));

        Assert.Single(seen);
        Assert.Equal(AbedsErrorCode.Internal, ex.Code);
        Assert.Equal("the search took too long to complete", ex.Message);
        Assert.Equal(200, ex.HttpStatus); // the stream itself was a 200
    }

    [Fact]
    public async Task An_error_event_keeps_the_exception_taxonomy_of_the_unary_search()
    {
        var envelope = "{\"error\":{\"code\":\"rule_violation\",\"message\":\"CHECK-IN RULE VIOLATION\",\"field\":\"checkin\"}}";
        using var client = new AbedsClient(Options(new SseStub("event: error\ndata: " + envelope + "\n\n")));

        var ex = await Assert.ThrowsAsync<AbedsRuleViolationException>(() => Collect(client.Search.SearchStreamAsync(Dubai)));

        Assert.Equal("checkin", ex.Field);
    }

    [Fact]
    public async Task A_refusal_before_the_first_event_is_the_unary_exception_with_its_status()
    {
        // The 503 the server answers when the 20 s ceiling is hit before any event.
        var handler = new SseStub("{\"error\":{\"code\":\"internal\",\"message\":\"the search took too long to complete\"}}",
            HttpStatusCode.ServiceUnavailable, "application/json");
        using var client = new AbedsClient(Options(handler));

        var ex = await Assert.ThrowsAsync<AbedsApiException>(() => Collect(client.Search.SearchStreamAsync(Dubai)));

        Assert.Equal(AbedsErrorCode.Internal, ex.Code);
        Assert.Equal(503, ex.HttpStatus);
    }

    [Fact]
    public async Task A_stream_that_ends_without_its_complete_event_throws_after_yielding_what_it_read()
    {
        foreach (var body in new[]
                 {
                     "event: revision\nid: 1\ndata: {\"revision\":1,\"partial_results\":true}\n\n", // clean end, no complete
                     "event: revision\nid: 1\ndata: {\"revision\":1}\n\nevent: revision\ndata: " + Complete1 + "\n", // last frame unterminated
                     "", // nothing at all
                 })
        {
            using var client = new AbedsClient(Options(new SseStub(body)));
            var seen = new List<AbedsSearchStreamEvent>();

            var ex = await Assert.ThrowsAsync<AbedsApiException>(() => Collect(client.Search.SearchStreamAsync(Dubai), seen));

            Assert.All(seen, e => Assert.False(e.Complete));
            Assert.Contains("without a complete event", ex.Message);
        }
    }

    [Fact]
    public async Task A_revision_that_is_not_JSON_is_an_internal_error()
    {
        using var client = new AbedsClient(Options(new SseStub("event: revision\ndata: {broken\n\n")));

        var ex = await Assert.ThrowsAsync<AbedsApiException>(() => Collect(client.Search.SearchStreamAsync(Dubai)));

        Assert.Equal(AbedsErrorCode.Internal, ex.Code);
    }

    // ------------------------------------------------------------ time

    [Fact]
    public async Task The_configured_timeout_bounds_the_whole_stream_not_only_the_headers()
    {
        var feed = new LiveStream();
        await feed.WriteAsync("event: revision\nid: 1\ndata: {\"revision\":1}\n\n"); // then nothing, forever
        using var client = new AbedsClient(Options(new SseStub(feed), TimeSpan.FromMilliseconds(300)));
        var seen = new List<AbedsSearchStreamEvent>();
        var started = DateTime.UtcNow;

        var ex = await Assert.ThrowsAsync<TaskCanceledException>(() => Collect(client.Search.SearchStreamAsync(Dubai), seen));

        Assert.Single(seen);
        Assert.IsType<TimeoutException>(ex.InnerException);
        Assert.True(DateTime.UtcNow - started < TimeSpan.FromSeconds(10));
    }

    [Fact]
    public async Task Caller_cancellation_is_not_reported_as_a_timeout()
    {
        var feed = new LiveStream();
        await feed.WriteAsync("event: revision\nid: 1\ndata: {\"revision\":1}\n\n");
        using var client = new AbedsClient(Options(new SseStub(feed), TimeSpan.FromSeconds(30)));
        using var cts = new CancellationTokenSource();

        var ex = await Assert.ThrowsAnyAsync<OperationCanceledException>(async () =>
        {
            await foreach (var _ in client.Search.SearchStreamAsync(Dubai, cts.Token))
            {
                cts.CancelAfter(50);
            }
        });

        Assert.IsNotType<TimeoutException>(ex.InnerException);
        Assert.True(cts.IsCancellationRequested);
    }

    [Fact]
    public async Task Events_are_yielded_as_they_arrive_not_when_the_stream_ends()
    {
        var feed = new LiveStream();
        using var client = new AbedsClient(Options(new SseStub(feed)));
        await using var e = client.Search.SearchStreamAsync(Dubai).GetAsyncEnumerator();

        await feed.WriteAsync("event: revision\nid: 1\ndata: {\"revision\":1,\"partial_results\":true}\n\n");
        Assert.True(await e.MoveNextAsync().AsTask().WaitAsync(TimeSpan.FromSeconds(5)));
        Assert.Equal(1, e.Current.Revision);
        Assert.True(e.Current.PartialResults);

        await feed.WriteAsync("event: revision\nid: 3\ndata: " + Complete1.Replace("\"revision\":1", "\"revision\":3").Replace("\"partial_results\":false", "\"partial_results\":true") + "\n\n");
        Assert.True(await e.MoveNextAsync().AsTask().WaitAsync(TimeSpan.FromSeconds(5)));
        Assert.Equal(3, e.Current.Revision);
        Assert.True(e.Current.Complete);
        Assert.True(e.Current.PartialResults); // a supplier failed: the complete event says so truthfully
        Assert.False(await e.MoveNextAsync());
    }

    [Fact]
    public async Task Stopping_early_disposes_the_response_which_closes_the_connection()
    {
        var feed = new LiveStream();
        await feed.WriteAsync("event: revision\nid: 1\ndata: {\"revision\":1}\n\n");
        using var client = new AbedsClient(Options(new SseStub(feed)));

        await foreach (var _ in client.Search.SearchStreamAsync(Dubai))
        {
            break;
        }

        Assert.True(feed.Disposed);
    }

    // ------------------------------------------------------------ fallback

    [Fact]
    public async Task A_gRPC_stream_that_cannot_connect_falls_back_to_the_REST_event_stream()
    {
        var handler = new SseStub(
            "event: revision\nid: 1\ndata: {\"revision\":1,\"partial_results\":true,\"properties\":[{\"property_id\":\"H1\"}],\"ordered_property_ids\":[\"H1\"]}\n\n" +
            "event: revision\nid: 2\ndata: " + Complete1.Replace("\"revision\":1", "\"revision\":2") + "\n\n");
        var rest = new RestTransport(Options(handler));
        var grpc = new FailingGrpc();
        var fallbacks = 0;
        using var transport = new FallbackTransport(grpc, rest, _ => fallbacks++);

        var events = await Collect(transport.SearchStreamAsync(Dubai));

        Assert.Equal(new[] { 1, 2 }, events.Select(e => e.Revision));
        Assert.True(events[0].PartialResults);
        Assert.True(events[1].Complete);
        Assert.Equal(1, fallbacks);
        Assert.EndsWith("/client/v1/search/by-location/stream", Assert.Single(handler.Requests).Uri);
        var acc = new AbedsSearchStreamAccumulator();
        foreach (var e in events)
        {
            acc.Apply(e);
        }

        Assert.Equal(new[] { "H1" }, acc.Result!.Properties.Select(p => p.PropertyId));
    }

    // ------------------------------------------------------------ helpers

    private sealed record Seen(string Method, string Uri, string Accept, string Authorization, string Body);

    /// <summary>Answers every request with the given body (or live stream) as text/event-stream.</summary>
    private sealed class SseStub : HttpMessageHandler
    {
        private readonly string? _body;
        private readonly LiveStream? _live;
        private readonly HttpStatusCode _status;
        private readonly string _contentType;

        public SseStub(string body, HttpStatusCode status = HttpStatusCode.OK, string contentType = "text/event-stream")
        {
            _body = body;
            _status = status;
            _contentType = contentType;
        }

        public SseStub(LiveStream live)
        {
            _live = live;
            _status = HttpStatusCode.OK;
            _contentType = "text/event-stream";
        }

        public List<Seen> Requests { get; } = new();

        protected override async Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken)
        {
            var body = request.Content is null ? "" : await request.Content.ReadAsStringAsync(cancellationToken);
            Requests.Add(new Seen(
                request.Method.Method,
                request.RequestUri!.ToString(),
                string.Join(",", request.Headers.Accept.Select(a => a.ToString())),
                request.Headers.TryGetValues("Authorization", out var a) ? a.First() : "",
                body));
            HttpContent content = _live is not null
                ? new StreamContent(_live)
                : new StringContent(_body!, Encoding.UTF8);
            content.Headers.ContentType = new System.Net.Http.Headers.MediaTypeHeaderValue(_contentType);
            return new HttpResponseMessage(_status) { Content = content };
        }
    }

    /// <summary>A response body the test writes to while the client reads; reads honour cancellation.</summary>
    private sealed class LiveStream : Stream
    {
        private readonly Channel<byte[]> _chunks = Channel.CreateUnbounded<byte[]>();
        private byte[] _current = Array.Empty<byte>();
        private int _offset;

        public bool Disposed { get; private set; }

        public async Task WriteAsync(string text) => await _chunks.Writer.WriteAsync(Encoding.UTF8.GetBytes(text));

        public override async ValueTask<int> ReadAsync(Memory<byte> buffer, CancellationToken cancellationToken = default)
        {
            if (_offset >= _current.Length)
            {
                if (!await _chunks.Reader.WaitToReadAsync(cancellationToken))
                {
                    return 0;
                }

                _current = await _chunks.Reader.ReadAsync(cancellationToken);
                _offset = 0;
            }

            var n = Math.Min(buffer.Length, _current.Length - _offset);
            _current.AsMemory(_offset, n).CopyTo(buffer);
            _offset += n;
            return n;
        }

        public override Task<int> ReadAsync(byte[] buffer, int offset, int count, CancellationToken cancellationToken) =>
            ReadAsync(buffer.AsMemory(offset, count), cancellationToken).AsTask();

        public override int Read(byte[] buffer, int offset, int count) => ReadAsync(buffer, offset, count, CancellationToken.None).GetAwaiter().GetResult();

        protected override void Dispose(bool disposing)
        {
            Disposed = true;
            _chunks.Writer.TryComplete();
            base.Dispose(disposing);
        }

        public override bool CanRead => true;

        public override bool CanSeek => false;

        public override bool CanWrite => false;

        public override long Length => throw new NotSupportedException();

        public override long Position { get => throw new NotSupportedException(); set => throw new NotSupportedException(); }

        public override void Flush()
        {
        }

        public override long Seek(long offset, SeekOrigin origin) => throw new NotSupportedException();

        public override void SetLength(long value) => throw new NotSupportedException();

        public override void Write(byte[] buffer, int offset, int count) => throw new NotSupportedException();
    }

    /// <summary>A gRPC transport whose stream cannot connect.</summary>
    private sealed class FailingGrpc : IAbedsTransport
    {
        public AbedsTransport Kind => AbedsTransport.Grpc;

        public async IAsyncEnumerable<AbedsSearchStreamEvent> SearchStreamAsync(
            AbedsSearchRequest request, [EnumeratorCancellation] CancellationToken cancellationToken = default)
        {
            await Task.Yield();
            throw new AbedsTransportUnavailableException("connection refused", StatusCode.Unavailable);
#pragma warning disable CS0162 // an iterator needs a yield
            yield break;
#pragma warning restore CS0162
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
}
