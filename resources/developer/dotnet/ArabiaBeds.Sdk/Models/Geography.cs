namespace ArabiaBeds.Sdk.Models;

/// <summary>A geographic region: country, city, neighbourhood, airport, point of interest, ...</summary>
public class AbedsRegion
{
    /// <summary>Region id; pass it as <see cref="AbedsSearchRequest.RegionId"/>.</summary>
    public string RegionId { get; set; } = "";

    /// <summary>Region type, e.g. "city", "country", "airport".</summary>
    public string Type { get; set; } = "";

    /// <summary>Short name, e.g. "Dubai".</summary>
    public string Name { get; set; } = "";

    /// <summary>Fully qualified name, e.g. "Dubai, United Arab Emirates".</summary>
    public string NameFull { get; set; } = "";

    /// <summary>ISO 3166-1 alpha-2 country code, uppercase.</summary>
    public string CountryCode { get; set; } = "";

    /// <summary>ISO 3166-2 subdivision code; may be empty.</summary>
    public string CountrySubdivisionCode { get; set; } = "";

    /// <summary>IATA code when the region is an airport; otherwise empty.</summary>
    public string IataAirportCode { get; set; } = "";

    /// <summary>Centroid latitude in decimal degrees; <c>null</c> when unknown.</summary>
    public double? CenterLatitude { get; set; }

    /// <summary>Centroid longitude in decimal degrees; <c>null</c> when unknown.</summary>
    public double? CenterLongitude { get; set; }

    /// <summary>Number of properties associated with the region.</summary>
    public long PropertyCount { get; set; }
}

/// <summary>A region plus the optional <c>include=</c> expansions.</summary>
public sealed class AbedsRegionDetail : AbedsRegion
{
    /// <summary>GeoJSON geometry; <c>null</c> unless <c>polygon</c> was requested and the region has one.</summary>
    public System.Text.Json.JsonElement? Polygon { get; set; }

    /// <summary>Property ids inside the region (capped at 5000); empty unless requested.</summary>
    public List<string> PropertyIds { get; set; } = new();

    /// <summary>Parent regions, nearest first; empty unless requested.</summary>
    public List<AbedsRegionAncestor> Ancestors { get; set; } = new();
}

/// <summary>A page of <see cref="AbedsRegion"/> results.</summary>
public sealed class AbedsRegionPage
{
    /// <summary>Total rows matching the filters, ignoring paging.</summary>
    public int Total { get; set; }

    /// <summary>Number of rows in <see cref="Regions"/>.</summary>
    public int Returned { get; set; }

    /// <summary>Effective page size.</summary>
    public int Limit { get; set; }

    /// <summary>Effective row offset.</summary>
    public int Offset { get; set; }

    /// <summary>The page of results.</summary>
    public List<AbedsRegion> Regions { get; set; } = new();
}

/// <summary>One autocomplete suggestion.</summary>
public sealed class AbedsAutocompleteItem
{
    /// <summary>Kind of suggestion: "region", "city" or "property".</summary>
    public string Type { get; set; } = "";

    /// <summary>Region id, city name or property id depending on <see cref="Type"/>.</summary>
    public string Id { get; set; } = "";

    /// <summary>Primary display line.</summary>
    public string Label { get; set; } = "";

    /// <summary>Secondary display line.</summary>
    public string Sublabel { get; set; } = "";

    /// <summary>ISO 3166-1 alpha-2 country code.</summary>
    public string CountryCode { get; set; } = "";

    /// <summary>Latitude of the suggestion; <c>null</c> when unknown.</summary>
    public double? Latitude { get; set; }

    /// <summary>Longitude of the suggestion; <c>null</c> when unknown.</summary>
    public double? Longitude { get; set; }

    /// <summary>Number of properties behind the suggestion; 0 when not applicable.</summary>
    public long PropertyCount { get; set; }
}

/// <summary>The autocomplete result list.</summary>
public sealed class AbedsAutocompleteResult
{
    /// <summary>Suggestions in display order: regions, then cities, then properties.</summary>
    public List<AbedsAutocompleteItem> Items { get; set; } = new();
}

/// <summary>A parent region reference in <see cref="AbedsRegionDetail.Ancestors"/>.</summary>
public sealed class AbedsRegionAncestor
{
    /// <summary>Region id of the ancestor.</summary>
    public string Id { get; set; } = "";

    /// <summary>Region type, e.g. <c>country</c>.</summary>
    public string Type { get; set; } = "";
}
