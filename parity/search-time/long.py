#!/usr/bin/env python3
"""Hours of changing load on the measuring server, once with each allocator, side by side in Linux containers. The one of
the system runs twice: by itself it opens up to eight regions of memory for each processor, and the second time only two.

Usage: long.py HOURS [IMAGE]

With GO_SERVER, the test program of the Go service for Linux (see the README), that one runs beside them. ONLY names some
of them, such as "system,go": five at once are more than a laptop can feed at the peak.

Seven minutes go like a small day: busy, a peak, calm, silent. Every search is answered from the clone, so the database
must be up, and nothing else may use it meanwhile. Each minute it writes down what every server holds itself, without the
files that Linux keeps in memory for it. In the end it prints that for the last minute of each phase: a server that
breaks its memory into pieces holds more from one such day to the next. What counts is the number of searches and of
peaks, not the hours.

A server that refuses its searches holds little and looks good. So each one has to answer every recorded search before
the load begins, and the first search that fails later ends the run.
"""
import base64, collections, gzip, hashlib, http.client, json, os, signal, subprocess, sys, threading, time

HOURS = float(sys.argv[1])
IMAGE = sys.argv[2] if len(sys.argv) > 2 else "search-time"
PHASES = [("busy", 20, 3), ("peak", 45, 2), ("calm", 2, 1), ("silent", 0, 1)]  # Searches a second, and minutes.
SERVERS = {"system": 18211, "2 regions": 18215, "jemalloc": 18212, "mimalloc": 18213}
GO_SERVER = os.environ.get("GO_SERVER")
if GO_SERVER:
    SERVERS["go"] = 18214
if os.environ.get("ONLY"):
    SERVERS = {name: SERVERS[name] for name in os.environ["ONLY"].split(",")}
AT_ONCE = 24

here = os.path.dirname(os.path.abspath(__file__))
with gzip.open(os.path.join(here, "../goldens/search/http.jsonl.gz"), "rt") as lines:
    cases = [json.loads(line) for line in lines]
cases = [case for case in cases if case.get("status") == 200 and case["method"] == "POST"]


def docker(*words):
    return subprocess.run(["docker", *words], capture_output=True, text=True)


class Server:
    def __init__(self, allocator, port):
        self.name, self.port, self.box = allocator, port, f"search-time-{port}"
        self.lock, self.next, self.sent = threading.Lock(), 0.0, 0
        self.times, self.failures = collections.defaultdict(list), collections.Counter()
        docker("rm", "-f", self.box)
        start, program = [], [allocator]
        if allocator == "2 regions":
            start, program = ["-e", "MALLOC_ARENA_MAX=2"], ["system"]
        if allocator == "go":
            start = ["-v", f"{os.path.abspath(GO_SERVER)}:/usr/local/bin/go:ro",
                     "-e", "CATALOGUE_DSN=postgres://postgres@127.0.0.1:5435/abeds_catalogue",
                     # It seals every offer with this key, here a made-up one, and fails a search without it.
                     "-e", f"SUPPLIER_CREDENTIALS_KEY={base64.b64encode(bytes([7] * 32)).decode()}"]
            program = ["go", "-test.run", "TestParityServe", "-test.timeout", "0"]
        started = docker("run", "-d", "--name", self.box, "--network", "host",
                         "-e", f"SERVE_ADDRESS=127.0.0.1:{port}", *start, IMAGE, *program)
        assert started.returncode == 0, started.stderr

    def turn(self):
        """Waits until the next search is due, and gives its number. `None` while there is nothing to do."""
        with self.lock:
            if not pace:
                return None
            due = self.next = max(self.next + 1 / pace, time.monotonic())
            self.sent += 1
            turn = self.sent
        time.sleep(max(0, due - time.monotonic()))
        return turn

    def held(self):
        """Megabytes that belong to the server alone."""
        for line in docker("exec", self.box, "cat", "/sys/fs/cgroup/memory.stat").stdout.splitlines():
            if line.startswith("anon "):
                return int(line.split()[1]) / 1e6
        return float("nan")

    def forget_sessions(self):
        """The server keeps the days of its session log for weeks. Here one day would fill the disk within hours."""
        old = "DELETE FROM entries WHERE at < strftime('%Y-%m-%dT%H:%M:%S', 'now', '-1 minute')"
        docker("exec", self.box, "sh", "-c",
               f'for day in $(ls /tmp/.tmp*/days/*.sqlite /tmp/Test*/*/days/*.sqlite 2>/dev/null); do '
               f'sqlite3 -cmd ".timeout 5000" "$day" "{old}"; done')


def search(connection, case):
    """Sends a recorded search and gives what was wrong with its answer, or `None`."""
    key, now = case["key"], int(time.time())
    signature = hashlib.sha512(f"{key}secret of {key}{now}".encode()).hexdigest()
    headers = {"Authorization": f"ABEDS apikey={key},signature={signature},timestamp={now}",
               "Content-Type": "application/json", "Accept-Encoding": "identity"}
    try:
        connection.request("POST", case["target"], case["request"].encode(), headers)
        answer = connection.getresponse()
        answer.read()
        return None if answer.status == 200 else answer.status
    except (OSError, http.client.HTTPException) as error:
        connection.close()
        return type(error).__name__


def check(server):
    """Every recorded search once, before the load."""
    connection = http.client.HTTPConnection("127.0.0.1", server.port, timeout=30)
    wrong = collections.Counter(filter(None, (search(connection, case) for case in cases)))
    assert not wrong, f"{server.name} does not answer the recorded searches: {dict(wrong)}"


def work(server):
    connection = http.client.HTTPConnection("127.0.0.1", server.port, timeout=30)
    while not over.is_set():
        turn = server.turn()
        if turn is None:
            time.sleep(0.5)
            continue
        began, during = time.monotonic(), phase
        wrong = search(connection, cases[turn % len(cases)])
        server.times[during].append((time.monotonic() - began) * 1000)
        if wrong:
            server.failures[wrong] += 1
            over.set()


def report():
    print(f"\n{'MB at the end of':<18}" + "".join(f"{name:>12}" for name in SERVERS))
    for (cycle, of), held in table.items():
        print(f"{cycle:>3} {of:<14}" + "".join(f"{megabytes:12.0f}" for megabytes in held))
    print(f"\n{'ms, half and 99 %':<18}" + "".join(f"{name:>12}" for name in SERVERS))
    for of, _, _ in PHASES[:3]:
        line = f"{of:<18}"
        for server in servers:
            times = sorted(server.times[of]) or [float("nan")]
            line += f"{times[len(times) // 2]:7.0f} {times[int(len(times) * .99)]:4.0f}"
        print(line)
    for server in servers:
        print(f"{server.name}: {server.sent} searches, failures {dict(server.failures)}")


pace, phase, over, table = 0, "", threading.Event(), {}
servers = [Server(*server) for server in SERVERS.items()]
signal.signal(signal.SIGTERM, lambda *_: over.set())
signal.signal(signal.SIGINT, lambda *_: over.set())
time.sleep(5)
try:
    for server in servers:
        check(server)
except AssertionError:
    for server in servers:
        docker("rm", "-f", server.box)
    raise
for server in servers:
    for _ in range(AT_ONCE):
        threading.Thread(target=work, args=(server,), daemon=True).start()
until, cycle = time.monotonic() + HOURS * 3600, 0
while time.monotonic() < until and not over.is_set():
    cycle += 1
    for phase, pace, minutes in PHASES:
        for minute in range(minutes):
            if over.wait(60):
                break
            held = [server.held() for server in servers]
            print(time.strftime("%H:%M"), cycle, phase, *(f"{megabytes:.0f}" for megabytes in held),
                  *(server.sent for server in servers), flush=True)
            for server in servers:
                server.forget_sessions()
        if over.is_set():
            break
        table[cycle, phase] = held
pace = 0
over.set()
report()
for server in servers:
    docker("rm", "-f", server.box)
