using ArabiaBeds.Sdk.Clients;
using ArabiaBeds.Sdk.Models;
using ArabiaBeds.Sdk.Transport;

namespace ArabiaBeds.Sdk;

/// <summary>
/// The single entry point of the ArabiaBeds Partner API SDK.
/// </summary>
/// <remarks>
/// <para>
/// One client, two transports, one set of DTOs: whether calls travel as gRPC or as REST/JSON, the
/// sub-clients return the exact same types from <c>ArabiaBeds.Sdk.Models</c>. Switching transports
/// is a one-line configuration change and needs no change to calling code.
/// </para>
/// <example>
/// <code>
/// using var client = new AbedsClient(new AbedsClientOptions
/// {
///     BaseUrl = "https://engine.arabiabeds.online",
///     ApiKey = "abeds_test_pk_7f3c1d29",
///     ApiSecret = "abeds_test_sk_2b9e5a41c6d8",
/// });
///
/// var result = await client.Search.SearchByLocationAsync(new AbedsSearchRequest
/// {
///     RegionId = "6053839", // Dubai
///     Checkin = "2026-11-20",
///     Checkout = "2026-11-23",
///     Occupancy = 2,
/// });
/// </code>
/// </example>
/// <para>
/// <b>Transport selection.</b> <see cref="AbedsClientOptions.Transport"/> defaults to
/// <see cref="AbedsTransport.Grpc"/>. With <see cref="AbedsClientOptions.EnableRestFallback"/> left
/// on, a gRPC channel that cannot be reached makes the client retry that one call over REST and then
/// stay on REST (see <see cref="FallbackTransport"/> for the exact rules). Errors the server
/// produced are never retried on the other transport.
/// </para>
/// </remarks>
public sealed class AbedsClient : IDisposable
{
    private readonly IAbedsTransport _transport;
    private readonly bool _ownsTransport;
    private readonly Lazy<RestTransport> _rest;
    private readonly bool _ownsRest;

    /// <summary>Creates a client from options.</summary>
    /// <param name="options">Credentials, endpoints and transport preference.</param>
    /// <exception cref="ArgumentException">A required option is missing or malformed.</exception>
    public AbedsClient(AbedsClientOptions options)
    {
        Options = options ?? throw new ArgumentNullException(nameof(options));
        options.Validate();

        _transport = BuildTransport(options);
        _ownsTransport = true;
        (_rest, _ownsRest) = RestFor(options, _transport);

        Content = new ContentClient(_transport);
        Geography = new GeographyClient(_transport);
        Search = new SearchClient(_transport);
        Bookings = new BookingsClient(_transport);
        Messaging = new MessagingClient(_transport);
        Webhooks = new WebhooksClient(_transport);
    }

    /// <summary>Creates a client over an already-built transport. Used by tests and by callers
    /// who want to wrap the transport with their own retry or telemetry decorator.</summary>
    /// <param name="options">The options the transport was built with.</param>
    /// <param name="transport">The transport to use as-is.</param>
    /// <param name="disposeTransport">Whether disposing the client disposes the transport.</param>
    public AbedsClient(AbedsClientOptions options, IAbedsTransport transport, bool disposeTransport = false)
    {
        Options = options ?? throw new ArgumentNullException(nameof(options));
        _transport = transport ?? throw new ArgumentNullException(nameof(transport));
        _ownsTransport = disposeTransport;
        (_rest, _ownsRest) = RestFor(options, _transport);

        Content = new ContentClient(_transport);
        Geography = new GeographyClient(_transport);
        Search = new SearchClient(_transport);
        Bookings = new BookingsClient(_transport);
        Messaging = new MessagingClient(_transport);
        Webhooks = new WebhooksClient(_transport);
    }

    /// <summary>The options this client was built with.</summary>
    public AbedsClientOptions Options { get; }

    /// <summary>Which transport the next call will use.</summary>
    public AbedsTransport ActiveTransport => _transport.Kind;

    /// <summary>True when the gRPC transport was unreachable and the client latched onto REST.</summary>
    public bool HasFallenBackToRest => _transport is FallbackTransport { HasFallenBack: true };

    /// <summary>Static hotel content: properties, rooms, counters.</summary>
    public ContentClient Content { get; }

    /// <summary>Regions and destination autocomplete.</summary>
    public GeographyClient Geography { get; }

    /// <summary>Priced availability search.</summary>
    public SearchClient Search { get; }

    /// <summary>Booking lifecycle: quote, create, list, retrieve, update, cancel.</summary>
    public BookingsClient Bookings { get; }

    /// <summary>Hotel Messaging Center.</summary>
    public MessagingClient Messaging { get; }

    /// <summary>The received webhook journal.</summary>
    public WebhooksClient Webhooks { get; }

    /// <summary>
    /// Reads the service health (<c>GET /client/v1/health</c>). Always sent over REST.
    /// </summary>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The health answer.</returns>
    public Task<AbedsHealth> GetHealthAsync(CancellationToken cancellationToken = default) =>
        _rest.Value.GetHealthAsync(cancellationToken);

    /// <summary>
    /// Reads the exchange rates prices are converted with (<c>GET /client/v1/fx-rates</c>). Always
    /// sent over REST.
    /// </summary>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The rate table.</returns>
    public Task<AbedsFxRates> GetFxRatesAsync(CancellationToken cancellationToken = default) =>
        _rest.Value.GetFxRatesAsync(cancellationToken);

    /// <summary>Releases the underlying channel / HTTP client when this client owns it.</summary>
    public void Dispose()
    {
        if (_ownsTransport)
        {
            _transport.Dispose();
        }

        if (_ownsRest && _rest.IsValueCreated)
        {
            _rest.Value.Dispose();
        }
    }

    /// <summary>The REST transport for the endpoints that exist only over REST: the transport
    /// itself when it is REST, otherwise a REST transport built on first use and owned here.</summary>
    private static (Lazy<RestTransport> Transport, bool Owned) RestFor(AbedsClientOptions options, IAbedsTransport transport) =>
        transport is RestTransport rest
            ? (new Lazy<RestTransport>(rest), false)
            : (new Lazy<RestTransport>(() => new RestTransport(options)), true);

    private static IAbedsTransport BuildTransport(AbedsClientOptions options)
    {
        if (options.Transport == AbedsTransport.Rest)
        {
            return new RestTransport(options);
        }

        var grpc = new GrpcTransport(options);
        if (!options.EnableRestFallback)
        {
            return grpc;
        }

        return new FallbackTransport(grpc, new RestTransport(options));
    }
}
