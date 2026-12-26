use crate::state::NativeAppState;
use crate::theme::{
    card_frame, composer_pill_frame, paint_icon_in_rect, status_pill, IconKind, Palette,
};
use egui::{Color32, Key, Margin, Pos2, Rect, RichText, Rounding, Sense, Stroke, TextWrapMode, Ui, Vec2};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use rustgravity_core::models::{ExecutionMode, ModelEntry, QuotaSnapshot, SendKey};
use std::collections::{HashMap, HashSet};

fn has_markdown_formatting(text: &str) -> bool {
    text.lines().any(|line| {
        let t = line.trim_start();
        t.starts_with("- ")
            || t.starts_with("* ")
            || t.starts_with("# ")
            || t.starts_with("## ")
            || t.starts_with("### ")
            || t.starts_with("> ")
            || t.starts_with("```")
    }) || text.contains("**")
        || text.contains('`')
}

pub const SLASH_COMMANDS: &[(&str, &str)] = &[
    ("/usage", "Show server quota (%) and local token usage stats"),
    ("/compact", "Summarize conversation context to save memory"),
    ("/plan", "Build a step-by-step plan before executing"),
    ("/boost", "Run deep multi-perspective reasoning on a task"),
    ("/browser", "Delegate web browsing & UI testing"),
    ("/schedule", "Schedule a timer or recurring task"),
    ("/clear", "Start a fresh conversation in this project"),
];

pub struct ModeOptionSpec {
    pub value: ExecutionMode,
    pub label: &'static str,
    pub desc: &'static str,
}

pub const MODE_OPTIONS: &[ModeOptionSpec] = &[
    ModeOptionSpec {
        value: ExecutionMode::RequestReview,
        label: "Request Review",
        desc: "Every command requires approval.",
    },
    ModeOptionSpec {
        value: ExecutionMode::AcceptEdits,
        label: "Accept Edits",
        desc: "Ask before sensitive operations.",
    },
    ModeOptionSpec {
        value: ExecutionMode::Plan,
        label: "Plan",
        desc: "Write an implementation plan before editing.",
    },
    ModeOptionSpec {
        value: ExecutionMode::Turbo,
        label: "Turbo",
        desc: "Run all commands without restrictions.",
    },
];

pub enum ComposerAction {
    UpdateConfig {
        model: String,
        effort: String,
        mode: ExecutionMode,
    },
    SendOrStop,
    RemoveQueued {
        conv_id: String,
        index: usize,
    },
    OpenUsageView,
    PickContextFile,
    AddProjectFolder,
}

struct ModelGroup {
    family_label: String,
    entries: Vec<ModelEntry>,
}

const EFFORT_ORDER: &[&str] = &["low", "medium", "high", "xhigh", "max"];

pub fn format_effort_label(effort: Option<&str>) -> String {
    let Some(raw) = effort else {
        return String::new();
    };
    match raw.to_ascii_lowercase().as_str() {
        "low" => "Low".to_string(),
        "medium" => "Medium".to_string(),
        "high" => "High".to_string(),
        "xhigh" | "extra-high" | "extra_high" => "Extra High".to_string(),
        "max" => "Max".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        }
    }
}

fn effort_rank(effort: Option<&str>) -> usize {
    let Some(e) = effort else {
        return EFFORT_ORDER.len();
    };
    let lower = e.to_ascii_lowercase();
    EFFORT_ORDER
        .iter()
        .position(|&x| x == lower)
        .unwrap_or(EFFORT_ORDER.len())
}

fn strip_effort_suffix(model_id: &str) -> String {
    for suffix in [
        "-extra-high",
        "-extra_high",
        "-xhigh",
        "-medium",
        "-high",
        "-low",
        "-max",
    ] {
        if let Some(stripped) = model_id.strip_suffix(suffix) {
            return stripped.to_string();
        }
    }
    model_id.to_string()
}

fn family_effort_spec(family_label: &str) -> Option<&'static [&'static str]> {
    let lower = family_label.to_ascii_lowercase();
    if lower.starts_with("orchestrator") {
        return None;
    }
    if lower.contains("neon") || lower.contains("helium") || lower.contains("hydrogen") {
        Some(&["low", "medium", "high", "xhigh"])
    } else if lower.contains("carbon")
        || lower.contains("claude opus 5.5")
        || lower.contains("claude sonnet 5.5")
    {
        Some(&["low", "medium", "high"])
    } else {
        None
    }
}

fn is_orchestrator_family(family_label: &str) -> bool {
    family_label.to_ascii_lowercase().starts_with("orchestrator")
}

fn format_orchestrator_variant(entry: &ModelEntry) -> String {
    if let Some(start) = entry.display_name.find('(') {
        if let Some(end) = entry.display_name.rfind(')') {
            if end > start + 1 {
                let inner = entry.display_name[start + 1..end].trim();
                return match inner.to_ascii_lowercase().as_str() {
                    "neon" => "Gemini Neon".to_string(),
                    "carbon" => "Gemini Carbon".to_string(),
                    "helium" => "Gemini Helium".to_string(),
                    "hydrogen" => "Gemini Hydrogen".to_string(),
                    _ => inner.to_string(),
                };
            }
        }
    }
    entry.display_name.clone()
}

fn group_models_by_family(models: &[ModelEntry], fallback_id: &str) -> Vec<ModelGroup> {
    let source: Vec<ModelEntry> = if models.is_empty() {
        vec![ModelEntry {
            id: fallback_id.to_string(),
            display_name: "Gemini 4 Carbon (High)".to_string(),
            family_label: "Gemini 4 Carbon".to_string(),
            effort: Some("high".to_string()),
        }]
    } else {
        models.to_vec()
    };

    let mut order: Vec<String> = Vec::new();
    let mut grouped: HashMap<String, Vec<ModelEntry>> = HashMap::new();
    for entry in source {
        let key = if entry.family_label.trim().is_empty() {
            entry.display_name.clone()
        } else {
            entry.family_label.clone()
        };
        if !grouped.contains_key(&key) {
            order.push(key.clone());
        }
        grouped.entry(key).or_default().push(entry);
    }

    let mut groups = Vec::with_capacity(order.len());
    for family_label in order {
        let mut entries = grouped.remove(&family_label).unwrap_or_default();
        if let Some(spec) = family_effort_spec(&family_label) {
            let existing: HashSet<String> = entries
                .iter()
                .filter_map(|e| e.effort.as_ref().map(|s| s.to_ascii_lowercase()))
                .collect();
            let base_id = entries
                .first()
                .map(|e| strip_effort_suffix(&e.id))
                .unwrap_or_else(|| "gemini-4-carbon".to_string());
            for &eff in spec {
                if !existing.contains(eff) {
                    entries.push(ModelEntry {
                        id: format!("{base_id}-{eff}"),
                        display_name: format!(
                            "{} ({})",
                            family_label,
                            format_effort_label(Some(eff))
                        ),
                        family_label: family_label.clone(),
                        effort: Some(eff.to_string()),
                    });
                }
            }
        }
        entries.sort_by_key(|e| effort_rank(e.effort.as_deref()));
        groups.push(ModelGroup {
            family_label,
            entries,
        });
    }
    groups
}

/// Draws a tiny circular quota ring matching `renderQuotaRingSvg` in `src/ui/composer.ts`.
fn draw_quota_ring(ui: &mut Ui, p: Palette, remaining_fraction: f64, disabled: bool, size: f32) {
    let clamped = if disabled {
        0.0
    } else {
        remaining_fraction.clamp(0.0, 1.0) as f32
    };
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let center = rect.center();
    let radius = (size - 2.5) * 0.5;
    let track_color = Color32::from_rgba_unmultiplied(255, 255, 255, 32);
    let active_color = if clamped <= 0.0 {
        p.text_muted
    } else if clamped <= 0.25 {
        p.accent_amber
    } else {
        p.accent_green
    };

    painter.circle_stroke(center, radius, Stroke::new(2.0, track_color));
    if clamped > 0.01 {
        let segs = 24usize;
        let max_angle = clamped * std::f32::consts::TAU;
        let start = -std::f32::consts::FRAC_PI_2;
        let pts: Vec<Pos2> = (0..=segs)
            .map(|i| {
                let a = start + (i as f32 / segs as f32) * max_angle;
                Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin())
            })
            .collect();
        painter.add(egui::Shape::line(pts, Stroke::new(2.0, active_color)));
    }
}

fn render_usage_hover_submenu(ui: &mut Ui, p: Palette, snapshot: Option<&QuotaSnapshot>) {
    ui.set_min_width(230.0);
    ui.label(RichText::new("Usage").small().strong().color(p.text_muted));
    ui.separator();

    let Some(snap) = snapshot else {
        ui.label(
            RichText::new("Click View Usage to load quota")
                .small()
                .color(p.text_muted),
        );
        return;
    };

    if snap.groups.is_empty() {
        ui.label(
            RichText::new(if snap.raw_text.is_empty() {
                "No quota data yet"
            } else {
                &snap.raw_text
            })
            .small()
            .color(p.text_muted),
        );
        return;
    }

    for g in &snap.groups {
        ui.label(RichText::new(&g.name).small().strong().color(p.text_secondary));
        for b in &g.buckets {
            let pct_label = if b.disabled {
                "disabled".to_string()
            } else {
                format!("{}% left", (b.remaining_fraction.clamp(0.0, 1.0) * 100.0).round() as u32)
            };
            let win_label = match b.window.as_str() {
                "weekly" => "Weekly limit",
                "5h" => "5h limit",
                _ => b.name.as_str(),
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(win_label).small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    draw_quota_ring(ui, p, b.remaining_fraction, b.disabled, 14.0);
                    ui.label(RichText::new(pct_label).small().color(p.text_muted));
                });
            });
        }
        ui.add_space(4.0);
    }
}

/// 1:1 Rust translation of `src/ui/composer.ts` + live Markdown formatting preview.
pub fn render_composer(
    ctx: &egui::Context,
    state: &mut NativeAppState,
    md_cache: &mut CommonMarkCache,
    focus_composer_next: &mut bool,
) -> Option<ComposerAction> {
    let p = state.palette;
    let (cur_model, cur_effort, cur_mode) = state.active_model_effort_mode();
    let mut action: Option<ComposerAction> = None;
    let mut composer_pill_rect: Option<egui::Rect> = None;

    egui::TopBottomPanel::bottom("rg_composer_panel")
        .resizable(true)
        .default_height(148.0)
        .min_height(114.0)
        .frame(
            egui::Frame::none()
                .fill(p.bg_canvas)
                .inner_margin(Margin::symmetric(16.0, 10.0)),
        )
        .show(ctx, |ui| {
            let avail = ui.available_width();
            let col_w = avail.min(780.0);
            let side_pad = ((avail - col_w) * 0.5).max(0.0);

            egui::Frame::none()
                .inner_margin(Margin {
                    left: side_pad,
                    right: side_pad,
                    top: 0.0,
                    bottom: 0.0,
                })
                .show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);

                    // Queued prompts bar (matches `.rg-queue-bar`)
                    if let Some(cid) = state.active_conv_id.clone() {
                        if let Some(queue) = state.queued_prompts_by_conv.get(&cid) {
                            if !queue.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    for (idx, qtext) in queue.iter().enumerate() {
                                        let short: String = qtext.chars().take(42).collect();
                                        let chip = format!(
                                            "Queued #{}: {}{}  [x]",
                                            idx + 1,
                                            short,
                                            if qtext.len() > 42 { "..." } else { "" }
                                        );
                                        if ui.small_button(chip).clicked() {
                                            action = Some(ComposerAction::RemoveQueued {
                                                conv_id: cid.clone(),
                                                index: idx,
                                            });
                                        }
                                    }
                                });
                                ui.add_space(4.0);
                            }
                        }
                    }

                    // Floating pill box (matches `.rg-composer-box`)
                    let pill_resp = composer_pill_frame(p).show(ui, |ui| {
                        // Compact Markdown text formatting toolbar + Live Preview toggle
                        ui.horizontal(|ui| {
                            for (label, tip, snippet) in [
                                ("B", "Bold (**text**)", "**bold**"),
                                ("I", "Italic (*text*)", "*italic*"),
                                ("</>", "Inline code (`code`)", "`code`"),
                                ("```", "Code block", "\n```\n\n```\n"),
                                (">", "Blockquote", "\n> "),
                                ("List", "Bullet list (- item)", "\n- "),
                                ("H2", "Heading (## title)", "\n## "),
                            ] {
                                if ui.small_button(label).on_hover_text(tip).clicked() {
                                    state.draft_text.push_str(snippet);
                                    *focus_composer_next = true;
                                }
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui
                                    .selectable_label(state.composer_preview_open, "Preview")
                                    .on_hover_text("Toggle live Markdown formatting preview")
                                    .clicked()
                                {
                                    state.composer_preview_open = !state.composer_preview_open;
                                }
                            });
                        });
                        ui.add_space(3.0);

                        let placeholder = match state.settings.send_key {
                            SendKey::CtrlEnter => {
                                "Ask Antigravity anything... (@ file, / command, Ctrl+Enter to send)"
                            }
                            SendKey::Enter => "Ask Antigravity anything... (@ file, / command)",
                        };

                        let resp = ui.add(
                            egui::TextEdit::multiline(&mut state.draft_text)
                                .id(egui::Id::new("rg_composer_input"))
                                .hint_text(placeholder)
                                .frame(false)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        );
                        if *focus_composer_next {
                            resp.request_focus();
                            *focus_composer_next = false;
                        }
                        if resp.has_focus() {
                            let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
                            let shift = ui.input(|i| i.modifiers.shift);
                            let cmd = ui.input(|i| i.modifiers.command);
                            let should_send = match state.settings.send_key {
                                SendKey::Enter => enter_pressed && !shift,
                                SendKey::CtrlEnter => enter_pressed && cmd,
                            };
                            if should_send {
                                if state.draft_text.ends_with('\n') {
                                    state.draft_text.pop();
                                }
                                action = Some(ComposerAction::SendOrStop);
                            }
                        }

                        // Live formatted Markdown preview (placed AFTER TextEdit so it NEVER shifts TextEdit ID/focus!)
                        let show_preview = !state.draft_text.trim().is_empty()
                            && (state.composer_preview_open
                                || has_markdown_formatting(&state.draft_text));
                        if show_preview {
                            ui.add_space(4.0);
                            egui::Frame::none()
                                .fill(p.bg_code)
                                .stroke(Stroke::new(1.0, p.border_subtle))
                                .rounding(Rounding::same(8.0))
                                .inner_margin(Margin::symmetric(10.0, 6.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new("Formatted Preview")
                                            .small()
                                            .color(p.text_muted),
                                    );
                                    egui::ScrollArea::vertical()
                                        .id_salt("rg_composer_live_preview")
                                        .max_height(110.0)
                                        .show(ui, |ui| {
                                            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                                            CommonMarkViewer::new().show(
                                                ui,
                                                md_cache,
                                                &state.draft_text,
                                            );
                                        });
                                });
                        }

                        ui.add_space(6.0);

                        // Controls bar (matches `.rg-composer-controls`)
                        ui.horizontal(|ui| {
                            // Left: `+` Add Context Menu + Cascading Model Picker
                            egui::menu::menu_button(
                                ui,
                                RichText::new("+").strong().color(p.text_secondary),
                                |ui| {
                                    ui.set_min_width(160.0);
                                    ui.label(
                                        RichText::new("Add Context")
                                            .small()
                                            .strong()
                                            .color(p.text_muted),
                                    );
                                    ui.separator();
                                    if ui.button("Files").clicked() {
                                        action = Some(ComposerAction::PickContextFile);
                                        ui.close_menu();
                                    }
                                    if ui.button("Folder").clicked() {
                                        action = Some(ComposerAction::AddProjectFolder);
                                        ui.close_menu();
                                    }
                                    if ui.button("@  Mentions").clicked() {
                                        if !state.draft_text.is_empty()
                                            && !state.draft_text.ends_with(' ')
                                        {
                                            state.draft_text.push(' ');
                                        }
                                        state.draft_text.push('@');
                                        *focus_composer_next = true;
                                        ui.close_menu();
                                    }
                                    if ui.button("/  Actions").clicked() {
                                        state.draft_text = "/".to_string();
                                        *focus_composer_next = true;
                                        ui.close_menu();
                                    }
                                },
                            );

                            // Cascading Model Picker (Families + Orchestrator + Hover Effort + Hover View Usage)
                            render_model_picker_menu(
                                ui,
                                p,
                                state,
                                &cur_model,
                                &cur_effort,
                                cur_mode,
                                &mut action,
                            );

                            // Right: Mode Picker + Circular Send/Stop button
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let is_busy = state
                                        .active_conv_id
                                        .as_deref()
                                        .map(|id| state.is_conv_busy(id))
                                        .unwrap_or(false);
                                    let show_stop = is_busy && state.draft_text.trim().is_empty();
                                    let (icon_kind, fill, tip) = if show_stop {
                                        (IconKind::StopSquare, p.accent_red, "Stop generation")
                                    } else if is_busy {
                                        (IconKind::Plus, p.accent_amber, "Queue follow-up message")
                                    } else {
                                        (IconKind::SendUp, p.accent_blue, "Send message")
                                    };
                                    let (btn_rect, btn_resp) = ui.allocate_exact_size(
                                        Vec2::splat(28.0),
                                        Sense::click(),
                                    );
                                    ui.painter().circle_filled(btn_rect.center(), 14.0, fill);
                                    let icon_r =
                                        Rect::from_center_size(btn_rect.center(), Vec2::splat(14.0));
                                    paint_icon_in_rect(ui.painter(), icon_r, icon_kind, Color32::WHITE);
                                    if btn_resp.on_hover_text(tip).clicked() {
                                        action = Some(ComposerAction::SendOrStop);
                                    }

                                    ui.add_space(4.0);

                                    // Mode Picker with descriptions & `Default` badge (matches `.rg-mode-menu`)
                                    let active_mode_spec = MODE_OPTIONS
                                        .iter()
                                        .find(|m| m.value == cur_mode)
                                        .unwrap_or(&MODE_OPTIONS[0]);
                                    egui::menu::menu_button(
                                        ui,
                                        RichText::new(format!("{}  v", active_mode_spec.label))
                                            .color(p.text_secondary),
                                        |ui| {
                                            ui.set_min_width(250.0);
                                            ui.label(
                                                RichText::new("This Conversation")
                                                    .small()
                                                    .strong()
                                                    .color(p.text_muted),
                                            );
                                            ui.separator();
                                            for opt in MODE_OPTIONS {
                                                let is_sel = opt.value == cur_mode;
                                                let is_def =
                                                    opt.value == state.settings.default_mode;
                                                ui.horizontal(|ui| {
                                                    let title = if is_sel {
                                                        RichText::new(format!("*  {}", opt.label))
                                                            .strong()
                                                            .color(p.accent_blue)
                                                    } else {
                                                        RichText::new(opt.label)
                                                            .color(p.text_primary)
                                                    };
                                                    if ui.button(title).clicked() {
                                                        action =
                                                            Some(ComposerAction::UpdateConfig {
                                                                model: cur_model.clone(),
                                                                effort: cur_effort.clone(),
                                                                mode: opt.value,
                                                            });
                                                        ui.close_menu();
                                                    }
                                                    if is_def {
                                                        status_pill(ui, "Default", p.text_muted);
                                                    }
                                                });
                                                ui.label(
                                                    RichText::new(opt.desc)
                                                        .small()
                                                        .color(p.text_muted),
                                                );
                                                ui.add_space(3.0);
                                            }
                                        },
                                    );
                                },
                            );
                        });
                    });
                    composer_pill_rect = Some(pill_resp.response.rect);
                });
        });

    // Floating `/` and `@` autocomplete popover in independent `Area` (NEVER steals focus from `rg_composer_input`!)
    if let Some(pill_rect) = composer_pill_rect {
        let draft_trim = state.draft_text.trim_start().to_string();
        if draft_trim.starts_with('/') && !draft_trim.contains(' ') {
            let matches: Vec<_> = SLASH_COMMANDS
                .iter()
                .filter(|(cmd, _)| cmd.starts_with(draft_trim.as_str()))
                .collect();
            if !matches.is_empty() {
                egui::Area::new(egui::Id::new("rg_composer_popover"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(egui::pos2(pill_rect.left(), (pill_rect.top() - 8.0).max(40.0)))
                    .pivot(egui::Align2::LEFT_BOTTOM)
                    .show(ctx, |ui| {
                        card_frame(p).show(ui, |ui| {
                            ui.set_max_width(pill_rect.width());
                            ui.vertical(|ui| {
                                for (cmd, desc) in matches {
                                    ui.horizontal(|ui| {
                                        if ui
                                            .button(RichText::new(*cmd).monospace().color(p.accent_blue))
                                            .clicked()
                                        {
                                            state.draft_text = (*cmd).to_string();
                                            action = Some(ComposerAction::SendOrStop);
                                            *focus_composer_next = true;
                                        }
                                        ui.label(
                                            RichText::new(*desc).small().color(p.text_muted),
                                        );
                                    });
                                }
                            });
                        });
                    });
            }
        } else if let Some(at_pos) = state.draft_text.rfind('@') {
            let tail = state.draft_text[at_pos + 1..].to_string();
            if !tail.contains(' ') && !state.workspace_files.is_empty() {
                let needle = tail.to_ascii_lowercase();
                let picks: Vec<String> = state
                    .workspace_files
                    .iter()
                    .filter(|f| needle.is_empty() || f.to_ascii_lowercase().contains(&needle))
                    .take(8)
                    .cloned()
                    .collect();
                if !picks.is_empty() {
                    egui::Area::new(egui::Id::new("rg_composer_popover"))
                        .order(egui::Order::Foreground)
                        .fixed_pos(egui::pos2(
                            pill_rect.left(),
                            (pill_rect.top() - 8.0).max(40.0),
                        ))
                        .pivot(egui::Align2::LEFT_BOTTOM)
                        .show(ctx, |ui| {
                            card_frame(p).show(ui, |ui| {
                                ui.set_max_width(pill_rect.width());
                                ui.vertical(|ui| {
                                    for file in picks {
                                        if ui
                                            .button(RichText::new(format!("@{file}")).monospace())
                                            .clicked()
                                        {
                                            state.draft_text.truncate(at_pos);
                                            state.draft_text.push('@');
                                            state.draft_text.push_str(&file);
                                            state.draft_text.push(' ');
                                            *focus_composer_next = true;
                                        }
                                    }
                                });
                            });
                        });
                }
            }
        }
    }

    action
}

fn render_model_picker_menu(
    ui: &mut Ui,
    p: Palette,
    state: &NativeAppState,
    current_model: &str,
    current_effort: &str,
    current_mode: ExecutionMode,
    action: &mut Option<ComposerAction>,
) {
    let raw_groups = group_models_by_family(&state.models, current_model);
    let mut orchestrator_entries: Vec<ModelEntry> = Vec::new();
    let mut non_orch_groups: Vec<ModelGroup> = Vec::new();
    for g in raw_groups {
        if g.entries.len() == 1 && is_orchestrator_family(&g.family_label) {
            orchestrator_entries.push(g.entries[0].clone());
        } else {
            non_orch_groups.push(g);
        }
    }

    let selected_orch = orchestrator_entries.iter().find(|e| e.id == current_model);
    let trigger_label = if let Some(orch) = selected_orch {
        format!("Orchestrator  {}  v", format_orchestrator_variant(orch))
    } else if let Some(entry) = state.models.iter().find(|m| m.id == current_model) {
        let eff = format_effort_label(entry.effort.as_deref().or(Some(current_effort)));
        if eff.is_empty() {
            format!("{}  v", entry.family_label)
        } else {
            format!("{}  {}  v", entry.family_label, eff)
        }
    } else {
        format!(
            "{}  {}  v",
            current_model,
            format_effort_label(Some(current_effort))
        )
    };

    egui::menu::menu_button(ui, RichText::new(trigger_label).color(p.text_primary), |ui| {
        ui.set_min_width(228.0);
        ui.label(RichText::new("Model").small().strong().color(p.text_muted));
        ui.separator();

        for group in &non_orch_groups {
            let is_family_active = group.entries.iter().any(|e| e.id == current_model);
            let has_submenu = group.entries.len() > 1;
            if has_submenu {
                let fam_text = if is_family_active {
                    RichText::new(format!("*  {}", group.family_label))
                        .strong()
                        .color(p.accent_blue)
                } else {
                    RichText::new(&group.family_label).color(p.text_primary)
                };
                ui.menu_button(fam_text, |ui| {
                    ui.set_min_width(152.0);
                    ui.label(
                        RichText::new("Thinking effort")
                            .small()
                            .strong()
                            .color(p.text_muted),
                    );
                    ui.separator();
                    for entry in &group.entries {
                        let eff_raw = entry.effort.as_deref().unwrap_or("high");
                        let eff_label = format_effort_label(Some(eff_raw));
                        let is_exact = entry.id == current_model;
                        let lbl = if is_exact {
                            RichText::new(format!("*  {eff_label}"))
                                .strong()
                                .color(p.accent_blue)
                        } else {
                            RichText::new(eff_label).color(p.text_primary)
                        };
                        if ui.button(lbl).clicked() {
                            *action = Some(ComposerAction::UpdateConfig {
                                model: entry.id.clone(),
                                effort: eff_raw.to_string(),
                                mode: current_mode,
                            });
                            ui.close_menu();
                        }
                    }
                });
            } else if let Some(single) = group.entries.first() {
                let is_exact = single.id == current_model;
                let lbl = if is_exact {
                    RichText::new(format!("*  {}", single.display_name))
                        .strong()
                        .color(p.accent_blue)
                } else {
                    RichText::new(&single.display_name).color(p.text_primary)
                };
                if ui.button(lbl).clicked() {
                    *action = Some(ComposerAction::UpdateConfig {
                        model: single.id.clone(),
                        effort: single
                            .effort
                            .clone()
                            .unwrap_or_else(|| current_effort.to_string()),
                        mode: current_mode,
                    });
                    ui.close_menu();
                }
            }
        }

        // Orchestrator grouped submenu (1:1 with `ORCHESTRATOR_SUBMENU_KEY`)
        if !orchestrator_entries.is_empty() {
            let is_orch_active = selected_orch.is_some();
            let orch_lbl = if is_orch_active {
                RichText::new("*  Orchestrator")
                    .strong()
                    .color(p.accent_blue)
            } else {
                RichText::new("Orchestrator").color(p.text_primary)
            };
            ui.menu_button(orch_lbl, |ui| {
                ui.set_min_width(160.0);
                ui.label(
                    RichText::new("Orchestrator")
                        .small()
                        .strong()
                        .color(p.text_muted),
                );
                ui.separator();
                for entry in &orchestrator_entries {
                    let is_exact = entry.id == current_model;
                    let variant = format_orchestrator_variant(entry);
                    let lbl = if is_exact {
                        RichText::new(format!("*  {variant}"))
                            .strong()
                            .color(p.accent_blue)
                    } else {
                        RichText::new(variant).color(p.text_primary)
                    };
                    if ui.button(lbl).clicked() {
                        *action = Some(ComposerAction::UpdateConfig {
                            model: entry.id.clone(),
                            effort: entry
                                .effort
                                .clone()
                                .unwrap_or_else(|| current_effort.to_string()),
                            mode: current_mode,
                        });
                        ui.close_menu();
                    }
                }
            });
        }

        ui.separator();

        // View Usage row with hover Quota Ring Card (1:1 with `USAGE_SUBMENU_KEY`)
        ui.menu_button(RichText::new("View Usage").color(p.text_secondary), |ui| {
            render_usage_hover_submenu(ui, p, state.usage_snapshot.as_ref());
            ui.separator();
            if ui.button("Open Full Analytics  >").clicked() {
                *action = Some(ComposerAction::OpenUsageView);
                ui.close_menu();
            }
        });
    });
}
