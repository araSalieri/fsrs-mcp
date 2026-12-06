FROM rust:1-slim-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked

FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --no-create-home fsrs \
    && mkdir /data && chown fsrs:fsrs /data
COPY --from=build /src/target/release/fsrs-mcp /usr/local/bin/fsrs-mcp
USER fsrs
VOLUME /data
EXPOSE 8080
CMD ["fsrs-mcp"]
