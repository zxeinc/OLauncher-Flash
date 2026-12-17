//! Потокобезопасный прогресс длительных операций.
//!
//! Колбэк вызывается не чаще раза в 100 мс, чтобы не забивать канал UI
//! событиями при скачивании сотен мелких файлов.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub struct ProgressSnapshot {
    pub done: u64,
    pub total: u64,
    pub label: String,
}

pub type ProgressCallback = Arc<dyn Fn(ProgressSnapshot) + Send + Sync>;

#[derive(Clone)]
pub struct Progress {
    inner: Arc<Inner>,
}

struct Inner {
    done: AtomicU64,
    total: AtomicU64,
    label: Mutex<String>,
    callback: ProgressCallback,
    last_emit_ms: AtomicU64,
    cancelled: AtomicBool,
    cancel_tx: tokio::sync::watch::Sender<bool>,
}

impl Progress {
    pub fn new(total: u64, callback: ProgressCallback) -> Self {
        let (cancel_tx, _) = tokio::sync::watch::channel(false);
        let progress = Self {
            inner: Arc::new(Inner {
                done: AtomicU64::new(0),
                total: AtomicU64::new(total),
                label: Mutex::new(String::new()),
                callback,
                last_emit_ms: AtomicU64::new(0),
                cancelled: AtomicBool::new(false),
                cancel_tx,
            }),
        };
        progress.emit(true);
        progress
    }

    /// Прогресс без подписчика — для CLI и тестов.
    pub fn silent() -> Self {
        Self::new(0, Arc::new(|_| {}))
    }

    pub fn set_total(&self, total: u64) {
        self.inner.total.store(total, Ordering::Relaxed);
        self.emit(true);
    }

    /// Начинает новый этап: счётчики сбрасываются.
    pub fn begin(&self, total: u64, label: impl Into<String>) {
        self.inner.done.store(0, Ordering::Relaxed);
        self.inner.total.store(total, Ordering::Relaxed);
        if let Ok(mut current) = self.inner.label.lock() {
            *current = label.into();
        }
        self.emit(true);
    }

    pub fn set_label(&self, label: impl Into<String>) {
        if let Ok(mut current) = self.inner.label.lock() {
            *current = label.into();
        }
        self.emit(true);
    }

    pub fn add(&self, bytes: u64) {
        self.inner.done.fetch_add(bytes, Ordering::Relaxed);
        self.emit(false);
    }

    /// Откатывает часть прогресса (например, при повторной попытке загрузки).
    // fetch_update is renamed to try_update in newer Rust; allow keeps both toolchains building.
    #[allow(deprecated)]
    pub fn sub(&self, bytes: u64) {
        let _ = self
            .inner
            .done
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                Some(current.saturating_sub(bytes))
            });
        self.emit(false);
    }

    pub fn set_done(&self, done: u64) {
        self.inner.done.store(done, Ordering::Relaxed);
        self.emit(true);
    }

    /// Просит текущую операцию остановиться на ближайшей проверке.
    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::Relaxed);
        let _ = self.inner.cancel_tx.send_replace(true);
        self.emit(true);
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::Relaxed)
    }

    /// Ждёт отмены текущей операции; используется в `select!`, чтобы
    /// прервать долгую сетевую проверку сразу по нажатию «Отмена».
    pub async fn cancelled(&self) {
        if self.is_cancelled() {
            return;
        }
        let mut rx = self.inner.cancel_tx.subscribe();
        if *rx.borrow() {
            return;
        }
        let _ = rx.changed().await;
    }

    pub fn done(&self) -> u64 {
        self.inner.done.load(Ordering::Relaxed)
    }

    pub fn total(&self) -> u64 {
        self.inner.total.load(Ordering::Relaxed)
    }

    /// Завершает этап: счётчик становится равным общему объёму.
    pub fn finish(&self) {
        self.set_done(self.total());
    }

    pub fn snapshot(&self) -> ProgressSnapshot {
        ProgressSnapshot {
            done: self.done(),
            total: self.total(),
            label: self
                .inner
                .label
                .lock()
                .map(|value| value.clone())
                .unwrap_or_default(),
        }
    }

    fn emit(&self, force: bool) {
        let now = now_ms();
        if !force {
            let last = self.inner.last_emit_ms.load(Ordering::Relaxed);
            if now.saturating_sub(last) < 100 {
                return;
            }
        }
        self.inner.last_emit_ms.store(now, Ordering::Relaxed);
        let label = self
            .inner
            .label
            .lock()
            .map(|value| value.clone())
            .unwrap_or_default();
        (self.inner.callback)(ProgressSnapshot {
            done: self.done(),
            total: self.total(),
            label,
        });
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_can_roll_back_retry_bytes() {
        let progress = Progress::silent();
        progress.begin(100, "test");
        progress.add(60);
        progress.sub(20);
        assert_eq!(progress.done(), 40);
    }

    #[test]
    fn progress_never_underflows() {
        let progress = Progress::silent();
        progress.begin(100, "test");
        progress.sub(50);
        assert_eq!(progress.done(), 0);
    }

    #[test]
    fn cancel_sticks_for_the_whole_job() {
        let progress = Progress::silent();
        progress.begin(100, "test");
        assert!(!progress.is_cancelled());
        progress.cancel();
        assert!(progress.is_cancelled());
        progress.begin(100, "next stage");
        assert!(progress.is_cancelled());
    }

    #[tokio::test]
    async fn cancel_wakes_awaiter_immediately() {
        let progress = Progress::silent();
        let waiter = progress.clone();
        let task = tokio::spawn(async move {
            waiter.cancelled().await;
        });
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        progress.cancel();
        tokio::time::timeout(std::time::Duration::from_millis(500), task)
            .await
            .expect("cancelled() не проснулся")
            .unwrap();
    }

    #[tokio::test]
    async fn canceled_returns_immediately() {
        let progress = Progress::silent();
        progress.cancel();
        tokio::time::timeout(std::time::Duration::from_millis(100), progress.cancelled())
            .await
            .expect("уже отменённый Progress должен завершаться сразу");
    }
}
