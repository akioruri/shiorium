FROM rust:trixie AS builder
RUN apt-get update && apt-get install -y --no-install-recommends cmake pkg-config && rm -rf /var/lib/apt/lists/*
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src src
COPY fixtures fixtures
COPY migrations migrations
COPY scripts/extract_files.py scripts/
ARG BUILD_JOBS=2
RUN cargo build --locked --release -j "$BUILD_JOBS" --bin shiorium

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates curl socat python3-venv libreoffice-writer \
    libreoffice-calc libreoffice-impress fonts-noto-cjk fonts-liberation libgomp1 \
    && rm -rf /var/lib/apt/lists/* && useradd -m -u 10001 shiorium
ENV SHIORIUM_PYTHON=/opt/files/bin/python3 SHIORIUM_SOFFICE=/usr/bin/soffice \
    SHIORIUM_OCR_DIR=/opt/ocr SHIORIUM_BIND=127.0.0.1:8787
COPY scripts/requirements-files.txt scripts/install-ocr.py /opt/
RUN python3 -m venv /opt/files && /opt/files/bin/pip install --no-cache-dir -r /opt/requirements-files.txt
ARG INSTALL_OCR=1
RUN if [ "$INSTALL_OCR" = "1" ]; then python3 /opt/install-ocr.py && chmod -R a+rX /opt/ocr; fi
COPY --from=builder /build/target/release/shiorium /usr/local/bin/shiorium
COPY deploy/entrypoint.sh /opt/entrypoint.sh
USER shiorium
WORKDIR /home/shiorium
ENTRYPOINT ["sh","/opt/entrypoint.sh"]
