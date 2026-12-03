use cxx_qt_build::{CxxQtBuilder, QResource, QResources, QmlModule};

fn main() {
    CxxQtBuilder::new_qml_module(
        QmlModule::new("org.omarchy.owui")
            .qml_file("qml/Main.qml")
            .qml_file("qml/KeyboardConversationList.qml")
            .qml_file("qml/KeyboardShortcutHelp.qml")
            .qml_file("qml/KeyboardTranscript.qml")
            .qml_file("qml/ShortcutRegistry.qml")
            .qml_file("qml/ActionDefinitions.qml")
            .qml_file("qml/ChatDetailMode.qml")
            .qml_file("qml/KeyboardEscapeRouter.qml")
            .qml_file("qml/KeyboardEditorRouter.qml")
            .qml_file("qml/ComposerDraftLifecycle.qml")
            .qml_file("qml/AutoGrowingTextArea.qml")
            .qml_file("qml/PresentationReadiness.qml")
            .qml_file("qml/UiMetrics.qml")
            .qml_file("qml/ThemeSurfaces.qml")
            .qml_file("qml/SearchTogglePolicy.qml")
            .qml_file("qml/DirectModelSelector.qml")
            .qml_file("qml/ConversationHistoryLoadMore.qml")
            .qml_file("qml/SmoothWheelHandler.qml"),
    )
    .qrc_resources(QResources::new().resource(QResource::new().file("assets/logo.svg")))
    .qt_module("Network")
    .files(["src/ui_backend.rs"])
    .build();
}
