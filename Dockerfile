FROM rust:1.94-bookworm AS builder

WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/

RUN cargo build --release -p monad-node

FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y ca-certificates libssl3 && rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/monad-node /usr/local/bin/monad-node
COPY configs/ /app/configs/

WORKDIR /app

EXPOSE 8545

CMD ["monad-node", "dev", "--rpc-port", "8545", "--block-time", "2000", "--sequencer-interval", "5000"]
