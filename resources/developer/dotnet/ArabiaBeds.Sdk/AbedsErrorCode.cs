namespace ArabiaBeds.Sdk;

/// <summary>
/// The error <c>code</c> vocabulary of the ArabiaBeds Partner API (the <c>error.code</c> of the error envelope).
/// </summary>
public enum AbedsErrorCode
{
    /// <summary>The API returned a code this SDK version does not know.</summary>
    Unknown = 0,

    /// <summary>
    /// Missing, malformed, stale or invalid credentials. HTTP 401 / gRPC UNAUTHENTICATED. A stale
    /// signature timestamp carries field <c>timestamp</c>.
    /// </summary>
    Unauthorized,

    /// <summary>
    /// Authenticated but not allowed to do this (e.g. a live-only call with a test key). HTTP 403 /
    /// gRPC PERMISSION_DENIED.
    /// </summary>
    Forbidden,

    /// <summary>The request was malformed or a value was out of range. HTTP 400 / gRPC INVALID_ARGUMENT.</summary>
    InvalidRequest,

    /// <summary>The addressed resource does not exist. HTTP 404 / gRPC NOT_FOUND.</summary>
    NotFound,

    /// <summary>
    /// A business rule was violated, e.g. a check-in date in the past. HTTP 422 / gRPC
    /// FAILED_PRECONDITION.
    /// </summary>
    RuleViolation,

    /// <summary>Too many requests. HTTP 429 / gRPC RESOURCE_EXHAUSTED.</summary>
    RateLimited,

    /// <summary>Server-side failure. HTTP 500 / gRPC INTERNAL.</summary>
    Internal,

    /// <summary>
    /// The request is well formed but conflicts with the current state — e.g. a quote whose details do
    /// not match the searched offer, or an offer whose price or terms changed. HTTP 409 / gRPC
    /// FAILED_PRECONDITION or ABORTED.
    /// </summary>
    Conflict,

    /// <summary>The requested feature is not supported for this property or rate. HTTP 409 / gRPC FAILED_PRECONDITION.</summary>
    NotSupported,

    /// <summary>Your credential is valid but your account is not enabled for this API module. HTTP 403 / gRPC PERMISSION_DENIED.</summary>
    NotEntitled,
}

/// <summary>
/// Conversions between the wire spelling of <see cref="AbedsErrorCode"/> and the enum.
/// </summary>
public static class AbedsErrorCodes
{
    /// <summary>Parses the wire value (e.g. <c>"rule_violation"</c>) into an enum member.</summary>
    /// <param name="wire">The <c>error.code</c> value returned by the API.</param>
    /// <returns>The matching member, or <see cref="AbedsErrorCode.Unknown"/>.</returns>
    public static AbedsErrorCode Parse(string? wire) => wire switch
    {
        "unauthorized" => AbedsErrorCode.Unauthorized,
        "forbidden" => AbedsErrorCode.Forbidden,
        "invalid_request" => AbedsErrorCode.InvalidRequest,
        "not_found" => AbedsErrorCode.NotFound,
        "rule_violation" => AbedsErrorCode.RuleViolation,
        "rate_limited" => AbedsErrorCode.RateLimited,
        "internal" => AbedsErrorCode.Internal,
        "conflict" => AbedsErrorCode.Conflict,
        "not_supported" => AbedsErrorCode.NotSupported,
        "not_entitled" => AbedsErrorCode.NotEntitled,
        _ => AbedsErrorCode.Unknown,
    };

    /// <summary>Returns the wire spelling of <paramref name="code"/>.</summary>
    /// <param name="code">The enum member.</param>
    /// <returns>The <c>error.code</c> string the API uses.</returns>
    public static string ToWire(AbedsErrorCode code) => code switch
    {
        AbedsErrorCode.Unauthorized => "unauthorized",
        AbedsErrorCode.Forbidden => "forbidden",
        AbedsErrorCode.InvalidRequest => "invalid_request",
        AbedsErrorCode.NotFound => "not_found",
        AbedsErrorCode.RuleViolation => "rule_violation",
        AbedsErrorCode.RateLimited => "rate_limited",
        AbedsErrorCode.Internal => "internal",
        AbedsErrorCode.Conflict => "conflict",
        AbedsErrorCode.NotSupported => "not_supported",
        AbedsErrorCode.NotEntitled => "not_entitled",
        _ => "unknown",
    };

    /// <summary>Maps the HTTP status of a REST response to the API error code.</summary>
    /// <param name="httpStatus">The HTTP status code.</param>
    /// <returns>The code the API would have used for that status.</returns>
    public static AbedsErrorCode FromHttpStatus(int httpStatus) => httpStatus switch
    {
        400 => AbedsErrorCode.InvalidRequest,
        401 => AbedsErrorCode.Unauthorized,
        403 => AbedsErrorCode.Forbidden,
        404 => AbedsErrorCode.NotFound,
        409 => AbedsErrorCode.Conflict,
        422 => AbedsErrorCode.RuleViolation,
        429 => AbedsErrorCode.RateLimited,
        >= 500 => AbedsErrorCode.Internal,
        _ => AbedsErrorCode.Unknown,
    };
}
