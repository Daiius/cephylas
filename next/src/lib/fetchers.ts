import z from 'zod';

import { coreFetch } from '@/lib/core-fetch';
import { sortContainerNames } from '@/lib/colors';

// dev (host): localhost フォールバック
// prod (Vercel): API_URL を環境変数で `https://<api-domain>/cephylas` に設定
const API_URL = process.env.API_URL ?? 'http://localhost:7878';

// 'use cache' で返すため、Error インスタンスではなく serializable な形にする。
export type FetchResult<T> =
  | { ok: true;  data: T; }
  | { ok: false; error: { message: string }; }
  ;

// 1 系列。t はエポックからのミリ秒、v は値 (欠損は null)。t と v は同じ長さ。
// core は系列ごとに独立して間引くので、同じコンテナでも系列ごとに t が違いうる。
const seriesSchema = z
  .object({
    t: z.array(z.number()),
    v: z.array(z.number().nullable()),
  })
  .refine((series) => series.t.length === series.v.length, {
    message: 't and v must have the same length',
  });
export type UsageSeries = z.infer<typeof seriesSchema>;

// GET /usages/{kind} のレスポンス: コンテナ名 → 系列名 → 系列
const usagesSchemas = {
  cpu: z.record(z.string(), z.object({ percentage: seriesSchema })),
  // percentage は swap を含まない使用率、withSwap は swap 込みの使用率。
  // withSwap を返さない古い core でも percentage は描けるように、省略を許す。
  memory: z.record(
    z.string(),
    z.object({ percentage: seriesSchema, withSwap: seriesSchema.optional() }),
  ),
  io: z.record(z.string(), z.object({ read: seriesSchema, write: seriesSchema })),
  net: z.record(z.string(), z.object({ recv: seriesSchema, send: seriesSchema })),
  // メモリの PSI。止まっていた時間の割合 (%)
  'memory-pressure': z.record(
    z.string(),
    z.object({ some: seriesSchema, full: seriesSchema }),
  ),
} as const;

export type UsageKind = keyof typeof usagesSchemas;
export type Usages<K extends UsageKind> = z.infer<(typeof usagesSchemas)[K]>;

// GET /host/usages/{kind} のレスポンス: 系列名 → 系列 (ホスト全体。コンテナ名は無い)
// 値はすべて % である。
const hostUsagesSchemas = {
  cpu: z.object({ percentage: seriesSchema }),
  // memory はメモリの使用率、swap は swap の使用率 (swap が無いホストでは全点 null)
  // used / shared / cache / free はメモリの内訳 (和が 100)。4 系列と memory・swap は同じ時刻の点を持つ。
  // 内訳を返さない古い core もあるので optional にする
  memory: z.object({
    memory: seriesSchema,
    swap: seriesSchema,
    used: seriesSchema.optional(),
    shared: seriesSchema.optional(),
    cache: seriesSchema.optional(),
    free: seriesSchema.optional(),
  }),
  // PSI。止まっていた時間の割合
  pressure: z.object({
    cpuSome: seriesSchema,
    cpuFull: seriesSchema,
    memorySome: seriesSchema,
    memoryFull: seriesSchema,
    ioSome: seriesSchema,
    ioFull: seriesSchema,
  }),
} as const;

export type HostUsageKind = keyof typeof hostUsagesSchemas;
export type HostUsages<K extends HostUsageKind> = z.infer<(typeof hostUsagesSchemas)[K]>;

/**
 * core の path を GET し、parse (zod の schema による検証) を通して返す。例外は投げない。
 *
 * 次の場合は失敗を返す。
 * - 接続そのものの失敗 (fetch が例外を投げる)
 * - 期限切れ (core-fetch.ts)。応答のヘッダを待つ間でも、本文を読む間でも同じ
 * - 2xx 以外のステータス (古い core が持たない path の 404 を含む)
 * - 本文が不正 (JSON として読めない、検証の失敗)
 */
const fetchCore = async <T>(
  path: string,
  parse: (json: unknown) => T,
): Promise<FetchResult<T>> => {
  try {
    // coreFetch が、期限と Cloudflare Access のサービストークン (設定されているとき
    // だけ) を付ける。トークンを付けるときはリダイレクトを追わないので、3xx は
    // 「2xx 以外」として失敗になる。期限切れは例外になり (本文の読み取り中でも同じ)、
    // 下の catch で失敗として返る。
    const response = await coreFetch(`${API_URL}${path}`);
    if (!response.ok) {
      throw new Error(`${path} responded with ${response.status}`);
    }
    const json: unknown = await response.json();
    return { ok: true, data: parse(json) };
  } catch (err) {
    console.error(err);
    return {
      ok: false,
      error: { message: err instanceof Error ? err.message : 'Unknown error' },
    };
  }
};

/**
 * 全コンテナ分の系列を 1 リクエストで取得する。例外は投げない (失敗の条件は fetchCore)。
 * cache は宣言しない (呼び出す chart 側の 'use cache' に含まれる)。
 */
export const fetchUsages = <K extends UsageKind>(
  kind: K,
): Promise<FetchResult<Usages<K>>> =>
  // kind から schema を引いているので、検証を通った値は Usages<K> である
  // (generic な添字アクセスでは TypeScript がこの対応を追えない)。
  fetchCore(`/usages/${kind}`, (json) => usagesSchemas[kind].parse(json) as Usages<K>);

/**
 * ホスト全体の系列を 1 リクエストで取得する。例外は投げない (失敗の条件は fetchCore)。
 * cache は宣言しない (呼び出す chart 側の 'use cache' に含まれる)。
 * この API を持たない古い core では 404 になり、失敗を返す。
 */
export const fetchHostUsages = <K extends HostUsageKind>(
  kind: K,
): Promise<FetchResult<HostUsages<K>>> =>
  fetchCore(
    `/host/usages/${kind}`,
    (json) => hostUsagesSchemas[kind].parse(json) as HostUsages<K>,
  );

/**
 * 応答に含まれるコンテナ名を表示順に並べる (データセットと凡例の並び)。
 * JSON のキーの順序には依存しない。色はここでは決めない
 * (画面全体の名前の一覧からクライアント側で決める。lib/colors.ts)。
 */
export const sortedContainerNames = (usages: Record<string, unknown>): string[] =>
  sortContainerNames(Object.keys(usages));

/** 1 系列を Chart.js の点列にする。x はエポックからのミリ秒。 */
export const toPoints = (
  series: UsageSeries,
): { x: number; y: number | null }[] =>
  series.t.map((t, i) => ({ x: t, y: series.v[i] }));
