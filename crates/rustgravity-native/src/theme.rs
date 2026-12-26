use egui::{Color32, FontFamily, FontId, Margin, Rect, Rounding, Stroke, TextStyle, Ui, Vec2, Visuals};
use qrcode::{Color as QrColor, QrCode};
use rustgravity_core::models::AppSettings;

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
    pub fn from_preset(preset: &str) -> Self {
        match preset {
            "light-clean" | "light" => Self {
                is_dark: false,
                bg_topbar: Color32::from_rgb(245, 246, 248),
                bg_sidebar: Color32::from_rgb(248, 249, 251),
                bg_canvas: Color32::from_rgb(255, 255, 255),
                bg_elevated: Color32::from_rgb(243, 244, 246),
                bg_pill: Color32::from_rgb(235, 238, 243),
                bg_pill_hover: Color32::from_rgb(225, 229, 236),
                bg_user_bubble: Color32::from_rgb(239, 246, 255),
                bg_code: Color32::from_rgb(244, 246, 250),
                border_subtle: Color32::from_rgb(229, 231, 235),
                border_card: Color32::from_rgb(218, 222, 230),
                border_composer: Color32::from_rgb(203, 213, 225),
                text_primary: Color32::from_rgb(17, 24, 39),
                text_secondary: Color32::from_rgb(55, 65, 81),
                text_muted: Color32::from_rgb(107, 114, 128),
                accent_blue: Color32::from_rgb(37, 99, 235),
                accent_blue_subtle: Color32::from_rgba_unmultiplied(37, 99, 235, 28),
                accent_green: Color32::from_rgb(22, 163, 74),
                accent_amber: Color32::from_rgb(217, 119, 6),
                accent_red: Color32::from_rgb(220, 38, 38),
            },
            "midnight" => Self {
                is_dark: true,
                bg_topbar: Color32::from_rgb(8, 10, 18),
                bg_sidebar: Color32::from_rgb(10, 13, 24),
                bg_canvas: Color32::from_rgb(4, 6, 12),
                bg_elevated: Color32::from_rgb(15, 19, 34),
                bg_pill: Color32::from_rgb(22, 28, 48),
                bg_pill_hover: Color32::from_rgb(30, 38, 64),
                bg_user_bubble: Color32::from_rgb(20, 29, 54),
                bg_code: Color32::from_rgb(11, 15, 26),
                border_subtle: Color32::from_rgb(24, 31, 52),
                border_card: Color32::from_rgb(31, 40, 66),
                border_composer: Color32::from_rgb(42, 54, 86),
                text_primary: Color32::from_rgb(236, 240, 248),
                text_secondary: Color32::from_rgb(192, 200, 218),
                text_muted: Color32::from_rgb(122, 134, 160),
                accent_blue: Color32::from_rgb(96, 165, 250),
                accent_blue_subtle: Color32::from_rgba_unmultiplied(96, 165, 250, 34),
                accent_green: Color32::from_rgb(34, 197, 94),
                accent_amber: Color32::from_rgb(245, 158, 11),
                accent_red: Color32::from_rgb(239, 68, 68),
            },
            "slate" => Self {
                is_dark: true,
                bg_topbar: Color32::from_rgb(15, 23, 42),
                bg_sidebar: Color32::from_rgb(17, 25, 44),
                bg_canvas: Color32::from_rgb(11, 17, 32),
                bg_elevated: Color32::from_rgb(24, 34, 56),
                bg_pill: Color32::from_rgb(30, 41, 59),
                bg_pill_hover: Color32::from_rgb(43, 56, 78),
                bg_user_bubble: Color32::from_rgb(28, 42, 68),
                bg_code: Color32::from_rgb(15, 23, 40),
                border_subtle: Color32::from_rgb(30, 41, 59),
                border_card: Color32::from_rgb(45, 58, 79),
                border_composer: Color32::from_rgb(56, 72, 98),
                text_primary: Color32::from_rgb(241, 245, 249),
                text_secondary: Color32::from_rgb(203, 213, 225),
                text_muted: Color32::from_rgb(148, 163, 184),
                accent_blue: Color32::from_rgb(56, 189, 248),
                accent_blue_subtle: Color32::from_rgba_unmultiplied(56, 189, 248, 34),
                accent_green: Color32::from_rgb(34, 197, 94),
                accent_amber: Color32::from_rgb(251, 191, 36),
                accent_red: Color32::from_rgb(248, 113, 113),
            },
            // Exact Antigravity / RustGravity default-dark tokens from src/styles/tokens.css
            _ => Self {
                is_dark: true,
                bg_topbar: Color32::from_rgb(11, 12, 15),
                bg_sidebar: Color32::from_rgb(13, 14, 18),
                bg_canvas: Color32::from_rgb(5, 6, 8),
                bg_elevated: Color32::from_rgb(17, 19, 24),
                bg_pill: Color32::from_rgb(26, 29, 36),
                bg_pill_hover: Color32::from_rgb(34, 38, 48),
                bg_user_bubble: Color32::from_rgb(21, 27, 40),
                bg_code: Color32::from_rgb(15, 17, 22),
                border_subtle: Color32::from_rgb(26, 28, 35),
                border_card: Color32::from_rgb(30, 34, 42),
                border_composer: Color32::from_rgb(38, 41, 50),
                text_primary: Color32::from_rgb(232, 234, 237),
                text_secondary: Color32::from_rgb(196, 199, 204),
                text_muted: Color32::from_rgb(124, 130, 141),
                accent_blue: Color32::from_rgb(59, 130, 246),
                accent_blue_subtle: Color32::from_rgba_unmultiplied(59, 130, 246, 36),
                accent_green: Color32::from_rgb(34, 197, 94),
                accent_amber: Color32::from_rgb(245, 158, 11),
                accent_red: Color32::from_rgb(239, 68, 68),
            },
        }
    }
}

pub fn apply_theme(ctx: &egui::Context, settings: &AppSettings) -> Palette {
    let palette = Palette::from_preset(&settings.theme_preset);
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
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.window_margin = Margin::same(14.0);
    style.spacing.indent = 14.0;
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
        FontId::new(base_size - 1.0, FontFamily::Monospace),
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
        .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 90)))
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
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, Rounding::same(8.0), Color32::WHITE);
    let cell = size / (total_modules as f32);

    for y in 0..width {
        for x in 0..width {
            if code[(x, y)] == QrColor::Dark {
                let min = egui::pos2(
                    rect.min.x + ((x + quiet) as f32) * cell,
                    rect.min.y + ((y + quiet) as f32) * cell,
                );
                let max = egui::pos2(min.x + cell + 0.35, min.y + cell + 0.35);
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
        // MB_ICONASTERISK = 0x00000040
        unsafe {
            MessageBeep(0x0000_0040);
        }
    }
    #[cfg(not(windows))]
    {
        print!("\x07");
    }
}
