namespace ArabiaBeds.Sdk.Models;

/// <summary>
/// One revision of a progressive search (<c>SearchService.SearchStream</c>).
/// </summary>
/// <remarks>
/// <para>Every revision is a complete, self-consistent answer the server computed over every supplier
/// offer received so far; an event carries only what changed since the previous one. Never merge rates
/// or rooms yourself: replace a hotel by <see cref="AbedsPropertyAvailability.PropertyId"/>, or hand the
/// events to an <see cref="AbedsSearchStreamAccumulator"/>, which does exactly that.</para>
/// <para>A hotel's price, rooms and even its content can change between revisions. Every rate id seen
/// in any revision stays quotable for its normal 15-minute lifetime.</para>
/// </remarks>
public sealed class AbedsSearchStreamEvent
{
    /// <summary>Revision number, starting at 1 and strictly increasing; numbers may be skipped (not an error).</summary>
    public int Revision { get; set; }

    /// <summary>True on the last event only. A stream that ends without one failed or was cancelled.</summary>
    public bool Complete { get; set; }

    /// <summary>
    /// While <see cref="Complete"/> is false: suppliers are still outstanding. On the complete event: at
    /// least one supplier failed to answer (as <c>partial_results</c> of the unary search).
    /// </summary>
    public bool PartialResults { get; set; }

    /// <summary>Hotels new on this revision's page or changed since the previous event; each replaces your copy by property id.</summary>
    public List<AbedsPropertyAvailability> Properties { get; set; } = new();

    /// <summary>Hotels on the previous event's page that are not on this one.</summary>
    public List<string> RemovedPropertyIds { get; set; } = new();

    /// <summary>This revision's full page, in display order.</summary>
    public List<string> OrderedPropertyIds { get; set; } = new();

    /// <summary>
    /// Set on the complete event only: the search answer with an empty <see cref="AbedsSearchResult.Properties"/>
    /// (the properties are the folded set, ordered by <see cref="OrderedPropertyIds"/>).
    /// </summary>
    public AbedsSearchResult? Summary { get; set; }

    /// <summary>Number of supplier requests this search makes.</summary>
    public int SuppliersTotal { get; set; }

    /// <summary>How many supplier requests have finished (answered or failed).</summary>
    public int SuppliersAnswered { get; set; }

    /// <summary>Properties matching after filtering on this revision, ignoring paging.</summary>
    public int TotalMatched { get; set; }

    /// <summary>
    /// Builds the one complete event of an ordinary search answer: the form a transport without
    /// streaming (REST) yields. Revision 1, no supplier progress to report.
    /// </summary>
    /// <param name="result">The ordinary search answer.</param>
    /// <returns>A complete event whose fold equals <paramref name="result"/>.</returns>
    public static AbedsSearchStreamEvent CompleteEventOf(AbedsSearchResult result)
    {
        ArgumentNullException.ThrowIfNull(result);
        return new AbedsSearchStreamEvent
        {
            Revision = 1,
            Complete = true,
            PartialResults = false,
            Properties = new List<AbedsPropertyAvailability>(result.Properties),
            OrderedPropertyIds = result.Properties.Select(p => p.PropertyId).ToList(),
            Summary = new AbedsSearchResult
            {
                Status = result.Status,
                ExecutionTimeMs = result.ExecutionTimeMs,
                CheckinDate = result.CheckinDate,
                CheckoutDate = result.CheckoutDate,
                Nights = result.Nights,
                Currency = result.Currency,
                Occupancy = result.Occupancy,
                TotalMatched = result.TotalMatched,
                Returned = result.Returned,
                Limit = result.Limit,
                Offset = result.Offset,
                Sort = result.Sort,
                ResolvedDestination = result.ResolvedDestination,
                Facets = result.Facets,
                CandidateSet = result.CandidateSet,
            },
            TotalMatched = result.TotalMatched,
        };
    }
}

/// <summary>
/// Folds <see cref="AbedsSearchStreamEvent"/>s into the current result of a progressive search.
/// </summary>
/// <remarks>
/// Implements the client rule of the stream: upsert every property of an event by id, delete the removed
/// ids, and show <see cref="AbedsSearchStreamEvent.OrderedPropertyIds"/> in that order. Not thread-safe;
/// feed it from the single loop that reads the stream.
/// <code>
/// var acc = new AbedsSearchStreamAccumulator();
/// await foreach (var e in client.Search.SearchStreamAsync(request))
/// {
///     acc.Apply(e);
///     Render(acc.Properties);
/// }
/// var result = acc.Result!;   // equals what SearchByLocationAsync would return
/// </code>
/// </remarks>
public sealed class AbedsSearchStreamAccumulator
{
    private readonly Dictionary<string, AbedsPropertyAvailability> _byId = new(StringComparer.Ordinal);
    private List<AbedsPropertyAvailability> _ordered = new();

    /// <summary>The page to show now: the latest revision's properties in display order.</summary>
    public IReadOnlyList<AbedsPropertyAvailability> Properties => _ordered;

    /// <summary>The latest revision applied; 0 before the first event.</summary>
    public int Revision { get; private set; }

    /// <summary>True once the complete event has been applied.</summary>
    public bool IsComplete { get; private set; }

    /// <summary>Latest <see cref="AbedsSearchStreamEvent.PartialResults"/>: suppliers outstanding, or (once complete) a supplier failed.</summary>
    public bool PartialResults { get; private set; }

    /// <summary>Supplier requests this search makes, as of the latest event.</summary>
    public int SuppliersTotal { get; private set; }

    /// <summary>Supplier requests finished, as of the latest event.</summary>
    public int SuppliersAnswered { get; private set; }

    /// <summary>Properties matching after filtering on the latest revision, ignoring paging.</summary>
    public int TotalMatched { get; private set; }

    /// <summary>
    /// The full search answer, set by the complete event: the server's summary with
    /// <see cref="AbedsSearchResult.Properties"/> filled in display order. <c>null</c> until then.
    /// </summary>
    public AbedsSearchResult? Result { get; private set; }

    /// <summary>Applies the next event of the stream.</summary>
    /// <param name="streamEvent">The event; its revision must be greater than the last one applied.</param>
    /// <exception cref="InvalidOperationException">An event after the complete one, a revision that did not increase,
    /// an ordered id with no property, or a complete event without a summary. A rejected event changes nothing.</exception>
    public void Apply(AbedsSearchStreamEvent streamEvent)
    {
        ArgumentNullException.ThrowIfNull(streamEvent);
        if (IsComplete)
        {
            throw new InvalidOperationException("the search stream already completed");
        }

        if (streamEvent.Revision <= Revision)
        {
            throw new InvalidOperationException(
                $"revision {streamEvent.Revision} does not follow revision {Revision}; revisions must strictly increase");
        }

        if (streamEvent.Complete && streamEvent.Summary is null)
        {
            throw new InvalidOperationException("the complete event carries no summary");
        }

        // Stage first so a rejected event leaves the accumulator untouched.
        var next = new Dictionary<string, AbedsPropertyAvailability>(_byId, StringComparer.Ordinal);
        foreach (var p in streamEvent.Properties)
        {
            next[p.PropertyId] = p;
        }

        foreach (var id in streamEvent.RemovedPropertyIds)
        {
            next.Remove(id);
        }

        var ordered = new List<AbedsPropertyAvailability>(streamEvent.OrderedPropertyIds.Count);
        foreach (var id in streamEvent.OrderedPropertyIds)
        {
            if (!next.TryGetValue(id, out var p))
            {
                throw new InvalidOperationException($"ordered property {id} was never delivered");
            }

            ordered.Add(p);
        }

        _byId.Clear();
        foreach (var p in next)
        {
            _byId[p.Key] = p.Value;
        }

        _ordered = ordered;
        Revision = streamEvent.Revision;
        PartialResults = streamEvent.PartialResults;
        SuppliersTotal = streamEvent.SuppliersTotal;
        SuppliersAnswered = streamEvent.SuppliersAnswered;
        TotalMatched = streamEvent.TotalMatched;

        if (streamEvent.Complete)
        {
            IsComplete = true;
            var s = streamEvent.Summary!;
            Result = new AbedsSearchResult
            {
                Status = s.Status,
                ExecutionTimeMs = s.ExecutionTimeMs,
                CheckinDate = s.CheckinDate,
                CheckoutDate = s.CheckoutDate,
                Nights = s.Nights,
                Currency = s.Currency,
                Occupancy = s.Occupancy,
                TotalMatched = s.TotalMatched,
                Returned = ordered.Count,
                Limit = s.Limit,
                Offset = s.Offset,
                Sort = s.Sort,
                ResolvedDestination = s.ResolvedDestination,
                Facets = s.Facets,
                CandidateSet = s.CandidateSet,
                Properties = new List<AbedsPropertyAvailability>(ordered),
            };
        }
    }
}
