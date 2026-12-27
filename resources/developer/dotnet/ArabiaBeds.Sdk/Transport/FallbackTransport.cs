using ArabiaBeds.Sdk.Models;

namespace ArabiaBeds.Sdk.Transport;

/// <summary>
/// Runs every call on a primary transport and, when the primary cannot be reached at all, retries
/// it once on a secondary transport and stays there.
/// </summary>
/// <remarks>
/// <para>The rules, in full:</para>
/// <list type="number">
/// <item><description>Calls go to the primary transport (gRPC by default).</description></item>
/// <item><description>Only <see cref="AbedsTransportUnavailableException"/> triggers the fallback -
/// that is, the channel could not connect, DNS failed, or the port was closed. Every error the
/// server actually produced (401, 404, 422, 500, ...) propagates unchanged, so a rejected write is
/// never resubmitted over the other transport.</description></item>
/// <item><description>After the first fallback the switch is latched: all later calls go straight
/// to the secondary transport, so a closed gRPC port costs one failed attempt per client instance,
/// not one per call. <see cref="ResetFallback"/> clears the latch.</description></item>
/// <item><description>If the secondary transport also fails to connect, its exception is the one
/// the caller sees.</description></item>
/// <item><description>A progressive search (<see cref="SearchStreamAsync"/>) falls back under the same
/// condition, but only <b>before its first event</b>: the whole search is then run on the secondary
/// transport (its own stream). Once the stream has yielded an event, a later connection failure
/// propagates as <see cref="AbedsTransportUnavailableException"/> and the stream is never restarted on
/// the other transport, so the consumer is never handed a second, unrelated sequence of revisions. The
/// latch is not set by such a late failure.</description></item>
/// </list>
/// </remarks>
public sealed class FallbackTransport : IAbedsTransport
{
    private readonly IAbedsTransport _primary;
    private readonly IAbedsTransport _secondary;
    private readonly Action<AbedsTransportUnavailableException>? _onFallback;
    private volatile bool _useSecondary;

    /// <summary>Creates the wrapper.</summary>
    /// <param name="primary">The preferred transport.</param>
    /// <param name="secondary">The transport to fall back to.</param>
    /// <param name="onFallback">Optional callback invoked the first time the fallback engages.</param>
    public FallbackTransport(
        IAbedsTransport primary,
        IAbedsTransport secondary,
        Action<AbedsTransportUnavailableException>? onFallback = null)
    {
        _primary = primary ?? throw new ArgumentNullException(nameof(primary));
        _secondary = secondary ?? throw new ArgumentNullException(nameof(secondary));
        _onFallback = onFallback;
    }

    /// <summary>The transport calls are currently being sent on.</summary>
    public AbedsTransport Kind => _useSecondary ? _secondary.Kind : _primary.Kind;

    /// <summary>True once a connection failure has latched the switch to the secondary transport.</summary>
    public bool HasFallenBack => _useSecondary;

    /// <summary>Clears the latch so the next call tries the primary transport again.</summary>
    public void ResetFallback() => _useSecondary = false;

    /// <inheritdoc />
    public Task<AbedsPropertyPage> ListPropertiesAsync(AbedsPropertyQuery query, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.ListPropertiesAsync(query, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsPropertyDetail> GetPropertyAsync(string propertyId, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.GetPropertyAsync(propertyId, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsRoomList> ListRoomsAsync(string propertyId, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.ListRoomsAsync(propertyId, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsStats> GetStatsAsync(CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.GetStatsAsync(c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsRegionPage> ListRegionsAsync(AbedsRegionQuery query, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.ListRegionsAsync(query, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsRegionDetail> GetRegionAsync(string regionId, IEnumerable<string>? include = null, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.GetRegionAsync(regionId, include, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsAutocompleteResult> AutocompleteAsync(string q, int limit = 0, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.AutocompleteAsync(q, limit, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsSearchResult> SearchByLocationAsync(AbedsSearchRequest request, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.SearchByLocationAsync(request, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsSearchResult> SearchByPropertyAsync(AbedsSearchRequest request, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.SearchByPropertyAsync(request, c), cancellationToken);

    /// <inheritdoc />
    public async IAsyncEnumerable<AbedsSearchStreamEvent> SearchStreamAsync(
        AbedsSearchRequest request,
        [System.Runtime.CompilerServices.EnumeratorCancellation] CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        if (!_useSecondary)
        {
            await using var primary = _primary.SearchStreamAsync(request, cancellationToken).GetAsyncEnumerator(cancellationToken);
            var yielded = false;
            while (true)
            {
                bool more;
                try
                {
                    more = await primary.MoveNextAsync().ConfigureAwait(false);
                }
                catch (AbedsTransportUnavailableException ex) when (!yielded)
                {
                    _useSecondary = true;
                    _onFallback?.Invoke(ex);
                    break;
                }

                if (!more)
                {
                    yield break;
                }

                yielded = true;
                yield return primary.Current;
            }
        }

        await foreach (var e in _secondary.SearchStreamAsync(request, cancellationToken).WithCancellation(cancellationToken).ConfigureAwait(false))
        {
            yield return e;
        }
    }

    /// <inheritdoc />
    public Task<AbedsQuote> QuoteAsync(AbedsQuoteRequest request, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.QuoteAsync(request, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsCreateBookingResult> CreateBookingAsync(AbedsCreateBookingRequest request, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.CreateBookingAsync(request, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsBookingPage> ListBookingsAsync(AbedsBookingQuery query, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.ListBookingsAsync(query, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsBooking> GetBookingAsync(string itineraryId, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.GetBookingAsync(itineraryId, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsUpdateBookingResult> UpdateBookingAsync(AbedsUpdateBookingRequest request, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.UpdateBookingAsync(request, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsCancelBookingResult> CancelBookingAsync(string itineraryId, string? reason = null, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.CancelBookingAsync(itineraryId, reason, c), cancellationToken);

    /// <inheritdoc />
    /// <remarks>
    /// The selection travels to whichever transport runs the call; a transport that cannot honour it throws
    /// <see cref="NotSupportedException"/> (not an unavailable-transport failure), so a selection is never
    /// dropped by falling back to a transport that ignores it.
    /// </remarks>
    public Task<AbedsCancelBookingResult> CancelBookingAsync(string itineraryId, string? reason, IReadOnlyList<int> roomIndexes, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.CancelBookingAsync(itineraryId, reason, roomIndexes, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsCancelPenalties> GetCancelPenaltiesAsync(string itineraryId, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.GetCancelPenaltiesAsync(itineraryId, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsCancelPenalties> GetCancelPenaltiesAsync(string itineraryId, IReadOnlyList<int> roomIndexes, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.GetCancelPenaltiesAsync(itineraryId, roomIndexes, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsBookingNotificationList> GetBookingNotificationsAsync(string itineraryId, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.GetBookingNotificationsAsync(itineraryId, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsMessageList> ListMessagesAsync(string itineraryId, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.ListMessagesAsync(itineraryId, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsSendMessageResult> SendMessageAsync(AbedsSendMessageRequest request, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.SendMessageAsync(request, c), cancellationToken);

    /// <inheritdoc />
    public Task<AbedsNotificationPage> ListNotificationsAsync(AbedsNotificationQuery query, CancellationToken cancellationToken = default) =>
        RunAsync((t, c) => t.ListNotificationsAsync(query, c), cancellationToken);

    /// <inheritdoc />
    public void Dispose()
    {
        _primary.Dispose();
        _secondary.Dispose();
    }

    private async Task<T> RunAsync<T>(Func<IAbedsTransport, CancellationToken, Task<T>> operation, CancellationToken cancellationToken)
    {
        if (_useSecondary)
        {
            return await operation(_secondary, cancellationToken).ConfigureAwait(false);
        }

        try
        {
            return await operation(_primary, cancellationToken).ConfigureAwait(false);
        }
        catch (AbedsTransportUnavailableException ex)
        {
            _useSecondary = true;
            _onFallback?.Invoke(ex);
            return await operation(_secondary, cancellationToken).ConfigureAwait(false);
        }
    }
}
