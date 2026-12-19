//! The messages of a chat: days apart, each sender's messages grouped in
//! bubbles (yours at the right in Teams' purple), reactions, the hover
//! toolbar, and the lines about calls and people joining.

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Id, Popup, PopupCloseBehavior, Rect, Sense, Stroke, StrokeKind,
    Ui, UiBuilder, pos2, vec2,
};

use super::text::{self, Palette};
use super::widgets;
use crate::model::{Body, Chat, ChatKind, Delivery, Message, reaction_emoji, reaction_key};
use crate::state::State;
use crate::theme::{self, Icon};

const AVATAR: f32 = 32.0;
/// From the column's left edge to the bubbles of others.
pub const BUBBLE_LEFT: f32 = 43.0;
/// From the column's right edge to your bubbles (room for the sent mark).
pub const BUBBLE_RIGHT: f32 = 41.0;
const PAD_X: f32 = 14.0;
const PAD_Y: f32 = 9.0;
const GROUP_GAP: f32 = 20.0;
const BUBBLE_GAP: f32 = 4.0;
/// Messages further apart than this start a new group.
const GROUP_WINDOW_MS: i64 = 5 * 60 * 1000;
/// Messages further apart than this get a line with the time between.
const SEPARATOR_MS: i64 = 60 * 60 * 1000;
/// Teams' six reactions, in its order; the toolbar shows the first four.
const QUICK: [&str; 6] = ["like", "heart", "laugh", "surprised", "sad", "angry"];

pub fn list(ui: &mut Ui, state: &mut State, chat: &Chat, messages: &[Message], column: Rect) {
    let me = state.me.mri.clone();
    let last_mine = messages.iter().rposition(|m| m.from == me && m.is_bubble());
    let mut previous: Option<&Message> = None;
    for (index, message) in messages.iter().enumerate() {
        // Teams leaves out the messages you deleted.
        if message.from == me && message.body == Body::Deleted {
            continue;
        }
        let separated = previous.is_none_or(|p| !widgets::same_day(p.time, message.time) || message.time - p.time > SEPARATOR_MS);
        if separated {
            separator(ui, column, message.time);
        }
        if !message.is_bubble() {
            system_line(ui, chat, message, column);
            previous = Some(message);
            continue;
        }
        let grouped = !separated
            && previous.is_some_and(|p| p.is_bubble() && p.from == message.from && message.time - p.time < GROUP_WINDOW_MS);
        let mine = message.from == me;
        let starts_group = !grouped;
        if starts_group && previous.is_some() && !separated {
            ui.add_space(GROUP_GAP - BUBBLE_GAP);
        }
        bubble(ui, state, chat, message, column, mine, starts_group, Some(index) == last_mine);
        previous = Some(message);
    }
}

fn separator(ui: &mut Ui, column: Rect, time: i64) {
    ui.add_space(20.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    ui.painter().text(
        pos2(column.center().x, rect.center().y),
        Align2::CENTER_CENTER,
        widgets::separator_label(time),
        theme::regular(12.0),
        theme::MUTED,
    );
    ui.add_space(12.0);
}

/// A call or a change to the chat: a small icon and a muted line.
fn system_line(ui: &mut Ui, chat: &Chat, message: &Message, column: Rect) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    let y = rect.center().y;
    let x = column.left() + AVATAR / 2.0;
    let (icon, text, bold) = match &message.body {
        Body::Call(call) => {
            let summary = call.summary(chat.kind == ChatKind::Meeting);
            match summary.split_once(": ") {
                Some((label, duration)) => (Icon::VideoSmall, format!("{label}: "), Some(duration.to_owned())),
                None => (Icon::VideoSmall, summary, None),
            }
        }
        Body::Event(text) => (Icon::People, text.clone(), None),
        _ => return,
    };
    widgets::paint_icon(ui, icon, pos2(x, y), 18.0, theme::MUTED);
    let stamp = ui.painter().text(
        pos2(column.left() + BUBBLE_LEFT, y),
        Align2::LEFT_CENTER,
        widgets::short_stamp(message.time),
        theme::regular(13.0),
        theme::MUTED,
    );
    let label = ui.painter().text(
        pos2(stamp.right() + 14.0, y),
        Align2::LEFT_CENTER,
        text,
        theme::regular(13.0),
        theme::MUTED,
    );
    if let Some(bold) = bold {
        ui.painter()
            .text(pos2(label.right(), y), Align2::LEFT_CENTER, bold, theme::semibold(13.0), theme::TEXT_LIST);
    }
}

#[allow(clippy::too_many_arguments)]
fn bubble(
    ui: &mut Ui,
    state: &mut State,
    chat: &Chat,
    message: &Message,
    column: Rect,
    mine: bool,
    starts_group: bool,
    last_mine: bool,
) {
    let max_width = ((column.width() - BUBBLE_LEFT - BUBBLE_RIGHT) * 0.78).clamp(160.0, 820.0);
    let palette = if mine {
        Palette {
            text: Color32::WHITE,
            link: Color32::WHITE,
        }
    } else {
        Palette {
            text: theme::TEXT,
            link: theme::LINK,
        }
    };
    let deleted = matches!(message.body, Body::Deleted);
    let laid = match &message.body {
        Body::Rich(blocks) if message.files.is_empty() && message.links.is_empty() => {
            Some(text::layout(ui, blocks, max_width - 2.0 * PAD_X, palette))
        }
        Body::Rich(blocks) => {
            // Files shared with the message (images as pictures, others as
            // links) and the previews of its links.
            let mut all = blocks.clone();
            all.extend(message.files.iter().map(file_block));
            all.extend(message.links.iter().cloned().map(crate::html::Block::Card));
            Some(text::layout(ui, &all, max_width - 2.0 * PAD_X, palette))
        }
        _ => None,
    };
    let deleted_galley = deleted.then(|| {
        let mut job = egui::text::LayoutJob::default();
        job.append(
            "This message has been deleted.",
            0.0,
            egui::TextFormat {
                font_id: theme::regular(14.0),
                color: theme::MUTED,
                italics: true,
                ..Default::default()
            },
        );
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    });
    let content = laid
        .as_ref()
        .map(|laid| laid.size)
        .or_else(|| deleted_galley.as_ref().map(|g| g.size()))
        .unwrap_or_default();
    let size = vec2(content.x.max(8.0) + 2.0 * PAD_X, content.y.max(20.0) + 2.0 * PAD_Y);

    let name_height = if starts_group && !mine { 20.0 } else { 0.0 };
    let reactions_height = if message.reactions.is_empty() { 0.0 } else { 30.0 };
    let total = name_height + size.y + reactions_height + BUBBLE_GAP;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), total), Sense::hover());

    let left = if mine { column.right() - BUBBLE_RIGHT - size.x } else { column.left() + BUBBLE_LEFT };
    let bubble = Rect::from_min_size(pos2(left, row.top() + name_height), size);

    if starts_group && !mine {
        let name = match state.users.get(&message.from) {
            Some(user) => user.display_name.clone(),
            None if !message.name.is_empty() => message.name.clone(),
            None => state.name_of(&message.from),
        };
        ui.painter().text(
            pos2(bubble.left(), row.top() + 8.0),
            Align2::LEFT_CENTER,
            &name,
            theme::regular(12.0),
            theme::MUTED,
        );
        let avatar = Rect::from_min_size(pos2(column.left(), bubble.top() + (38.0 - AVATAR) / 2.0), vec2(AVATAR, AVATAR));
        widgets::paint_avatar(ui, avatar, state.picture(&message.from).as_deref(), &message.from, &name);
        let response = ui.interact(avatar, Id::unique(("avatar", &chat.id, &message.id)), Sense::click());
        super::chat::profile_card(state, &response, &message.from);
    }

    let id = Id::unique(("bubble", &chat.id, &message.id));
    let response = ui.interact(bubble, id, Sense::click());
    let fill = if mine { theme::BUBBLE_MINE } else { theme::BUBBLE };
    let fill = if message.delivery == Delivery::Sending { fill.gamma_multiply(0.75) } else { fill };
    ui.painter().rect_filled(bubble, CornerRadius::same(10), fill);
    let origin = bubble.min + vec2(PAD_X, PAD_Y);
    if let Some(laid) = &laid {
        text::paint(ui, laid, origin, id);
    }
    if let Some(galley) = deleted_galley {
        ui.painter().galley(origin, galley, theme::MUTED);
    }
    let response = response.on_hover_text_at_pointer(stamp_tooltip(message));

    // Beside the bubble: "Edited", and the time while under the pointer.
    let mut beside = if mine { bubble.left() - 8.0 } else { bubble.right() + 8.0 };
    let align = if mine { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER };
    let step = |rect: Rect| if mine { rect.left() - 8.0 } else { rect.right() + 8.0 };
    if let Some(edited) = message.edited.filter(|_| !deleted) {
        let label = ui
            .painter()
            .text(pos2(beside, bubble.center().y), align, "Edited", theme::regular(11.0), theme::SUBTLE);
        ui.interact(label, id.with("edited"), Sense::hover())
            .on_hover_text(format!("Edited {}", widgets::separator_label(edited)));
        beside = step(label);
    }
    let forced = ui.ctx().data(|data| data.get_temp::<String>(forced_hover_id())) == Some(message.id.clone());
    if response.hovered() || forced {
        ui.painter().text(
            pos2(beside, bubble.center().y),
            align,
            widgets::time_label(message.time),
            theme::regular(11.0),
            theme::MUTED,
        );
    }

    if mine {
        delivery_mark(ui, message, bubble, last_mine, id);
    }

    if !message.reactions.is_empty() {
        reactions(ui, state, chat, message, bubble, mine);
    }

    if !deleted && message.delivery == Delivery::Sent && !chat.id.starts_with("new:") {
        egui::Popup::context_menu(&response)
            .id(id.with("context"))
            .show(|ui| {
                let action = message_menu(ui, message, mine, true);
                apply(ui, state, chat, message, action);
            });
        toolbar(ui, state, chat, message, bubble, mine, &response, forced);
    }
}

/// A file shared with a message, as a block of its bubble.
fn file_block(file: &crate::model::FileRef) -> crate::html::Block {
    use crate::html::{Block, Span, Style};
    match &file.preview {
        Some(preview) => Block::Image {
            url: preview.url.clone(),
            width: preview.width,
            height: preview.height,
        },
        None => Block::Paragraph(vec![Span {
            text: format!("📎 {}", file.name),
            style: Style {
                link: Some(file.url.clone()),
                ..Default::default()
            },
        }]),
    }
}

fn stamp_tooltip(message: &Message) -> String {
    widgets::separator_label(message.time)
}

/// Sent, sending or failed, beside your newest message (failures beside
/// any).
fn delivery_mark(ui: &mut Ui, message: &Message, bubble: Rect, last_mine: bool, id: Id) {
    let center = pos2(bubble.right() + 13.0, bubble.bottom() - 9.0);
    match message.delivery {
        Delivery::Sent if last_mine => {
            widgets::paint_icon(ui, Icon::Sent, center, 14.0, theme::ACCENT);
            ui.interact(Rect::from_center_size(center, vec2(14.0, 14.0)), id.with("sent"), Sense::hover())
                .on_hover_text("Sent");
        }
        Delivery::Sending => {
            ui.painter().circle_stroke(center, 5.5, Stroke::new(1.2, theme::MUTED));
        }
        Delivery::Failed => {
            ui.painter().circle_filled(center, 7.0, theme::DANGER);
            ui.painter()
                .text(center, Align2::CENTER_CENTER, "!", theme::bold(11.0), Color32::BLACK);
            ui.interact(Rect::from_center_size(center, vec2(14.0, 14.0)), id.with("failed"), Sense::hover())
                .on_hover_text("Failed to send");
        }
        Delivery::Sent => {}
    }
}

fn reactions(ui: &mut Ui, state: &mut State, chat: &Chat, message: &Message, bubble: Rect, mine: bool) {
    let me = state.me.mri.clone();
    let mut pills: Vec<(String, String, usize, bool, String)> = message
        .reactions
        .iter()
        .map(|reaction| {
            let names: Vec<String> = reaction.users.iter().map(|mri| state.name_of(mri)).collect();
            (
                reaction.key.clone(),
                reaction_emoji(&reaction.key),
                reaction.users.len(),
                reaction.users.contains(&me),
                names.join(", "),
            )
        })
        .collect();
    pills.sort_by_key(|pill| std::cmp::Reverse(pill.2));
    let widths: Vec<f32> = pills
        .iter()
        .map(|(_, _, count, _, _)| if *count > 1 { 46.0 } else { 34.0 })
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + 4.0 * pills.len() as f32 + 32.0;
    let mut x = if mine { bubble.right() - total + 12.0 } else { bubble.left() + 12.0 };
    let y = bubble.bottom() + 2.0;
    let mut toggle = None;
    for ((key, emoji, count, reacted, names), width) in pills.iter().zip(widths) {
        let rect = Rect::from_min_size(pos2(x, y), vec2(width, 26.0));
        let response = ui.interact(rect, Id::unique(("reaction", &chat.id, &message.id, key)), Sense::click());
        let (fill, stroke) = if *reacted {
            (theme::REACTION_MINE, Stroke::new(1.0, theme::ACCENT))
        } else if response.hovered() {
            (theme::REACTION_BG, Stroke::new(1.0, theme::BORDER))
        } else {
            (theme::BUBBLE, Stroke::new(1.0, theme::DIVIDER))
        };
        ui.painter()
            .rect(rect, CornerRadius::same(13), fill, stroke, StrokeKind::Inside);
        let label = if *count > 1 { format!("{emoji} {count}") } else { emoji.clone() };
        ui.painter()
            .text(rect.center(), Align2::CENTER_CENTER, label, theme::regular(13.0), theme::TEXT);
        if widgets::named(response, names)
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(names.as_str())
            .clicked()
        {
            toggle = Some(key.clone());
        }
        x += width + 4.0;
    }
    if let Some(key) = toggle {
        state.toggle_reaction(&chat.id, &message.id, &key);
    }
}

/// The menu of a message (its "⋯" and right-click): Reply, Edit, Copy
/// text, Delete, Mark as unread; with the reactions first when
/// right-clicked.
fn message_menu(ui: &mut Ui, message: &Message, mine: bool, reactions: bool) -> Option<MenuAction> {
    ui.set_width(220.0);
    let mut action = None;
    if reactions {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for key in QUICK {
                let (rect, response) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
                if response.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(4), theme::ROW_SELECTED);
                }
                ui.painter()
                    .text(rect.center(), Align2::CENTER_CENTER, reaction_emoji(key), theme::regular(20.0), Color32::WHITE);
                if widgets::named(response, key).clicked() {
                    action = Some(MenuAction::React(key.to_owned()));
                    ui.close();
                }
            }
        });
        ui.separator();
    }
    let mut item = |ui: &mut Ui, icon: Icon, label: &str, pick: MenuAction| {
        if widgets::menu_item(ui, Some(icon), label, theme::TEXT).clicked() {
            action = Some(pick);
            ui.close();
        }
    };
    item(ui, Icon::Reply, "Reply", MenuAction::Reply);
    if mine {
        item(ui, Icon::Edit, "Edit", MenuAction::Edit);
    }
    if matches!(message.body, Body::Rich(_)) {
        item(ui, Icon::Copy, "Copy text", MenuAction::Copy);
    }
    if mine {
        item(ui, Icon::Delete, "Delete", MenuAction::Delete);
    }
    if !mine {
        item(ui, Icon::Unread, "Mark as unread", MenuAction::MarkUnread);
    }
    action
}

/// Does what was picked in a message's menu or toolbar.
fn apply(ui: &Ui, state: &mut State, chat: &Chat, message: &Message, action: Option<MenuAction>) {
    match action {
        Some(MenuAction::React(key)) => state.toggle_reaction(&chat.id, &message.id, &key),
        Some(MenuAction::Reply) => {
            state.reply_to(&chat.id, &message.id);
            ui.memory_mut(|memory| memory.request_focus(Id::unique(("composer", chat.id.as_str()))));
        }
        Some(MenuAction::Copy) => {
            if let Body::Rich(blocks) = &message.body {
                let text: Vec<String> = blocks
                    .iter()
                    .filter(|block| !matches!(block, crate::html::Block::Reply(_)))
                    .map(crate::html::plain_block)
                    .collect();
                ui.ctx().copy_text(text.join("\n"));
            }
        }
        Some(MenuAction::Edit) => state.start_edit(&chat.id, &message.id),
        Some(MenuAction::Delete) => state.delete(&chat.id, &message.id),
        Some(MenuAction::MarkUnread) => state.mark_unread(&chat.id, Some(&message.id)),
        None => {}
    }
}

/// The bar over a bubble under the pointer: four reactions, more of them,
/// Edit for yours, and the message's menu.
#[allow(clippy::too_many_arguments)]
fn toolbar(
    ui: &mut Ui,
    state: &mut State,
    chat: &Chat,
    message: &Message,
    bubble: Rect,
    mine: bool,
    hovered: &egui::Response,
    forced: bool,
) {
    let buttons = 4.0 + 1.0 + if mine { 1.0 } else { 0.0 } + 1.0;
    let width = buttons * 32.0 + 8.0 + 8.0;
    let height = 38.0;
    // At the bubble's top right, as Teams floats it; inside the column.
    let x = if mine { bubble.right() - width } else { (bubble.right() - width + 40.0).max(bubble.left()) };
    let bar = Rect::from_min_size(pos2(x, bubble.top() - height + 6.0), vec2(width, height));
    let menu_id = Id::unique(("message-menu", &chat.id, &message.id));
    let more_id = Id::unique(("message-reactions", &chat.id, &message.id));
    let menu_open = Popup::is_id_open(ui.ctx(), menu_id) || Popup::is_id_open(ui.ctx(), more_id);
    let pointer = ui.ctx().pointer_hover_pos();
    let over_bar = pointer.is_some_and(|p| bar.expand(4.0).contains(p));
    if !(hovered.hovered() || over_bar || menu_open || forced) {
        return;
    }
    let mut menu_action: Option<MenuAction> = None;
    egui::Area::new(Id::unique(("toolbar", &chat.id, &message.id)))
        .order(egui::Order::Foreground)
        .fixed_pos(bar.min)
        .show(ui.ctx(), |ui| {
            ui.painter().rect(
                bar,
                CornerRadius::same(6),
                theme::BUBBLE,
                Stroke::new(1.0, theme::DIVIDER),
                StrokeKind::Inside,
            );
            let mut x = bar.left() + 4.0;
            for key in &QUICK[..4] {
                let rect = Rect::from_min_size(pos2(x, bar.top() + 3.0), vec2(32.0, 32.0));
                let response = ui.interact(rect, Id::unique(("quick", &message.id, *key)), Sense::click());
                let size = if response.hovered() { 22.0 } else { 18.0 };
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    reaction_emoji(key),
                    theme::regular(size),
                    Color32::WHITE,
                );
                if widgets::named(response, key).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    menu_action = Some(MenuAction::React((*key).to_owned()));
                }
                x += 32.0;
            }
            let more = Rect::from_min_size(pos2(x, bar.top() + 3.0), vec2(32.0, 32.0));
            let mut child = ui.new_child(UiBuilder::new().max_rect(more));
            let response = widgets::icon_button(&mut child, Icon::EmojiAdd, 18.0, 32.0, theme::MUTED, "More reactions");
            Popup::menu(&response)
                .id(more_id)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    if let Some(emoji) = widgets::emoji_grid(ui, &message.id) {
                        menu_action = Some(MenuAction::React(reaction_key(emoji)));
                    }
                });
            x += 32.0;
            ui.painter().vline(x + 4.0, (bar.top() + 10.0)..=(bar.bottom() - 10.0), Stroke::new(1.0, theme::DIVIDER));
            x += 8.0;
            if mine {
                let edit = Rect::from_min_size(pos2(x, bar.top() + 3.0), vec2(32.0, 32.0));
                let mut child = ui.new_child(UiBuilder::new().max_rect(edit));
                if widgets::icon_button(&mut child, Icon::Edit, 18.0, 32.0, theme::MUTED, "Edit").clicked() {
                    menu_action = Some(MenuAction::Edit);
                }
                x += 32.0;
            }
            let more = Rect::from_min_size(pos2(x, bar.top() + 3.0), vec2(32.0, 32.0));
            let mut child = ui.new_child(UiBuilder::new().max_rect(more));
            let response = widgets::icon_button(&mut child, Icon::More, 18.0, 32.0, theme::MUTED, "More options");
            Popup::menu(&response)
                .id(menu_id)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    if let Some(action) = message_menu(ui, message, mine, false) {
                        menu_action = Some(action);
                    }
                });
        });
    apply(ui, state, chat, message, menu_action);
}

/// Where the snapshot aid (`RTEAMS_HOVER`) names the message to draw as if
/// the pointer were on it.
pub fn forced_hover_id() -> Id {
    Id::unique("rteams-forced-hover")
}

enum MenuAction {
    React(String),
    Reply,
    Copy,
    Edit,
    Delete,
    MarkUnread,
}
