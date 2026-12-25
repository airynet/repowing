use super::*;
use async_channel::{Receiver, Sender};
use repowing_terminal::{TerminalEvent, TerminalState};
use std::sync::Arc;

pub(super) enum Request {
    Input(String),
    Size(u16, u16),
}

pub(super) struct Connection {
    pub requests: Sender<Request>,
    events: Receiver<TerminalEvent>,
    state: TerminalState,
    _listener: Task<()>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        // Unblock a backpressured reader before terminating the process tree.
        self.events.close();
        self.requests.close();
        self.state.shutdown();
    }
}

impl Connection {
    pub fn start(path: String, w: &mut Window, cx: &mut Context<Console>) -> Self {
        let state = TerminalState::default();
        let (sender, events) = async_channel::bounded(128);
        let (requests, pending) = async_channel::bounded(64);
        let service = state.clone();
        let id = format!("console-{}", cx.entity_id().as_u64());
        // One writer preserves the order of cursor replies, user input and
        // resize requests without blocking the window on the ConPTY pipe.
        std::thread::spawn(move || {
            let output = sender.clone();
            let result = service.start(
                &path,
                &id,
                80,
                8,
                Arc::new(move |event| output.send_blocking(event).is_ok()),
            );
            if let Err(err) = result {
                let _ = sender.send_blocking(TerminalEvent::Error {
                    message: format!("{} {}", err.message, err.details),
                });
                return;
            }
            while let Ok(request) = pending.recv_blocking() {
                if pending.is_closed() {
                    break;
                }
                let result = match request {
                    Request::Input(data) => service.write(&id, &data),
                    Request::Size(cols, rows) => service.resize(&id, cols, rows),
                };
                if let Err(error) = result {
                    let _ = sender.send_blocking(TerminalEvent::Error {
                        message: format!("{} {}", error.message, error.details),
                    });
                    break;
                }
            }
            // Also covers closing the tab before start() returned.
            service.shutdown();
        });
        let reader = events.clone();
        let listener = cx.spawn_in(w, async move |this, cx| {
            while let Ok(first) = reader.recv().await {
                let Ok(ended) = this.update_in(cx, |s, w, cx| {
                    let batch = std::iter::once(first)
                        .chain(std::iter::from_fn(|| reader.try_recv().ok()))
                        .take(32);
                    for event in batch {
                        s.receive(event, w, cx);
                        if s.phase == Phase::Ended {
                            break;
                        }
                    }
                    cx.notify();
                    s.phase == Phase::Ended
                }) else {
                    break;
                };
                if ended {
                    break;
                }
                if !reader.is_empty() {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(4))
                        .await;
                }
            }
        });
        Self {
            requests,
            events,
            state,
            _listener: listener,
        }
    }
}
