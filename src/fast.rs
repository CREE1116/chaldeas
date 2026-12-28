//! A hash map with a cheap hash: keys are ids from trusted data, and nothing depends on the order.
use std::hash::{BuildHasherDefault, Hasher};

pub type HashMap<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<Mix>>;

#[derive(Default)]
pub struct Mix(u64);

impl Hasher for Mix {
    fn write(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(8) {
            let mut w = [0; 8];
            w[..c.len()].copy_from_slice(c);
            self.write_u64(u64::from_le_bytes(w));
        }
    }
    fn write_u64(&mut self, x: u64) {
        let m = ((self.0 ^ x) as u128).wrapping_mul(0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c835);
        self.0 = m as u64 ^ (m >> 64) as u64;
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

// ---------------------------------------------------------------- memory

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

const CLASSES: usize = 64;
/// Bytes between two sizes, and the alignment of every kept block.
const STEP: usize = 16;
const KEPT: usize = 512;

/// Each thread keeps freed small blocks for itself: a battle allocates many, and with the system's
/// allocator the threads of a batch wait for each other. A thread that ends leaves its blocks behind,
/// so the batch threads live on (see `on_threads`).
pub struct Reuse;

thread_local! {
    /// (first free block, number of blocks) per size; a free block holds the address of the next.
    static FREE: [Cell<(*mut u8, usize)>; CLASSES] = const { [const { Cell::new((std::ptr::null_mut(), 0)) }; CLASSES] };
}

fn class(l: &Layout) -> Option<usize> {
    (l.align() <= STEP && l.size() > 0 && l.size() <= CLASSES * STEP).then(|| (l.size() - 1) / STEP)
}
fn whole(class: usize) -> Layout {
    unsafe { Layout::from_size_align_unchecked((class + 1) * STEP, STEP) }
}

unsafe impl GlobalAlloc for Reuse {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let Some(c) = class(&l) else { return System.alloc(l) };
        FREE.with(|f| {
            let (p, n) = f[c].get();
            if p.is_null() {
                return System.alloc(whole(c));
            }
            f[c].set((*(p as *mut *mut u8), n - 1));
            p
        })
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let Some(c) = class(&l) else { return System.dealloc(p, l) };
        FREE.with(|f| {
            let (next, n) = f[c].get();
            if n >= KEPT {
                return System.dealloc(p, whole(c));
            }
            *(p as *mut *mut u8) = next;
            f[c].set((p, n + 1));
        })
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        let new = Layout::from_size_align_unchecked(size, l.align());
        match (class(&l), class(&new)) {
            (None, None) => return System.realloc(p, l, size),
            (a, b) if a == b => return p,
            _ => {}
        }
        let q = self.alloc(new);
        if !q.is_null() {
            std::ptr::copy_nonoverlapping(p, q, l.size().min(size));
            self.dealloc(p, l);
        }
        q
    }
}

// ---------------------------------------------------------------- threads

struct Job {
    work: *const (dyn Fn() + Sync),
    done: std::sync::mpsc::Sender<()>,
}
unsafe impl Send for Job {}

/// Run `work` on this and `n - 1` more threads at once, and wait for all. `work` must not panic.
pub fn on_threads(n: usize, work: &(dyn Fn() + Sync)) {
    use std::sync::{mpsc, Mutex};
    static POOL: Mutex<(u32, Vec<mpsc::Sender<Job>>)> = Mutex::new((0, vec![]));
    let mut pool = POOL.lock().unwrap();
    if pool.0 != std::process::id() {
        // Threads do not survive a fork.
        *pool = (std::process::id(), vec![]);
    }
    while pool.1.len() + 1 < n {
        let (to, jobs) = mpsc::channel::<Job>();
        std::thread::spawn(move || {
            for j in jobs {
                unsafe { (*j.work)() };
                let _ = j.done.send(());
            }
        });
        pool.1.push(to);
    }
    let (done, wait) = mpsc::channel();
    // The threads are waited for below, so they do not outlive `work`.
    let work_ptr: *const (dyn Fn() + Sync) = unsafe { std::mem::transmute(work as *const (dyn Fn() + Sync)) };
    for t in &pool.1[..n - 1] {
        t.send(Job { work: work_ptr, done: done.clone() }).unwrap();
    }
    work();
    for _ in 1..n {
        wait.recv().unwrap();
    }
}

#[test]
fn blocks_keep_their_content() {
    on_threads(4, &|| {
        let mut l: Vec<Vec<usize>> = vec![];
        for i in 0..20_000usize {
            l.push((0..i % 200).collect());
            if i % 3 == 0 {
                l.swap_remove(i * 7 % l.len());
            }
            if l.len() > 500 {
                assert!(l.drain(..).all(|v| v.iter().enumerate().all(|(a, b)| a == *b)));
            }
        }
    });
}
