use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PresentationRequest {
    Present,
    Hide,
    Toggle,
    ToggleAt { x: i32, y: i32 },
    PopOut,
}

const PENDING: u8 = 0;
const APPLYING: u8 = 1;
const CANCELLED: u8 = 2;

pub struct PresentationMessage {
    request: PresentationRequest,
    reply: Sender<bool>,
    state: Arc<AtomicU8>,
}

impl PresentationMessage {
    pub fn apply(self, action: impl FnOnce(PresentationRequest)) {
        if self
            .state
            .compare_exchange(PENDING, APPLYING, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            action(self.request);
            let _ = self.reply.send(true);
        }
    }
}

#[derive(Clone)]
struct IpcService {
    requests: Sender<PresentationMessage>,
}

#[zbus::interface(name = "org.omarchy.OmarchyChat1")]
impl IpcService {
    /// Show and activate the native chat window.
    fn present(&self) -> bool {
        self.dispatch(PresentationRequest::Present)
    }

    /// Hide the native chat window without stopping background work.
    fn hide(&self) -> bool {
        self.dispatch(PresentationRequest::Hide)
    }

    /// Toggle the native chat window's presentation state.
    fn toggle(&self) -> bool {
        self.dispatch(PresentationRequest::Toggle)
    }

    /// Toggle the app from the bar and retain the icon's screen position.
    fn toggle_at(&self, x: i32, y: i32) -> bool {
        #[cfg(not(test))]
        {
            if let Err(error) = crate::window_presentation::set_initial_window_float_rule(true) {
                eprintln!("Could not arm Omarchy Chat's initial floating rule: {error}");
            }
        }
        self.dispatch(PresentationRequest::ToggleAt { x, y })
    }

    /// Switch the visible app to a normal compositor-managed window.
    fn pop_out(&self) -> bool {
        self.dispatch(PresentationRequest::PopOut)
    }
}

impl IpcService {
    fn dispatch(&self, request: PresentationRequest) -> bool {
        self.dispatch_with_timeout(request, Duration::from_secs(5))
    }

    fn dispatch_with_timeout(&self, request: PresentationRequest, timeout: Duration) -> bool {
        let (reply, acknowledged) = mpsc::channel();
        let state = Arc::new(AtomicU8::new(PENDING));
        if self
            .requests
            .send(PresentationMessage {
                request,
                reply,
                state: state.clone(),
            })
            .is_err()
        {
            return false;
        }
        match acknowledged.recv_timeout(timeout) {
            Ok(applied) => applied,
            Err(mpsc::RecvTimeoutError::Disconnected) => false,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if state
                    .compare_exchange(PENDING, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    false
                } else {
                    // Qt already started the action: wait for its actual result.
                    acknowledged.recv().unwrap_or(false)
                }
            }
        }
    }
}

pub fn start(requests: Sender<PresentationMessage>) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    runtime.block_on(async move {
        let service = IpcService { requests };
        let _connection = zbus::connection::Builder::session()
            .map_err(|error| error.to_string())?
            .name("org.omarchy.OmarchyChat")
            .map_err(|error| error.to_string())?
            .serve_at("/org/omarchy/OmarchyChat", service)
            .map_err(|error| error.to_string())?
            .build()
            .await
            .map_err(|error| error.to_string())?;
        std::future::pending::<()>().await;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presentation_requests_are_delivered_in_order() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let service = IpcService { requests: sender };
        let worker = std::thread::spawn(move || {
            let mut received = Vec::new();
            for _ in 0..3 {
                receiver
                    .recv()
                    .unwrap()
                    .apply(|request| received.push(request));
            }
            received
        });

        assert!(service.present());
        assert!(service.hide());
        assert!(service.toggle());
        assert_eq!(
            worker.join().unwrap(),
            vec![
                PresentationRequest::Present,
                PresentationRequest::Hide,
                PresentationRequest::Toggle
            ]
        );
    }

    #[test]
    fn bar_toggle_forwards_the_icon_anchor_coordinates() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let service = IpcService { requests: sender };
        let worker = std::thread::spawn(move || {
            let mut received = None;
            receiver
                .recv()
                .unwrap()
                .apply(|request| received = Some(request));
            received
        });

        assert!(service.toggle_at(1240, 42));
        assert_eq!(
            worker.join().unwrap(),
            Some(PresentationRequest::ToggleAt { x: 1240, y: 42 })
        );
    }

    #[test]
    fn disconnected_ui_is_reported_to_dbus_caller() {
        let (sender, receiver) = std::sync::mpsc::channel();
        drop(receiver);
        let service = IpcService { requests: sender };

        assert!(!service.present());
        assert!(!service.hide());
        assert!(!service.toggle());
        assert!(!service.toggle_at(12, 34));
        assert!(!service.pop_out());
    }

    #[test]
    fn failed_ui_dispatch_is_reported_to_dbus_caller() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let service = IpcService { requests: sender };
        let worker = std::thread::spawn(move || {
            let _request = receiver.recv().unwrap();
            // The receiver accepted the request, but could not queue it on Qt.
        });
        assert!(!service.present());
        worker.join().unwrap();
    }

    #[test]
    fn timed_out_request_cannot_run_after_the_caller_retries() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let service = IpcService { requests: sender };
        let worker = std::thread::spawn(move || {
            let request = receiver.recv().unwrap();
            std::thread::sleep(Duration::from_millis(30));
            let mut applied = false;
            request.apply(|_| applied = true);
            applied
        });
        assert!(
            !service.dispatch_with_timeout(PresentationRequest::Toggle, Duration::from_millis(5))
        );
        assert!(!worker.join().unwrap());
    }

    #[test]
    fn action_started_before_timeout_waits_for_its_acknowledgement() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let service = IpcService { requests: sender };
        let worker = std::thread::spawn(move || {
            receiver.recv().unwrap().apply(|_| {
                std::thread::sleep(Duration::from_millis(150));
            });
        });
        assert!(
            service.dispatch_with_timeout(PresentationRequest::Present, Duration::from_millis(100))
        );
        worker.join().unwrap();
    }
}
