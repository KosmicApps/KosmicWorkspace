//! The icons of websites, which have none built in. Kept with the sign-ins, so they're there
//! before the page has loaded.

use std::path::{Path, PathBuf};

use cosmic::widget::image::Handle;
use dock_core::apps::is_slug;

fn file(root: &Path, app: &str) -> Option<PathBuf> {
    is_slug(app).then(|| root.join("icons").join(format!("{app}.png")))
}

pub fn decode(png: &[u8]) -> Option<Handle> {
    let picture = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?.into_rgba8();
    let (width, height) = picture.dimensions();
    Some(Handle::from_rgba(width, height, picture.into_raw()))
}

pub fn load(root: &Path, app: &str) -> Option<Handle> {
    decode(&std::fs::read(file(root, app)?).ok()?)
}

pub fn save(root: &Path, app: &str, png: &[u8]) {
    let Some(file) = file(root, app) else { return };
    let saved = std::fs::create_dir_all(root.join("icons")).and_then(|()| std::fs::write(&file, png));
    if let Err(e) = saved {
        tracing::warn!("[icon] {}: {e}", file.display());
    }
}

pub fn remove(root: &Path, app: &str) {
    if let Some(file) = file(root, app) {
        let _ = std::fs::remove_file(file);
    }
}
