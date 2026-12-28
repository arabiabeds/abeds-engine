using ArabiaBeds.Sdk;
using Xunit;

namespace ArabiaBeds.Sdk.Tests;

/// <summary>
/// Conformance tests for the contract section 1.1 HMAC.
/// </summary>
public class AbedsSignatureTests
{
    // The sandbox credential documented in docs/API-CONTRACT.md section 1.1.
    private const string ApiKey = "abeds_test_pk_7f3c1d29";
    private const string ApiSecret = "abeds_test_sk_2b9e5a41c6d8";

    // 2026-01-01T00:00:00Z.
    private const long Timestamp = 1767225600L;

    // Computed outside this codebase, so the test is an independent check rather than a
    // restatement of the implementation:
    //   printf '%s' "abeds_test_pk_7f3c1d29abeds_test_sk_2b9e5a41c6d81767225600" | sha512sum
    private const string ExpectedSignature =
        "602bbbd989d979393a9233ae38bfdb4f957bf848d73f481d6f5121589e68103a5" +
        "c944e7c5d4756a46c2a6caf294973d6591ef3b9d6ca3657db929bf3f00f4233";

    [Fact]
    public void Compute_matches_the_independently_computed_vector()
    {
        var signature = AbedsSignature.Compute(ApiKey, ApiSecret, Timestamp);

        Assert.Equal(ExpectedSignature, signature);
        Assert.Equal(128, signature.Length);
        Assert.Equal(signature.ToLowerInvariant(), signature);
    }

    [Fact]
    public void BuildHeader_uses_the_documented_layout()
    {
        var header = AbedsSignature.BuildHeader(ApiKey, ApiSecret, Timestamp);

        Assert.Equal(
            $"ABEDS apikey={ApiKey},signature={ExpectedSignature},timestamp={Timestamp}",
            header);
    }

    [Fact]
    public void BuildHeader_without_a_timestamp_signs_the_current_second()
    {
        var before = DateTimeOffset.UtcNow.ToUnixTimeSeconds();
        var header = AbedsSignature.BuildHeader(ApiKey, ApiSecret);
        var after = DateTimeOffset.UtcNow.ToUnixTimeSeconds();

        var timestampPart = header.Split("timestamp=")[1];
        var timestamp = long.Parse(timestampPart);

        Assert.InRange(timestamp, before, after);
        Assert.Contains($"signature={AbedsSignature.Compute(ApiKey, ApiSecret, timestamp)}", header);
    }

    [Fact]
    public void A_different_timestamp_produces_a_different_signature()
    {
        Assert.NotEqual(
            AbedsSignature.Compute(ApiKey, ApiSecret, Timestamp),
            AbedsSignature.Compute(ApiKey, ApiSecret, Timestamp + 1));
    }

    [Theory]
    [InlineData("", ApiSecret)]
    [InlineData(ApiKey, "")]
    public void Missing_credentials_are_rejected(string key, string secret)
    {
        Assert.Throws<ArgumentException>(() => AbedsSignature.Compute(key, secret, Timestamp));
    }
}
