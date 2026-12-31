//! The move of the partner keys from the settings into the database.

use abeds_auth::api_clients::{self, Import};
use abeds_auth::client::Clients;
use laravel::config::Section;
use laravel::console::{Console, command};
use laravel::container::Inject;

use crate::config::platform::SignIn;

/// Copy the partner keys of API_CLIENTS into the database, where the server reads them.
///
/// It can be repeated, and changes no key that is there already. When one of them differs, nothing is copied. No secret is
/// ever shown.
#[command("partner-keys:import")]
pub async fn import_partner_keys(
    /// Only say what would be copied.
    #[arg(long)]
    dry_run: bool,
    settings: Section<SignIn>,
    clients: Inject<Clients>,
    console: &mut Console,
) -> laravel::Result<()> {
    let import = api_clients::import(&clients, &settings.api_clients, dry_run).await?;
    let Import {
        added,
        unchanged,
        kept,
        without_client,
    } = &import;
    let mut list = |what: &str, keys: &[String]| {
        if !keys.is_empty() {
            console.line(format!("{what}: {}", keys.join(", ")));
        }
    };
    list(if dry_run { "To copy" } else { "Copied" }, added);
    list("There already", unchanged);
    list("Changed in the portal since, and left as they are", kept);
    list(
        "Live keys of no client, whose live bookings are refused",
        without_client,
    );
    console.line(if dry_run {
        "Nothing was written."
    } else {
        "Every key was read back and compared."
    });
    Ok(())
}
