use crate::markdown::{
    escape_html_text, is_safe_external_link, plain_text_excerpt, render_markdown,
    render_markdown_with_sources,
};
use conversation_model::{
    BranchNavigationState, ContentBlock, Conversation, ConversationId, GenerationRoute,
    GenerationState, Message, MessageId, MessageRole, Source, SyncPolicy, TextAttachment,
};
use core::pin::Pin;
use cxx_qt::Threading;
use cxx_qt_lib::{QString, QStringList};
use futures_util::StreamExt;
use owuichy_app_core::{database_path, AppCore};
use owuichy_openwebui_protocol::OpenWebUiAuth;
use owuichy_secret_storage::SecretValue;
use owuichy_storage::{ConversationSummary, SyncQueueState};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

static ACTIVE_CANCEL: OnceLock<Mutex<Option<tokio::sync::watch::Sender<bool>>>> = OnceLock::new();
static PENDING_TEXT_ATTACHMENTS: OnceLock<Mutex<HashMap<ConversationId, Vec<TextAttachment>>>> =
    OnceLock::new();
#[derive(Default)]
struct StartupGenerationRecoveryState {
    history_loaded: bool,
    recovered_generations: usize,
}
static STARTUP_GENERATION_RECOVERY: OnceLock<Mutex<StartupGenerationRecoveryState>> =
    OnceLock::new();

const MAX_PENDING_TEXT_ATTACHMENTS: usize = 8;
const MAX_PENDING_TEXT_ATTACHMENT_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct NewConversationDefaults {
    inference_route: &'static str,
    sync_policy: SyncPolicy,
    search_enabled: bool,
}

fn new_conversation_defaults(
    openwebui_configured: bool,
    web_search_available: bool,
) -> NewConversationDefaults {
    if openwebui_configured {
        NewConversationDefaults {
            inference_route: "Open WebUI",
            sync_policy: SyncPolicy::Synced,
            search_enabled: web_search_available,
        }
    } else {
        NewConversationDefaults {
            inference_route: "Direct",
            sync_policy: SyncPolicy::LocalOnly,
            search_enabled: false,
        }
    }
}

fn web_search_capability_state(capability: Option<bool>) -> (bool, bool) {
    (capability == Some(true), capability.is_some())
}

fn capability_refresh_matches_selection(
    active_instance_id: &str,
    requested_instance_id: &str,
) -> bool {
    !requested_instance_id.is_empty() && active_instance_id == requested_instance_id
}

fn is_bar_activation(value: Option<&str>) -> bool {
    value == Some("1")
}

fn debug_smoke_test_enabled(debug_build: bool, ipc_isolated: bool) -> bool {
    debug_build && ipc_isolated
}

fn integration_enabled(
    mode_override: Option<&str>,
    plugin_activation: bool,
    has_hyprland_session: bool,
) -> bool {
    match mode_override {
        Some("native") | Some("0") => false,
        Some("omarchy") | Some("1") => true,
        _ => plugin_activation || has_hyprland_session,
    }
}

fn omarchy_integration_enabled(plugin_activation: bool) -> bool {
    let mode_override = std::env::var("OWUICHY_PRESENTATION").ok();
    integration_enabled(
        mode_override.as_deref(),
        plugin_activation,
        std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some(),
    )
}

fn omarchy_theme_path() -> Option<PathBuf> {
    let state_home = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
        })?;
    Some(state_home.join("omarchy/current/theme/colors.toml"))
}

/// `[controls]`, `[font]`, `[popups]`, `[menu]` and `[tooltip]` from the
/// theme's shell.toml, serialized for the QML theme singleton. A missing or
/// unreadable file yields `{}` so every token keeps its Omarchy default.
fn load_omarchy_shell_tokens() -> String {
    let Some(colors_path) = omarchy_theme_path() else {
        return "{}".to_owned();
    };
    let shell_path = colors_path.with_file_name("shell.toml");
    fs::read_to_string(shell_path)
        .map(|contents| parse_omarchy_shell(&contents).to_json())
        .unwrap_or_else(|_| "{}".to_owned())
}

/// One Omarchy control state (`[controls]` in shell.toml): the fill color at
/// `fill_alpha`, the border color at `border_alpha`, and the border width.
/// Every field is optional so a theme that omits a key keeps the Omarchy
/// default instead of failing the whole palette.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct ControlState {
    color: Option<[u8; 3]>,
    fill_alpha: Option<f32>,
    border: Option<[u8; 3]>,
    border_alpha: Option<f32>,
    border_width: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct OmarchyShellTokens {
    normal: ControlState,
    hover: ControlState,
    focus: ControlState,
    selected: ControlState,
    pressed_fill_alpha: Option<f32>,
    selection_fill_alpha: Option<f32>,
    font_base_size: Option<u8>,
    corner_radius: Option<u8>,
    popup_background: Option<[u8; 3]>,
    popup_border: Option<[u8; 3]>,
    menu_background: Option<[u8; 3]>,
    menu_border: Option<[u8; 3]>,
    menu_selected_background: Option<[u8; 3]>,
    menu_selected_text: Option<[u8; 3]>,
    tooltip_background: Option<[u8; 3]>,
    tooltip_border: Option<[u8; 3]>,
}

impl OmarchyShellTokens {
    fn to_json(self) -> String {
        let color = |value: &Option<[u8; 3]>| {
            value.map(|c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]))
        };
        let state = |s: &ControlState| {
            json!({
                "color": color(&s.color),
                "fillAlpha": s.fill_alpha,
                "border": color(&s.border),
                "borderAlpha": s.border_alpha,
                "borderWidth": s.border_width,
            })
        };
        json!({
            "normal": state(&self.normal),
            "hover": state(&self.hover),
            "focus": state(&self.focus),
            "selected": state(&self.selected),
            "pressedFillAlpha": self.pressed_fill_alpha,
            "selectionFillAlpha": self.selection_fill_alpha,
            "fontBaseSize": self.font_base_size,
            "cornerRadius": self.corner_radius,
            "popups": {
                "background": color(&self.popup_background),
                "border": color(&self.popup_border),
            },
            "menu": {
                "background": color(&self.menu_background),
                "border": color(&self.menu_border),
                "selectedBackground": color(&self.menu_selected_background),
                "selectedText": color(&self.menu_selected_text),
            },
            "tooltip": {
                "background": color(&self.tooltip_background),
                "border": color(&self.tooltip_border),
            },
        })
        .to_string()
    }
}

fn parse_hex_color(value: &str) -> Option<[u8; 3]> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |span: &str| u8::from_str_radix(span, 16).ok();
    Some([byte(&hex[0..2])?, byte(&hex[2..4])?, byte(&hex[4..6])?])
}

/// Tolerant shell.toml reader mirroring the Omarchy shell's own parser
/// (`Commons/Style.qml`): `[section]` headers and `key = value` lines, quoted
/// strings, bare numbers, bare role names, inline comments dropped. Returns
/// `section.key -> raw value` so lookups do not need a nested map.
fn parse_shell_toml(contents: &str) -> HashMap<String, String> {
    let mut values = HashMap::new();
    let mut section = String::new();
    for raw in contents.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            section = name.trim().to_owned();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() || section.is_empty() {
            continue;
        }
        let value = value.trim();
        let value = if let Some(quoted) = value.strip_prefix('"') {
            match quoted.find('"') {
                Some(end) => &quoted[..end],
                None => continue,
            }
        } else {
            value.split(" #").next().unwrap_or(value).trim()
        };
        if value.is_empty() {
            continue;
        }
        values.insert(format!("{section}.{key}"), value.to_owned());
    }
    values
}

fn shell_color(values: &HashMap<String, String>, key: &str) -> Option<[u8; 3]> {
    values
        .get(key)
        .and_then(|v| parse_hex_color(v.split_whitespace().next()?))
}

fn shell_alpha(values: &HashMap<String, String>, key: &str) -> Option<f32> {
    values
        .get(key)
        .and_then(|v| v.split_whitespace().next())
        .and_then(|v| v.parse::<f32>().ok())
        .map(|a| a.clamp(0.0, 1.0))
}

fn shell_width(values: &HashMap<String, String>, key: &str) -> Option<u8> {
    values
        .get(key)
        .and_then(|v| v.split_whitespace().next())
        .and_then(|v| v.parse::<f32>().ok())
        .map(|w| w.round().clamp(0.0, 4.0) as u8)
}

fn parse_control_state(values: &HashMap<String, String>, prefix: &str) -> ControlState {
    ControlState {
        color: shell_color(values, &format!("controls.{prefix}-color")),
        fill_alpha: shell_alpha(values, &format!("controls.{prefix}-fill-alpha")),
        border: shell_color(values, &format!("controls.{prefix}-border")),
        border_alpha: shell_alpha(values, &format!("controls.{prefix}-border-alpha")),
        border_width: shell_width(values, &format!("controls.{prefix}-border-width")),
    }
}

fn parse_omarchy_shell(contents: &str) -> OmarchyShellTokens {
    let values = parse_shell_toml(contents);
    OmarchyShellTokens {
        normal: parse_control_state(&values, "normal"),
        hover: parse_control_state(&values, "hover-cursor"),
        focus: parse_control_state(&values, "focus"),
        selected: parse_control_state(&values, "selected"),
        pressed_fill_alpha: shell_alpha(&values, "controls.pressed-fill-alpha"),
        selection_fill_alpha: shell_alpha(&values, "controls.selection-fill-alpha"),
        font_base_size: values
            .get("font.base-size")
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| *v >= 1.0)
            .map(|v| v.round().clamp(8.0, 32.0) as u8),
        corner_radius: values
            .get("theme.corner-radius")
            .and_then(|v| v.parse::<f32>().ok())
            .map(|v| v.round().clamp(0.0, 16.0) as u8),
        popup_background: shell_color(&values, "popups.background"),
        popup_border: shell_color(&values, "popups.border"),
        menu_background: shell_color(&values, "menu.background"),
        menu_border: shell_color(&values, "menu.border"),
        menu_selected_background: shell_color(&values, "menu.selected-background"),
        menu_selected_text: shell_color(&values, "menu.selected-text"),
        tooltip_background: shell_color(&values, "tooltip.background"),
        tooltip_border: shell_color(&values, "tooltip.border"),
    }
}

/// `key = "#rrggbb"` pairs from a colors.toml; anything else is ignored.
fn omarchy_color_values(contents: &str) -> HashMap<String, String> {
    let mut values = HashMap::<String, String>::new();
    for line in contents.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value
            .split_once(" #")
            .map(|(value, _)| value)
            .unwrap_or(value)
            .trim()
            .trim_matches(['"', '\'']);
        if value.len() == 7
            && value.starts_with('#')
            && value[1..]
                .chars()
                .all(|character| character.is_ascii_hexdigit())
        {
            values.insert(key, value.to_owned());
        }
    }
    values
}

/// Named hues for syntax highlighting as a JSON object, e.g.
/// `{"red":"#c900c4","green":"#4a2fd0",..}`. Themes that only define the
/// numbered ANSI slots fall back to them; a theme with neither yields `{}` and
/// the QML side derives colors from the foreground and accent.
fn parse_omarchy_syntax(contents: &str) -> String {
    const HUES: [(&str, &str); 14] = [
        ("red", "color1"),
        ("green", "color2"),
        ("yellow", "color3"),
        ("blue", "color4"),
        ("magenta", "color5"),
        ("cyan", "color6"),
        ("orange", "color3"),
        ("brown", "color3"),
        ("bright_red", "color9"),
        ("bright_green", "color10"),
        ("bright_yellow", "color11"),
        ("bright_blue", "color12"),
        ("bright_magenta", "color13"),
        ("bright_cyan", "color14"),
    ];
    let values = omarchy_color_values(contents);
    let mut object = serde_json::Map::new();
    for (name, ansi) in HUES {
        // `orange`/`brown` have no ANSI slot of their own; leave them absent
        // rather than aliasing yellow so QML can pick its own fallback.
        let fallback = if matches!(name, "orange" | "brown") {
            None
        } else {
            values.get(ansi)
        };
        if let Some(color) = values.get(name).or(fallback) {
            object.insert(name.to_owned(), Value::String(color.clone()));
        }
    }
    Value::Object(object).to_string()
}

fn parse_omarchy_palette(contents: &str) -> Option<[String; 5]> {
    let values = omarchy_color_values(contents);
    // Canonical name first, then the legacy short name, then the ANSI slot
    // (same chain as rusty-hermes theme/omarchy.rs).
    let first = |keys: &[&str]| keys.iter().find_map(|key| values.get(*key));
    let background = first(&["background", "bg", "color0"])?;
    let foreground = first(&["foreground", "fg", "color7"])?;
    let accent = first(&["accent", "color4"])?;
    let muted = first(&["muted", "color8"]).unwrap_or(foreground);
    let urgent = first(&["red", "color1"])?;
    Some([
        background.clone(),
        foreground.clone(),
        accent.clone(),
        muted.clone(),
        urgent.clone(),
    ])
}

fn pending_text_attachment_names(conversation_id: ConversationId) -> Vec<String> {
    PENDING_TEXT_ATTACHMENTS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .expect("pending attachment mutex poisoned")
        .get(&conversation_id)
        .map(|attachments| {
            attachments
                .iter()
                .map(|attachment| attachment.name.clone())
                .collect()
        })
        .unwrap_or_default()
}

fn pending_text_attachments(conversation_id: ConversationId) -> Vec<TextAttachment> {
    PENDING_TEXT_ATTACHMENTS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .expect("pending attachment mutex poisoned")
        .get(&conversation_id)
        .cloned()
        .unwrap_or_default()
}

fn has_pending_text_attachments(conversation_id: ConversationId) -> bool {
    PENDING_TEXT_ATTACHMENTS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .expect("pending attachment mutex poisoned")
        .get(&conversation_id)
        .is_some_and(|attachments| !attachments.is_empty())
}

fn stage_text_attachment(
    conversation_id: ConversationId,
    attachment: TextAttachment,
) -> Result<Vec<String>, String> {
    let mut pending = PENDING_TEXT_ATTACHMENTS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .map_err(|_| "Attachment staging is unavailable".to_owned())?;
    let attachments = pending.entry(conversation_id).or_default();
    let total_size = attachments
        .iter()
        .map(|item| item.contents.len())
        .sum::<usize>();
    if attachments.len() >= MAX_PENDING_TEXT_ATTACHMENTS {
        return Err("A message can contain at most eight text attachments".to_owned());
    }
    if total_size.saturating_add(attachment.contents.len()) > MAX_PENDING_TEXT_ATTACHMENT_BYTES {
        return Err("Staged text attachments exceed 1 MiB total".to_owned());
    }
    attachments.push(attachment);
    Ok(attachments.iter().map(|item| item.name.clone()).collect())
}

fn clear_pending_text_attachments(conversation_id: ConversationId) {
    if let Ok(mut attachments) = PENDING_TEXT_ATTACHMENTS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
    {
        attachments.remove(&conversation_id);
    }
}

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, status)]
        #[qproperty(QString, presentation_error)]
        #[qproperty(bool, presentation_visible)]
        #[qproperty(i32, presentation_serial)]
        #[qproperty(bool, presentation_pending)]
        #[qproperty(QString, presentation_mode)]
        #[qproperty(i32, anchor_x)]
        #[qproperty(i32, anchor_y)]
        #[qproperty(bool, bar_click_restores_floating)]
        #[qproperty(bool, omarchy_integration_enabled)]
        #[qproperty(bool, omarchy_theme_available)]
        #[qproperty(i32, theme_reload_serial)]
        #[qproperty(QString, theme_background)]
        #[qproperty(QString, theme_foreground)]
        #[qproperty(QString, theme_accent)]
        #[qproperty(QString, theme_muted)]
        #[qproperty(QString, theme_urgent)]
        #[qproperty(QString, theme_shell)]
        #[qproperty(QString, theme_syntax)]
        #[qproperty(bool, busy)]
        #[qproperty(bool, can_cancel)]
        #[qproperty(i32, completion_serial)]
        #[qproperty(bool, can_navigate_previous_branch)]
        #[qproperty(bool, can_navigate_next_branch)]
        #[qproperty(QString, branch_navigation_label)]
        #[qproperty(QStringList, conversation_titles)]
        #[qproperty(QStringList, conversation_ids)]
        #[qproperty(QStringList, message_lines)]
        #[qproperty(QStringList, message_roles)]
        #[qproperty(QStringList, attachment_names)]
        #[qproperty(QString, attachment_status)]
        #[qproperty(QString, streaming_text)]
        #[qproperty(QStringList, model_names)]
        #[qproperty(QString, selected_model)]
        #[qproperty(QString, active_conversation_id)]
        #[qproperty(QString, active_profile_id)]
        #[qproperty(QString, provider_name)]
        #[qproperty(QString, provider_base_url)]
        #[qproperty(QString, openwebui_instance_name)]
        #[qproperty(QString, openwebui_base_url)]
        #[qproperty(QStringList, openwebui_instance_names)]
        #[qproperty(QStringList, openwebui_instance_ids)]
        #[qproperty(QStringList, openwebui_instance_urls)]
        #[qproperty(QString, active_openwebui_instance_id)]
        #[qproperty(QStringList, openwebui_model_names)]
        #[qproperty(QString, selected_openwebui_model)]
        #[qproperty(QString, inference_route)]
        #[qproperty(QString, edit_source_message_id)]
        #[qproperty(QString, edit_draft)]
        #[qproperty(QString, failed_draft)]
        #[qproperty(QString, regeneration_source_message_id)]
        #[qproperty(QString, sync_policy)]
        #[qproperty(QString, sync_status)]
        #[qproperty(bool, web_search_available)]
        #[qproperty(bool, web_search_capability_known)]
        #[qproperty(bool, openwebui_settings_loaded)]
        #[qproperty(bool, debug_smoke_test_enabled)]
        #[qproperty(QStringList, conversation_sync_states)]
        #[qproperty(QStringList, conversation_snippets)]
        #[qproperty(QStringList, conversation_updated_at)]
        #[qproperty(bool, conversation_history_has_more)]
        #[qproperty(bool, conversation_history_loading)]
        #[qproperty(QStringList, local_search_ids)]
        #[qproperty(QStringList, local_search_titles)]
        #[qproperty(QStringList, local_search_excerpts)]
        #[qproperty(QString, local_search_query)]
        type AppBackend = super::AppBackendRust;

        #[qinvokable]
        #[cxx_name = "loadConversations"]
        fn load_conversations(self: Pin<&mut AppBackend>);

        #[qinvokable]
        #[cxx_name = "loadMoreConversations"]
        fn load_more_conversations(self: Pin<&mut AppBackend>, excluded_ids: QStringList);

        #[qinvokable]
        #[cxx_name = "searchConversations"]
        fn search_conversations(self: Pin<&mut AppBackend>, query: QString);

        #[qinvokable]
        #[cxx_name = "startOmarchyIpc"]
        fn start_omarchy_ipc(self: Pin<&mut AppBackend>);

        #[qinvokable]
        #[cxx_name = "toggleWindowPresentation"]
        fn toggle_window_presentation(self: Pin<&mut AppBackend>);

        #[qinvokable]
        #[cxx_name = "presentWindow"]
        fn present_window(self: Pin<&mut AppBackend>);

        #[qinvokable]
        #[cxx_name = "popOutWindow"]
        fn pop_out_window(self: Pin<&mut AppBackend>);

        #[qinvokable]
        #[cxx_name = "applyWindowPresentation"]
        fn apply_window_presentation(self: Pin<&mut AppBackend>);

        #[qinvokable]
        #[cxx_name = "reloadOmarchyTheme"]
        fn reload_omarchy_theme(self: Pin<&mut AppBackend>);

        #[qinvokable]
        #[cxx_name = "reportPresentationSmoke"]
        fn report_presentation_smoke(self: Pin<&mut AppBackend>);

        #[qinvokable]
        #[cxx_name = "reportSettingsSmoke"]
        fn report_settings_smoke(
            self: Pin<&mut AppBackend>,
            settings_visible: bool,
            ui_density_compact: bool,
            reasoning_expanded_by_default: bool,
        );

        #[qinvokable]
        #[cxx_name = "loadOpenWebUiSettings"]
        fn load_openwebui_settings(self: Pin<&mut AppBackend>);

        /// Prints `DRAFT_SEND_READY` when a send from the empty startup draft
        /// created a conversation that is now the active one (smoke check).
        #[qinvokable]
        #[cxx_name = "reportDraftSmoke"]
        fn report_draft_smoke(self: Pin<&mut AppBackend>);

        #[qinvokable]
        #[cxx_name = "refreshOpenWebUiCapabilities"]
        fn refresh_openwebui_capabilities(self: Pin<&mut AppBackend>, instance_id: QString);

        #[qinvokable]
        #[cxx_name = "saveOpenWebUiInstance"]
        fn save_openwebui_instance(
            self: Pin<&mut AppBackend>,
            name: QString,
            base_url: QString,
            auth_mode: QString,
            email: QString,
            secret: QString,
        );

        #[qinvokable]
        #[cxx_name = "setConversationSyncPolicy"]
        fn set_conversation_sync_policy(
            self: Pin<&mut AppBackend>,
            conversation_id: QString,
            policy: QString,
        );

        #[qinvokable]
        #[cxx_name = "uploadConflictAsNewRemote"]
        fn upload_conflict_as_new_remote(self: Pin<&mut AppBackend>, conversation_id: QString);

        #[qinvokable]
        #[cxx_name = "restoreRemoteDeletedConversation"]
        fn restore_remote_deleted_conversation(
            self: Pin<&mut AppBackend>,
            conversation_id: QString,
        );

        #[qinvokable]
        #[cxx_name = "removeRemoteDeletedConversation"]
        fn remove_remote_deleted_conversation(self: Pin<&mut AppBackend>, conversation_id: QString);

        /// Deletes a conversation permanently. A synced chat is deleted on
        /// Open WebUI first; if that fails the local copy is kept.
        #[qinvokable]
        #[cxx_name = "deleteConversation"]
        fn delete_conversation(self: Pin<&mut AppBackend>, conversation_id: QString);

        #[qinvokable]
        #[cxx_name = "prepareNewConversation"]
        fn prepare_new_conversation(self: Pin<&mut AppBackend>) -> bool;

        #[qinvokable]
        #[cxx_name = "createConversation"]
        fn create_conversation(self: Pin<&mut AppBackend>, title: QString);
        fn start_draft(self: Pin<&mut AppBackend>);

        #[qinvokable]
        #[cxx_name = "renameConversation"]
        fn rename_conversation(
            self: Pin<&mut AppBackend>,
            conversation_id: QString,
            title: QString,
        );

        #[qinvokable]
        #[cxx_name = "selectConversation"]
        fn select_conversation(self: Pin<&mut AppBackend>, conversation_id: QString);

        #[qinvokable]
        #[cxx_name = "saveComposerDraft"]
        fn save_composer_draft(self: Pin<&mut AppBackend>, conversation_id: QString, text: QString);

        #[qinvokable]
        #[cxx_name = "loadComposerDraft"]
        fn load_composer_draft(self: Pin<&mut AppBackend>, conversation_id: QString) -> QString;

        #[qinvokable]
        #[cxx_name = "clearComposerDraft"]
        fn clear_composer_draft(self: Pin<&mut AppBackend>, conversation_id: QString);

        #[qinvokable]
        #[cxx_name = "prepareUserEdit"]
        fn prepare_user_edit(self: Pin<&mut AppBackend>, message_index: i32);

        #[qinvokable]
        #[cxx_name = "prepareAssistantRegeneration"]
        fn prepare_assistant_regeneration(
            self: Pin<&mut AppBackend>,
            message_index: i32,
            search_enabled: bool,
            openwebui_mode: bool,
        );

        #[qinvokable]
        #[cxx_name = "addTextAttachment"]
        fn add_text_attachment(self: Pin<&mut AppBackend>, path: QString);

        #[qinvokable]
        #[cxx_name = "clearTextAttachments"]
        fn clear_text_attachments(self: Pin<&mut AppBackend>);

        #[qinvokable]
        #[cxx_name = "navigateActiveBranch"]
        fn navigate_active_branch(self: Pin<&mut AppBackend>, direction: i32);

        #[qinvokable]
        #[cxx_name = "navigateBranchAtMessage"]
        fn navigate_branch_at_message(
            self: Pin<&mut AppBackend>,
            message_index: i32,
            direction: i32,
        );

        #[qinvokable]
        #[cxx_name = "canNavigateBranchAtMessage"]
        fn can_navigate_branch_at_message(
            self: Pin<&mut AppBackend>,
            message_index: i32,
            direction: i32,
        ) -> bool;

        #[qinvokable]
        #[cxx_name = "saveProviderProfile"]
        fn save_provider_profile(
            self: Pin<&mut AppBackend>,
            name: QString,
            base_url: QString,
            default_model: QString,
            api_key: QString,
        );

        #[qinvokable]
        #[cxx_name = "sendMessage"]
        fn send_message(
            self: Pin<&mut AppBackend>,
            text: QString,
            search_enabled: bool,
            openwebui_mode: bool,
            regenerate_enabled: bool,
        );

        #[qinvokable]
        #[cxx_name = "cancelGeneration"]
        fn cancel_generation(self: Pin<&mut AppBackend>);
    }

    impl cxx_qt::Threading for AppBackend {}
}

pub struct AppBackendRust {
    status: QString,
    presentation_error: QString,
    presentation_visible: bool,
    presentation_serial: i32,
    presentation_pending: bool,
    presentation_mode: QString,
    anchor_x: i32,
    anchor_y: i32,
    bar_click_restores_floating: bool,
    omarchy_integration_enabled: bool,
    omarchy_theme_available: bool,
    theme_reload_serial: i32,
    theme_background: QString,
    theme_foreground: QString,
    theme_accent: QString,
    theme_muted: QString,
    theme_urgent: QString,
    theme_shell: QString,
    theme_syntax: QString,
    busy: bool,
    can_cancel: bool,
    completion_serial: i32,
    can_navigate_previous_branch: bool,
    can_navigate_next_branch: bool,
    branch_navigation_label: QString,
    conversation_titles: QStringList,
    conversation_ids: QStringList,
    message_lines: QStringList,
    message_roles: QStringList,
    attachment_names: QStringList,
    attachment_status: QString,
    streaming_text: QString,
    model_names: QStringList,
    selected_model: QString,
    active_conversation_id: QString,
    active_profile_id: QString,
    provider_name: QString,
    provider_base_url: QString,
    openwebui_instance_name: QString,
    openwebui_base_url: QString,
    openwebui_instance_names: QStringList,
    openwebui_instance_ids: QStringList,
    openwebui_instance_urls: QStringList,
    active_openwebui_instance_id: QString,
    openwebui_model_names: QStringList,
    selected_openwebui_model: QString,
    inference_route: QString,
    edit_source_message_id: QString,
    edit_draft: QString,
    failed_draft: QString,
    regeneration_source_message_id: QString,
    sync_policy: QString,
    sync_status: QString,
    web_search_available: bool,
    web_search_capability_known: bool,
    openwebui_settings_loaded: bool,
    debug_smoke_test_enabled: bool,
    conversation_sync_states: QStringList,
    conversation_snippets: QStringList,
    conversation_updated_at: QStringList,
    conversation_history_has_more: bool,
    conversation_history_loading: bool,
    local_search_ids: QStringList,
    local_search_titles: QStringList,
    local_search_excerpts: QStringList,
    local_search_query: QString,
}

impl Default for AppBackendRust {
    fn default() -> Self {
        let bar_start = std::env::var("OWUICHY_BAR_START").ok();
        let plugin_activation = is_bar_activation(bar_start.as_deref());
        Self {
            status: QString::from("Loading local history…"),
            presentation_error: QString::default(),
            presentation_visible: !plugin_activation,
            presentation_serial: 0,
            presentation_pending: false,
            presentation_mode: QString::from(if plugin_activation {
                "anchored"
            } else {
                "native"
            }),
            anchor_x: 0,
            anchor_y: 0,
            bar_click_restores_floating: false,
            omarchy_integration_enabled: omarchy_integration_enabled(plugin_activation),
            omarchy_theme_available: false,
            theme_reload_serial: 0,
            theme_background: QString::from("#17191f"),
            theme_foreground: QString::from("#f1f3f6"),
            theme_accent: QString::from("#8ab4ff"),
            theme_muted: QString::from("#aeb6c4"),
            theme_urgent: QString::from("#ff8b8b"),
            theme_shell: QString::from("{}"),
            theme_syntax: QString::from("{}"),
            busy: false,
            can_cancel: false,
            completion_serial: 0,
            can_navigate_previous_branch: false,
            can_navigate_next_branch: false,
            branch_navigation_label: QString::default(),
            conversation_titles: QStringList::default(),
            conversation_ids: QStringList::default(),
            message_lines: QStringList::default(),
            message_roles: QStringList::default(),
            attachment_names: QStringList::default(),
            attachment_status: QString::default(),
            streaming_text: QString::default(),
            model_names: QStringList::default(),
            selected_model: QString::from("nemotron-3-nano:30b-cloud"),
            active_conversation_id: QString::default(),
            active_profile_id: QString::default(),
            provider_name: QString::from("Ollama Cloud"),
            provider_base_url: QString::from("https://ollama.com/v1"),
            openwebui_instance_name: QString::from("Open WebUI"),
            openwebui_base_url: QString::default(),
            openwebui_instance_names: QStringList::default(),
            openwebui_instance_ids: QStringList::default(),
            openwebui_instance_urls: QStringList::default(),
            active_openwebui_instance_id: QString::default(),
            openwebui_model_names: QStringList::default(),
            selected_openwebui_model: QString::default(),
            inference_route: QString::from("Direct"),
            edit_source_message_id: QString::default(),
            edit_draft: QString::default(),
            failed_draft: QString::default(),
            regeneration_source_message_id: QString::default(),
            sync_policy: QString::from("Local Only"),
            sync_status: QString::from("Local Only"),
            web_search_available: false,
            web_search_capability_known: false,
            openwebui_settings_loaded: false,
            debug_smoke_test_enabled: debug_smoke_test_enabled(
                cfg!(debug_assertions),
                std::env::var_os("OWUICHY_TEST_DISABLE_IPC").is_some(),
            ),
            conversation_sync_states: QStringList::default(),
            conversation_snippets: QStringList::default(),
            conversation_updated_at: QStringList::default(),
            conversation_history_has_more: false,
            conversation_history_loading: false,
            local_search_ids: QStringList::default(),
            local_search_titles: QStringList::default(),
            local_search_excerpts: QStringList::default(),
            local_search_query: QString::default(),
        }
    }
}

impl qobject::AppBackend {
    pub fn report_presentation_smoke(self: Pin<&mut Self>) {
        if std::env::var_os("OWUICHY_SMOKE_TEST").is_some() {
            println!("PRESENT_AGAIN_READY");
            if *self.omarchy_theme_available() {
                println!("OMARCHY_THEME_READY");
            }
        }
    }

    pub fn report_draft_smoke(self: Pin<&mut Self>) {
        let active = self.active_conversation_id().to_string();
        let created = Uuid::parse_str(&active).is_ok() && !self.message_roles().is_empty();
        println!(
            "DRAFT_STATE active={} messages={} ready={}",
            active,
            self.message_roles().len(),
            created
        );
        if created {
            println!("DRAFT_SEND_READY");
        }
    }

    pub fn report_settings_smoke(
        self: Pin<&mut Self>,
        settings_visible: bool,
        ui_density_compact: bool,
        reasoning_expanded_by_default: bool,
    ) {
        if std::env::var_os("OWUICHY_SMOKE_TEST").is_some() {
            let preference = *self.bar_click_restores_floating();
            println!("SETTINGS_STATE visible={settings_visible} preference={preference} ui_density_compact={ui_density_compact} reasoning_expanded_by_default={reasoning_expanded_by_default}");
            if preference {
                println!(
                    "{}",
                    if settings_visible {
                        "SETTINGS_WRITE_READY"
                    } else {
                        "SETTINGS_PERSISTED_READY"
                    }
                );
            }
            if ui_density_compact {
                println!(
                    "{}",
                    if settings_visible {
                        "UI_DENSITY_WRITE_READY"
                    } else {
                        "UI_DENSITY_PERSISTED"
                    }
                );
            }
            if reasoning_expanded_by_default {
                println!(
                    "{}",
                    if settings_visible {
                        "REASONING_DEFAULT_EXPANSION_WRITE_READY"
                    } else {
                        "REASONING_DEFAULT_EXPANSION_PERSISTED"
                    }
                );
            }
        }
    }

    pub fn present_window(mut self: Pin<&mut Self>) {
        let presentation_pending = *self.omarchy_integration_enabled()
            && self.presentation_mode().to_string() == "anchored";
        self.as_mut().set_presentation_visible(true);
        self.as_mut().set_presentation_pending(presentation_pending);
        let next = self.presentation_serial().wrapping_add(1);
        self.as_mut().set_presentation_serial(next);
    }

    pub fn pop_out_window(mut self: Pin<&mut Self>) {
        self.as_mut().set_presentation_pending(false);
        self.as_mut().set_presentation_mode(QString::from("normal"));
        self.as_mut().set_presentation_visible(true);
        let next = self.presentation_serial().wrapping_add(1);
        self.as_mut().set_presentation_serial(next);
    }

    pub fn toggle_from_bar(mut self: Pin<&mut Self>, x: i32, y: i32) {
        self.as_mut().set_anchor_x(x);
        self.as_mut().set_anchor_y(y);
        let mode = self.presentation_mode().to_string();
        let restore_floating = *self.bar_click_restores_floating();
        let visible = *self.presentation_visible();
        let omarchy_integration_enabled = *self.omarchy_integration_enabled();
        let (next_mode, next_visible) =
            crate::window_presentation::bar_toggle_state(&mode, visible, restore_floating);
        if next_mode != mode {
            self.as_mut()
                .set_presentation_mode(QString::from(next_mode));
        }
        self.as_mut().set_presentation_visible(next_visible);
        self.as_mut()
            .set_presentation_pending(next_visible && omarchy_integration_enabled);
        if *self.presentation_visible() {
            let next = self.presentation_serial().wrapping_add(1);
            self.as_mut().set_presentation_serial(next);
        }
    }

    pub fn apply_window_presentation(self: Pin<&mut Self>) {
        if !*self.omarchy_integration_enabled() {
            return;
        }
        let floating = self.presentation_mode().to_string() == "anchored";
        let anchor = floating.then(|| (*self.anchor_x(), *self.anchor_y()));
        let process_id = std::process::id();
        let serial = *self.presentation_serial();
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let result =
                crate::window_presentation::apply_hyprland_mode(process_id, floating, anchor);
            let _ = qt_thread.queue(move |mut backend| {
                if *backend.presentation_serial() != serial {
                    return;
                }
                backend.as_mut().set_presentation_error(QString::from(
                    result
                        .err()
                        .map(|error| format!("Presentation error: {error}"))
                        .unwrap_or_default()
                        .as_str(),
                ));
                backend.as_mut().set_presentation_pending(false);
            });
        });
    }

    pub fn reload_omarchy_theme(mut self: Pin<&mut Self>) {
        let serial = self.theme_reload_serial().wrapping_add(1);
        self.as_mut().set_theme_reload_serial(serial);
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let palette = omarchy_theme_path()
                .and_then(|path| fs::read_to_string(path).ok())
                .and_then(|contents| parse_omarchy_palette(&contents));
            let shell = load_omarchy_shell_tokens();
            let syntax = omarchy_theme_path()
                .and_then(|path| fs::read_to_string(path).ok())
                .map(|contents| parse_omarchy_syntax(&contents))
                .unwrap_or_else(|| "{}".to_owned());
            let _ = qt_thread.queue(move |mut backend| {
                if *backend.theme_reload_serial() != serial {
                    return;
                }
                if let Some([background, foreground, accent, muted, urgent]) = palette {
                    backend
                        .as_mut()
                        .set_theme_background(QString::from(background));
                    backend
                        .as_mut()
                        .set_theme_foreground(QString::from(foreground));
                    backend.as_mut().set_theme_accent(QString::from(accent));
                    backend.as_mut().set_theme_muted(QString::from(muted));
                    backend.as_mut().set_theme_urgent(QString::from(urgent));
                    backend.as_mut().set_theme_shell(QString::from(shell));
                    backend.as_mut().set_theme_syntax(QString::from(syntax));
                    backend.as_mut().set_omarchy_theme_available(true);
                } else {
                    backend.as_mut().set_omarchy_theme_available(false);
                }
            });
        });
    }

    pub fn toggle_window_presentation(mut self: Pin<&mut Self>) {
        let visible = !*self.presentation_visible();
        let presentation_pending = visible
            && *self.omarchy_integration_enabled()
            && self.presentation_mode().to_string() == "anchored";
        self.as_mut().set_presentation_visible(visible);
        self.as_mut().set_presentation_pending(presentation_pending);
        if visible {
            let next = self.presentation_serial().wrapping_add(1);
            self.as_mut().set_presentation_serial(next);
        }
    }

    pub fn start_omarchy_ipc(self: Pin<&mut Self>) {
        // Native process fixtures share the user's session bus for Secret Service
        // access but must not register the global app service alongside the user UI.
        #[cfg(debug_assertions)]
        if std::env::var_os("OWUICHY_TEST_DISABLE_IPC").is_some() {
            return;
        }
        static IPC_STARTED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        if IPC_STARTED.set(()).is_err() {
            return;
        }
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let (sender, receiver) =
                std::sync::mpsc::channel::<crate::omarchy_ipc::PresentationMessage>();
            let receiver_thread = qt_thread.clone();
            thread::spawn(move || {
                while let Ok(message) = receiver.recv() {
                    if receiver_thread
                        .queue(move |mut backend| {
                            message.apply(|request| match request {
                                crate::omarchy_ipc::PresentationRequest::Present => {
                                    backend.as_mut().present_window();
                                }
                                crate::omarchy_ipc::PresentationRequest::Hide => {
                                    backend.as_mut().set_presentation_visible(false);
                                    backend.as_mut().set_presentation_pending(false);
                                }
                                crate::omarchy_ipc::PresentationRequest::Toggle => {
                                    if *backend.presentation_visible() {
                                        backend.as_mut().set_presentation_visible(false);
                                        backend.as_mut().set_presentation_pending(false);
                                    } else {
                                        backend.as_mut().present_window();
                                    }
                                }
                                crate::omarchy_ipc::PresentationRequest::ToggleAt { x, y } => {
                                    backend.as_mut().toggle_from_bar(x, y);
                                }
                                crate::omarchy_ipc::PresentationRequest::PopOut => {
                                    backend.as_mut().pop_out_window();
                                }
                            });
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
            if let Err(error) = crate::omarchy_ipc::start(sender) {
                eprintln!("Omarchy D-Bus IPC unavailable: {error}");
            }
        });
    }

    pub fn search_conversations(mut self: Pin<&mut Self>, query: QString) {
        let query = query.to_string();
        let qt_thread = self.qt_thread();
        if query.trim().is_empty() {
            self.as_mut().set_local_search_query(QString::default());
            self.as_mut().set_local_search_ids(QStringList::default());
            self.as_mut()
                .set_local_search_titles(QStringList::default());
            self.as_mut()
                .set_local_search_excerpts(QStringList::default());
            return;
        }

        thread::spawn(move || {
            let result = (|| {
                let path = database_file()?;
                let app = AppCore::open(path).map_err(|error| error.to_string())?;
                let results = app
                    .search_conversations(&query, 50)
                    .map_err(|error| error.to_string())?;
                Ok::<_, String>((
                    query,
                    results
                        .iter()
                        .map(|result| result.conversation_id.to_string())
                        .collect::<Vec<_>>(),
                    results
                        .iter()
                        .map(|result| result.title.clone())
                        .collect::<Vec<_>>(),
                    results
                        .iter()
                        .map(|result| result.excerpt.clone())
                        .collect::<Vec<_>>(),
                ))
            })();

            let _ = qt_thread.queue(move |mut backend| match result {
                Ok((query, ids, titles, excerpts)) => {
                    if std::env::var_os("OWUICHY_SMOKE_TEST").is_some()
                        && ids.contains(&backend.active_conversation_id().to_string())
                    {
                        println!("LOCAL_SEARCH_READY");
                    }
                    backend.as_mut().set_local_search_ids(to_qstring_list(ids));
                    backend
                        .as_mut()
                        .set_local_search_titles(to_qstring_list(titles));
                    backend
                        .as_mut()
                        .set_local_search_excerpts(to_qstring_list(excerpts));
                    backend
                        .as_mut()
                        .set_local_search_query(QString::from(query.as_str()));
                }
                Err(error) => backend.as_mut().set_status(QString::from(error.as_str())),
            });
        });
    }

    pub fn load_conversations(mut self: Pin<&mut Self>) {
        if *self.busy() {
            return;
        }
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Loading local history…"));
        let qt_thread = self.qt_thread();

        thread::spawn(move || {
            let loaded = (|| {
                let path = database_file()?;
                let mut app = AppCore::open(path).map_err(|error| error.to_string())?;
                let _ = recover_startup_generations(&mut app)?;
                let mut conversations = app
                    .list_conversations(201)
                    .map_err(|error| error.to_string())?;
                let history_has_more = conversations.len() > 200;
                conversations.truncate(200);
                let title_refresh_targets = conversations
                    .iter()
                    .filter(|conversation| conversation.title == "New conversation")
                    .filter_map(|conversation| {
                        conversation
                            .sync_instance_id
                            .as_deref()
                            .and_then(|id| Uuid::parse_str(id).ok())
                            .map(|instance_id| (instance_id, conversation.id))
                    })
                    .collect::<Vec<_>>();
                let profiles = app
                    .list_provider_profiles()
                    .map_err(|error| error.to_string())?;
                let titles = conversations
                    .iter()
                    .map(|conversation| conversation.title.clone())
                    .collect::<Vec<_>>();
                let ids = conversations
                    .iter()
                    .map(|conversation| conversation.id.to_string())
                    .collect::<Vec<_>>();
                let states = conversations
                    .iter()
                    .map(|conversation| conversation_sync_status(&app, conversation))
                    .collect::<Result<Vec<_>, _>>()?;
                let snippets = conversations
                    .iter()
                    .map(|conversation| conversation_snippet(&app, conversation.id))
                    .collect::<Vec<_>>();
                let updated_at = conversations
                    .iter()
                    .map(|conversation| conversation.updated_at_ms.to_string())
                    .collect::<Vec<_>>();
                Ok::<_, String>((
                    app,
                    titles,
                    ids,
                    states,
                    snippets,
                    updated_at,
                    profiles.into_iter().next(),
                    title_refresh_targets,
                    history_has_more,
                ))
            })();

            let (
                app,
                titles,
                ids,
                states,
                snippets,
                updated_at,
                profile,
                title_refresh_targets,
                history_has_more,
            ) = match loaded {
                Ok(loaded) => loaded,
                Err(error) => {
                    let _ = qt_thread.queue(move |mut backend| {
                        backend.as_mut().set_busy(false);
                        backend.as_mut().set_status(QString::from(error.as_str()));
                    });
                    return;
                }
            };

            let profile_for_ui = profile.clone();
            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                backend
                    .as_mut()
                    .set_conversation_titles(to_qstring_list(titles));
                backend.as_mut().set_conversation_ids(to_qstring_list(ids));
                backend
                    .as_mut()
                    .set_conversation_sync_states(to_qstring_list(states));
                backend
                    .as_mut()
                    .set_conversation_snippets(to_qstring_list(snippets));
                backend.as_mut().set_conversation_updated_at(to_qstring_list(
                    updated_at,
                ));
                backend
                    .as_mut()
                    .set_conversation_history_has_more(history_has_more);
                let recovered_generations = take_startup_recovered_generations();
                let recovery_note = (recovered_generations > 0).then(|| {
                    format!(
                        "{} interrupted response(s) recovered; partial output preserved. No prompt was replayed.",
                        recovered_generations
                    )
                });
                if let Some(profile) = profile_for_ui {
                    let profile_id = profile.id.to_string();
                    let default_model = profile.default_model.unwrap_or_default();
                    backend
                        .as_mut()
                        .set_provider_name(QString::from(profile.name.as_str()));
                    backend
                        .as_mut()
                        .set_provider_base_url(QString::from(profile.base_url.as_str()));
                    backend
                        .as_mut()
                        .set_selected_model(QString::from(default_model.as_str()));
                    backend
                        .as_mut()
                        .set_active_profile_id(QString::from(profile_id.as_str()));
                    backend
                        .as_mut()
                        .set_status(QString::from(
                            recovery_note
                                .map(|note| format!("{note} Discovering models…"))
                                .unwrap_or_else(|| {
                                    "Local history ready; discovering models…".to_owned()
                                })
                                .as_str(),
                        ));
                } else {
                    backend
                        .as_mut()
                        .set_status(QString::from(
                            recovery_note
                                .map(|note| format!("{note} Configure a provider."))
                                .unwrap_or_else(|| {
                                    "Local history ready; configure a provider".to_owned()
                                })
                                .as_str(),
                        ));
                }
            });

            if !title_refresh_targets.is_empty() {
                let refresh_qt_thread = qt_thread.clone();
                thread::spawn(move || {
                    let refreshed = (|| {
                        let mut app =
                            AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                        let runtime = tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .map_err(|error| error.to_string())?;
                        for (instance_id, conversation_id) in title_refresh_targets {
                            let _ = runtime.block_on(app.refresh_openwebui_conversation_title(
                                instance_id,
                                conversation_id,
                            ));
                        }
                        conversation_list_snapshot(&app)
                    })();
                    if let Ok(snapshot) = refreshed {
                        let _ = refresh_qt_thread.queue(move |mut backend| {
                            apply_conversation_list_snapshot(backend.as_mut(), snapshot, &[]);
                        });
                    }
                });
            }

            let Some(profile) = profile else {
                return;
            };
            let profile_id = profile.id;
            let discovery = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
                .and_then(|runtime| {
                    runtime
                        .block_on(app.discover_models(profile_id))
                        .map_err(|error| error.to_string())
                });
            let (model_names, selected_model, status) = match discovery {
                Ok(models) => {
                    let model_names = models.into_iter().map(|model| model.id).collect::<Vec<_>>();
                    let saved_model = profile.default_model.unwrap_or_default();
                    let selected_model = if model_names.contains(&saved_model) {
                        saved_model
                    } else {
                        model_names.first().cloned().unwrap_or(saved_model)
                    };
                    let status = if model_names.is_empty() {
                        "No models found at provider endpoint".to_owned()
                    } else {
                        format!("{} models discovered", model_names.len())
                    };
                    (model_names, selected_model, status)
                }
                Err(error) => (
                    Vec::new(),
                    profile.default_model.unwrap_or_default(),
                    format!("Model discovery failed: {error}"),
                ),
            };
            let _ = qt_thread.queue(move |mut backend| {
                backend
                    .as_mut()
                    .set_model_names(to_qstring_list(model_names));
                backend
                    .as_mut()
                    .set_selected_model(QString::from(selected_model.as_str()));
                backend.as_mut().set_status(QString::from(status.as_str()));
            });
        });
    }

    pub fn load_more_conversations(mut self: Pin<&mut Self>, excluded_ids: QStringList) {
        if *self.conversation_history_loading() {
            return;
        }
        let excluded_ids = match qstring_list_to_vec(&excluded_ids)
            .into_iter()
            .map(|id| {
                Uuid::parse_str(&id)
                    .map(ConversationId)
                    .map_err(|error| error.to_string())
            })
            .collect::<Result<Vec<_>, _>>()
        {
            Ok(ids) => ids,
            Err(error) => {
                self.as_mut().set_status(QString::from(error.as_str()));
                return;
            }
        };
        self.as_mut().set_conversation_history_loading(true);
        let qt_thread = self.qt_thread();

        thread::spawn(move || {
            let loaded = (|| {
                let mut app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                let mut recent = app
                    .list_conversations(201)
                    .map_err(|error| error.to_string())?;
                let mut has_more = recent.len() > 200;
                recent.truncate(200);
                let mut excluded = excluded_ids.clone();
                excluded.extend(recent.iter().map(|conversation| conversation.id));
                excluded.sort_by_key(|id| id.to_string());
                excluded.dedup();
                let mut page = app
                    .list_conversations_excluding(201, &excluded)
                    .map_err(|error| error.to_string())?;
                has_more |= page.len() > 200;
                page.truncate(200);
                let rows = recent
                    .iter()
                    .chain(page.iter())
                    .map(|conversation| {
                        Ok((
                            conversation.id.to_string(),
                            conversation.title.clone(),
                            conversation_sync_status(&app, conversation)?,
                            conversation_snippet(&app, conversation.id),
                            conversation.updated_at_ms.to_string(),
                        ))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                Ok::<_, String>((rows, has_more))
            })();

            match loaded {
                Err(error) => {
                    let _ = qt_thread.queue(move |mut backend| {
                        backend.as_mut().set_conversation_history_loading(false);
                        backend.as_mut().set_status(QString::from(error.as_str()));
                    });
                }
                Ok((fresh_rows, has_more)) => {
                    let _ = qt_thread.queue(move |mut backend| {
                        let existing = conversation_rows_from_backend(&backend);
                        let merged = merge_conversation_rows(fresh_rows, existing, &[]);
                        set_conversation_rows(backend.as_mut(), merged);
                        backend.as_mut().set_conversation_history_has_more(has_more);
                        backend.as_mut().set_conversation_history_loading(false);
                    });
                }
            }
        });
    }

    pub fn load_openwebui_settings(self: Pin<&mut Self>) {
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let loaded = (|| {
                let app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                let instances = app
                    .list_openwebui_instances()
                    .map_err(|error| error.to_string())?;
                let summaries = app
                    .list_conversations(200)
                    .map_err(|error| error.to_string())?;
                let states = summaries
                    .iter()
                    .map(|summary| conversation_sync_status(&app, summary))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok::<_, String>((instances, states))
            })();
            match loaded {
                Err(_) => {
                    let _ = qt_thread.queue(|mut backend| {
                        backend.as_mut().set_openwebui_settings_loaded(true);
                        backend
                            .as_mut()
                            .set_sync_status(QString::from("Open WebUI settings unavailable"));
                    });
                }
                Ok((instances, states)) => {
                    let names = instances
                        .iter()
                        .map(|instance| instance.name.clone())
                        .collect::<Vec<_>>();
                    let ids = instances
                        .iter()
                        .map(|instance| instance.id.to_string())
                        .collect::<Vec<_>>();
                    let urls = instances
                        .iter()
                        .map(|instance| instance.base_url.clone())
                        .collect::<Vec<_>>();
                    let worker_ids = instances
                        .iter()
                        .map(|instance| instance.id)
                        .collect::<Vec<_>>();
                    let (
                        selected_id,
                        selected_name,
                        selected_url,
                        search_available,
                        search_capability_known,
                        openwebui_model_names,
                        selected_openwebui_model,
                    ) = instances
                        .first()
                        .map(|instance| {
                            let model_names = instance.model_ids.clone();
                            let selected_model = model_names.first().cloned().unwrap_or_default();
                            let (search_available, search_capability_known) =
                                web_search_capability_state(instance.web_search);
                            (
                                instance.id.to_string(),
                                instance.name.clone(),
                                instance.base_url.clone(),
                                search_available,
                                search_capability_known,
                                model_names,
                                selected_model,
                            )
                        })
                        .unwrap_or_default();
                    let _ = qt_thread.queue(move |mut backend| {
                        backend.as_mut().set_openwebui_settings_loaded(true);
                        backend.as_mut().set_web_search_available(search_available);
                        backend
                            .as_mut()
                            .set_web_search_capability_known(search_capability_known);
                        backend
                            .as_mut()
                            .set_openwebui_model_names(to_qstring_list(openwebui_model_names));
                        backend.as_mut().set_selected_openwebui_model(QString::from(
                            selected_openwebui_model.as_str(),
                        ));
                        backend
                            .as_mut()
                            .set_openwebui_instance_names(to_qstring_list(names));
                        backend
                            .as_mut()
                            .set_openwebui_instance_ids(to_qstring_list(ids));
                        backend
                            .as_mut()
                            .set_openwebui_instance_urls(to_qstring_list(urls));
                        backend
                            .as_mut()
                            .set_active_openwebui_instance_id(QString::from(selected_id.as_str()));
                        backend
                            .as_mut()
                            .set_openwebui_instance_name(QString::from(selected_name.as_str()));
                        backend
                            .as_mut()
                            .set_openwebui_base_url(QString::from(selected_url.as_str()));
                        backend
                            .as_mut()
                            .set_conversation_sync_states(to_qstring_list(states));
                        if selected_id.is_empty() {
                            backend
                                .as_mut()
                                .set_sync_status(QString::from("Open WebUI not configured"));
                        }
                    });
                    for instance_id in worker_ids {
                        let worker_qt_thread = qt_thread.clone();
                        start_sync_worker(instance_id, move |conversation_id, state, snapshot| {
                            let _ = worker_qt_thread.queue(move |mut backend| {
                                if conversation_id == "__generation_recovery__"
                                    || conversation_id == "__sync_progress__"
                                {
                                    backend.as_mut().set_status(QString::from(state.as_str()));
                                    return;
                                }
                                if let Some(snapshot) = snapshot {
                                    apply_conversation_list_snapshot(backend.as_mut(), snapshot, &[]);
                                }
                                apply_conversation_sync_state(
                                    backend.as_mut(),
                                    &conversation_id,
                                    &state,
                                );
                                if conversation_id == "__remote_discovery__"
                                    && state == "Discovery unavailable"
                                {
                                    backend.as_mut().set_status(QString::from(
                                        "Open WebUI discovery unavailable; local history remains available",
                                    ));
                                }
                                if backend.active_conversation_id().to_string() == conversation_id {
                                    backend
                                        .as_mut()
                                        .set_sync_status(QString::from(state.as_str()));
                                    backend.as_mut().select_conversation(QString::from(
                                        conversation_id.as_str(),
                                    ));
                                }
                            });
                        });
                    }
                }
            }
        });
    }

    pub fn refresh_openwebui_capabilities(self: Pin<&mut Self>, instance_id: QString) {
        let instance_id = instance_id.to_string();
        let requested_instance_id = instance_id.clone();
        let previous_model = self.selected_openwebui_model().to_string();
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let (search_available, search_capability_known, model_names) =
                Uuid::parse_str(&instance_id)
                    .ok()
                    .and_then(|id| {
                        let app = AppCore::open(database_file().ok()?).ok()?;
                        app.list_openwebui_instances()
                            .ok()?
                            .into_iter()
                            .find(|instance| instance.id == id)
                            .map(|instance| {
                                let (search_available, search_capability_known) =
                                    web_search_capability_state(instance.web_search);
                                (
                                    search_available,
                                    search_capability_known,
                                    instance.model_ids,
                                )
                            })
                    })
                    .unwrap_or_default();
            let selected_model = if model_names.contains(&previous_model) {
                previous_model
            } else {
                model_names.first().cloned().unwrap_or_default()
            };
            let _ = qt_thread.queue(move |mut backend| {
                let active_instance_id = backend.active_openwebui_instance_id().to_string();
                if !capability_refresh_matches_selection(
                    &active_instance_id,
                    &requested_instance_id,
                ) {
                    return;
                }
                backend.as_mut().set_web_search_available(search_available);
                backend
                    .as_mut()
                    .set_web_search_capability_known(search_capability_known);
                backend
                    .as_mut()
                    .set_openwebui_model_names(to_qstring_list(model_names));
                backend
                    .as_mut()
                    .set_selected_openwebui_model(QString::from(selected_model.as_str()));
            });
        });
    }

    pub fn save_openwebui_instance(
        mut self: Pin<&mut Self>,
        name: QString,
        base_url: QString,
        auth_mode: QString,
        email: QString,
        secret: QString,
    ) {
        if *self.busy() {
            return;
        }
        let name = name.to_string();
        let base_url = base_url.to_string();
        let auth_mode = auth_mode.to_string();
        let email = email.to_string();
        let secret = secret.to_string();
        if name.trim().is_empty() || base_url.trim().is_empty() || secret.is_empty() {
            self.as_mut().set_status(QString::from(
                "Enter an Open WebUI name, URL, and credential",
            ));
            return;
        }
        let auth = if auth_mode == "Password" {
            if email.trim().is_empty() {
                self.as_mut()
                    .set_status(QString::from("Enter the account email"));
                return;
            }
            OpenWebUiAuth::Password {
                email,
                password: SecretValue::new(secret),
            }
        } else {
            OpenWebUiAuth::ApiKey(SecretValue::new(secret))
        };
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Saving Open WebUI instance…"));
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let result = (|| {
                let mut app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                let instance = app
                    .save_openwebui_instance(name, base_url, auth)
                    .map_err(|error| error.to_string())?;
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| error.to_string())?;
                runtime
                    .block_on(app.discover_openwebui_capabilities(instance.id))
                    .map_err(|error| error.to_string())?;
                let instances = app
                    .list_openwebui_instances()
                    .map_err(|error| error.to_string())?;
                let summaries = app
                    .list_conversations(200)
                    .map_err(|error| error.to_string())?;
                let states = summaries
                    .iter()
                    .map(|summary| conversation_sync_status(&app, summary))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok::<_, String>((instance.id, instances, states))
            })();
            let worker_id = result.as_ref().ok().map(|(id, _, _)| *id);
            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                match result {
                    Ok((selected_id, instances, states)) => {
                        let names = instances
                            .iter()
                            .map(|instance| instance.name.clone())
                            .collect::<Vec<_>>();
                        let ids = instances
                            .iter()
                            .map(|instance| instance.id.to_string())
                            .collect::<Vec<_>>();
                        let urls = instances
                            .iter()
                            .map(|instance| instance.base_url.clone())
                            .collect::<Vec<_>>();
                        let selected = instances.iter().find(|instance| instance.id == selected_id);
                        backend
                            .as_mut()
                            .set_openwebui_instance_names(to_qstring_list(names));
                        backend
                            .as_mut()
                            .set_openwebui_instance_ids(to_qstring_list(ids));
                        backend
                            .as_mut()
                            .set_openwebui_instance_urls(to_qstring_list(urls));
                        backend
                            .as_mut()
                            .set_active_openwebui_instance_id(QString::from(
                                selected_id.to_string().as_str(),
                            ));
                        if let Some(instance) = selected {
                            let (search_available, search_capability_known) =
                                web_search_capability_state(instance.web_search);
                            backend.as_mut().set_web_search_available(search_available);
                            backend
                                .as_mut()
                                .set_web_search_capability_known(search_capability_known);
                            backend
                                .as_mut()
                                .set_openwebui_instance_name(QString::from(instance.name.as_str()));
                            backend
                                .as_mut()
                                .set_openwebui_base_url(QString::from(instance.base_url.as_str()));
                        }
                        backend
                            .as_mut()
                            .set_conversation_sync_states(to_qstring_list(states));
                        backend
                            .as_mut()
                            .set_status(QString::from("Open WebUI connected"));
                    }
                    Err(error) => backend.as_mut().set_status(QString::from(error.as_str())),
                }
            });
            if let Some(instance_id) = worker_id {
                let worker_qt_thread = qt_thread.clone();
                start_sync_worker(instance_id, move |conversation_id, state, snapshot| {
                    let _ = worker_qt_thread.queue(move |mut backend| {
                        if conversation_id == "__generation_recovery__" {
                            backend.as_mut().set_status(QString::from(state.as_str()));
                            return;
                        }
                        if let Some(snapshot) = snapshot {
                            apply_conversation_list_snapshot(backend.as_mut(), snapshot, &[]);
                        }
                        apply_conversation_sync_state(backend.as_mut(), &conversation_id, &state);
                        if conversation_id == "__remote_discovery__"
                            && state == "Discovery unavailable"
                        {
                            backend.as_mut().set_status(QString::from(
                                "Open WebUI discovery unavailable; local history remains available",
                            ));
                        }
                        if backend.active_conversation_id().to_string() == conversation_id {
                            backend
                                .as_mut()
                                .set_sync_status(QString::from(state.as_str()));
                        }
                    });
                });
            }
        });
    }

    pub fn upload_conflict_as_new_remote(mut self: Pin<&mut Self>, conversation_id: QString) {
        let conversation_text = conversation_id.to_string();
        let Ok(conversation_uuid) = Uuid::parse_str(&conversation_text) else {
            self.as_mut()
                .set_status(QString::from("Select a conversation first"));
            return;
        };
        let Ok(instance_id) = Uuid::parse_str(&self.active_openwebui_instance_id().to_string())
        else {
            self.as_mut()
                .set_status(QString::from("Select an Open WebUI instance first"));
            return;
        };
        self.as_mut().set_sync_status(QString::from("Pending"));
        self.as_mut()
            .set_status(QString::from("Queueing a new remote copy…"));
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let result = (|| {
                let mut app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                app.upload_conflict_as_new_remote(instance_id, ConversationId(conversation_uuid))
                    .map_err(|error| error.to_string())?;
                let summaries = app
                    .list_conversations(200)
                    .map_err(|error| error.to_string())?;
                let states = summaries
                    .iter()
                    .map(|summary| conversation_sync_status(&app, summary))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok::<_, String>(states)
            })();
            let _ = qt_thread.queue(move |mut backend| match result {
                Ok(states) => {
                    backend
                        .as_mut()
                        .set_conversation_sync_states(to_qstring_list(states));
                    backend.as_mut().set_sync_status(QString::from("Pending"));
                    backend.as_mut().set_status(QString::from(
                        "New remote copy queued; the old remote copy is unchanged",
                    ));
                }
                Err(error) => {
                    backend.as_mut().set_sync_status(QString::from("Conflict"));
                    backend.as_mut().set_status(QString::from(error.as_str()));
                }
            });
        });
    }

    pub fn set_conversation_sync_policy(
        mut self: Pin<&mut Self>,
        conversation_id: QString,
        policy: QString,
    ) {
        if *self.busy() {
            return;
        }
        let policy_text = policy.to_string();
        let policy = match policy_text.as_str() {
            "Synced" => SyncPolicy::Synced,
            "Local Only" => SyncPolicy::LocalOnly,
            "Temporary" => SyncPolicy::Temporary,
            _ => {
                self.as_mut()
                    .set_status(QString::from("Unsupported sync policy"));
                return;
            }
        };
        let conversation_id = match Uuid::parse_str(&conversation_id.to_string()) {
            Ok(id) => ConversationId(id),
            Err(_) => {
                self.as_mut()
                    .set_status(QString::from("Select a conversation first"));
                return;
            }
        };
        let instance_id = Uuid::parse_str(&self.active_openwebui_instance_id().to_string()).ok();
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_sync_status(QString::from(if policy == SyncPolicy::Synced {
                "Pending"
            } else {
                "Local Only"
            }));
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let result = (|| {
                let mut app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                let conversation = app
                    .set_conversation_sync_policy(conversation_id, policy, instance_id)
                    .map_err(|error| error.to_string())?;
                let summaries = app
                    .list_conversations(200)
                    .map_err(|error| error.to_string())?;
                let states = summaries
                    .iter()
                    .map(|summary| conversation_sync_status(&app, summary))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok::<_, String>((conversation, states))
            })();
            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                match result {
                    Ok((conversation, states)) => {
                        let policy_label = match conversation.sync_policy {
                            SyncPolicy::LocalOnly => "Local Only",
                            SyncPolicy::Synced => "Synced",
                            SyncPolicy::Temporary => "Temporary",
                        };
                        let status = match conversation.sync_policy {
                            SyncPolicy::LocalOnly => "Local Only",
                            SyncPolicy::Synced => "Pending",
                            SyncPolicy::Temporary => "Temporary",
                        };
                        backend
                            .as_mut()
                            .set_sync_policy(QString::from(policy_label));
                        backend.as_mut().set_sync_status(QString::from(status));
                        backend
                            .as_mut()
                            .set_conversation_sync_states(to_qstring_list(states));
                    }
                    Err(error) => {
                        backend.as_mut().set_sync_status(QString::from("Error"));
                        backend.as_mut().set_status(QString::from(error.as_str()));
                    }
                }
            });
        });
    }

    pub fn restore_remote_deleted_conversation(mut self: Pin<&mut Self>, conversation_id: QString) {
        if *self.busy() {
            return;
        }
        let Ok(conversation_uuid) = Uuid::parse_str(&conversation_id.to_string()) else {
            self.as_mut()
                .set_status(QString::from("Select a conversation first"));
            return;
        };
        let conversation_id = ConversationId(conversation_uuid);
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Restoring local conversation…"));
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let result = (|| {
                let mut app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                let instance_id = app
                    .load_conversation(conversation_id)
                    .map_err(|error| error.to_string())?
                    .and_then(|conversation| conversation.sync_instance_id)
                    .and_then(|instance_id| Uuid::parse_str(&instance_id).ok())
                    .ok_or_else(|| {
                        "Conversation is not bound to an Open WebUI instance".to_owned()
                    })?;
                let conversation = app
                    .restore_remote_deleted_conversation(instance_id, conversation_id)
                    .map_err(|error| error.to_string())?;
                let snapshot = conversation_list_snapshot(&app)?;
                Ok::<_, String>((conversation, snapshot))
            })();
            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                match result {
                    Ok((conversation, snapshot)) => {
                        apply_conversation_list_snapshot(backend.as_mut(), snapshot, &[]);
                        if backend.active_conversation_id().to_string()
                            == conversation.id.to_string()
                        {
                            backend
                                .as_mut()
                                .set_sync_policy(QString::from("Local Only"));
                            backend
                                .as_mut()
                                .set_sync_status(QString::from("Local Only"));
                        }
                        backend.as_mut().set_status(QString::from(
                            "Restored locally. Choose Synced to upload as a new remote chat.",
                        ));
                    }
                    Err(error) => {
                        backend.as_mut().set_busy(false);
                        backend
                            .as_mut()
                            .set_sync_status(QString::from("Remote deleted"));
                        backend.as_mut().set_status(QString::from(error.as_str()));
                    }
                }
            });
        });
    }

    pub fn remove_remote_deleted_conversation(mut self: Pin<&mut Self>, conversation_id: QString) {
        if *self.busy() {
            return;
        }
        let Ok(conversation_uuid) = Uuid::parse_str(&conversation_id.to_string()) else {
            self.as_mut()
                .set_status(QString::from("Select a conversation first"));
            return;
        };
        let conversation_id = ConversationId(conversation_uuid);
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Removing local conversation…"));
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let result = (|| {
                let mut app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                let instance_id = app
                    .load_conversation(conversation_id)
                    .map_err(|error| error.to_string())?
                    .and_then(|conversation| conversation.sync_instance_id)
                    .and_then(|instance_id| Uuid::parse_str(&instance_id).ok())
                    .ok_or_else(|| {
                        "Conversation is not bound to an Open WebUI instance".to_owned()
                    })?;
                app.remove_remote_deleted_conversation(instance_id, conversation_id)
                    .map_err(|error| error.to_string())?;
                let snapshot = conversation_list_snapshot(&app)?;
                Ok::<_, String>(snapshot)
            })();
            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                match result {
                    Ok(snapshot) => {
                        apply_conversation_list_snapshot(
                            backend.as_mut(),
                            snapshot,
                            &[conversation_id],
                        );
                        if backend.active_conversation_id().to_string()
                            == conversation_id.to_string()
                        {
                            backend
                                .as_mut()
                                .set_active_conversation_id(QString::default());
                            backend.as_mut().set_message_lines(QStringList::default());
                            backend.as_mut().set_message_roles(QStringList::default());
                            backend
                                .as_mut()
                                .set_attachment_names(QStringList::default());
                            backend
                                .as_mut()
                                .set_can_navigate_previous_branch(false);
                            backend
                                .as_mut()
                                .set_can_navigate_next_branch(false);
                            backend
                                .as_mut()
                                .set_branch_navigation_label(QString::default());
                            backend.as_mut().set_sync_policy(QString::from("Local Only"));
                            backend
                                .as_mut()
                                .set_sync_status(QString::from("Local Only"));
                        }
                        backend.as_mut().set_status(QString::from(
                            "Local conversation permanently removed; the remote chat was already absent.",
                        ));
                    }
                    Err(error) => {
                        backend.as_mut().set_sync_status(QString::from("Remote deleted"));
                        backend.as_mut().set_status(QString::from(error.as_str()));
                    }
                }
            });
        });
    }

    pub fn delete_conversation(mut self: Pin<&mut Self>, conversation_id: QString) {
        if *self.busy() {
            return;
        }
        let Ok(conversation_uuid) = Uuid::parse_str(&conversation_id.to_string()) else {
            self.as_mut()
                .set_status(QString::from("Select a conversation first"));
            return;
        };
        let conversation_id = ConversationId(conversation_uuid);
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Deleting conversation…"));
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let result = (|| {
                let mut app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| error.to_string())?;
                runtime
                    .block_on(app.delete_conversation(conversation_id))
                    .map_err(|error| error.to_string())?;
                conversation_list_snapshot(&app)
            })();
            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                match result {
                    Ok(snapshot) => {
                        apply_conversation_list_snapshot(
                            backend.as_mut(),
                            snapshot,
                            &[conversation_id],
                        );
                        // Deleting the open chat drops back to the empty draft.
                        if backend.active_conversation_id().to_string()
                            == conversation_id.to_string()
                        {
                            backend.as_mut().start_draft();
                        }
                        backend
                            .as_mut()
                            .set_status(QString::from("Conversation deleted"));
                    }
                    Err(error) => {
                        backend.as_mut().set_status(QString::from(
                            format!("Could not delete the conversation: {error}").as_str(),
                        ));
                    }
                }
            });
        });
    }

    pub fn prepare_new_conversation(mut self: Pin<&mut Self>) -> bool {
        let openwebui_configured =
            Uuid::parse_str(&self.active_openwebui_instance_id().to_string()).is_ok();
        let defaults =
            new_conversation_defaults(openwebui_configured, *self.web_search_available());
        self.as_mut()
            .set_inference_route(QString::from(defaults.inference_route));
        defaults.search_enabled
    }

    /// Enters the empty "draft" state: no conversation is selected, the
    /// transcript is cleared and the route defaults for a new conversation are
    /// applied. Nothing is written to the database; the first send creates
    /// the conversation (see `create_draft_conversation`).
    pub fn start_draft(mut self: Pin<&mut Self>) {
        if *self.busy() {
            return;
        }
        self.as_mut().prepare_new_conversation();
        self.as_mut().set_active_conversation_id(QString::default());
        self.as_mut().set_message_lines(QStringList::default());
        self.as_mut().set_message_roles(QStringList::default());
        self.as_mut().set_streaming_text(QString::default());
        self.as_mut().set_attachment_names(QStringList::default());
        self.as_mut().set_attachment_status(QString::default());
        self.as_mut().set_edit_source_message_id(QString::default());
        self.as_mut().set_edit_draft(QString::default());
        self.as_mut().set_failed_draft(QString::default());
        self.as_mut()
            .set_regeneration_source_message_id(QString::default());
        self.as_mut().set_can_navigate_previous_branch(false);
        self.as_mut().set_can_navigate_next_branch(false);
        self.as_mut()
            .set_branch_navigation_label(QString::default());
        self.as_mut().set_sync_policy(QString::from("Local Only"));
        self.as_mut().set_sync_status(QString::from("Local Only"));
        self.as_mut().set_status(QString::from(
            "Ready. Your first message starts a new conversation.",
        ));
    }

    pub fn create_conversation(mut self: Pin<&mut Self>, title: QString) {
        if *self.busy() {
            return;
        }
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Creating conversation…"));
        let qt_thread = self.qt_thread();
        let title = title.to_string();
        let openwebui_instance_id =
            Uuid::parse_str(&self.active_openwebui_instance_id().to_string()).ok();
        let web_search_available = *self.web_search_available();

        thread::spawn(move || {
            let result = (|| {
                let path = database_file()?;
                let mut app = AppCore::open(path).map_err(|error| error.to_string())?;
                let conversation = app
                    .create_conversation(title)
                    .map_err(|error| error.to_string())?;
                let defaults = new_conversation_defaults(
                    openwebui_instance_id.is_some(),
                    web_search_available,
                );
                let conversation = if let Some(instance_id) = openwebui_instance_id {
                    app.set_conversation_sync_policy(
                        conversation.id,
                        defaults.sync_policy,
                        Some(instance_id),
                    )
                    .map_err(|error| error.to_string())?
                } else {
                    conversation
                };
                let summaries = app
                    .list_conversations(200)
                    .map_err(|error| error.to_string())?;
                let states = summaries
                    .iter()
                    .map(|summary| conversation_sync_status(&app, summary))
                    .collect::<Result<Vec<_>, _>>()?;
                let titles = summaries
                    .iter()
                    .map(|summary| summary.title.clone())
                    .collect::<Vec<_>>();
                let ids = summaries
                    .iter()
                    .map(|summary| summary.id.to_string())
                    .collect::<Vec<_>>();
                let active_index = summaries
                    .iter()
                    .position(|summary| summary.id == conversation.id)
                    .ok_or_else(|| "created conversation is missing from history".to_owned())?;
                let sync_status = states[active_index].clone();
                let snippets = summaries
                    .iter()
                    .map(|summary| conversation_snippet(&app, summary.id))
                    .collect::<Vec<_>>();
                let policy = match conversation.sync_policy {
                    SyncPolicy::LocalOnly => "Local Only",
                    SyncPolicy::Synced => "Synced",
                    SyncPolicy::Temporary => "Temporary",
                };
                Ok::<_, String>((
                    conversation.id.to_string(),
                    titles,
                    ids,
                    states,
                    snippets,
                    summaries
                        .iter()
                        .map(|summary| summary.updated_at_ms.to_string())
                        .collect::<Vec<_>>(),
                    policy.to_owned(),
                    sync_status,
                ))
            })();

            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                match result {
                    Ok((
                        conversation_id,
                        titles,
                        ids,
                        states,
                        snippets,
                        updated_at,
                        policy,
                        sync_status,
                    )) => {
                        backend
                            .as_mut()
                            .set_conversation_titles(to_qstring_list(titles));
                        backend.as_mut().set_conversation_ids(to_qstring_list(ids));
                        backend
                            .as_mut()
                            .set_conversation_sync_states(to_qstring_list(states));
                        backend
                            .as_mut()
                            .set_conversation_snippets(to_qstring_list(snippets));
                        backend
                            .as_mut()
                            .set_conversation_updated_at(to_qstring_list(updated_at));
                        backend
                            .as_mut()
                            .set_active_conversation_id(QString::from(conversation_id.as_str()));
                        backend.as_mut().set_message_lines(QStringList::default());
                        backend.as_mut().set_message_roles(QStringList::default());
                        backend
                            .as_mut()
                            .set_attachment_names(QStringList::default());
                        backend.as_mut().set_attachment_status(QString::default());
                        backend.as_mut().set_can_navigate_previous_branch(false);
                        backend.as_mut().set_can_navigate_next_branch(false);
                        backend
                            .as_mut()
                            .set_branch_navigation_label(QString::default());
                        backend
                            .as_mut()
                            .set_sync_policy(QString::from(policy.as_str()));
                        backend
                            .as_mut()
                            .set_sync_status(QString::from(sync_status.as_str()));
                        backend
                            .as_mut()
                            .set_status(QString::from("Conversation created"));
                        if std::env::var_os("OWUICHY_SMOKE_TEST").is_some() {
                            println!("LOCAL_HISTORY_READY");
                        }
                    }
                    Err(error) => backend.as_mut().set_status(QString::from(error.as_str())),
                }
            });
        });
    }

    pub fn rename_conversation(mut self: Pin<&mut Self>, conversation_id: QString, title: QString) {
        if *self.busy() {
            return;
        }
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Renaming conversation…"));
        let qt_thread = self.qt_thread();
        let conversation_id = conversation_id.to_string();
        let title = title.to_string();

        thread::spawn(move || {
            let result = (|| {
                let id = Uuid::parse_str(&conversation_id).map_err(|error| error.to_string())?;
                let path = database_file()?;
                let mut app = AppCore::open(path).map_err(|error| error.to_string())?;
                app.rename_conversation(ConversationId(id), &title)
                    .map_err(|error| error.to_string())?;
                let summaries = app
                    .list_conversations(200)
                    .map_err(|error| error.to_string())?;
                let titles = summaries
                    .iter()
                    .map(|summary| summary.title.clone())
                    .collect::<Vec<_>>();
                let ids = summaries
                    .iter()
                    .map(|summary| summary.id.to_string())
                    .collect::<Vec<_>>();
                let snippets = summaries
                    .iter()
                    .map(|summary| conversation_snippet(&app, summary.id))
                    .collect::<Vec<_>>();
                let updated_at = summaries
                    .iter()
                    .map(|summary| summary.updated_at_ms.to_string())
                    .collect::<Vec<_>>();
                Ok::<_, String>((titles, ids, snippets, updated_at))
            })();

            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                match result {
                    Ok((titles, ids, snippets, updated_at)) => {
                        backend
                            .as_mut()
                            .set_conversation_updated_at(to_qstring_list(updated_at));
                        backend
                            .as_mut()
                            .set_conversation_titles(to_qstring_list(titles));
                        backend.as_mut().set_conversation_ids(to_qstring_list(ids));
                        backend
                            .as_mut()
                            .set_conversation_snippets(to_qstring_list(snippets));
                        backend
                            .as_mut()
                            .set_status(QString::from("Conversation renamed"));
                    }
                    Err(error) => backend.as_mut().set_status(QString::from(error.as_str())),
                }
            });
        });
    }

    pub fn select_conversation(mut self: Pin<&mut Self>, conversation_id: QString) {
        if *self.busy() {
            return;
        }
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Loading conversation…"));
        let qt_thread = self.qt_thread();
        let conversation_id = conversation_id.to_string();

        thread::spawn(move || {
            let result = (|| {
                let uuid = Uuid::parse_str(&conversation_id).map_err(|error| error.to_string())?;
                let path = database_file()?;
                let app = AppCore::open(path).map_err(|error| error.to_string())?;
                let conversation = app
                    .load_conversation(ConversationId(uuid))
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| "conversation not found".to_owned())?;
                let lines = render_active_branch(&conversation);
                let roles = active_branch_roles(&conversation);
                let attachment_names = pending_text_attachment_names(conversation.id);
                let summary = ConversationSummary {
                    id: conversation.id,
                    title: conversation.title.clone(),
                    updated_at_ms: conversation.updated_at_ms,
                    sync_policy: conversation.sync_policy,
                    sync_instance_id: conversation.sync_instance_id.clone(),
                };
                let sync_status = conversation_sync_status(&app, &summary)?;
                let branch_navigation =
                    branch_navigation_display(conversation.branch_navigation_state());
                let policy = match conversation.sync_policy {
                    SyncPolicy::LocalOnly => "Local Only",
                    SyncPolicy::Synced => "Synced",
                    SyncPolicy::Temporary => "Temporary",
                };
                Ok::<_, String>((
                    conversation_id,
                    lines,
                    roles,
                    attachment_names,
                    policy.to_owned(),
                    sync_status,
                    branch_navigation,
                ))
            })();

            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                match result {
                    Ok((
                        conversation_id,
                        lines,
                        roles,
                        attachment_names,
                        policy,
                        sync_status,
                        branch_navigation,
                    )) => {
                        backend
                            .as_mut()
                            .set_active_conversation_id(QString::from(conversation_id.as_str()));
                        backend.as_mut().set_message_lines(to_qstring_list(lines));
                        backend.as_mut().set_message_roles(to_qstring_list(roles));
                        backend
                            .as_mut()
                            .set_attachment_names(to_qstring_list(attachment_names));
                        backend.as_mut().set_attachment_status(QString::default());
                        backend
                            .as_mut()
                            .set_can_navigate_previous_branch(branch_navigation.0);
                        backend
                            .as_mut()
                            .set_can_navigate_next_branch(branch_navigation.1);
                        backend.as_mut().set_branch_navigation_label(QString::from(
                            branch_navigation.2.as_str(),
                        ));
                        backend
                            .as_mut()
                            .set_sync_policy(QString::from(policy.as_str()));
                        backend
                            .as_mut()
                            .set_sync_status(QString::from(sync_status.as_str()));
                        backend.as_mut().set_status(QString::from("Ready"));
                    }
                    Err(error) => backend.as_mut().set_status(QString::from(error.as_str())),
                }
            });
        });
    }

    pub fn save_composer_draft(mut self: Pin<&mut Self>, conversation_id: QString, text: QString) {
        let result = Uuid::parse_str(&conversation_id.to_string())
            .map(ConversationId)
            .map_err(|error| error.to_string())
            .and_then(|id| {
                let mut app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                app.save_composer_draft(id, &text.to_string())
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = result {
            self.as_mut().set_status(QString::from(error.as_str()));
        }
    }

    pub fn load_composer_draft(mut self: Pin<&mut Self>, conversation_id: QString) -> QString {
        let result = Uuid::parse_str(&conversation_id.to_string())
            .map(ConversationId)
            .map_err(|error| error.to_string())
            .and_then(|id| {
                let app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                app.composer_draft(id).map_err(|error| error.to_string())
            });
        match result {
            Ok(Some(text)) => QString::from(text.as_str()),
            Ok(None) => QString::default(),
            Err(error) => {
                self.as_mut().set_status(QString::from(error.as_str()));
                QString::default()
            }
        }
    }

    pub fn clear_composer_draft(mut self: Pin<&mut Self>, conversation_id: QString) {
        let result = Uuid::parse_str(&conversation_id.to_string())
            .map(ConversationId)
            .map_err(|error| error.to_string())
            .and_then(|id| {
                let mut app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                app.clear_composer_draft(id)
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = result {
            self.as_mut().set_status(QString::from(error.as_str()));
        }
    }

    pub fn add_text_attachment(mut self: Pin<&mut Self>, path: QString) {
        if *self.busy() {
            return;
        }
        let conversation_id_text = self.active_conversation_id().to_string();
        let Ok(conversation_uuid) = Uuid::parse_str(&conversation_id_text) else {
            self.as_mut()
                .set_attachment_status(QString::from("Select a conversation first"));
            return;
        };
        let path = PathBuf::from(path.to_string());
        let qt_thread = self.qt_thread();
        self.as_mut()
            .set_attachment_status(QString::from("Reading text attachment…"));
        thread::spawn(move || {
            let result = read_text_attachment(&path).and_then(|attachment| {
                stage_text_attachment(ConversationId(conversation_uuid), attachment)
            });
            let _ = qt_thread.queue(move |mut backend| {
                if backend.active_conversation_id().to_string() != conversation_id_text {
                    return;
                }
                match result {
                    Ok(names) => {
                        backend
                            .as_mut()
                            .set_attachment_names(to_qstring_list(names));
                        backend
                            .as_mut()
                            .set_attachment_status(QString::from("Text attachment staged"));
                    }
                    Err(error) => backend
                        .as_mut()
                        .set_attachment_status(QString::from(error.as_str())),
                }
            });
        });
    }

    pub fn clear_text_attachments(mut self: Pin<&mut Self>) {
        let conversation_id = self.active_conversation_id().to_string();
        if let Ok(id) = Uuid::parse_str(&conversation_id) {
            clear_pending_text_attachments(ConversationId(id));
        }
        self.as_mut().set_attachment_names(QStringList::default());
        self.as_mut()
            .set_attachment_status(QString::from("Staged attachments cleared"));
    }

    pub fn prepare_user_edit(mut self: Pin<&mut Self>, message_index: i32) {
        if *self.busy() {
            return;
        }
        let conversation_id = self.active_conversation_id().to_string();
        let Ok(conversation_uuid) = Uuid::parse_str(&conversation_id) else {
            self.as_mut()
                .set_status(QString::from("Select a conversation first"));
            return;
        };
        if message_index < 0 {
            return;
        }
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Loading edit draft…"));
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let result = (|| {
                let app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                let conversation = app
                    .load_conversation(ConversationId(conversation_uuid))
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| "conversation not found".to_owned())?;
                let message = active_branch_messages(&conversation)
                    .get(message_index as usize)
                    .copied()
                    .ok_or_else(|| "message is no longer on the active branch".to_owned())?;
                if message.role != MessageRole::User {
                    return Err("only user turns can be edited".to_owned());
                }
                let draft = message
                    .content_blocks
                    .iter()
                    .filter_map(|block| match block {
                        ContentBlock::Text(text) => Some(text.as_str()),
                        ContentBlock::Attachment(_)
                        | ContentBlock::Reasoning(_)
                        | ContentBlock::Source(_) => None,
                    })
                    .collect::<String>();
                Ok::<_, String>((message.id.to_string(), draft))
            })();
            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                match result {
                    Ok((message_id, draft)) => {
                        backend
                            .as_mut()
                            .set_edit_source_message_id(QString::from(message_id.as_str()));
                        backend
                            .as_mut()
                            .set_edit_draft(QString::from(draft.as_str()));
                        backend
                            .as_mut()
                            .set_status(QString::from("Editing creates an alternate branch"));
                    }
                    Err(error) => backend.as_mut().set_status(QString::from(error.as_str())),
                }
            });
        });
    }

    pub fn prepare_assistant_regeneration(
        mut self: Pin<&mut Self>,
        message_index: i32,
        search_enabled: bool,
        openwebui_mode: bool,
    ) {
        if *self.busy() || message_index < 0 {
            return;
        }
        let conversation_id = self.active_conversation_id().to_string();
        let Ok(conversation_uuid) = Uuid::parse_str(&conversation_id) else {
            self.as_mut()
                .set_status(QString::from("Select a conversation first"));
            return;
        };
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Preparing regeneration…"));
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let result = (|| {
                let app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                let conversation = app
                    .load_conversation(ConversationId(conversation_uuid))
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| "conversation not found".to_owned())?;
                let message = active_branch_messages(&conversation)
                    .get(message_index as usize)
                    .copied()
                    .ok_or_else(|| "message is no longer on the active branch".to_owned())?;
                if message.role != MessageRole::Assistant {
                    return Err("only assistant responses can be regenerated".to_owned());
                }
                app.regeneration_parent(&conversation, message.id)
                    .map_err(|error| error.to_string())?;
                Ok::<_, String>(message.id.to_string())
            })();
            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                match result {
                    Ok(message_id) => {
                        backend
                            .as_mut()
                            .set_regeneration_source_message_id(QString::from(message_id.as_str()));
                        backend.as_mut().send_message(
                            QString::default(),
                            search_enabled,
                            openwebui_mode,
                            true,
                        );
                    }
                    Err(error) => backend.as_mut().set_status(QString::from(error.as_str())),
                }
            });
        });
    }

    pub fn navigate_active_branch(mut self: Pin<&mut Self>, direction: i32) {
        if *self.busy() {
            return;
        }
        let conversation_id = self.active_conversation_id().to_string();
        let Ok(conversation_uuid) = Uuid::parse_str(&conversation_id) else {
            self.as_mut()
                .set_status(QString::from("Select a conversation first"));
            return;
        };
        self.as_mut().set_busy(true);
        self.as_mut().set_status(QString::from("Switching branch…"));
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let result = (|| {
                let mut app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                let Some((conversation, position)) = app
                    .navigate_active_branch(ConversationId(conversation_uuid), direction)
                    .map_err(|error| error.to_string())?
                else {
                    return Ok::<_, String>(None);
                };
                let summary = ConversationSummary {
                    id: conversation.id,
                    title: conversation.title.clone(),
                    updated_at_ms: conversation.updated_at_ms,
                    sync_policy: conversation.sync_policy,
                    sync_instance_id: conversation.sync_instance_id.clone(),
                };
                let sync_status = conversation_sync_status(&app, &summary)?;
                let roles = active_branch_roles(&conversation);
                Ok(Some((
                    render_active_branch(&conversation),
                    roles,
                    branch_navigation_display(Some(position)),
                    sync_status,
                )))
            })();
            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                match result {
                    Ok(Some((lines, roles, navigation, sync_status))) => {
                        backend.as_mut().set_message_lines(to_qstring_list(lines));
                        backend.as_mut().set_message_roles(to_qstring_list(roles));
                        backend
                            .as_mut()
                            .set_can_navigate_previous_branch(navigation.0);
                        backend.as_mut().set_can_navigate_next_branch(navigation.1);
                        backend
                            .as_mut()
                            .set_branch_navigation_label(QString::from(navigation.2.as_str()));
                        backend
                            .as_mut()
                            .set_sync_status(QString::from(sync_status.as_str()));
                        backend
                            .as_mut()
                            .set_status(QString::from("Alternative response selected"));
                    }
                    Ok(None) => backend
                        .as_mut()
                        .set_status(QString::from("No alternate response")),
                    Err(error) => backend.as_mut().set_status(QString::from(error.as_str())),
                }
            });
        });
    }

    pub fn navigate_branch_at_message(
        mut self: Pin<&mut Self>,
        message_index: i32,
        direction: i32,
    ) {
        if *self.busy() || message_index < 0 {
            return;
        }
        let conversation_id = self.active_conversation_id().to_string();
        let Ok(conversation_uuid) = Uuid::parse_str(&conversation_id) else {
            self.as_mut()
                .set_status(QString::from("Select a conversation first"));
            return;
        };
        self.as_mut().set_busy(true);
        self.as_mut().set_status(QString::from("Switching branch…"));
        let qt_thread = self.qt_thread();
        thread::spawn(move || {
            let result = (|| {
                let mut app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                let Some((conversation, position)) = app
                    .navigate_branch_at_index(
                        ConversationId(conversation_uuid),
                        message_index as usize,
                        direction,
                    )
                    .map_err(|error| error.to_string())?
                else {
                    return Ok::<_, String>(None);
                };
                let summary = ConversationSummary {
                    id: conversation.id,
                    title: conversation.title.clone(),
                    updated_at_ms: conversation.updated_at_ms,
                    sync_policy: conversation.sync_policy,
                    sync_instance_id: conversation.sync_instance_id.clone(),
                };
                let sync_status = conversation_sync_status(&app, &summary)?;
                let roles = active_branch_roles(&conversation);
                Ok(Some((
                    render_active_branch(&conversation),
                    roles,
                    branch_navigation_display(Some(position)),
                    sync_status,
                )))
            })();
            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                match result {
                    Ok(Some((lines, roles, navigation, sync_status))) => {
                        backend.as_mut().set_message_lines(to_qstring_list(lines));
                        backend.as_mut().set_message_roles(to_qstring_list(roles));
                        backend
                            .as_mut()
                            .set_can_navigate_previous_branch(navigation.0);
                        backend.as_mut().set_can_navigate_next_branch(navigation.1);
                        backend
                            .as_mut()
                            .set_branch_navigation_label(QString::from(navigation.2.as_str()));
                        backend
                            .as_mut()
                            .set_sync_status(QString::from(sync_status.as_str()));
                        backend
                            .as_mut()
                            .set_status(QString::from("Alternative response selected"));
                    }
                    Ok(None) => backend
                        .as_mut()
                        .set_status(QString::from("No alternate response")),
                    Err(error) => backend.as_mut().set_status(QString::from(error.as_str())),
                }
            });
        });
    }

    pub fn can_navigate_branch_at_message(
        self: Pin<&mut Self>,
        message_index: i32,
        direction: i32,
    ) -> bool {
        if message_index < 0 || !matches!(direction, -1 | 1) {
            return false;
        }
        let Ok(conversation_uuid) = Uuid::parse_str(&self.active_conversation_id().to_string())
        else {
            return false;
        };
        let Ok(path) = database_file() else {
            return false;
        };
        AppCore::open(&path)
            .and_then(|app| {
                app.can_navigate_branch_at_index(
                    ConversationId(conversation_uuid),
                    message_index as usize,
                    direction,
                )
            })
            .unwrap_or(false)
    }

    pub fn cancel_generation(mut self: Pin<&mut Self>) {
        if !*self.can_cancel() {
            return;
        }
        if let Some(sender) = ACTIVE_CANCEL
            .get_or_init(|| Mutex::new(None))
            .lock()
            .expect("generation cancel mutex poisoned")
            .as_ref()
        {
            let _ = sender.send(true);
        }
        self.as_mut().set_can_cancel(false);
        self.as_mut()
            .set_status(QString::from("Stopping generation…"));
    }

    /// Creates the conversation for a first message sent from the empty startup
    /// draft, applying the same route defaults as the + button. A plain SQLite
    /// insert, so it runs inline on the Qt thread and the caller continues
    /// straight into the send with the new id.
    fn create_draft_conversation(
        openwebui_instance_id: Option<Uuid>,
        web_search_available: bool,
    ) -> Result<Conversation, String> {
        let mut app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
        let conversation = app
            .create_conversation("New conversation".to_owned())
            .map_err(|error| error.to_string())?;
        let defaults =
            new_conversation_defaults(openwebui_instance_id.is_some(), web_search_available);
        let conversation = if let Some(instance_id) = openwebui_instance_id {
            app.set_conversation_sync_policy(
                conversation.id,
                defaults.sync_policy,
                Some(instance_id),
            )
            .map_err(|error| error.to_string())?
        } else {
            conversation
        };
        Ok(conversation)
    }

    fn sync_policy_label(policy: SyncPolicy) -> &'static str {
        match policy {
            SyncPolicy::LocalOnly => "Local Only",
            SyncPolicy::Synced => "Synced",
            SyncPolicy::Temporary => "Temporary",
        }
    }

    pub fn send_message(
        mut self: Pin<&mut Self>,
        text: QString,
        search_enabled: bool,
        openwebui_mode: bool,
        regenerate_enabled: bool,
    ) {
        let text = text.to_string();
        let retry_draft = text.clone();
        if *self.busy() {
            return;
        }
        let conversation_id = self.active_conversation_id().to_string();
        let profile_id = self.active_profile_id().to_string();
        let openwebui_instance_id = self.active_openwebui_instance_id().to_string();
        let selected_openwebui_model = self.selected_openwebui_model().to_string();
        let edit_source_message_id = self.edit_source_message_id().to_string();
        let regeneration_source_message_id = self.regeneration_source_message_id().to_string();
        // A fresh window opens on a draft: no conversation row exists until the
        // first message is sent, so history never fills with empty chats. The
        // send creates it here, with the same defaults the + button would apply.
        let draft_conversation = conversation_id.is_empty()
            && edit_source_message_id.is_empty()
            && regeneration_source_message_id.is_empty()
            && !text.trim().is_empty();
        let has_attachments = Uuid::parse_str(&conversation_id)
            .ok()
            .is_some_and(|id| has_pending_text_attachments(ConversationId(id)));
        if text.trim().is_empty()
            && !has_attachments
            && edit_source_message_id.is_empty()
            && !regenerate_enabled
        {
            return;
        }
        if regenerate_enabled && regeneration_source_message_id.is_empty() {
            self.as_mut()
                .set_status(QString::from("Select an assistant response to regenerate"));
            return;
        }
        let use_openwebui = search_enabled || openwebui_mode;
        let conversation_id = if draft_conversation {
            let openwebui_instance = Uuid::parse_str(&openwebui_instance_id).ok();
            let created =
                Self::create_draft_conversation(openwebui_instance, *self.web_search_available());
            match created {
                Ok(conversation) => {
                    let id = conversation.id.to_string();
                    self.as_mut()
                        .set_active_conversation_id(QString::from(id.as_str()));
                    self.as_mut()
                        .set_sync_policy(QString::from(Self::sync_policy_label(
                            conversation.sync_policy,
                        )));
                    self.as_mut()
                        .set_sync_status(QString::from(Self::sync_policy_label(
                            conversation.sync_policy,
                        )));
                    id
                }
                Err(error) => {
                    self.as_mut().set_status(QString::from(error.as_str()));
                    return;
                }
            }
        } else {
            conversation_id
        };
        let title_refresh_target = use_openwebui
            .then(|| {
                Uuid::parse_str(&openwebui_instance_id)
                    .ok()
                    .zip(Uuid::parse_str(&conversation_id).ok())
            })
            .flatten();
        if conversation_id.is_empty()
            || (use_openwebui && openwebui_instance_id.is_empty())
            || (!use_openwebui && profile_id.is_empty())
        {
            self.as_mut().set_status(QString::from(
                "Select a conversation and the required inference route",
            ));
            return;
        }
        let selected_model = self.selected_model().to_string();
        self.as_mut().set_edit_source_message_id(QString::default());
        self.as_mut().set_edit_draft(QString::default());
        self.as_mut().set_failed_draft(QString::default());
        self.as_mut()
            .set_regeneration_source_message_id(QString::default());
        let (cancel_sender, cancel_receiver) = tokio::sync::watch::channel(false);
        *ACTIVE_CANCEL
            .get_or_init(|| Mutex::new(None))
            .lock()
            .expect("generation cancel mutex poisoned") = Some(cancel_sender);
        self.as_mut().set_can_cancel(!use_openwebui);
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Saving message and connecting…"));
        let qt_thread = self.qt_thread();

        thread::spawn(move || {
            let mut cancel_receiver = cancel_receiver;
            let mut persisted_user_message_id = None;
            let mut persisted_assistant_message_id = None;
            let result = (|| {
                let conversation_uuid =
                    Uuid::parse_str(&conversation_id).map_err(|error| error.to_string())?;
                let profile_uuid = if use_openwebui {
                    None
                } else {
                    Some(Uuid::parse_str(&profile_id).map_err(|error| error.to_string())?)
                };
                let mut app = AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                let mut conversation = app
                    .load_conversation(ConversationId(conversation_uuid))
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| "conversation not found".to_owned())?;
                let active_parent = conversation.active_message_id;
                let staged_attachments = if regenerate_enabled {
                    Vec::new()
                } else {
                    pending_text_attachments(conversation.id)
                };
                let has_staged_attachments = !staged_attachments.is_empty();
                let user_message_id = if regenerate_enabled {
                    let source_id = MessageId(
                        Uuid::parse_str(&regeneration_source_message_id)
                            .map_err(|error| error.to_string())?,
                    );
                    let parent = app
                        .regeneration_parent(&conversation, source_id)
                        .map_err(|error| error.to_string())?;
                    conversation.active_message_id = Some(parent);
                    Ok(parent)
                } else if edit_source_message_id.is_empty() {
                    let mut blocks = vec![ContentBlock::Text(text.clone())];
                    blocks.extend(staged_attachments.into_iter().map(ContentBlock::Attachment));
                    app.append_message(
                        &mut conversation,
                        active_parent,
                        MessageRole::User,
                        blocks,
                        None,
                        None,
                    )
                } else {
                    let source_id = MessageId(
                        Uuid::parse_str(&edit_source_message_id)
                            .map_err(|error| error.to_string())?,
                    );
                    app.append_edited_user_message(
                        &mut conversation,
                        source_id,
                        text,
                        staged_attachments,
                    )
                }
                .map_err(|error| error.to_string())?;
                persisted_user_message_id = Some(user_message_id);
                if has_staged_attachments {
                    clear_pending_text_attachments(conversation.id);
                }
                let user_lines = render_active_branch(&conversation);
                let user_roles = active_branch_roles(&conversation);
                let attachment_names = pending_text_attachment_names(conversation.id);
                let route_status = if regenerate_enabled {
                    "Regenerating response…"
                } else if search_enabled {
                    "Preparing Open WebUI Search…"
                } else if openwebui_mode {
                    "Requesting Open WebUI completion…"
                } else {
                    "Requesting direct completion…"
                };
                let _ = qt_thread.queue(move |mut backend| {
                    backend
                        .as_mut()
                        .set_message_lines(to_qstring_list(user_lines));
                    backend
                        .as_mut()
                        .set_message_roles(to_qstring_list(user_roles));
                    backend
                        .as_mut()
                        .set_attachment_names(to_qstring_list(attachment_names));
                    backend.as_mut().set_attachment_status(QString::default());
                    backend.as_mut().set_status(QString::from(route_status));
                });

                if use_openwebui {
                    let instance_uuid = Uuid::parse_str(&openwebui_instance_id)
                        .map_err(|error| error.to_string())?;
                    let remote_assistant_id = Uuid::new_v4();
                    let session_id = Uuid::new_v4();
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(|error| error.to_string())?;
                    let generation_owner = current_generation_owner()?;
                    let assistant_message_id = app
                        .append_openwebui_assistant_placeholder(
                            &mut conversation,
                            Some(user_message_id),
                            instance_uuid,
                            remote_assistant_id,
                        )
                        .map_err(|error| error.to_string())?;
                    app.start_generation(
                        &mut conversation,
                        assistant_message_id,
                        GenerationRoute::OpenWebUi,
                        &generation_owner,
                    )
                    .map_err(|error| error.to_string())?;
                    persisted_assistant_message_id = Some(assistant_message_id);
                    let started_lines = render_active_branch(&conversation);
                    let started_roles = active_branch_roles(&conversation);
                    let _ = qt_thread.queue(move |mut backend| {
                        backend
                            .as_mut()
                            .set_message_lines(to_qstring_list(started_lines));
                        backend
                            .as_mut()
                            .set_message_roles(to_qstring_list(started_roles));
                    });
                    let request_messages = active_branch_openwebui_messages(&conversation);
                    let stream_result = if search_enabled {
                        runtime.block_on(app.start_openwebui_search(
                            instance_uuid,
                            ConversationId(conversation_uuid),
                            &selected_openwebui_model,
                            remote_assistant_id,
                            session_id,
                            request_messages,
                        ))
                    } else {
                        runtime.block_on(app.start_openwebui_chat(
                            instance_uuid,
                            ConversationId(conversation_uuid),
                            &selected_openwebui_model,
                            remote_assistant_id,
                            session_id,
                            request_messages,
                        ))
                    };
                    let mut stream = stream_result.map_err(|error| error.to_string())?;
                    let _ = qt_thread.queue(|mut backend| backend.as_mut().set_can_cancel(true));
                    conversation = app
                        .load_conversation(ConversationId(conversation_uuid))
                        .map_err(|error| error.to_string())?
                        .ok_or_else(|| "conversation not found after sync".to_owned())?;
                    let remote_chat_id = conversation
                        .remote_mappings
                        .get(&instance_uuid.to_string())
                        .cloned()
                        .ok_or_else(|| "Open WebUI chat mapping is missing".to_owned())?;
                    let mut content = String::new();
                    let mut cancelled = false;
                    let mut cadence = StreamUpdateCadence::new(Instant::now());
                    let mut stream_error = None;
                    runtime.block_on(async {
                        loop {
                            let next = match next_or_cancel_or_deadline(
                                &mut stream,
                                &mut cancel_receiver,
                                cadence.next_deadline(),
                            )
                            .await
                            {
                                StreamWait::Deadline => {
                                    let now = Instant::now();
                                    if cadence.should_persist(now) {
                                        app.update_openwebui_assistant_content(
                                            &mut conversation,
                                            assistant_message_id,
                                            instance_uuid,
                                            content.clone(),
                                        )
                                        .map_err(|error| error.to_string())?;
                                        cadence.mark_persisted(now);
                                    }
                                    if cadence.should_publish_ui(now) {
                                        let partial = content.clone();
                                        let _ = qt_thread.queue(move |mut backend| {
                                            backend.as_mut().set_streaming_text(QString::from(
                                                partial.as_str(),
                                            ));
                                        });
                                        cadence.mark_ui_published(now);
                                    }
                                    continue;
                                }
                                StreamWait::Item(next) => next,
                            };
                            let Some(next) = next else {
                                cancelled = *cancel_receiver.borrow();
                                break;
                            };
                            let delta = match next {
                                Ok(delta) => delta,
                                Err(error) => {
                                    stream_error = Some(error.to_string());
                                    break;
                                }
                            };
                            if let Some(text) = delta.content {
                                if delta.replace {
                                    content = text;
                                } else {
                                    content.push_str(&text);
                                }
                                cadence.record_update();
                                let now = Instant::now();
                                if cadence.should_persist(now) {
                                    app.update_openwebui_assistant_content(
                                        &mut conversation,
                                        assistant_message_id,
                                        instance_uuid,
                                        content.clone(),
                                    )
                                    .map_err(|error| error.to_string())?;
                                    cadence.mark_persisted(now);
                                }
                                if cadence.should_publish_ui(now) {
                                    let partial = content.clone();
                                    let _ = qt_thread.queue(move |mut backend| {
                                        backend
                                            .as_mut()
                                            .set_streaming_text(QString::from(partial.as_str()));
                                    });
                                    cadence.mark_ui_published(now);
                                }
                            }
                        }
                        Ok::<(), String>(())
                    })?;
                    if cadence.has_pending_flush() {
                        app.update_openwebui_assistant_content(
                            &mut conversation,
                            assistant_message_id,
                            instance_uuid,
                            content.clone(),
                        )
                        .map_err(|error| error.to_string())?;
                        cadence.mark_persisted(Instant::now());
                    }
                    if cadence.has_pending_ui() {
                        let partial = content.clone();
                        let _ = qt_thread.queue(move |mut backend| {
                            backend
                                .as_mut()
                                .set_streaming_text(QString::from(partial.as_str()));
                        });
                        cadence.mark_ui_published(Instant::now());
                    }
                    if let Some(error) = stream_error {
                        return Err(error);
                    }
                    if cancelled {
                        cancelled = runtime
                            .block_on(app.stop_openwebui_chat_task(
                                instance_uuid,
                                ConversationId(conversation_uuid),
                            ))
                            .map_err(|error| error.to_string())?;
                    }
                    conversation = runtime
                        .block_on(app.import_openwebui_chat(instance_uuid, &remote_chat_id))
                        .map_err(|error| error.to_string())?;
                    app.complete_openwebui_assistant_placeholder(
                        &mut conversation,
                        assistant_message_id,
                        instance_uuid,
                    )
                    .map_err(|error| error.to_string())?;
                    let snapshot = conversation_list_snapshot(&app)?;
                    app.finish_generation(
                        &mut conversation,
                        assistant_message_id,
                        if cancelled {
                            GenerationState::Cancelled
                        } else {
                            GenerationState::Completed
                        },
                    )
                    .map_err(|error| error.to_string())?;
                    return Ok::<_, String>((
                        render_active_branch(&conversation),
                        active_branch_roles(&conversation),
                        cancelled,
                        snapshot,
                    ));
                }

                let profile_uuid = profile_uuid
                    .ok_or_else(|| "select a provider profile before sending".to_owned())?;
                let profile = app
                    .load_provider_profile(profile_uuid)
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| "provider profile not found".to_owned())?;
                let model = if selected_model.trim().is_empty() {
                    profile.default_model.unwrap_or_default()
                } else {
                    selected_model
                };
                if model.trim().is_empty() {
                    return Err("select a model before sending".to_owned());
                }
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| error.to_string())?;
                let generation_owner = current_generation_owner()?;
                let request_conversation = conversation.clone();
                let assistant_message_id = app
                    .append_message(
                        &mut conversation,
                        Some(user_message_id),
                        MessageRole::Assistant,
                        vec![ContentBlock::Text(String::new())],
                        Some("openai-compatible".into()),
                        Some(model.clone()),
                    )
                    .map_err(|error| error.to_string())?;
                app.start_generation(
                    &mut conversation,
                    assistant_message_id,
                    GenerationRoute::Direct,
                    &generation_owner,
                )
                .map_err(|error| error.to_string())?;
                persisted_assistant_message_id = Some(assistant_message_id);
                let started_lines = render_active_branch(&conversation);
                let started_roles = active_branch_roles(&conversation);
                let _ = qt_thread.queue(move |mut backend| {
                    backend
                        .as_mut()
                        .set_message_lines(to_qstring_list(started_lines));
                    backend
                        .as_mut()
                        .set_message_roles(to_qstring_list(started_roles));
                });
                let mut stream = runtime
                    .block_on(app.stream_chat(profile_uuid, &model, &request_conversation))
                    .map_err(|error| error.to_string())?;
                let mut content = String::new();
                let mut reasoning = String::new();
                let mut cancelled = false;
                let mut cadence = StreamUpdateCadence::new(Instant::now());
                let mut pending_blocks: Option<Vec<ContentBlock>> = None;
                let mut stream_error = None;
                runtime.block_on(async {
                    loop {
                        let next = match next_or_cancel_or_deadline(
                            &mut stream,
                            &mut cancel_receiver,
                            cadence.next_deadline(),
                        )
                        .await
                        {
                            StreamWait::Deadline => {
                                let now = Instant::now();
                                if cadence.should_persist(now) {
                                    if let Some(blocks) = pending_blocks.as_ref() {
                                        app.update_message_content(
                                            &mut conversation,
                                            assistant_message_id,
                                            blocks.clone(),
                                            now_ms(),
                                        )
                                        .map_err(|error| error.to_string())?;
                                        cadence.mark_persisted(now);
                                    }
                                }
                                if cadence.should_publish_ui(now) {
                                    let partial = content.clone();
                                    let _ = qt_thread.queue(move |mut backend| {
                                        backend
                                            .as_mut()
                                            .set_streaming_text(QString::from(partial.as_str()));
                                    });
                                    cadence.mark_ui_published(now);
                                }
                                continue;
                            }
                            StreamWait::Item(next) => next,
                        };
                        let Some(next) = next else {
                            cancelled = *cancel_receiver.borrow();
                            break;
                        };
                        let delta = match next {
                            Ok(delta) => delta,
                            Err(error) => {
                                stream_error = Some(error.to_string());
                                break;
                            }
                        };
                        let mut changed = false;
                        if let Some(text) = delta.content {
                            content.push_str(&text);
                            changed = true;
                        }
                        if let Some(text) = delta.reasoning {
                            reasoning.push_str(&text);
                            changed = true;
                        }
                        if changed {
                            let mut blocks = Vec::new();
                            if !reasoning.is_empty() {
                                blocks.push(ContentBlock::Reasoning(reasoning.clone()));
                            }
                            blocks.push(ContentBlock::Text(content.clone()));
                            pending_blocks = Some(blocks.clone());
                            cadence.record_update();
                            let now = Instant::now();
                            if cadence.should_persist(now) {
                                app.update_message_content(
                                    &mut conversation,
                                    assistant_message_id,
                                    blocks,
                                    now_ms(),
                                )
                                .map_err(|error| error.to_string())?;
                                cadence.mark_persisted(now);
                            }
                            if cadence.should_publish_ui(now) {
                                let partial = content.clone();
                                let _ = qt_thread.queue(move |mut backend| {
                                    backend
                                        .as_mut()
                                        .set_streaming_text(QString::from(partial.as_str()));
                                });
                                cadence.mark_ui_published(now);
                            }
                        }
                    }
                    Ok::<(), String>(())
                })?;

                if cadence.has_pending_flush() {
                    if let Some(blocks) = pending_blocks.take() {
                        app.update_message_content(
                            &mut conversation,
                            assistant_message_id,
                            blocks,
                            now_ms(),
                        )
                        .map_err(|error| error.to_string())?;
                        cadence.mark_persisted(Instant::now());
                    }
                }
                if cadence.has_pending_ui() {
                    let partial = content.clone();
                    let _ = qt_thread.queue(move |mut backend| {
                        backend
                            .as_mut()
                            .set_streaming_text(QString::from(partial.as_str()));
                    });
                    cadence.mark_ui_published(Instant::now());
                }
                if let Some(error) = stream_error {
                    return Err(error);
                }

                app.finish_generation(
                    &mut conversation,
                    assistant_message_id,
                    if cancelled {
                        GenerationState::Cancelled
                    } else {
                        GenerationState::Completed
                    },
                )
                .map_err(|error| error.to_string())?;
                let snapshot = conversation_list_snapshot(&app)?;
                Ok::<_, String>((
                    render_active_branch(&conversation),
                    active_branch_roles(&conversation),
                    cancelled,
                    snapshot,
                ))
            })();

            if let Ok(mut active) = ACTIVE_CANCEL.get_or_init(|| Mutex::new(None)).lock() {
                *active = None;
            }
            let smoke_test = std::env::var_os("OWUICHY_SMOKE_TEST").is_some();
            let mut failure_state_saved = None;
            let error_snapshot = if result.is_err() {
                persisted_assistant_message_id.and_then(|assistant_id| {
                    let conversation_uuid = Uuid::parse_str(&conversation_id).ok()?;
                    let mut app = AppCore::open(database_file().ok()?).ok()?;
                    let mut conversation = app
                        .load_conversation(ConversationId(conversation_uuid))
                        .ok()??;
                    let current_generation_state = conversation
                        .messages
                        .iter()
                        .find(|message| message.id == assistant_id)
                        .and_then(Message::generation_state);
                    let state_saved = if generation_state_is_terminal(current_generation_state) {
                        true
                    } else if current_generation_state == Some(GenerationState::Running) {
                        app.finish_generation(
                            &mut conversation,
                            assistant_id,
                            GenerationState::Failed,
                        )
                        .is_ok()
                    } else {
                        false
                    };
                    failure_state_saved = Some(state_saved);
                    let snapshot = conversation_list_snapshot(&app).ok();
                    Some((
                        render_active_branch(&conversation),
                        active_branch_roles(&conversation),
                        snapshot,
                    ))
                })
            } else {
                None
            };
            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                backend.as_mut().set_can_cancel(false);
                match result {
                    Ok((lines, roles, cancelled, snapshot)) => {
                        backend.as_mut().set_message_lines(to_qstring_list(lines));
                        backend.as_mut().set_message_roles(to_qstring_list(roles));
                        apply_conversation_list_snapshot(backend.as_mut(), snapshot, &[]);
                        backend.as_mut().set_streaming_text(QString::default());
                        let status = if cancelled {
                            "Generation stopped; partial response saved"
                        } else {
                            "Ready"
                        };
                        backend.as_mut().set_status(QString::from(status));
                        if cancelled {
                            backend
                                .as_mut()
                                .set_failed_draft(QString::from(retry_draft.as_str()));
                        } else {
                            backend.as_mut().set_failed_draft(QString::default());
                            let next_completion_serial =
                                backend.completion_serial().saturating_add(1);
                            backend
                                .as_mut()
                                .set_completion_serial(next_completion_serial);
                        }
                        if smoke_test && !cancelled {
                            println!("DIRECT_STREAM_READY");
                        }
                    }
                    Err(error) => {
                        if error_snapshot.is_some() {
                            backend.as_mut().set_streaming_text(QString::default());
                        }
                        if let Some((lines, roles, snapshot)) = error_snapshot {
                            backend.as_mut().set_message_lines(to_qstring_list(lines));
                            backend.as_mut().set_message_roles(to_qstring_list(roles));
                            if let Some(snapshot) = snapshot {
                                apply_conversation_list_snapshot(backend.as_mut(), snapshot, &[]);
                            }
                        }
                        backend.as_mut().set_status(QString::from(
                            format_generation_failure_status(
                                &error,
                                failure_state_saved == Some(true),
                                Some(if use_openwebui {
                                    GenerationRoute::OpenWebUi
                                } else {
                                    GenerationRoute::Direct
                                }),
                            ),
                        ));
                        if !regenerate_enabled {
                            if let Some(user_message_id) = persisted_user_message_id {
                                backend.as_mut().set_edit_source_message_id(QString::from(
                                    user_message_id.to_string().as_str(),
                                ));
                                backend
                                    .as_mut()
                                    .set_edit_draft(QString::from(retry_draft.as_str()));
                            } else {
                                backend
                                    .as_mut()
                                    .set_failed_draft(QString::from(retry_draft.as_str()));
                            }
                        }
                    }
                }
            });
            if let Some((instance_id, conversation_id)) = title_refresh_target {
                let refresh_qt_thread = qt_thread.clone();
                thread::spawn(move || {
                    let refreshed = (|| {
                        let mut app =
                            AppCore::open(database_file()?).map_err(|error| error.to_string())?;
                        let conversation = app
                            .load_conversation(ConversationId(conversation_id))
                            .map_err(|error| error.to_string())?
                            .ok_or_else(|| {
                                "conversation disappeared before title refresh".to_owned()
                            })?;
                        if conversation.title != "New conversation" {
                            return Ok::<_, String>(None);
                        }
                        let runtime = tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .map_err(|error| error.to_string())?;
                        for _ in 0..10 {
                            std::thread::sleep(Duration::from_millis(500));
                            if let Ok(Some(title)) =
                                runtime.block_on(app.refresh_openwebui_conversation_title(
                                    instance_id,
                                    ConversationId(conversation_id),
                                ))
                            {
                                if title != "New conversation" {
                                    return conversation_list_snapshot(&app).map(Some);
                                }
                            }
                        }
                        Ok(None)
                    })();
                    if let Ok(Some(snapshot)) = refreshed {
                        let _ = refresh_qt_thread.queue(move |mut backend| {
                            apply_conversation_list_snapshot(backend.as_mut(), snapshot, &[]);
                        });
                    }
                });
            }
        });
    }

    pub fn save_provider_profile(
        mut self: Pin<&mut Self>,
        name: QString,
        base_url: QString,
        default_model: QString,
        api_key: QString,
    ) {
        if *self.busy() {
            return;
        }
        self.as_mut().set_busy(true);
        self.as_mut()
            .set_status(QString::from("Saving provider profile…"));
        let qt_thread = self.qt_thread();
        let name = name.to_string();
        let base_url = effective_provider_base_url(base_url.to_string());
        let default_model = default_model.to_string();
        let api_key = api_key.to_string();
        let api_key = if api_key.is_empty() {
            None
        } else {
            Some(SecretValue::new(api_key))
        };

        thread::spawn(move || {
            let saved = (|| {
                let path = database_file()?;
                let mut app = AppCore::open(path).map_err(|error| error.to_string())?;
                let profile = app
                    .save_provider_profile(
                        name,
                        base_url,
                        (!default_model.trim().is_empty()).then_some(default_model),
                        api_key,
                    )
                    .map_err(|error| error.to_string())?;
                Ok::<_, String>((app, profile))
            })();

            let (app, profile) = match saved {
                Ok(saved) => saved,
                Err(error) => {
                    let _ = qt_thread.queue(move |mut backend| {
                        backend.as_mut().set_busy(false);
                        backend.as_mut().set_status(QString::from(error.as_str()));
                    });
                    return;
                }
            };

            let profile_id = profile.id;
            let profile_id_text = profile_id.to_string();
            let profile_name = profile.name.clone();
            let profile_base_url = profile.base_url.clone();
            let selected_model = profile.default_model.clone().unwrap_or_default();
            let smoke_test = std::env::var_os("OWUICHY_SMOKE_TEST").is_some();
            let _ = qt_thread.queue(move |mut backend| {
                backend.as_mut().set_busy(false);
                backend
                    .as_mut()
                    .set_provider_name(QString::from(profile_name.as_str()));
                backend
                    .as_mut()
                    .set_provider_base_url(QString::from(profile_base_url.as_str()));
                backend
                    .as_mut()
                    .set_selected_model(QString::from(selected_model.as_str()));
                backend
                    .as_mut()
                    .set_active_profile_id(QString::from(profile_id_text.as_str()));
                backend
                    .as_mut()
                    .set_status(QString::from("Provider saved; discovering models…"));
                if smoke_test {
                    println!("PROFILE_CONFIG_READY");
                }
            });

            let discovery = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
                .and_then(|runtime| {
                    runtime
                        .block_on(app.discover_models(profile_id))
                        .map_err(|error| error.to_string())
                });
            let (model_names, status) = match discovery {
                Ok(models) => {
                    let model_names = models.into_iter().map(|model| model.id).collect::<Vec<_>>();
                    let selected_model = profile.default_model.unwrap_or_default();
                    let selected_model = if model_names.contains(&selected_model) {
                        selected_model
                    } else {
                        model_names.first().cloned().unwrap_or(selected_model)
                    };
                    (
                        model_names,
                        format!("Models discovered; selected {selected_model}"),
                    )
                }
                Err(error) => (
                    Vec::new(),
                    format!("Profile saved; model discovery failed: {error}"),
                ),
            };
            let _ = qt_thread.queue(move |mut backend| {
                backend
                    .as_mut()
                    .set_model_names(to_qstring_list(model_names));
                backend.as_mut().set_status(QString::from(status.as_str()));
            });
        });
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or_default()
}

fn queue_state_label(state: SyncQueueState) -> &'static str {
    match state {
        SyncQueueState::Pending => "Pending",
        SyncQueueState::Processing => "Syncing",
        SyncQueueState::Completed => "Synced",
        SyncQueueState::Conflict => "Conflict",
        SyncQueueState::Error => "Error",
    }
}

fn conversation_sync_status(
    app: &AppCore,
    summary: &ConversationSummary,
) -> Result<String, String> {
    match summary.sync_policy {
        SyncPolicy::LocalOnly => Ok("Local Only".into()),
        SyncPolicy::Temporary => Ok("Temporary".into()),
        SyncPolicy::Synced => {
            let Some(instance_id) = summary
                .sync_instance_id
                .as_deref()
                .and_then(|value| Uuid::parse_str(value).ok())
            else {
                return Ok("Error".into());
            };
            if app
                .incoming_remote_deletion(instance_id, summary.id)
                .map_err(|error| error.to_string())?
                .is_some()
            {
                return Ok("Remote deleted".into());
            }
            if let Some(item) = app
                .openwebui_sync_status(instance_id, summary.id)
                .map_err(|error| error.to_string())?
            {
                return Ok(queue_state_label(item.state).into());
            }
            let conversation = app
                .load_conversation(summary.id)
                .map_err(|error| error.to_string())?;
            Ok(if conversation.is_some_and(|conversation| {
                conversation
                    .remote_mappings
                    .contains_key(&instance_id.to_string())
            }) {
                "Synced"
            } else {
                "Pending"
            }
            .into())
        }
    }
}

struct ConversationListSnapshot {
    titles: Vec<String>,
    ids: Vec<String>,
    states: Vec<String>,
    snippets: Vec<String>,
    /// `updated_at_ms` per conversation, for relative timestamps in the list.
    updated_at: Vec<String>,
    history_has_more: bool,
}

type ConversationRow = (String, String, String, String, String);

/// Plain-text preview of a conversation's latest assistant answer on its active branch.
/// Returns an empty string when the conversation cannot be loaded or has no answer yet.
fn conversation_snippet(app: &AppCore, id: ConversationId) -> String {
    let Ok(Some(conversation)) = app.load_conversation(id) else {
        return String::new();
    };
    let Some(answer) = active_branch_messages(&conversation)
        .into_iter()
        .rev()
        .find(|message| message.role == MessageRole::Assistant)
    else {
        return String::new();
    };
    let text = answer
        .content_blocks
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text(text) => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    plain_text_excerpt(&text, SNIPPET_MAX_CHARS)
}

const SNIPPET_MAX_CHARS: usize = 160;

fn conversation_rows_from_backend(backend: &qobject::AppBackend) -> Vec<ConversationRow> {
    let snippets = qstring_list_to_vec(backend.conversation_snippets());
    qstring_list_to_vec(backend.conversation_titles())
        .into_iter()
        .zip(qstring_list_to_vec(backend.conversation_ids()))
        .zip(qstring_list_to_vec(backend.conversation_sync_states()))
        .enumerate()
        .map(|(index, ((title, id), state))| {
            let snippet = snippets.get(index).cloned().unwrap_or_default();
            let updated = qstring_list_to_vec(backend.conversation_updated_at())
                .get(index)
                .cloned()
                .unwrap_or_default();
            (id, title, state, snippet, updated)
        })
        .collect()
}

fn set_conversation_rows(mut backend: Pin<&mut qobject::AppBackend>, rows: Vec<ConversationRow>) {
    backend.as_mut().set_conversation_titles(to_qstring_list(
        rows.iter().map(|row| row.1.clone()).collect(),
    ));
    backend.as_mut().set_conversation_ids(to_qstring_list(
        rows.iter().map(|row| row.0.clone()).collect(),
    ));
    backend
        .as_mut()
        .set_conversation_sync_states(to_qstring_list(
            rows.iter().map(|row| row.2.clone()).collect(),
        ));
    backend
        .as_mut()
        .set_conversation_updated_at(to_qstring_list(
            rows.iter().map(|row| row.4.clone()).collect(),
        ));
    backend
        .as_mut()
        .set_conversation_snippets(to_qstring_list(rows.into_iter().map(|row| row.3).collect()));
}

const REMOTE_CHAT_DISCOVERY_INTERVAL: Duration = Duration::from_secs(60);

fn should_discover_remote_chats(last_discovery: Option<Instant>, now: Instant) -> bool {
    last_discovery
        .is_none_or(|last| now.saturating_duration_since(last) >= REMOTE_CHAT_DISCOVERY_INTERVAL)
}

fn conversation_list_snapshot(app: &AppCore) -> Result<ConversationListSnapshot, String> {
    let mut conversations = app
        .list_conversations(201)
        .map_err(|error| error.to_string())?;
    let history_has_more = conversations.len() > 200;
    conversations.truncate(200);
    let titles = conversations
        .iter()
        .map(|conversation| conversation.title.clone())
        .collect();
    let ids = conversations
        .iter()
        .map(|conversation| conversation.id.to_string())
        .collect();
    let states = conversations
        .iter()
        .map(|conversation| conversation_sync_status(app, conversation))
        .collect::<Result<Vec<_>, _>>()?;
    let snippets = conversations
        .iter()
        .map(|conversation| conversation_snippet(app, conversation.id))
        .collect();
    let updated_at = conversations
        .iter()
        .map(|conversation| conversation.updated_at_ms.to_string())
        .collect();
    Ok(ConversationListSnapshot {
        titles,
        ids,
        states,
        snippets,
        updated_at,
        history_has_more,
    })
}

fn apply_conversation_list_snapshot(
    mut backend: Pin<&mut qobject::AppBackend>,
    snapshot: ConversationListSnapshot,
    removed_ids: &[ConversationId],
) {
    let existing = conversation_rows_from_backend(&backend);
    let incoming = snapshot
        .ids
        .into_iter()
        .zip(snapshot.titles)
        .zip(snapshot.states)
        .zip(snapshot.snippets)
        .zip(snapshot.updated_at)
        .map(|((((id, title), state), snippet), updated)| (id, title, state, snippet, updated))
        .collect::<Vec<_>>();
    let merged = merge_conversation_rows(
        incoming,
        existing,
        &removed_ids
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
    );
    let has_more = snapshot.history_has_more;
    set_conversation_rows(backend.as_mut(), merged);
    backend.as_mut().set_conversation_history_has_more(has_more);
}

fn merge_conversation_rows(
    incoming: Vec<ConversationRow>,
    existing: Vec<ConversationRow>,
    removed_ids: &[String],
) -> Vec<ConversationRow> {
    let mut rows = Vec::with_capacity(incoming.len() + existing.len());
    let mut seen = HashSet::new();
    let removed = removed_ids.iter().collect::<HashSet<_>>();
    for row in incoming.into_iter().chain(existing) {
        if !removed.contains(&row.0) && seen.insert(row.0.clone()) {
            rows.push(row);
        }
    }
    rows
}

fn apply_conversation_sync_state(
    mut backend: Pin<&mut qobject::AppBackend>,
    conversation_id: &str,
    state: &str,
) {
    let ids = qstring_list_to_vec(backend.conversation_ids());
    if let Some(index) = ids.iter().position(|id| id == conversation_id) {
        let mut states = qstring_list_to_vec(backend.conversation_sync_states());
        if let Some(existing) = states.get_mut(index) {
            *existing = state.to_owned();
            backend
                .as_mut()
                .set_conversation_sync_states(to_qstring_list(states));
        }
    }
}

const STREAM_PERSIST_INTERVAL: Duration = Duration::from_millis(50);
const STREAM_UI_INTERVAL: Duration = Duration::from_millis(33);

struct StreamUpdateCadence {
    last_persisted_at: Instant,
    last_ui_update_at: Instant,
    has_pending_flush: bool,
    has_pending_ui: bool,
}

impl StreamUpdateCadence {
    fn new(now: Instant) -> Self {
        Self {
            last_persisted_at: now,
            last_ui_update_at: now,
            has_pending_flush: false,
            has_pending_ui: false,
        }
    }

    fn record_update(&mut self) {
        self.has_pending_flush = true;
        self.has_pending_ui = true;
    }

    fn has_pending_flush(&self) -> bool {
        self.has_pending_flush
    }

    fn should_persist(&self, now: Instant) -> bool {
        self.has_pending_flush
            && now.saturating_duration_since(self.last_persisted_at) >= STREAM_PERSIST_INTERVAL
    }

    fn mark_persisted(&mut self, now: Instant) {
        self.last_persisted_at = now;
        self.has_pending_flush = false;
    }

    fn should_publish_ui(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last_ui_update_at) >= STREAM_UI_INTERVAL
    }

    fn mark_ui_published(&mut self, now: Instant) {
        self.last_ui_update_at = now;
        self.has_pending_ui = false;
    }

    fn has_pending_ui(&self) -> bool {
        self.has_pending_ui
    }

    fn next_deadline(&self) -> Option<Instant> {
        let persist_deadline = self
            .has_pending_flush
            .then_some(self.last_persisted_at + STREAM_PERSIST_INTERVAL);
        let ui_deadline = self
            .has_pending_ui
            .then_some(self.last_ui_update_at + STREAM_UI_INTERVAL);
        match (persist_deadline, ui_deadline) {
            (Some(persist), Some(ui)) => Some(persist.min(ui)),
            (Some(deadline), None) | (None, Some(deadline)) => Some(deadline),
            (None, None) => None,
        }
    }
}

const SYNC_WORKER_LEASE_DURATION_MS: i64 = 120_000;
#[cfg(any(debug_assertions, test))]
const MAX_TEST_SYNC_WORKER_LEASE_MS: i64 = 60_000;

// The override is honored only by debug builds used by the native recovery fixture.
#[cfg(any(debug_assertions, test))]
fn parse_test_sync_worker_lease_ms(value: Option<&str>) -> Option<i64> {
    value
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|value| (1..=MAX_TEST_SYNC_WORKER_LEASE_MS).contains(value))
}

fn sync_worker_lease_duration_ms() -> i64 {
    #[cfg(debug_assertions)]
    if let Some(duration) =
        parse_test_sync_worker_lease_ms(std::env::var("OWUICHY_TEST_SYNC_LEASE_MS").ok().as_deref())
    {
        return duration;
    }
    SYNC_WORKER_LEASE_DURATION_MS
}

fn recover_startup_generations(app: &mut AppCore) -> Result<usize, String> {
    let mut state = STARTUP_GENERATION_RECOVERY
        .get_or_init(|| Mutex::new(StartupGenerationRecoveryState::default()))
        .lock()
        .map_err(|_| "startup generation recovery lock poisoned".to_owned())?;
    let recovered = app
        .recover_stale_generations(generation_owner_is_alive)
        .map_err(|error| error.to_string())?;
    if !state.history_loaded {
        state.recovered_generations = state.recovered_generations.saturating_add(recovered);
    }
    Ok(recovered)
}

fn take_startup_recovered_generations() -> usize {
    let mut state = STARTUP_GENERATION_RECOVERY
        .get_or_init(|| Mutex::new(StartupGenerationRecoveryState::default()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    state.history_loaded = true;
    std::mem::take(&mut state.recovered_generations)
}

const RECONCILE_BATCH_CHATS: usize = 10;
const UPLOADS_PER_RECONCILE_BATCH: usize = 20;

/// Upload already-queued local changes (bounded) so reads never starve writes.
fn drain_sync_uploads<F>(
    app: &mut AppCore,
    runtime: &tokio::runtime::Runtime,
    instance_id: Uuid,
    lease_duration_ms: i64,
    notify: &mut F,
) where
    F: FnMut(String, String, Option<ConversationListSnapshot>),
{
    for _ in 0..UPLOADS_PER_RECONCILE_BATCH {
        match runtime.block_on(app.process_next_openwebui_sync(instance_id, lease_duration_ms)) {
            Ok(Some(item)) => notify(
                item.object_id,
                queue_state_label(item.state).into(),
                conversation_list_snapshot(app).ok(),
            ),
            _ => break,
        }
    }
}

/// Remote reconciliation in small batches: reports progress and uploads local changes
/// between batches. Timing goes to stderr (`[sync] ...`) for diagnosing slow starts.
fn reconcile_interleaved<F>(
    app: &mut AppCore,
    runtime: &tokio::runtime::Runtime,
    instance_id: Uuid,
    lease_duration_ms: i64,
    notify: &mut F,
) -> Result<Vec<Conversation>, owuichy_app_core::AppCoreError>
where
    F: FnMut(String, String, Option<ConversationListSnapshot>),
{
    let started = Instant::now();
    let mut run = runtime.block_on(app.begin_openwebui_reconcile(instance_id, None))?;
    eprintln!(
        "[sync] listed {} remote chats in {:?}",
        run.total(),
        run.list_duration()
    );
    let mut announced_changes = 0;
    let mut fetch_time = Duration::ZERO;
    while !run.is_fetch_complete() {
        let batch_started = Instant::now();
        runtime.block_on(app.reconcile_openwebui_chat_batch(&mut run, RECONCILE_BATCH_CHATS))?;
        let batch_time = batch_started.elapsed();
        fetch_time += batch_time;
        eprintln!(
            "[sync] reconciled {}/{} (skipped unchanged {}) batch {:?}",
            run.processed(),
            run.total(),
            run.skipped_unchanged(),
            batch_time
        );
        let snapshot = (run.changed().len() > announced_changes)
            .then(|| conversation_list_snapshot(app).ok())
            .flatten();
        announced_changes = run.changed().len();
        notify(
            "__sync_progress__".into(),
            format!("Syncing Open WebUI {}/{}…", run.processed(), run.total()),
            snapshot,
        );
        drain_sync_uploads(app, runtime, instance_id, lease_duration_ms, notify);
    }
    let (total, skipped) = (run.total(), run.skipped_unchanged());
    let reconciled = runtime.block_on(app.finish_openwebui_reconcile(run))?;
    eprintln!(
        "[sync] reconcile done: {total} chats, {skipped} unchanged-skipped, {} changed, fetch {:?}, total {:?}",
        reconciled.len(),
        fetch_time,
        started.elapsed()
    );
    notify(
        "__sync_progress__".into(),
        "Open WebUI sync complete".into(),
        None,
    );
    Ok(reconciled)
}

fn start_sync_worker<F>(instance_id: Uuid, mut notify: F)
where
    F: FnMut(String, String, Option<ConversationListSnapshot>) + Send + 'static,
{
    static WORKERS: std::sync::OnceLock<std::sync::Mutex<HashSet<Uuid>>> =
        std::sync::OnceLock::new();
    let workers = WORKERS.get_or_init(|| std::sync::Mutex::new(HashSet::new()));
    if !workers
        .lock()
        .expect("sync worker mutex poisoned")
        .insert(instance_id)
    {
        return;
    }
    let lease_duration_ms = sync_worker_lease_duration_ms();
    thread::spawn(move || {
        let (mut app, runtime, recovered_generations) = retry_sync_worker_startup(
            || {
                let mut app = database_file()
                    .and_then(|path| AppCore::open(path).map_err(|error| error.to_string()))?;
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| error.to_string())?;
                let recovered_generations = recover_startup_generations(&mut app)?;
                Ok((app, runtime, recovered_generations))
            },
            |_| notify(String::new(), "Error".into(), None),
            thread::sleep,
        );
        if recovered_generations > 0 {
            notify(
                "__generation_recovery__".into(),
                format!(
                    "{recovered_generations} interrupted response(s) recovered; partial output preserved. No prompt was replayed."
                ),
                None,
            );
        }
        let mut last_discovery = None;
        loop {
            let now = Instant::now();
            if should_discover_remote_chats(last_discovery, now) {
                last_discovery = Some(now);
                drain_sync_uploads(
                    &mut app,
                    &runtime,
                    instance_id,
                    lease_duration_ms,
                    &mut notify,
                );
                match reconcile_interleaved(
                    &mut app,
                    &runtime,
                    instance_id,
                    lease_duration_ms,
                    &mut notify,
                ) {
                    Ok(reconciled) if !reconciled.is_empty() => {
                        for conversation in &reconciled {
                            notify(conversation.id.to_string(), "Reconciled".into(), None);
                        }
                        notify(
                            "__remote_discovery__".into(),
                            "Discovered".into(),
                            conversation_list_snapshot(&app).ok(),
                        );
                    }
                    Ok(_) => {}
                    Err(_) => notify(
                        "__remote_discovery__".into(),
                        "Discovery unavailable".into(),
                        conversation_list_snapshot(&app).ok(),
                    ),
                }
            }
            match runtime.block_on(app.process_next_openwebui_sync(instance_id, lease_duration_ms))
            {
                Ok(Some(item)) => {
                    notify(
                        item.object_id,
                        queue_state_label(item.state).into(),
                        conversation_list_snapshot(&app).ok(),
                    );
                }
                Ok(None) => thread::sleep(Duration::from_secs(5)),
                Err(_) => {
                    notify(String::new(), "Error".into(), None);
                    thread::sleep(Duration::from_secs(5));
                }
            }
        }
    });
}

fn retry_sync_worker_startup<T>(
    mut initialize: impl FnMut() -> Result<T, String>,
    mut report_error: impl FnMut(&str),
    mut pause: impl FnMut(Duration),
) -> T {
    loop {
        match initialize() {
            Ok(value) => return value,
            Err(error) => {
                report_error(&error);
                pause(Duration::from_secs(5));
            }
        }
    }
}

#[cfg(debug_assertions)]
fn effective_provider_base_url(base_url: String) -> String {
    if std::env::var_os("OWUICHY_SMOKE_TEST").is_some() {
        if let Ok(smoke_url) = std::env::var("OWUICHY_SMOKE_BASE_URL") {
            return smoke_url;
        }
    }
    base_url
}

#[cfg(not(debug_assertions))]
fn effective_provider_base_url(base_url: String) -> String {
    base_url
}

fn database_file() -> Result<PathBuf, String> {
    let xdg_data_home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let path = database_path(xdg_data_home.as_deref(), home.as_deref())
        .map_err(|error| error.to_string())?;
    let parent = path
        .parent()
        .ok_or_else(|| "database path has no parent directory".to_owned())?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    Ok(path)
}

fn process_start_time_ticks(stat: &str) -> Option<u64> {
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

fn current_generation_owner() -> Result<String, String> {
    let boot_id = fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .map_err(|error| format!("read process boot identity: {error}"))?;
    let stat = fs::read_to_string("/proc/self/stat")
        .map_err(|error| format!("read current process identity: {error}"))?;
    let start_time = process_start_time_ticks(&stat)
        .ok_or_else(|| "current process identity is malformed".to_owned())?;
    Ok(format!(
        "{}|{}|{start_time}",
        boot_id.trim(),
        std::process::id()
    ))
}

fn generation_owner_is_alive(owner: &str) -> bool {
    generation_owner_is_alive_with(
        owner,
        || fs::read_to_string("/proc/sys/kernel/random/boot_id"),
        |pid| fs::read_to_string(format!("/proc/{pid}/stat")),
    )
}

fn generation_owner_is_alive_with(
    owner: &str,
    read_boot_id: impl FnOnce() -> std::io::Result<String>,
    read_process_stat: impl FnOnce(u32) -> std::io::Result<String>,
) -> bool {
    let mut fields = owner.split('|');
    let (Some(boot_id), Some(pid), Some(start_time), None) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return false;
    };
    let (Ok(pid), Ok(start_time)) = (pid.parse::<u32>(), start_time.parse::<u64>()) else {
        return false;
    };
    let Ok(current_boot_id) = read_boot_id() else {
        return false;
    };
    if current_boot_id.trim() != boot_id {
        return false;
    }
    let stat = match read_process_stat(pid) {
        Ok(stat) => stat,
        Err(_) => return false,
    };
    process_start_time_ticks(&stat).is_some_and(|actual| actual == start_time)
}

fn to_qstring_list(values: Vec<String>) -> QStringList {
    values
        .into_iter()
        .map(|value| QString::from(value.as_str()))
        .collect()
}

fn qstring_list_to_vec(values: &QStringList) -> Vec<String> {
    (0..values.len())
        .filter_map(|index| values.get(index).map(String::from))
        .collect()
}

async fn next_or_cancel<S>(
    stream: &mut S,
    cancel: &mut tokio::sync::watch::Receiver<bool>,
) -> Option<S::Item>
where
    S: futures_util::Stream + Unpin,
{
    loop {
        if *cancel.borrow() {
            return None;
        }
        tokio::select! {
            item = stream.next() => return item,
            changed = cancel.changed() => {
                if changed.is_err() {
                    return stream.next().await;
                }
            }
        }
    }
}

enum StreamWait<T> {
    Item(Option<T>),
    Deadline,
}

async fn next_or_cancel_or_deadline<S>(
    stream: &mut S,
    cancel: &mut tokio::sync::watch::Receiver<bool>,
    deadline: Option<Instant>,
) -> StreamWait<S::Item>
where
    S: futures_util::Stream + Unpin,
{
    let Some(deadline) = deadline else {
        return StreamWait::Item(next_or_cancel(stream, cancel).await);
    };
    tokio::select! {
        item = next_or_cancel(stream, cancel) => StreamWait::Item(item),
        _ = tokio::time::sleep_until(deadline.into()) => StreamWait::Deadline,
    }
}

const MAX_TEXT_ATTACHMENT_BYTES: u64 = 512 * 1024;

fn read_text_attachment(path: &Path) -> Result<TextAttachment, String> {
    let extension = path
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| "Only supported text files can be attached".to_owned())?;
    let media_type = match extension.as_str() {
        "txt" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        "yaml" | "yml" => "application/yaml",
        "toml" => "application/toml",
        _ => return Err("Only supported text files can be attached".to_owned()),
    };
    let metadata = fs::metadata(path).map_err(|_| "Could not access the attachment".to_owned())?;
    if !metadata.is_file() {
        return Err("The selected attachment is not a file".to_owned());
    }
    if metadata.len() > MAX_TEXT_ATTACHMENT_BYTES {
        return Err("Text attachments must be 512 KiB or smaller".to_owned());
    }
    let contents = fs::read_to_string(path)
        .map_err(|_| "Only UTF-8 text attachments are supported".to_owned())?;
    if contents
        .chars()
        .any(|character| character.is_control() && !matches!(character, '\n' | '\r' | '\t'))
    {
        return Err("The attachment contains unsupported control characters".to_owned());
    }
    let name = path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .filter(|name| !name.is_empty() && !name.chars().any(char::is_control))
        .ok_or_else(|| "The attachment has an invalid file name".to_owned())?;
    Ok(TextAttachment {
        name: name.to_owned(),
        media_type: media_type.to_owned(),
        contents,
    })
}

fn format_turn_error(error: &str) -> String {
    let error = error.to_ascii_lowercase();
    let guidance = if error.contains("http 401")
        || error.contains("http 403")
        || error.contains("credential")
    {
        "the selected service rejected authentication. Check the saved credentials; use Edit & Resubmit after correcting them"
    } else if error.contains("http 404") {
        "the selected model or endpoint was not found. Check the model and URL, then use Edit & Resubmit"
    } else if error.contains("http 429") || error.contains("rate limit") {
        "the service rate-limited this request. Wait briefly, then use Edit & Resubmit"
    } else if error.contains("http 409") || error.contains("http 412") || error.contains("conflict")
    {
        "a remote conflict occurred. Local history is preserved; resolve the conflict before resubmitting"
    } else if error.contains("active task") || error.contains("taskstillactive") {
        "the remote task may still be running. Check task status before resubmitting"
    } else if error.contains("connection")
        || error.contains("timeout")
        || error.contains("timed out")
        || error.contains("unreachable")
        || error.contains("error sending request")
    {
        "the service is unreachable. Check your connection; the local prompt is preserved for Edit & Resubmit"
    } else {
        "the request failed. Check the selected model and local history; the prompt is preserved for Edit & Resubmit"
    };
    format!("Error: {guidance}.")
}

fn format_generation_failure_status(
    error: &str,
    state_persisted: bool,
    route: Option<GenerationRoute>,
) -> String {
    let mut status = match route {
        Some(GenerationRoute::Direct) => format_turn_error(error),
        Some(GenerationRoute::OpenWebUi) => format_openwebui_turn_error(error),
        None => "Error: The generation route is unknown. A remote task may still be running. Check Open WebUI history before retrying.".to_owned(),
    };
    if !state_persisted {
        status.push_str(
            " The generation state could not be confirmed on disk. Close and reopen the app to reconcile it; no prompt was replayed.",
        );
    }
    status
}

fn format_openwebui_turn_error(error: &str) -> String {
    let error = error.to_ascii_lowercase();
    let guidance = if error.contains("http 401")
        || error.contains("http 403")
        || error.contains("credential")
    {
        "the selected service rejected authentication. Check the saved credentials"
    } else if error.contains("http 404") {
        "the selected model or endpoint was not found. Check the model and URL"
    } else if error.contains("http 429") || error.contains("rate limit") {
        "the service rate-limited this request. Wait briefly"
    } else if error.contains("http 409") || error.contains("http 412") || error.contains("conflict")
    {
        "a remote conflict occurred. Resolve the conflict before retrying"
    } else if error.contains("active task") || error.contains("taskstillactive") {
        "the remote task may still be running. Check its status"
    } else if error.contains("connection")
        || error.contains("timeout")
        || error.contains("timed out")
        || error.contains("unreachable")
        || error.contains("error sending request")
    {
        "the service is unreachable. Check your connection"
    } else {
        "the request failed. Check the selected model and local history"
    };
    format!(
        "Error: {guidance}. Open WebUI task status may be unknown. Check Open WebUI history before retrying."
    )
}

fn generation_state_is_terminal(state: Option<GenerationState>) -> bool {
    matches!(
        state,
        Some(
            GenerationState::Completed
                | GenerationState::Cancelled
                | GenerationState::Interrupted
                | GenerationState::Failed
        )
    )
}

fn active_branch_messages(conversation: &Conversation) -> Vec<&Message> {
    let mut branch = Vec::new();
    let mut visited = HashSet::new();
    let mut current = conversation.active_message_id;
    while let Some(message_id) = current {
        if !visited.insert(message_id) {
            break;
        }
        let Some(message) = conversation
            .messages
            .iter()
            .find(|message| message.id == message_id)
        else {
            break;
        };
        current = message.parent_id;
        branch.push(message);
    }
    branch.reverse();
    branch
}

fn render_active_branch(conversation: &Conversation) -> Vec<String> {
    active_branch_messages(conversation)
        .into_iter()
        .map(render_message)
        .collect()
}

fn active_branch_roles(conversation: &Conversation) -> Vec<String> {
    active_branch_messages(conversation)
        .into_iter()
        .map(|message| match message.role {
            MessageRole::System => "system",
            MessageRole::User => "user",
            MessageRole::Assistant => "assistant",
        })
        .map(str::to_owned)
        .collect()
}

fn branch_navigation_display(state: Option<BranchNavigationState>) -> (bool, bool, String) {
    state.map_or_else(
        || (false, false, String::new()),
        |state| {
            (
                state.current > 1,
                state.current < state.total,
                format!("Alternative {} of {}", state.current, state.total),
            )
        },
    )
}

fn push_openwebui_context_segment(
    segments: &mut Vec<(bool, String)>,
    is_reasoning: bool,
    text: &str,
) {
    if let Some((last_is_reasoning, last_text)) = segments.last_mut() {
        if *last_is_reasoning == is_reasoning {
            last_text.push_str(text);
            return;
        }
    }
    segments.push((is_reasoning, text.to_owned()));
}

fn active_branch_openwebui_messages(conversation: &Conversation) -> Vec<Value> {
    active_branch_messages(conversation)
        .into_iter()
        .filter_map(|source_message| {
            let role = match source_message.role {
                MessageRole::System => "system",
                MessageRole::User => "user",
                MessageRole::Assistant => "assistant",
            };
            let mut content = String::new();
            let mut segments = Vec::new();
            for block in &source_message.content_blocks {
                match block {
                    ContentBlock::Text(text) => {
                        content.push_str(text);
                        push_openwebui_context_segment(&mut segments, false, text);
                    }
                    ContentBlock::Reasoning(text) => {
                        push_openwebui_context_segment(&mut segments, true, text);
                    }
                    ContentBlock::Attachment(attachment) => {
                        let mut attachment_text = String::new();
                        if !content.is_empty() {
                            content.push_str("\n\n");
                            attachment_text.push_str("\n\n");
                        }
                        content.push_str("[Attachment: ");
                        attachment_text.push_str("[Attachment: ");
                        content.push_str(&attachment.name);
                        attachment_text.push_str(&attachment.name);
                        content.push_str("]\n");
                        attachment_text.push_str("]\n");
                        content.push_str(&attachment.contents);
                        attachment_text.push_str(&attachment.contents);
                        push_openwebui_context_segment(&mut segments, false, &attachment_text);
                    }
                    ContentBlock::Source(_) => {}
                }
            }
            let has_reasoning = segments
                .iter()
                .any(|(is_reasoning, text)| *is_reasoning && !text.is_empty());
            if role == "assistant" && content.trim().is_empty() && !has_reasoning {
                None
            } else {
                let output_message_id = source_message.id.to_string();
                let mut message = json!({"role": role, "content": content});
                if role == "assistant" && has_reasoning {
                    if !segments.iter().any(|(is_reasoning, _)| !is_reasoning) {
                        segments.push((false, String::new()));
                    }
                    let incomplete = source_message
                        .metadata
                        .get("openwebui.incomplete")
                        .is_some_and(|value| value == "true");
                    let status = if incomplete {
                        "in_progress"
                    } else {
                        "completed"
                    };
                    let output = segments
                        .iter()
                        .enumerate()
                        .map(|(index, (is_reasoning, text))| {
                            let (kind, id) = if *is_reasoning {
                                (
                                    "reasoning",
                                    format!("reasoning_{output_message_id}_{index}"),
                                )
                            } else {
                                ("message", format!("message_{output_message_id}_{index}"))
                            };
                            let mut item = json!({
                                "type": kind,
                                "id": id,
                                "status": status,
                                "content": [{"type": "output_text", "text": text}]
                            });
                            if *is_reasoning {
                                item["start_tag"] = json!("<think>");
                                item["end_tag"] = json!("</think>");
                                item["attributes"] = json!({"type": "reasoning_content"});
                                item["summary"] = Value::Null;
                            }
                            item
                        })
                        .collect::<Vec<_>>();
                    message["content"] = json!(segments
                        .iter()
                        .filter(|(is_reasoning, text)| !is_reasoning && !text.trim().is_empty())
                        .map(|(_, text)| text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n"));
                    message["output"] = json!(output);
                }
                Some(message)
            }
        })
        .collect()
}

/// Markers the transcript uses to lift sources out of the answer into a collapsed disclosure.
/// Layout: START{count}--> ( ITEM link DETAIL detail )* END
const SOURCES_START_MARKER: &str = "<!--owuichy-sources:";
const SOURCE_ITEM_MARKER: &str = "<!--owuichy-source-->";
const SOURCE_DETAIL_MARKER: &str = "<!--owuichy-source-detail-->";
const SOURCES_END_MARKER: &str = "<!--owuichy-sources-end-->";

fn source_host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host)
}

/// One line per source (linked title + host) with an expandable detail (URL and excerpt).
fn render_sources_block(sources: &[Source]) -> String {
    let mut block = format!("{SOURCES_START_MARKER}{}-->", sources.len());
    for source in sources {
        let title = escape_html_text(&source.title);
        block.push_str(SOURCE_ITEM_MARKER);
        if is_safe_external_link(&source.url) {
            block.push_str("<a href=\"");
            block.push_str(&escape_html_text(&source.url));
            block.push_str("\">");
            block.push_str(&title);
            block.push_str("</a>");
        } else {
            block.push_str(&title);
        }
        block.push_str(" <small>");
        block.push_str(&escape_html_text(source_host(&source.url)));
        block.push_str("</small>");
        block.push_str(SOURCE_DETAIL_MARKER);
        block.push_str("<p><small>");
        block.push_str(&escape_html_text(&source.url));
        block.push_str("</small></p>");
        if let Some(snippet) = source.snippet.as_deref().filter(|s| !s.trim().is_empty()) {
            block.push_str("<p>");
            block.push_str(&escape_html_text(snippet.trim()));
            block.push_str("</p>");
        }
    }
    block.push_str(SOURCES_END_MARKER);
    block
}

fn render_message(message: &Message) -> String {
    let role = match message.role {
        MessageRole::System => "System",
        MessageRole::User => "You",
        MessageRole::Assistant => "Assistant",
    };
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut sources: Vec<Source> = Vec::new();
    let mut attachments = Vec::new();
    for block in &message.content_blocks {
        match block {
            ContentBlock::Text(text) => content.push_str(text),
            ContentBlock::Reasoning(text) => reasoning.push_str(text),
            ContentBlock::Source(source) => sources.push(source.clone()),
            ContentBlock::Attachment(attachment) => attachments.push(attachment),
        }
    }
    let mut rendered = format!(
        "<p><strong>{}:</strong></p>{}",
        escape_html_text(role),
        render_markdown_with_sources(&content, &sources)
    );
    if !reasoning.is_empty() {
        rendered.push_str("<blockquote><p><strong>Reasoning</strong></p>");
        rendered.push_str(&render_markdown(&reasoning));
        rendered.push_str("</blockquote>");
    }
    if !sources.is_empty() {
        rendered.push_str(&render_sources_block(&sources));
    }
    if !attachments.is_empty() {
        rendered.push_str("<hr /><p><strong>Attachments:</strong></p><ul>");
        for attachment in attachments {
            rendered.push_str("<li>");
            rendered.push_str(&escape_html_text(&attachment.name));
            rendered.push_str(" <small>");
            rendered.push_str(&escape_html_text(&attachment.media_type));
            rendered.push_str("</small></li>");
        }
        rendered.push_str("</ul>");
    }
    match (message.generation_route(), message.generation_state()) {
        (_, Some(GenerationState::Running)) => {
            rendered.push_str("<p><em>Generating…</em></p>");
        }
        (_, Some(GenerationState::Cancelled)) => {
            rendered.push_str("<p><em>Generation stopped; partial output was preserved.</em></p>");
        }
        (
            Some(GenerationRoute::OpenWebUi),
            Some(GenerationState::Interrupted | GenerationState::Failed),
        ) if message
            .metadata
            .get("generation.remote_task_status")
            .map(String::as_str)
            == Some("active") =>
        {
            rendered.push_str("<p><em>Open WebUI confirms the remote task is still running. Do not retry this response yet.</em></p>");
        }
        (
            Some(GenerationRoute::OpenWebUi),
            Some(GenerationState::Interrupted | GenerationState::Failed),
        ) if message
            .metadata
            .get("generation.remote_task_status")
            .map(String::as_str)
            == Some("inactive") =>
        {
            rendered.push_str("<p><em>No active Open WebUI task was found. Check Open WebUI history before retrying; it may contain newer output.</em></p>");
        }
        (
            Some(GenerationRoute::OpenWebUi),
            Some(GenerationState::Interrupted | GenerationState::Failed),
        ) => {
            rendered.push_str("<p><em>Open WebUI response ended locally; partial output was preserved. The remote task may still be running. Check Open WebUI history before retrying.</em></p>");
        }
        (None, Some(GenerationState::Interrupted | GenerationState::Failed)) => {
            rendered.push_str("<p><em>Generation route is unknown; partial output was preserved. A remote task may still be running. Check Open WebUI history before retrying.</em></p>");
        }
        (_, Some(GenerationState::Interrupted)) => {
            rendered.push_str("<p><em>Response interrupted; partial output was preserved. Choose Edit &amp; Resubmit to retry.</em></p>");
        }
        (_, Some(GenerationState::Failed)) => {
            rendered.push_str("<p><em>Generation failed; partial output was preserved.</em></p>");
        }
        (_, Some(GenerationState::Completed)) | (_, None) => {}
    }
    rendered
}

#[cfg(test)]
mod tests {
    use super::{
        capability_refresh_matches_selection, clear_pending_text_attachments,
        current_generation_owner, debug_smoke_test_enabled, generation_owner_is_alive,
        integration_enabled, is_bar_activation, merge_conversation_rows, new_conversation_defaults,
        next_or_cancel_or_deadline, parse_omarchy_palette, parse_omarchy_shell,
        parse_omarchy_syntax, parse_test_sync_worker_lease_ms, pending_text_attachments,
        read_text_attachment, recover_startup_generations, render_message, render_sources_block,
        retry_sync_worker_startup, should_discover_remote_chats, stage_text_attachment,
        web_search_capability_state, AppCore, OmarchyShellTokens, StreamUpdateCadence, StreamWait,
        SyncQueueState, MAX_PENDING_TEXT_ATTACHMENTS, MAX_TEXT_ATTACHMENT_BYTES,
        SOURCE_DETAIL_MARKER, SOURCE_ITEM_MARKER,
    };
    use conversation_model::{
        ContentBlock, Conversation, ConversationId, GenerationRoute, GenerationState, Message,
        MessageId, MessageRole, Source, SyncPolicy, TextAttachment,
    };
    use futures_util::StreamExt;
    use owuichy_openwebui_protocol::{
        to_openwebui_chat, OpenWebUiAuth, OpenWebUiClient, OpenWebUiError,
    };
    use owuichy_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
    use serde_json::{json, Value};
    use std::collections::{BTreeMap, HashMap};
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use uuid::Uuid;

    #[test]
    fn unknown_search_capability_is_distinct_from_explicit_denial() {
        assert_eq!(web_search_capability_state(Some(true)), (true, true));
        assert_eq!(web_search_capability_state(Some(false)), (false, true));
        assert_eq!(web_search_capability_state(None), (false, false));
    }

    #[test]
    fn capability_refresh_only_applies_to_the_still_selected_instance() {
        assert!(capability_refresh_matches_selection(
            "instance-a",
            "instance-a"
        ));
        assert!(!capability_refresh_matches_selection(
            "instance-b",
            "instance-a"
        ));
        assert!(!capability_refresh_matches_selection("", ""));
    }

    #[test]
    fn openwebui_recovery_smoke_requires_debug_build_and_ipc_isolation() {
        assert!(debug_smoke_test_enabled(true, true));
        assert!(!debug_smoke_test_enabled(false, true));
        assert!(!debug_smoke_test_enabled(true, false));
    }

    #[test]
    fn streaming_persistence_is_bounded_and_keeps_a_final_flush_pending() {
        let started = Instant::now();
        let mut cadence = StreamUpdateCadence::new(started);
        cadence.record_update();
        assert!(cadence.has_pending_flush());
        assert_eq!(
            cadence.next_deadline(),
            Some(started + Duration::from_millis(33))
        );
        cadence.mark_ui_published(started + Duration::from_millis(33));
        assert_eq!(
            cadence.next_deadline(),
            Some(started + Duration::from_millis(50))
        );
        assert!(!cadence.should_persist(started + Duration::from_millis(49)));
        assert!(cadence.should_persist(started + Duration::from_millis(50)));

        let persisted_at = started + Duration::from_millis(50);
        cadence.mark_persisted(persisted_at);
        assert!(!cadence.has_pending_flush());
        assert_eq!(cadence.next_deadline(), None);
        cadence.record_update();
        assert!(cadence.has_pending_flush());
        assert!(!cadence.should_persist(persisted_at + Duration::from_millis(49)));
        assert!(cadence.should_publish_ui(persisted_at + Duration::from_millis(33)));
    }

    #[test]
    fn streaming_wait_wakes_for_persistence_deadline_when_provider_is_idle() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let (_cancel, mut receiver) = tokio::sync::watch::channel(false);
        let mut stream = futures_util::stream::pending::<()>();
        let deadline = Instant::now() + Duration::from_millis(1);
        let event = runtime.block_on(next_or_cancel_or_deadline(
            &mut stream,
            &mut receiver,
            Some(deadline),
        ));
        assert!(matches!(event, StreamWait::Deadline));
    }

    /// Owned conversation rows from compact literals (id, title, state,
    /// snippet, updated-at).
    fn rows(literals: &[[&str; 5]]) -> Vec<super::ConversationRow> {
        literals
            .iter()
            .map(|row| {
                (
                    row[0].to_owned(),
                    row[1].to_owned(),
                    row[2].to_owned(),
                    row[3].to_owned(),
                    row[4].to_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn refreshed_history_rows_update_values_and_precede_preserved_older_rows() {
        let merged = merge_conversation_rows(
            rows(&[
                ["recent", "Fresh title", "Synced", "Fresh", "2"],
                ["new", "New chat", "Local Only", "", "1"],
            ]),
            rows(&[
                ["recent", "Stale title", "Pending", "Stale", "1"],
                ["older", "Older chat", "Conflict", "Old", "0"],
            ]),
            &[],
        );
        assert_eq!(
            merged,
            rows(&[
                ["recent", "Fresh title", "Synced", "Fresh", "2"],
                ["new", "New chat", "Local Only", "", "1"],
                ["older", "Older chat", "Conflict", "Old", "0"],
            ])
        );
    }

    #[test]
    fn refreshed_history_rows_do_not_restore_removed_conversations() {
        let merged = merge_conversation_rows(
            rows(&[["recent", "Recent", "Synced", "", "3"]]),
            rows(&[["deleted", "Deleted", "Pending", "", "2"]]),
            &["deleted".into()],
        );
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].0, "recent");
    }

    struct TemporaryFiles(Vec<PathBuf>);

    impl Drop for TemporaryFiles {
        fn drop(&mut self) {
            for path in &self.0 {
                let _ = std::fs::remove_file(path);
                let _ = std::fs::remove_file(format!("{}-wal", path.display()));
                let _ = std::fs::remove_file(format!("{}-shm", path.display()));
            }
        }
    }

    struct ChildProcess(Child);

    impl Drop for ChildProcess {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    const LIVE_TASK_CHILD_DB_ENV: &str = "OWUICHY_LIVE_TASK_CHILD_DB";
    const LIVE_TASK_CHILD_INSTANCE_ENV: &str = "OWUICHY_LIVE_TASK_CHILD_INSTANCE";
    const LIVE_TASK_CHILD_CONVERSATION_ENV: &str = "OWUICHY_LIVE_TASK_CHILD_CONVERSATION";
    const LIVE_TASK_CHILD_READY_ENV: &str = "OWUICHY_LIVE_TASK_CHILD_READY";
    const LIVE_TASK_CHILD_COMPLETE_ENV: &str = "OWUICHY_LIVE_TASK_CHILD_COMPLETE";

    struct LiveCredentialCleanup(CredentialId);

    impl Drop for LiveCredentialCleanup {
        fn drop(&mut self) {
            let _ = KeyringSecretStore.delete(self.0);
        }
    }

    struct LiveRemoteChatCleanup {
        client: Arc<OpenWebUiClient>,
        chat_id: Option<String>,
    }

    async fn delete_and_verify_live_chat(
        client: &OpenWebUiClient,
        chat_id: &str,
    ) -> Result<(), &'static str> {
        let _ = client.stop_chat_tasks(chat_id).await;
        match client.delete_chat(chat_id).await {
            Ok(())
            | Err(OpenWebUiError::HttpStatus {
                status: 404 | 410, ..
            }) => {}
            Err(_) => return Err("DELETE failed for the disposable chat"),
        }
        let chats = client
            .list_chats()
            .await
            .map_err(|_| "authenticated chat listing failed during cleanup")?;
        if chats
            .iter()
            .any(|chat| chat.get("id").and_then(Value::as_str) == Some(chat_id))
        {
            return Err("the exact disposable chat remains after DELETE");
        }
        Ok(())
    }

    impl Drop for LiveRemoteChatCleanup {
        fn drop(&mut self) {
            let Some(chat_id) = self.chat_id.take() else {
                return;
            };
            let client = self.client.clone();
            let _ = std::thread::spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    eprintln!("cleanup runtime could not verify disposable chat absence");
                    return;
                };
                if runtime
                    .block_on(delete_and_verify_live_chat(&client, &chat_id))
                    .is_err()
                {
                    eprintln!("cleanup could not verify disposable chat absence");
                }
            })
            .join();
        }
    }

    #[test]
    fn test_sync_worker_lease_override_is_positive_and_bounded() {
        assert_eq!(parse_test_sync_worker_lease_ms(Some("800")), Some(800));
        assert_eq!(parse_test_sync_worker_lease_ms(Some("1")), Some(1));
        assert_eq!(parse_test_sync_worker_lease_ms(Some("0")), None);
        assert_eq!(parse_test_sync_worker_lease_ms(Some("60001")), None);
        assert_eq!(parse_test_sync_worker_lease_ms(Some("invalid")), None);
        assert_eq!(parse_test_sync_worker_lease_ms(None), None);
    }

    #[test]
    fn sync_worker_startup_retries_and_reports_initialization_failure() {
        let attempts = std::cell::Cell::new(0);
        let errors = std::cell::RefCell::new(Vec::new());
        let value = retry_sync_worker_startup(
            || {
                attempts.set(attempts.get() + 1);
                if attempts.get() == 1 {
                    Err("database unavailable".to_owned())
                } else {
                    Ok("ready")
                }
            },
            |error| errors.borrow_mut().push(error.to_owned()),
            |_| {},
        );

        assert_eq!(value, "ready");
        assert_eq!(attempts.get(), 2);
        assert_eq!(&*errors.borrow(), &["database unavailable"]);
    }

    #[test]
    fn remote_chat_discovery_is_immediate_then_periodic() {
        let start = Instant::now();
        assert!(should_discover_remote_chats(None, start));
        assert!(!should_discover_remote_chats(
            Some(start),
            start + Duration::from_secs(59)
        ));
        assert!(should_discover_remote_chats(
            Some(start),
            start + Duration::from_secs(60)
        ));
    }

    #[test]
    fn generation_owner_identity_distinguishes_live_and_stale_processes() {
        let current = current_generation_owner().unwrap();
        assert!(generation_owner_is_alive(&current));

        let boot_id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap();
        let stale_pid = format!("{}|{}|1", boot_id.trim(), u32::MAX);
        assert!(!generation_owner_is_alive(&stale_pid));

        let reused_pid = format!("{}|{}|0", boot_id.trim(), std::process::id());
        assert!(!generation_owner_is_alive(&reused_pid));
        assert!(!generation_owner_is_alive("malformed-owner"));
    }

    #[test]
    fn unreadable_generation_owner_identity_is_treated_as_stale() {
        let process_stat_unreadable = super::generation_owner_is_alive_with(
            "boot-id|4242|123456",
            || Ok("boot-id".to_owned()),
            |_| Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
        );
        assert!(!process_stat_unreadable);

        let boot_id_unreadable = super::generation_owner_is_alive_with(
            "boot-id|4242|123456",
            || Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
            |_| panic!("process stat must not be read without a boot identity"),
        );
        assert!(!boot_id_unreadable);
    }

    #[test]
    fn startup_recovery_interrupts_a_direct_generation_after_its_owner_is_killed() {
        const OWNER_FILE_ENV: &str = "OWUICHY_GENERATION_OWNER_FILE";
        let directory = std::env::temp_dir();
        let suffix = Uuid::new_v4();
        let database = directory.join(format!("owuichy-kill-{suffix}.sqlite3"));
        let owner_file = directory.join(format!("owuichy-kill-{suffix}.owner"));
        let _cleanup = TemporaryFiles(vec![database.clone(), owner_file.clone()]);

        let mut owner_process = ChildProcess(
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "ui_backend::tests::generation_owner_child_for_kill_test",
                    "--nocapture",
                ])
                .env(OWNER_FILE_ENV, &owner_file)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while !owner_file.exists() && Instant::now() < deadline {
            if let Some(status) = owner_process.0.try_wait().unwrap() {
                panic!("generation owner exited before publishing identity: {status}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let owner = std::fs::read_to_string(&owner_file)
            .expect("child generation owner should publish its identity");

        let (conversation_id, assistant_id) = {
            let mut app = AppCore::open(&database).unwrap();
            let mut conversation = app.create_conversation("Killed Direct generation").unwrap();
            let user_id = app
                .append_message(
                    &mut conversation,
                    None,
                    MessageRole::User,
                    vec![ContentBlock::Text("Keep this prompt".into())],
                    None,
                    None,
                )
                .unwrap();
            let assistant_id = app
                .append_message(
                    &mut conversation,
                    Some(user_id),
                    MessageRole::Assistant,
                    vec![ContentBlock::Text("partial answer".into())],
                    Some("openai-compatible".into()),
                    Some("test-model".into()),
                )
                .unwrap();
            app.start_generation(
                &mut conversation,
                assistant_id,
                GenerationRoute::Direct,
                owner.trim(),
            )
            .unwrap();
            (conversation.id, assistant_id)
        };

        owner_process.0.kill().unwrap();
        let _ = owner_process.0.wait().unwrap();
        assert!(!generation_owner_is_alive(owner.trim()));

        let mut restarted = AppCore::open(&database).unwrap();
        assert_eq!(
            restarted
                .recover_stale_generations(generation_owner_is_alive)
                .unwrap(),
            1
        );
        assert_eq!(
            restarted
                .recover_stale_generations(generation_owner_is_alive)
                .unwrap(),
            0
        );
        let recovered = restarted
            .load_conversation(conversation_id)
            .unwrap()
            .unwrap();
        let assistant = recovered
            .messages
            .iter()
            .find(|message| message.id == assistant_id)
            .unwrap();
        assert_eq!(
            assistant.generation_state(),
            Some(GenerationState::Interrupted)
        );
        assert_eq!(
            assistant.content_blocks,
            vec![ContentBlock::Text("partial answer".into())]
        );
        assert_eq!(recovered.messages.len(), 2);
        assert_eq!(
            recovered
                .messages
                .iter()
                .find(|message| message.role == MessageRole::User)
                .unwrap()
                .content_blocks,
            vec![ContentBlock::Text("Keep this prompt".into())]
        );
    }

    #[tokio::test]
    #[ignore = "requires OWUI_API_KEY, live network, and unlocked Secret Service; creates/deletes one disposable chat"]
    async fn live_task_recovery_reconciles_after_generation_owner_process_is_killed() {
        run_live_task_process_probe(false).await;
    }

    #[tokio::test]
    #[ignore = "requires OWUI_API_KEY, live network, and unlocked Secret Service; creates/deletes one disposable chat"]
    async fn live_completed_task_reconciliation_after_generation_owner_process_is_killed() {
        run_live_task_process_probe(true).await;
    }

    async fn run_live_task_process_probe(import_completed_remote_answer: bool) {
        const MODEL: &str = "nemotron-3-nano:30b";
        const TEST_NAME: &str = "ui_backend::tests::live_task_generation_child_process";
        let base_url =
            std::env::var("OWUI_BASE_URL").unwrap_or_else(|_| "https://chat.mmb2.click".into());
        let api_key = std::env::var("OWUI_API_KEY")
            .ok()
            .filter(|key| !key.trim().is_empty())
            .expect("OWUI_API_KEY is required for the live process-recovery probe");
        let auth = || OpenWebUiAuth::ApiKey(SecretValue::new(api_key.clone()));
        let database = std::env::temp_dir().join(format!(
            "omarchy-live-process-task-{}.sqlite3",
            Uuid::new_v4()
        ));
        let ready_file = database.with_extension("ready");
        let _temporary_files = TemporaryFiles(vec![database.clone(), ready_file.clone()]);

        let mut app = AppCore::open(&database).unwrap();
        let instance = app
            .save_openwebui_instance("Live process task recovery", base_url.clone(), auth())
            .unwrap();
        let _credential_cleanup = LiveCredentialCleanup(instance.credential_id);
        app.discover_openwebui_capabilities(instance.id)
            .await
            .unwrap();
        assert!(app
            .list_openwebui_instances()
            .unwrap()
            .iter()
            .find(|configured| configured.id == instance.id)
            .is_some_and(|configured| configured.model_ids.iter().any(|id| id == MODEL)));

        let client = Arc::new(OpenWebUiClient::new(&base_url, auth()).unwrap());
        let mut remote_cleanup = LiveRemoteChatCleanup {
            client: client.clone(),
            chat_id: None,
        };
        let mut seed = Conversation::new("Disposable process task recovery probe");
        let seed_user = seed
            .append_message(
                None,
                MessageRole::User,
                vec![ContentBlock::Text(
                    "Disposable process recovery context.".into(),
                )],
                None,
                None,
            )
            .unwrap();
        let seed_assistant = seed
            .append_message(
                Some(seed_user),
                MessageRole::Assistant,
                vec![ContentBlock::Text("Ready.".into())],
                None,
                Some(MODEL.into()),
            )
            .unwrap();
        let seed_payload = to_openwebui_chat(
            &seed,
            MODEL,
            &HashMap::from([
                (seed_user, Uuid::new_v4().to_string()),
                (seed_assistant, Uuid::new_v4().to_string()),
            ]),
        )
        .unwrap();
        let created = client.create_chat(&seed_payload).await.unwrap();
        let remote_chat_id = created["id"]
            .as_str()
            .expect("created disposable remote chat ID")
            .to_owned();
        remote_cleanup.chat_id = Some(remote_chat_id);

        let imported = app
            .import_openwebui_chat(instance.id, remote_cleanup.chat_id.as_deref().unwrap())
            .await
            .unwrap();
        let conversation_id = imported.id;
        app.set_conversation_sync_policy(conversation_id, SyncPolicy::Synced, Some(instance.id))
            .unwrap();
        let initial_sync = app
            .process_next_openwebui_sync(instance.id, 30_000)
            .await
            .unwrap()
            .expect("the imported chat sync-policy change should complete");
        assert_eq!(initial_sync.state, SyncQueueState::Completed);
        drop(app);

        let mut child = ChildProcess(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", TEST_NAME, "--ignored", "--nocapture"])
                .env(LIVE_TASK_CHILD_DB_ENV, &database)
                .env(LIVE_TASK_CHILD_INSTANCE_ENV, instance.id.to_string())
                .env(
                    LIVE_TASK_CHILD_CONVERSATION_ENV,
                    conversation_id.to_string(),
                )
                .env(LIVE_TASK_CHILD_READY_ENV, &ready_file)
                .env(
                    LIVE_TASK_CHILD_COMPLETE_ENV,
                    if import_completed_remote_answer {
                        "1"
                    } else {
                        "0"
                    },
                )
                .stdout(Stdio::null())
                .stderr(Stdio::inherit())
                .spawn()
                .unwrap(),
        );
        let ready_timeout = if import_completed_remote_answer {
            Duration::from_secs(240)
        } else {
            Duration::from_secs(90)
        };
        let deadline = Instant::now() + ready_timeout;
        while !ready_file.exists() && Instant::now() < deadline {
            if let Some(status) = child.0.try_wait().unwrap() {
                panic!("live generation child exited before persisting partial output: {status}");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            ready_file.exists(),
            "child should persist partial output promptly"
        );
        let marker = std::fs::read_to_string(&ready_file).unwrap();
        let mut marker_lines = marker.lines();
        let assistant_id = MessageId(
            Uuid::parse_str(marker_lines.next().expect("assistant ID marker"))
                .expect("valid assistant ID marker"),
        );
        let owner = marker_lines.next().expect("generation owner marker");
        assert!(
            generation_owner_is_alive(owner),
            "the child process should own the live generation before it is killed"
        );

        child.0.kill().unwrap();
        assert!(!child.0.wait().unwrap().success());
        assert!(
            !generation_owner_is_alive(owner),
            "the production owner check should detect the killed child"
        );

        let mut restarted = AppCore::open(&database).unwrap();
        assert_eq!(recover_startup_generations(&mut restarted).unwrap(), 1);
        let persisted = restarted
            .load_conversation(conversation_id)
            .unwrap()
            .unwrap();
        let interrupted = persisted
            .messages
            .iter()
            .find(|message| message.id == assistant_id)
            .expect("interrupted assistant remains in history");
        assert_eq!(
            interrupted.generation_state(),
            Some(GenerationState::Interrupted)
        );
        assert!(interrupted.generation_owner().is_none());
        assert!(interrupted
            .content_blocks
            .iter()
            .any(|block| { matches!(block, ContentBlock::Text(text) if !text.trim().is_empty()) }));
        let partial = interrupted.content_blocks.clone();

        let partial_text = partial
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<String>();

        if import_completed_remote_answer {
            let reconciled = restarted
                .reconcile_openwebui_chat(instance.id, conversation_id)
                .await
                .unwrap();
            assert!(restarted
                .openwebui_chat_task_ids(instance.id, conversation_id)
                .await
                .unwrap()
                .is_empty());
            assert_eq!(
                reconciled
                    .messages
                    .iter()
                    .filter(|message| message.role == MessageRole::User)
                    .count(),
                2,
                "the seed and one Search prompt should remain; restart must not replay the user's turn"
            );
            let completed_assistant = reconciled
                .messages
                .iter()
                .find(|message| message.id == assistant_id)
                .expect("exact-chat reconciliation should preserve the assistant identity");
            let completed_text = completed_assistant
                .content_blocks
                .iter()
                .filter_map(|block| match block {
                    ContentBlock::Text(text) => Some(text.as_str()),
                    _ => None,
                })
                .collect::<String>();
            assert!(!completed_text.trim().is_empty());
            assert_ne!(completed_text, partial_text);
            assert_eq!(
                completed_assistant.generation_state(),
                Some(GenerationState::Completed)
            );
            assert_eq!(
                completed_assistant
                    .metadata
                    .get("openwebui.incomplete")
                    .map(String::as_str),
                Some("false")
            );
            assert!(!completed_assistant
                .metadata
                .contains_key("generation.remote_task_status"));
        } else {
            let mut reconciled = restarted
                .reconcile_openwebui_generation_tasks(instance.id, conversation_id)
                .await
                .unwrap();
            let status = reconciled
                .messages
                .iter()
                .find(|message| message.id == assistant_id)
                .and_then(|message| message.metadata.get("generation.remote_task_status"))
                .map(|status| status.as_str().to_owned())
                .expect("reopened app should persist remote task status");
            assert!(matches!(status.as_str(), "active" | "inactive"));
            let reconciled_assistant = reconciled
                .messages
                .iter()
                .find(|message| message.id == assistant_id)
                .unwrap();
            assert_eq!(reconciled_assistant.content_blocks, partial);
            if status == "active" {
                let _stopped = restarted
                    .stop_openwebui_chat_task(instance.id, conversation_id)
                    .await
                    .unwrap();
                let task_ids = restarted
                    .openwebui_chat_task_ids(instance.id, conversation_id)
                    .await
                    .unwrap();
                assert!(task_ids.is_empty(), "the remote task should finish or stop");
                reconciled = restarted
                    .reconcile_openwebui_generation_tasks(instance.id, conversation_id)
                    .await
                    .unwrap();
                let final_assistant = reconciled
                    .messages
                    .iter()
                    .find(|message| message.id == assistant_id)
                    .unwrap();
                assert_eq!(
                    final_assistant
                        .metadata
                        .get("generation.remote_task_status")
                        .map(String::as_str),
                    Some("inactive")
                );
                assert_eq!(final_assistant.content_blocks, partial);
            } else {
                assert!(restarted
                    .openwebui_chat_task_ids(instance.id, conversation_id)
                    .await
                    .unwrap()
                    .is_empty());
            }
        }

        delete_and_verify_live_chat(&client, remote_cleanup.chat_id.as_deref().unwrap())
            .await
            .expect("delete and verify the exact disposable remote chat");
        remote_cleanup.chat_id = None;
    }

    #[tokio::test]
    #[ignore = "child process helper for the ignored live OpenWebUI task probes"]
    async fn live_task_generation_child_process() {
        if std::env::var_os(LIVE_TASK_CHILD_DB_ENV).is_some() {
            run_live_task_generation_child().await;
        }
    }

    async fn run_live_task_generation_child() {
        const MODEL: &str = "nemotron-3-nano:30b";
        let database = std::env::var(LIVE_TASK_CHILD_DB_ENV).unwrap();
        let wait_for_remote_completion =
            std::env::var(LIVE_TASK_CHILD_COMPLETE_ENV).ok().as_deref() == Some("1");
        let instance_id =
            Uuid::parse_str(&std::env::var(LIVE_TASK_CHILD_INSTANCE_ENV).unwrap()).unwrap();
        let conversation_id = ConversationId(
            Uuid::parse_str(&std::env::var(LIVE_TASK_CHILD_CONVERSATION_ENV).unwrap()).unwrap(),
        );
        let ready_file = std::env::var(LIVE_TASK_CHILD_READY_ENV).unwrap();
        let mut app = AppCore::open(database).unwrap();
        let mut conversation = app.load_conversation(conversation_id).unwrap().unwrap();
        let prompt = if wait_for_remote_completion {
            "Search the web for one recent Rust async runtime development, cite sources, and write a concise summary of about 250 words."
        } else {
            "Search the web for recent Rust async runtime developments, compare several sources, and write a detailed 1200-word analysis."
        };
        let parent_id = conversation.active_message_id;
        let user_id = app
            .append_message(
                &mut conversation,
                parent_id,
                MessageRole::User,
                vec![ContentBlock::Text(prompt.into())],
                None,
                None,
            )
            .unwrap();
        let remote_assistant_id = Uuid::new_v4();
        let assistant_id = app
            .append_openwebui_assistant_placeholder(
                &mut conversation,
                Some(user_id),
                instance_id,
                remote_assistant_id,
            )
            .unwrap();
        let owner = current_generation_owner().unwrap();
        app.start_generation(
            &mut conversation,
            assistant_id,
            GenerationRoute::OpenWebUi,
            &owner,
        )
        .unwrap();
        let request_messages = live_task_request_messages(&conversation);
        let mut stream = app
            .start_openwebui_search(
                instance_id,
                conversation_id,
                MODEL,
                remote_assistant_id,
                Uuid::new_v4(),
                request_messages,
            )
            .await
            .unwrap();
        let partial = tokio::time::timeout(Duration::from_secs(60), async {
            let mut partial = String::new();
            while let Some(delta) = stream.next().await {
                let delta = delta.expect("read live OpenWebUI task stream");
                if let Some(text) = delta.content {
                    if delta.replace {
                        partial = text;
                    } else {
                        partial.push_str(&text);
                    }
                    if !partial.trim().is_empty() {
                        return Some(partial);
                    }
                }
            }
            None
        })
        .await
        .expect("live OpenWebUI should stream partial output within 60 seconds")
        .expect("live task should produce nonempty partial output");
        app.update_openwebui_assistant_content(
            &mut conversation,
            assistant_id,
            instance_id,
            partial,
        )
        .unwrap();
        if wait_for_remote_completion {
            tokio::time::timeout(Duration::from_secs(180), async {
                while let Some(delta) = stream.next().await {
                    delta.expect("drain live OpenWebUI task to remote completion");
                }
            })
            .await
            .expect("the real Search turn should complete within 180 seconds");
            let task_deadline = Instant::now() + Duration::from_secs(30);
            loop {
                if app
                    .openwebui_chat_task_ids(instance_id, conversation_id)
                    .await
                    .unwrap()
                    .is_empty()
                {
                    break;
                }
                assert!(
                    Instant::now() < task_deadline,
                    "completed Search stream should leave no active remote task"
                );
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        } else {
            assert!(!app
                .openwebui_chat_task_ids(instance_id, conversation_id)
                .await
                .unwrap()
                .is_empty());
        }
        std::fs::write(&ready_file, format!("{assistant_id}\n{owner}\n")).unwrap();
        std::future::pending::<()>().await;
    }

    fn live_task_request_messages(conversation: &Conversation) -> Vec<Value> {
        conversation
            .messages
            .iter()
            .filter_map(|message| {
                let role = match message.role {
                    MessageRole::System => "system",
                    MessageRole::User => "user",
                    MessageRole::Assistant => "assistant",
                };
                let content = message
                    .content_blocks
                    .iter()
                    .filter_map(|block| match block {
                        ContentBlock::Text(text) => Some(text.as_str()),
                        ContentBlock::Reasoning(_)
                        | ContentBlock::Source(_)
                        | ContentBlock::Attachment(_) => None,
                    })
                    .collect::<String>();
                if role == "assistant" && content.is_empty() {
                    None
                } else {
                    Some(json!({"role": role, "content": content}))
                }
            })
            .collect()
    }

    #[test]
    fn generation_owner_child_for_kill_test() {
        let Some(owner_file) = std::env::var_os("OWUICHY_GENERATION_OWNER_FILE") else {
            return;
        };
        std::fs::write(owner_file, current_generation_owner().unwrap()).unwrap();
        loop {
            std::thread::park_timeout(Duration::from_millis(100));
        }
    }

    #[test]
    fn presentation_mode_override_and_bar_activation_are_explicit() {
        assert!(is_bar_activation(Some("1")));
        assert!(!is_bar_activation(Some("0")));
        assert!(!is_bar_activation(None));
        assert!(integration_enabled(Some("omarchy"), false, false));
        assert!(!integration_enabled(Some("native"), true, true));
        assert!(integration_enabled(None, false, true));
        assert!(!integration_enabled(None, false, false));
    }

    #[test]
    fn configured_openwebui_defaults_new_chats_to_synced_openwebui_search() {
        let defaults = new_conversation_defaults(true, true);

        assert_eq!(defaults.inference_route, "Open WebUI");
        assert_eq!(defaults.sync_policy, SyncPolicy::Synced);
        assert!(defaults.search_enabled);
    }

    #[test]
    fn openwebui_without_search_capability_keeps_route_but_disables_search() {
        let defaults = new_conversation_defaults(true, false);

        assert_eq!(defaults.inference_route, "Open WebUI");
        assert_eq!(defaults.sync_policy, SyncPolicy::Synced);
        assert!(!defaults.search_enabled);
    }

    #[test]
    fn new_chats_remain_direct_and_local_without_openwebui() {
        let defaults = new_conversation_defaults(false, false);

        assert_eq!(defaults.inference_route, "Direct");
        assert_eq!(defaults.sync_policy, SyncPolicy::LocalOnly);
        assert!(!defaults.search_enabled);
    }

    #[test]
    fn parses_hex_values_from_omarchy_colors_toml() {
        let palette = parse_omarchy_palette(
            r##"
background = "#101010"
foreground = "#eeeeee"
accent = "#3366ff"
muted = "#999999"
red = "#ff4455"
"##,
        );

        assert_eq!(
            palette,
            Some([
                "#101010".to_owned(),
                "#eeeeee".to_owned(),
                "#3366ff".to_owned(),
                "#999999".to_owned(),
                "#ff4455".to_owned(),
            ])
        );
    }

    #[test]
    fn omarchy_palette_accepts_legacy_names_and_ansi_fallbacks() {
        let legacy = parse_omarchy_palette(
            "bg = \"#101010\"\nfg = \"#eeeeee\"\naccent = \"#3366ff\"\ncolor1 = \"#ff4455\"\n",
        );
        assert_eq!(
            legacy,
            Some([
                "#101010".to_owned(),
                "#eeeeee".to_owned(),
                "#3366ff".to_owned(),
                "#eeeeee".to_owned(),
                "#ff4455".to_owned(),
            ])
        );

        let ansi = parse_omarchy_palette(
            "color0 = \"#202020\"\ncolor7 = \"#dddddd\"\ncolor4 = \"#4477ff\"\ncolor8 = \"#777777\"\ncolor1 = \"#ff0000\"\n",
        );
        assert_eq!(
            ansi,
            Some([
                "#202020".to_owned(),
                "#dddddd".to_owned(),
                "#4477ff".to_owned(),
                "#777777".to_owned(),
                "#ff0000".to_owned(),
            ])
        );
    }

    #[test]
    fn omarchy_palette_prefers_canonical_names_over_legacy() {
        let palette = parse_omarchy_palette(
            "background = \"#111111\"\nbg = \"#999999\"\nforeground = \"#eeeeee\"\naccent = \"#3366ff\"\nred = \"#ff4455\"\n",
        )
        .expect("palette");
        assert_eq!(palette[0], "#111111");
    }

    #[test]
    fn omarchy_palette_rejects_incomplete_or_invalid_values() {
        // Missing urgent source: the whole palette is rejected so the caller falls back.
        assert_eq!(
            parse_omarchy_palette(
                "background = \"#101010\"\nforeground = \"#eeeeee\"\naccent = \"#3366ff\"\n"
            ),
            None
        );
        // Non-hex or shorthand values are not mapped.
        assert_eq!(
            parse_omarchy_palette("background = \"#fff\"\nforeground = \"#eeeeee\"\naccent = \"#3366ff\"\nred = \"#ff4455\"\n"),
            None
        );
        assert_eq!(
            parse_omarchy_palette("background = \"oops\"\nforeground = \"#eeeeee\"\naccent = \"#3366ff\"\nred = \"#ff4455\"\n"),
            None
        );
    }

    #[test]
    fn omarchy_syntax_hues_come_from_named_colors_then_ansi_slots() {
        let named = parse_omarchy_syntax(
            "red = \"#c900c4\"\ngreen = \"#4a2fd0\"\nbright_blue = \"#5482ff\"\norange = \"#026fde\"\ncolor1 = \"#111111\"\n",
        );
        let named: Value = serde_json::from_str(&named).expect("valid json");
        assert_eq!(named["red"], "#c900c4", "a named color beats its ANSI slot");
        assert_eq!(named["green"], "#4a2fd0");
        assert_eq!(named["bright_blue"], "#5482ff");
        assert_eq!(named["orange"], "#026fde");
        assert!(named.get("yellow").is_none());

        let ansi = parse_omarchy_syntax(
            "color1 = \"#aa0000\"\ncolor4 = \"#0000aa\"\ncolor12 = \"#5555ff\"\n",
        );
        let ansi: Value = serde_json::from_str(&ansi).expect("valid json");
        assert_eq!(ansi["red"], "#aa0000");
        assert_eq!(ansi["blue"], "#0000aa");
        assert_eq!(ansi["bright_blue"], "#5555ff");
        assert!(ansi.get("orange").is_none(), "orange has no ANSI slot");
    }

    #[test]
    fn omarchy_syntax_ignores_malformed_colors_and_empty_themes() {
        assert_eq!(parse_omarchy_syntax(""), "{}");
        assert_eq!(
            parse_omarchy_syntax("red = \"oops\"\nblue = \"#12\"\n"),
            "{}"
        );
    }

    #[test]
    fn omarchy_shell_parses_control_states_and_surfaces() {
        // Verbatim excerpt of Omarchy 4.0.6's generated shell.toml for a light theme.
        let tokens = parse_omarchy_shell(
            r##"
[controls]
# Normal: idle control chrome.
normal-color        = "#212121"
normal-fill-alpha   = 0.04
normal-border       = "#212121"
normal-border-width = 1
normal-border-alpha = 0.4
hover-cursor-color        = "#212121"
hover-cursor-fill-alpha   = 0.08
hover-cursor-border       = "#212121"
hover-cursor-border-width = 1
hover-cursor-border-alpha = 0.25
selected-color        = "#212121"
selected-fill-alpha   = 0.18
selected-border-width = 0
pressed-fill-alpha   = 0.22
selection-fill-alpha = 0.35

[spacing]
scale = 1.0

[font]
base-size = 12

[popups]
background       = "#fafafa"
border           = "hyprland.active-border"
border-alpha     = 1.0

[tooltip]
background       = "#fafafa"
background-alpha = 0.97
border           = "hyprland.active-border-foreground"
"##,
        );
        assert_eq!(tokens.normal.color, Some([0x21, 0x21, 0x21]));
        assert_eq!(tokens.normal.fill_alpha, Some(0.04));
        assert_eq!(tokens.normal.border_alpha, Some(0.40));
        assert_eq!(tokens.normal.border_width, Some(1));
        assert_eq!(tokens.hover.color, Some([0x21, 0x21, 0x21]));
        assert_eq!(tokens.hover.fill_alpha, Some(0.08));
        assert_eq!(tokens.hover.border_alpha, Some(0.25));
        assert_eq!(tokens.selected.fill_alpha, Some(0.18));
        assert_eq!(tokens.selected.border_width, Some(0));
        assert_eq!(tokens.pressed_fill_alpha, Some(0.22));
        assert_eq!(tokens.selection_fill_alpha, Some(0.35));
        assert_eq!(tokens.font_base_size, Some(12));
        // Non-hex role references are "absent": the QML side resolves them to
        // the palette's foreground/accent rather than a wrong literal.
        assert_eq!(tokens.popup_border, None, "hyprland.* refs are not hex");
        assert_eq!(tokens.tooltip_background, Some([0xfa, 0xfa, 0xfa]));
        assert_eq!(tokens.menu_background, None, "section absent");
    }

    #[test]
    fn omarchy_shell_defaults_when_file_is_missing_or_broken() {
        let empty = parse_omarchy_shell("");
        assert_eq!(empty, OmarchyShellTokens::default());
        assert_eq!(
            empty.to_json(),
            parse_omarchy_shell("[controls\n= = =\n").to_json()
        );
        let json: Value = serde_json::from_str(&empty.to_json()).expect("valid json");
        assert_eq!(json["normal"]["fillAlpha"], Value::Null);
        assert_eq!(json["fontBaseSize"], Value::Null);
    }

    #[test]
    fn omarchy_shell_clamps_out_of_range_numbers() {
        let tokens = parse_omarchy_shell(
            "[controls]\nnormal-fill-alpha = 7\nnormal-border-width = -3\n[font]\nbase-size = 0.2\n",
        );
        assert_eq!(tokens.normal.fill_alpha, Some(1.0));
        assert_eq!(tokens.normal.border_width, Some(0));
        assert_eq!(
            tokens.font_base_size, None,
            "sub-pixel base sizes are ignored"
        );
    }

    #[test]
    fn renders_search_sources_outside_assistant_text() {
        let message = Message {
            id: MessageId(Uuid::new_v4()),
            parent_id: None,
            role: MessageRole::Assistant,
            timestamp_ms: 1,
            provider: None,
            model: None,
            content_blocks: vec![
                ContentBlock::Text("Answer".into()),
                ContentBlock::Reasoning("Private reasoning".into()),
                ContentBlock::Source(Source {
                    title: "<img src=x onerror=alert(1)>Release notes".into(),
                    url: "https://example.test/release".into(),
                    snippet: Some("Published today".into()),
                }),
            ],
            metadata: BTreeMap::new(),
            remote_mappings: BTreeMap::new(),
        };

        let rendered = render_message(&message);
        assert!(rendered.contains("<p><strong>Assistant:</strong></p>"));
        assert!(rendered.contains("<p>Answer</p>"));
        assert!(rendered.contains("<blockquote>"));
        assert!(rendered.contains("Private reasoning"));
        assert!(rendered.contains("href=\"https://example.test/release\""));
        assert!(rendered.contains("&lt;img src=x onerror=alert(1)&gt;Release notes"));
        assert!(!rendered.contains("<img src=x"));
        assert!(rendered.contains("Published today"));
    }

    #[test]
    fn renders_search_sources_as_an_ordered_linked_list() {
        let message = Message {
            id: MessageId(Uuid::new_v4()),
            parent_id: None,
            role: MessageRole::Assistant,
            timestamp_ms: 1,
            provider: None,
            model: None,
            content_blocks: vec![
                ContentBlock::Text("Answer with citations [1] and [2].".into()),
                ContentBlock::Source(Source {
                    title: "First source".into(),
                    url: "https://example.test/first".into(),
                    snippet: Some("First detail".into()),
                }),
                ContentBlock::Source(Source {
                    title: "Second source".into(),
                    url: "https://example.test/second".into(),
                    snippet: Some("Second detail".into()),
                }),
            ],
            metadata: BTreeMap::new(),
            remote_mappings: BTreeMap::new(),
        };

        let rendered = render_message(&message);

        assert!(rendered.contains("<!--owuichy-sources:2-->"));
        assert!(rendered.contains("<a href=\"https://example.test/first\">First source</a>"));
        assert!(rendered.contains("<small>example.test</small>"));
        assert!(rendered.contains("<a href=\"https://example.test/second\">Second source</a>"));
        assert!(rendered.contains("First detail"));
        assert!(rendered.contains("Second detail"));
    }

    #[test]
    fn sources_render_one_link_line_each_with_expandable_detail() {
        let long = "word ".repeat(200);
        let sources = vec![
            Source {
                title: "Long".into(),
                url: "https://www.example.test/a/b?q=1".into(),
                snippet: Some(long.clone()),
            },
            Source {
                title: "Bare".into(),
                url: "https://other.test".into(),
                snippet: None,
            },
        ];
        let block = render_sources_block(&sources);
        assert_eq!(block.matches(SOURCE_ITEM_MARKER).count(), 2);
        let (first_line, first_detail) = block
            .split(SOURCE_ITEM_MARKER)
            .nth(1)
            .and_then(|item| item.split_once(SOURCE_DETAIL_MARKER))
            .expect("item has a detail section");
        assert!(first_line.contains("<small>example.test</small>"));
        assert!(!first_line.contains("word"), "the link line stays short");
        assert!(first_detail.contains(long.trim()));
    }

    #[test]
    fn links_numeric_citations_only_to_matching_safe_sources() {
        let message = Message {
            id: MessageId(Uuid::new_v4()),
            parent_id: None,
            role: MessageRole::Assistant,
            timestamp_ms: 1,
            provider: None,
            model: None,
            content_blocks: vec![
                ContentBlock::Text(
                    "Claims are backed by [1] and [2]. Existing [link](https://existing.test) and inline code `[1]` stay intact.\n\n```text\n[1]\n```".into(),
                ),
                ContentBlock::Source(Source {
                    title: "Safe source".into(),
                    url: "https://example.test/safe".into(),
                    snippet: None,
                }),
                ContentBlock::Source(Source {
                    title: "Unsafe source".into(),
                    url: "javascript:alert(1)".into(),
                    snippet: None,
                }),
            ],
            metadata: BTreeMap::new(),
            remote_mappings: BTreeMap::new(),
        };

        let rendered = render_message(&message);

        assert!(
            rendered.contains("<a href=\"https://example.test/safe\">[1]</a>"),
            "{rendered}"
        );
        assert!(rendered.contains("<a href=\"https://existing.test\">link</a>"));
        assert!(rendered.contains("<code>[1]</code>"));
        assert!(rendered.contains("[2]"));
        assert!(!rendered.contains("href=\"javascript:"));
    }

    #[test]
    fn interrupted_generation_renders_partial_answer_and_recovery_guidance() {
        let mut message = Message {
            id: MessageId(Uuid::new_v4()),
            parent_id: None,
            role: MessageRole::Assistant,
            timestamp_ms: 1,
            provider: Some("openai-compatible".into()),
            model: Some("test-model".into()),
            content_blocks: vec![ContentBlock::Text("partial answer".into())],
            metadata: BTreeMap::new(),
            remote_mappings: BTreeMap::new(),
        };
        message.set_generation_operation(
            GenerationRoute::Direct,
            GenerationState::Interrupted,
            None,
        );

        let rendered = render_message(&message);

        assert!(rendered.contains("partial answer"));
        assert!(rendered.contains("Response interrupted"));
        assert!(rendered.contains("Edit &amp; Resubmit"));
    }

    #[test]
    fn interrupted_openwebui_generation_warns_before_resubmitting() {
        let mut message = Message {
            id: MessageId(Uuid::new_v4()),
            parent_id: None,
            role: MessageRole::Assistant,
            timestamp_ms: 1,
            provider: Some("openwebui".into()),
            model: Some("test-model".into()),
            content_blocks: vec![ContentBlock::Text("partial remote answer".into())],
            metadata: BTreeMap::new(),
            remote_mappings: BTreeMap::new(),
        };
        message.set_generation_operation(
            GenerationRoute::OpenWebUi,
            GenerationState::Interrupted,
            None,
        );

        let rendered = render_message(&message);

        assert!(rendered.contains("partial remote answer"));
        assert!(rendered.contains("remote task may still be running"));
        assert!(rendered.contains("Check Open WebUI history before retrying"));
        assert!(!rendered.contains("Edit &amp; Resubmit"));
    }

    #[test]
    fn interrupted_openwebui_generation_reports_confirmed_active_remote_task() {
        let mut message = Message {
            id: MessageId(Uuid::new_v4()),
            parent_id: None,
            role: MessageRole::Assistant,
            timestamp_ms: 1,
            provider: Some("openwebui".into()),
            model: Some("test-model".into()),
            content_blocks: vec![ContentBlock::Text("partial remote answer".into())],
            metadata: BTreeMap::new(),
            remote_mappings: BTreeMap::new(),
        };
        message.set_generation_operation(
            GenerationRoute::OpenWebUi,
            GenerationState::Interrupted,
            None,
        );
        message
            .metadata
            .insert("generation.remote_task_status".into(), "active".into());

        let rendered = render_message(&message);

        assert!(rendered.contains("Open WebUI confirms the remote task is still running"));
        assert!(!rendered.contains("remote task may still be running"));
    }

    #[test]
    fn interrupted_openwebui_generation_reports_no_active_remote_task() {
        let mut message = Message {
            id: MessageId(Uuid::new_v4()),
            parent_id: None,
            role: MessageRole::Assistant,
            timestamp_ms: 1,
            provider: Some("openwebui".into()),
            model: Some("test-model".into()),
            content_blocks: vec![ContentBlock::Text("partial remote answer".into())],
            metadata: BTreeMap::new(),
            remote_mappings: BTreeMap::new(),
        };
        message.set_generation_operation(
            GenerationRoute::OpenWebUi,
            GenerationState::Interrupted,
            None,
        );
        message
            .metadata
            .insert("generation.remote_task_status".into(), "inactive".into());

        let rendered = render_message(&message);

        assert!(rendered.contains("No active Open WebUI task was found"));
        assert!(rendered.contains("Check Open WebUI history before retrying"));
    }

    #[test]
    fn interrupted_generation_with_unknown_route_warns_about_remote_status() {
        let mut message = Message {
            id: MessageId(Uuid::new_v4()),
            parent_id: None,
            role: MessageRole::Assistant,
            timestamp_ms: 1,
            provider: None,
            model: None,
            content_blocks: vec![ContentBlock::Text("partial answer".into())],
            metadata: BTreeMap::new(),
            remote_mappings: BTreeMap::new(),
        };
        message.set_generation_operation(
            GenerationRoute::Direct,
            GenerationState::Interrupted,
            None,
        );
        message
            .metadata
            .insert("generation.route".into(), "future-route".into());

        let rendered = render_message(&message);

        assert!(rendered.contains("partial answer"));
        assert!(rendered.contains("route is unknown"));
        assert!(rendered.contains("remote task may still be running"));
        assert!(rendered.contains("Check Open WebUI history before retrying"));
        assert!(!rendered.contains("Edit &amp; Resubmit"));
    }

    #[test]
    fn renders_text_attachment_as_a_separate_file_reference() {
        let message = Message {
            id: MessageId(Uuid::new_v4()),
            parent_id: None,
            role: MessageRole::User,
            timestamp_ms: 0,
            provider: None,
            model: None,
            content_blocks: vec![
                ContentBlock::Text("Please summarize".into()),
                ContentBlock::Attachment(TextAttachment {
                    name: "<img src=x onerror=alert(1)>.md".into(),
                    media_type: "text/markdown\"><script>".into(),
                    contents: "# private details".into(),
                }),
            ],
            metadata: BTreeMap::new(),
            remote_mappings: BTreeMap::new(),
        };

        let rendered = render_message(&message);

        assert!(rendered.contains("&lt;img src=x onerror=alert(1)&gt;.md"));
        assert!(rendered.contains("text/markdown&quot;&gt;&lt;script&gt;"));
        assert!(!rendered.contains("<img"));
        assert!(!rendered.contains("<script>"));
        assert!(!rendered.contains("private details"));
    }

    #[test]
    fn reads_bounded_utf8_text_attachments_and_rejects_binary_files() {
        let stem = format!("omarchy-attachment-{}", Uuid::new_v4());
        let text_path = std::env::temp_dir().join(format!("{stem}.md"));
        let binary_path = std::env::temp_dir().join(format!("{stem}.png"));
        let invalid_utf8_path = std::env::temp_dir().join(format!("{stem}.txt"));
        let oversized_path = std::env::temp_dir().join(format!("{stem}.large.txt"));
        std::fs::write(&text_path, "# safe notes").unwrap();
        std::fs::write(&binary_path, [0u8, 1, 2, 3]).unwrap();
        std::fs::write(&invalid_utf8_path, [0xff, 0xfe]).unwrap();
        std::fs::write(
            &oversized_path,
            vec![b'a'; MAX_TEXT_ATTACHMENT_BYTES as usize + 1],
        )
        .unwrap();

        let attachment = read_text_attachment(&text_path).unwrap();
        assert_eq!(attachment.name, format!("{stem}.md"));
        assert_eq!(attachment.media_type, "text/markdown");
        assert_eq!(attachment.contents, "# safe notes");
        assert!(read_text_attachment(&binary_path).is_err());
        assert!(read_text_attachment(&invalid_utf8_path).is_err());
        assert!(read_text_attachment(&oversized_path).is_err());

        let _ = std::fs::remove_file(text_path);
        let _ = std::fs::remove_file(binary_path);
        let _ = std::fs::remove_file(invalid_utf8_path);
        let _ = std::fs::remove_file(oversized_path);
    }

    #[test]
    fn staged_text_attachments_are_conversation_scoped_and_bounded() {
        let conversation_id = ConversationId(Uuid::new_v4());
        let other_conversation_id = ConversationId(Uuid::new_v4());
        clear_pending_text_attachments(conversation_id);
        clear_pending_text_attachments(other_conversation_id);

        let attachment = TextAttachment {
            name: "notes.md".into(),
            media_type: "text/markdown".into(),
            contents: "# notes".into(),
        };
        assert_eq!(
            stage_text_attachment(conversation_id, attachment.clone()).unwrap(),
            vec!["notes.md"]
        );
        assert_eq!(pending_text_attachments(conversation_id), vec![attachment]);
        assert!(pending_text_attachments(other_conversation_id).is_empty());

        for index in 1..MAX_PENDING_TEXT_ATTACHMENTS {
            stage_text_attachment(
                conversation_id,
                TextAttachment {
                    name: format!("{index}.txt"),
                    media_type: "text/plain".into(),
                    contents: String::new(),
                },
            )
            .unwrap();
        }
        assert!(stage_text_attachment(
            conversation_id,
            TextAttachment {
                name: "ninth.txt".into(),
                media_type: "text/plain".into(),
                contents: String::new(),
            }
        )
        .is_err());

        clear_pending_text_attachments(conversation_id);
        clear_pending_text_attachments(other_conversation_id);
    }

    #[test]
    fn search_request_contains_only_the_selected_message_branch() {
        use super::active_branch_openwebui_messages;
        use conversation_model::{ContentBlock, Conversation, MessageRole};
        let mut conversation = Conversation::new("branch context");
        let user = conversation
            .append_message(
                None,
                MessageRole::User,
                vec![ContentBlock::Text("question".into())],
                None,
                None,
            )
            .unwrap();
        let selected = conversation
            .append_message(
                Some(user),
                MessageRole::Assistant,
                vec![
                    ContentBlock::Reasoning("prior thought".into()),
                    ContentBlock::Text("selected answer".into()),
                ],
                None,
                None,
            )
            .unwrap();
        conversation
            .append_message(
                Some(user),
                MessageRole::Assistant,
                vec![ContentBlock::Text("inactive answer".into())],
                None,
                None,
            )
            .unwrap();
        let placeholder = conversation
            .append_message(
                Some(selected),
                MessageRole::Assistant,
                vec![ContentBlock::Text(String::new())],
                None,
                None,
            )
            .unwrap();
        conversation.active_message_id = Some(placeholder);

        let request_messages = active_branch_openwebui_messages(&conversation);
        assert_eq!(request_messages.len(), 2);
        assert_eq!(request_messages[0]["content"], "question");
        assert_eq!(request_messages[1]["content"], "selected answer");
        assert_eq!(request_messages[1]["output"][0]["type"], "reasoning");
        assert_eq!(
            request_messages[1]["output"][0]["content"][0]["text"],
            "prior thought"
        );
    }

    #[test]
    fn openwebui_context_includes_reasoning_only_assistant_messages() {
        use super::active_branch_openwebui_messages;
        use conversation_model::{ContentBlock, Conversation, MessageRole};

        let mut conversation = Conversation::new("reasoning-only context");
        let user = conversation
            .append_message(
                None,
                MessageRole::User,
                vec![ContentBlock::Text("Question".into())],
                None,
                None,
            )
            .unwrap();
        let assistant = conversation
            .append_message(
                Some(user),
                MessageRole::Assistant,
                vec![ContentBlock::Reasoning("Reasoning without answer".into())],
                None,
                Some("test-model".into()),
            )
            .unwrap();
        conversation
            .messages
            .iter_mut()
            .find(|message| message.id == assistant)
            .unwrap()
            .metadata
            .insert("openwebui.incomplete".into(), "true".into());

        let messages = active_branch_openwebui_messages(&conversation);
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1]["role"], "assistant");
        assert_eq!(
            messages[1]["output"][0]["content"][0]["text"],
            "Reasoning without answer"
        );
        assert_eq!(messages[1]["output"][0]["status"], "in_progress");
    }

    #[test]
    fn openwebui_context_preserves_interleaved_reasoning_order() {
        use super::active_branch_openwebui_messages;
        use conversation_model::{ContentBlock, Conversation, MessageRole};

        let mut conversation = Conversation::new("ordered context");
        let user = conversation
            .append_message(
                None,
                MessageRole::User,
                vec![ContentBlock::Text("Question".into())],
                None,
                None,
            )
            .unwrap();
        conversation
            .append_message(
                Some(user),
                MessageRole::Assistant,
                vec![
                    ContentBlock::Text("Before".into()),
                    ContentBlock::Reasoning("Middle thought".into()),
                    ContentBlock::Text("After".into()),
                ],
                None,
                Some("test-model".into()),
            )
            .unwrap();

        let messages = active_branch_openwebui_messages(&conversation);
        assert_eq!(messages[1]["content"], "Before\nAfter");
        assert_eq!(messages[1]["output"][0]["type"], "message");
        assert_eq!(messages[1]["output"][1]["type"], "reasoning");
        assert_eq!(messages[1]["output"][2]["type"], "message");
    }

    #[test]
    fn transcript_renders_only_the_active_message_branch() {
        use super::render_active_branch;
        use conversation_model::{ContentBlock, Conversation, MessageRole};
        let mut conversation = Conversation::new("branches");
        let user = conversation
            .append_message(
                None,
                MessageRole::User,
                vec![ContentBlock::Text("question".into())],
                None,
                None,
            )
            .unwrap();
        let selected = conversation
            .append_message(
                Some(user),
                MessageRole::Assistant,
                vec![ContentBlock::Text("active answer".into())],
                None,
                None,
            )
            .unwrap();
        conversation
            .append_message(
                Some(user),
                MessageRole::Assistant,
                vec![ContentBlock::Text("inactive answer".into())],
                None,
                None,
            )
            .unwrap();
        conversation.active_message_id = Some(selected);

        let transcript = render_active_branch(&conversation).join("\n");
        assert!(transcript.contains("question"));
        assert!(transcript.contains("active answer"));
        assert!(!transcript.contains("inactive answer"));
    }

    #[test]
    fn cancellation_interrupts_a_pending_direct_stream_read() {
        use super::next_or_cancel;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let cancelled = runtime.block_on(async {
            let (cancel, mut receiver) = tokio::sync::watch::channel(false);
            let waiter = tokio::spawn(async move {
                let mut pending = futures_util::stream::pending::<()>();
                next_or_cancel(&mut pending, &mut receiver).await.is_none()
            });
            cancel.send(true).unwrap();
            waiter.await.unwrap()
        });
        assert!(cancelled);
    }

    #[test]
    fn reports_safe_actionable_errors_without_echoing_untrusted_details() {
        let auth = super::format_turn_error("HTTP 401; token=secret-marker");
        assert!(auth.contains("credentials"));
        assert!(auth.contains("Edit & Resubmit"));
        assert!(!auth.contains("secret-marker"));

        let network = super::format_turn_error("error sending request: connection refused");
        assert!(network.contains("unreachable"));
        assert!(!network.contains("connection refused"));

        let remote_stop = super::format_turn_error("OpenWebUiTaskStillActive");
        assert!(remote_stop.contains("remote task"));

        let conflict = super::format_turn_error("Open WebUI returned HTTP 412");
        assert!(conflict.contains("conflict"));
    }

    #[test]
    fn warns_when_generation_failure_state_was_not_persisted() {
        let status = super::format_generation_failure_status(
            "HTTP 500",
            false,
            Some(GenerationRoute::Direct),
        );
        assert!(status.contains("request failed"));
        assert!(status.contains("Edit & Resubmit"));
        assert!(status.contains("Close and reopen the app"));
        assert!(status.contains("no prompt was replayed"));
    }

    #[test]
    fn openwebui_failure_status_checks_remote_history_before_retrying() {
        let status = super::format_generation_failure_status(
            "error sending request: connection timed out",
            true,
            Some(GenerationRoute::OpenWebUi),
        );

        assert!(status.contains("Check Open WebUI history before retrying"));
        assert!(!status.contains("Edit & Resubmit"));
    }

    #[test]
    fn unknown_route_failure_status_checks_remote_history_before_retrying() {
        let status = super::format_generation_failure_status("HTTP 500", true, None);

        assert!(status.contains("route is unknown"));
        assert!(status.contains("Check Open WebUI history before retrying"));
        assert!(!status.contains("Edit & Resubmit"));
    }

    #[test]
    fn recognizes_persisted_terminal_generation_states() {
        for state in [
            GenerationState::Completed,
            GenerationState::Cancelled,
            GenerationState::Interrupted,
            GenerationState::Failed,
        ] {
            assert!(super::generation_state_is_terminal(Some(state)));
        }
        assert!(!super::generation_state_is_terminal(Some(
            GenerationState::Running
        )));
        assert!(!super::generation_state_is_terminal(None));
    }
}
