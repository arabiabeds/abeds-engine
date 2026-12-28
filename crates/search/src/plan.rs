//! Which supplier is asked for which properties.

use std::collections::BTreeMap;
use std::sync::Arc;

use abeds_supplier::Supplier;

/// A supplier property a search wants prices for.
#[derive(Clone, Copy, Debug)]
pub struct Member<'a> {
    pub supplier_id: i64,
    pub supplier_code: &'a str,
    pub property_id: &'a str,
    /// Empty when it is unknown.
    pub country_code: &'a str,
}

/// One supplier and as many of its properties as one call takes.
#[derive(Clone)]
pub struct Job {
    /// Our own id of the supplier. A code has one within an organization.
    pub supplier_id: i64,
    pub supplier: Arc<dyn Supplier>,
    pub property_ids: Vec<String>,
}

#[derive(Default)]
pub struct Plan {
    /// By supplier code, so that the same search always asks in the same order.
    pub jobs: Vec<Job>,
    /// The suppliers of some property that there is no connection to. Their hotels stay without
    /// their prices.
    pub not_connected: Vec<String>,
}

/// Splits the properties into calls of the size each supplier takes. The properties of a call keep
/// their order.
pub fn plan<'a>(
    members: impl IntoIterator<Item = Member<'a>>,
    connection: impl Fn(&str) -> Option<Arc<dyn Supplier>>,
) -> Plan {
    let mut by_supplier: BTreeMap<&str, Vec<Member>> = BTreeMap::new();
    for member in members {
        by_supplier.entry(member.supplier_code).or_default().push(member);
    }
    let mut plan = Plan::default();
    for (code, members) in by_supplier {
        let Some(supplier) = connection(code) else {
            plan.not_connected.push(code.to_owned());
            continue;
        };
        for group in groups(&*supplier, &members) {
            for chunk in group.chunks(supplier.max_codes_per_request().max(1)) {
                plan.jobs.push(Job {
                    supplier_id: members[0].supplier_id,
                    supplier: supplier.clone(),
                    property_ids: chunk.iter().map(|&id| id.to_owned()).collect(),
                });
            }
        }
    }
    plan
}

/// What may share a call: everything, or the properties of one country. A supplier with that limit
/// (iOL) answers a mixed call for one of its countries and says nothing about the others. The
/// properties of unknown country come last, in a call of their own.
fn groups<'a>(supplier: &dyn Supplier, members: &[Member<'a>]) -> Vec<Vec<&'a str>> {
    if !supplier.one_country_per_request() {
        return vec![members.iter().map(|member| member.property_id).collect()];
    }
    let mut by_country: BTreeMap<(bool, &str), Vec<&str>> = BTreeMap::new();
    for member in members {
        let country = member.country_code;
        let group = by_country.entry((country.is_empty(), country)).or_default();
        group.push(member.property_id);
    }
    by_country.into_values().collect()
}
