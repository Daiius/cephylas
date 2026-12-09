# cephylas の画面（Topcoat 版）のイメージ。dev（compose.dev.yml）と本番で同じものを使う。
#
#   docker build -t cephylas-topcoat topcoat/
#
# 同梱する Chart.js などは、`topcoat asset bundle` がビルド中に取得し、チェックサムを確かめる（src/app.rs の asset!）。
FROM rust:1-slim-trixie AS build
# 有効にする feature（Cargo.toml の [features]）。空なら既定のまま。
ARG CARGO_FEATURES=""
# 実行ファイルの隣に assets/ を書き出す CLI。topcoat クレートと同じ版に揃える。
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    cargo install topcoat-cli --version 0.12.1 --locked
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY assets ./assets
# 実行ファイルと assets/ は隣に置く（AssetBundle::load は実行ファイルの隣を見る）。
# target はキャッシュマウントなので、同じ RUN の中で /out に取り出す。
# `topcoat asset bundle` は内部で feature 無しの `cargo build` を（--locked 無しで）呼び、target/release の実行ファイルを
# 上書きする。そのため、自分でビルドした実行ファイルを先に取り出してから bundle する（同梱するファイルは feature によらず同じ）。
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --features "$CARGO_FEATURES" \
 && mkdir -p /out && cp target/release/cephylas-topcoat /out/cephylas-topcoat \
 && topcoat asset bundle --release --out /out/assets

FROM gcr.io/distroless/cc-debian13:nonroot
WORKDIR /app
# 版の照合用。手のビルドでは unknown のまま
ARG GIT_COMMIT=unknown
ENV GIT_COMMIT=$GIT_COMMIT
# glibc の malloc の領域（arena）の数を絞る。既定はスレッドごとに増え、同時に開かれると確保した分を持ち続ける。
# `/` の使い回し（src/page_cache.rs）を入れる前は、20 並列で約 91 MB → 約 42 MB だった。今は念のため（prd/06 §配置）。
ENV MALLOC_ARENA_MAX=2
# 大きな確保（core の応答・HTML・圧縮器）を mmap に固定し、解放したら OS に返させる。既定では閾値が自動で上がり、
# 作り直すたびの山がヒープに残る（本番で約 37 MB で頭打ち → 手元の計測で約 10 MB。prd/06 §配置）。
ENV MALLOC_MMAP_THRESHOLD_=131072
COPY --from=build /out/ /app/
EXPOSE 3000
ENTRYPOINT ["/app/cephylas-topcoat"]
