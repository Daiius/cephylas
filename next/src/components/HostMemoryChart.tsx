import { clsx } from 'clsx';
import { cacheLife, cacheTag } from 'next/cache';
import { Chart, type AppDataset } from '@/components/Chart';

import { hostColor, memoryBreakdownColor } from '@/lib/colors';
import { fetchHostUsages, toPoints, type UsageSeries } from '@/lib/fetchers';

const hasValue = (series: UsageSeries | undefined): series is UsageSeries =>
  series?.v.some((v) => v !== null) ?? false;

export const HostMemoryChart = async ({
  className,
}: {
  className?: string;
}) => {
  'use cache';
  cacheLife({ revalidate: 10, expire: 60, stale: 10 });
  cacheTag('chart:host-memory');

  // メモリと swap の使用率を 1 リクエストで取る
  const response = await fetchHostUsages('memory');
  // 古い core はこの API を持たない (404)。ほかのチャートには影響させない
  if (!response.ok) return (<div>ホストのメモリ使用率を取得できませんでした</div>);
  const { memory, swap, used, shared, cache, free } = response.data;

  const swapDataset: AppDataset = {
    label: 'swap',
    data: toPoints(swap),
    borderDash: [5, 5],
    // 内訳の面とは別に積む (積み上げに加えない)
    stack: 'swap',
    fill: false,
    ...hostColor('swap'),
  };

  // 内訳を返さない古い core、または内訳を読めないホストでは、使用率の折れ線で描く
  if (!(hasValue(used) && shared && cache && free)) {
    const datasets: AppDataset[] = [
      {
        label: 'memory',
        data: toPoints(memory),
        borderDash: [1, 0],
        ...hostColor('memory'),
      },
      swapDataset,
    ];
    return (
      <Chart
        className={clsx(className)}
        chartId='chartjs-host-memory'
        datasets={datasets}
        title='Host memory usage (%) — solid: memory, dashed: swap'
        yLabel='%'
      />
    );
  }

  // 内訳を下から積み上げる (和は 100%)。core は 4 系列を同じ時刻の点で返す。
  // ホスト全体の系列は containerName を持たない (フィルタの対象外。色は固定)
  const parts = [
    ['used', used],
    ['shared', shared],
    ['cache', cache],
    ['free', free],
  ] as const;
  const datasets: AppDataset[] = [
    ...parts.map(([part, series]): AppDataset => ({
      label: part === 'cache' ? 'buff/cache' : part,
      data: toPoints(series),
      stack: 'memory',
      // 1 つ下の面との間を塗る (最初の面は 0 から)
      fill: 'stack',
      borderWidth: 1,
      ...memoryBreakdownColor(part),
    })),
    swapDataset,
  ];

  // core を内訳を足した版に上げた直後は、窓に内訳の無い (足す前の) 点が残る (最長 24 時間)。
  // その区間は積み上げが描けないので、内訳の無い点についてだけ memory の値を折れ線で描く。
  // core は memory と内訳を同じ時刻の点で返すので、添字で対応が取れる。
  // 内訳の無い点が無ければ、この線は足さない (凡例にも出ない)
  const memoryWithoutBreakdown = toPoints(memory).map((point, i) => ({
    x: point.x,
    y: used.v[i] === null ? point.y : null,
  }));
  if (memoryWithoutBreakdown.some((point) => point.y !== null)) {
    datasets.push({
      label: 'memory (before breakdown)',
      data: memoryWithoutBreakdown,
      borderDash: [1, 0],
      // 積み上げに加えない
      stack: 'memory-without-breakdown',
      fill: false,
      ...hostColor('memory'),
    });
  }

  return (
    <Chart
      className={clsx(className)}
      chartId='chartjs-host-memory'
      datasets={datasets}
      title='Host memory usage (%) — stacked: used / shared / buff/cache / free, dashed: swap'
      yLabel='%'
      stacked
      // 内訳の和は 100%、swap も 100% を超えない
      yMax={100}
    />
  );
};
