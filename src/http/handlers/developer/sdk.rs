//! The .NET client of the partner API, as source code.

use std::path::{Path, PathBuf};

use laravel::http::Download;
use tokio::fs;

use super::{archive, document};

pub async fn show() -> laravel::Result<Download> {
    let folder = document("dotnet");
    let mut files = Vec::new();
    for path in files_below(&folder).await? {
        let name = path.strip_prefix(&folder)?.to_string_lossy().into_owned();
        files.push((name, fs::read(&path).await?));
    }
    archive("abeds-dotnet-sdk.zip", files).await
}

/// Every file of a folder and of those in it, always in the same order. What a build leaves there is not for others.
async fn files_below(folder: &Path) -> laravel::Result<Vec<PathBuf>> {
    let (mut files, mut folders) = (Vec::new(), vec![folder.to_owned()]);
    while let Some(folder) = folders.pop() {
        let mut entries = fs::read_dir(&folder).await?;
        while let Some(entry) = entries.next_entry().await? {
            let name = entry.file_name();
            if !entry.file_type().await?.is_dir() {
                files.push(entry.path());
            } else if name != "bin" && name != "obj" {
                folders.push(entry.path());
            }
        }
    }
    files.sort_unstable();
    Ok(files)
}
