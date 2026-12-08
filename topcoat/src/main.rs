//! cephylas の画面（Topcoat 版）。core の API を叩き、HTML とチャートを返す（prd/06-web-topcoat.md）。
//!
//! 環境変数:
//! - `API_URL`: core の場所。未設定なら `http://cephylas:7878`（compose の core のサービス名）。
//! - `PORT`: 待ち受けるポート。未設定なら 3000。

mod app;
mod charts;
mod core_client;
mod page_cache;
mod usages;

use topcoat::asset::AssetBundle;

use crate::core_client::{CoreClient, DEFAULT_API_URL};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let api_url = std::env::var("API_URL").unwrap_or_else(|_| DEFAULT_API_URL.to_string());
    let core = CoreClient::parse(&api_url)?;
    let port: u16 = match std::env::var("PORT") {
        Ok(p) => p.parse().map_err(|_| "PORT が読めない")?,
        Err(_) => 3000,
    };

    // CSS / JS / アイコンと同梱のライブラリは、`topcoat asset bundle` が実行ファイルの隣の
    // `assets/` に書き出す。無ければ起動しない（描画のときに panic するより先に気づけるように）。
    let assets = AssetBundle::load()
        .map_err(|e| format!("assets/ が無い。`topcoat asset bundle` を先に実行する: {e}"))?;
    let router = app::router(core, assets.into());

    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    eprintln!("topcoat: listening on :{port}");
    // Ctrl-C / SIGTERM で穏やかに止まる（topcoat::serve が自前で拾う）。
    topcoat::serve(listener, router).await?;
    Ok(())
}
