# sessionlog

One session per search → quote → book chain, every client and supplier exchange included.

- Secrets are removed before anything is stored, on both sides of the exchange.
- Every supplier client is built through the recording layer; one built elsewhere records nothing.
- The files are the Go service's: a catalog, one file per day, one archive per month. Either service
  reads the other's.
- Two processes never write the same directory. While both engines run, each has its own.
- A request waits at most two seconds for a full queue; then the entry is dropped and counted.
- A day past `SESSION_LOG_RETENTION_DAYS` is deleted; sessions with a booking move to the archive.

Unlike Go, the writer's memory of open sessions is bounded, and a backup also notices changes that are
still in a file's write-ahead log.
