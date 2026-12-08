# cephylas の画面（Topcoat 版）のイメージ。dev（compose.dev.yml）と本番で同じものを使う。
#
#   docker build -t cephylas-topcoat topcoat/
#
# 同梱する Chart.js などは、`topcoat asset bundle` がビルド中に取得し、チェックサムを確かめる（src/app.rs の asset!）。
FROM rust:1-slim-trixie AS build
# 実行ファイルの隣に assets/ を書き出す CLI。topcoat クレートと同じ版に揃える。
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    cargo install topcoat-cli --version 0.12.1 --locked
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY assets ./assets
# `topcoat asset bundle` は内部で `cargo build` を（--locked 無しで）呼ぶので、先に --locked でビルドしておく。
# 実行ファイルと assets/ は隣に置く（AssetBundle::load は実行ファイルの隣を見る）。
# target はキャッシュマウントなので、同じ RUN の中で /out に取り出す。
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked \
 && topcoat asset bundle --release --out /out/assets \
 && cp target/release/cephylas-topcoat /out/cephylas-topcoat

FROM gcr.io/distroless/cc-debian13:nonroot
WORKDIR /app
# 版の照合用。手のビルドでは unknown のまま
ARG GIT_COMMIT=unknown
ENV GIT_COMMIT=$GIT_COMMIT
# glibc の malloc の領域（arena）の数を絞る。既定はスレッドごとに増え、同時に開かれると確保した分を持ち続ける。
# `/` の使い回し（src/page_cache.rs）を入れる前は、20 並列で約 91 MB → 約 42 MB だった。今は念のため（prd/06 §配置）。
ENV MALLOC_ARENA_MAX=2
COPY --from=build /out/ /app/
EXPOSE 3000
ENTRYPOINT ["/app/cephylas-topcoat"]
