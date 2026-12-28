//! Which suppliers, accounts and country a tenant gets. The cases are the Go service's own.

use std::collections::BTreeMap;

use abeds_db::supplier_access::{AccountBinding, Agency, ClientCountry, ClientRule, Subject, SupplierAccess};
use abeds_search::access::{Access, AccessRules};

fn agency(id: i64, parent_id: i64) -> Agency {
    Agency {
        id,
        parent_id: (parent_id != 0).then_some(parent_id),
        supplier_codes: None,
        country_code: None,
    }
}

fn allowing(agency: Agency, codes: &[&str]) -> Agency {
    Agency {
        supplier_codes: Some(texts(codes)),
        ..agency
    }
}

fn selling_in(agency: Agency, country_code: &str) -> Agency {
    Agency {
        country_code: Some(country_code.to_owned()),
        ..agency
    }
}

fn client(api_key: &str) -> Subject {
    Subject::Client {
        api_key: api_key.to_owned(),
    }
}

fn bound(subject: Subject, supplier_code: &str, account_id: i64) -> AccountBinding {
    AccountBinding {
        subject,
        supplier_code: supplier_code.to_owned(),
        account_id,
    }
}

fn agency_bound(id: i64, supplier_code: &str, account_id: i64) -> AccountBinding {
    bound(Subject::Agency { id }, supplier_code, account_id)
}

fn texts(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|&text| text.to_owned()).collect()
}

fn accounts(access: &Access) -> Vec<(&str, i64)> {
    let accounts: BTreeMap<_, _> = access.accounts.iter().map(|(code, id)| (&**code, *id)).collect();
    accounts.into_iter().collect()
}

#[test]
fn a_client_has_its_own_rule_and_an_agency_what_its_whole_chain_allows() {
    let rule = |api_key: &str, codes: &[&str]| ClientRule {
        api_key: api_key.to_owned(),
        supplier_codes: texts(codes),
    };
    let rules = AccessRules::new(&SupplierAccess {
        clients: vec![
            rule(" key-some ", &[" Juniper", "EXPEDIA", "", "juniper"]),
            rule("key-none", &[]),
        ],
        agencies: vec![
            allowing(agency(1, 0), &["iol", "Expedia"]),
            agency(2, 1),
            allowing(agency(3, 2), &["expedia", "juniper"]),
            allowing(agency(4, 1), &[]),
            agency(9, 0),
        ],
        ..Default::default()
    });
    let suppliers = |tenant: &str| rules.of(tenant).suppliers;
    assert_eq!(suppliers("key-some"), Some(texts(&["expedia", "juniper"])));
    assert_eq!(suppliers("key-none"), Some(Vec::new()));
    assert_eq!(suppliers("key-without-rule"), None);
    assert_eq!(suppliers("retail:agency:1"), Some(texts(&["expedia", "iol"])));
    assert_eq!(suppliers("retail:agency:2"), Some(texts(&["expedia", "iol"])));
    assert_eq!(suppliers("retail:agency:3"), Some(texts(&["expedia"])));
    assert_eq!(suppliers("retail:agency:4"), Some(Vec::new()));
    assert_eq!(suppliers("retail:agency:9"), None);

    let some = rules.of("key-some");
    assert!(some.allows(" JUNIPER "));
    assert!(!some.allows("iol"));
    assert!(!some.allows(""));
    assert!(rules.of("key-without-rule").allows("anything"));
}

#[test]
fn whoever_cannot_be_judged_gets_nothing() {
    let rules = AccessRules::new(&SupplierAccess {
        agencies: vec![
            agency(1, 2),
            allowing(agency(2, 1), &["iol"]),
            agency(3, 3),
            agency(4, 42),
            allowing(agency(5, 4), &["iol"]),
        ],
        ..Default::default()
    });
    let suppliers = |tenant: &str| rules.of(tenant).suppliers;
    // A chain in a circle ends and keeps what it met.
    assert_eq!(suppliers("retail:agency:1"), Some(texts(&["iol"])));
    assert_eq!(suppliers("retail:agency:3"), None);
    // The parent is missing, and its rule could have been the one that forbids.
    assert_eq!(suppliers("retail:agency:4"), Some(Vec::new()));
    assert_eq!(suppliers("retail:agency:5"), Some(Vec::new()));
    for tenant in [
        "retail:agency:77",
        "retail:agency:",
        "retail:agency:x",
        "retail:agency:0",
    ] {
        assert_eq!(suppliers(tenant), Some(Vec::new()), "{tenant}");
    }
}

#[test]
fn the_nearest_account_of_each_supplier_counts() {
    let rules = AccessRules::new(&SupplierAccess {
        agencies: vec![
            agency(1, 0),
            agency(2, 1),
            agency(3, 2),
            agency(4, 1),
            agency(5, 42),
            agency(9, 0),
        ],
        accounts: vec![
            bound(client(" key-a "), " Juniper ", 7),
            bound(client("key-a"), "JUNIPER_UAT", 8),
            bound(client("key-b"), "juniper", 9),
            // Nothing to bind, or nobody.
            bound(client("key-c"), "  ", 10),
            bound(client("key-c"), "juniper", 0),
            bound(client("key-c"), "juniper", -3),
            bound(client("   "), "juniper", 11),
            agency_bound(1, "juniper", 100),
            agency_bound(1, "hyperguest", 101),
            agency_bound(2, "Juniper", 200),
            agency_bound(3, "iol", 300),
            agency_bound(42, "juniper", 420),
        ],
        ..Default::default()
    });
    let check = |tenant: &str, expected: &[(&str, i64)]| {
        assert_eq!(accounts(&rules.of(tenant)), expected, "{tenant}");
    };
    check("key-a", &[("juniper", 7), ("juniper_uat", 8)]);
    check("key-b", &[("juniper", 9)]);
    check("key-c", &[]);
    check("   ", &[]);
    check("retail:agency:1", &[("hyperguest", 101), ("juniper", 100)]);
    check("retail:agency:2", &[("hyperguest", 101), ("juniper", 200)]);
    check(
        "retail:agency:3",
        &[("hyperguest", 101), ("iol", 300), ("juniper", 200)],
    );
    check("retail:agency:4", &[("hyperguest", 101), ("juniper", 100)]);
    check("retail:agency:5", &[]);
    check("retail:agency:42", &[]);
    check("retail:agency:9", &[]);
    assert_eq!(rules.of("key-a").account(" JUNIPER"), Some(7));
    assert_eq!(rules.of("key-a").account("iol"), None);
}

#[test]
fn an_agency_sells_where_it_or_its_nearest_ancestor_does() {
    let country = |api_key: &str, country_code: &str| ClientCountry {
        api_key: api_key.to_owned(),
        country_code: country_code.to_owned(),
    };
    let rules = AccessRules::new(&SupplierAccess {
        agencies: vec![
            selling_in(agency(1, 0), "SA"),
            selling_in(agency(2, 1), "  "),
            selling_in(agency(3, 2), " EG "),
            agency(4, 3),
            agency(5, 42),
            agency(9, 0),
        ],
        client_countries: vec![country(" key-a ", " AE "), country("key-b", " "), country(" ", "TR")],
        ..Default::default()
    });
    for (tenant, expected) in [
        ("retail:agency:1", "SA"),
        ("retail:agency:2", "SA"),
        ("retail:agency:3", "EG"),
        ("retail:agency:4", "EG"),
        ("retail:agency:5", ""),
        ("retail:agency:9", ""),
        ("key-a", "AE"),
        ("key-b", ""),
        ("", ""),
        (" ", ""),
    ] {
        assert_eq!(rules.of(tenant).point_of_sale, expected, "{tenant}");
    }
}

#[test]
fn no_rule_applies_to_our_own_staff() {
    let rules = AccessRules::new(&SupplierAccess {
        clients: vec![ClientRule {
            api_key: "portal:operator".to_owned(),
            supplier_codes: Vec::new(),
        }],
        accounts: vec![bound(client("portal:operator"), "juniper", 9)],
        ..Default::default()
    });
    for tenant in ["", "portal:operator"] {
        assert_eq!(rules.of(tenant), Access::default(), "{tenant}");
    }
}
