// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Single background thread that only ever works on the newest request.

use super::Wake;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

struct Slot<Request> {
    pending: Option<Request>,
    closed: bool,
}

struct Mailbox<Request> {
    slot: Mutex<Slot<Request>>,
    changed: Condvar,
}

impl<Request> Mailbox<Request> {
    fn lock(&self) -> MutexGuard<'_, Slot<Request>> {
        // Model code never runs while this lock is held, so a poisoned lock
        // still protects a consistent slot.
        self.slot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Handle used by a running job to publish results and to notice newer work.
pub struct Job<'a, Request, Update> {
    mailbox: &'a Mailbox<Request>,
    updates: &'a Sender<Update>,
    wake: &'a Wake,
}

impl<Request, Update> Job<'_, Request, Update> {
    /// True when a newer request is waiting and this one should stop early.
    pub fn superseded(&self) -> bool {
        let slot = self.mailbox.lock();
        slot.pending.is_some() || slot.closed
    }

    pub fn publish(&self, update: Update) {
        if self.updates.send(update).is_ok() {
            (self.wake)();
        }
    }
}

/// Work for one request; see [`Worker::spawn`].
pub type Run<State, Request, Update> =
    fn(&mut State, Request, &Job<'_, Request, Update>) -> Result<(), String>;

/// A long-lived worker; dropping it stops the thread after its current step.
pub struct Worker<Request, Update> {
    mailbox: Arc<Mailbox<Request>>,
    updates: Receiver<Update>,
}

impl<Request, Update> Worker<Request, Update>
where
    Request: Send + 'static,
    Update: Send + 'static,
{
    /// `run` returns `Err` for failures the user should read. A panic is
    /// reported the same way and discards the cached state.
    pub fn spawn<State: 'static>(
        name: &str,
        wake: Wake,
        new_state: fn() -> State,
        run: Run<State, Request, Update>,
        failed: fn(String) -> Update,
    ) -> Self {
        let mailbox = Arc::new(Mailbox {
            slot: Mutex::new(Slot {
                pending: None,
                closed: false,
            }),
            changed: Condvar::new(),
        });
        let (sender, updates) = mpsc::channel();
        let inbox = Arc::clone(&mailbox);
        std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let mut state = new_state();
                while let Some(request) = next_request(&inbox) {
                    let job = Job {
                        mailbox: &inbox,
                        updates: &sender,
                        wake: &wake,
                    };
                    match catch_unwind(AssertUnwindSafe(|| run(&mut state, request, &job))) {
                        Ok(Ok(())) => {}
                        Ok(Err(message)) => job.publish(failed(message)),
                        Err(_) => {
                            state = new_state();
                            job.publish(failed(
                                "the model stopped unexpectedly; change an input to retry".into(),
                            ));
                        }
                    }
                }
            })
            .expect("the operating system can start a worker thread");
        Self { mailbox, updates }
    }

    /// Replace whatever is waiting with `request`.
    pub fn submit(&self, request: Request) {
        self.mailbox.lock().pending = Some(request);
        self.mailbox.changed.notify_one();
    }

    pub fn try_recv(&self) -> Option<Update> {
        self.updates.try_recv().ok()
    }

    /// Wait for the next update; for callers without a frame loop.
    pub fn recv_timeout(&self, timeout: std::time::Duration) -> Option<Update> {
        self.updates.recv_timeout(timeout).ok()
    }
}

impl<Request, Update> Drop for Worker<Request, Update> {
    fn drop(&mut self) {
        self.mailbox.lock().closed = true;
        self.mailbox.changed.notify_one();
    }
}

fn next_request<Request>(mailbox: &Mailbox<Request>) -> Option<Request> {
    let mut slot = mailbox.lock();
    loop {
        if slot.closed {
            return None;
        }
        if let Some(request) = slot.pending.take() {
            return Some(request);
        }
        slot = mailbox
            .changed
            .wait(slot)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
    }
}
