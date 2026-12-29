# Vundu_AAV in a box. The easy way to run it is: docker compose up -d
FROM rust:1-slim-trixie AS build
WORKDIR /src
COPY . .
# Two builds: one for every computer, and a quicker one for processors with AVX2 (most since 2015).
RUN cargo build --release --locked -p vundu-aav \
 && mkdir /out && cp target/release/vundu-aav /out/vundu-aav-any \
 && if [ "$(uname -m)" = x86_64 ]; then \
      RUSTFLAGS="-C target-cpu=x86-64-v3" cargo build --release --locked -p vundu-aav --target-dir /quick \
      && cp /quick/release/vundu-aav /out/vundu-aav-v3; fi
COPY app/start.sh /out/vundu-aav

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ffmpeg curl && rm -rf /var/lib/apt/lists/* \
 && useradd --uid 1000 --create-home vundu && mkdir /data /videos && chown vundu /data
COPY --from=build --chmod=755 /out/ /usr/local/bin/
USER vundu
ENV VAV_DATA=/data VAV_VIDEOS=/videos VAV_PUBLIC=1
VOLUME /data
EXPOSE 8570
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s CMD curl -fsS http://localhost:8570/health || exit 1
CMD ["vundu-aav"]
