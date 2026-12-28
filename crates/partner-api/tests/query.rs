//! Query strings as Go's `url.ParseQuery` reads them. The expected values are Go's own.

use abeds_partner_api::rest::input::Query;

#[test]
fn odd_queries_are_read_like_in_go() {
    for (raw, q, z) in [
        ("q=a+b%2Bc", Some("a b+c"), None),
        ("q=x;y=1&z=2", None, Some("2")),
        ("q=%zz&z=2", None, Some("2")),
        ("q=1&q=2", Some("1"), None),
        ("&&z=2&", None, Some("2")),
        ("q", Some(""), None),
        ("=1&z=2", None, Some("2")),
        ("q=a=b", Some("a=b"), None),
        ("%71=1", Some("1"), None),
        ("q=%", None, None),
        ("q=%FF", Some("\u{fffd}"), None),
    ] {
        let query = Query::parse(Some(raw));
        assert_eq!((query.get("q"), query.get("z")), (q, z), "{raw}");
    }
}
