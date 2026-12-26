use rustgravity_core::models::{
    AgyHealth, AppSettings, ConversationMeta, ConversationOverview, ExecutionMode,
    FilePreviewContent, FrontendStreamEvent, GitDiffSummary, ModelEntry, Project, StepKind,
    StepStatus, Transcript, TurnRecord,
};
use rustgravity_core::storage::now_ms;
use std::collections::{HashMap, HashSet, VecDeque};

pub const MAX_CACHED_TRANSCRIPTS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightPanelTab {
    Review,
    Files,
    Tasks,
}

pub enum BgResult {
    Synced {
        projects: Vec<Project>,
        conversations: Vec<ConversationMeta>,
    },
    Health(AgyHealth),
    Models(Vec<ModelEntry>),
    TranscriptLoaded {
        local_id: String,
        transcript: Transcript,
    },
    GitDiffLoaded {
        project_id: Option<String>,
        diff: GitDiffSummary,
    },
    WorkspaceFilesLoaded {
        project_id: String,
        files: Vec<String>,
    },
    FilePreviewLoaded(Result<FilePreviewContent, String>),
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
}

pub struct NativeAppState {
    pub settings: AppSettings,
    pub projects: Vec<Project>,
    pub conversations: Vec<ConversationMeta>,
    pub models: Vec<ModelEntry>,
    pub agy_health: AgyHealth,
    pub active_conv_id: Option<String>,
    pub active_project_id: Option<String>,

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

    // Right panel state (#3: Review diff, Workspace files + preview, Tasks)
    pub right_panel_open: bool,
    pub right_panel_tab: RightPanelTab,
    pub git_diff: Option<GitDiffSummary>,
    pub diff_file_filter: Option<String>,
    pub workspace_files: Vec<String>,
    pub files_filter_query: String,
    pub selected_file_preview: Option<FilePreviewContent>,
    pub file_preview_error: Option<String>,
    pub overview_by_conv: HashMap<String, ConversationOverview>,
    pub status_banner: Option<String>,
}

impl NativeAppState {
    pub fn new(
        settings: AppSettings,
        projects: Vec<Project>,
        conversations: Vec<ConversationMeta>,
        models: Vec<ModelEntry>,
        agy_health: AgyHealth,
    ) -> Self {
        let mut state = Self {
            settings,
            projects,
            conversations,
            models,
            agy_health,
            active_conv_id: None,
            active_project_id: None,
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
            right_panel_open: false,
            right_panel_tab: RightPanelTab::Review,
            git_diff: None,
            diff_file_filter: None,
            workspace_files: Vec::new(),
            files_filter_query: String::new(),
            selected_file_preview: None,
            file_preview_error: None,
            overview_by_conv: HashMap::new(),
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

        let mut latest_by_proj: HashMap<&str, u64> = HashMap::new();
        for conv in &self.conversations {
            if let Some(pid) = conv.project_id.as_deref() {
                let ts = if conv.updated_at_ms > 0 {
                    conv.updated_at_ms
                } else {
                    conv.created_at_ms
                };
                let entry = latest_by_proj.entry(pid).or_insert(0);
                if ts > *entry {
                    *entry = ts;
                }
            }
        }
        let latest_owned: HashMap<String, u64> = latest_by_proj
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();

        self.projects.sort_by(|a, b| {
            let ta = latest_owned.get(&a.id).copied().unwrap_or(a.created_at_ms);
            let tb = latest_owned.get(&b.id).copied().unwrap_or(b.created_at_ms);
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

    /// Applies stream events directly in-place inside Rust memory (no JSON IPC, no array re-cloning).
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
