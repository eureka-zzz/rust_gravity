use crate::state::{format_relative_age, NativeAppState, RightPanelTab};
use crate::theme::{card_frame, mini_icon_button, status_pill, IconKind};
use egui::{Color32, RichText, ScrollArea, Ui};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use rustgravity_core::models::{StepKind, StepStatus};

pub enum RightPanelAction {
    SwitchTab(RightPanelTab),
    RefreshGitDiff(Option<String>),
    PreviewWorkspaceFile(String),
    PreviewArtifact(String),
    MentionFileInComposer(String),
    Close,
}

pub fn render_right_panel(
    ctx: &egui::Context,
    state: &mut NativeAppState,
    md_cache: &mut CommonMarkCache,
) -> Option<RightPanelAction> {
    if !state.right_panel_open {
        return None;
    }

    let mut action: Option<RightPanelAction> = None;
    let p = state.palette;

    egui::SidePanel::right("rg_right_panel")
        .resizable(true)
        .default_width(390.0)
        .min_width(290.0)
        .frame(
            egui::Frame::none()
                .fill(p.bg_sidebar)
                .stroke(egui::Stroke::new(1.0, p.border_subtle))
                .inner_margin(egui::Margin::same(10.0)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                for (tab, label) in [
                    (RightPanelTab::Review, "Review"),
                    (RightPanelTab::Files, "Files"),
                    (RightPanelTab::Tasks, "Tasks"),
                    (RightPanelTab::Artifacts, "Artifacts"),
                ] {
                    if ui
                        .selectable_label(state.right_panel_tab == tab, label)
                        .clicked()
                    {
                        action = Some(RightPanelAction::SwitchTab(tab));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if mini_icon_button(ui, p, IconKind::Close, "Close Panel").clicked() {
                        action = Some(RightPanelAction::Close);
                    }
                });
            });
            ui.separator();

            match state.right_panel_tab {
                RightPanelTab::Review => render_review_tab(ui, state, &mut action),
                RightPanelTab::Files => render_files_tab(ui, state, &mut action),
                RightPanelTab::Tasks => render_tasks_tab(ui, state),
                RightPanelTab::Artifacts => {
                    render_artifacts_tab(ui, state, md_cache, &mut action)
                }
            }
        });

    action
}

fn render_review_tab(
    ui: &mut Ui,
    state: &mut NativeAppState,
    action: &mut Option<RightPanelAction>,
) {
    let p = state.palette;
    ui.horizontal(|ui| {
        if ui.button("Refresh Diff").clicked() {
            *action = Some(RightPanelAction::RefreshGitDiff(
                state.diff_file_filter.clone(),
            ));
        }
        if state.diff_file_filter.is_some() && ui.button("Show All").clicked() {
            state.diff_file_filter = None;
            *action = Some(RightPanelAction::RefreshGitDiff(None));
        }
    });
    ui.add_space(4.0);

    let Some(diff) = state.git_diff.as_ref() else {
        ui.label(RichText::new("Loading workspace git changes...").color(p.text_muted));
        return;
    };
    if !diff.is_git_repo {
        ui.label(RichText::new("Active workspace is not a Git repository.").color(p.text_muted));
        return;
    }

    if diff.files.is_empty() {
        ui.label(RichText::new("Working tree clean.").color(p.text_muted));
    } else {
        ScrollArea::vertical()
            .id_salt("right_review_files")
            .max_height(150.0)
            .show(ui, |ui| {
                for f in &diff.files {
                    let selected = state.diff_file_filter.as_deref() == Some(f.path.as_str());
                    let label = format!("[{}] {}", f.status, f.path);
                    if ui.selectable_label(selected, label).clicked() {
                        state.diff_file_filter = Some(f.path.clone());
                        *action = Some(RightPanelAction::RefreshGitDiff(Some(f.path.clone())));
                    }
                }
            });
    }

    ui.separator();
    egui::Frame::none()
        .fill(p.bg_code)
        .rounding(egui::Rounding::same(8.0))
        .inner_margin(egui::Margin::same(8.0))
        .show(ui, |ui| {
            ui.style_mut().interaction.selectable_labels = true;
            ScrollArea::both()
                .id_salt("right_review_diff_text")
                .show(ui, |ui| {
                    if diff.diff_text.is_empty() {
                        ui.label(RichText::new("(No unstaged diff output)").color(p.text_muted));
                        return;
                    }
                    for line in diff.diff_text.lines() {
                        let color = if line.starts_with('+') && !line.starts_with("+++") {
                            Color32::from_rgb(74, 222, 128)
                        } else if line.starts_with('-') && !line.starts_with("---") {
                            Color32::from_rgb(248, 113, 113)
                        } else if line.starts_with("@@") {
                            Color32::from_rgb(96, 165, 250)
                        } else {
                            p.text_secondary
                        };
                        ui.label(RichText::new(line).monospace().size(11.5).color(color));
                    }
                });
        });
}

fn render_files_tab(
    ui: &mut Ui,
    state: &mut NativeAppState,
    action: &mut Option<RightPanelAction>,
) {
    let p = state.palette;
    ui.add(
        egui::TextEdit::singleline(&mut state.files_filter_query)
            .hint_text("Filter workspace files...")
            .desired_width(f32::INFINITY),
    );
    ui.add_space(4.0);

    let needle = state.files_filter_query.trim().to_ascii_lowercase();
    let mut clicked_file: Option<String> = None;

    ScrollArea::vertical()
        .id_salt("right_files_list")
        .max_height(190.0)
        .show(ui, |ui| {
            let mut count = 0usize;
            for f in &state.workspace_files {
                if !needle.is_empty() && !f.to_ascii_lowercase().contains(&needle) {
                    continue;
                }
                let selected = state
                    .selected_file_preview
                    .as_ref()
                    .map(|pr| pr.path.as_str() == f.as_str())
                    .unwrap_or(false);
                if ui
                    .selectable_label(selected, RichText::new(f).monospace().size(12.0))
                    .clicked()
                {
                    clicked_file = Some(f.clone());
                }
                count += 1;
                if count >= 120 {
                    break;
                }
            }
            if count == 0 {
                ui.label(RichText::new("No matching project files.").color(p.text_muted));
            }
        });

    if let Some(path) = clicked_file {
        *action = Some(RightPanelAction::PreviewWorkspaceFile(path));
    }

    ui.separator();
    if let Some(err) = &state.file_preview_error {
        ui.label(RichText::new(err).color(p.accent_red));
        return;
    }

    let Some(preview) = state.selected_file_preview.clone() else {
        ui.label(
            RichText::new("Select a workspace file above to inspect its contents.")
                .color(p.text_muted),
        );
        return;
    };

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{} ({} B)", preview.path, preview.size_bytes))
                .monospace()
                .strong()
                .size(11.5),
        );
        if ui.small_button("@Mention").clicked() {
            *action = Some(RightPanelAction::MentionFileInComposer(
                preview.path.clone(),
            ));
        }
        if ui.small_button("Copy").clicked() {
            ui.ctx().copy_text(preview.content.clone());
        }
    });
    if preview.truncated {
        ui.label(
            RichText::new("Preview truncated at 256 KB cap.")
                .small()
                .color(p.accent_amber),
        );
    }
    egui::Frame::none()
        .fill(p.bg_code)
        .rounding(egui::Rounding::same(8.0))
        .inner_margin(egui::Margin::same(8.0))
        .show(ui, |ui| {
            ui.style_mut().interaction.selectable_labels = true;
            ScrollArea::both()
                .id_salt("right_file_preview_body")
                .show(ui, |ui| {
                    ui.label(RichText::new(&preview.content).monospace().size(11.5));
                });
        });
}

fn render_tasks_tab(ui: &mut Ui, state: &NativeAppState) {
    let p = state.palette;
    let Some(cid) = state.active_conv_id.as_deref() else {
        ui.label(RichText::new("No active conversation.").color(p.text_muted));
        return;
    };

    ScrollArea::vertical()
        .id_salt("right_tasks_scroll")
        .show(ui, |ui| {
            ui.label(RichText::new("Live Tool Steps").strong());
            ui.add_space(4.0);
            let mut found_tool = false;
            if let Some(transcript) = state.transcripts.get(cid) {
                for (t_idx, turn) in transcript.turns.iter().enumerate() {
                    for step in &turn.steps {
                        if matches!(step.kind, StepKind::Tool | StepKind::PermissionDenied) {
                            found_tool = true;
                            let name = step.tool_name.as_deref().unwrap_or("tool");
                            let status_color = match step.status {
                                StepStatus::Active => p.accent_blue,
                                StepStatus::Done => p.accent_green,
                                StepStatus::Error => p.accent_red,
                            };
                            card_frame(p).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("Turn {} • {}", t_idx + 1, name))
                                            .strong(),
                                    );
                                    status_pill(ui, &format!("{:?}", step.status), status_color);
                                });
                                egui::CollapsingHeader::new("Inspect Input / Output")
                                    .id_salt(format!(
                                        "task_step_{}_{}",
                                        turn.turn_id, step.step_index
                                    ))
                                    .show(ui, |ui| {
                                        if let Some(params) = &step.tool_params_json {
                                            if !params.is_empty() {
                                                ui.label(
                                                    RichText::new(params).monospace().size(11.0),
                                                );
                                            }
                                        }
                                        if let Some(out) = &step.tool_output {
                                            if !out.is_empty() {
                                                ui.separator();
                                                ui.label(RichText::new(out).monospace().size(11.0));
                                            }
                                        }
                                        if let Some(err) = &step.error_message {
                                            if !err.is_empty() {
                                                ui.label(
                                                    RichText::new(err)
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(p.accent_red),
                                                );
                                            }
                                        }
                                    });
                            });
                            ui.add_space(4.0);
                        }
                    }
                }
            }
            if !found_tool {
                ui.label(
                    RichText::new("No live tool executions in this conversation.")
                        .color(p.text_muted),
                );
            }

            if let Some(ov) = state.overview_by_conv.get(cid) {
                if !ov.brain_tasks.is_empty() {
                    ui.add_space(10.0);
                    ui.separator();
                    ui.label(RichText::new("Background Brain Task Logs").strong());
                    for task in &ov.brain_tasks {
                        card_frame(p).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&task.filename).monospace().strong());
                                ui.label(
                                    RichText::new(format_relative_age(task.updated_at_ms))
                                        .small()
                                        .color(p.text_muted),
                                );
                            });
                            if !task.preview_line.is_empty() {
                                ui.label(
                                    RichText::new(&task.preview_line)
                                        .small()
                                        .color(p.text_muted),
                                );
                            }
                        });
                        ui.add_space(4.0);
                    }
                }
            }
        });
}

fn render_artifacts_tab(
    ui: &mut Ui,
    state: &mut NativeAppState,
    md_cache: &mut CommonMarkCache,
    action: &mut Option<RightPanelAction>,
) {
    let p = state.palette;
    let Some(cid) = state.active_conv_id.as_deref() else {
        ui.label(RichText::new("No active conversation.").color(p.text_muted));
        return;
    };

    let artifacts = state
        .overview_by_conv
        .get(cid)
        .map(|ov| ov.artifacts.clone())
        .unwrap_or_default();

    if artifacts.is_empty() {
        ui.label(
            RichText::new("No brain artifacts recorded for this conversation.")
                .color(p.text_muted),
        );
        return;
    }

    ScrollArea::vertical()
        .id_salt("right_artifacts_list")
        .max_height(160.0)
        .show(ui, |ui| {
            for art in &artifacts {
                let selected = state
                    .selected_artifact_preview
                    .as_ref()
                    .map(|pr| pr.path.ends_with(&art.filename))
                    .unwrap_or(false);
                if ui
                    .selectable_label(selected, format!("{} ({})", art.title, art.filename))
                    .clicked()
                {
                    *action = Some(RightPanelAction::PreviewArtifact(art.filename.clone()));
                }
            }
        });

    ui.separator();
    if let Some(err) = &state.artifact_preview_error {
        ui.label(RichText::new(err).color(p.accent_red));
        return;
    }

    let Some(preview) = state.selected_artifact_preview.clone() else {
        ui.label(RichText::new("Select an artifact above to view.").color(p.text_muted));
        return;
    };

    ui.horizontal(|ui| {
        ui.label(RichText::new(&preview.path).monospace().strong().size(11.5));
        if ui.small_button("Copy").clicked() {
            ui.ctx().copy_text(preview.content.clone());
        }
    });
    ScrollArea::vertical()
        .id_salt("right_artifact_preview")
        .show(ui, |ui| {
            if preview.path.ends_with(".md") {
                CommonMarkViewer::new().show(ui, md_cache, &preview.content);
            } else {
                ui.label(RichText::new(&preview.content).monospace().size(11.5));
            }
        });
}
