#!/usr/bin/env python3
"""Whether anything of what strangers send stays in the memory of the server: the real image on an empty database, and
requests that each bring something new, such as an address, a method, a host, a key, a name or a network.

Usage: strangers.py IMAGE MINUTES [REQUESTS A SECOND]

Needs Docker and the database of the tests (../test-db/up.sh). Each half minute it writes down what the server holds itself,
without the files that Linux keeps in memory for it. That grows until every thread has worked and the connections to the
database are warm. What goes on growing keeps something of each request.
"""
import collections, hashlib, http.client, json, os, random, signal, socket, string, subprocess, sys, threading, time
from datetime import date, timedelta

IMAGE, MINUTES = sys.argv[1], float(sys.argv[2])
PACE = float(sys.argv[3]) if len(sys.argv) > 3 else 500
AT_ONCE, PORT, NAME = 32, 18221, "abeds-strangers"
PORTAL, AGENCIES, DATABASE = "new.example", "agents.example", "abeds_strangers"
JSON = {"Content-Type": "application/json"}
SETTINGS = {
    "APP_URL": f"https://{PORTAL}", "RETAIL_HOST": AGENCIES, "SESSION_SECRET": "made-up-session-secret",
    "DATABASE_URL": f"postgres://postgres@abeds-engine-db/{DATABASE}", "FX_RATES_URL": "off", "LOG_LEVEL": "error",
    "API_CLIENTS": "made-up:made-up-secret:live:Made up",
    "PORTAL_USERS": "made-up:made-up-password:operator",
    "SUPPLIER_CREDENTIALS_KEY": "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=",
}


def new(length=12):
    return "".join(random.choices(string.ascii_lowercase, k=length))


def stay():
    first = date.today() + timedelta(days=random.randrange(1, 300))
    return {"checkin": str(first), "checkout": str(first + timedelta(days=2)), "occupancy": 2}


def partner(method, target, body=None, **headers):
    """A request with the key of the only partner there is."""
    now = int(time.time())
    signature = hashlib.sha512(f"made-upmade-up-secret{now}".encode()).hexdigest()
    key = f"ABEDS apikey=made-up,signature={signature},timestamp={now}"
    return method, PORTAL, target, {"Authorization": key, **JSON, **headers}, body


def as_json(**body):
    return json.dumps(body).encode()


# How many of a hundred requests are of a kind. Only a few make the server compare a password, which is slow on purpose.
KINDS = {
    "an address": (14, lambda: ("GET", PORTAL, f"/{new()}/{new()}?{new()}={new()}", {}, None)),
    "a page of the staff": (9, lambda: ("GET", PORTAL, f"/admin/{new()}", {}, None)),
    "an address of the agencies": (12, lambda: ("GET", AGENCIES, f"/{new()}", {}, None)),
    "a host": (6, lambda: ("GET", f"{new()}.example", "/", {}, None)),
    "a method": (8, lambda: (new().upper(), PORTAL, "/client/v1/search/by-location", {}, None)),
    "a method at the agencies": (6, lambda: (new().upper(), AGENCIES, "/login", {}, None)),
    "a cookie": (6, lambda: ("GET", PORTAL, "/portal/me", {"Cookie": f"abeds_session={new(90)}"}, None)),
    "the sign-in page": (6, lambda: ("GET", PORTAL, f"/login?next=/{new()}", {}, None)),
    "a key": (6, lambda: ("GET", PORTAL, "/client/v1/bookings/none",
                          {"Authorization": f"ABEDS apikey={new()},signature={new()},timestamp=1"}, None)),
    "a password": (1, lambda: ("POST", PORTAL, "/portal/login", JSON, as_json(username=new(), password=new()))),
    "a password of an agent": (1, lambda: ("POST", AGENCIES, "/retail/v1/auth/login", JSON,
                                           as_json(email=f"{new()}@example.com", password=new()))),
    "a notice of a payment": (1, lambda: ("POST", AGENCIES, "/retail/v1/payments/webhook", JSON, as_json(id=new()))),
    "a file": (3, lambda: ("POST", PORTAL, f"/{new()}", {}, os.urandom(200_000))),
    "a search": (4, lambda: partner("POST", "/client/v1/search/by-location", as_json(destination=new(), **stay()))),
    "a search around a point": (3, lambda: partner("POST", "/client/v1/search/by-location", as_json(geo={
        "latitude": random.uniform(-80, 80), "longitude": random.uniform(-170, 170), "radius_km": 5}, **stay()))),
    "a booking": (4, lambda: partner("GET", f"/client/v1/bookings/{new()}")),
    "no JSON": (3, lambda: partner("POST", "/client/v1/search/by-location", f'{{"{new()}": {new()}'.encode())),
    "a stream": (3, lambda: partner("POST", "/client/v1/search/by-location", as_json(destination=new(), **stay()),
                                    Accept="text/event-stream")),
}


def docker(*words, check=True, stdin=None):
    done = subprocess.run(["docker", *words], capture_output=True, text=True, stdin=stdin)
    assert done.returncode == 0 or not check, done.stderr
    return done.stdout


def sql(*words, **more):
    return docker("exec", "-i", "abeds-engine-db", "psql", "-U", "postgres", "-h", "127.0.0.1", "-XqAt",
                  "-v", "ON_ERROR_STOP=1", *words, **more)


def clean():
    docker("rm", "-f", "-v", NAME, check=False)
    docker("network", "disconnect", NAME, "abeds-engine-db", check=False)
    docker("network", "rm", NAME, check=False)
    sql("-c", "SET client_min_messages = warning", "-c", f"DROP DATABASE IF EXISTS {DATABASE}")


def start():
    clean()
    docker("network", "create", NAME)
    docker("network", "connect", NAME, "abeds-engine-db")
    sql("-c", f"CREATE DATABASE {DATABASE}")
    here = os.path.dirname(os.path.abspath(__file__))
    with open(os.path.join(here, "../../crates/db/database/schema/postgres-schema.sql")) as schema:
        sql("-d", DATABASE, stdin=schema)
    SETTINGS["APP_KEY"] = docker("run", "--rm", IMAGE, "key:generate", "--show").strip()
    settings = [word for name, value in SETTINGS.items() for word in ("-e", f"{name}={value}")]
    docker("run", "--rm", "--network", NAME, *settings, IMAGE, "partner-keys:import")
    docker("run", "-d", "--name", NAME, "--network", NAME, "-p", f"127.0.0.1:{PORT}:8080", *settings, IMAGE)
    for _ in range(100):
        if docker("exec", NAME, "curl", "-s", "-o", "/dev/null", "-w", "%{http_code}", "http://127.0.0.1:8080/health",
                  check=False) == "200":
            return
        time.sleep(0.3)
    logs = subprocess.run(["docker", "logs", NAME], text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    sys.exit(f"the server did not start: {logs.stdout[-2000:]}")


def held():
    """Megabytes that belong to the server alone."""
    for line in docker("exec", NAME, "cat", "/sys/fs/cgroup/memory.stat").splitlines():
        if line.startswith("anon "):
            return int(line.split()[1]) / 1e6


def due():
    """Waits until it is time for the next request."""
    global next_one, sent
    with lock:
        at = next_one = max(next_one + 1 / PACE, time.monotonic())
        sent += 1
    time.sleep(max(0, at - time.monotonic()))


def work():
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=30)
    names, weights = list(KINDS), [weight for weight, _ in KINDS.values()]
    while not over.is_set():
        due()
        if random.random() < 0.01:
            break_off()
            continue
        kind = random.choices(names, weights)[0]
        method, host, target, headers, body = KINDS[kind][1]()
        network = ".".join(str(random.randrange(1, 255)) for _ in range(4))
        try:
            connection.request(method, target, body,
                               {"Host": host, "X-Forwarded-For": network, "User-Agent": new(), **headers})
            answer = connection.getresponse()
            answer.read()
            answers[kind, answer.status] += 1
        except (OSError, http.client.HTTPException) as error:
            answers[kind, type(error).__name__] += 1
            connection.close()


def break_off():
    """Half a request, none at all, or a whole one whose answer nobody waits for, and then the end of the connection."""
    method, host, target, headers, body = partner("POST", "/client/v1/search/by-location",
                                                  as_json(destination=new(), **stay()))
    lines = [f"{method} {target} HTTP/1.1", f"Host: {host}", f"Content-Length: {len(body)}",
             *(f"{name}: {value}" for name, value in headers.items()), "", ""]
    whole = "\r\n".join(lines).encode() + body
    with socket.create_connection(("127.0.0.1", PORT), timeout=10) as stranger:
        stranger.sendall(random.choice([whole, whole[:-20], whole[:40], os.urandom(300)]))
        answers["what breaks off", "-"] += 1


lock, over = threading.Lock(), threading.Event()
next_one, sent, answers, table = 0.0, 0, collections.Counter(), []
for name in (signal.SIGTERM, signal.SIGINT):
    signal.signal(name, lambda *_: over.set())
try:
    start()
    print(f"before the first request: {held():.0f} MB", flush=True)
    for _ in range(AT_ONCE):
        threading.Thread(target=work, daemon=True).start()
    until = time.monotonic() + MINUTES * 60
    while time.monotonic() < until and not over.wait(30):
        table.append((sent, held()))
        print(f"{time.strftime('%H:%M:%S')} {sent:>9} requests {table[-1][1]:7.1f} MB", flush=True)
    over.set()
    for (kind, status), count in sorted(answers.items(), key=str):
        print(f"{kind:<28}{status!s:>10}{count:>9}")
    if len(table) >= 8:
        quarter = len(table) // 4
        early, late = table[quarter:2 * quarter], table[-quarter:]
        (from_sent, was), (to_sent, now) = ([sum(column) / quarter for column in zip(*part)] for part in (early, late))
        print(f"second quarter {was:.1f} MB, last quarter {now:.1f} MB:",
              f"{(now - was) * 1e6 / (to_sent - from_sent):.1f} bytes for each request between them")
finally:
    over.set()
    time.sleep(1)
    clean()
