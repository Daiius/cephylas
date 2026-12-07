import { clsx } from 'clsx';
import { cacheLife, cacheTag } from 'next/cache';
import { Chart, type AppDataset } from '@/components/Chart';

import { hostColor } from '@/lib/colors';
import { fetchHostUsages, toPoints } from '@/lib/fetchers';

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
  const { memory, swap } = response.data;

  // ホスト全体の系列は containerName を持たない (フィルタの対象外。色は固定)
  const datasets: AppDataset[] = [
    {
      label: 'memory',
      data: toPoints(memory),
      borderDash: [1, 0],
      ...hostColor('memory'),
    },
    {
      label: 'swap',
      data: toPoints(swap),
      borderDash: [5, 5],
      ...hostColor('swap'),
    },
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
};
