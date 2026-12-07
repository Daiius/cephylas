import { clsx } from 'clsx';
import { cacheLife, cacheTag } from 'next/cache';
import { Chart, type AppDataset } from '@/components/Chart';

import { hostColor, type HostResource } from '@/lib/colors';
import { fetchHostUsages, toPoints, type UsageSeries } from '@/lib/fetchers';

export const HostPressureChart = async ({
  className,
}: {
  className?: string;
}) => {
  'use cache';
  cacheLife({ revalidate: 10, expire: 60, stale: 10 });
  cacheTag('chart:host-pressure');

  // cpu / memory / io の some と full を 1 リクエストで取る
  const response = await fetchHostUsages('pressure');
  // 古い core はこの API を持たない (404)。ほかのチャートには影響させない
  if (!response.ok) return (<div>ホストの pressure を取得できませんでした</div>);
  const p = response.data;

  // 資源ごとに 1 色。some が実線、full が破線。
  // cpu の full は描かない: ホスト全体 (root cgroup) の cpu full は、カーネル 5.13 以降は
  // 常に 0 で、線を足しても読み取りの邪魔になるだけである (API は cpuFull も返す)。
  const pairs: [HostResource, UsageSeries, UsageSeries | null][] = [
    ['cpu', p.cpuSome, null],
    ['memory', p.memorySome, p.memoryFull],
    ['io', p.ioSome, p.ioFull],
  ];
  // ホスト全体の系列は containerName を持たない (フィルタの対象外。色は固定)
  const datasets: AppDataset[] = pairs.flatMap(([resource, some, full]) => [
    {
      label: `${resource} some`,
      data: toPoints(some),
      borderDash: [1, 0],
      ...hostColor(resource),
    },
    ...(full
      ? [{
          label: `${resource} full`,
          data: toPoints(full),
          borderDash: [5, 5],
          ...hostColor(resource),
        }]
      : []),
  ]);

  return (
    <Chart
      className={clsx(className)}
      chartId='chartjs-host-pressure'
      datasets={datasets}
      title='Host pressure (%) — solid: some, dashed: full'
      yLabel='%'
    />
  );
};
