using System.Globalization;
using System.Security.Cryptography;
using System.Text;

namespace ArabiaBeds.Sdk;

/// <summary>
/// The request signature of the ArabiaBeds Partner API.
/// </summary>
/// <remarks>
/// <para>
/// <c>signature = SHA512(api_key + api_secret + unix_seconds)</c>, lowercase hex, sent as
/// </para>
/// <code>
/// Authorization: ABEDS apikey=&lt;api_key&gt;,signature=&lt;hex&gt;,timestamp=&lt;unix_seconds&gt;
/// </code>
/// <para>
/// The server tolerates +/-300 s of clock skew, so the header must be rebuilt for every
/// call rather than cached. Both transports in this SDK call
/// <see cref="BuildHeader(string,string)"/> per request for exactly that reason.
/// </para>
/// </remarks>
public static class AbedsSignature
{
    /// <summary>The scheme token of the Authorization value.</summary>
    public const string Scheme = "ABEDS";

    /// <summary>The metadata key carrying the header over gRPC (lower-case, as gRPC requires).</summary>
    public const string GrpcMetadataKey = "authorization";

    /// <summary>The HTTP header name carrying the value over REST.</summary>
    public const string HttpHeaderName = "Authorization";

    /// <summary>Computes the lowercase hex signature for a fixed timestamp.</summary>
    /// <param name="apiKey">The partner api key.</param>
    /// <param name="apiSecret">The partner api secret.</param>
    /// <param name="unixTimestampSeconds">Unix time in seconds.</param>
    /// <returns>128 lowercase hex characters.</returns>
    /// <exception cref="ArgumentException">A credential is null or empty.</exception>
    public static string Compute(string apiKey, string apiSecret, long unixTimestampSeconds)
    {
        if (string.IsNullOrEmpty(apiKey))
        {
            throw new ArgumentException("apiKey is required", nameof(apiKey));
        }

        if (string.IsNullOrEmpty(apiSecret))
        {
            throw new ArgumentException("apiSecret is required", nameof(apiSecret));
        }

        var payload = string.Concat(
            apiKey,
            apiSecret,
            unixTimestampSeconds.ToString(CultureInfo.InvariantCulture));
        var digest = SHA512.HashData(Encoding.UTF8.GetBytes(payload));
        return Convert.ToHexString(digest).ToLowerInvariant();
    }

    /// <summary>Builds the full Authorization value for a fixed timestamp.</summary>
    /// <param name="apiKey">The partner api key.</param>
    /// <param name="apiSecret">The partner api secret.</param>
    /// <param name="unixTimestampSeconds">Unix time in seconds.</param>
    /// <returns>A value of the form <c>ABEDS apikey=...,signature=...,timestamp=...</c>.</returns>
    public static string BuildHeader(string apiKey, string apiSecret, long unixTimestampSeconds)
    {
        var signature = Compute(apiKey, apiSecret, unixTimestampSeconds);
        return string.Concat(
            Scheme,
            " apikey=", apiKey,
            ",signature=", signature,
            ",timestamp=", unixTimestampSeconds.ToString(CultureInfo.InvariantCulture));
    }

    /// <summary>
    /// Builds the Authorization value using the current UTC time, which is what every
    /// outbound call does so the timestamp can never go stale.
    /// </summary>
    /// <param name="apiKey">The partner api key.</param>
    /// <param name="apiSecret">The partner api secret.</param>
    /// <returns>A freshly timestamped Authorization value.</returns>
    public static string BuildHeader(string apiKey, string apiSecret) =>
        BuildHeader(apiKey, apiSecret, DateTimeOffset.UtcNow.ToUnixTimeSeconds());
}
