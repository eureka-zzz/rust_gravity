use crate::state::AttachedImage;
use egui::{ColorImage, Context, TextureOptions};
use rustgravity_core::storage::now_ms;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};

pub fn is_image_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp"
    )
}

/// Detects a hardware `Ctrl+V` rising edge on Windows even when `egui-winit` swallows `Key::V`
/// because the system clipboard holds an image or file list instead of plain text.
#[cfg(windows)]
pub fn detect_ctrl_v_rising_edge(prev_v_down: &mut bool) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn GetAsyncKeyState(v_key: i32) -> i16;
    }
    const VK_CONTROL: i32 = 0x11;
    const VK_V: i32 = 0x56;
    let ctrl_down = unsafe { (GetAsyncKeyState(VK_CONTROL) as u16) & 0x8000 != 0 };
    let v_down = unsafe { (GetAsyncKeyState(VK_V) as u16) & 0x8000 != 0 };
    let rising = ctrl_down && v_down && !*prev_v_down;
    *prev_v_down = v_down;
    rising
}

#[cfg(not(windows))]
pub fn detect_ctrl_v_rising_edge(_prev_v_down: &mut bool) -> bool {
    false
}

/// Reads an image (bitmap screenshot OR copied image files from file manager) from the OS clipboard,
/// saves bitmap pastes as PNG inside `<data_root>/attachments/`, and builds `egui::TextureHandle` thumbnails.
pub fn try_paste_clipboard_images(
    ctx: &Context,
    data_root: &Path,
) -> Result<Vec<AttachedImage>, String> {
    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| format!("Clipboard unavailable: {e}"))?;

    // 1. Try raw RGBA bitmap (Snipping Tool, PrintScreen, browser "Copy Image")
    if let Ok(img) = clipboard.get_image() {
        if img.width > 0 && img.height > 0 && img.bytes.len() >= img.width * img.height * 4 {
            let attach_dir = data_root.join("attachments");
            fs::create_dir_all(&attach_dir)
                .map_err(|e| format!("Failed creating attachments dir: {e}"))?;

            let ts = now_ms();
            let filename = format!("paste-{ts}.png");
            let dest: PathBuf = attach_dir.join(&filename);

            {
                let file = File::create(&dest)
                    .map_err(|e| format!("Failed creating {}: {e}", dest.display()))?;
                let mut encoder = png::Encoder::new(
                    BufWriter::new(file),
                    img.width as u32,
                    img.height as u32,
                );
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                let mut writer = encoder
                    .write_header()
                    .map_err(|e| format!("PNG header error: {e}"))?;
                writer
                    .write_image_data(img.bytes.as_ref())
                    .map_err(|e| format!("PNG encode error: {e}"))?;
            }

            let color_img =
                ColorImage::from_rgba_unmultiplied([img.width, img.height], img.bytes.as_ref());
            let tex = ctx.load_texture(
                format!("attach_thumb_{ts}"),
                color_img,
                TextureOptions::LINEAR,
            );

            return Ok(vec![AttachedImage {
                path: dest.to_string_lossy().replace('\\', "/"),
                filename,
                width: img.width,
                height: img.height,
                texture: Some(tex),
            }]);
        }
    }

    // 2. Fallback: copied image file(s) from Windows Explorer / file manager (`CF_HDROP`)
    if let Ok(files) = clipboard.get().file_list() {
        let mut out = Vec::new();
        for path in files {
            if is_image_path(&path) && path.is_file() {
                out.push(attach_dropped_image_file(ctx, &path));
            }
        }
        if !out.is_empty() {
            return Ok(out);
        }
    }

    Ok(Vec::new())
}

/// Loads a dropped local image file into an `AttachedImage` (with PNG thumbnail when applicable).
pub fn attach_dropped_image_file(ctx: &Context, path: &Path) -> AttachedImage {
    let filename = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "image".to_string());
    let path_str = path.to_string_lossy().replace('\\', "/");

    let mut width = 0usize;
    let mut height = 0usize;
    let mut texture = None;

    if path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("png"))
        .unwrap_or(false)
    {
        if let Ok(file) = File::open(path) {
            let mut decoder = png::Decoder::new(file);
            decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
            if let Ok(mut reader) = decoder.read_info() {
                let mut buf = vec![0; reader.output_buffer_size()];
                if let Ok(info) = reader.next_frame(&mut buf) {
                    if info.color_type == png::ColorType::Rgba
                        && info.bit_depth == png::BitDepth::Eight
                    {
                        width = info.width as usize;
                        height = info.height as usize;
                        let pixels = &buf[..info.buffer_size()];
                        let color_img = ColorImage::from_rgba_unmultiplied([width, height], pixels);
                        texture = Some(ctx.load_texture(
                            format!("drop_thumb_{}", now_ms()),
                            color_img,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
            }
        }
    }

    AttachedImage {
        path: path_str,
        filename,
        width,
        height,
        texture,
    }
}
