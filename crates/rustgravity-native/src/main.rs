#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod model_picker;
mod right_panel;
mod settings_modal;
mod state;
mod theme;

use crate::model_picker::render_cascading_model_picker;
use crate::right_panel::{render_right_panel, RightPanelAction};
use crate::settings_modal::{render_settings_modal, SettingsAction};
use crate::state::{format_relative_age, BgResult, NativeAppState, RightPanelTab, SettingsTab};
use crate::theme::{
    apply_theme, card_frame, composer_pill_frame, install_system_fonts, play_native_chime,
    status_pill, user_bubble_frame,
};
use egui::{Color32, Key, RichText, ScrollArea};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use rustgravity_core::agy_cli::{
    check_agy_health_fast, check_agy_health_with_cache, enrich_health_from_profile_cache,
    fetch_models, fetch_usage_snapshot, load_cached_or_fallback_models, load_cached_usage,
    logout_agy, manage_remote_control, set_remote_device_name, toggle_agy_plugin, AgyLoginManager,
    SleepInhibitorManager,
};
use rustgravity_core::antigravity_sync::{
    compute_local_token_analytics, delete_installed_skill, discover_gemini_dirs,
    inspect_conversation_overview, load_brain_transcript_from_dirs, read_brain_item_preview,
    scan_customizations, set_plugin_enabled_in_config, sync_local_antigravity_state,
};
use rustgravity_core::models::{
    ExecutionMode, FrontendStreamEvent, QueueMode, SendKey, StepKind, StepStatus, Transcript,
    TurnRecord,
};
use rustgravity_core::session::SessionManager;
use rustgravity_core::storage::{now_ms, resolve_default_data_dir, Storage};
use rustgravity_core::workspace::{
    inspect_git_changes, list_workspace_files, read_workspace_file_preview,
};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::mpsc;

const SLASH_COMMANDS: &[(&str, &str)] = &[
    ("/clear", "Start a fresh conversation in the current project"),
    ("/usage", "Open Models & Token Analytics view"),
    ("/quota", "Open Server Quota & Token Analytics view"),
];

struct RustGravityNativeApp {
    rt: Arc<tokio::runtime::Runtime>,
    storage: Arc<Storage>,
    sessions: SessionManager,
    login: Arc<AgyLoginManager>,
    sleep_inhibitor: SleepInhibitorManager,
    state: NativeAppState,
    md_cache: CommonMarkCache,
    stream_rx: mpsc::UnboundedReceiver<FrontendStreamEvent>,
    bg_tx: mpsc::UnboundedSender<BgResult>,
    bg_rx: mpsc::UnboundedReceiver<BgResult>,
    egui_ctx: egui::Context,
    focus_search_next: bool,
    focus_composer_next: bool,
}

impl RustGravityNativeApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("failed creating tokio runtime"),
        );

        let data_root = resolve_default_data_dir();
        let storage = Arc::new(
            Storage::new(data_root)
                .expect("failed to initialize RustGravity local storage directory"),
        );

        if storage
            .list_conversations()
            .map(|c| c.is_empty())
            .unwrap_or(true)
        {
            let gemini_dirs = discover_gemini_dirs();
            let _ = sync_local_antigravity_state(&storage, &gemini_dirs);
        }

        let settings = storage.load_settings().unwrap_or_default();
        let projects = storage.list_projects().unwrap_or_default();
        let conversations = storage.list_conversations().unwrap_or_default();
        let mut agy_health = check_agy_health_fast(settings.agy_path.as_deref());
        enrich_health_from_profile_cache(&mut agy_health, storage.root_dir());
        let models = load_cached_or_fallback_models(storage.root_dir());
        let cached_usage = load_cached_usage(storage.root_dir());

        let (stream_tx, stream_rx) = mpsc::unbounded_channel();
        let (bg_tx, bg_rx) = mpsc::unbounded_channel();

        let repaint_ctx = cc.egui_ctx.clone();
        let sessions = SessionManager::new(
            storage.clone(),
            Arc::new(move |ev| {
                let _ = stream_tx.send(ev);
                repaint_ctx.request_repaint();
            }),
        );

        let sleep_inhibitor = SleepInhibitorManager::new();
        let prevent_sleep = settings.prevent_sleep;
        rt.block_on(async {
            sleep_inhibitor.apply(prevent_sleep).await;
        });

        let mut state = NativeAppState::new(
            settings,
            projects,
            conversations,
            models,
            agy_health,
            cached_usage,
        );
        install_system_fonts(&cc.egui_ctx, &state.settings.font_family);
        state.palette = apply_theme(&cc.egui_ctx, &state.settings);

        let mut app = Self {
            rt,
            storage,
            sessions,
            login: Arc::new(AgyLoginManager::new()),
            sleep_inhibitor,
            state,
            md_cache: CommonMarkCache::default(),
            stream_rx,
            bg_tx,
            bg_rx,
            egui_ctx: cc.egui_ctx.clone(),
            focus_search_next: false,
            focus_composer_next: false,
        };

        app.spawn_initial_hydration();
        if let Some(cid) = app.state.active_conv_id.clone() {
            app.load_transcript_async(cid.clone());
            if app.state.settings.auto_prewarm {
                app.prewarm_async(cid);
            }
        }
        app.load_workspace_files_async();

        app
    }

    fn send_bg(&self, msg: BgResult) {
        let _ = self.bg_tx.send(msg);
        self.egui_ctx.request_repaint();
    }

    fn spawn_initial_hydration(&self) {
        let storage = self.storage.clone();
        let bg_tx = self.bg_tx.clone();
        let ctx = self.egui_ctx.clone();
        self.rt.spawn(async move {
            let sync_storage = storage.clone();
            if let Ok(Ok((projects, conversations))) = tokio::task::spawn_blocking(move || {
                let gemini_dirs = discover_gemini_dirs();
                sync_local_antigravity_state(&sync_storage, &gemini_dirs)?;
                Ok::<_, String>((
                    sync_storage.list_projects()?,
                    sync_storage.list_conversations()?,
                ))
            })
            .await
            {
                let _ = bg_tx.send(BgResult::Synced {
                    projects,
                    conversations,
                });
                ctx.request_repaint();
            }

            let settings = storage.load_settings().unwrap_or_default();
            let health =
                check_agy_health_with_cache(settings.agy_path.as_deref(), Some(storage.root_dir()))
                    .await;
            let agy_found = health.found;
            let _ = bg_tx.send(BgResult::Health(health));
            ctx.request_repaint();

            let models = fetch_models(settings.agy_path.as_deref(), storage.root_dir()).await;
            if !models.is_empty() {
                let _ = bg_tx.send(BgResult::Models(models));
                ctx.request_repaint();
            }

            if agy_found {
                let remote = manage_remote_control(settings.agy_path.as_deref(), "status").await;
                let _ = bg_tx.send(BgResult::RemoteStatus(remote));
                ctx.request_repaint();

                let usage =
                    fetch_usage_snapshot(settings.agy_path.as_deref(), storage.root_dir()).await;
                let _ = bg_tx.send(BgResult::UsageSnapshot(usage));
                ctx.request_repaint();
            }
        });
    }

    fn refresh_usage_and_analytics_async(&mut self) {
        self.state.analytics_loading = true;
        let storage = self.storage.clone();
        let bg_tx = self.bg_tx.clone();
        let ctx = self.egui_ctx.clone();
        self.rt.spawn(async move {
            let settings = storage.load_settings().unwrap_or_default();
            let usage =
                fetch_usage_snapshot(settings.agy_path.as_deref(), storage.root_dir()).await;
            let _ = bg_tx.send(BgResult::UsageSnapshot(usage));
            ctx.request_repaint();

            if let Ok(analytics) =
                tokio::task::spawn_blocking(|| compute_local_token_analytics(&discover_gemini_dirs()))
                    .await
            {
                let _ = bg_tx.send(BgResult::TokenAnalytics(analytics));
                ctx.request_repaint();
            }
        });
    }

    fn refresh_customizations_async(&self, force: bool) {
        let bg_tx = self.bg_tx.clone();
        let ctx = self.egui_ctx.clone();
        self.rt.spawn(async move {
            if let Ok(snap) =
                tokio::task::spawn_blocking(move || scan_customizations(&discover_gemini_dirs(), force))
                    .await
            {
                let _ = bg_tx.send(BgResult::Customizations(snap));
                ctx.request_repaint();
            }
        });
    }

    fn prewarm_async(&self, local_id: String) {
        let sessions = self.sessions.clone();
        self.rt.spawn(async move {
            let _ = sessions.prewarm(local_id).await;
        });
    }

    fn load_transcript_async(&self, local_id: String) {
        if self.state.transcripts.contains_key(&local_id) {
            return;
        }
        let storage = self.storage.clone();
        let bg_tx = self.bg_tx.clone();
        let ctx = self.egui_ctx.clone();
        self.rt.spawn(async move {
            let res = tokio::task::spawn_blocking(move || {
                let local_t = storage.load_transcript(&local_id).unwrap_or(Transcript {
                    local_id: local_id.clone(),
                    turns: Vec::new(),
                });
                if !local_t.turns.is_empty() {
                    return (local_id, local_t);
                }
                if let Ok(Some(meta)) = storage.get_conversation(&local_id) {
                    if let Some(agy_id) = meta.agy_conversation_id {
                        let gemini_dirs = discover_gemini_dirs();
                        if let Some(imported) =
                            load_brain_transcript_from_dirs(&gemini_dirs, &local_id, &agy_id)
                        {
                            return (local_id, imported);
                        }
                    }
                }
                (local_id, local_t)
            })
            .await;

            if let Ok((local_id, transcript)) = res {
                let _ = bg_tx.send(BgResult::TranscriptLoaded {
                    local_id,
                    transcript,
                });
                ctx.request_repaint();
            }
        });
    }

    fn resolve_project_root(&self, project_id: Option<&str>) -> Option<PathBuf> {
        let pid = project_id?;
        self.state
            .projects
            .iter()
            .find(|p| p.id == pid)
            .map(|p| PathBuf::from(&p.path))
    }

    fn load_git_diff_async(&self, file_filter: Option<String>) {
        let proj_id = self.state.effective_project_id();
        let Some(root) = self.resolve_project_root(proj_id.as_deref()) else {
            self.send_bg(BgResult::GitDiffLoaded {
                diff: rustgravity_core::models::GitDiffSummary {
                    files: Vec::new(),
                    diff_text: String::new(),
                    is_git_repo: false,
                },
            });
            return;
        };
        let bg_tx = self.bg_tx.clone();
        let ctx = self.egui_ctx.clone();
        self.rt.spawn(async move {
            let diff = inspect_git_changes(&root, file_filter.as_deref())
                .await
                .unwrap_or(rustgravity_core::models::GitDiffSummary {
                    files: Vec::new(),
                    diff_text: String::new(),
                    is_git_repo: false,
                });
            let _ = bg_tx.send(BgResult::GitDiffLoaded { diff });
            ctx.request_repaint();
        });
    }

    fn load_workspace_files_async(&self) {
        let Some(proj_id) = self.state.effective_project_id() else {
            return;
        };
        let Some(root) = self.resolve_project_root(Some(&proj_id)) else {
            return;
        };
        let bg_tx = self.bg_tx.clone();
        let ctx = self.egui_ctx.clone();
        self.rt.spawn(async move {
            if let Ok(Ok(files)) =
                tokio::task::spawn_blocking(move || list_workspace_files(&root, None, 2000)).await
            {
                let _ = bg_tx.send(BgResult::WorkspaceFilesLoaded { files });
                ctx.request_repaint();
            }
        });
    }

    fn load_file_preview_async(&self, rel_path: String) {
        let proj_id = self.state.effective_project_id();
        let Some(root) = self.resolve_project_root(proj_id.as_deref()) else {
            return;
        };
        let bg_tx = self.bg_tx.clone();
        let ctx = self.egui_ctx.clone();
        self.rt.spawn(async move {
            let res = tokio::task::spawn_blocking(move || {
                read_workspace_file_preview(&root, &rel_path)
            })
            .await
            .unwrap_or_else(|e| Err(format!("Preview task failed: {e}")));
            let _ = bg_tx.send(BgResult::FilePreviewLoaded(res));
            ctx.request_repaint();
        });
    }

    fn load_artifact_preview_async(&self, filename: String) {
        let Some(cid) = self.state.active_conv_id.clone() else {
            return;
        };
        let storage = self.storage.clone();
        let bg_tx = self.bg_tx.clone();
        let ctx = self.egui_ctx.clone();
        self.rt.spawn(async move {
            let agy_id = storage
                .get_conversation(&cid)
                .ok()
                .flatten()
                .and_then(|c| c.agy_conversation_id);
            let res = match agy_id {
                Some(id) => tokio::task::spawn_blocking(move || {
                    read_brain_item_preview(&discover_gemini_dirs(), &id, "artifact", &filename)
                })
                .await
                .unwrap_or_else(|e| Err(format!("Artifact preview failed: {e}"))),
                None => Err("Conversation has no bound brain directory".to_string()),
            };
            let _ = bg_tx.send(BgResult::ArtifactPreviewLoaded(res));
            ctx.request_repaint();
        });
    }

    fn load_overview_async(&self, local_id: String) {
        let storage = self.storage.clone();
        let bg_tx = self.bg_tx.clone();
        let ctx = self.egui_ctx.clone();
        self.rt.spawn(async move {
            if let Ok(Some(meta)) = storage.get_conversation(&local_id) {
                if let Some(agy_id) = meta.agy_conversation_id {
                    let lid = local_id.clone();
                    if let Ok(overview) = tokio::task::spawn_blocking(move || {
                        let gemini_dirs = discover_gemini_dirs();
                        inspect_conversation_overview(&gemini_dirs, &agy_id)
                    })
                    .await
                    {
                        let _ = bg_tx.send(BgResult::OverviewLoaded {
                            local_id: lid,
                            overview,
                        });
                        ctx.request_repaint();
                    }
                }
            }
        });
    }

    fn select_conversation(&mut self, conv_id: String) {
        let proj_id = self
            .state
            .conversations
            .iter()
            .find(|c| c.local_id == conv_id)
            .and_then(|c| c.project_id.clone());
        self.state.active_conv_id = Some(conv_id.clone());
        self.state.active_project_id = proj_id;
        self.state.selected_file_preview = None;
        self.state.file_preview_error = None;
        self.state.selected_artifact_preview = None;
        self.state.artifact_preview_error = None;
        self.load_transcript_async(conv_id.clone());
        self.load_workspace_files_async();
        if self.state.settings.auto_prewarm {
            self.prewarm_async(conv_id);
        }
        if self.state.right_panel_open {
            self.refresh_active_right_tab();
        }
    }

    fn create_conversation_for_project(&mut self, project_id: Option<String>) -> Option<String> {
        match self.storage.create_conversation(
            project_id.clone(),
            "New Conversation",
            &self.state.settings.default_model,
            &self.state.settings.default_effort,
            self.state.settings.default_mode,
        ) {
            Ok(created) => {
                let lid = created.local_id.clone();
                self.state.conversations.push(created);
                self.state.sort_all_latest_first();
                self.state.active_conv_id = Some(lid.clone());
                self.state.active_project_id = project_id;
                self.state.insert_transcript(
                    lid.clone(),
                    Transcript {
                        local_id: lid.clone(),
                        turns: Vec::new(),
                    },
                );
                self.load_workspace_files_async();
                if self.state.settings.auto_prewarm {
                    self.prewarm_async(lid.clone());
                }
                if self.state.right_panel_open {
                    self.refresh_active_right_tab();
                }
                Some(lid)
            }
            Err(e) => {
                self.state.status_banner = Some(e);
                None
            }
        }
    }

    fn dispatch_prompt(
        &mut self,
        conv_id: String,
        prompt: String,
        mode_override: Option<ExecutionMode>,
    ) {
        let temp_turn_id = format!("pending-{}", now_ms());
        let entry = self
            .state
            .transcripts
            .entry(conv_id.clone())
            .or_insert_with(|| Transcript {
                local_id: conv_id.clone(),
                turns: Vec::new(),
            });
        entry.turns.push(TurnRecord {
            turn_id: temp_turn_id.clone(),
            user_text: prompt.clone(),
            created_at_ms: now_ms(),
            steps: Vec::new(),
            usage: None,
            denied_actions: Vec::new(),
        });
        self.state.in_flight_by_conv.insert(conv_id.clone(), true);
        self.state.last_error_by_conv.remove(&conv_id);

        let sessions = self.sessions.clone();
        let bg_tx = self.bg_tx.clone();
        let ctx = self.egui_ctx.clone();
        let cid = conv_id.clone();
        self.rt.spawn(async move {
            let result = sessions.send_turn(cid.clone(), prompt, mode_override).await;
            let _ = bg_tx.send(BgResult::SendTurnResult {
                local_id: cid,
                temp_turn_id,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn handle_send_or_stop(&mut self) {
        let trimmed = self.state.draft_text.trim().to_string();
        if let Some(cid) = self.state.active_conv_id.clone() {
            if self.state.is_conv_busy(&cid) && trimmed.is_empty() {
                let sessions = self.sessions.clone();
                self.rt.spawn(async move {
                    let _ = sessions.stop_active(&cid).await;
                });
                return;
            }
        }
        if trimmed.is_empty() {
            return;
        }

        // Slash commands
        if trimmed == "/clear" {
            self.state.draft_text.clear();
            self.create_conversation_for_project(self.state.active_project_id.clone());
            return;
        }
        if trimmed == "/usage" || trimmed == "/quota" {
            self.state.draft_text.clear();
            self.state.settings_open = true;
            self.state.settings_tab = SettingsTab::Models;
            self.refresh_usage_and_analytics_async();
            return;
        }

        self.state.draft_text.clear();

        let Some(conv_id) = self.state.active_conv_id.clone().or_else(|| {
            self.create_conversation_for_project(self.state.active_project_id.clone())
        }) else {
            return;
        };

        if self.state.is_conv_busy(&conv_id) && self.state.settings.queue_mode == QueueMode::Queue {
            self.state
                .queued_prompts_by_conv
                .entry(conv_id)
                .or_default()
                .push_back(trimmed);
            return;
        }

        self.dispatch_prompt(conv_id, trimmed, None);
    }

    fn refresh_active_right_tab(&mut self) {
        match self.state.right_panel_tab {
            RightPanelTab::Review => {
                self.load_git_diff_async(self.state.diff_file_filter.clone());
            }
            RightPanelTab::Files => {
                self.load_workspace_files_async();
            }
            RightPanelTab::Tasks | RightPanelTab::Artifacts => {
                if let Some(cid) = self.state.active_conv_id.clone() {
                    self.load_overview_async(cid);
                }
            }
        }
    }

    fn handle_settings_action(&mut self, action: SettingsAction) {
        match action {
            SettingsAction::SaveSettings { reload_fonts } => {
                if let Err(e) = self.storage.save_settings(&self.state.settings) {
                    self.state.status_banner = Some(e);
                }
                if reload_fonts {
                    install_system_fonts(&self.egui_ctx, &self.state.settings.font_family);
                }
                self.state.palette = apply_theme(&self.egui_ctx, &self.state.settings);
                let prevent = self.state.settings.prevent_sleep;
                self.rt.block_on(async {
                    self.sleep_inhibitor.apply(prevent).await;
                });
            }
            SettingsAction::RefreshUsageAndAnalytics => {
                self.refresh_usage_and_analytics_async();
            }
            SettingsAction::RefreshCustomizations(force) => {
                self.refresh_customizations_async(force);
            }
            SettingsAction::TogglePlugin {
                name,
                source,
                enabled,
            } => {
                let agy_path = self.state.settings.agy_path.clone();
                let bg_tx = self.bg_tx.clone();
                let ctx = self.egui_ctx.clone();
                self.rt.spawn(async move {
                    let _ = toggle_agy_plugin(agy_path.as_deref(), &name, enabled, Some(&source))
                        .await;
                    let name_c = name.clone();
                    if let Ok(snap) = tokio::task::spawn_blocking(move || {
                        let dirs = discover_gemini_dirs();
                        let _ = set_plugin_enabled_in_config(&dirs, &name_c, enabled);
                        scan_customizations(&dirs, true)
                    })
                    .await
                    {
                        let _ = bg_tx.send(BgResult::Customizations(snap));
                        ctx.request_repaint();
                    }
                });
            }
            SettingsAction::DeleteSkill(dir_name) => {
                let bg_tx = self.bg_tx.clone();
                let ctx = self.egui_ctx.clone();
                self.rt.spawn(async move {
                    if let Ok(snap) = tokio::task::spawn_blocking(move || {
                        let dirs = discover_gemini_dirs();
                        let _ = delete_installed_skill(&dirs, &dir_name);
                        scan_customizations(&dirs, true)
                    })
                    .await
                    {
                        let _ = bg_tx.send(BgResult::Customizations(snap));
                        ctx.request_repaint();
                    }
                });
            }
            SettingsAction::StartAgyLogin => {
                self.state.auth_busy = true;
                self.state.auth_error = None;
                let login = self.login.clone();
                let agy_path = self.state.settings.agy_path.clone();
                let bg_tx = self.bg_tx.clone();
                let ctx = self.egui_ctx.clone();
                self.rt.spawn(async move {
                    let res = login.start_no_browser(agy_path.as_deref()).await;
                    let _ = bg_tx.send(BgResult::AuthLoginStarted(res));
                    ctx.request_repaint();
                });
            }
            SettingsAction::CompleteAgyLogin(code) => {
                self.state.auth_busy = true;
                self.state.auth_error = None;
                let login = self.login.clone();
                let storage = self.storage.clone();
                let agy_path = self.state.settings.agy_path.clone();
                let bg_tx = self.bg_tx.clone();
                let ctx = self.egui_ctx.clone();
                self.rt.spawn(async move {
                    let mut res = login.complete_no_browser(agy_path.as_deref(), &code).await;
                    if let Ok(ref health) = res {
                        if health.authenticated {
                            res = Ok(check_agy_health_with_cache(
                                agy_path.as_deref(),
                                Some(storage.root_dir()),
                            )
                            .await);
                        }
                    }
                    let _ = bg_tx.send(BgResult::AuthLoginCompleted(res));
                    ctx.request_repaint();
                });
            }
            SettingsAction::CancelAgyLogin => {
                let login = self.login.clone();
                self.rt.spawn(async move {
                    login.cancel().await;
                });
                self.state.auth_login_url = None;
                self.state.auth_code_draft.clear();
                self.state.auth_busy = false;
                self.state.auth_error = None;
            }
            SettingsAction::LogoutAgy => {
                let storage = self.storage.clone();
                let agy_path = self.state.settings.agy_path.clone();
                let bg_tx = self.bg_tx.clone();
                let ctx = self.egui_ctx.clone();
                self.rt.spawn(async move {
                    let _ = std::fs::remove_file(storage.root_dir().join("google_profile_cache.json"));
                    let res = logout_agy(agy_path.as_deref()).await;
                    let _ = bg_tx.send(BgResult::LogoutCompleted(res));
                    ctx.request_repaint();
                });
            }
            SettingsAction::RemoteControl(cmd) => {
                self.state.remote_error = None;
                let agy_path = self.state.settings.agy_path.clone();
                let bg_tx = self.bg_tx.clone();
                let ctx = self.egui_ctx.clone();
                self.rt.spawn(async move {
                    let res = manage_remote_control(agy_path.as_deref(), &cmd).await;
                    let _ = bg_tx.send(BgResult::RemoteStatus(res));
                    ctx.request_repaint();
                });
            }
            SettingsAction::SetRemoteDeviceName(name) => {
                self.state.remote_error = None;
                let agy_path = self.state.settings.agy_path.clone();
                let bg_tx = self.bg_tx.clone();
                let ctx = self.egui_ctx.clone();
                self.rt.spawn(async move {
                    let res = set_remote_device_name(agy_path.as_deref(), &name).await;
                    let _ = bg_tx.send(BgResult::RemoteStatus(res));
                    ctx.request_repaint();
                });
            }
            SettingsAction::ClearLocalCaches => {
                match self.storage.clear_ui_caches() {
                    Ok(()) => {
                        self.state.status_banner = Some("Local UI caches cleared.".to_string());
                    }
                    Err(e) => {
                        self.state.status_banner = Some(e);
                    }
                }
            }
            SettingsAction::Close => {
                self.state.settings_open = false;
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let mut toggle_sidebar = false;
        let mut toggle_right = false;
        let mut new_conv = false;
        let mut open_settings = false;
        let mut stop_gen = false;
        let mut focus_search = false;
        let mut focus_composer = false;
        let mut nav_delta: i32 = 0;
        let mut escape = false;

        ctx.input(|i| {
            let cmd = i.modifiers.command;
            let shift = i.modifiers.shift;
            let alt = i.modifiers.alt;

            if i.key_pressed(Key::Escape) {
                escape = true;
            }
            if cmd && shift && i.key_pressed(Key::B) {
                toggle_right = true;
            } else if cmd && !shift && i.key_pressed(Key::B) {
                toggle_sidebar = true;
            }
            if cmd && i.key_pressed(Key::N) {
                new_conv = true;
            }
            if cmd && i.key_pressed(Key::Comma) {
                open_settings = true;
            }
            if cmd && i.key_pressed(Key::D) {
                stop_gen = true;
            }
            if cmd && i.key_pressed(Key::K) {
                focus_search = true;
            }
            if cmd && i.key_pressed(Key::L) {
                focus_composer = true;
            }
            if alt && !cmd && i.key_pressed(Key::ArrowUp) {
                nav_delta = -1;
            } else if alt && !cmd && i.key_pressed(Key::ArrowDown) {
                nav_delta = 1;
            }
        });

        if escape {
            self.state.settings_open = false;
            self.state.renaming_conv_id = None;
        }
        if toggle_sidebar {
            self.state.sidebar_open = !self.state.sidebar_open;
        }
        if toggle_right {
            self.state.right_panel_open = !self.state.right_panel_open;
            if self.state.right_panel_open {
                self.refresh_active_right_tab();
            }
        }
        if new_conv {
            self.create_conversation_for_project(self.state.active_project_id.clone());
            self.focus_composer_next = true;
        }
        if open_settings {
            self.state.settings_open = !self.state.settings_open;
        }
        if stop_gen {
            if let Some(cid) = self.state.active_conv_id.clone() {
                if self.state.is_conv_busy(&cid) {
                    let sessions = self.sessions.clone();
                    self.rt.spawn(async move {
                        let _ = sessions.stop_active(&cid).await;
                    });
                }
            }
        }
        if focus_search {
            self.state.sidebar_open = true;
            self.focus_search_next = true;
        }
        if focus_composer {
            self.focus_composer_next = true;
        }
        if nav_delta != 0 && self.state.conversations.len() > 1 {
            let len = self.state.conversations.len() as i32;
            let idx = self
                .state
                .conversations
                .iter()
                .position(|c| Some(c.local_id.as_str()) == self.state.active_conv_id.as_deref())
                .map(|v| v as i32)
                .unwrap_or(0);
            let next = ((idx + nav_delta + len) % len) as usize;
            let next_id = self.state.conversations[next].local_id.clone();
            self.select_conversation(next_id);
        }
    }

    fn drain_channels(&mut self) {
        while let Ok(ev) = self.stream_rx.try_recv() {
            let finished_success = matches!(
                &ev,
                FrontendStreamEvent::TurnFinished { status, .. } if status == "SUCCESS"
            );
            let is_finished_active = matches!(
                &ev,
                FrontendStreamEvent::TurnFinished { local_id, .. }
                    if self.state.active_conv_id.as_deref() == Some(local_id.as_str())
            );
            if let Some((cid, next_prompt)) = self.state.apply_stream_event(ev) {
                self.dispatch_prompt(cid, next_prompt, None);
            }
            if finished_success {
                play_native_chime(self.state.settings.sound_enabled);
            }
            if is_finished_active && self.state.right_panel_open {
                self.refresh_active_right_tab();
            }
        }

        while let Ok(msg) = self.bg_rx.try_recv() {
            match msg {
                BgResult::Synced {
                    projects,
                    conversations,
                } => {
                    self.state.projects = projects;
                    self.state.conversations = conversations;
                    self.state.sort_all_latest_first();
                }
                BgResult::Health(health) => {
                    self.state.agy_health = health;
                }
                BgResult::Models(models) => {
                    self.state.models = models;
                }
                BgResult::UsageSnapshot(res) => {
                    if let Ok(snap) = res {
                        self.state.usage_snapshot = Some(snap);
                    }
                }
                BgResult::TokenAnalytics(analytics) => {
                    self.state.analytics_loading = false;
                    self.state.token_analytics = Some(analytics);
                }
                BgResult::Customizations(cust) => {
                    self.state.customizations = Some(cust);
                }
                BgResult::RemoteStatus(res) => match res {
                    Ok(st) => {
                        if let Some(name) = &st.instance_name {
                            if self.state.remote_device_name_draft.is_empty() {
                                self.state.remote_device_name_draft = name.clone();
                            }
                        }
                        self.state.remote_status = Some(st);
                        self.state.remote_error = None;
                    }
                    Err(e) => {
                        self.state.remote_error = Some(e);
                    }
                },
                BgResult::AuthLoginStarted(res) => {
                    self.state.auth_busy = false;
                    match res {
                        Ok(url) => {
                            self.state.auth_login_url = Some(url);
                            self.state.auth_error = None;
                        }
                        Err(e) => {
                            self.state.auth_error = Some(e);
                        }
                    }
                }
                BgResult::AuthLoginCompleted(res) => {
                    self.state.auth_busy = false;
                    match res {
                        Ok(health) => {
                            self.state.agy_health = health;
                            self.state.auth_login_url = None;
                            self.state.auth_code_draft.clear();
                            self.state.auth_error = None;
                        }
                        Err(e) => {
                            self.state.auth_error = Some(e);
                        }
                    }
                }
                BgResult::LogoutCompleted(res) => match res {
                    Ok(health) => {
                        self.state.agy_health = health;
                    }
                    Err(e) => {
                        self.state.auth_error = Some(e);
                    }
                },
                BgResult::TranscriptLoaded {
                    local_id,
                    transcript,
                } => {
                    self.state.insert_transcript(local_id, transcript);
                }
                BgResult::GitDiffLoaded { diff } => {
                    self.state.git_diff = Some(diff);
                }
                BgResult::WorkspaceFilesLoaded { files } => {
                    self.state.workspace_files = files;
                }
                BgResult::FilePreviewLoaded(res) => match res {
                    Ok(content) => {
                        self.state.selected_file_preview = Some(content);
                        self.state.file_preview_error = None;
                    }
                    Err(e) => {
                        self.state.selected_file_preview = None;
                        self.state.file_preview_error = Some(e);
                    }
                },
                BgResult::ArtifactPreviewLoaded(res) => match res {
                    Ok(content) => {
                        self.state.selected_artifact_preview = Some(content);
                        self.state.artifact_preview_error = None;
                    }
                    Err(e) => {
                        self.state.selected_artifact_preview = None;
                        self.state.artifact_preview_error = Some(e);
                    }
                },
                BgResult::OverviewLoaded { local_id, overview } => {
                    self.state.overview_by_conv.insert(local_id, overview);
                }
                BgResult::SendTurnResult {
                    local_id,
                    temp_turn_id,
                    result,
                } => match result {
                    Ok(real_turn_id) => {
                        if let Some(t) = self.state.transcripts.get_mut(&local_id) {
                            if let Some(turn) =
                                t.turns.iter_mut().find(|x| x.turn_id == temp_turn_id)
                            {
                                turn.turn_id = real_turn_id;
                            }
                        }
                    }
                    Err(err) => {
                        self.state.in_flight_by_conv.insert(local_id.clone(), false);
                        if let Some(t) = self.state.transcripts.get_mut(&local_id) {
                            t.turns.retain(|x| x.turn_id != temp_turn_id);
                        }
                        self.state.last_error_by_conv.insert(local_id, err);
                    }
                },
                BgResult::PickedProjectFolder(Some(path)) => match self.storage.add_project(&path) {
                    Ok(proj) => {
                        if !self.state.projects.iter().any(|p| p.id == proj.id) {
                            self.state.projects.push(proj.clone());
                        }
                        self.state.sort_all_latest_first();
                        self.create_conversation_for_project(Some(proj.id));
                    }
                    Err(e) => {
                        self.state.status_banner = Some(e);
                    }
                },
                BgResult::PickedProjectFolder(None) => {}
                BgResult::StatusNotice(msg) => {
                    self.state.status_banner = Some(msg);
                }
            }
        }
    }

    fn update_active_config(&mut self, model: String, effort: String, mode: ExecutionMode) {
        if let Some(cid) = self.state.active_conv_id.clone() {
            if let Ok(Some(mut meta)) = self.storage.get_conversation(&cid) {
                meta.model = model.clone();
                meta.effort = effort.clone();
                meta.mode = mode;
                if let Ok(updated) = self.storage.update_conversation(meta) {
                    if let Some(slot) = self
                        .state
                        .conversations
                        .iter_mut()
                        .find(|c| c.local_id == cid)
                    {
                        *slot = updated;
                    }
                }
            }
        } else {
            self.state.settings.default_model = model;
            self.state.settings.default_effort = effort;
            self.state.settings.default_mode = mode;
            let _ = self.storage.save_settings(&self.state.settings);
        }
    }
}

impl eframe::App for RustGravityNativeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_channels();
        self.handle_shortcuts(ctx);
        let p = self.state.palette;

        // Top Antigravity-styled header bar
        egui::TopBottomPanel::top("rg_top_bar")
            .frame(
                egui::Frame::none()
                    .fill(p.bg_topbar)
                    .stroke(egui::Stroke::new(1.0, p.border_subtle))
                    .inner_margin(egui::Margin::symmetric(12.0, 7.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("◆ RustGravity")
                            .strong()
                            .color(p.text_primary),
                    );
                    ui.add_space(6.0);
                    if ui.button("+ Workspace").clicked() {
                        let bg_tx = self.bg_tx.clone();
                        let repaint = ctx.clone();
                        std::thread::spawn(move || {
                            let picked = rfd::FileDialog::new()
                                .pick_folder()
                                .map(|path| path.to_string_lossy().to_string());
                            let _ = bg_tx.send(BgResult::PickedProjectFolder(picked));
                            repaint.request_repaint();
                        });
                    }
                    if ui
                        .selectable_label(self.state.sidebar_open, "Sidebar")
                        .clicked()
                    {
                        self.state.sidebar_open = !self.state.sidebar_open;
                    }
                    if ui
                        .selectable_label(self.state.right_panel_open, "Panel")
                        .clicked()
                    {
                        self.state.right_panel_open = !self.state.right_panel_open;
                        if self.state.right_panel_open {
                            self.refresh_active_right_tab();
                        }
                    }
                    if ui.button("Settings").clicked() {
                        self.state.settings_open = !self.state.settings_open;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !self.state.agy_health.found {
                            status_pill(ui, "agy missing", p.accent_red);
                        } else if !self.state.agy_health.authenticated {
                            status_pill(ui, "Sign in required", p.accent_amber);
                        } else {
                            let ver = self.state.agy_health.version.as_deref().unwrap_or("ready");
                            status_pill(ui, &format!("agy {ver}"), p.accent_green);
                        }

                        let remote_on = self
                            .state
                            .remote_status
                            .as_ref()
                            .map(|r| r.running)
                            .unwrap_or(false);
                        if ui
                            .selectable_label(
                                remote_on,
                                if remote_on { "Remote ON" } else { "Remote OFF" },
                            )
                            .clicked()
                        {
                            self.state.settings_open = true;
                            self.state.settings_tab = SettingsTab::Account;
                        }
                    });
                });
            });

        // Left Sidebar (Antigravity dark rail, latest-to-oldest, zero scroll reset)
        let mut selected_conv: Option<String> = None;
        let mut new_conv_for_proj: Option<Option<String>> = None;
        let mut toggle_pin_conv: Option<String> = None;
        let mut start_rename_conv: Option<(String, String)> = None;
        let mut delete_conv: Option<String> = None;

        if self.state.sidebar_open {
            egui::SidePanel::left("rg_sidebar")
                .resizable(true)
                .default_width(264.0)
                .width_range(190.0..=460.0)
                .frame(
                    egui::Frame::none()
                        .fill(p.bg_sidebar)
                        .stroke(egui::Stroke::new(1.0, p.border_subtle))
                        .inner_margin(egui::Margin::same(10.0)),
                )
                .show(ctx, |ui| {
                    ui.set_clip_rect(ui.max_rect());
                    let new_btn = egui::Button::new(
                        RichText::new("+  New Conversation")
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(p.accent_blue)
                    .rounding(egui::Rounding::same(9.0));
                    if ui
                        .add_sized([ui.available_width(), 32.0], new_btn)
                        .clicked()
                    {
                        new_conv_for_proj = Some(self.state.active_project_id.clone());
                    }
                    ui.add_space(6.0);
                    let search_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.state.sidebar_search)
                            .hint_text("Filter conversations... (Ctrl+K)")
                            .desired_width(f32::INFINITY),
                    );
                    if self.focus_search_next {
                        search_resp.request_focus();
                        self.focus_search_next = false;
                    }
                    ui.add_space(6.0);
                    ui.separator();

                    let q = self.state.sidebar_search.trim().to_ascii_lowercase();
                    let active_id = self.state.active_conv_id.clone();

                    ScrollArea::vertical()
                        .id_salt("rg_sidebar_scroll")
                        .show(ui, |ui| {
                            // Pinned section
                            let pinned: Vec<_> = self
                                .state
                                .conversations
                                .iter()
                                .filter(|c| {
                                    c.pinned
                                        && (q.is_empty()
                                            || c.title.to_ascii_lowercase().contains(&q))
                                })
                                .cloned()
                                .collect();
                            if !pinned.is_empty() {
                                ui.label(RichText::new("PINNED").small().color(p.text_muted));
                                ui.add_space(2.0);
                                for conv in pinned {
                                    render_conv_row(
                                        ui,
                                        p,
                                        &conv,
                                        active_id.as_deref(),
                                        &mut selected_conv,
                                        &mut toggle_pin_conv,
                                        &mut start_rename_conv,
                                        &mut delete_conv,
                                    );
                                }
                                ui.add_space(8.0);
                            }

                            // Projects section (sorted latest-to-oldest)
                            ui.label(RichText::new("PROJECTS").small().color(p.text_muted));
                            ui.add_space(2.0);
                            for proj in self.state.projects.clone() {
                                let proj_convs: Vec<_> = self
                                    .state
                                    .conversations
                                    .iter()
                                    .filter(|c| {
                                        c.project_id.as_deref() == Some(proj.id.as_str())
                                            && (q.is_empty()
                                                || c.title.to_ascii_lowercase().contains(&q)
                                                || proj.name.to_ascii_lowercase().contains(&q))
                                    })
                                    .cloned()
                                    .collect();
                                let is_collapsed =
                                    q.is_empty() && self.state.collapsed_projects.contains(&proj.id);

                                ui.horizontal(|ui| {
                                    let arrow = if is_collapsed { "▸" } else { "▾" };
                                    if ui.small_button(arrow).clicked() {
                                        if is_collapsed {
                                            self.state.collapsed_projects.remove(&proj.id);
                                        } else {
                                            self.state.collapsed_projects.insert(proj.id.clone());
                                        }
                                    }
                                    let is_active_proj = self.state.active_project_id.as_deref()
                                        == Some(proj.id.as_str());
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .small_button("+")
                                                .on_hover_text("New chat in project")
                                                .clicked()
                                            {
                                                new_conv_for_proj = Some(Some(proj.id.clone()));
                                            }
                                            ui.with_layout(
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    let label = egui::Label::new(
                                                        RichText::new(&proj.name).strong().color(
                                                            if is_active_proj {
                                                                p.accent_blue
                                                            } else {
                                                                p.text_primary
                                                            },
                                                        ),
                                                    )
                                                    .truncate()
                                                    .sense(egui::Sense::click());
                                                    if ui.add(label).clicked() {
                                                        if let Some(first) = proj_convs.first() {
                                                            selected_conv =
                                                                Some(first.local_id.clone());
                                                        } else {
                                                            new_conv_for_proj =
                                                                Some(Some(proj.id.clone()));
                                                        }
                                                    }
                                                },
                                            );
                                        },
                                    );
                                });

                                if !is_collapsed {
                                    ui.indent(format!("proj_indent_{}", proj.id), |ui| {
                                        for conv in proj_convs {
                                            render_conv_row(
                                                ui,
                                                p,
                                                &conv,
                                                active_id.as_deref(),
                                                &mut selected_conv,
                                                &mut toggle_pin_conv,
                                                &mut start_rename_conv,
                                                &mut delete_conv,
                                            );
                                        }
                                    });
                                }
                                ui.add_space(4.0);
                            }

                            // Ungrouped conversations
                            let ungrouped: Vec<_> = self
                                .state
                                .conversations
                                .iter()
                                .filter(|c| {
                                    c.project_id.is_none()
                                        && (q.is_empty()
                                            || c.title.to_ascii_lowercase().contains(&q))
                                })
                                .cloned()
                                .collect();
                            if !ungrouped.is_empty() {
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new("NOT IN PROJECT").small().color(p.text_muted),
                                );
                                ui.add_space(2.0);
                                for conv in ungrouped {
                                    render_conv_row(
                                        ui,
                                        p,
                                        &conv,
                                        active_id.as_deref(),
                                        &mut selected_conv,
                                        &mut toggle_pin_conv,
                                        &mut start_rename_conv,
                                        &mut delete_conv,
                                    );
                                }
                            }
                        });
                });
        }

        if let Some(cid) = selected_conv {
            self.select_conversation(cid);
        }
        if let Some(pid) = new_conv_for_proj {
            self.create_conversation_for_project(pid);
        }
        if let Some(cid) = toggle_pin_conv {
            if let Ok(Some(mut meta)) = self.storage.get_conversation(&cid) {
                meta.pinned = !meta.pinned;
                if let Ok(updated) = self.storage.update_conversation(meta) {
                    if let Some(slot) = self
                        .state
                        .conversations
                        .iter_mut()
                        .find(|c| c.local_id == cid)
                    {
                        *slot = updated;
                    }
                }
            }
        }
        if let Some((cid, title)) = start_rename_conv {
            self.state.renaming_conv_id = Some(cid);
            self.state.rename_draft = title;
        }
        if let Some(cid) = delete_conv {
            let sessions = self.sessions.clone();
            let cid_clone = cid.clone();
            self.rt.spawn(async move {
                let _ = sessions.stop_active(&cid_clone).await;
            });
            let _ = self.storage.delete_conversation(&cid);
            self.state.conversations.retain(|c| c.local_id != cid);
            self.state.transcripts.remove(&cid);
            if self.state.active_conv_id.as_deref() == Some(cid.as_str()) {
                let next_id = self.state.conversations.first().map(|c| c.local_id.clone());
                if let Some(nid) = next_id {
                    self.select_conversation(nid);
                } else {
                    self.state.active_conv_id = None;
                }
            }
        }

        // Inline Rename Dialog
        if let Some(renaming_id) = self.state.renaming_conv_id.clone() {
            let mut open = true;
            let mut commit_rename = false;
            egui::Window::new("Rename Conversation")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.state.rename_draft)
                            .desired_width(300.0),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        commit_rename = true;
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Save").clicked() {
                            commit_rename = true;
                        }
                        if ui.button("Cancel").clicked() {
                            self.state.renaming_conv_id = None;
                        }
                    });
                });
            if commit_rename {
                let next_title = self.state.rename_draft.trim().to_string();
                if !next_title.is_empty() {
                    if let Ok(Some(mut meta)) = self.storage.get_conversation(&renaming_id) {
                        meta.title = next_title;
                        if let Ok(updated) = self.storage.update_conversation(meta) {
                            if let Some(slot) = self
                                .state
                                .conversations
                                .iter_mut()
                                .find(|c| c.local_id == renaming_id)
                            {
                                *slot = updated;
                            }
                        }
                    }
                }
                self.state.renaming_conv_id = None;
            } else if !open {
                self.state.renaming_conv_id = None;
            }
        }

        // Right Panel (#3: Review Diff, Workspace Files + Preview, Tasks, Artifacts)
        if let Some(rp_action) = render_right_panel(ctx, &mut self.state, &mut self.md_cache) {
            match rp_action {
                RightPanelAction::SwitchTab(tab) => {
                    self.state.right_panel_tab = tab;
                    self.refresh_active_right_tab();
                }
                RightPanelAction::RefreshGitDiff(filter) => {
                    self.load_git_diff_async(filter);
                }
                RightPanelAction::PreviewWorkspaceFile(rel_path) => {
                    self.load_file_preview_async(rel_path);
                }
                RightPanelAction::PreviewArtifact(filename) => {
                    self.load_artifact_preview_async(filename);
                }
                RightPanelAction::MentionFileInComposer(rel_path) => {
                    if !self.state.draft_text.is_empty() && !self.state.draft_text.ends_with(' ') {
                        self.state.draft_text.push(' ');
                    }
                    self.state.draft_text.push('@');
                    self.state.draft_text.push_str(&rel_path);
                    self.state.draft_text.push(' ');
                    self.focus_composer_next = true;
                }
                RightPanelAction::Close => {
                    self.state.right_panel_open = false;
                }
            }
        }

        // Floating Pill Bottom Composer Panel
        let (cur_model, cur_effort, cur_mode) = self.state.active_model_effort_mode();
        let mut next_config: Option<(String, String, ExecutionMode)> = None;
        let mut trigger_send_or_stop = false;
        let mut remove_queued_idx: Option<(String, usize)> = None;
        let mut composer_pill_rect: Option<egui::Rect> = None;

        egui::TopBottomPanel::bottom("rg_composer_panel")
            .resizable(true)
            .default_height(152.0)
            .min_height(118.0)
            .frame(
                egui::Frame::none()
                    .fill(p.bg_canvas)
                    .inner_margin(egui::Margin::symmetric(16.0, 10.0)),
            )
            .show(ctx, |ui| {
                let avail = ui.available_width();
                let col_w = avail.min(840.0);
                let side_pad = ((avail - col_w) * 0.5).max(0.0);

                egui::Frame::none()
                    .inner_margin(egui::Margin {
                        left: side_pad,
                        right: side_pad,
                        top: 0.0,
                        bottom: 0.0,
                    })
                    .show(ui, |ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);

                        // Queued prompts bar
                        if let Some(cid) = self.state.active_conv_id.clone() {
                            if let Some(queue) = self.state.queued_prompts_by_conv.get(&cid) {
                                if !queue.is_empty() {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new("Queued:").small().color(p.text_muted),
                                        );
                                        for (idx, qtext) in queue.iter().enumerate() {
                                            let short: String = qtext.chars().take(32).collect();
                                            if ui.small_button(format!("{short}  ✕")).clicked() {
                                                remove_queued_idx = Some((cid.clone(), idx));
                                            }
                                        }
                                    });
                                    ui.add_space(4.0);
                                }
                            }
                        }

                        // Elevated pill composer box (fixed ID so focus/cursor NEVER drops!)
                        let pill_resp = composer_pill_frame(p).show(ui, |ui| {
                            // Compact Markdown text formatting toolbar
                            ui.horizontal(|ui| {
                                let fmt_actions: &[(&str, &str, &str)] = &[
                                    ("B", "Bold", "**bold**"),
                                    ("I", "Italic", "*italic*"),
                                    ("</>", "Inline code", "`code`"),
                                    ("```", "Code block", "\n```\n\n```\n"),
                                    (">", "Blockquote", "\n> "),
                                    ("•", "Bullet list", "\n- "),
                                ];
                                for (label, tip, snippet) in fmt_actions {
                                    if ui.small_button(*label).on_hover_text(*tip).clicked() {
                                        self.state.draft_text.push_str(snippet);
                                        self.focus_composer_next = true;
                                    }
                                }
                            });
                            ui.add_space(4.0);

                            let resp = ui.add(
                                egui::TextEdit::multiline(&mut self.state.draft_text)
                                    .id(egui::Id::new("rg_composer_input"))
                                    .hint_text(
                                        "Ask anything...  (/ for commands, @ for files, Enter to send)",
                                    )
                                    .frame(false)
                                    .desired_rows(2)
                                    .desired_width(f32::INFINITY),
                            );
                            if self.focus_composer_next {
                                resp.request_focus();
                                self.focus_composer_next = false;
                            }
                            if resp.has_focus() {
                                let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
                                let shift = ui.input(|i| i.modifiers.shift);
                                let cmd = ui.input(|i| i.modifiers.command);
                                let should_send = match self.state.settings.send_key {
                                    SendKey::Enter => enter_pressed && !shift,
                                    SendKey::CtrlEnter => enter_pressed && cmd,
                                };
                                if should_send {
                                    if self.state.draft_text.ends_with('\n') {
                                        self.state.draft_text.pop();
                                    }
                                    trigger_send_or_stop = true;
                                }
                            }

                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                // Cascading Model Family -> Hover Effort submenu (matching RustGravity)
                                if let Some((picked_model, picked_effort)) =
                                    render_cascading_model_picker(
                                        ui,
                                        p,
                                        &self.state.models,
                                        &cur_model,
                                        &cur_effort,
                                    )
                                {
                                    next_config = Some((picked_model, picked_effort, cur_mode));
                                }

                                egui::ComboBox::from_id_salt("composer_mode_combo")
                                    .selected_text(format!("{:?}", cur_mode))
                                    .width(120.0)
                                    .show_ui(ui, |ui| {
                                        for mode_opt in [
                                            ExecutionMode::RequestReview,
                                            ExecutionMode::AcceptEdits,
                                            ExecutionMode::Plan,
                                            ExecutionMode::Turbo,
                                        ] {
                                            if ui
                                                .selectable_label(
                                                    mode_opt == cur_mode,
                                                    format!("{:?}", mode_opt),
                                                )
                                                .clicked()
                                            {
                                                next_config = Some((
                                                    cur_model.clone(),
                                                    cur_effort.clone(),
                                                    mode_opt,
                                                ));
                                            }
                                        }
                                    });

                                let is_busy = self
                                    .state
                                    .active_conv_id
                                    .as_deref()
                                    .map(|id| self.state.is_conv_busy(id))
                                    .unwrap_or(false);

                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let (btn_label, btn_fill) =
                                            if is_busy && self.state.draft_text.trim().is_empty() {
                                                ("Stop", p.accent_red)
                                            } else if is_busy {
                                                ("Queue", p.accent_amber)
                                            } else {
                                                ("Send  ↵", p.accent_blue)
                                            };
                                        let btn = egui::Button::new(
                                            RichText::new(btn_label)
                                                .strong()
                                                .color(Color32::WHITE),
                                        )
                                        .fill(btn_fill)
                                        .rounding(egui::Rounding::same(8.0));
                                        if ui.add(btn).clicked() {
                                            trigger_send_or_stop = true;
                                        }
                                    },
                                );
                            });
                        });
                        composer_pill_rect = Some(pill_resp.response.rect);
                    });
            });

        // Floating Slash (/) and File Mention (@) Popover (rendered in separate Area so TextEdit NEVER loses focus!)
        if let Some(pill_rect) = composer_pill_rect {
            let draft_trim = self.state.draft_text.trim_start().to_string();
            if draft_trim.starts_with('/') && !draft_trim.contains(' ') {
                let matches: Vec<_> = SLASH_COMMANDS
                    .iter()
                    .filter(|(cmd, _)| cmd.starts_with(draft_trim.as_str()))
                    .collect();
                if !matches.is_empty() {
                    egui::Area::new(egui::Id::new("rg_composer_popover"))
                        .order(egui::Order::Foreground)
                        .fixed_pos(egui::pos2(pill_rect.left(), (pill_rect.top() - 8.0).max(40.0)))
                        .pivot(egui::Align2::LEFT_BOTTOM)
                        .show(ctx, |ui| {
                            card_frame(p).show(ui, |ui| {
                                ui.set_max_width(pill_rect.width());
                                ui.vertical(|ui| {
                                    for (cmd, desc) in matches {
                                        if ui
                                            .button(format!("{cmd}  —  {desc}"))
                                            .clicked()
                                        {
                                            self.state.draft_text = (*cmd).to_string();
                                            trigger_send_or_stop = true;
                                            self.focus_composer_next = true;
                                        }
                                    }
                                });
                            });
                        });
                }
            } else if let Some(at_pos) = self.state.draft_text.rfind('@') {
                let tail = self.state.draft_text[at_pos + 1..].to_string();
                if !tail.contains(' ') && !self.state.workspace_files.is_empty() {
                    let needle = tail.to_ascii_lowercase();
                    let picks: Vec<String> = self
                        .state
                        .workspace_files
                        .iter()
                        .filter(|f| {
                            needle.is_empty() || f.to_ascii_lowercase().contains(&needle)
                        })
                        .take(8)
                        .cloned()
                        .collect();
                    if !picks.is_empty() {
                        egui::Area::new(egui::Id::new("rg_composer_popover"))
                            .order(egui::Order::Foreground)
                            .fixed_pos(egui::pos2(
                                pill_rect.left(),
                                (pill_rect.top() - 8.0).max(40.0),
                            ))
                            .pivot(egui::Align2::LEFT_BOTTOM)
                            .show(ctx, |ui| {
                                card_frame(p).show(ui, |ui| {
                                    ui.set_max_width(pill_rect.width());
                                    ui.vertical(|ui| {
                                        for file in picks {
                                            if ui.small_button(format!("@{file}")).clicked() {
                                                self.state.draft_text.truncate(at_pos);
                                                self.state.draft_text.push('@');
                                                self.state.draft_text.push_str(&file);
                                                self.state.draft_text.push(' ');
                                                self.focus_composer_next = true;
                                            }
                                        }
                                    });
                                });
                            });
                    }
                }
            }
        }

        if let Some((cid, idx)) = remove_queued_idx {
            if let Some(q) = self.state.queued_prompts_by_conv.get_mut(&cid) {
                q.remove(idx);
            }
        }
        if let Some((m, e, mode)) = next_config {
            self.update_active_config(m, e, mode);
        }
        if trigger_send_or_stop {
            self.handle_send_or_stop();
        }

        // Center Chat Viewport (#1: Antigravity-styled centered stream + rich Markdown + syntax highlight)
        let mut retry_mode: Option<(String, ExecutionMode)> = None;
        let mut dismiss_denial_turn: Option<String> = None;
        let mut open_auth_settings = false;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(p.bg_canvas)
                    .inner_margin(egui::Margin::symmetric(16.0, 10.0)),
            )
            .show(ctx, |ui| {
                if let Some(banner) = &self.state.status_banner {
                    ui.label(RichText::new(banner).color(p.accent_amber));
                    ui.separator();
                }

                // Breadcrumb header
                let active_conv = self.state.active_conversation().cloned();
                let proj_name = self
                    .state
                    .effective_project_id()
                    .and_then(|pid| self.state.projects.iter().find(|pr| pr.id == pid))
                    .map(|pr| pr.name.as_str())
                    .unwrap_or("Workspace");
                let title = active_conv
                    .as_ref()
                    .map(|c| c.title.as_str())
                    .unwrap_or("New Conversation");

                ui.horizontal(|ui| {
                    ui.label(RichText::new(proj_name).color(p.text_muted));
                    ui.label(RichText::new("/").color(p.text_muted));
                    ui.label(RichText::new(title).strong().size(14.5));
                    if let Some(cid) = self.state.active_conv_id.as_deref() {
                        if self.state.is_conv_busy(cid) {
                            ui.spinner();
                            status_pill(ui, "Generating", p.accent_blue);
                        }
                    }
                });
                ui.add_space(4.0);
                ui.separator();

                // Auth banner if agy is not signed in
                if self.state.agy_health.found && !self.state.agy_health.authenticated {
                    ui.add_space(6.0);
                    card_frame(p).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Google Sign-In required to send messages via agy CLI.")
                                    .color(p.accent_amber),
                            );
                            if ui.button("Sign In in Settings").clicked() {
                                open_auth_settings = true;
                            }
                        });
                    });
                }

                ScrollArea::vertical()
                    .id_salt("rg_chat_scroll")
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        let avail = ui.available_width();
                        let col_w = avail.min(840.0);
                        let side_pad = ((avail - col_w) * 0.5).max(0.0);

                        // Frame margin centering keeps vertical TextWrapMode::Wrap intact (never clips behind sidebar!)
                        egui::Frame::none()
                            .inner_margin(egui::Margin {
                                left: side_pad,
                                right: side_pad,
                                top: 0.0,
                                bottom: 0.0,
                            })
                            .show(ui, |ui| {
                                ui.set_width(col_w);
                                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);

                                let Some(cid) = self.state.active_conv_id.clone() else {
                                    ui.add_space(64.0);
                                    ui.vertical_centered(|ui| {
                                        ui.label(
                                            RichText::new("◆ RustGravity Native")
                                                .strong()
                                                .size(22.0),
                                        );
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(
                                                "Zero-WebView2 native Rust workspace powered by Google Antigravity CLI.",
                                            )
                                            .color(p.text_muted),
                                        );
                                    });
                                    return;
                                };

                                let turns = self
                                    .state
                                    .transcripts
                                    .get(&cid)
                                    .map(|t| t.turns.clone())
                                    .unwrap_or_default();

                                if turns.is_empty() {
                                    ui.add_space(64.0);
                                    ui.vertical_centered(|ui| {
                                        ui.label(
                                            RichText::new("◆ Ready when you are")
                                                .strong()
                                                .size(20.0),
                                        );
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(
                                                "Type a prompt below, use @ to mention workspace files, or / for commands.",
                                            )
                                            .color(p.text_muted),
                                        );
                                    });
                                } else {
                                    let last_idx = turns.len().saturating_sub(1);
                                    let verbose = self.state.settings.conversation_steps == "verbose";

                                    for (idx, turn) in turns.iter().enumerate() {
                                        ui.add_space(8.0);
                                        // User message bubble with explicit word wrap
                                        user_bubble_frame(p).show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&turn.user_text)
                                                        .color(p.text_primary),
                                                )
                                                .wrap(),
                                            );
                                        });
                                        ui.add_space(8.0);

                                        // Assistant steps (Thinking, Tool, Rich Markdown Response)
                                        for step in &turn.steps {
                                            match step.kind {
                                                StepKind::Thinking => {
                                                    card_frame(p).show(ui, |ui| {
                                                        ui.set_width(ui.available_width());
                                                        let dur = step
                                                            .duration_seconds
                                                            .map(|d| format!(" • {:.1}s", d))
                                                            .unwrap_or_default();
                                                        egui::CollapsingHeader::new(
                                                            RichText::new(format!("Thinking{dur}"))
                                                                .color(p.text_secondary),
                                                        )
                                                        .id_salt(format!(
                                                            "think_{}_{}",
                                                            turn.turn_id, step.step_index
                                                        ))
                                                        .default_open(
                                                            step.status == StepStatus::Active
                                                                || verbose,
                                                        )
                                                        .show(ui, |ui| {
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(&step.text)
                                                                        .color(p.text_muted),
                                                                )
                                                                .wrap(),
                                                            );
                                                        });
                                                    });
                                                    ui.add_space(6.0);
                                                }
                                                StepKind::Tool | StepKind::PermissionDenied => {
                                                    let tname =
                                                        step.tool_name.as_deref().unwrap_or("tool");
                                                    let st_color = match step.status {
                                                        StepStatus::Active => p.accent_blue,
                                                        StepStatus::Done => p.accent_green,
                                                        StepStatus::Error => p.accent_red,
                                                    };
                                                    card_frame(p).show(ui, |ui| {
                                                        ui.set_width(ui.available_width());
                                                        ui.horizontal(|ui| {
                                                            ui.label(
                                                                RichText::new(format!("Tool: {tname}"))
                                                                    .strong(),
                                                            );
                                                            status_pill(
                                                                ui,
                                                                &format!("{:?}", step.status),
                                                                st_color,
                                                            );
                                                        });
                                                        egui::CollapsingHeader::new("Details")
                                                            .id_salt(format!(
                                                                "tool_{}_{}",
                                                                turn.turn_id, step.step_index
                                                            ))
                                                            .default_open(
                                                                step.kind
                                                                    == StepKind::PermissionDenied
                                                                    || verbose,
                                                            )
                                                            .show(ui, |ui| {
                                                                if let Some(params) =
                                                                    &step.tool_params_json
                                                                {
                                                                    ui.add(
                                                                        egui::Label::new(
                                                                            RichText::new(params)
                                                                                .monospace()
                                                                                .size(11.5),
                                                                        )
                                                                        .wrap(),
                                                                    );
                                                                }
                                                                if let Some(o) = &step.tool_output {
                                                                    ui.separator();
                                                                    ui.add(
                                                                        egui::Label::new(
                                                                            RichText::new(o)
                                                                                .monospace()
                                                                                .size(11.5),
                                                                        )
                                                                        .wrap(),
                                                                    );
                                                                }
                                                                if let Some(e) = &step.error_message
                                                                {
                                                                    ui.add(
                                                                        egui::Label::new(
                                                                            RichText::new(e)
                                                                                .color(p.accent_red),
                                                                        )
                                                                        .wrap(),
                                                                    );
                                                                }
                                                            });
                                                    });
                                                    ui.add_space(6.0);
                                                }
                                                StepKind::AgentResponse => {
                                                    CommonMarkViewer::new()
                                                        .max_image_width(Some(720))
                                                        .show(ui, &mut self.md_cache, &step.text);
                                                    ui.add_space(6.0);
                                                }
                                                StepKind::UserInput => {}
                                            }
                                        }

                                        if idx == last_idx
                                            && self.state.is_conv_busy(&cid)
                                            && turn.steps.is_empty()
                                        {
                                            ui.horizontal(|ui| {
                                                ui.spinner();
                                                ui.label(
                                                    RichText::new("Starting turn...")
                                                        .color(p.text_muted),
                                                );
                                            });
                                        }

                                        // Permission approval card
                                        let has_denial = idx == last_idx
                                            && !self
                                                .state
                                                .dismissed_denial_turns
                                                .contains(&turn.turn_id)
                                            && (!turn.denied_actions.is_empty()
                                                || turn.steps.iter().any(|s| {
                                                    s.kind == StepKind::PermissionDenied
                                                }));
                                        if has_denial {
                                            card_frame(p).show(ui, |ui| {
                                                ui.horizontal_wrapped(|ui| {
                                                    status_pill(
                                                        ui,
                                                        "Permission required",
                                                        p.accent_amber,
                                                    );
                                                    if ui.button("Approve (Accept Edits)").clicked()
                                                    {
                                                        retry_mode = Some((
                                                            cid.clone(),
                                                            ExecutionMode::AcceptEdits,
                                                        ));
                                                        dismiss_denial_turn =
                                                            Some(turn.turn_id.clone());
                                                    }
                                                    if ui.button("Approve (Turbo)").clicked() {
                                                        retry_mode = Some((
                                                            cid.clone(),
                                                            ExecutionMode::Turbo,
                                                        ));
                                                        dismiss_denial_turn =
                                                            Some(turn.turn_id.clone());
                                                    }
                                                    if ui.button("Keep Denied").clicked() {
                                                        dismiss_denial_turn =
                                                            Some(turn.turn_id.clone());
                                                    }
                                                });
                                            });
                                            ui.add_space(4.0);
                                        }

                                        // Turn footer
                                        ui.horizontal(|ui| {
                                            let full_resp: String = turn
                                                .steps
                                                .iter()
                                                .filter(|s| s.kind == StepKind::AgentResponse)
                                                .map(|s| s.text.as_str())
                                                .collect::<Vec<_>>()
                                                .join("\n");
                                            if !full_resp.is_empty()
                                                && ui.small_button("Copy").clicked()
                                            {
                                                ui.ctx().copy_text(full_resp);
                                            }
                                            let tokens = turn
                                                .usage
                                                .as_ref()
                                                .map(|u| format!("  •  {} tokens", u.total_tokens))
                                                .unwrap_or_default();
                                            ui.label(
                                                RichText::new(format!(
                                                    "{}{}",
                                                    format_relative_age(turn.created_at_ms),
                                                    tokens
                                                ))
                                                .small()
                                                .color(p.text_muted),
                                            );
                                        });
                                        ui.add_space(6.0);
                                        ui.separator();
                                    }
                                }

                                if let Some(err) = self.state.last_error_by_conv.get(&cid) {
                                    ui.add_space(6.0);
                                    card_frame(p).show(ui, |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!("Session Error: {err}"))
                                                    .color(p.accent_red),
                                            )
                                            .wrap(),
                                        );
                                    });
                                }
                            });
                    });
            });

        if open_auth_settings {
            self.state.settings_open = true;
            self.state.settings_tab = SettingsTab::Account;
        }
        if let Some(tid) = dismiss_denial_turn {
            self.state.dismissed_denial_turns.insert(tid);
        }
        if let Some((cid, mode)) = retry_mode {
            self.dispatch_prompt(
                cid,
                "Please proceed with the previously blocked action.".to_string(),
                Some(mode),
            );
        }

        // Settings Modal (#4: General, Appearance, Models/Analytics, Customizations, Account/QR, Storage)
        if let Some(s_action) = render_settings_modal(ctx, &mut self.state) {
            self.handle_settings_action(s_action);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.rt.block_on(async {
            self.sessions.shutdown_all().await;
            self.sleep_inhibitor.shutdown().await;
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn render_conv_row(
    ui: &mut egui::Ui,
    p: crate::theme::Palette,
    conv: &rustgravity_core::models::ConversationMeta,
    active_id: Option<&str>,
    selected_conv: &mut Option<String>,
    toggle_pin_conv: &mut Option<String>,
    start_rename_conv: &mut Option<(String, String)>,
    delete_conv: &mut Option<String>,
) {
    let is_active = active_id == Some(conv.local_id.as_str());
    let bg = if is_active {
        p.accent_blue_subtle
    } else {
        Color32::TRANSPARENT
    };
    let frame_resp = egui::Frame::none()
        .fill(bg)
        .rounding(egui::Rounding::same(6.0))
        .inner_margin(egui::Margin::symmetric(6.0, 4.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let age = format_relative_age(conv.updated_at_ms);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !age.is_empty() {
                        ui.label(RichText::new(age).small().color(p.text_muted));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let rich = if is_active {
                            RichText::new(&conv.title).strong().color(p.text_primary)
                        } else {
                            RichText::new(&conv.title).color(p.text_secondary)
                        };
                        let resp = ui.add(
                            egui::Label::new(rich)
                                .truncate()
                                .sense(egui::Sense::click()),
                        );
                        if resp.clicked() {
                            *selected_conv = Some(conv.local_id.clone());
                        }
                        resp.context_menu(|ui| {
                            if ui
                                .button(if conv.pinned { "Unpin" } else { "Pin" })
                                .clicked()
                            {
                                *toggle_pin_conv = Some(conv.local_id.clone());
                                ui.close_menu();
                            }
                            if ui.button("Rename").clicked() {
                                *start_rename_conv =
                                    Some((conv.local_id.clone(), conv.title.clone()));
                                ui.close_menu();
                            }
                            if ui.button("Delete").clicked() {
                                *delete_conv = Some(conv.local_id.clone());
                                ui.close_menu();
                            }
                        });
                    });
                });
            });
        });
    if frame_resp.response.interact(egui::Sense::click()).clicked() {
        *selected_conv = Some(conv.local_id.clone());
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([860.0, 560.0])
            .with_title("RustGravity Native"),
        ..Default::default()
    };

    eframe::run_native(
        "RustGravity Native",
        options,
        Box::new(|cc| Ok(Box::new(RustGravityNativeApp::new(cc)))),
    )
}
