using System.Text.Json;
using System.Text.Json.Serialization;

namespace ArabiaBeds.Sdk;

/// <summary>
/// The JSON configuration the REST transport uses.
/// </summary>
/// <remarks>
/// The API spells every field in snake_case, so the SDK relies on
/// <see cref="JsonNamingPolicy.SnakeCaseLower"/> rather than annotating ~200 properties.
/// <c>null</c> values are dropped on write, which is what makes partial updates
/// (<c>PUT /client/v1/bookings/{id}</c>) and absent filters behave as the API requires.
/// </remarks>
public static class AbedsJson
{
    /// <summary>The serializer options used for every REST request and response.</summary>
    public static JsonSerializerOptions Options { get; } = Create();

    /// <summary>Builds a fresh copy of the SDK's serializer options.</summary>
    /// <returns>Options configured for the ArabiaBeds Partner API wire format.</returns>
    public static JsonSerializerOptions Create() => new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        DictionaryKeyPolicy = null,
        PropertyNameCaseInsensitive = true,
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
        NumberHandling = JsonNumberHandling.AllowReadingFromString,
        ReadCommentHandling = JsonCommentHandling.Skip,
    };
}
