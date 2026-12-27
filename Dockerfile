# syntax=docker/dockerfile:1

# Image de dashu en deux étapes :
#   1. compilation du binaire, lié statiquement (musl) ;
#   2. image finale vide (scratch) qui ne contient que ce binaire.
# Pas de shell, pas de gestionnaire de paquets, pas de bibliothèque système :
# rien d'autre à mettre à jour ni à attaquer que dashu lui-même.
#
# L'image est compilée SANS l'option `vecteurs` (recherche vectorielle de la
# mémoire : candle et tokenizers) pour rester sous 50 Mo. L'archive `dashu` (serveur
# LXC) est ce même binaire, extrait de l'image par la CI. Seule l'archive
# `dashu-memoire` porte `vecteurs` : étape `binaire-memoire`, que la CI
# construit à part (`--target binaire-memoire`) ; l'image ne la construit pas.

# ---------- Outils et squelette, communs aux deux binaires ----------
FROM rust:1.100.1-alpine AS base

# gcc et musl-dev : SQLite (embarqué par sqlx) et ring (TLS) contiennent du C.
RUN apk add --no-cache gcc musl-dev

WORKDIR /src

# Les requêtes SQL sont vérifiées à la compilation à partir du dossier .sqlx,
# sans base de données sous la main.
ENV SQLX_OFFLINE=true

# Dépendances d'abord, dans leur propre couche : tant que Cargo.toml, Cargo.lock
# et build.rs ne changent pas, Docker (et le cache `type=gha` de la CI, qui ne
# garde que les couches, pas les montages de cache) ne les recompile pas.
# build.rs est le vrai : sans dossier static/, il écrit une table vide.
COPY Cargo.toml Cargo.lock build.rs ./
COPY .cargo .cargo
RUN mkdir src && touch src/lib.rs && echo 'fn main() {}' > src/main.rs

# ---------- Dépendances, sans l'option `vecteurs` ----------
FROM base AS deps
# Nombre de caisses compilées en même temps : vide, celui de cargo (un par cœur) ; la CI du PC de Rémi
# (15 Gio de mémoire, machines de 5 Gio) le plafonne à 3 pour que la compilation tienne en mémoire.
ARG JOBS_CARGO=""
RUN export CARGO_BUILD_JOBS="${JOBS_CARGO:-$(nproc)}" \
    && cargo build --release --locked --no-default-features

# ---------- Compilation de l'image (sans `vecteurs`) ----------
FROM deps AS build

ARG JOBS_CARGO=""
COPY . .

# Commit affiché par `dashu version` (build.rs le lit dans l'environnement).
# La CI le passe avec --build-arg ; vide, il vaut « inconnu ». Déclaré après la
# couche des dépendances : un commit différent ne la recompile pas.
ARG DASHU_COMMIT=""

# touch : les sources factices de l'étape précédente doivent paraître plus
# anciennes que les vraies (cargo compare les dates), et build.rs doit se
# relancer pour embarquer static/, migrations et le commit.
RUN export CARGO_BUILD_JOBS="${JOBS_CARGO:-$(nproc)}" \
    && touch src/lib.rs src/main.rs build.rs \
    && cargo build --release --locked --no-default-features \
    && cp target/release/dashu /dashu \
    # Dossier de données appartenant à l'utilisateur non privilégié de l'image finale.
    && mkdir /data && chown 10001:10001 /data

# ---------- Binaire de la mémoire (avec `vecteurs`, options par défaut) ----------
# Même schéma : les dépendances de candle dans leur couche, puis le vrai code.
FROM base AS deps-serveur
ARG JOBS_CARGO=""
RUN export CARGO_BUILD_JOBS="${JOBS_CARGO:-$(nproc)}" \
    && cargo build --release --locked

FROM deps-serveur AS build-serveur
ARG JOBS_CARGO=""
COPY . .
ARG DASHU_COMMIT=""
RUN export CARGO_BUILD_JOBS="${JOBS_CARGO:-$(nproc)}" \
    && touch src/lib.rs src/main.rs build.rs \
    && cargo build --release --locked \
    && cp target/release/dashu /dashu

# Étape sans image : la CI en extrait /dashu (`outputs: type=local`).
FROM scratch AS binaire-memoire
COPY --from=build-serveur /dashu /dashu

# ---------- Étape 2 : image finale ----------
FROM scratch

# Relie l'image publiée (ghcr.io/moreauremi/dashu) au dépôt sur GitHub.
LABEL org.opencontainers.image.source="https://github.com/moreauremi/dashu" \
      org.opencontainers.image.description="Survol : tâches, notes, fichiers, emploi du temps" \
      org.opencontainers.image.licenses="BUSL-1.1"

COPY --from=build /dashu /dashu
COPY --from=build --chown=10001:10001 /data /data

# Utilisateur sans privilège (identifiant numérique : scratch n'a pas de /etc/passwd).
USER 10001:10001

ENV DATABASE_URL=sqlite:///data/dashu.db \
    BIND_ADDR=0.0.0.0:3000

VOLUME /data
EXPOSE 3000

# Pas de curl dans l'image : le binaire sait interroger son propre /health.
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 CMD ["/dashu", "healthcheck"]

ENTRYPOINT ["/dashu"]
