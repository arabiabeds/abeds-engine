//! The photos of hotels at our own address, for the partners whose servers are on the list.

use abeds_foundation::error::ApiError;
use abeds_photos::{Opened, PLACEHOLDER, Photo, Refusal};
use laravel::http::File;
use laravel::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use laravel::prelude::*;

use crate::http::answers::refused;
use crate::http::caller;
use crate::services::photos::OwnPhotos;

const FOR_A_WEEK: &str = "public, max-age=604800";
/// The next one who asks may get the photo.
const FOR_A_MOMENT: &str = "public, max-age=300";

/// The photo, or a grey picture with a header that says so when the supplier does not have it any more. A client shows
/// whatever comes, and nothing at all would look broken.
pub async fn show(
    photos: Inject<OwnPhotos>,
    Params((signature, name)): Params<(String, String)>,
    request: Request,
) -> laravel::Result<Response> {
    let photos = photos.0.as_ref().ok_or_else(no_such_photo)?;
    let opened = photos.open(caller::address(&request), &signature, &name).await;
    match opened {
        Ok(Opened::Photo(Photo { path, mime })) => {
            let photo = File::new(path).content_type(mime);
            Ok(photo.with_header(CACHE_CONTROL, FOR_A_WEEK).into_response())
        }
        Ok(Opened::Missing) => {
            let headers = [(CONTENT_TYPE, "image/png"), (CACHE_CONTROL, FOR_A_MOMENT)];
            let response = (headers, PLACEHOLDER).into_response();
            Ok(response.with_header("x-abeds-image-fallback", "1"))
        }
        Err(Refusal::NoSuchPhoto) => Err(no_such_photo()),
        Err(Refusal::NotAllowed) => {
            let message = "this address is not allowed to use the ArabiaBeds image CDN";
            Err(refused(ApiError::forbidden(message)))
        }
    }
}

fn no_such_photo() -> laravel::Error {
    refused(ApiError::not_found("no such image"))
}
