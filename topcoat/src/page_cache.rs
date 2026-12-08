//! `/` の HTML を丸ごと 1 つだけ持ち、一定時間（10 秒）使い回す（prd/06-web-topcoat.md §データ取得）。
//!
//! - 中身が新しければ、その複製を返す（中身は `Bytes` なので、参照カウントを増やすだけでコピーしない）。
//! - 古いか無ければ、**ロックを持ったまま**作り直す。同時に来たリクエストは作り直しを待ち、同じものを受け取る。
//!   何本同時に来ても、core への取得と組み立ては 1 回で済む。
//! - 作り直しが失敗（`Err`）したら、何も持たずに失敗を返す。core からの取得の失敗はページの中の
//!   「取得できませんでした」になり、`Err` にはならないので、成功と同じく使い回す
//!   （core が止まっている間、毎回 5 秒の期限まで待たせない）。
//! - 時刻は外から差し替えられる（テストで待たずに寿命を過ぎさせるため）。
//! - ⚠ 中身は全リクエストで共有する。作る処理の中で、リクエストに依存する値（cookie・ヘッダ・クエリ）を読まない。

use std::{
    future::Future,
    sync::Arc,
    time::{Duration, Instant},
};

use tokio::sync::Mutex;

/// 使い回す時間。core の収集間隔と同じ。
pub const PAGE_TTL: Duration = Duration::from_secs(10);

/// いまの時刻を返す関数。
pub type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

pub struct PageCache<T> {
    ttl: Duration,
    clock: Clock,
    /// 作った時刻と、中身。
    slot: Mutex<Option<(Instant, T)>>,
}

impl<T: Clone> PageCache<T> {
    pub fn new(ttl: Duration) -> Self {
        Self::with_clock(ttl, Arc::new(Instant::now))
    }

    pub fn with_clock(ttl: Duration, clock: Clock) -> Self {
        PageCache {
            ttl,
            clock,
            slot: Mutex::new(None),
        }
    }

    /// 新しい中身があればそれを、無ければ `build` で作って返す。
    pub async fn get_or_build<F, Fut, E>(&self, build: F) -> Result<T, E>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, E>>,
    {
        let mut slot = self.slot.lock().await;
        if let Some((built_at, page)) = slot.as_ref()
            && (self.clock)().saturating_duration_since(*built_at) < self.ttl
        {
            return Ok(page.clone());
        }
        let page = build().await?;
        // 寿命は作り終えた時刻から数える
        *slot = Some(((self.clock)(), page.clone()));
        Ok(page)
    }
}

/// テスト用の時計。`advance` で進める。
#[cfg(test)]
pub fn test_clock() -> (Clock, Arc<std::sync::atomic::AtomicU64>) {
    use std::sync::atomic::{AtomicU64, Ordering};
    let base = Instant::now();
    let offset_ms = Arc::new(AtomicU64::new(0));
    let offset = offset_ms.clone();
    let clock: Clock =
        Arc::new(move || base + Duration::from_millis(offset.load(Ordering::SeqCst)));
    (clock, offset_ms)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use bytes::Bytes;

    use super::*;

    fn counting_build(
        count: Arc<AtomicUsize>,
    ) -> impl FnOnce() -> std::pin::Pin<Box<dyn Future<Output = Result<Bytes, ()>> + Send>> {
        move || {
            Box::pin(async move {
                let n = count.fetch_add(1, Ordering::SeqCst) + 1;
                tokio::time::sleep(Duration::from_millis(20)).await;
                Ok(Bytes::from(format!("page {n}")))
            })
        }
    }

    #[tokio::test]
    async fn reuses_within_ttl_and_rebuilds_after() {
        let (clock, offset) = test_clock();
        let cache = PageCache::<Bytes>::with_clock(PAGE_TTL, clock);
        let count = Arc::new(AtomicUsize::new(0));

        assert_eq!(
            cache
                .get_or_build(counting_build(count.clone()))
                .await
                .unwrap(),
            "page 1"
        );
        offset.store(9_999, Ordering::SeqCst);
        assert_eq!(
            cache
                .get_or_build(counting_build(count.clone()))
                .await
                .unwrap(),
            "page 1"
        );
        offset.store(10_000, Ordering::SeqCst);
        assert_eq!(
            cache
                .get_or_build(counting_build(count.clone()))
                .await
                .unwrap(),
            "page 2"
        );
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn concurrent_requests_build_once() {
        let cache = Arc::new(PageCache::<Bytes>::new(PAGE_TTL));
        let count = Arc::new(AtomicUsize::new(0));
        let tasks: Vec<_> = (0..20)
            .map(|_| {
                let cache = cache.clone();
                let build = counting_build(count.clone());
                tokio::spawn(async move { cache.get_or_build(build).await.unwrap() })
            })
            .collect();
        for task in tasks {
            assert_eq!(task.await.unwrap(), "page 1");
        }
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_failed_build_is_not_kept() {
        let cache = PageCache::<Bytes>::new(PAGE_TTL);
        let failed: Result<Bytes, &str> = cache.get_or_build(|| async { Err("boom") }).await;
        assert_eq!(failed, Err("boom"));
        let ok: Result<Bytes, &str> = cache
            .get_or_build(|| async { Ok(Bytes::from_static(b"ok")) })
            .await;
        assert_eq!(ok.unwrap(), "ok");
    }
}
