"""Sends the recorded searches to a running server and prints time, memory and CPU.

Usage: load.py PORT WORKERS SECONDS
The searches are those of `parity/goldens/search/http.jsonl.gz` that were answered. Each worker sends
them in the same order, from a place of its own.
"""
import gzip, hashlib, http.client, json, os, statistics, subprocess, sys, threading, time

port, workers, seconds = int(sys.argv[1]), int(sys.argv[2]), float(sys.argv[3])
here = os.path.dirname(os.path.abspath(__file__))
with gzip.open(os.path.join(here, "../goldens/search/http.jsonl.gz"), "rt") as lines:
    cases = [json.loads(line) for line in lines]
cases = [case for case in cases if case.get("status") == 200 and case["method"] == "POST"]
process = subprocess.run(["lsof", "-tnP", f"-iTCP:{port}", "-sTCP:LISTEN"], capture_output=True, text=True).stdout.split()[0]


def usage():
    rss, cpu = subprocess.run(["ps", "-o", "rss=,time=", "-p", process], capture_output=True, text=True).stdout.split()
    spent = 0.0
    for part in cpu.split(":"):
        spent = spent * 60 + float(part)
    return int(rss) / 1000, spent


def work(worker, until, times, failures):
    connection = http.client.HTTPConnection("127.0.0.1", port)
    at = worker * len(cases) // workers
    while time.monotonic() < until:
        case, at = cases[at % len(cases)], at + 1
        key, now = case["key"], int(time.time())
        signature = hashlib.sha512(f"{key}secret of {key}{now}".encode()).hexdigest()
        headers = {"Authorization": f"ABEDS apikey={key},signature={signature},timestamp={now}",
                   "Content-Type": "application/json", "Accept-Encoding": "identity"}
        began = time.monotonic()
        connection.request("POST", case["target"], case["request"].encode(), headers)
        answer = connection.getresponse()
        answer.read()
        times.append((time.monotonic() - began) * 1000)
        if answer.status != 200:
            failures.append(answer.status)


times, failures, peak = [], [], 0.0
(rest, cpu_before), began = usage(), time.monotonic()
threads = [threading.Thread(target=work, args=(worker, began + seconds, times, failures)) for worker in range(workers)]
for thread in threads:
    thread.start()
while any(thread.is_alive() for thread in threads):
    peak = max(peak, usage()[0])
    time.sleep(0.05)
took, (after, cpu_after) = time.monotonic() - began, usage()
times.sort()
part = lambda share: times[int(share * (len(times) - 1))]
print(f"{workers} at once: {len(times) / took:.1f}/s  mean {statistics.mean(times):.0f}  p50 {part(.5):.0f}  p95 {part(.95):.0f}  "
      f"p99 {part(.99):.0f} ms  cpu {(cpu_after - cpu_before) * 1000 / len(times):.0f} ms/search  "
      f"rss {rest:.0f} -> {after:.0f}, peak {peak:.0f} MB  failures {len(failures)}")
