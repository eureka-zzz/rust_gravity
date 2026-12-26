use crate::theme::Palette;
use rustgravity_core::models::{
    AgyHealth, AppSettings, ConversationMeta, ConversationOverview, CustomizationsSnapshot,
    ExecutionMode, FilePreviewContent, FrontendStreamEvent, GitDiffSummary, ModelEntry, Project,
    QuotaSnapshot, RemoteControlStatus, StepKind, StepStatus, TokenAnalyticsSnapshot, Transcript,
    TurnRecord,
};
use rustgravity_core::storage::now_ms;
use std::collections::{HashMap, HashSet, VecDeque};

pub const MAX_CACHED_TRANSCRIPTS: usize = 3;
pub const INITIAL_VISIBLE_TURNS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightPanelTab {
    Review,
    Files,
    Tasks,
    Artifacts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposerPopup {
    None,
    AddContext,
    Model,
    Mode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Appearance,
    Models,
    Customizations,
    Projects,
    Account,
    Storage,
    Shortcuts,
    About,
}

pub struct AttachedImage {
    pub path: String,
    pub filename: String,
    pub width: usize,
    pub height: usize,
    pub texture: Option<egui::TextureHandle>,
}

pub enum BgResult {
    Synced {
        projects: Vec<Project>,
        conversations: Vec<ConversationMeta>,
    },
    Health(AgyHealth),
    Models(Vec<ModelEntry>),
    UsageSnapshot(Result<QuotaSnapshot, String>),
    TokenAnalytics(TokenAnalyticsSnapshot),
    Customizations(CustomizationsSnapshot),
    RemoteStatus(Result<RemoteControlStatus, String>),
    AuthLoginStarted(Result<String, String>),
    AuthLoginCompleted(Result<AgyHealth, String>),
    LogoutCompleted(Result<AgyHealth, String>),
    TranscriptLoaded {
        local_id: String,
        transcript: Transcript,
    },
    GitDiffLoaded {
        diff: GitDiffSummary,
    },
    WorkspaceFilesLoaded {
        files: Vec<String>,
    },
    FilePreviewLoaded(Result<FilePreviewContent, String>),
    ArtifactPreviewLoaded(Result<FilePreviewContent, String>),
    OverviewLoaded {
        local_id: String,
        overview: ConversationOverview,
    },
    SendTurnResult {
        local_id: String,
        temp_turn_id: String,
        result: Result<String, String>,
    },
    PickedProjectFolder(Option<String>),
    PickedContextFile(Option<String>),
    StatusNotice(String),
}

pub struct NativeAppState {
    pub settings: AppSettings,
    pub palette: Palette,
    pub projects: Vec<Project>,
    pub conversations: Vec<ConversationMeta>,
    pub models: Vec<ModelEntry>,
    pub agy_health: AgyHealth,
    pub usage_snapshot: Option<QuotaSnapshot>,
    pub token_analytics: Option<TokenAnalyticsSnapshot>,
    pub customizations: Option<CustomizationsSnapshot>,
    pub remote_status: Option<RemoteControlStatus>,

    pub active_conv_id: Option<String>,
    pub active_project_id: Option<String>,
    pub max_visible_turns: usize,

    // Bounded in-process transcript cache (eliminates unbounded V8 heap duplication)
    pub transcripts: HashMap<String, Transcript>,
    transcript_lru: VecDeque<String>,

    pub in_flight_by_conv: HashMap<String, bool>,
    pub queued_prompts_by_conv: HashMap<String, VecDeque<String>>,
    pub last_error_by_conv: HashMap<String, String>,
    pub dismissed_denial_turns: HashSet<String>,

    pub sidebar_open: bool,
    pub sidebar_search: String,
    pub collapsed_projects: HashSet<String>,
    pub draft_text: String,
    pub attached_images: Vec<AttachedImage>,
    pub composer_popup: ComposerPopup,
    pub model_hover_submenu: Option<String>,
    pub conv_menu_open: bool,

    // Rename modal state
    pub renaming_conv_id: Option<String>,
    pub rename_draft: String,

    // Right panel state (#3: Review diff, Workspace files + preview, Tasks, Artifacts)
    pub right_panel_open: bool,
    pub overview_open: bool,
    pub right_panel_tab: RightPanelTab,
    pub git_diff: Option<GitDiffSummary>,
    pub diff_file_filter: Option<String>,
    pub workspace_files: Vec<String>,
    pub files_filter_query: String,
    pub selected_file_preview: Option<FilePreviewContent>,
    pub file_preview_error: Option<String>,
    pub selected_artifact_preview: Option<FilePreviewContent>,
    pub artifact_preview_error: Option<String>,
    pub overview_by_conv: HashMap<String, ConversationOverview>,

    // Settings modal state (#4: General, Appearance, Models/Analytics, Customizations, Account/QR, Storage)
    pub settings_open: bool,
    pub settings_tab: SettingsTab,
    pub agy_path_draft: String,
    pub remote_device_name_draft: String,
    pub remote_error: Option<String>,
    pub skills_query: String,
    pub analytics_loading: bool,

    // Auth sign-in flow
    pub auth_login_url: Option<String>,
    pub auth_code_draft: String,
    pub auth_busy: bool,
    pub auth_error: Option<String>,

    pub status_banner: Option<String>,
}

impl NativeAppState {
    pub fn new(
        settings: AppSettings,
        projects: Vec<Project>,
        conversations: Vec<ConversationMeta>,
        models: Vec<ModelEntry>,
        agy_health: AgyHealth,
        cached_usage: Option<QuotaSnapshot>,
    ) -> Self {
        let palette = Palette::from_settings(&settings);
        let agy_path_draft = settings.agy_path.clone().unwrap_or_default();
        let mut state = Self {
            settings,
            palette,
            projects,
            conversations,
            models,
            agy_health,
            usage_snapshot: cached_usage,
            token_analytics: None,
            customizations: None,
            remote_status: None,
            active_conv_id: None,
            active_project_id: None,
            max_visible_turns: INITIAL_VISIBLE_TURNS,
            transcripts: HashMap::new(),
            transcript_lru: VecDeque::new(),
            in_flight_by_conv: HashMap::new(),
            queued_prompts_by_conv: HashMap::new(),
            last_error_by_conv: HashMap::new(),
            dismissed_denial_turns: HashSet::new(),
            sidebar_open: true,
            sidebar_search: String::new(),
            collapsed_projects: HashSet::new(),
            draft_text: String::new(),
            attached_images: Vec::new(),
            composer_popup: ComposerPopup::None,
            model_hover_submenu: None,
            conv_menu_open: false,
            renaming_conv_id: None,
            rename_draft: String::new(),
            right_panel_open: false,
            overview_open: false,
            right_panel_tab: RightPanelTab::Review,
            git_diff: None,
            diff_file_filter: None,
            workspace_files: Vec::new(),
            files_filter_query: String::new(),
            selected_file_preview: None,
            file_preview_error: None,
            selected_artifact_preview: None,
            artifact_preview_error: None,
            overview_by_conv: HashMap::new(),
            settings_open: false,
            settings_tab: SettingsTab::General,
            agy_path_draft,
            remote_device_name_draft: String::new(),
            remote_error: None,
            skills_query: String::new(),
            analytics_loading: false,
            auth_login_url: None,
            auth_code_draft: String::new(),
            auth_busy: false,
            auth_error: None,
            status_banner: None,
        };
        state.sort_all_latest_first();
        if let Some(first) = state.conversations.first().cloned() {
            state.active_conv_id = Some(first.local_id);
            state.active_project_id = first.project_id;
        }
        state
    }

    pub fn sort_all_latest_first(&mut self) {
        self.conversations.sort_by(|a, b| {
            let ta = if a.updated_at_ms > 0 {
                a.updated_at_ms
            } else {
                a.created_at_ms
            };
            let tb = if b.updated_at_ms > 0 {
                b.updated_at_ms
            } else {
                b.created_at_ms
            };
            tb.cmp(&ta)
                .then_with(|| b.created_at_ms.cmp(&a.created_at_ms))
        });

        let mut latest_by_proj: HashMap<String, u64> = HashMap::new();
        for conv in &self.conversations {
            if let Some(pid) = conv.project_id.as_ref() {
                let ts = if conv.updated_at_ms > 0 {
                    conv.updated_at_ms
                } else {
                    conv.created_at_ms
                };
                let entry = latest_by_proj.entry(pid.clone()).or_insert(0);
                if ts > *entry {
                    *entry = ts;
                }
            }
        }

        self.projects.sort_by(|a, b| {
            let ta = latest_by_proj.get(&a.id).copied().unwrap_or(a.created_at_ms);
            let tb = latest_by_proj.get(&b.id).copied().unwrap_or(b.created_at_ms);
            tb.cmp(&ta)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
    }

    pub fn insert_transcript(&mut self, local_id: String, transcript: Transcript) {
        self.transcript_lru.retain(|id| id != &local_id);
        self.transcript_lru.push_back(local_id.clone());
        self.transcripts.insert(local_id, transcript);

        while self.transcript_lru.len() > MAX_CACHED_TRANSCRIPTS {
            if let Some(oldest) = self.transcript_lru.pop_front() {
                if self.active_conv_id.as_deref() != Some(oldest.as_str())
                    && !self.is_conv_busy(&oldest)
                {
                    self.transcripts.remove(&oldest);
                } else {
                    self.transcript_lru.push_back(oldest);
                    break;
                }
            }
        }
    }

    pub fn is_conv_busy(&self, local_id: &str) -> bool {
        self.in_flight_by_conv.get(local_id).copied().unwrap_or(false)
    }

    pub fn active_conversation(&self) -> Option<&ConversationMeta> {
        let cid = self.active_conv_id.as_deref()?;
        self.conversations.iter().find(|c| c.local_id == cid)
    }

    pub fn effective_project_id(&self) -> Option<String> {
        self.active_conversation()
            .and_then(|c| c.project_id.clone())
            .or_else(|| self.active_project_id.clone())
    }

    pub fn active_model_effort_mode(&self) -> (String, String, ExecutionMode) {
        if let Some(conv) = self.active_conversation() {
            (conv.model.clone(), conv.effort.clone(), conv.mode)
        } else {
            (
                self.settings.default_model.clone(),
                self.settings.default_effort.clone(),
                self.settings.default_mode,
            )
        }
    }

    pub fn remote_control_url(&self) -> String {
        if let Some(rs) = &self.remote_status {
            if let Some(url) = &rs.remote_url {
                if !url.is_empty() {
                    return url.clone();
                }
            }
            if let Some(rid) = &rs.remote_id {
                if !rid.is_empty() {
                    return format!("https://antigravity.google.com/r/{rid}");
                }
            }
        }
        "https://antigravity.google.com".to_string()
    }

    /// Applies stream events directly in-place inside Rust memory (zero JSON IPC).
    pub fn apply_stream_event(&mut self, ev: FrontendStreamEvent) -> Option<(String, String)> {
        match ev {
            FrontendStreamEvent::ConversationUpdated { conversation } => {
                if let Some(slot) = self
                    .conversations
                    .iter_mut()
                    .find(|c| c.local_id == conversation.local_id)
                {
                    *slot = conversation;
                } else {
                    self.conversations.push(conversation);
                }
                self.sort_all_latest_first();
                None
            }
            FrontendStreamEvent::SessionBound {
                local_id,
                agy_conversation_id,
            } => {
                if let Some(slot) = self
                    .conversations
                    .iter_mut()
                    .find(|c| c.local_id == local_id)
                {
                    slot.agy_conversation_id = Some(agy_conversation_id);
                }
                None
            }
            FrontendStreamEvent::TurnStarted {
                local_id, turn_id, ..
            } => {
                self.in_flight_by_conv.insert(local_id.clone(), true);
                let transcript = self
                    .transcripts
                    .entry(local_id.clone())
                    .or_insert_with(|| Transcript {
                        local_id: local_id.clone(),
                        turns: Vec::new(),
                    });
                if !transcript.turns.iter().any(|t| t.turn_id == turn_id) {
                    if let Some(pending) = transcript
                        .turns
                        .iter_mut()
                        .find(|t| t.turn_id.starts_with("pending-"))
                    {
                        pending.turn_id = turn_id;
                    } else {
                        transcript.turns.push(TurnRecord {
                            turn_id,
                            user_text: "(Continued turn)".to_string(),
                            created_at_ms: now_ms(),
                            steps: Vec::new(),
                            usage: None,
                            denied_actions: Vec::new(),
                        });
                    }
                }
                None
            }
            FrontendStreamEvent::StepDelta {
                local_id,
                turn_id,
                step,
                ..
            } => {
                let transcript = self
                    .transcripts
                    .entry(local_id.clone())
                    .or_insert_with(|| Transcript {
                        local_id,
                        turns: Vec::new(),
                    });
                if let Some(turn) = transcript.turns.iter_mut().find(|t| t.turn_id == turn_id) {
                    if let Some(existing) = turn.steps.iter_mut().find(|s| {
                        s.step_index == step.step_index
                            && (s.kind == step.kind
                                || (s.kind == StepKind::Tool
                                    && step.kind == StepKind::PermissionDenied))
                    }) {
                        *existing = step;
                    } else {
                        turn.steps.push(step);
                    }
                }
                None
            }
            FrontendStreamEvent::TurnFinished {
                local_id,
                turn_id,
                status,
                usage,
                denied_actions,
                error,
            } => {
                if let Some(transcript) = self.transcripts.get_mut(&local_id) {
                    if let Some(turn) = transcript.turns.iter_mut().find(|t| t.turn_id == turn_id) {
                        if usage.is_some() {
                            turn.usage = usage;
                        }
                        if !denied_actions.is_empty() {
                            turn.denied_actions = denied_actions;
                        }
                        for step in &mut turn.steps {
                            if step.status == StepStatus::Active {
                                step.status = if status == "ERROR" {
                                    StepStatus::Error
                                } else {
                                    StepStatus::Done
                                };
                            }
                        }
                    }
                }
                if status == "ERROR" {
                    self.last_error_by_conv.insert(
                        local_id.clone(),
                        error.unwrap_or_else(|| "Turn failed".to_string()),
                    );
                } else {
                    self.last_error_by_conv.remove(&local_id);
                }

                if status == "SUCCESS" {
                    if let Some(next_prompt) = self
                        .queued_prompts_by_conv
                        .get_mut(&local_id)
                        .and_then(|q| q.pop_front())
                    {
                        self.in_flight_by_conv.insert(local_id.clone(), true);
                        return Some((local_id, next_prompt));
                    }
                }
                self.in_flight_by_conv.insert(local_id, false);
                None
            }
        }
    }
}

pub fn format_relative_age(ts_ms: u64) -> String {
    if ts_ms == 0 {
        return String::new();
    }
    let now = now_ms();
    let diff_sec = now.saturating_sub(ts_ms) / 1000;
    if diff_sec < 60 {
        "now".to_string()
    } else if diff_sec < 3600 {
        format!("{}m", diff_sec / 60)
    } else if diff_sec < 86_400 {
        format!("{}h", diff_sec / 3600)
    } else {
        format!("{}d", diff_sec / 86_400)
    }
}

pub fn format_compact_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}
