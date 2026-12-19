//! Lays out a message's blocks (paragraphs, quotes, code, lists, images)
//! inside a bubble, measuring first so the bubble can be painted behind.

use std::ops::Range;
use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, CornerRadius, CursorIcon, Galley, Id, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};

use crate::html::{Block, Span};
use crate::theme;

const LINE_GAP: f32 = 6.0;
const IMAGE_MAX: f32 = 320.0;

pub struct Laid {
    items: Vec<Item>,
    pub size: Vec2,
}

enum Item {
    Text {
        offset: Vec2,
        galley: Arc<Galley>,
        /// Character ranges of the galley that are links, and where to.
        links: Vec<(Range<usize>, String)>,
    },
    Fill { rect: Rect, color: Color32 },
    /// A picture, showing the `uv` part of it (all of it but in link
    /// cards, which crop it to fill their corner).
    Image { rect: Rect, url: String, uv: Rect },
    /// An area that opens `url` when clicked (a link's card).
    Link { rect: Rect, url: String },
}

/// The colours the text takes in a bubble.
#[derive(Clone, Copy)]
pub struct Palette {
    pub text: Color32,
    pub link: Color32,
}

pub fn layout(ui: &Ui, blocks: &[Block], max_width: f32, palette: Palette) -> Laid {
    let mut laid = Laid {
        items: Vec::new(),
        size: Vec2::ZERO,
    };
    let mut y = 0.0;
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 {
            y += LINE_GAP;
        }
        y = block_layout(ui, block, 0.0, y, max_width, palette, &mut laid);
    }
    laid.size.y = y;
    laid
}

fn block_layout(ui: &Ui, block: &Block, x: f32, y: f32, max_width: f32, palette: Palette, laid: &mut Laid) -> f32 {
    match block {
        Block::Paragraph(spans) => paragraph(ui, spans, x, y, max_width - x, palette, laid),
        Block::Quote(blocks) => {
            let top = y;
            let mut y = y;
            for (index, inner) in blocks.iter().enumerate() {
                if index > 0 {
                    y += LINE_GAP;
                }
                y = block_layout(ui, inner, x + 14.0, y, max_width, palette, laid);
            }
            laid.items.push(Item::Fill {
                rect: Rect::from_min_max(pos2(x, top), pos2(x + 3.0, y)),
                color: theme::QUOTE_BAR,
            });
            y
        }
        Block::Code(code) => {
            let galley = ui.painter().layout(
                code.clone(),
                theme::mono(13.0),
                palette.text,
                (max_width - x - 20.0).max(40.0),
            );
            let size = galley.size() + vec2(20.0, 16.0);
            let rect = Rect::from_min_size(pos2(x, y), size);
            laid.items.push(Item::Fill {
                rect,
                color: theme::CODE_BG,
            });
            laid.items.push(Item::Text {
                offset: vec2(x + 10.0, y + 8.0),
                galley,
                links: Vec::new(),
            });
            laid.size.x = laid.size.x.max(rect.right());
            rect.bottom()
        }
        Block::List { ordered, items } => {
            let mut y = y;
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    y += 2.0;
                }
                let marker = if *ordered { format!("{}.", index + 1) } else { "•".into() };
                let galley = ui.painter().layout_no_wrap(marker, theme::regular(14.0), palette.text);
                laid.items.push(Item::Text {
                    offset: vec2(x + 6.0, y),
                    galley,
                    links: Vec::new(),
                });
                y = paragraph(ui, item, x + 24.0, y, max_width - x - 24.0, palette, laid);
            }
            y
        }
        Block::Reply(reply) => {
            // Teams' quote: a dark card with a bar, who and when, and the
            // start of the message.
            let inner = (max_width - x - 26.0).max(80.0);
            let header = ui.painter().layout(
                format!("{}  {}", reply.name, super::widgets::short_date_time(reply.time)),
                theme::regular(12.0),
                theme::TEXT_LIST,
                inner,
            );
            let preview = ui.painter().layout(
                ellipsize(&reply.preview, 160),
                theme::regular(14.0),
                theme::TEXT,
                inner,
            );
            let width = header.size().x.max(preview.size().x) + 26.0;
            let rect = Rect::from_min_size(pos2(x, y), vec2(width, header.size().y + preview.size().y + 16.0));
            laid.items.push(Item::Fill {
                rect,
                color: theme::QUOTE_BG,
            });
            laid.items.push(Item::Fill {
                rect: Rect::from_min_size(rect.min + vec2(6.0, 6.0), vec2(3.0, rect.height() - 12.0)),
                color: theme::QUOTE_BAR,
            });
            let header_height = header.size().y;
            laid.items.push(Item::Text {
                offset: vec2(x + 18.0, y + 6.0),
                galley: header,
                links: Vec::new(),
            });
            laid.items.push(Item::Text {
                offset: vec2(x + 18.0, y + 8.0 + header_height),
                galley: preview,
                links: Vec::new(),
            });
            laid.size.x = laid.size.x.max(rect.right());
            rect.bottom()
        }
        Block::Card(card) => {
            // Teams' link card: the picture at the left, then the title,
            // the description and the site.
            const HEIGHT: f32 = 104.0;
            const PICTURE: f32 = 130.0;
            let width = (max_width - x).min(440.0);
            let rect = Rect::from_min_size(pos2(x, y), vec2(width, HEIGHT));
            laid.items.push(Item::Fill {
                rect,
                color: theme::LINK_CARD,
            });
            let mut left = x + 12.0;
            if let Some((url, w, h)) = &card.image {
                laid.items.push(Item::Image {
                    rect: Rect::from_min_size(rect.min, vec2(PICTURE, HEIGHT)),
                    url: url.clone(),
                    uv: cover(*w, *h, PICTURE / HEIGHT),
                });
                left = x + PICTURE + 12.0;
            }
            let text_width = (rect.right() - left - 12.0).max(40.0);
            let title = clipped(ui, &card.title, theme::semibold(14.0), theme::TEXT, text_width, 1);
            let description = clipped(ui, &card.description, theme::regular(12.0), theme::TEXT, text_width, 2);
            let site = card.url.split("://").nth(1).and_then(|rest| rest.split('/').next()).unwrap_or_default();
            let site = clipped(ui, site.trim_start_matches("www."), theme::regular(12.0), theme::MUTED, text_width, 1);
            let title_height = title.size().y;
            laid.items.push(Item::Text {
                offset: vec2(left, y + 12.0),
                galley: title,
                links: Vec::new(),
            });
            laid.items.push(Item::Text {
                offset: vec2(left, y + 16.0 + title_height),
                galley: description,
                links: Vec::new(),
            });
            laid.items.push(Item::Text {
                offset: vec2(left, rect.bottom() - 12.0 - site.size().y),
                galley: site,
                links: Vec::new(),
            });
            laid.items.push(Item::Link {
                rect,
                url: card.url.clone(),
            });
            laid.size.x = laid.size.x.max(rect.right());
            rect.bottom()
        }
        Block::Image { url, width, height } => {
            let (w, h) = if *width > 0.0 && *height > 0.0 {
                let scale = (IMAGE_MAX / width.max(*height)).min(1.0).min((max_width - x) / width);
                (width * scale, height * scale)
            } else {
                (IMAGE_MAX.min(max_width - x), IMAGE_MAX * 0.6)
            };
            let rect = Rect::from_min_size(pos2(x, y), vec2(w, h));
            laid.items.push(Item::Image {
                rect,
                url: url.clone(),
                uv: Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            });
            laid.size.x = laid.size.x.max(rect.right());
            rect.bottom()
        }
    }
}

/// The part of a `width`×`height` picture that fills a box of `aspect`
/// (width over height) without stretching it.
fn cover(width: f32, height: f32, aspect: f32) -> Rect {
    if width <= 0.0 || height <= 0.0 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let picture = width / height;
    if picture > aspect {
        let keep = aspect / picture;
        Rect::from_min_max(pos2((1.0 - keep) / 2.0, 0.0), pos2((1.0 + keep) / 2.0, 1.0))
    } else {
        let keep = picture / aspect;
        Rect::from_min_max(pos2(0.0, (1.0 - keep) / 2.0), pos2(1.0, (1.0 + keep) / 2.0))
    }
}

/// `text` in at most `rows` lines of `width`, ending in "…" when cut.
fn clipped(ui: &Ui, text: &str, font: egui::FontId, color: Color32, width: f32, rows: usize) -> Arc<Galley> {
    let mut job = LayoutJob::simple(text.to_owned(), font, color, width);
    job.wrap.max_rows = rows;
    job.wrap.overflow_character = Some('…');
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

/// `text` cut to `max` characters with an ellipsis.
fn ellipsize(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    text.chars().take(max).collect::<String>() + "…"
}

fn paragraph(ui: &Ui, spans: &[Span], x: f32, y: f32, width: f32, palette: Palette, laid: &mut Laid) -> f32 {
    let mut job = LayoutJob {
        wrap: egui::text::TextWrapping::wrap_at_width(width.max(40.0)),
        ..Default::default()
    };
    let mut links = Vec::new();
    let mut chars = 0;
    for span in spans {
        let style = &span.style;
        let font = if style.code {
            theme::mono(13.0)
        } else if style.bold || style.mention {
            theme::semibold(14.0)
        } else {
            theme::regular(14.0)
        };
        let color = if style.mention {
            theme::MENTION
        } else if style.link.is_some() {
            palette.link
        } else {
            palette.text
        };
        let format = TextFormat {
            font_id: font,
            color,
            italics: style.italic,
            underline: if style.underline || style.link.is_some() {
                Stroke::new(1.0, color)
            } else {
                Stroke::NONE
            },
            strikethrough: if style.strike { Stroke::new(1.0, color) } else { Stroke::NONE },
            background: if style.code { theme::CODE_BG } else { Color32::TRANSPARENT },
            line_height: Some(20.0),
            ..Default::default()
        };
        let count = span.text.chars().count();
        if let Some(link) = &style.link {
            links.push((chars..chars + count, link.clone()));
        }
        chars += count;
        job.append(&span.text, 0.0, format);
    }
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let size = galley.size();
    laid.items.push(Item::Text {
        offset: vec2(x, y),
        galley,
        links,
    });
    laid.size.x = laid.size.x.max(x + size.x);
    y + size.y
}

/// Paints the laid-out text at `origin`, with clickable links.
pub fn paint(ui: &mut Ui, laid: &Laid, origin: egui::Pos2, id: Id) {
    for (index, item) in laid.items.iter().enumerate() {
        match item {
            Item::Fill { rect, color } => {
                ui.painter()
                    .rect_filled(rect.translate(origin.to_vec2()), CornerRadius::same(4), *color);
            }
            Item::Link { rect, url } => {
                let response = ui
                    .interact(rect.translate(origin.to_vec2()), id.with(index), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(url.as_str());
                if response.clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            }
            Item::Image { rect, url, uv } => {
                let rect = rect.translate(origin.to_vec2());
                ui.put(
                    rect,
                    egui::Image::new(url.as_str())
                        .uv(*uv)
                        .corner_radius(6.0)
                        .maintain_aspect_ratio(false)
                        .fit_to_exact_size(rect.size())
                        .show_loading_spinner(true),
                );
            }
            Item::Text { offset, galley, links } => {
                let pos = origin + *offset;
                ui.painter().galley(pos, galley.clone(), theme::TEXT);
                if links.is_empty() {
                    continue;
                }
                let rect = Rect::from_min_size(pos, galley.size());
                let response = ui.interact(rect, id.with(index), Sense::click());
                let Some(pointer) = response.hover_pos() else { continue };
                let cursor = galley.cursor_from_pos(pointer - pos);
                let hit = links
                    .iter()
                    .find(|(range, _)| range.contains(&cursor.index.0))
                    .map(|(_, url)| url.clone());
                if let Some(url) = hit {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    if response.clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    }
                }
            }
        }
    }
}
