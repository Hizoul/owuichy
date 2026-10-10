use conversation_model::{ContentBlock, GenerationRoute, GenerationState, MessageRole, SyncPolicy};
use omarchy_owui_app_core::AppCore;
use omarchy_owui_openwebui_protocol::OpenWebUiAuth;
use omarchy_owui_secret_storage::{CredentialId, KeyringSecretStore, SecretValue};
use omarchy_owui_storage::{SqliteRepository, SyncQueueState};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const REMOTE_ID: &str = "native-worker-recovery-chat";
const AMBIGUOUS_REMOTE_ID: &str = "native-ambiguous-create-chat";
const INITIAL_CHAT: &str = r#"{"id":"native-worker-recovery-chat","chat":{"title":"Remote baseline","history":{"currentId":"remote-user","messages":{"remote-user":{"id":"remote-user","parentId":null,"childrenIds":[],"role":"user","content":"Keep this prompt","timestamp":1700000000}}}}}"#;
const LOCAL_TITLE: &str = "Local edit awaiting sync";
const LEASE_RECOVERY_TITLE: &str = "Local edit recovered after lease expiry";
const REMOTE_TASK_ASSISTANT_ID: &str = "remote-task-assistant";
const REMOTE_TASK_RESULT: &str = "Remote task completed after Qt restart";

fn main() {
    if let Err(error) = run() {
        eprintln!("Native Qt sync-worker recovery probe failed: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let binary = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: native_sync_worker_recovery <native-app-binary>")?;
    if !binary.is_file() {
        return Err(format!("native app binary not found: {}", binary.display()).into());
    }
    let profile = Profile::new()?;
    let mut server = MockServer::start()?;
    let database = profile.data.join("omarchy-owui/client.sqlite3");
    let mut core = AppCore::open(&database)?;
    let mut instance = core.save_openwebui_instance(
        "Native worker recovery probe",
        server.url(),
        OpenWebUiAuth::ApiKey(SecretValue::new("synthetic-native-worker-token")),
    )?;
    instance.model_ids = vec!["smoke-model".into()];
    SqliteRepository::open(&database)?.save_openwebui_instance(&instance)?;
    let mut credential_cleanup = CredentialCleanup(Some(instance.credential_id));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let conversation = runtime.block_on(core.import_openwebui_chat(instance.id, REMOTE_ID))?;
    let conversation =
        core.set_conversation_sync_policy(conversation.id, SyncPolicy::Synced, Some(instance.id))?;
    core.rename_conversation(conversation.id, LOCAL_TITLE)?;
    let conversation_id = conversation.id;
    drop(runtime);
    drop(core);

    let mut first = NativeApp::spawn(&binary, &profile)?;
    let failed = server.wait_for_request(
        0,
        "POST",
        &format!("/api/v1/chats/{REMOTE_ID}"),
        &mut first,
        Duration::from_secs(20),
    )?;
    ensure(
        failed.planned_status == 503,
        "first update should observe the loopback outage",
    )?;
    wait_for_state(
        &database,
        instance.id,
        conversation_id,
        SyncQueueState::Pending,
        &mut first,
        Duration::from_secs(10),
    )?;
    first.kill()?;

    server.set_online(true);
    let mut restarted = NativeApp::spawn(&binary, &profile)?;
    wait_for_state(
        &database,
        instance.id,
        conversation_id,
        SyncQueueState::Completed,
        &mut restarted,
        Duration::from_secs(30),
    )?;
    restarted.kill()?;
    let lease_phase_start = server.event_count();

    let mut core = AppCore::open(&database)?;
    core.rename_conversation(conversation_id, LEASE_RECOVERY_TITLE)?;
    drop(core);
    server.hold_next_update();
    let mut leased = NativeApp::spawn(&binary, &profile)?;
    let held = server.wait_for_request(
        lease_phase_start,
        "POST",
        &format!("/api/v1/chats/{REMOTE_ID}"),
        &mut leased,
        Duration::from_secs(20),
    )?;
    ensure(
        held.planned_status == 503,
        "held update should be scheduled to fail without remote mutation",
    )?;
    wait_for_state(
        &database,
        instance.id,
        conversation_id,
        SyncQueueState::Processing,
        &mut leased,
        Duration::from_secs(10),
    )?;
    let core = AppCore::open(&database)?;
    let lease_until_ms = core
        .openwebui_sync_status(instance.id, conversation_id)?
        .ok_or("leased sync item disappeared")?
        .lease_until_ms
        .ok_or("processing sync item has no lease deadline")?;
    drop(core);
    leased.kill()?;
    wait_for_lease_expiry(
        &database,
        instance.id,
        conversation_id,
        lease_until_ms,
        Duration::from_secs(5),
    )?;
    server.release_held_update();
    let held_response = server.wait_for_response(held.sequence, Duration::from_secs(5))?;
    let response_attempted_at_ms = held_response
        .response_attempted_at_ms
        .ok_or("held response attempt was not recorded")?;
    ensure(
        response_attempted_at_ms >= lease_until_ms,
        "held mock response must not be attempted before lease expiry",
    )?;

    let mut lease_restarted = NativeApp::spawn(&binary, &profile)?;
    wait_for_state(
        &database,
        instance.id,
        conversation_id,
        SyncQueueState::Completed,
        &mut lease_restarted,
        Duration::from_secs(30),
    )?;
    lease_restarted.kill()?;

    server.set_task_active(true);
    let mut task_core = AppCore::open(&database)?;
    let mut task_conversation = task_core
        .load_conversation(conversation_id)?
        .ok_or("task-recovery conversation disappeared")?;
    let task_parent_id = task_conversation.active_message_id;
    let task_assistant_id = task_core.append_message(
        &mut task_conversation,
        task_parent_id,
        MessageRole::Assistant,
        vec![ContentBlock::Text("Partial Open WebUI response".into())],
        None,
        None,
    )?;
    task_core.start_generation(
        &mut task_conversation,
        task_assistant_id,
        GenerationRoute::OpenWebUi,
        "dead-openwebui-owner",
    )?;
    drop(task_core);
    let mut repository = SqliteRepository::open(&database)?;
    let mut task_conversation = repository
        .load_conversation(conversation_id)?
        .ok_or("task-recovery conversation disappeared")?;
    let task_assistant = task_conversation
        .messages
        .iter_mut()
        .find(|message| message.id == task_assistant_id)
        .ok_or("task-recovery assistant disappeared")?;
    task_assistant
        .remote_mappings
        .insert(instance.id.to_string(), REMOTE_TASK_ASSISTANT_ID.into());
    task_assistant
        .metadata
        .insert("openwebui.incomplete".into(), "true".into());
    repository.save_conversation(&task_conversation)?;
    let claimed = repository
        .claim_next_sync(&instance.id.to_string(), epoch_millis()?, 120_000)?
        .ok_or("task-recovery outbox item was not claimable")?;
    ensure(
        repository.mark_sync_completed(&claimed)?,
        "task-recovery baseline upload should be completed",
    )?;
    let task_queue_generation = claimed.generation;
    drop(repository);
    let mut task_core = AppCore::open(&database)?;
    ensure(
        task_core.recover_stale_generations(|_| false)? == 1,
        "Open WebUI assistant should recover as interrupted",
    )?;
    drop(task_core);

    let mut remote_completed_chat = server.current_chat();
    remote_completed_chat["chat"]["history"]["currentId"] = json!(REMOTE_TASK_ASSISTANT_ID);
    remote_completed_chat["chat"]["history"]["messages"]["remote-user"]["childrenIds"] =
        json!([REMOTE_TASK_ASSISTANT_ID]);
    remote_completed_chat["chat"]["history"]["messages"][REMOTE_TASK_ASSISTANT_ID] = json!({
        "id": REMOTE_TASK_ASSISTANT_ID,
        "parentId": "remote-user",
        "childrenIds": [],
        "role": "assistant",
        "content": REMOTE_TASK_RESULT,
        "timestamp": 1700000010,
        "done": true
    });
    server.set_current_chat(remote_completed_chat);
    let task_phase_start = server.event_count();

    let mut active_task = NativeApp::spawn(&binary, &profile)?;
    let active_task_path = format!("/api/tasks/chat/{REMOTE_ID}");
    let active_task_request = server.wait_for_request(
        task_phase_start,
        "GET",
        &active_task_path,
        &mut active_task,
        Duration::from_secs(20),
    )?;
    ensure(
        active_task_request.planned_status == 200,
        "active Open WebUI task lookup should succeed",
    )?;
    ensure(
        active_task_request.task_active == Some(true),
        "active task fixture should report the remote task as active",
    )?;
    let active_task_response =
        server.wait_for_response(active_task_request.sequence, Duration::from_secs(5))?;
    ensure(
        active_task_response.response_written == Some(true),
        "active task lookup response should be written to the native client",
    )?;
    if let Err(error) = wait_for_generation_state(
        &database,
        GenerationExpectation {
            conversation_id,
            message_id: task_assistant_id,
            state: GenerationState::Interrupted,
            task_status: Some("active"),
            text: "Partial Open WebUI response",
        },
        &mut active_task,
        Duration::from_secs(10),
    ) {
        let requests = server
            .events()
            .into_iter()
            .map(|event| {
                (
                    event.sequence,
                    event.method,
                    event.path,
                    event.planned_status,
                    event.task_active,
                    event.response_written,
                )
            })
            .collect::<Vec<_>>();
        return Err(format!("{error}; mock requests: {requests:?}").into());
    }
    let active_task_queue = AppCore::open(&database)?
        .openwebui_sync_status(instance.id, conversation_id)?
        .ok_or("task-recovery sync item disappeared")?;
    ensure(
        active_task_queue.state == SyncQueueState::Completed,
        "active remote task must leave the baseline upload completed",
    )?;
    ensure(
        active_task_queue.generation == task_queue_generation,
        "active task reconciliation must not enqueue partial local output",
    )?;
    active_task.kill()?;

    let inactive_phase_start = server.event_count();
    server.set_task_active(false);
    let mut inactive_task = NativeApp::spawn(&binary, &profile)?;
    let inactive_task_request = server.wait_for_request(
        inactive_phase_start,
        "GET",
        &active_task_path,
        &mut inactive_task,
        Duration::from_secs(20),
    )?;
    ensure(
        inactive_task_request.planned_status == 200,
        "inactive Open WebUI task lookup should succeed",
    )?;
    ensure(
        inactive_task_request.task_active == Some(false),
        "restarted task fixture should report the remote task as inactive",
    )?;
    let inactive_task_response =
        server.wait_for_response(inactive_task_request.sequence, Duration::from_secs(5))?;
    ensure(
        inactive_task_response.response_written == Some(true),
        "inactive task lookup response should be written to the native client",
    )?;
    if let Err(error) = wait_for_generation_state(
        &database,
        GenerationExpectation {
            conversation_id,
            message_id: task_assistant_id,
            state: GenerationState::Completed,
            task_status: None,
            text: REMOTE_TASK_RESULT,
        },
        &mut inactive_task,
        Duration::from_secs(20),
    ) {
        let requests = server
            .events()
            .into_iter()
            .skip(inactive_phase_start)
            .map(|event| {
                (
                    event.sequence,
                    event.method,
                    event.path,
                    event.planned_status,
                    event.task_active,
                    event.response_written,
                )
            })
            .collect::<Vec<_>>();
        return Err(format!("{error}; restart requests: {requests:?}").into());
    }
    let inactive_task_queue = AppCore::open(&database)?
        .openwebui_sync_status(instance.id, conversation_id)?
        .ok_or("task-recovery sync item disappeared after completion")?;
    ensure(
        inactive_task_queue.state == SyncQueueState::Completed,
        "inactive task reconciliation must leave the baseline upload completed",
    )?;
    ensure(
        inactive_task_queue.generation == task_queue_generation,
        "completed remote task must not enqueue an unrelated chat upsert",
    )?;
    inactive_task.kill()?;
    let task_events = server
        .events()
        .into_iter()
        .skip(task_phase_start)
        .collect::<Vec<_>>();
    let task_reads = task_events
        .iter()
        .filter(|event| event.method == "GET" && event.path == active_task_path)
        .count();
    ensure(
        task_reads == 2,
        "active and post-restart inactive task states should both be reconciled",
    )?;
    let task_chat_reads = task_events
        .iter()
        .filter(|event| event.method == "GET" && event.path == format!("/api/v1/chats/{REMOTE_ID}"))
        .collect::<Vec<_>>();
    ensure(
        task_chat_reads.len() == 1,
        "active task must defer chat readback until the task is inactive",
    )?;
    ensure(
        task_chat_reads[0].sequence > inactive_task_request.sequence,
        "remote completion should be read only after the inactive task lookup",
    )?;
    ensure(
        task_events.iter().all(|event| event.method == "GET"),
        "task recovery must not upload partial output or unrelated chat state",
    )?;

    let generation_phase_start = server.event_count();
    let smoke_arguments = [format!("--smoke-openwebui-recovery={conversation_id}")];
    server.hold_next_completion();
    let mut native_generation = NativeApp::spawn_with_args(&binary, &profile, &smoke_arguments)?;
    let generation_request = server.wait_for_request(
        generation_phase_start,
        "POST",
        "/api/chat/completions",
        &mut native_generation,
        Duration::from_secs(8),
    )?;
    ensure(
        generation_request.planned_status == 200,
        "native QML smoke should start an Open WebUI completion",
    )?;
    let generation_response =
        server.wait_for_response(generation_request.sequence, Duration::from_secs(5))?;
    ensure(
        generation_response.response_written == Some(true),
        "mock should write the initial Open WebUI stream delta",
    )?;
    let running_assistant_id = wait_for_native_openwebui_generation(
        &database,
        conversation_id,
        &mut native_generation,
        Duration::from_secs(5),
    )?;
    thread::sleep(Duration::from_millis(200));
    let generation_conversation = AppCore::open(&database)?
        .load_conversation(conversation_id)?
        .ok_or("generation-smoke conversation disappeared after stream start")?;
    let generation_assistant = generation_conversation
        .messages
        .iter()
        .find(|message| message.id == running_assistant_id)
        .ok_or("streaming OpenWebUI assistant disappeared")?;
    ensure(
        generation_assistant.generation_state() == Some(GenerationState::Running),
        "OpenWebUI stream should remain in Running until the Qt child is killed",
    )?;
    let instance_key = instance.id.to_string();
    let remote_assistant_id = generation_assistant
        .remote_mappings
        .get(&instance_key)
        .ok_or("streaming assistant has no remote message mapping")?;
    ensure(
        server
            .current_chat()
            .pointer("/chat/history/currentId")
            .and_then(Value::as_str)
            == Some(remote_assistant_id.as_str()),
        "streaming assistant should be present in the synchronized remote chat",
    )?;
    let generation_tree = conversation_tree_signature(&generation_conversation, &instance_key);
    let generation_queue = AppCore::open(&database)?
        .openwebui_sync_status(instance.id, conversation_id)?
        .ok_or("OpenWebUI generation outbox item disappeared")?;
    ensure(
        generation_queue.state == SyncQueueState::Completed,
        "OpenWebUI completion should start after its mapped placeholder upload completes",
    )?;
    let generation_queue_number = generation_queue.generation;
    let remote_assistant_id = remote_assistant_id.clone();
    native_generation.kill()?;

    let active_restart_start = server.event_count();
    let mut active_restart = NativeApp::spawn(&binary, &profile)?;
    let active_task_path = format!("/api/tasks/chat/{REMOTE_ID}");
    let active_restart_task = server.wait_for_request(
        active_restart_start,
        "GET",
        &active_task_path,
        &mut active_restart,
        Duration::from_secs(20),
    )?;
    ensure(
        active_restart_task.task_active == Some(true),
        "remote task should remain active after the Qt generation owner is killed",
    )?;
    let active_restart_response =
        server.wait_for_response(active_restart_task.sequence, Duration::from_secs(5))?;
    ensure(
        active_restart_response.response_written == Some(true),
        "active-task status should reach the restarted Qt app",
    )?;
    if let Err(error) = wait_for_generation_state(
        &database,
        GenerationExpectation {
            conversation_id,
            message_id: running_assistant_id,
            state: GenerationState::Interrupted,
            task_status: Some("active"),
            text: "Partial OpenWebUI response",
        },
        &mut active_restart,
        Duration::from_secs(15),
    ) {
        let requests = server
            .events()
            .into_iter()
            .skip(active_restart_start)
            .map(|event| {
                (
                    event.sequence,
                    event.method,
                    event.path,
                    event.planned_status,
                    event.task_active,
                    event.response_written,
                )
            })
            .collect::<Vec<_>>();
        return Err(format!("{error}; active restart requests: {requests:?}").into());
    }
    let active_recovered = AppCore::open(&database)?
        .load_conversation(conversation_id)?
        .ok_or("active-task restart lost its conversation")?;
    let active_assistant = active_recovered
        .messages
        .iter()
        .find(|message| message.id == running_assistant_id)
        .ok_or("active-task restart lost its assistant")?;
    ensure(
        active_assistant.generation_owner().is_none(),
        "recovered Interrupted assistant must release the dead Qt owner",
    )?;
    ensure(
        conversation_tree_signature(&active_recovered, &instance_key) == generation_tree,
        "active task recovery must preserve the exact local message tree and sync policy",
    )?;
    let active_queue = AppCore::open(&database)?
        .openwebui_sync_status(instance.id, conversation_id)?
        .ok_or("active-task recovery lost its sync queue item")?;
    ensure(
        active_queue.state == SyncQueueState::Completed
            && active_queue.generation == generation_queue_number,
        "active task recovery must not enqueue or upload the partial output",
    )?;
    let active_restart_events = server
        .events()
        .into_iter()
        .skip(active_restart_start)
        .collect::<Vec<_>>();
    ensure(
        !active_restart_events.iter().any(|event| {
            event.method == "GET" && event.path == format!("/api/v1/chats/{REMOTE_ID}")
        }),
        "active remote task must defer all chat readback until task completion is confirmed",
    )?;
    ensure(
        !active_restart_events
            .iter()
            .any(|event| event.method == "POST"),
        "active task recovery must not upload or replay the generation",
    )?;
    active_restart.kill()?;

    let mut remote_completed_chat = server.current_chat();
    remote_completed_chat["chat"]["history"]["messages"][remote_assistant_id.as_str()]["content"] =
        json!(REMOTE_TASK_RESULT);
    remote_completed_chat["chat"]["history"]["messages"][remote_assistant_id.as_str()]["done"] =
        json!(true);
    server.set_current_chat(remote_completed_chat);
    let inactive_restart_start = server.event_count();
    server.set_task_active(false);
    let mut inactive_restart = NativeApp::spawn(&binary, &profile)?;
    let inactive_restart_task = server.wait_for_request(
        inactive_restart_start,
        "GET",
        &active_task_path,
        &mut inactive_restart,
        Duration::from_secs(20),
    )?;
    ensure(
        inactive_restart_task.task_active == Some(false),
        "third startup should observe that the remote task has completed",
    )?;
    let inactive_restart_response =
        server.wait_for_response(inactive_restart_task.sequence, Duration::from_secs(5))?;
    ensure(
        inactive_restart_response.response_written == Some(true),
        "inactive-task status should reach the restarted Qt app",
    )?;
    if let Err(error) = wait_for_generation_state(
        &database,
        GenerationExpectation {
            conversation_id,
            message_id: running_assistant_id,
            state: GenerationState::Completed,
            task_status: None,
            text: REMOTE_TASK_RESULT,
        },
        &mut inactive_restart,
        Duration::from_secs(20),
    ) {
        let requests = server
            .events()
            .into_iter()
            .skip(inactive_restart_start)
            .map(|event| {
                (
                    event.sequence,
                    event.method,
                    event.path,
                    event.planned_status,
                    event.task_active,
                    event.response_written,
                )
            })
            .collect::<Vec<_>>();
        return Err(format!("{error}; inactive restart requests: {requests:?}").into());
    }
    let inactive_recovered = AppCore::open(&database)?
        .load_conversation(conversation_id)?
        .ok_or("inactive-task restart lost its conversation")?;
    ensure(
        conversation_tree_signature(&inactive_recovered, &instance_key) == generation_tree,
        "completed task import must preserve all original and generated message IDs, parents, tip, and sync policy",
    )?;
    let inactive_queue = AppCore::open(&database)?
        .openwebui_sync_status(instance.id, conversation_id)?
        .ok_or("inactive-task recovery lost its sync queue item")?;
    ensure(
        inactive_queue.state == SyncQueueState::Completed
            && inactive_queue.generation == generation_queue_number,
        "completed remote task import must leave the outbox generation unchanged",
    )?;
    let inactive_restart_events = server
        .events()
        .into_iter()
        .skip(inactive_restart_start)
        .collect::<Vec<_>>();
    ensure(
        inactive_restart_events.iter().any(|event| {
            event.sequence > inactive_restart_task.sequence
                && event.method == "GET"
                && event.path == format!("/api/v1/chats/{REMOTE_ID}")
        }),
        "completed task should be imported only after the inactive-task response",
    )?;
    ensure(
        !inactive_restart_events
            .iter()
            .any(|event| event.method == "POST"),
        "completed task readback must not upload partial local output",
    )?;
    inactive_restart.kill()?;
    ensure(
        server
            .events()
            .iter()
            .filter(|event| event.method == "POST" && event.path == "/api/chat/completions")
            .count()
            == 1,
        "the Qt-owned OpenWebUI completion must never be replayed after either restart",
    )?;

    let mut create_core = AppCore::open(&database)?;
    let mut ambiguous_conversation =
        create_core.create_conversation("Ambiguous remote create crash probe")?;
    create_core.append_message(
        &mut ambiguous_conversation,
        None,
        MessageRole::User,
        vec![ContentBlock::Text(
            "Preserve this conversation after an uncertain create".into(),
        )],
        None,
        None,
    )?;
    let ambiguous_conversation = create_core.set_conversation_sync_policy(
        ambiguous_conversation.id,
        SyncPolicy::Synced,
        Some(instance.id),
    )?;
    let ambiguous_conversation_id = ambiguous_conversation.id;
    drop(create_core);

    server.hold_next_create();
    let ambiguous_create_start = server.event_count();
    let mut ambiguous_create_worker = NativeApp::spawn_with_lease(&binary, &profile, 3_000)?;
    let create_request = server.wait_for_request(
        ambiguous_create_start,
        "POST",
        "/api/v1/chats/new",
        &mut ambiguous_create_worker,
        Duration::from_secs(20),
    )?;
    ensure(
        create_request.planned_status == 200,
        "loopback server should accept the ambiguous remote create",
    )?;
    let accepted_remote_chat = server
        .accepted_remote_create()
        .ok_or("loopback server did not retain the accepted remote chat")?;
    ensure(
        accepted_remote_chat.get("id").and_then(Value::as_str) == Some(AMBIGUOUS_REMOTE_ID),
        "mock create should be accepted before its response is held",
    )?;
    let create_queue = AppCore::open(&database)?
        .openwebui_sync_status(instance.id, ambiguous_conversation_id)?
        .ok_or("ambiguous create queue item disappeared")?;
    ensure(
        create_queue.state == SyncQueueState::Processing,
        "Qt worker should remain Processing while the create response is held",
    )?;
    let create_lease_until_ms = create_queue
        .lease_until_ms
        .ok_or("held create has no processing lease")?;
    ensure(
        epoch_millis()? < create_lease_until_ms,
        "held create response should be observed before lease expiry",
    )?;
    ensure(
        SqliteRepository::open(&database)?.remote_create_started(create_queue.id)?,
        "Qt worker should persist the remote-create marker before POST",
    )?;
    ambiguous_create_worker.kill()?;
    wait_for_lease_expiry(
        &database,
        instance.id,
        ambiguous_conversation_id,
        create_lease_until_ms,
        Duration::from_secs(5),
    )?;
    server.release_held_create();
    let lost_create_response =
        server.wait_for_response(create_request.sequence, Duration::from_secs(5))?;
    ensure(
        lost_create_response
            .response_attempted_at_ms
            .is_some_and(|attempted| attempted >= create_lease_until_ms),
        "mock should release the accepted create response only after Qt death and lease expiry",
    )?;

    let recovery_start = server.event_count();
    let mut create_restarted = NativeApp::spawn(&binary, &profile)?;
    wait_for_state(
        &database,
        instance.id,
        ambiguous_conversation_id,
        SyncQueueState::Conflict,
        &mut create_restarted,
        Duration::from_secs(30),
    )?;
    create_restarted.kill()?;
    let recovered_create = AppCore::open(&database)?
        .openwebui_sync_status(instance.id, ambiguous_conversation_id)?
        .ok_or("ambiguous create recovery lost its queue item")?;
    ensure(
        recovered_create.id == create_queue.id
            && recovered_create.state == SyncQueueState::Conflict
            && recovered_create
                .last_error
                .as_deref()
                .is_some_and(|error| error.contains("outcome is unknown")),
        "ordinary Qt restart should quarantine the ambiguous create as Conflict",
    )?;
    ensure(
        SqliteRepository::open(&database)?.remote_create_started(create_queue.id)?,
        "conflict recovery should retain the durable remote-create marker",
    )?;
    let preserved_create = AppCore::open(&database)?
        .load_conversation(ambiguous_conversation_id)?
        .ok_or("ambiguous create recovery lost local conversation")?;
    ensure(
        preserved_create.remote_mappings.is_empty()
            && preserved_create.messages.len() == 1
            && preserved_create.messages[0].content_blocks
                == vec![ContentBlock::Text(
                    "Preserve this conversation after an uncertain create".into(),
                )],
        "ambiguous create recovery should preserve local content without guessing a mapping",
    )?;
    let create_posts = server
        .events()
        .into_iter()
        .filter(|event| event.method == "POST" && event.path == "/api/v1/chats/new")
        .collect::<Vec<_>>();
    ensure(
        create_posts.len() == 1
            && server.accepted_remote_create().is_some()
            && create_posts[0].sequence < recovery_start,
        "recovery must not POST a second remote chat after the accepted response is lost",
    )?;

    server.stop()?;

    let updates = server
        .events()
        .into_iter()
        .filter(|event| {
            event.method == "POST" && event.path == format!("/api/v1/chats/{REMOTE_ID}")
        })
        .collect::<Vec<_>>();
    ensure(
        updates.len() >= 4,
        "expected outage retry and active-lease recovery update pairs",
    )?;
    ensure(
        updates[0].planned_status == 503,
        "first update should fail during outage",
    )?;
    ensure(
        updates[1].planned_status == 200,
        "restarted worker should complete update",
    )?;
    ensure(
        updates[2].planned_status == 503 && updates[3].planned_status == 200,
        "expired active lease should be retried once and complete",
    )?;
    ensure(
        updates
            .iter()
            .filter(|event| event.sequence >= generation_phase_start)
            .count()
            >= 1
            && updates
                .iter()
                .skip(4)
                .all(|event| event.planned_status == 200),
        "the QML-triggered Open WebUI turn should sync its placeholder successfully",
    )?;
    ensure(
        server
            .events()
            .iter()
            .filter(|event| event.method == "POST" && event.path == "/api/v1/chats/new")
            .count()
            == 1,
        "ambiguous-create restart must not issue a second chat create",
    )?;
    let core = AppCore::open(&database)?;
    let recovered = core
        .load_conversation(conversation_id)?
        .ok_or("conversation disappeared")?;
    ensure(
        recovered.title == LEASE_RECOVERY_TITLE,
        "post-lease local edit must survive remote readback",
    )?;
    ensure(
        server
            .current_chat()
            .pointer("/chat/title")
            .and_then(Value::as_str)
            == Some(LEASE_RECOVERY_TITLE),
        "mock remote readback should contain the lease-recovered title",
    )?;
    ensure(
        server
            .current_chat()
            .pointer(&format!(
                "/chat/history/messages/{REMOTE_TASK_ASSISTANT_ID}/content"
            ))
            .and_then(Value::as_str)
            == Some(REMOTE_TASK_RESULT),
        "remote task completion should remain available after restart reconciliation",
    )?;
    ensure(
        core.openwebui_sync_status(instance.id, conversation_id)?
            .ok_or("sync item disappeared")?
            .state
            == SyncQueueState::Completed,
        "sync item should be completed",
    )?;
    drop(core);
    credential_cleanup.delete_now()?;
    println!("Native Qt recovery passed: outage retry, active-lease recovery, persisted task reconciliation, Qt-owned OpenWebUI generation kill/relaunch without replay, and ambiguous remote-create quarantine after an accepted response is lost");
    Ok(())
}

fn ensure(condition: bool, message: &'static str) -> Result<(), Box<dyn std::error::Error>> {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}

fn epoch_millis() -> Result<i64, Box<dyn std::error::Error>> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis()
        .try_into()?)
}

fn epoch_millis_if_available() -> Option<i64> {
    epoch_millis().ok()
}

fn wait_for_state(
    database: &Path,
    instance: Uuid,
    conversation: conversation_model::ConversationId,
    expected: SyncQueueState,
    child: &mut NativeApp,
    timeout: Duration,
) -> Result<(), Box<dyn std::error::Error>> {
    let deadline = Instant::now() + timeout;
    loop {
        let core = AppCore::open(database)?;
        let state = core
            .openwebui_sync_status(instance, conversation)?
            .ok_or("sync item disappeared")?
            .state;
        if state == expected {
            return Ok(());
        }
        if let Some(exit) = child.0.try_wait()? {
            return Err(format!("native app exited before {expected:?}: {exit}").into());
        }
        if Instant::now() >= deadline {
            return Err(format!("native worker stayed in {state:?}; expected {expected:?}").into());
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn wait_for_lease_expiry(
    database: &Path,
    instance: Uuid,
    conversation: conversation_model::ConversationId,
    lease_until_ms: i64,
    timeout: Duration,
) -> Result<(), Box<dyn std::error::Error>> {
    let deadline = Instant::now() + timeout;
    loop {
        let core = AppCore::open(database)?;
        let status = core
            .openwebui_sync_status(instance, conversation)?
            .ok_or("sync item disappeared while waiting for lease expiry")?;
        ensure(
            status.state == SyncQueueState::Processing,
            "killed worker's queue item changed before lease expiry",
        )?;
        let now_ms = epoch_millis()?;
        if now_ms >= lease_until_ms {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("sync lease did not expire before the test deadline".into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

struct GenerationExpectation<'a> {
    conversation_id: conversation_model::ConversationId,
    message_id: conversation_model::MessageId,
    state: GenerationState,
    task_status: Option<&'a str>,
    text: &'a str,
}

fn wait_for_generation_state(
    database: &Path,
    expectation: GenerationExpectation<'_>,
    child: &mut NativeApp,
    timeout: Duration,
) -> Result<(), Box<dyn std::error::Error>> {
    let GenerationExpectation {
        conversation_id,
        message_id,
        state: expected_state,
        task_status: expected_task_status,
        text: expected_text,
    } = expectation;
    let deadline = Instant::now() + timeout;
    loop {
        let core = AppCore::open(database)?;
        let conversation = core
            .load_conversation(conversation_id)?
            .ok_or("task-recovery conversation disappeared")?;
        let message = conversation
            .messages
            .iter()
            .find(|message| message.id == message_id)
            .ok_or("task-recovery assistant disappeared")?;
        let task_status_matches = message
            .metadata
            .get("generation.remote_task_status")
            .map(String::as_str)
            == expected_task_status;
        let actual_state = message.generation_state();
        if actual_state.as_ref() == Some(&expected_state)
            && task_status_matches
            && message.content_blocks == vec![ContentBlock::Text(expected_text.to_owned())]
        {
            return Ok(());
        }
        if let Some(exit) = child.0.try_wait()? {
            return Err(format!("native app exited before task recovery: {exit}").into());
        }
        if Instant::now() >= deadline {
            let actual_status = message
                .metadata
                .get("generation.remote_task_status")
                .map(String::as_str);
            return Err(format!(
                "Open WebUI task recovery did not reach {expected_state:?} / {expected_task_status:?}; got {actual_state:?} / {actual_status:?} / {:?}; conversation policy={:?}, instance={:?}, chat mappings={:?}, assistant route={:?}, assistant mappings={:?}",
                message.content_blocks,
                conversation.sync_policy,
                conversation.sync_instance_id,
                conversation.remote_mappings,
                message.generation_route(),
                message.remote_mappings
            )
            .into());
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn wait_for_native_openwebui_generation(
    database: &Path,
    conversation_id: conversation_model::ConversationId,
    child: &mut NativeApp,
    timeout: Duration,
) -> Result<conversation_model::MessageId, Box<dyn std::error::Error>> {
    let expected_pid = child.0.id();
    let deadline = Instant::now() + timeout;
    loop {
        let core = AppCore::open(database)?;
        let conversation = core
            .load_conversation(conversation_id)?
            .ok_or("generation-smoke conversation disappeared")?;
        if let Some(message) = conversation.messages.iter().rev().find(|message| {
            message.role == MessageRole::Assistant
                && message.generation_route() == Some(GenerationRoute::OpenWebUi)
                && message.generation_state() == Some(GenerationState::Running)
                && message.content_blocks
                    == vec![ContentBlock::Text("Partial OpenWebUI response".into())]
        }) {
            let owner_pid = message
                .generation_owner()
                .and_then(|owner| owner.split('|').nth(1))
                .and_then(|pid| pid.parse::<u32>().ok());
            if owner_pid == Some(expected_pid) {
                return Ok(message.id);
            }
        }
        if let Some(exit) = child.0.try_wait()? {
            return Err(format!(
                "native app exited before persisting a Running OpenWebUI partial: {exit}"
            )
            .into());
        }
        if Instant::now() >= deadline {
            return Err(
                "native Qt child did not persist a Running OpenWebUI partial owned by its PID"
                    .into(),
            );
        }
        thread::sleep(Duration::from_millis(25));
    }
}

fn conversation_tree_signature(
    conversation: &conversation_model::Conversation,
    instance_key: &str,
) -> Value {
    let messages = conversation
        .messages
        .iter()
        .map(|message| {
            json!({
                "id": message.id.to_string(),
                "role": format!("{:?}", message.role),
                "parent_id": message.parent_id.as_ref().map(ToString::to_string),
                "remote_id": message.remote_mappings.get(instance_key),
            })
        })
        .collect::<Vec<_>>();
    json!({
        "active_tip": conversation.active_message_id.as_ref().map(ToString::to_string),
        "sync_policy": format!("{:?}", conversation.sync_policy),
        "sync_instance_id": conversation.sync_instance_id,
        "remote_chat_id": conversation.remote_mappings.get(instance_key),
        "messages": messages,
    })
}

struct Profile {
    root: PathBuf,
    config: PathBuf,
    data: PathBuf,
    runtime: PathBuf,
}
impl Profile {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let scratch = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or("TMPDIR must name the configured task scratch directory")?;
        let root = scratch.join(format!("native-sync-worker-{}", Uuid::new_v4()));
        let profile = Self {
            config: root.join("config"),
            data: root.join("data"),
            runtime: root.join("runtime"),
            root,
        };
        for path in [
            &profile.config,
            &profile.data,
            &profile.data.join("omarchy-owui"),
            &profile.runtime,
        ] {
            std::fs::create_dir_all(path)?;
        }
        #[cfg(unix)]
        std::fs::set_permissions(
            &profile.runtime,
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )?;
        Ok(profile)
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        // Profile is created before the server and app children, so their Drop
        // guards stop/reap them before the isolated state directory is removed.
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct CredentialCleanup(Option<CredentialId>);
impl CredentialCleanup {
    fn delete_now(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        if let Some(id) = self.0 {
            KeyringSecretStore.delete(id)?;
            self.0 = None;
        }
        Ok(())
    }
}
impl Drop for CredentialCleanup {
    fn drop(&mut self) {
        if let Some(id) = self.0 {
            let _ = KeyringSecretStore.delete(id);
        }
    }
}

struct NativeApp(Child);
impl NativeApp {
    fn spawn(binary: &Path, p: &Profile) -> Result<Self, Box<dyn std::error::Error>> {
        Self::spawn_with_args(binary, p, &[])
    }
    fn spawn_with_lease(
        binary: &Path,
        p: &Profile,
        lease_ms: u64,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::spawn_with_args_and_lease(binary, p, &[], lease_ms)
    }
    fn spawn_with_args(
        binary: &Path,
        p: &Profile,
        args: &[String],
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::spawn_with_args_and_lease(binary, p, args, 800)
    }
    fn spawn_with_args_and_lease(
        binary: &Path,
        p: &Profile,
        args: &[String],
        lease_ms: u64,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let mut command = Command::new(binary);
        command
            .args(args)
            .env("HOME", &p.root)
            .env("XDG_CONFIG_HOME", &p.config)
            .env("XDG_DATA_HOME", &p.data)
            .env("XDG_CACHE_HOME", p.root.join("cache"))
            .env("XDG_STATE_HOME", p.root.join("state"))
            .env("XDG_RUNTIME_DIR", &p.runtime)
            .env("QT_QPA_PLATFORM", "offscreen")
            .env("QT_QUICK_BACKEND", "software")
            .env("QT_STYLE_OVERRIDE", "Fusion")
            .env("OMARCHY_OWUI_PRESENTATION", "native")
            .env("OMARCHY_OWUI_TEST_DISABLE_IPC", "1")
            .env("OMARCHY_OWUI_TEST_SYNC_LEASE_MS", lease_ms.to_string())
            .env_remove("QT_QPA_PLATFORMTHEME")
            .env_remove("HYPRLAND_INSTANCE_SIGNATURE")
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        Ok(Self(command.spawn()?))
    }
    fn kill(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        if self.0.try_wait()?.is_none() {
            self.0.kill()?;
        }
        let _ = self.0.wait()?;
        Ok(())
    }
}
impl Drop for NativeApp {
    fn drop(&mut self) {
        let _ = self.kill();
    }
}

#[derive(Clone, Debug)]
struct Event {
    sequence: usize,
    method: String,
    path: String,
    planned_status: u16,
    task_active: Option<bool>,
    response_attempted_at_ms: Option<i64>,
    response_written: Option<bool>,
}
struct MockServer {
    url: String,
    online: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    events: Arc<Mutex<Vec<Event>>>,
    current_chat: Arc<Mutex<Value>>,
    accepted_remote_chats: Arc<Mutex<Vec<Value>>>,
    task_active: Arc<AtomicBool>,
    hold_next_update: Arc<AtomicBool>,
    release_held_update: Arc<AtomicBool>,
    hold_next_create: Arc<AtomicBool>,
    release_held_create: Arc<AtomicBool>,
    hold_next_completion: Arc<AtomicBool>,
    release_held_completion: Arc<AtomicBool>,
    held_streams: Arc<Mutex<Vec<JoinHandle<()>>>>,
    rx: mpsc::Receiver<Result<Event, String>>,
    worker: Option<JoinHandle<()>>,
}
impl MockServer {
    fn start() -> Result<Self, Box<dyn std::error::Error>> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let online = Arc::new(AtomicBool::new(false));
        let stopped = Arc::new(AtomicBool::new(false));
        let events = Arc::new(Mutex::new(Vec::new()));
        let current_chat = Arc::new(Mutex::new(
            serde_json::from_str::<Value>(INITIAL_CHAT).unwrap(),
        ));
        let accepted_remote_chats = Arc::new(Mutex::new(Vec::new()));
        let task_active = Arc::new(AtomicBool::new(false));
        let hold_next_update = Arc::new(AtomicBool::new(false));
        let release_held_update = Arc::new(AtomicBool::new(false));
        let hold_next_create = Arc::new(AtomicBool::new(false));
        let release_held_create = Arc::new(AtomicBool::new(false));
        let hold_next_completion = Arc::new(AtomicBool::new(false));
        let release_held_completion = Arc::new(AtomicBool::new(false));
        let held_streams = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel::<Result<Event, String>>();
        let (is_online, stop, recorded, hold, release, hold_completion, hold_create) = (
            online.clone(),
            stopped.clone(),
            events.clone(),
            hold_next_update.clone(),
            release_held_update.clone(),
            hold_next_completion.clone(),
            hold_next_create.clone(),
        );
        let server_current_chat = Arc::clone(&current_chat);
        let server_accepted_remote_chats = Arc::clone(&accepted_remote_chats);
        let server_task_active = Arc::clone(&task_active);
        let server_release_create = Arc::clone(&release_held_create);
        let server_release_completion = Arc::clone(&release_held_completion);
        let server_held_streams = Arc::clone(&held_streams);
        let worker = thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                let (mut stream, _) = match listener.accept() {
                    Ok(pair) => pair,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(error) => {
                        let _ = tx.send(Err(format!("mock accept failed: {error}")));
                        break;
                    }
                };
                if let Err(error) = stream.set_read_timeout(Some(Duration::from_secs(3))) {
                    let _ = tx.send(Err(format!("mock socket timeout setup failed: {error}")));
                    break;
                }
                let (method, path, body) = match read_request(&mut stream) {
                    Ok(request) => request,
                    Err(error) => {
                        let _ = tx.send(Err(format!("mock request read failed: {error}")));
                        break;
                    }
                };
                let (status, response, hold_response) = if method == "GET"
                    && path.starts_with("/api/v1/chats/?")
                {
                    (200, json!([{"id": REMOTE_ID}]).to_string(), false)
                } else if method == "GET" && path == format!("/api/v1/chats/{REMOTE_ID}") {
                    (200, server_current_chat.lock().unwrap().to_string(), false)
                } else if method == "GET" && path == format!("/api/tasks/chat/{REMOTE_ID}") {
                    let task_ids = if server_task_active.load(Ordering::Acquire) {
                        json!(["synthetic-openwebui-task"])
                    } else {
                        json!([])
                    };
                    (200, json!({"task_ids": task_ids}).to_string(), false)
                } else if method == "POST" && path == "/api/v1/chats/new" {
                    if is_online.load(Ordering::Acquire) {
                        let payload = match serde_json::from_str::<Value>(&body) {
                            Ok(payload) => payload,
                            Err(error) => {
                                let _ =
                                    tx.send(Err(format!("mock create JSON was invalid: {error}")));
                                break;
                            }
                        };
                        let remote_chat = json!({
                            "id": AMBIGUOUS_REMOTE_ID,
                            "chat": payload["chat"].clone(),
                        });
                        server_accepted_remote_chats
                            .lock()
                            .unwrap()
                            .push(remote_chat.clone());
                        let hold_response = hold_create.swap(false, Ordering::AcqRel);
                        (200, remote_chat.to_string(), hold_response)
                    } else {
                        (503, "{}".to_owned(), false)
                    }
                } else if method == "POST" && path == "/api/chat/completions" {
                    let payload = match serde_json::from_str::<Value>(&body) {
                        Ok(payload) => payload,
                        Err(error) => {
                            let _ =
                                tx.send(Err(format!("mock completion JSON was invalid: {error}")));
                            break;
                        }
                    };
                    if payload["chat_id"].as_str() != Some(REMOTE_ID)
                        || payload["model"].as_str() != Some("smoke-model")
                        || payload["stream"] != true
                    {
                        let _ = tx.send(Err(
                            "mock completion request did not match the synthetic chat/model".into(),
                        ));
                        break;
                    }
                    server_task_active.store(true, Ordering::Release);
                    (
                        200,
                        format!(
                            "data: {}\n\n",
                            json!({"choices":[{"delta":{"content":"Partial OpenWebUI response"}}]})
                        ),
                        false,
                    )
                } else if method == "POST" && path == format!("/api/v1/chats/{REMOTE_ID}") {
                    if hold.swap(false, Ordering::AcqRel) {
                        (503, "{}".to_owned(), true)
                    } else if is_online.load(Ordering::Acquire) {
                        let payload = match serde_json::from_str::<Value>(&body) {
                            Ok(payload) => payload,
                            Err(error) => {
                                let _ =
                                    tx.send(Err(format!("mock update JSON was invalid: {error}")));
                                break;
                            }
                        };
                        *server_current_chat.lock().unwrap() =
                            json!({"id": REMOTE_ID, "chat": payload["chat"].clone()});
                        (200, String::new(), false)
                    } else {
                        (503, "{}".to_owned(), false)
                    }
                } else {
                    (404, "{}".to_owned(), false)
                };
                let event = {
                    let mut recorded = recorded.lock().unwrap();
                    let task_active_at_request = (method == "GET"
                        && path == format!("/api/tasks/chat/{REMOTE_ID}"))
                    .then(|| server_task_active.load(Ordering::Acquire));
                    let event = Event {
                        sequence: recorded.len(),
                        method,
                        path,
                        planned_status: status,
                        task_active: task_active_at_request,
                        response_attempted_at_ms: None,
                        response_written: None,
                    };
                    recorded.push(event.clone());
                    event
                };
                let _ = tx.send(Ok(event.clone()));
                if hold_response {
                    let response_release =
                        if event.method == "POST" && event.path == "/api/v1/chats/new" {
                            &server_release_create
                        } else {
                            &release
                        };
                    while !response_release.load(Ordering::Acquire) && !stop.load(Ordering::Acquire)
                    {
                        thread::sleep(Duration::from_millis(5));
                    }
                }
                let hold_completion_stream = event.method == "POST"
                    && event.path == "/api/chat/completions"
                    && hold_completion.swap(false, Ordering::AcqRel);
                let response_written =
                    if event.method == "POST" && event.path == "/api/chat/completions" {
                        respond_sse(&mut stream, status, &response)
                    } else {
                        respond(&mut stream, status, &response)
                    };
                if let Some(event) = recorded.lock().unwrap().get_mut(event.sequence) {
                    event.response_attempted_at_ms = epoch_millis_if_available();
                    event.response_written = Some(response_written);
                }
                if hold_completion_stream && response_written {
                    let release = Arc::clone(&server_release_completion);
                    let stop = Arc::clone(&stop);
                    let handler = thread::spawn(move || {
                        hold_stream_until_peer_closes(stream, release, stop);
                    });
                    server_held_streams.lock().unwrap().push(handler);
                }
            }
        });
        Ok(Self {
            url: format!("http://{address}"),
            online,
            stopped,
            events,
            current_chat,
            accepted_remote_chats,
            task_active,
            hold_next_update,
            release_held_update,
            hold_next_create,
            release_held_create,
            hold_next_completion,
            release_held_completion,
            held_streams,
            rx,
            worker: Some(worker),
        })
    }
    fn url(&self) -> String {
        self.url.clone()
    }
    fn set_online(&self, value: bool) {
        self.online.store(value, Ordering::Release);
    }
    fn set_task_active(&self, value: bool) {
        self.task_active.store(value, Ordering::Release);
    }
    fn set_current_chat(&self, value: Value) {
        *self.current_chat.lock().unwrap() = value;
    }
    fn hold_next_update(&self) {
        self.release_held_update.store(false, Ordering::Release);
        self.hold_next_update.store(true, Ordering::Release);
    }
    fn release_held_update(&self) {
        self.release_held_update.store(true, Ordering::Release);
    }
    fn hold_next_create(&self) {
        self.release_held_create.store(false, Ordering::Release);
        self.hold_next_create.store(true, Ordering::Release);
    }
    fn release_held_create(&self) {
        self.release_held_create.store(true, Ordering::Release);
    }
    fn hold_next_completion(&self) {
        self.release_held_completion.store(false, Ordering::Release);
        self.hold_next_completion.store(true, Ordering::Release);
    }
    fn events(&self) -> Vec<Event> {
        self.events.lock().unwrap().clone()
    }
    fn current_chat(&self) -> Value {
        self.current_chat.lock().unwrap().clone()
    }
    fn accepted_remote_create(&self) -> Option<Value> {
        self.accepted_remote_chats.lock().unwrap().first().cloned()
    }
    fn event_count(&self) -> usize {
        self.events.lock().unwrap().len()
    }
    fn wait_for_response(
        &self,
        sequence: usize,
        timeout: Duration,
    ) -> Result<Event, Box<dyn std::error::Error>> {
        let deadline = Instant::now() + timeout;
        loop {
            let event = self
                .events
                .lock()
                .unwrap()
                .get(sequence)
                .cloned()
                .ok_or("mock request event disappeared")?;
            if event.response_attempted_at_ms.is_some() && event.response_written.is_some() {
                return Ok(event);
            }
            if Instant::now() >= deadline {
                return Err("mock response attempt was not recorded before timeout".into());
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
    fn wait_for_request(
        &self,
        after_sequence: usize,
        method: &str,
        path: &str,
        child: &mut NativeApp,
        timeout: Duration,
    ) -> Result<Event, Box<dyn std::error::Error>> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = child.0.try_wait()? {
                return Err(format!("native app exited early: {status}").into());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                let observed = self
                    .events()
                    .into_iter()
                    .filter(|event| event.sequence >= after_sequence)
                    .map(|event| {
                        (
                            event.sequence,
                            event.method,
                            event.path,
                            event.planned_status,
                            event.task_active,
                            event.response_attempted_at_ms,
                            event.response_written,
                        )
                    })
                    .collect::<Vec<_>>();
                return Err(format!(
                    "timed out waiting for {method} {path}; observed requests: {observed:?}"
                )
                .into());
            }
            match self
                .rx
                .recv_timeout(remaining.min(Duration::from_millis(50)))
            {
                Ok(Ok(event))
                    if event.sequence >= after_sequence
                        && event.method == method
                        && event.path == path =>
                {
                    return Ok(event)
                }
                Ok(Ok(_)) | Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Ok(Err(error)) => return Err(format!("mock server failed: {error}").into()),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("mock channel closed".into())
                }
            }
        }
    }
    fn stop(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        self.release_held_update.store(true, Ordering::Release);
        self.release_held_create.store(true, Ordering::Release);
        self.release_held_completion.store(true, Ordering::Release);
        self.stopped.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.join().map_err(|_| "mock server panicked")?;
        }
        let handlers = std::mem::take(&mut *self.held_streams.lock().unwrap());
        for handler in handlers {
            handler
                .join()
                .map_err(|_| "held completion stream panicked")?;
        }
        Ok(())
    }
}
impl Drop for MockServer {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn read_request(stream: &mut TcpStream) -> Result<(String, String, String), String> {
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 2048];
    let mut total = None;
    loop {
        let count = stream.read(&mut chunk).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
        if total.is_none() {
            if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&bytes[..end]);
                let body_len = headers
                    .lines()
                    .filter_map(|l| l.split_once(':'))
                    .find_map(|(n, v)| {
                        n.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or_default();
                total = Some(end + 4 + body_len);
            }
        }
        if total.is_some_and(|length| bytes.len() >= length) {
            break;
        }
    }
    let text = String::from_utf8_lossy(&bytes);
    let header_end = text
        .find("\r\n\r\n")
        .ok_or_else(|| "request ended before headers were complete".to_owned())?;
    let mut line = text.lines().next().unwrap_or_default().split_whitespace();
    let method = line
        .next()
        .ok_or_else(|| "request method missing".to_owned())?;
    let path = line
        .next()
        .ok_or_else(|| "request path missing".to_owned())?;
    Ok((
        method.into(),
        path.into(),
        text.get(header_end.saturating_add(4)..)
            .unwrap_or_default()
            .into(),
    ))
}
fn respond(stream: &mut TcpStream, status: u16, body: &str) -> bool {
    let reason = match status {
        200 => "OK",
        404 => "Not Found",
        503 => "Service Unavailable",
        _ => "Error",
    };
    let response = format!("HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    stream.write_all(response.as_bytes()).is_ok()
}

fn respond_sse(stream: &mut TcpStream, status: u16, body: &str) -> bool {
    let response = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}"
    );
    stream.write_all(response.as_bytes()).is_ok()
}

fn hold_stream_until_peer_closes(
    mut stream: TcpStream,
    release: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    let mut byte = [0_u8; 1];
    while !release.load(Ordering::Acquire) && !stopped.load(Ordering::Acquire) {
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) => {}
            Err(_) => break,
        }
    }
}
