# AgentForge en mode serveur (sans interface) : planifications, déclencheurs et API HTTP.
#
#   docker build -t agentforge-server .
#   docker run -d -p 8788:8788 -v agentforge-data:/data \
#     -e AGENTFORGE_API_KEY=une-longue-chaine-secrete -e ANTHROPIC_API_KEY=... agentforge-server
#
# Le volume /data doit contenir agentforge.db (copie de la base de l'application de bureau).

FROM rust:1-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config libssl-dev zlib1g-dev cmake clang && rm -rf /var/lib/apt/lists/*
WORKDIR /src
# Tout l'espace de travail est copié (Cargo lit le manifeste de chaque membre), mais seul le serveur est compilé :
# l'application de bureau et ses dépendances graphiques ne le sont pas.
COPY Cargo.toml Cargo.lock rustfmt.toml ./
COPY crates ./crates
COPY src-tauri ./src-tauri
RUN cargo build --release --locked -p forge-runtime --bin agentforge-server

FROM debian:bookworm-slim
# git : utilisé par les agents qui travaillent dans un dépôt ; ca-certificates : appels HTTPS aux modèles.
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates libssl3 git curl tzdata && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --uid 10001 agentforge && mkdir /data && chown agentforge:agentforge /data
COPY --from=build /src/target/release/agentforge-server /usr/local/bin/agentforge-server
USER agentforge
ENV AGENTFORGE_DATA=/data AGENTFORGE_HOST=0.0.0.0 PORT=8788
VOLUME /data
EXPOSE 8788
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s CMD curl -fsS http://127.0.0.1:8788/api/health || exit 1
ENTRYPOINT ["agentforge-server"]
