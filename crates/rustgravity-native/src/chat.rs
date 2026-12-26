use crate::overview_panel::{render_conv_more_menu, OverviewAction};
use crate::state::{format_relative_age, NativeAppState};
use crate::theme::{
    card_frame, icon_button, paint_icon, status_pill, user_bubble_frame, IconKind,
};
use egui::{Label, Margin, RichText, ScrollArea, Stroke, TextWrapMode};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use rustgravity_core::models::{ExecutionMode, StepKind, StepStatus};

pub enum ChatAction {
    ExpandSidebar,
    ToggleOverview,
    ToggleRightPanel,
    InspectToolOutput,
    ApproveRetry {
        conv_id: String,
        mode: ExecutionMode,
        turn_id: String,
    },
    DismissDenial(String),
    OpenAuthSettings,
    Overview(OverviewAction),
}

/// 1:1 Rust translation of `src/ui/chat.ts` + `.rg-canvas-header` + `.rg-chat-column` (`780px`).
pub fn render_chat_area(
    ctx: &egui::Context,
    state: &NativeAppState,
    md_cache: &mut CommonMarkCache,
) -> Option<ChatAction> {
    let p = state.palette;
    let mut action: Option<ChatAction> = None;

    egui::CentralPanel::default()
        .frame(
            egui::Frame::none()
                .fill(p.bg_canvas)
                .inner_margin(Margin::ZERO),
        )
        .show(ctx, |ui| {
            let active_conv = state.active_conversation();
            let proj_name = state
                .effective_project_id()
                .and_then(|pid| state.projects.iter().find(|pr| pr.id == pid))
                .map(|pr| pr.name.as_str())
                .unwrap_or("Workspace");
            let conv_title = active_conv
                .map(|c| c.title.as_str())
                .unwrap_or("New Conversation");

            let has_running_tool = state
                .active_conv_id
                .as_deref()
                .and_then(|cid| state.transcripts.get(cid))
                .map(|t| {
                    t.turns.iter().any(|turn| {
                        turn.steps.iter().any(|s| {
                            matches!(s.kind, StepKind::Tool | StepKind::PermissionDenied)
                                && s.status == StepStatus::Active
                        })
                    })
                })
                .unwrap_or(false);

            // 40px Canvas Header (matches `.rg-canvas-header`)
            egui::Frame::none()
                .fill(p.bg_topbar)
                .stroke(Stroke::new(1.0, p.border_subtle))
                .inner_margin(Margin::symmetric(14.0, 8.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if !state.sidebar_open
                            && icon_button(
                                ui,
                                p,
                                IconKind::PanelLeft,
                                false,
                                "Expand sidebar (Ctrl+B)",
                            )
                            .clicked()
                        {
                            action = Some(ChatAction::ExpandSidebar);
                        }
                        ui.label(RichText::new(proj_name).color(p.text_muted));
                        ui.label(RichText::new("/").color(p.text_muted));
                        ui.add(
                            Label::new(RichText::new(conv_title).strong().color(p.text_primary))
                                .truncate(),
                        );

                        if let Some(cid) = state.active_conv_id.as_deref() {
                            if state.is_conv_busy(cid) {
                                ui.spinner();
                            }
                        }

                        // Right 3 vector icon buttons: Right Panel, Overview, Conv More (zero tofu boxes!)
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(
                                ui,
                                p,
                                IconKind::PanelRight,
                                state.right_panel_open,
                                "Toggle Right Side Panel (Ctrl+Shift+B)",
                            )
                            .clicked()
                            {
                                action = Some(ChatAction::ToggleRightPanel);
                            }
                            let ov_resp = icon_button(
                                ui,
                                p,
                                IconKind::OverviewList,
                                state.overview_open && !state.right_panel_open,
                                "Toggle Overview panel",
                            );
                            if has_running_tool {
                                ui.painter().circle_filled(
                                    egui::pos2(ov_resp.rect.right() - 4.0, ov_resp.rect.top() + 4.0),
                                    3.0,
                                    p.accent_green,
                                );
                            }
                            if ov_resp.clicked() {
                                action = Some(ChatAction::ToggleOverview);
                            }
                            if let Some(ov_act) = render_conv_more_menu(ui, state) {
                                action = Some(ChatAction::Overview(ov_act));
                            }
                        });
                    });
                });

            // Sticky top health / auth banner (matches `.rg-sticky-top-slot`)
            if let Some(banner) = &state.status_banner {
                egui::Frame::none()
                    .inner_margin(Margin::symmetric(20.0, 6.0))
                    .show(ui, |ui| {
                        ui.add(Label::new(RichText::new(banner).color(p.accent_amber)).wrap());
                    });
            }

            if !state.agy_health.found {
                egui::Frame::none()
                    .inner_margin(Margin::symmetric(20.0, 8.0))
                    .show(ui, |ui| {
                        card_frame(p).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new("Antigravity CLI (`agy`) Not Found").strong());
                            ui.add(
                                Label::new(
                                    RichText::new(&state.agy_health.install_hint)
                                        .monospace()
                                        .small()
                                        .color(p.text_muted),
                                )
                                .wrap(),
                            );
                        });
                    });
            } else if !state.agy_health.authenticated {
                egui::Frame::none()
                    .inner_margin(Margin::symmetric(20.0, 8.0))
                    .show(ui, |ui| {
                        card_frame(p).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(
                                        "One-Time Google Sign-In required for `agy` CLI.",
                                    )
                                    .color(p.accent_amber),
                                );
                                if ui.button("Sign In in Settings").clicked() {
                                    action = Some(ChatAction::OpenAuthSettings);
                                }
                            });
                        });
                    });
            }

            // Capture live CentralPanel width BEFORE ScrollArea so opening Right Panel ALWAYS reflows & wraps!
            let panel_w = ui.available_width();
            let col_w = (panel_w - 36.0).clamp(200.0, 780.0);
            let side_pad = ((panel_w - col_w) * 0.5).max(12.0);

            ScrollArea::vertical()
                .id_salt("rg_chat_scroll")
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    egui::Frame::none()
                        .inner_margin(Margin {
                            left: side_pad,
                            right: side_pad,
                            top: 18.0,
                            bottom: 18.0,
                        })
                        .show(ui, |ui| {
                            ui.set_min_width(col_w);
                            ui.set_max_width(col_w);
                            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);

                            let Some(cid) = state.active_conv_id.clone() else {
                                render_empty_hero(ui, p);
                                return;
                            };

                            let turns = state
                                .transcripts
                                .get(&cid)
                                .map(|t| t.turns.as_slice())
                                .unwrap_or(&[]);

                            if turns.is_empty() {
                                render_empty_hero(ui, p);
                            } else {
                                let last_idx = turns.len().saturating_sub(1);
                                let verbose = state.settings.conversation_steps == "verbose";

                                for (idx, turn) in turns.iter().enumerate() {
                                    // User message bubble: right-aligned (max 78% of column width), matching `.rg-user-msg`
                                    let bubble_max = (col_w * 0.78).max(160.0);
                                    let left_push = (col_w - bubble_max).max(0.0);
                                    egui::Frame::none()
                                        .inner_margin(Margin {
                                            left: left_push,
                                            right: 0.0,
                                            top: 0.0,
                                            bottom: 0.0,
                                        })
                                        .show(ui, |ui| {
                                            ui.set_max_width(bubble_max);
                                            user_bubble_frame(p).show(ui, |ui| {
                                                ui.set_max_width(bubble_max - 28.0);
                                                ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                                                CommonMarkViewer::new()
                                                    .max_image_width(Some((bubble_max - 28.0) as usize))
                                                    .show(ui, md_cache, &turn.user_text);
                                            });
                                        });
                                    ui.add_space(10.0);

                                    // Assistant steps
                                    for step in &turn.steps {
                                        match step.kind {
                                            StepKind::Thinking => {
                                                card_frame(p).show(ui, |ui| {
                                                    ui.set_width(ui.available_width());
                                                    let dur = step
                                                        .duration_seconds
                                                        .map(|d| format!(" - {:.1}s", d))
                                                        .unwrap_or_default();
                                                    let st_color = match step.status {
                                                        StepStatus::Active => p.accent_blue,
                                                        StepStatus::Done => p.accent_green,
                                                        StepStatus::Error => p.accent_red,
                                                    };
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            RichText::new(format!("Thinking{dur}"))
                                                                .color(p.text_secondary),
                                                        );
                                                        status_pill(
                                                            ui,
                                                            &format!("{:?}", step.status),
                                                            st_color,
                                                        );
                                                    });
                                                    egui::CollapsingHeader::new("Reasoning")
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
                                                                Label::new(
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
                                                let dur = step
                                                    .duration_seconds
                                                    .map(|d| format!(" - {:.1}s", d))
                                                    .unwrap_or_default();
                                                let st_color = match step.status {
                                                    StepStatus::Active => p.accent_blue,
                                                    StepStatus::Done => p.accent_green,
                                                    StepStatus::Error => p.accent_red,
                                                };
                                                card_frame(p).show(ui, |ui| {
                                                    ui.set_width(ui.available_width());
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "Tool: {tname}{dur}"
                                                            ))
                                                            .strong(),
                                                        );
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                status_pill(
                                                                    ui,
                                                                    &format!("{:?}", step.status),
                                                                    st_color,
                                                                );
                                                                if ui
                                                                    .small_button("Output")
                                                                    .on_hover_text(
                                                                        "Inspect output in Right Side Panel",
                                                                    )
                                                                    .clicked()
                                                                {
                                                                    action = Some(
                                                                        ChatAction::InspectToolOutput,
                                                                    );
                                                                }
                                                            },
                                                        );
                                                    });
                                                    egui::CollapsingHeader::new("Details")
                                                        .id_salt(format!(
                                                            "tool_{}_{}",
                                                            turn.turn_id, step.step_index
                                                        ))
                                                        .default_open(
                                                            step.kind == StepKind::PermissionDenied
                                                                || verbose,
                                                        )
                                                        .show(ui, |ui| {
                                                            if let Some(params) =
                                                                &step.tool_params_json
                                                            {
                                                                ui.add(
                                                                    Label::new(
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
                                                                    Label::new(
                                                                        RichText::new(o)
                                                                            .monospace()
                                                                            .size(11.5),
                                                                    )
                                                                    .wrap(),
                                                                );
                                                            }
                                                            if let Some(e) = &step.error_message {
                                                                ui.add(
                                                                    Label::new(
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
                                                    .show(ui, md_cache, &step.text);
                                                ui.add_space(8.0);
                                            }
                                            StepKind::UserInput => {}
                                        }
                                    }

                                    if idx == last_idx
                                        && state.is_conv_busy(&cid)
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

                                    // Inline permission required card (1:1 with `chat.ts`)
                                    let has_denial = idx == last_idx
                                        && !state.dismissed_denial_turns.contains(&turn.turn_id)
                                        && (!turn.denied_actions.is_empty()
                                            || turn.steps.iter().any(|s| {
                                                s.kind == StepKind::PermissionDenied
                                            }));
                                    if has_denial {
                                        card_frame(p).show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            let denied_desc = if turn.denied_actions.is_empty() {
                                                "Tool execution blocked in Request Review"
                                                    .to_string()
                                            } else {
                                                turn.denied_actions.join(", ")
                                            };
                                            ui.label(
                                                RichText::new(format!(
                                                    "Permission required ({denied_desc})"
                                                ))
                                                .strong()
                                                .color(p.accent_amber),
                                            );
                                            ui.add_space(4.0);
                                            ui.horizontal_wrapped(|ui| {
                                                if ui.button("Approve (Accept Edits)").clicked() {
                                                    action = Some(ChatAction::ApproveRetry {
                                                        conv_id: cid.clone(),
                                                        mode: ExecutionMode::AcceptEdits,
                                                        turn_id: turn.turn_id.clone(),
                                                    });
                                                }
                                                if ui.button("Approve Turn (Turbo)").clicked() {
                                                    action = Some(ChatAction::ApproveRetry {
                                                        conv_id: cid.clone(),
                                                        mode: ExecutionMode::Turbo,
                                                        turn_id: turn.turn_id.clone(),
                                                    });
                                                }
                                                if ui.button("Keep Denied").clicked() {
                                                    action = Some(ChatAction::DismissDenial(
                                                        turn.turn_id.clone(),
                                                    ));
                                                }
                                            });
                                        });
                                        ui.add_space(6.0);
                                    }

                                    // Turn footer (`Copy` + age + tokens)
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
                                            .map(|u| format!("  |  {} tokens", u.total_tokens))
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

                                    ui.add_space(16.0);
                                }
                            }

                            if let Some(err) = state.last_error_by_conv.get(&cid) {
                                card_frame(p).show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new("Session Error")
                                            .strong()
                                            .color(p.accent_red),
                                    );
                                    ui.add(Label::new(RichText::new(err)).wrap());
                                });
                            }
                        });
                });
        });

    action
}

fn render_empty_hero(ui: &mut egui::Ui, p: crate::theme::Palette) {
    ui.add_space(64.0);
    ui.vertical_centered(|ui| {
        paint_icon(ui, IconKind::Logo, 38.0, p.accent_blue);
        ui.add_space(8.0);
        ui.label(RichText::new("RustGravity").strong().size(20.0));
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "Lightweight native desktop workspace powered by Google Antigravity CLI (agy).",
            )
            .color(p.text_muted),
        );
        ui.label(
            RichText::new("Select a project folder on the left or send a prompt below to begin.")
                .small()
                .color(p.text_muted),
        );
    });
}
