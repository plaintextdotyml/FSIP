//! Small connection pool for blocking database clients (Postgres, Redis).
//!
//! The storage traits are synchronous and are called from asynchronous handlers.
//! Blocking clients that start their own runtime internally
//! (`postgres`) must not run there directly. The pool therefore holds one thread
//! per connection; callers submit a task and wait at most
//! [`PoolConfig::timeout`] for the answer.
//!
//! * Connections are created on first use and anew after an error.
//! * If the pool does not answer in time, that is an error (`StoreError`), which
//!   callers treat as a rejection (fail closed).

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{StoreError, StoreResult};

/// Builds connections.
pub trait Connector: Send + Sync + 'static {
    /// Connection.
    type Conn: Send + 'static;
    /// New connection.
    fn connect(&self) -> StoreResult<Self::Conn>;
}

/// Pool settings.
#[derive(Debug, Clone, Copy)]
pub struct PoolConfig {
    /// Number of connections (= threads), at least 1.
    pub size: usize,
    /// Maximum wait per call.
    pub timeout: Duration,
}

impl Default for PoolConfig {
    fn default() -> Self {
        Self {
            size: 8,
            timeout: Duration::from_secs(5),
        }
    }
}

type Job<C> = Box<dyn FnOnce(&mut Option<C>) + Send>;

/// Pool of threads with one connection each.
pub struct BlockingPool<K: Connector> {
    tx: Mutex<mpsc::Sender<Job<K::Conn>>>,
    connector: Arc<K>,
    timeout: Duration,
}

impl<K: Connector> std::fmt::Debug for BlockingPool<K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlockingPool")
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl<K: Connector> BlockingPool<K> {
    /// Starts the threads (connections are created only when needed).
    pub fn new(connector: K, cfg: PoolConfig) -> StoreResult<Self> {
        let (tx, rx) = mpsc::channel::<Job<K::Conn>>();
        let rx = Arc::new(Mutex::new(rx));
        for i in 0..cfg.size.max(1) {
            let rx = rx.clone();
            std::thread::Builder::new()
                .name(format!("fsip-db-{i}"))
                .spawn(move || worker(&rx))
                .map_err(|e| StoreError::Backend(format!("Thread: {e}")))?;
        }
        Ok(Self {
            tx: Mutex::new(tx),
            connector: Arc::new(connector),
            timeout: cfg.timeout,
        })
    }

    /// Runs `f` with a connection. If `f` returns a backend error,
    /// the connection is discarded and rebuilt next time.
    pub fn run<R, F>(&self, f: F) -> StoreResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&mut K::Conn) -> StoreResult<R> + Send + 'static,
    {
        let (reply_tx, reply_rx) = mpsc::sync_channel::<StoreResult<R>>(1);
        let connector = self.connector.clone();
        let job: Job<K::Conn> = Box::new(move |slot: &mut Option<K::Conn>| {
            let out = (|| {
                if slot.is_none() {
                    *slot = Some(connector.connect()?);
                }
                match slot.as_mut() {
                    Some(conn) => f(conn),
                    None => Err(StoreError::Backend("no connection".into())),
                }
            })();
            if matches!(out, Err(StoreError::Backend(_))) {
                *slot = None;
            }
            // If nobody is waiting anymore (timeout), that is not an error.
            let _ = reply_tx.send(out);
        });
        self.tx
            .lock()
            .map_err(|_| StoreError::Backend("pool lock poisoned".into()))?
            .send(job)
            .map_err(|_| StoreError::Backend("pool stopped".into()))?;
        match reply_rx.recv_timeout(self.timeout) {
            Ok(r) => r,
            Err(_) => Err(StoreError::Backend(format!(
                "no answer from the database within {} ms",
                self.timeout.as_millis()
            ))),
        }
    }
}

fn worker<C>(rx: &Mutex<mpsc::Receiver<Job<C>>>) {
    let mut slot: Option<C> = None;
    loop {
        let job = match rx.lock() {
            Ok(r) => r.recv(),
            Err(_) => return,
        };
        match job {
            Ok(job) => job(&mut slot),
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    struct Counter(Arc<AtomicUsize>);

    impl Connector for Counter {
        type Conn = u32;
        fn connect(&self) -> StoreResult<u32> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(0)
        }
    }

    #[test]
    fn reconnects_after_error_and_has_timeout() {
        let n = Arc::new(AtomicUsize::new(0));
        let pool = BlockingPool::new(
            Counter(n.clone()),
            PoolConfig {
                size: 1,
                timeout: Duration::from_millis(200),
            },
        )
        .unwrap();
        assert_eq!(
            pool.run(|c| {
                *c += 1;
                Ok(*c)
            })
            .unwrap(),
            1
        );
        assert_eq!(pool.run(|c| Ok(*c)).unwrap(), 1);
        assert_eq!(n.load(Ordering::SeqCst), 1);
        assert!(
            pool.run(|_| Err::<(), _>(StoreError::Backend("weg".into())))
                .is_err()
        );
        assert_eq!(pool.run(|c| Ok(*c)).unwrap(), 0, "new connection");
        assert_eq!(n.load(Ordering::SeqCst), 2);
        let slow = pool.run(|_| {
            std::thread::sleep(Duration::from_millis(500));
            Ok(())
        });
        assert!(slow.is_err(), "timeout applies");
    }
}
