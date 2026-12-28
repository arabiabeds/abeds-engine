//! The supplier connections a caller can be served through.
//!
//! An organization has one main account at a supplier, and further ones that are bound to single
//! clients or agencies. A bound caller is served by its own account or not at all: the main account
//! has other prices and another contract, so it never steps in for one that cannot be used.
//!
//! [`Connections`] is built as a whole and replaced as a whole. A search takes one and keeps it, so
//! that a change in the settings does not reach it halfway.

use std::sync::Arc;

use abeds_supplier::Supplier;
use hashbrown::HashMap;

/// Every connection that could be built.
#[derive(Clone, Default)]
pub struct Connections {
    main: HashMap<(i64, String), Arc<dyn Supplier>>,
    accounts: HashMap<i64, Account>,
}

#[derive(Clone)]
struct Account {
    organization_id: i64,
    supplier_code: String,
    is_enabled: bool,
    supplier: Arc<dyn Supplier>,
}

impl Connections {
    pub fn insert_main(&mut self, organization_id: i64, supplier: Arc<dyn Supplier>) {
        self.main
            .insert((organization_id, supplier.code().to_owned()), supplier);
    }

    pub fn insert_account(&mut self, id: i64, organization_id: i64, is_enabled: bool, supplier: Arc<dyn Supplier>) {
        let account = Account {
            organization_id,
            supplier_code: supplier.code().to_owned(),
            is_enabled,
            supplier,
        };
        self.accounts.insert(id, account);
    }

    /// The connection that searches, quotes and books. `account` is the one the caller is bound to;
    /// `None` is the main one. A disabled account sells nothing.
    pub fn for_sale(&self, organization_id: i64, code: &str, account: Option<i64>) -> Option<&Arc<dyn Supplier>> {
        match account {
            None => self.main(organization_id, code),
            Some(id) => self
                .account(id, organization_id, code)
                .filter(|account| account.is_enabled)
                .map(|account| &account.supplier),
        }
    }

    /// The connection a booking was made through, to read, change or cancel it. It also answers for
    /// a disabled account, because its bookings still need service.
    pub fn for_booking(&self, organization_id: i64, code: &str, account: Option<i64>) -> Option<&Arc<dyn Supplier>> {
        match account {
            None => self.main(organization_id, code),
            Some(id) => self.account(id, organization_id, code).map(|account| &account.supplier),
        }
    }

    fn main(&self, organization_id: i64, code: &str) -> Option<&Arc<dyn Supplier>> {
        self.main.get(&(organization_id, code.to_owned()))
    }

    /// An account of another organization or supplier is not found, whatever its id.
    fn account(&self, id: i64, organization_id: i64, code: &str) -> Option<&Account> {
        let account = self.accounts.get(&id)?;
        (account.organization_id == organization_id && account.supplier_code == code).then_some(account)
    }
}
