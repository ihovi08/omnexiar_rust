# Omnexiar in Rust: one image with the server binary and the built web app (WebAssembly + CSS).
#   docker build -t omnexiar-rust .
# Runs as uid 1000; listens on 4100; serves /api and the web app from /app/web/dist.

FROM rust:1.100.1-trixie AS build
# Node only builds style.css (Tailwind, same versions as the Next.js app's package-lock).
RUN apt-get update && apt-get install -y --no-install-recommends nodejs npm && rm -rf /var/lib/apt/lists/*
RUN rustup target add wasm32-unknown-unknown
RUN curl -fsSL https://github.com/trunk-rs/trunk/releases/download/v0.22.2/trunk-x86_64-unknown-linux-gnu.tar.gz | tar -xz -C /usr/local/bin trunk
WORKDIR /src
COPY . .
RUN cd web && npm install --no-save --no-audit --no-fund postcss@8.5.33 tailwindcss@4.3.5 @tailwindcss/postcss@4.3.5
RUN cd web && trunk build --release
RUN cargo build --release -p omnexiar-server

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/* \
 && useradd --uid 1000 --create-home omx \
 && mkdir -p /app/.data /data/uploads && chown -R omx:omx /app /data
WORKDIR /app
COPY --from=build /src/target/release/omnexiar-server /app/omnexiar-server
COPY --from=build /src/web/dist /app/web/dist
USER omx
ENV PORT=4100 WEB_DIST=/app/web/dist UPLOAD_DIR=/data/uploads
EXPOSE 4100
HEALTHCHECK --interval=5s --timeout=3s --retries=20 CMD curl -fsS http://127.0.0.1:4100/api/health || exit 1
CMD ["/app/omnexiar-server"]
