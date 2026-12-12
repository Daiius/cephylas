# 05. 開発環境とデプロイ

本章は**姿勢のみ**を書く。ドメイン・接続先・設定値・手順の実物は書かない
（[README](./README.md) §公開リポジトリでの秘匿方針）。実値は gitignore 対象の `.claude/local/` に置く。

**実装済みの範囲**: §開発環境と §本番の形は現状のとおりである。

## 開発環境

**core は Docker、web はホストで動かす。**

| コマンド | 内容 |
|---|---|
| `pnpm dev` | core を Docker で起動し、Next.js をホストで起動する |
| `pnpm dev:core` | core だけ起動する |
| `pnpm dev:web` | Next.js だけ起動する |
| `pnpm dev:topcoat` | 画面の Topcoat 版を Docker で起動する（`http://localhost:3100`。[06](./06-web-topcoat.md) §配置） |
| `pnpm down` | dev の core を止める |
| `pnpm typecheck` | 全 workspace の `tsc --noEmit` |
| `pnpm build` | 全 workspace の build |

- 画面は `http://localhost:3000`、core の API は `http://localhost:7878` である。
- `API_URL` が未設定なら、web は `http://localhost:7878` を叩く。
  dev では `CF_ACCESS_CLIENT_ID` / `CF_ACCESS_CLIENT_SECRET` を設定しない（§本番の形）。
- dev の core は `core/` をマウントして `cargo run` する（`core/Dockerfile`）。
  ソースを変えたらコンテナを再起動する。
- `log/` をマウントし、`log/log_daily` を読み書きする。

### dev 用の compose

**リポジトリを取ってきただけで、dev の収集まで動く。** `pnpm dev` / `pnpm dev:core` / `pnpm down` は、
`compose.yml` に **`compose.dev.yml`** を重ねて読む。

`compose.dev.yml` は dev に必要な差分だけを持つ。

- **メモリ制限を 2GB に緩める。** `compose.yml` の 50MB は本番向けの値で、
  そのままだと dev の `cargo build` が強制終了される。
- **Docker ソケットを読み取り専用でマウントする。** core は `/var/run/docker.sock` を読む。
  rootless Docker など、ホスト側のソケットの場所が違う環境では、環境変数 `DOCKER_SOCK` で
  場所を指定する（未設定なら `/var/run/docker.sock`）。
- **コンテナの cgroup が並ぶディレクトリを、読み取り専用で `/host/cgroup` にマウントする**
  （swap と PSI のため。[02](./02-core.md) §cgroup から読む値）。場所は環境変数 `CGROUP_DIR` で
  指定する（未設定なら `/sys/fs/cgroup/system.slice`）。rootless Docker では
  `/sys/fs/cgroup/user.slice/user-<uid>.slice/user@<uid>.service/user.slice` である。
  場所が違っても起動は失敗せず、swap と PSI が `null` になるだけである。

🔒 **dev の都合を `compose.yml` に入れない。** `compose.yml` は本番も読む。
dev だけに要る設定は `compose.dev.yml` に置く。本番は `compose.dev.yml` を読まない。

⚠ ファイルを明示して読むので、`compose.override.yml` は自動では読まれない。
開発機ごとの調整は、環境変数（`DOCKER_SOCK`・`CGROUP_DIR`）で行う。

### リポジトリ内のログ

`log/log_daily` は追跡対象で、過去に本番で採ったログがそのまま入っている。

- **dev では、このログのグラフは起動から約 10 秒で消える。** キャッシュの窓は現在時刻から
  24 時間なので（[02](./02-core.md) §キャッシュ）、古い時刻の点は最初の tick で窓の外になる。
  以後は、開発機で実際に動いているコンテナの値が出る。
- dev の core はこのファイルに追記するので、起動すると作業ツリーに差分が出る。**コミットしない。**
- ⚠ **このファイルを追跡対象から外す・差し替える変更は、本番の配置手順と合わせて行う。**
  本番でも同じパスに稼働中のログを書いており、リポジトリ側でこのファイルを変えると、
  本番で更新を取り込むときに衝突するか、稼働中のログを失う。実際のコンテナ名が入っている点
  （[04](./04-access-and-privacy.md) §gap）と合わせて、**検討中**である。

## 本番の形

| 要素 | 置き場所 |
|---|---|
| web | 作者の VPS 上のコンテナ（Topcoat 版）。Cloudflare Tunnel と Access の後ろ（`https://<frontend-domain>`） |
| core | 作者の VPS 上のコンテナ |
| nginx | 同じ VPS 上のコンテナ。`https://<api-domain>/cephylas/*` を core へ中継する |

**web は 2026-12-09 に Topcoat 版へ移した**（[06](./06-web-topcoat.md) §移行の手順の段 1〜3。入口の形は同 §入口の形）。
`topcoat/` を変えた `main` への push で `build-push-topcoat.yml` がイメージを作り、VPS の入れ替えの仕組みが
`latest` を追いかける（core と同じ形）。以下の Vercel と API の公開経路の記述は、段 4 で片付けるまで残る旧来の形である。

- **web は `main` への push で Vercel が自動でデプロイする。** Vercel 側に設定する環境変数は
  次のとおりである（値はここに書かない）。

  | 環境変数 | 内容 | 設定する時期 |
  |---|---|---|
  | `API_URL` | API の公開 URL | 設定済み |
  | `CF_ACCESS_CLIENT_ID` | Cloudflare Access のサービストークンの ID | 設定しない（下記） |
  | `CF_ACCESS_CLIENT_SECRET` | 同じサービストークンのシークレット | 設定しない（下記） |

  - 下の 2 つは**必ず両方を設定する**。両方があるときだけ、web は core への fetch に
    ヘッダを付ける（[04](./04-access-and-privacy.md) §web 側の準備（実装済み））。
    未設定でも現状どおりに動く。⚠ API を公開しない計画（[06](./06-web-topcoat.md)）に変えたので、
    この 2 つは設定しない。移行を終えたら、ヘッダを付ける処理ごと削除する。
  - 🔒 いずれにも `NEXT_PUBLIC_` を付けない。
- **core は `main` への push で本番に出る**（2026-12-08 から）。`.github/workflows/build-push-core.yml` が
  `core/Dockerfile.prod`（release ビルドを distroless に載せる）からイメージを作り、コミットの SHA のタグで push したうえで、
  `latest` を「`main` で core を最後に変えたコミット」のイメージに向ける。動くのは `core/` かこの workflow を変えた push だけで、
  web や文書だけのマージでは core は入れ替わらない（再起動で収集が途切れない）。VPS の入れ替えの仕組みが `latest` を追いかけ、数分で入れ替える
  （入れ替えの仕組みと登録はこのリポジトリの外にある。疎通の確認が通らなければ前の版に戻る）。
  - 🔒 **`main` に入れたものは core も web も本番に出る。** 出したくない変更は `main` に入れない。
  - イメージは最終ステージで `GIT_COMMIT`（40 桁）を持つ。手でビルドしたイメージは `unknown` になる。
  - 依存の更新（Dependabot のアラートの修正）は、作者の修正の仕組みが PR を出し、条件を満たせば自動でマージする。
  ⚠ リポジトリ内の `compose.yml` は dev 用の `core/Dockerfile` を指したままで、
  本番が実際にどの compose の定義で動いているかはリポジトリからは分からない（要確認）。
  ⚠ `compose.prod.yml` は core に `env_file: .env.production` を指定しているが、
  core は環境変数を読まない。残す理由があるかは要確認。
- **web が新しい API を必要とする変更は、core の変更を先にマージする。** web と core はどちらも `main` への
  マージで出るが、web（Vercel）の方が先に出うる（core はイメージのビルドを待つ）。同じ PR に入れると、
  web が叩く経路が本番の core にまだ無い間、チャートが表示されない。
  - core の変更と、それを必要とする web の変更は、別々にマージできる単位に分ける。
  - core は以前の経路（コンテナ別の API）を残しているので、core を先に更新しても
    以前の web は動き続ける（[02](./02-core.md) §REST API（現行））。
  - `/usages/*` への切り替えのときは、web に一時的な互換の経路（コンテナ別の API から
    同じ内容を組み立てる）を持たせ、どちらを先に配置しても動くようにした。
    本番の core を更新したあとで削除した。web は `/usages/*` を持たない core では表示できない。
- **nginx は core への中継だけを行う**（`nginx.conf`）。web は Vercel にあるので、
  nginx から Next.js へは中継しない。`nginx.conf` は 80 番で待ち受けるだけで TLS を扱わない。
  TLS の終端は前段で行う想定である（要確認）。
- **core にはメモリ 50MB の制限を掛ける。** 同居する他のコンテナを圧迫しないためである
  （[01](./01-architecture.md) §設計方針）。
- **core は Docker ソケットを読める必要がある。** core が送るのは GET だけだが、
  ソケットに届くプロセスは Docker を操作できる。core のコンテナをインターネットに
  直接さらさない理由の 1 つである。⚠ ソケットのマウントは、本番が読む compose
  （`compose.yml` / `compose.prod.yml`）には書かれていない（dev は `compose.dev.yml` が持つ）。
  本番での与え方は運用側の設定である（要確認）。
- **core はコンテナの cgroup を読み取り専用で読む**（swap と PSI のため）。`compose.prod.yml` は
  `/sys/fs/cgroup/system.slice` を `/host/cgroup` に `:ro` でマウントする
  （cgroup v2・systemd の cgroup driver の場合）。
  - **書き込みはできない。** 読み取り専用のマウントへの書き込みはカーネルが拒否する。
    付け直すには `CAP_SYS_ADMIN` が要り、core のコンテナには与えていない（`privileged` も付けない）。
  - **マウントは cgroup 全体ではなく、コンテナの cgroup が並ぶディレクトリに絞る。**
  - 増える権限は小さい。core は Docker ソケット（ホストの root と同等）をすでに持っている。
  - マウントが無くても core は動き、swap と PSI が `null` になるだけである。web は、swap 込みの値が
    1 つも無ければ Memory チャートの切り替えを出さない（[03](./03-web.md) §データ取得）。
- **ホスト全体の値のためのマウントは要らない。** core はコンテナの中の `/proc/stat` /
  `/proc/meminfo` / `/proc/pressure/*` を読み、これらはホストの値を返す（[02](./02-core.md) §ホスト全体の値）。
  compose の設定は変えていない。PSI が無効なカーネルでは、ホストの PSI が `null` になるだけである。

### ベースイメージ

`core/Dockerfile` / `core/Dockerfile.prod` と `compose.prod.yml` は、ベースイメージを
`latest` タグで指している。**再ビルドするまで更新されず、ビルドのたびに中身が変わりうる。**
タグを固定するかは検討中である。

## ログのローテーション

**ホスト側の logrotate が、24 時間ごとに `log/log_daily` を回す。** core はローテーションを
行わない（[02](./02-core.md) §ログの保持）。

- core は書き込みのたびにファイルを開き直すので、ローテーション後に core へ通知する必要は無い。
- ローテーション直後に core を再起動すると、復元できるデータは新しいファイルにある分だけになる。
- ローテーションが遅れてファイルが 24 時間分より長くなっても、キャッシュに復元されるのは
  最後の行から 24 時間以内の分だけである（[02](./02-core.md) §キャッシュ）。
- logrotate の設定はリポジトリに置いていない。保持する世代数は運用側で決める。

## 依存の更新

- GitHub の **Dependabot alerts を有効にしている。** 自動で更新 PR を出す設定
  （`dependabot.yml`）は置いていない。
- 更新したら `pnpm audit`、`pnpm typecheck`、`pnpm build` を通す。
- `pnpm-workspace.yaml` で `sharp` のビルドスクリプトを許可している（Next.js の画像処理が依存する）。
- npm に公開されてから 3 日（`minimumReleaseAge: 4320` 分）経たない版は選ばない。公開直後の不正なパッケージや
  事故リリースを避けるため。`benchmark/` は別のワークスペースなので、根と `benchmark/` の両方の
  `pnpm-workspace.yaml` に書く。急いで上げるときは、そのパッケージだけ `minimumReleaseAgeExclude` に入れる。

## レビュー

PR は `oculibis` レビュー bot に掛ける。bot は `.github/review-bot.json` の指定に従い、
`prd/` と `AGENTS.md` を仕様の正典として読む。
