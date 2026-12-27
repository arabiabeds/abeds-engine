# resources/web

The pages of the Go service, taken as they are. Plain HTML, CSS and JavaScript modules without a build step: the browser
gets these files. `src/http/web_files.rs` serves them, and only what is here is served.

| Path | Holds |
| --- | --- |
| the files here | the portal: its documents (`index.html`, `login.html`, `dev.html`, `dev-keys.html`), its modules and styles |
| `retail/` | the retail site: its two documents, its modules, texts and flags |
| `log/` | the documents of the session log's own host, which shows the screen of the portal |
| `brand/` | logos, the font and the five files that make up `/brand/tokens.css` |
| `icons.svg`, `leaflet.*` | what the sites share |

Do not change anything here, nor in `resources/developer`, which has the documents that developers download. The Go
service is still being developed, so a change belongs there and comes here with it:

```sh
./parity/web.sh ../booking-engine
```
