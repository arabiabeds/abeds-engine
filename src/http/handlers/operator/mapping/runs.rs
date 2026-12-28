//! The long jobs that find the pairs, beside the server.

use abeds_mapping::{Rerun, newest_runs};
use laravel::config::Section;
use laravel::prelude::*;

use super::limit;
use crate::config::mapping::BatchRuns;
use crate::http::answers::ok;

const USUAL: i64 = 50;
const MOST: i64 = 200;

#[laravel::query]
pub struct Wanted {
    #[default]
    limit: i64,
}

pub async fn index(settings: Section<BatchRuns>, Query(wanted): Query<Wanted>) -> laravel::Result<Response> {
    let rerun = Rerun {
        image: &settings.image,
        env_file: &settings.env_file,
    };
    let limit = limit(wanted.limit, USUAL, MOST).cast_signed();
    ok(&newest_runs(limit, settings.broken_after, &rerun).await?)
}
