# Cephylas

Docker container のリソース使用率を記録・可視化する Web アプリ。

このファイルは**開発ガイド**（使用する各コーディングエージェント共通）である。
**仕様の正典は [`prd/`](./prd/README.md)**。構成・API・UI の仕様はそちらに書き、ここには重複させない。

- **core/** — Rust 製ロガー兼 API サーバ。Docker ソケット（コンテナごと）と `/proc`（ホスト全体）から
  統計を 10 秒ごとに取得し、ファイルログとメモリキャッシュへ記録する。`:7878` で REST を返す。→ [prd/02-core.md](./prd/02-core.md)
- **next/** — Next.js 16 / React 19 のフロント。Server Component から core の API を叩いて
  Chart.js で描画する。pnpm workspace の唯一の TS package（package name は `web`）。→ [prd/03-web.md](./prd/03-web.md)
- **nginx.conf** — 本番 VPS で `<api-domain>/cephylas/*` を core に中継する。dev では使わない。

## まず読むもの

| 知りたいこと | 読む場所 |
|---|---|
| 何を作っているか・何をやらないか | [prd/00-product.md](./prd/00-product.md) |
| 構成と設計方針 | [prd/01-architecture.md](./prd/01-architecture.md) |
| 公開してよい情報の線・アクセス制限の計画 | [prd/04-access-and-privacy.md](./prd/04-access-and-privacy.md) |
| 開発環境・デプロイ | [prd/05-deploy.md](./prd/05-deploy.md) |
| web を Topcoat 版に移して VPS の Access の後ろに置く計画 | [prd/06-web-topcoat.md](./prd/06-web-topcoat.md) |
| 進行状況・次にやること | `.claude/local/TASKS.md`（gitignore 対象。**存在すればセッション開始時に読む**） |
| 本番の実値（ドメインなど） | `.claude/local/DEPLOY.md`（gitignore 対象。存在すれば参照する） |

## 守ること

仕様の詳細は PRD にある。作業中に踏みやすいものだけを挙げる。

1. **ブラウザから core を直接叩かない。** core の API を叩くのは Server Component だけ。
   `API_URL` に `NEXT_PUBLIC_` を付けない。
2. **API に載せてよいのはコンテナ名と使用率（ホスト全体の使用率を含む）だけ。** Docker のレスポンスをそのまま外へ流さない。
   ホストのスペック（メモリの総量・CPU 数など）も出さない。
3. **使用率の算出とダウンサンプリングは core で行う。** web に計算を戻さない。
   ダウンサンプリングを等間隔の間引きに置き換えない。
4. **core は軽量・依存最小を優先する**（方針であり禁止ではない。crate を足すなら理由を PR に書く）。
5. **`'use cache'` を付けた関数の中で `cookies()` / `headers()` / `searchParams` を呼ばない。**
   cache 越しに返す値はシリアライズできる形にする（`Error` インスタンスを返さない）。
6. **UI は light テーマのみ。** Chart.js がダークテーマを持たない。
7. **Access のサービストークンの値を、ログ・エラーメッセージ・戻り値・クライアントへ渡す props に
   出さない。** 環境変数を読むのはサーバ専用のモジュール（`next/src/lib/core-fetch.ts`）だけ。
   **core へのリクエストは、必ず `core-fetch.ts` の `coreFetch()` で送る**（`fetch` を直接呼ばない）。
   ここが期限（1 本 5 秒）とヘッダを付ける（ヘッダを付けるときはリダイレクトを追わない）。

8. 🔒 **`main` に入ると本番に出る。** 画面（`topcoat/`）は `build-push-topcoat.yml` が、core は `build-push-core.yml` が作り、VPS の追従が出す
   （[prd/05](./prd/05-deploy.md) §本番の形）。web が新しい core の API を要る変更は、core の変更を先にマージする。

## 公開リポジトリでの秘匿

このリポジトリは**公開**である。詳細は [prd/README.md](./prd/README.md) §公開リポジトリでの秘匿方針。

- 🔒 `.env*` は**読まない・コミットしない**。
- 🔒 実ドメイン・VPS の接続先・本番で動いているコンテナ名を、文書にもコードのコメントにも書かない。
  `<frontend-domain>` / `<api-domain>` / `<root-domain>` を使う。
- 🔒 個人ローカルのメモは `.claude/local/` に置く（`.claude/local/.gitignore` の `*` で除外）。

## 開発コマンド

```bash
pnpm dev         # core を docker 起動 + Next.js を host で起動
pnpm dev:core    # core だけ起動
pnpm dev:web     # Next.js だけ起動 (host)
pnpm dev:topcoat # 画面の Topcoat 版を Docker で起動 (http://localhost:3100。prd/06)
pnpm down        # dev の core を止める

pnpm typecheck   # 全 workspace の tsc --noEmit
pnpm build       # 全 workspace の build
pnpm audit       # 既知の脆弱性の確認
```

`pnpm dev` で起動後、http://localhost:3000 で確認。core API は http://localhost:7878。
`API_URL` が無い場合は `http://localhost:7878` にフォールバックする（`next/src/lib/fetchers.ts`）。

core 単体は `core/` で `cargo build` / `cargo run` できる。カレントディレクトリの `./log/log_daily` を
読み書きし、`/var/run/docker.sock` を読む。自動テストは `cargo test` で、各モジュール
（`core/src/*.rs`）の `mod tests` にある。🔒 テストで `7878` 番を bind しない（`127.0.0.1:0` を使う）。
🔒 テストで `./log/` に書き込まない。`/var/run/docker.sock` に依存するテストを書かない
（ソケットやファイルを使う処理は、文字列や `BufRead` を受け取る関数に切り出して試す）。

core は SIGTERM / SIGINT を受けると、受け付けをやめ、処理中の接続を最長 5 秒待ち、logger の tick を
終えてから終了コード 0 で終わる（合図のあとの上限 8 秒。docker の猶予 10 秒に収める）。
起動のときのログの復元の最中に合図が来たら、復元が終わってから停止の処理に入る（8 秒はそこから数える）。
上限で打ち切って追記が途中で切れても、`log_daily` は次の行を新しい行から書く。合図の処理は依存を足さず、
libc の `signal` を `core/src/shutdown.rs` で直接呼ぶ。止める処理は `Shutdown`（止まれの印）を受け取る形にしてテストする。
詳細と対象外にしたもの（枠が埋まったときの accept・5 秒を超える接続など）は [prd/02-core.md](./prd/02-core.md) §停止。

画面の Topcoat 版（`topcoat/`、[prd/06-web-topcoat.md](./prd/06-web-topcoat.md)）は、`topcoat/` で `cargo test` と
`node --test tests/legend-click.test.mjs` で確かめる。テストは偽の core を `127.0.0.1:0` に立てる（`7878` を使わない）。
ホストで直接動かすときは、`topcoat asset bundle`（topcoat-cli 0.12.1）で `assets/` を書き出してから、
`API_URL=http://localhost:7878 PORT=3100 cargo run` のように `API_URL` を指定する（既定値は compose の中の `http://cephylas:7878`）。
`pnpm dev:topcoat` で core と同じ compose の中に起動するなら、指定は要らない（`DOCKER_SOCK` / `CGROUP_DIR` は core と同じに渡す）。

### dev 用の compose

`pnpm dev` / `pnpm dev:core` / `pnpm down` は、`compose.yml` に `compose.dev.yml` を重ねて読む。
`compose.dev.yml` が、メモリ制限の緩和（2GB）と、Docker ソケット・cgroup（swap と PSI 用）の
読み取り専用のマウントを持つ。

- rootless Docker など、ソケットの場所が違う環境では `DOCKER_SOCK` を指定する。

  ```bash
  DOCKER_SOCK=/run/user/$(id -u)/docker.sock pnpm dev
  ```

- cgroup の場所が `/sys/fs/cgroup/system.slice` でない環境（rootless Docker など）では `CGROUP_DIR` を
  指定する。違っていても起動はでき、swap と PSI が `null` になるだけである。

  ```bash
  CGROUP_DIR=/sys/fs/cgroup/user.slice/user-$(id -u).slice/user@$(id -u).service/user.slice pnpm dev
  ```

- 🔒 **dev の都合を `compose.yml` に入れない**（本番も読む）。dev だけに要る設定は `compose.dev.yml` に置く。
- ⚠ dev の core は追跡対象の `log/log_daily` に追記する。作業ツリーに差分が出るが、**コミットしない**
  （`git checkout -- log/log_daily` で戻せる）。

## 文書の置き場

| 種類 | 置き場 |
|---|---|
| 仕様（あるべき設計・実装状況・gap） | `prd/` |
| 仕様を決めた経緯 | `prd/_grilling/decisions.md` |
| 開発ガイド・作業上の注意 | この `AGENTS.md` |
| 進行状況・引き継ぎ | `.claude/local/TASKS.md` |
| 本番の実値・運用メモ | `.claude/local/` |

- **仕様を変える PR は、同じ PR で PRD も直す。** PRD が先行するのは構わないが、
  「実装済み」の記述が実装と食い違う状態を残さない。
- `.claude/local/` は worktree ごとに別である（git 管理外なので共有されない）。
  worktree を跨いで引き継ぐときは、必要なファイルを手で写す。

## レビュー

PR は `oculibis` レビュー bot に掛け、指摘ゼロになるまで追加コミットで対応する。
bot は `.github/review-bot.json` に従い、`prd/` とこのファイルを正典として読む。
マージの手法は、これまで merge commit を使っている。
