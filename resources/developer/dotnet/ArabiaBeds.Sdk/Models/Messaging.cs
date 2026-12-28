namespace ArabiaBeds.Sdk.Models;

/// <summary>One message in an itinerary thread.</summary>
public sealed class AbedsMessage
{
    /// <summary>Surrogate message id.</summary>
    public string MessageId { get; set; } = "";

    /// <summary>Itinerary the message belongs to.</summary>
    public string ItineraryId { get; set; } = "";

    /// <summary>Who sent it: "GUEST", "PROPERTY" or "SYSTEM".</summary>
    public string SenderType { get; set; } = "";

    /// <summary>Display name of the sender.</summary>
    public string SenderName { get; set; } = "";

    /// <summary>Message body, 1-2000 characters.</summary>
    public string MessageText { get; set; } = "";

    /// <summary>GENERAL, CHECKIN, ROOM_REQUEST, TRANSFER or SPECIAL_REQUEST.</summary>
    public string Category { get; set; } = "";

    /// <summary>Creation time, RFC3339 UTC.</summary>
    public string CreatedAt { get; set; } = "";
}

/// <summary>An itinerary message thread.</summary>
public sealed class AbedsMessageList
{
    /// <summary>The itinerary the thread belongs to.</summary>
    public string ItineraryId { get; set; } = "";

    /// <summary>Total messages in the thread.</summary>
    public int TotalMessages { get; set; }

    /// <summary>The messages, oldest first.</summary>
    public List<AbedsMessage> Messages { get; set; } = new();
}

/// <summary>A guest message to post to a property.</summary>
public sealed class AbedsSendMessageRequest
{
    /// <summary>Itinerary to post to.</summary>
    public string ItineraryId { get; set; } = "";

    /// <summary>Message body, required, 1-2000 characters.</summary>
    public string MessageText { get; set; } = "";

    /// <summary>GENERAL, CHECKIN, ROOM_REQUEST, TRANSFER or SPECIAL_REQUEST.</summary>
    public string Category { get; set; } = "GENERAL";

    /// <summary>Sender type; only "GUEST" is accepted from partners.</summary>
    public string SenderType { get; set; } = "GUEST";

    /// <summary>Display name of the sender.</summary>
    public string SenderName { get; set; } = "";
}

/// <summary>The stored message plus the simulated property reply.</summary>
public sealed class AbedsSendMessageResult
{
    /// <summary>Always true on success.</summary>
    public bool Success { get; set; }

    /// <summary>True when a test credential was used and nothing was written.</summary>
    public bool TestMode { get; set; }

    /// <summary>Id of the stored guest message.</summary>
    public string MessageId { get; set; } = "";

    /// <summary>The itinerary the message was posted to.</summary>
    public string ItineraryId { get; set; } = "";

    /// <summary>The stored guest message.</summary>
    public AbedsMessage Message { get; set; } = new();

    /// <summary>The simulated property reply, or <c>null</c> when the property did not reply.</summary>
    public AbedsMessage? AutoReply { get; set; }
}
