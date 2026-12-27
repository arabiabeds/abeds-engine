namespace ArabiaBeds.Sdk.Models;

/// <summary>One booking event notification received for your itineraries (e.g. a hotel confirmation or a cancellation).</summary>
public sealed class AbedsNotification
{
    /// <summary>Surrogate id of the stored notification.</summary>
    public string NotificationId { get; set; } = "";

    /// <summary>Itinerary the notification refers to; empty when the payload had none.</summary>
    public string ItineraryId { get; set; } = "";

    /// <summary>Event type, e.g. "itinerary.supplier.confirm".</summary>
    public string EventType { get; set; } = "";

    /// <summary>Which endpoint received it: "prod" or "test".</summary>
    public string Endpoint { get; set; } = "";

    /// <summary>Processing outcome, e.g. "PROCESSED", "REJECTED".</summary>
    public string Status { get; set; } = "";

    /// <summary>Hotel confirmation number extracted from the payload.</summary>
    public string PropertyHcn { get; set; } = "";

    /// <summary>Receipt time, RFC3339 UTC.</summary>
    public string CreatedAt { get; set; } = "";

    /// <summary>The event payload as received (a JSON object); <c>null</c> when it was empty.</summary>
    public System.Text.Json.JsonElement? RawPayload { get; set; }

    /// <summary>
    /// Headers of the delivery, each with its list of values; credentials are redacted. Over gRPC a
    /// multi-valued header arrives as one value joined with ", ".
    /// </summary>
    public Dictionary<string, List<string>> Headers { get; set; } = new();
}

/// <summary>Filters for listing received notifications.</summary>
public sealed class AbedsNotificationQuery
{
    /// <summary>Exact event type filter.</summary>
    public string? EventType { get; set; }

    /// <summary>Exact itinerary id filter.</summary>
    public string? ItineraryId { get; set; }

    /// <summary>Endpoint filter: "prod" or "test".</summary>
    public string? Endpoint { get; set; }

    /// <summary>Status filter.</summary>
    public string? Status { get; set; }

    /// <summary>Page size; 0 means the server default of 50.</summary>
    public int Limit { get; set; }

    /// <summary>Zero-based row offset.</summary>
    public int Offset { get; set; }
}

/// <summary>A page of received notifications.</summary>
public sealed class AbedsNotificationPage
{
    /// <summary>Total rows matching the filters, ignoring paging.</summary>
    public int Total { get; set; }

    /// <summary>Number of rows in <see cref="Notifications"/>.</summary>
    public int Returned { get; set; }

    /// <summary>Effective page size.</summary>
    public int Limit { get; set; }

    /// <summary>Effective row offset.</summary>
    public int Offset { get; set; }

    /// <summary>The page of notifications, newest first.</summary>
    public List<AbedsNotification> Notifications { get; set; } = new();
}
