# The server and every console command in one image: see docs/DEPLOY.md.
#
# Compiling needs far more memory and time than the Go service does. Not a job for the machine that serves customers.

FROM rust:1.100-slim-trixie AS build
# jemalloc, which hands out the memory, is built with make.
RUN apt-get update && apt-get install -y --no-install-recommends make && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY . .
# Both caches stay with the builder, so that the next image compiles only what has changed.
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/app/target \
    cargo build --release --locked --bin abeds-engine \
    && cp target/release/abeds-engine /usr/local/bin/

FROM debian:trixie-slim
# The certificates of everybody we call, the time zones for the dates of the framework, and curl for the health check.
# Older names of zones, such as Asia/Calcutta, are not among them: Debian keeps those in `tzdata-legacy`.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 10001 --no-create-home abeds
WORKDIR /app
COPY --from=build /usr/local/bin/abeds-engine ./
# The pages and the downloads for developers are read from here. Migrations and the proto files are in the program.
COPY resources ./resources
# A new volume takes the owner of the folder it is mounted on.
RUN install -d -o abeds storage storage/session-log
USER abeds

ENV APP_ENV=production APP_DEBUG=false LOG_CHANNEL=stderr SERVER_HOST=0.0.0.0 SERVER_PORT=8080 GRPC_PORT=9090
# Longer than Traefik keeps an unused connection (90 seconds), or it sends a request into one that is just being closed.
ENV SERVER_IDLE_TIMEOUT=120
EXPOSE 8080 9090
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
    CMD curl -fsS -o /dev/null http://127.0.0.1:8080/health
ENTRYPOINT ["/app/abeds-engine"]
CMD ["serve"]
