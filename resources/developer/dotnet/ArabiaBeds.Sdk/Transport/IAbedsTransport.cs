using ArabiaBeds.Sdk.Models;

namespace ArabiaBeds.Sdk.Transport;

/// <summary>
/// The wire-level surface of the ArabiaBeds Partner API, once per transport.
/// </summary>
/// <remarks>
/// Both the gRPC and the REST implementation return the exact same DTO types, which is what
/// lets <see cref="AbedsClient"/> switch transports (and fall back) without the calling code
/// noticing. Every implementation throws <see cref="AbedsApiException"/> (or one of its
/// subclasses) for API-level failures.
/// </remarks>
public interface IAbedsTransport : IDisposable
{
    /// <summary>Which transport this implementation speaks.</summary>
    AbedsTransport Kind { get; }

    /// <summary>Lists static property content.</summary>
    /// <param name="query">Filters and paging.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>A page of property summaries.</returns>
    Task<AbedsPropertyPage> ListPropertiesAsync(AbedsPropertyQuery query, CancellationToken cancellationToken = default);

    /// <summary>Fetches the full content record of one property.</summary>
    /// <param name="propertyId">Property id; canonical <c>H##########</c> ids are accepted.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The property detail.</returns>
    Task<AbedsPropertyDetail> GetPropertyAsync(string propertyId, CancellationToken cancellationToken = default);

    /// <summary>Fetches the rooms of one property.</summary>
    /// <param name="propertyId">Property id; canonical <c>H##########</c> ids are accepted.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The room list.</returns>
    Task<AbedsRoomList> ListRoomsAsync(string propertyId, CancellationToken cancellationToken = default);

    /// <summary>Reads the content counters.</summary>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The counters.</returns>
    Task<AbedsStats> GetStatsAsync(CancellationToken cancellationToken = default);

    /// <summary>Lists regions.</summary>
    /// <param name="query">Filters and paging.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>A page of regions.</returns>
    Task<AbedsRegionPage> ListRegionsAsync(AbedsRegionQuery query, CancellationToken cancellationToken = default);

    /// <summary>Fetches one region, optionally expanded.</summary>
    /// <param name="regionId">Region id, e.g. <c>6053839</c> (Dubai).</param>
    /// <param name="include">Any of "polygon", "property_ids", "ancestors".</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The region detail.</returns>
    Task<AbedsRegionDetail> GetRegionAsync(string regionId, IEnumerable<string>? include = null, CancellationToken cancellationToken = default);

    /// <summary>Runs the destination autocomplete.</summary>
    /// <param name="q">Search prefix; fewer than 2 characters returns an empty list.</param>
    /// <param name="limit">Maximum suggestions; 0 means the server default.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The suggestions.</returns>
    Task<AbedsAutocompleteResult> AutocompleteAsync(string q, int limit = 0, CancellationToken cancellationToken = default);

    /// <summary>Runs an availability search for a location (<c>POST /client/v1/search/by-location</c>).</summary>
    /// <param name="request">The search request; a location form is set, property ids are not.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The priced, filtered, faceted result.</returns>
    Task<AbedsSearchResult> SearchByLocationAsync(AbedsSearchRequest request, CancellationToken cancellationToken = default);

    /// <summary>Runs an availability search for given properties (<c>POST /client/v1/search/by-property</c>).</summary>
    /// <param name="request">The search request; property ids are set, no location form is.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The priced, filtered, faceted result.</returns>
    Task<AbedsSearchResult> SearchByPropertyAsync(AbedsSearchRequest request, CancellationToken cancellationToken = default);

    /// <summary>
    /// Runs a progressive availability search and yields its revisions (<c>SearchService.SearchStream</c>).
    /// </summary>
    /// <remarks>
    /// A default interface method, so existing implementations keep compiling: it runs the ordinary search
    /// (by property when <see cref="AbedsSearchRequest.PropertyIds"/> is set, else by location) and yields
    /// exactly one complete event built from the answer. The SDK's gRPC transport overrides it with the real gRPC stream and its REST transport with the real Server-Sent Events stream; only a custom transport that does not override it yields one event.
    /// </remarks>
    /// <param name="request">The search request; a location form or property ids, as for the unary search.</param>
    /// <param name="cancellationToken">Cancels the search.</param>
    /// <returns>The events; the last one has <see cref="AbedsSearchStreamEvent.Complete"/> set.</returns>
    async IAsyncEnumerable<AbedsSearchStreamEvent> SearchStreamAsync(
        AbedsSearchRequest request,
        [System.Runtime.CompilerServices.EnumeratorCancellation] CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        var result = request.PropertyIds is { Count: > 0 }
            ? await SearchByPropertyAsync(request, cancellationToken).ConfigureAwait(false)
            : await SearchByLocationAsync(request, cancellationToken).ConfigureAwait(false);
        yield return AbedsSearchStreamEvent.CompleteEventOf(result);
    }

    /// <summary>Price-locks a rate.</summary>
    /// <param name="request">The quote request.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The hold.</returns>
    Task<AbedsQuote> QuoteAsync(AbedsQuoteRequest request, CancellationToken cancellationToken = default);

    /// <summary>Creates a booking.</summary>
    /// <param name="request">The booking request.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The created booking.</returns>
    Task<AbedsCreateBookingResult> CreateBookingAsync(AbedsCreateBookingRequest request, CancellationToken cancellationToken = default);

    /// <summary>Lists bookings.</summary>
    /// <param name="query">Filters and paging.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>A page of bookings.</returns>
    Task<AbedsBookingPage> ListBookingsAsync(AbedsBookingQuery query, CancellationToken cancellationToken = default);

    /// <summary>Retrieves one booking.</summary>
    /// <param name="itineraryId">Supplier itinerary id.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The booking.</returns>
    Task<AbedsBooking> GetBookingAsync(string itineraryId, CancellationToken cancellationToken = default);

    /// <summary>Patches guest details / special instructions.</summary>
    /// <param name="request">The patch.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The booking after the patch.</returns>
    Task<AbedsUpdateBookingResult> UpdateBookingAsync(AbedsUpdateBookingRequest request, CancellationToken cancellationToken = default);

    /// <summary>Cancels a booking; idempotent.</summary>
    /// <param name="itineraryId">Supplier itinerary id.</param>
    /// <param name="reason">Optional free-text reason.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The cancellation outcome.</returns>
    Task<AbedsCancelBookingResult> CancelBookingAsync(string itineraryId, string? reason = null, CancellationToken cancellationToken = default);

    /// <summary>Quotes what cancelling now would cost.</summary>
    /// <param name="itineraryId">Supplier itinerary id.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The penalty quote.</returns>
    Task<AbedsCancelPenalties> GetCancelPenaltiesAsync(string itineraryId, CancellationToken cancellationToken = default);

    /// <summary>
    /// Cancels only some rooms of a multi-room booking (0-based <paramref name="roomIndexes"/>) and keeps the rest.
    /// </summary>
    /// <remarks>
    /// A default interface method, so existing implementations keep compiling: with a null or empty
    /// selection it is exactly <see cref="CancelBookingAsync(string, string?, CancellationToken)"/>; with
    /// a selection an implementation that does not override it throws <see cref="NotSupportedException"/>
    /// rather than silently cancelling the whole booking. The SDK's REST and gRPC transports override it.
    /// </remarks>
    /// <param name="itineraryId">Supplier itinerary id.</param>
    /// <param name="reason">Optional free-text reason.</param>
    /// <param name="roomIndexes">0-based indexes of the rooms to cancel; null or empty cancels the whole booking.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The cancellation outcome, with the per-room fields when a room selection was cancelled.</returns>
    Task<AbedsCancelBookingResult> CancelBookingAsync(string itineraryId, string? reason, IReadOnlyList<int> roomIndexes, CancellationToken cancellationToken = default)
    {
        if (roomIndexes is null || roomIndexes.Count == 0)
        {
            return CancelBookingAsync(itineraryId, reason, cancellationToken);
        }

        throw new NotSupportedException($"{GetType().Name} does not support cancelling only some rooms.");
    }

    /// <summary>Quotes what cancelling only some rooms (0-based <paramref name="roomIndexes"/>) would cost.</summary>
    /// <remarks>
    /// A default interface method with the same rule as the room-selecting
    /// <see cref="CancelBookingAsync(string, string?, IReadOnlyList{int}, CancellationToken)"/>.
    /// </remarks>
    /// <param name="itineraryId">Supplier itinerary id.</param>
    /// <param name="roomIndexes">0-based indexes of the rooms to quote; null or empty quotes the whole booking.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The penalty quote, with the per-room fields when a room selection was quoted.</returns>
    Task<AbedsCancelPenalties> GetCancelPenaltiesAsync(string itineraryId, IReadOnlyList<int> roomIndexes, CancellationToken cancellationToken = default)
    {
        if (roomIndexes is null || roomIndexes.Count == 0)
        {
            return GetCancelPenaltiesAsync(itineraryId, cancellationToken);
        }

        throw new NotSupportedException($"{GetType().Name} does not support quoting the cancellation of only some rooms.");
    }

    /// <summary>Lists the property notifications published for one itinerary.</summary>
    /// <param name="itineraryId">Supplier itinerary id.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The notes; the endpoint is not paged.</returns>
    Task<AbedsBookingNotificationList> GetBookingNotificationsAsync(string itineraryId, CancellationToken cancellationToken = default);

    /// <summary>Reads an itinerary message thread.</summary>
    /// <param name="itineraryId">Supplier itinerary id.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The thread, oldest first.</returns>
    Task<AbedsMessageList> ListMessagesAsync(string itineraryId, CancellationToken cancellationToken = default);

    /// <summary>Posts a guest message to a property.</summary>
    /// <param name="request">The message.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The stored message plus the property auto-reply.</returns>
    Task<AbedsSendMessageResult> SendMessageAsync(AbedsSendMessageRequest request, CancellationToken cancellationToken = default);

    /// <summary>Lists the received webhook journal.</summary>
    /// <param name="query">Filters and paging.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>A page of notifications.</returns>
    Task<AbedsNotificationPage> ListNotificationsAsync(AbedsNotificationQuery query, CancellationToken cancellationToken = default);
}
