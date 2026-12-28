//! Offers in a recording. Their ids are new each time, so they are written as the rate ids of the supplier.

use std::collections::HashMap;
use std::sync::LazyLock;

use abeds_search::SearchService;
use jiff::Timestamp;
use laravel::db;
use regex::{Captures, Regex};

use super::regex;

static OFFER: LazyLock<Regex> = LazyLock::new(|| regex(r"\b[0-9a-f]{32}\b"));
static NAME: LazyLock<Regex> = LazyLock::new(|| regex(r"<(r[0-9a-f]+(?:\+\d+)?)>"));

/// The ids of the offers that somebody found, by name, and the way back.
pub struct Offers<'a> {
    search: &'a SearchService,
    tenants: Vec<String>,
    ids: HashMap<String, String>,
}

impl<'a> Offers<'a> {
    pub async fn of_user(search: &'a SearchService, user_id: i64) -> laravel::Result<Self> {
        let agency = db::query!("SELECT agency_id FROM own_portal.retail_users WHERE id = {user_id}");
        let agency = agency.scalar::<i64>().await?.unwrap_or_default();
        Ok(Self::of(search, vec![format!("retail:agency:{agency}")]))
    }

    /// An offer is only there for whoever found it, so everybody who searches has to be named.
    pub fn of(search: &'a SearchService, tenants: Vec<String>) -> Self {
        Self {
            search,
            tenants,
            ids: HashMap::new(),
        }
    }

    pub fn named(&mut self, text: &str) -> String {
        let name = |id: &Captures| {
            let mut tenants = self.tenants.iter();
            let Some(live) = tenants.find_map(|tenant| self.search.offer(tenant, &id[0], Timestamp::MIN)) else {
                return id[0].to_owned();
            };
            let found = live.found();
            let name = match found.bed {
                0 => found.offer.rate_id.to_owned(),
                bed => format!("{}+{bed}", found.offer.rate_id),
            };
            self.ids.insert(name.clone(), id[0].to_owned());
            format!("<{name}>")
        };
        OFFER.replace_all(text, name).into_owned()
    }

    pub fn resolve(&self, text: &str) -> String {
        let id = |name: &Captures| {
            let id = self.ids.get(&name[1]);
            id.unwrap_or_else(|| panic!("{} was not found", &name[0])).clone()
        };
        NAME.replace_all(text, id).into_owned()
    }
}
