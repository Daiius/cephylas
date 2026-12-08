//! 画面とルートの配線（prd/06-web-topcoat.md §画面）。
//!
//! - `/`: core から 8 本を並行に取得し、チャートごとの描画の指定を HTML に埋め込んで返す。
//!   ブラウザ側（assets/app.js）が Chart.js で描く。作った HTML は丸ごと 10 秒使い回す（src/page_cache.rs）。
//!   使い回すのは、圧縮していない HTML と brotli で圧縮した HTML の 2 つ。圧縮は作り直すときの 1 回だけ。
//! - `/about`: アプリの紹介。
//! - `/healthz`: 疎通の確認用。core には触らない。

use std::sync::Arc;

use bytes::Bytes;
use topcoat::{
    Result,
    asset::{Asset, AssetConfig, RouterBuilderAssetExt, asset},
    context::{Cx, context},
    router::{
        Router, Slot,
        content::Html,
        header::{ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, VARY},
        layout, page, request,
        response::{IntoResponse, Response},
        route,
    },
    view::{View, ViewExt, component, view},
};

use crate::{
    charts::{self, ChartResult, ChartSpec, Line},
    core_client::CoreClient,
    page_cache::{PAGE_TTL, PageCache},
    usages::{
        Cpu, HostCpu, HostMemory, HostPressure, Io, Memory, MemoryPressure, Net, PerContainer,
    },
};

pub(crate) const APP_CSS: Asset = asset!("assets/app.css");
pub(crate) const APP_JS: Asset = asset!("assets/app.js");
pub(crate) const ICON: Asset = asset!("assets/cephonodes-hylas.svg");

// 同梱するブラウザ側のライブラリ。ビルド時に取得し、チェックサムが合わなければビルドを失敗させる。
// 版は next/ と同じ（chart.js 4.5.1 / luxon 3.5.0 / chartjs-adapter-luxon 1.3.1）。上げるときは版とハッシュを書き換える。
pub(crate) const CHART_JS: Asset = asset!(
    "https://cdn.jsdelivr.net/npm/chart.js@4.5.1/dist/chart.umd.min.js",
    rename: "chart",
    checksum: "sha256:48444a82d4edcb5bec0f1965faacdde18d9c17db3063d042abada2f705c9f54a",
);
pub(crate) const LUXON_JS: Asset = asset!(
    "https://cdn.jsdelivr.net/npm/luxon@3.5.0/build/global/luxon.min.js",
    rename: "luxon",
    checksum: "sha256:fd365dbd60506d97604fde4080c17a9c32f28e17b741d38ca70e152e791c82ae",
);
pub(crate) const CHART_ADAPTER_JS: Asset = asset!(
    "https://cdn.jsdelivr.net/npm/chartjs-adapter-luxon@1.3.1/dist/chartjs-adapter-luxon.umd.min.js",
    rename: "chartjs-adapter-luxon",
    checksum: "sha256:aa4f88f51685e7b22e9bd54b727d196168ee85b8ce5ce082c0197ec676976b5b",
);

pub fn router(core: CoreClient, assets: AssetConfig) -> Router {
    router_with_cache(core, assets, Arc::new(PageCache::new(PAGE_TTL)))
}

/// 使い回す `/` の中身。
#[derive(Clone)]
pub struct HomePage {
    html: Bytes,
    /// `html` を brotli で圧縮したもの。
    br: Bytes,
}

pub fn router_with_cache(
    core: CoreClient,
    assets: AssetConfig,
    cache: Arc<PageCache<HomePage>>,
) -> Router {
    Router::builder()
        // core の場所と `/` のキャッシュはアプリ全体で 1 つ。ハンドラは `context::<T>(cx)` で読む。
        .with(core)
        .with(cache)
        .assets(assets)
        // `/` は HTML を丸ごと使い回すため、ページではなく route で返す（外枠も自分で書く）。
        // レイアウトは /about にだけ効く。
        .layout(root_layout)
        .route(home)
        .page(about)
        .route(healthz)
        .build()
}

/// `<head>` の中身。`/`（route）と、レイアウト（/about）で共通。
#[component]
async fn head_tags(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <meta charset="utf-8">
        <meta name="viewport" content="width=device-width, initial-scale=1">
        <title>"Cephylas"</title>
        <meta name="description" content="Cephylas docker container log viewer">
        <link rel="icon" href=(ICON)>
        <link rel="stylesheet" href=(APP_CSS)>
    })
}

#[layout("/")]
async fn root_layout(cx: &Cx, slot: Slot<'_>) -> Result<impl View> {
    Ok(view! {
        <!DOCTYPE html>
        <html lang="en">
            <head>
                head_tags()
            </head>
            <body>
                (slot)
            </body>
        </html>
    })
}

#[route(GET "/")]
async fn home(cx: &Cx) -> Result<Response> {
    let cache = context::<Arc<PageCache<HomePage>>>(cx).clone();
    let page = cache
        .get_or_build(|| async {
            let html = render_home(cx).await?;
            let br = compress_br(&html)?;
            Ok::<_, topcoat::Error>(HomePage { html, br })
        })
        .await?;
    // ブラウザにも Cloudflare にも持たせない（10 秒の使い回しはこちらで行う。Access の後ろの中身を端に置かない）
    let no_store = (CACHE_CONTROL, "private, no-store");
    if accepts_br(request::headers(cx).get_all(ACCEPT_ENCODING)) {
        (
            [
                no_store,
                (CONTENT_ENCODING, "br"),
                (VARY, "accept-encoding"),
            ],
            Html(page.br),
        )
            .into_response(cx)
    } else {
        // brotli を受け付けない相手には圧縮せずに返す（本番では Cloudflare が受け取って、ブラウザ向けに圧縮し直す）
        ([no_store, (VARY, "accept-encoding")], Html(page.html)).into_response(cx)
    }
}

/// `Accept-Encoding` が brotli を受け付けるか（`br;q=0` は受け付けない）。
fn accepts_br<'a>(values: impl IntoIterator<Item = &'a topcoat::router::HeaderValue>) -> bool {
    values
        .into_iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|item| {
            let mut parts = item.split(';').map(str::trim);
            let coding = parts.next().unwrap_or("");
            let refused = parts.any(|p| {
                p.strip_prefix("q=")
                    .and_then(|q| q.parse::<f32>().ok())
                    .is_some_and(|q| q == 0.0)
            });
            coding.eq_ignore_ascii_case("br") && !refused
        })
}

/// brotli で圧縮する。品質は 5（router の Balanced と同じくらい。1 MB ほどで数 ms）。
///
/// 窓は 1 MiB（`lgwin` 20）。ページ（約 0.7 MB）が収まる大きさで、4 MiB（22）と圧縮後の大きさは同じだった。
/// 窓が大きいほど圧縮器が一時的に確保する量が増え（22 で約 12 MB、20 で約 5 MB）、作り直すたびにその分が
/// malloc の手元に残る（prd/06 §配置）。
fn compress_br(html: &[u8]) -> std::io::Result<Bytes> {
    use std::io::Write;
    let mut out = Vec::with_capacity(html.len() / 8);
    {
        let mut w = brotli::CompressorWriter::new(&mut out, 4096, 5, 20);
        w.write_all(html)?;
        w.flush()?;
    }
    Ok(Bytes::from(out))
}

/// `/` の HTML を作る。core からの取得の失敗はページの中の文言になり、`Err` にはならない。
async fn render_home(cx: &Cx) -> Result<Bytes> {
    let core = context::<CoreClient>(cx).clone();

    // 8 本を並行に取る。1 本の失敗は、そのチャートだけに効く。
    let (cpu, memory, memory_pressure, io, net, host_cpu, host_memory, host_pressure) = tokio::join!(
        core.get_json::<PerContainer<Cpu>>("/usages/cpu"),
        core.get_json::<PerContainer<Memory>>("/usages/memory"),
        core.get_json::<PerContainer<MemoryPressure>>("/usages/memory-pressure"),
        core.get_json::<PerContainer<Io>>("/usages/io"),
        core.get_json::<PerContainer<Net>>("/usages/net"),
        core.get_json::<HostCpu>("/host/usages/cpu"),
        core.get_json::<HostMemory>("/host/usages/memory"),
        core.get_json::<HostPressure>("/host/usages/pressure"),
    );
    let mut host_cpu: ChartResult = host_cpu.map(|u| charts::host_cpu_chart(&u));
    let mut host_memory: ChartResult = host_memory.map(|u| charts::host_memory_chart(&u));
    let mut host_pressure: ChartResult = host_pressure.map(|u| charts::host_pressure_chart(&u));
    let mut cpu: ChartResult = cpu.map(|u| charts::cpu_chart(&u));
    let mut memory: ChartResult = memory.map(|u| charts::memory_chart(&u));
    let mut memory_pressure: ChartResult =
        memory_pressure.map(|u| charts::memory_pressure_chart(&u));
    let mut io: ChartResult = io.map(|u| charts::io_chart(&u));
    let mut net: ChartResult = net.map(|u| charts::net_chart(&u));

    for (path, result) in [
        ("/host/usages/cpu", &host_cpu),
        ("/host/usages/memory", &host_memory),
        ("/host/usages/pressure", &host_pressure),
        ("/usages/cpu", &cpu),
        ("/usages/memory", &memory),
        ("/usages/memory-pressure", &memory_pressure),
        ("/usages/io", &io),
        ("/usages/net", &net),
    ] {
        if let Err(e) = result {
            eprintln!("topcoat: {path}: {e}");
        }
    }

    charts::apply_page_wide(&mut [
        &mut host_cpu,
        &mut host_memory,
        &mut host_pressure,
        &mut cpu,
        &mut memory,
        &mut memory_pressure,
        &mut io,
        &mut net,
    ]);

    let host = [
        ("Host CPU usage (%)", host_cpu),
        ("Host memory usage (%)", host_memory),
        ("Host pressure (%)", host_pressure),
    ];
    let containers = [
        ("CPU usage (%)", cpu),
        ("Memory usage (%)", memory),
        ("Memory pressure (%)", memory_pressure),
        ("IO speeds (kBps)", io),
        ("Net speeds (kBps)", net),
    ];

    let page = view! {
        <!DOCTYPE html>
        <html lang="en">
            <head>
                head_tags()
            </head>
            <body>
        header()
        <main>
            // 先にホスト全体を見て、そのあとコンテナごとの内訳を見る
            <section>
                <h2>"Host"</h2>
                for (name, result) in host {
                    chart(name: name, result: result)
                }
            </section>
            <section>
                <h2>"Containers"</h2>
                for (name, result) in containers {
                    chart(name: name, result: result)
                }
            </section>
        </main>
        <noscript><p class="notice">"Charts need JavaScript."</p></noscript>
        <script src=(LUXON_JS)></script>
        <script src=(CHART_JS)></script>
        <script src=(CHART_ADAPTER_JS)></script>
        <script src=(APP_JS)></script>
            </body>
        </html>
    };
    Ok(Bytes::from(page.single().await?.render(cx)))
}

#[component]
async fn header(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <header class="header">
            <a href="/about" class="header-link" aria-label="About">
                <img src=(ICON) width="36" height="36" alt="cephylas icon">
            </a>
        </header>
    })
}

/// チャート 1 枚。取得に失敗したら、その名前と「取得できませんでした」を出す。
#[component]
async fn chart(cx: &Cx, name: &'static str, result: ChartResult) -> Result<impl View> {
    Ok(view! {
        match result {
            Ok(spec) => chart_body(spec: spec),
            Err(_) => {
                <div class="chart">
                    <div class="chart-title"><h3>(name)</h3></div>
                    <p class="notice">"取得できませんでした"</p>
                </div>
            },
        }
    })
}

#[component]
async fn chart_body(cx: &Cx, spec: ChartSpec) -> Result<impl View> {
    let json = serde_json::to_string(&spec)?;
    let names: Vec<(String, String)> = spec
        .container_names()
        .into_iter()
        .map(|n| (n.to_string(), charts::container_color(&spec, n)))
        .collect();
    let fixed: Vec<(String, String, bool)> = spec
        .fixed_legend()
        .map(|d| (d.label.clone(), d.color.clone(), d.line == Line::Dashed))
        .collect();
    let variants: Vec<(&'static str, &'static str, bool)> = spec
        .variants
        .iter()
        .enumerate()
        .map(|(i, v)| (v.key, v.label, i == 0))
        .collect();

    Ok(view! {
        <div class="chart" data-chart=(json)>
            <div class="chart-title">
                <h3>(spec.title)</h3>
                if !variants.is_empty() {
                    <div class="toggle" role="radiogroup" aria-label="Memory usage の表示">
                        for (key, label, checked) in variants {
                            <button
                                type="button"
                                role="radio"
                                data-variant=(key)
                                aria-checked=(if checked { "true" } else { "false" })
                            >(label)</button>
                        }
                    </div>
                }
            </div>
            if !names.is_empty() || !fixed.is_empty() {
                <ul class="legend">
                    for (label, color, dashed) in fixed {
                        <li class="legend-fixed">
                            <span
                                aria-hidden="true"
                                class="legend-line"
                                style=(format!("border-top-color:{color};border-top-style:{}", if dashed { "dashed" } else { "solid" }))
                            ></span>
                            <span>(label)</span>
                        </li>
                    }
                    for (name, color) in names {
                        <li>
                            <button type="button" class="legend-chip" data-container=(name.clone()) aria-pressed="true">
                                <span aria-hidden="true" class="legend-dot" style=(format!("background-color:{color}"))></span>
                                <span class="legend-name" title=(name.clone())>(name)</span>
                            </button>
                        </li>
                    }
                </ul>
            }
            <div class="chart-canvas">
                <canvas id=(spec.id)></canvas>
            </div>
        </div>
    })
}

#[page("/about")]
async fn about(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        <div class="about">
            <a href="/" class="back">"← Charts"</a>
            <img class="about-icon" src=(ICON) alt="cephylas icon">
            <div class="about-text">
                <p>"Simple docker container resource usage logger & visualizer."</p>
                <p>
                    "It comes from " <span class="italic">"cephonodes hylas"</span>
                    ", which is a very kawaii cute and lovely insect with transparent wings!"
                </p>
            </div>
        </div>
    })
}

#[route(GET "/healthz")]
async fn healthz(cx: &Cx) -> Result<&'static str> {
    Ok("ok")
}

#[cfg(test)]
mod tests;
