# 06. web の移行（Topcoat 版）

本章は、web を Next.js（Vercel）から **Topcoat（Rust の SSR フレームワーク）で書いたサーバ**へ移し、
**VPS の上で Cloudflare Access の後ろに置く**計画を定める。

**実装済みの範囲**: §移行の手順の段 1〜3 が済んでいる（2026-12-09）。本番の画面は Topcoat 版で、
VPS の上で Cloudflare Tunnel と Access の後ろにある（§入口の形）。段 4（API の公開経路・Vercel・`next/` の片付け）は**計画中**である。
[03](./03-web.md) は Next.js 版の記述のままで、段 4 で Topcoat 版の内容に書き直し、本章は移行の手順と経緯だけを残す。

## 目的

- **画面と API を作者だけが見られるようにする**（[04](./04-access-and-privacy.md) §アクセス制限）。
  本番の負荷の様子とコンテナ名の一覧を、誰でも見られる状態をやめる。
- **core の API をインターネットに出さない。** 画面のサーバを core と同じ VPS に置けば、
  core を叩くのは compose の内部のネットワークだけで済む。API の公開経路・サービストークン・
  オリジンへの直接到達の対策が、まとめて要らなくなる。
- **VPS のメモリに収める。** Next.js をセルフホストすると数百 MB を使い、同居する他のサービスを圧迫する。
  Topcoat は単一のバイナリで、別リポジトリでの試作の計測では、常駐のメモリが idle 時 約 12 MiB、
  負荷の後 約 27 MiB だった（同じ題材の Next.js は 約 93 MiB と 約 280 MiB）。

## 移行後の構成

```
[Browser] ── HTTPS ──► [Cloudflare（Access）] ──► [web（Topcoat）on VPS]
                                                       │  compose の内部のネットワーク
                                                       ▼
[Docker Engine] ◄── unix socket ── [core（Rust）on VPS] ── append ──► [log/log_daily]
```

| 要素 | 置き場所 | 役割 |
|---|---|---|
| core | VPS 上のコンテナ | 変わらない（[02](./02-core.md)）。ポートをホストに公開しない |
| web | VPS 上のコンテナ（`topcoat/`） | core の API を叩き、HTML とチャートを返す。ブラウザが話す相手はこれだけ |
| 入口 | Cloudflare | Access のログインを通った者だけを web に届ける |

- **web は core とは別の crate・別のコンテナにする。** core に組み込まない理由は 3 つある。
  - core は Docker ソケット（ホストの root と同等）を持つ。インターネットに面するプロセスに持たせない。
  - core の依存を最小に保つ方針（[01](./01-architecture.md) §設計方針）を崩さない。Topcoat は tokio などを引き込む。
  - 画面を入れ替えるたびに core を再起動すると、収集が途切れる。
- **web は `topcoat/` に置く Rust の crate（`cephylas-topcoat`）で、pnpm workspace の外にある**（core と同じ扱い）。
  移行が済むまでは `next/` と並べて置く。
- **web は認証を実装しない**（[00](./00-product.md) §非目標）。**Access が付けるトークン
  （`Cf-Access-Jwt-Assertion`）も検証しない。** web に届くのは Cloudflare を経由したリクエストだけ、
  という前提に立つ。その前提は入口の設定で守る（下記）。
- **入口は Cloudflare を経由した経路だけにする。** Access は、Cloudflare の proxy を通るホスト名なら
  Tunnel が無くても掛けられる。どちらの形でも、Cloudflare を通らずに VPS へ直接届く経路を残さない。
  - Cloudflare Tunnel なら、VPS は外からの接続を待ち受けないので、直接届く経路がそもそも無い。
  - proxy の後ろに nginx などを置くなら、直接の到達を別に塞ぐ（自分のゾーンからの接続だけを通す
    Authenticated Origin Pulls など）。送信元を Cloudflare の IP に絞るだけでは、他人のゾーンを
    経由した接続が通る。
  - **採った形は Tunnel である（§入口の形）。**
- **core の API の公開経路をやめる。** nginx による `https://<api-domain>/cephylas/*` の中継と、
  core の `7878` 番のホストへの公開を外す。core の API は web からだけ届く。
- ⚠ Access の設定を誤ると、画面がそのまま公開される（web は自分で拒否しない）。
  未ログインで開くと Access のログインへ送られることを、外から確かめる手順を運用側に置く。

### 入口の形

- **web には Cloudflare Tunnel だけを通って届く。** VPS の cloudflared（ダッシュボードで管理する Tunnel）が、
  `<frontend-domain>` を `http://localhost:<port>` に送る。web のコンテナはこのポートを `127.0.0.1` にだけ公開する。
  VPS の nginx は `<frontend-domain>` を受けない。Access のアプリは `<frontend-domain>` に掛ける。
- **nginx（proxy の後ろ）で受ける形は採らなかった。** 試しに置いたところ、VPS の IP に直接つなぎ、
  TLS の SNI と Host で `<frontend-domain>` を名乗ると、Access を通らずに画面が返った。
  VPS の IP は秘密にならない（全 IP を走査するサービスが、IP に直接つないだときに返る証明書を記録している）。
  前段の stream の中継が接続元を書き換えるので、nginx で Cloudflare の IP に絞ることもできない。
- Tunnel が保証するのは「Cloudflare を通る」ことまでで、「Access が掛かっている」ことではない。
  Access のアプリを消す・ホスト名を変えると、画面は公開される。VPS の中（ほかのコンテナ）から web へ直接届く経路も残る。
  どちらも Access のトークンを web で検証すれば塞げるが、守る中身（コンテナ名と使用率）に対して重いので行わない（§gap）。
- 確かめ方: 未ログインで `/` を開くと Access のログインへ 302 になる。VPS の IP に直接つないで `<frontend-domain>` を
  名乗っても画面が返らない。

## 画面

**画面と操作は変えない**（[00](./00-product.md) §画面と操作）。`/` と `/about` の 2 つで、
Host の 3 枚と Containers の 5 枚のチャート、凡例兼フィルタ、Memory の RAM / RAM+swap の切り替えを、
[03](./03-web.md) と同じ規則で描く。ここには、作りの違いから変わる点だけを書く。

### データ取得

- **`/` を作るときに、core の 8 本を並行に取得する**（`/usages/{kind}` の 5 本と `/host/usages/{kind}` の 3 本。
  [02](./02-core.md) §REST API（現行））。
- **作った `/` の HTML は丸ごと 10 秒使い回す**（core の収集間隔と同じ。`topcoat/src/page_cache.rs`）。
  - 持つのは 1 枚だけ。古くなったら、ロックを持ったまま作り直す。同時に来たリクエストは作り直しを待って同じものを受け取るので、
    何本同時に来ても、core への取得と組み立ては 1 回で済む。
  - core からの取得の失敗（「取得できませんでした」の表示）も 10 秒使い回す。core が止まっている間、毎回 5 秒の期限まで待たせないため。
  - HTML のバイト列をそのまま返すため、`/` はページ（`#[page]`）ではなく route で返し、外枠も自分で書く。
    `<head>` の中身はレイアウト（`/about`）と同じ部品を使う。
  - 使い回すのは、圧縮していない HTML と、brotli で圧縮した HTML の 2 つ。圧縮は作り直すときに 1 度だけ行う
    （1 回ごとに圧縮すると約 4 ms かかる）。brotli を受け付けない相手には圧縮せずに返す。
    Topcoat の `compression` feature は既定では使わない（依存の crate が 19 増え、1 回ごとに圧縮する）。
    Cloudflare を通さずに配るときのために、`topcoat/Cargo.toml` の feature `compression`（Docker では
    `--build-arg CARGO_FEATURES=compression`）で有効にできるようにしてある。
    JS・CSS は圧縮せずに返すが、`immutable` なので Cloudflare には 1 度届けば足りる。
  - `/` は `Cache-Control: private, no-store` で返す。ブラウザにも Cloudflare にも持たせない（Access の後ろの中身を端に置かない）。
    JS・CSS・アイコンは、名前に中身のハッシュが入り、Topcoat が `immutable` で返す。
- core の URL は環境変数 `API_URL` から読む。**未設定なら `http://cephylas:7878`（compose の core のサービス名）を使う。**
  web は core と同じ compose のネットワークにいるコンテナなので、本番でも dev でもこの名前で届く。
  web をホストで直接 `cargo run` するときは、`API_URL` を設定する。
  ⚠ core のサービス名を変えるときは、この既定値も直す。
- **1 本につき 5 秒の期限を付ける。** 期限切れは失敗として扱う（現行の web と同じ）。
- **2xx 以外のステータスと、形の合わない応答は失敗にする。** 系列の `t` と `v` の長さが違う応答も失敗である。
- **1 本の失敗は、そのチャートだけに効く。** そのチャートの代わりに「取得できませんでした」を出し、
  ほかのチャートは描く。現行の web と違い、取得中と失敗を区別できる（取得を待ってから HTML を返すため）。
- swap・PSI・ホストのメモリの内訳を返さない core への扱い（切り替えを出さない、折れ線に戻す、
  「memory (before breakdown)」の線）は、[03](./03-web.md) §データ取得・§ホスト全体のチャートと同じにする。

### サーバとクライアントの分担

**データセットの組み立てはサーバ（Rust）で行い、ブラウザは Chart.js に渡して描くだけにする。**

- サーバは、コンテナ名の並べ替え（コードポイント順）、データセットの組み立て、色の割り当て、
  横軸の範囲を決め、チャートごとの JSON を HTML に埋め込んで返す。
- **8 枚分のデータを 1 回のリクエストの中で持つので、画面全体での決めごとはサーバで 1 回計算する。**
  - **色**: Containers の 5 枚のコンテナ名の和集合から割り当てる（[03](./03-web.md) §色と同じ規則）。
    現行の web がクライアントで行っている、チャートごとの登録とハイドレートの前後の切り替えは要らなくなる。
  - **横軸の範囲**: 全チャートの時刻の最小〜最大を、各チャートの `suggestedMin` / `suggestedMax` にする
    （[03](./03-web.md) §チャートと同じ規則）。
- ブラウザ側は、Chart.js のインスタンスを作ることと、操作（凡例兼フィルタ、Memory の切り替え）だけを受け持つ。
  - フィルタの状態（非表示のコンテナ名の集合）は Containers の 5 枚で共有し、保存しない。
  - 凡例のクリックとダブルクリックの判定は、[03](./03-web.md) §凡例兼フィルタの規則（250ms・3 連打の扱い・
    キーリピートの扱い）をそのまま移す。
- JavaScript が無効なら、チャートは描けない。その旨を `<noscript>` で出す。

### 静的な資源

- **Chart.js と時間軸のアダプタは、静的な資源として web から配る。** ブラウザは CDN から読み込まない。
  - Topcoat の `asset!` に配布元の URL と sha256 を書き、`topcoat asset bundle` がビルド時に取得して
    実行ファイルの隣の `assets/` に書き出す。**中身がチェックサムと合わなければビルドが失敗する。**
    リポジトリにはファイルを置かない。
  - 版は `next/` と同じ（chart.js 4.5.1・luxon 3.5.0・chartjs-adapter-luxon 1.3.1）で、中身も pnpm が入れたものと同じである。
- **データは、チャートごとに描画の指定を JSON にして、要素の `data-chart` 属性に埋め込む。**
  属性の値としてエスケープされるので、コンテナ名に引用符や `<` が入っても HTML を壊さない。
  - 時刻は `dt` として、「先頭は秒の値、2 つ目からは前の点からの秒数」の並びで書く（`app.js` の `decodeTimes` が戻す）。
    13 桁のミリ秒を点ごとに書くと、時刻だけでページの 7 割を占めるため。秒に丸めてから差を取るので誤差は溜まらない。
  - 系列の間で時刻の配列を共有する形にはしない。core が系列ごとに LTTB で点を選ぶので、時刻の並びは系列ごとに違う。
- **ブラウザ側のスクリプト（`topcoat/assets/app.js`）はビルドの工程を持たない JavaScript で書く。**
  web のビルドに Node.js を要らない形にする。凡例のクリックの判定は DOM に触らない関数にして、
  CI で node から読み込んで確かめる（`topcoat/tests/legend-click.test.mjs`。テストにだけ node を使う）。
- CSS は手書きの小さなファイルにする。**light のみ**である（[01](./01-architecture.md) §設計方針）。
- ⚠ 同梱した Chart.js などは Dependabot が追わない。版の更新は手で行う（§gap）。

### 公開してよい情報の線

[04](./04-access-and-privacy.md) §公開してよい情報の線は変わらない。web がブラウザに返すのは、
いまの API と同じ項目（コンテナ名、使用率と時刻、ホスト全体の割合と時刻）だけである。
core の URL はブラウザに渡さない。

## 配置

- **web のイメージは、core と同じく `main` への push で作る。** web を変えた push だけで作り、
  `latest` を「`main` で web を最後に変えたコミット」のイメージに向ける（core の形は [05](./05-deploy.md) §本番の形）。
  - `.github/workflows/build-push-topcoat.yml` が `topcoat/Dockerfile` から `ghcr.io/daiius/cephylas-topcoat` を作る。
    動くのは `topcoat/` かこの workflow を変えた push だけで、作りは core の workflow と同じである。
  VPS で `latest` を追いかける仕組みへの登録は、リポジトリの外で行う。
- イメージは `GIT_COMMIT` を持つ（core と同じ）。
- **本番の VPS では、compose の `cephylas-topcoat` サービスとして動く**（compose はリポジトリの外）。
  ポートは `127.0.0.1` にだけ公開する（§入口の形）。VPS の入れ替えの仕組みに登録してあり、
  `latest` を追いかける（疎通の確認は `/healthz`）。
- **メモリの上限は、今は掛けていない。** 最初は 64 MB で置いたが、画面のメモリの使用率は上限に対する割合なので、
  上限の無いほかのコンテナと並ぶと、このコンテナだけ大きく見えた。外して、増え方を確かめている。
  - 本番では、起動直後の約 8 MiB から、作り直すたびに段になって増え、約 37 MiB で頭打ちになった。リークではなく、
    glibc の malloc が解放済みの領域を OS に返さずに持つためである。原因は 2 つあった。brotli の窓（4 MiB）が
    ページより大きく、圧縮器が 1 回に約 12 MB を確保していたこと。大きな塊を解放すると mmap の閾値が自動で上がり、
    以後の大きな確保がヒープから取られて返らなくなること。
  - **brotli の窓は 1 MiB にし、イメージは `MALLOC_MMAP_THRESHOLD_=131072` を設定する。** 手元で本番に合わせて
    2 コアに固定し、10 秒ごとに作り直させた計測では、頭打ちが約 35 MB → 約 10 MB になった（30 回作り直しても増えない）。
    圧縮後の大きさは変わらず、作り直す時間（13〜17 ms）も変わらなかった。
  計測（release ビルド、本番の 24 時間ぶんのログから作った core の応答）では、ページは約 0.7 MB（brotli で約 50 KB）、
  起動直後が約 5 MB、20 並列で 200 回開いたあとの最大が約 12 MB だった。CPU 時間（開発機）は、作り直すときが 10〜20 ms、
  使い回すときが 1 回あたり約 0.4 ms である。
  - 10 秒の使い回しが無いと、20 並列のときに同じページを並列に何本も作り、glibc の malloc がスレッドごとの領域を持ち続けて
    約 91 MB になった（`MALLOC_ARENA_MAX=2` で約 42 MB）。使い回しでこの山は無くなったが、念のため**イメージは
    `MALLOC_ARENA_MAX=2` を設定する**。イメージは約 48 MB である。
  - ページが大きいのは、core が 1 系列を 512 点に間引いたうえで、系列が多い（コンテナごとに 1〜2 本 × 5 種）ためである。
    Next.js 版も同じ量を受け取って送っている。
- イメージは `topcoat/Dockerfile` で作る（release ビルドを distroless に載せる。dev と本番で同じ）。
- **dev では、`compose.dev.yml` の `topcoat` サービスとして起動する**（`pnpm dev:topcoat`）。
  Next.js 版と並べて見比べるため、**移行が済むまでは `http://localhost:3100`** で開く。
  移行を終えたら `http://localhost:3000` に移す。
- 疎通の確認には `/healthz`（`ok` を返す。core には触らない）を使える。

## 移行の手順

**同じドメイン（`<frontend-domain>`）のまま切り替える。** 順序は次のとおりで、各段で前の状態に戻せる。

1. ✅ **web を実装する。**（#74・#75） dev で、Next.js 版と同じデータで同じ画面になることを見比べる。
2. ✅ **本番の VPS に web を置き、仮のホスト名で Access を掛けて試す。** 実際には仮のホスト名を使わず、段 3 と合わせて行った。 この段では Next.js 版と
   公開の API は動いたままである。
3. ✅ **`<frontend-domain>` の向き先を web に切り替える。**（2026-12-09。Vercel からドメインを外し、Tunnel に向けた） 切り替えと同時に、`<frontend-domain>` に Access を掛ける。
4. **公開していた経路を片付ける。**
   - core の API の公開経路（nginx の中継、`7878` 番の公開）を外す。
   - Vercel のプロジェクトを止める。
   - `next/` と pnpm workspace、CI の Node.js の工程を消す。
   - [03](./03-web.md)・[01](./01-architecture.md)・[05](./05-deploy.md)・`AGENTS.md` を Topcoat 版の内容で書き直す。

⚠ 画面は段 3 を終えるまで、API は段 4 で公開経路を外すまで、現状どおり公開されている。
移行の間の公開は受け入れている。段 3 のあとは、API の公開経路を外すことを最初に行う
（画面だけ閉じても、API から同じデータが取れるため）。

## 移行で変わる約束

移行を終えた時点で、次の記述を書き換える。

| 現行の約束 | 移行後 |
|---|---|
| core の API を叩くのは Next.js の Server Component だけ（[01](./01-architecture.md) §通信の向き） | web のサーバだけ。ブラウザが話す相手は web だけ、という線は変わらない |
| `'use cache'` の関数でリクエストごとの API を呼ばない（[03](./03-web.md) §キャッシュ構成） | `/` の HTML を全リクエストで共有して 10 秒使い回す（§データ取得）。共有するので、`/` を作るときにリクエストに依存する値（cookie・ヘッダ・クエリ・Access の利用者）を読まない。`/` はクエリで中身を変えない |
| core への fetch は `coreFetch` で送り、Access のサービストークンを付けられる（[04](./04-access-and-privacy.md) §web 側の準備） | API を公開しないので、サービストークンは使わない。期限を付ける約束は web のサーバに残す |
| 副次的な目的「Next.js でのデータ可視化を試す」（[00](./00-product.md) §目的） | 「Rust の SSR（Topcoat）で、ビルドに Node.js を要らない画面を作る」に変える |

## gap / 要確認

- **Topcoat は 0.12 で、版が若い。** 版は `=` で固定し、上げるときは手で確かめる。
- 同梱する Chart.js と時間軸のアダプタは Dependabot の対象にならない。更新を忘れないための手立ては未定である。
- web は Access のトークン（`Cf-Access-Jwt-Assertion`）を検証しない。Access のアプリの設定を誤ったときと、
  VPS の中からの到達は防げない（§入口の形）。守るものが増えたら検証を足す。
