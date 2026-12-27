//! The photos of a property as numbers. Two photos show the same when their numbers are nearly the same.

use abeds_foundation::json;
use laravel::Result;
use laravel::db;
use serde::Serialize;

use crate::text_array::TextArray;

/// A photo in the list that a supplier has of a property.
#[derive(Clone, Debug, PartialEq, Eq, db::FromRow)]
pub struct Listed {
    pub property_id: String,
    /// Its place in the list, from 0.
    pub position: i32,
    /// The largest one that the list has.
    pub url: String,
    /// In the supplier's own words or numbers. Empty when there is none, like the caption.
    pub category: String,
    pub caption: String,
}

/// The photos that these properties have a link to, by property, in the order of the supplier.
pub async fn listed<T: AsRef<str> + Sync>(property_ids: &[T]) -> Result<Vec<Listed>> {
    let property_ids = TextArray(property_ids);
    db::query!(
        "SELECT p.property_id, (i.place - 1)::int AS position, i.url, coalesce(i.photo->>'category', '') AS category,
                coalesce(i.photo->>'caption', '') AS caption
         FROM own_portal.properties p
         CROSS JOIN LATERAL (
             SELECT photo, place,
                    coalesce(nullif(btrim(photo->'links'->'1000px'->>'href'), ''),
                             nullif(btrim(photo->'links'->'350px'->>'href'), ''),
                             nullif(btrim(photo->'links'->'70px'->>'href'), '')) AS url
             FROM jsonb_array_elements(
                 CASE WHEN jsonb_typeof(p.raw_payload->'images') = 'array' THEN p.raw_payload->'images' ELSE '[]' END)
                 WITH ORDINALITY AS list (photo, place)
         ) i
         WHERE p.property_id = ANY({property_ids}::text[]) AND i.url IS NOT NULL
         ORDER BY p.property_id, i.place"
    )
    .select_as()
    .await
}

/// The photos of these properties that somebody has looked at already, each as its property and its address. Those that did
/// not come are left out when it is `without_failed`.
pub async fn known<T: AsRef<str> + Sync>(property_ids: &[T], without_failed: bool) -> Result<Vec<(String, String)>> {
    let property_ids = TextArray(property_ids);
    db::query!(
        "SELECT property_id, url
         FROM own_portal.property_image_hashes
         WHERE property_id = ANY({property_ids}::text[]) AND NOT ({without_failed} AND status = 'http_error')"
    )
    .select_as()
    .await
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Hashed {
    pub property_id: String,
    pub position: i32,
    pub url: String,
    pub category: String,
    pub caption: String,
    /// `ok`, or why there is no number: `http_error`, `decode_error` or `unsupported`.
    pub status: &'static str,
    pub hash: Option<i64>,
    pub width: Option<i32>,
    pub height: Option<i32>,
}

/// Writes down what became of some photos. The key of a photo is the SHA-256 of its address.
pub async fn store(photos: &[Hashed]) -> Result<()> {
    let photos = json::to_raw(&photos)?.get().to_owned();
    db::query!(
        "INSERT INTO own_portal.property_image_hashes
             (property_id, url_key, position, url, category, caption, dhash, width, height, status)
         SELECT p.property_id, encode(sha256(convert_to(p.url, 'UTF8')), 'hex'), p.position, p.url, nullif(p.category, ''), nullif(p.caption, ''), p.hash,
                p.width, p.height, p.status
         FROM jsonb_to_recordset({photos}::text::jsonb) AS p (
             property_id text, position int, url text, category text, caption text, hash bigint, width int, height int,
             status text)
         ON CONFLICT (property_id, url_key) DO UPDATE
            SET position = excluded.position, url = excluded.url, category = excluded.category,
                caption = excluded.caption, dhash = excluded.dhash, phash = NULL, width = excluded.width,
                height = excluded.height, status = excluded.status, fetched_at = now()"
    )
    .statement()
    .await?;
    Ok(())
}
