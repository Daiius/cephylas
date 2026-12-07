'use client'

import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useId,
  useMemo,
  useState,
  type ReactNode,
} from 'react';

/** 時刻の範囲。エポックからのミリ秒 */
export type TimeRange = { min: number; max: number };

type TimeRangeContextValue = {
  /** 画面全体 (登録された全チャート) での範囲。まだ 1 つも無ければ null */
  union: TimeRange | null;
  register: (id: string, range: TimeRange | null) => void;
  unregister: (id: string) => void;
};

const TimeRangeContext = createContext<TimeRangeContextValue | null>(null);

/**
 * 全チャートの横軸 (時刻) を、画面全体で 1 つの範囲に揃える。
 *
 * チャートごとにデータの範囲が違う (ホストとコンテナで記録を始めた時刻が違う、
 * 別々にキャッシュされた応答を描く) と、同じ時刻が画面の違う位置に来て見比べにくい。
 * 各チャートに自分のデータの範囲を登録させ、その最小〜最大を全チャートに配る。
 * 横軸はエポックからのミリ秒なので、日付をまたぐ範囲もそのまま扱える。
 */
export const TimeRangeProvider = ({ children }: { children: ReactNode }) => {
  const [registered, setRegistered] = useState<ReadonlyMap<string, TimeRange>>(
    () => new Map(),
  );

  const register = useCallback((id: string, range: TimeRange | null) => {
    setRegistered((prev) => {
      const current = prev.get(id);
      if (range === null) {
        if (!current) return prev;
        const next = new Map(prev);
        next.delete(id);
        return next;
      }
      if (current && current.min === range.min && current.max === range.max) {
        return prev;
      }
      return new Map(prev).set(id, range);
    });
  }, []);

  const unregister = useCallback((id: string) => register(id, null), [register]);

  const union = useMemo(() => {
    const ranges = [...registered.values()];
    if (ranges.length === 0) return null;
    return {
      min: Math.min(...ranges.map((r) => r.min)),
      max: Math.max(...ranges.map((r) => r.max)),
    };
  }, [registered]);

  const value = useMemo(
    () => ({ union, register, unregister }),
    [union, register, unregister],
  );

  return (
    <TimeRangeContext.Provider value={value}>
      {children}
    </TimeRangeContext.Provider>
  );
};

/**
 * このチャートのデータの時刻の範囲を登録し、画面全体の範囲を返す。
 * 範囲が無い (点が 1 つも無い) チャートは登録しない。
 */
export const useSharedTimeRange = (own: TimeRange | null): TimeRange | null => {
  const ctx = useContext(TimeRangeContext);
  if (!ctx) {
    throw new Error('useSharedTimeRange must be used inside TimeRangeProvider');
  }
  const { union, register, unregister } = ctx;
  const id = useId();
  const min = own?.min;
  const max = own?.max;

  useEffect(() => {
    register(
      id,
      min !== undefined && max !== undefined ? { min, max } : null,
    );
  }, [id, min, max, register]);
  useEffect(() => () => unregister(id), [id, unregister]);

  return union;
};
