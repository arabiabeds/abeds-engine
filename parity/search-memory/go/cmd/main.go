// The Go side of the search memory comparison; see ../../README.md.
package main

import (
	"encoding/json"
	"fmt"
	"os"
	"runtime"
	"runtime/debug"
	"sort"
	"strconv"
	"sync"
	"syscall"
	"time"

	"abeds/internal/avail"
	"abeds/internal/search"
)

func must(err error) {
	if err != nil {
		panic(err)
	}
}

func main() {
	mode, dir := os.Args[1], os.Args[2]
	if mode == "generate" {
		n, err := strconv.Atoi(os.Args[3])
		must(err)
		content, answers, snake := search.MemGenerate(n)
		b, err := json.Marshal(content)
		must(err)
		must(os.WriteFile(dir+"/content.json", b, 0o644))
		for i, a := range answers {
			must(os.WriteFile(fmt.Sprintf("%s/answer-%02d.json", dir, i), a, 0o644))
			must(os.WriteFile(fmt.Sprintf("%s/answer-%02d.snake.json", dir, i), snake[i], 0o644))
		}
		return
	}

	var content search.MemContent
	b, err := os.ReadFile(dir + "/content.json")
	must(err)
	must(json.Unmarshal(b, &content))
	b = nil
	var answers [][]byte
	for i := 0; ; i++ {
		a, err := os.ReadFile(fmt.Sprintf("%s/answer-%02d.json", dir, i))
		if err != nil {
			break
		}
		answers = append(answers, a)
	}
	engine := search.NewMemEngine(content)
	lean := os.Getenv("LEAN") == "1"
	debug.FreeOSMemory()
	out := map[string]any{"mode": mode}

	switch mode {
	case "output": // the whole answer, to compare the two engines
		must(os.WriteFile(os.Args[3], run(engine, answers, 1<<30, lean), 0o644))
		return
	case "load": // whole searches, decode to encode, on `workers` goroutines
		workers, err := strconv.Atoi(os.Args[3])
		must(err)
		seconds, err := strconv.Atoi(os.Args[4])
		must(err)
		var mu sync.Mutex
		var times []float64
		var wg sync.WaitGroup
		stop := time.Now().Add(time.Duration(seconds) * time.Second)
		start, cpu := time.Now(), cpuMS()
		for range workers {
			wg.Go(func() {
				for time.Now().Before(stop) {
					t := time.Now()
					run(engine, answers, 200, lean)
					mu.Lock()
					times = append(times, time.Since(t).Seconds()*1000)
					mu.Unlock()
				}
			})
		}
		wg.Wait()
		sort.Float64s(times)
		out["searches"] = len(times)
		out["per_second"] = float64(len(times)) / time.Since(start).Seconds()
		out["median_ms"] = times[len(times)/2]
		out["p95_ms"] = times[len(times)*95/100]
		out["cpu_ms"] = (cpuMS() - cpu) / float64(len(times))
	case "held", "registered":
		// What n searches leave in memory: "held" for a portal search, which can be paged and
		// filtered again, "registered" for a partner's, whose offers can only be quoted.
		n, err := strconv.Atoi(os.Args[3])
		must(err)
		registry := avail.NewSearchOfferRegistry(0, 1<<30)
		var kept []any
		for range n {
			if lean {
				kept = append(kept, engine.LeanPool(answers, true))
				continue
			}
			offers := search.MemDecode(answers)
			search.MemRegister(registry, offers, engine.HotelOf())
			if mode == "held" {
				// A run keeps the content it read, the raw offers and the built hotels.
				var own search.MemContent
				b, err := os.ReadFile(dir + "/content.json")
				must(err)
				must(json.Unmarshal(b, &own))
				kept = append(kept, own, offers, search.NewMemEngine(own).Merge(offers))
			}
		}
		defer runtime.KeepAlive(kept)
		defer runtime.KeepAlive(registry)
	}
	must(json.NewEncoder(os.Stdout).Encode(out))
}

func run(engine *search.MemEngine, answers [][]byte, limit int, lean bool) []byte {
	if lean {
		return engine.LeanPage(engine.LeanPool(answers, false), limit)
	}
	return engine.Finish(engine.Merge(search.MemDecode(answers)), limit)
}

func cpuMS() float64 {
	var ru syscall.Rusage
	must(syscall.Getrusage(syscall.RUSAGE_SELF, &ru))
	return float64(ru.Utime.Sec+ru.Stime.Sec)*1000 + float64(ru.Utime.Usec+ru.Stime.Usec)/1000
}
