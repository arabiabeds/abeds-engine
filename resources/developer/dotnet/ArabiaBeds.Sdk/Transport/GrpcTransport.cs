using ArabiaBeds.Sdk.Mapping;
using ArabiaBeds.Sdk.Models;
using Grpc.Core;
using Grpc.Net.Client;
using Pb = ArabiaBeds.Sdk.Grpc;

namespace ArabiaBeds.Sdk.Transport;

/// <summary>
/// The gRPC transport: the generated <c>Grpc.Net.Client</c> stubs plus
/// <see cref="ProtoMapper"/> to hand back the same DTOs the REST transport returns.
/// </summary>
/// <remarks>
/// Credentials are attached as the <c>authorization</c> metadata key, rebuilt per call so the
/// signature timestamp can never fall outside the +/-300 s window. The server listens h2c (TLS is
/// terminated by the reverse proxy), so a <c>http://</c> endpoint is expected in local and
/// in-cluster setups; <c>https://</c> works unchanged.
/// </remarks>
public sealed class GrpcTransport : IAbedsTransport
{
    private readonly AbedsClientOptions _options;
    private readonly GrpcChannel _channel;
    private readonly bool _ownsChannel;

    private readonly Pb.ContentService.ContentServiceClient _content;
    private readonly Pb.GeographyService.GeographyServiceClient _geography;
    private readonly Pb.SearchService.SearchServiceClient _search;
    private readonly Pb.BookingService.BookingServiceClient _bookings;
    private readonly Pb.MessagingService.MessagingServiceClient _messaging;
    private readonly Pb.WebhookService.WebhookServiceClient _webhooks;

    /// <summary>Creates the gRPC transport, opening a channel to the resolved endpoint.</summary>
    /// <param name="options">Client options; <see cref="AbedsClientOptions.GrpcEndpoint"/> wins over the derived endpoint.</param>
    public GrpcTransport(AbedsClientOptions options)
        : this(options, channel: null)
    {
    }

    /// <summary>Creates the gRPC transport over an existing channel (used by tests).</summary>
    /// <param name="options">Client options, for credentials and timeout.</param>
    /// <param name="channel">A channel to reuse; when <c>null</c> the transport opens its own.</param>
    public GrpcTransport(AbedsClientOptions options, GrpcChannel? channel)
    {
        _options = options ?? throw new ArgumentNullException(nameof(options));
        _options.Validate();

        if (channel is null)
        {
            var endpoint = ResolveEndpoint(options);
            if (endpoint.StartsWith("http://", StringComparison.OrdinalIgnoreCase))
            {
                // Prior-knowledge h2c: the server terminates no TLS itself.
                AppContext.SetSwitch("System.Net.Http.SocketsHttpHandler.Http2UnencryptedSupport", true);
            }

            _channel = GrpcChannel.ForAddress(endpoint);
            _ownsChannel = true;
        }
        else
        {
            _channel = channel;
            _ownsChannel = false;
        }

        _content = new Pb.ContentService.ContentServiceClient(_channel);
        _geography = new Pb.GeographyService.GeographyServiceClient(_channel);
        _search = new Pb.SearchService.SearchServiceClient(_channel);
        _bookings = new Pb.BookingService.BookingServiceClient(_channel);
        _messaging = new Pb.MessagingService.MessagingServiceClient(_channel);
        _webhooks = new Pb.WebhookService.WebhookServiceClient(_channel);
    }

    /// <inheritdoc />
    public AbedsTransport Kind => AbedsTransport.Grpc;

    /// <summary>
    /// Resolves the gRPC endpoint: <see cref="AbedsClientOptions.GrpcEndpoint"/> when set,
    /// otherwise the scheme, host and port of <see cref="AbedsClientOptions.BaseUrl"/>: REST and gRPC
    /// share one host (<c>https://engine.arabiabeds.online</c>, port 443).
    /// </summary>
    /// <param name="options">The client options.</param>
    /// <returns>An absolute endpoint URL.</returns>
    public static string ResolveEndpoint(AbedsClientOptions options)
    {
        ArgumentNullException.ThrowIfNull(options);
        if (!string.IsNullOrWhiteSpace(options.GrpcEndpoint))
        {
            return options.GrpcEndpoint!.TrimEnd('/');
        }

        var baseUri = new Uri(options.BaseUrl, UriKind.Absolute);
        return $"{baseUri.Scheme}://{baseUri.Host}{(baseUri.IsDefaultPort ? "" : ":" + baseUri.Port)}";
    }

    /// <inheritdoc />
    public Task<AbedsPropertyPage> ListPropertiesAsync(AbedsPropertyQuery query, CancellationToken cancellationToken = default) =>
        CallAsync(o => _content.ListPropertiesAsync(ProtoMapper.ToProto(query), o), ProtoMapper.ToModel, cancellationToken);

    /// <inheritdoc />
    public Task<AbedsPropertyDetail> GetPropertyAsync(string propertyId, CancellationToken cancellationToken = default) =>
        CallAsync(o => _content.GetPropertyAsync(new Pb.GetPropertyRequest { PropertyId = propertyId }, o), ProtoMapper.ToModel, cancellationToken);

    /// <inheritdoc />
    public Task<AbedsRoomList> ListRoomsAsync(string propertyId, CancellationToken cancellationToken = default) =>
        CallAsync(o => _content.ListRoomsAsync(new Pb.ListRoomsRequest { PropertyId = propertyId }, o), ProtoMapper.ToModel, cancellationToken);

    /// <inheritdoc />
    public Task<AbedsStats> GetStatsAsync(CancellationToken cancellationToken = default) =>
        CallAsync(o => _content.GetStatsAsync(new Pb.GetStatsRequest(), o), ProtoMapper.ToModel, cancellationToken);

    /// <inheritdoc />
    public Task<AbedsRegionPage> ListRegionsAsync(AbedsRegionQuery query, CancellationToken cancellationToken = default) =>
        CallAsync(o => _geography.ListRegionsAsync(ProtoMapper.ToProto(query), o), ProtoMapper.ToModel, cancellationToken);

    /// <inheritdoc />
    public Task<AbedsRegionDetail> GetRegionAsync(string regionId, IEnumerable<string>? include = null, CancellationToken cancellationToken = default)
    {
        var request = new Pb.GetRegionRequest { RegionId = regionId };
        if (include is not null)
        {
            request.Include.AddRange(include);
        }

        return CallAsync(o => _geography.GetRegionAsync(request, o), ProtoMapper.ToModel, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsAutocompleteResult> AutocompleteAsync(string q, int limit = 0, CancellationToken cancellationToken = default) =>
        CallAsync(
            o => _geography.AutocompleteAsync(new Pb.AutocompleteRequest { Q = q ?? "", Limit = limit }, o),
            ProtoMapper.ToModel,
            cancellationToken);

    /// <inheritdoc />
    public Task<AbedsSearchResult> SearchByLocationAsync(AbedsSearchRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        return CallAsync(o => _search.SearchAsync(ProtoMapper.ToProto(request), o), ProtoMapper.ToModel, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsSearchResult> SearchByPropertyAsync(AbedsSearchRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        return CallAsync(o => _search.SearchAsync(ProtoMapper.ToProto(request), o), ProtoMapper.ToModel, cancellationToken);
    }

    /// <inheritdoc />
    /// <remarks>
    /// The call carries the same credentials and deadline (<see cref="AbedsClientOptions.Timeout"/>, for the
    /// whole stream) as a unary search, and a gRPC failure is translated the same way, wherever in the stream it
    /// happens. Cancelling <paramref name="cancellationToken"/> cancels the search and ends the enumeration with
    /// <see cref="OperationCanceledException"/>.
    /// </remarks>
    public async IAsyncEnumerable<AbedsSearchStreamEvent> SearchStreamAsync(
        AbedsSearchRequest request,
        [System.Runtime.CompilerServices.EnumeratorCancellation] CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        var proto = ProtoMapper.ToProto(request);

        // C# forbids yield inside a try with a catch, so every network step is a helper that translates.
        AsyncServerStreamingCall<Pb.SearchStreamEvent> call;
        try
        {
            call = _search.SearchStream(proto, BuildCallOptions(cancellationToken));
        }
        catch (RpcException ex)
        {
            throw Translate(ex);
        }

        using (call)
        {
            var sawComplete = false;
            while (true)
            {
                Pb.SearchStreamEvent? next;
                try
                {
                    next = await call.ResponseStream.MoveNext(cancellationToken).ConfigureAwait(false)
                        ? call.ResponseStream.Current
                        : null;
                }
                catch (RpcException ex) when (ex.StatusCode == StatusCode.Cancelled && cancellationToken.IsCancellationRequested)
                {
                    throw new OperationCanceledException("the search stream was cancelled", ex, cancellationToken);
                }
                catch (RpcException ex)
                {
                    throw Translate(ex);
                }
                catch (HttpRequestException ex)
                {
                    throw new AbedsTransportUnavailableException($"gRPC channel could not connect: {ex.Message}", null, ex);
                }

                if (next is null)
                {
                    if (!sawComplete)
                    {
                        // A clean end without the complete event is not a result: never let a caller
                        // mistake a truncated stream for the full answer.
                        throw AbedsExceptionFactory.Create(
                            AbedsErrorCode.Unknown, "the search stream ended without a complete event",
                            field: null, httpStatus: null, statusCode: null, details: null, innerException: null);
                    }

                    yield break;
                }

                sawComplete = next.Complete;
                yield return ProtoMapper.ToModel(next);
            }
        }
    }

    /// <inheritdoc />
    public Task<AbedsQuote> QuoteAsync(AbedsQuoteRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        return CallAsync(o => _bookings.QuoteAsync(ProtoMapper.ToProto(request), o), ProtoMapper.ToModel, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsCreateBookingResult> CreateBookingAsync(AbedsCreateBookingRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        return CallAsync(o => _bookings.CreateAsync(ProtoMapper.ToProto(request), o), ProtoMapper.ToModel, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsBookingPage> ListBookingsAsync(AbedsBookingQuery query, CancellationToken cancellationToken = default) =>
        CallAsync(o => _bookings.ListAsync(ProtoMapper.ToProto(query), o), ProtoMapper.ToModel, cancellationToken);

    /// <inheritdoc />
    public Task<AbedsBooking> GetBookingAsync(string itineraryId, CancellationToken cancellationToken = default) =>
        CallAsync(
            o => _bookings.GetAsync(new Pb.GetBookingRequest { ItineraryId = itineraryId }, o),
            b => ProtoMapper.ToModel(b),
            cancellationToken);

    /// <inheritdoc />
    public Task<AbedsUpdateBookingResult> UpdateBookingAsync(AbedsUpdateBookingRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        return CallAsync(o => _bookings.UpdateAsync(ProtoMapper.ToProto(request), o), ProtoMapper.ToModel, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsCancelBookingResult> CancelBookingAsync(string itineraryId, string? reason = null, CancellationToken cancellationToken = default) =>
        CallAsync(
            o => _bookings.CancelAsync(new Pb.CancelBookingRequest { ItineraryId = itineraryId, Reason = reason ?? "" }, o),
            ProtoMapper.ToModel,
            cancellationToken);

    /// <inheritdoc />
    public Task<AbedsCancelBookingResult> CancelBookingAsync(string itineraryId, string? reason, IReadOnlyList<int> roomIndexes, CancellationToken cancellationToken = default)
    {
        var request = new Pb.CancelBookingRequest { ItineraryId = itineraryId, Reason = reason ?? "" };
        if (roomIndexes is not null)
        {
            request.RoomIndexes.AddRange(roomIndexes);
        }

        return CallAsync(o => _bookings.CancelAsync(request, o), ProtoMapper.ToModel, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsCancelPenalties> GetCancelPenaltiesAsync(string itineraryId, CancellationToken cancellationToken = default) =>
        CallAsync(
            o => _bookings.GetCancelPenaltiesAsync(new Pb.GetCancelPenaltiesRequest { ItineraryId = itineraryId }, o),
            ProtoMapper.ToModel,
            cancellationToken);

    /// <inheritdoc />
    public Task<AbedsCancelPenalties> GetCancelPenaltiesAsync(string itineraryId, IReadOnlyList<int> roomIndexes, CancellationToken cancellationToken = default)
    {
        var request = new Pb.GetCancelPenaltiesRequest { ItineraryId = itineraryId };
        if (roomIndexes is not null)
        {
            request.RoomIndexes.AddRange(roomIndexes);
        }

        return CallAsync(o => _bookings.GetCancelPenaltiesAsync(request, o), ProtoMapper.ToModel, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsBookingNotificationList> GetBookingNotificationsAsync(string itineraryId, CancellationToken cancellationToken = default) =>
        CallAsync(
            o => _bookings.GetNotificationsAsync(
                new Pb.GetBookingNotificationsRequest { ItineraryId = itineraryId }, o),
            ProtoMapper.ToModel,
            cancellationToken);

    /// <inheritdoc />
    public Task<AbedsMessageList> ListMessagesAsync(string itineraryId, CancellationToken cancellationToken = default) =>
        CallAsync(
            o => _messaging.ListMessagesAsync(new Pb.ListMessagesRequest { ItineraryId = itineraryId }, o),
            ProtoMapper.ToModel,
            cancellationToken);

    /// <inheritdoc />
    public Task<AbedsSendMessageResult> SendMessageAsync(AbedsSendMessageRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        return CallAsync(o => _messaging.SendMessageAsync(ProtoMapper.ToProto(request), o), ProtoMapper.ToModel, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsNotificationPage> ListNotificationsAsync(AbedsNotificationQuery query, CancellationToken cancellationToken = default) =>
        CallAsync(o => _webhooks.ListNotificationsAsync(ProtoMapper.ToProto(query), o), ProtoMapper.ToModel, cancellationToken);

    /// <inheritdoc />
    public void Dispose()
    {
        if (_ownsChannel)
        {
            _channel.Dispose();
        }
    }

    /// <summary>Builds the per-call options: fresh credentials, deadline and cancellation.</summary>
    private CallOptions BuildCallOptions(CancellationToken cancellationToken)
    {
        var metadata = new Metadata
        {
            { AbedsSignature.GrpcMetadataKey, AbedsSignature.BuildHeader(_options.ApiKey, _options.ApiSecret) },
        };
        return new CallOptions(
            headers: metadata,
            deadline: DateTime.UtcNow.Add(_options.Timeout),
            cancellationToken: cancellationToken);
    }

    /// <summary>Runs one unary call and maps both the happy path and the failure path.</summary>
    private async Task<TModel> CallAsync<TResponse, TModel>(
        Func<CallOptions, AsyncUnaryCall<TResponse>> invoke,
        Func<TResponse, TModel> map,
        CancellationToken cancellationToken)
    {
        try
        {
            using var call = invoke(BuildCallOptions(cancellationToken));
            var response = await call.ResponseAsync.ConfigureAwait(false);
            return map(response);
        }
        catch (RpcException ex)
        {
            throw Translate(ex);
        }
        catch (HttpRequestException ex)
        {
            throw new AbedsTransportUnavailableException($"gRPC channel could not connect: {ex.Message}", null, ex);
        }
    }

    /// <summary>
    /// Maps a gRPC status to the API error vocabulary. A
    /// <see cref="StatusCode.Unavailable"/> is reported as
    /// <see cref="AbedsTransportUnavailableException"/> because it means the call never reached a
    /// handler, which is the only case the REST fallback may take over.
    /// </summary>
    /// <param name="ex">The gRPC failure.</param>
    /// <returns>The typed SDK exception.</returns>
    internal static AbedsApiException Translate(RpcException ex)
    {
        var detail = string.IsNullOrWhiteSpace(ex.Status.Detail) ? ex.Status.StatusCode.ToString() : ex.Status.Detail;

        if (ex.StatusCode is StatusCode.Unavailable)
        {
            return new AbedsTransportUnavailableException($"gRPC endpoint unavailable: {detail}", ex.StatusCode, ex);
        }

        var code = ex.StatusCode switch
        {
            StatusCode.Unauthenticated => AbedsErrorCode.Unauthorized,
            StatusCode.PermissionDenied => AbedsErrorCode.Forbidden,
            StatusCode.InvalidArgument => AbedsErrorCode.InvalidRequest,
            StatusCode.OutOfRange => AbedsErrorCode.InvalidRequest,
            StatusCode.NotFound => AbedsErrorCode.NotFound,
            StatusCode.FailedPrecondition => AbedsErrorCode.RuleViolation,
            StatusCode.Aborted => AbedsErrorCode.Conflict,
            StatusCode.ResourceExhausted => AbedsErrorCode.RateLimited,
            StatusCode.Internal => AbedsErrorCode.Internal,
            StatusCode.DataLoss => AbedsErrorCode.Internal,
            StatusCode.Unimplemented => AbedsErrorCode.NotFound,
            _ => AbedsErrorCode.Unknown,
        };

        return AbedsExceptionFactory.Create(code, detail, field: null, httpStatus: null, ex.StatusCode, details: null, ex);
    }
}
