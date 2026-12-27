using Grpc.Core;

namespace ArabiaBeds.Sdk;

/// <summary>
/// The transport itself could not reach the API: the gRPC channel failed to connect, the port was
/// closed, DNS failed, or the connection dropped before the server answered.
/// </summary>
/// <remarks>
/// This is the only failure the automatic gRPC-to-REST fallback of <see cref="AbedsClient"/> reacts
/// to. Anything the server actually answered - including <c>INTERNAL</c> - is a real API error and
/// is never retried on the other transport, because retrying it would double-submit writes.
/// </remarks>
public sealed class AbedsTransportUnavailableException : AbedsApiException
{
    /// <summary>Creates a transport-level failure.</summary>
    /// <param name="message">What went wrong.</param>
    /// <param name="statusCode">The gRPC status, when there was one.</param>
    /// <param name="innerException">The underlying transport exception.</param>
    public AbedsTransportUnavailableException(
        string message,
        StatusCode? statusCode = null,
        Exception? innerException = null)
        : base(AbedsErrorCode.Internal, message, field: null, httpStatus: null, statusCode, details: null, innerException)
    {
    }
}
