//! Takes over the database of the Go service, and refuses the one command that would delete it.

use abeds_db::baseline;
use laravel::console::{Console, command};
use laravel::{Error, db};

/// Record that this database has the schema which the program starts from.
///
/// Once, before the first `migrate` on the database that the Go service has made: otherwise `migrate` takes it for an empty
/// one and loads the whole schema into it. A database with one Go migration more or less is refused, and nothing changes.
#[command("baseline:adopt")]
pub async fn adopt_baseline(console: &mut Console) -> laravel::Result<()> {
    let is_new = db::transaction(async |tx| baseline::adopt(tx).await).await?;
    console.line(if is_new {
        "The baseline is recorded now."
    } else {
        "The baseline was recorded before."
    });
    Ok(())
}

/// Refused: it would delete the tables of every project in this database.
///
/// The framework's command of this name drops whatever is in the schemas of the search path, whoever made it, and
/// `public` is one of them. It asks first only where APP_ENV says production, which is not so on a developer's computer
/// whose DATABASE_URL names the live database. For a fresh start make an empty database and run `migrate`.
#[command("migrate:fresh")]
pub async fn refuse_to_start_over(
    /// Whatever the framework's command takes.
    #[arg(hide = true, allow_hyphen_values = true, trailing_var_arg = true)]
    options: Vec<String>,
) -> laravel::Result<()> {
    drop(options);
    Err(Error::msg(
        "migrate:fresh is switched off, because it deletes the tables of every project in this database; for a fresh \
         start make an empty database and run migrate",
    ))
}
