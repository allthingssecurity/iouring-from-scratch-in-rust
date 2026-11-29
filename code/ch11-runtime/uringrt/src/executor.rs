//! Tasks and wakers. A task is a boxed future that lives in a slot; its
//! waker is nothing but the slot number, and waking pushes that number on
//! this thread's run queue. Everything here belongs to one thread.
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

type Task = Pin<Box<dyn Future<Output = ()>>>;

#[derive(Default)]
pub(crate) struct Executor {
    tasks: RefCell<Vec<Option<Task>>>,
    free: RefCell<Vec<usize>>,
    pub(crate) runq: RefCell<VecDeque<usize>>,
    pub(crate) live: Cell<usize>,
}

thread_local! {
    pub(crate) static EXEC: Executor = Executor::default();
    static THREAD: Cell<usize> = const { Cell::new(0) };
}

// The waker's data pointer is (thread number << 32 | task slot). Our wakers
// only make sense on the thread that made them; wake() checks that, because
// the Waker type itself is Send and could be moved anywhere.
static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, wake, wake, noop);

fn clone(p: *const ()) -> RawWaker {
    RawWaker::new(p, &VTABLE)
}

fn noop(_: *const ()) {}

fn wake(p: *const ()) {
    let (thread, task) = ((p as usize) >> 32, (p as usize) & 0xffff_ffff);
    assert_eq!(thread, THREAD.with(|t| t.get()), "woken from another thread");
    EXEC.with(|e| e.runq.borrow_mut().push_back(task));
}

fn waker(task: usize) -> Waker {
    let p = (THREAD.with(|t| t.get()) << 32 | task) as *const ();
    // Safety: the vtable functions never dereference the pointer.
    unsafe { Waker::from_raw(RawWaker::new(p, &VTABLE)) }
}

pub(crate) fn set_thread(n: usize) {
    THREAD.with(|t| t.set(n));
}

/// Start a task on this thread. It runs when the current one yields.
pub fn spawn(f: impl Future<Output = ()> + 'static) {
    EXEC.with(|e| {
        let i = e.free.borrow_mut().pop().unwrap_or_else(|| {
            e.tasks.borrow_mut().push(None);
            e.tasks.borrow().len() - 1
        });
        e.tasks.borrow_mut()[i] = Some(Box::pin(f));
        e.live.set(e.live.get() + 1);
        e.runq.borrow_mut().push_back(i);
    });
}

/// Poll every task that was woken. A task is taken out of its slot while
/// it runs, so it can spawn others (which borrow the slot table).
pub(crate) fn run_ready() {
    EXEC.with(|e| loop {
        let Some(i) = e.runq.borrow_mut().pop_front() else { return };
        let Some(mut task) = e.tasks.borrow_mut()[i].take() else {
            continue; // finished already: a late or duplicate wake
        };
        let w = waker(i);
        match task.as_mut().poll(&mut Context::from_waker(&w)) {
            Poll::Ready(()) => {
                e.free.borrow_mut().push(i);
                e.live.set(e.live.get() - 1);
            }
            Poll::Pending => e.tasks.borrow_mut()[i] = Some(task),
        }
    })
}

/// Run `f` as a task and return its output once it has finished.
pub(crate) fn root<T: 'static>(
    f: impl Future<Output = T> + 'static,
) -> Rc<RefCell<Option<T>>> {
    let slot = Rc::new(RefCell::new(None));
    let s = slot.clone();
    spawn(async move { *s.borrow_mut() = Some(f.await) });
    slot
}

/// Give the other tasks a turn.
pub async fn yield_now() {
    let mut yielded = false;
    std::future::poll_fn(|cx| {
        if yielded {
            return Poll::Ready(());
        }
        yielded = true;
        cx.waker().wake_by_ref();
        Poll::Pending
    })
    .await
}
