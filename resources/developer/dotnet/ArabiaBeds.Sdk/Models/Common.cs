namespace ArabiaBeds.Sdk.Models;

/// <summary>One property or room image.</summary>
public sealed class AbedsImage
{
    /// <summary>Absolute HTTPS URL of the image.</summary>
    public string Url { get; set; } = "";

    /// <summary>Human readable caption; may be empty.</summary>
    public string Caption { get; set; } = "";

    /// <summary>True when this is the primary image of its owner.</summary>
    public bool Hero { get; set; }

    /// <summary>Supplier image category, e.g. "Lobby"; may be empty.</summary>
    public string Category { get; set; } = "";
}

/// <summary>An amenity, theme or tag with a shared icon key.</summary>
public sealed class AbedsAmenity
{
    /// <summary>Supplier amenity code; may be empty for derived amenities.</summary>
    public string Code { get; set; } = "";

    /// <summary>Display name, e.g. "Outdoor pool".</summary>
    public string Name { get; set; } = "";

    /// <summary>Icon key from the shared vocabulary; unknown names map to "dot".</summary>
    public string Icon { get; set; } = "";
}

/// <summary>Guest identity of a booking.</summary>
public sealed class AbedsGuest
{
    /// <summary>Given name. Forced to "Test" for test-mode bookings.</summary>
    public string FirstName { get; set; } = "";

    /// <summary>Family name. Forced to "Test" for test-mode bookings.</summary>
    public string LastName { get; set; } = "";

    /// <summary>Contact e-mail address.</summary>
    public string Email { get; set; } = "";

    /// <summary>Contact phone number.</summary>
    public string Phone { get; set; } = "";

    /// <summary>
    /// Optional title: <c>MR</c>, <c>MRS</c> or <c>MS</c>. Some hotels require it; when absent a default
    /// is applied, and a rate that cannot be booked without it answers <c>rule_violation</c>.
    /// </summary>
    public string? Title { get; set; }

    /// <summary>
    /// Optional birth date, <c>YYYY-MM-DD</c>, in the past. Same rules as <see cref="Title"/>.
    /// </summary>
    public string? BirthDate { get; set; }
}

/// <summary>A partial guest update; <c>null</c> members keep their stored value.</summary>
public sealed class AbedsGuestPatch
{
    /// <summary>New given name, or <c>null</c> to keep the stored one.</summary>
    public string? FirstName { get; set; }

    /// <summary>New family name, or <c>null</c> to keep the stored one.</summary>
    public string? LastName { get; set; }

    /// <summary>New e-mail, or <c>null</c> to keep the stored one.</summary>
    public string? Email { get; set; }

    /// <summary>New phone, or <c>null</c> to keep the stored one.</summary>
    public string? Phone { get; set; }
}

/// <summary>The REST error envelope.</summary>
public sealed class AbedsErrorEnvelope
{
    /// <summary>The error body; <c>null</c> when the response was not an API error envelope.</summary>
    public AbedsErrorBody? Error { get; set; }
}

/// <summary>The contents of <see cref="AbedsErrorEnvelope.Error"/>.</summary>
public sealed class AbedsErrorBody
{
    /// <summary>Machine readable code, e.g. "rule_violation".</summary>
    public string Code { get; set; } = "";

    /// <summary>Human readable explanation.</summary>
    public string Message { get; set; } = "";

    /// <summary>The offending request field, when the API named one.</summary>
    public string? Field { get; set; }

    /// <summary>
    /// Extra context. Kept as raw JSON elements because the API allows arbitrary
    /// values here; <see cref="AbedsApiException.Details"/> exposes them flattened to strings.
    /// </summary>
    public Dictionary<string, System.Text.Json.JsonElement>? Details { get; set; }
}
