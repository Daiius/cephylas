# 03. web

web は Next.js（App Router）のアプリで、`next/` に置く。core の API からデータを取り、
Chart.js で描画する。

**実装済みの範囲**: 本章の内容はすべて実装済みである。

## スタック

- Next.js 16 / React 19 / Turbopack
- Chart.js 4 + chartjs-adapter-luxon（時間軸）
- Tailwind CSS 4 + daisyUI 5（設定は `globals.css` に CSS で書く）
- zod（API レスポンスの検証）

## ページ構成

| パス | 実装 | 描画 |
|---|---|---|
| `/` | `next/src/app/page.tsx` | Partial Prerender（外枠は静的、チャートはストリーミング） |
| `/about` | `next/src/app/about/page.tsx` | 静的 |

`/` は 8 つのチャートを、**Host**（ホスト全体の 3 枚）と **Containers**（コンテナごとの 5 枚）の
2 つの組に分けて、この順に並べる。組の見出しは `<h2>` である。先にホスト全体を見て、
そのあとコンテナごとの内訳を見る順である（[00](./00-product.md) §画面と操作）。

| 組 | チャート（上から） | 実装 |
|---|---|---|
| Host | CPU / メモリと swap / PSI | `HostCpuChart.tsx` / `HostMemoryChart.tsx` / `HostPressureChart.tsx` |
| Containers | CPU / メモリ / メモリの PSI / IO / ネットワーク | `CpuChart.tsx` / `MemoryChart.tsx` / `MemoryPressureChart.tsx` / `IoChart.tsx` / `NetChart.tsx` |

各チャートをそれぞれ `<Suspense>` で包む。フォールバックは `ChartSkeleton` である。
1 枚の取得が遅くても、他のチャートと外枠の表示を止めない。

全体を `FilterProvider` と `ContainerColorProvider` で包み、Containers の 5 枚のチャートが
フィルタの状態と色の割り当て（§色）を共有する。Host の 3 枚はどちらにも関わらない
（§ホスト全体のチャート）。さらに `TimeRangeProvider` で包み、Host と Containers の
全チャートが横軸の範囲を共有する（§チャート）。

## データ取得

🔒 **core の API を叩くのは Server Component だけである**（[01](./01-architecture.md) §通信の向き）。

**チャート 1 枚につき 1 リクエスト**である。core の `/usages/{kind}` が全コンテナ分の系列を、
`/host/usages/{kind}` がホスト全体の系列をまとめて返す（[02](./02-core.md) §REST API（現行））。
1 回の表示で core に送るのは 8 本である。
**`/usages` を持たない古い core では表示できない**（以前あった、コンテナ別の API から
組み立てる互換の経路は、本番の core の更新後に削除した）。

- 取得関数は `next/src/lib/fetchers.ts` の `fetchUsages(kind)` と `fetchHostUsages(kind)` の 2 つである。
  `fetchUsages` の `kind` は `cpu` / `memory` / `io` / `net` / `memory-pressure`、
  `fetchHostUsages` の `kind` は `cpu` / `memory` / `pressure`。
  どちらも同じ内部の関数（`fetchCore`）で、取得・ステータスの確認・検証を行う。
- **swap と PSI を返さない古い core でも、ほかのチャートは今までどおり表示する。**
  - `/usages/memory` の `withSwap` は省略を許して検証する。**どのコンテナの `withSwap` にも
    `null` でない値が 1 つも無ければ**、Memory チャートの切り替え（§チャート）を出さず、
    swap を含まない値だけを描く。`withSwap` を返さない古い core と、cgroup を読めない新しい core
    （`withSwap` が全点 `null`）の両方が該当する。選んでも線が描かれない切り替えを出さないためである。
    ⚠ 代償として、マウントを足した直後など、値が入り始めるまでは切り替えが出ない。
  - `/usages/memory-pressure` が無い（404）場合は、そのチャートの代わりに
    「取得できませんでした」という文言を出す。ほかのチャートには影響しない。
- **ホスト全体の API を返さない古い core でも、ほかのチャートは今までどおり表示する。**
  `/host/usages/{kind}` が無い（404）場合は、Host の各チャートの代わりに
  「取得できませんでした」という文言を出す。Containers のチャートには影響しない。
- API の URL は環境変数 `API_URL` から読む。未設定なら `http://localhost:7878` を使う
  （dev で core を手元に立てたときの既定）。
- **core へのすべての fetch に、Cloudflare Access のサービストークンのヘッダを付けられる。**
  環境変数 `CF_ACCESS_CLIENT_ID` と `CF_ACCESS_CLIENT_SECRET` の**両方が空でない値で
  設定されているときだけ**、`CF-Access-Client-Id` と `CF-Access-Client-Secret` を付ける。
  どちらも未設定なら何も付けない（現状の本番と dev の動作）。片方だけの設定や、
  ヘッダとして送れない値のときは、ヘッダを付けず、サーバ側のログに警告を出す。
  組み立ては `next/src/lib/core-fetch.ts` の 1 か所で行い、`fetchUsages` と `fetchHostUsages` がそれを使う。**ヘッダを付けるリクエストでは、リダイレクトを追わない。** 独自のヘッダは
  別オリジンへのリダイレクトにも転送されるためである。3xx は「2xx 以外のステータス」として
  失敗になる。ヘッダを付けないときは、これまでどおり追う。
  🔒 値はサーバ側でだけ読み、ログにも戻り値にも含めない
  （[04](./04-access-and-privacy.md) §web 側の準備（実装済み））。
- **core へのすべての fetch に期限を付ける。** 1 本につき **5 秒**である
  （`AbortSignal.timeout`）。core の手前の中継が、接続を受けたまま応答を返さない場合に、
  チャートの cache の充填が終わらず、スケルトンのまま待ち続けるのを防ぐ。
  - 期限は、応答のヘッダを待つ間と、**本文を読む間の両方**に効く。fetch を始めた時点から数える。
  - **期限切れは、接続の失敗と同じに扱い、失敗を返す。** 1 枚のチャートが待つのは最長で 5 秒である。
  - 期限は、ヘッダと同じ `next/src/lib/core-fetch.ts` の `coreFetch` が付ける。
    **core へのリクエストは、必ず `coreFetch` で送る**（期限とヘッダを付け忘れた経路を残さない）。
  - 🔒 期限切れのエラーの文言は固定で、URL もトークンの値も含まない。
- **2xx 以外のステータスは失敗として返す**（3xx・4xx・5xx のいずれも）。
- レスポンスは zod で検証する。系列の `t` と `v` の長さが違う応答は、検証で失敗として扱う。
- 戻り値は `FetchResult<T>`（`{ ok: true, data }` または `{ ok: false, error: { message } }`）で、
  例外は投げない。**error 側は `Error` インスタンスではなく、シリアライズできる形にする。**
  `'use cache'` の境界を越えて返すためである。

各チャートの Server Component（`CpuChart.tsx` など）は、受け取った全コンテナ分を
Chart.js のデータセットに変換する。

- **コンテナの並びは web 側で決める。** コンテナ名を**コードポイント順**に並べ替える
  （`sortedContainerNames`）。core の並び（[02](./02-core.md) §REST API（現行））と同じ結果になるが、
  JSON のキーの順序には依存しない。ロケールに依存する比較（`localeCompare`）は使わない。
  この並びはデータセットと凡例の順序である。**色はここでは付けない**（§色）。
- 点は `{ x: t[i], y: v[i] }` である。**`x` は数値**（エポックからのミリ秒）で、
  Chart.js の時間軸にそのまま渡す。
- CPU とメモリは 1 コンテナにつき 1 本、IO・ネットワーク・メモリの PSI は 1 コンテナにつき 2 本
  （read と write、recv と send、some と full）のデータセットを作る。1 本目が実線、2 本目が破線である。
- メモリは、swap を含まない値（`percentage`）と swap 込みの値（`withSwap`）の 2 組の
  データセットを作り、クライアントで切り替える（§チャート）。

Host のチャートの Server Component（`HostCpuChart.tsx` など）は、系列ごとに 1 本のデータセットを作る。
データセットは `containerName` を持たず、色を Server Component で付ける（§ホスト全体のチャート）。

取得に失敗したときは、チャートの代わりに「取得中...」という文言を出す。
⚠ 失敗と取得中を区別しておらず、失敗の理由も画面には出ない。

## キャッシュ構成

`next.config.ts` で `cacheComponents: true` を有効にしている。

- **各チャートの Server Component が cache の単位である。** 冒頭で `'use cache'` を宣言し、
  取得・整形・JSX の構築までをまとめて cache する。
- 寿命は `cacheLife({ revalidate: 10, expire: 60, stale: 10 })` である。core の収集間隔
  （10 秒）に合わせている。
- タグは `chart:cpu` / `chart:memory` / `chart:io` / `chart:net` / `chart:memory-pressure` /
  `chart:host-cpu` / `chart:host-memory` / `chart:host-pressure`。
- 取得関数（`fetchUsages` / `fetchHostUsages`）は cache を宣言しない（チャート側の cache に含まれる）。
  チャートが共有する取得は無く、`containers` というタグも無い。

🔒 **不変条件**: cache される関数の中で、リクエストごとに変わる API（`cookies()`、`headers()`、
`searchParams` の await など）を呼ばない。

## チャート

`next/src/components/Chart.tsx`（Client Component）が Chart.js を包む。

- 折れ線で、点は通常は描かない（ホバー時だけ出す）。アニメーションは無効。
- **描画領域の高さは固定値である。** 幅 640px 未満（SP）は 280px、それ以上（PC）は 420px。
  画面の高さに比例させない（縦長の画面ほど 1 枚が伸び、全体を見渡せなくなるため）。
  読み込み中の枠（`ChartSkeleton`）は、タイトルと凡例の分（約 80px）を足した 360px / 500px である。
- **横軸は時刻**。目盛の単位は Chart.js に自動で選ばせ、目盛の境界に合わせて範囲を広げる
  （`bounds: 'ticks'`）。24 時間なら 1 時間刻み、短い範囲なら分刻みで、
  キリのよい時刻に目盛が来る。表示は `HH:mm` である。
- **横軸の範囲は全チャートで揃える**（`next/src/components/TimeRangeContext.tsx`）。
  各チャートが自分のデータの時刻の最小と最大を登録し、全チャートの最小〜最大を全チャートの
  `suggestedMin` / `suggestedMax` にする。ホストとコンテナで記録を始めた時刻が違う間や、
  チャートごとの応答の取得時刻がずれる間も、同じ時刻が画面の同じ位置に来る。
  `min` / `max` でなく suggested にするのは、`bounds: 'ticks'` の広げる動きを残すためで、
  全チャートが同じ範囲から広げるので目盛も揃う。横軸はエポックからのミリ秒なので、
  日付をまたぐ範囲も特別な扱いなしに揃う。点が 1 つも無いチャートは登録しない。
- **縦軸は 0 始まり**で、上限は自動である（ホストのメモリの積み上げだけは 100 に固定する。§ホスト全体のチャート）。
- **データが途切れていた区間は、線が切れる。** コンテナや core が止まっていた間を、
  前後の点を結ぶ直線で埋めない。core が `/usages/{kind}` の途切れの位置に `null` の点
  （目印）を挟んでおり（[02](./02-core.md) §REST API（現行）の途切れの目印）、
  Chart.js の折れ線は `y` が `null` の点で切れる（`spanGaps` は既定の無効のまま）。
  web は目印を特別扱いせず、ほかの点と同じく `{ x, y }` にするだけである。
  途切れの判定は core が持つ。
  - 値が取れなかった点（`null`）でも、同じく線が切れる。
- **ツールチップはホバー位置に最も近い 1 点だけ**を出す（`mode: 'nearest'`、`intersect: false`、
  `hitRadius: 10`）。全コンテナ分を並べると読めないためである。
- データセットには `containerName` を持たせ、フィルタと凡例の対応付けに使う。
  Chart.js の型は `next/src/types/chartjs.d.ts` の declaration merging で拡張している。
- Chart.js 標準の凡例とタイトルは使わない。タイトルは HTML の `<h3>` で出し、
  その下に自前の凡例を置く。
- 時刻はブラウザのタイムゾーンで表示される（core が返すのはエポックからのミリ秒）。
- タイトルの横に、表示を切り替える操作を置ける（`titleAddon`）。

### メモリの切り替え

**Memory チャートは、swap を含まない値（RAM）と swap 込みの値（RAM+swap）を切り替えて描く**
（`next/src/components/MemoryChartView.tsx`、Client Component）。

- 両方の系列は 1 回の取得で受け取っている（§データ取得）。**切り替えで core に取り直さない。**
- 既定は RAM である。**選んだ表示は保存しない**（リロードで RAM に戻る。フィルタと同じ扱い）。
- タイトルは、RAM では `Memory usage (%)`、RAM+swap では `Memory usage incl. swap (%)` である。
- swap 込みの値が 1 つも無い場合は、切り替えを出さない（§データ取得）。

### ホスト全体のチャート

**Host の 3 枚は、コンテナに分けないホスト全体の値を描く**（[02](./02-core.md) §ホスト全体の値）。

| チャート | タイトル | データセット |
|---|---|---|
| CPU | `Host CPU usage (%)` | `cpu` の 1 本 |
| メモリ | `Host memory usage (%) — stacked: used / shared / buff/cache / free, dashed: swap` | 内訳の 4 つの積み上げ面と、`swap`（破線） |
| PSI | `Host pressure (%) — solid: some, dashed: full` | cpu / memory / io の some（実線）と、memory / io の full（破線）。計 5 本。cpu の full は、ホスト全体ではカーネル 5.13 以降常に 0 なので描かない（API は返す） |

- **データセットは `containerName` を持たない。** そのため、フィルタ（§凡例兼フィルタ）の対象にならず、
  色の割り当て（§色）にも名前を登録しない。
- **色は資源ごとに固定する**（`next/src/lib/colors.ts` の `hostColor`）。cpu は青、memory は緑、
  io はオレンジ、swap は紫である。同じ資源は 3 枚で同じ色になる。色は Server Component が
  データセットに付け、`Chart.tsx` は `containerName` の無いデータセットの色を変えない。
  コンテナの色と同じ配色（Tableau 10）から選んでいるので、Containers のチャートに同じ色の線があっても、
  そのコンテナとは関係が無い。
- 上端の凡例は、データセットごとに線の色と線種（実線 / 破線）を示す、押せない項目である（§凡例兼フィルタ）。
- swap が無いホストでは、`swap` の系列は全点が `null` で、線は描かれない。
- **メモリは内訳の積み上げ面で描く**（[02](./02-core.md) §ホスト全体の算出）。下から used（緑）・
  shared（水色）・buff/cache（黄）・free（灰）で、和は 100% である。色は `memoryBreakdownColor` で固定する。
  4 つのデータセットは同じ `stack` を持ち、`fill: 'stack'` で 1 つ下の面との間を塗る。swap は別の `stack`
  に置き、積み上げに加えない。縦軸は積み上げ（`stacked`）で、上限は 100 に固定する。
  - 積み上げは、4 系列が同じ時刻の点を持つことに頼る。core の `/host/usages/memory` が全系列で同じ点を
    返す（[02](./02-core.md) §ホスト全体の API）。
  - **内訳を返さない（古い）core、または内訳を読めないホスト（`used` の全点が `null`）では、** これまでどおり
    `memory`（実線）と `swap`（破線）の折れ線で描く（タイトルも `— solid: memory, dashed: swap`）。
    web が core より先に本番に出ても、チャートは壊れない。
  - **内訳の無い点と有る点が混ざる間**（core を内訳を足した版に上げた直後。窓が 24 時間なので最長 24 時間）は、
    積み上げで描いたうえで、**内訳の無い点についてだけ `memory` の値を折れ線（`memory (before breakdown)`）で足す。**
    積み上げには加えない（別の `stack`、`fill: false`）。core は `memory` と内訳を同じ時刻の点で返すので、
    点の対応は添字で取る。内訳の無い点が窓から無くなれば、この線と凡例は出なくなる。

⚠ データセットが変わるたびに Chart.js のインスタンスを作り直している。
フィルタの切り替えと色の変更（§色）は作り直さず、`update('none')` で反映する。

## 凡例兼フィルタ

`next/src/components/MiniLegend.tsx` が、各チャートの上端に**色の点とコンテナ名のチップ**を並べる。
凡例とフィルタを兼ねる。チップの色は、線の色と同じ関数から取る（§色）。

| 操作 | 結果 |
|---|---|
| クリック / タップ | そのコンテナの表示・非表示を切り替える |
| ダブルクリック / ダブルタップ | そのコンテナだけを表示する。すでに単独表示なら全表示に戻す |

- ダブルの判定は「同じチップへの 250ms 以内の 2 回目」である。この判定のため、
  **シングルクリックの反映は 250ms 遅れる**。
- **ダブルを処理してから 250ms 以内の、同じチップへのクリックは捨てる。** 3 連打の 3 回目が
  新しいシングルになり、単独表示にしたチップ自身を隠す（全コンテナが非表示になる）のを
  防ぐためである。期間はダブルの時刻から数え、捨てたクリックでは延ばさない。
  別のチップへのクリックは、通常どおり扱う。
- **反映を待っているシングルがあるときに別のチップが押されたら、待っていた分をその場で
  反映する。** もうダブルにはなりえないためである。遅らせたままにすると、あとから押した
  チップのダブルと順序が入れ替わる（先に単独表示になり、そのあとで前のチップが切り替わる）。
- **Enter の押しっぱなしによるキーリピートは、クリックとして扱わない。** 押し始めの 1 回だけが
  クリックになる。
- 判定は、時刻を引数に取る純粋な関数（`next/src/lib/legend-click.ts`）にある。
  タイマーの予約と取り消しは `MiniLegend.tsx` が行う。
- IO やネットワークのように 1 コンテナに 2 系列あるチャートでも、チップは 1 コンテナにつき 1 つである。
- **`containerName` を持たないデータセット（ホスト全体の系列）は、押せない項目として並べる。**
  データセットごとに 1 つで、線の色の短い線分（破線のデータセットは破線）とラベルを出す。
  ボタンではなく、フィルタの状態に関わらない。
- チップは `<button aria-pressed>` で、非表示のものは薄く、打ち消し線を付ける。
- iOS のダブルタップズームを抑えるため `touch-manipulation` を付ける。

### フィルタの状態

`next/src/components/FilterContext.tsx` が、非表示のコンテナ名の集合（`hidden`）を
**唯一の状態**として持つ。

```ts
const { hidden, toggle, setAll, isolate, clear } = useFilter();
toggle(name);             // 1 件の表示・非表示を切り替える
setAll(names);            // hidden を names に置き換える
isolate(name, allNames);  // name 以外を非表示にする
clear();                  // 全表示に戻す
```

**状態は React の state だけで持ち、URL にも保存先にも残さない。** リロードすると全表示に戻る。

## 色

**色は、画面全体で 1 つのコンテナ名の一覧から決める。** 一覧は Containers の 5 枚のチャートが持つ名前の
**和集合**で、これを**アルファベット順**（コードポイント順。§データ取得と同じ比較）に並べ、
その位置に Tableau 10 の配色を順に割り当てる（`next/src/lib/colors.ts`）。
core が返す順序には依存しない。

- **割り当てはクライアント側で行う**（`next/src/components/ContainerColorContext.tsx`）。
  Server Component が作るデータセットは色を持たない。
- 各チャート（`Chart.tsx`）は、自分が持つコンテナ名を Context に登録する。
  Context は全チャートの登録の和集合から、名前ごとの位置を決める。
  チャートが画面から外れたら、その登録を外す。
- **同じコンテナは 5 枚のチャートで必ず同じ色になる。** 5 枚は別々に cache された応答を
  描くので、コンテナが増減した直後は、チャートによって持っている名前が違いうる。
  チャートごとの一覧で色を決めると画面内で色が食い違うため、和集合で決めている。
- **線の色と凡例の色は、同じ関数から取る。** `Chart.tsx` が Context から受け取った関数を
  Chart.js のデータセットに当て、同じ関数を `MiniLegend.tsx` に渡す。
- 和集合が変わったとき（あとから届いたチャートが新しい名前を持っていた場合など）は、
  全チャートの色が同時に変わる。Chart.js のインスタンスは作り直さず、
  `update('none')` で反映する。
- **ハイドレートが済むまでは、必ずそのチャート自身の名前一覧での位置で描く**（和集合を見ない）。
  サーバでは登録が走らないので、サーバが出す HTML は必ずこの色である。先にハイドレートした
  別のチャートの登録が和集合に入っていても、最初の描画をサーバの HTML と一致させる。
  React は属性の食い違いを直さないので、食い違うと凡例の点だけがサーバの色のまま残り、
  線の色とずれる。
- ハイドレートのあとは和集合での位置に切り替える。和集合にまだ無い名前（登録が反映される前）
  には、そのチャート自身の名前一覧での位置を使う。
  全チャートが同じ名前を持つ通常の場合は、どの段階でも同じ色になり、切り替えで色は変わらない。
- 並べ替えはコードポイント順なので、大文字で始まる名前は小文字で始まる名前より前に来る。
- コンテナが 10 個以下なら色は衝突しない。11 個目からは同じ色が巡回する。
- ⚠ コンテナが増減してアルファベット順の位置が変わると、既存のコンテナの色もずれる。
  これは受け入れている。

## テーマ

**light のみ**である。`globals.css` で daisyUI のテーマを `light` に固定し、
`<html data-theme="light">` を指定している。Chart.js がダークテーマを持たないためである。

## gap / 検討中

- `next.config.ts` の `output: 'standalone'` は、Vercel へ配置する現在の構成では使っていない。
  残す理由があるかは要確認。
- `package.json` の `lint` スクリプト（`next lint`）は、現行の Next.js で動くか要確認。
