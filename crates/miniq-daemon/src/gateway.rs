//! JSON-RPC method dispatch.
//!
//! Every request coming over the WebSocket is routed through [`dispatch`].
//! Handlers only coordinate services and never run tools or shell commands
//! directly.

use std::path::Path;

mod agents;
mod common;
mod computer;
mod external_session;
mod external_workspace;
pub(crate) mod files;
mod git;
mod instructions;
mod interaction;
mod mcp;
mod memory;
mod model_intelligence;
mod observation;
mod plugin;
mod review;
mod review_snapshot;
mod schedule;
mod session;
mod session_approval;
mod session_attention;
mod session_chart_artifact;
mod session_context;
mod session_diff;
mod session_goal;
mod session_history;
mod session_model;
mod session_redo;

/// Chat model catalog of a provider, shared with sub-agent model resolution.
pub(crate) async fn chat_model_catalog(
    config: &miniq_models::ProviderConfig,
) -> Result<serde_json::Value, miniq_protocol::RpcError> {
    session_model::catalog_for(config).await
}
#[cfg(test)]
mod chart_artifact_tests;
mod session_queue;
mod session_turns;
mod settings;
mod settings_schema;
mod share;
mod skill;
mod system;
mod terminal;
mod voice;
mod workspace;
mod workspace_roots;

use miniq_protocol::{ErrorCode, RpcError, RpcRequest, RpcResponse};

use crate::state::AppState;

/// Broadcast the session's current queue (used by the turn runner when it
/// drains a queued message).
pub fn emit_session_queue_changed(state: &AppState, session_id: &str) {
    session_queue::emit_queue_changed(state, session_id);
}

fn canonical_workspace_path(path: &Path) -> Option<String> {
    dunce::canonicalize(path)
        .ok()
        .map(|canonical| workspace_path_display(&canonical))
}

/// Rows persisted before canonical paths were simplified may still carry the
/// Windows verbatim prefix, so display paths always pass through `dunce`.
fn workspace_path_display(path: &Path) -> String {
    dunce::simplified(path).to_string_lossy().replace('\\', "/")
}

/// Dispatch one JSON-RPC request while preserving its request identifier.
pub async fn dispatch(state: &AppState, req: RpcRequest) -> RpcResponse {
    dispatch_from(state, req, false).await
}

/// Called only after the remote transport authenticates and decrypts a frame.
/// An `origin` string supplied over the local/SSH socket is not this authority.
pub async fn dispatch_authenticated_remote(state: &AppState, req: RpcRequest) -> RpcResponse {
    if !req.origin.as_deref().is_some_and(|origin| {
        origin
            .strip_prefix("remote:")
            .is_some_and(|peer| !peer.is_empty())
    }) {
        return RpcResponse::err(
            req.id,
            RpcError::new(
                ErrorCode::Unauthorized,
                "missing authenticated remote actor",
            ),
        );
    }
    dispatch_from(state, req, true).await
}

async fn dispatch_from(
    state: &AppState,
    req: RpcRequest,
    authenticated_remote: bool,
) -> RpcResponse {
    let id = req.id.clone();
    let remote_actor = req
        .origin
        .clone()
        .filter(|origin| crate::remote_policy::is_remote_origin(Some(origin)));
    if remote_actor.is_some() {
        if let Err(error) = crate::remote_policy::check(&req.method, req.params.as_ref()) {
            tracing::info!(
                target: "miniq::audit",
                "remote request denied: method={} actor={:?}", req.method, remote_actor
            );
            if matches!(
                req.method.as_str(),
                "approval.resolve" | "schedule.create" | "schedule.update" | "host.call"
            ) {
                crate::audit::record(
                    state,
                    remote_actor.as_deref().unwrap_or("remote"),
                    &req.method,
                    serde_json::json!({"denied": error.data}),
                );
            }
            return RpcResponse::err(id, error);
        }
    }
    let _activity = if matches!(
        req.method.as_str(),
        "daemon.health" | "daemon.shutdown" | "daemon.shutdownIfIdle"
    ) {
        None
    } else {
        match state.activity.enter() {
            Ok(guard) => Some(guard),
            Err(error) => return RpcResponse::err(id, error),
        }
    };
    let audit_params = remote_actor
        .as_ref()
        .filter(|_| {
            crate::remote_policy::audited(&req.method) && req.method != "session.approval.update"
        })
        .map(|_| req.params.clone());
    let method = req.method.clone();
    let result = match req.method.as_str() {
        "host.list" | "host.save" | "host.remove" | "host.connect" | "host.disconnect"
        | "host.call" => {
            state
                .ssh_hosts
                .dispatch_from(&req.method, req.params, remote_actor.clone())
                .await
        }
        "daemon.health" => system::health(state),
        "file.describe" => files::describe(state, req.params, authenticated_remote).await,
        "file.download.prepare"
        | "file.download.read"
        | "file.transfer.status"
        | "file.transfer.cancel" => {
            files::download::dispatch(state, &req.method, req.params, remote_actor.clone()).await
        }
        "file.upload.prepare" | "file.upload.write" | "file.upload.commit" => {
            files::upload::Uploads::dispatch(
                &state.file_uploads,
                state,
                &req.method,
                req.params,
                remote_actor.clone(),
            )
            .await
        }
        "file.read" => {
            files::read(
                state,
                req.params,
                remote_actor.is_some(),
                authenticated_remote,
            )
            .await
        }
        "file.list" => files::list(state, req.params).await,
        "file.access.request" | "file.access.resolve" => {
            files::access::dispatch(
                state,
                &req.method,
                req.params,
                remote_actor.as_deref(),
                authenticated_remote,
            )
            .await
        }
        "git.status" => git::status(state, req.params).await,
        "git.diff" => git::diff(state, req.params).await,
        "git.branches" => git::branches(state, req.params).await,
        "terminal.create" => terminal::create(state, req.params).await,
        "terminal.read" => terminal::read(state, req.params).await,
        "terminal.input" => terminal::input(state, req.params).await,
        "terminal.resize" => terminal::resize(state, req.params).await,
        "terminal.close" => terminal::close(state, req.params).await,
        "computer.permissions" => computer::permissions().await,
        "computer.requestPermission" => computer::request(req.params).await,
        "daemon.shutdown" => system::shutdown(state).await,
        "daemon.shutdownIfIdle" => system::shutdown_if_idle(state),
        "workspace.open" => workspace::open(state, req.params),
        "workspace.create" => workspace::create(state, req.params),
        "workspace.list" => workspace::list(state),
        "memory.list" => memory::list(state, req.params),
        "memory.delete" => memory::delete(state, req.params),
        "memory.write" => memory::write(state, req.params),
        "memory.settings" => memory::settings(state),
        "memory.read" => memory::read(state, req.params),
        "memory.configure" => memory::configure(state, req.params),
        "session.memory.configure" => memory::session_configure(state, req.params),
        "workspace.updateRoots" => workspace_roots::update(state, req.params).await,
        "schedule.create" => schedule::create(state, req.params),
        "schedule.update" => schedule::update(state, req.params),
        "schedule.list" => schedule::list(state),
        "schedule.toggle" => schedule::toggle(state, req.params),
        "schedule.delete" => schedule::delete(state, req.params),
        "schedule.runNow" => schedule::run_now(state, req.params),
        "schedule.runs" => schedule::runs(state, req.params),
        "session.create" => session::create(state, req.params, remote_actor.as_deref()).await,
        "session.fork" => session::fork(state, req.params),
        "session.list" => session::list(state, req.params),
        "session.open" => common::blocking_read(state, req.params, session::open).await,
        "session.readChartArtifact" => {
            common::blocking_read(state, req.params, session_chart_artifact::read).await
        }
        "session.goal.get" => session_goal::get(state, req.params),
        "session.goal.update" => session_goal::update(state, req.params),
        "session.history" => common::blocking_read(state, req.params, session_history::page).await,
        "session.processRecords" => {
            common::blocking_read(state, req.params, session_history::process_records).await
        }
        "session.modelCalls" => session_history::model_calls(state, req.params),
        "session.replyUsage" => {
            common::blocking_read(state, req.params, session_history::reply_usage::get).await
        }
        "session.approval.get" => session_approval::get(state, req.params),
        "session.approval.update" => {
            session_approval::update(state, req.params, remote_actor.as_deref())
        }
        "session.executionEvents" => session_history::execution_events(state, req.params),
        "approval.inbox" => interaction::approval_inbox(state, req.params),
        "session.sync" => session_history::sync(state, req.params),
        "tool.detail" => session_history::tool_detail(state, req.params),
        "session.acknowledgeFailure" => session_attention::acknowledge_failure(state, req.params),
        "session.modelGet" => session_model::get(state, req.params),
        "workspace.modelGet" => session_model::workspace_get(state, req.params),
        "model.update" => session_model::global_update(state, req.params).await,
        "workspace.modelUpdate" => session_model::workspace_update(state, req.params).await,
        "session.modelUpdate" => session_model::update(state, req.params).await,
        "model.list" => session_model::catalog(state).await,
        "model.performance" => session_model::performance().await,
        "model.intelligence" => model_intelligence::intelligence(req.params).await,
        "media.capabilities" => crate::media_capabilities::capabilities(state, req.params),
        "media.videoToolsStatus" => Ok(miniq_tools::video_tools_status().await),
        "media.preferences.get" => crate::media_capabilities::preferences(state),
        "media.preferences.update" => {
            crate::media_capabilities::update_preferences(state, req.params)
        }
        "model.describe" => session_model::describe(state, req.params).await,
        "agent.list" => agents::list(state, req.params).await,
        "agent.output" => agents::action(state, req.params, false).await,
        "agent.history" => agents::history(state, req.params),
        "agent.message" => agents::message(state, req.params),
        "agent.sendMessage" => agents::send_message(state, req.params).await,
        "agent.stop" => agents::action(state, req.params, true).await,
        "session.diff" => common::blocking_read(state, req.params, session_diff::get).await,
        "session.revertTurn" => session_turns::revert(state, req.params),
        "session.sendMessage" => session::send_message(state, req.params).await,
        "session.rewriteMessage" => session::rewrite_message(state, req.params).await,
        "session.undo" => session_context::undo(state, req.params),
        "session.redo" => session_redo::redo(state, req.params),
        "session.compact" => session_context::compact(state, req.params).await,
        "session.contextUsage" => session_context::context_usage(state, req.params).await,
        "session.pause" => session::pause(state, req.params),
        "session.resume" => session::resume(state, req.params),
        "session.cancel" => session::cancel(state, req.params).await,
        "review.start" => review::start(state, req.params),
        "review.list" => review::list(state, req.params),
        "review.get" => review::get(state, req.params),
        "review.cancel" => review::cancel(state, req.params),
        "session.queueList" => session_queue::list(state, req.params),
        "session.queueUpdate" => session_queue::update(state, req.params),
        "session.queueMove" => session_queue::move_item(state, req.params),
        "session.queueRemove" => session_queue::remove(state, req.params),
        "session.queueSteer" => session_queue::steer(state, req.params),
        "session.rename" => session::rename(state, req.params),
        "session.setPinned" => session::set_pinned(state, req.params),
        "session.setArchived" => session::set_archived(state, req.params),
        "session.delete" => session::delete(state, req.params),
        "session.search" => session::search(state, req.params),
        "session.shareCreate" => share::create(state, req.params).await,
        "session.shareList" => share::list(state, req.params).await,
        "session.shareRevoke" => share::revoke(state, req.params).await,
        "workspace.rename" => workspace::rename(state, req.params),
        "workspace.delete" => workspace::delete(state, req.params),
        "externalSession.scan" => external_session::scan(state).await,
        "externalSession.scanStatus" => external_session::scan_status(state, req.params),
        "externalSession.import" => external_session::import(state, req.params).await,
        "externalSession.importStatus" => external_session::import_status(state, req.params),
        "approval.resolve" => interaction::resolve_approval(state, req.params),
        "approval.rules.list" => interaction::list_approval_rules(state),
        "approval.rules.revoke" => interaction::revoke_approval_rule(state, req.params),
        "question.resolve" => interaction::resolve_question(state, req.params),
        "browser.resolve" => interaction::resolve_browser_request(state, req.params),
        "checkpoint.rollback" => interaction::rollback_checkpoint(state, req.params),
        "tool.list" => system::list_tools(state),
        "observation.read" => observation::read(state, req.params).await,
        "settings.get" => settings::get(state),
        "settings.providerKey" => settings::provider_key(state),
        "settings.models" => settings::models(state, req.params).await,
        "settings.schema" => settings_schema::schema(),
        "settings.update" => settings::update(state, req.params),
        "settings.status" => settings::status(state),
        "settings.restoreBackup" => settings::restore_backup(state),
        "features.get" => settings::features_get(state),
        "hooks.list" => settings::hooks_list(state),
        "features.set" => settings::features_set(state, req.params),
        "remote.status" => serde_json::to_value(crate::remote::status(state))
            .map_err(|error| RpcError::new(ErrorCode::InternalError, error.to_string())),
        "voice.transcribe" => voice::transcribe(state, req.params).await,
        "voice.speak" => voice::speak(state, req.params).await,
        "voice.capabilities" => voice::capabilities(state).await,
        "skill.list" => skill::list(state, req.params),
        "skill.read" => skill::read(state, req.params),
        "skill.setEnabled" => skill::set_enabled(state, req.params),
        "skill.delete" => skill::delete(state, req.params),
        "skill.import" => skill::import(state, req.params),
        "skill.distill" => skill::distill(state, req.params).await,
        "skill.refine" => skill::refine(state, req.params).await,
        "skill.job.start" => skill::job_start(state, req.params).await,
        "skill.job.get" | "skill.distill.get" | "skill.refine.get" => {
            skill::job_get(state, req.params)
        }
        "skill.job.list" | "skill.distill.list" | "skill.refine.list" => {
            skill::job_list(state, req.params)
        }
        "skill.job.cancel" | "skill.distill.cancel" | "skill.refine.cancel" => {
            skill::job_cancel(state, req.params)
        }
        "skill.save" => skill::save(state, req.params),
        "instructions.get" => instructions::get(state, req.params),
        "instructions.update" => instructions::update(state, req.params),
        "skill.create" => skill::create(state, req.params).await,
        "skill.validate" => skill::validate(state, req.params).await,
        "mcp.list" => mcp::list(state, req.params).await,
        "mcp.update" => mcp::update(state, req.params),
        "plugin.list" => plugin::list(state),
        "plugin.install" => plugin::install(state, req.params).await,
        "plugin.uninstall" => plugin::uninstall(state, req.params).await,
        "plugin.reload" => plugin::reload(state, req.params).await,
        "plugin.setEnabled" => plugin::set_enabled(state, req.params).await,
        "plugin.getDiagnostics" => plugin::diagnostics(state, req.params),
        _ => Err(RpcError::new(
            ErrorCode::MethodNotFound,
            format!("unknown method: {}", req.method),
        )),
    };

    if let (Some(actor), Some(params), Ok(_)) = (&remote_actor, audit_params, &result) {
        crate::audit::record(state, actor, &method, serde_json::json!({"params": params}));
    }
    match result {
        Ok(value) => RpcResponse::ok(id, value),
        Err(err) => RpcResponse::err(id, err),
    }
}
