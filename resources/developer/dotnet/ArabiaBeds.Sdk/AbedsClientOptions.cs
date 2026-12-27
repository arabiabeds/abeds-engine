using System.Net.Http;

namespace ArabiaBeds.Sdk;

/// <summary>Which wire protocol <see cref="AbedsClient"/> should use.</summary>
public enum AbedsTransport
{
    /// <summary>gRPC over HTTP/2 (the default, and the fastest option).</summary>
    Grpc = 0,

    /// <summary>REST/JSON over HTTP/1.1.</summary>
    Rest = 1,
}

/// <summary>
/// Configuration for <see cref="AbedsClient"/>.
/// </summary>
/// <remarks>
/// The public sandbox credential is <c>abeds_test_pk_7f3c1d29</c> / <c>abeds_test_sk_2b9e5a41c6d8</c>.
/// It is a test-mode key: reads (including search) return real data, and quote/create/update/cancel
/// run the full validation and return realistic results with <c>test_mode: true</c> and <c>TEST-</c>
/// ids, without booking anything or persisting anything.
/// </remarks>
public sealed class AbedsClientOptions
{
    /// <summary>
    /// Base URL of the REST API, e.g. <c>https://engine.arabiabeds.online</c>. Also used to
    /// derive <see cref="GrpcEndpoint"/> when that is left unset.
    /// </summary>
    public string BaseUrl { get; set; } = "https://engine.arabiabeds.online";

    /// <summary>The partner api key.</summary>
    public string ApiKey { get; set; } = "";

    /// <summary>The partner api secret. Never ship this in client-side code.</summary>
    public string ApiSecret { get; set; } = "";

    /// <summary>Which transport to prefer. Defaults to <see cref="AbedsTransport.Grpc"/>.</summary>
    public AbedsTransport Transport { get; set; } = AbedsTransport.Grpc;

    /// <summary>Per-call deadline. Defaults to 30 seconds.</summary>
    public TimeSpan Timeout { get; set; } = TimeSpan.FromSeconds(30);

    /// <summary>
    /// Explicit gRPC endpoint. When unset (recommended) it is the scheme, host and port of
    /// <see cref="BaseUrl"/> — <c>https://engine.arabiabeds.online</c> serves both REST and gRPC on 443.
    /// </summary>
    public string? GrpcEndpoint { get; set; }

    /// <summary>
    /// When true (the default) and <see cref="Transport"/> is <see cref="AbedsTransport.Grpc"/>,
    /// a gRPC channel that cannot connect makes the client fall back to REST. See
    /// <see cref="AbedsClient"/> for the exact rules.
    /// </summary>
    public bool EnableRestFallback { get; set; } = true;

    /// <summary>
    /// Optional handler for the REST <see cref="HttpClient"/>. Supplied by tests and by callers
    /// who need a proxy, custom certificate validation or retry policies.
    /// </summary>
    public HttpMessageHandler? HttpMessageHandler { get; set; }

    /// <summary>
    /// Optional pre-built <see cref="HttpClient"/> for the REST transport. Takes precedence over
    /// <see cref="HttpMessageHandler"/>; the client is not disposed by the SDK.
    /// </summary>
    public HttpClient? HttpClient { get; set; }

    /// <summary>Throws when a required option is missing or malformed.</summary>
    /// <exception cref="ArgumentException">A required option is missing or malformed.</exception>
    public void Validate()
    {
        if (string.IsNullOrWhiteSpace(ApiKey))
        {
            throw new ArgumentException("AbedsClientOptions.ApiKey is required", nameof(ApiKey));
        }

        if (string.IsNullOrWhiteSpace(ApiSecret))
        {
            throw new ArgumentException("AbedsClientOptions.ApiSecret is required", nameof(ApiSecret));
        }

        if (string.IsNullOrWhiteSpace(BaseUrl))
        {
            throw new ArgumentException("AbedsClientOptions.BaseUrl is required", nameof(BaseUrl));
        }

        if (!Uri.TryCreate(BaseUrl, UriKind.Absolute, out _))
        {
            throw new ArgumentException($"AbedsClientOptions.BaseUrl is not an absolute URL: {BaseUrl}", nameof(BaseUrl));
        }

        if (Timeout <= TimeSpan.Zero)
        {
            throw new ArgumentException("AbedsClientOptions.Timeout must be positive", nameof(Timeout));
        }
    }
}
