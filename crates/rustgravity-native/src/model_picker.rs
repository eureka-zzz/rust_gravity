use crate::theme::Palette;
use egui::{RichText, Ui};
use rustgravity_core::models::ModelEntry;
use std::collections::{HashMap, HashSet};

pub struct ModelGroup {
    pub family_label: String,
    pub entries: Vec<ModelEntry>,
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

/// Ports RustGravity's `groupModelsByFamily` + `FAMILY_EFFORT_SPECS` from `src/ui/composer.ts`.
pub fn group_models_by_family(models: &[ModelEntry], fallback_id: &str) -> Vec<ModelGroup> {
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

/// Renders Antigravity/RustGravity cascading Model Family -> Hover Effort submenu picker.
/// Returns `Some((model_id, effort))` when the user selects a model/effort.
pub fn render_cascading_model_picker(
    ui: &mut Ui,
    p: Palette,
    models: &[ModelEntry],
    current_model: &str,
    current_effort: &str,
) -> Option<(String, String)> {
    let groups = group_models_by_family(models, current_model);
    let active_label = models
        .iter()
        .find(|m| m.id == current_model)
        .map(|m| {
            let eff = format_effort_label(m.effort.as_deref().or(Some(current_effort)));
            if eff.is_empty() {
                m.family_label.clone()
            } else {
                format!("{} • {}", m.family_label, eff)
            }
        })
        .unwrap_or_else(|| format!("{current_model} • {}", format_effort_label(Some(current_effort))));

    let mut picked: Option<(String, String)> = None;

    egui::menu::menu_button(
        ui,
        RichText::new(format!("{active_label}  ▾")).color(p.text_primary),
        |ui| {
            ui.set_min_width(220.0);
            ui.label(
                RichText::new("Hover a model family to choose effort")
                    .small()
                    .color(p.text_muted),
            );
            ui.separator();

            for group in &groups {
                let is_family_active = group.entries.iter().any(|e| e.id == current_model);
                let has_multiple_efforts =
                    group.entries.len() > 1 && group.entries.iter().any(|e| e.effort.is_some());

                if has_multiple_efforts {
                    let fam_text = if is_family_active {
                        RichText::new(format!("●  {}", group.family_label))
                            .strong()
                            .color(p.accent_blue)
                    } else {
                        RichText::new(&group.family_label).color(p.text_primary)
                    };
                    // Hovering this menu_button opens the cascading Effort submenu automatically!
                    ui.menu_button(fam_text, |ui| {
                        ui.set_min_width(148.0);
                        ui.label(
                            RichText::new("Thinking Effort")
                                .small()
                                .color(p.text_muted),
                        );
                        ui.separator();
                        for entry in &group.entries {
                            let eff_raw = entry.effort.as_deref().unwrap_or("high");
                            let eff_label = format_effort_label(Some(eff_raw));
                            let selected = entry.id == current_model;
                            let btn_text = if selected {
                                RichText::new(format!("✓  {eff_label}"))
                                    .strong()
                                    .color(p.accent_blue)
                            } else {
                                RichText::new(eff_label).color(p.text_primary)
                            };
                            if ui.button(btn_text).clicked() {
                                picked = Some((entry.id.clone(), eff_raw.to_string()));
                                ui.close_menu();
                            }
                        }
                    });
                } else if let Some(single) = group.entries.first() {
                    let selected = single.id == current_model;
                    let text = if selected {
                        RichText::new(format!("✓  {}", single.display_name))
                            .strong()
                            .color(p.accent_blue)
                    } else {
                        RichText::new(&single.display_name).color(p.text_primary)
                    };
                    if ui.button(text).clicked() {
                        picked = Some((
                            single.id.clone(),
                            single
                                .effort
                                .clone()
                                .unwrap_or_else(|| current_effort.to_string()),
                        ));
                        ui.close_menu();
                    }
                }
            }
        },
    );

    picked
}
