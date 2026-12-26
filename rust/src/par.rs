//! Small threading helpers. Results always come back in order.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

/// Expression trees are walked recursively, so threads get a deep stack.
pub const STACK: usize = 256 << 20;

static JOBS: AtomicUsize = AtomicUsize::new(0);

pub fn set_jobs(n: usize) {
    JOBS.store(n, Ordering::Relaxed);
}

fn jobs(n: usize) -> usize {
    let j = match JOBS.load(Ordering::Relaxed) {
        0 => std::thread::available_parallelism().map_or(1, |p| p.get()),
        j => j,
    };
    j.min(n)
}

/// Run `f(state, i)` for every i, each worker with its own state, and pass the
/// results to `sink` in order as they become available.
pub fn ordered<S, T: Send>(
    n: usize,
    init: impl Fn() -> S + Sync,
    f: impl Fn(&mut S, usize) -> T + Sync,
    mut sink: impl FnMut(usize, T),
) {
    let jobs = jobs(n);
    if jobs <= 1 {
        let mut s = init();
        for i in 0..n {
            sink(i, f(&mut s, i));
        }
        return;
    }
    let next = AtomicUsize::new(0);
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|sc| {
        for _ in 0..jobs {
            let (tx, next, init, f) = (tx.clone(), &next, &init, &f);
            let run = move || {
                let mut s = init();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= n || tx.send((i, f(&mut s, i))).is_err() {
                        return;
                    }
                }
            };
            std::thread::Builder::new().stack_size(STACK).spawn_scoped(sc, run).expect("cannot start a thread");
        }
        drop(tx);
        let mut waiting = BTreeMap::new();
        let mut at = 0;
        for (i, t) in rx {
            waiting.insert(i, t);
            while let Some(t) = waiting.remove(&at) {
                sink(at, t);
                at += 1;
            }
        }
    });
}

pub fn map<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let mut out = Vec::with_capacity(n);
    ordered(n, || (), |_, i| f(i), |_, t| out.push(t));
    out
}
