# One recipe for every service: docker build --build-arg SERVICE=cad-service .
FROM rust:1-slim-bookworm AS build
WORKDIR /app
COPY . .
# The checked-in cargo config points at a Windows folder.
ENV CARGO_TARGET_DIR=/target
RUN cargo build --release --locked --workspace --bins

FROM debian:bookworm-slim
ARG SERVICE
RUN useradd --system --home /app app && mkdir -p /app/data && chown app /app/data
WORKDIR /app
COPY --from=build /target/release/${SERVICE} /usr/local/bin/service
USER app
CMD ["service"]
