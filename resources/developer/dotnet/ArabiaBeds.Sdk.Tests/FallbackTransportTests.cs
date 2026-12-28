using ArabiaBeds.Sdk.Models;
using ArabiaBeds.Sdk.Transport;
using Grpc.Core;
using Xunit;

namespace ArabiaBeds.Sdk.Tests;

/// <summary>
/// Tests for the documented gRPC-to-REST fallback behaviour.
/// </summary>
public class FallbackTransportTests
{
    [Fact]
    public async Task An_unreachable_primary_transport_falls_back_and_latches()
    {
        var primary = new FakeTransport(AbedsTransport.Grpc)
        {
            Failure = new AbedsTransportUnavailableException("channel refused", StatusCode.Unavailable),
        };
        var secondary = new FakeTransport(AbedsTransport.Rest)
        {
            Stats = new AbedsStats { TotalProperties = 7 },
        };
        var fallbacks = 0;
        using var transport = new FallbackTransport(primary, secondary, _ => fallbacks++);

        Assert.False(transport.HasFallenBack);
        Assert.Equal(AbedsTransport.Grpc, transport.Kind);

        var first = await transport.GetStatsAsync();
        Assert.Equal(7, first.TotalProperties);
        Assert.Equal(1, primary.Calls);
        Assert.Equal(1, secondary.Calls);
        Assert.Equal(1, fallbacks);
        Assert.True(transport.HasFallenBack);
        Assert.Equal(AbedsTransport.Rest, transport.Kind);

        // Latched: the primary is not tried again.
        await transport.GetStatsAsync();
        Assert.Equal(1, primary.Calls);
        Assert.Equal(2, secondary.Calls);
        Assert.Equal(1, fallbacks);

        transport.ResetFallback();
        Assert.False(transport.HasFallenBack);
    }

    [Fact]
    public async Task A_server_side_error_is_never_retried_on_the_other_transport()
    {
        var primary = new FakeTransport(AbedsTransport.Grpc)
        {
            Failure = new AbedsRuleViolationException("CHECK-IN RULE VIOLATION: too soon", "checkin"),
        };
        var secondary = new FakeTransport(AbedsTransport.Rest);
        using var transport = new FallbackTransport(primary, secondary);

        await Assert.ThrowsAsync<AbedsRuleViolationException>(() => transport.GetStatsAsync());

        Assert.Equal(1, primary.Calls);
        Assert.Equal(0, secondary.Calls);
        Assert.False(transport.HasFallenBack);
    }

    [Fact]
    public void The_client_wires_grpc_first_with_a_rest_fallback_by_default()
    {
        var options = new AbedsClientOptions
        {
            BaseUrl = "http://localhost:8080",
            ApiKey = "k",
            ApiSecret = "s",
        };

        Assert.Equal(AbedsTransport.Grpc, options.Transport);
        Assert.True(options.EnableRestFallback);
        Assert.Equal("http://localhost:8080", GrpcTransport.ResolveEndpoint(options));

        options.GrpcEndpoint = "http://grpc.internal:50051";
        Assert.Equal("http://grpc.internal:50051", GrpcTransport.ResolveEndpoint(options));

        var tls = new AbedsClientOptions
        {
            BaseUrl = "https://engine.arabiabeds.online",
            ApiKey = "k",
            ApiSecret = "s",
        };
        Assert.Equal("https://engine.arabiabeds.online", GrpcTransport.ResolveEndpoint(tls));
    }

    [Fact]
    public void Rest_only_clients_report_the_rest_transport()
    {
        var options = new AbedsClientOptions
        {
            BaseUrl = "https://partners.example.test",
            ApiKey = "k",
            ApiSecret = "s",
            Transport = AbedsTransport.Rest,
        };
        using var client = new AbedsClient(options);

        Assert.Equal(AbedsTransport.Rest, client.ActiveTransport);
        Assert.False(client.HasFallenBackToRest);
        Assert.NotNull(client.Content);
        Assert.NotNull(client.Geography);
        Assert.NotNull(client.Search);
        Assert.NotNull(client.Bookings);
        Assert.NotNull(client.Messaging);
        Assert.NotNull(client.Webhooks);
    }

    [Theory]
    [InlineData("")]
    [InlineData(null)]
    public void Missing_credentials_are_rejected_by_the_options(string? apiKey)
    {
        var options = new AbedsClientOptions { BaseUrl = "https://x.test", ApiKey = apiKey!, ApiSecret = "s" };

        Assert.Throws<ArgumentException>(() => options.Validate());
    }

    [Fact]
    public async Task A_room_selection_is_never_dropped_by_a_transport_that_cannot_honour_it()
    {
        var primary = new FakeTransport(AbedsTransport.Grpc);
        using var fallback = new FallbackTransport(primary, new FakeTransport(AbedsTransport.Rest));

        await Assert.ThrowsAsync<NotSupportedException>(() => fallback.CancelBookingAsync("10123456789", null, new[] { 1 }));
        await Assert.ThrowsAsync<NotSupportedException>(() => fallback.GetCancelPenaltiesAsync("10123456789", new[] { 1 }));
    }

    /// <summary>
    /// A transport double: it either throws <see cref="Failure"/> or returns <see cref="Stats"/>,
    /// and counts how often it was called. Only the methods the tests need are implemented.
    /// </summary>
    private sealed class FakeTransport : IAbedsTransport
    {
        public FakeTransport(AbedsTransport kind) => Kind = kind;

        public AbedsTransport Kind { get; }

        public AbedsApiException? Failure { get; set; }

        public AbedsStats Stats { get; set; } = new();

        public int Calls { get; private set; }

        public Task<AbedsStats> GetStatsAsync(CancellationToken cancellationToken = default)
        {
            Calls++;
            return Failure is null ? Task.FromResult(Stats) : Task.FromException<AbedsStats>(Failure);
        }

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

        public Task<AbedsCancelBookingResult> CancelBookingAsync(string itineraryId, string? reason = null, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsCancelPenalties> GetCancelPenaltiesAsync(string itineraryId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsBookingNotificationList> GetBookingNotificationsAsync(string itineraryId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsMessageList> ListMessagesAsync(string itineraryId, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsSendMessageResult> SendMessageAsync(AbedsSendMessageRequest request, CancellationToken cancellationToken = default) => throw new NotSupportedException();

        public Task<AbedsNotificationPage> ListNotificationsAsync(AbedsNotificationQuery query, CancellationToken cancellationToken = default) => throw new NotSupportedException();
    }
}
