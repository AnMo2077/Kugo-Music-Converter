#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod convert;
mod decrypt;
mod meta;
mod qmckey;
mod ui;
use ui::*;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::{
    Background, ExternalPaths, WindowAppearance, linear_color_stop, linear_gradient,
};
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _, Theme, ThemeMode, TitleBar,
    h_flex, v_flex,

    checkbox::Checkbox,
    input::{Input, InputEvent, InputState},
    label::Label,

};
use gpui_kit::*;
use gpui_kit::prelude::FluentBuilder as _;

use convert::{OutputFormat, RunOptions};
use gpui_kit::base::animation::cubic_bezier;
use gpui_kit::base::motion::{Transition, transition as motion_transition};
use meta::{BatchEvent, ItemState, TrackMeta};

const APP_TITLE: &str = "Kugo 音乐转换工坊";
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Argus-style fluid motion clock: animation frames are capped at 180 fps.
const TARGET_FPS: u64 = 180;
const FRAME_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / TARGET_FPS);
const RAIL_ITEM_H: f32 = 40.0;
const RAIL_ITEM_GAP: f32 = 4.0;
const RAIL_ITEM_PAD: f32 = 0.0;
const RAIL_SETTINGS_LABEL_H: f32 = 30.0;
const RAIL_QUEUE_ITEMS: usize = 5;
/// 右上角深浅色按钮的圆形揭示动画：先扩散，再淡出（时长参考 BiliDownloader）。
const THEME_REVEAL_EXPAND_MS: u64 = 380;
const THEME_REVEAL_FADE_MS: u64 = 180;

// ---------------------------------------------------------------------------
// WinUI/Fluent tokens: neutral Mica-like surfaces + user-selectable accent.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum AccentChoice {
    System,
    Teal,
    Green,
    Gold,
    Orange,
    Red,
    Pink,
    Purple,
    Violet,
    Indigo,
    Gray,
}

impl AccentChoice {
    const ALL: [Self; 11] = [
        Self::System,
        Self::Teal,
        Self::Green,
        Self::Gold,
        Self::Orange,
        Self::Red,
        Self::Pink,
        Self::Purple,
        Self::Violet,
        Self::Indigo,
        Self::Gray,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::System => "跟随 Windows",
            Self::Teal => "青碧",
            Self::Green => "翡翠绿",
            Self::Gold => "琥珀金",
            Self::Orange => "暖橙",
            Self::Red => "朱红",
            Self::Pink => "樱粉",
            Self::Purple => "紫罗兰",
            Self::Violet => "鸢尾紫",
            Self::Indigo => "靛蓝",
            Self::Gray => "石墨灰",
        }
    }

    /// (accent, on-accent) for the current light/dark appearance.
    fn colors(self, dark: bool) -> (Rgba, Rgba) {
        let (light, dark_color) = match self {
            Self::System => (0x005FB8, 0x60CDFF),
            Self::Teal => (0x00867D, 0x4ECDC4),
            Self::Green => (0x0F7B0F, 0x00CC6A),
            Self::Gold => (0x9D5D00, 0xFFD166),
            Self::Orange => (0xCA5010, 0xFFA94D),
            Self::Red => (0xC42B1C, 0xFF8A7A),
            Self::Pink => (0xD6336C, 0xFF8CA8),
            Self::Purple => (0x8E4EC6, 0xC18CFF),
            Self::Violet => (0xC239B3, 0xF78CD7),
            Self::Indigo => (0x5B5BD6, 0xA99BFF),
            Self::Gray => (0x5B6472, 0xA7B4C8),
        };
        let accent = rgb(if dark { dark_color } else { light });
        (accent, on_accent(accent))
    }

    fn swatch(self, dark: bool) -> Rgba {
        self.colors(dark).0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum ThemePreference {
    Light,
    Dark,
    System,
}

impl ThemePreference {
    const ALL: [Self; 3] = [Self::Light, Self::Dark, Self::System];

    fn label(self) -> &'static str {
        match self {
            Self::Light => "浅色",
            Self::Dark => "深色",
            Self::System => "跟随系统",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Light => 0,
            Self::Dark => 1,
            Self::System => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum BackdropStyle {
    Solid,
    Acrylic,
}

impl BackdropStyle {
    fn label(self) -> &'static str {
        match self {
            Self::Solid => "纯色（不透明）",
            Self::Acrylic => "亚克力（半透明）",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Solid => 0,
            Self::Acrylic => 1,
        }
    }

    fn background(self, dark: bool, fallback: Rgba) -> Background {
        match self {
            Self::Solid => fallback.into(),
            Self::Acrylic => {
                let (from, to) = if dark {
                    (rgb(0x171a1e), rgb(0x252b33))
                } else {
                    (rgb(0xf7f8fa), rgb(0xe7eef7))
                };
                linear_gradient(
                    155.0,
                    linear_color_stop(Hsla::from(from), 0.0),
                    linear_color_stop(Hsla::from(to), 1.0),
                )
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum FontChoice {
    System,
    SegoeUi,
    MicrosoftYaHeiUi,
}

impl FontChoice {
    const ALL: [Self; 3] = [Self::System, Self::SegoeUi, Self::MicrosoftYaHeiUi];

    fn label(self) -> &'static str {
        match self {
            Self::System => "默认（系统字体）",
            Self::SegoeUi => "Segoe UI",
            Self::MicrosoftYaHeiUi => "Microsoft YaHei UI",
        }
    }

    fn family(self) -> &'static str {
        match self {
            Self::System => ".SystemUIFont",
            Self::SegoeUi => "Segoe UI",
            Self::MicrosoftYaHeiUi => "Microsoft YaHei UI",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::System => 0,
            Self::SegoeUi => 1,
            Self::MicrosoftYaHeiUi => 2,
        }
    }
}

fn on_accent(color: Rgba) -> Rgba {
    let linear = |c: f32| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    let luminance = 0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b);
    rgb(if luminance > 0.42 { 0x061B16 } else { 0xFFFFFF })
}

#[derive(Clone, Copy)]
struct Palette {
    dark: bool,
    bg: Rgba,
    card: Rgba,
    card_alt: Rgba,
    input: Rgba,
    stroke: Rgba,
    ink: Rgba,
    muted: Rgba,
    faint: Rgba,
    hover: Rgba,
    hover_strong: Rgba,
    press: Rgba,
    control_checked: Rgba,
    control_face: Rgba,
    control_hover: Rgba,
    control_edge: Rgba,
    green: Rgba,
    amber: Rgba,
    danger: Rgba,
    violet: Rgba,
    pink: Rgba,
    transparent: Rgba,
    menu_bg: Rgba,
    accent: Rgba,
    on_accent: Rgba,
    cyan: Rgba,
    selected: Rgba,
}

impl Palette {
    fn for_mode(dark: bool) -> Self {
        let mode = |night, day| if dark { night } else { day };
        let (accent, on_accent) = AccentChoice::System.colors(dark);
        let card = mode(rgb(0x23252B), rgb(0xFFFFFF));
        Self {
            dark,
            bg: mode(rgb(0x191A1E), rgb(0xF3F3F3)),
            card,
            card_alt: mode(rgb(0x2A2D34), rgb(0xF7F8FA)),
            input: mode(rgb(0x1D1F24), rgb(0xFFFFFF)),
            stroke: mode(rgba(0xFFFFFF12), rgba(0x00000014)),
            ink: mode(rgb(0xF1F2F6), rgb(0x1B1C22)),
            muted: mode(rgb(0xA9ADBB), rgb(0x5B5F6D)),
            faint: mode(rgb(0x727689), rgb(0x8E92A0)),
            hover: mode(rgba(0xFFFFFF0B), rgba(0x0000000A)),
            hover_strong: mode(rgba(0xFFFFFF14), rgba(0x0000000F)),
            press: mode(rgba(0xFFFFFF08), rgba(0x00000012)),
            control_checked: mode(rgba(0xFFFFFF1F), rgb(0xFFFFFF)),
            control_face: mode(rgba(0xFFFFFF0F), rgba(0xFFFFFFB8)),
            control_hover: mode(rgba(0xFFFFFF16), rgba(0xFAFAFA8C)),
            control_edge: mode(rgba(0xFFFFFF0E), rgba(0x00000012)),
            green: mode(rgb(0x4FD18B), rgb(0x1F9D55)),
            amber: mode(rgb(0xF4B446), rgb(0xC27A00)),
            danger: mode(rgb(0xFF6A5C), rgb(0xC42B1C)),
            violet: mode(rgb(0x9B8CFF), rgb(0x6A52EC)),
            pink: mode(rgb(0xFF7AA8), rgb(0xD6336C)),
            transparent: rgba(0),
            // Menus stay opaque even above acrylic cards.
            menu_bg: card,
            accent,
            on_accent,
            cyan: accent,
            selected: accent.opacity(if dark { 0.18 } else { 0.14 }),
        }
    }

    fn accent_hover(self, primary: bool) -> Rgba {
        let tint = if self.dark { rgb(0xffffff) } else { rgb(0) };
        let amount = match (self.dark, primary) {
            (true,true) => 0.14, (true,false) => 0.12,
            (false,true) => 0.10, (false,false) => 0.08,
        };
        self.accent.blend(tint.opacity(amount))
    }

    fn with_accent(mut self, dark: bool, accent: AccentChoice) -> Self {
        let (color, on_color) = accent.colors(dark);
        self.accent = color;
        self.on_accent = on_color;
        self.cyan = color;
        self.selected = color.opacity(if dark { 0.18 } else { 0.14 });
        self
    }

    fn with_backdrop(mut self, backdrop: BackdropStyle) -> Self {
        if backdrop == BackdropStyle::Acrylic {
            self.card = self.card.opacity(0.88);
            self.card_alt = self.card_alt.opacity(0.86);
        }
        self
    }
}

/// Keep GPUI Kit's native WinUI-style controls (buttons, switches, checkboxes,
/// Select popup highlight, focus rings, progress) on the same accent as the
/// custom Palette. Theme::change reloads the registered mode, so this runs
/// after every appearance or accent change.
fn apply_component_accent(dark: bool, accent: AccentChoice, font: FontChoice, cx: &mut App) {
    let (accent_rgba, on_rgba) = accent.colors(dark);
    let accent_hsla: Hsla = accent_rgba.into();
    let on_hsla: Hsla = on_rgba.into();
    let palette = Palette::for_mode(dark).with_accent(dark, accent);
    Theme::update(cx, |theme| {
        // Fluent control corners: 4 px for controls, 8 px for large surfaces.
        theme.radius = px(4.0);
        theme.radius_lg = px(8.0);
        theme.font_family = font.family().into();
        // Keep GPUI Kit controls (inputs, switches, buttons, flyouts) on the
        // same neutral WinUI surfaces as the custom app palette.
        theme.colors.background = palette.bg.into();
        theme.colors.foreground = palette.ink.into();
        theme.colors.input = palette.input.into();
        theme.colors.muted = palette.card_alt.into();
        theme.colors.muted_foreground = palette.muted.into();
        theme.colors.border = palette.stroke.into();
        theme.colors.popover = palette.menu_bg.into();
        theme.colors.popover_foreground = palette.ink.into();
        theme.colors.list = palette.card_alt.into();
        theme.colors.list_hover = palette.hover.into();
        theme.colors.secondary = palette.control_face.into();
        theme.colors.secondary_hover = palette.control_hover.into();
        theme.colors.secondary_active = palette.press.into();
        theme.colors.secondary_foreground = palette.ink.into();
        theme.colors.title_bar = palette.bg.into();
        theme.colors.title_bar_border = palette.stroke.into();
        theme.colors.sidebar = palette.card.into();
        theme.colors.accent = accent_hsla;
        theme.colors.accent_foreground = on_hsla;
        theme.colors.button_primary = accent_hsla;
        theme.colors.button_primary_hover = palette.accent_hover(true).into();
        theme.colors.button_primary_active = accent_hsla.opacity(0.90);
        theme.colors.primary = accent_hsla;
        theme.colors.primary_foreground = on_hsla;
        theme.colors.primary_hover = palette.accent_hover(true).into();
        theme.colors.primary_active = accent_hsla.opacity(0.90);
        theme.colors.caret = accent_hsla;
        theme.colors.danger = palette.danger.into();
        theme.colors.button_primary_foreground = on_hsla;
        theme.colors.link = accent_hsla;
        theme.colors.link_hover = accent_hsla.opacity(0.90);
        theme.colors.link_active = accent_hsla.opacity(0.80);
        theme.colors.list_active = palette.selected.into();
        theme.colors.list_active_border = accent_hsla;
        theme.colors.progress_bar = accent_hsla;
        theme.colors.ring = accent_hsla;
        theme.colors.selection = accent_hsla.opacity(0.32);
        theme.colors.slider_bar = accent_hsla;
        theme.colors.slider_thumb = accent_hsla;
        theme.colors.switch = accent_hsla;
        theme.colors.tab_active = accent_hsla;
        theme.colors.tab_active_foreground = on_hsla;
    });
}

// ---------------------------------------------------------------------------
// View model
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct FileEntry {
    path: PathBuf,
    name: String,
    state: ItemState,
    message: String,
    meta: Option<TrackMeta>,
    checked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QueueFilter {
    All,
    Pending,
    Done,
    Skipped,
    Failed,
}

impl QueueFilter {
    const ITEMS: [Self; 5] = [Self::All, Self::Pending, Self::Done, Self::Skipped, Self::Failed];

    fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Pending => "待处理",
            Self::Done => "已完成",
            Self::Skipped => "未匹配",
            Self::Failed => "失败",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::All => IconName::LayoutGrid,
            Self::Pending => IconName::Play,
            Self::Done => IconName::CircleCheck,
            Self::Skipped => IconName::CircleAlert,
            Self::Failed => IconName::CircleX,
        }
    }

    fn index(self) -> usize {
        Self::ITEMS.iter().position(|f| *f == self).unwrap_or(0)
    }

    fn matches(self, state: ItemState) -> bool {
        match self {
            Self::All => true,
            Self::Pending => matches!(state, ItemState::Pending | ItemState::Searching | ItemState::Writing),
            Self::Done => state == ItemState::Done,
            Self::Skipped => state == ItemState::Skipped,
            Self::Failed => state == ItemState::Failed,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SettingsPage {
    Conversion,
    Appearance,
}

impl SettingsPage {
    const ALL: [Self; 2] = [Self::Conversion, Self::Appearance];

    fn label(self) -> &'static str {
        match self {
            Self::Conversion => "转换与补全",
            Self::Appearance => "外观",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Conversion => IconName::SlidersHorizontal,
            Self::Appearance => IconName::Palette,
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Conversion => 0,
            Self::Appearance => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RightPanelMode {
    QueueDetails,
    Conversion,
    Appearance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DropdownKind {
    Theme,
    Format,
    Quality,
    Backdrop,
    Font,
}

fn menu_height(n:usize)->f32 { (8 + 34*n + n.saturating_sub(1)) as f32 }

impl DropdownKind {
    fn label(self) -> &'static str {
        match self { Self::Theme=>"主题模式",Self::Format=>"输出格式",Self::Quality=>"MP3 音质",Self::Backdrop=>"背景质感",Self::Font=>"字体" }
    }
    fn len(self)->usize {
        match self { Self::Theme=>ThemePreference::ALL.len(), Self::Format=>4, Self::Quality=>convert::MP3_QUALITIES.len(), Self::Backdrop=>2, Self::Font=>FontChoice::ALL.len() }
    }
    fn index(self) -> usize {
        match self {
            Self::Theme => 0,
            Self::Format => 1,
            Self::Quality => 2,
            Self::Backdrop => 3,
            Self::Font => 4,
        }
    }
}

/// 深浅色切换的圆形揭示动画状态：扩散到整窗后真正换色，再淡出。
#[derive(Clone, Copy)]
struct ThemeReveal {
    started: Instant,
    origin: Point<Pixels>,
    target_dark: bool,
    target_bg: Rgba,
    switched: bool,
    fade_started: Option<Instant>,
}

fn rail_indicator_top(index: usize) -> f32 {
    if index < RAIL_QUEUE_ITEMS {
        RAIL_ITEM_PAD + index as f32 * (RAIL_ITEM_H + RAIL_ITEM_GAP)
    } else {
        RAIL_ITEM_PAD
            + RAIL_QUEUE_ITEMS as f32 * (RAIL_ITEM_H + RAIL_ITEM_GAP)
            + RAIL_SETTINGS_LABEL_H
            + RAIL_ITEM_GAP
            + (index - RAIL_QUEUE_ITEMS) as f32 * (RAIL_ITEM_H + RAIL_ITEM_GAP)
    }
}

fn rail_items_height() -> f32 {
    RAIL_QUEUE_ITEMS as f32 * RAIL_ITEM_H
        + (RAIL_QUEUE_ITEMS as f32 + 2.0) * RAIL_ITEM_GAP
        + RAIL_SETTINGS_LABEL_H
        + 2.0 * RAIL_ITEM_H
}

enum UiEvent {
    Scanned { id: u64, paths: Vec<PathBuf> },
    PickedFolder(PathBuf),
    PickedFiles(Vec<PathBuf>),
    PickedOutputDir(PathBuf),
    Batch(BatchEvent),
}

struct AppView {
    files: Vec<FileEntry>,
    selected: Option<usize>,
    dark: bool,
    theme_preference: ThemePreference,
    system_dark: bool,
    accent: AccentChoice,
    backdrop: BackdropStyle,
    font_choice: FontChoice,
    include_subfolders: bool,
    complete_metadata: bool,
    write_cover: bool,
    dry_run: bool,
    output_format: OutputFormat,
    mp3_quality: i32,
    output_dir: Option<PathBuf>,
    running: bool,
    scanning: bool,
    stop_requested: bool,
    stop_flag: Arc<AtomicBool>,
    scan_id: u64,
    batch_total: usize,
    batch_done: usize,
    queue_filter: QueueFilter,
    settings_page: Option<SettingsPage>,
    theme_reveal: Option<ThemeReveal>,
    rail_motion: RailMotion,
    rail_wake: Option<Task<()>>,
    rail_focus: [FocusHandle; 7],
    enter: Entrance,
    metric_values: [usize;5],
    metric_epochs: [usize;5],
    view_epoch: usize,
    status: String,
    logs: Vec<String>,
    filter: String,
    path_input: Entity<InputState>,
    filter_input: Entity<InputState>,
    open_dropdown: Option<DropdownKind>,
    dropdown_closed_at: Option<Instant>,
    dropdown_cursor: usize,
    dropdown_epoch: usize,
    dropdown_focus: [FocusHandle; 5],
    _subscriptions: Vec<Subscription>,
    tx: Sender<UiEvent>,
    rx: Receiver<UiEvent>,
}

impl AppView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (tx, rx) = mpsc::channel();
        let path_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("输入或粘贴音乐文件 / 文件夹路径")
        });
        let filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("筛选曲目…"));
        let filter_sub = cx.subscribe_in(
            &filter_input,
            window,
            |this: &mut Self, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.filter = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let system_dark = matches!(
            window.appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let activation_sub=cx.observe_window_activation(window, |this:&mut Self,window,cx| {
            if window.is_window_active() { gpui_kit::base::apply_system_reduce_motion(cx); }
            else { this.open_dropdown=None; }
            cx.notify();
        });
        let appearance_sub = cx.observe_window_appearance(window, |this, window, cx| {
            let dark = matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            );
            this.system_dark = dark;
            if this.theme_preference == ThemePreference::System {
                this.apply_resolved_theme(cx);
            } else {
                cx.notify();
            }
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(70))
                    .await;
                if this.update(cx, |view, cx| view.drain_events(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        let saved = config::Settings::load().unwrap_or_default();
        let mut view = Self {
            files: Vec::new(),
            selected: None,
            // main() 先按深色启动；下面 apply_resolved_theme 会按已保存的偏好切换。
            dark: true,
            theme_preference: saved.theme,
            system_dark,
            accent: saved.accent,
            backdrop: saved.backdrop,
            font_choice: saved.font,
            include_subfolders: saved.include_subfolders,
            complete_metadata: saved.complete_metadata,
            write_cover: saved.write_cover,
            dry_run: saved.dry_run,
            output_format: saved.output_format,
            mp3_quality: saved.mp3_quality,
            output_dir: saved.output_dir.map(PathBuf::from),
            running: false,
            scanning: false,
            stop_requested: false,
            stop_flag: Arc::new(AtomicBool::new(false)),
            scan_id: 0,
            batch_total: 0,
            batch_done: 0,
            queue_filter: QueueFilter::All,
            settings_page: None,
            theme_reveal: None,
            rail_motion: RailMotion::at(0),
            rail_wake: None,
            rail_focus:std::array::from_fn(|_|cx.focus_handle()),
            enter:Entrance::Rest,
            metric_values:[0;5], metric_epochs:[0;5],
            view_epoch: 0,
            status: "添加加密或普通音频文件，选择输出格式后开始转换".to_string(),
            logs: vec!["就绪 · 原生解密 / FFmpeg 转码 / QQ 音乐元数据补全".to_string()],
            filter: String::new(),
            path_input,
            filter_input,
            open_dropdown: None,
            dropdown_closed_at: None,
            dropdown_cursor: 0,
            dropdown_epoch: 0,
            dropdown_focus: std::array::from_fn(|_| cx.focus_handle()),
            _subscriptions: vec![filter_sub, appearance_sub,activation_sub],
            tx,
            rx,
        };
        // 让启动时套用已保存的主题、强调色与字体（未保存过时等同默认值）。
        view.apply_resolved_theme(cx);
        view
    }

    fn push_log(&mut self, message: impl Into<String>) {
        self.logs.insert(0, message.into());
        self.logs.truncate(5);
        self.status = self.logs[0].clone();
    }

    fn settings_snapshot(&self) -> config::Settings {
        config::Settings {
            theme: self.theme_preference,
            accent: self.accent,
            backdrop: self.backdrop,
            font: self.font_choice,
            include_subfolders: self.include_subfolders,
            complete_metadata: self.complete_metadata,
            write_cover: self.write_cover,
            dry_run: self.dry_run,
            output_format: self.output_format,
            mp3_quality: self.mp3_quality,
            output_dir: self.output_dir.as_ref().map(|p| p.display().to_string()),
        }
    }

    /// 设置变更后立即落盘；失败只提示，不打断当前操作。
    fn persist_settings(&mut self) {
        if let Err(err) = self.settings_snapshot().save() {
            self.push_log(format!("设置未能保存: {err}"));
        }
    }

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        match self.settings_snapshot().save() {
            Ok(()) => self.push_log(format!("配置已保存到 HKCU\\{}", config::REG_PATH)),
            Err(err) => self.push_log(format!("保存配置失败: {err}")),
        }
        cx.notify();
    }

    fn drain_events(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        while let Ok(event) = self.rx.try_recv() {
            changed = true;
            match event {
                UiEvent::Scanned { id, paths } => {
                    if id != self.scan_id {
                        continue;
                    }
                    self.scanning = false;
                    let count = paths.len();
                    self.merge_paths(paths);
                    self.push_log(format!("扫描完成，发现 {count} 个可处理文件"));
                }
                UiEvent::PickedFolder(path) => self.add_folder(path, cx),
                UiEvent::PickedFiles(paths) => {
                    let valid: Vec<PathBuf> = paths
                        .into_iter()
                        .filter(|p| decrypt::is_supported_input(p))
                        .collect();
                    let count = valid.len();
                    self.merge_paths(valid);
                    if count == 0 {
                        self.push_log("所选文件中没有支持的音频或加密音乐格式");
                    } else {
                        self.push_log(format!("已添加 {count} 个文件"));
                    }
                }
                UiEvent::PickedOutputDir(path) => {
                    self.output_dir = Some(path.clone());
                    self.push_log(format!("输出目录: {}", path.display()));
                    self.persist_settings();
                }
                UiEvent::Batch(ev) => match ev {
                    BatchEvent::Item {
                        index,
                        state,
                        message,
                        meta,
                    } => {
                        if let Some(entry) = self.files.get_mut(index) {
                            entry.state = state;
                            entry.message = message.clone();
                            if meta.is_some() {
                                entry.meta = meta;
                            }
                            let name = entry.name.clone();
                            if matches!(
                                state,
                                ItemState::Done | ItemState::Failed | ItemState::Skipped
                            ) {
                                self.batch_done += 1;
                            }
                            if state != ItemState::Done {
                                self.status = format!("{name} · {message}");
                            } else {
                                self.status = format!("{name} · {message}");
                            }
                            if self.selected.is_none() {
                                self.selected = Some(index);
                            }
                        }
                    }
                    BatchEvent::Finished { stopped } => {
                        self.running = false;
                        self.stop_requested = false;
                        let done = self.batch_done;
                        let total = self.batch_total;
                        if stopped {
                            self.push_log(format!("已停止 · 完成 {done}/{total}"));
                        } else {
                            self.push_log(format!("处理完成 · {done}/{total}"));
                        }
                    }
                },
            }
        }
        if changed {
            cx.notify();
        }
    }

    fn merge_paths(&mut self, paths: Vec<PathBuf>) {
        let existing: HashSet<String> = self
            .files
            .iter()
            .map(|f| f.path.to_string_lossy().to_lowercase())
            .collect();
        let mut seen = existing;
        for path in paths {
            let key = path.to_string_lossy().to_lowercase();
            if !seen.insert(key) {
                continue;
            }
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            if self.selected.is_none() {
                self.selected = Some(self.files.len());
            }
            self.files.push(FileEntry {
                path,
                name,
                state: ItemState::Pending,
                message: "等待处理".to_string(),
                meta: None,
                checked: true,
            });
        }
    }

    fn add_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if path.is_dir() {
            self.add_folder(path, cx);
        } else if path.is_file() {
            if decrypt::is_supported_input(&path) {
                self.merge_paths(vec![path]);
            } else {
                self.push_log("不支持的文件类型（音频或 KGG/KGM/NCM/KWM/QMC/MFLAC/MGG）");
            }
        }
    }

    fn add_folder(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.add_folders(vec![path], cx);
    }

    fn add_folders(&mut self, folders: Vec<PathBuf>, _cx: &mut Context<Self>) {
        if self.running || self.scanning {
            return;
        }
        let folders: Vec<PathBuf> = folders.into_iter().filter(|path| path.is_dir()).collect();
        if folders.is_empty() {
            self.push_log("路径不是文件夹");
            return;
        }
        self.scanning = true;
        self.scan_id += 1;
        let id = self.scan_id;
        let recursive = self.include_subfolders;
        let tx = self.tx.clone();
        if folders.len() == 1 {
            self.push_log(format!("正在扫描 {}", folders[0].display()));
        } else {
            self.push_log(format!("正在扫描 {} 个文件夹", folders.len()));
        }
        std::thread::spawn(move || {
            let mut paths: Vec<PathBuf> = Vec::new();
            for folder in &folders {
                let walker = if recursive {
                    walkdir::WalkDir::new(folder)
                } else {
                    walkdir::WalkDir::new(folder).max_depth(1)
                };
                paths.extend(
                    walker
                        .into_iter()
                        .filter_map(Result::ok)
                        .filter(|e| e.file_type().is_file() && decrypt::is_supported_input(e.path()))
                        .map(|e| e.into_path()),
                );
            }
            paths.sort_by(|a, b| {
                a.file_name()
                    .unwrap_or_default()
                    .cmp(b.file_name().unwrap_or_default())
            });
            let _ = tx.send(UiEvent::Scanned { id, paths });
        });
    }

    fn accept_dropped_files(
        &mut self,
        paths: &ExternalPaths,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.paths().is_empty() {
            return;
        }
        if self.running || self.scanning {
            self.push_log("正在处理或扫描，请稍后再拖入文件");
            cx.notify();
            return;
        }
        let mut files: Vec<PathBuf> = Vec::new();
        let mut folders: Vec<PathBuf> = Vec::new();
        let mut ignored = 0usize;
        for path in paths.paths() {
            if path.is_dir() {
                folders.push(path.clone());
            } else if path.is_file() && decrypt::is_supported_input(path) {
                files.push(path.clone());
            } else {
                ignored += 1;
            }
        }
        if files.is_empty() && folders.is_empty() {
            self.push_log("拖入的内容中没有支持的音频或加密音乐文件");
            cx.notify();
            return;
        }
        // Jump back to the queue view so dropped files/scan progress are visible.
        if self.settings_page.is_some() {
            self.settings_page = None;
            self.queue_filter = QueueFilter::All;
            self.begin_view_change(cx);
        }
        self.open_dropdown = None;
        if !files.is_empty() {
            let count = files.len();
            self.merge_paths(files);
            self.push_log(format!("已拖入 {count} 个文件"));
        }
        if !folders.is_empty() {
            self.add_folders(folders, cx);
        } else if ignored > 0 {
            self.push_log(format!("已忽略 {ignored} 个不支持的项目"));
        }
        if self.selected.is_none() {
            self.selected = self.filtered_indices().first().copied();
        }
        cx.notify();
    }

    fn add_typed_path(&mut self, cx: &mut Context<Self>) {
        if self.running || self.scanning {
            return;
        }
        let raw = self.path_input.read(cx).value().to_string();
        let trimmed = raw.trim().trim_matches('"').to_string();
        if trimmed.is_empty() {
            self.push_log("请输入文件或文件夹路径");
            cx.notify();
            return;
        }
        let path = PathBuf::from(trimmed);
        self.add_path(path, cx);
        cx.notify();
    }

    fn pick_folder(&mut self, cx: &mut Context<Self>) {
        if self.running || self.scanning {
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if let Some(path) = rfd::FileDialog::new()
                .set_title("选择音乐文件夹")
                .pick_folder()
            {
                let _ = tx.send(UiEvent::PickedFolder(path));
            }
        });
        cx.notify();
    }

    fn pick_files(&mut self, cx: &mut Context<Self>) {
        if self.running || self.scanning {
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if let Some(paths) = rfd::FileDialog::new()
                .set_title("选择音乐或加密音频文件")
                .add_filter(
                    "支持的音频与加密音乐",
                    &[
                        "mp3", "flac", "ogg", "m4a", "wav", "aac", "wma", "dff", "kgg", "kgm",
                        "kgma", "vpr", "ncm", "kwm", "qmc0", "qmc2", "qmc3", "qmc4", "qmc6",
                        "qmc8", "qmcflac", "qmcogg", "tkm", "mflac", "mgg", "mflac0", "mgg0",
                        "bkcmp3", "bkcm4a", "bkcflac",
                    ],
                )
                .pick_files()
            {
                let _ = tx.send(UiEvent::PickedFiles(paths));
            }
        });
        cx.notify();
    }

    fn pick_output_dir(&mut self, cx: &mut Context<Self>) {
        if self.running || self.scanning {
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if let Some(path) = rfd::FileDialog::new()
                .set_title("选择输出目录")
                .pick_folder()
            {
                let _ = tx.send(UiEvent::PickedOutputDir(path));
            }
        });
        cx.notify();
    }

    fn clear_files(&mut self, cx: &mut Context<Self>) {
        if self.running || self.scanning {
            return;
        }
        self.files.clear();
        self.selected = None;
        self.batch_total = 0;
        self.batch_done = 0;
        self.push_log("队列已清空");
        cx.notify();
    }

    fn start_batch(&mut self, cx: &mut Context<Self>) {
        if self.running || self.scanning {
            return;
        }
        self.open_dropdown = None;
        let tasks: Vec<(usize, PathBuf)> = self
            .files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.checked && f.state != ItemState::Done)
            .map(|(i, f)| (i, f.path.clone()))
            .collect();
        if tasks.is_empty() {
            self.push_log("没有待处理的曲目（已补全的不会重复处理）");
            cx.notify();
            return;
        }
        for (i, _) in &tasks {
            if let Some(entry) = self.files.get_mut(*i) {
                entry.state = ItemState::Pending;
                entry.message = "排队中".to_string();
            }
        }
        self.running = true;
        self.stop_requested = false;
        self.batch_total = tasks.len();
        self.batch_done = 0;
        let flag = Arc::new(AtomicBool::new(false));
        self.stop_flag = flag.clone();
        let options = RunOptions {
            output_dir: self.output_dir.clone(),
            format: self.output_format,
            mp3_quality: self.mp3_quality,
            metadata: self.complete_metadata,
            write_cover: self.write_cover,
            dry_run: self.dry_run,
        };
        let tx = self.tx.clone();
        self.push_log(format!("开始处理 {} 个文件", tasks.len()));
        std::thread::spawn(move || {
            convert::run_batch(tasks, options, |event| {
                let _ = tx.send(UiEvent::Batch(event));
            }, flag);
        });
        cx.notify();
    }

    fn stop_batch(&mut self, cx: &mut Context<Self>) {
        if self.running {
            self.stop_flag.store(true, Ordering::Relaxed);
            self.stop_requested = true;
            self.status = "正在停止，等待当前曲目完成…".to_string();
            cx.notify();
        }
    }

    fn selected_rail_index(&self) -> usize {
        match self.settings_page {
            Some(page) => RAIL_QUEUE_ITEMS + page.index(),
            None => self.queue_filter.index(),
        }
    }

    fn set_queue_filter(&mut self, filter: QueueFilter, cx: &mut Context<Self>) {
        if self.settings_page.is_none() && self.queue_filter == filter {
            return;
        }
        self.queue_filter = filter;
        self.settings_page = None;
        self.open_dropdown = None;
        self.selected = None;
        self.begin_view_change(cx);
        self.push_log(format!("左侧菜单 · 切换视图：{}", filter.label()));
        cx.notify();
    }

    fn set_settings_page(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        if self.settings_page == Some(page) {
            return;
        }
        self.open_dropdown = None;
        self.settings_page = Some(page);
        self.selected = None;
        self.begin_view_change(cx);
        self.push_log(format!("设置 · {}", page.label()));
        cx.notify();
    }

    fn apply_resolved_theme(&mut self, cx: &mut Context<Self>) {
        let dark = match self.theme_preference {
            ThemePreference::Light => false,
            ThemePreference::Dark => true,
            ThemePreference::System => self.system_dark,
        };
        let accent = self.accent;
        let font = self.font_choice;
        if self.dark != dark {
            self.dark = dark;
            Theme::change(
                if dark { ThemeMode::Dark } else { ThemeMode::Light },
                None,
                cx,
            );
        }
        apply_component_accent(dark, accent, font, cx);
        cx.notify();
    }

    fn set_theme_preference(&mut self, preference: ThemePreference, cx: &mut Context<Self>) {
        self.theme_preference = preference;
        self.apply_resolved_theme(cx);
        self.persist_settings();
    }

    fn set_accent(&mut self, accent: AccentChoice, cx: &mut Context<Self>) {
        self.accent = accent;
        apply_component_accent(self.dark, accent, self.font_choice, cx);
        self.persist_settings();
        cx.notify();
    }

    /// 直接切到指定深浅色（按钮切换与「跟随系统」之外的手动选择共用）。
    fn set_theme_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.theme_preference = if dark {
            ThemePreference::Dark
        } else {
            ThemePreference::Light
        };
        self.apply_resolved_theme(cx);
        self.persist_settings();
    }

    /// 右上角按钮的深浅色切换：从点击位置扩散一个圆盘铺满窗口，
    /// 扩散完成后再真正换色并淡出（效果参考 BiliDownloader）。
    fn toggle_theme(&mut self, origin: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.theme_reveal.is_some() {
            return;
        }
        let target_dark = !self.dark;
        if cx.reduce_motion() {
            self.set_theme_dark(target_dark, cx);
            return;
        }
        let target = Palette::for_mode(target_dark)
            .with_accent(target_dark, self.accent)
            .with_backdrop(self.backdrop);
        self.theme_reveal = Some(ThemeReveal {
            started: Instant::now(),
            origin,
            target_dark,
            target_bg: target.bg,
            switched: false,
            fade_started: None,
        });
        let entity = cx.weak_entity();
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(THEME_REVEAL_EXPAND_MS))
                .await;
            let _ = entity.update_in(cx, |view, _window, cx| {
                let target_dark = {
                    let Some(reveal) = view.theme_reveal.as_mut() else {
                        return;
                    };
                    if reveal.switched {
                        return;
                    }
                    reveal.switched = true;
                    reveal.fade_started = Some(Instant::now());
                    reveal.target_dark
                };
                view.set_theme_dark(target_dark, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn reset_appearance(&mut self, cx: &mut Context<Self>) {
        self.theme_preference = ThemePreference::Dark;
        self.accent = AccentChoice::System;
        self.backdrop = BackdropStyle::Solid;
        self.font_choice = FontChoice::System;
        self.open_dropdown = None;
        self.apply_resolved_theme(cx);
        self.persist_settings();
        self.push_log("外观设置已重置");
    }

    fn select_dropdown(&mut self, kind: DropdownKind, index: usize, cx: &mut Context<Self>) {
        match kind {
            DropdownKind::Theme => {
                if let Some(preference) = ThemePreference::ALL.get(index).copied() {
                    self.set_theme_preference(preference, cx);
                }
            }
            DropdownKind::Format => {
                if let Some(format) = [
                    OutputFormat::Copy,
                    OutputFormat::Mp3,
                    OutputFormat::Flac,
                    OutputFormat::Wav,
                ]
                .get(index)
                {
                    self.output_format = *format;
                }
            }
            DropdownKind::Quality => {
                if let Some(quality) = convert::MP3_QUALITIES.get(index) {
                    self.mp3_quality = *quality;
                }
            }
            DropdownKind::Backdrop => {
                self.backdrop = if index == 1 {
                    BackdropStyle::Acrylic
                } else {
                    BackdropStyle::Solid
                };
            }
            DropdownKind::Font => {
                if let Some(font) = FontChoice::ALL.get(index).copied() {
                    self.font_choice = font;
                    apply_component_accent(self.dark, self.accent, font, cx);
                }
            }
        }
        self.open_dropdown = None;
        self.dropdown_closed_at = None;
        self.persist_settings();
        cx.notify();
    }

    /// A WinUI ComboBox/Flyout built directly from GPUI elements: 32 px,
    /// 4 px-radius trigger with hairline stroke; 8 px-radius elevated flyout;
    /// rows use a neutral highlight + 3 px accent bar for the selected value.
    fn render_dropdown(
        &self,
        theme: Palette,
        kind: DropdownKind,
        width: f32,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (current, options, selected_index) = match kind {
            DropdownKind::Theme => (
                self.theme_preference.label().to_string(),
                ThemePreference::ALL
                    .into_iter()
                    .map(|preference| preference.label().to_string())
                    .collect(),
                self.theme_preference.index(),
            ),
            DropdownKind::Format => (
                self.output_format.label().to_string(),
                [OutputFormat::Copy, OutputFormat::Mp3, OutputFormat::Flac, OutputFormat::Wav]
                    .into_iter()
                    .map(|format| format.label().to_string())
                    .collect(),
                [OutputFormat::Copy, OutputFormat::Mp3, OutputFormat::Flac, OutputFormat::Wav]
                    .iter()
                    .position(|format| *format == self.output_format)
                    .unwrap_or(0),
            ),
            DropdownKind::Quality => (
                convert::mp3_quality_label(self.mp3_quality).to_string(),
                convert::MP3_QUALITIES
                    .iter()
                    .map(|quality| convert::mp3_quality_label(*quality).to_string())
                    .collect(),
                convert::MP3_QUALITIES
                    .iter()
                    .position(|quality| *quality == self.mp3_quality)
                    .unwrap_or(1),
            ),
            DropdownKind::Backdrop => (
                self.backdrop.label().to_string(),
                vec![
                    BackdropStyle::Solid.label().to_string(),
                    BackdropStyle::Acrylic.label().to_string(),
                ],
                self.backdrop.index(),
            ),
            DropdownKind::Font => (
                self.font_choice.label().to_string(),
                FontChoice::ALL
                    .into_iter()
                    .map(|font| font.label().to_string())
                    .collect(),
                self.font_choice.index(),
            ),
        };
        let open = self.open_dropdown == Some(kind) && !disabled;
        let trigger = gpui_kit::base::Button::new(("combo",kind.index()))
            .accessibility_label(format!("{}，{}",kind.label(),current)).aria_expanded(open)
            .track_focus(&self.dropdown_focus[kind.index()]).disabled(disabled)
            .relative().w(px(width)).h(px(32.)).px(px(10.)).gap(px(8.)).justify_between()
            .rounded(px(4.)).bg(theme.control_face).border_1()
            .border_color(if open {theme.accent} else {theme.stroke})
            .opacity(if disabled {0.5} else {1.}).text_color(theme.ink).text_size(px(12.5)).whitespace_nowrap()
            .when(!disabled, |b| b.cursor_pointer().hover(move |s|s.bg(theme.control_hover))
                .active(move |s|s.bg(theme.press).text_color(theme.muted))
                .focus_visible(move |s|focus_ring(s,theme))
                .on_key_down(cx.listener(move |this,e:&KeyDownEvent,window,cx| {
                    if this.open_dropdown.is_none() && matches!(e.keystroke.key.as_str(), "up"|"down") {
                        this.open_menu(kind,selected_index,window,cx);
                        cx.stop_propagation();
                    }
                })))
            .child(edge(theme)).child(current)
            .child(Icon::new(if open {IconName::ChevronUp} else {IconName::ChevronDown}).with_size(px(16.)).text_color(theme.muted))
            .on_click(cx.listener(move |this,_,window,cx| {
                if this.dropdown_closed_at.is_none_or(|at| at.elapsed() >= Duration::from_millis(120)) {
                    this.open_menu(kind,selected_index,window,cx);
                }
            }));
        let mut root=div().relative().flex_shrink_0().w(px(width)).h(px(32.)).child(trigger);
        if open {
            let height=menu_height(options.len());
            let mut popup=v_flex().id(("menu",kind.index())).occlude().w(px(width)).overflow_y_scroll()
                .p(px(3.)).gap(px(1.)).rounded(px(8.)).bg(theme.menu_bg).border_1().border_color(theme.stroke)
                .shadow(vec![shadow(6.,18.,rgba(0x00000066))]);
            for (index,option) in options.into_iter().enumerate() {
                let selected=index==selected_index;
                let highlight=index==self.dropdown_cursor && !selected;
                popup=popup.child(h_flex().id(("option",index)).flex_shrink_0().w_full().h(px(34.)).px(px(6.)).gap(px(8.)).rounded(px(4.))
                    .cursor_pointer().bg(if selected {theme.control_checked} else if highlight {theme.hover_strong} else {theme.transparent})
                    .when(!selected, |r|r.hover(move|s|s.bg(theme.hover)).active(move|s|s.bg(theme.press)))
                    .child(div().w(px(3.)).h(px(16.)).rounded(px(2.)).bg(if selected {theme.accent} else {theme.transparent}))
                    .child(txt(option,12.5,theme.ink,FontWeight::NORMAL))
                    .on_mouse_down(MouseButton::Left,|_,w,cx| {w.prevent_default();cx.stop_propagation();})
                    .on_click(cx.listener(move |this,_,window,cx| {
                        if this.open_dropdown==Some(kind) {this.select_dropdown(kind,index,cx);this.dropdown_focus[kind.index()].focus(window,cx);}
                        cx.stop_propagation();
                    })));
            }
            // Anchor using the final size, so a menu near the bottom never flips mid-animation.
            let menu = div().w(px(width)).h(px(height)).child(popup.with_animation(("menu-open", self.dropdown_epoch),
                Animation::new(Duration::from_millis(167)).with_easing(cubic_bezier(0.1,0.9,0.2,1.)).with_max_fps(TARGET_FPS as f32),
                move |el,t| el.h(px(height*t))));
            root=root.child(div().absolute().left_0().top_0().child(deferred(anchored()
                .position_mode(AnchoredPositionMode::Local)
                .attach(Bounds::new(Point::default(),size(px(width),px(32.))),Anchor::BottomLeft)
                .offset(point(px(0.),px(4.))).snap_to_window_with_margin(px(8.)).child(menu)).with_priority(2)));
        }
        root.into_any_element()
    }

    fn open_menu(&mut self, kind:DropdownKind, selected:usize, window:&mut Window, cx:&mut Context<Self>) {
        self.open_dropdown=Some(kind);
        self.dropdown_epoch=self.dropdown_epoch.wrapping_add(1);
        self.dropdown_cursor=selected;
        self.dropdown_focus[kind.index()].focus(window,cx);
        cx.notify();
    }

    fn menu_key(&mut self, event:&KeyDownEvent, window:&mut Window, cx:&mut Context<Self>) {
        let Some(kind)=self.open_dropdown else {return};
        let count=kind.len();
        match event.keystroke.key.as_str() {
            "up" => self.dropdown_cursor=(self.dropdown_cursor+count-1)%count,
            "down" => self.dropdown_cursor=(self.dropdown_cursor+1)%count,
            "home" => self.dropdown_cursor=0,
            "end" => self.dropdown_cursor=count-1,
            "enter" | "space" => self.select_dropdown(kind,self.dropdown_cursor,cx),
            "escape" => self.open_dropdown=None,
            "tab" => { self.open_dropdown=None; cx.notify(); return; },
            _=>return,
        }
        if self.open_dropdown.is_none() {self.dropdown_focus[kind.index()].focus(window,cx);}
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    fn filtered_indices(&self) -> Vec<usize> {
        let needle = self.filter.trim().to_lowercase();
        self.files
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                if !self.queue_filter.matches(f.state) {
                    return false;
                }
                if needle.is_empty() {
                    return true;
                }
                let hay = format!(
                    "{} {}",
                    f.name,
                    f.meta
                        .as_ref()
                        .map(|m| format!("{} {}", m.title, m.artist_text()))
                        .unwrap_or_default()
                )
                .to_lowercase();
                hay.contains(&needle)
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn counts(&self) -> (usize, usize, usize, usize, usize) {
        let total = self.files.len();
        let done = self
            .files
            .iter()
            .filter(|f| f.state == ItemState::Done)
            .count();
        let failed = self
            .files
            .iter()
            .filter(|f| f.state == ItemState::Failed)
            .count();
        let skipped = self
            .files
            .iter()
            .filter(|f| f.state == ItemState::Skipped)
            .count();
        let pending = total.saturating_sub(done + failed + skipped);
        (total, done, pending, skipped, failed)
    }

    // -----------------------------------------------------------------------
    // Rendering helpers
    // -----------------------------------------------------------------------

    fn render_titlebar(&self, theme: Palette) -> AnyElement {
        TitleBar::new()
            .bg(theme.bg)
            .child(
                h_flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .w(px(26.))
                            .h(px(26.))
                            .rounded(px(8.))
                            .bg(theme.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(IconName::Music4).text_color(theme.on_accent)),
                    )
                    .child(txt("Kugo Studio", 15., theme.ink, FontWeight::SEMIBOLD)),
            )
            .into_any_element()
    }

    /// 深浅色切换时铺满窗口的圆形揭示层：扩张阶段画实心圆盘 + 强调色圆环，
    /// 换色后按淡出进度收尾。GPUI 0.3 没有子树蒙版，这里直接用路径绘制。
    fn render_theme_reveal(&self) -> Option<AnyElement> {
        let reveal = self.theme_reveal?;
        let (radius_ratio, fill_alpha, ring_alpha) = if reveal.switched {
            let fade = reveal
                .fade_started
                .map(|started| {
                    started.elapsed().as_secs_f32() / (THEME_REVEAL_FADE_MS as f32 / 1000.0)
                })
                .unwrap_or(0.0)
                .clamp(0.0, 1.0);
            (1.0, 1.0 - cubic_bezier(0.33, 1., 0.68, 1.)(fade), 0.0)
        } else {
            let expand = (reveal.started.elapsed().as_secs_f32()
                / (THEME_REVEAL_EXPAND_MS as f32 / 1000.0))
                .clamp(0.0, 1.0);
            (cubic_bezier(0.4, 0.0, 0.2, 1.0)(expand), 1.0, 1.0)
        };
        if fill_alpha <= 0.001 {
            return None;
        }
        let origin = reveal.origin;
        let target_bg = reveal.target_bg;
        let target_accent = self.accent.colors(reveal.target_dark).0;
        let overlay = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let corners = [
                    bounds.origin,
                    point(bounds.origin.x + bounds.size.width, bounds.origin.y),
                    point(bounds.origin.x, bounds.origin.y + bounds.size.height),
                    point(
                        bounds.origin.x + bounds.size.width,
                        bounds.origin.y + bounds.size.height,
                    ),
                ];
                let max_radius = corners
                    .iter()
                    .map(|corner| {
                        let dx = f32::from(corner.x - origin.x);
                        let dy = f32::from(corner.y - origin.y);
                        (dx * dx + dy * dy).sqrt()
                    })
                    .fold(0.0, f32::max)
                    + 8.0;
                let radius = max_radius * radius_ratio.max(0.001);
                if let Some(path) = circle_path(origin, radius, None) {
                    window.paint_path(path, target_bg.opacity(fill_alpha));
                }
                if ring_alpha > 0.0 {
                    if let Some(path) = circle_path(origin, radius, Some(px(10.))) {
                        window.paint_path(path, target_accent.opacity(0.16 * ring_alpha));
                    }
                    if let Some(path) = circle_path(origin, radius, Some(px(2.))) {
                        window.paint_path(path, target_accent.opacity(0.55 * ring_alpha));
                    }
                }
            },
        )
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .size_full();
        Some(overlay.into_any_element())
    }

    fn render_header(&self, theme: Palette, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.running || self.scanning;
        let theme_tip = if self.dark { "切换到浅色主题" } else { "切换到深色主题" };
        let theme_icon = if self.dark { IconName::Sun } else { IconName::Moon };
        h_flex()
            .items_end().gap(px(16.)).flex_shrink_0()
            .justify_between()
            .child(
                v_flex()
                    .min_w(px(0.)).gap(px(3.))
                    .child(txt("Kugo 音乐转换工坊", 24., theme.ink, FontWeight::BOLD))
                    .child(txt(
                        "原生解密 · 转码 MP3 / FLAC / WAV · QQ 音乐标签与封面补全",
                        12.,
                        theme.muted,
                        FontWeight::NORMAL,
                    )),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        button(theme,"pick-folder","选择文件夹", Some(IconName::FolderOpen), ActionStyle::Primary, busy)
                 .on_click(cx.listener(|this, _, _, cx| this.pick_folder(cx))),
                    )
                    .child(
                        button(theme,"pick-files","添加文件", Some(IconName::FileMusic), ActionStyle::Normal, busy)
                 .on_click(cx.listener(|this, _, _, cx| this.pick_files(cx))),
                    )
                    .child(
                        button(theme,"clear-files","清空", Some(IconName::Trash), ActionStyle::Ghost, busy || self.files.is_empty())
                 .on_click(cx.listener(|this, _, _, cx| this.clear_files(cx))),
                    )
                    .child(
                        div()
                            .id("theme-toggle")
                            .flex().flex_shrink_0().items_center().justify_center()
                            .size(px(32.))
                            .rounded(px(4.))
                            .bg(theme.control_face)
                            .border_1().border_color(theme.stroke)
                            .aria_label(theme_tip)
                            .cursor_pointer()
                            .hover(move |s| s.bg(theme.control_hover))
                            .active(move |s| s.bg(theme.press))
                            .focus_visible(move |s| focus_ring(s, theme))
                            .child(Icon::new(theme_icon).with_size(px(16.)).text_color(theme.ink))
                 .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                     this.toggle_theme(event.position(), window, cx)
                 })),
                    ),
            )
            .into_any_element()
    }

    fn render_vitals(&mut self, theme: Palette) -> AnyElement {
        let (total, done, pending, skipped, failed) = self.counts();
        let values = [total,done,pending,skipped,failed];
        for (index,value) in values.into_iter().enumerate() {
            if self.metric_values[index]!=value {self.metric_epochs[index]=self.metric_epochs[index].wrapping_add(1);}
        }
        self.metric_values=values;
        v_flex()
            .w_full()
            .gap(px(6.))
            .child(
                h_flex()
                    .w_full()
                    .gap(px(6.))
                    .items_stretch()
                    .child(metric_card(theme,self.metric_epochs[0], "文件总数", total.to_string(), "个", theme.cyan))
                    .child(metric_card(theme,self.metric_epochs[1], "已完成", done.to_string(), "个", theme.green))
                    .child(metric_card(theme,self.metric_epochs[2], "待处理", pending.to_string(), "个", theme.violet)),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap(px(6.))
                    .items_stretch()
                    .child(metric_card(theme,self.metric_epochs[3], "已跳过", skipped.to_string(), "个", theme.amber))
                    .child(metric_card(theme,self.metric_epochs[4], "失败", failed.to_string(), "个", theme.pink)),
            )
            .into_any_element()
    }

    fn render_list(&mut self, theme: Palette, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let indices = self.filtered_indices();
        let all_checked = !self.files.is_empty() && self.files.iter().all(|f| f.checked);
        let some_checked = self.files.iter().any(|f| f.checked);
        let (total, _, _, _, _) = self.counts();

        let header = h_flex().flex_shrink_0()
            .px(px(16.))
            .py(px(12.))
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(theme.stroke)
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(Icon::new(IconName::ListMusic).text_color(theme.accent))
                    .child(txt("曲目列表", 14., theme.ink, FontWeight::SEMIBOLD))
                    .child(pill(&format!("{total} 首"), theme.accent)),
            )
            .child(
                div()
                    .w(px(230.)).flex_shrink_0()
                    .child(Input::new(&self.filter_input).aria_label("筛选曲目").h(px(32.)).w_full()),
            );

        let columns = h_flex().flex_shrink_0()
            .px(px(16.))
            .py(px(7.))
            .gap(px(12.))
            .items_center()
            .child(
                div().w(px(22.)).flex_shrink_0().flex().items_center().child(
                    Checkbox::new("select-all")
                        .checked(all_checked)
                        .indeterminate(some_checked && !all_checked)
                        .accessibility_label("全选全部文件，包括筛选外的曲目").tooltip("全选全部文件（包括筛选外的曲目）").disabled(self.files.is_empty())
                        .on_change(cx.listener(|this, checked, _, cx| {
                            for f in &mut this.files {
                                f.checked = *checked;
                            }
                            cx.notify();
                        })),
                ),
            )
            .child(div().flex_1().min_w(px(0.)).child(txt("文件", 11., theme.faint, FontWeight::MEDIUM)))
            .child(div().flex_1().min_w(px(0.)).child(txt("匹配结果", 11., theme.faint, FontWeight::MEDIUM)))
            .child(div().w(px(96.)).flex_shrink_0().child(txt("状态", 11., theme.faint, FontWeight::MEDIUM)));

        let body: AnyElement = if indices.is_empty() {
            self.render_empty(theme)
        } else {
            uniform_list("track-list",indices.len(),cx.processor(move|view,range:std::ops::Range<usize>,_,cx| {
                indices[range].iter().filter_map(|&idx| {
                    let entry=view.files.get(idx)?;
                    Some(view.render_row(idx,entry,theme,view.selected==Some(idx),cx))
                }).collect::<Vec<_>>()
            })).flex_1().min_h(px(0.)).w_full().into_any_element()
        };

        v_flex()
            .flex_1()
            .min_w(px(0.))
            .min_h(px(0.))
            .rounded(px(8.))
            .bg(theme.card)
            .border_1()
            .border_color(theme.stroke)
            .overflow_hidden()
            .child(header)
            .child(columns)
            .child(body)
            .into_any_element()
    }

    fn render_empty(&self, theme: Palette) -> AnyElement {
        let (title, subtitle) = if self.files.is_empty() {
            (
                "还没有曲目",
                "选择文件夹、添加文件，或将音频拖入窗口",
            )
        } else {
            ("没有匹配的曲目", if self.filter.trim().is_empty() {"切换左侧筛选条件试试"} else {"换一个关键词或调整左侧筛选条件"})
        };
        v_flex()
            .flex_1()
            .min_h(px(0.))
            .items_center()
            .justify_center()
            .gap(px(9.))
            .child(
                div()
                    .size(px(62.))
                    .rounded(px(20.))
                    .bg(theme.accent.opacity(0.12))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Music4).text_color(theme.accent).size_8()),
            )
            .child(txt(title, 15., theme.ink, FontWeight::SEMIBOLD))
            .child(txt(subtitle, 11.5, theme.faint, FontWeight::NORMAL))
            .into_any_element()
    }

    fn render_row(
        &self,
        idx: usize,
        entry: &FileEntry,
        theme: Palette,
        is_selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ext = entry
            .path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_uppercase();
        let column=||v_flex().flex_1().min_w(px(0.)).overflow_hidden().gap(px(2.));
        let file_col = column().id("file")
            .child(txt(entry.name.clone(),13.,theme.ink,FontWeight::MEDIUM).truncate())
            .child(txt(format!("{ext} · 本地文件"),10.5,theme.faint,FontWeight::NORMAL).truncate());
        let match_col=match &entry.meta {
            Some(meta)=>column().child(txt(meta.title.clone(),13.,theme.ink,FontWeight::NORMAL).truncate())
                .child(txt(format!("{} · {}",meta.artist_text(),meta.album),10.5,theme.muted,FontWeight::NORMAL).truncate()),
            None=>column().child(txt("等待匹配",12.,theme.faint,FontWeight::NORMAL)),
        };
        let (color,label,icon)=status_style(entry.state,theme);
        let hover_bg = if is_selected {
            theme.selected
        } else {
            theme.hover
        };
        let selected_bg = if is_selected {
            theme.selected
        } else {
            theme.transparent
        };

        h_flex()
            .id(("row",idx)).flex_shrink_0().h(px(54.))
            .w_full()
            .px(px(16.))
            .py(px(9.))
            .gap(px(12.))
            .items_center()
            .bg(selected_bg)
            .hover(move |style| style.bg(hover_bg))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(idx);
                cx.notify();
            }))
            .child(
                div().w(px(22.)).flex_shrink_0().flex().items_center().child(
                    Checkbox::new(SharedString::from(format!("check-{idx}")))
                        .checked(entry.checked)
                        .accessibility_label(format!("选择曲目 {}", entry.name))
                        .on_change(cx.listener(move |this, checked, _, cx| {
                            cx.stop_propagation();
                            if let Some(f) = this.files.get_mut(idx) {
                                f.checked = *checked;
                            }
                            cx.notify();
                        })),
                ),
            )
            .child(file_col)
            .child(match_col)
            .child(
                h_flex()
                    .w(px(96.)).flex_shrink_0()
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(5.)).rounded_full().bg(color.opacity(0.14)).px(px(7.)).py(px(1.5))
                            .child(Icon::new(icon).with_size(px(14.)).text_color(color))
                            .child(txt(label, 10., color, FontWeight::MEDIUM)),
                    ),
            )
            .into_any_element()
    }

    fn render_right_panel(
        &mut self,
        theme: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
        mode: RightPanelMode,
    ) -> AnyElement {

        let busy = self.running || self.scanning;
        let has_pending_checked = self
            .files
            .iter()
            .any(|f| f.checked && f.state != ItemState::Done);
        let ratio = if self.batch_total > 0 {
            (self.batch_done as f32 / self.batch_total as f32).clamp(0., 1.)

        } else {
            0.0
        };
        let ratio = if mode==RightPanelMode::Appearance { ratio } else {motion_transition(
            "batch-progress-ratio",
            ratio,
            Transition::new(Duration::from_millis(220)).ease(cubic_bezier(0.33, 0.0, 0.1, 1.0)),
            window,
            cx,
        )};

        let mut sections: Vec<AnyElement> = Vec::new();
        if mode == RightPanelMode::Conversion {
            sections.push(section_title("转码与元数据", IconName::SlidersHorizontal, theme));
        } else if mode == RightPanelMode::QueueDetails {
            sections.push(section_title("运行状态", IconName::Gauge, theme));
        }

        if mode == RightPanelMode::Appearance {
            let mut cards=h_flex().gap(px(10.)).items_center();
            for preference in ThemePreference::ALL {
                let selected=self.theme_preference==preference;
                cards=cards.child(gpui_kit::base::Button::new(("theme-card",preference.index()))
                    .accessibility_label(preference.label()).aria_selected(selected)
                    .flex_col().flex_shrink_0().p(px(6.)).gap(px(6.)).rounded(px(10.)).border_2()
                    .border_color(if selected {theme.accent} else {theme.transparent})
                    .bg(if selected {theme.selected} else {theme.transparent})
                    .when(!selected,|b|b.hover(move|s|s.bg(theme.hover)).active(move|s|s.bg(theme.press)))
                    .cursor_pointer().focus_visible(move |s|focus_ring(s,theme))
                    .child(theme_preview_thumbnail(preference,self.accent))
                    .child(h_flex().items_center().gap(px(6.))
                        .when(selected,|r|r.child(Icon::new(IconName::Check).with_size(px(14.)).text_color(theme.accent)))
                        .child(txt(preference.label(),12.5,if selected {theme.ink} else {theme.muted},FontWeight::MEDIUM)))
                    .on_click(cx.listener(move |this,_,_,cx|this.set_theme_preference(preference,cx))));
            }
            let mut swatches=h_flex().items_center().gap(px(6.));
            for (index,choice) in AccentChoice::ALL.into_iter().enumerate() {
                let selected=choice==self.accent;
                let color=choice.swatch(self.dark);
                swatches=swatches.child(gpui_kit::base::Button::new(("swatch",index))
                    .accessibility_label(choice.label()).aria_selected(selected)
                    .size(px(38.)).rounded_full().border_2().border_color(if selected {theme.ink} else {theme.transparent})
                    .cursor_pointer().hover(move |s|s.bg(theme.hover)).focus_visible(move|s|focus_ring(s,theme))
                    .child(h_flex().size(px(26.)).items_center().justify_center().rounded_full().border_1()
                        .border_color(rgba(0xffffff3a)).bg(color)
                        .when(selected,|d|d.child(Icon::new(IconName::Check).with_size(px(16.)).text_color(on_accent(color)))))
                    .on_click(cx.listener(move |this,_,_,cx| this.set_accent(choice,cx))));
            }
            let divider=||div().w_full().h(px(1.)).bg(theme.stroke);
            sections.push(group_card(theme)
                .child(section_title("主题和颜色",IconName::Palette,theme))
                .child(setting_row("主题",None,txt(self.theme_preference.label(),11.,theme.faint,FontWeight::NORMAL),theme))
                .child(cards).child(divider())
                .child(setting_row("主题模式",Some("选择浅色、深色，或自动跟随 Windows 系统模式"),self.render_dropdown(theme,DropdownKind::Theme,150.,busy,cx),theme))
                .child(divider())
                .child(setting_row("强调色",Some("选中项、焦点和按钮"),txt(self.accent.label(),11.,theme.faint,FontWeight::NORMAL),theme))
                .child(swatches).into_any_element());
            sections.push(group_card(theme).child(txt("背景",14.,theme.ink,FontWeight::SEMIBOLD))
                .child(setting_row("背景质感",Some("纯色不透明表面，或带渐变底纹的半透明亚克力表面"),self.render_dropdown(theme,DropdownKind::Backdrop,176.,busy,cx),theme)).into_any_element());
            sections.push(group_card(theme).child(txt("字体",14.,theme.ink,FontWeight::SEMIBOLD))
                .child(setting_row("字体",Some("界面与控件使用的字体"),self.render_dropdown(theme,DropdownKind::Font,200.,busy,cx),theme)).into_any_element());
        }

        if mode == RightPanelMode::Conversion {
        sections.push(
            h_flex()
                .justify_between()
                .items_center()
                .gap(px(20.)).child(txt("输出格式", 13., theme.ink, FontWeight::MEDIUM))
                .child(self.render_dropdown(theme, DropdownKind::Format, 190.0, busy, cx))
                .into_any_element(),
        );
        if self.output_format == OutputFormat::Mp3 {
            sections.push(
                h_flex()
                    .justify_between()
                    .items_center()
                    .gap(px(20.)).child(txt("MP3 音质（VBR）", 13., theme.ink, FontWeight::MEDIUM))
                    .child(self.render_dropdown(theme, DropdownKind::Quality, 136.0, busy, cx))
                    .into_any_element(),
            );
        }

        let output_label = self
            .output_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "与源文件同目录".to_string());
        sections.push(
            v_flex()
                .gap(px(6.))
                .child(txt("输出目录", 13., theme.ink, FontWeight::MEDIUM))
                .child(
                    h_flex()
                        .gap(px(6.))
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .overflow_hidden()
                                .child(txt(output_label, 11., theme.muted, FontWeight::NORMAL).font_family("Cascadia Mono").truncate()),
                        )
                        .child(
                            small_button(theme,"pick-output-dir","选择…", ActionStyle::Normal, busy)
                 .on_click(cx.listener(|this, _, _, cx| this.pick_output_dir(cx))),
                        )
                        .child(
                            small_button(theme,"reset-output-dir","默认", ActionStyle::Ghost, busy || self.output_dir.is_none())
                 .on_click(cx.listener(|this, _, _, cx| {
                                    this.output_dir = None;
                                    this.push_log("输出目录恢复为源文件所在目录");
                                    this.persist_settings();
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element(),
        );
        sections.push(txt("添加路径到队列", 13., theme.ink, FontWeight::MEDIUM).into_any_element());
        sections.push(
            h_flex()
                .gap(px(8.))
                .items_center()
                .child(div().flex_1().min_w(px(0.)).child(Input::new(&self.path_input).aria_label("音乐文件或文件夹路径").h(px(32.)).w_full().disabled(busy)))
                .child(
                    small_button(theme,"add-typed","添加", ActionStyle::Normal, busy)
                 .on_click(cx.listener(|this, _, _, cx| this.add_typed_path(cx))),
                )
                .into_any_element(),
        );


        sections.push(switch_row("opt-recursive", "包含子文件夹", self.include_subfolders,busy,theme,window,cx,|v,b|{v.include_subfolders=b;v.persist_settings();}));
        sections.push(switch_row("opt-metadata", "QQ 音乐标签与封面补全", self.complete_metadata,busy,theme,window,cx,|v,b|{v.complete_metadata=b;v.persist_settings();}));
        sections.push(switch_row("opt-cover", "写入专辑封面", self.write_cover,busy || !self.complete_metadata,theme,window,cx,|v,b|{v.write_cover=b;v.persist_settings();}));
        sections.push(switch_row("opt-dry-run", "仅预览，不写入/不转码", self.dry_run,busy,theme,window,cx,|v,b|{v.dry_run=b;v.persist_settings();}));
        let options=std::mem::take(&mut sections);
        sections.push(group_card(theme).children(options).into_any_element());
        }

        if mode != RightPanelMode::Appearance {
        let mut actions = h_flex().gap(px(8.)).items_center().child(
            div().flex_1().child(
                button(theme,"start-batch",if self.running { "正在处理…" } else if self.dry_run { "开始预览" } else { "开始转换" }, Some(if self.running { IconName::LoaderCircle } else { IconName::Play }), ActionStyle::Primary, busy || !has_pending_checked).w_full()
                 .on_click(cx.listener(|this, _, _, cx| this.start_batch(cx))),
            ),
        );
        if self.running {
            actions = actions.child(
                button(theme,"stop-batch",if self.stop_requested { "停止中" } else { "停止" }, Some(IconName::SquareStop), ActionStyle::Stop, self.stop_requested)
                 .on_click(cx.listener(|this, _, _, cx| this.stop_batch(cx))),
            );
        }
        sections.push(actions.into_any_element());

        if self.scanning {
            sections.push(h_flex().gap(px(8.)).items_center()
                .child(gpui_kit::component::spinner::Spinner::new().with_size(px(16.)).color(theme.accent.into()))
                .child(txt("正在扫描",12.,theme.muted,FontWeight::MEDIUM)).into_any_element());
        } else {
        sections.push(
            v_flex()
                .gap(px(6.))
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(txt("处理进度", 12., theme.muted, FontWeight::MEDIUM))
                        .child(txt(
                            format!("{} / {}", self.batch_done, self.batch_total),
                            12.,
                            theme.muted,
                            FontWeight::NORMAL,
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(7.)).overflow_hidden()
                        .rounded_full().border_1().border_color(theme.stroke)
                        .bg(theme.input)
                        .child(
                            div()
                                .h_full()
                                .w(relative(ratio))
                                .rounded_full()
                                .bg(if self.stop_requested {theme.amber} else if self.running { theme.accent } else { theme.green }),
                        ),
                )
                .into_any_element(),
        );
        }
        if mode==RightPanelMode::Conversion {sections.push(txt(self.status.clone(),11.,theme.muted,FontWeight::NORMAL).w_full().into_any_element());}
        }

        // Keep the batch controls reachable even when the selected track has a long title.
        let mut pinned=Vec::new();
        if mode == RightPanelMode::QueueDetails {
        pinned=std::mem::take(&mut sections);
        sections.push(txt(self.status.clone(),11.,theme.muted,FontWeight::NORMAL).w_full().into_any_element());
        // Selected track details.
        let selected_entry = self.selected.and_then(|i| self.files.get(i)).cloned();
        let mut detail = v_flex()
            .gap(px(5.))
            .rounded(px(10.))
            .bg(theme.card_alt)
            .border_1()
            .border_color(theme.stroke)
            .p(px(12.));
        if let Some(entry) = selected_entry {
            let title = entry
                .meta
                .as_ref()
                .map(|m| m.title.clone())
                .unwrap_or_else(|| entry.name.clone());
            let subtitle = entry
                .meta
                .as_ref()
                .map(|m| m.artist_text())
                .unwrap_or_else(|| "尚未匹配音乐信息".to_string());
            detail = detail.child(
                h_flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div()
                            .w(px(42.))
                            .h(px(42.))
                            .rounded(px(11.))
                            .bg(theme.accent.opacity(0.14))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(IconName::Disc3).text_color(theme.accent).size_6()),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(2.))
                            .child(txt(title, 14., theme.ink, FontWeight::SEMIBOLD).w_full())
                            .child(txt(subtitle, 11., theme.muted, FontWeight::NORMAL)),
                    ),
            );
            if let Some(meta) = entry.meta.as_ref() {
                let mut lines: Vec<AnyElement> = Vec::new();
                lines.push(detail_line("文件", &entry.name, theme));
                lines.push(detail_line("专辑", &meta.album, theme));
                let track_year = match (meta.track, meta.year.as_str()) {
                    (t, y) if t > 0 && !y.is_empty() => format!("第 {t} 首 · {y}"),
                    (t, _) if t > 0 => format!("第 {t} 首"),
                    (_, y) if !y.is_empty() => y.to_string(),
                    _ => "—".to_string(),
                };
                lines.push(detail_line("曲目 / 年份", &track_year, theme));
                if !meta.genre.is_empty() {
                    lines.push(detail_line("流派", &meta.genre, theme));
                }
                lines.push(detail_line("SongMID", &meta.song_mid, theme));
                detail = detail.child(v_flex().gap(px(5.)).children(lines));
            }
            detail = detail.child(txt(entry.message.clone(), 11., if matches!(entry.state,ItemState::Failed|ItemState::Skipped) {status_style(entry.state,theme).0} else {theme.faint}, FontWeight::NORMAL).w_full());
        } else {
            detail = detail
                .child(txt("曲目详情", 13., theme.ink, FontWeight::SEMIBOLD))
                .child(txt("点击左侧任意曲目查看匹配结果", 11., theme.faint, FontWeight::NORMAL));
        }
        sections.push(detail.into_any_element());

        sections.push(
            v_flex()
                .gap(px(5.))
                .rounded(px(10.))
                .bg(theme.card_alt)
                .border_1()
                .border_color(theme.stroke)
                .p(px(12.))
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(6.))
                        .child(Icon::new(IconName::Info).text_color(theme.accent))
                        .child(txt("提示", 12., theme.muted, FontWeight::MEDIUM)),
                )
                .child(txt("· 音频流不会被重新编码，只写入标签与封面", 11., theme.faint, FontWeight::NORMAL))
                .child(txt("· 只发送歌名检索词，不上传音频与本地路径", 11., theme.faint, FontWeight::NORMAL))
                .child(txt("· 匹配不到或网络异常只跳过当前曲目", 11., theme.faint, FontWeight::NORMAL))
                .into_any_element(),
        );
        sections.push(section_title("队列统计", IconName::Info, theme));
        sections.push(self.render_vitals(theme));
        }

        if mode==RightPanelMode::Conversion {
            let status=sections.split_off(1);
            sections.push(group_card(theme).children(status).into_any_element());
        }

        let panel = if mode == RightPanelMode::QueueDetails {
            v_flex().w(px(336.)).flex_shrink_0()
        } else {
            v_flex().flex_1().min_w(px(0.))
        };
        panel
            .max_w(px(840.))
            .min_h(px(0.)).rounded(px(8.))
            .when(mode==RightPanelMode::QueueDetails,|p|p.h_full().bg(theme.card).border_1().border_color(theme.stroke))
            .p(px(18.))
            .gap(px(11.))
            .children(pinned)
            .child(
                v_flex()
                    .id(if mode == RightPanelMode::QueueDetails { "details-scroll" } else { "settings-scroll" })
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll().gap(px(if mode==RightPanelMode::QueueDetails {11.} else {14.}))
                    .children(sections.into_iter().map(|section|div().w_full().flex_shrink_0().child(section))),
            )
            .into_any_element()
    }

    fn begin_view_change(&mut self, cx:&App) {
        self.view_epoch=self.view_epoch.wrapping_add(1);
        self.enter=if cx.reduce_motion() {Entrance::Rest} else {Entrance::Pending};
        if !cx.reduce_motion() {
            self.rail_motion.select(self.selected_rail_index(), Instant::now());
        }
    }

    fn render_rail(&mut self,theme:Palette,cx:&mut Context<Self>) -> AnyElement {
        let target=self.selected_rail_index();
        let (frame, pulses) = self.rail_motion.sample(target, Instant::now());
        // Share a single capped frame request across the indicator and all icons.
        if self.rail_motion.running() && self.rail_wake.is_none() {
            self.rail_wake = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(FRAME_INTERVAL).await;
                let _ = this.update(cx, |this, cx| {
                    this.rail_wake = None;
                    cx.notify();
                });
            }));
        }
        let track = {
            let face=div().absolute().left_0().right_0().top(px(frame.y)).h(px(RAIL_ITEM_H))
                .rounded(px(6.)).bg(theme.control_checked).border_1().border_color(theme.stroke)
                .when(theme.control_checked.a==1.,|d|d.shadow(vec![shadow(1.,2.,rgba(0x00000014))]))
                .child(div().absolute().left_0().top(px(10.)).w(px(3.)).h(px(18.)).rounded(px(2.)).bg(theme.accent));
            let mut rows=v_flex().w_full().gap(px(RAIL_ITEM_GAP));
            for (index,pulse) in pulses.into_iter().enumerate() {
                if index==RAIL_QUEUE_ITEMS {
                    rows=rows.child(h_flex().h(px(RAIL_SETTINGS_LABEL_H)).px(px(14.)).items_center()
                        .child(txt("设置",11.,theme.faint,FontWeight::MEDIUM)));
                }
                let (label,icon)=if let Some(filter)=QueueFilter::ITEMS.get(index) {
                    (filter.label(),filter.icon())
                } else {
                    let page=SettingsPage::ALL[index-RAIL_QUEUE_ITEMS]; (page.label(),page.icon())
                };
                let selected=index==target;
                let weight=frame.weights[index];
                let button=gpui_kit::base::Button::new(("nav",index)).track_focus(&self.rail_focus[index]).accessibility_label(label).aria_selected(selected)
                    .w_full().h(px(RAIL_ITEM_H)).rounded(px(6.)).justify_start().gap(px(10.)).px(px(14.)).cursor_pointer()
                    .focus_visible(move |s|focus_ring(s,theme))
                    .hover(move|s|s.bg(if selected {theme.hover_strong} else {theme.hover})).active(move|s|s.bg(theme.press))
                    .child(nav_icon(icon,pulse,mix(theme.faint,theme.accent,weight)))
                    .child(txt(label,13.,mix(theme.muted,theme.ink,weight),FontWeight::MEDIUM))
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        if *over && !cx.reduce_motion() {
                            this.rail_motion.pulse(index, Instant::now());
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(filter)=QueueFilter::ITEMS.get(index) {this.set_queue_filter(*filter,cx);}
                        else {this.set_settings_page(SettingsPage::ALL[index-RAIL_QUEUE_ITEMS],cx);}
                    }));
                rows=rows.child(button);
            }
            div().relative().w_full().h(px(rail_items_height())).flex_shrink_0().child(face).child(rows)
        };
        v_flex()
            .w(px(176.))
            .flex_shrink_0()
            .h_full()
            .min_h(px(0.))
            .rounded(px(8.))
            .bg(theme.card)
            .border_1()
            .border_color(theme.stroke)
            .p(px(8.))
            .gap(px(8.))
            .child(
                div()
                    .w_full()
                    .pt(px(6.))
                    .pb(px(2.))
                    .px(px(10.))
                    .child(txt("菜单", 11., theme.muted, FontWeight::SEMIBOLD)),
            )
            .child(track)
            .child(div().flex_1())
            .into_any_element()
    }

    fn render_statusbar(&self, theme: Palette) -> AnyElement {
        let state_label = if self.stop_requested { "正在停止" } else if self.running {
            "正在处理"
        } else if self.scanning {
            "正在扫描"
        } else {
            "本地就绪"
        };
        let state_color = if self.running || self.scanning {
            theme.amber
        } else {
            theme.green
        };
        h_flex()
            .h(px(30.)).flex_shrink_0()
            .px(px(18.))
            .items_center()
            .justify_between()
            .border_t_1()
            .border_color(theme.stroke)
            .child(
                h_flex()
                    .items_center()
                    .gap(px(7.))
                    .child(txt(
                        format!("Kugo Studio v{VERSION}"),
                        11.,
                        theme.faint,
                        FontWeight::NORMAL,
                    )),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(7.))
                    .child(dot(state_color))
                    .child(txt(state_label, 11., theme.muted, FontWeight::NORMAL))
                    .child(dot(theme.faint))
                    .child(txt("KGG · KGM · NCM · KWM · QMC · MFLAC · MGG", 11., theme.faint, FontWeight::NORMAL)),
            )
            .into_any_element()
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Palette::for_mode(self.dark)
            .with_accent(self.dark, self.accent)
            .with_backdrop(self.backdrop);
        if self.scanning || self.running { self.open_dropdown=None; }
        if cx.reduce_motion() || !window.is_window_active() {
            self.enter=Entrance::Rest;
            self.rail_motion = RailMotion::at(self.selected_rail_index());
            self.rail_wake = None;
        } else if self.enter==Entrance::Pending {
            let epoch=self.view_epoch;
            self.enter=Entrance::Waiting;
            cx.on_next_frame(window, move |this,window,cx| {
                if this.view_epoch==epoch && this.enter==Entrance::Waiting {
                    this.enter=if window.is_window_active() && !cx.reduce_motion() { Entrance::Playing } else { Entrance::Rest };
                    cx.notify();
                }
            });
        }
        if self.theme_reveal.is_some() {
            let fade_done = self.theme_reveal.is_some_and(|reveal| {
                reveal.switched
                    && reveal.fade_started.is_some_and(|started| {
                        started.elapsed().as_secs_f32()
                            >= THEME_REVEAL_FADE_MS as f32 / 1000.0
                    })
            });
            if fade_done || cx.reduce_motion() {
                self.theme_reveal = None;
            } else {
                window.request_animation_frame();
            }
        }
        let root_bg = self.backdrop.background(self.dark, theme.bg);
        let titlebar = self.render_titlebar(theme);
        let header = self.render_header(theme, cx);
        let rail = self.render_rail(theme, cx);
        let statusbar = self.render_statusbar(theme);
        let content: AnyElement = if let Some(page) = self.settings_page {
            let mode = match page {
                SettingsPage::Conversion => RightPanelMode::Conversion,
                SettingsPage::Appearance => RightPanelMode::Appearance,
            };
            let panel = self.render_right_panel(theme, window, cx, mode);
            let (subtitle, icon) = match page {
                SettingsPage::Conversion => (
                    "选择输出格式、转码质量、输出目录以及 QQ 音乐标签与封面补全选项",
                    IconName::SlidersHorizontal,
                ),
                SettingsPage::Appearance => (
                    "主题和颜色、背景质感与字体设置",
                    IconName::Palette,
                ),
            };
            let heading = h_flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .w(px(40.))
                        .h(px(40.))
                        .rounded(px(8.))
                        .bg(theme.accent.opacity(0.14))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(icon).text_color(theme.accent).size_5()),
                )
                .child(
                    v_flex()
                        .gap(px(3.))
                        .child(txt(page.label(), 24., theme.ink, FontWeight::BOLD))
                        .child(txt(subtitle, 12., theme.muted, FontWeight::NORMAL)),
                );
            let page_header = h_flex()
                .justify_between()
                .items_center()
                .child(heading)
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            small_button(theme,"save-settings","保存配置", ActionStyle::Normal, false)
                 .on_click(cx.listener(|this, _, _, cx| this.save_settings(cx))),
                        )
                        .when(page == SettingsPage::Appearance, |row| {
                            row.child(
                                small_button(theme,"reset-appearance","重置此页", ActionStyle::Normal, false)
                 .on_click(cx.listener(|this, _, _, cx| this.reset_appearance(cx))),
                            )
                        }),
                );
            let page_view = v_flex()
                .flex_1()
                .min_w(px(0.))
                .min_h(px(0.))
                .max_w(px(860.))
                .gap(px(14.))
                .child(page_header)
                .child(panel);
            self.enter.decorate(page_view, self.view_epoch)
        } else {
            let list = self.render_list(theme, window, cx);
            let details =
                self.render_right_panel(theme, window, cx, RightPanelMode::QueueDetails);
            let list_view = v_flex()
                .flex_1()
                .min_w(px(0.))
                .min_h(px(0.))
                .child(list);
            h_flex()
                .flex_1()
                .min_h(px(0.))
                .gap(px(14.))
                .items_stretch()
                .child(self.enter.decorate(list_view, self.view_epoch))
                .child(details)
                .into_any_element()
        };

        let mut root = div()
            .id("kugo-root")
            .flex()
            .flex_col()
            .size_full()
            .relative().bg(root_bg)
            .text_color(theme.ink)
            .font_family(self.font_choice.family())
            .on_drop(cx.listener(Self::accept_dropped_files))
            .child(titlebar)
            .child(
                v_flex()
                    .flex_1()
                    .min_h(px(0.))
                    .gap(px(14.))
                    .px(px(18.))
                    .pt(px(6.))
                    .pb(px(12.))
                    .child(header)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_h(px(0.))
                            .gap(px(14.))
                            .items_stretch()
                            .child(rail)
                            .child(content),
                    ),
            )
            .child(statusbar)
            .when(self.open_dropdown.is_some(), |root| root.capture_key_down(cx.listener(Self::menu_key))
                .child(div().absolute().inset_0().occlude()
                    .on_scroll(|_,_,cx|cx.stop_propagation())
                    .on_mouse_down(MouseButton::Left,cx.listener(|this,_,window,cx| {
                        this.open_dropdown=None;
                        this.dropdown_closed_at=Some(Instant::now());
                        window.prevent_default();
                        cx.stop_propagation();
                        cx.notify();
                    }))));
        if let Some(overlay) = self.render_theme_reveal() {
            root = root.child(overlay);
        }
        root
    }
}

// ---------------------------------------------------------------------------
// Small element helpers
// ---------------------------------------------------------------------------

#[track_caller]
fn txt(text: impl Into<SharedString>, size: f32, color: Rgba, weight: FontWeight) -> Label {
    Label::new(text.into())
        .text_size(px(size))
        .line_height(px((size*1.45).round()))
        .text_color(color)
        .font_weight(weight)
}

/// Miniature window preview for the three appearance theme cards.
fn theme_preview_thumbnail(preference: ThemePreference, accent: AccentChoice) -> AnyElement {
    let dark=preference!=ThemePreference::Light;
    let palette=Palette::for_mode(dark).with_accent(dark,accent);
    let left_bg=if preference==ThemePreference::System {Palette::for_mode(false).bg} else {palette.bg};
    let (right_bg,panel,ink,accent_color)=(palette.bg,palette.card,palette.ink,palette.accent);
    div().w(px(144.)).h(px(84.)).flex_shrink_0()
        .relative()
        .overflow_hidden()
        .rounded(px(8.))
        .border_1()
        .border_color(palette.stroke)
        .child(
            h_flex()
                .size_full()
                .child(div().flex_1().h_full().rounded_l(px(7.)).bg(left_bg))
                .child(div().flex_1().h_full().rounded_r(px(7.)).bg(right_bg)),
        )
        .child(
            div()
                .absolute()
                .left(px(34.))
                .top(px(19.))
                .w(px(74.))
                .h(px(44.))
                .rounded(px(4.))
                .bg(panel)
                .border_1()
                .border_color(palette.stroke)
                .flex()
                .gap(px(5.))
                .p(px(4.))
                .child(
                    div()
                        .w(px(18.))
                        .h_full()
                        .rounded(px(2.))
                        .bg(ink.opacity(0.12)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .gap(px(4.))
                        .justify_center()
                        .child(
                            div()
                                .h(px(3.))
                                .w(px(28.))
                                .rounded_full()
                                .bg(ink.opacity(0.52)),
                        )
                        .child(
                            div()
                                .h(px(3.))
                                .w(px(20.))
                                .rounded_full()
                                .bg(ink.opacity(0.30)),
                        )
                        .child(
                            div()
                                .h(px(5.))
                                .w(px(16.))
                                .rounded(px(2.))
                                .bg(accent_color),
                        ),
                ),
        )
        .into_any_element()
}

/// "All" menu icon drawn with GPUI primitives: 2x2 rounded tiles. Unlike the
/// bundled layout-grid SVG it cannot disappear when an asset fails to render.
fn grid_icon(color: Rgba, size: f32) -> AnyElement {
    let gap = (size * 0.125).max(2.0);
    let cell = (size - gap) * 0.5;
    let tile = || {
        div()
            .w(px(cell))
            .h(px(cell))
            .rounded(px(1.5))
            .bg(color)
            .into_any_element()
    };
    v_flex()
        .w(px(size))
        .h(px(size))
        .items_center()
        .justify_center()
        .gap(px(gap))
        .child(h_flex().gap(px(gap)).child(tile()).child(tile()))
        .child(h_flex().gap(px(gap)).child(tile()).child(tile()))
        .into_any_element()
}

/// "Conversion & metadata" icon drawn with GPUI primitives: three slider
/// tracks with rounded knobs, independent of the bundled SVG renderer.
fn sliders_icon(color: Rgba, size: f32) -> AnyElement {
    let knob = (size * 0.26).max(4.0);
    let track_h = (size * 0.10).max(1.5);
    let row = |knob_left: f32| {
        div()
            .relative()
            .w(px(size))
            .h(px(knob))
            .child(
                div()
                    .absolute()
                    .left(px(0.))
                    .right(px(0.))
                    .top(px((knob - track_h) * 0.5))
                    .h(px(track_h))
                    .rounded_full()
                    .bg(color),
            )
            .child(
                div()
                    .absolute()
                    .left(px(knob_left))
                    .top(px(0.))
                    .w(px(knob))
                    .h(px(knob))
                    .rounded_full()
                    .bg(color),
            )
            .into_any_element()
    };
    let max_left = (size - knob).max(0.0);
    v_flex()
        .w(px(size))
        .h(px(size))
        .justify_center()
        .gap(px((size - 3.0 * knob) / 2.0))
        .child(row(max_left * 0.25))
        .child(row(max_left * 0.68))
        .child(row(max_left * 0.42))
        .into_any_element()
}

fn dot(color: Rgba) -> AnyElement {
    div()
        .w(px(8.))
        .h(px(8.))
        .rounded_full()
        .bg(color)
        .flex_shrink_0()
        .into_any_element()
}

fn pill(text: &str, color: Rgba) -> AnyElement {
    div()
        .px(px(7.))
        .py(px(1.5))
        .rounded_full()
        .bg(color.opacity(0.14))
        .child(txt(text.to_string(), 10., color, FontWeight::MEDIUM))
        .into_any_element()
}

fn section_title(text: &'static str, icon: IconName, theme: Palette) -> AnyElement {
    h_flex().id(text)
        .items_center()
        .gap(px(8.))
        .child(Icon::new(icon).text_color(theme.accent))
        .child(txt(text.to_string(), 14., theme.ink, FontWeight::SEMIBOLD))
        .into_any_element()
}

fn detail_line(label: &'static str, value: &str, theme: Palette) -> AnyElement {
    h_flex().id(label)
        .items_start().gap(px(12.))
        .child(txt(label.to_string(), 11., theme.faint, FontWeight::NORMAL).w(px(66.)).flex_shrink_0())
        .child(txt(
            if value.is_empty() { "—" } else { value }.to_string(),
            11.,
            theme.muted,
            FontWeight::MEDIUM,
        ).flex_1().min_w(px(0.)))
        .into_any_element()
}

fn status_style(state: ItemState, theme: Palette) -> (Rgba, &'static str, IconName) {
    match state {
        ItemState::Pending => (theme.faint, "待处理", IconName::CircleAlert),
        ItemState::Searching => (theme.amber, "匹配中", IconName::LoaderCircle),
        ItemState::Writing => (theme.cyan, "写入中", IconName::RefreshCw),
        ItemState::Done => (theme.green, "已补全", IconName::CircleCheck),
        ItemState::Skipped => (theme.amber, "已跳过", IconName::CircleAlert),
        ItemState::Failed => (theme.danger, "失败", IconName::CircleX),
    }
}

fn metric_card(
    theme: Palette,epoch:usize,
    label: &'static str,
    value: String,
    unit: &'static str,
    color: Rgba,
) -> AnyElement {
    div().id(label)
        .flex_1()
        .min_w(px(0.))
        .h(px(58.))
        .rounded(px(12.))
        .bg(theme.card_alt)
        .border_1()
        .border_color(theme.stroke)
        .px(px(9.))
        .py(px(7.))
        .flex()
        .flex_col()
        .justify_between()
        .child(
            h_flex()
                .items_center()
                .gap(px(7.))
                .child(dot(color))
                .child(txt(label, 10., theme.muted, FontWeight::MEDIUM)),
        )
        .child(
            h_flex()
                .items_end()
                .gap(px(3.))
                .child(
                    div()
                        .text_size(px(20.))
                        .line_height(px(21.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.ink)
                        .child(value).with_animation(("metric",epoch),Animation::new(Duration::from_millis(167)).with_easing(cubic_bezier(0.1,0.9,0.2,1.)).with_max_fps(TARGET_FPS as f32),
                            move |el,t| {let t=if epoch==0 {1.}else{t};el.relative().top(px((1.-t)*4.)).opacity(0.35+0.65*t)}),
                )
                .child(
                    div()
                        .pb(px(2.))
                        .text_size(px(9.))
                        .text_color(theme.muted)
                        .child(unit),
                ),
        )
        .into_any_element()
}

fn print_usage() {
    println!(
        "Kugo Studio v{VERSION}\n\
\n\
GUI:\n  KugoMusicConverter.exe\n\
\n\
元数据单独补全（写入原音频文件）:\n\
  KugoMusicConverter.exe --apply <文件> [--no-cover] [--dry-run]\n\
\n\
解密 / 转码（可同时补全 QQ 音乐元数据）:\n\
  KugoMusicConverter.exe --convert <文件或目录...> [选项]\n\
    --format <copy|mp3|flac|wav>   输出格式，默认 copy\n\
    --quality <0|2|5|7>           MP3 VBR 音质，默认 2\n\
    --output <目录>               输出目录，默认与源文件同目录\n\
    --metadata                    同时匹配并写入 QQ 音乐标签与封面\n\
    --no-cover                    补全元数据时不写入封面\n\
    --dry-run                     只测试解密/匹配，不写入任何文件\n"
    );
}

fn run_convert_cli(args: &[String], decrypt_only: bool) -> Result<(), String> {
    let mut format = OutputFormat::Copy;
    let mut quality = 2i32;
    let mut output_dir: Option<PathBuf> = None;
    let mut metadata = false;
    let mut write_cover = true;
    let mut dry_run = false;
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut i = 2usize;
    while i < args.len() {
        let arg = args[i].as_str();
        let mut take_value = |flag: &str| -> Result<String, String> {
            let value = args.get(i + 1).cloned().ok_or_else(|| format!("{flag} 缺少参数值"))?;
            i += 1;
            Ok(value)
        };
        match arg {
            "--format" | "-f" => {
                let value = take_value("--format")?;
                format = OutputFormat::from_arg(&value)
                    .ok_or_else(|| format!("不支持的输出格式: {value}（可选 copy/mp3/flac/wav）"))?;
            }
            "--quality" | "-q" => {
                let value = take_value("--quality")?;
                let parsed: i32 = value.parse().map_err(|_| format!("无效的 MP3 音质: {value}"))?;
                if !convert::MP3_QUALITIES.contains(&parsed) {
                    return Err("MP3 音质只支持 0 / 2 / 5 / 7".to_string());
                }
                quality = parsed;
            }
            "--output" | "-o" => {
                output_dir = Some(PathBuf::from(take_value("--output")?));
            }
            "--metadata" => metadata = true,
            "--no-cover" => write_cover = false,
            "--write-cover" => write_cover = true,
            "--dry-run" => dry_run = true,
            "--help" | "-h" => {
                print_usage();
                return Ok(());
            }
            _ if arg.starts_with("--format=") => {
                let value = &arg["--format=".len()..];
                format = OutputFormat::from_arg(value)
                    .ok_or_else(|| format!("不支持的输出格式: {value}"))?;
            }
            _ if arg.starts_with("--quality=") => {
                let value = &arg["--quality=".len()..];
                let parsed: i32 = value.parse().map_err(|_| format!("无效的 MP3 音质: {value}"))?;
                if !convert::MP3_QUALITIES.contains(&parsed) {
                    return Err("MP3 音质只支持 0 / 2 / 5 / 7".to_string());
                }
                quality = parsed;
            }
            _ if arg.starts_with("--output=") => {
                output_dir = Some(PathBuf::from(&arg["--output=".len()..]));
            }
            _ if arg.starts_with('-') => return Err(format!("未知参数: {arg}")),
            _ => paths.push(PathBuf::from(arg)),
        }
        i += 1;
    }
    if decrypt_only && format == OutputFormat::Copy && !args.iter().any(|a| a == "--format" || a.starts_with("--format=")) {
        format = OutputFormat::Copy;
    }
    if paths.is_empty() {
        return Err("没有提供输入文件".to_string());
    }
    let options = convert::ConvertOptions {
        output_dir,
        format,
        mp3_quality: quality,
    };
    let client = if metadata { Some(meta::HttpClient::new()) } else { None };
    let mut failed = 0usize;
    for path in &paths {
        if !decrypt::is_supported_input(path) {
            eprintln!("ERROR: {}: 不支持的输入格式", path.display());
            failed += 1;
            continue;
        }
        let mut matched_meta: Option<TrackMeta> = None;
        if let Some(client) = client.as_ref() {
            match meta::resolve_meta(client, path) {
                Ok(meta::ResolveResult::Found { meta, .. }) => matched_meta = Some(meta),
                Ok(meta::ResolveResult::NoMatch(reason)) => {
                    eprintln!("WARN: {}: 元数据未匹配: {reason}", path.display());
                }
                Err(err) => eprintln!("WARN: {}: 元数据查询失败: {err}", path.display()),
            }
        }
        match convert::convert_audio(path, &options, dry_run) {
            Ok(result) => {
                let mut notes = vec![result.message.clone()];
                if let Some(meta) = matched_meta.as_ref() {
                    if dry_run {
                        notes.push(format!(
                            "匹配 {} / {}（预览，未写入）",
                            meta.title,
                            meta.artist_text()
                        ));
                    } else if let Some(client) = client.as_ref() {
                        let cover = if write_cover {
                            meta::fetch_cover(client, meta)
                        } else {
                            None
                        };
                        let written = match meta::write_tags(&result.output, meta, cover.as_deref()) {
                            Ok(()) => Ok(if cover.is_some() {
                                "已写入标签与封面".to_string()
                            } else {
                                "已写入标签".to_string()
                            }),
                            Err(err) if cover.is_some() => meta::write_tags(&result.output, meta, None)
                                .map(|_| format!("已写入标签（封面未内嵌: {err}）"))
                                .map_err(|e| format!("{err}; 仅写文本标签也失败: {e}")),
                            Err(err) => Err(err),
                        };
                        match written {
                            Ok(note) => notes.push(note),
                            Err(err) => {
                                eprintln!("WARN: {}: 写标签失败: {err}", path.display());
                                failed += 1;
                            }
                        }
                    }
                } else if metadata {
                    notes.push("元数据未补全".to_string());
                }
                println!(
                    "{}: {} -> {} · {}",
                    if dry_run { "PREVIEW" } else { "OK" },
                    path.display(),
                    result.output.display(),
                    notes.join(" · ")
                );
            }
            Err(err) => {
                eprintln!("ERROR: {}: {err}", path.display());
                failed += 1;
            }
        }
    }
    if failed > 0 {
        Err(format!("{failed} 个文件处理失败"))
    } else {
        Ok(())
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 2 && args[1] == "--apply" {
        if let Some(path) = args.get(2) {
            let write_cover = !args.iter().any(|a| a == "--no-cover");
            let dry_run = args.iter().any(|a| a == "--dry-run");
            match meta::apply_file_cli(Path::new(path), write_cover, dry_run) {
                Ok(msg) => println!("OK: {msg}"),
                Err(err) => {
                    eprintln!("ERROR: {err}");
                    std::process::exit(1);
                }
            }
            return;
        }
    }
    if args.len() >= 2 && (args[1] == "--convert" || args[1] == "--decrypt") {
        match run_convert_cli(&args, args[1] == "--decrypt") {
            Ok(()) => return,
            Err(err) => {
                eprintln!("ERROR: {err}");
                std::process::exit(1);
            }
        }
    }
    if args.iter().skip(1).any(|a| a == "--help" || a == "-h") {
        print_usage();
        return;
    }
    if args.iter().skip(1).any(|a| a == "--version" || a == "-V") {
        println!("Kugo Studio v{VERSION}");
        return;
    }

    application()
        .with_assets(assets::AllAssets)
        .run(|cx| {
            init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            apply_component_accent(true, AccentChoice::System, FontChoice::System, cx);
            let mut titlebar = TitleBar::title_bar_options();
            titlebar.title = Some(APP_TITLE.into());
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(90.), px(60.)),
                    size(px(1380.), px(880.)),
                ))),
                window_min_size: Some(size(px(1120.), px(720.))),
                titlebar: Some(titlebar),
                app_owns_titlebar_drag: true,
                // Allow the GPUI animation clock to run at 180 fps even when
                // the window is inactive or Windows reports a lower-power mode.
                // The compositor's vsync remains the final presentation cap.
                inactive_frame_interval: Some(FRAME_INTERVAL),
                low_power_frame_interval: Some(FRAME_INTERVAL),
                thermal_frame_interval: Some(FRAME_INTERVAL),
                ..Default::default()
            };
            open_window(options, cx, |window, cx| {
                cx.new(|cx| AppView::new(window, cx))
            })
            .detach_and_log_err(cx);
        });
}

#[cfg(test)]
mod ui_motion_tests {
    use super::{
        AccentChoice, FRAME_INTERVAL, ItemState, Palette, QueueFilter, RAIL_ITEM_GAP,
        RAIL_ITEM_H, RAIL_QUEUE_ITEMS, RAIL_SETTINGS_LABEL_H, TARGET_FPS, rail_indicator_top,
        RailMotion, rail_items_height,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn rapid_navigation_preserves_active_pulses_and_leaves_finished_icons_idle() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut rail = RailMotion::at(0);
        rail.pulse(4, start);
        let (_, hover) = rail.sample(0, at(60));
        assert!(hover[4] > 0.9);
        rail.select(4, at(60));
        assert_eq!(rail.sample(4, at(60)).1, hover);

        for (old, new, ms) in [(4, 5, 110), (5, 6, 160), (6, 5, 200)] {
            let (before, icons) = rail.sample(old, at(ms));
            rail.select(new, at(ms));
            let (after, next_icons) = rail.sample(new, at(ms));
            assert_eq!(after.y, before.y);
            assert_eq!(after.weights, before.weights);
            assert_eq!(next_icons, icons);
        }

        let (pose, icons) = rail.sample(5, at(460));
        assert_eq!(pose.y, rail_indicator_top(5));
        assert_eq!(icons[4], 0.);
        assert_eq!(icons[5], 0.);
        assert!(icons[6] > 0.);
        assert_eq!(rail.sample(5, at(620)).1, [0.; 7]);
        assert!(!rail.running());

        rail.select(0, at(700));
        let (_, icons) = rail.sample(0, at(760));
        assert!(icons[0] > 0.);
        assert_eq!(icons[1..], [0.; 6]);
    }

    #[test]
    fn left_menu_filters_match_queue_states() {
        assert!(QueueFilter::All.matches(ItemState::Failed));
        assert!(QueueFilter::Pending.matches(ItemState::Searching));
        assert!(QueueFilter::Pending.matches(ItemState::Writing));
        assert!(QueueFilter::Done.matches(ItemState::Done));
        assert!(!QueueFilter::Done.matches(ItemState::Skipped));
        assert!(QueueFilter::Skipped.matches(ItemState::Skipped));
        assert!(QueueFilter::Failed.matches(ItemState::Failed));
    }

    #[test]
    fn left_menu_indicator_tracks_item_rows() {
        assert_eq!(rail_indicator_top(0), 0.0);
        assert_eq!(rail_indicator_top(1), RAIL_ITEM_H + RAIL_ITEM_GAP);
        assert_eq!(rail_indicator_top(4), 4.0 * (RAIL_ITEM_H + RAIL_ITEM_GAP));
        assert_eq!(QueueFilter::ITEMS.map(QueueFilter::index), [0, 1, 2, 3, 4]);
        let first_settings = rail_indicator_top(RAIL_QUEUE_ITEMS);
        assert_eq!(
            first_settings,
            RAIL_QUEUE_ITEMS as f32 * (RAIL_ITEM_H + RAIL_ITEM_GAP)
                + RAIL_SETTINGS_LABEL_H
                + RAIL_ITEM_GAP
        );
        assert_eq!(rail_items_height(), rail_indicator_top(RAIL_QUEUE_ITEMS + 1) + RAIL_ITEM_H);
    }

    #[test]
    fn motion_clock_is_capped_at_180fps() {
        assert_eq!(TARGET_FPS, 180);
        assert_eq!(FRAME_INTERVAL, Duration::from_nanos(5_555_555));
    }

    #[test]
    fn accent_theme_recolors_palette_in_both_modes() {
        assert_eq!(AccentChoice::ALL.len(), 11);
        for dark in [true, false] {
            let base = Palette::for_mode(dark).with_accent(dark, AccentChoice::System);
            let green = Palette::for_mode(dark).with_accent(dark, AccentChoice::Green);
            let red = Palette::for_mode(dark).with_accent(dark, AccentChoice::Red);
            assert_ne!(green.accent, base.accent);
            assert_ne!(green.accent, red.accent);
            assert_ne!(green.selected, base.selected);
        }
    }
}
