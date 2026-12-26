use crate::state::{format_relative_age, NativeAppState, RightPanelTab};
use crate::theme::{card_frame, icon_button, mini_icon_button, status_pill, IconKind};
use egui::{Align2, Area, Id, Order, RichText, Ui};
use rustgravity_core::models::{StepKind, StepStatus, Transcript};

pub enum OverviewAction {
    CloseOverview,
    OpenRightTab(RightPanelTab),
    OpenArtifact(String),
    OpenPluginsSettings,
    RenameActive,
    TogglePinActive,
    ToggleRemoteSettings,
    CopyTranscriptMarkdown,
    CopyConversationId,
    DeleteActive,
}

/// Formats active transcript as Markdown (1:1 with `conv-menu-copy-markdown` in `src/main.ts`).
pub fn format_transcript_markdown(title: &str, transcript: &Transcript) -> String {
    let mut out = format!("# {title}\n\n");
    for (idx, turn) in transcript.turns.iter().enumerate() {
        out.push_str(&format!("## Turn {}\n\n**User:**\n{}\n\n", idx + 1, turn.user_text));
        for step in &turn.steps {
            if step.kind == StepKind::AgentResponse && !step.text.is_empty() {
                out.push_str(&format!("**Assistant:**\n{}\n\n", step.text));
            }
        }
    }
    out
}

/// 1:1 Rust translation of `renderConvMoreMenuHtml` with crisp symmetrical vertical 3-dots icon.
pub fn render_conv_more_menu(
    ui: &mut Ui,
    state: &mut NativeAppState,
) -> Option<OverviewAction> {
    let p = state.palette;
    let active_conv = state.active_conversation();
    let has_conv = active_conv.is_some();
    let pinned_label = if active_conv.map(|c| c.pinned).unwrap_or(false) {
        "Unpin"
    } else {
        "Pin"
    };
    let remote_on = state
        .remote_status
        .as_ref()
        .map(|r| r.running)
        .unwrap_or(false);

    let mut action: Option<OverviewAction> = None;

    let btn_resp = icon_button(
        ui,
        p,
        IconKind::MoreVertical,
        state.conv_menu_open,
        "Conversation menu",
    );
    if btn_resp.clicked() {
        state.conv_menu_open = !state.conv_menu_open;
    }

    if state.conv_menu_open {
        let menu_pos = egui::pos2(btn_resp.rect.right(), btn_resp.rect.bottom() + 4.0);
        let area_resp = Area::new(Id::new("rg_conv_more_popup"))
            .order(Order::Foreground)
            .fixed_pos(menu_pos)
            .pivot(Align2::RIGHT_TOP)
            .show(ui.ctx(), |ui| {
                card_frame(p).show(ui, |ui| {
                    ui.set_width(210.0);
                    ui.vertical(|ui| {
                        if ui
                            .add_enabled(
                                has_conv,
                                egui::Button::new("Rename").min_size(egui::vec2(190.0, 26.0)),
                            )
                            .clicked()
                        {
                            action = Some(OverviewAction::RenameActive);
                            state.conv_menu_open = false;
                        }
                        if ui
                            .add_enabled(
                                has_conv,
                                egui::Button::new(pinned_label).min_size(egui::vec2(190.0, 26.0)),
                            )
                            .clicked()
                        {
                            action = Some(OverviewAction::TogglePinActive);
                            state.conv_menu_open = false;
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Remote Control").clicked() {
                                action = Some(OverviewAction::ToggleRemoteSettings);
                                state.conv_menu_open = false;
                            }
                            status_pill(
                                ui,
                                if remote_on { "ON" } else { "OFF" },
                                if remote_on { p.accent_green } else { p.text_muted },
                            );
                        });
                        if ui
                            .add(
                                egui::Button::new("Plugins & Skills  >")
                                    .min_size(egui::vec2(190.0, 26.0)),
                            )
                            .clicked()
                        {
                            action = Some(OverviewAction::OpenPluginsSettings);
                            state.conv_menu_open = false;
                        }
                        ui.separator();
                        if ui
                            .add_enabled(
                                has_conv,
                                egui::Button::new("Copy Transcript")
                                    .min_size(egui::vec2(190.0, 26.0)),
                            )
                            .clicked()
                        {
                            action = Some(OverviewAction::CopyTranscriptMarkdown);
                            state.conv_menu_open = false;
                        }
                        if ui
                            .add_enabled(
                                has_conv,
                                egui::Button::new("Copy Conversation ID")
                                    .min_size(egui::vec2(190.0, 26.0)),
                            )
                            .clicked()
                        {
                            action = Some(OverviewAction::CopyConversationId);
                            state.conv_menu_open = false;
                        }
                        if has_conv {
                            ui.separator();
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Delete Conversation").color(p.accent_red),
                                    )
                                    .min_size(egui::vec2(190.0, 26.0)),
                                )
                                .clicked()
                            {
                                action = Some(OverviewAction::DeleteActive);
                                state.conv_menu_open = false;
                            }
                        }
                    });
                });
            });

        // Close on click outside
        if ui.input(|i| i.pointer.any_click())
            && !btn_resp.hovered()
            && !area_resp.response.hovered()
            && !ui.rect_contains_pointer(area_resp.response.rect)
        {
            state.conv_menu_open = false;
        }
    }

    action
}

/// 1:1 Rust translation of `renderFloatingOverviewHtml` (`src/ui/overview_panel.ts`).
pub fn render_floating_overview(
    ctx: &egui::Context,
    state: &NativeAppState,
) -> Option<OverviewAction> {
    if !state.overview_open || state.right_panel_open {
        return None;
    }

    let p = state.palette;
    let mut action: Option<OverviewAction> = None;

    let active_cid = state.active_conv_id.as_deref();
    let transcript = active_cid.and_then(|cid| state.transcripts.get(cid));
    let overview = active_cid.and_then(|cid| state.overview_by_conv.get(cid));

    let diff_count = state.git_diff.as_ref().map(|d| d.files.len()).unwrap_or(0);
    let plugins_count = state
        .customizations
        .as_ref()
        .map(|c| c.plugins.len())
        .unwrap_or(0);
    let subagents_count = overview.map(|o| o.subagents.len()).unwrap_or(0);
    let artifacts = overview.map(|o| o.artifacts.as_slice()).unwrap_or(&[]);

    let mut live_tool_count = 0usize;
    let mut active_tool_count = 0usize;
    let mut recent_tools: Vec<(String, StepStatus)> = Vec::new();
    if let Some(t) = transcript {
        for turn in t.turns.iter().rev() {
            for step in turn.steps.iter().rev() {
                if matches!(step.kind, StepKind::Tool | StepKind::PermissionDenied) {
                    live_tool_count += 1;
                    if step.status == StepStatus::Active {
                        active_tool_count += 1;
                    }
                    if recent_tools.len() < 4 {
                        let name = step.tool_name.as_deref().unwrap_or("tool").to_string();
                        recent_tools.push((name, step.status));
                    }
                }
            }
        }
    }
    let brain_tasks_count = overview.map(|o| o.brain_tasks.len()).unwrap_or(0);
    let total_tasks = live_tool_count + brain_tasks_count;

    Area::new(Id::new("rg_floating_overview"))
        .order(Order::Foreground)
        .anchor(Align2::RIGHT_TOP, [-16.0, 82.0])
        .show(ctx, |ui| {
            card_frame(p).show(ui, |ui| {
                ui.set_width(268.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Overview").strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if mini_icon_button(ui, p, IconKind::Close, "Close Overview").clicked() {
                            action = Some(OverviewAction::CloseOverview);
                        }
                    });
                });
                ui.separator();

                // Quick nav rows
                ui.horizontal(|ui| {
                    if ui.button("Review").clicked() {
                        action = Some(OverviewAction::OpenRightTab(RightPanelTab::Review));
                    }
                    if diff_count > 0 {
                        status_pill(ui, &diff_count.to_string(), p.accent_blue);
                    }
                    if ui.button("Files").clicked() {
                        action = Some(OverviewAction::OpenRightTab(RightPanelTab::Files));
                    }
                    if ui.button("Terminal").clicked() {
                        action = Some(OverviewAction::OpenRightTab(RightPanelTab::Tasks));
                    }
                    if active_tool_count > 0 {
                        status_pill(ui, "live", p.accent_green);
                    }
                });
                ui.horizontal(|ui| {
                    if ui
                        .button(if plugins_count > 0 {
                            format!("Plugins ({plugins_count})  >")
                        } else {
                            "Plugins  >".to_string()
                        })
                        .clicked()
                    {
                        action = Some(OverviewAction::OpenPluginsSettings);
                    }
                    ui.label(
                        RichText::new(format!("Subagents: {subagents_count}"))
                            .small()
                            .color(p.text_muted),
                    );
                });

                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Background Tasks").small().strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(total_tasks.to_string())
                                .small()
                                .color(p.text_muted),
                        );
                    });
                });
                if recent_tools.is_empty() {
                    ui.label(
                        RichText::new("No tasks recorded yet")
                            .small()
                            .color(p.text_muted),
                    );
                } else {
                    for (name, st) in recent_tools {
                        ui.horizontal(|ui| {
                            if ui.small_button(&name).clicked() {
                                action = Some(OverviewAction::OpenRightTab(RightPanelTab::Tasks));
                            }
                            let c = match st {
                                StepStatus::Active => p.accent_blue,
                                StepStatus::Done => p.accent_green,
                                StepStatus::Error => p.accent_red,
                            };
                            status_pill(ui, &format!("{st:?}"), c);
                        });
                    }
                }

                if !artifacts.is_empty() {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Artifacts").small().strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(artifacts.len().to_string())
                                    .small()
                                    .color(p.text_muted),
                            );
                        });
                    });
                    for art in artifacts.iter().take(5) {
                        ui.horizontal(|ui| {
                            if ui.small_button(&art.title).clicked() {
                                action = Some(OverviewAction::OpenArtifact(art.filename.clone()));
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format_relative_age(art.updated_at_ms))
                                        .small()
                                        .color(p.text_muted),
                                );
                            });
                        });
                    }
                    if artifacts.len() > 5 && ui.small_button("See all").clicked() {
                        action = Some(OverviewAction::OpenRightTab(RightPanelTab::Artifacts));
                    }
                }
            });
        });

    action
}
