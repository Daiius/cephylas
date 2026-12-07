import { clsx } from 'clsx';
import { cacheLife, cacheTag } from 'next/cache';
import { Chart, type AppDataset } from '@/components/Chart';

import { hostColor } from '@/lib/colors';
import { fetchHostUsages, toPoints } from '@/lib/fetchers';

export const HostCpuChart = async ({
  className,
}: {
  className?: string;
}) => {
  'use cache';
  cacheLife({ revalidate: 10, expire: 60, stale: 10 });
  cacheTag('chart:host-cpu');

  const response = await fetchHostUsages('cpu');
  // 古い core はこの API を持たない (404)。ほかのチャートには影響させない
  if (!response.ok) return (<div>ホストの CPU 使用率を取得できませんでした</div>);

  // ホスト全体の系列は containerName を持たない (フィルタの対象外。色は固定)
  const datasets: AppDataset[] = [
    {
      label: 'cpu',
      data: toPoints(response.data.percentage),
      ...hostColor('cpu'),
    },
  ];

  return (
    <Chart
      className={clsx(className)}
      chartId='chartjs-host-cpu'
      datasets={datasets}
      title='Host CPU usage (%)'
      yLabel='%'
    />
  );
};
