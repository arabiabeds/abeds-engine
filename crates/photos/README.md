# photos

The photos of hotels at our own address, so that a partner does not learn from whom they are. `IMAGE_CDN_MODE` switches it
on (see `src/services/photos.rs`), and it is off by default.

```text
GET /cdn/v1/images/{signature}/{source}.jpg

  is the caller on the list?     no  -> 403   the list is in the portal, and read again every 30 seconds
  have we made this link?        no  -> 404   the signature keeps us from fetching whatever somebody writes into one
  is the photo in the folder?    yes -> sent from the disk
  fetch it, once for all who wait   -> into the folder as it comes, then sent
  there is none                     -> a grey picture, and X-Abeds-Image-Fallback: 1
```

- **Nothing of a photo stays in the memory.** It is written to the disk while it arrives and read from there. The memory
  holds the list, the counters (at most 10,000 between two writes) and which photos are gone (at most 50,000, for an hour).
- **The folder can be deleted at any time.** Every 30 minutes the photos that nobody has loaded for the longest time go,
  when all together take more than `IMAGE_CDN_CACHE_MAX_MB`. In between there can be more.
- **What a file is, its first bytes say**, and not the host it comes from. An SVG is no photo here: it can carry a script,
  which would run at our address.
- **Nothing in our own network is fetched**, by the rule for the servers of our clients (`abeds_webhooks::Network`), also
  not after a redirect.
- Whoever serves photos adds to the same counters, so the Go service and this one can do it at once. Each needs a folder of
  its own.

The answers are compared with those of the Go service: see [`parity/goldens/photos`](../../parity/goldens/photos/).
