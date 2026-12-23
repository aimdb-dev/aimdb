//! Bounded lock-free single-writer, single-reader ring. A full ring rejects
//! the new value; the caller counts it.
use futures::task::AtomicWaker;
use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::Arc;
use std::task::{Context, Poll};

#[repr(align(128))]
struct Line<T>(T);

struct Inner<T> {
    tail: Line<AtomicUsize>,
    head: Line<AtomicUsize>,
    waker: Line<AtomicWaker>,
    slots: Box<[UnsafeCell<MaybeUninit<T>>]>,
}
// SAFETY: `Tx` and `Rx` are not `Clone` and take `&mut self`, so a slot is
// written by one thread and then, after the Release/Acquire on `tail`, read by one.
unsafe impl<T: Send> Send for Inner<T> {}
unsafe impl<T: Send> Sync for Inner<T> {}

pub struct Tx<T>(Arc<Inner<T>>, usize);
pub struct Rx<T>(Arc<Inner<T>>);

/// `cap` must be a power of two.
pub fn channel<T>(cap: usize) -> (Tx<T>, Rx<T>) {
    assert!(cap.is_power_of_two());
    let inner = Arc::new(Inner {
        tail: Line(AtomicUsize::new(0)),
        head: Line(AtomicUsize::new(0)),
        waker: Line(AtomicWaker::new()),
        slots: (0..cap)
            .map(|_| UnsafeCell::new(MaybeUninit::uninit()))
            .collect(),
    });
    (Tx(inner.clone(), 0), Rx(inner))
}

impl<T> Tx<T> {
    pub fn try_push(&mut self, value: T) -> Result<(), T> {
        let s = &*self.0;
        let tail = s.tail.0.load(Relaxed);
        if tail.wrapping_sub(self.1) == s.slots.len() {
            self.1 = s.head.0.load(Acquire);
            if tail.wrapping_sub(self.1) == s.slots.len() {
                return Err(value);
            }
        }
        // SAFETY: the slot is free (checked above) and only `Tx` writes it.
        unsafe { (*s.slots[tail & (s.slots.len() - 1)].get()).write(value) };
        s.tail.0.store(tail.wrapping_add(1), Release);
        // Wakes only a parked reader; a busy one has no waker registered.
        s.waker.0.wake();
        Ok(())
    }
}

impl<T> Rx<T> {
    /// Hand up to `max` values to `f`. Pending (waker registered) when empty.
    pub fn poll_drain(
        &mut self,
        cx: &mut Context<'_>,
        max: usize,
        mut f: impl FnMut(T),
    ) -> Poll<usize> {
        let s = &*self.0;
        let head = s.head.0.load(Relaxed);
        let mut n = s.tail.0.load(Acquire).wrapping_sub(head);
        if n == 0 {
            s.waker.0.register(cx.waker());
            n = s.tail.0.load(Acquire).wrapping_sub(head);
            if n == 0 {
                return Poll::Pending;
            }
        }
        let n = n.min(max);
        for i in 0..n {
            // SAFETY: published by `tail`'s Release; `head` hands each slot out once.
            f(unsafe {
                (*s.slots[head.wrapping_add(i) & (s.slots.len() - 1)].get()).assume_init_read()
            });
        }
        s.head.0.store(head.wrapping_add(n), Release);
        Poll::Ready(n)
    }
}

impl<T> Drop for Inner<T> {
    fn drop(&mut self) {
        let (head, tail) = (*self.head.0.get_mut(), *self.tail.0.get_mut());
        for i in 0..tail.wrapping_sub(head) {
            let slot = head.wrapping_add(i) & (self.slots.len() - 1);
            // SAFETY: written and never read; no `Tx` or `Rx` is left.
            unsafe { self.slots[slot].get_mut().assume_init_drop() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_ring_rejects_and_drop_frees_the_rest() {
        let v = Arc::new(());
        let (mut tx, mut rx) = channel(2);
        assert!(tx.try_push(v.clone()).is_ok() && tx.try_push(v.clone()).is_ok());
        assert!(tx.try_push(v.clone()).is_err());
        let mut cx = Context::from_waker(std::task::Waker::noop());
        assert_eq!(rx.poll_drain(&mut cx, 1, drop), Poll::Ready(1));
        assert!(tx.try_push(v.clone()).is_ok());
        drop((tx, rx));
        assert_eq!(Arc::strong_count(&v), 1);
    }
    #[test]
    fn threads_keep_order_and_never_miss_a_wakeup() {
        let (mut tx, mut rx) = channel(64);
        let t = std::thread::spawn(move || {
            for i in 0..300_000u64 {
                let mut v = i.to_string();
                while let Err(back) = tx.try_push(v) {
                    v = back;
                    std::thread::yield_now();
                }
            }
        });
        let mut next = 0u64;
        while next < 300_000 {
            futures::executor::block_on(std::future::poll_fn(|cx| {
                rx.poll_drain(cx, 16, |v| {
                    assert_eq!(v, next.to_string());
                    next += 1;
                })
            }));
        }
        t.join().unwrap();
    }
}
