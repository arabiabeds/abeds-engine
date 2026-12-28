namespace ArabiaBeds.Sdk.Models;

/// <summary>A circular geographic constraint; all three members are required.</summary>
public sealed class AbedsGeoPoint
{
    /// <summary>Centre latitude in decimal degrees.</summary>
    public double Latitude { get; set; }

    /// <summary>Centre longitude in decimal degrees.</summary>
    public double Longitude { get; set; }

    /// <summary>Search radius in kilometres, 1-200.</summary>
    public double RadiusKm { get; set; }
}

/// <summary>Post-pricing search filters. Lists use AND semantics unless stated otherwise.</summary>
public sealed class AbedsSearchFilters
{
    /// <summary>Minimum nightly rate, inclusive.</summary>
    public double? PriceMin { get; set; }

    /// <summary>Maximum nightly rate, inclusive.</summary>
    public double? PriceMax { get; set; }

    /// <summary>Minimum star rating, inclusive.</summary>
    public double? StarMin { get; set; }

    /// <summary>Maximum star rating, inclusive.</summary>
    public double? StarMax { get; set; }

    /// <summary>Required supplier categories.</summary>
    public List<string>? Category { get; set; }

    /// <summary>Required property amenities.</summary>
    public List<string>? Amenities { get; set; }

    /// <summary>Required marketing themes.</summary>
    public List<string>? Themes { get; set; }

    /// <summary>Required property tags.</summary>
    public List<string>? Tags { get; set; }

    /// <summary>Required room tags.</summary>
    public List<string>? RoomTags { get; set; }

    /// <summary>When true, only rates whose <see cref="AbedsRatePlan.Refundable"/> flag is set are returned.</summary>
    public bool? RefundableOnly { get; set; }

    /// <summary>
    /// Only rates whose <see cref="AbedsRatePlan.BoardType"/> is one of these:
    /// <c>RO</c>, <c>BB</c>, <c>HB</c>, <c>FB</c>, <c>AI</c> (OR within the list). An unknown value is
    /// rejected with <c>invalid_request</c> on <c>filters.board_types</c>.
    /// </summary>
    public List<string>? BoardTypes { get; set; }

    /// <summary>
    /// Only rates whose <see cref="AbedsRatePlan.Refundability"/> is one of these:
    /// <c>refundable</c>, <c>non_refundable</c>, <c>partially_refundable</c> (OR within the list).
    /// </summary>
    public List<string>? Refundability { get; set; }

    /// <summary>ISO 3166-1 alpha-2 country code filter.</summary>
    public string? CountryCode { get; set; }

    /// <summary>Exact (case-insensitive) city filter.</summary>
    public string? City { get; set; }

    /// <summary>Case-insensitive substring match on the property name.</summary>
    public string? NameContains { get; set; }

    /// <summary>When true, only rates including breakfast (board BB, HB, FB or AI) are returned.</summary>
    public bool? BreakfastIncluded { get; set; }
}

/// <summary>
/// An availability search request, used by both search endpoints.
/// </summary>
/// <remarks>
/// <para><see cref="Clients.SearchClient.SearchByLocationAsync"/> needs exactly one location form —
/// <see cref="Geo"/>, <see cref="RegionId"/> or <see cref="Destination"/> (precedence in that order) —
/// and no <see cref="PropertyIds"/>.</para>
/// <para><see cref="Clients.SearchClient.SearchByPropertyAsync"/> needs <see cref="PropertyIds"/> and no
/// location form.</para>
/// </remarks>
public sealed class AbedsSearchRequest
{
    /// <summary>Check-in date, <c>YYYY-MM-DD</c>; today (UTC) or later.</summary>
    public string Checkin { get; set; } = "";

    /// <summary>Check-out date, <c>YYYY-MM-DD</c>; max 30 nights after check-in.</summary>
    public string Checkout { get; set; } = "";

    /// <summary>Adults per room.</summary>
    public int Occupancy { get; set; } = 2;

    /// <summary>
    /// Optional ages of the children in every room, beside the <see cref="Occupancy"/> adults: each
    /// 0-17, at most 6. Leave <c>null</c> (or empty) for adults only. Out of range is
    /// <c>invalid_request</c> on <c>children_ages</c>.
    /// </summary>
    public List<int>? ChildrenAges { get; set; }

    /// <summary>Number of rooms; 0 is treated as 1.</summary>
    public int Rooms { get; set; } = 1;

    /// <summary>
    /// 3-letter uppercase currency code every price in the response is converted into. Leave it
    /// <c>null</c> to get your account's default currency.
    /// </summary>
    public string? Currency { get; set; }

    /// <summary>Free-text destination: region name, city or property name (location search only).</summary>
    public string? Destination { get; set; }

    /// <summary>Region id from the geography endpoints, e.g. <c>6053839</c> for Dubai (location search only).</summary>
    public string? RegionId { get; set; }

    /// <summary>Property ids, canonical <c>H##########</c> ids as search returns them (property search only).</summary>
    public List<string>? PropertyIds { get; set; }

    /// <summary>Radius search around a point (location search only).</summary>
    public AbedsGeoPoint? Geo { get; set; }

    /// <summary>Post-pricing filters.</summary>
    public AbedsSearchFilters? Filters { get; set; }

    /// <summary>
    /// Sort order: <c>recommended</c> (default), <c>price_asc</c>, <c>price_desc</c>,
    /// <c>star_desc</c>, <c>star_asc</c>, <c>name_asc</c>, <c>name_desc</c>,
    /// <c>distance_asc</c>, <c>rating_desc</c>.
    /// </summary>
    public string? Sort { get; set; }

    /// <summary>Page size; 0 means the server default of 100, values above 250 are clamped.</summary>
    public int Limit { get; set; }

    /// <summary>Zero-based row offset.</summary>
    public int Offset { get; set; }
}

/// <summary>How the server interpreted the destination.</summary>
public sealed class AbedsResolvedDestination
{
    /// <summary>One of "region", "geo", "property_ids", "text".</summary>
    public string Kind { get; set; } = "";

    /// <summary>Display label of the resolved destination.</summary>
    public string Label { get; set; } = "";

    /// <summary>Region id when the destination resolved to a region.</summary>
    public string RegionId { get; set; } = "";
}

/// <summary>One facet bucket.</summary>
public sealed class AbedsFacetValue
{
    /// <summary>The facet value.</summary>
    public string Value { get; set; } = "";

    /// <summary>How many candidates carry the value.</summary>
    public long Count { get; set; }
}

/// <summary>Inclusive numeric range of a facet.</summary>
public sealed class AbedsFacetRange
{
    /// <summary>Lowest value in the candidate set.</summary>
    public double Min { get; set; }

    /// <summary>Highest value in the candidate set.</summary>
    public double Max { get; set; }
}

/// <summary>Facet counts over the unfiltered candidate set.</summary>
public sealed class AbedsFacets
{
    /// <summary>Available property amenities with counts.</summary>
    public List<AbedsFacetValue> Amenities { get; set; } = new();

    /// <summary>Available marketing themes with counts.</summary>
    public List<AbedsFacetValue> Themes { get; set; } = new();

    /// <summary>Available property tags with counts.</summary>
    public List<AbedsFacetValue> Tags { get; set; } = new();

    /// <summary>Available supplier categories with counts.</summary>
    public List<AbedsFacetValue> Categories { get; set; } = new();

    /// <summary>Available room tags with counts.</summary>
    public List<AbedsFacetValue> RoomTags { get; set; } = new();

    /// <summary>Properties offering at least one rate on each board type.</summary>
    public List<AbedsFacetValue> BoardTypes { get; set; } = new();

    /// <summary>Properties offering at least one rate with each refundability value.</summary>
    public List<AbedsFacetValue> Refundability { get; set; } = new();

    /// <summary>Nightly-rate range of the candidate set.</summary>
    public AbedsFacetRange Price { get; set; } = new();

    /// <summary>Star-rating range of the candidate set.</summary>
    public AbedsFacetRange Star { get; set; } = new();
}

/// <summary>
/// How large the bounded candidate pool was for a search.
/// </summary>
/// <remarks>
/// The service pulls at most <see cref="Cap"/> properties for the resolved destination and then
/// filters, facets and sorts within that pool, so <see cref="AbedsSearchResult.TotalMatched"/> is a
/// within-pool count and not a global total. When <see cref="Truncated"/> is true, more properties
/// match the destination than were examined — narrow the destination or add filters instead of
/// assuming the result is complete.
/// </remarks>
public sealed class AbedsCandidateSet
{
    /// <summary>How many properties were actually pulled and priced.</summary>
    public int Examined { get; set; }

    /// <summary>The pool ceiling for this request.</summary>
    public int Cap { get; set; }

    /// <summary>True when more properties match the destination than were examined.</summary>
    public bool Truncated { get; set; }
}

/// <summary>One cancellation window of a rate.</summary>
/// <remarks>
/// Cancelling between <see cref="Start"/> and <see cref="End"/> costs <see cref="Amount"/> (in
/// <see cref="Currency"/>), <see cref="Percent"/> of the stay, or <see cref="Nights"/> nights' worth of
/// the rate — whichever the window states; the others are 0.
/// </remarks>
public sealed class AbedsCancelPenalty
{
    /// <summary>Window start, RFC3339.</summary>
    public string Start { get; set; } = "";

    /// <summary>Window end, RFC3339; empty for an open-ended window.</summary>
    public string End { get; set; } = "";

    /// <summary>Fixed penalty amount.</summary>
    public double Amount { get; set; }

    /// <summary>Penalty as a percentage of the stay.</summary>
    public double Percent { get; set; }

    /// <summary>Penalty as a number of nights.</summary>
    public int Nights { get; set; }

    /// <summary>Currency of <see cref="Amount"/>.</summary>
    public string Currency { get; set; } = "";
}

/// <summary>One tax or fee a supplier states on a rate.</summary>
/// <remarks>
/// An <see cref="Included"/> line is part of the rate's total; any other line is payable at the
/// property on top of it. <see cref="Name"/> is the supplier's own identifier of the line (Expedia
/// Rapid's type, e.g. <c>mandatory_tax</c>; HyperGuest's free text).
/// </remarks>
public sealed class AbedsTaxLine
{
    /// <summary><c>tax</c> or <c>fee</c>.</summary>
    public string Kind { get; set; } = "";

    /// <summary>The supplier's own identifier of the line.</summary>
    public string Name { get; set; } = "";

    /// <summary>The supplier's own description; may be empty.</summary>
    public string Description { get; set; } = "";

    /// <summary>Amount, in <see cref="Currency"/> (the request currency when it could be converted).</summary>
    public double Amount { get; set; }

    /// <summary>Currency of <see cref="Amount"/>.</summary>
    public string Currency { get; set; } = "";

    /// <summary>True when the line is part of the rate's total.</summary>
    public bool Included { get; set; }

    /// <summary>
    /// A line payable at the property restated in the property's own currency, when the supplier
    /// states it; never converted. 0 otherwise.
    /// </summary>
    public double LocalAmount { get; set; }

    /// <summary>Currency of <see cref="LocalAmount"/>; empty when the supplier states none.</summary>
    public string LocalCurrency { get; set; } = "";

    /// <summary>
    /// ArabiaBeds' tax type the supplier's <see cref="Name"/> is mapped to (e.g. "local_tax",
    /// "taxes_and_fees"). An open vocabulary: ignore a value you do not know. Empty when the
    /// name is not mapped.
    /// </summary>
    public string Type { get; set; } = "";

    /// <summary>
    /// The type's category: "tax", "service_fee", "property_fee", "resort_fee" or "other"
    /// ("other" for an unmapped name; empty from a server that predates it).
    /// </summary>
    public string Category { get; set; } = "";
}

/// <summary>A link to a supplier's terms document that applies to a rate.</summary>
/// <remarks>Show <see cref="Label"/> as given (the supplier's own wording) and open <see cref="Url"/>.</remarks>
public sealed class AbedsTermsLink
{
    /// <summary>
    /// <c>supplier_terms</c> (the guest's terms and conditions) or <c>agent_terms</c> (the agent's
    /// terms, B2B). An open vocabulary: ignore a value you do not know.
    /// </summary>
    public string Type { get; set; } = "";

    /// <summary>The supplier's own wording of the link text.</summary>
    public string Label { get; set; } = "";

    /// <summary>The document's URL.</summary>
    public string Url { get; set; } = "";
}

/// <summary>A bookable rate on a room.</summary>
public sealed class AbedsRatePlan
{
    /// <summary>
    /// Opaque rate id (32 lowercase hex). Pass it to <see cref="Clients.BookingsClient.QuoteAsync(string, string?, CancellationToken)"/>;
    /// it is bound to your credential and can be quoted for 15 minutes after the search.
    /// </summary>
    public string RateId { get; set; } = "";

    /// <summary>Display name of the rate plan.</summary>
    public string Name { get; set; } = "";

    /// <summary>
    /// True when the rate is refundable (fully or partially). Non-refundable rates can be quoted and
    /// booked too; see <see cref="Refundability"/> for the three-way value.
    /// </summary>
    public bool Refundable { get; set; }

    /// <summary><c>refundable</c>, <c>non_refundable</c> or <c>partially_refundable</c>.</summary>
    public string Refundability { get; set; } = "";

    /// <summary>Human readable cancellation policy.</summary>
    public string CancellationPolicy { get; set; } = "";

    /// <summary>Start of the first cancellation window that costs anything, RFC3339; empty when unknown at search time.</summary>
    public string CancelDeadline { get; set; } = "";

    /// <summary>The cancellation windows, when known at search time.</summary>
    public List<AbedsCancelPenalty> CancelPenalties { get; set; } = new();

    /// <summary>Price per night: <see cref="TotalRate"/> divided by the number of nights.</summary>
    public double NightlyRate { get; set; }

    /// <summary>The all-in amount charged for the stay, taxes included.</summary>
    public double TotalRate { get; set; }

    /// <summary>3-letter uppercase currency code (the request currency).</summary>
    public string Currency { get; set; } = "";

    /// <summary>
    /// The sum of <see cref="TaxLines"/>; 0 when the supplier does not itemise its taxes (they are then
    /// included in <see cref="TotalRate"/>).
    /// </summary>
    public double TaxesAndFees { get; set; }

    /// <summary>
    /// <see cref="TotalRate"/> plus <see cref="DueAtProperty"/>: what the stay costs in all. Equal to
    /// <see cref="TotalRate"/> when nothing is payable at the property.
    /// </summary>
    public double TotalWithTaxes { get; set; }

    /// <summary>The supplier's itemised taxes and fees, when it states them; empty otherwise.</summary>
    public List<AbedsTaxLine> TaxLines { get; set; } = new();

    /// <summary>The part of the taxes and fees not included in <see cref="TotalRate"/>, payable at the property.</summary>
    public double DueAtProperty { get; set; }

    /// <summary>True when breakfast is part of the rate.</summary>
    public bool IncludesBreakfast { get; set; }

    /// <summary>True when wifi is part of the rate.</summary>
    public bool IncludesWifi { get; set; }

    /// <summary>
    /// Normalised board: <c>RO</c> room only, <c>BB</c> breakfast, <c>HB</c> half board, <c>FB</c> full
    /// board, <c>AI</c> all inclusive; empty when it could not be classified (see <see cref="BoardName"/>).
    /// </summary>
    public string BoardType { get; set; } = "";

    /// <summary>The board as worded by the property, e.g. "Bed &amp; Breakfast".</summary>
    public string BoardName { get; set; } = "";

    /// <summary>Payment model, e.g. "PAY_LATER"; may be empty.</summary>
    public string PaymentType { get; set; } = "";

    /// <summary><c>instant</c> (the booking confirms immediately) or <c>on_request</c> (it stays PENDING until the hotel confirms); may be empty.</summary>
    public string Confirmation { get; set; } = "";

    /// <summary>
    /// The wording of the rate's default bed option (the first of <see cref="BedOptions"/>), the supplier's
    /// own; empty for a rate without bed options. Not the room's catalogue <see cref="AbedsRoomAvailability.BedSummary"/>.
    /// </summary>
    public string BedType { get; set; } = "";

    /// <summary>
    /// The bed options of this rate, the default first (its <see cref="AbedsBedOption.RateId"/> is this
    /// rate's own); empty for a rate without bed options. Quoting another option's rate id prices that bed.
    /// </summary>
    public List<AbedsBedOption> BedOptions { get; set; } = new();
}

/// <summary>One bed choice of a rate (Expedia's bed group), at the same price and terms as the rate.</summary>
/// <remarks>Choosing a bed is a request to the property, not a guarantee.</remarks>
public sealed class AbedsBedOption
{
    /// <summary>The rate id that quotes the rate with this bed; the first option's is the rate's own.</summary>
    public string RateId { get; set; } = "";

    /// <summary>The supplier's own wording, e.g. "1 King Bed and 1 Twin Sofa Bed".</summary>
    public string Description { get; set; } = "";
}

/// <summary>A room with its rates for the searched dates.</summary>
public sealed class AbedsRoomAvailability
{
    /// <summary>Room id; pass it to quote.</summary>
    public string RoomId { get; set; } = "";

    /// <summary>Room name as supplied.</summary>
    public string Name { get; set; } = "";

    /// <summary>Normalized bed summary.</summary>
    public string BedSummary { get; set; } = "";

    /// <summary>Maximum total guests.</summary>
    public int MaxOccupancy { get; set; }

    /// <summary>Derived room category.</summary>
    public string RoomCategory { get; set; } = "";

    /// <summary>Room images.</summary>
    public List<AbedsImage> Images { get; set; } = new();

    /// <summary>Room amenities.</summary>
    public List<AbedsAmenity> Amenities { get; set; } = new();

    /// <summary>Room tags.</summary>
    public List<string> Tags { get; set; } = new();

    /// <summary>The bookable rates of the room.</summary>
    public List<AbedsRatePlan> Rates { get; set; } = new();
}

/// <summary>A priced property in the search result.</summary>
public sealed class AbedsPropertyAvailability
{
    /// <summary>Canonical property id, <c>H##########</c>; accepted everywhere a property id is.</summary>
    public string PropertyId { get; set; } = "";

    /// <summary>Property name.</summary>
    public string Name { get; set; } = "";

    /// <summary>City name.</summary>
    public string City { get; set; } = "";

    /// <summary>ISO 3166-1 alpha-2 country code.</summary>
    public string CountryCode { get; set; } = "";

    /// <summary>Street address line.</summary>
    public string Address { get; set; } = "";

    /// <summary>Star rating, 0-5, halves allowed.</summary>
    public double StarRating { get; set; }

    /// <summary>Supplier category name.</summary>
    public string CategoryName { get; set; } = "";

    /// <summary>Primary image URL.</summary>
    public string ImageUrl { get; set; } = "";

    /// <summary>Up to 6 images.</summary>
    public List<AbedsImage> Images { get; set; } = new();

    /// <summary>WGS84 latitude; <c>null</c> when unknown.</summary>
    public double? Latitude { get; set; }

    /// <summary>WGS84 longitude; <c>null</c> when unknown.</summary>
    public double? Longitude { get; set; }

    /// <summary>Haversine distance from the geo centre in km; <c>null</c> for non-geo searches.</summary>
    public double? DistanceKm { get; set; }

    /// <summary>Cheapest nightly rate of the property.</summary>
    public double MinRatePerNight { get; set; }

    /// <summary>Total for the whole stay of the cheapest rate.</summary>
    public double TotalAmount { get; set; }

    /// <summary>3-letter uppercase currency code.</summary>
    public string Currency { get; set; } = "";

    /// <summary>True when at least one refundable rate is offered.</summary>
    public bool Refundable { get; set; }

    /// <summary>Property amenities.</summary>
    public List<AbedsAmenity> Amenities { get; set; } = new();

    /// <summary>Marketing themes.</summary>
    public List<string> Themes { get; set; } = new();

    /// <summary>Property tags.</summary>
    public List<string> PropertyTags { get; set; } = new();

    /// <summary>Union of the room tags of the returned rooms.</summary>
    public List<string> RoomTags { get; set; } = new();

    /// <summary>Rooms with their rates.</summary>
    public List<AbedsRoomAvailability> Rooms { get; set; } = new();
}

/// <summary>An availability search result.</summary>
public sealed class AbedsSearchResult
{
    /// <summary>Always "SUCCESS" on a successful call.</summary>
    public string Status { get; set; } = "";

    /// <summary>Server-side handling time in milliseconds.</summary>
    public long ExecutionTimeMs { get; set; }

    /// <summary>Resolved check-in date.</summary>
    public string CheckinDate { get; set; } = "";

    /// <summary>Resolved check-out date.</summary>
    public string CheckoutDate { get; set; } = "";

    /// <summary>Number of nights.</summary>
    public int Nights { get; set; }

    /// <summary>Currency of every amount in this result.</summary>
    public string Currency { get; set; } = "";

    /// <summary>Requested occupancy.</summary>
    public int Occupancy { get; set; }

    /// <summary>Properties matching after filtering, ignoring paging.</summary>
    public int TotalMatched { get; set; }

    /// <summary>Number of properties in <see cref="Properties"/>.</summary>
    public int Returned { get; set; }

    /// <summary>Effective page size.</summary>
    public int Limit { get; set; }

    /// <summary>Effective row offset.</summary>
    public int Offset { get; set; }

    /// <summary>Effective sort order.</summary>
    public string Sort { get; set; } = "";

    /// <summary>How the destination was interpreted.</summary>
    public AbedsResolvedDestination ResolvedDestination { get; set; } = new();

    /// <summary>Facet counts over the unfiltered candidate set.</summary>
    public AbedsFacets Facets { get; set; } = new();

    /// <summary>
    /// How large the bounded candidate pool was. Always present; check
    /// <see cref="AbedsCandidateSet.Truncated"/> before treating
    /// <see cref="TotalMatched"/> as a complete count.
    /// </summary>
    public AbedsCandidateSet CandidateSet { get; set; } = new();

    /// <summary>The page of priced properties.</summary>
    public List<AbedsPropertyAvailability> Properties { get; set; } = new();
}
