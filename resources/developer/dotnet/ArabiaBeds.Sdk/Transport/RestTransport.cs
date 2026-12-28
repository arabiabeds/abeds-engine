using System.Globalization;
using System.Net.Http;
using System.Net.Http.Json;
using System.Text;
using System.Text.Json;
using ArabiaBeds.Sdk.Models;

namespace ArabiaBeds.Sdk.Transport;

/// <summary>
/// The REST/JSON transport: <see cref="HttpClient"/> plus <see cref="System.Text.Json"/>.
/// </summary>
/// <remarks>
/// Every request carries a freshly signed <c>Authorization</c> header, so
/// a long-lived client can never drift outside the +/-300 s timestamp window. Non-2xx responses
/// are parsed as the API error envelope and rethrown as the matching
/// <see cref="AbedsApiException"/> subclass.
/// </remarks>
public sealed class RestTransport : IAbedsTransport
{
    private readonly AbedsClientOptions _options;
    private readonly HttpClient _http;
    private readonly bool _ownsHttpClient;

    /// <summary>Creates the REST transport.</summary>
    /// <param name="options">Client options; <see cref="AbedsClientOptions.BaseUrl"/> is the REST root.</param>
    public RestTransport(AbedsClientOptions options)
    {
        _options = options ?? throw new ArgumentNullException(nameof(options));
        _options.Validate();

        if (options.HttpClient is not null)
        {
            _http = options.HttpClient;
            _ownsHttpClient = false;
        }
        else
        {
            _http = options.HttpMessageHandler is null
                ? new HttpClient()
                : new HttpClient(options.HttpMessageHandler, disposeHandler: false);
            _ownsHttpClient = true;
        }

        _http.BaseAddress ??= new Uri(options.BaseUrl.TrimEnd('/') + "/");
        if (_ownsHttpClient)
        {
            _http.Timeout = options.Timeout;
        }
    }

    /// <inheritdoc />
    public AbedsTransport Kind => AbedsTransport.Rest;

    /// <inheritdoc />
    public Task<AbedsPropertyPage> ListPropertiesAsync(AbedsPropertyQuery query, CancellationToken cancellationToken = default)
    {
        var q = new QueryBuilder()
            .AddCsv("ids", query?.Ids)
            .Add("q", query?.Q)
            .Add("city", query?.City)
            .Add("country_code", query?.CountryCode)
            .Add("star_min", query?.StarMin)
            .Add("star_max", query?.StarMax)
            .Add("limit", query?.Limit ?? 0)
            .Add("offset", query?.Offset ?? 0)
            .Add("cursor", query?.Cursor);
        return SendAsync<AbedsPropertyPage>(HttpMethod.Get, "client/v1/content/properties" + q, null, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsPropertyDetail> GetPropertyAsync(string propertyId, CancellationToken cancellationToken = default)
    {
        RequireId(propertyId, nameof(propertyId));
        return SendAsync<AbedsPropertyDetail>(HttpMethod.Get, $"client/v1/content/properties/{Escape(propertyId)}", null, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsRoomList> ListRoomsAsync(string propertyId, CancellationToken cancellationToken = default)
    {
        RequireId(propertyId, nameof(propertyId));
        return SendAsync<AbedsRoomList>(HttpMethod.Get, $"client/v1/content/properties/{Escape(propertyId)}/rooms", null, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsStats> GetStatsAsync(CancellationToken cancellationToken = default) =>
        SendAsync<AbedsStats>(HttpMethod.Get, "client/v1/stats", null, cancellationToken);

    /// <inheritdoc />
    public Task<AbedsRegionPage> ListRegionsAsync(AbedsRegionQuery query, CancellationToken cancellationToken = default)
    {
        var q = new QueryBuilder()
            .Add("q", query?.Q)
            .AddCsv("type", query?.Type)
            .Add("country_code", query?.CountryCode)
            .Add("limit", query?.Limit ?? 0)
            .Add("offset", query?.Offset ?? 0);
        return SendAsync<AbedsRegionPage>(HttpMethod.Get, "client/v1/geography/regions" + q, null, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsRegionDetail> GetRegionAsync(string regionId, IEnumerable<string>? include = null, CancellationToken cancellationToken = default)
    {
        RequireId(regionId, nameof(regionId));
        var q = new QueryBuilder().AddCsv("include", include);
        return SendAsync<AbedsRegionDetail>(HttpMethod.Get, $"client/v1/geography/regions/{Escape(regionId)}{q}", null, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsAutocompleteResult> AutocompleteAsync(string q, int limit = 0, CancellationToken cancellationToken = default)
    {
        var query = new QueryBuilder().Add("q", q).Add("limit", limit);
        return SendAsync<AbedsAutocompleteResult>(HttpMethod.Get, "client/v1/geography/autocomplete" + query, null, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsSearchResult> SearchByLocationAsync(AbedsSearchRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        return SendAsync<AbedsSearchResult>(HttpMethod.Post, "client/v1/search/by-location", request, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsSearchResult> SearchByPropertyAsync(AbedsSearchRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        return SendAsync<AbedsSearchResult>(HttpMethod.Post, "client/v1/search/by-property", request, cancellationToken);
    }

    /// <inheritdoc />
    /// <remarks>
    /// Reads the real progressive stream: <c>POST /client/v1/search/by-property/stream</c> when
    /// <see cref="AbedsSearchRequest.PropertyIds"/> is set, else <c>/by-location/stream</c> (Server-Sent
    /// Events, one <c>revision</c> event per snapshot, the same events as the gRPC stream). A refusal before
    /// the first event is the same typed exception as the unary search; a failure after it arrives as an
    /// <c>error</c> event and is thrown the same way. A stream that ends without its complete event throws.
    /// Disposing the enumeration (or cancelling) closes the connection, which cancels the server search.
    /// </remarks>
    public async IAsyncEnumerable<AbedsSearchStreamEvent> SearchStreamAsync(
        AbedsSearchRequest request,
        [System.Runtime.CompilerServices.EnumeratorCancellation] CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        var path = request.PropertyIds is { Count: > 0 }
            ? "client/v1/search/by-property/stream"
            : "client/v1/search/by-location/stream";

        // HttpClient.Timeout covers only the response headers when the body is streamed, so the whole
        // stream is bounded here by the configured Timeout (as it bounds a unary call).
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        if (_options.Timeout > TimeSpan.Zero && _options.Timeout != Timeout.InfiniteTimeSpan)
        {
            timeout.CancelAfter(_options.Timeout);
        }

        var token = timeout.Token;

        using var http = BuildRequest(HttpMethod.Post, path, request);
        http.Headers.TryAddWithoutValidation("Accept", "text/event-stream");
        using var response = await GuardTimeout(
            _http.SendAsync(http, HttpCompletionOption.ResponseHeadersRead, token), timeout, cancellationToken)
            .ConfigureAwait(false);

        if (!response.IsSuccessStatusCode)
        {
            var payload = await GuardTimeout(response.Content.ReadAsStringAsync(token), timeout, cancellationToken)
                .ConfigureAwait(false);
            throw BuildException((int)response.StatusCode, payload);
        }

        await using var stream = await GuardTimeout(response.Content.ReadAsStreamAsync(token), timeout, cancellationToken)
            .ConfigureAwait(false);
        using var reader = new StreamReader(stream, Encoding.UTF8);

        var sawComplete = false;
        string? eventName = null;
        var data = new StringBuilder();
        var hasData = false;

        while (!sawComplete)
        {
            var line = await GuardTimeout(reader.ReadLineAsync(token).AsTask(), timeout, cancellationToken).ConfigureAwait(false);
            if (line is null)
            {
                break;
            }

            if (line.Length > 0)
            {
                if (line[0] == ':')
                {
                    continue; // a comment (keep-alive)
                }

                var colon = line.IndexOf(':');
                var field = colon < 0 ? line : line[..colon];
                var value = colon < 0 ? "" : line[(colon + 1)..];
                if (value.StartsWith(' '))
                {
                    value = value[1..];
                }

                switch (field)
                {
                    case "event":
                        eventName = value;
                        break;
                    case "data":
                        if (hasData)
                        {
                            data.Append('\n');
                        }

                        data.Append(value);
                        hasData = true;
                        break;
                    // "id" and anything else is ignored.
                }

                continue;
            }

            // A blank line dispatches the event read so far.
            var name = eventName;
            var body = data.ToString();
            var had = hasData;
            eventName = null;
            data.Clear();
            hasData = false;
            if (!had)
            {
                continue;
            }

            if (name == "revision")
            {
                AbedsSearchStreamEvent? ev;
                try
                {
                    ev = JsonSerializer.Deserialize<AbedsSearchStreamEvent>(body, AbedsJson.Options);
                }
                catch (JsonException ex)
                {
                    throw new AbedsApiException(
                        AbedsErrorCode.Internal,
                        $"could not parse a search stream event: {ex.Message}",
                        httpStatus: (int)response.StatusCode,
                        innerException: ex);
                }

                if (ev is null)
                {
                    throw new AbedsApiException(
                        AbedsErrorCode.Internal,
                        "a search stream event deserialized to null",
                        httpStatus: (int)response.StatusCode);
                }

                sawComplete = ev.Complete;
                yield return ev;
            }
            else if (name == "error")
            {
                // The standard error envelope; the HTTP status of the stream itself was 200.
                throw BuildException((int)response.StatusCode, body);
            }
        }

        if (!sawComplete)
        {
            // A clean end without the complete event is not a result: never let a caller
            // mistake a truncated stream for the full answer.
            throw AbedsExceptionFactory.Create(
                AbedsErrorCode.Unknown, "the search stream ended without a complete event",
                field: null, httpStatus: null, statusCode: null, details: null, innerException: null);
        }
    }

    /// <summary>Reads the service health (<c>GET /client/v1/health</c>, no authentication needed).</summary>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The health answer.</returns>
    public Task<AbedsHealth> GetHealthAsync(CancellationToken cancellationToken = default) =>
        SendAsync<AbedsHealth>(HttpMethod.Get, "client/v1/health", null, cancellationToken);

    /// <summary>Reads the exchange rates prices are converted with (<c>GET /client/v1/fx-rates</c>).</summary>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The rate table.</returns>
    public Task<AbedsFxRates> GetFxRatesAsync(CancellationToken cancellationToken = default) =>
        SendAsync<AbedsFxRates>(HttpMethod.Get, "client/v1/fx-rates", null, cancellationToken);

    /// <inheritdoc />
    public Task<AbedsQuote> QuoteAsync(AbedsQuoteRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        return SendAsync<AbedsQuote>(HttpMethod.Post, "client/v1/bookings/quote", request, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsCreateBookingResult> CreateBookingAsync(AbedsCreateBookingRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        return SendAsync<AbedsCreateBookingResult>(HttpMethod.Post, "client/v1/bookings", request, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsBookingPage> ListBookingsAsync(AbedsBookingQuery query, CancellationToken cancellationToken = default)
    {
        var q = new QueryBuilder()
            .Add("status", query?.Status)
            .Add("property_id", query?.PropertyId)
            .Add("itinerary_id", query?.ItineraryId)
            .Add("email", query?.Email)
            .Add("checkin_from", query?.CheckinFrom)
            .Add("checkin_to", query?.CheckinTo)
            .Add("limit", query?.Limit ?? 0)
            .Add("offset", query?.Offset ?? 0)
            .Add("sort", query?.Sort);
        return SendAsync<AbedsBookingPage>(HttpMethod.Get, "client/v1/bookings" + q, null, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsBooking> GetBookingAsync(string itineraryId, CancellationToken cancellationToken = default)
    {
        RequireId(itineraryId, nameof(itineraryId));
        return SendAsync<AbedsBooking>(HttpMethod.Get, $"client/v1/bookings/{Escape(itineraryId)}", null, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsUpdateBookingResult> UpdateBookingAsync(AbedsUpdateBookingRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        RequireId(request.ItineraryId, nameof(request));
        var body = new UpdateBookingBody { Guest = request.Guest, SpecialInstructions = request.SpecialInstructions };
        return SendAsync<AbedsUpdateBookingResult>(HttpMethod.Put, $"client/v1/bookings/{Escape(request.ItineraryId)}", body, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsCancelBookingResult> CancelBookingAsync(string itineraryId, string? reason = null, CancellationToken cancellationToken = default)
    {
        RequireId(itineraryId, nameof(itineraryId));
        var q = new QueryBuilder().Add("reason", reason);
        return SendAsync<AbedsCancelBookingResult>(HttpMethod.Delete, $"client/v1/bookings/{Escape(itineraryId)}{q}", null, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsCancelBookingResult> CancelBookingAsync(string itineraryId, string? reason, IReadOnlyList<int> roomIndexes, CancellationToken cancellationToken = default)
    {
        RequireId(itineraryId, nameof(itineraryId));
        var q = new QueryBuilder().Add("reason", reason).AddCsv("room_indexes", roomIndexes);
        return SendAsync<AbedsCancelBookingResult>(HttpMethod.Delete, $"client/v1/bookings/{Escape(itineraryId)}{q}", null, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsCancelPenalties> GetCancelPenaltiesAsync(string itineraryId, CancellationToken cancellationToken = default)
    {
        RequireId(itineraryId, nameof(itineraryId));
        return SendAsync<AbedsCancelPenalties>(HttpMethod.Get, $"client/v1/bookings/{Escape(itineraryId)}/cancel-penalties", null, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsCancelPenalties> GetCancelPenaltiesAsync(string itineraryId, IReadOnlyList<int> roomIndexes, CancellationToken cancellationToken = default)
    {
        RequireId(itineraryId, nameof(itineraryId));
        var q = new QueryBuilder().AddCsv("room_indexes", roomIndexes);
        return SendAsync<AbedsCancelPenalties>(HttpMethod.Get, $"client/v1/bookings/{Escape(itineraryId)}/cancel-penalties{q}", null, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsBookingNotificationList> GetBookingNotificationsAsync(string itineraryId, CancellationToken cancellationToken = default)
    {
        RequireId(itineraryId, nameof(itineraryId));
        return SendAsync<AbedsBookingNotificationList>(HttpMethod.Get, $"client/v1/bookings/{Escape(itineraryId)}/notifications", null, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsMessageList> ListMessagesAsync(string itineraryId, CancellationToken cancellationToken = default)
    {
        RequireId(itineraryId, nameof(itineraryId));
        return SendAsync<AbedsMessageList>(HttpMethod.Get, $"client/v1/bookings/{Escape(itineraryId)}/messages", null, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsSendMessageResult> SendMessageAsync(AbedsSendMessageRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        RequireId(request.ItineraryId, nameof(request));
        var body = new SendMessageBody
        {
            MessageText = request.MessageText,
            Category = NullIfEmpty(request.Category),
            SenderType = NullIfEmpty(request.SenderType),
            SenderName = NullIfEmpty(request.SenderName),
        };
        return SendAsync<AbedsSendMessageResult>(HttpMethod.Post, $"client/v1/bookings/{Escape(request.ItineraryId)}/messages", body, cancellationToken);
    }

    /// <inheritdoc />
    public Task<AbedsNotificationPage> ListNotificationsAsync(AbedsNotificationQuery query, CancellationToken cancellationToken = default)
    {
        var q = new QueryBuilder()
            .Add("event_type", query?.EventType)
            .Add("itinerary_id", query?.ItineraryId)
            .Add("endpoint", query?.Endpoint)
            .Add("status", query?.Status)
            .Add("limit", query?.Limit ?? 0)
            .Add("offset", query?.Offset ?? 0);
        return SendAsync<AbedsNotificationPage>(HttpMethod.Get, "client/v1/webhooks/notifications" + q, null, cancellationToken);
    }

    /// <inheritdoc />
    public void Dispose()
    {
        if (_ownsHttpClient)
        {
            _http.Dispose();
        }
    }

    private static void RequireId(string? value, string paramName)
    {
        if (string.IsNullOrWhiteSpace(value))
        {
            throw new ArgumentException("value is required", paramName);
        }
    }

    private static string Escape(string value) => Uri.EscapeDataString(value);

    private static string? NullIfEmpty(string? value) => string.IsNullOrWhiteSpace(value) ? null : value;

    /// <summary>
    /// Awaits <paramref name="task"/>; when the stream's own timeout (not the caller's token) cancelled it,
    /// throws the <see cref="TaskCanceledException"/> an <see cref="HttpClient"/> timeout throws.
    /// </summary>
    private static async Task<T> GuardTimeout<T>(Task<T> task, CancellationTokenSource timeout, CancellationToken caller)
    {
        try
        {
            return await task.ConfigureAwait(false);
        }
        catch (OperationCanceledException ex) when (timeout.IsCancellationRequested && !caller.IsCancellationRequested)
        {
            throw new TaskCanceledException(
                "The search stream was canceled: the configured Timeout elapsed.", new TimeoutException(ex.Message, ex), timeout.Token);
        }
    }

    /// <summary>Builds one signed request (a fresh signature each time) with its JSON body.</summary>
    private HttpRequestMessage BuildRequest(HttpMethod method, string path, object? body)
    {
        var request = new HttpRequestMessage(method, path);
        request.Headers.TryAddWithoutValidation(
            AbedsSignature.HttpHeaderName,
            AbedsSignature.BuildHeader(_options.ApiKey, _options.ApiSecret));

        if (body is not null)
        {
            var json = JsonSerializer.Serialize(body, body.GetType(), AbedsJson.Options);
            request.Content = new StringContent(json, Encoding.UTF8, "application/json");
        }

        return request;
    }

    private async Task<T> SendAsync<T>(HttpMethod method, string path, object? body, CancellationToken cancellationToken)
    {
        using var request = BuildRequest(method, path, body);

        using var response = await _http.SendAsync(request, HttpCompletionOption.ResponseContentRead, cancellationToken)
            .ConfigureAwait(false);

        var payload = await response.Content.ReadAsStringAsync(cancellationToken).ConfigureAwait(false);
        if (!response.IsSuccessStatusCode)
        {
            throw BuildException((int)response.StatusCode, payload);
        }

        if (string.IsNullOrWhiteSpace(payload))
        {
            throw new AbedsApiException(
                AbedsErrorCode.Internal,
                $"empty response body from {method} {path}",
                httpStatus: (int)response.StatusCode);
        }

        try
        {
            var result = JsonSerializer.Deserialize<T>(payload, AbedsJson.Options);
            if (result is null)
            {
                throw new AbedsApiException(
                    AbedsErrorCode.Internal,
                    $"response body of {method} {path} deserialized to null",
                    httpStatus: (int)response.StatusCode);
            }

            return result;
        }
        catch (JsonException ex)
        {
            throw new AbedsApiException(
                AbedsErrorCode.Internal,
                $"could not parse the response of {method} {path}: {ex.Message}",
                httpStatus: (int)response.StatusCode,
                innerException: ex);
        }
    }

    /// <summary>
    /// Turns a non-2xx REST response into the right typed exception. Bodies that are not a
    /// API error envelope fall back to the HTTP status mapping.
    /// </summary>
    internal static AbedsApiException BuildException(int httpStatus, string payload)
    {
        AbedsErrorBody? error = null;
        if (!string.IsNullOrWhiteSpace(payload))
        {
            try
            {
                error = JsonSerializer.Deserialize<AbedsErrorEnvelope>(payload, AbedsJson.Options)?.Error;
            }
            catch (JsonException)
            {
                error = null;
            }
        }

        if (error is null || string.IsNullOrEmpty(error.Code))
        {
            var fallbackCode = AbedsErrorCodes.FromHttpStatus(httpStatus);
            var snippet = payload.Length > 300 ? payload[..300] : payload;
            return AbedsExceptionFactory.Create(
                fallbackCode,
                string.IsNullOrWhiteSpace(snippet) ? $"HTTP {httpStatus}" : $"HTTP {httpStatus}: {snippet}",
                httpStatus: httpStatus);
        }

        Dictionary<string, string>? details = null;
        if (error.Details is { Count: > 0 })
        {
            details = new Dictionary<string, string>(error.Details.Count);
            foreach (var (key, value) in error.Details)
            {
                details[key] = value.ValueKind == JsonValueKind.String
                    ? value.GetString() ?? ""
                    : value.ToString();
            }
        }

        return AbedsExceptionFactory.Create(
            AbedsErrorCodes.Parse(error.Code),
            error.Message,
            error.Field,
            httpStatus,
            statusCode: null,
            details);
    }

    /// <summary>The body of <c>PUT /client/v1/bookings/{id}</c>; absent members are omitted.</summary>
    private sealed class UpdateBookingBody
    {
        public AbedsGuestPatch? Guest { get; init; }

        public string? SpecialInstructions { get; init; }
    }

    /// <summary>The body of <c>POST /client/v1/bookings/{id}/messages</c>.</summary>
    private sealed class SendMessageBody
    {
        public string MessageText { get; init; } = "";

        public string? Category { get; init; }

        public string? SenderType { get; init; }

        public string? SenderName { get; init; }
    }

    /// <summary>Builds a query string, skipping empty values so the URL stays clean.</summary>
    private sealed class QueryBuilder
    {
        private readonly StringBuilder _sb = new();

        public QueryBuilder Add(string name, string? value)
        {
            if (!string.IsNullOrEmpty(value))
            {
                Append(name, value);
            }

            return this;
        }

        public QueryBuilder Add(string name, int value)
        {
            if (value > 0)
            {
                Append(name, value.ToString(CultureInfo.InvariantCulture));
            }

            return this;
        }

        public QueryBuilder Add(string name, double? value)
        {
            if (value.HasValue)
            {
                Append(name, value.Value.ToString("R", CultureInfo.InvariantCulture));
            }

            return this;
        }

        public QueryBuilder AddCsv(string name, IEnumerable<string>? values)
        {
            if (values is null)
            {
                return this;
            }

            var joined = string.Join(",", values.Where(v => !string.IsNullOrWhiteSpace(v)));
            if (joined.Length > 0)
            {
                Append(name, joined);
            }

            return this;
        }

        public QueryBuilder AddCsv(string name, IReadOnlyList<int>? values)
        {
            if (values is null || values.Count == 0)
            {
                return this;
            }

            Append(name, string.Join(",", values.Select(v => v.ToString(CultureInfo.InvariantCulture))));
            return this;
        }

        public override string ToString() => _sb.Length == 0 ? "" : "?" + _sb;

        private void Append(string name, string value)
        {
            if (_sb.Length > 0)
            {
                _sb.Append('&');
            }

            _sb.Append(Uri.EscapeDataString(name)).Append('=').Append(Uri.EscapeDataString(value));
        }
    }
}
