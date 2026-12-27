namespace ArabiaBeds.Sdk.Models;

/// <summary>A stored booking.</summary>
public sealed class AbedsBooking
{
    /// <summary>Booking id, <c>ABD-BKG-...</c> (<c>TEST-BKG-...</c> in test mode).</summary>
    public string BookingId { get; set; } = "";

    /// <summary>Itinerary id (digits; <c>TEST-</c> + digits in test mode), the handle for every later call.</summary>
    public string ItineraryId { get; set; } = "";

    /// <summary>Booked property id.</summary>
    public string PropertyId { get; set; } = "";

    /// <summary>Booked property name.</summary>
    public string PropertyName { get; set; } = "";

    /// <summary>Booked room id.</summary>
    public string RoomId { get; set; } = "";

    /// <summary>Booked room name.</summary>
    public string RoomName { get; set; } = "";

    /// <summary>Check-in date, <c>YYYY-MM-DD</c>.</summary>
    public string CheckinDate { get; set; } = "";

    /// <summary>Check-out date, <c>YYYY-MM-DD</c>.</summary>
    public string CheckoutDate { get; set; } = "";

    /// <summary>Number of nights.</summary>
    public int Nights { get; set; }

    /// <summary>Guests in the room.</summary>
    public int Occupancy { get; set; }

    /// <summary>"CONFIRMED", "CANCELLED" or "PENDING".</summary>
    public string Status { get; set; } = "";

    /// <summary>Total charged including taxes and fees.</summary>
    public double TotalAmount { get; set; }

    /// <summary>3-letter uppercase currency code.</summary>
    public string Currency { get; set; } = "";

    /// <summary>True when the booked rate is refundable.</summary>
    public bool Refundable { get; set; }

    /// <summary>Guest identity.</summary>
    public AbedsGuest Guest { get; set; } = new();

    /// <summary>Free-text note passed to the property.</summary>
    public string SpecialInstructions { get; set; } = "";

    /// <summary>Hotel confirmation number, once the hotel has issued one.</summary>
    public string Hcn { get; set; } = "";

    /// <summary>Creation time, RFC3339 UTC.</summary>
    public string CreatedAt { get; set; } = "";

    /// <summary>Last modification time, RFC3339 UTC.</summary>
    public string UpdatedAt { get; set; } = "";

    /// <summary>
    /// The supplier's itemised taxes and fees as it confirmed them at booking; empty when it stated none.
    /// A line with <see cref="AbedsTaxLine.Included"/> false is payable at the property, on top of
    /// <see cref="TotalAmount"/>.
    /// </summary>
    public List<AbedsTaxLine> TaxLines { get; set; } = new();

    /// <summary>The part of <see cref="TaxLines"/> payable at the property, in <see cref="Currency"/>; 0 when none.</summary>
    public double DueAtProperty { get; set; }

    /// <summary>The supplier's hotel and rate remarks; show them on the confirmation and the voucher.</summary>
    public List<string> Remarks { get; set; } = new();

    /// <summary>
    /// The supplier's terms documents stored with the booking (Expedia: terms and conditions, agent
    /// terms); empty when it has none or the booking predates them.
    /// </summary>
    public List<AbedsTermsLink> TermsLinks { get; set; } = new();

    /// <summary>
    /// One entry per room of the booking, in room-index order; empty on a booking made before the per-room
    /// breakdown was stored. A room cancelled on its own while the rest stays booked carries
    /// <see cref="AbedsBookingRoom.Status"/> <c>CANCELLED</c> and its figures.
    /// </summary>
    public List<AbedsBookingRoom> Rooms { get; set; } = new();

    /// <summary>
    /// <see cref="TotalAmount"/> less the shares of the cancelled rooms; <c>null</c> unless a room of the
    /// booking was cancelled while the rest stays booked. <see cref="TotalAmount"/> itself never changes.
    /// </summary>
    public double? ActiveTotalAmount { get; set; }
}

/// <summary>One room of a booking.</summary>
public sealed class AbedsBookingRoom
{
    /// <summary>0-based index of the room, as <c>room_indexes</c> of a cancellation names it.</summary>
    public int RoomIndex { get; set; }

    /// <summary>Room id.</summary>
    public string RoomId { get; set; } = "";

    /// <summary>Room name.</summary>
    public string RoomName { get; set; } = "";

    /// <summary>The rate id the room was quoted by.</summary>
    public string RateId { get; set; } = "";

    /// <summary>Board type (RO, BB, HB, FB, AI) when the supplier states it.</summary>
    public string BoardType { get; set; } = "";

    /// <summary>The bed option booked for the room (the supplier's wording; a request to the property); empty when the rate had none.</summary>
    public string BedType { get; set; } = "";

    /// <summary>Adults in the room.</summary>
    public int Adults { get; set; }

    /// <summary>Ages of the children in the room.</summary>
    public List<int> ChildrenAges { get; set; } = new();

    /// <summary>This room's total; 0 when the supplier priced the rooms only together.</summary>
    public double TotalAmount { get; set; }

    /// <summary>True when the booked rate of this room is refundable.</summary>
    public bool Refundable { get; set; }

    /// <summary><c>CANCELLED</c> once this room was cancelled on its own; <c>null</c> while it is live.</summary>
    public string? Status { get; set; }

    /// <summary>When the room was cancelled, RFC3339 UTC; <c>null</c> for a live room.</summary>
    public string? CancelledAt { get; set; }

    /// <summary>The refund for the cancelled room, in the booking currency; <c>null</c> for a live room.</summary>
    public double? RefundAmount { get; set; }

    /// <summary>The penalty charged for the cancelled room, in the booking currency; <c>null</c> for a live room.</summary>
    public double? PenaltyAmount { get; set; }
}

/// <summary>
/// A price-lock request. Only <see cref="RateId"/> is required. The stay fields are optional checks:
/// when set they must match what the search returned, otherwise the quote is refused with
/// <c>conflict</c> and <c>Field</c> naming the mismatch.
/// </summary>
public sealed class AbedsQuoteRequest
{
    /// <summary>
    /// The <see cref="AbedsRatePlan.RateId"/> a search returned. Required. Unknown, expired (more than 15
    /// minutes after the search) or issued to another credential: <c>not_found</c> — search again.
    /// </summary>
    public string RateId { get; set; } = "";

    /// <summary>
    /// Currency for <see cref="AbedsQuote.DisplayTotalRate"/>; <c>null</c> means your account's default.
    /// </summary>
    public string? Currency { get; set; }

    /// <summary>Optional check: the property id as the search returned it.</summary>
    public string? PropertyId { get; set; }

    /// <summary>Optional check: the room id as the search returned it.</summary>
    public string? RoomId { get; set; }

    /// <summary>Optional check: the searched check-in date, <c>YYYY-MM-DD</c>.</summary>
    public string? Checkin { get; set; }

    /// <summary>Optional check: the searched check-out date, <c>YYYY-MM-DD</c>.</summary>
    public string? Checkout { get; set; }

    /// <summary>Optional check: the searched adults per room.</summary>
    public int? Occupancy { get; set; }
}

/// <summary>
/// A prebook: a price and availability check valid for 15 minutes. It does not block inventory.
/// </summary>
public sealed class AbedsQuote
{
    /// <summary>One-time prebook token to pass to <see cref="Clients.BookingsClient.CreateAsync"/>.</summary>
    public string PrebookToken { get; set; } = "";

    /// <summary>
    /// Deprecated alias of <see cref="PrebookToken"/>: the same value under the API's v1 name. Kept in v1.
    /// </summary>
    public string HoldToken { get; set; } = "";

    /// <summary>Lifetime of the hold in seconds.</summary>
    public int ExpiresInSec { get; set; }

    /// <summary>Absolute expiry, RFC3339 UTC.</summary>
    public string ExpiresAt { get; set; } = "";

    /// <summary>Priced property, canonical <c>H##########</c> id.</summary>
    public string PropertyId { get; set; } = "";

    /// <summary>Priced room.</summary>
    public string RoomId { get; set; } = "";

    /// <summary>The quoted rate id (echoes the search rate id).</summary>
    public string RateId { get; set; } = "";

    /// <summary>Locked price per night.</summary>
    public double NightlyRate { get; set; }

    /// <summary>Locked all-in total for the stay, in <see cref="Currency"/> (the settlement currency).</summary>
    public double TotalRate { get; set; }

    /// <summary>Settlement currency of <see cref="TotalRate"/>; the booking is recorded in it.</summary>
    public string Currency { get; set; } = "";

    /// <summary><see cref="TotalRate"/> restated in the request currency.</summary>
    public double DisplayTotalRate { get; set; }

    /// <summary>The request currency of <see cref="DisplayTotalRate"/>.</summary>
    public string DisplayCurrency { get; set; } = "";

    /// <summary>Whether the locked rate is refundable.</summary>
    public bool Refundable { get; set; }

    /// <summary>Cancellation policy of the locked rate.</summary>
    public string CancellationPolicy { get; set; } = "";

    /// <summary>First moment cancelling costs money, RFC3339; empty when not stated.</summary>
    public string CancelDeadline { get; set; } = "";

    /// <summary>
    /// <c>instant</c> (the booking will be CONFIRMED) or <c>on_request</c> (it will be PENDING until the
    /// hotel confirms).
    /// </summary>
    public string Confirmation { get; set; } = "";

    /// <summary>True when a test credential was used; the hold token then starts with <c>TEST-HOLD-</c>.</summary>
    public bool TestMode { get; set; }

    /// <summary>Server-side handling time in milliseconds.</summary>
    public long ExecutionTimeMs { get; set; }

    /// <summary>
    /// The supplier's itemised taxes and fees as its price check confirmed them; empty when it states none.
    /// A line with <see cref="AbedsTaxLine.Included"/> false is payable at the property.
    /// </summary>
    public List<AbedsTaxLine> TaxLines { get; set; } = new();

    /// <summary>The sum of <see cref="TaxLines"/>; 0 when the supplier does not itemise its taxes.</summary>
    public double TaxesAndFees { get; set; }

    /// <summary>The part of <see cref="TaxLines"/> payable at the property; 0 when none.</summary>
    public double DueAtProperty { get; set; }

    /// <summary><see cref="TotalRate"/> plus <see cref="DueAtProperty"/>: what the stay costs in all.</summary>
    public double TotalWithTaxes { get; set; }

    /// <summary>The supplier's hotel and rate remarks, to show before booking.</summary>
    public List<string> Remarks { get; set; } = new();

    /// <summary>
    /// The supplier's terms documents for this rate (Expedia: terms and conditions, agent terms), to
    /// show before booking; empty when it has none.
    /// </summary>
    public List<AbedsTermsLink> TermsLinks { get; set; } = new();

    /// <summary>
    /// The bed option this quote was priced for (the supplier's own wording; a request to the property, not a
    /// guarantee); empty for a rate without bed options.
    /// </summary>
    public string BedType { get; set; } = "";
}

/// <summary>A booking creation request: the prebook from a quote plus the guest.</summary>
public sealed class AbedsCreateBookingRequest
{
    /// <summary>
    /// The one-time <see cref="AbedsQuote.PrebookToken"/>. Send it or <see cref="HoldToken"/>; when both are
    /// set they must be equal.
    /// </summary>
    public string? PrebookToken { get; set; }

    /// <summary>Deprecated alias of <see cref="PrebookToken"/> (the v1 name), kept in v1.</summary>
    public string HoldToken { get; set; } = "";

    /// <summary>
    /// Lead guest. <c>FirstName</c>, <c>LastName</c> and a valid <c>Email</c> are required. Test-mode
    /// bookings are always recorded as "Test Test".
    /// </summary>
    public AbedsGuest Guest { get; set; } = new();

    /// <summary>Free-text note passed to the property.</summary>
    public string? SpecialInstructions { get; set; }
}

/// <summary>The result of creating a booking.</summary>
public sealed class AbedsCreateBookingResult
{
    /// <summary>Always true on success.</summary>
    public bool Success { get; set; }

    /// <summary>True when a test credential was used and nothing was written.</summary>
    public bool TestMode { get; set; }

    /// <summary>Itinerary id, the handle for every later call.</summary>
    public string ItineraryId { get; set; } = "";

    /// <summary>Booking id, <c>ABD-BKG-...</c> (<c>TEST-BKG-...</c> in test mode).</summary>
    public string BookingId { get; set; } = "";

    /// <summary><c>CONFIRMED</c> or <c>PENDING</c> (on-request rate awaiting the hotel).</summary>
    public string Status { get; set; } = "";

    /// <summary>Server-side handling time in milliseconds.</summary>
    public long ExecutionTimeMs { get; set; }

    /// <summary>The created booking.</summary>
    public AbedsBooking Booking { get; set; } = new();

    /// <summary>Human readable confirmation text.</summary>
    public string Message { get; set; } = "";
}

/// <summary>Filters for listing bookings.</summary>
public sealed class AbedsBookingQuery
{
    /// <summary>Status filter.</summary>
    public string? Status { get; set; }

    /// <summary>Property id filter.</summary>
    public string? PropertyId { get; set; }

    /// <summary>Exact itinerary id filter.</summary>
    public string? ItineraryId { get; set; }

    /// <summary>Guest e-mail filter.</summary>
    public string? Email { get; set; }

    /// <summary>Lower bound on check-in date, inclusive.</summary>
    public string? CheckinFrom { get; set; }

    /// <summary>Upper bound on check-in date, inclusive.</summary>
    public string? CheckinTo { get; set; }

    /// <summary>Page size; 0 means the server default of 50.</summary>
    public int Limit { get; set; }

    /// <summary>Zero-based row offset.</summary>
    public int Offset { get; set; }

    /// <summary>Sort order: <c>created_desc</c> (default), <c>created_asc</c>, <c>checkin_asc</c>.</summary>
    public string? Sort { get; set; }
}

/// <summary>A page of bookings.</summary>
public sealed class AbedsBookingPage
{
    /// <summary>Total rows matching the filters, ignoring paging.</summary>
    public int Total { get; set; }

    /// <summary>Number of rows in <see cref="Bookings"/>.</summary>
    public int Returned { get; set; }

    /// <summary>Effective page size.</summary>
    public int Limit { get; set; }

    /// <summary>Effective row offset.</summary>
    public int Offset { get; set; }

    /// <summary>The page of bookings.</summary>
    public List<AbedsBooking> Bookings { get; set; } = new();
}

/// <summary>A patch of guest details / special instructions.</summary>
public sealed class AbedsUpdateBookingRequest
{
    /// <summary>Itinerary to patch.</summary>
    public string ItineraryId { get; set; } = "";

    /// <summary>Guest fields to change; <c>null</c> leaves the guest record alone.</summary>
    public AbedsGuestPatch? Guest { get; set; }

    /// <summary>New special instructions; <c>null</c> keeps the stored value.</summary>
    public string? SpecialInstructions { get; set; }
}

/// <summary>The result of patching a booking.</summary>
public sealed class AbedsUpdateBookingResult
{
    /// <summary>Always true on success.</summary>
    public bool Success { get; set; }

    /// <summary>True when a test credential was used and nothing was written.</summary>
    public bool TestMode { get; set; }

    /// <summary>The patched itinerary id.</summary>
    public string ItineraryId { get; set; } = "";

    /// <summary>Server-side handling time in milliseconds.</summary>
    public long ExecutionTimeMs { get; set; }

    /// <summary>The booking after the patch.</summary>
    public AbedsBooking Booking { get; set; } = new();

    /// <summary>Human readable confirmation text.</summary>
    public string Message { get; set; } = "";
}

/// <summary>The result of cancelling a booking.</summary>
public sealed class AbedsCancelBookingResult
{
    /// <summary>Always true on success, including for an already-cancelled itinerary.</summary>
    public bool Success { get; set; }

    /// <summary>True when a test credential was used and nothing was written.</summary>
    public bool TestMode { get; set; }

    /// <summary>The cancelled itinerary id.</summary>
    public string ItineraryId { get; set; } = "";

    /// <summary>
    /// The booking's status after the request: "CANCELLED", or, after cancelling only some rooms, the
    /// status of the booking that stays live (normally "CONFIRMED").
    /// </summary>
    public string Status { get; set; } = "";

    /// <summary>
    /// Amount refunded for the rooms the request covers: only the named rooms with a room selection,
    /// the whole booking without one.
    /// </summary>
    public double RefundAmount { get; set; }

    /// <summary>3-letter uppercase currency code.</summary>
    public string Currency { get; set; } = "";

    /// <summary>Human readable outcome text.</summary>
    public string Message { get; set; } = "";

    /// <summary>What the covered rooms were charged; <c>null</c> unless a room selection was cancelled or the booking has a cancelled room.</summary>
    public double? PenaltyAmount { get; set; }

    /// <summary>The rooms this request cancelled; empty on a plain whole cancellation.</summary>
    public List<int> CancelledRoomIndexes { get; set; } = new();

    /// <summary>One entry per room the request covers (rooms cancelled earlier have <see cref="AbedsRoomCancellation.AlreadyCancelled"/>); empty on a plain whole cancellation.</summary>
    public List<AbedsRoomCancellation> Rooms { get; set; } = new();

    /// <summary>True when part of the booking is still booked after the request.</summary>
    public bool PartiallyCancelled { get; set; }

    /// <summary>Rooms still booked after the request; <c>null</c> on a plain whole cancellation.</summary>
    public int? ActiveRoomCount { get; set; }

    /// <summary>The booking total less the cancelled rooms' shares; <c>null</c> on a plain whole cancellation.</summary>
    public double? ActiveTotalAmount { get; set; }
}

/// <summary>One room a cancellation request covers.</summary>
public sealed class AbedsRoomCancellation
{
    /// <summary>0-based index of the room.</summary>
    public int RoomIndex { get; set; }

    /// <summary>The room's status after the request: "CANCELLED".</summary>
    public string Status { get; set; } = "";

    /// <summary>Refund for this room, in the booking currency.</summary>
    public double RefundAmount { get; set; }

    /// <summary>Penalty charged for this room, in the booking currency.</summary>
    public double PenaltyAmount { get; set; }

    /// <summary>True when the room was cancelled before this request.</summary>
    public bool AlreadyCancelled { get; set; }

    /// <summary>When the room was cancelled, RFC3339 UTC.</summary>
    public string CancelledAt { get; set; } = "";
}

/// <summary>What cancelling now would cost.</summary>
public sealed class AbedsCancelPenalties
{
    /// <summary>The quoted itinerary id.</summary>
    public string ItineraryId { get; set; } = "";

    /// <summary>3-letter uppercase currency code.</summary>
    public string Currency { get; set; } = "";

    /// <summary>What would be retained if the booking were cancelled now.</summary>
    public double PenaltyAmount { get; set; }

    /// <summary>What would be refunded if the booking were cancelled now.</summary>
    public double RefundAmount { get; set; }

    /// <summary>True while cancelling is still free of charge, i.e. no penalty applies.</summary>
    public bool IsFreeCancellation { get; set; }

    /// <summary>Free-cancellation deadline, RFC3339 UTC; empty when not applicable.</summary>
    public string CancelDeadline { get; set; } = "";

    /// <summary>Server-side handling time in milliseconds.</summary>
    public long ExecutionTimeMs { get; set; }

    /// <summary>Human readable explanation of the quote.</summary>
    public string Message { get; set; } = "";

    /// <summary>The rooms the quote covers; empty unless a room selection was quoted.</summary>
    public List<int> RoomIndexes { get; set; } = new();

    /// <summary>One figure per covered room; empty unless a room selection was quoted. The top-level figures are the sums over these.</summary>
    public List<AbedsRoomPenalty> Rooms { get; set; } = new();
}

/// <summary>What cancelling one room would cost.</summary>
public sealed class AbedsRoomPenalty
{
    /// <summary>0-based index of the room.</summary>
    public int RoomIndex { get; set; }

    /// <summary>What would be retained for this room, in the booking currency.</summary>
    public double PenaltyAmount { get; set; }

    /// <summary>What would be refunded for this room, in the booking currency.</summary>
    public double RefundAmount { get; set; }

    /// <summary>True while cancelling this room is free of charge.</summary>
    public bool IsFreeCancellation { get; set; }

    /// <summary>Free-cancellation deadline of this room, RFC3339 UTC; empty when not applicable.</summary>
    public string CancelDeadline { get; set; } = "";

    /// <summary>True when the room was cancelled before this request.</summary>
    public bool AlreadyCancelled { get; set; }
}

/// <summary>
/// One operational note the property published for an itinerary.
/// </summary>
/// <remarks>
/// This is not the inbound webhook journal — that is <see cref="AbedsNotification"/>, returned by
/// <see cref="Clients.WebhooksClient.ListNotificationsAsync"/>. The two carry different fields and
/// answer different endpoints.
/// </remarks>
public sealed class AbedsPropertyNotification
{
    /// <summary>Surrogate id of the note.</summary>
    public string NotificationId { get; set; } = "";

    /// <summary>Kind of note: "CHECKIN_INSTRUCTION", "PARKING_INFO" or "KEY_CODE".</summary>
    public string Type { get; set; } = "";

    /// <summary>Short headline, e.g. "Check-in details".</summary>
    public string Title { get; set; } = "";

    /// <summary>Body text of the note.</summary>
    public string Content { get; set; } = "";

    /// <summary>Publication time, RFC3339 UTC.</summary>
    public string IssuedAt { get; set; } = "";
}

/// <summary>The property notifications published for one itinerary. Not paged.</summary>
public sealed class AbedsBookingNotificationList
{
    /// <summary>The itinerary the notifications belong to.</summary>
    public string ItineraryId { get; set; } = "";

    /// <summary>Server-side handling time in milliseconds.</summary>
    public long ExecutionTimeMs { get; set; }

    /// <summary>The notes, newest first.</summary>
    public List<AbedsPropertyNotification> Notifications { get; set; } = new();
}
