mod converter;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use converter::{
    OutputDirTracker, OutputFormat, ResolutionPreset, convert_image, default_output_filename,
    find_imagemagick_binary, is_supported_image, resolve_resize_geometry,
    update_filename_extension,
};
use gpui::{
    App, Bounds, Context, ElementId, Entity, ExternalPaths, MouseButton, PathBuilder,
    PathPromptOptions, SharedString, TitlebarOptions, Window, WindowBounds, WindowControlArea,
    WindowDecorations, WindowOptions, canvas, deferred, div, point, prelude::*, px, rgb, rgba,
    size, svg,
};
use gpui_ce_elements::editable_text::{
    EditableTextState, StringStorage,
    actions::{DEFAULT_INPUT_CONTEXT, default_bindings},
    text_input,
};

// Color palette (dark slate theme)
const BG_APP: u32 = 0x111318;
const BG_CARD: u32 = 0x181b22;
const BG_ELEVATED: u32 = 0x1f242e;
const BG_INPUT: u32 = 0x14171d;
const BG_HOVER: u32 = 0x262c38;
const BORDER_SUBTLE: u32 = 0x2a303d;
const BORDER_ACCENT: u32 = 0x3b82f6;
const TEXT_PRIMARY: u32 = 0xf1f5f9;
const TEXT_SECONDARY: u32 = 0x94a3b8;
const TEXT_MUTED: u32 = 0x64748b;
const ACCENT: u32 = 0x3b82f6;
const ACCENT_HOVER: u32 = 0x2563eb;
const SUCCESS: u32 = 0x22c55e;
const DANGER: u32 = 0xef4444;
const DANGER_DARK: u32 = 0xb91c1c;
const WARNING: u32 = 0xf59e0b;

const TRASH_CAN_SVG: &[u8] = include_bytes!("../media/trash-can.svg");
const APP_ICON_PNG: &[u8] = include_bytes!("../media/icon.png");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpenDropdown {
    Resolution,
    Format,
}

#[derive(Clone, Debug)]
enum ItemStatus {
    Ready,
    Converting,
    Done,
    Error(String),
}

struct QueueItem {
    id: usize,
    input_path: PathBuf,
    output_name_input: Entity<EditableTextState>,
    status: ItemStatus,
}

struct ConvyApp {
    items: Vec<QueueItem>,
    next_item_id: usize,
    resolution: ResolutionPreset,
    format: OutputFormat,
    open_dropdown: Option<OpenDropdown>,
    custom_width_input: Entity<EditableTextState>,
    custom_height_input: Entity<EditableTextState>,
    output_dir_input: Entity<EditableTextState>,
    output_dir_tracker: OutputDirTracker,
    is_converting: bool,
    status_message: Option<(String, bool)>, // (message, is_error)
    magick_binary: Option<&'static str>,
}

impl ConvyApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let custom_width_input = cx.new(|cx| EditableTextState::new(StringStorage::from("1920"), cx));
        let custom_height_input =
            cx.new(|cx| EditableTextState::new(StringStorage::from("1080"), cx));
        let output_dir_input = cx.new(|cx| EditableTextState::new(StringStorage::from(""), cx));
        let magick_binary = find_imagemagick_binary();

        let status_message = if magick_binary.is_none() {
            Some((
                "imagemagick not found in path. install `imagemagick` to convert images."
                    .to_string(),
                true,
            ))
        } else {
            None
        };

        Self {
            items: Vec::new(),
            next_item_id: 1,
            resolution: ResolutionPreset::Fhd1080p,
            format: OutputFormat::SameAsInput,
            open_dropdown: None,
            custom_width_input,
            custom_height_input,
            output_dir_input,
            output_dir_tracker: OutputDirTracker::default(),
            is_converting: false,
            status_message,
            magick_binary,
        }
    }

    fn add_paths(&mut self, raw_paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let mut image_paths = Vec::new();
        for path in raw_paths {
            if path.is_dir() {
                if let Ok(entries) = std::fs::read_dir(&path) {
                    let mut dir_files: Vec<PathBuf> = entries
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| p.is_file() && is_supported_image(p))
                        .collect();
                    dir_files.sort();
                    image_paths.extend(dir_files);
                }
            } else if path.is_file() && is_supported_image(&path) {
                image_paths.push(path);
            }
        }

        if image_paths.is_empty() {
            self.status_message = Some((
                "no supported image files found in selection.".to_string(),
                true,
            ));
            cx.notify();
            return;
        }

        // Update output directory using the first added file's parent directory,
        // keeping manual edits when the next file comes from the same directory.
        if let Some(first_parent) = image_paths[0].parent() {
            let current_dir = self.output_dir_input.read(cx).as_str().to_string();
            if let Some(new_dir) = self
                .output_dir_tracker
                .next_output_dir(first_parent, &current_dir)
            {
                self.output_dir_input
                    .update(cx, |state, cx| state.emplace(&new_dir, cx));
            }
        }

        let mut added_count = 0usize;
        for path in image_paths {
            if self.items.iter().any(|item| item.input_path == path) {
                continue;
            }
            let default_name = default_output_filename(&path, self.format);
            let output_name_input =
                cx.new(|cx| EditableTextState::new(StringStorage::from(default_name), cx));
            let id = self.next_item_id;
            self.next_item_id += 1;
            self.items.push(QueueItem {
                id,
                input_path: path,
                output_name_input,
                status: ItemStatus::Ready,
            });
            added_count += 1;
        }

        if added_count > 0 {
            self.status_message = Some((
                format!(
                    "added {} image{} to queue.",
                    added_count,
                    if added_count == 1 { "" } else { "s" }
                ),
                false,
            ));
        }
        cx.notify();
    }

    fn open_file_picker(&mut self, cx: &mut Context<Self>) {
        self.open_dropdown = None;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("select images to convert".into()),
        });

        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update(cx, |this, cx| {
                    this.add_paths(paths, cx);
                });
            }
        })
        .detach();
    }

    fn open_output_dir_picker(&mut self, cx: &mut Context<Self>) {
        self.open_dropdown = None;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("select output directory".into()),
        });

        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(dir) = paths.into_iter().next() {
                    let dir_str = dir.to_string_lossy().into_owned();
                    let _ = this.update(cx, |this, cx| {
                        this.output_dir_input
                            .update(cx, |state, cx| state.emplace(&dir_str, cx));
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn set_resolution(&mut self, preset: ResolutionPreset, cx: &mut Context<Self>) {
        self.resolution = preset;
        self.open_dropdown = None;
        cx.notify();
    }

    fn set_format(&mut self, format: OutputFormat, cx: &mut Context<Self>) {
        self.format = format;
        self.open_dropdown = None;

        for item in &self.items {
            let current = item.output_name_input.read(cx).as_str().to_string();
            let updated = update_filename_extension(&current, &item.input_path, format);
            item.output_name_input
                .update(cx, |state, cx| state.emplace(&updated, cx));
        }
        cx.notify();
    }

    fn remove_item(&mut self, id: usize, cx: &mut Context<Self>) {
        if self.is_converting {
            return;
        }
        self.items.retain(|item| item.id != id);
        cx.notify();
    }

    fn clear_items(&mut self, cx: &mut Context<Self>) {
        if self.is_converting {
            return;
        }
        self.items.clear();
        self.status_message = None;
        cx.notify();
    }

    fn open_output_folder(&mut self, cx: &mut Context<Self>) {
        let dir = self.output_dir_input.read(cx).as_str().trim().to_string();
        if dir.is_empty() {
            return;
        }
        let path = Path::new(&dir);
        if path.exists() {
            cx.open_with_system(path);
        } else {
            self.status_message = Some((format!("directory does not exist yet: {dir}"), true));
            cx.notify();
        }
    }

    fn start_conversion(&mut self, cx: &mut Context<Self>) {
        if self.is_converting || self.items.is_empty() {
            return;
        }
        self.open_dropdown = None;

        let custom_w = self.custom_width_input.read(cx).as_str().to_string();
        let custom_h = self.custom_height_input.read(cx).as_str().to_string();
        let resize_geometry = match resolve_resize_geometry(self.resolution, &custom_w, &custom_h) {
            Ok(geom) => geom,
            Err(err) => {
                self.status_message = Some((err, true));
                cx.notify();
                return;
            }
        };

        let output_dir_str = self.output_dir_input.read(cx).as_str().trim().to_string();
        if output_dir_str.is_empty() {
            self.status_message = Some(("output directory cannot be empty.".to_string(), true));
            cx.notify();
            return;
        }
        let output_dir = PathBuf::from(&output_dir_str);

        let mut jobs: Vec<(usize, PathBuf, PathBuf)> = Vec::with_capacity(self.items.len());
        for item in &mut self.items {
            let name = item.output_name_input.read(cx).as_str().trim().to_string();
            if name.is_empty() {
                self.status_message = Some((
                    format!(
                        "output filename is empty for {}.",
                        item.input_path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                    ),
                    true,
                ));
                cx.notify();
                return;
            }
            item.status = ItemStatus::Ready;
            jobs.push((item.id, item.input_path.clone(), output_dir.join(name)));
        }

        self.is_converting = true;
        self.status_message = Some((format!("converting {} image(s)...", jobs.len()), false));
        cx.notify();

        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let total = jobs.len();
            let mut succeeded = 0usize;
            let mut failed = 0usize;

            for (item_id, input_path, output_path) in jobs {
                let _ = this.update(cx, |this, cx| {
                    if let Some(item) = this.items.iter_mut().find(|i| i.id == item_id) {
                        item.status = ItemStatus::Converting;
                        cx.notify();
                    }
                });

                let geom = resize_geometry.clone();
                let res = executor
                    .spawn(async move { convert_image(&input_path, &output_path, geom.as_deref()) })
                    .await;

                let _ = this.update(cx, |this, cx| {
                    if let Some(item) = this.items.iter_mut().find(|i| i.id == item_id) {
                        match res {
                            Ok(_) => {
                                succeeded += 1;
                                item.status = ItemStatus::Done;
                            }
                            Err(err) => {
                                failed += 1;
                                item.status = ItemStatus::Error(err);
                            }
                        }
                    }
                    cx.notify();
                });
            }

            let _ = this.update(cx, |this, cx| {
                this.is_converting = false;
                if failed == 0 {
                    this.status_message = Some((
                        format!(
                            "converted {} of {} image{}.",
                            succeeded,
                            total,
                            if total == 1 { "" } else { "s" }
                        ),
                        false,
                    ));
                } else {
                    this.status_message = Some((
                        format!("finished with errors: {succeeded} succeeded, {failed} failed."),
                        true,
                    ));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_folder_icon(color: u32) -> impl IntoElement {
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let x = bounds.origin.x;
                let y = bounds.origin.y;
                let w = bounds.size.width;
                let h = bounds.size.height;

                let mut builder = PathBuilder::stroke(px(1.4));
                builder.move_to(point(x + w * 0.12, y + h * 0.22));
                builder.line_to(point(x + w * 0.42, y + h * 0.22));
                builder.line_to(point(x + w * 0.52, y + h * 0.34));
                builder.line_to(point(x + w * 0.88, y + h * 0.34));
                builder.line_to(point(x + w * 0.88, y + h * 0.80));
                builder.line_to(point(x + w * 0.12, y + h * 0.80));
                builder.close();

                if let Ok(path) = builder.build() {
                    window.paint_path(path, rgb(color));
                }
            },
        )
        .w(px(16.0))
        .h(px(16.0))
    }

    fn render_dropdown_button(
        &self,
        id: &'static str,
        label: &'static str,
        value: &'static str,
        which: OpenDropdown,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_open = self.open_dropdown == Some(which);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .flex_1()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(label),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .child(
                        div()
                            .id(id)
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .bg(rgb(BG_INPUT))
                            .border_1()
                            .border_color(if is_open {
                                rgb(BORDER_ACCENT)
                            } else {
                                rgb(BORDER_SUBTLE)
                            })
                            .hover(|s| s.bg(rgb(BG_HOVER)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_sm()
                            .text_color(rgb(TEXT_PRIMARY))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.open_dropdown = if this.open_dropdown == Some(which) {
                                    None
                                } else {
                                    Some(which)
                                };
                                cx.notify();
                            }))
                            .child(value)
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_MUTED))
                                    .child(if is_open { "^" } else { "v" }),
                            ),
                    )
                    .when(is_open, |el| {
                        let menu = match which {
                            OpenDropdown::Resolution => {
                                self.render_resolution_menu(cx).into_any_element()
                            }
                            OpenDropdown::Format => self.render_format_menu(cx).into_any_element(),
                        };
                        el.child(deferred(
                            div()
                                .id(ElementId::Name(SharedString::from(format!("{id}-menu"))))
                                .absolute()
                                .top(px(40.0))
                                .left_0()
                                .right_0()
                                .bg(rgb(BG_ELEVATED))
                                .border_1()
                                .border_color(rgb(BORDER_SUBTLE))
                                .rounded_md()
                                .py_1()
                                .shadow_lg()
                                .occlude()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_mouse_up(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(|_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(menu),
                        ))
                    }),
            )
    }

    fn render_resolution_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .children(ResolutionPreset::ALL.iter().copied().map(|preset| {
                let selected = self.resolution == preset;
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "res-{}",
                        preset.label()
                    ))))
                    .px_3()
                    .py(px(6.0))
                    .text_sm()
                    .cursor_pointer()
                    .text_color(if selected {
                        rgb(TEXT_PRIMARY)
                    } else {
                        rgb(TEXT_SECONDARY)
                    })
                    .bg(if selected {
                        rgba(0x3b82f628)
                    } else {
                        rgba(0x00000000)
                    })
                    .hover(|s| s.bg(rgb(BG_HOVER)).text_color(rgb(TEXT_PRIMARY)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.set_resolution(preset, cx);
                    }))
                    .child(preset.label())
            }))
    }

    fn render_format_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .children(OutputFormat::ALL.iter().copied().map(|format| {
                let selected = self.format == format;
                div()
                    .id(ElementId::Name(SharedString::from(format!(
                        "fmt-{}",
                        format.label()
                    ))))
                    .px_3()
                    .py(px(6.0))
                    .text_sm()
                    .cursor_pointer()
                    .text_color(if selected {
                        rgb(TEXT_PRIMARY)
                    } else {
                        rgb(TEXT_SECONDARY)
                    })
                    .bg(if selected {
                        rgba(0x3b82f628)
                    } else {
                        rgba(0x00000000)
                    })
                    .hover(|s| s.bg(rgb(BG_HOVER)).text_color(rgb(TEXT_PRIMARY)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.set_format(format, cx);
                    }))
                    .child(format.label())
            }))
    }

    fn render_styled_input(
        id: ElementId,
        state: &Entity<EditableTextState>,
        placeholder: &'static str,
    ) -> impl IntoElement {
        text_input(id)
            .state(state.downgrade())
            .caret_blink_interval_500ms()
            .placeholder(placeholder)
            .placeholder_color(rgb(TEXT_MUTED))
            .bg(rgb(BG_INPUT))
            .border_1()
            .border_color(rgb(BORDER_SUBTLE))
            .rounded_md()
            .px_3()
            .py(px(7.0))
            .text_sm()
            .text_color(rgb(TEXT_PRIMARY))
            .w_full()
            .min_h_auto()
            .max_h_auto()
            .whitespace_nowrap()
            .overflow_x_scroll()
    }
}

impl Render for ConvyApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let item_count = self.items.len();
        let can_convert = !self.is_converting && item_count > 0 && self.magick_binary.is_some();
        let convert_label = if self.is_converting {
            "converting...".to_string()
        } else if item_count <= 1 {
            "convert image".to_string()
        } else {
            format!("convert {item_count} images")
        };

        div()
            .id("convy-root")
            .size_full()
            .bg(rgb(BG_APP))
            .text_color(rgb(TEXT_PRIMARY))
            .flex()
            .flex_col()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _window, cx| {
                this.add_paths(paths.paths().to_vec(), cx);
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                if this.open_dropdown.is_some() {
                    this.open_dropdown = None;
                    cx.notify();
                }
            }))
            // Invisible top drag bar with minimize (_) and close (X) controls
            .child(
                div()
                    .w_full()
                    .h(px(32.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .id("window-drag-bar")
                            .flex_1()
                            .h_full()
                            .window_control_area(WindowControlArea::Drag)
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.start_window_move();
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .pr_2()
                            .gap_1()
                            .child(
                                div()
                                    .id("window-minimize")
                                    .w(px(28.0))
                                    .h(px(24.0))
                                    .rounded_sm()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .text_color(rgb(TEXT_SECONDARY))
                                    .hover(|s| s.bg(rgb(BG_HOVER)).text_color(rgb(TEXT_PRIMARY)))
                                    .cursor_pointer()
                                    .on_click(|_, window, cx| {
                                        cx.stop_propagation();
                                        window.minimize_window();
                                    })
                                    .child("_"),
                            )
                            .child(
                                div()
                                    .id("window-close")
                                    .w(px(28.0))
                                    .h(px(24.0))
                                    .rounded_sm()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .text_color(rgb(TEXT_SECONDARY))
                                    .hover(|s| s.bg(rgb(DANGER)).text_color(rgb(TEXT_PRIMARY)))
                                    .cursor_pointer()
                                    .on_click(|_, window, cx| {
                                        cx.stop_propagation();
                                        window.remove_window();
                                        cx.quit();
                                    })
                                    .child("x"),
                            ),
                    ),
            )
            // Main content container
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .px_5()
                    .pb_5()
                    .gap_4()
                    // Header
                    .child(
                        div()
                            .text_xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("convy"),
                    )
            // Drop zone & file picker
            .child(
                div()
                    .id("drop-zone")
                    .w_full()
                    .px_4()
                    .py_5()
                    .rounded_lg()
                    .bg(rgb(BG_CARD))
                    .border_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .hover(|s| s.border_color(rgb(BORDER_ACCENT)).bg(rgb(BG_ELEVATED)))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_file_picker(cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .child("drop images here or click to browse"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_MUTED))
                                    .child("png, jpg, webp, avif, gif, bmp, tiff, heic, svg (multiple files supported)"),
                            ),
                    )
                    .child(
                        div()
                            .px_3()
                            .py(px(7.0))
                            .rounded_md()
                            .bg(rgb(BG_ELEVATED))
                            .border_1()
                            .border_color(rgb(BORDER_SUBTLE))
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(TEXT_PRIMARY))
                            .child("choose images..."),
                    ),
            )
            // Settings card
            .child(
                div()
                    .w_full()
                    .p_4()
                    .rounded_lg()
                    .bg(rgb(BG_CARD))
                    .border_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .flex()
                    .flex_col()
                    .gap_3()
                    // Resolution + Format dropdowns row
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .w_full()
                            .child(self.render_dropdown_button(
                                "resolution-dropdown",
                                "resolution (fits within box, preserves aspect ratio)",
                                self.resolution.label(),
                                OpenDropdown::Resolution,
                                cx,
                            ))
                            .child(self.render_dropdown_button(
                                "format-dropdown",
                                "output format",
                                self.format.label(),
                                OpenDropdown::Format,
                                cx,
                            )),
                    )
                    // Custom resolution inputs (revealed when Custom is selected)
                    .when(self.resolution == ResolutionPreset::Custom, |el| {
                        el.child(
                            div()
                                .flex()
                                .gap_3()
                                .w_full()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .flex_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(TEXT_SECONDARY))
                                                .child("width (px, optional if height set)"),
                                        )
                                        .child(Self::render_styled_input(
                                            ElementId::from("custom-width"),
                                            &self.custom_width_input,
                                            "e.g. 1920",
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .flex_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(rgb(TEXT_SECONDARY))
                                                .child("height (px, optional if width set)"),
                                        )
                                        .child(Self::render_styled_input(
                                            ElementId::from("custom-height"),
                                            &self.custom_height_input,
                                            "e.g. 1080",
                                        )),
                                ),
                        )
                    })
                    // Output directory row
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .w_full()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_SECONDARY))
                                    .child("output directory"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .items_center()
                                    .w_full()
                                    .child(div().flex_1().child(Self::render_styled_input(
                                        ElementId::from("output-dir"),
                                        &self.output_dir_input,
                                        "defaults to the source image's directory",
                                    )))
                                    .child(
                                        div()
                                            .id("browse-output-dir")
                                            .px_3()
                                            .py(px(7.0))
                                            .rounded_md()
                                            .bg(rgb(BG_ELEVATED))
                                            .border_1()
                                            .border_color(rgb(BORDER_SUBTLE))
                                            .hover(|s| s.bg(rgb(BG_HOVER)))
                                            .cursor_pointer()
                                            .text_sm()
                                            .text_color(rgb(TEXT_PRIMARY))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.open_output_dir_picker(cx);
                                            }))
                                            .child("browse"),
                                    ),
                            ),
                    ),
            )
            // Queue section
            .child(
                div()
                    .flex_1()
                    .min_h(px(120.0))
                    .w_full()
                    .p_4()
                    .rounded_lg()
                    .bg(rgb(BG_CARD))
                    .border_1()
                    .border_color(rgb(BORDER_SUBTLE))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(TEXT_PRIMARY))
                                    .child(format!(
                                        "queue ({item_count} {})",
                                        if item_count == 1 { "file" } else { "files" }
                                    )),
                            )
                            .when(item_count > 0 && !self.is_converting, |el| {
                                el.child(
                                    div()
                                        .id("clear-queue")
                                        .px_2()
                                        .py_1()
                                        .rounded_sm()
                                        .text_xs()
                                        .text_color(rgb(TEXT_SECONDARY))
                                        .hover(|s| s.bg(rgb(BG_HOVER)).text_color(rgb(TEXT_PRIMARY)))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.clear_items(cx);
                                        }))
                                        .child("clear all"),
                                )
                            }),
                    )
                    .child(if self.items.is_empty() {
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .text_color(rgb(TEXT_MUTED))
                            .child("no images queued yet.")
                            .into_any_element()
                    } else {
                        div()
                            .id("queue-list")
                            .flex_1()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(self.items.iter().map(|item| {
                                let item_id = item.id;
                                let src_name = item
                                    .input_path
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned();
                                let src_dir = item
                                    .input_path
                                    .parent()
                                    .map(|p| p.to_string_lossy().into_owned())
                                    .unwrap_or_default();

                                let status_badge = match &item.status {
                                    ItemStatus::Ready => None,
                                    ItemStatus::Converting => {
                                        Some(("converting...".to_string(), rgb(WARNING)))
                                    }
                                    ItemStatus::Done => Some(("done".to_string(), rgb(SUCCESS))),
                                    ItemStatus::Error(err) => {
                                        Some((format!("error: {err}"), rgb(DANGER)))
                                    }
                                };

                                div()
                                    .relative()
                                    .p_3()
                                    .rounded_md()
                                    .bg(rgb(BG_ELEVATED))
                                    .border_1()
                                    .border_color(rgb(BORDER_SUBTLE))
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .when(!self.is_converting, |el| {
                                        el.child(
                                            div()
                                                .id(ElementId::Name(SharedString::from(format!(
                                                    "remove-{item_id}"
                                                ))))
                                                .absolute()
                                                .top(px(6.0))
                                                .right(px(6.0))
                                                .w(px(22.0))
                                                .h(px(22.0))
                                                .rounded_sm()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .hover(|s| s.bg(rgba(0xb91c1c28)))
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.remove_item(item_id, cx);
                                                }))
                                                .child(
                                                    svg()
                                                        .data(TRASH_CAN_SVG)
                                                        .w(px(13.0))
                                                        .h(px(13.0))
                                                        .text_color(rgb(DANGER_DARK)),
                                                ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .pr(px(22.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_weight(gpui::FontWeight::MEDIUM)
                                                            .text_color(rgb(TEXT_PRIMARY))
                                                            .truncate()
                                                            .child(src_name),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(rgb(TEXT_MUTED))
                                                            .truncate()
                                                            .child(src_dir),
                                                    ),
                                            )
                                            .when_some(
                                                status_badge,
                                                |el, (badge_text, badge_color)| {
                                                    el.child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(badge_color)
                                                            .max_w(px(220.0))
                                                            .truncate()
                                                            .child(badge_text),
                                                    )
                                                },
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(TEXT_SECONDARY))
                                                    .child("output name:"),
                                            )
                                            .child(div().flex_1().child(
                                                Self::render_styled_input(
                                                    ElementId::Name(SharedString::from(format!(
                                                        "out-name-{item_id}"
                                                    ))),
                                                    &item.output_name_input,
                                                    "output filename",
                                                ),
                                            ))
                                            .child(
                                                div()
                                                    .id(ElementId::Name(SharedString::from(
                                                        format!("open-dir-{item_id}"),
                                                    )))
                                                    .w(px(34.0))
                                                    .h(px(34.0))
                                                    .rounded_md()
                                                    .bg(rgb(BG_INPUT))
                                                    .border_1()
                                                    .border_color(rgb(BORDER_SUBTLE))
                                                    .hover(|s| {
                                                        s.bg(rgb(BG_HOVER))
                                                            .border_color(rgb(BORDER_ACCENT))
                                                    })
                                                    .cursor_pointer()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.open_output_folder(cx);
                                                    }))
                                                    .child(Self::render_folder_icon(
                                                        TEXT_SECONDARY,
                                                    )),
                                            ),
                                    )
                            }))
                            .into_any_element()
                    }),
            )
            // Footer / Action bar
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .truncate()
                            .text_color(match &self.status_message {
                                Some((_, true)) => rgb(DANGER),
                                Some((_, false)) => rgb(TEXT_SECONDARY),
                                None => rgb(TEXT_MUTED),
                            })
                            .child(
                                self.status_message
                                    .as_ref()
                                    .map(|(msg, _)| msg.clone())
                                    .unwrap_or_else(|| "ready.".to_string()),
                            ),
                    )
                    .child(
                        div()
                            .id("convert-button")
                            .px_4()
                            .py_2()
                            .rounded_md()
                            .text_sm()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .bg(if can_convert {
                                rgb(ACCENT)
                            } else {
                                rgb(BG_ELEVATED)
                            })
                            .text_color(if can_convert {
                                rgb(TEXT_PRIMARY)
                            } else {
                                rgb(TEXT_MUTED)
                            })
                            .when(can_convert, |el| {
                                el.hover(|s| s.bg(rgb(ACCENT_HOVER)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start_conversion(cx);
                                    }))
                            })
                            .child(convert_label),
                    ),
                ),
            )
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        cx.bind_keys(default_bindings().as_keybindings(Some(DEFAULT_INPUT_CONTEXT)));

        let icon = image::load_from_memory_with_format(APP_ICON_PNG, image::ImageFormat::Png)
            .ok()
            .map(|img| Arc::new(img.into_rgba8()));

        let bounds = Bounds::centered(None, size(px(760.0), px(700.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some("convy".to_string()),
            icon,
            titlebar: Some(TitlebarOptions {
                title: Some("convy - image converter".into()),
                appears_transparent: true,
                ..Default::default()
            }),
            ..Default::default()
        };

        cx.open_window(options, |_window, cx| cx.new(ConvyApp::new))
            .expect("failed to open convy window");
        cx.activate(true);
    });
}
