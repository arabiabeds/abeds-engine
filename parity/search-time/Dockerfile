# The measuring server with each of the three allocators, for Linux: see "The long run" in the README.

FROM rust:1.100-slim-trixie AS build
# jemalloc is built with make.
RUN apt-get update && apt-get install -y --no-install-recommends make
WORKDIR /app
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/app/target \
    for allocator in system jemalloc mimalloc; do \
        cargo build --release --locked -p search-time --no-default-features --features $allocator \
            && cp target/release/search-time /usr/local/bin/$allocator || exit 1; \
    done

FROM debian:trixie-slim
# long.py empties the session log with it.
RUN apt-get update && apt-get install -y --no-install-recommends sqlite3
COPY --from=build /usr/local/bin/system /usr/local/bin/jemalloc /usr/local/bin/mimalloc /usr/local/bin/
# The server takes the day of the recordings from them.
COPY parity/goldens/search /app/parity/goldens/search
# The framework looks for its settings in the folder of the package.
WORKDIR /app/parity/search-time
