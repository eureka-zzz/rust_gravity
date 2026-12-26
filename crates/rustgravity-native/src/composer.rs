use crate::state::{ComposerPopup, NativeAppState};
use crate::theme::{
    card_frame, composer_pill_frame, paint_chevron_rotated, paint_icon_in_rect, status_pill,
    IconKind, Palette,
};
use egui::{
    pos2, Align2, Area, Color32, Id, Key, Margin, Order, Pos2, Rect, Response, RichText, Rounding,
    Sense, Stroke, TextWrapMode, Ui, Vec2,
};
use rustgravity_core::models::{ExecutionMode, ModelEntry, QuotaSnapshot, SendKey};
use std::collections::{HashMap, HashSet};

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
    PasteClipboardImage,
    RemoveAttachedImage(usize),
}

/// Continues bullet list automatically when the user presses Shift+Enter on a bulleted line:
/// - If previous line is `• some text`, appends `• ` on the new line.
/// - If previous line is an empty `• `, removes the empty bullet so user exits the list cleanly.
fn handle_shift_enter_bullet_continuation(draft: &mut String) {
    if !draft.ends_with('\n') {
        return;
    }
    let without_last_nl = &draft[..draft.len() - 1];
    let prev_line = without_last_nl.rsplit('\n').next().unwrap_or("");
    let indent_len = prev_line.len() - prev_line.trim_start_matches(' ').len();
    let indent = prev_line[..indent_len].to_string();
    let rest = &prev_line[indent_len..];

    if let Some(after_bullet) = rest.strip_prefix("• ") {
        if after_bullet.trim().is_empty() {
            // Exit bullet list cleanly on empty bullet line
            let cut = without_last_nl.len().saturating_sub(prev_line.len());
            draft.truncate(cut);
        } else {
            draft.push_str(&indent);
            draft.push_str("• ");
        }
    }
}

/// Realtime in-place text formatting directly inside the message input (no separate preview box):
/// typing `- ` or `* ` at line start immediately transforms into `• ` (bullet dot).
fn apply_inline_text_transforms(draft: &mut String) {
    let mut changed = false;
    let mut out = String::with_capacity(draft.len() + 8);
    let mut first = true;
    for line in draft.split('\n') {
        if !first {
            out.push('\n');
        }
        first = false;
        let leading_spaces = line.len() - line.trim_start_matches(' ').len();
        let rest = &line[leading_spaces..];
        if let Some(after) = rest.strip_prefix("- ") {
            out.push_str(&line[..leading_spaces]);
            out.push_str("• ");
            out.push_str(after);
            changed = true;
        } else if let Some(after) = rest.strip_prefix("* ") {
            out.push_str(&line[..leading_spaces]);
            out.push_str("• ");
            out.push_str(after);
            changed = true;
        } else {
            out.push_str(line);
        }
    }
    if changed {
        *draft = out;
    }
}

/// Pill trigger button with animated rotating chevron (same vector chevron as sidebar projects!).
fn pill_dropdown_button(
    ui: &mut Ui,
    p: Palette,
    id_salt: &str,
    label: &str,
    is_open: bool,
    tooltip: &str,
) -> Response {
    let open_t = ui.ctx().animate_bool(ui.make_persistent_id(id_salt), is_open);
    let font_id = egui::FontId::proportional(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_id, p.text_primary);
    let pad_x = 10.0;
    let chev_w = 14.0;
    let total_w = galley.size().x + pad_x * 2.0 + chev_w + 4.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_w, 26.0), Sense::click());

    let fill = if is_open || resp.hovered() {
        p.bg_pill_hover
    } else {
        p.bg_pill
    };
    let stroke_c = if is_open {
        p.accent_blue
    } else {
        p.border_card
    };
    ui.painter()
        .rect(rect, Rounding::same(8.0), fill, Stroke::new(1.0, stroke_c));

    let text_pos = pos2(
        rect.left() + pad_x,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, p.text_primary);

    // Smoothly rotates chevron from down (0) to up (PI) when opened
    let chev_rect = Rect::from_center_size(
        pos2(rect.right() - pad_x - 4.0, rect.center().y),
        Vec2::splat(11.0),
    );
    paint_chevron_rotated(
        ui.painter(),
        chev_rect,
        open_t * std::f32::consts::PI,
        if is_open || resp.hovered() {
            p.text_primary
        } else {
            p.text_muted
        },
    );

    resp.on_hover_text(tooltip)
}

struct ModelGroup {
    family_label: String,
    entries: Vec<ModelEntry>,
}

const EFFORT_ORDER: &[&str] = &["low", "medium", "high", "xhigh", "max"];
const ORCH_KEY: &str = "__orchestrator__";
const USAGE_KEY: &str = "__usage__";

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

fn draw_quota_ring(ui: &mut Ui, p: Palette, remaining_fraction: f64, disabled: bool, size: f32) {
    let clamped = if disabled {
        0.0
    } else {
        remaining_fraction.clamp(0.0, 1.0) as f32
    };
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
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

fn render_usage_card_body(ui: &mut Ui, p: Palette, snapshot: Option<&QuotaSnapshot>) {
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
                format!(
                    "{}% left",
                    (b.remaining_fraction.clamp(0.0, 1.0) * 100.0).round() as u32
                )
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

/// Floating Antigravity-style composer with upward-opening popups, animated chevrons,
/// and realtime in-place inline formatting (`- ` -> `• `).
pub fn render_composer(
    ctx: &egui::Context,
    state: &mut NativeAppState,
    focus_composer_next: &mut bool,
) -> Option<ComposerAction> {
    let p = state.palette;
    let (cur_model, cur_effort, cur_mode) = state.active_model_effort_mode();
    let mut action: Option<ComposerAction> = None;

    let mut composer_pill_rect: Option<Rect> = None;
    let mut context_btn_rect: Option<Rect> = None;
    let mut model_btn_rect: Option<Rect> = None;
    let mut mode_btn_rect: Option<Rect> = None;
    let mut trigger_clicked_this_frame = false;

    egui::TopBottomPanel::bottom("rg_composer_panel")
        .resizable(false)
        .show_separator_line(false)
        .frame(
            egui::Frame::none()
                .fill(p.bg_canvas)
                // Bottom margin = 20px so the composer pill floats cleanly above the bottom edge!
                .inner_margin(Margin {
                    left: 16.0,
                    right: 16.0,
                    top: 6.0,
                    bottom: 20.0,
                }),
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

                    // Queued prompts bar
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

                    // Attached images thumbnail bar (pasted via Ctrl+V or drag-and-drop)
                    if !state.attached_images.is_empty() {
                        let mut remove_idx: Option<usize> = None;
                        ui.horizontal_wrapped(|ui| {
                            for (idx, img) in state.attached_images.iter().enumerate() {
                                egui::Frame::none()
                                    .fill(p.bg_elevated)
                                    .stroke(Stroke::new(1.0, p.border_card))
                                    .rounding(Rounding::same(8.0))
                                    .inner_margin(Margin::symmetric(6.0, 4.0))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            if let Some(tex) = &img.texture {
                                                let aspect = if img.height > 0 {
                                                    (img.width as f32 / img.height as f32)
                                                        .clamp(0.5, 2.2)
                                                } else {
                                                    1.0
                                                };
                                                let h = 34.0;
                                                let w = (h * aspect).min(68.0);
                                                ui.add(
                                                    egui::Image::new((tex.id(), Vec2::new(w, h)))
                                                        .rounding(Rounding::same(4.0)),
                                                );
                                            }
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    RichText::new(&img.filename)
                                                        .small()
                                                        .color(p.text_primary),
                                                );
                                                if img.width > 0 && img.height > 0 {
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{}x{}",
                                                            img.width, img.height
                                                        ))
                                                        .small()
                                                        .color(p.text_muted),
                                                    );
                                                }
                                            });
                                            if ui
                                                .small_button("x")
                                                .on_hover_text("Remove image")
                                                .clicked()
                                            {
                                                remove_idx = Some(idx);
                                            }
                                        });
                                    });
                            }
                        });
                        if let Some(idx) = remove_idx {
                            action = Some(ComposerAction::RemoveAttachedImage(idx));
                        }
                        ui.add_space(4.0);
                    }

                    // Elevated floating pill box
                    let pill_resp = composer_pill_frame(p).show(ui, |ui| {
                        let placeholder = match state.settings.send_key {
                            SendKey::CtrlEnter => {
                                "Ask Antigravity anything... (@ file, / command, Ctrl+Enter to send)"
                            }
                            SendKey::Enter => "Ask Antigravity anything... (@ file, / command)",
                        };

                        let resp = ui.add(
                            egui::TextEdit::multiline(&mut state.draft_text)
                                .id(Id::new("rg_composer_input"))
                                .hint_text(placeholder)
                                .frame(false)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        );
                        if resp.changed() {
                            apply_inline_text_transforms(&mut state.draft_text);
                        }
                        if *focus_composer_next {
                            resp.request_focus();
                            *focus_composer_next = false;
                        }
                        if resp.has_focus() {
                            // Detect Ctrl+V with image on clipboard (when no text Paste event fired)
                            let paste_key =
                                ui.input(|i| i.modifiers.command && i.key_pressed(Key::V));
                            let had_text_paste = ui.input(|i| {
                                i.events
                                    .iter()
                                    .any(|e| matches!(e, egui::Event::Paste(s) if !s.is_empty()))
                            });
                            if paste_key && !had_text_paste {
                                action = Some(ComposerAction::PasteClipboardImage);
                            }

                            let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
                            let shift = ui.input(|i| i.modifiers.shift);
                            let cmd = ui.input(|i| i.modifiers.command);
                            if enter_pressed && shift {
                                handle_shift_enter_bullet_continuation(&mut state.draft_text);
                            }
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

                        ui.add_space(8.0);

                        // Bottom controls row inside pill
                        ui.horizontal(|ui| {
                            // `+` Add Context trigger (opens UPWARD!)
                            let ctx_open = state.composer_popup == ComposerPopup::AddContext;
                            let (c_rect, c_resp) =
                                ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
                            let c_fill = if ctx_open || c_resp.hovered() {
                                p.bg_pill_hover
                            } else {
                                p.bg_pill
                            };
                            ui.painter().rect(
                                c_rect,
                                Rounding::same(7.0),
                                c_fill,
                                Stroke::new(
                                    1.0,
                                    if ctx_open { p.accent_blue } else { p.border_card },
                                ),
                            );
                            paint_icon_in_rect(
                                ui.painter(),
                                Rect::from_center_size(c_rect.center(), Vec2::splat(13.0)),
                                IconKind::Plus,
                                if ctx_open || c_resp.hovered() {
                                    p.text_primary
                                } else {
                                    p.text_secondary
                                },
                            );
                            context_btn_rect = Some(c_rect);
                            if c_resp.on_hover_text("Add Context").clicked() {
                                trigger_clicked_this_frame = true;
                                state.composer_popup = if ctx_open {
                                    ComposerPopup::None
                                } else {
                                    ComposerPopup::AddContext
                                };
                            }

                            // Model Picker trigger with animated vector chevron (opens UPWARD!)
                            let model_open = state.composer_popup == ComposerPopup::Model;
                            let model_label = resolve_model_trigger_label(
                                &state.models,
                                &cur_model,
                                &cur_effort,
                            );
                            let m_resp = pill_dropdown_button(
                                ui,
                                p,
                                "composer_model_pill",
                                &model_label,
                                model_open,
                                "Select model and thinking effort",
                            );
                            model_btn_rect = Some(m_resp.rect);
                            if m_resp.clicked() {
                                trigger_clicked_this_frame = true;
                                if model_open {
                                    state.composer_popup = ComposerPopup::None;
                                    state.model_hover_submenu = None;
                                } else {
                                    state.composer_popup = ComposerPopup::Model;
                                    state.model_hover_submenu = None;
                                }
                            }

                            // Right side: Circular Send/Stop + Mode Picker trigger (opens UPWARD!)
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
                                    let (btn_rect, btn_resp) =
                                        ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                                    ui.painter().circle_filled(btn_rect.center(), 14.0, fill);
                                    let icon_r = Rect::from_center_size(
                                        btn_rect.center(),
                                        Vec2::splat(14.0),
                                    );
                                    paint_icon_in_rect(
                                        ui.painter(),
                                        icon_r,
                                        icon_kind,
                                        Color32::WHITE,
                                    );
                                    if btn_resp.on_hover_text(tip).clicked() {
                                        action = Some(ComposerAction::SendOrStop);
                                    }

                                    ui.add_space(4.0);

                                    let mode_open = state.composer_popup == ComposerPopup::Mode;
                                    let active_mode_spec = MODE_OPTIONS
                                        .iter()
                                        .find(|m| m.value == cur_mode)
                                        .unwrap_or(&MODE_OPTIONS[0]);
                                    let md_resp = pill_dropdown_button(
                                        ui,
                                        p,
                                        "composer_mode_pill",
                                        active_mode_spec.label,
                                        mode_open,
                                        "Execution & Permission Mode",
                                    );
                                    mode_btn_rect = Some(md_resp.rect);
                                    if md_resp.clicked() {
                                        trigger_clicked_this_frame = true;
                                        state.composer_popup = if mode_open {
                                            ComposerPopup::None
                                        } else {
                                            ComposerPopup::Mode
                                        };
                                    }
                                },
                            );
                        });
                    });
                    composer_pill_rect = Some(pill_resp.response.rect);
                });
        });

    // Render UPWARD-opening popups strictly ABOVE their trigger buttons (never overlapping buttons!)
    let mut popup_rects: Vec<Rect> = Vec::new();
    match state.composer_popup {
        ComposerPopup::AddContext => {
            if let Some(anchor) = context_btn_rect {
                let area_resp = Area::new(Id::new("rg_popup_add_context"))
                    .order(Order::Foreground)
                    .fixed_pos(pos2(anchor.left(), (anchor.top() - 8.0).max(40.0)))
                    .pivot(Align2::LEFT_BOTTOM)
                    .show(ctx, |ui| {
                        card_frame(p).show(ui, |ui| {
                            ui.set_width(168.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new("Add Context")
                                        .small()
                                        .strong()
                                        .color(p.text_muted),
                                );
                                ui.separator();
                                if ui
                                    .add(
                                        egui::Button::new("Paste Image")
                                            .min_size(Vec2::new(152.0, 26.0)),
                                    )
                                    .clicked()
                                {
                                    action = Some(ComposerAction::PasteClipboardImage);
                                    state.composer_popup = ComposerPopup::None;
                                }
                                if ui
                                    .add(egui::Button::new("Files").min_size(Vec2::new(152.0, 26.0)))
                                    .clicked()
                                {
                                    action = Some(ComposerAction::PickContextFile);
                                    state.composer_popup = ComposerPopup::None;
                                }
                                if ui
                                    .add(
                                        egui::Button::new("Folder")
                                            .min_size(Vec2::new(152.0, 26.0)),
                                    )
                                    .clicked()
                                {
                                    action = Some(ComposerAction::AddProjectFolder);
                                    state.composer_popup = ComposerPopup::None;
                                }
                                if ui
                                    .add(
                                        egui::Button::new("@  Mentions")
                                            .min_size(Vec2::new(152.0, 26.0)),
                                    )
                                    .clicked()
                                {
                                    if !state.draft_text.is_empty()
                                        && !state.draft_text.ends_with(' ')
                                    {
                                        state.draft_text.push(' ');
                                    }
                                    state.draft_text.push('@');
                                    *focus_composer_next = true;
                                    state.composer_popup = ComposerPopup::None;
                                }
                                if ui
                                    .add(
                                        egui::Button::new("/  Actions")
                                            .min_size(Vec2::new(152.0, 26.0)),
                                    )
                                    .clicked()
                                {
                                    state.draft_text = "/".to_string();
                                    *focus_composer_next = true;
                                    state.composer_popup = ComposerPopup::None;
                                }
                            });
                        });
                    });
                popup_rects.push(area_resp.response.rect);
            }
        }
        ComposerPopup::Model => {
            if let Some(anchor) = model_btn_rect {
                let (main_r, sub_r) = render_upward_model_popup(
                    ctx,
                    p,
                    state,
                    anchor,
                    &cur_model,
                    &cur_effort,
                    cur_mode,
                    &mut action,
                );
                popup_rects.push(main_r);
                if let Some(sr) = sub_r {
                    popup_rects.push(sr);
                }
            }
        }
        ComposerPopup::Mode => {
            if let Some(anchor) = mode_btn_rect {
                let area_resp = Area::new(Id::new("rg_popup_mode"))
                    .order(Order::Foreground)
                    .fixed_pos(pos2(anchor.right(), (anchor.top() - 8.0).max(40.0)))
                    .pivot(Align2::RIGHT_BOTTOM)
                    .show(ctx, |ui| {
                        card_frame(p).show(ui, |ui| {
                            ui.set_width(256.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new("This Conversation")
                                        .small()
                                        .strong()
                                        .color(p.text_muted),
                                );
                                ui.separator();
                                for opt in MODE_OPTIONS {
                                    let is_sel = opt.value == cur_mode;
                                    let is_def = opt.value == state.settings.default_mode;
                                    ui.horizontal(|ui| {
                                        let lbl = if is_sel {
                                            RichText::new(format!("*  {}", opt.label))
                                                .strong()
                                                .color(p.accent_blue)
                                        } else {
                                            RichText::new(opt.label).color(p.text_primary)
                                        };
                                        if ui.button(lbl).clicked() {
                                            action = Some(ComposerAction::UpdateConfig {
                                                model: cur_model.clone(),
                                                effort: cur_effort.clone(),
                                                mode: opt.value,
                                            });
                                            state.composer_popup = ComposerPopup::None;
                                        }
                                        if is_def {
                                            status_pill(ui, "Default", p.text_muted);
                                        }
                                    });
                                    ui.label(
                                        RichText::new(opt.desc).small().color(p.text_muted),
                                    );
                                    ui.add_space(4.0);
                                }
                            });
                        });
                    });
                popup_rects.push(area_resp.response.rect);
            }
        }
        ComposerPopup::None => {}
    }

    // Close active upward popup when clicking outside all popup rects
    if state.composer_popup != ComposerPopup::None
        && !trigger_clicked_this_frame
        && ctx.input(|i| i.pointer.any_click())
    {
        let ptr_pos = ctx.input(|i| i.pointer.interact_pos());
        let inside_any = ptr_pos
            .map(|pos| popup_rects.iter().any(|r| r.contains(pos)))
            .unwrap_or(false);
        if !inside_any {
            state.composer_popup = ComposerPopup::None;
            state.model_hover_submenu = None;
        }
    }

    // Floating `/` and `@` autocomplete popover strictly above the composer pill (never steals focus!)
    if state.composer_popup == ComposerPopup::None {
        if let Some(pill_rect) = composer_pill_rect {
            let draft_trim = state.draft_text.trim_start().to_string();
            if draft_trim.starts_with('/') && !draft_trim.contains(' ') {
                let matches: Vec<_> = SLASH_COMMANDS
                    .iter()
                    .filter(|(cmd, _)| cmd.starts_with(draft_trim.as_str()))
                    .collect();
                if !matches.is_empty() {
                    Area::new(Id::new("rg_composer_popover"))
                        .order(Order::Foreground)
                        .fixed_pos(pos2(pill_rect.left(), (pill_rect.top() - 8.0).max(40.0)))
                        .pivot(Align2::LEFT_BOTTOM)
                        .show(ctx, |ui| {
                            card_frame(p).show(ui, |ui| {
                                ui.set_max_width(pill_rect.width());
                                ui.vertical(|ui| {
                                    for (cmd, desc) in matches {
                                        ui.horizontal(|ui| {
                                            if ui
                                                .button(
                                                    RichText::new(*cmd)
                                                        .monospace()
                                                        .color(p.accent_blue),
                                                )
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
                        Area::new(Id::new("rg_composer_popover"))
                            .order(Order::Foreground)
                            .fixed_pos(pos2(
                                pill_rect.left(),
                                (pill_rect.top() - 8.0).max(40.0),
                            ))
                            .pivot(Align2::LEFT_BOTTOM)
                            .show(ctx, |ui| {
                                card_frame(p).show(ui, |ui| {
                                    ui.set_max_width(pill_rect.width());
                                    ui.vertical(|ui| {
                                        for file in picks {
                                            if ui
                                                .button(
                                                    RichText::new(format!("@{file}")).monospace(),
                                                )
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
    }

    action
}

fn resolve_model_trigger_label(
    models: &[ModelEntry],
    current_model: &str,
    current_effort: &str,
) -> String {
    if let Some(entry) = models.iter().find(|m| m.id == current_model) {
        if is_orchestrator_family(&entry.family_label) {
            return format!("Orchestrator  {}", format_orchestrator_variant(entry));
        }
        let eff = format_effort_label(entry.effort.as_deref().or(Some(current_effort)));
        if eff.is_empty() {
            entry.family_label.clone()
        } else {
            format!("{}  {}", entry.family_label, eff)
        }
    } else {
        format!(
            "{}  {}",
            current_model,
            format_effort_label(Some(current_effort))
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn render_upward_model_popup(
    ctx: &egui::Context,
    p: Palette,
    state: &mut NativeAppState,
    anchor: Rect,
    current_model: &str,
    current_effort: &str,
    current_mode: ExecutionMode,
    action: &mut Option<ComposerAction>,
) -> (Rect, Option<Rect>) {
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

    let main_area = Area::new(Id::new("rg_popup_model_main"))
        .order(Order::Foreground)
        .fixed_pos(pos2(anchor.left(), (anchor.top() - 8.0).max(40.0)))
        .pivot(Align2::LEFT_BOTTOM)
        .show(ctx, |ui| {
            card_frame(p).show(ui, |ui| {
                ui.set_width(230.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new("Model").small().strong().color(p.text_muted));
                    ui.separator();

                    for group in &non_orch_groups {
                        let is_fam_active = group.entries.iter().any(|e| e.id == current_model);
                        let has_sub = group.entries.len() > 1;
                        let is_exp =
                            has_sub && state.model_hover_submenu.as_deref() == Some(&group.family_label);

                        let lbl = if is_fam_active {
                            RichText::new(format!("*  {}", group.family_label))
                                .strong()
                                .color(p.accent_blue)
                        } else {
                            RichText::new(&group.family_label).color(p.text_primary)
                        };
                        let btn = egui::Button::new(lbl)
                            .fill(if is_exp { p.bg_pill_hover } else { Color32::TRANSPARENT })
                            .stroke(Stroke::NONE)
                            .min_size(Vec2::new(214.0, 26.0));
                        let resp = ui.add(btn);
                        if has_sub {
                            let chev_r = Rect::from_center_size(
                                pos2(resp.rect.right() - 10.0, resp.rect.center().y),
                                Vec2::splat(10.0),
                            );
                            paint_icon_in_rect(
                                ui.painter(),
                                chev_r,
                                IconKind::ChevronRight,
                                p.text_muted,
                            );
                            if resp.hovered() || resp.clicked() {
                                state.model_hover_submenu = Some(group.family_label.clone());
                            }
                        } else if resp.clicked() {
                            if let Some(single) = group.entries.first() {
                                *action = Some(ComposerAction::UpdateConfig {
                                    model: single.id.clone(),
                                    effort: single
                                        .effort
                                        .clone()
                                        .unwrap_or_else(|| current_effort.to_string()),
                                    mode: current_mode,
                                });
                                state.composer_popup = ComposerPopup::None;
                                state.model_hover_submenu = None;
                            }
                        }
                    }

                    if !orchestrator_entries.is_empty() {
                        let is_exp = state.model_hover_submenu.as_deref() == Some(ORCH_KEY);
                        let lbl = if selected_orch.is_some() {
                            RichText::new("*  Orchestrator")
                                .strong()
                                .color(p.accent_blue)
                        } else {
                            RichText::new("Orchestrator").color(p.text_primary)
                        };
                        let resp = ui.add(
                            egui::Button::new(lbl)
                                .fill(if is_exp {
                                    p.bg_pill_hover
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .stroke(Stroke::NONE)
                                .min_size(Vec2::new(214.0, 26.0)),
                        );
                        let chev_r = Rect::from_center_size(
                            pos2(resp.rect.right() - 10.0, resp.rect.center().y),
                            Vec2::splat(10.0),
                        );
                        paint_icon_in_rect(
                            ui.painter(),
                            chev_r,
                            IconKind::ChevronRight,
                            p.text_muted,
                        );
                        if resp.hovered() || resp.clicked() {
                            state.model_hover_submenu = Some(ORCH_KEY.to_string());
                        }
                    }

                    ui.separator();

                    let usage_exp = state.model_hover_submenu.as_deref() == Some(USAGE_KEY);
                    let u_resp = ui.add(
                        egui::Button::new(RichText::new("View Usage").color(p.text_secondary))
                            .fill(if usage_exp {
                                p.bg_pill_hover
                            } else {
                                Color32::TRANSPARENT
                            })
                            .stroke(Stroke::NONE)
                            .min_size(Vec2::new(214.0, 26.0)),
                    );
                    let chev_r = Rect::from_center_size(
                        pos2(u_resp.rect.right() - 10.0, u_resp.rect.center().y),
                        Vec2::splat(10.0),
                    );
                    paint_icon_in_rect(
                        ui.painter(),
                        chev_r,
                        IconKind::ChevronRight,
                        p.text_muted,
                    );
                    if u_resp.hovered() {
                        state.model_hover_submenu = Some(USAGE_KEY.to_string());
                    }
                    if u_resp.clicked() {
                        *action = Some(ComposerAction::OpenUsageView);
                        state.composer_popup = ComposerPopup::None;
                        state.model_hover_submenu = None;
                    }
                });
            });
        });

    let main_rect = main_area.response.rect;
    let mut sub_rect: Option<Rect> = None;

    if let Some(sub_key) = state.model_hover_submenu.clone() {
        let sub_pos = pos2(main_rect.right() + 6.0, main_rect.bottom());
        if sub_key == USAGE_KEY {
            let sr = Area::new(Id::new("rg_popup_model_sub"))
                .order(Order::Foreground)
                .fixed_pos(sub_pos)
                .pivot(Align2::LEFT_BOTTOM)
                .show(ctx, |ui| {
                    card_frame(p).show(ui, |ui| {
                        ui.set_width(236.0);
                        render_usage_card_body(ui, p, state.usage_snapshot.as_ref());
                    });
                });
            sub_rect = Some(sr.response.rect);
        } else if sub_key == ORCH_KEY {
            let sr = Area::new(Id::new("rg_popup_model_sub"))
                .order(Order::Foreground)
                .fixed_pos(sub_pos)
                .pivot(Align2::LEFT_BOTTOM)
                .show(ctx, |ui| {
                    card_frame(p).show(ui, |ui| {
                        ui.set_width(172.0);
                        ui.vertical(|ui| {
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
                                if ui
                                    .add(egui::Button::new(lbl).min_size(Vec2::new(156.0, 26.0)))
                                    .clicked()
                                {
                                    *action = Some(ComposerAction::UpdateConfig {
                                        model: entry.id.clone(),
                                        effort: entry
                                            .effort
                                            .clone()
                                            .unwrap_or_else(|| current_effort.to_string()),
                                        mode: current_mode,
                                    });
                                    state.composer_popup = ComposerPopup::None;
                                    state.model_hover_submenu = None;
                                }
                            }
                        });
                    });
                });
            sub_rect = Some(sr.response.rect);
        } else if let Some(grp) = non_orch_groups.iter().find(|g| g.family_label == sub_key) {
            let sr = Area::new(Id::new("rg_popup_model_sub"))
                .order(Order::Foreground)
                .fixed_pos(sub_pos)
                .pivot(Align2::LEFT_BOTTOM)
                .show(ctx, |ui| {
                    card_frame(p).show(ui, |ui| {
                        ui.set_width(164.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("Thinking effort")
                                    .small()
                                    .strong()
                                    .color(p.text_muted),
                            );
                            ui.separator();
                            for entry in &grp.entries {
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
                                if ui
                                    .add(egui::Button::new(lbl).min_size(Vec2::new(148.0, 26.0)))
                                    .clicked()
                                {
                                    *action = Some(ComposerAction::UpdateConfig {
                                        model: entry.id.clone(),
                                        effort: eff_raw.to_string(),
                                        mode: current_mode,
                                    });
                                    state.composer_popup = ComposerPopup::None;
                                    state.model_hover_submenu = None;
                                }
                            }
                        });
                    });
                });
            sub_rect = Some(sr.response.rect);
        }
    }

    (main_rect, sub_rect)
}
