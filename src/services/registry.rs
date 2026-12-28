//! The suppliers as our own staff looks after them.

use abeds_foundation::seal::Sealer;
use abeds_registry::Registry;
use abeds_search::SearchService;
use laravel::container::singleton;
use laravel::prelude::*;

#[singleton]
async fn registry(search: Inject<SearchService>, sealer: Inject<Sealer>) -> laravel::Result<Registry> {
    Ok(Registry::new(search.into(), Sealer::clone(&sealer)))
}
