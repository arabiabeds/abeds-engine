using Grpc.Core;

namespace ArabiaBeds.Sdk;

/// <summary>
/// Any error returned by the ArabiaBeds Partner API, over either transport.
/// </summary>
/// <remarks>
/// The two transports report the same failure with different metadata: REST fills
/// <see cref="HttpStatus"/>, gRPC fills <see cref="StatusCode"/>. <see cref="Code"/>
/// is the transport-neutral value to branch on.
/// </remarks>
public class AbedsApiException : Exception
{
    /// <summary>Creates an exception describing an API failure.</summary>
    /// <param name="code">The API error code.</param>
    /// <param name="message">The human readable message from the API.</param>
    /// <param name="field">The offending request field, when the API named one.</param>
    /// <param name="httpStatus">The HTTP status, when the failure came over REST.</param>
    /// <param name="statusCode">The gRPC status, when the failure came over gRPC.</param>
    /// <param name="details">Extra context the API attached to the error.</param>
    /// <param name="innerException">The underlying transport exception, if any.</param>
    public AbedsApiException(
        AbedsErrorCode code,
        string message,
        string? field = null,
        int? httpStatus = null,
        StatusCode? statusCode = null,
        IReadOnlyDictionary<string, string>? details = null,
        Exception? innerException = null)
        : base(message, innerException)
    {
        Code = code;
        Field = field;
        HttpStatus = httpStatus;
        StatusCode = statusCode;
        Details = details ?? new Dictionary<string, string>();
    }

    /// <summary>The transport-neutral API error code.</summary>
    public AbedsErrorCode Code { get; }

    /// <summary>The offending request field, or <c>null</c> when the API named none.</summary>
    public string? Field { get; }

    /// <summary>The HTTP status code, set only for REST failures.</summary>
    public int? HttpStatus { get; }

    /// <summary>The gRPC status code, set only for gRPC failures.</summary>
    public StatusCode? StatusCode { get; }

    /// <summary>Extra context attached by the API; empty when none was sent.</summary>
    public IReadOnlyDictionary<string, string> Details { get; }

    /// <summary>The wire spelling of <see cref="Code"/>, e.g. <c>"rule_violation"</c>.</summary>
    public string WireCode => AbedsErrorCodes.ToWire(Code);
}

/// <summary>
/// Authentication failed: the credentials are wrong, missing, or the signature
/// timestamp is outside the +/-300 s window (check your clock).
/// </summary>
public sealed class AbedsAuthException : AbedsApiException
{
    /// <summary>Creates an authentication failure.</summary>
    /// <param name="message">The human readable message from the API.</param>
    /// <param name="field">The offending field; <c>timestamp</c> for a stale signature.</param>
    /// <param name="httpStatus">The HTTP status, when the failure came over REST.</param>
    /// <param name="statusCode">The gRPC status, when the failure came over gRPC.</param>
    /// <param name="details">Extra context the API attached to the error.</param>
    /// <param name="innerException">The underlying transport exception, if any.</param>
    public AbedsAuthException(
        string message,
        string? field = null,
        int? httpStatus = null,
        StatusCode? statusCode = null,
        IReadOnlyDictionary<string, string>? details = null,
        Exception? innerException = null)
        : base(AbedsErrorCode.Unauthorized, message, field, httpStatus, statusCode, details, innerException)
    {
    }

    /// <summary>
    /// True when the API rejected the call because the signature timestamp was outside the
    /// allowed window (error field <c>timestamp</c>; <c>details.skew_seconds</c> says by how much)
    /// rather than because the credentials were wrong. Over gRPC, where no field is reported, the
    /// message is inspected instead. Sync your clock (NTP) and retry.
    /// </summary>
    public bool IsStaleTimestamp =>
        string.Equals(Field, "timestamp", StringComparison.Ordinal)
        || Details.ContainsKey("skew_seconds")
        || Message.Contains("stale", StringComparison.OrdinalIgnoreCase);
}

/// <summary>
/// A business rule was violated, e.g. a check-in date in the past.
/// </summary>
public sealed class AbedsRuleViolationException : AbedsApiException
{
    /// <summary>Creates a business-rule failure.</summary>
    /// <param name="message">The human readable message from the API.</param>
    /// <param name="field">The offending request field, when the API named one.</param>
    /// <param name="httpStatus">The HTTP status, when the failure came over REST.</param>
    /// <param name="statusCode">The gRPC status, when the failure came over gRPC.</param>
    /// <param name="details">Extra context the API attached to the error.</param>
    /// <param name="innerException">The underlying transport exception, if any.</param>
    public AbedsRuleViolationException(
        string message,
        string? field = null,
        int? httpStatus = null,
        StatusCode? statusCode = null,
        IReadOnlyDictionary<string, string>? details = null,
        Exception? innerException = null)
        : base(AbedsErrorCode.RuleViolation, message, field, httpStatus, statusCode, details, innerException)
    {
    }

    /// <summary>True when the check-in rule (check-in must be today, UTC, or later) was violated.</summary>
    public bool IsCheckinRule => Message.StartsWith("CHECK-IN RULE VIOLATION", StringComparison.Ordinal);
}

/// <summary>
/// Factory turning a wire error into the right exception subclass. Both transports
/// funnel through here so the exception taxonomy cannot drift between them.
/// </summary>
public static class AbedsExceptionFactory
{
    /// <summary>Builds the exception that matches <paramref name="code"/>.</summary>
    /// <param name="code">The API error code.</param>
    /// <param name="message">The human readable message.</param>
    /// <param name="field">The offending field, if any.</param>
    /// <param name="httpStatus">The HTTP status for REST failures.</param>
    /// <param name="statusCode">The gRPC status for gRPC failures.</param>
    /// <param name="details">Extra context.</param>
    /// <param name="innerException">The underlying transport exception, if any.</param>
    /// <returns>An <see cref="AbedsAuthException"/>, an <see cref="AbedsRuleViolationException"/>
    /// or a plain <see cref="AbedsApiException"/>.</returns>
    public static AbedsApiException Create(
        AbedsErrorCode code,
        string message,
        string? field = null,
        int? httpStatus = null,
        StatusCode? statusCode = null,
        IReadOnlyDictionary<string, string>? details = null,
        Exception? innerException = null) => code switch
        {
            AbedsErrorCode.Unauthorized =>
                new AbedsAuthException(message, field, httpStatus, statusCode, details, innerException),
            AbedsErrorCode.RuleViolation =>
                new AbedsRuleViolationException(message, field, httpStatus, statusCode, details, innerException),
            _ => new AbedsApiException(code, message, field, httpStatus, statusCode, details, innerException),
        };
}
