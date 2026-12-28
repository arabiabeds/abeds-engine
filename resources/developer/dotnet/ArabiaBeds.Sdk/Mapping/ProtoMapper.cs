using System.Text.Json;
using ArabiaBeds.Sdk.Models;
using Pb = ArabiaBeds.Sdk.Grpc;

namespace ArabiaBeds.Sdk.Mapping;

/// <summary>
/// Converts between the generated protobuf messages and the SDK's DTOs.
/// </summary>
/// <remarks>
/// This is the half of the SDK that does the gRPC-to-.NET translation. It is public because it
/// is useful on its own: a service that already holds protobuf messages (for instance one that
/// proxies the gRPC surface) can reuse these mappers instead of writing its own.
/// <para>
/// proto3 field presence is honoured in both directions: <c>distance_km</c>, <c>polygon</c>, the
/// filter bounds and the guest patch fields stay absent rather than defaulting to 0 / "" when the
/// server did not send them. Coordinates have no presence on the wire, so an unknown coordinate
/// arrives as 0 over gRPC (and as <c>null</c> over REST).
/// </para>
/// </remarks>
public static class ProtoMapper
{
    // ------------------------------------------------------------ common

    /// <summary>
    /// Turns a string the gRPC surface carries into a <see cref="JsonElement"/>: a value that is JSON
    /// (an object, array, ...) is parsed, anything else becomes a JSON string.
    /// </summary>
    /// <param name="value">The wire string.</param>
    /// <returns>The JSON value.</returns>
    public static JsonElement ToJson(string? value)
    {
        var text = value ?? "";
        var trimmed = text.TrimStart();
        if (trimmed.StartsWith('{') || trimmed.StartsWith('['))
        {
            try
            {
                using var doc = JsonDocument.Parse(text);
                return doc.RootElement.Clone();
            }
            catch (JsonException)
            {
                // Not JSON after all; fall through to a plain string.
            }
        }

        return JsonSerializer.SerializeToElement(text);
    }

    /// <summary>Maps an image message to its DTO.</summary>
    /// <param name="v">The protobuf image, may be <c>null</c>.</param>
    /// <returns>The DTO; an empty instance when <paramref name="v"/> is <c>null</c>.</returns>
    public static AbedsImage ToModel(Pb.Image? v) => v is null
        ? new AbedsImage()
        : new AbedsImage { Url = v.Url, Caption = v.Caption, Hero = v.Hero, Category = v.Category };

    /// <summary>Maps an amenity message to its DTO.</summary>
    /// <param name="v">The protobuf amenity, may be <c>null</c>.</param>
    /// <returns>The DTO.</returns>
    public static AbedsAmenity ToModel(Pb.Amenity? v) => v is null
        ? new AbedsAmenity()
        : new AbedsAmenity { Code = v.Code, Name = v.Name, Icon = v.Icon };

    /// <summary>Maps a guest message to its DTO.</summary>
    /// <param name="v">The protobuf guest, may be <c>null</c>.</param>
    /// <returns>The DTO.</returns>
    public static AbedsGuest ToModel(Pb.Guest? v) => v is null
        ? new AbedsGuest()
        : new AbedsGuest
        {
            FirstName = v.FirstName, LastName = v.LastName, Email = v.Email, Phone = v.Phone,
            Title = string.IsNullOrEmpty(v.Title) ? null : v.Title,
            BirthDate = string.IsNullOrEmpty(v.BirthDate) ? null : v.BirthDate,
        };

    /// <summary>Maps a guest DTO to its protobuf message.</summary>
    /// <param name="v">The DTO, may be <c>null</c>.</param>
    /// <returns>The protobuf message.</returns>
    public static Pb.Guest ToProto(AbedsGuest? v) => new()
    {
        FirstName = v?.FirstName ?? "",
        LastName = v?.LastName ?? "",
        Email = v?.Email ?? "",
        Phone = v?.Phone ?? "",
        Title = v?.Title ?? "",
        BirthDate = v?.BirthDate ?? "",
    };

    /// <summary>Maps a guest patch DTO to its protobuf message, keeping absent fields absent.</summary>
    /// <param name="v">The patch.</param>
    /// <returns>The protobuf message.</returns>
    public static Pb.GuestPatch ToProto(AbedsGuestPatch v)
    {
        var patch = new Pb.GuestPatch();
        if (v.FirstName is not null)
        {
            patch.FirstName = v.FirstName;
        }

        if (v.LastName is not null)
        {
            patch.LastName = v.LastName;
        }

        if (v.Email is not null)
        {
            patch.Email = v.Email;
        }

        if (v.Phone is not null)
        {
            patch.Phone = v.Phone;
        }

        return patch;
    }

    // ------------------------------------------------------------ content

    /// <summary>Maps a property summary message to its DTO.</summary>
    /// <param name="v">The protobuf summary.</param>
    /// <returns>The DTO.</returns>
    public static AbedsPropertySummary ToModel(Pb.PropertySummary v) => new()
    {
        PropertyId = v.PropertyId,
        Name = v.Name,
        CategoryId = v.CategoryId,
        CategoryName = v.CategoryName,
        Address = v.Address,
        City = v.City,
        StateProvince = v.StateProvince,
        PostalCode = v.PostalCode,
        CountryCode = v.CountryCode,
        Latitude = v.Latitude,
        Longitude = v.Longitude,
        StarRating = v.StarRating,
        HeroImage = v.HeroImage,
        Phone = v.Phone,
        CheckinBegin = v.CheckinBegin,
        CheckinEnd = v.CheckinEnd,
        CheckoutTime = v.CheckoutTime,
        ChainName = v.ChainName,
        BrandName = v.BrandName,
    };

    /// <summary>Maps a room detail message to its DTO.</summary>
    /// <param name="v">The protobuf room.</param>
    /// <returns>The DTO.</returns>
    public static AbedsRoomDetail ToModel(Pb.RoomDetail v) => new()
    {
        RoomId = v.RoomId,
        Name = v.Name,
        Overview = v.Overview,
        BedGroup = v.BedGroup,
        BedSummary = v.BedSummary,
        MaxOccupancy = v.MaxOccupancy,
        MaxAdults = v.MaxAdults,
        MaxChildren = v.MaxChildren,
        AreaSqM = v.AreaSqM,
        AreaSqFt = v.AreaSqFt,
        RoomCategory = v.RoomCategory,
        ViewType = v.ViewType,
        BathroomType = v.BathroomType,
        Amenities = v.Amenities.Select(ToModel).ToList(),
        Tags = v.Tags.ToList(),
        Images = v.Images.Select(ToModel).ToList(),
    };

    /// <summary>Maps a property detail message to its DTO.</summary>
    /// <param name="v">The protobuf detail.</param>
    /// <returns>The DTO.</returns>
    public static AbedsPropertyDetail ToModel(Pb.PropertyDetail v) => new()
    {
        PropertyId = v.PropertyId,
        Name = v.Name,
        CategoryId = v.CategoryId,
        CategoryName = v.CategoryName,
        Address = v.Address,
        City = v.City,
        StateProvince = v.StateProvince,
        PostalCode = v.PostalCode,
        CountryCode = v.CountryCode,
        Latitude = v.Latitude,
        Longitude = v.Longitude,
        StarRating = v.StarRating,
        HeroImage = v.HeroImage,
        Phone = v.Phone,
        CheckinBegin = v.CheckinBegin,
        CheckinEnd = v.CheckinEnd,
        CheckoutTime = v.CheckoutTime,
        ChainName = v.ChainName,
        BrandName = v.BrandName,
        Images = v.Images.Select(ToModel).ToList(),
        Amenities = v.Amenities.Select(ToModel).ToList(),
        Themes = v.Themes.ToList(),
        PropertyTags = v.PropertyTags.ToList(),
        Rooms = v.Rooms.Select(ToModel).ToList(),
        CheckinInstructions = v.CheckinInstructions,
        Policies = v.Policies.ToDictionary(kv => kv.Key, kv => ToJson(kv.Value)),
        Fees = v.Fees.ToDictionary(kv => kv.Key, kv => ToJson(kv.Value)),
        SpokenLanguages = v.SpokenLanguages.ToList(),
        ExecutionTimeMs = v.ExecutionTimeMs,
        Checkin = v.Checkin is null
            ? new AbedsCheckinTerms()
            : new AbedsCheckinTerms
            {
                BeginTime = v.Checkin.BeginTime,
                EndTime = v.Checkin.EndTime,
                MinAge = v.Checkin.MinAge > 0 ? v.Checkin.MinAge : null,
                Instructions = v.Checkin.Instructions.ToList(),
                SpecialInstructions = v.Checkin.SpecialInstructions.ToList(),
            },
        Checkout = v.Checkout is null
            ? new AbedsCheckoutTerms()
            : new AbedsCheckoutTerms { Time = v.Checkout.Time, Instructions = v.Checkout.Instructions.ToList() },
    };

    /// <summary>Maps a property list response to its DTO.</summary>
    /// <param name="v">The protobuf response.</param>
    /// <returns>The DTO.</returns>
    public static AbedsPropertyPage ToModel(Pb.ListPropertiesResponse v) => new()
    {
        Total = v.Total,
        Returned = v.Returned,
        Limit = v.Limit,
        Offset = v.Offset,
        Properties = v.Properties.Select(ToModel).ToList(),
    };

    /// <summary>Maps a room list response to its DTO.</summary>
    /// <param name="v">The protobuf response.</param>
    /// <returns>The DTO.</returns>
    public static AbedsRoomList ToModel(Pb.ListRoomsResponse v) => new()
    {
        PropertyId = v.PropertyId,
        Total = v.Total,
        Returned = v.Returned,
        Rooms = v.Rooms.Select(ToModel).ToList(),
    };

    /// <summary>Maps the stats message to its DTO.</summary>
    /// <param name="v">The protobuf stats.</param>
    /// <returns>The DTO.</returns>
    public static AbedsStats ToModel(Pb.Stats v) => new()
    {
        TotalProperties = v.TotalProperties,
        TotalRooms = v.TotalRooms,
        TotalRoomTags = v.TotalRoomTags,
        TotalRegions = v.TotalRegions,
        TotalHotelMappings = v.TotalHotelMappings,
        TotalBookings = v.TotalBookings,
    };

    /// <summary>Maps a property query DTO to its protobuf request.</summary>
    /// <param name="q">The query, may be <c>null</c>.</param>
    /// <returns>The protobuf request.</returns>
    public static Pb.ListPropertiesRequest ToProto(AbedsPropertyQuery? q)
    {
        var req = new Pb.ListPropertiesRequest();
        if (q is null)
        {
            return req;
        }

        if (q.Ids is not null)
        {
            req.Ids.AddRange(q.Ids);
        }

        req.Q = q.Q ?? "";
        req.City = q.City ?? "";
        req.CountryCode = q.CountryCode ?? "";
        if (q.StarMin.HasValue)
        {
            req.StarMin = q.StarMin.Value;
        }

        if (q.StarMax.HasValue)
        {
            req.StarMax = q.StarMax.Value;
        }

        req.Limit = q.Limit;
        req.Offset = q.Offset;
        return req;
    }

    // ------------------------------------------------------------ geography

    /// <summary>Maps a region message to its DTO.</summary>
    /// <param name="v">The protobuf region.</param>
    /// <returns>The DTO.</returns>
    public static AbedsRegion ToModel(Pb.Region v) => new()
    {
        RegionId = v.RegionId,
        Type = v.Type,
        Name = v.Name,
        NameFull = v.NameFull,
        CountryCode = v.CountryCode,
        CountrySubdivisionCode = v.CountrySubdivisionCode,
        IataAirportCode = v.IataAirportCode,
        CenterLatitude = v.CenterLatitude,
        CenterLongitude = v.CenterLongitude,
        PropertyCount = v.PropertyCount,
    };

    /// <summary>Maps a region detail message to its DTO.</summary>
    /// <param name="v">The protobuf detail.</param>
    /// <returns>The DTO.</returns>
    public static AbedsRegionDetail ToModel(Pb.RegionDetail v) => new()
    {
        RegionId = v.RegionId,
        Type = v.Type,
        Name = v.Name,
        NameFull = v.NameFull,
        CountryCode = v.CountryCode,
        CountrySubdivisionCode = v.CountrySubdivisionCode,
        IataAirportCode = v.IataAirportCode,
        CenterLatitude = v.CenterLatitude,
        CenterLongitude = v.CenterLongitude,
        PropertyCount = v.PropertyCount,
        Polygon = v.HasPolygon && !string.IsNullOrWhiteSpace(v.Polygon) ? ToJson(v.Polygon) : null,
        PropertyIds = v.PropertyIds.ToList(),
        Ancestors = v.Ancestors.Select(a => new AbedsRegionAncestor { Id = a.RegionId, Type = a.Type }).ToList(),
    };

    /// <summary>Maps a region list response to its DTO.</summary>
    /// <param name="v">The protobuf response.</param>
    /// <returns>The DTO.</returns>
    public static AbedsRegionPage ToModel(Pb.ListRegionsResponse v) => new()
    {
        Total = v.Total,
        Returned = v.Returned,
        Limit = v.Limit,
        Offset = v.Offset,
        Regions = v.Regions.Select(ToModel).ToList(),
    };

    /// <summary>Maps an autocomplete item to its DTO.</summary>
    /// <param name="v">The protobuf item.</param>
    /// <returns>The DTO.</returns>
    public static AbedsAutocompleteItem ToModel(Pb.AutocompleteItem v) => new()
    {
        Type = v.Type,
        Id = v.Id,
        Label = v.Label,
        Sublabel = v.Sublabel,
        CountryCode = v.CountryCode,
        Latitude = v.Latitude,
        Longitude = v.Longitude,
        PropertyCount = v.PropertyCount,
    };

    /// <summary>Maps an autocomplete response to its DTO.</summary>
    /// <param name="v">The protobuf response.</param>
    /// <returns>The DTO.</returns>
    public static AbedsAutocompleteResult ToModel(Pb.AutocompleteResponse v) =>
        new() { Items = v.Items.Select(ToModel).ToList() };

    /// <summary>Maps a region query DTO to its protobuf request.</summary>
    /// <param name="q">The query, may be <c>null</c>.</param>
    /// <returns>The protobuf request.</returns>
    public static Pb.ListRegionsRequest ToProto(AbedsRegionQuery? q)
    {
        var req = new Pb.ListRegionsRequest();
        if (q is null)
        {
            return req;
        }

        req.Q = q.Q ?? "";
        if (q.Type is not null)
        {
            req.Type.AddRange(q.Type);
        }

        req.CountryCode = q.CountryCode ?? "";
        req.Limit = q.Limit;
        req.Offset = q.Offset;
        return req;
    }

    // ------------------------------------------------------------ search

    /// <summary>Maps a search request DTO to its protobuf message.</summary>
    /// <param name="r">The search request.</param>
    /// <returns>The protobuf request.</returns>
    public static Pb.SearchRequest ToProto(AbedsSearchRequest r)
    {
        var req = new Pb.SearchRequest
        {
            Checkin = r.Checkin ?? "",
            Checkout = r.Checkout ?? "",
            Occupancy = r.Occupancy,
            Rooms = r.Rooms,
            Currency = r.Currency ?? "",
            Destination = r.Destination ?? "",
            RegionId = r.RegionId ?? "",
            Sort = r.Sort ?? "",
            Limit = r.Limit,
            Offset = r.Offset,
            ChildrenAges = { r.ChildrenAges ?? new List<int>() },
            // The partner search always answers the best rate per room, exactly as the REST
            // /client/v1/search endpoints do.
            ShowBestRateOnly = true,
        };

        if (r.PropertyIds is not null)
        {
            req.PropertyIds.AddRange(r.PropertyIds);
        }

        if (r.Geo is not null)
        {
            req.Geo = new Pb.GeoPoint
            {
                Latitude = r.Geo.Latitude,
                Longitude = r.Geo.Longitude,
                RadiusKm = r.Geo.RadiusKm,
            };
        }

        if (r.Filters is not null)
        {
            req.Filters = ToProto(r.Filters);
        }

        return req;
    }

    /// <summary>Maps search filters to their protobuf message, keeping absent bounds absent.</summary>
    /// <param name="f">The filters.</param>
    /// <returns>The protobuf message.</returns>
    public static Pb.SearchFilters ToProto(AbedsSearchFilters f)
    {
        var filters = new Pb.SearchFilters
        {
            CountryCode = f.CountryCode ?? "",
            City = f.City ?? "",
            NameContains = f.NameContains ?? "",
        };

        if (f.PriceMin.HasValue)
        {
            filters.PriceMin = f.PriceMin.Value;
        }

        if (f.PriceMax.HasValue)
        {
            filters.PriceMax = f.PriceMax.Value;
        }

        if (f.StarMin.HasValue)
        {
            filters.StarMin = f.StarMin.Value;
        }

        if (f.StarMax.HasValue)
        {
            filters.StarMax = f.StarMax.Value;
        }

        if (f.RefundableOnly.HasValue)
        {
            filters.RefundableOnly = f.RefundableOnly.Value;
        }

        if (f.BreakfastIncluded.HasValue)
        {
            filters.BreakfastIncluded = f.BreakfastIncluded.Value;
        }

        if (f.Category is not null)
        {
            filters.Category.AddRange(f.Category);
        }

        if (f.BoardTypes is not null)
        {
            filters.BoardTypes.AddRange(f.BoardTypes);
        }

        if (f.Refundability is not null)
        {
            filters.Refundability.AddRange(f.Refundability);
        }

        if (f.Amenities is not null)
        {
            filters.Amenities.AddRange(f.Amenities);
        }

        if (f.Themes is not null)
        {
            filters.Themes.AddRange(f.Themes);
        }

        if (f.Tags is not null)
        {
            filters.Tags.AddRange(f.Tags);
        }

        if (f.RoomTags is not null)
        {
            filters.RoomTags.AddRange(f.RoomTags);
        }

        return filters;
    }

    /// <summary>Maps a rate plan message to its DTO.</summary>
    /// <param name="v">The protobuf rate plan.</param>
    /// <returns>The DTO.</returns>
    public static AbedsRatePlan ToModel(Pb.RatePlan v) => new()
    {
        // rate_id is the quotable id; the deprecated offer_id carries the same value and is only
        // read when an older server left rate_id empty.
        RateId = string.IsNullOrEmpty(v.RateId) ? v.OfferId : v.RateId,
        Name = v.Name,
        Refundable = v.Refundable,
        Refundability = v.Refundability,
        CancellationPolicy = v.CancellationPolicy,
        CancelDeadline = v.CancelDeadline,
        CancelPenalties = v.CancelPenalties.Select(p => new AbedsCancelPenalty
        {
            Start = p.Start,
            End = p.End,
            Amount = p.Amount,
            Percent = p.Percent,
            Nights = p.Nights,
            Currency = p.Currency,
        }).ToList(),
        NightlyRate = v.NightlyRate,
        TotalRate = v.TotalRate,
        Currency = v.Currency,
        TaxesAndFees = v.TaxesAndFees,
        TotalWithTaxes = v.TotalWithTaxes,
        TaxLines = ToModel(v.TaxLines),
        DueAtProperty = v.DueAtProperty,
        IncludesBreakfast = v.IncludesBreakfast,
        IncludesWifi = v.IncludesWifi,
        BoardType = v.BoardType,
        BoardName = v.BoardName,
        PaymentType = v.PaymentType,
        BedType = v.BedType,
        BedOptions = v.BedOptions.Select(b => new AbedsBedOption { RateId = b.RateId, Description = b.Description }).ToList(),
    };

    /// <summary>Maps a room availability message to its DTO.</summary>
    /// <param name="v">The protobuf room.</param>
    /// <returns>The DTO.</returns>
    public static AbedsRoomAvailability ToModel(Pb.RoomAvailability v) => new()
    {
        RoomId = v.RoomId,
        Name = v.Name,
        BedSummary = v.BedSummary,
        MaxOccupancy = v.MaxOccupancy,
        RoomCategory = v.RoomCategory,
        Images = v.Images.Select(ToModel).ToList(),
        Amenities = v.Amenities.Select(ToModel).ToList(),
        Tags = v.Tags.ToList(),
        Rates = v.Rates.Select(ToModel).ToList(),
    };

    /// <summary>Maps a priced property message to its DTO.</summary>
    /// <param name="v">The protobuf property.</param>
    /// <returns>The DTO.</returns>
    public static AbedsPropertyAvailability ToModel(Pb.PropertyAvailability v) => new()
    {
        PropertyId = v.PropertyId,
        Name = v.Name,
        City = v.City,
        CountryCode = v.CountryCode,
        Address = v.Address,
        StarRating = v.StarRating,
        CategoryName = v.CategoryName,
        ImageUrl = v.ImageUrl,
        Images = v.Images.Select(ToModel).ToList(),
        Latitude = v.Latitude,
        Longitude = v.Longitude,
        DistanceKm = v.HasDistanceKm ? v.DistanceKm : null,
        MinRatePerNight = v.MinRatePerNight,
        TotalAmount = v.TotalAmount,
        Currency = v.Currency,
        Refundable = v.Refundable,
        Amenities = v.Amenities.Select(ToModel).ToList(),
        Themes = v.Themes.ToList(),
        PropertyTags = v.PropertyTags.ToList(),
        RoomTags = v.RoomTags.ToList(),
        Rooms = v.Rooms.Select(ToModel).ToList(),
    };

    /// <summary>Maps facet counts to their DTO.</summary>
    /// <param name="v">The protobuf facets, may be <c>null</c>.</param>
    /// <returns>The DTO.</returns>
    public static AbedsFacets ToModel(Pb.Facets? v)
    {
        if (v is null)
        {
            return new AbedsFacets();
        }

        return new AbedsFacets
        {
            Amenities = v.Amenities.Select(ToModel).ToList(),
            Themes = v.Themes.Select(ToModel).ToList(),
            Tags = v.Tags.Select(ToModel).ToList(),
            Categories = v.Categories.Select(ToModel).ToList(),
            RoomTags = v.RoomTags.Select(ToModel).ToList(),
            BoardTypes = v.BoardTypes.Select(ToModel).ToList(),
            Refundability = v.Refundability.Select(ToModel).ToList(),
            Price = ToModel(v.Price),
            Star = ToModel(v.Star),
        };
    }

    /// <summary>Maps a facet bucket to its DTO.</summary>
    /// <param name="v">The protobuf bucket.</param>
    /// <returns>The DTO.</returns>
    public static AbedsFacetValue ToModel(Pb.FacetValue v) => new() { Value = v.Value, Count = v.Count };

    /// <summary>Maps the bounded-pool report to its DTO.</summary>
    /// <param name="v">The protobuf candidate set, may be <c>null</c>.</param>
    /// <returns>The DTO; an empty instance when the server sent none.</returns>
    public static AbedsCandidateSet ToModel(Pb.CandidateSet? v) => v is null
        ? new AbedsCandidateSet()
        : new AbedsCandidateSet { Examined = v.Examined, Cap = v.Cap, Truncated = v.Truncated };

    /// <summary>Maps a facet range to its DTO.</summary>
    /// <param name="v">The protobuf range, may be <c>null</c>.</param>
    /// <returns>The DTO.</returns>
    public static AbedsFacetRange ToModel(Pb.FacetRange? v) => v is null
        ? new AbedsFacetRange()
        : new AbedsFacetRange { Min = v.Min, Max = v.Max };

    /// <summary>Maps a search response to its DTO.</summary>
    /// <param name="v">The protobuf response.</param>
    /// <returns>The DTO.</returns>
    public static AbedsSearchResult ToModel(Pb.SearchResponse v) => new()
    {
        Status = v.Status,
        ExecutionTimeMs = v.ExecutionTimeMs,
        CheckinDate = v.CheckinDate,
        CheckoutDate = v.CheckoutDate,
        Nights = v.Nights,
        Currency = v.Currency,
        Occupancy = v.Occupancy,
        TotalMatched = v.TotalMatched,
        Returned = v.Returned,
        Limit = v.Limit,
        Offset = v.Offset,
        Sort = v.Sort,
        ResolvedDestination = v.ResolvedDestination is null
            ? new AbedsResolvedDestination()
            : new AbedsResolvedDestination
            {
                Kind = v.ResolvedDestination.Kind,
                Label = v.ResolvedDestination.Label,
                RegionId = v.ResolvedDestination.RegionId,
            },
        Facets = ToModel(v.Facets),
        CandidateSet = ToModel(v.CandidateSet),
        Properties = v.Properties.Select(ToModel).ToList(),
    };

    /// <summary>Maps one progressive-search revision to its DTO.</summary>
    /// <param name="v">The protobuf event.</param>
    /// <returns>The DTO; <see cref="AbedsSearchStreamEvent.Summary"/> is <c>null</c> when the server sent none.</returns>
    public static AbedsSearchStreamEvent ToModel(Pb.SearchStreamEvent v) => new()
    {
        Revision = v.Revision,
        Complete = v.Complete,
        PartialResults = v.PartialResults,
        Properties = v.Properties.Select(ToModel).ToList(),
        RemovedPropertyIds = v.RemovedPropertyIds.ToList(),
        OrderedPropertyIds = v.OrderedPropertyIds.ToList(),
        Summary = v.Summary is null ? null : ToModel(v.Summary),
        SuppliersTotal = v.SuppliersTotal,
        SuppliersAnswered = v.SuppliersAnswered,
        TotalMatched = v.TotalMatched,
    };

    // ------------------------------------------------------------ bookings

    /// <summary>Maps a booking message to its DTO.</summary>
    /// <param name="v">The protobuf booking, may be <c>null</c>.</param>
    /// <returns>The DTO.</returns>
    public static AbedsBooking ToModel(Pb.Booking? v)
    {
        if (v is null)
        {
            return new AbedsBooking();
        }

        return new AbedsBooking
        {
            BookingId = v.BookingId,
            ItineraryId = v.ItineraryId,
            PropertyId = v.PropertyId,
            PropertyName = v.PropertyName,
            RoomId = v.RoomId,
            RoomName = v.RoomName,
            CheckinDate = v.CheckinDate,
            CheckoutDate = v.CheckoutDate,
            Nights = v.Nights,
            Occupancy = v.Occupancy,
            Status = v.Status,
            TotalAmount = v.TotalAmount,
            Currency = v.Currency,
            Refundable = v.Refundable,
            Guest = ToModel(v.Guest),
            SpecialInstructions = v.SpecialInstructions,
            Hcn = v.Hcn,
            CreatedAt = v.CreatedAt,
            UpdatedAt = v.UpdatedAt,
            TaxLines = ToModel(v.TaxLines),
            DueAtProperty = v.DueAtProperty,
            Remarks = v.Remarks.ToList(),
            TermsLinks = ToModel(v.TermsLinks),
            Rooms = v.Rooms.Select(ToModel).ToList(),
            ActiveTotalAmount = v.HasActiveTotalAmount ? v.ActiveTotalAmount : null,
        };
    }

    /// <summary>Maps one booked room to its DTO, honouring the presence of the cancelled-room figures.</summary>
    /// <param name="v">The protobuf booking room.</param>
    /// <returns>The DTO.</returns>
    public static AbedsBookingRoom ToModel(Pb.BookingRoom v) => new()
    {
        RoomIndex = v.RoomIndex,
        RoomId = v.RoomId,
        RoomName = v.RoomName,
        RateId = v.RateId,
        BoardType = v.BoardType,
        BedType = v.BedType,
        Adults = v.Adults,
        ChildrenAges = v.ChildrenAges.ToList(),
        TotalAmount = v.TotalAmount,
        Refundable = v.Refundable,
        Status = v.Status.Length > 0 ? v.Status : null,
        CancelledAt = v.CancelledAt.Length > 0 ? v.CancelledAt : null,
        RefundAmount = v.HasRefundAmount ? v.RefundAmount : null,
        PenaltyAmount = v.HasPenaltyAmount ? v.PenaltyAmount : null,
    };

    /// <summary>Maps tax line messages to their DTOs, the local figure included.</summary>
    /// <param name="lines">The protobuf tax lines.</param>
    /// <returns>The DTOs, in order.</returns>
    public static List<AbedsTaxLine> ToModel(IEnumerable<Pb.TaxLine> lines) => lines.Select(l => new AbedsTaxLine
    {
        Kind = l.Kind,
        Name = l.Name,
        Description = l.Description,
        Amount = l.Amount,
        Currency = l.Currency,
        Included = l.Included,
        LocalAmount = l.LocalAmount,
        LocalCurrency = l.LocalCurrency,
        Type = l.Type,
        Category = l.Category,
    }).ToList();

    /// <summary>Maps terms link messages to their DTOs.</summary>
    /// <param name="links">The protobuf terms links.</param>
    /// <returns>The DTOs, in order.</returns>
    public static List<AbedsTermsLink> ToModel(IEnumerable<Pb.TermsLink> links) => links.Select(l => new AbedsTermsLink
    {
        Type = l.Type,
        Label = l.Label,
        Url = l.Url,
    }).ToList();

    /// <summary>Maps a quote request DTO to its protobuf message.</summary>
    /// <param name="r">The quote request.</param>
    /// <returns>The protobuf request.</returns>
    public static Pb.QuoteRequest ToProto(AbedsQuoteRequest r) => new()
    {
        RateId = r.RateId ?? "",
        Currency = r.Currency ?? "",
        PropertyId = r.PropertyId ?? "",
        RoomId = r.RoomId ?? "",
        Checkin = r.Checkin ?? "",
        Checkout = r.Checkout ?? "",
        Occupancy = r.Occupancy ?? 0,
    };

    /// <summary>Maps a quote response to its DTO.</summary>
    /// <param name="v">The protobuf response.</param>
    /// <returns>The DTO.</returns>
    public static AbedsQuote ToModel(Pb.QuoteResponse v) => new()
    {
        PrebookToken = string.IsNullOrEmpty(v.PrebookToken) ? v.HoldToken : v.PrebookToken,
        HoldToken = v.HoldToken,
        ExpiresInSec = v.ExpiresInSec,
        ExpiresAt = v.ExpiresAt,
        PropertyId = v.PropertyId,
        RoomId = v.RoomId,
        RateId = v.RateId,
        NightlyRate = v.NightlyRate,
        TotalRate = v.TotalRate,
        Currency = v.Currency,
        DisplayTotalRate = v.DisplayTotalRate,
        DisplayCurrency = v.DisplayCurrency,
        Refundable = v.Refundable,
        CancellationPolicy = v.CancellationPolicy,
        TestMode = v.HoldToken.StartsWith("TEST-HOLD-", StringComparison.Ordinal),
        ExecutionTimeMs = v.ExecutionTimeMs,
        TaxLines = ToModel(v.TaxLines),
        TaxesAndFees = v.TaxesAndFees,
        DueAtProperty = v.DueAtProperty,
        TotalWithTaxes = v.TotalWithTaxes,
        Remarks = v.Remarks.ToList(),
        TermsLinks = ToModel(v.TermsLinks),
        BedType = v.BedType,
    };

    /// <summary>Maps a booking creation request DTO to its protobuf message.</summary>
    /// <param name="r">The booking request.</param>
    /// <returns>The protobuf request.</returns>
    public static Pb.CreateBookingRequest ToProto(AbedsCreateBookingRequest r) => new()
    {
        HoldToken = r.HoldToken ?? "",
        PrebookToken = r.PrebookToken ?? "",
        Guest = ToProto(r.Guest),
        SpecialInstructions = r.SpecialInstructions ?? "",
    };

    /// <summary>Maps a booking creation response to its DTO.</summary>
    /// <param name="v">The protobuf response.</param>
    /// <returns>The DTO.</returns>
    public static AbedsCreateBookingResult ToModel(Pb.CreateBookingResponse v) => new()
    {
        Success = v.Success,
        TestMode = v.TestMode,
        ItineraryId = v.ItineraryId,
        BookingId = v.BookingId,
        Status = v.Status,
        ExecutionTimeMs = v.ExecutionTimeMs,
        Booking = ToModel(v.Booking),
        Message = v.Message,
    };

    /// <summary>Maps a booking query DTO to its protobuf request.</summary>
    /// <param name="q">The query, may be <c>null</c>.</param>
    /// <returns>The protobuf request.</returns>
    public static Pb.ListBookingsRequest ToProto(AbedsBookingQuery? q)
    {
        var req = new Pb.ListBookingsRequest();
        if (q is null)
        {
            return req;
        }

        req.Status = q.Status ?? "";
        req.PropertyId = q.PropertyId ?? "";
        req.ItineraryId = q.ItineraryId ?? "";
        req.Email = q.Email ?? "";
        req.CheckinFrom = q.CheckinFrom ?? "";
        req.CheckinTo = q.CheckinTo ?? "";
        req.Limit = q.Limit;
        req.Offset = q.Offset;
        req.Sort = q.Sort ?? "";
        return req;
    }

    /// <summary>Maps a booking list response to its DTO.</summary>
    /// <param name="v">The protobuf response.</param>
    /// <returns>The DTO.</returns>
    public static AbedsBookingPage ToModel(Pb.ListBookingsResponse v) => new()
    {
        Total = v.Total,
        Returned = v.Returned,
        Limit = v.Limit,
        Offset = v.Offset,
        Bookings = v.Bookings.Select(b => ToModel(b)).ToList(),
    };

    /// <summary>Maps a booking patch DTO to its protobuf request.</summary>
    /// <param name="r">The patch.</param>
    /// <returns>The protobuf request.</returns>
    public static Pb.UpdateBookingRequest ToProto(AbedsUpdateBookingRequest r)
    {
        var req = new Pb.UpdateBookingRequest { ItineraryId = r.ItineraryId ?? "" };
        if (r.Guest is not null)
        {
            req.Guest = ToProto(r.Guest);
        }

        if (r.SpecialInstructions is not null)
        {
            req.SpecialInstructions = r.SpecialInstructions;
        }

        return req;
    }

    /// <summary>Maps a booking patch response to its DTO.</summary>
    /// <param name="v">The protobuf response.</param>
    /// <returns>The DTO.</returns>
    public static AbedsUpdateBookingResult ToModel(Pb.UpdateBookingResponse v) => new()
    {
        Success = v.Success,
        TestMode = v.TestMode,
        ItineraryId = v.ItineraryId,
        ExecutionTimeMs = v.ExecutionTimeMs,
        Booking = ToModel(v.Booking),
        Message = v.Message,
    };

    /// <summary>Maps a cancellation response to its DTO.</summary>
    /// <param name="v">The protobuf response.</param>
    /// <returns>The DTO.</returns>
    public static AbedsCancelBookingResult ToModel(Pb.CancelBookingResponse v) => new()
    {
        Success = v.Success,
        TestMode = v.TestMode,
        ItineraryId = v.ItineraryId,
        Status = v.Status,
        RefundAmount = v.RefundAmount,
        Currency = v.Currency,
        Message = v.Message,
        PenaltyAmount = v.HasPenaltyAmount ? v.PenaltyAmount : null,
        CancelledRoomIndexes = v.CancelledRoomIndexes.ToList(),
        Rooms = v.Rooms.Select(r => new AbedsRoomCancellation
        {
            RoomIndex = r.RoomIndex,
            Status = r.Status,
            RefundAmount = r.RefundAmount,
            PenaltyAmount = r.PenaltyAmount,
            AlreadyCancelled = r.AlreadyCancelled,
            CancelledAt = r.CancelledAt,
        }).ToList(),
        PartiallyCancelled = v.PartiallyCancelled,
        ActiveRoomCount = v.HasActiveRoomCount ? v.ActiveRoomCount : null,
        ActiveTotalAmount = v.HasActiveTotalAmount ? v.ActiveTotalAmount : null,
    };

    /// <summary>Maps a cancellation penalty quote to its DTO.</summary>
    /// <param name="v">The protobuf response.</param>
    /// <returns>The DTO.</returns>
    public static AbedsCancelPenalties ToModel(Pb.CancelPenaltiesResponse v) => new()
    {
        ItineraryId = v.ItineraryId,
        Currency = v.Currency,
        PenaltyAmount = v.PenaltyAmount,
        RefundAmount = v.RefundAmount,
        IsFreeCancellation = v.IsFreeCancellation,
        CancelDeadline = v.CancelDeadline,
        ExecutionTimeMs = v.ExecutionTimeMs,
        Message = v.Message,
        RoomIndexes = v.RoomIndexes.ToList(),
        Rooms = v.Rooms.Select(r => new AbedsRoomPenalty
        {
            RoomIndex = r.RoomIndex,
            PenaltyAmount = r.PenaltyAmount,
            RefundAmount = r.RefundAmount,
            IsFreeCancellation = r.IsFreeCancellation,
            CancelDeadline = r.CancelDeadline,
            AlreadyCancelled = r.AlreadyCancelled,
        }).ToList(),
    };

    /// <summary>Maps one published property note to its DTO.</summary>
    /// <param name="v">The protobuf note.</param>
    /// <returns>The DTO.</returns>
    public static AbedsPropertyNotification ToModel(Pb.PropertyNotification v) => new()
    {
        NotificationId = v.NotificationId,
        Type = v.Type,
        Title = v.Title,
        Content = v.Content,
        IssuedAt = v.IssuedAt,
    };

    /// <summary>Maps the property notifications of one itinerary to their DTO.</summary>
    /// <param name="v">The protobuf response.</param>
    /// <returns>The DTO.</returns>
    public static AbedsBookingNotificationList ToModel(Pb.GetBookingNotificationsResponse v) => new()
    {
        ItineraryId = v.ItineraryId,
        ExecutionTimeMs = v.ExecutionTimeMs,
        Notifications = v.Notifications.Select(ToModel).ToList(),
    };

    // ------------------------------------------------------------ messaging

    /// <summary>Maps a message to its DTO.</summary>
    /// <param name="v">The protobuf message, may be <c>null</c>.</param>
    /// <returns>The DTO.</returns>
    public static AbedsMessage ToModel(Pb.Message? v)
    {
        if (v is null)
        {
            return new AbedsMessage();
        }

        return new AbedsMessage
        {
            MessageId = v.MessageId,
            ItineraryId = v.ItineraryId,
            SenderType = v.SenderType,
            SenderName = v.SenderName,
            MessageText = v.MessageText,
            Category = v.Category,
            CreatedAt = v.CreatedAt,
        };
    }

    /// <summary>Maps a message thread response to its DTO.</summary>
    /// <param name="v">The protobuf response.</param>
    /// <returns>The DTO.</returns>
    public static AbedsMessageList ToModel(Pb.ListMessagesResponse v) => new()
    {
        ItineraryId = v.ItineraryId,
        TotalMessages = v.TotalMessages,
        Messages = v.Messages.Select(m => ToModel(m)).ToList(),
    };

    /// <summary>Maps a send-message request DTO to its protobuf message.</summary>
    /// <param name="r">The request.</param>
    /// <returns>The protobuf request.</returns>
    public static Pb.SendMessageRequest ToProto(AbedsSendMessageRequest r) => new()
    {
        ItineraryId = r.ItineraryId ?? "",
        MessageText = r.MessageText ?? "",
        Category = r.Category ?? "",
        SenderType = r.SenderType ?? "",
        SenderName = r.SenderName ?? "",
    };

    /// <summary>Maps a send-message response to its DTO.</summary>
    /// <param name="v">The protobuf response.</param>
    /// <returns>The DTO.</returns>
    public static AbedsSendMessageResult ToModel(Pb.SendMessageResponse v) => new()
    {
        Success = v.Success,
        TestMode = v.TestMode,
        MessageId = v.MessageId,
        ItineraryId = v.ItineraryId,
        Message = ToModel(v.Message),
        AutoReply = v.AutoReply is null ? null : ToModel(v.AutoReply),
    };

    // ------------------------------------------------------------ webhooks

    /// <summary>Maps a notification message to its DTO.</summary>
    /// <param name="v">The protobuf notification.</param>
    /// <returns>The DTO.</returns>
    public static AbedsNotification ToModel(Pb.Notification v) => new()
    {
        NotificationId = v.NotificationId,
        ItineraryId = v.ItineraryId,
        EventType = v.EventType,
        Endpoint = v.Endpoint,
        Status = v.Status,
        PropertyHcn = v.PropertyHcn,
        CreatedAt = v.CreatedAt,
        RawPayload = string.IsNullOrWhiteSpace(v.RawPayload) ? null : ToJson(v.RawPayload),
        Headers = v.Headers.ToDictionary(kv => kv.Key, kv => new List<string> { kv.Value }),
    };

    /// <summary>Maps a notification query DTO to its protobuf request.</summary>
    /// <param name="q">The query, may be <c>null</c>.</param>
    /// <returns>The protobuf request.</returns>
    public static Pb.ListNotificationsRequest ToProto(AbedsNotificationQuery? q)
    {
        var req = new Pb.ListNotificationsRequest();
        if (q is null)
        {
            return req;
        }

        req.EventType = q.EventType ?? "";
        req.ItineraryId = q.ItineraryId ?? "";
        req.Endpoint = q.Endpoint ?? "";
        req.Status = q.Status ?? "";
        req.Limit = q.Limit;
        req.Offset = q.Offset;
        return req;
    }

    /// <summary>Maps a notification list response to its DTO.</summary>
    /// <param name="v">The protobuf response.</param>
    /// <returns>The DTO.</returns>
    public static AbedsNotificationPage ToModel(Pb.ListNotificationsResponse v) => new()
    {
        Total = v.Total,
        Returned = v.Returned,
        Limit = v.Limit,
        Offset = v.Offset,
        Notifications = v.Notifications.Select(ToModel).ToList(),
    };
}
