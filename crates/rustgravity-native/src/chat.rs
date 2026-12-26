use crate::overview_panel::{render_conv_more_menu, OverviewAction};
use crate::state::{format_relative_age, NativeAppState};
use crate::theme::{
    card_frame, icon_button, paint_icon, status_pill, user_bubble_frame, IconKind, Palette,
};
use egui::{Color32, Label, Margin, RichText, Rounding, ScrollArea, Stroke, TextWrapMode, Ui};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use rustgravity_core::models::{ExecutionMode, StepKind, StepStatus};

pub enum ChatAction {
    ExpandSidebar,
    NewChatInProject(Option<String>),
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
    LoadMoreTurns,
    Overview(OverviewAction),
}

/// Splits `[Attached image: <path>]` lines out of a user message for clean UI rendering
/// while keeping the underlying prompt sent to `agy` untouched.
fn split_user_attachments(raw: &str) -> (Vec<(String, String)>, String) {
    let mut attachments: Vec<(String, String)> = Vec::new();
    let mut body_lines: Vec<&str> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(inner) = trimmed
            .strip_prefix("[Attached image:")
            .and_then(|s| s.strip_suffix(']'))
        {
            let full_path = inner.trim().to_string();
            let filename = std::path::Path::new(&full_path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| full_path.clone());
            attachments.push((filename, full_path));
        } else {
            body_lines.push(line);
        }
    }
    (attachments, body_lines.join("\n").trim().to_string())
}

fn is_table_separator_line(line: &str) -> bool {
    let t = line.trim();
    if !t.contains('|') || !t.contains('-') {
        return false;
    }
    t.chars()
        .all(|c| c == '|' || c == '-' || c == ':' || c == ' ' || c == '\t')
}

fn parse_table_row(line: &str) -> Vec<String> {
    let trimmed = line.trim().trim_start_matches('|').trim_end_matches('|');
    trimmed
        .split('|')
        .map(|cell| cell.trim().to_string())
        .collect()
}

/// Renders Markdown while intercepting BOTH fenced code blocks (```` ```lang ... ``` ````,
/// even when indented inside list items) AND GFM tables (`| ... |`) so code blocks always
/// render cleanly on a new full-width line with a language header + Copy button (1:1 with
/// `.rg-code-block` in `src/markdown.ts`), and tables always word-wrap with crisp grid dividers.
fn render_markdown_with_wrapped_tables(
    ui: &mut Ui,
    p: Palette,
    md_cache: &mut CommonMarkCache,
    text: &str,
    max_w: f32,
) {
    // Zero-allocation fast path when there is no GFM table pipe and no fenced code block
    if !text.contains('|') && !text.contains("```") {
        ui.scope(|ui| {
            ui.set_max_width(max_w);
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            CommonMarkViewer::new()
                .max_image_width(Some((max_w - 8.0).max(120.0) as usize))
                .show(ui, md_cache, text);
        });
        return;
    }

    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0usize;
    let mut md_buf = String::new();

    let flush_md = |buf: &mut String, ui: &mut Ui, cache: &mut CommonMarkCache| {
        if !buf.trim().is_empty() {
            ui.scope(|ui| {
                ui.set_max_width(max_w);
                ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                CommonMarkViewer::new()
                    .max_image_width(Some((max_w - 8.0).max(120.0) as usize))
                    .show(ui, cache, buf);
            });
        }
        buf.clear();
    };

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start();

        // Intercept fenced code blocks (including indented blocks inside numbered/bulleted lists)
        if let Some(after_ticks) = trimmed.strip_prefix("```") {
            flush_md(&mut md_buf, ui, md_cache);
            let indent = line.len() - trimmed.len();
            let lang = after_ticks.trim();
            let lang_label = if lang.is_empty() { "text" } else { lang };
            i += 1;

            let mut code_lines: Vec<&str> = Vec::new();
            while i < lines.len() {
                if lines[i].trim_start().starts_with("```") {
                    i += 1;
                    break;
                }
                let raw_line = lines[i];
                // Strip matching list indentation from code block lines
                let dedented = if indent > 0 && raw_line.len() >= indent && raw_line[..indent].chars().all(|c| c == ' ') {
                    &raw_line[indent..]
                } else {
                    raw_line
                };
                code_lines.push(dedented);
                i += 1;
            }

            let code_body = code_lines.join("\n");
            ui.add_space(4.0);
            render_code_block_card(ui, p, lang_label, &code_body, max_w);
            ui.add_space(6.0);
            continue;
        }

        // Intercept GFM tables
        if line.contains('|')
            && i + 1 < lines.len()
            && is_table_separator_line(lines[i + 1])
        {
            flush_md(&mut md_buf, ui, md_cache);
            let headers = parse_table_row(line);
            let col_count = headers.len().max(1);
            i += 2;
            let mut rows: Vec<Vec<String>> = Vec::new();
            while i < lines.len() && lines[i].contains('|') && !lines[i].trim().is_empty() {
                rows.push(parse_table_row(lines[i]));
                i += 1;
            }
            ui.add_space(4.0);
            render_wrapped_gfm_table(ui, p, md_cache, &headers, &rows, col_count, max_w);
            ui.add_space(6.0);
            continue;
        }

        md_buf.push_str(line);
        md_buf.push('\n');
        i += 1;
    }

    flush_md(&mut md_buf, ui, md_cache);
}

/// 1:1 Antigravity / RustGravity `.rg-code-block` card:
/// header bar with language label + Copy button, and clean wrapped monospace body below.
fn render_code_block_card(
    ui: &mut Ui,
    p: Palette,
    lang: &str,
    code: &str,
    max_w: f32,
) {
    let block_w = (max_w - 4.0).max(160.0);
    egui::Frame::none()
        .fill(p.bg_code)
        .stroke(Stroke::new(1.0, p.border_card))
        .rounding(Rounding::same(8.0))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_min_width(block_w);
            ui.set_max_width(block_w);
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);

            // Code block header bar (language on left, Copy button on right)
            egui::Frame::none()
                .fill(p.bg_pill)
                .inner_margin(Margin::symmetric(10.0, 5.0))
                .show(ui, |ui| {
                    ui.set_min_width(block_w - 20.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(lang)
                                .small()
                                .monospace()
                                .color(p.text_muted),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Copy").clicked() {
                                ui.ctx().copy_text(code.to_string());
                            }
                        });
                    });
                });

            // Subtle 1px divider between header and code body
            let (sep_r, _) =
                ui.allocate_exact_size(egui::vec2(block_w, 1.0), egui::Sense::hover());
            ui.painter().rect_filled(sep_r, 0.0, p.border_subtle);

            // Wrapped monospace code body (selectable)
            egui::Frame::none()
                .inner_margin(Margin::symmetric(12.0, 9.0))
                .show(ui, |ui| {
                    let inner_w = (block_w - 24.0).max(120.0);
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                    ui.style_mut().interaction.selectable_labels = true;
                    ui.add(
                        Label::new(
                            RichText::new(code)
                                .monospace()
                                .color(p.text_primary),
                        )
                        .wrap(),
                    );
                });
        });
}

fn render_wrapped_gfm_table(
    ui: &mut Ui,
    p: Palette,
    md_cache: &mut CommonMarkCache,
    headers: &[String],
    rows: &[Vec<String>],
    col_count: usize,
    max_w: f32,
) {
    let table_inner_w = (max_w - 4.0).max(180.0);
    let cell_pad_x = 10.0;
    let cell_pad_y = 6.0;

    // Compute proportional column widths based on content length (clamped so every column stays readable)
    let mut weights = vec![6usize; col_count];
    for c in 0..col_count {
        let mut max_len = headers.get(c).map(|s| s.chars().count()).unwrap_or(4);
        for row in rows {
            if let Some(cell) = row.get(c) {
                max_len = max_len.max(cell.chars().count());
            }
        }
        weights[c] = max_len.clamp(6, 48);
    }
    let total_weight: f32 = weights.iter().sum::<usize>().max(1) as f32;
    let col_widths: Vec<f32> = weights
        .iter()
        .map(|&w| ((w as f32 / total_weight) * table_inner_w).max(56.0))
        .collect();
    let sum_w: f32 = col_widths.iter().sum::<f32>().max(1.0);
    let col_widths: Vec<f32> = col_widths
        .into_iter()
        .map(|w| w * (table_inner_w / sum_w))
        .collect();

    let table_frame_resp = egui::Frame::none()
        .fill(p.bg_elevated)
        .stroke(Stroke::new(1.0, p.border_card))
        .rounding(Rounding::same(8.0))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_min_width(table_inner_w);
            ui.set_max_width(table_inner_w);
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);

            // Header row (full table width, fixed per-column widths)
            egui::Frame::none()
                .fill(p.bg_pill)
                .inner_margin(Margin::ZERO)
                .show(ui, |ui| {
                    ui.set_min_width(table_inner_w);
                    ui.set_max_width(table_inner_w);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                        for (c_idx, &cw) in col_widths.iter().enumerate() {
                            let h_text = headers.get(c_idx).map(|s| s.as_str()).unwrap_or("");
                            let inner_cw = (cw - cell_pad_x * 2.0).max(24.0);
                            egui::Frame::none()
                                .inner_margin(Margin::symmetric(cell_pad_x, cell_pad_y))
                                .show(ui, |ui| {
                                    ui.set_min_width(inner_cw);
                                    ui.set_max_width(inner_cw);
                                    ui.add(
                                        Label::new(
                                            RichText::new(h_text).strong().color(p.text_primary),
                                        )
                                        .wrap(),
                                    );
                                });
                        }
                    });
                });

            // Header bottom border
            let (sep_rect, _) =
                ui.allocate_exact_size(egui::vec2(table_inner_w, 1.0), egui::Sense::hover());
            ui.painter()
                .rect_filled(sep_rect, 0.0, p.border_composer);

            // Data rows
            for (r_idx, row) in rows.iter().enumerate() {
                if r_idx > 0 {
                    let (r_sep, _) = ui.allocate_exact_size(
                        egui::vec2(table_inner_w, 1.0),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(r_sep, 0.0, p.border_subtle);
                }
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
                    for (c_idx, &cw) in col_widths.iter().enumerate() {
                        let cell = row.get(c_idx).map(|s| s.as_str()).unwrap_or("");
                        let inner_cw = (cw - cell_pad_x * 2.0).max(24.0);
                        egui::Frame::none()
                            .inner_margin(Margin::symmetric(cell_pad_x, cell_pad_y))
                            .show(ui, |ui| {
                                ui.set_min_width(inner_cw);
                                ui.set_max_width(inner_cw);
                                ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                                if cell.contains("**") || cell.contains('`') || cell.contains('[') {
                                    CommonMarkViewer::new().show(ui, md_cache, cell);
                                } else {
                                    ui.add(
                                        Label::new(RichText::new(cell).color(p.text_secondary))
                                            .wrap(),
                                    );
                                }
                            });
                    }
                });
            }
        });

    // Draw crisp 1px vertical column dividers spanning the full table height
    let tbl_rect = table_frame_resp.response.rect;
    let mut x = tbl_rect.left();
    for &cw in col_widths.iter().take(col_count.saturating_sub(1)) {
        x += cw;
        ui.painter().line_segment(
            [
                egui::pos2(x, tbl_rect.top() + 1.0),
                egui::pos2(x, tbl_rect.bottom() - 1.0),
            ],
            Stroke::new(1.0, p.border_subtle),
        );
    }
}

/// 1:1 Rust translation of `src/ui/chat.ts` + `.rg-canvas-header` + `.rg-chat-column` (`780px`).
pub fn render_chat_area(
    ctx: &egui::Context,
    state: &mut NativeAppState,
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
            let eff_proj_id = state.effective_project_id();
            let proj_name = eff_proj_id
                .as_deref()
                .and_then(|pid| state.projects.iter().find(|pr| pr.id == pid))
                .map(|pr| pr.name.clone())
                .unwrap_or_else(|| "Workspace".to_string());
            let conv_title = state
                .active_conversation()
                .map(|c| c.title.clone())
                .unwrap_or_else(|| "New Conversation".to_string());
            let active_cid_opt = state.active_conv_id.clone();

            let has_running_tool = active_cid_opt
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

                        // Clickable Project breadcrumb button -> opens a new chat in that project!
                        let proj_btn = egui::Button::new(
                            RichText::new(&proj_name).color(p.text_secondary),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(6.0));
                        if ui
                            .add(proj_btn)
                            .on_hover_text(format!("New chat in {proj_name}"))
                            .clicked()
                        {
                            action = Some(ChatAction::NewChatInProject(eff_proj_id.clone()));
                        }

                        ui.label(RichText::new("/").color(p.text_muted));
                        ui.add(
                            Label::new(RichText::new(&conv_title).strong().color(p.text_primary))
                                .truncate(),
                        );

                        if let Some(cid) = active_cid_opt.as_deref() {
                            if state.is_conv_busy(cid) {
                                ui.spinner();
                            }
                        }

                        // Right 3 vector icon buttons: Right Panel, Overview, Vertical 3-Dots More Menu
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

            // Sticky top health / auth banner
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
                    // Enable text selection ONLY inside the chat transcript area (not GUI chrome!)
                    ui.style_mut().interaction.selectable_labels = true;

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

                            let Some(cid) = active_cid_opt.clone() else {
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
                                let total_turns = turns.len();
                                let start_idx = total_turns.saturating_sub(state.max_visible_turns);
                                if start_idx > 0 {
                                    ui.vertical_centered(|ui| {
                                        if ui
                                            .button(format!(
                                                "Load earlier turns ({start_idx} hidden)"
                                            ))
                                            .clicked()
                                        {
                                            action = Some(ChatAction::LoadMoreTurns);
                                        }
                                    });
                                    ui.add_space(10.0);
                                }

                                let last_idx = total_turns.saturating_sub(1);
                                let verbose = state.settings.conversation_steps == "verbose";

                                for (idx, turn) in turns.iter().enumerate().skip(start_idx) {
                                    // User message bubble: right-aligned (max 78% of column width)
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
                                                let inner_w = (bubble_max - 28.0).max(120.0);
                                                ui.set_max_width(inner_w);
                                                ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                                                let (attached_files, clean_body) =
                                                    split_user_attachments(&turn.user_text);
                                                if !attached_files.is_empty() {
                                                    ui.horizontal_wrapped(|ui| {
                                                        for (fname, full_path) in &attached_files {
                                                            let bg = Color32::from_rgba_unmultiplied(
                                                                p.accent_blue.r(),
                                                                p.accent_blue.g(),
                                                                p.accent_blue.b(),
                                                                42,
                                                            );
                                                            let stroke_c =
                                                                Color32::from_rgba_unmultiplied(
                                                                    p.accent_blue.r(),
                                                                    p.accent_blue.g(),
                                                                    p.accent_blue.b(),
                                                                    120,
                                                                );
                                                            egui::Frame::none()
                                                                .fill(bg)
                                                                .stroke(Stroke::new(1.0, stroke_c))
                                                                .rounding(Rounding::same(6.0))
                                                                .inner_margin(Margin::symmetric(
                                                                    8.0, 3.0,
                                                                ))
                                                                .show(ui, |ui| {
                                                                    ui.label(
                                                                        RichText::new(fname)
                                                                            .small()
                                                                            .strong()
                                                                            .color(p.accent_blue),
                                                                    )
                                                                    .on_hover_text(full_path);
                                                                });
                                                        }
                                                    });
                                                    if !clean_body.is_empty() {
                                                        ui.add_space(6.0);
                                                    }
                                                }
                                                if !clean_body.is_empty() {
                                                    render_markdown_with_wrapped_tables(
                                                        ui,
                                                        p,
                                                        md_cache,
                                                        &clean_body,
                                                        inner_w,
                                                    );
                                                }
                                            });
                                        });
                                    ui.add_space(10.0);

                                    // Assistant steps (left-aligned, strictly wrapped to `col_w`)
                                    for step in &turn.steps {
                                        match step.kind {
                                            StepKind::Thinking => {
                                                card_frame(p).show(ui, |ui| {
                                                    ui.set_max_width(col_w - 24.0);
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
                                                    ui.set_max_width(col_w - 24.0);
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
                                                render_markdown_with_wrapped_tables(
                                                    ui,
                                                    p,
                                                    md_cache,
                                                    &step.text,
                                                    col_w,
                                                );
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

                                    // Inline permission required card
                                    let has_denial = idx == last_idx
                                        && !state.dismissed_denial_turns.contains(&turn.turn_id)
                                        && (!turn.denied_actions.is_empty()
                                            || turn.steps.iter().any(|s| {
                                                s.kind == StepKind::PermissionDenied
                                            }));
                                    if has_denial {
                                        card_frame(p).show(ui, |ui| {
                                            ui.set_max_width(col_w - 24.0);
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
                                    ui.set_max_width(col_w - 24.0);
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

fn render_empty_hero(ui: &mut egui::Ui, p: Palette) {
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
