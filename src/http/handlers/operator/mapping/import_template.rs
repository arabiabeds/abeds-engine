//! An empty list for an operator to fill in.

use abeds_mapping::template;
use laravel::prelude::*;

pub async fn show() -> impl IntoResponse {
    let headers = [
        ("content-type", "text/csv; charset=utf-8"),
        ("content-disposition", "attachment; filename=\"mapping-template.csv\""),
    ];
    (headers, template())
}
