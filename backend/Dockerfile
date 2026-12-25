# One recipe for every service: docker build --build-arg SERVICE=cad-service .
# (cad-service with DWG import: Dockerfile.cad)
FROM rust:1-slim-bookworm AS build
WORKDIR /app
COPY . .
# The checked-in cargo config points at a Windows folder.
ENV CARGO_TARGET_DIR=/target
# Compose builds all services once and shares the result. A host that builds
# each service on its own sets PACKAGE to compile only that one.
ARG PACKAGE
RUN cargo build --release --locked --bins $(if [ -n "$PACKAGE" ]; then echo "-p $PACKAGE"; else echo --workspace; fi)

FROM debian:bookworm-slim
ARG SERVICE
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
RUN useradd --system --home /app app && mkdir -p /app/data && chown app /app/data
WORKDIR /app
COPY --from=build /target/release/${SERVICE} /usr/local/bin/service
USER app
CMD ["service"]
