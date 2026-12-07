// チャート 1 枚分の仮の枠。チャート本体の高さ (Chart.tsx: SP 280px / それ以上 420px) に、
// タイトルと凡例のおおよその高さ (80px) を足した固定値にする。
export const ChartSkeleton = () => (
  <div className='w-full h-[360px] sm:h-[500px] rounded-box bg-base-200 skeleton' />
);
