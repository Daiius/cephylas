import { Suspense } from 'react';

import { HostCpuChart } from '@/components/HostCpuChart';
import { HostMemoryChart } from '@/components/HostMemoryChart';
import { HostPressureChart } from '@/components/HostPressureChart';
import { CpuChart } from '@/components/CpuChart';
import { MemoryChart } from '@/components/MemoryChart';
import { MemoryPressureChart } from '@/components/MemoryPressureChart';
import { IoChart } from '@/components/IoChart';
import { NetChart } from '@/components/NetChart';
import { ChartSkeleton } from '@/components/ChartSkeleton';
import { Header } from '@/components/Header';
import { FilterProvider } from '@/components/FilterContext';
import { ContainerColorProvider } from '@/components/ContainerColorContext';
import { TimeRangeProvider } from '@/components/TimeRangeContext';

const SectionTitle = ({ children }: { children: string }) => (
  <h2 className='text-base font-bold px-2 pt-4'>{children}</h2>
);

export default function Home() {
  return (
    <FilterProvider>
      <ContainerColorProvider>
      <TimeRangeProvider>
        <Header />
        <main className='px-4 pb-4'>
          {/* 先にホスト全体を見て、そのあとコンテナごとの内訳を見る */}
          <section>
            <SectionTitle>Host</SectionTitle>
            <Suspense fallback={<ChartSkeleton />}>
              <HostCpuChart />
            </Suspense>
            <Suspense fallback={<ChartSkeleton />}>
              <HostMemoryChart />
            </Suspense>
            <Suspense fallback={<ChartSkeleton />}>
              <HostPressureChart />
            </Suspense>
          </section>
          <section>
            <SectionTitle>Containers</SectionTitle>
            <Suspense fallback={<ChartSkeleton />}>
              <CpuChart />
            </Suspense>
            <Suspense fallback={<ChartSkeleton />}>
              <MemoryChart />
            </Suspense>
            <Suspense fallback={<ChartSkeleton />}>
              <MemoryPressureChart />
            </Suspense>
            <Suspense fallback={<ChartSkeleton />}>
              <IoChart />
            </Suspense>
            <Suspense fallback={<ChartSkeleton />}>
              <NetChart />
            </Suspense>
          </section>
        </main>
      </TimeRangeProvider>
      </ContainerColorProvider>
    </FilterProvider>
  );
}
