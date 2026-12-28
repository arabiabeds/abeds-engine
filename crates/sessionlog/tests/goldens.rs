//! The session log compared with what the Go service recorded: see `parity/goldens/sessionlog`.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use abeds_foundation::seal::Sealer;
use abeds_sessionlog::store::{Filter, LoggedSession, Settings};
use abeds_sessionlog::{
    Entry, EntryKind, Exchange, Kind, Meta, NewSession, Recorder, Relation, SessionId, Store, SupplierAccount, redact,
};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::{DeflateEncoder, GzEncoder};
use http::{HeaderMap, HeaderName, HeaderValue, Request, Response, request, response};
use jiff::Timestamp;
use laravel::Application;
use laravel::db::DatabaseManager;
use serde_json::{Value, json};

/// 32 times the byte 7.
const KEY: &str = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .create()
}

#[test]
fn secrets_are_cut_like_in_the_go_service() {
    let golden = golden("redaction.json.gz");
    for case in list(&golden["bodies"]) {
        let (body, expected) = (bytes(&case["body"]), bytes(&case["out"]));
        let redacted = redact::body(&body, text(&case["type"]));
        assert_eq!(
            String::from_utf8_lossy(&redacted),
            String::from_utf8_lossy(&expected),
            "{:?} as {}",
            String::from_utf8_lossy(&body),
            case["type"]
        );
        assert_eq!(*redacted, *expected);
    }
    for case in list(&golden["urls"]) {
        assert_eq!(redact::url(text(&case["url"])), text(&case["out"]), "{case}");
    }
    for case in list(&golden["headers"]) {
        let mut headers = HeaderMap::new();
        for header in list(&case["headers"]) {
            let name: HeaderName = text(&header[0]).parse().unwrap();
            headers.append(name, HeaderValue::from_bytes(text(&header[1]).as_bytes()).unwrap());
        }
        assert_eq!(redact::headers(&headers), case["out"], "{case}");
    }
}

/// With `SESSIONLOG_RUST_DIR` the files are left there, for the Go service to read.
#[laravel::test(app = app)]
async fn a_session_is_written_like_in_the_go_service(app: Application) -> laravel::Result<()> {
    let temporary = tempfile::tempdir()?;
    let directory = std::env::var_os("SESSIONLOG_RUST_DIR").map_or(temporary.path().to_owned(), PathBuf::from);
    let store = open(&app, &directory).await?;
    play(&store).await?;

    let written = dump(&store).await?;
    let expected = golden("writer.json.gz");
    assert_eq!(written.len(), list(&expected).len());
    for (written, expected) in written.iter().zip(list(&expected)) {
        assert_eq!(written["session"], expected["session"]);
        assert_eq!(written["links"], expected["links"]);
        assert_eq!(list(&written["entries"]).len(), list(&expected["entries"]).len());
        for (written, expected) in list(&written["entries"]).iter().zip(list(&expected["entries"])) {
            assert_eq!(written, expected);
        }
    }
    store.close().await;
    Ok(())
}

#[laravel::test(app = app)]
async fn the_go_services_files_are_read(app: Application) -> laravel::Result<()> {
    let golden = golden("store.json.gz");
    let directory = tempfile::tempdir()?;
    unpack(&golden["files"], directory.path())?;
    let store = open(&app, directory.path()).await?;

    let sizes = |stats: &Value| {
        list(&stats["files"])
            .iter()
            .map(|file| file["path"].clone())
            .collect::<Vec<_>>()
    };
    let stats = serde_json::to_value(store.stats().await?)?;
    for field in [
        "sessions",
        "linked",
        "by_kind",
        "day_files",
        "archive_files",
        "oldest_day",
        "retention_days",
    ] {
        assert_eq!(stats[field], golden["stats"][field], "{field}");
    }
    assert_eq!(sizes(&stats), sizes(&golden["stats"]));

    for expected in list(&golden["sessions"]) {
        let id = SessionId::parse(text(&expected["session"]["id"])).unwrap();
        let session = store.find(&id).await?.unwrap();
        assert_eq!(serde_json::to_value(&session)?, expected["session"]);

        let entries = store.entries(&session).await?;
        assert_eq!(serde_json::to_value(&entries)?, expected["entries"]);
        for (entry, expected) in entries.iter().zip(list(&expected["bodies"])) {
            assert_eq!(store.body(&session, entry.seq).await?.unwrap(), bytes(expected));
        }
        let links = serde_json::to_value(store.links(&id).await?)?;
        assert_eq!(links, expected["links"]);
    }

    for case in list(&golden["lists"]) {
        let (sessions, total) = store.list(filter(&case["filter"])).await?;
        let ids: Vec<&str> = sessions.iter().map(|session| session.id.as_str()).collect();
        assert_eq!(json!(ids), case["ids"], "{}", case["filter"]);
        assert_eq!(total, case["total"].as_u64().unwrap(), "{}", case["filter"]);
    }
    store.close().await;
    Ok(())
}

#[laravel::test(app = app)]
async fn a_session_the_go_service_began_goes_on(app: Application) -> laravel::Result<()> {
    let golden = golden("store.json.gz");
    let directory = tempfile::tempdir()?;
    unpack(&golden["files"], directory.path())?;
    let store = open(&app, directory.path()).await?;

    let filter = Filter {
        itinerary_id: Some("IT-2".to_owned()),
        ..Filter::default()
    };
    // One of them is in the archive, the others in the file of their day...
    for before in store.list(filter).await?.0 {
        let id = SessionId::parse(&before.id).unwrap();
        let entries = store.entries(&before).await?.len();
        let recorder = Recorder::resume(store.clone(), &id).await?.unwrap();
        recorder.note("from_rust", Meta::new()).await;
        recorder.finish(true).await;
        store.flush().await;

        let after = store.find(&id).await?.unwrap();
        let last = store.entries(&after).await?.pop().unwrap();
        assert_eq!(
            (last.name.as_str(), last.seq),
            ("from_rust", i64::try_from(entries)? + 1)
        );
        assert_eq!((last.step, after.steps), (before.steps + 1, before.steps + 1));
        assert_eq!((after.status.as_str(), &after.file), ("ok", &before.file));
    }
    store.close().await;
    Ok(())
}

// The scenario of `play` in the Go recorder, call for call.
async fn play(store: &Store) -> laravel::Result<()> {
    let partner = NewSession {
        kind: Kind::Shopping,
        principal: "key1".to_owned(),
        client_id: "key1".to_owned(),
        organization_id: 3,
    };
    let (xml, js) = (("content-type", "text/xml"), ("content-type", "application/json"));

    // A search that asks two suppliers.
    let search = Recorder::new(store.clone(), partner.clone());
    let first = search.id().await;
    let body = br#"{"destination":"Dubai","secret":"no"}"#;
    let mut entry = Entry::new(
        EntryKind::ClientRequest,
        "POST /client/v1/search",
        fields(json!({"method": "POST", "path": "/client/v1/search"})),
    )
    .with_body(redact::body(body, js.1).into_owned(), js.1);
    entry.size = body.len();
    search.record(entry).await;

    let hotels = format!("<Hotel/>{}", "<Room/>".repeat(400));
    Call::new("juniper", "POST", "https://xml.example.test/ws?wsdl")
        .headers(&[xml, ("soapaction", r#""http://www.example.test/HotelAvail""#)])
        .body(r#"<Avail><Login Password="p" Email="e"/></Avail>"#)
        .answered(&search, 200, &[xml, ("content-encoding", "gzip")], &gzipped(&hotels))
        .await;
    Call::new("hyperguest", "GET", "https://hg.example.test/2.0/?token=t&nights=2")
        .account("second")
        .answered(
            &search,
            200,
            &[js, ("content-encoding", "deflate")],
            &deflated(r#"{"results":[]}"#),
        )
        .await;
    Call::new("hyperguest", "GET", "https://hg.example.test/2.0/?nights=2")
        .account("second")
        .answered(&search, 502, &[("content-encoding", "gzip")], b"not compressed")
        .await;
    Call::new("expedia", "GET", "https://rapid.example.test/v3/x")
        .answered(
            &search,
            200,
            &[("content-encoding", "gzip")],
            b"\x1f\x8b\x08\0\0\0\0\0\0\xffKTH",
        )
        .await;
    search
        .summarize(fields(
            json!({"destination": "Dubai", "nights": 2, "price": 1234.5, "text": "<&>"}),
        ))
        .await;
    let mut entry =
        Entry::new(EntryKind::ClientResponse, "POST /client/v1/search", Meta::new()).with_body(b"x".repeat(3000), js.1);
    entry.status = 200;
    search.record(entry).await;
    search.finish(true).await;
    search.finish(false).await;
    store.flush().await;

    // Its booking, which names the search through its offer.
    let booking = Recorder::new(store.clone(), partner);
    booking
        .record(Entry::new(
            EntryKind::ClientRequest,
            "POST /client/v1/bookings",
            Meta::new(),
        ))
        .await;
    assert!(booking.resolve(&first).await);
    assert!(!booking.resolve(&first).await);
    Call::new("expedia", "POST", "https://rapid.example.test/v3/itineraries?token=t")
        .headers(&[js])
        .body(r#"{"password":"p"}"#)
        .failed(&booking, "connection reset")
        .await;
    booking.set_kind(Kind::Booking).await;
    booking.link("IT-1", Relation::Created).await;
    booking.link("IT-2", Relation::Created).await;
    booking.link("", Relation::Created).await;
    booking
        .summarize(fields(json!({"nights": 3, "itinerary": "IT-1"})))
        .await;
    booking.finish(false).await;
    store.flush().await;

    // Somebody else names that session, and gets their own.
    let stranger = NewSession {
        kind: Kind::Cancellation,
        principal: "portal:op".to_owned(),
        client_id: String::new(),
        organization_id: 0,
    };
    let cancel = Recorder::new(store.clone(), stranger);
    assert!(!cancel.resolve(&first).await);
    cancel
        .note("session_header_refused", fields(json!({"header": first.as_str()})))
        .await;
    Call::new("juniper", "POST", "https://xml.example.test/ws")
        .headers(&[xml])
        .body(r#"<Cancel OnlyCancellationFees="true"/>"#)
        .answered(&cancel, 200, &[], b"<ok/>")
        .await;
    Call::new("hyperguest", "POST", "https://hg.example.test/cancel")
        .headers(&[js])
        .body(r#"{"simulation":true}"#)
        .answered(&cancel, 200, &[js], b"{}")
        .await;
    for body in [
        r#"{"subResNo":"2","Profile":{"Code":"A"}}"#,
        r#"{"subResNo":""}"#,
        r#"{"a":1,"subResNo":""#,
    ] {
        Call::new("iol", "POST", "https://iol.example.test/cancel")
            .headers(&[js])
            .body(body)
            .answered(&cancel, 200, &[js], b"{}")
            .await;
    }
    cancel.link("IT-1", Relation::Touched).await;
    cancel.finish(false).await;
    store.flush().await;

    // Follow-up work without a request.
    let follow_up = Recorder::resume(store.clone(), &first).await?.unwrap();
    follow_up.note("follow_up", fields(json!({"done": true}))).await;
    follow_up.link("IT-1", Relation::Touched).await;
    follow_up.finish(true).await;
    store.flush().await;
    Ok(())
}

struct Call {
    account: SupplierAccount,
    request: request::Parts,
    body: &'static str,
}

impl Call {
    fn new(supplier: &str, method: &str, url: &str) -> Self {
        let request = Request::builder().method(method).uri(url).body(()).unwrap();
        Self {
            account: SupplierAccount {
                supplier: supplier.to_owned(),
                account: None,
            },
            request: request.into_parts().0,
            body: "",
        }
    }

    fn account(mut self, account: &str) -> Self {
        self.account.account = Some(account.to_owned());
        self
    }

    fn headers(mut self, headers: &[(&'static str, &'static str)]) -> Self {
        for (name, value) in headers {
            self.request.headers.insert(*name, HeaderValue::from_static(value));
        }
        self
    }

    fn body(mut self, body: &'static str) -> Self {
        self.body = body;
        self
    }

    async fn answered(self, recorder: &Recorder, status: u16, headers: &[(&'static str, &'static str)], body: &[u8]) {
        let mut response = Response::builder().status(status);
        for (name, value) in headers {
            response = response.header(*name, *value);
        }
        let response: response::Parts = response.body(()).unwrap().into_parts().0;
        self.start(recorder).await.answered(&response, body, None).await;
    }

    async fn failed(self, recorder: &Recorder, error: &str) {
        self.start(recorder)
            .await
            .failed(&io::Error::other(error.to_owned()))
            .await;
    }

    async fn start(self, recorder: &Recorder) -> Exchange {
        Exchange::start(recorder.clone(), self.account, &self.request, self.body.as_bytes()).await
    }
}

/// Everything the store holds, the oldest session first, without what differs from run to run.
async fn dump(store: &Store) -> laravel::Result<Vec<Value>> {
    let (mut sessions, _) = store.list(Filter::default()).await?;
    sessions.sort_by_key(|session| session.started_at);
    let mut names = Names::default();
    for session in &sessions {
        names.of("s", &session.id);
    }

    let mut dump = Vec::new();
    for session in &sessions {
        let mut entries = Vec::new();
        for entry in store.entries(session).await? {
            let body = store.body(session, entry.seq).await?.unwrap();
            let mut line = serde_json::to_value(&entry)?;
            let fields = line.as_object_mut().unwrap();
            fields.remove("at");
            fields.remove("duration_ms");
            fields["session_id"] = names.of("s", &entry.session_id);
            fields.insert("body".to_owned(), String::from_utf8_lossy(&body).into());
            if let Some(meta) = fields.get_mut("meta") {
                for (field, prefix) in [("exchange", "e"), ("header", "s")] {
                    if let Some(id) = meta.get(field).and_then(Value::as_str) {
                        meta[field] = names.of(prefix, id);
                    }
                }
            }
            entries.push(line);
        }
        let links = store.links(&SessionId::parse(&session.id).unwrap()).await?;
        let links = links
            .iter()
            .map(|link| json!({"itinerary_id": link.itinerary_id, "relation": link.relation}));
        dump.push(json!({
            "session": header(session, &mut names)?,
            "entries": entries,
            "links": links.collect::<Vec<_>>(),
        }));
    }
    Ok(dump)
}

fn header(session: &LoggedSession, names: &mut Names) -> laravel::Result<Value> {
    let mut header = serde_json::to_value(session)?;
    let fields = header.as_object_mut().unwrap();
    for field in ["started_at", "last_at", "bytes"] {
        fields.remove(field);
    }
    fields["id"] = names.of("s", &session.id);
    let day = SessionId::parse(&session.id).unwrap().day().to_string();
    fields["file"] = session.file.replace(&day, "DAY").into();
    Ok(header)
}

#[derive(Default)]
struct Names(HashMap<String, String>);

impl Names {
    fn of(&mut self, prefix: &str, id: &str) -> Value {
        let next = format!("{prefix}{}", self.0.len());
        self.0.entry(id.to_owned()).or_insert(next).clone().into()
    }
}

fn filter(case: &Value) -> Filter {
    let given = |field: &str| Some(text(&case[field]).to_owned()).filter(|value| !value.is_empty());
    let time = |field: &str| case.get(field).map(|at| text(at).parse::<Timestamp>().unwrap());
    let kind = given("kind").map(|kind| Kind::ALL.into_iter().find(|known| known.as_str() == kind).unwrap());
    Filter {
        itinerary_id: given("itinerary_id"),
        kind,
        status: given("status"),
        principal: given("principal"),
        client_id: given("client_id"),
        started_from: time("from"),
        started_before: time("to"),
        text: given("text"),
        limit: case["limit"].as_u64().filter(|limit| *limit > 0),
        offset: case["offset"].as_u64().unwrap(),
    }
}

async fn open(app: &Application, directory: &Path) -> laravel::Result<Store> {
    let databases = app.resolve::<DatabaseManager>().await.into();
    let mut settings = Settings::new(directory);
    settings.max_body = 2000;
    Store::open(databases, Sealer::new(KEY)?, settings).await
}

fn unpack(files: &Value, directory: &Path) -> laravel::Result<()> {
    for (name, content) in files.as_object().unwrap() {
        let path = directory.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, bytes(content))?;
    }
    Ok(())
}

fn golden(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../parity/goldens/sessionlog");
    serde_json::from_reader(GzDecoder::new(File::open(path.join(name)).unwrap())).unwrap()
}

fn gzipped(text: &str) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(text.as_bytes()).unwrap();
    encoder.finish().unwrap()
}

fn deflated(text: &str) -> Vec<u8> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(text.as_bytes()).unwrap();
    encoder.finish().unwrap()
}

fn fields(value: Value) -> Meta {
    let Value::Object(fields) = value else {
        panic!("not an object")
    };
    fields
}

fn list(value: &Value) -> &[Value] {
    value.as_array().unwrap()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn bytes(value: &Value) -> Vec<u8> {
    use base64::Engine as _;

    // Go writes an empty body as null.
    let text = value.as_str().unwrap_or_default();
    base64::engine::general_purpose::STANDARD.decode(text).unwrap()
}
