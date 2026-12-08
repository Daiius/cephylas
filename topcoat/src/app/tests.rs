//! ルータ全体を通すテスト。core は 127.0.0.1:0 に立てた偽物で、経路ごとに決まった応答を返す。

use std::collections::HashMap;

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use topcoat::{
    asset::{AssetConfig, MANIFEST_VERSION, Manifest, ManifestEntry},
    router::{Body, Router, StatusCode, request::Request, to_bytes},
};

use super::*;

/// 実バンドルの代わりに、宣言したアセットを外部 URL に向けた設定。
fn test_assets() -> AssetConfig {
    let entry = |asset: Asset, file: &str| ManifestEntry {
        id: asset.id(),
        file: file.into(),
        hash: String::new(),
        content_type: String::new(),
    };
    AssetConfig::hosted_at(
        "https://assets.test",
        Manifest {
            version: MANIFEST_VERSION,
            assets: vec![
                entry(APP_CSS, "app.css"),
                entry(APP_JS, "app.js"),
                entry(ICON, "icon.svg"),
                entry(CHART_JS, "chart.js"),
                entry(LUXON_JS, "luxon.js"),
                entry(CHART_ADAPTER_JS, "adapter.js"),
            ],
        },
    )
}

const SERIES: &str = r#"{"t":[1000,2000],"v":[1.5,null]}"#;

/// 本番の core と同じ形の応答（コンテナは web と db）。
fn healthy_core() -> HashMap<&'static str, (u16, String)> {
    let per_container = |fields: &[&str]| {
        let body: Vec<String> = fields
            .iter()
            .map(|f| format!(r#""{f}":{SERIES}"#))
            .collect();
        let one = format!("{{{}}}", body.join(","));
        format!(r#"{{"web":{one},"db":{one}}}"#)
    };
    let host = |fields: &[&str]| {
        let body: Vec<String> = fields
            .iter()
            .map(|f| format!(r#""{f}":{SERIES}"#))
            .collect();
        format!("{{{}}}", body.join(","))
    };
    HashMap::from([
        ("/usages/cpu", (200, per_container(&["percentage"]))),
        (
            "/usages/memory",
            (200, per_container(&["percentage", "withSwap"])),
        ),
        (
            "/usages/memory-pressure",
            (200, per_container(&["some", "full"])),
        ),
        ("/usages/io", (200, per_container(&["read", "write"]))),
        ("/usages/net", (200, per_container(&["recv", "send"]))),
        ("/host/usages/cpu", (200, host(&["percentage"]))),
        (
            "/host/usages/memory",
            (
                200,
                host(&["memory", "swap", "used", "shared", "cache", "free"]),
            ),
        ),
        (
            "/host/usages/pressure",
            (
                200,
                host(&[
                    "cpuSome",
                    "cpuFull",
                    "memorySome",
                    "memoryFull",
                    "ioSome",
                    "ioFull",
                ]),
            ),
        ),
    ])
}

/// 経路ごとの応答を返し続ける偽の core を立て、その場所を返す。
async fn fake_core(routes: HashMap<&'static str, (u16, String)>) -> CoreClient {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let routes = routes.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let path = request.split(' ').nth(1).unwrap_or("");
                let (status, body) = routes.get(path).cloned().unwrap_or((404, String::new()));
                let response = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
            });
        }
    });
    CoreClient::parse(&format!("http://{addr}")).unwrap()
}

async fn get(router: &Router, path: &str) -> (StatusCode, String) {
    let request = Request::builder().uri(path).body(Body::empty()).unwrap();
    let response = router.handle(request).await;
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

#[tokio::test]
async fn home_embeds_all_eight_charts() {
    let router = router(fake_core(healthy_core()).await, test_assets());
    let (status, html) = get(&router, "/").await;
    assert_eq!(status, StatusCode::OK);

    for id in [
        "chart-host-cpu",
        "chart-host-memory",
        "chart-host-pressure",
        "chart-cpu",
        "chart-memory",
        "chart-memory-pressure",
        "chart-io",
        "chart-net",
    ] {
        assert!(
            html.contains(&format!(r#"<canvas id="{id}">"#)),
            "{id} が無い"
        );
    }
    assert_eq!(html.matches("data-chart=").count(), 8);
    assert!(!html.contains("取得できませんでした"));

    // Host が先、Containers があと
    let host = html.find("<h2>Host</h2>").unwrap();
    let containers = html.find("<h2>Containers</h2>").unwrap();
    assert!(host < containers);

    // 凡例のチップはコードポイント順（db が web より先）。Memory には切り替えが出る
    let db = html.find(r#"data-container="db""#).unwrap();
    let web = html.find(r#"data-container="web""#).unwrap();
    assert!(db < web);
    assert!(html.contains(r#"data-variant="withSwap""#));

    // 同梱のライブラリと app.js は、外部の CDN ではなく web が配る URL を指す
    assert!(html.contains("https://assets.test/chart.js"));
    assert!(html.contains("https://assets.test/app.js"));
    assert!(!html.contains("cdn.jsdelivr.net"));
}

#[tokio::test]
async fn chart_spec_is_escaped_json_in_an_attribute() {
    let mut routes = healthy_core();
    // 名前に引用符や < が入っても、属性を壊さない
    routes.insert(
        "/usages/cpu",
        (200, format!(r#"{{"a\"<b>":{{"percentage":{SERIES}}}}}"#)),
    );
    let router = router(fake_core(routes).await, test_assets());
    let (_, html) = get(&router, "/").await;
    assert!(!html.contains(r#"a"<b>"#));
    // 属性の値では " と & だけをエスケープする（引用符の中の < と > は属性を壊さない）
    assert!(!html.contains(r#"a"<b>"#));
    assert!(html.contains(r#"data-container="a&quot;<b>""#));
    // 本文の中では < もエスケープする
    assert!(html.contains(r#"title="a&quot;<b>">a"&lt;b&gt;</span>"#));
}

#[tokio::test]
async fn a_failed_endpoint_only_affects_its_chart() {
    let mut routes = healthy_core();
    routes.remove("/usages/memory-pressure"); // 古い core（404）
    routes.insert(
        "/host/usages/cpu",
        (200, r#"{"percentage":{"t":[1],"v":[]}}"#.into()),
    ); // t と v の長さが違う
    let router = router(fake_core(routes).await, test_assets());
    let (status, html) = get(&router, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(html.matches("取得できませんでした").count(), 2);
    assert_eq!(html.matches("data-chart=").count(), 6);
    assert!(html.contains("<h3>Memory pressure (%)</h3>"));
    assert!(html.contains("<h3>Host CPU usage (%)</h3>"));
}

#[tokio::test]
async fn unreachable_core_still_renders_the_page() {
    let port = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let core = CoreClient::parse(&format!("http://127.0.0.1:{port}")).unwrap();
    let (status, html) = get(&router(core, test_assets()), "/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(html.matches("取得できませんでした").count(), 8);
}

#[tokio::test]
async fn about_and_healthz() {
    let port = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let router = router(
        CoreClient::parse(&format!("http://127.0.0.1:{port}")).unwrap(),
        test_assets(),
    );
    let (status, html) = get(&router, "/about").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("cephonodes hylas"));
    assert!(html.contains(r#"href="/""#));
    assert_eq!(
        get(&router, "/healthz").await,
        (StatusCode::OK, "ok".to_string())
    );
}
