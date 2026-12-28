namespace ArabiaBeds.Sdk.Models;

/// <summary>The list projection of a property.</summary>
public class AbedsPropertySummary
{
    /// <summary>Property id.</summary>
    public string PropertyId { get; set; } = "";

    /// <summary>Property name.</summary>
    public string Name { get; set; } = "";

    /// <summary>Supplier category id.</summary>
    public string CategoryId { get; set; } = "";

    /// <summary>Supplier category name, e.g. "Hotel".</summary>
    public string CategoryName { get; set; } = "";

    /// <summary>Street address line.</summary>
    public string Address { get; set; } = "";

    /// <summary>City name.</summary>
    public string City { get; set; } = "";

    /// <summary>State / province / region name.</summary>
    public string StateProvince { get; set; } = "";

    /// <summary>Postal code.</summary>
    public string PostalCode { get; set; } = "";

    /// <summary>ISO 3166-1 alpha-2 country code, uppercase.</summary>
    public string CountryCode { get; set; } = "";

    /// <summary>WGS84 latitude in decimal degrees; <c>null</c> when unknown.</summary>
    public double? Latitude { get; set; }

    /// <summary>WGS84 longitude in decimal degrees; <c>null</c> when unknown.</summary>
    public double? Longitude { get; set; }

    /// <summary>Star rating, 0-5, halves allowed.</summary>
    public double StarRating { get; set; }

    /// <summary>Absolute URL of the primary image; empty when the property has none.</summary>
    public string HeroImage { get; set; } = "";

    /// <summary>Property phone number.</summary>
    public string Phone { get; set; } = "";

    /// <summary>Earliest check-in local time.</summary>
    public string CheckinBegin { get; set; } = "";

    /// <summary>Latest check-in local time.</summary>
    public string CheckinEnd { get; set; } = "";

    /// <summary>Check-out local time.</summary>
    public string CheckoutTime { get; set; } = "";

    /// <summary>Hotel chain name; empty for independents.</summary>
    public string ChainName { get; set; } = "";

    /// <summary>Hotel brand name; empty for independents.</summary>
    public string BrandName { get; set; } = "";
}

/// <summary>Room content record.</summary>
public sealed class AbedsRoomDetail
{
    /// <summary>Room id.</summary>
    public string RoomId { get; set; } = "";

    /// <summary>Room name as supplied.</summary>
    public string Name { get; set; } = "";

    /// <summary>Long-form room description.</summary>
    public string Overview { get; set; } = "";

    /// <summary>Bed-group description as supplied by the property.</summary>
    public string BedGroup { get; set; } = "";

    /// <summary>Normalized bed summary, e.g. "1 King Bed".</summary>
    public string BedSummary { get; set; } = "";

    /// <summary>Maximum total guests.</summary>
    public int MaxOccupancy { get; set; }

    /// <summary>Maximum adults.</summary>
    public int MaxAdults { get; set; }

    /// <summary>Maximum children.</summary>
    public int MaxChildren { get; set; }

    /// <summary>Room area in square metres; 0 when unknown.</summary>
    public double AreaSqM { get; set; }

    /// <summary>Room area in square feet; 0 when unknown.</summary>
    public double AreaSqFt { get; set; }

    /// <summary>Derived room category, e.g. "Suite".</summary>
    public string RoomCategory { get; set; } = "";

    /// <summary>Derived view type, e.g. "Sea View".</summary>
    public string ViewType { get; set; } = "";

    /// <summary>Derived bathroom type.</summary>
    public string BathroomType { get; set; } = "";

    /// <summary>Room-level amenities.</summary>
    public List<AbedsAmenity> Amenities { get; set; } = new();

    /// <summary>Derived room tags.</summary>
    public List<string> Tags { get; set; } = new();

    /// <summary>Room images.</summary>
    public List<AbedsImage> Images { get; set; } = new();
}

/// <summary>Full property content record.</summary>
public sealed class AbedsPropertyDetail : AbedsPropertySummary
{
    /// <summary>Every known image, hero first.</summary>
    public List<AbedsImage> Images { get; set; } = new();

    /// <summary>Property-level amenities.</summary>
    public List<AbedsAmenity> Amenities { get; set; } = new();

    /// <summary>Marketing themes, e.g. "Beachfront".</summary>
    public List<string> Themes { get; set; } = new();

    /// <summary>Derived property tags, e.g. "Top Rated".</summary>
    public List<string> PropertyTags { get; set; } = new();

    /// <summary>Room content, ordered by room id.</summary>
    public List<AbedsRoomDetail> Rooms { get; set; } = new();

    /// <summary>
    /// Check-in instructions as plain text. An Expedia property: what Expedia sent, newline-separated,
    /// empty when it states none. Any other supplier's property: a generated generic sentence (known
    /// leftover); the supplier-stated text is always <see cref="Checkin"/>.Instructions.
    /// </summary>
    public string CheckinInstructions { get; set; } = "";

    /// <summary>
    /// Policy information keyed by policy name. Values are JSON as the property states them — usually a
    /// string or an array of strings; read them with <see cref="System.Text.Json.JsonElement"/>.
    /// </summary>
    public Dictionary<string, System.Text.Json.JsonElement> Policies { get; set; } = new();

    /// <summary>
    /// Fee information keyed by fee group (e.g. <c>mandatory</c>, <c>optional</c>). Values are JSON —
    /// usually an array of strings, sometimes a string.
    /// </summary>
    public Dictionary<string, System.Text.Json.JsonElement> Fees { get; set; } = new();

    /// <summary>Languages spoken at the property.</summary>
    public List<string> SpokenLanguages { get; set; } = new();

    /// <summary>Server-side handling time in milliseconds.</summary>
    public long ExecutionTimeMs { get; set; }

    /// <summary>The supplier's own check-in terms.</summary>
    public AbedsCheckinTerms Checkin { get; set; } = new();

    /// <summary>The supplier's own check-out terms.</summary>
    public AbedsCheckoutTerms Checkout { get; set; } = new();
}

/// <summary>The supplier's own check-in terms for one property.</summary>
public sealed class AbedsCheckinTerms
{
    /// <summary>Earliest check-in local time, as supplied.</summary>
    public string BeginTime { get; set; } = "";

    /// <summary>Latest check-in local time, as supplied.</summary>
    public string EndTime { get; set; } = "";

    /// <summary>Minimum check-in age in years; <c>null</c> when the supplier states none.</summary>
    public int? MinAge { get; set; }

    /// <summary>Check-in instructions, one plain-text item per entry.</summary>
    public List<string> Instructions { get; set; } = new();

    /// <summary>Special check-in instructions, one plain-text item per entry; separate from <see cref="Instructions"/>.</summary>
    public List<string> SpecialInstructions { get; set; } = new();
}

/// <summary>The supplier's own check-out terms for one property.</summary>
public sealed class AbedsCheckoutTerms
{
    /// <summary>Check-out local time, as supplied.</summary>
    public string Time { get; set; } = "";

    /// <summary>Check-out instructions, one plain-text item per entry.</summary>
    public List<string> Instructions { get; set; } = new();
}

/// <summary>A page of <see cref="AbedsPropertySummary"/> results.</summary>
public sealed class AbedsPropertyPage
{
    /// <summary>Total rows matching the filters, ignoring paging.</summary>
    public int Total { get; set; }

    /// <summary>Number of rows in <see cref="Properties"/>.</summary>
    public int Returned { get; set; }

    /// <summary>Effective page size after server-side defaulting and clamping.</summary>
    public int Limit { get; set; }

    /// <summary>Effective row offset.</summary>
    public int Offset { get; set; }

    /// <summary>
    /// Pass as <see cref="AbedsPropertyQuery.Cursor"/> to fetch the next page; <c>null</c> on the last page
    /// (REST transport only).
    /// </summary>
    public string? NextCursor { get; set; }

    /// <summary>The page of results.</summary>
    public List<AbedsPropertySummary> Properties { get; set; } = new();
}

/// <summary>The rooms of one property.</summary>
public sealed class AbedsRoomList
{
    /// <summary>The property the rooms belong to.</summary>
    public string PropertyId { get; set; } = "";

    /// <summary>Number of rooms known for the property.</summary>
    public int Total { get; set; }

    /// <summary>Number of rooms in <see cref="Rooms"/>.</summary>
    public int Returned { get; set; }

    /// <summary>The rooms, ordered by room id.</summary>
    public List<AbedsRoomDetail> Rooms { get; set; } = new();
}

/// <summary>Catalogue counters of <c>GET /client/v1/stats</c>.</summary>
public sealed class AbedsStats
{
    /// <summary>Number of properties in the catalogue.</summary>
    public long TotalProperties { get; set; }

    /// <summary>Number of rooms in the catalogue.</summary>
    public long TotalRooms { get; set; }

    /// <summary>Number of room tag records.</summary>
    public long TotalRoomTags { get; set; }

    /// <summary>Number of regions.</summary>
    public long TotalRegions { get; set; }

    /// <summary>Reserved; always 0.</summary>
    public long TotalHotelMappings { get; set; }

    /// <summary>Number of bookings.</summary>
    public long TotalBookings { get; set; }
}
