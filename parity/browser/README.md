# browser

The browser tests of the Go service (`e2e/`, Playwright) against this one, and a server to click through by hand.

    ./run.sh <copy of the Go repository>                      # all of them, on a wide and on a narrow screen
    ./run.sh <copy of the Go repository> tests/portal.spec.ts # arguments go to playwright

It needs the clone of `parity/goldens/catalogue`, `node`, and the browser of Playwright
(`npx playwright install chromium` in `e2e/`). Nothing is written into the Go repository except `e2e/node_modules`,
`e2e/.artifacts` and `e2e/test-results`, which it ignores.

The server is `tests/serve.rs`: the whole application on the clone, with four made-up suppliers behind it. A search
finds real hotels with made-up prices, every price is confirmed, and a booking can be cancelled for nothing. No supplier,
no mail provider, no Salesforce and no card provider is asked. Only the photos of the hotels come from the suppliers'
public addresses. To look for yourself:

    cargo test --workspace --test serve -- --ignored

| Address | Who can sign in |
| --- | --- |
| `http://127.0.0.1:8124` | `browser-viewer`, `browser-operator`, `browser-owner` |
| `http://retail.localhost:8124` | `agent@browser.example`, an agency with 10,000 USD of credit |

The password of all of them is `made-up-password`. Chrome and Firefox know where `retail.localhost` is. The server takes
the people and what they booked out of the clone when it is stopped with Ctrl+C, and before it starts.

## What the tests prove, and what they do not

The pages are the same files on both sides (`parity/web.sh`). Most tests answer the page's questions from recorded
answers (`e2e/fixtures`), so of the server they prove the pages themselves, signing in, who sees which screen, and the
headers that keep foreign scripts out. That the answers are the same is what `parity/goldens` checks. The retail tests
never ask a server at all.

The pictures (`*-snapshots`) belong to a pinned Linux container and are not compared.

## Result, 2026-12-25

Of 480 tests, 240 on a wide and 240 on a narrow screen, 472 passed and 6 skipped themselves because they are about the
other screen. The one that failed, on both screens, fails against the Go service too (5 of 6 and 4 of 4 times on the
same machine): `admin.spec.ts`, "supplier detail manages commercial terms", fills in a form while the page is being drawn
again, and what it has typed is gone.
