//! The OpenAPI document. An operator gets all of it, everybody else the part that is about the partner API.

use std::collections::BTreeSet;

use abeds_auth::portal::PortalPrincipal;
use axum::Extension;
use laravel::http::Download;
use serde_json::Value;

use super::document;

/// What `/client/v1` has and no partner builds on: the answer of a supplier as it came, and what suppliers send us.
const NOT_FOR_PARTNERS: [&str; 2] = [
    "/client/v1/content/properties/{property_id}/raw",
    "/client/v1/suppliers/",
];

pub async fn show(Extension(user): Extension<PortalPrincipal>) -> laravel::Result<Download> {
    let whole = tokio::fs::read(document("openapi.json")).await?;
    if user.is_operator() {
        return Ok(Download::new("abeds-openapi.json", whole));
    }
    let part = laravel::task::spawn_blocking(move || for_partners(&whole)).await??;
    Ok(Download::new("arabiabeds-partner-api-v1.openapi.json", part))
}

/// Keeps the addresses of the partner API, the components they lead to and the tags they use. What the document says about
/// our staff, the agencies and the suppliers so never reaches a partner, whatever somebody adds to it.
fn for_partners(document: &[u8]) -> serde_json::Result<Vec<u8>> {
    let mut document: Value = serde_json::from_slice(document)?;
    if let Some(paths) = document["paths"].as_object_mut() {
        paths.retain(|path, _| is_for_partners(path));
    }

    let mut reached = BTreeSet::new();
    reach(&document["paths"], &document["components"], &mut reached);
    if let Some(components) = document["components"].as_object_mut() {
        for (section, entries) in components.iter_mut() {
            // Those are named by the document itself and not by a reference.
            if let (Some(entries), true) = (entries.as_object_mut(), section != "securitySchemes") {
                entries.retain(|name, _| reached.contains(&format!("{section}/{name}")));
            }
        }
        components.retain(|_, entries| entries.as_object().is_none_or(|entries| !entries.is_empty()));
    }

    let operations = document["paths"].as_object().into_iter().flatten();
    let operations = operations.flat_map(|(_, path)| path.as_object().into_iter().flatten());
    let tags = operations.flat_map(|(_, operation)| operation["tags"].as_array().into_iter().flatten());
    let used: BTreeSet<_> = tags.filter_map(Value::as_str).map(str::to_owned).collect();
    if let Some(tags) = document["tags"].as_array_mut() {
        tags.retain(|tag| tag["name"].as_str().is_some_and(|name| used.contains(name)));
    }
    serde_json::to_vec_pretty(&document)
}

fn is_for_partners(path: &str) -> bool {
    let is_left_out = |rule: &str| path == rule || (rule.ends_with('/') && path.starts_with(rule));
    path.starts_with("/client/v1/") && !NOT_FOR_PARTNERS.iter().any(|rule| is_left_out(rule))
}

/// Collects the components that a part of the document refers to, and those they refer to themselves, as `section/name`.
fn reach(part: &Value, components: &Value, reached: &mut BTreeSet<String>) {
    match part {
        Value::Object(fields) => {
            let component = fields.get("$ref").and_then(Value::as_str);
            let component = component.and_then(|name| name.strip_prefix("#/components/"));
            if let Some((section, name)) = component.and_then(|component| component.split_once('/'))
                && reached.insert(format!("{section}/{name}"))
            {
                reach(&components[section][name], components, reached);
            }
            fields.values().for_each(|field| reach(field, components, reached));
        }
        Value::Array(entries) => entries.iter().for_each(|entry| reach(entry, components, reached)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;

    use serde_json::json;

    use super::*;

    const WHOLE: &[u8] = include_bytes!("../../../../resources/developer/openapi.json");
    /// See `parity/goldens/openapi`.
    const GO: &[u8] = include_bytes!("../../../../parity/goldens/openapi/partners.json.gz");

    fn part_of(document: &[u8]) -> Value {
        serde_json::from_slice(&for_partners(document).unwrap()).unwrap()
    }

    /// Go writes `636.0` as `636`.
    fn without_fractions_of_nothing(mut value: Value) -> Value {
        match &mut value {
            Value::Number(number) => *number = serde_json::Number::from_f64(number.as_f64().unwrap()).unwrap(),
            Value::Array(entries) => entries.iter_mut().for_each(|entry| {
                *entry = without_fractions_of_nothing(entry.take());
            }),
            Value::Object(fields) => fields.values_mut().for_each(|field| {
                *field = without_fractions_of_nothing(field.take());
            }),
            _ => {}
        }
        value
    }

    #[test]
    fn partners_get_the_same_part_as_from_the_go_service() {
        let mut go = Vec::new();
        flate2::read::GzDecoder::new(GO).read_to_end(&mut go).unwrap();
        let go = without_fractions_of_nothing(serde_json::from_slice(&go).unwrap());
        let ours = without_fractions_of_nothing(part_of(WHOLE));

        assert!(ours["paths"].as_object().unwrap().len() > 20);
        for section in ["paths", "components", "tags"] {
            assert!(ours[section] == go[section], "another {section}");
        }
        assert!(ours == go);
    }

    #[test]
    fn partners_read_nothing_about_the_rest() {
        let schema = |name: &str| json!({"$ref": format!("#/components/schemas/{name}")});
        let operation = |tag: &str, name: &str| json!({"get": {"tags": [tag], "schema": schema(name)}});
        let whole = json!({
            "paths": {
                "/client/v1/bookings": operation("Bookings", "Booking"),
                "/client/v1/content/properties/{property_id}/raw": operation("Raw", "Raw"),
                "/client/v1/suppliers/deliveries": operation("Raw", "Raw"),
                "/internal/v1/clients": operation("Clients", "Client"),
            },
            "components": {
                "schemas": {
                    "Booking": {"properties": {"room": schema("Room")}},
                    "Room": {"items": schema("Booking")},
                    "Raw": {},
                    "Client": {"properties": {"room": schema("Room")}},
                },
                "parameters": {"client_id": {}},
                "securitySchemes": {"Signature": {}},
            },
            "tags": [{"name": "Bookings"}, {"name": "Raw"}, {"name": "Clients"}],
        });
        let part = part_of(whole.to_string().as_bytes());
        let names = |section: &Value| section.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(names(&part["paths"]), ["/client/v1/bookings"]);
        assert_eq!(names(&part["components"]["schemas"]), ["Booking", "Room"]);
        // It is named without a reference. A section with nothing in it is gone.
        assert_eq!(names(&part["components"]), ["schemas", "securitySchemes"]);
        assert_eq!(part["tags"], json!([{"name": "Bookings"}]));
    }
}
