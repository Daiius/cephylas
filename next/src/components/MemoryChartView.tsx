'use client'

import { useState } from 'react';

import { Chart, type AppDataset } from '@/components/Chart';

type Mode = 'ram' | 'withSwap';

const MODES: { mode: Mode; label: string }[] = [
  { mode: 'ram', label: 'RAM' },
  { mode: 'withSwap', label: 'RAM+swap' },
];

/**
 * メモリ使用率のチャート。swap を含まない値と swap 込みの値を切り替えて描く。
 * 両方の系列はサーバから一度に受け取っているので、切り替えで取り直さない。
 * 選んだ表示は保存しない (リロードで RAM に戻る。フィルタと同じ扱い)。
 * withSwap が null (swap 込みの値が 1 つも無い。MemoryChart.tsx が判定する) なら、切り替えを出さない。
 */
export const MemoryChartView = ({
  ram,
  withSwap,
  className,
}: {
  ram: AppDataset[];
  withSwap: AppDataset[] | null;
  className?: string;
}) => {
  const [selected, setMode] = useState<Mode>('ram');
  const mode: Mode = withSwap ? selected : 'ram';

  const toggle = (
    <div
      role='radiogroup'
      aria-label='Memory usage の表示'
      className='inline-flex overflow-hidden rounded border border-gray-300 text-xs'
    >
      {MODES.map(({ mode: m, label }) => (
        <button
          key={m}
          type='button'
          role='radio'
          aria-checked={mode === m}
          onClick={() => setMode(m)}
          className={
            mode === m
              ? 'bg-gray-700 px-2 py-0.5 text-white'
              : 'bg-white px-2 py-0.5 text-gray-700 hover:bg-gray-100'
          }
        >
          {label}
        </button>
      ))}
    </div>
  );

  return (
    <Chart
      className={className}
      chartId='chartjs-memory-usage'
      datasets={mode === 'withSwap' && withSwap ? withSwap : ram}
      title={mode === 'ram' ? 'Memory usage (%)' : 'Memory usage incl. swap (%)'}
      yLabel='%'
      titleAddon={withSwap ? toggle : undefined}
    />
  );
};
