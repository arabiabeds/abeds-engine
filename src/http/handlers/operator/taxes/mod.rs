//! Which of our own tax types a supplier's tax or fee is, as an operator maps it.
//!
//! A customer reads the wording of our type, and partners get its code. A change counts here at once; other processes read
//! the mapping again every minute.

pub mod mapping;
pub mod names;
pub mod notices;
pub mod types;
pub mod unmapped_names;

use abeds_foundation::error::ApiError;
use abeds_search::{SearchService, lower_case};

use crate::http::answers::refused;
use crate::services::search::reload_tax_names;

const LONGEST_CODE: usize = 64;

/// Which name of which supplier an address is about.
#[laravel::query]
pub struct Wanted {
    #[default]
    supplier_code: String,
    #[default]
    name: String,
}

impl Wanted {
    fn key(&self) -> laravel::Result<(String, String)> {
        let (supplier_code, name) = (key(&self.supplier_code), key(&self.name));
        if supplier_code.is_empty() {
            return Err(invalid("supplier_code", "supplier_code is required"));
        }
        if name.is_empty() {
            return Err(invalid("name", "name is required"));
        }
        Ok((supplier_code, name))
    }
}

/// How the tables keep codes and names.
fn key(text: &str) -> String {
    lower_case(text.trim())
}

fn supplier_code(text: &str) -> laravel::Result<String> {
    let code = key(text);
    if code.is_empty() || code.len() > LONGEST_CODE {
        return Err(invalid("supplier_code", "a supplier code is 1 to 64 characters"));
    }
    if !code
        .bytes()
        .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'))
    {
        let message = "a supplier code holds only a-z, 0-9, '_' and '-'";
        return Err(invalid("supplier_code", message));
    }
    Ok(code)
}

/// Lets a change count at once. The tick reads the mapping again anyway, so a failure is no reason to say that the change
/// was not saved.
async fn reload(search: &SearchService) {
    if let Err(error) = reload_tax_names(search).await {
        tracing::error!(%error, "the tax names could not be read again after a change");
    }
}

fn invalid(field: &str, message: &str) -> laravel::Error {
    refused(ApiError::invalid(message).with_field(field))
}
