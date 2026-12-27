namespace ArabiaBeds.Sdk.Models;

/// <summary>Filters for listing static property content.</summary>
public sealed class AbedsPropertyQuery
{
    /// <summary>Exact property ids to fetch; when set, other filters are ignored.</summary>
    public List<string>? Ids { get; set; }

    /// <summary>Free-text match over property name and city.</summary>
    public string? Q { get; set; }

    /// <summary>Exact (case-insensitive) city name.</summary>
    public string? City { get; set; }

    /// <summary>ISO 3166-1 alpha-2 country code.</summary>
    public string? CountryCode { get; set; }

    /// <summary>Minimum star rating, inclusive.</summary>
    public double? StarMin { get; set; }

    /// <summary>Maximum star rating, inclusive.</summary>
    public double? StarMax { get; set; }

    /// <summary>Page size; 0 means the server default of 50, values above 250 are clamped.</summary>
    public int Limit { get; set; }

    /// <summary>Zero-based row offset.</summary>
    public int Offset { get; set; }

    /// <summary>
    /// Keyset cursor: the <see cref="AbedsPropertyPage.NextCursor"/> of the previous page. Fast at any
    /// depth; when set, <see cref="Offset"/> is ignored. Honoured by the REST transport only.
    /// </summary>
    public string? Cursor { get; set; }
}

/// <summary>Filters for listing regions.</summary>
public sealed class AbedsRegionQuery
{
    /// <summary>Free-text match over region name.</summary>
    public string? Q { get; set; }

    /// <summary>Region types to include; empty means all types.</summary>
    public List<string>? Type { get; set; }

    /// <summary>ISO 3166-1 alpha-2 country code.</summary>
    public string? CountryCode { get; set; }

    /// <summary>Page size; 0 means the server default of 50.</summary>
    public int Limit { get; set; }

    /// <summary>Zero-based row offset.</summary>
    public int Offset { get; set; }
}
