//! 后台状态写入：`state.json` 的序列化与磁盘 I/O 不占用 Engine 锁。
//!
//! # 为什么需要它
//!
//! 调度线程每 250ms 可能更新一次监督状态，运行时事件、配置重载、托盘提示也会
//! 触发保存。若这些保存都在 Engine 锁内做 `sync_all + rename`，慢盘或杀软扫描
//! 会同时阻塞取消、快照读取、下一轮调度——2026-11-25 审查的 R01。
//!
//! 本模块把写盘交给一个专用线程：
//!
//! - [`StateWriter::queue`]：只把快照放进队列立即返回（fire-and-forget）；
//! - [`StateWriter::save_blocking`]：需要“落盘成功后才派发”的路径（任务运行
//!   提交）等一次确认；
//! - 同一路径的待写快照会合并：只保留最新一份，避免 250ms tick 堆积；
//! - 阻塞请求不合并、严格按入队顺序执行，保证读到的总是最后一次提交；
//! - [`StateWriter::flush`] 等待队列排空（退出前调用）。
//!
//! 写盘失败不 panic：fire-and-forget 只记日志；阻塞请求把错误返回给调用方。
//! 单写者假设不变：线程是唯一的写者，调用方按入队顺序表达先后。

use std::collections::VecDeque;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::model::PersistedState;
use super::store::{SaveOutcome, StateStore};

/// 空闲时等待新请求的上限；只为让退出时能及时 join。
const IDLE_POLL: Duration = Duration::from_millis(500);

/// 一次写盘请求。
struct Request {
    store: StateStore,
    state: PersistedState,
    /// 需要确认的请求携带回执通道。
    ack: Option<Sender<Result<SaveOutcome, String>>>,
}

/// 共享队列。
#[derive(Default)]
struct Queue {
    items: VecDeque<Request>,
    /// 写线程已取走一份、正在落盘；`flush` 必须等它结束。
    busy: bool,
    stopping: bool,
}

/// 后台写线程句柄。
pub struct StateWriter {
    inner: Arc<(Mutex<Queue>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl StateWriter {
    /// 启动写线程；线程创建失败时退化为同步写（`queue`/`save_blocking` 仍可用）。
    pub fn spawn() -> Self {
        let inner = Arc::new((Mutex::new(Queue::default()), Condvar::new()));
        let worker = Arc::clone(&inner);
        let handle = thread::Builder::new()
            .name("rook-state-writer".to_owned())
            .spawn(move || run(&worker))
            .ok();
        Self { inner, handle }
    }

    /// 排队一次快照；不等待结果。
    ///
    /// 同一路径已有一个待写的异步快照时替换它（保留最新状态），避免 tick 堆积。
    pub fn queue(&self, store: StateStore, state: PersistedState) {
        if self.handle.is_none() {
            // 线程没起来（极少见）：直接在调用线程写，保持“至少尝试保存”的语义。
            let _ = self.save_now(store, state);
            return;
        }
        let mut queue = self.lock();
        if let Some(index) = queue
            .items
            .iter()
            .position(|item| item.ack.is_none() && item.store.path() == store.path())
        {
            queue.items[index] = Request {
                store,
                state,
                ack: None,
            };
        } else {
            queue.items.push_back(Request {
                store,
                state,
                ack: None,
            });
        }
        drop(queue);
        self.inner.1.notify_one();
    }

    /// 排队并等待写盘结果（用于“先记录再派发”的任务运行提交）。
    pub fn save_blocking(
        &self,
        store: StateStore,
        state: PersistedState,
    ) -> Result<SaveOutcome, String> {
        if self.handle.is_none() {
            return self.save_now(store, state);
        }
        let (tx, rx) = mpsc::channel();
        {
            let mut queue = self.lock();
            queue.items.push_back(Request {
                store,
                state,
                ack: Some(tx),
            });
        }
        self.inner.1.notify_one();
        rx.recv()
            .map_err(|_| "状态写入线程已退出，无法确认落盘".to_owned())?
    }

    /// 等待队列排空（最多等 `timeout`）；返回是否已排空。
    pub fn flush(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            {
                let queue = self.lock();
                if queue.items.is_empty() && !queue.busy {
                    return true;
                }
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn save_now(&self, store: StateStore, state: PersistedState) -> Result<SaveOutcome, String> {
        let result = store.save(&state);
        if let Err(error) = &result {
            tracing::warn!(%error, "保存 state.json 失败（不影响任务运行）");
        }
        result.map_err(|error| error.to_string())
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.inner
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Drop for StateWriter {
    fn drop(&mut self) {
        {
            let mut queue = self.lock();
            queue.stopping = true;
        }
        self.inner.1.notify_all();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// 写线程主循环：按入队顺序执行，异步请求失败只记日志。
fn run(inner: &Arc<(Mutex<Queue>, Condvar)>) {
    loop {
        let request = {
            let mut queue = inner
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            while queue.items.is_empty() && !queue.stopping {
                let (next, _) = inner
                    .1
                    .wait_timeout(queue, IDLE_POLL)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                queue = next;
            }
            if queue.items.is_empty() && queue.stopping {
                return;
            }
            let Some(request) = queue.items.pop_front() else {
                continue;
            };
            queue.busy = true;
            request
        };

        let result = request.store.save(&request.state);
        {
            let mut queue = inner
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            queue.busy = false;
        }
        match &request.ack {
            None => {
                if let Err(error) = &result {
                    tracing::warn!(%error, "保存 state.json 失败（不影响任务运行）");
                }
            }
            Some(ack) => {
                let message = result.as_ref().err().map(std::string::ToString::to_string);
                let _ = ack.send(match message {
                    Some(message) => Err(message),
                    None => Ok(result.expect("已排除错误分支")),
                });
            }
        }
    }
}

/// 供测试判断写线程是否还有未完成的请求。
pub fn queue_len(writer: &StateWriter) -> usize {
    writer.lock().items.len()
}
