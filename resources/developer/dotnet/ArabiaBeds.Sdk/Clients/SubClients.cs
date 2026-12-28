using ArabiaBeds.Sdk.Models;
using ArabiaBeds.Sdk.Transport;

namespace ArabiaBeds.Sdk.Clients;

/// <summary>Static hotel content: properties, rooms, counters.</summary>
public sealed class ContentClient
{
    private readonly IAbedsTransport _transport;

    internal ContentClient(IAbedsTransport transport) => _transport = transport;

    /// <summary>Lists properties.</summary>
    /// <param name="query">Filters and paging; <c>null</c> means "first page, no filters".</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>A page of property summaries.</returns>
    public Task<AbedsPropertyPage> ListPropertiesAsync(AbedsPropertyQuery? query = null, CancellationToken cancellationToken = default) =>
        _transport.ListPropertiesAsync(query ?? new AbedsPropertyQuery(), cancellationToken);

    /// <summary>Fetches one property's full content record.</summary>
    /// <param name="propertyId">Property id; canonical <c>H##########</c> ids are accepted.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The property detail.</returns>
    public Task<AbedsPropertyDetail> GetPropertyAsync(string propertyId, CancellationToken cancellationToken = default) =>
        _transport.GetPropertyAsync(propertyId, cancellationToken);

    /// <summary>Fetches one property's rooms.</summary>
    /// <param name="propertyId">Property id; canonical <c>H##########</c> ids are accepted.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The room list.</returns>
    public Task<AbedsRoomList> ListRoomsAsync(string propertyId, CancellationToken cancellationToken = default) =>
        _transport.ListRoomsAsync(propertyId, cancellationToken);

    /// <summary>Reads the content counters.</summary>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The counters.</returns>
    public Task<AbedsStats> GetStatsAsync(CancellationToken cancellationToken = default) =>
        _transport.GetStatsAsync(cancellationToken);
}

/// <summary>Regions and destination autocomplete.</summary>
public sealed class GeographyClient
{
    private readonly IAbedsTransport _transport;

    internal GeographyClient(IAbedsTransport transport) => _transport = transport;

    /// <summary>Lists regions.</summary>
    /// <param name="query">Filters and paging.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>A page of regions.</returns>
    public Task<AbedsRegionPage> ListRegionsAsync(AbedsRegionQuery? query = null, CancellationToken cancellationToken = default) =>
        _transport.ListRegionsAsync(query ?? new AbedsRegionQuery(), cancellationToken);

    /// <summary>Fetches one region.</summary>
    /// <param name="regionId">Region id, e.g. <c>6053839</c> (Dubai).</param>
    /// <param name="include">Any of "polygon", "property_ids", "ancestors".</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The region detail.</returns>
    public Task<AbedsRegionDetail> GetRegionAsync(string regionId, IEnumerable<string>? include = null, CancellationToken cancellationToken = default) =>
        _transport.GetRegionAsync(regionId, include, cancellationToken);

    /// <summary>Runs the destination autocomplete.</summary>
    /// <param name="q">Search prefix; fewer than 2 characters returns an empty list.</param>
    /// <param name="limit">Maximum suggestions; 0 means the server default.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The suggestions.</returns>
    public Task<AbedsAutocompleteResult> AutocompleteAsync(string q, int limit = 0, CancellationToken cancellationToken = default) =>
        _transport.AutocompleteAsync(q, limit, cancellationToken);
}

/// <summary>Priced availability search.</summary>
public sealed class SearchClient
{
    private readonly IAbedsTransport _transport;

    internal SearchClient(IAbedsTransport transport) => _transport = transport;

    /// <summary>
    /// Searches live availability in a location: set exactly the location form you need
    /// (<see cref="AbedsSearchRequest.RegionId"/>, <see cref="AbedsSearchRequest.Geo"/> or
    /// <see cref="AbedsSearchRequest.Destination"/>) and leave <see cref="AbedsSearchRequest.PropertyIds"/> empty.
    /// </summary>
    /// <param name="request">The search request.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The priced, filtered, faceted result; every rate carries the <c>offer_id</c> to quote.</returns>
    /// <exception cref="ArgumentException">No location form is set, or property ids are.</exception>
    public Task<AbedsSearchResult> SearchByLocationAsync(AbedsSearchRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        if (request.PropertyIds is { Count: > 0 })
        {
            throw new ArgumentException("PropertyIds cannot be used in a location search; use SearchByPropertyAsync", nameof(request));
        }

        if (!HasLocation(request))
        {
            throw new ArgumentException("a location search requires RegionId, Geo or Destination", nameof(request));
        }

        return _transport.SearchByLocationAsync(request, cancellationToken);
    }

    /// <summary>
    /// Searches live availability for specific properties: set
    /// <see cref="AbedsSearchRequest.PropertyIds"/> and no location form.
    /// </summary>
    /// <param name="request">The search request.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The priced result; every rate carries the <c>offer_id</c> to quote.</returns>
    /// <exception cref="ArgumentException">No property id is set, or a location form is.</exception>
    public Task<AbedsSearchResult> SearchByPropertyAsync(AbedsSearchRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        if (request.PropertyIds is not { Count: > 0 })
        {
            throw new ArgumentException("a property search requires at least one PropertyIds entry", nameof(request));
        }

        if (HasLocation(request))
        {
            throw new ArgumentException("RegionId, Geo and Destination cannot be used in a property search; use SearchByLocationAsync", nameof(request));
        }

        return _transport.SearchByPropertyAsync(request, cancellationToken);
    }

    /// <summary>
    /// Runs a progressive search and yields its revisions as they are computed: the first supplier's hotels
    /// arrive as soon as it answers, later suppliers are folded in. Set a location form
    /// (<see cref="AbedsSearchRequest.RegionId"/>, <see cref="AbedsSearchRequest.Geo"/> or
    /// <see cref="AbedsSearchRequest.Destination"/>) or <see cref="AbedsSearchRequest.PropertyIds"/>, as for the
    /// unary searches.
    /// </summary>
    /// <remarks>
    /// <para>Fold the events with an <see cref="AbedsSearchStreamAccumulator"/>; never merge them yourself. A hotel's
    /// price and content can change between revisions. Every rate id seen in any revision stays quotable for 15
    /// minutes. The last event is the one with <see cref="AbedsSearchStreamEvent.Complete"/> set; a stream that throws
    /// failed.</para>
    /// <para>Over gRPC this is the server stream; over REST (or after a fallback before the first event) it is the
    /// Server-Sent Events stream of <c>POST /client/v1/search/by-location/stream</c> (<c>/by-property/stream</c>), the same
    /// events, so the same code works on either transport. A gRPC stream that
    /// already yielded an event is never restarted on REST: a later connection failure is thrown as
    /// <see cref="AbedsTransportUnavailableException"/>. <see cref="AbedsClientOptions.Timeout"/> bounds the whole stream.</para>
    /// </remarks>
    /// <param name="request">The search request.</param>
    /// <param name="cancellationToken">Cancels the search; the enumeration then ends with <see cref="OperationCanceledException"/>.</param>
    /// <returns>The revisions, oldest first.</returns>
    /// <exception cref="ArgumentException">Neither a location form nor property ids are set, or both are.</exception>
    public IAsyncEnumerable<AbedsSearchStreamEvent> SearchStreamAsync(AbedsSearchRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        var hasIds = request.PropertyIds is { Count: > 0 };
        if (hasIds && HasLocation(request))
        {
            throw new ArgumentException("PropertyIds cannot be combined with RegionId, Geo or Destination", nameof(request));
        }

        if (!hasIds && !HasLocation(request))
        {
            throw new ArgumentException("a search requires RegionId, Geo, Destination or PropertyIds", nameof(request));
        }

        return _transport.SearchStreamAsync(request, cancellationToken);
    }

    private static bool HasLocation(AbedsSearchRequest r) =>
        !string.IsNullOrWhiteSpace(r.RegionId) || !string.IsNullOrWhiteSpace(r.Destination) || r.Geo is not null;
}

/// <summary>Booking lifecycle.</summary>
public sealed class BookingsClient
{
    private readonly IAbedsTransport _transport;

    internal BookingsClient(IAbedsTransport transport) => _transport = transport;

    /// <summary>Prebooks a rate (a 15-minute price and availability check) before booking it.</summary>
    /// <param name="request">The quote request.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The prebook.</returns>
    public Task<AbedsQuote> QuoteAsync(AbedsQuoteRequest request, CancellationToken cancellationToken = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        if (string.IsNullOrWhiteSpace(request.RateId))
        {
            throw new ArgumentException("RateId is required: pass the rate id a search returned", nameof(request));
        }

        return _transport.QuoteAsync(request, cancellationToken);
    }

    /// <summary>Prebooks the rate a search returned. This is all a quote needs.</summary>
    /// <param name="rateId">The <see cref="AbedsRatePlan.RateId"/> from a search (valid 15 minutes).</param>
    /// <param name="currency">Display currency for <see cref="AbedsQuote.DisplayTotalRate"/>; <c>null</c> = account default.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The prebook.</returns>
    public Task<AbedsQuote> QuoteAsync(string rateId, string? currency = null, CancellationToken cancellationToken = default) =>
        QuoteAsync(new AbedsQuoteRequest { RateId = rateId, Currency = currency }, cancellationToken);

    /// <summary>Creates a booking.</summary>
    /// <param name="request">The booking request.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The created booking.</returns>
    public Task<AbedsCreateBookingResult> CreateAsync(AbedsCreateBookingRequest request, CancellationToken cancellationToken = default) =>
        _transport.CreateBookingAsync(request, cancellationToken);

    /// <summary>Lists bookings.</summary>
    /// <param name="query">Filters and paging.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>A page of bookings.</returns>
    public Task<AbedsBookingPage> ListAsync(AbedsBookingQuery? query = null, CancellationToken cancellationToken = default) =>
        _transport.ListBookingsAsync(query ?? new AbedsBookingQuery(), cancellationToken);

    /// <summary>Retrieves one booking.</summary>
    /// <param name="itineraryId">Supplier itinerary id.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The booking.</returns>
    public Task<AbedsBooking> GetAsync(string itineraryId, CancellationToken cancellationToken = default) =>
        _transport.GetBookingAsync(itineraryId, cancellationToken);

    /// <summary>Patches guest details / special instructions.</summary>
    /// <param name="request">The patch.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The booking after the patch.</returns>
    public Task<AbedsUpdateBookingResult> UpdateAsync(AbedsUpdateBookingRequest request, CancellationToken cancellationToken = default) =>
        _transport.UpdateBookingAsync(request, cancellationToken);

    /// <summary>Cancels a booking; calling it twice is a success.</summary>
    /// <param name="itineraryId">Supplier itinerary id.</param>
    /// <param name="reason">Optional free-text reason.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The cancellation outcome.</returns>
    public Task<AbedsCancelBookingResult> CancelAsync(string itineraryId, string? reason = null, CancellationToken cancellationToken = default) =>
        _transport.CancelBookingAsync(itineraryId, reason, cancellationToken);

    /// <summary>Quotes what cancelling now would cost.</summary>
    /// <param name="itineraryId">Supplier itinerary id.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The penalty quote.</returns>
    public Task<AbedsCancelPenalties> GetCancelPenaltiesAsync(string itineraryId, CancellationToken cancellationToken = default) =>
        _transport.GetCancelPenaltiesAsync(itineraryId, cancellationToken);

    /// <summary>
    /// Cancels only some rooms of a multi-room booking and keeps the rest (suppliers that support it).
    /// </summary>
    /// <param name="itineraryId">Supplier itinerary id.</param>
    /// <param name="reason">Optional free-text reason.</param>
    /// <param name="roomIndexes">0-based indexes of the rooms to cancel; null or empty cancels the whole booking.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The cancellation outcome, with the per-room fields.</returns>
    public Task<AbedsCancelBookingResult> CancelAsync(string itineraryId, string? reason, IReadOnlyList<int> roomIndexes, CancellationToken cancellationToken = default) =>
        _transport.CancelBookingAsync(itineraryId, reason, roomIndexes, cancellationToken);

    /// <summary>Quotes what cancelling only some rooms of a multi-room booking would cost.</summary>
    /// <param name="itineraryId">Supplier itinerary id.</param>
    /// <param name="roomIndexes">0-based indexes of the rooms to quote; null or empty quotes the whole booking.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The penalty quote, with the per-room fields.</returns>
    public Task<AbedsCancelPenalties> GetCancelPenaltiesAsync(string itineraryId, IReadOnlyList<int> roomIndexes, CancellationToken cancellationToken = default) =>
        _transport.GetCancelPenaltiesAsync(itineraryId, roomIndexes, cancellationToken);

    /// <summary>
    /// Lists the operational notes the property published for one itinerary (check-in
    /// instructions, parking info, key codes). For the inbound webhook journal use
    /// <see cref="WebhooksClient.ListNotificationsAsync"/> instead.
    /// </summary>
    /// <param name="itineraryId">Supplier itinerary id.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The notes; the endpoint is not paged.</returns>
    public Task<AbedsBookingNotificationList> GetNotificationsAsync(string itineraryId, CancellationToken cancellationToken = default) =>
        _transport.GetBookingNotificationsAsync(itineraryId, cancellationToken);
}

/// <summary>Hotel Messaging Center.</summary>
public sealed class MessagingClient
{
    private readonly IAbedsTransport _transport;

    internal MessagingClient(IAbedsTransport transport) => _transport = transport;

    /// <summary>Reads an itinerary message thread, oldest first.</summary>
    /// <param name="itineraryId">Supplier itinerary id.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The thread.</returns>
    public Task<AbedsMessageList> ListMessagesAsync(string itineraryId, CancellationToken cancellationToken = default) =>
        _transport.ListMessagesAsync(itineraryId, cancellationToken);

    /// <summary>Posts a guest message to the property.</summary>
    /// <param name="request">The message.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>The stored message plus the property auto-reply.</returns>
    public Task<AbedsSendMessageResult> SendMessageAsync(AbedsSendMessageRequest request, CancellationToken cancellationToken = default) =>
        _transport.SendMessageAsync(request, cancellationToken);
}

/// <summary>The received webhook journal.</summary>
public sealed class WebhooksClient
{
    private readonly IAbedsTransport _transport;

    internal WebhooksClient(IAbedsTransport transport) => _transport = transport;

    /// <summary>Lists received push notifications.</summary>
    /// <param name="query">Filters and paging.</param>
    /// <param name="cancellationToken">Cancellation token.</param>
    /// <returns>A page of notifications.</returns>
    public Task<AbedsNotificationPage> ListNotificationsAsync(AbedsNotificationQuery? query = null, CancellationToken cancellationToken = default) =>
        _transport.ListNotificationsAsync(query ?? new AbedsNotificationQuery(), cancellationToken);
}
