#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod attachments;
mod chat;
mod composer;
mod overview_panel;
mod right_panel;
mod settings_modal;
mod sidebar;
mod state;
mod theme;

use crate::attachments::{
    attach_dropped_image_file, detect_ctrl_v_rising_edge, is_image_path,
    try_paste_clipboard_images,
};

use crate::chat::{render_chat_area, ChatAction};
use crate::composer::{render_composer, ComposerAction};
use crate::overview_panel::{format_transcript_markdown, render_floating_overview, OverviewAction};
use crate::right_panel::{render_right_panel, RightPanelAction};
use crate::settings_modal::{render_settings_modal, SettingsAction};
use crate::sidebar::{render_sidebar, SidebarAction};
use crate::state::{
    BgResult, ComposerPopup, NativeAppState, RightPanelTab, SettingsTab, INITIAL_VISIBLE_TURNS,
};
use crate::theme::{apply_theme, install_system_fonts, play_native_chime, status_pill};
use egui::{Key, Margin, RichText, Stroke};
use egui_commonmark::CommonMarkCache;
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
    ExecutionMode, FrontendStreamEvent, QueueMode, Transcript, TurnRecord,
};
use rustgravity_core::session::SessionManager;
use rustgravity_core::storage::{now_ms, resolve_default_data_dir, Storage};
use rustgravity_core::workspace::{
    inspect_git_changes, list_workspace_files, read_workspace_file_preview,
};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::mpsc;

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
    prev_v_down: bool,
}

impl RustGravityNativeApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_stack_size(512 * 1024)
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
            prev_v_down: false,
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

    fn spawn_pick_project_folder(&self) {
        let bg_tx = self.bg_tx.clone();
        let repaint = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .pick_folder()
                .map(|path| path.to_string_lossy().to_string());
            let _ = bg_tx.send(BgResult::PickedProjectFolder(picked));
            repaint.request_repaint();
        });
    }

    fn spawn_pick_context_file(&self) {
        let start_dir = self.resolve_project_root(self.state.effective_project_id().as_deref());
        let bg_tx = self.bg_tx.clone();
        let repaint = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new();
            if let Some(dir) = start_dir.as_ref() {
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            let picked = dialog.pick_file().map(|p| {
                if let Some(root) = start_dir.as_ref() {
                    if let Ok(rel) = p.strip_prefix(root) {
                        return rel.to_string_lossy().replace('\\', "/");
                    }
                }
                p.to_string_lossy().replace('\\', "/")
            });
            let _ = bg_tx.send(BgResult::PickedContextFile(picked));
            repaint.request_repaint();
        });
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

            if let Ok(analytics) = tokio::task::spawn_blocking(|| {
                compute_local_token_analytics(&discover_gemini_dirs())
            })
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
            if let Ok(snap) = tokio::task::spawn_blocking(move || {
                scan_customizations(&discover_gemini_dirs(), force)
            })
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
        self.state.max_visible_turns = INITIAL_VISIBLE_TURNS;
        self.state.overview_open = false;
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
                self.state.max_visible_turns = INITIAL_VISIBLE_TURNS;
                self.state.overview_open = false;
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

    fn delete_conversation(&mut self, cid: String) {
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

    fn toggle_pin_conversation(&mut self, cid: String) {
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
        let has_images = !self.state.attached_images.is_empty();
        if let Some(cid) = self.state.active_conv_id.clone() {
            if self.state.is_conv_busy(&cid) && trimmed.is_empty() && !has_images {
                let sessions = self.sessions.clone();
                self.rt.spawn(async move {
                    let _ = sessions.stop_active(&cid).await;
                });
                return;
            }
        }
        if trimmed.is_empty() && !has_images {
            return;
        }
        if trimmed == "/clear" {
            self.state.draft_text.clear();
            self.state.attached_images.clear();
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

        let attached = std::mem::take(&mut self.state.attached_images);
        let final_prompt = if attached.is_empty() {
            trimmed
        } else {
            let mut prefix = String::new();
            for img in &attached {
                prefix.push_str(&format!("[Attached image: {}]\n", img.path));
            }
            if trimmed.is_empty() {
                format!("{prefix}Please inspect the attached image(s).")
            } else {
                format!("{prefix}{trimmed}")
            }
        };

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
                .push_back(final_prompt);
            return;
        }

        self.dispatch_prompt(conv_id, final_prompt, None);
    }

    fn open_right_panel_tab(&mut self, tab: RightPanelTab) {
        self.state.right_panel_open = true;
        self.state.overview_open = false;
        self.state.right_panel_tab = tab;
        self.refresh_active_right_tab();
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

    fn handle_overview_action(&mut self, act: OverviewAction, ctx: &egui::Context) {
        match act {
            OverviewAction::CloseOverview => {
                self.state.overview_open = false;
            }
            OverviewAction::OpenRightTab(tab) => {
                self.open_right_panel_tab(tab);
            }
            OverviewAction::OpenArtifact(filename) => {
                self.open_right_panel_tab(RightPanelTab::Artifacts);
                self.load_artifact_preview_async(filename);
            }
            OverviewAction::OpenPluginsSettings => {
                self.state.overview_open = false;
                self.state.settings_open = true;
                self.state.settings_tab = SettingsTab::Customizations;
                if self.state.customizations.is_none() {
                    self.refresh_customizations_async(false);
                }
            }
            OverviewAction::RenameActive => {
                if let Some(conv) = self.state.active_conversation().cloned() {
                    self.state.renaming_conv_id = Some(conv.local_id);
                    self.state.rename_draft = conv.title;
                }
            }
            OverviewAction::TogglePinActive => {
                if let Some(cid) = self.state.active_conv_id.clone() {
                    self.toggle_pin_conversation(cid);
                }
            }
            OverviewAction::ToggleRemoteSettings => {
                self.state.settings_open = true;
                self.state.settings_tab = SettingsTab::Account;
            }
            OverviewAction::CopyTranscriptMarkdown => {
                if let Some(conv) = self.state.active_conversation().cloned() {
                    if let Some(t) = self.state.transcripts.get(&conv.local_id) {
                        ctx.copy_text(format_transcript_markdown(&conv.title, t));
                    }
                }
            }
            OverviewAction::CopyConversationId => {
                if let Some(conv) = self.state.active_conversation() {
                    let id = conv
                        .agy_conversation_id
                        .as_deref()
                        .unwrap_or(&conv.local_id);
                    ctx.copy_text(id.to_string());
                }
            }
            OverviewAction::DeleteActive => {
                if let Some(cid) = self.state.active_conv_id.clone() {
                    self.delete_conversation(cid);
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
                    let _ =
                        std::fs::remove_file(storage.root_dir().join("google_profile_cache.json"));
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
            SettingsAction::ClearLocalCaches => match self.storage.clear_ui_caches() {
                Ok(()) => self.state.status_banner = Some("Local UI caches cleared.".to_string()),
                Err(e) => self.state.status_banner = Some(e),
            },
            SettingsAction::AddProject => {
                self.spawn_pick_project_folder();
            }
            SettingsAction::RemoveProject(pid) => {
                if self.storage.remove_project(&pid).is_ok() {
                    self.state.projects.retain(|p| p.id != pid);
                    for c in &mut self.state.conversations {
                        if c.project_id.as_deref() == Some(pid.as_str()) {
                            c.project_id = None;
                        }
                    }
                    if self.state.active_project_id.as_deref() == Some(pid.as_str()) {
                        self.state.active_project_id = None;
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
            self.state.overview_open = false;
            self.state.conv_menu_open = false;
            self.state.composer_popup = ComposerPopup::None;
            self.state.model_hover_submenu = None;
            self.state.renaming_conv_id = None;
        }
        if toggle_sidebar {
            self.state.sidebar_open = !self.state.sidebar_open;
        }
        if toggle_right {
            if self.state.right_panel_open {
                self.state.right_panel_open = false;
            } else {
                self.open_right_panel_tab(self.state.right_panel_tab);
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
                BgResult::Health(health) => self.state.agy_health = health,
                BgResult::Models(models) => self.state.models = models,
                BgResult::UsageSnapshot(res) => {
                    if let Ok(snap) = res {
                        self.state.usage_snapshot = Some(snap);
                    }
                }
                BgResult::TokenAnalytics(analytics) => {
                    self.state.analytics_loading = false;
                    self.state.token_analytics = Some(analytics);
                }
                BgResult::Customizations(cust) => self.state.customizations = Some(cust),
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
                    Err(e) => self.state.remote_error = Some(e),
                },
                BgResult::AuthLoginStarted(res) => {
                    self.state.auth_busy = false;
                    match res {
                        Ok(url) => {
                            self.state.auth_login_url = Some(url);
                            self.state.auth_error = None;
                        }
                        Err(e) => self.state.auth_error = Some(e),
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
                        Err(e) => self.state.auth_error = Some(e),
                    }
                }
                BgResult::LogoutCompleted(res) => match res {
                    Ok(health) => self.state.agy_health = health,
                    Err(e) => self.state.auth_error = Some(e),
                },
                BgResult::TranscriptLoaded {
                    local_id,
                    transcript,
                } => self.state.insert_transcript(local_id, transcript),
                BgResult::GitDiffLoaded { diff } => self.state.git_diff = Some(diff),
                BgResult::WorkspaceFilesLoaded { files } => self.state.workspace_files = files,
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
                    Err(e) => self.state.status_banner = Some(e),
                },
                BgResult::PickedProjectFolder(None) => {}
                BgResult::PickedContextFile(Some(rel)) => {
                    if !self.state.draft_text.is_empty() && !self.state.draft_text.ends_with(' ') {
                        self.state.draft_text.push(' ');
                    }
                    self.state.draft_text.push('@');
                    self.state.draft_text.push_str(&rel);
                    self.state.draft_text.push(' ');
                    self.focus_composer_next = true;
                }
                BgResult::PickedContextFile(None) => {}
                BgResult::StatusNotice(msg) => self.state.status_banner = Some(msg),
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

        // Catch Ctrl+V image paste BEFORE egui-winit swallows Key::V when clipboard has an image/file
        let window_focused = ctx.input(|i| i.focused);
        let had_text_paste = ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::Paste(s) if !s.is_empty()))
        });
        let win_ctrl_v = detect_ctrl_v_rising_edge(&mut self.prev_v_down);
        if window_focused && win_ctrl_v && !had_text_paste {
            match try_paste_clipboard_images(ctx, self.storage.root_dir()) {
                Ok(imgs) if !imgs.is_empty() => {
                    self.state.attached_images.extend(imgs);
                    self.focus_composer_next = true;
                }
                Ok(_) => {}
                Err(e) => self.state.status_banner = Some(e),
            }
        }

        // Handle drag-and-drop images/files directly onto the window
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            if let Some(path) = file.path {
                if is_image_path(&path) {
                    let img = attach_dropped_image_file(ctx, &path);
                    self.state.attached_images.push(img);
                    self.focus_composer_next = true;
                } else {
                    let s = path.to_string_lossy().replace('\\', "/");
                    if !self.state.draft_text.is_empty() && !self.state.draft_text.ends_with(' ') {
                        self.state.draft_text.push(' ');
                    }
                    self.state.draft_text.push('@');
                    self.state.draft_text.push_str(&s);
                    self.state.draft_text.push(' ');
                    self.focus_composer_next = true;
                }
            }
        }

        let p = self.state.palette;

        // Top 28px Menubar (matches `.rg-menubar` in `src/main.ts` & `app.css`)
        egui::TopBottomPanel::top("rg_menubar")
            .exact_height(28.0)
            .frame(
                egui::Frame::none()
                    .fill(p.bg_topbar)
                    .stroke(Stroke::new(1.0, p.border_subtle))
                    .inner_margin(Margin::symmetric(12.0, 3.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.small_button("Workspace").clicked() {
                        self.spawn_pick_project_folder();
                    }
                    if ui.small_button("View").clicked() {
                        self.state.sidebar_open = !self.state.sidebar_open;
                    }
                    if ui.small_button("Settings").clicked() {
                        self.state.settings_open = !self.state.settings_open;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let remote_on = self
                            .state
                            .remote_status
                            .as_ref()
                            .map(|r| r.running)
                            .unwrap_or(false)
                            || self.state.settings.remote_control_on_session;
                        if ui
                            .small_button(if remote_on {
                                "Remote ON"
                            } else {
                                "Remote OFF"
                            })
                            .clicked()
                        {
                            self.state.settings_open = true;
                            self.state.settings_tab = SettingsTab::Account;
                        }
                        let (dot_rect, _) =
                            ui.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
                        ui.painter().circle_filled(
                            dot_rect.center(),
                            3.5,
                            if remote_on {
                                p.accent_green
                            } else {
                                p.text_muted
                            },
                        );
                        if !self.state.agy_health.found {
                            status_pill(ui, "agy missing", p.accent_red);
                        } else if !self.state.agy_health.authenticated {
                            status_pill(ui, "Sign in", p.accent_amber);
                        } else if let Some(ver) = &self.state.agy_health.version {
                            let clean_ver = ver
                                .trim()
                                .trim_start_matches("agy")
                                .trim()
                                .trim_start_matches('v')
                                .trim();
                            status_pill(ui, clean_ver, p.accent_green);
                        }
                    });
                });
            });

        // 1. Left Sidebar (`sidebar.ts` 1:1)
        if let Some(sb_act) = render_sidebar(ctx, &mut self.state, &mut self.focus_search_next) {
            match sb_act {
                SidebarAction::ToggleSidebar => self.state.sidebar_open = !self.state.sidebar_open,
                SidebarAction::NewConversation(pid) => {
                    self.create_conversation_for_project(pid);
                    self.focus_composer_next = true;
                }
                SidebarAction::AddProject => self.spawn_pick_project_folder(),
                SidebarAction::RemoveProject(pid) => {
                    if self.storage.remove_project(&pid).is_ok() {
                        self.state.projects.retain(|p| p.id != pid);
                        for c in &mut self.state.conversations {
                            if c.project_id.as_deref() == Some(pid.as_str()) {
                                c.project_id = None;
                            }
                        }
                        if self.state.active_project_id.as_deref() == Some(pid.as_str()) {
                            self.state.active_project_id = None;
                        }
                    }
                }
                SidebarAction::SelectProject {
                    project_id,
                    first_conv_id,
                } => {
                    self.state.active_project_id = Some(project_id.clone());
                    if let Some(cid) = first_conv_id {
                        self.select_conversation(cid);
                    } else {
                        self.create_conversation_for_project(Some(project_id));
                    }
                }
                SidebarAction::ToggleProjectCollapse(pid) => {
                    if self.state.collapsed_projects.contains(&pid) {
                        self.state.collapsed_projects.remove(&pid);
                    } else {
                        self.state.collapsed_projects.insert(pid);
                    }
                }
                SidebarAction::SelectConversation(cid) => self.select_conversation(cid),
                SidebarAction::TogglePin(cid) => self.toggle_pin_conversation(cid),
                SidebarAction::StartRename(cid, title) => {
                    self.state.renaming_conv_id = Some(cid);
                    self.state.rename_draft = title;
                }
                SidebarAction::DeleteConversation(cid) => self.delete_conversation(cid),
                SidebarAction::OpenSettings => {
                    self.state.settings_open = true;
                }
            }
        }

        // 2. Right Panel (`right_panel.ts` 1:1)
        if let Some(rp_act) = render_right_panel(ctx, &mut self.state, &mut self.md_cache) {
            match rp_act {
                RightPanelAction::SwitchTab(tab) => self.open_right_panel_tab(tab),
                RightPanelAction::RefreshGitDiff(filter) => self.load_git_diff_async(filter),
                RightPanelAction::PreviewWorkspaceFile(rel) => self.load_file_preview_async(rel),
                RightPanelAction::PreviewArtifact(file) => self.load_artifact_preview_async(file),
                RightPanelAction::MentionFileInComposer(rel) => {
                    if !self.state.draft_text.is_empty() && !self.state.draft_text.ends_with(' ') {
                        self.state.draft_text.push(' ');
                    }
                    self.state.draft_text.push('@');
                    self.state.draft_text.push_str(&rel);
                    self.state.draft_text.push(' ');
                    self.focus_composer_next = true;
                }
                RightPanelAction::Close => self.state.right_panel_open = false,
            }
        }

        // 3. Bottom Floating Pill Composer (upward popups + realtime inline formatting)
        if let Some(comp_act) =
            render_composer(ctx, &mut self.state, &mut self.focus_composer_next)
        {
            match comp_act {
                ComposerAction::UpdateConfig {
                    model,
                    effort,
                    mode,
                } => self.update_active_config(model, effort, mode),
                ComposerAction::SendOrStop => self.handle_send_or_stop(),
                ComposerAction::RemoveQueued { conv_id, index } => {
                    if let Some(q) = self.state.queued_prompts_by_conv.get_mut(&conv_id) {
                        q.remove(index);
                    }
                }
                ComposerAction::OpenUsageView => {
                    self.state.settings_open = true;
                    self.state.settings_tab = SettingsTab::Models;
                    self.refresh_usage_and_analytics_async();
                }
                ComposerAction::PickContextFile => self.spawn_pick_context_file(),
                ComposerAction::AddProjectFolder => self.spawn_pick_project_folder(),
                ComposerAction::PasteClipboardImage => {
                    match try_paste_clipboard_images(ctx, self.storage.root_dir()) {
                        Ok(imgs) if !imgs.is_empty() => {
                            self.state.attached_images.extend(imgs);
                            self.focus_composer_next = true;
                        }
                        Ok(_) => {}
                        Err(e) => {
                            self.state.status_banner = Some(e);
                        }
                    }
                }
                ComposerAction::RemoveAttachedImage(idx) => {
                    if idx < self.state.attached_images.len() {
                        self.state.attached_images.remove(idx);
                    }
                }
            }
        }

        // 4. Center Chat Canvas (`chat.ts` 1:1 + wrapped GFM tables + clickable breadcrumb)
        if let Some(chat_act) = render_chat_area(ctx, &mut self.state, &mut self.md_cache) {
            match chat_act {
                ChatAction::ExpandSidebar => self.state.sidebar_open = true,
                ChatAction::NewChatInProject(pid) => {
                    // Only create a new conversation if the active one already has messages
                    // or belongs to a different project (avoid spawning duplicate empty chats).
                    let active_is_empty_same_proj = self
                        .state
                        .active_conversation()
                        .map(|c| {
                            let same_proj = c.project_id == pid;
                            let is_empty = self
                                .state
                                .transcripts
                                .get(&c.local_id)
                                .map(|t| t.turns.is_empty())
                                .unwrap_or(true);
                            same_proj && is_empty
                        })
                        .unwrap_or(false);
                    if !active_is_empty_same_proj {
                        self.create_conversation_for_project(pid);
                    }
                    self.focus_composer_next = true;
                }
                ChatAction::ToggleOverview => {
                    self.state.overview_open = !self.state.overview_open;
                    if self.state.overview_open {
                        self.state.right_panel_open = false;
                        if let Some(cid) = self.state.active_conv_id.clone() {
                            self.load_overview_async(cid);
                        }
                        self.load_git_diff_async(None);
                    }
                }
                ChatAction::ToggleRightPanel => {
                    if self.state.right_panel_open {
                        self.state.right_panel_open = false;
                    } else {
                        self.open_right_panel_tab(self.state.right_panel_tab);
                    }
                }
                ChatAction::InspectToolOutput => {
                    self.open_right_panel_tab(RightPanelTab::Tasks);
                }
                ChatAction::ApproveRetry {
                    conv_id,
                    mode,
                    turn_id,
                } => {
                    self.state.dismissed_denial_turns.insert(turn_id);
                    self.dispatch_prompt(
                        conv_id,
                        "Please proceed with the previously blocked action.".to_string(),
                        Some(mode),
                    );
                }
                ChatAction::DismissDenial(tid) => {
                    self.state.dismissed_denial_turns.insert(tid);
                }
                ChatAction::OpenAuthSettings => {
                    self.state.settings_open = true;
                    self.state.settings_tab = SettingsTab::Account;
                }
                ChatAction::LoadMoreTurns => {
                    self.state.max_visible_turns = self.state.max_visible_turns.saturating_add(20);
                }
                ChatAction::Overview(ov_act) => self.handle_overview_action(ov_act, ctx),
            }
        }

        // 5. Floating Overview Card (`overview_panel.ts` 1:1)
        if let Some(ov_act) = render_floating_overview(ctx, &self.state) {
            self.handle_overview_action(ov_act, ctx);
        }

        // 6. Inline Rename Modal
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

        // 7. Settings Modal (`settings_modal.ts` + `token_analytics.ts` 1:1)
        if let Some(s_act) = render_settings_modal(ctx, &mut self.state) {
            self.handle_settings_action(s_act);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.rt.block_on(async {
            self.sessions.shutdown_all().await;
            self.sleep_inhibitor.shutdown().await;
        });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([860.0, 560.0])
            .with_title("RustGravity"),
        ..Default::default()
    };

    eframe::run_native(
        "RustGravity",
        options,
        Box::new(|cc| Ok(Box::new(RustGravityNativeApp::new(cc)))),
    )
}
