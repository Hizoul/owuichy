use std::sync::mpsc::Sender;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PresentationRequest {
    Present,
    Hide,
    Toggle,
}

#[derive(Clone)]
struct IpcService {
    requests: Sender<PresentationRequest>,
}

#[zbus::interface(name = "org.omarchy.OmarchyChat1")]
impl IpcService {
    /// Show and activate the native chat window.
    fn present(&self) -> bool {
        self.requests.send(PresentationRequest::Present).is_ok()
    }

    /// Hide the native chat window without stopping background work.
    fn hide(&self) -> bool {
        self.requests.send(PresentationRequest::Hide).is_ok()
    }

    /// Toggle the native chat window's presentation state.
    fn toggle(&self) -> bool {
        self.requests.send(PresentationRequest::Toggle).is_ok()
    }
}

pub fn start(requests: Sender<PresentationRequest>) -> Result<(), String> {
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

        assert!(service.present());
        assert!(service.hide());
        assert!(service.toggle());
        assert_eq!(receiver.recv().unwrap(), PresentationRequest::Present);
        assert_eq!(receiver.recv().unwrap(), PresentationRequest::Hide);
        assert_eq!(receiver.recv().unwrap(), PresentationRequest::Toggle);
    }

    #[test]
    fn disconnected_ui_is_reported_to_dbus_caller() {
        let (sender, receiver) = std::sync::mpsc::channel();
        drop(receiver);
        let service = IpcService { requests: sender };

        assert!(!service.present());
        assert!(!service.hide());
        assert!(!service.toggle());
    }
}
