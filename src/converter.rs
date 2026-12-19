use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolutionPreset {
    Original,
    Uhd4K,
    Qhd1440p,
    Fhd1080p,
    Hd720p,
    Sd800x600,
    Square1080,
    Custom,
}

impl ResolutionPreset {
    pub const ALL: &'static [ResolutionPreset] = &[
        ResolutionPreset::Original,
        ResolutionPreset::Uhd4K,
        ResolutionPreset::Qhd1440p,
        ResolutionPreset::Fhd1080p,
        ResolutionPreset::Hd720p,
        ResolutionPreset::Sd800x600,
        ResolutionPreset::Square1080,
        ResolutionPreset::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "original (no resize)",
            Self::Uhd4K => "3840x2160 (4k)",
            Self::Qhd1440p => "2560x1440 (1440p)",
            Self::Fhd1080p => "1920x1080 (1080p)",
            Self::Hd720p => "1280x720 (720p)",
            Self::Sd800x600 => "800x600",
            Self::Square1080 => "1080x1080 (square)",
            Self::Custom => "custom",
        }
    }

    pub fn geometry(self) -> Option<&'static str> {
        match self {
            Self::Original => None,
            Self::Uhd4K => Some("3840x2160"),
            Self::Qhd1440p => Some("2560x1440"),
            Self::Fhd1080p => Some("1920x1080"),
            Self::Hd720p => Some("1280x720"),
            Self::Sd800x600 => Some("800x600"),
            Self::Square1080 => Some("1080x1080"),
            Self::Custom => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFormat {
    SameAsInput,
    Png,
    Jpg,
    Webp,
    Avif,
}

impl OutputFormat {
    pub const ALL: &'static [OutputFormat] = &[
        OutputFormat::SameAsInput,
        OutputFormat::Png,
        OutputFormat::Jpg,
        OutputFormat::Webp,
        OutputFormat::Avif,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::SameAsInput => "same as input",
            Self::Png => "png (.png)",
            Self::Jpg => "jpg (.jpg)",
            Self::Webp => "webp (.webp)",
            Self::Avif => "avif (.avif)",
        }
    }

    pub fn extension(self) -> Option<&'static str> {
        match self {
            Self::SameAsInput => None,
            Self::Png => Some("png"),
            Self::Jpg => Some("jpg"),
            Self::Webp => Some("webp"),
            Self::Avif => Some("avif"),
        }
    }
}

/// Checks whether a file path looks like a supported image format.
pub fn is_supported_image(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "avif"
            | "gif"
            | "bmp"
            | "tif"
            | "tiff"
            | "heic"
            | "heif"
            | "svg"
            | "ico"
            | "jxl"
    )
}

/// Builds the default output filename: `<stem>-resized.<ext>`.
pub fn default_output_filename(input_path: &Path, format: OutputFormat) -> String {
    let stem = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("image");

    let ext = format
        .extension()
        .map(str::to_string)
        .or_else(|| {
            input_path
                .extension()
                .and_then(|e| e.to_str())
                .filter(|e| !e.is_empty())
                .map(str::to_string)
        });

    match ext {
        Some(ext) => format!("{stem}-resized.{ext}"),
        None => format!("{stem}-resized"),
    }
}

/// Updates the extension of an existing output filename when the user changes
/// the output format dropdown, preserving any custom stem edits.
pub fn update_filename_extension(
    current_name: &str,
    input_path: &Path,
    format: OutputFormat,
) -> String {
    let trimmed = current_name.trim();
    if trimmed.is_empty() {
        return default_output_filename(input_path, format);
    }

    let current_path = Path::new(trimmed);
    let stem = current_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(trimmed);

    let ext = format
        .extension()
        .map(str::to_string)
        .or_else(|| {
            input_path
                .extension()
                .and_then(|e| e.to_str())
                .filter(|e| !e.is_empty())
                .map(str::to_string)
        });

    match ext {
        Some(ext) => format!("{stem}.{ext}"),
        None => stem.to_string(),
    }
}

/// Resolves the ImageMagick `-resize` geometry string for the chosen preset.
/// Returns `Ok(None)` when no resize should be performed (`ResolutionPreset::Original`).
pub fn resolve_resize_geometry(
    preset: ResolutionPreset,
    custom_width: &str,
    custom_height: &str,
) -> Result<Option<String>, String> {
    if preset != ResolutionPreset::Custom {
        return Ok(preset.geometry().map(str::to_string));
    }

    let w_str = custom_width.trim();
    let h_str = custom_height.trim();

    if w_str.is_empty() && h_str.is_empty() {
        return Err("enter a custom width, height, or both.".to_string());
    }

    let width = if w_str.is_empty() {
        None
    } else {
        let val: u32 = w_str
            .parse()
            .map_err(|_| format!("invalid width: '{w_str}'"))?;
        if val == 0 {
            return Err("width must be greater than 0.".to_string());
        }
        Some(val)
    };

    let height = if h_str.is_empty() {
        None
    } else {
        let val: u32 = h_str
            .parse()
            .map_err(|_| format!("invalid height: '{h_str}'"))?;
        if val == 0 {
            return Err("height must be greater than 0.".to_string());
        }
        Some(val)
    };

    let geom = match (width, height) {
        (Some(w), Some(h)) => format!("{w}x{h}"),
        (Some(w), None) => format!("{w}x"),
        (None, Some(h)) => format!("x{h}"),
        (None, None) => unreachable!(),
    };
    Ok(Some(geom))
}

/// Tracks the last seen input directory so that picking another file in the same
/// directory preserves any manual edits the user made to the output directory.
#[derive(Default, Debug)]
pub struct OutputDirTracker {
    last_input_dir: Option<PathBuf>,
}

impl OutputDirTracker {
    /// Decides whether `output_dir` should be replaced with `new_input_dir`.
    /// Returns `Some(new_dir_string)` when it should update, or `None` when the
    /// current output directory should stay untouched.
    pub fn next_output_dir(
        &mut self,
        new_input_dir: &Path,
        current_output_dir: &str,
    ) -> Option<String> {
        let same_as_last = self.last_input_dir.as_deref() == Some(new_input_dir);
        let is_empty = current_output_dir.trim().is_empty();
        self.last_input_dir = Some(new_input_dir.to_path_buf());

        if is_empty || !same_as_last {
            Some(new_input_dir.to_string_lossy().into_owned())
        } else {
            None
        }
    }
}

/// Detects the installed ImageMagick binary (`magick` for IM7, `convert` fallback for IM6).
pub fn find_imagemagick_binary() -> Option<&'static str> {
    for bin in ["magick", "convert"] {
        if Command::new(bin)
            .arg("-version")
            .output()
            .is_ok_and(|out| out.status.success())
        {
            return Some(bin);
        }
    }
    None
}

/// Builds the argument list for ImageMagick (`magick` or `convert`).
pub fn build_magick_args(
    input: &Path,
    output: &Path,
    resize_geometry: Option<&str>,
) -> Vec<OsString> {
    let mut args = Vec::with_capacity(4);
    args.push(input.as_os_str().to_os_string());
    if let Some(geom) = resize_geometry {
        args.push(OsString::from("-resize"));
        args.push(OsString::from(geom));
    }
    args.push(output.as_os_str().to_os_string());
    args
}

/// Runs ImageMagick to convert and optionally resize `input` to `output`.
pub fn convert_image(
    input: &Path,
    output: &Path,
    resize_geometry: Option<&str>,
) -> Result<PathBuf, String> {
    if !input.exists() {
        return Err(format!("input file does not exist: {}", input.display()));
    }

    if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create output directory {}: {e}", parent.display()))?;
    }

    let bin = find_imagemagick_binary().ok_or_else(|| {
        "imagemagick not found in path. install `imagemagick` (`magick` or `convert`).".to_string()
    })?;

    let args = build_magick_args(input, output, resize_geometry);
    let result = Command::new(bin)
        .args(&args)
        .output()
        .map_err(|e| format!("failed to launch `{bin}`: {e}"))?;

    if result.status.success() {
        Ok(output.to_path_buf())
    } else {
        let stderr = String::from_utf8_lossy(&result.stderr).trim().to_string();
        if stderr.is_empty() {
            Err(format!("`{bin}` exited with status {}", result.status))
        } else {
            Err(stderr)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn default_filename_uses_stem_resized_ext() {
        let input = Path::new("/home/user/photos/vacation.png");
        assert_eq!(
            default_output_filename(input, OutputFormat::SameAsInput),
            "vacation-resized.png"
        );
        assert_eq!(
            default_output_filename(input, OutputFormat::Webp),
            "vacation-resized.webp"
        );
        assert_eq!(
            default_output_filename(input, OutputFormat::Jpg),
            "vacation-resized.jpg"
        );
    }

    #[test]
    fn update_extension_preserves_custom_stem() {
        let input = Path::new("/tmp/photo.png");
        assert_eq!(
            update_filename_extension("my-hero-banner.png", input, OutputFormat::Webp),
            "my-hero-banner.webp"
        );
        assert_eq!(
            update_filename_extension("my-hero-banner.webp", input, OutputFormat::SameAsInput),
            "my-hero-banner.png"
        );
    }

    #[test]
    fn resolve_custom_geometry_validates_inputs() {
        assert_eq!(
            resolve_resize_geometry(ResolutionPreset::Fhd1080p, "", "").unwrap(),
            Some("1920x1080".to_string())
        );
        assert_eq!(
            resolve_resize_geometry(ResolutionPreset::Original, "", "").unwrap(),
            None
        );
        assert_eq!(
            resolve_resize_geometry(ResolutionPreset::Custom, "1200", "800").unwrap(),
            Some("1200x800".to_string())
        );
        assert_eq!(
            resolve_resize_geometry(ResolutionPreset::Custom, "1200", "").unwrap(),
            Some("1200x".to_string())
        );
        assert_eq!(
            resolve_resize_geometry(ResolutionPreset::Custom, "", "600").unwrap(),
            Some("x600".to_string())
        );
        assert!(resolve_resize_geometry(ResolutionPreset::Custom, "", "").is_err());
        assert!(resolve_resize_geometry(ResolutionPreset::Custom, "0", "600").is_err());
        assert!(resolve_resize_geometry(ResolutionPreset::Custom, "abc", "600").is_err());
    }

    #[test]
    fn output_dir_tracker_keeps_edited_dir_for_same_input_dir() {
        let mut tracker = OutputDirTracker::default();
        let dir_a = Path::new("/home/user/pics");
        let dir_b = Path::new("/home/user/downloads");

        // First file sets output dir to dir_a.
        assert_eq!(
            tracker.next_output_dir(dir_a, ""),
            Some("/home/user/pics".to_string())
        );

        // User edits output dir to /home/user/pics/out, then picks another file in dir_a.
        assert_eq!(
            tracker.next_output_dir(dir_a, "/home/user/pics/out"),
            None
        );

        // User picks a file in dir_b -> output dir updates to dir_b.
        assert_eq!(
            tracker.next_output_dir(dir_b, "/home/user/pics/out"),
            Some("/home/user/downloads".to_string())
        );
    }

    #[test]
    fn imagemagick_converts_and_resizes_real_image() {
        let Some(bin) = find_imagemagick_binary() else {
            panic!("ImageMagick must be installed to run this test");
        };

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("convy-test-{stamp}"));
        std::fs::create_dir_all(&dir).unwrap();

        let input = dir.join("sample.png");
        let output = dir.join("sample-resized.jpg");

        // Create a 400x200 solid PNG with ImageMagick.
        let status = Command::new(bin)
            .args(["-size", "400x200", "xc:navy"])
            .arg(&input)
            .status()
            .unwrap();
        assert!(status.success(), "failed to create sample input image");

        // Fit within 100x100 -> should become 100x50 preserving 2:1 aspect ratio.
        convert_image(&input, &output, Some("100x100")).unwrap();
        assert!(output.exists());

        let identify = Command::new(bin)
            .args(["identify", "-format", "%wx%h"])
            .arg(&output)
            .output()
            .unwrap();
        assert!(identify.status.success());
        let dims = String::from_utf8_lossy(&identify.stdout);
        assert_eq!(dims.trim(), "100x50");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
