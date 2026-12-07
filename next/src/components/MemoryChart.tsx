import { cacheLife, cacheTag } from 'next/cache';
import { type AppDataset } from '@/components/Chart';
import { MemoryChartView } from '@/components/MemoryChartView';

import {
  fetchUsages,
  sortedContainerNames,
  toPoints,
} from '@/lib/fetchers';

export const MemoryChart = async ({
  className,
}: {
  className?: string;
}) => {
  'use cache';
  cacheLife({ revalidate: 10, expire: 60, stale: 10 });
  cacheTag('chart:memory');

  // 全コンテナ分の、swap を含まない値と swap 込みの値を 1 リクエストで取る
  const response = await fetchUsages('memory');
  if (!response.ok) return (<div>メモリ使用率取得中...</div>);
  const usages = response.data;

  // 色はここでは付けない (クライアント側で、画面全体の名前の一覧から決める)
  const names = sortedContainerNames(usages);
  const ram: AppDataset[] = names.map((containerName) => ({
    containerName,
    label: containerName,
    data: toPoints(usages[containerName].percentage),
  }));
  // swap 込みの値が 1 つも無ければ、切り替えを出さない (選んでも線が描かれないため)。
  // - 古い core: withSwap を返さない
  // - 新しい core で cgroup を読めない (マウントが無いなど): withSwap は全点 null
  const hasWithSwap = names.some((name) =>
    usages[name].withSwap?.v.some((v) => v !== null),
  );
  const withSwap: AppDataset[] | null = hasWithSwap
    ? names.map((containerName) => {
        const series = usages[containerName].withSwap;
        return {
          containerName,
          label: containerName,
          data: series ? toPoints(series) : [],
        };
      })
    : null;

  return (
    <MemoryChartView className={className} ram={ram} withSwap={withSwap} />
  );
};
