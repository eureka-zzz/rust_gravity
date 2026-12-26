use crate::state::{format_relative_age, NativeAppState};
use crate::theme::{
    icon_button, mini_icon_button, paint_chevron_rotated, paint_icon, paint_icon_in_rect, IconKind,
    Palette,
};
use egui::{Color32, Label, Margin, Rect, RichText, Rounding, ScrollArea, Sense, Stroke, Ui, Vec2};
use rustgravity_core::models::ConversationMeta;
use std::collections::HashMap;

pub enum SidebarAction {
    ToggleSidebar,
    NewConversation(Option<String>),
    AddProject,
    RemoveProject(String),
    SelectProject {
        project_id: String,
        first_conv_id: Option<String>,
    },
    ToggleProjectCollapse(String),
    SelectConversation(String),
    TogglePin(String),
    StartRename(String, String),
    DeleteConversation(String),
    OpenSettings,
}

/// 1:1 Rust translation of `src/ui/sidebar.ts` + `src/styles/app.css` sidebar layout.
pub fn render_sidebar(
    ctx: &egui::Context,
    state: &mut NativeAppState,
    focus_search_next: &mut bool,
) -> Option<SidebarAction> {
    if !state.sidebar_open {
        return None;
    }

    let p = state.palette;
    let mut action: Option<SidebarAction> = None;

    egui::SidePanel::left("rg_sidebar")
        .resizable(true)
        .default_width(264.0)
        .width_range(200.0..=440.0)
        .frame(
            egui::Frame::none()
                .fill(p.bg_sidebar)
                .stroke(Stroke::new(1.0, p.border_subtle))
                .inner_margin(Margin::ZERO),
        )
        .show(ctx, |ui| {
            ui.set_clip_rect(ui.max_rect());

            // Bottom pinned Settings footer (matches `.rg-sidebar-footer`)
            egui::TopBottomPanel::bottom("rg_sidebar_footer")
                .frame(
                    egui::Frame::none()
                        .fill(p.bg_sidebar)
                        .stroke(Stroke::new(1.0, p.border_subtle))
                        .inner_margin(Margin::symmetric(10.0, 8.0)),
                )
                .show_inside(ui, |ui| {
                    // Unified full-row Settings button: tight 8px icon-label gap + gray hover highlight
                    let (row_rect, row_resp) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 32.0),
                        Sense::click(),
                    );
                    if row_resp.hovered() {
                        ui.painter()
                            .rect_filled(row_rect, Rounding::same(7.0), p.bg_pill);
                    }
                    let fg = if row_resp.hovered() {
                        p.text_primary
                    } else {
                        p.text_secondary
                    };
                    let icon_rect = Rect::from_center_size(
                        egui::pos2(row_rect.left() + 16.0, row_rect.center().y),
                        Vec2::splat(14.0),
                    );
                    paint_icon_in_rect(ui.painter(), icon_rect, IconKind::Settings, fg);
                    ui.painter().text(
                        egui::pos2(row_rect.left() + 31.0, row_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        "Settings",
                        egui::FontId::proportional(13.0),
                        fg,
                    );
                    if row_resp.clicked() {
                        action = Some(SidebarAction::OpenSettings);
                    }
                });

            // Top sidebar header + New Conversation + Search (matches `.rg-sidebar-top`)
            egui::Frame::none()
                .inner_margin(Margin::symmetric(12.0, 10.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        paint_icon(ui, IconKind::Logo, 18.0, p.accent_blue);
                        ui.label(
                            RichText::new("RustGravity")
                                .strong()
                                .size(13.5)
                                .color(p.text_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(
                                ui,
                                p,
                                IconKind::PanelLeft,
                                false,
                                "Collapse sidebar (Ctrl+B)",
                            )
                            .clicked()
                            {
                                action = Some(SidebarAction::ToggleSidebar);
                            }
                        });
                    });

                    ui.add_space(8.0);

                    // Exact `.rg-new-conv-btn` styling: pill bg + card border
                    let new_btn = egui::Button::new(
                        RichText::new("+  New Conversation").color(p.text_primary),
                    )
                    .fill(p.bg_pill)
                    .stroke(Stroke::new(1.0, p.border_card))
                    .rounding(Rounding::same(8.0));
                    if ui
                        .add_sized([ui.available_width(), 32.0], new_btn)
                        .clicked()
                    {
                        action = Some(SidebarAction::NewConversation(
                            state.active_project_id.clone(),
                        ));
                    }

                    ui.add_space(6.0);

                    let search_resp = ui.add(
                        egui::TextEdit::singleline(&mut state.sidebar_search)
                            .id(egui::Id::new("rg_sidebar_search"))
                            .hint_text("Filter conversations...")
                            .desired_width(f32::INFINITY),
                    );
                    if *focus_search_next {
                        search_resp.request_focus();
                        *focus_search_next = false;
                    }
                });

            // Scrollable list (matches `.rg-sidebar-scroll`)
            let query = state.sidebar_search.trim().to_ascii_lowercase();
            let active_conv_id = state.active_conv_id.clone();
            let active_proj_id = state.active_project_id.clone();
            let project_names: HashMap<String, String> = state
                .projects
                .iter()
                .map(|pr| (pr.id.clone(), pr.name.clone()))
                .collect();

            let filtered_convs: Vec<ConversationMeta> = if query.is_empty() {
                state.conversations.clone()
            } else {
                state
                    .conversations
                    .iter()
                    .filter(|c| {
                        let pname = c
                            .project_id
                            .as_ref()
                            .and_then(|pid| project_names.get(pid))
                            .map(|s| s.as_str())
                            .unwrap_or("");
                        c.title.to_ascii_lowercase().contains(&query)
                            || pname.to_ascii_lowercase().contains(&query)
                    })
                    .cloned()
                    .collect()
            };

            egui::Frame::none()
                .inner_margin(Margin::symmetric(8.0, 2.0))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt("rg_sidebar_scroll")
                        .show(ui, |ui| {
                            // Pinned Conversations
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("Pinned Conversations")
                                    .small()
                                    .strong()
                                    .color(p.text_muted),
                            );
                            ui.add_space(2.0);
                            let pinned: Vec<&ConversationMeta> =
                                filtered_convs.iter().filter(|c| c.pinned).collect();
                            if pinned.is_empty() {
                                ui.label(
                                    RichText::new("No pinned chats")
                                        .small()
                                        .color(p.text_muted),
                                );
                            } else {
                                for conv in pinned {
                                    let badge = conv
                                        .project_id
                                        .as_ref()
                                        .and_then(|pid| project_names.get(pid))
                                        .map(|s| s.as_str());
                                    render_conv_row(
                                        ui,
                                        p,
                                        conv,
                                        active_conv_id.as_deref(),
                                        badge,
                                        &mut action,
                                    );
                                }
                            }

                            // Projects section header + Add Project button
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Projects")
                                        .small()
                                        .strong()
                                        .color(p.text_muted),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if mini_icon_button(
                                            ui,
                                            p,
                                            IconKind::Plus,
                                            "Add Project Folder",
                                        )
                                        .clicked()
                                        {
                                            action = Some(SidebarAction::AddProject);
                                        }
                                    },
                                );
                            });
                            ui.add_space(2.0);

                            if state.projects.is_empty() {
                                ui.label(
                                    RichText::new(
                                        "Click + above to register a workspace folder",
                                    )
                                    .small()
                                    .color(p.text_muted),
                                );
                            } else {
                                for proj in &state.projects {
                                    let proj_convs: Vec<&ConversationMeta> = filtered_convs
                                        .iter()
                                        .filter(|c| c.project_id.as_deref() == Some(proj.id.as_str()))
                                        .collect();
                                    let is_collapsed = query.is_empty()
                                        && state.collapsed_projects.contains(&proj.id);
                                    let is_active_proj =
                                        active_proj_id.as_deref() == Some(proj.id.as_str());

                                    let proj_row_id =
                                        ui.make_persistent_id(format!("proj_row_{}", proj.id));
                                    let proj_hovered = ui.ctx().data(|d| {
                                        d.get_temp::<bool>(proj_row_id).unwrap_or(false)
                                    });
                                    let row_bg = if proj_hovered {
                                        p.bg_pill_hover
                                    } else if is_active_proj {
                                        p.bg_pill
                                    } else {
                                        p.bg_elevated
                                    };
                                    let row_stroke = if proj_hovered || is_active_proj {
                                        p.border_composer
                                    } else {
                                        p.border_card
                                    };
                                    let proj_frame = egui::Frame::none()
                                        .fill(row_bg)
                                        .stroke(Stroke::new(1.0, row_stroke))
                                        .rounding(Rounding::same(7.0))
                                        .inner_margin(Margin::symmetric(6.0, 5.0))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                let open_t = ui.ctx().animate_bool(
                                                    ui.make_persistent_id(format!(
                                                        "proj_chev_{}",
                                                        proj.id
                                                    )),
                                                    !is_collapsed,
                                                );
                                                let (chev_rect, chev_resp) = ui
                                                    .allocate_exact_size(
                                                        Vec2::splat(20.0),
                                                        Sense::click(),
                                                    );
                                                if chev_resp.hovered() {
                                                    ui.painter().rect_filled(
                                                        chev_rect,
                                                        Rounding::same(4.0),
                                                        p.bg_pill_hover,
                                                    );
                                                }
                                                let angle = (1.0 - open_t)
                                                    * -std::f32::consts::FRAC_PI_2;
                                                let ic_rect = Rect::from_center_size(
                                                    chev_rect.center(),
                                                    Vec2::splat(11.0),
                                                );
                                                paint_chevron_rotated(
                                                    ui.painter(),
                                                    ic_rect,
                                                    angle,
                                                    if chev_resp.hovered() {
                                                        p.text_primary
                                                    } else {
                                                        p.text_muted
                                                    },
                                                );
                                                if chev_resp
                                                    .on_hover_text(if is_collapsed {
                                                        "Expand"
                                                    } else {
                                                        "Collapse"
                                                    })
                                                    .clicked()
                                                {
                                                    action = Some(
                                                        SidebarAction::ToggleProjectCollapse(
                                                            proj.id.clone(),
                                                        ),
                                                    );
                                                }
                                                paint_icon(
                                                    ui,
                                                    IconKind::Folder,
                                                    13.0,
                                                    if is_active_proj || proj_hovered {
                                                        p.accent_blue
                                                    } else {
                                                        p.text_muted
                                                    },
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        if mini_icon_button(
                                                            ui,
                                                            p,
                                                            IconKind::Plus,
                                                            &format!("New chat in {}", proj.name),
                                                        )
                                                        .clicked()
                                                        {
                                                            action = Some(
                                                                SidebarAction::NewConversation(
                                                                    Some(proj.id.clone()),
                                                                ),
                                                            );
                                                        }
                                                        ui.with_layout(
                                                            egui::Layout::left_to_right(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                let lbl = Label::new(
                                                                    RichText::new(&proj.name)
                                                                        .strong()
                                                                        .color(
                                                                            if is_active_proj
                                                                                || proj_hovered
                                                                            {
                                                                                p.text_primary
                                                                            } else {
                                                                                p.text_secondary
                                                                            },
                                                                        ),
                                                                )
                                                                .truncate()
                                                                .sense(Sense::click());
                                                                let lbl_resp = ui
                                                                    .add(lbl)
                                                                    .on_hover_text(&proj.path);
                                                                if lbl_resp.clicked() {
                                                                    action = Some(
                                                                        SidebarAction::SelectProject {
                                                                            project_id: proj
                                                                                .id
                                                                                .clone(),
                                                                            first_conv_id: proj_convs
                                                                                .first()
                                                                                .map(|c| {
                                                                                    c.local_id
                                                                                        .clone()
                                                                                }),
                                                                        },
                                                                    );
                                                                }
                                                                lbl_resp.context_menu(|ui| {
                                                                    if ui
                                                                        .button("New Chat in Project")
                                                                        .clicked()
                                                                    {
                                                                        action = Some(
                                                                            SidebarAction::NewConversation(
                                                                                Some(proj.id.clone()),
                                                                            ),
                                                                        );
                                                                        ui.close_menu();
                                                                    }
                                                                    ui.separator();
                                                                    if ui
                                                                        .button(
                                                                            RichText::new(
                                                                                "Delete Project",
                                                                            )
                                                                            .color(p.accent_red),
                                                                        )
                                                                        .clicked()
                                                                    {
                                                                        action = Some(
                                                                            SidebarAction::RemoveProject(
                                                                                proj.id.clone(),
                                                                            ),
                                                                        );
                                                                        ui.close_menu();
                                                                    }
                                                                });
                                                            },
                                                        );
                                                    },
                                                );
                                            });
                                        });
                                    let is_hov_now = proj_frame.response.hovered()
                                        || ui.rect_contains_pointer(proj_frame.response.rect);
                                    ui.ctx().data_mut(|d| d.insert_temp(proj_row_id, is_hov_now));

                                    if !is_collapsed {
                                        ui.indent(format!("proj_convs_{}", proj.id), |ui| {
                                            for conv in proj_convs {
                                                render_conv_row(
                                                    ui,
                                                    p,
                                                    conv,
                                                    active_conv_id.as_deref(),
                                                    None,
                                                    &mut action,
                                                );
                                            }
                                        });
                                    }
                                    ui.add_space(4.0);
                                }
                            }

                            // Not In Project
                            let ungrouped: Vec<&ConversationMeta> = filtered_convs
                                .iter()
                                .filter(|c| c.project_id.is_none())
                                .collect();
                            if !ungrouped.is_empty() {
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("Not In Project")
                                        .small()
                                        .strong()
                                        .color(p.text_muted),
                                );
                                ui.add_space(2.0);
                                for conv in ungrouped {
                                    render_conv_row(
                                        ui,
                                        p,
                                        conv,
                                        active_conv_id.as_deref(),
                                        None,
                                        &mut action,
                                    );
                                }
                            }
                        });
                });
        });

    action
}

/// Exact `.rg-conv-item` row: shows relative age at rest, swaps to inline Pin/Rename/Delete on hover.
fn render_conv_row(
    ui: &mut Ui,
    p: Palette,
    conv: &ConversationMeta,
    active_id: Option<&str>,
    project_badge: Option<&str>,
    action: &mut Option<SidebarAction>,
) {
    let is_active = active_id == Some(conv.local_id.as_str());
    let row_id = ui.make_persistent_id(format!("conv_row_{}", conv.local_id));
    let was_hovered = ui.ctx().data(|d| d.get_temp::<bool>(row_id).unwrap_or(false));

    let bg = if is_active {
        p.bg_pill
    } else if was_hovered {
        Color32::from_rgba_unmultiplied(255, 255, 255, 10)
    } else {
        Color32::TRANSPARENT
    };

    let frame_resp = egui::Frame::none()
        .fill(bg)
        .rounding(Rounding::same(7.0))
        .inner_margin(Margin::symmetric(8.0, 5.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if was_hovered {
                        if mini_icon_button(ui, p, IconKind::Trash, "Delete").clicked() {
                            *action = Some(SidebarAction::DeleteConversation(
                                conv.local_id.clone(),
                            ));
                        }
                        if mini_icon_button(ui, p, IconKind::Edit, "Rename").clicked() {
                            *action = Some(SidebarAction::StartRename(
                                conv.local_id.clone(),
                                conv.title.clone(),
                            ));
                        }
                        let star_icon = if conv.pinned {
                            IconKind::StarFilled
                        } else {
                            IconKind::StarOutline
                        };
                        if mini_icon_button(
                            ui,
                            p,
                            star_icon,
                            if conv.pinned { "Unpin" } else { "Pin" },
                        )
                        .clicked()
                        {
                            *action = Some(SidebarAction::TogglePin(conv.local_id.clone()));
                        }
                    } else {
                        let age = format_relative_age(conv.updated_at_ms);
                        if !age.is_empty() {
                            ui.label(RichText::new(age).small().color(p.text_muted));
                        }
                    }

                    // Fill remaining left width as clickable conversation selector + right-click context menu
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let rem_w = ui.available_width().max(24.0);
                        ui.vertical(|ui| {
                            ui.set_min_width(rem_w);
                            let rich = if is_active {
                                RichText::new(&conv.title).strong().color(p.text_primary)
                            } else {
                                RichText::new(&conv.title).color(p.text_secondary)
                            };
                            let lbl_resp = ui.add(
                                Label::new(rich).truncate().sense(Sense::click()),
                            );
                            if lbl_resp.clicked() {
                                *action = Some(SidebarAction::SelectConversation(
                                    conv.local_id.clone(),
                                ));
                            }
                            lbl_resp.context_menu(|ui| {
                                if ui
                                    .button(if conv.pinned { "Unpin" } else { "Pin" })
                                    .clicked()
                                {
                                    *action = Some(SidebarAction::TogglePin(conv.local_id.clone()));
                                    ui.close_menu();
                                }
                                if ui.button("Rename").clicked() {
                                    *action = Some(SidebarAction::StartRename(
                                        conv.local_id.clone(),
                                        conv.title.clone(),
                                    ));
                                    ui.close_menu();
                                }
                                ui.separator();
                                if ui
                                    .button(
                                        RichText::new("Delete Conversation").color(p.accent_red),
                                    )
                                    .clicked()
                                {
                                    *action = Some(SidebarAction::DeleteConversation(
                                        conv.local_id.clone(),
                                    ));
                                    ui.close_menu();
                                }
                            });
                            if let Some(badge) = project_badge {
                                ui.add(
                                    Label::new(RichText::new(badge).small().color(p.text_muted))
                                        .truncate(),
                                );
                            }
                        });
                    });
                });
            });
        });

    let hovered_now = frame_resp.response.hovered()
        || ui.rect_contains_pointer(frame_resp.response.rect);
    ui.ctx().data_mut(|d| d.insert_temp(row_id, hovered_now));
}
