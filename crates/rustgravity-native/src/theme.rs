use egui::{
    pos2, Color32, FontData, FontDefinitions, FontFamily, FontId, Margin, Rect, Response, Rounding,
    Sense, Stroke, TextStyle, TextWrapMode, Ui, Vec2, Visuals,
};
use qrcode::{Color as QrColor, QrCode};
use rustgravity_core::models::AppSettings;
use std::sync::Arc;

pub struct ThemePresetSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub mode: &'static str,
    pub bg: &'static str,
    pub fg: &'static str,
    pub accent: &'static str,
}

pub const THEME_PRESETS: &[ThemePresetSpec] = &[
    ThemePresetSpec {
        id: "default-dark",
        label: "Default Dark",
        mode: "dark",
        bg: "#050608",
        fg: "#e8eaed",
        accent: "#3b82f6",
    },
    ThemePresetSpec {
        id: "midnight",
        label: "Midnight Indigo",
        mode: "dark",
        bg: "#060913",
        fg: "#eef2ff",
        accent: "#6366f1",
    },
    ThemePresetSpec {
        id: "oled",
        label: "OLED Pure Black",
        mode: "dark",
        bg: "#000000",
        fg: "#f5f5f7",
        accent: "#3b82f6",
    },
    ThemePresetSpec {
        id: "slate",
        label: "Nordic Slate",
        mode: "dark",
        bg: "#0f1218",
        fg: "#e2e8f0",
        accent: "#38bdf8",
    },
    ThemePresetSpec {
        id: "light",
        label: "Soft Daylight",
        mode: "light",
        bg: "#f7f8fa",
        fg: "#111827",
        accent: "#2563eb",
    },
];

pub fn parse_hex_color(raw: &str) -> Option<Color32> {
    let s = raw.trim().strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(Color32::from_rgb(r, g, b))
}

pub fn color_to_hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    pub bg_topbar: Color32,
    pub bg_sidebar: Color32,
    pub bg_canvas: Color32,
    pub bg_elevated: Color32,
    pub bg_pill: Color32,
    pub bg_pill_hover: Color32,
    pub bg_user_bubble: Color32,
    pub bg_code: Color32,
    pub border_subtle: Color32,
    pub border_card: Color32,
    pub border_composer: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent_blue: Color32,
    pub accent_blue_subtle: Color32,
    pub accent_green: Color32,
    pub accent_amber: Color32,
    pub accent_red: Color32,
}

impl Palette {
    pub fn from_settings(settings: &AppSettings) -> Self {
        let preset = THEME_PRESETS
            .iter()
            .find(|p| p.id == settings.theme_preset)
            .unwrap_or(&THEME_PRESETS[0]);

        let is_light = settings.theme_mode == "light" || preset.mode == "light";
        let strong = settings.contrast == "strong";

        let bg = parse_hex_color(&settings.custom_bg)
            .or_else(|| parse_hex_color(preset.bg))
            .unwrap_or(Color32::from_rgb(5, 6, 8));
        let fg = parse_hex_color(&settings.custom_fg)
            .or_else(|| parse_hex_color(preset.fg))
            .unwrap_or(Color32::from_rgb(232, 234, 237));
        let accent = parse_hex_color(&settings.custom_accent)
            .or_else(|| parse_hex_color(preset.accent))
            .unwrap_or(Color32::from_rgb(59, 130, 246));
        let accent_subtle = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 36);

        if is_light {
            let light_bg = if bg == Color32::from_rgb(5, 6, 8) || bg == Color32::BLACK {
                Color32::from_rgb(247, 248, 250)
            } else {
                bg
            };
            let light_fg = if fg == Color32::from_rgb(232, 234, 237) {
                Color32::from_rgb(17, 24, 39)
            } else {
                fg
            };
            Self {
                is_dark: false,
                bg_topbar: Color32::WHITE,
                bg_sidebar: Color32::from_rgb(239, 241, 245),
                bg_canvas: light_bg,
                bg_elevated: Color32::WHITE,
                bg_pill: Color32::from_rgb(229, 232, 239),
                bg_pill_hover: Color32::from_rgb(215, 220, 230),
                bg_user_bubble: Color32::from_rgb(235, 243, 255),
                bg_code: Color32::from_rgb(241, 243, 248),
                border_subtle: if strong {
                    Color32::from_rgb(203, 213, 225)
                } else {
                    Color32::from_rgb(226, 232, 240)
                },
                border_card: if strong {
                    Color32::from_rgb(148, 163, 184)
                } else {
                    Color32::from_rgb(203, 213, 225)
                },
                border_composer: if strong {
                    Color32::from_rgb(100, 116, 139)
                } else {
                    Color32::from_rgb(203, 213, 225)
                },
                text_primary: light_fg,
                text_secondary: if strong {
                    Color32::from_rgb(31, 41, 55)
                } else {
                    Color32::from_rgb(55, 65, 81)
                },
                text_muted: if strong {
                    Color32::from_rgb(75, 85, 99)
                } else {
                    Color32::from_rgb(107, 114, 128)
                },
                accent_blue: accent,
                accent_blue_subtle: accent_subtle,
                accent_green: Color32::from_rgb(22, 163, 74),
                accent_amber: Color32::from_rgb(217, 119, 6),
                accent_red: Color32::from_rgb(220, 38, 38),
            }
        } else {
            Self {
                is_dark: true,
                bg_topbar: Color32::from_rgb(11, 12, 15),
                bg_sidebar: Color32::from_rgb(13, 14, 18),
                bg_canvas: bg,
                bg_elevated: Color32::from_rgb(17, 19, 24),
                bg_pill: Color32::from_rgb(26, 29, 36),
                bg_pill_hover: Color32::from_rgb(34, 38, 48),
                bg_user_bubble: Color32::from_rgb(21, 27, 40),
                bg_code: Color32::from_rgb(15, 17, 22),
                border_subtle: if strong {
                    Color32::from_rgb(44, 49, 62)
                } else {
                    Color32::from_rgb(26, 28, 35)
                },
                border_card: if strong {
                    Color32::from_rgb(60, 68, 84)
                } else {
                    Color32::from_rgb(30, 34, 42)
                },
                border_composer: if strong {
                    Color32::from_rgb(78, 88, 108)
                } else {
                    Color32::from_rgb(38, 41, 50)
                },
                text_primary: fg,
                text_secondary: if strong {
                    Color32::from_rgb(224, 228, 236)
                } else {
                    Color32::from_rgb(196, 199, 204)
                },
                text_muted: if strong {
                    Color32::from_rgb(160, 168, 182)
                } else {
                    Color32::from_rgb(124, 130, 141)
                },
                accent_blue: accent,
                accent_blue_subtle: accent_subtle,
                accent_green: Color32::from_rgb(34, 197, 94),
                accent_amber: Color32::from_rgb(245, 158, 11),
                accent_red: Color32::from_rgb(239, 68, 68),
            }
        }
    }
}

/// Crisp vector monochrome icons painted directly via `egui::Painter` (zero font glyph/tofu issues!).
#[derive(Debug, Clone, Copy)]
pub enum IconKind {
    Logo,
    PanelLeft,
    PanelRight,
    OverviewList,
    MoreVertical,
    ChevronRight,
    ChevronDown,
    Plus,
    Close,
    StarOutline,
    StarFilled,
    Edit,
    Trash,
    Folder,
    Settings,
    SendUp,
    StopSquare,
    Shield,
}

pub fn paint_icon(ui: &mut Ui, icon: IconKind, size: f32, color: Color32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint_icon_in_rect(ui.painter(), rect, icon, color);
    resp
}

pub fn icon_button(
    ui: &mut Ui,
    p: Palette,
    icon: IconKind,
    active: bool,
    tooltip: &str,
) -> Response {
    let btn_size = Vec2::splat(26.0);
    let (rect, resp) = ui.allocate_exact_size(btn_size, Sense::click());
    let bg = if active {
        p.bg_pill
    } else if resp.hovered() {
        p.bg_pill_hover
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, Rounding::same(6.0), bg);
    }
    let fg = if active || resp.hovered() {
        p.text_primary
    } else {
        p.text_muted
    };
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(14.0));
    paint_icon_in_rect(ui.painter(), icon_rect, icon, fg);
    resp.on_hover_text(tooltip)
}

/// Windows-style wide top-right close button (42x26px hit area, red hover fill, crisp X icon).
pub fn windows_close_button(ui: &mut Ui, p: Palette, tooltip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(42.0, 26.0), Sense::click());
    let bg = if resp.hovered() {
        Color32::from_rgb(232, 17, 35)
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, Rounding::same(6.0), bg);
    }
    let fg = if resp.hovered() {
        Color32::WHITE
    } else {
        p.text_muted
    };
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(11.0));
    paint_icon_in_rect(ui.painter(), icon_rect, IconKind::Close, fg);
    resp.on_hover_text(tooltip)
}

pub fn mini_icon_button(
    ui: &mut Ui,
    p: Palette,
    icon: IconKind,
    tooltip: &str,
) -> Response {
    let btn_size = Vec2::splat(20.0);
    let (rect, resp) = ui.allocate_exact_size(btn_size, Sense::click());
    if resp.hovered() {
        ui.painter()
            .rect_filled(rect, Rounding::same(4.0), p.bg_pill_hover);
    }
    let fg = if resp.hovered() {
        p.text_primary
    } else {
        p.text_muted
    };
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(11.0));
    paint_icon_in_rect(ui.painter(), icon_rect, icon, fg);
    resp.on_hover_text(tooltip)
}

/// Smoothly rotated vector chevron (angle = 0.0 -> pointing down, PI -> pointing up, -PI/2 -> pointing right).
pub fn paint_chevron_rotated(painter: &egui::Painter, rect: Rect, angle_rad: f32, color: Color32) {
    let c = rect.center();
    let w = rect.width() * 0.28;
    let h = rect.height() * 0.16;
    let raw = [(-w, -h), (0.0, h), (w, -h)];
    let (sin_a, cos_a) = angle_rad.sin_cos();
    let pts: Vec<egui::Pos2> = raw
        .iter()
        .map(|&(x, y)| pos2(c.x + x * cos_a - y * sin_a, c.y + x * sin_a + y * cos_a))
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(1.5, color)));
}

pub fn paint_icon_in_rect(painter: &egui::Painter, rect: Rect, icon: IconKind, color: Color32) {
    let s = Stroke::new(1.5, color);
    let c = rect.center();
    let w = rect.width();
    let h = rect.height();
    let l = rect.left();
    let r = rect.right();
    let t = rect.top();
    let b = rect.bottom();

    match icon {
        IconKind::Logo => {
            // Crisp Antigravity / RustGravity diamond mark
            let pts = vec![
                pos2(c.x, t + h * 0.08),
                pos2(r - w * 0.08, c.y),
                pos2(c.x, b - h * 0.08),
                pos2(l + w * 0.08, c.y),
            ];
            painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
            painter.circle_filled(c, w * 0.16, Color32::from_rgb(5, 6, 8));
        }
        IconKind::PanelLeft => {
            let box_r = rect.shrink(1.0);
            painter.rect_stroke(box_r, Rounding::same(2.0), s);
            let div_x = box_r.left() + box_r.width() * 0.35;
            painter.line_segment([pos2(div_x, box_r.top()), pos2(div_x, box_r.bottom())], s);
        }
        IconKind::PanelRight => {
            let box_r = rect.shrink(1.0);
            painter.rect_stroke(box_r, Rounding::same(2.0), s);
            let div_x = box_r.right() - box_r.width() * 0.35;
            painter.line_segment([pos2(div_x, box_r.top()), pos2(div_x, box_r.bottom())], s);
        }
        IconKind::OverviewList => {
            for frac in [0.25, 0.5, 0.75] {
                let y = t + h * frac;
                painter.line_segment([pos2(l + w * 0.15, y), pos2(r - w * 0.15, y)], s);
            }
        }
        IconKind::MoreVertical => {
            for frac in [0.22, 0.5, 0.78] {
                painter.circle_filled(pos2(c.x, t + h * frac), 1.4, color);
            }
        }
        IconKind::ChevronRight => {
            let pts = vec![
                pos2(c.x - w * 0.16, c.y - h * 0.28),
                pos2(c.x + w * 0.18, c.y),
                pos2(c.x - w * 0.16, c.y + h * 0.28),
            ];
            painter.add(egui::Shape::line(pts, s));
        }
        IconKind::ChevronDown => {
            let pts = vec![
                pos2(c.x - w * 0.28, c.y - h * 0.14),
                pos2(c.x, c.y + h * 0.18),
                pos2(c.x + w * 0.28, c.y - h * 0.14),
            ];
            painter.add(egui::Shape::line(pts, s));
        }
        IconKind::Plus => {
            painter.line_segment([pos2(c.x, t + h * 0.18), pos2(c.x, b - h * 0.18)], s);
            painter.line_segment([pos2(l + w * 0.18, c.y), pos2(r - w * 0.18, c.y)], s);
        }
        IconKind::Close => {
            let m = w * 0.22;
            painter.line_segment([pos2(l + m, t + m), pos2(r - m, b - m)], s);
            painter.line_segment([pos2(r - m, t + m), pos2(l + m, b - m)], s);
        }
        IconKind::StarOutline | IconKind::StarFilled => {
            // Proper 5-point star polygon
            let outer_r = w * 0.44;
            let inner_r = w * 0.20;
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * (std::f32::consts::PI / 5.0);
                let rad = if i % 2 == 0 { outer_r } else { inner_r };
                pts.push(pos2(c.x + rad * angle.cos(), c.y + rad * angle.sin()));
            }
            if matches!(icon, IconKind::StarFilled) {
                // Fill with triangles from center (concave star safe!)
                let mut mesh = egui::Mesh::default();
                let center_idx = mesh.vertices.len() as u32;
                mesh.colored_vertex(c, color);
                for pt in &pts {
                    mesh.colored_vertex(*pt, color);
                }
                for i in 0..10u32 {
                    mesh.add_triangle(center_idx, center_idx + 1 + i, center_idx + 1 + ((i + 1) % 10));
                }
                painter.add(egui::Shape::mesh(mesh));
            } else {
                painter.add(egui::Shape::closed_line(pts, Stroke::new(1.3, color)));
            }
        }
        IconKind::Edit => {
            // Clear angled pencil silhouette with tip & body
            let pts = vec![
                pos2(l + w * 0.14, b - h * 0.14),
                pos2(l + w * 0.22, b - h * 0.38),
                pos2(r - w * 0.30, t + h * 0.14),
                pos2(r - w * 0.14, t + h * 0.30),
                pos2(l + w * 0.38, b - h * 0.22),
            ];
            painter.add(egui::Shape::closed_line(pts, Stroke::new(1.3, color)));
        }
        IconKind::Trash => {
            // Clear trash can icon (lid + body + vertical ribs)
            let st = Stroke::new(1.3, color);
            let lid_y = t + h * 0.24;
            painter.line_segment([pos2(l + w * 0.16, lid_y), pos2(r - w * 0.16, lid_y)], st);
            painter.line_segment(
                [pos2(c.x - w * 0.14, t + h * 0.12), pos2(c.x + w * 0.14, t + h * 0.12)],
                st,
            );
            let body = Rect::from_min_max(
                pos2(l + w * 0.24, lid_y),
                pos2(r - w * 0.24, b - h * 0.12),
            );
            painter.rect_stroke(body, Rounding::same(1.5), st);
            painter.line_segment(
                [pos2(c.x - w * 0.10, lid_y + h * 0.14), pos2(c.x - w * 0.10, b - h * 0.22)],
                st,
            );
            painter.line_segment(
                [pos2(c.x + w * 0.10, lid_y + h * 0.14), pos2(c.x + w * 0.10, b - h * 0.22)],
                st,
            );
        }
        IconKind::Folder => {
            let st = Stroke::new(1.3, color);
            let pts = vec![
                pos2(l + w * 0.12, t + h * 0.22),
                pos2(l + w * 0.42, t + h * 0.22),
                pos2(l + w * 0.52, t + h * 0.34),
                pos2(r - w * 0.12, t + h * 0.34),
                pos2(r - w * 0.12, b - h * 0.16),
                pos2(l + w * 0.12, b - h * 0.16),
            ];
            painter.add(egui::Shape::closed_line(pts, st));
        }
        IconKind::Settings => {
            painter.circle_stroke(c, w * 0.34, s);
            painter.circle_filled(c, w * 0.14, color);
        }
        IconKind::SendUp => {
            painter.line_segment([pos2(c.x, b - h * 0.18), pos2(c.x, t + h * 0.2)], s);
            let head = vec![
                pos2(c.x - w * 0.26, t + h * 0.44),
                pos2(c.x, t + h * 0.18),
                pos2(c.x + w * 0.26, t + h * 0.44),
            ];
            painter.add(egui::Shape::line(head, s));
        }
        IconKind::StopSquare => {
            painter.rect_filled(rect.shrink(w * 0.24), Rounding::same(2.0), color);
        }
        IconKind::Shield => {
            let pts = vec![
                pos2(c.x, t + h * 0.1),
                pos2(r - w * 0.16, t + h * 0.26),
                pos2(r - w * 0.22, c.y + h * 0.16),
                pos2(c.x, b - h * 0.1),
                pos2(l + w * 0.22, c.y + h * 0.16),
                pos2(l + w * 0.16, t + h * 0.26),
            ];
            painter.add(egui::Shape::closed_line(pts, s));
        }
    }
}

/// Loads crisp native OS TrueType fonts + symbol fallback (`seguisym.ttf` / `DejaVuSans.ttf`).
pub fn install_system_fonts(ctx: &egui::Context, font_family: &str) {
    let mut fonts = FontDefinitions::default();

    let prop_candidates: &[&str] = match font_family {
        "jetbrains-mono" => &[
            r"C:\Windows\Fonts\CascadiaMono.ttf",
            r"C:\Windows\Fonts\consola.ttf",
            "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        ],
        "google-sans" => &[
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\arial.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ],
        _ => &[
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\calibri.ttf",
            "/usr/share/fonts/truetype/inter/Inter-Regular.ttf",
            "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ],
    };

    let symbol_candidates: &[&str] = &[
        r"C:\Windows\Fonts\seguisym.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];

    let mono_candidates: &[&str] = &[
        r"C:\Windows\Fonts\consola.ttf",
        r"C:\Windows\Fonts\CascadiaMono.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
    ];

    if let Some(bytes) = prop_candidates.iter().find_map(|p| std::fs::read(p).ok()) {
        fonts
            .font_data
            .insert("rg_ui_sans".to_owned(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "rg_ui_sans".to_owned());
    }

    if let Some(bytes) = symbol_candidates.iter().find_map(|p| std::fs::read(p).ok()) {
        fonts
            .font_data
            .insert("rg_ui_sym".to_owned(), Arc::new(FontData::from_owned(bytes)));
        let list = fonts.families.entry(FontFamily::Proportional).or_default();
        let insert_pos = usize::min(1, list.len());
        list.insert(insert_pos, "rg_ui_sym".to_owned());
    }

    if let Some(bytes) = mono_candidates.iter().find_map(|p| std::fs::read(p).ok()) {
        let mut mono_data = FontData::from_owned(bytes);
        // Align Consolas/monospace baseline downward to sit flush with Segoe UI / Inter proportional text
        mono_data.tweak = egui::FontTweak {
            y_offset_factor: 0.14,
            ..Default::default()
        };
        fonts
            .font_data
            .insert("rg_ui_mono".to_owned(), Arc::new(mono_data));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "rg_ui_mono".to_owned());
    }

    ctx.set_fonts(fonts);
}

pub fn apply_theme(ctx: &egui::Context, settings: &AppSettings) -> Palette {
    let palette = Palette::from_settings(settings);
    let mut visuals = if palette.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.panel_fill = palette.bg_canvas;
    visuals.window_fill = palette.bg_elevated;
    visuals.faint_bg_color = palette.bg_elevated;
    visuals.extreme_bg_color = palette.bg_code;
    visuals.code_bg_color = palette.bg_code;
    visuals.override_text_color = Some(palette.text_primary);
    visuals.hyperlink_color = palette.accent_blue;
    visuals.warn_fg_color = palette.accent_amber;
    visuals.error_fg_color = palette.accent_red;

    visuals.window_rounding = Rounding::same(12.0);
    visuals.window_stroke = Stroke::new(1.0, palette.border_card);
    visuals.menu_rounding = Rounding::same(8.0);
    visuals.selection.bg_fill = palette.accent_blue_subtle;
    visuals.selection.stroke = Stroke::new(1.0, palette.accent_blue);

    visuals.widgets.noninteractive.bg_fill = palette.bg_elevated;
    visuals.widgets.noninteractive.weak_bg_fill = palette.bg_elevated;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, palette.border_subtle);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, palette.text_secondary);
    visuals.widgets.noninteractive.rounding = Rounding::same(8.0);

    visuals.widgets.inactive.bg_fill = palette.bg_pill;
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, palette.border_card);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, palette.text_primary);
    visuals.widgets.inactive.rounding = Rounding::same(8.0);

    visuals.widgets.hovered.bg_fill = palette.bg_pill_hover;
    visuals.widgets.hovered.weak_bg_fill = palette.bg_pill;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, palette.border_composer);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, palette.text_primary);
    visuals.widgets.hovered.rounding = Rounding::same(8.0);

    visuals.widgets.active.bg_fill = palette.accent_blue_subtle;
    visuals.widgets.active.weak_bg_fill = palette.accent_blue_subtle;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, palette.accent_blue);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, palette.text_primary);
    visuals.widgets.active.rounding = Rounding::same(8.0);

    visuals.widgets.open.bg_fill = palette.bg_pill_hover;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, palette.accent_blue);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, palette.text_primary);
    visuals.widgets.open.rounding = Rounding::same(8.0);

    let base_size = (settings.font_size.clamp(12, 18)) as f32;
    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.wrap_mode = Some(TextWrapMode::Wrap);
    style.animation_time = 0.16;
    // Keep GUI chrome non-selectable; chat transcript & file previews opt-in locally.
    style.interaction.selectable_labels = false;
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.window_margin = Margin::same(14.0);
    style.spacing.indent = 12.0;
    style.spacing.scroll.bar_width = 6.0;
    style.spacing.scroll.floating = true;

    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(base_size + 4.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(base_size, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(base_size - 0.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(base_size - 0.5, FontFamily::Monospace),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new((base_size - 2.0).max(10.5), FontFamily::Proportional),
    );

    ctx.set_style(style);
    palette
}

pub fn card_frame(palette: Palette) -> egui::Frame {
    egui::Frame::none()
        .fill(palette.bg_elevated)
        .stroke(Stroke::new(1.0, palette.border_card))
        .rounding(Rounding::same(10.0))
        .inner_margin(Margin::symmetric(12.0, 10.0))
}

pub fn user_bubble_frame(palette: Palette) -> egui::Frame {
    egui::Frame::none()
        .fill(palette.bg_user_bubble)
        .stroke(Stroke::new(1.0, palette.accent_blue_subtle))
        .rounding(Rounding::same(12.0))
        .inner_margin(Margin::symmetric(14.0, 10.0))
}

pub fn composer_pill_frame(palette: Palette) -> egui::Frame {
    egui::Frame::none()
        .fill(palette.bg_elevated)
        .stroke(Stroke::new(1.0, palette.border_composer))
        .rounding(Rounding::same(14.0))
        .inner_margin(Margin::symmetric(12.0, 10.0))
}

pub fn status_pill(ui: &mut Ui, text: &str, color: Color32) {
    let bg = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30);
    egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(
            1.0,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 90),
        ))
        .rounding(Rounding::same(99.0))
        .inner_margin(Margin::symmetric(7.0, 2.0))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).small().color(color));
        });
}

/// Pure native vector QR code renderer (zero JS `uqr`, zero SVG parser).
pub fn draw_qr_code(ui: &mut Ui, data: &str, size: f32) {
    let Ok(code) = QrCode::new(data.as_bytes()) else {
        ui.label("Unable to encode QR");
        return;
    };
    let width = code.width();
    let quiet = 2usize;
    let total_modules = width + quiet * 2;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, Rounding::same(8.0), Color32::WHITE);
    let cell = size / (total_modules as f32);

    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == QrColor::Dark {
                let min = pos2(
                    rect.min.x + ((x + quiet) as f32) * cell,
                    rect.min.y + ((y + quiet) as f32) * cell,
                );
                let max = pos2(min.x + cell + 0.35, min.y + cell + 0.35);
                painter.rect_filled(Rect::from_min_max(min, max), 0.0, Color32::BLACK);
            }
        }
    }
}

/// Native OS chime without Chromium WebAudio thread.
pub fn play_native_chime(enabled: bool) {
    if !enabled {
        return;
    }
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" {
            fn MessageBeep(u_type: u32) -> i32;
        }
        unsafe {
            MessageBeep(0x0000_0040);
        }
    }
    #[cfg(not(windows))]
    {
        print!("\x07");
    }
}
