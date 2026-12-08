//! Потокобезопасный прогресс длительных операций.
//!
//! Колбэк вызывается не чаще раза в 100 мс, чтобы не забивать канал UI
//! событиями при скачивании сотен мелких файлов.

use std::sync::atomic::{AtomicU64, Ordering};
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
}

impl Progress {
    pub fn new(total: u64, callback: ProgressCallback) -> Self {
        let progress = Self {
            inner: Arc::new(Inner {
                done: AtomicU64::new(0),
                total: AtomicU64::new(total),
                label: Mutex::new(String::new()),
                callback,
                last_emit_ms: AtomicU64::new(0),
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

    pub fn set_done(&self, done: u64) {
        self.inner.done.store(done, Ordering::Relaxed);
        self.emit(true);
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
