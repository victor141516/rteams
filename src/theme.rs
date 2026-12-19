//! Teams' dark theme: colours measured from teams.live.com, the platform's
//! interface face (Segoe UI on Windows, as Teams draws), Fluent icons and
//! the egui style.

use egui::{Color32, CornerRadius, FontId, Stroke, Vec2};
use fastframe_fonts::Weight;

// --- Colours, sampled from teams.live.com in the dark theme.

/// The window behind everything: the rail, the chat list, the top bar.
pub const APP_BG: Color32 = Color32::from_rgb(0x0a, 0x0a, 0x0a);
/// The chat pane, the composer and dialogs.
pub const PANE_BG: Color32 = Color32::from_rgb(0x29, 0x29, 0x29);
/// Other people's bubbles, menus and the notice bar.
pub const BUBBLE: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x1f);
/// Your own bubbles.
pub const BUBBLE_MINE: Color32 = Color32::from_rgb(0x76, 0x4e, 0xcf);
pub const SEARCH_BG: Color32 = Color32::from_rgb(0x19, 0x19, 0x19);
pub const ROW_SELECTED: Color32 = Color32::from_rgb(0x24, 0x24, 0x24);
pub const ROW_HOVER: Color32 = Color32::from_rgb(0x1a, 0x1a, 0x1a);
pub const TEXT: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
/// The chat list's names of chats already read.
pub const TEXT_LIST: Color32 = Color32::from_rgb(0xd6, 0xd6, 0xd6);
pub const MUTED: Color32 = Color32::from_rgb(0xad, 0xad, 0xad);
pub const SUBTLE: Color32 = Color32::from_rgb(0x8a, 0x8a, 0x8a);
pub const DIVIDER: Color32 = Color32::from_rgb(0x3f, 0x3f, 0x3f);
pub const BORDER: Color32 = Color32::from_rgb(0x52, 0x52, 0x52);
/// Teams' indigo: the open tab's underline, links, the focused composer.
pub const ACCENT: Color32 = Color32::from_rgb(0x7f, 0x85, 0xf5);
pub const ACCENT_STRONG: Color32 = Color32::from_rgb(0x5b, 0x5f, 0xc7);
pub const LINK: Color32 = Color32::from_rgb(0x9b, 0x9f, 0xf7);
/// The rail's selected app.
pub const RAIL_SELECTED: Color32 = Color32::from_rgb(0x9b, 0x9f, 0xf7);
pub const BADGE: Color32 = Color32::from_rgb(0xc4, 0x31, 0x4b);
pub const MENTION: Color32 = Color32::from_rgb(0xff, 0xc2, 0x4b);
pub const CODE_BG: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x1f);
pub const QUOTE_BAR: Color32 = Color32::from_rgb(0x70, 0x70, 0x70);
/// Behind a reply's quote, in either bubble.
pub const QUOTE_BG: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 90);
/// Behind a link's preview card.
pub const LINK_CARD: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x1f);
pub const REACTION_BG: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
pub const REACTION_MINE: Color32 = Color32::from_rgb(0x44, 0x47, 0x91);
pub const PRESENCE: Color32 = Color32::from_rgb(0x6b, 0xb7, 0x00);
pub const BUSY: Color32 = Color32::from_rgb(0xd7, 0x41, 0x41);
pub const AWAY: Color32 = Color32::from_rgb(0xf8, 0xd2, 0x2a);
pub const DANGER: Color32 = Color32::from_rgb(0xe3, 0x73, 0x73);
/// The meeting chats' calendar tile.
pub const MEETING_TILE: Color32 = Color32::from_rgb(0x3d, 0x3e, 0x78);

// --- Fonts

const NOTO_EMOJI: &[u8] = include_bytes!("../assets/fonts/NotoColorEmoji.ttf");

pub fn regular(size: f32) -> FontId {
    Weight::Regular.font_id(size)
}

pub fn semibold(size: f32) -> FontId {
    Weight::SemiBold.font_id(size)
}

pub fn bold(size: f32) -> FontId {
    Weight::Bold.font_id(size)
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Monospace)
}

/// The platform's interface face at the weights Teams draws, the platform's
/// monospace face for code, and hinting as the desktop asks.
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = fastframe_fonts::FontSetup::default()
        .weights(&[Weight::Regular, Weight::SemiBold, Weight::Bold])
        .monospace(fastframe_fonts::Monospace::System)
        .definitions();
    fastframe_text::detect().apply_to(&mut fonts);
    ctx.set_fonts(fonts);
}

/// Colour emoji painted over every text (fastframe-emoji).
fn install_emoji(ctx: &egui::Context) {
    fastframe_emoji::EmojiSetup::default()
        .system(false)
        .bundled(NOTO_EMOJI)
        .install();
    std::thread::spawn(fastframe_emoji::warm_up);
    ctx.add_plugin(fastframe_emoji::EmojiPlugin::default());
}

// --- Icons

fastframe_icons::icons! {
    /// Every icon the interface draws (Fluent UI System Icons, MIT).
    pub enum Icon {
        prefix: "rteams-icon-",
        directory: "../assets/icons/",
        ChatFilled => "chat-filled",
        ChatOutline => "chat",
        Activity => "activity",
        ActivityFilled => "activity-filled",
        Compose => "compose",
        EmojiAdd => "emoji-add",
        Image => "image",
        Reply => "reply",
        Muted => "muted",
        Mute => "mute",
        Unmute => "unmute",
        Star => "star",
        Unstar => "unstar",
        Unread => "unread",
        Read => "read",
        Hide => "hide",
        VideoSmall => "video-small",
        CalendarSmall => "calendar-small",
        Search => "search",
        More => "more",
        ChevronDown => "chevron-down",
        ChevronRight => "chevron-right",
        People => "people",
        Emoji => "emoji",
        Send => "send",
        Edit => "edit",
        Delete => "delete",
        Sent => "sent",
        Dismiss => "dismiss",
        SignOut => "sign-out",
        Settings => "settings",
        Copy => "copy",
    }
}

// --- Style

/// rteams' icon, for each window.
pub fn app_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/app/rteams.png")).expect("the bundled icon is a valid PNG")
}

pub fn install(ctx: &egui::Context, images: &crate::images::RemoteImages) {
    install_fonts(ctx);
    install_emoji(ctx);
    egui_extras::install_image_loaders(ctx);
    images.install(ctx);
    fastframe_icons::install::<Icon>(ctx);
    fastframe_titlebar::install(ctx);
    apply_style(ctx);
}

fn apply_style(ctx: &egui::Context) {
    let mut style = (*ctx.global_style()).clone();
    let mut visuals = egui::Visuals::dark();
    fastframe_text::detect().apply_to_visuals(&mut visuals);
    visuals.panel_fill = APP_BG;
    visuals.window_fill = BUBBLE;
    visuals.extreme_bg_color = PANE_BG;
    visuals.faint_bg_color = ROW_HOVER;
    visuals.override_text_color = None;
    visuals.hyperlink_color = LINK;
    visuals.selection.bg_fill = Color32::from_rgb(0x44, 0x47, 0x91);
    visuals.selection.stroke = Stroke::new(1.0, TEXT);
    visuals.window_stroke = Stroke::new(1.0, DIVIDER);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(6);
    visuals.text_cursor.stroke = Stroke::new(1.5, TEXT);
    let corner = CornerRadius::same(4);
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = corner;
        widget.expansion = 0.0;
    }
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, DIVIDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.inactive.bg_fill = REACTION_BG;
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.hovered.bg_fill = ROW_SELECTED;
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x33, 0x33, 0x33);
    visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
    visuals.widgets.active.bg_fill = Color32::from_rgb(0x3d, 0x3d, 0x3d);
    visuals.widgets.active.weak_bg_fill = Color32::from_rgb(0x3d, 0x3d, 0x3d);
    visuals.popup_shadow = egui::Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(140),
    };
    visuals.window_shadow = visuals.popup_shadow;
    style.visuals = visuals;

    use egui::TextStyle;
    style.text_styles = [
        (TextStyle::Small, regular(12.0)),
        (TextStyle::Body, regular(14.0)),
        (TextStyle::Button, regular(14.0)),
        (TextStyle::Heading, bold(20.0)),
        (TextStyle::Monospace, mono(13.0)),
    ]
    .into();
    style.spacing.item_spacing = Vec2::new(8.0, 4.0);
    style.spacing.button_padding = Vec2::new(8.0, 4.0);
    style.spacing.interact_size = Vec2::new(24.0, 24.0);
    style.spacing.menu_margin = egui::Margin::same(4);
    style.spacing.scroll = egui::style::ScrollStyle {
        bar_width: 8.0,
        floating_width: 6.0,
        floating_allocated_width: 0.0,
        handle_min_length: 28.0,
        bar_inner_margin: 3.0,
        bar_outer_margin: 2.0,
        dormant_background_opacity: 0.0,
        dormant_handle_opacity: 0.0,
        active_background_opacity: 0.0,
        active_handle_opacity: 0.5,
        interact_handle_opacity: 0.8,
        foreground_color: true,
        ..egui::style::ScrollStyle::floating()
    };
    style.interaction.selectable_labels = false;
    style.interaction.tooltip_delay = 0.35;
    style.animation_time = 0.1;
    style.url_in_tooltip = false;
    ctx.set_global_style(style);
}

/// The colour behind a person's initials, as Teams picks from a palette.
pub fn initial_color(key: &str) -> Color32 {
    const PALETTE: [Color32; 8] = [
        Color32::from_rgb(0x4f, 0x6b, 0xed),
        Color32::from_rgb(0x2e, 0x8b, 0x57),
        Color32::from_rgb(0xc2, 0x39, 0xb3),
        Color32::from_rgb(0xca, 0x50, 0x10),
        Color32::from_rgb(0x03, 0x83, 0x87),
        Color32::from_rgb(0x88, 0x17, 0x98),
        Color32::from_rgb(0x8e, 0x56, 0x2e),
        Color32::from_rgb(0x5c, 0x2e, 0x91),
    ];
    let hash = key.bytes().fold(0u32, |acc, b| acc.wrapping_mul(31).wrapping_add(u32::from(b)));
    PALETTE[hash as usize % PALETTE.len()]
}
