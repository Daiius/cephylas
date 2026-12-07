import { clsx } from 'clsx';
import { cacheLife, cacheTag } from 'next/cache';
import { Chart, type AppDataset } from '@/components/Chart';

import {
  fetchUsages,
  sortedContainerNames,
  toPoints,
} from '@/lib/fetchers';

export const MemoryPressureChart = async ({
  className,
}: {
  className?: string;
}) => {
  'use cache';
  cacheLife({ revalidate: 10, expire: 60, stale: 10 });
  cacheTag('chart:memory-pressure');

  // 全コンテナ分の some と full を 1 リクエストで取る
  const response = await fetchUsages('memory-pressure');
  // 古い core はこの API を持たない (404)。ほかのチャートには影響させない
  if (!response.ok) return (<div>メモリの pressure を取得できませんでした</div>);
  const usages = response.data;

  // 色はここでは付けない (クライアント側で、画面全体の名前の一覧から決める)
  const datasets: AppDataset[] = [];
  for (const containerName of sortedContainerNames(usages)) {
    const { some, full } = usages[containerName];

    datasets.push({
      containerName,
      label: `${containerName} some`,
      data: toPoints(some),
      borderDash: [1, 0],
    });
    datasets.push({
      containerName,
      label: `${containerName} full`,
      data: toPoints(full),
      borderDash: [5, 5],
    });
  }

  return (
    <Chart
      className={clsx(className)}
      chartId='chartjs-memory-pressure'
      datasets={datasets}
      title='Memory pressure (%) — solid: some, dashed: full'
      yLabel='%'
    />
  );
};
