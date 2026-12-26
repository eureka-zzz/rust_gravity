use crate::state::{format_compact_tokens, NativeAppState, SettingsTab};
use crate::theme::{
    card_frame, color_to_hex, draw_qr_code, parse_hex_color, play_native_chime, status_pill,
    windows_close_button, THEME_PRESETS,
};
use egui::{ProgressBar, RichText, ScrollArea, Ui};
use rustgravity_core::models::{ExecutionMode, QueueMode, SendKey};

pub enum SettingsAction {
    SaveSettings { reload_fonts: bool },
    RefreshUsageAndAnalytics,
    RefreshCustomizations(bool),
    TogglePlugin {
        name: String,
        source: String,
        enabled: bool,
    },
    DeleteSkill(String),
    StartAgyLogin,
    CompleteAgyLogin(String),
    CancelAgyLogin,
    LogoutAgy,
    RemoteControl(String),
    SetRemoteDeviceName(String),
    ClearLocalCaches,
    RemoveProject(String),
    AddProject,
    Close,
}

pub fn render_settings_modal(
    ctx: &egui::Context,
    state: &mut NativeAppState,
) -> Option<SettingsAction> {
    if !state.settings_open {
        return None;
    }

    let mut action: Option<SettingsAction> = None;
    let mut open = state.settings_open;
    let palette = state.palette;

    // Semi-transparent click-outside backdrop (matches `.rg-modal-backdrop` in RustGravity!)
    let screen_rect = ctx.screen_rect();
    egui::Area::new(egui::Id::new("rg_settings_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen_rect.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen_rect.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, egui::Color32::from_rgba_unmultiplied(0, 0, 0, 155));
            if resp.clicked() {
                open = false;
            }
        });

    let win_w = (screen_rect.width() - 64.0).clamp(580.0, 780.0);
    let win_h = (screen_rect.height() - 64.0).clamp(420.0, 560.0);
    let nav_width = 166.0;
    let body_width = (win_w - nav_width - 60.0).max(320.0);
    let inner_h = (win_h - 54.0).max(340.0);

    egui::Window::new("Settings")
        .id(egui::Id::new("rg_settings_modal"))
        .order(egui::Order::Foreground)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .fixed_size([win_w, win_h])
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(palette.bg_elevated)
                .stroke(egui::Stroke::new(1.0, palette.border_composer)),
        )
        .show(ctx, |ui| {
            // Custom header bar with wide Windows-style close button flush at top-right
            ui.horizontal(|ui| {
                ui.label(RichText::new("Settings").strong().size(15.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if windows_close_button(ui, palette, "Close Settings (Esc)").clicked() {
                        open = false;
                    }
                });
            });
            ui.separator();

            ui.horizontal_top(|ui| {
                // Left vertical navigation rail (fixed width, zero feedback loop!)
                egui::Frame::none()
                    .fill(palette.bg_sidebar)
                    .stroke(egui::Stroke::new(1.0, palette.border_subtle))
                    .rounding(egui::Rounding::same(8.0))
                    .inner_margin(egui::Margin::same(8.0))
                    .show(ui, |ui| {
                        ui.set_width(nav_width - 16.0);
                        ui.set_height(inner_h - 16.0);
                        ui.vertical(|ui| {
                            ui.set_width(nav_width - 16.0);
                            let tabs = [
                                (SettingsTab::General, "General"),
                                (SettingsTab::Appearance, "Appearance"),
                                (SettingsTab::Models, "Models & Usage"),
                                (SettingsTab::Customizations, "Customizations"),
                                (SettingsTab::Projects, "Projects"),
                                (SettingsTab::Account, "Account & Remote"),
                                (SettingsTab::Storage, "Storage"),
                                (SettingsTab::Shortcuts, "Shortcuts"),
                                (SettingsTab::About, "About"),
                            ];
                            for (tab, label) in tabs {
                                let selected = state.settings_tab == tab;
                                let btn = egui::SelectableLabel::new(
                                    selected,
                                    RichText::new(label).color(if selected {
                                        palette.accent_blue
                                    } else {
                                        palette.text_primary
                                    }),
                                );
                                if ui.add_sized([ui.available_width(), 30.0], btn).clicked() {
                                    state.settings_tab = tab;
                                    if tab == SettingsTab::Models && state.token_analytics.is_none()
                                    {
                                        action = Some(SettingsAction::RefreshUsageAndAnalytics);
                                    } else if tab == SettingsTab::Customizations
                                        && state.customizations.is_none()
                                    {
                                        action =
                                            Some(SettingsAction::RefreshCustomizations(false));
                                    }
                                }
                            }
                        });
                    });

                ui.add_space(10.0);

                // Right vertical scrollable body pane (strictly clamped to fixed window size)
                ui.vertical(|ui| {
                    ui.set_width(body_width);
                    ui.set_max_width(body_width);
                    ui.set_height(inner_h);
                    ScrollArea::vertical()
                        .id_salt("rg_settings_body_scroll")
                        .auto_shrink([false, false])
                        .max_height(inner_h)
                        .show(ui, |ui| {
                            ui.set_width(body_width - 14.0);
                            ui.set_max_width(body_width - 14.0);
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                            match state.settings_tab {
                                SettingsTab::General => {
                                    render_general_tab(ui, state, &mut action)
                                }
                                SettingsTab::Appearance => {
                                    render_appearance_tab(ui, state, &mut action)
                                }
                                SettingsTab::Models => render_models_tab(ui, state, &mut action),
                                SettingsTab::Customizations => {
                                    render_customizations_tab(ui, state, &mut action)
                                }
                                SettingsTab::Projects => {
                                    render_projects_tab(ui, state, &mut action)
                                }
                                SettingsTab::Account => {
                                    render_account_tab(ui, state, &mut action)
                                }
                                SettingsTab::Storage => {
                                    render_storage_tab(ui, state, &mut action)
                                }
                                SettingsTab::Shortcuts => render_shortcuts_tab(ui, state),
                                SettingsTab::About => render_about_tab(ui, state),
                            }
                        });
                });
            });
        });

    if !open {
        state.settings_open = false;
        if action.is_none() {
            action = Some(SettingsAction::Close);
        }
    }

    action
}

fn render_general_tab(
    ui: &mut Ui,
    state: &mut NativeAppState,
    action: &mut Option<SettingsAction>,
) {
    let p = state.palette;
    ui.heading("General");
    ui.label(
        RichText::new("Configure agent execution, prompt queueing, and session behavior.")
            .color(p.text_muted),
    );
    ui.add_space(8.0);

    let mut changed = false;
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label("Default Execution Mode:");
            egui::ComboBox::from_id_salt("settings_default_mode")
                .selected_text(format!("{:?}", state.settings.default_mode))
                .show_ui(ui, |ui| {
                    for mode in [
                        ExecutionMode::RequestReview,
                        ExecutionMode::AcceptEdits,
                        ExecutionMode::Plan,
                        ExecutionMode::Turbo,
                    ] {
                        if ui
                            .selectable_label(
                                state.settings.default_mode == mode,
                                format!("{:?}", mode),
                            )
                            .clicked()
                        {
                            state.settings.default_mode = mode;
                            changed = true;
                        }
                    }
                });
        });

        ui.horizontal(|ui| {
            ui.label("Message Queue Mode:");
            if ui
                .radio_value(&mut state.settings.queue_mode, QueueMode::Queue, "Queue")
                .changed()
            {
                changed = true;
            }
            if ui
                .radio_value(
                    &mut state.settings.queue_mode,
                    QueueMode::Immediate,
                    "Immediate (Interrupt)",
                )
                .changed()
            {
                changed = true;
            }
        });

        ui.horizontal(|ui| {
            ui.label("Send Shortcut:");
            if ui
                .radio_value(&mut state.settings.send_key, SendKey::Enter, "Enter")
                .changed()
            {
                changed = true;
            }
            if ui
                .radio_value(
                    &mut state.settings.send_key,
                    SendKey::CtrlEnter,
                    "Ctrl+Enter",
                )
                .changed()
            {
                changed = true;
            }
        });

        ui.separator();
        if ui
            .checkbox(&mut state.settings.sandbox_enabled, "Enable agy sandbox mode")
            .changed()
        {
            changed = true;
        }
        if ui
            .checkbox(
                &mut state.settings.auto_prewarm,
                "Auto-prewarm warm agy sessions on switch",
            )
            .changed()
        {
            changed = true;
        }
        if ui
            .checkbox(
                &mut state.settings.prevent_sleep,
                "Prevent system sleep while RustGravity is open",
            )
            .changed()
        {
            changed = true;
        }
        let mut verbose = state.settings.conversation_steps == "verbose";
        if ui
            .checkbox(&mut verbose, "Expand thinking & tool steps by default")
            .changed()
        {
            state.settings.conversation_steps = if verbose {
                "verbose".to_string()
            } else {
                "default".to_string()
            };
            changed = true;
        }
    });

    if changed {
        *action = Some(SettingsAction::SaveSettings {
            reload_fonts: false,
        });
    }
}

fn render_appearance_tab(
    ui: &mut Ui,
    state: &mut NativeAppState,
    action: &mut Option<SettingsAction>,
) {
    let p = state.palette;
    ui.heading("Appearance & Text Customization");
    ui.label(
        RichText::new("Customize theme presets, font family, font size, contrast, custom colors, and chime.")
            .color(p.text_muted),
    );
    ui.add_space(8.0);

    let mut changed = false;
    let mut reload_fonts = false;

    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Theme Preset").strong());
        ui.horizontal_wrapped(|ui| {
            for preset in THEME_PRESETS {
                if ui
                    .selectable_label(state.settings.theme_preset == preset.id, preset.label)
                    .clicked()
                {
                    state.settings.theme_preset = preset.id.to_string();
                    state.settings.theme_mode = preset.mode.to_string();
                    state.settings.custom_bg = preset.bg.to_string();
                    state.settings.custom_fg = preset.fg.to_string();
                    state.settings.custom_accent = preset.accent.to_string();
                    changed = true;
                }
            }
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label("Font Family:");
            egui::ComboBox::from_id_salt("settings_font_family")
                .selected_text(match state.settings.font_family.as_str() {
                    "google-sans" => "Clean Sans (Segoe / Noto)",
                    "jetbrains-mono" => "Monospace (Cascadia / Consolas)",
                    _ => "System UI (Segoe UI / Inter)",
                })
                .show_ui(ui, |ui| {
                    for (val, label) in [
                        ("inter", "System UI (Segoe UI / Inter)"),
                        ("google-sans", "Clean Sans (Segoe / Noto)"),
                        ("jetbrains-mono", "Monospace (Cascadia / Consolas)"),
                    ] {
                        if ui
                            .selectable_label(state.settings.font_family == val, label)
                            .clicked()
                        {
                            state.settings.font_family = val.to_string();
                            changed = true;
                            reload_fonts = true;
                        }
                    }
                });
        });

        ui.horizontal(|ui| {
            ui.label("Font Size:");
            let mut fs = state.settings.font_size as i32;
            if ui
                .add(egui::Slider::new(&mut fs, 12..=18).suffix(" px"))
                .changed()
            {
                state.settings.font_size = fs as u8;
                changed = true;
            }
        });

        ui.horizontal(|ui| {
            ui.label("Contrast:");
            if ui
                .selectable_label(state.settings.contrast != "strong", "Default")
                .clicked()
            {
                state.settings.contrast = "default".to_string();
                changed = true;
            }
            if ui
                .selectable_label(state.settings.contrast == "strong", "Strong")
                .clicked()
            {
                state.settings.contrast = "strong".to_string();
                changed = true;
            }
        });

        ui.separator();
        ui.label(RichText::new("Custom Colors").strong());
        ui.horizontal(|ui| {
            let mut bg = parse_hex_color(&state.settings.custom_bg).unwrap_or(p.bg_canvas);
            ui.label("Background:");
            if ui.color_edit_button_srgba(&mut bg).changed() {
                state.settings.custom_bg = color_to_hex(bg);
                changed = true;
            }

            let mut fg = parse_hex_color(&state.settings.custom_fg).unwrap_or(p.text_primary);
            ui.label("Text:");
            if ui.color_edit_button_srgba(&mut fg).changed() {
                state.settings.custom_fg = color_to_hex(fg);
                changed = true;
            }

            let mut acc = parse_hex_color(&state.settings.custom_accent).unwrap_or(p.accent_blue);
            ui.label("Accent:");
            if ui.color_edit_button_srgba(&mut acc).changed() {
                state.settings.custom_accent = color_to_hex(acc);
                changed = true;
            }
        });

        ui.separator();
        ui.horizontal(|ui| {
            if ui
                .checkbox(
                    &mut state.settings.sound_enabled,
                    "Play native OS chime on turn completion",
                )
                .changed()
            {
                changed = true;
            }
            if ui.small_button("Test Chime").clicked() {
                play_native_chime(true);
            }
        });
    });

    if changed {
        *action = Some(SettingsAction::SaveSettings { reload_fonts });
    }
}

fn render_models_tab(
    ui: &mut Ui,
    state: &mut NativeAppState,
    action: &mut Option<SettingsAction>,
) {
    let p = state.palette;
    ui.horizontal(|ui| {
        ui.heading("Models & Token Analytics");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Refresh").clicked() {
                *action = Some(SettingsAction::RefreshUsageAndAnalytics);
            }
            if state.analytics_loading {
                ui.spinner();
            }
        });
    });
    ui.add_space(6.0);

    if let Some(usage) = &state.usage_snapshot {
        card_frame(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Server Quota").strong());
            ui.add_space(4.0);
            for grp in &usage.groups {
                ui.label(RichText::new(&grp.name).small().color(p.text_muted));
                for b in &grp.buckets {
                    let frac = b.remaining_fraction.clamp(0.0, 1.0) as f32;
                    let pct = (frac * 100.0).round() as u32;
                    ui.horizontal(|ui| {
                        ui.label(&b.name);
                        ui.add(
                            ProgressBar::new(frac)
                                .desired_width(170.0)
                                .text(format!("{pct}% remaining")),
                        );
                    });
                }
            }
        });
        ui.add_space(8.0);
    }

    if let Some(analytics) = &state.token_analytics {
        card_frame(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Local Token Analytics ({} conversations scanned)",
                        analytics.scanned_conversations
                    ))
                    .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Copy Table").clicked() {
                        let mut md = format!(
                            "### Local Token Analytics\n- Last 24h: {} direct I/O ({} in / {} out / {} cache_read)\n- All-Time: {} direct I/O ({} in / {} out / {} cache_read)\n\n| Model | Direct I/O | Input | Output | Cache Read | Share |\n| --- | ---: | ---: | ---: | ---: | ---: |\n",
                            analytics.last_24h.direct_io_tokens,
                            analytics.last_24h.input_tokens,
                            analytics.last_24h.output_tokens,
                            analytics.last_24h.cache_read_tokens,
                            analytics.all_time.direct_io_tokens,
                            analytics.all_time.input_tokens,
                            analytics.all_time.output_tokens,
                            analytics.all_time.cache_read_tokens,
                        );
                        for row in &analytics.models {
                            md.push_str(&format!(
                                "| {} | {} | {} | {} | {} | {:.1}% |\n",
                                row.model,
                                row.direct_io_tokens,
                                row.input_tokens,
                                row.output_tokens,
                                row.cache_read_tokens,
                                row.share_fraction * 100.0
                            ));
                        }
                        ui.ctx().copy_text(md);
                    }
                });
            });
            ui.add_space(6.0);
            ui.columns(2, |cols| {
                let hit_24 = {
                    let denom = analytics.last_24h.input_tokens + analytics.last_24h.cache_read_tokens;
                    if denom > 0 {
                        ((analytics.last_24h.cache_read_tokens as f64 / denom as f64) * 100.0).round() as u32
                    } else {
                        0
                    }
                };
                cols[0].group(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Last 24h").small().color(p.text_muted));
                        status_pill(ui, &format!("{hit_24}% cache hit"), p.accent_green);
                    });
                    ui.label(
                        RichText::new(format!(
                            "{} direct I/O",
                            format_compact_tokens(analytics.last_24h.direct_io_tokens)
                        ))
                        .strong()
                        .size(16.0),
                    );
                    ui.label(
                        RichText::new(format!(
                            "In {} • Out {} • Cache {}",
                            format_compact_tokens(analytics.last_24h.input_tokens),
                            format_compact_tokens(analytics.last_24h.output_tokens),
                            format_compact_tokens(analytics.last_24h.cache_read_tokens),
                        ))
                        .small()
                        .color(p.text_muted),
                    );
                });

                let hit_all = {
                    let denom = analytics.all_time.input_tokens + analytics.all_time.cache_read_tokens;
                    if denom > 0 {
                        ((analytics.all_time.cache_read_tokens as f64 / denom as f64) * 100.0).round() as u32
                    } else {
                        0
                    }
                };
                cols[1].group(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("All-Time").small().color(p.text_muted));
                        status_pill(ui, &format!("{hit_all}% cache hit"), p.accent_blue);
                    });
                    ui.label(
                        RichText::new(format!(
                            "{} direct I/O",
                            format_compact_tokens(analytics.all_time.direct_io_tokens)
                        ))
                        .strong()
                        .size(16.0),
                    );
                    ui.label(
                        RichText::new(format!(
                            "In {} • Out {} • Cache {}",
                            format_compact_tokens(analytics.all_time.input_tokens),
                            format_compact_tokens(analytics.all_time.output_tokens),
                            format_compact_tokens(analytics.all_time.cache_read_tokens),
                        ))
                        .small()
                        .color(p.text_muted),
                    );
                });
            });

            if !analytics.models.is_empty() {
                let max_direct = analytics
                    .models
                    .iter()
                    .map(|r| r.direct_io_tokens)
                    .max()
                    .unwrap_or(1)
                    .max(1);
                ui.add_space(8.0);
                ui.label(RichText::new("Top Models").strong());
                for row in analytics.models.iter().take(10) {
                    let frac = (row.direct_io_tokens as f32 / max_direct as f32).clamp(0.03, 1.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&row.model).monospace().size(12.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{:.1}% • {}",
                                    row.share_fraction * 100.0,
                                    format_compact_tokens(row.direct_io_tokens)
                                ))
                                .small()
                                .color(p.text_muted),
                            );
                        });
                    });
                    ui.add(ProgressBar::new(frac).desired_height(4.0));
                    ui.add_space(3.0);
                }
            }
        });
    } else {
        ui.label(
            RichText::new("Click Refresh to compute local token analytics.").color(p.text_muted),
        );
    }
}

fn render_customizations_tab(
    ui: &mut Ui,
    state: &mut NativeAppState,
    action: &mut Option<SettingsAction>,
) {
    let p = state.palette;
    ui.horizontal(|ui| {
        ui.heading("Customizations");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Rescan").clicked() {
                *action = Some(SettingsAction::RefreshCustomizations(true));
            }
        });
    });
    ui.add_space(6.0);

    let Some(cust) = state.customizations.clone() else {
        ui.label(RichText::new("Loading local ~/.gemini customizations...").color(p.text_muted));
        return;
    };

    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let total = cust.rules_tokens + cust.skills_tokens + cust.mcp_tokens;
        ui.label(
            RichText::new(format!(
                "Context Budget: {} / {} tokens (Rules: {}, Skills: {}, MCP: {})",
                total, cust.token_budget, cust.rules_tokens, cust.skills_tokens, cust.mcp_tokens
            ))
            .small(),
        );
    });
    ui.add_space(8.0);

    if !cust.plugins.is_empty() {
        card_frame(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Plugins").strong());
            for plug in &cust.plugins {
                ui.horizontal(|ui| {
                    let mut enabled = plug.enabled;
                    if ui.checkbox(&mut enabled, &plug.name).changed() {
                        *action = Some(SettingsAction::TogglePlugin {
                            name: plug.name.clone(),
                            source: plug.source.clone(),
                            enabled,
                        });
                    }
                    if !plug.description.is_empty() {
                        ui.label(RichText::new(&plug.description).small().color(p.text_muted));
                    }
                });
            }
        });
        ui.add_space(8.0);
    }

    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Skills ({})", cust.skills.len())).strong());
            ui.add(
                egui::TextEdit::singleline(&mut state.skills_query)
                    .hint_text("Filter skills...")
                    .desired_width(180.0),
            );
        });
        let q = state.skills_query.trim().to_ascii_lowercase();
        for skill in &cust.skills {
            if !q.is_empty()
                && !skill.name.to_ascii_lowercase().contains(&q)
                && !skill.description.to_ascii_lowercase().contains(&q)
            {
                continue;
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(&skill.name).strong());
                ui.label(
                    RichText::new(format!("~{} tok", skill.estimated_tokens))
                        .small()
                        .color(p.text_muted),
                );
                if skill.excluded {
                    status_pill(ui, "Excluded", p.accent_amber);
                }
                if skill.deletable {
                    if let Some(dir) = &skill.dir_name {
                        if ui.small_button("Delete").clicked() {
                            *action = Some(SettingsAction::DeleteSkill(dir.clone()));
                        }
                    }
                }
            });
            if !skill.description.is_empty() {
                ui.label(RichText::new(&skill.description).small().color(p.text_muted));
            }
            ui.add_space(2.0);
        }
    });
}

fn render_projects_tab(
    ui: &mut Ui,
    state: &NativeAppState,
    action: &mut Option<SettingsAction>,
) {
    let p = state.palette;
    ui.horizontal(|ui| {
        ui.heading("Projects");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("+ Add Project Folder").clicked() {
                *action = Some(SettingsAction::AddProject);
            }
        });
    });
    ui.label(
        RichText::new("Registered local workspace directories. Removing a project keeps its conversations under Not In Project.")
            .color(p.text_muted),
    );
    ui.add_space(6.0);

    if state.projects.is_empty() {
        ui.label(RichText::new("No projects registered yet.").color(p.text_muted));
        return;
    }

    for proj in &state.projects {
        card_frame(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(&proj.name).strong());
                    ui.label(RichText::new(&proj.path).monospace().small().color(p.text_muted));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(RichText::new("Remove").color(p.accent_red))
                        .clicked()
                    {
                        *action = Some(SettingsAction::RemoveProject(proj.id.clone()));
                    }
                });
            });
        });
        ui.add_space(4.0);
    }
}

fn render_account_tab(
    ui: &mut Ui,
    state: &mut NativeAppState,
    action: &mut Option<SettingsAction>,
) {
    let p = state.palette;
    ui.heading("Account & Remote Control");
    ui.add_space(6.0);

    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new("Google Antigravity Account").strong());
            if state.agy_health.authenticated {
                status_pill(ui, "Signed In", p.accent_green);
            } else {
                status_pill(ui, "Signed Out", p.accent_amber);
            }
        });
        if let Some(email) = &state.agy_health.account_email {
            ui.label(format!("Email: {email}"));
        }
        if let Some(plan) = &state.agy_health.plan_label {
            ui.label(RichText::new(format!("Plan: {plan}")).small().color(p.text_muted));
        }
        ui.add_space(6.0);

        if state.agy_health.authenticated {
            if ui.button("Sign Out").clicked() {
                *action = Some(SettingsAction::LogoutAgy);
            }
        } else {
            if state.auth_login_url.is_none() {
                if ui
                    .add_enabled(!state.auth_busy, egui::Button::new("Start One-Time Sign-In"))
                    .clicked()
                {
                    *action = Some(SettingsAction::StartAgyLogin);
                }
            } else if let Some(url) = state.auth_login_url.clone() {
                ui.label(RichText::new("1. Open or copy this login URL:").small());
                ui.horizontal(|ui| {
                    if ui.button("Copy Login URL").clicked() {
                        ui.ctx().copy_text(url.clone());
                    }
                    if ui.button("Cancel").clicked() {
                        *action = Some(SettingsAction::CancelAgyLogin);
                    }
                });
                ui.label(RichText::new(&url).monospace().small().color(p.text_muted));
                ui.add_space(4.0);
                ui.label(RichText::new("2. Paste authorization code / callback URL:").small());
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.auth_code_draft)
                            .desired_width(280.0)
                            .hint_text("Paste code here..."),
                    );
                    if ui
                        .add_enabled(!state.auth_busy, egui::Button::new("Verify & Save"))
                        .clicked()
                    {
                        *action = Some(SettingsAction::CompleteAgyLogin(
                            state.auth_code_draft.clone(),
                        ));
                    }
                });
            }
            if let Some(err) = &state.auth_error {
                ui.label(RichText::new(err).color(p.accent_red).small());
            }
        }
    });

    ui.add_space(8.0);

    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let running = state
            .remote_status
            .as_ref()
            .map(|r| r.running)
            .unwrap_or(false);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Antigravity Remote Control").strong());
            if running {
                status_pill(ui, "Running", p.accent_green);
            } else {
                status_pill(ui, "Stopped", p.text_muted);
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if !running && ui.button("Start Remote").clicked() {
                *action = Some(SettingsAction::RemoteControl("start".to_string()));
            }
            if running && ui.button("Stop Remote").clicked() {
                *action = Some(SettingsAction::RemoteControl("stop".to_string()));
            }
            if ui.button("Refresh Status").clicked() {
                *action = Some(SettingsAction::RemoteControl("status".to_string()));
            }
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Device Name:");
            ui.add(
                egui::TextEdit::singleline(&mut state.remote_device_name_draft)
                    .desired_width(180.0)
                    .hint_text("e.g. desktop-win"),
            );
            if ui.button("Save Name").clicked() {
                *action = Some(SettingsAction::SetRemoteDeviceName(
                    state.remote_device_name_draft.clone(),
                ));
            }
        });

        if let Some(err) = &state.remote_error {
            ui.label(RichText::new(err).color(p.accent_red).small());
        }

        if running {
            let url = state.remote_control_url();
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                draw_qr_code(ui, &url, 132.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new("Scan to open Remote Control").strong());
                    ui.label(RichText::new(&url).monospace().small().color(p.text_muted));
                    ui.add_space(4.0);
                    if ui.button("Copy Remote URL").clicked() {
                        ui.ctx().copy_text(url);
                    }
                });
            });
        }
    });
}

fn render_storage_tab(
    ui: &mut Ui,
    state: &mut NativeAppState,
    action: &mut Option<SettingsAction>,
) {
    let p = state.palette;
    ui.heading("Storage & CLI Binary");
    ui.add_space(6.0);

    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("Custom `agy` Binary Path (optional):").strong());
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.agy_path_draft)
                    .desired_width(320.0)
                    .hint_text("Auto-detect from PATH"),
            );
            if ui.button("Save Path").clicked() {
                let trimmed = state.agy_path_draft.trim().to_string();
                state.settings.agy_path = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                };
                *action = Some(SettingsAction::SaveSettings {
                    reload_fonts: false,
                });
            }
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!("Local Data Directory: {}", state.settings.data_dir))
                .monospace()
                .small()
                .color(p.text_muted),
        );
        ui.add_space(8.0);
        if ui.button("Clear Local Caches").clicked() {
            *action = Some(SettingsAction::ClearLocalCaches);
        }
    });
}

fn render_shortcuts_tab(ui: &mut Ui, state: &NativeAppState) {
    let p = state.palette;
    ui.heading("Keyboard Shortcuts");
    ui.add_space(6.0);
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        for (keys, desc) in [
            ("Ctrl+B", "Toggle Sidebar"),
            ("Ctrl+Shift+B", "Toggle Right Panel (Diff / Files / Tasks / Artifacts)"),
            ("Ctrl+N", "New Conversation in active project"),
            ("Ctrl+K", "Focus Sidebar Search"),
            ("Ctrl+L", "Focus Message Composer"),
            ("Ctrl+,", "Open / Close Settings"),
            ("Ctrl+D", "Stop Active Generation"),
            ("Alt+Up / Alt+Down", "Previous / Next Conversation (latest-to-oldest)"),
            ("Esc", "Close Settings / Cancel Rename"),
        ] {
            ui.horizontal(|ui| {
                status_pill(ui, keys, p.accent_blue);
                ui.label(desc);
            });
        }
    });
}

fn render_about_tab(ui: &mut Ui, state: &NativeAppState) {
    let p = state.palette;
    ui.heading("About RustGravity Native");
    ui.add_space(6.0);
    card_frame(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("RustGravity Native v0.2.1").strong().size(16.0));
        ui.label(
            RichText::new(
                "100% Native Rust desktop client powered by egui/eframe + rustgravity-core (zero WebView2, zero Node.js).",
            )
            .color(p.text_secondary),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!(
                "Detected agy CLI: {}",
                state
                    .agy_health
                    .binary_path
                    .as_deref()
                    .unwrap_or("Not found")
            ))
            .monospace()
            .small()
            .color(p.text_muted),
        );
    });
}
