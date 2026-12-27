//! What developers of partners find in the portal: their keys, and everything they need to write a client.
//!
//! The documents are in `resources/developer`, as the Go service has them.

pub mod keys;
pub mod openapi;
pub mod postman;
pub mod protos;
pub mod sdk;

use std::path::PathBuf;

use laravel::http::Download;

/// The path of a document.
fn document(name: &str) -> PathBuf {
    laravel::config().app.resource_path("developer").join(name)
}

/// Offers files as one archive to save. The names in it are their paths.
async fn archive(name: &str, files: Vec<(String, Vec<u8>)>) -> laravel::Result<Download> {
    let packed = laravel::task::spawn_blocking(move || pack(files)).await??;
    Ok(Download::new(name, packed))
}

fn pack(files: Vec<(String, Vec<u8>)>) -> zip::result::ZipResult<Vec<u8>> {
    use std::io::{Cursor, Write as _};

    // Without the time of the packing, the same files make the same archive, and a browser that has it hears that.
    let options = zip::write::SimpleFileOptions::default();
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (path, contents) in files {
        archive.start_file(path, options)?;
        archive.write_all(&contents)?;
    }
    Ok(archive.finish()?.into_inner())
}
