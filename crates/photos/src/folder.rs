//! The folder of the photos: a file for each, so that a photo comes from its supplier once.
//!
//! ```text
//! ab/cd/abcd…    a photo, named by the hash of its address
//! ab/cd/.tmp-…   one that is being written. A server that dies leaves it behind.
//! ```
//!
//! When a file was read last says when its photo was loaded last, to a day. That is written down here, because most
//! systems do not do it for each time. When it was changed never moves, since that is what a browser asks about.
//!
//! The folder may be deleted at any time. Whatever else lies in it is left alone.

use std::fs::{self, DirEntry, File, FileTimes};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use laravel::task;
use sha2::{Digest as _, Sha256};

use crate::kind::Kind;

const TEMPORARY: &str = ".tmp-";
/// No photo takes that long to write.
const ABANDONED: Duration = Duration::from_secs(60 * 60);
/// So that a photo everybody loads is not written to for each of them.
const NOTED_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// The name of a photo in the folder: the hash of its address at the supplier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Key([u8; 32]);

impl Key {
    pub fn of(source: &str) -> Self {
        Self(Sha256::digest(source).into())
    }

    fn parse(name: &str) -> Option<Self> {
        let mut key = [0; 32];
        hex::decode_to_slice(name, &mut key).ok()?;
        Some(Self(key))
    }

    pub fn name(self) -> String {
        hex::encode(self.0)
    }
}

/// A photo that lies in the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Kept {
    pub path: PathBuf,
    pub kind: Kind,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tidied {
    /// How many bytes the photos take now.
    pub bytes: u64,
    /// How many of them were deleted.
    pub deleted: usize,
}

#[derive(Clone)]
pub(crate) struct Folder {
    path: PathBuf,
    /// How many bytes all photos may take together. It is looked at every now and then, so there can be more for a while.
    room: u64,
}

impl Folder {
    pub fn open(path: PathBuf, room: u64) -> io::Result<Self> {
        fs::create_dir_all(&path)?;
        Ok(Self { path, room })
    }

    /// `None` when it is not there, and also when it cannot be read: then it is fetched again.
    pub async fn find(&self, key: Key) -> Option<Kept> {
        let path = self.place(key);
        task::spawn_blocking(move || read(path).ok().flatten()).await.ok()?
    }

    /// Where a photo that is being fetched is written until it is complete. Nobody finds it there.
    pub async fn draft(&self, key: Key) -> io::Result<Draft> {
        let place = self.place(key);
        let number = getrandom::u64().map_err(io::Error::other)?;
        let path = place.with_file_name(format!("{TEMPORARY}{number:016x}"));
        tokio::fs::create_dir_all(path.parent().expect("it lies in two folders")).await?;
        let file = tokio::fs::File::create_new(&path).await?;
        Ok(Draft {
            file,
            path: Some(path),
            place,
        })
    }

    /// Deletes the photos that nobody has loaded for the longest time, until a tenth of the room is free again.
    pub async fn tidy(&self) -> io::Result<Tidied> {
        let folder = self.clone();
        task::spawn_blocking(move || folder.tidy_now(SystemTime::now()))
            .await
            .map_err(io::Error::other)?
    }

    fn tidy_now(&self, now: SystemTime) -> io::Result<Tidied> {
        let mut photos = Vec::new();
        for file in files(&self.path)? {
            let (Ok(about), Some(name)) = (file.metadata(), file.file_name().into_string().ok()) else {
                continue;
            };
            if name.starts_with(TEMPORARY) {
                if now.duration_since(about.modified()?).is_ok_and(|age| age > ABANDONED) {
                    let _ = fs::remove_file(file.path());
                }
            } else if let Some(key) = Key::parse(&name) {
                photos.push((about.accessed()?, key, about.len()));
            }
        }
        let mut tidied = Tidied {
            bytes: photos.iter().map(|(_, _, size)| size).sum(),
            deleted: 0,
        };
        if tidied.bytes <= self.room {
            return Ok(tidied);
        }
        photos.sort_unstable();
        for (loaded, key, size) in photos {
            if tidied.bytes <= self.room - self.room / 10 {
                break;
            }
            let path = self.place(key);
            // Somebody may have loaded it in the meantime.
            let is_unused = fs::metadata(&path).is_ok_and(|about| about.accessed().is_ok_and(|now| now == loaded));
            if is_unused && fs::remove_file(&path).is_ok() {
                tidied.bytes -= size;
                tidied.deleted += 1;
            }
        }
        Ok(tidied)
    }

    fn place(&self, key: Key) -> PathBuf {
        let name = key.name();
        self.path.join(&name[..2]).join(&name[2..4]).join(name)
    }
}

/// A photo that is being written. It disappears when it is dropped before it is complete.
pub(crate) struct Draft {
    pub file: tokio::fs::File,
    path: Option<PathBuf>,
    place: PathBuf,
}

impl Draft {
    /// Puts the photo into the folder. It appears there as a whole, also for another process with the same folder.
    pub async fn finish(mut self) -> io::Result<PathBuf> {
        let path = self.path.as_ref().expect("it is finished once");
        tokio::fs::rename(path, &self.place).await?;
        self.path = None;
        Ok(self.place.clone())
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        if let Some(path) = &self.path {
            let _ = fs::remove_file(path);
        }
    }
}

fn read(path: PathBuf) -> io::Result<Option<Kept>> {
    let mut file = File::open(&path)?;
    let about = file.metadata()?;
    let mut start = [0; Kind::LENGTH];
    let length = file.read(&mut start)?;
    let Some(kind) = Kind::of(&start[..length]) else {
        return Ok(None);
    };
    if about.accessed()?.elapsed().is_ok_and(|age| age > NOTED_EVERY) {
        let _ = file.set_times(FileTimes::new().set_accessed(SystemTime::now()));
    }
    let size = about.len();
    Ok(Some(Kept { path, kind, size }))
}

/// Every file in the two levels of folders. One that disappears meanwhile is left out.
fn files(folder: &Path) -> io::Result<impl Iterator<Item = DirEntry>> {
    let within = |folder: DirEntry| fs::read_dir(folder.path()).into_iter().flatten().flatten();
    Ok(fs::read_dir(folder)?.flatten().flat_map(within).flat_map(within))
}

#[cfg(test)]
mod tests {
    use super::*;

    const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0, 0, 0, 0, 0, 0];

    fn at(hours: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(hours * 60 * 60)
    }

    fn write(path: &Path, time: SystemTime) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, JPEG).unwrap();
        let times = FileTimes::new().set_accessed(time).set_modified(time);
        File::open(path).unwrap().set_times(times).unwrap();
    }

    #[test]
    fn a_full_folder_loses_what_nobody_has_loaded_for_the_longest_time() {
        let directory = tempfile::tempdir().unwrap();
        let folder = Folder::open(directory.path().to_owned(), 100).unwrap();
        let photos: Vec<PathBuf> = (0..12)
            .map(|number| folder.place(Key::of(&number.to_string())))
            .collect();
        for (hour, photo) in (0..).zip(&photos) {
            write(photo, at(hour));
        }
        let beside = |name: &str| photos[11].with_file_name(name);
        let others = [beside(".tmp-old"), beside(".tmp-new"), beside("notes.txt")];
        for (other, hour) in others.iter().zip([0, 11, 0]) {
            write(other, at(hour));
        }

        // 120 bytes are more than 100, so 90 stay.
        let tidied = folder.tidy_now(at(12)).unwrap();
        assert_eq!(tidied, Tidied { bytes: 90, deleted: 3 });
        assert_eq!(photos.iter().position(|photo| photo.exists()), Some(3));
        assert_eq!(others.map(|other| other.exists()), [false, true, true]);
        assert_eq!(folder.tidy_now(at(12)).unwrap().deleted, 0);
    }

    #[test]
    fn loading_a_photo_keeps_it_from_being_the_oldest() {
        let directory = tempfile::tempdir().unwrap();
        let folder = Folder::open(directory.path().to_owned(), 19).unwrap();
        let (loaded, forgotten) = (folder.place(Key::of("loaded")), folder.place(Key::of("forgotten")));
        write(&loaded, at(0));
        write(&forgotten, at(1));

        let kept = read(loaded.clone()).unwrap().unwrap();
        assert_eq!((kept.kind, kept.size), (Kind::Jpeg, 10));
        assert_eq!(fs::metadata(&loaded).unwrap().modified().unwrap(), at(0));
        assert_eq!(folder.tidy_now(at(2)).unwrap(), Tidied { bytes: 10, deleted: 1 });
        assert_eq!((loaded.exists(), forgotten.exists()), (true, false));
    }
}
