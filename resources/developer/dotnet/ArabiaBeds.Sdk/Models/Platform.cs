namespace ArabiaBeds.Sdk.Models;

/// <summary>The service health answer of <c>GET /client/v1/health</c>.</summary>
public sealed class AbedsHealth
{
    /// <summary><c>healthy</c> when the service can answer requests.</summary>
    public string Status { get; set; } = "";

    /// <summary>Service name.</summary>
    public string Service { get; set; } = "";

    /// <summary>Service version.</summary>
    public string Version { get; set; } = "";

    /// <summary>Data store state, <c>up</c> or <c>down</c>.</summary>
    public string Db { get; set; } = "";
}

/// <summary>The exchange rates used to convert prices, from <c>GET /client/v1/fx-rates</c>.</summary>
public sealed class AbedsFxRates
{
    /// <summary>Base currency of <see cref="Rates"/>, e.g. <c>USD</c>.</summary>
    public string Base { get; set; } = "";

    /// <summary>Units of each currency per one unit of <see cref="Base"/>.</summary>
    public Dictionary<string, double> Rates { get; set; } = new();

    /// <summary>When the rates were last refreshed, RFC3339 UTC.</summary>
    public string UpdatedAt { get; set; } = "";
}
