//! The requests of the partner API for Postman, and the settings they are sent with.

use laravel::http::File;
use laravel::prelude::*;

use super::document;

pub async fn show(Params(file): Params<String>) -> laravel::Result<File> {
    let name = match &*file {
        "collection.json" => "abeds-partner-api.postman_collection.json",
        "environment.json" => "abeds-partner-api.postman_environment.json",
        _ => return Err(laravel::abort(404)),
    };
    Ok(File::download(document("postman").join(name)))
}
