# Serveur d'amis. L'application de bureau n'en fait pas partie.
FROM rust:1-slim AS build
RUN apt-get update && apt-get install -y --no-install-recommends gcc libc6-dev
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p unisson-server

FROM debian:stable-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
    && useradd --system unisson && install -d -o unisson /data
COPY --from=build /src/target/release/unisson-server /usr/local/bin/
USER unisson
ENV UNISSON_DATABASE=/data/unisson.db PORT=8975
VOLUME /data
EXPOSE 8975
CMD ["unisson-server"]
