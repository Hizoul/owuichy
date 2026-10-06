#[cfg(debug_assertions)]
mod smoke_server;

mod markdown;
mod omarchy_ipc;
pub mod ui_backend;
mod window_presentation;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QString, QUrl};

fn main() {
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
    }

    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from("qrc:/qt/qml/org/omarchy/owui/qml/Main.qml"));
    }

    if let Some(app) = app.as_mut() {
        app.exec();
    }
}
