#[cfg(debug_assertions)]
mod smoke_server;

mod markdown;
mod omarchy_ipc;
pub mod ui_backend;
mod window_presentation;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QString, QUrl};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn main() -> ExitCode {
    #[cfg(debug_assertions)]
    if std::env::var_os("OMARCHY_OWUI_SMOKE_TEST").is_some() {
        std::env::set_var("OMARCHY_OWUI_SMOKE_BASE_URL", smoke_server::start());
    }

    let mut app = QGuiApplication::new();
    let mut engine = QQmlApplicationEngine::new();

    if let Some(mut app) = app.as_mut() {
        app.as_mut()
            .set_organization_name(&QString::from("Omarchy"));
        app.as_mut()
            .set_application_name(&QString::from("Omarchy Chat"));
    } else {
        eprintln!("Cannot launch Omarchy Chat: native application initialization failed");
        return ExitCode::FAILURE;
    }

    let root_created = Arc::new(AtomicBool::new(false));
    let observed_root = Arc::clone(&root_created);
    let _root_connection = if let Some(mut engine) = engine.as_mut() {
        let connection = engine.as_mut().on_object_created(move |_, object, _| {
            observed_root.store(!object.is_null(), Ordering::Release);
        });
        let root_url = if std::env::args().any(|arg| arg == "--smoke-invalid-qml") {
            "qrc:/qt/qml/org/omarchy/owui/qml/InvalidStartupProbe.qml"
        } else {
            "qrc:/qt/qml/org/omarchy/owui/qml/Main.qml"
        };
        // Production roots are local qrc resources, loaded synchronously.
        // Retain the connection guard through startup and the event loop.
        engine.as_mut().load(&QUrl::from(root_url));
        connection
    } else {
        eprintln!("Cannot launch Omarchy Chat: native QML engine initialization failed");
        return ExitCode::FAILURE;
    };
    if !root_created.load(Ordering::Acquire) {
        eprintln!("Cannot launch Omarchy Chat: native QML root failed to load");
        return ExitCode::FAILURE;
    }

    if let Some(app) = app.as_mut() {
        ExitCode::from(app.exec() as u8)
    } else {
        ExitCode::FAILURE
    }
}
