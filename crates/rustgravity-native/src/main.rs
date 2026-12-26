#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod right_panel;
mod state;

use crate::right_panel::{render_right_panel, RightPanelAction};
use crate::state::{format_relative_age, BgResult, NativeAppState, RightPanelTab};
use egui::{Color32, Key, RichText, ScrollArea};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use rustgravity_core::agy_cli::{
    check_agy_health_fast, check_agy_health_with_cache, enrich_health_from_profile_cache,
    fetch_models, load_cached_or_fallback_models, SleepInhibitorManager,
};
use rustgravity_core::antigravity_sync::{
    discover_gemini_dirs, inspect_conversation_overview, load_brain_transcript_from_dirs,
    sync_local_antigravity_state,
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

struct RustGravityNativeApp {
    rt: Arc<tokio::runtime::Runtime>,
    storage: Arc<Storage>,
    sessions: SessionManager,
    sleep_inhibitor: SleepInhibitorManager,
    state: NativeAppState,
    md_cache: CommonMarkCache,
    stream_rx: mpsc::UnboundedReceiver<FrontendStreamEvent>,
    bg_tx: mpsc::UnboundedSender<BgResult>,
    bg_rx: mpsc::UnboundedReceiver<BgResult>,
    egui_ctx: egui::Context,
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

        if storage.list_conversations().map(|c| c.is_empty()).unwrap_or(true) {
            let gemini_dirs = discover_gemini_dirs();
            let _ = sync_local_antigravity_state(&storage, &gemini_dirs);
        }

        let settings = storage.load_settings().unwrap_or_default();
        let projects = storage.list_projects().unwrap_or_default();
        let conversations = storage.list_conversations().unwrap_or_default();
        let mut agy_health = check_agy_health_fast(settings.agy_path.as_deref());
        enrich_health_from_profile_cache(&mut agy_health, storage.root_dir());
        let models = load_cached_or_fallback_models(storage.root_dir());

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

        let state = NativeAppState::new(settings, projects, conversations, models, agy_health);

        let mut app = Self {
            rt,
            storage,
            sessions,
            sleep_inhibitor,
            state,
            md_cache: CommonMarkCache::default(),
            stream_rx,
            bg_tx,
            bg_rx,
            egui_ctx: cc.egui_ctx.clone(),
        };

        app.spawn_initial_hydration();
        if let Some(cid) = app.state.active_conv_id.clone() {
            app.load_transcript_async(cid.clone());
            if app.state.settings.auto_prewarm {
                app.prewarm_async(cid);
            }
        }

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
            let _ = bg_tx.send(BgResult::Health(health));
            ctx.request_repaint();

            let models = fetch_models(settings.agy_path.as_deref(), storage.root_dir()).await;
            if !models.is_empty() {
                let _ = bg_tx.send(BgResult::Models(models));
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
                project_id: proj_id,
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
            let _ = bg_tx.send(BgResult::GitDiffLoaded {
                project_id: proj_id,
                diff,
            });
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
                let _ = bg_tx.send(BgResult::WorkspaceFilesLoaded {
                    project_id: proj_id,
                    files,
                });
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
        self.load_transcript_async(conv_id.clone());
        if self.state.settings.auto_prewarm {
            self.prewarm_async(conv_id.clone());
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

    fn dispatch_prompt(&mut self, conv_id: String, prompt: String, mode_override: Option<ExecutionMode>) {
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
        self.state.draft_text.clear();

        let Some(conv_id) = self
            .state
            .active_conv_id
            .clone()
            .or_else(|| self.create_conversation_for_project(self.state.active_project_id.clone()))
        else {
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
            RightPanelTab::Tasks => {
                if let Some(cid) = self.state.active_conv_id.clone() {
                    self.load_overview_async(cid);
                }
            }
        }
    }

    fn drain_channels(&mut self) {
        while let Ok(ev) = self.stream_rx.try_recv() {
            let is_finished_active = matches!(
                &ev,
                FrontendStreamEvent::TurnFinished { local_id, .. }
                    if self.state.active_conv_id.as_deref() == Some(local_id.as_str())
            );
            if let Some((cid, next_prompt)) = self.state.apply_stream_event(ev) {
                self.dispatch_prompt(cid, next_prompt, None);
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
                BgResult::TranscriptLoaded {
                    local_id,
                    transcript,
                } => {
                    self.state.insert_transcript(local_id, transcript);
                }
                BgResult::GitDiffLoaded { diff, .. } => {
                    self.state.git_diff = Some(diff);
                }
                BgResult::WorkspaceFilesLoaded { files, .. } => {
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

        // Top menu bar
        egui::TopBottomPanel::top("rg_top_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("RustGravity Native").strong());
                ui.separator();
                if ui.button("Sidebar").clicked() {
                    self.state.sidebar_open = !self.state.sidebar_open;
                }
                if ui.button("+ Workspace").clicked() {
                    let bg_tx = self.bg_tx.clone();
                    let repaint = ctx.clone();
                    std::thread::spawn(move || {
                        let picked = rfd::FileDialog::new()
                            .pick_folder()
                            .map(|p| p.to_string_lossy().to_string());
                        let _ = bg_tx.send(BgResult::PickedProjectFolder(picked));
                        repaint.request_repaint();
                    });
                }
                if ui.button("Right Panel").clicked() {
                    self.state.right_panel_open = !self.state.right_panel_open;
                    if self.state.right_panel_open {
                        self.refresh_active_right_tab();
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let health_label = if !self.state.agy_health.found {
                        RichText::new("agy not found").color(Color32::from_rgb(248, 113, 113))
                    } else if !self.state.agy_health.authenticated {
                        RichText::new("agy not signed in").color(Color32::from_rgb(251, 191, 36))
                    } else {
                        let ver = self.state.agy_health.version.as_deref().unwrap_or("ready");
                        RichText::new(format!("agy {ver} • native egui"))
                            .color(Color32::from_rgb(74, 222, 128))
                    };
                    ui.label(health_label.small());
                });
            });
        });

        // Left Sidebar (latest-to-oldest sorting + native ScrollArea preserves scroll offset)
        let mut selected_conv: Option<String> = None;
        let mut new_conv_for_proj: Option<Option<String>> = None;
        let mut toggle_pin_conv: Option<String> = None;

        if self.state.sidebar_open {
            egui::SidePanel::left("rg_sidebar")
                .resizable(true)
                .default_width(270.0)
                .min_width(210.0)
                .show(ctx, |ui| {
                    if ui
                        .add_sized([ui.available_width(), 28.0], egui::Button::new("+ New Conversation"))
                        .clicked()
                    {
                        new_conv_for_proj = Some(self.state.active_project_id.clone());
                    }
                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.state.sidebar_search)
                            .hint_text("Filter conversations...")
                            .desired_width(f32::INFINITY),
                    );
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
                                .filter(|c| c.pinned && (q.is_empty() || c.title.to_ascii_lowercase().contains(&q)))
                                .cloned()
                                .collect();
                            if !pinned.is_empty() {
                                ui.label(RichText::new("PINNED").small().weak());
                                for conv in pinned {
                                    render_conv_row(
                                        ui,
                                        &conv,
                                        active_id.as_deref(),
                                        &mut selected_conv,
                                        &mut toggle_pin_conv,
                                    );
                                }
                                ui.add_space(6.0);
                            }

                            // Projects section (sorted latest-to-oldest)
                            ui.label(RichText::new("PROJECTS").small().weak());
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
                                    let is_active_proj =
                                        self.state.active_project_id.as_deref() == Some(proj.id.as_str());
                                    if ui
                                        .selectable_label(
                                            is_active_proj,
                                            RichText::new(&proj.name).strong(),
                                        )
                                        .clicked()
                                    {
                                        if let Some(first) = proj_convs.first() {
                                            selected_conv = Some(first.local_id.clone());
                                        } else {
                                            new_conv_for_proj = Some(Some(proj.id.clone()));
                                        }
                                    }
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.small_button("+").on_hover_text("New chat in project").clicked() {
                                                new_conv_for_proj = Some(Some(proj.id.clone()));
                                            }
                                        },
                                    );
                                });

                                if !is_collapsed {
                                    ui.indent(format!("proj_indent_{}", proj.id), |ui| {
                                        for conv in proj_convs {
                                            render_conv_row(
                                                ui,
                                                &conv,
                                                active_id.as_deref(),
                                                &mut selected_conv,
                                                &mut toggle_pin_conv,
                                            );
                                        }
                                    });
                                }
                            }

                            // Ungrouped conversations
                            let ungrouped: Vec<_> = self
                                .state
                                .conversations
                                .iter()
                                .filter(|c| {
                                    c.project_id.is_none()
                                        && (q.is_empty() || c.title.to_ascii_lowercase().contains(&q))
                                })
                                .cloned()
                                .collect();
                            if !ungrouped.is_empty() {
                                ui.add_space(6.0);
                                ui.label(RichText::new("NOT IN PROJECT").small().weak());
                                for conv in ungrouped {
                                    render_conv_row(
                                        ui,
                                        &conv,
                                        active_id.as_deref(),
                                        &mut selected_conv,
                                        &mut toggle_pin_conv,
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

        // Right Panel (#3: Review Diff, Workspace Files + Preview, Tasks)
        if let Some(rp_action) = render_right_panel(ctx, &mut self.state) {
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
                RightPanelAction::MentionFileInComposer(rel_path) => {
                    if !self.state.draft_text.is_empty() && !self.state.draft_text.ends_with(' ') {
                        self.state.draft_text.push(' ');
                    }
                    self.state.draft_text.push('@');
                    self.state.draft_text.push_str(&rel_path);
                    self.state.draft_text.push(' ');
                }
                RightPanelAction::Close => {
                    self.state.right_panel_open = false;
                }
            }
        }

        // Bottom Composer Panel
        let (cur_model, cur_effort, cur_mode) = self.state.active_model_effort_mode();
        let mut next_config: Option<(String, String, ExecutionMode)> = None;
        let mut trigger_send_or_stop = false;

        egui::TopBottomPanel::bottom("rg_composer_panel")
            .resizable(true)
            .default_height(118.0)
            .min_height(92.0)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let selected_model_label = self
                        .state
                        .models
                        .iter()
                        .find(|m| m.id == cur_model)
                        .map(|m| m.display_name.as_str())
                        .unwrap_or(&cur_model);

                    egui::ComboBox::from_id_salt("composer_model_combo")
                        .selected_text(selected_model_label)
                        .width(210.0)
                        .show_ui(ui, |ui| {
                            for m in &self.state.models {
                                if ui
                                    .selectable_label(m.id == cur_model, &m.display_name)
                                    .clicked()
                                {
                                    let eff = m
                                        .effort
                                        .clone()
                                        .unwrap_or_else(|| cur_effort.clone());
                                    next_config = Some((m.id.clone(), eff, cur_mode));
                                }
                            }
                        });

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
                                    .selectable_label(mode_opt == cur_mode, format!("{:?}", mode_opt))
                                    .clicked()
                                {
                                    next_config =
                                        Some((cur_model.clone(), cur_effort.clone(), mode_opt));
                                }
                            }
                        });

                    let is_busy = self
                        .state
                        .active_conv_id
                        .as_deref()
                        .map(|id| self.state.is_conv_busy(id))
                        .unwrap_or(false);

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_label = if is_busy && self.state.draft_text.trim().is_empty() {
                            "Stop"
                        } else if is_busy {
                            "Queue"
                        } else {
                            "Send"
                        };
                        if ui.button(btn_label).clicked() {
                            trigger_send_or_stop = true;
                        }
                    });
                });

                ui.add_space(4.0);
                let resp = ui.add(
                    egui::TextEdit::multiline(&mut self.state.draft_text)
                        .hint_text("Type your message... (Enter to send, Shift+Enter for newline)")
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                );
                if resp.has_focus() {
                    let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
                    let shift = ui.input(|i| i.modifiers.shift);
                    let cmd = ui.input(|i| i.modifiers.command);
                    let should_send = match self.state.settings.send_key {
                        SendKey::Enter => enter_pressed && !shift,
                        SendKey::CtrlEnter => enter_pressed && cmd,
                    };
                    if should_send {
                        // Trim trailing newline added by Enter
                        if self.state.draft_text.ends_with('\n') {
                            self.state.draft_text.pop();
                        }
                        trigger_send_or_stop = true;
                    }
                }
            });

        if let Some((m, e, mode)) = next_config {
            self.update_active_config(m, e, mode);
        }
        if trigger_send_or_stop {
            self.handle_send_or_stop();
        }

        // Center Chat Viewport (#1: Native Markdown + Live Streaming)
        let mut retry_mode: Option<(String, ExecutionMode)> = None;
        let mut dismiss_denial_turn: Option<String> = None;

        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(banner) = &self.state.status_banner {
                ui.label(RichText::new(banner).color(Color32::from_rgb(248, 113, 113)));
                ui.separator();
            }

            let active_conv = self.state.active_conversation().cloned();
            let title = active_conv
                .as_ref()
                .map(|c| c.title.as_str())
                .unwrap_or("New Conversation");
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).strong().size(15.0));
                if let Some(cid) = self.state.active_conv_id.as_deref() {
                    if self.state.is_conv_busy(cid) {
                        ui.spinner();
                    }
                }
            });
            ui.separator();

            ScrollArea::vertical()
                .id_salt("rg_chat_scroll")
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    let Some(cid) = self.state.active_conv_id.clone() else {
                        ui.centered_and_justified(|ui| {
                            ui.label(
                                RichText::new("RustGravity Native (egui) — Select a chat or type below to start.")
                                    .weak(),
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
                        ui.add_space(24.0);
                        ui.label(
                            RichText::new("Empty conversation. Send a prompt below to begin.")
                                .weak(),
                        );
                    } else {
                        let last_idx = turns.len().saturating_sub(1);
                        for (idx, turn) in turns.iter().enumerate() {
                            ui.group(|ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(&turn.user_text)
                                        .strong()
                                        .color(Color32::from_rgb(147, 197, 253)),
                                );
                                ui.add_space(6.0);

                                for step in &turn.steps {
                                    match step.kind {
                                        StepKind::Thinking => {
                                            let header = format!("Thinking ({:?})", step.status);
                                            egui::CollapsingHeader::new(header)
                                                .id_salt(format!(
                                                    "think_{}_{}",
                                                    turn.turn_id, step.step_index
                                                ))
                                                .default_open(step.status == StepStatus::Active)
                                                .show(ui, |ui| {
                                                    ui.label(RichText::new(&step.text).weak());
                                                });
                                        }
                                        StepKind::Tool | StepKind::PermissionDenied => {
                                            let tname = step.tool_name.as_deref().unwrap_or("tool");
                                            let header =
                                                format!("Tool: {} ({:?})", tname, step.status);
                                            egui::CollapsingHeader::new(header)
                                                .id_salt(format!(
                                                    "tool_{}_{}",
                                                    turn.turn_id, step.step_index
                                                ))
                                                .default_open(
                                                    step.kind == StepKind::PermissionDenied,
                                                )
                                                .show(ui, |ui| {
                                                    if let Some(p) = &step.tool_params_json {
                                                        ui.label(
                                                            RichText::new(p).monospace().size(11.5),
                                                        );
                                                    }
                                                    if let Some(o) = &step.tool_output {
                                                        ui.separator();
                                                        ui.label(
                                                            RichText::new(o).monospace().size(11.5),
                                                        );
                                                    }
                                                    if let Some(e) = &step.error_message {
                                                        ui.label(
                                                            RichText::new(e)
                                                                .color(Color32::from_rgb(248, 113, 113)),
                                                        );
                                                    }
                                                });
                                        }
                                        StepKind::AgentResponse => {
                                            CommonMarkViewer::new().show(
                                                ui,
                                                &mut self.md_cache,
                                                &step.text,
                                            );
                                        }
                                        StepKind::UserInput => {}
                                    }
                                }

                                let has_denial = idx == last_idx
                                    && !self.state.dismissed_denial_turns.contains(&turn.turn_id)
                                    && (!turn.denied_actions.is_empty()
                                        || turn
                                            .steps
                                            .iter()
                                            .any(|s| s.kind == StepKind::PermissionDenied));
                                if has_denial {
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Permission required:")
                                                .color(Color32::from_rgb(251, 191, 36)),
                                        );
                                        if ui.button("Approve (Accept Edits)").clicked() {
                                            retry_mode =
                                                Some((cid.clone(), ExecutionMode::AcceptEdits));
                                            dismiss_denial_turn = Some(turn.turn_id.clone());
                                        }
                                        if ui.button("Approve (Turbo)").clicked() {
                                            retry_mode = Some((cid.clone(), ExecutionMode::Turbo));
                                            dismiss_denial_turn = Some(turn.turn_id.clone());
                                        }
                                        if ui.button("Dismiss").clicked() {
                                            dismiss_denial_turn = Some(turn.turn_id.clone());
                                        }
                                    });
                                }

                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    let full_resp: String = turn
                                        .steps
                                        .iter()
                                        .filter(|s| s.kind == StepKind::AgentResponse)
                                        .map(|s| s.text.as_str())
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    if !full_resp.is_empty() && ui.small_button("Copy").clicked() {
                                        ui.ctx().copy_text(full_resp);
                                    }
                                    let tokens = turn
                                        .usage
                                        .as_ref()
                                        .map(|u| format!(" • {} tokens", u.total_tokens))
                                        .unwrap_or_default();
                                    ui.label(
                                        RichText::new(format!(
                                            "{}{}",
                                            format_relative_age(turn.created_at_ms),
                                            tokens
                                        ))
                                        .small()
                                        .weak(),
                                    );
                                });
                            });
                            ui.add_space(6.0);
                        }
                    }

                    if let Some(err) = self.state.last_error_by_conv.get(&cid) {
                        ui.label(
                            RichText::new(format!("Session Error: {err}"))
                                .color(Color32::from_rgb(248, 113, 113)),
                        );
                    }
                });
        });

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
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.rt.block_on(async {
            self.sessions.shutdown_all().await;
            self.sleep_inhibitor.shutdown().await;
        });
    }
}

fn render_conv_row(
    ui: &mut egui::Ui,
    conv: &rustgravity_core::models::ConversationMeta,
    active_id: Option<&str>,
    selected_conv: &mut Option<String>,
    toggle_pin_conv: &mut Option<String>,
) {
    let is_active = active_id == Some(conv.local_id.as_str());
    ui.horizontal(|ui| {
        let age = format_relative_age(conv.updated_at_ms);
        let label = if age.is_empty() {
            conv.title.clone()
        } else {
            format!("{} ({})", conv.title, age)
        };
        if ui.selectable_label(is_active, label).clicked() {
            *selected_conv = Some(conv.local_id.clone());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let star = if conv.pinned { "★" } else { "☆" };
            if ui.small_button(star).clicked() {
                *toggle_pin_conv = Some(conv.local_id.clone());
            }
        });
    });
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
