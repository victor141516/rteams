//! The message bodies: Teams sends a small subset of HTML (paragraphs,
//! line breaks, bold, italic, strikethrough, underline, links, quotes,
//! code, lists, mentions, emoji pictures and inline images). This reads it
//! into blocks of styled spans for the interface to lay out.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    pub code: bool,
    pub link: Option<String>,
    /// A mention, with the person's MRI when the message names it.
    pub mention: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Paragraph(Vec<Span>),
    Quote(Vec<Block>),
    Code(String),
    List { ordered: bool, items: Vec<Vec<Span>> },
    Image { url: String, width: f32, height: f32 },
    /// The message a reply answers, as Teams quotes it.
    Reply(Reply),
    /// A link's preview card (from the message's properties, not its HTML).
    Card(LinkCard),
}

/// A link's preview, as the sender's client attached it: the page's
/// title, description and picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkCard {
    pub url: String,
    pub title: String,
    pub description: String,
    /// The picture's address and size.
    pub image: Option<(String, f32, f32)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    /// The quoted message's id.
    pub id: String,
    pub name: String,
    pub mri: String,
    /// When it was written, in milliseconds.
    pub time: i64,
    pub preview: String,
}

/// The blocks of an HTML message body.
pub fn parse(html: &str) -> Vec<Block> {
    let (reply, rest) = take_reply(html);
    let mut parser = Parser::default();
    for token in tokenize(&rest) {
        parser.token(token);
    }
    let mut blocks = parser.finish();
    if let Some(reply) = reply {
        blocks.insert(0, Block::Reply(reply));
    }
    blocks
}

/// Takes out the quote of a reply (`<blockquote itemtype=".../Reply">`).
fn take_reply(html: &str) -> (Option<Reply>, String) {
    let Some(start) = html.find("<blockquote").filter(|&start| {
        html[start..].find('>').is_some_and(|end| html[start..start + end].contains("schema.skype.com/Reply"))
    }) else {
        return (None, html.to_owned());
    };
    let Some(end) = html[start..].find("</blockquote>").map(|end| start + end) else {
        return (None, html.to_owned());
    };
    let mut reply = Reply::default();
    let mut field: Option<&str> = None;
    let mut preview = String::new();
    for token in tokenize(&html[start..end]) {
        match token {
            Token::Open { name, attrs, .. } => {
                let attr = |key: &str| attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
                if name == "blockquote" {
                    reply.id = attr("itemid").unwrap_or_default();
                }
                match attr("itemprop").as_deref() {
                    Some("mri") => {
                        reply.mri = attr("itemid").unwrap_or_default();
                        field = Some("name");
                    }
                    Some("time") => reply.time = attr("itemid").and_then(|t| t.parse().ok()).unwrap_or(0),
                    Some("preview") => field = Some("preview"),
                    _ => {}
                }
            }
            Token::Close(name) if name == "strong" || name == "p" => field = None,
            Token::Close(_) => {}
            Token::Text(text) => match field {
                Some("name") => reply.name.push_str(&text),
                Some("preview") => preview.push_str(&text),
                _ => {}
            },
        }
    }
    reply.preview = preview.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut rest = html[..start].to_owned();
    rest.push_str(&html[end + "</blockquote>".len()..]);
    (Some(reply), rest)
}

/// Plain text with paragraphs on their own lines: the chat list's preview
/// and the copy of a message.
pub fn plain(html: &str) -> String {
    let mut out = String::new();
    for block in parse(html) {
        if !out.is_empty() {
            out.push('\n');
        }
        block_text(&block, &mut out);
    }
    out
}

/// The text of one block, its paragraphs on their own lines.
pub fn plain_block(block: &Block) -> String {
    let mut out = String::new();
    block_text(block, &mut out);
    out
}

fn block_text(block: &Block, out: &mut String) {
    match block {
        Block::Paragraph(spans) => spans.iter().for_each(|span| out.push_str(&span.text)),
        Block::Quote(blocks) => {
            for (index, block) in blocks.iter().enumerate() {
                if index > 0 {
                    out.push('\n');
                }
                block_text(block, out);
            }
        }
        Block::Code(text) => out.push_str(text),
        Block::List { items, .. } => {
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push('\n');
                }
                item.iter().for_each(|span| out.push_str(&span.text));
            }
        }
        Block::Image { .. } => out.push_str("Image"),
        Block::Card(card) => out.push_str(&card.title),
        Block::Reply(_) => {}
    }
}

/// The first web address typed in `text`.
pub fn first_link(text: &str) -> Option<&str> {
    text.match_indices("http").find_map(|(index, _)| {
        let starts_word = text[..index].chars().next_back().is_none_or(|c| c.is_whitespace() || c == '(');
        starts_word.then(|| link_at(&text[index..])).flatten()
    })
}

/// The web address `text` starts with, without the punctuation that ends
/// a sentence after it.
fn link_at(text: &str) -> Option<&str> {
    if !(text.starts_with("https://") || text.starts_with("http://")) {
        return None;
    }
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    let link = text[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '\'', '"']);
    (link.len() > "https://".len()).then_some(link)
}

/// The `links` property of a message whose first link has `card` as its
/// preview, as Teams' web client attaches it.
pub fn links_property(card: &LinkCard) -> String {
    let mut preview = serde_json::json!({"title": card.title, "description": card.description});
    if let Some((url, width, height)) = &card.image {
        preview["previewurl"] = serde_json::json!(url);
        preview["previewmeta"] = serde_json::json!({"height": *height as u32, "width": *width as u32});
    }
    serde_json::json!([{
        "@type": "http://schema.skype.com/HyperLink",
        "itemid": "0",
        "url": card.url,
        "previewenabled": true,
        "preview": preview,
    }])
    .to_string()
}

/// The link previews a message's `links` (or newer `urlpreviews`) property
/// carries.
pub fn link_cards(links: &serde_json::Value, urlpreviews: &serde_json::Value) -> Vec<LinkCard> {
    let list = |value: &serde_json::Value| -> Vec<serde_json::Value> {
        match value {
            serde_json::Value::String(text) => serde_json::from_str::<Vec<serde_json::Value>>(text).unwrap_or_default(),
            serde_json::Value::Array(items) => items.clone(),
            _ => Vec::new(),
        }
    };
    let text = |value: &serde_json::Value| squash(value.as_str().unwrap_or_default());
    let size = |meta: &serde_json::Value, key: &str| meta[key].as_f64().unwrap_or(0.0) as f32;
    let mut cards: Vec<LinkCard> = list(links)
        .iter()
        .filter(|link| link["previewenabled"].as_bool() == Some(true))
        .map(|link| {
            let preview = &link["preview"];
            LinkCard {
                url: text(&link["url"]),
                title: text(&preview["title"]),
                description: text(&preview["description"]),
                image: preview["previewurl"].as_str().filter(|url| url.starts_with("https://")).map(|url| {
                    let meta = &preview["previewmeta"];
                    (url.to_owned(), size(meta, "width"), size(meta, "height"))
                }),
            }
        })
        .collect();
    cards.extend(list(urlpreviews).iter().map(|item| preview_card(&item["value"])));
    cards.retain(|card| !card.url.is_empty() && !card.title.is_empty());
    cards
}

/// A card from the link preview service's answer (`/v1/url/info`).
pub fn preview_card(info: &serde_json::Value) -> LinkCard {
    let text = |key: &str| squash(info[key].as_str().unwrap_or_default());
    LinkCard {
        url: text("url"),
        title: text("title"),
        description: text("description"),
        image: info["thumbnail"].as_str().filter(|url| url.starts_with("https://")).map(|url| {
            let meta = &info["thumbnail_meta"];
            (
                url.to_owned(),
                meta["width"].as_f64().unwrap_or(0.0) as f32,
                meta["height"].as_f64().unwrap_or(0.0) as f32,
            )
        }),
    }
}

/// `text` with its runs of spaces and line breaks made single spaces (pages'
/// titles come indented from their HTML).
fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text as typed, for a message that carries no markup (`Text`): a
/// paragraph per line.
pub fn from_plain(text: &str) -> Vec<Block> {
    text.lines()
        .map(|line| {
            Block::Paragraph(vec![Span {
                text: line.to_owned(),
                style: Style::default(),
            }])
        })
        .collect()
}

/// Skype's emoticon codes, which old and plain messages carry as text.
const EMOTICONS: &[(&str, &str)] = &[
    ("wave", "👋"),
    ("hi", "👋"),
    ("smile", "🙂"),
    ("laugh", "😆"),
    ("d", "😆"),
    ("wink", "😉"),
    ("sad", "🙁"),
    ("cry", "😢"),
    ("surprised", "😮"),
    ("o", "😮"),
    ("angry", "😠"),
    ("cool", "😎"),
    ("tongueout", "😛"),
    ("p", "😛"),
    ("kiss", "😘"),
    ("inlove", "😍"),
    ("heart", "❤️"),
    ("like", "👍"),
    ("y", "👍"),
    ("yes", "👍"),
    ("n", "👎"),
    ("no", "👎"),
    ("clap", "👏"),
    ("party", "🥳"),
    ("rofl", "🤣"),
    ("facepalm", "🤦"),
    ("hug", "🤗"),
    ("think", "🤔"),
    ("blush", "😊"),
    ("sweat", "😅"),
    ("sleepy", "😪"),
    ("tired", "😩"),
    ("worry", "😟"),
    ("devil", "😈"),
    ("angel", "😇"),
    ("puke", "🤮"),
    ("shock", "😱"),
    ("fingerscrossed", "🤞"),
    ("ok", "👌"),
    ("muscle", "💪"),
    ("fire", "🔥"),
    ("star", "⭐"),
    ("sun", "☀️"),
    ("coffee", "☕"),
    ("beer", "🍺"),
    ("cake", "🎂"),
    ("gift", "🎁"),
    ("flower", "🌸"),
];

/// Text with Skype's `(wave)`-style emoticons as the emoji they stand for.
pub fn emoticons(text: &str) -> String {
    if !text.contains('(') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('(') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let found = after.find(')').and_then(|end| {
            let code = after[..end].to_ascii_lowercase();
            EMOTICONS
                .iter()
                .find(|(name, _)| *name == code)
                .map(|(_, emoji)| (*emoji, end))
        });
        match found {
            Some((emoji, end)) => {
                out.push_str(emoji);
                rest = &after[end + 1..];
            }
            None => {
                out.push('(');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Escapes text for the HTML body of a message being sent.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// The body of a message typed in the composer: a paragraph per line, as
/// Teams' own editor sends it, with the Markdown Teams' composer takes
/// (`**bold**`, `*italic*` or `_italic_`, `~~strike~~`, `` `code` ``) and
/// its `(wave)` emoticons as emoji.
pub fn compose(text: &str) -> String {
    compose_with(text, None, &[])
}

/// Someone mentioned in a message: `@name` in the text.
#[derive(Clone, Debug, PartialEq)]
pub struct Mention {
    pub name: String,
    pub mri: String,
}

/// [`compose`], quoting `reply` first and turning each `@name` of
/// `mentions` into Teams' mention (whose ids `mentions_property` lists).
pub fn compose_with(text: &str, reply: Option<&Reply>, mentions: &[Mention]) -> String {
    let lines: Vec<&str> = text.trim_end().lines().collect();
    let mut out = String::new();
    if let Some(reply) = reply {
        out.push_str(&format!(
            "<blockquote itemscope itemtype=\"http://schema.skype.com/Reply\" itemid=\"{id}\"><strong itemprop=\"mri\" itemid=\"{mri}\">{name}</strong><span itemprop=\"time\" itemid=\"{id}\"></span><p itemprop=\"preview\">{preview}</p></blockquote>",
            id = escape(&reply.id),
            mri = escape(&reply.mri),
            name = escape(&reply.name),
            preview = escape(&reply.preview),
        ));
    }
    if lines.is_empty() {
        return out;
    }
    out.push_str("<p>");
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            out.push_str("<br>");
        }
        let mut line = markdown(&emoticons(line));
        for (id, mention) in mentions.iter().enumerate() {
            let typed = format!("@{}", escape(&mention.name));
            let span = format!(
                "<span itemscope itemtype=\"http://schema.skype.com/Mention\" itemid=\"{id}\">{}</span>",
                escape(&mention.name)
            );
            line = line.replacen(&typed, &span, 1);
        }
        out.push_str(&line);
    }
    out.push_str("</p>");
    out
}

/// An image on the media service, as Teams' editor puts it in a message.
pub fn image(url: &str, object: &str, width: u32, height: u32) -> String {
    // Teams shows sent images at most this wide.
    let scale = (360.0 / width.max(1) as f32).min(1.0);
    let (w, h) = ((width as f32 * scale) as u32, (height as f32 * scale) as u32);
    format!(
        "<p><img alt=\"image\" src=\"{url}\" width=\"{w}\" height=\"{h}\" itemscope itemtype=\"http://schema.skype.com/AMSImage\" itemid=\"{object}\" id=\"{object}\"></p>",
        url = escape(url),
        object = escape(object),
    )
}

/// The `mentions` property a message with `mentions` carries.
pub fn mentions_property(mentions: &[Mention]) -> String {
    let list: Vec<serde_json::Value> = mentions
        .iter()
        .enumerate()
        .map(|(id, mention)| {
            serde_json::json!({
                "@type": "http://schema.skype.com/Mention",
                "itemid": id.to_string(),
                "mri": mention.mri,
                "mentionType": "person",
                "displayName": mention.name,
            })
        })
        .collect();
    serde_json::Value::Array(list).to_string()
}

/// One line's inline Markdown as HTML, the rest escaped.
fn markdown(line: &str) -> String {
    const MARKS: [(&str, &str); 5] = [("`", "code"), ("**", "b"), ("~~", "s"), ("*", "i"), ("_", "i")];
    let mut out = String::new();
    let mut rest = line;
    let mut previous: Option<char> = None;
    'outer: while !rest.is_empty() {
        // Web addresses become links, as Teams' editor makes them.
        if previous.is_none_or(|c| c.is_whitespace() || c == '(')
            && let Some(link) = link_at(rest)
        {
            let link_html = escape(link);
            out.push_str(&format!(
                "<a href=\"{link_html}\" rel=\"noreferrer noopener\" title=\"{link_html}\" target=\"_blank\">{link_html}</a>"
            ));
            rest = &rest[link.len()..];
            previous = link.chars().last();
            continue;
        }
        for (mark, tag) in MARKS {
            let Some(after) = rest.strip_prefix(mark) else { continue };
            // A pair: text right after the opening and before the closing,
            // and `_` not inside a word (`snake_case` stays).
            if after.starts_with(char::is_whitespace) || (mark == "_" && previous.is_some_and(char::is_alphanumeric)) {
                continue;
            }
            let Some(end) = after.find(mark).filter(|&end| end > 0) else { continue };
            let inner = &after[..end];
            if inner.ends_with(char::is_whitespace) {
                continue;
            }
            let body = if tag == "code" { escape(inner) } else { markdown(inner) };
            out.push_str(&format!("<{tag}>{body}</{tag}>"));
            rest = &after[end + mark.len()..];
            previous = mark.chars().last();
            continue 'outer;
        }
        let c = rest.chars().next().expect("not empty");
        out.push_str(&escape(&c.to_string()));
        rest = &rest[c.len_utf8()..];
        previous = Some(c);
    }
    out
}

// --- Tokens

#[derive(Debug, PartialEq)]
enum Token {
    Text(String),
    Open { name: String, attrs: Vec<(String, String)>, closed: bool },
    Close(String),
}

fn tokenize(html: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut rest = html;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.find("-->").map_or("", |end| &after[end + 3..]);
            continue;
        }
        if rest.starts_with('<')
            && let Some(end) = tag_end(rest)
        {
            let inner = &rest[1..end];
            rest = &rest[end + 1..];
            if let Some(name) = inner.strip_prefix('/') {
                tokens.push(Token::Close(name.trim().to_ascii_lowercase()));
            } else {
                let closed = inner.ends_with('/');
                let inner = inner.trim_end_matches('/');
                let (name, attrs) = inner.split_once(char::is_whitespace).unwrap_or((inner, ""));
                tokens.push(Token::Open {
                    name: name.to_ascii_lowercase(),
                    attrs: attributes(attrs),
                    closed,
                });
            }
            continue;
        }
        let next = rest[1..].find('<').map_or(rest.len(), |index| index + 1);
        tokens.push(Token::Text(decode(&rest[..next])));
        rest = &rest[next..];
    }
    tokens
}

/// The `>` closing the tag at the start of `text`, outside quotes.
fn tag_end(text: &str) -> Option<usize> {
    let mut quote = None;
    for (index, c) in text.char_indices().skip(1) {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return Some(index),
            (None, '<') => return None,
            _ => {}
        }
    }
    None
}

fn attributes(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let name_end = rest
            .find(|c: char| c == '=' || c.is_whitespace())
            .unwrap_or(rest.len());
        let name = rest[..name_end].to_ascii_lowercase();
        rest = rest[name_end..].trim_start();
        let mut value = String::new();
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            if let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') {
                let body = &after[1..];
                let end = body.find(quote).unwrap_or(body.len());
                value = decode(&body[..end]);
                rest = body.get(end + 1..).unwrap_or("");
            } else {
                let end = after.find(char::is_whitespace).unwrap_or(after.len());
                value = decode(&after[..end]);
                rest = &after[end..];
            }
        }
        if !name.is_empty() {
            out.push((name, value));
        }
        rest = rest.trim_start();
    }
    out
}

/// Decodes the character references Teams writes.
pub fn decode(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest[..rest.len().min(12)].find(';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

// --- Blocks

#[derive(Default)]
struct Parser {
    /// Finished top-level blocks.
    blocks: Vec<Block>,
    /// The quotes being read, innermost last, with their blocks so far.
    quotes: Vec<Vec<Block>>,
    /// The paragraph being read.
    spans: Vec<Span>,
    /// The inline styles in effect, innermost last.
    styles: Vec<(String, Style)>,
    /// Inside `<pre>`: the code being read.
    code: Option<String>,
    /// The list being read and its finished items.
    list: Option<(bool, Vec<Vec<Span>>)>,
    in_item: bool,
    /// Inside a tag whose text is not shown (an emoji's span repeats its
    /// alt text as the picture; `<style>`, `<script>`).
    skip: usize,
    /// The `<ss>` emoticons open, each `true` when drawn as its emoji
    /// (and its `(code)` text skipped).
    emoticons: Vec<bool>,
}

impl Parser {
    fn style(&self) -> Style {
        self.styles.last().map(|(_, style)| style.clone()).unwrap_or_default()
    }

    fn push_text(&mut self, text: &str) {
        if self.skip > 0 {
            return;
        }
        if let Some(code) = self.code.as_mut() {
            code.push_str(text);
            return;
        }
        // Whitespace collapses as in HTML; the line breaks are tags.
        let mut collapsed = String::with_capacity(text.len());
        let mut space = self
            .spans
            .last()
            .is_none_or(|span| span.text.ends_with(char::is_whitespace) || span.text.ends_with('\n'));
        for c in text.chars() {
            if c.is_whitespace() && c != '\u{a0}' {
                if !space {
                    collapsed.push(' ');
                    space = true;
                }
            } else {
                collapsed.push(c);
                space = false;
            }
        }
        if collapsed.is_empty() {
            return;
        }
        let style = self.style();
        match self.spans.last_mut() {
            Some(last) if last.style == style => last.text.push_str(&collapsed),
            _ => self.spans.push(Span { text: collapsed, style }),
        }
    }

    fn line_break(&mut self) {
        if self.code.is_some() {
            self.push_text("\n");
            return;
        }
        let style = self.style();
        match self.spans.last_mut() {
            Some(last) if last.style == style => last.text.push('\n'),
            _ => self.spans.push(Span {
                text: "\n".into(),
                style,
            }),
        }
    }

    fn emit(&mut self, block: Block) {
        match self.quotes.last_mut() {
            Some(quote) => quote.push(block),
            None => self.blocks.push(block),
        }
    }

    /// Ends the paragraph being read, if it has any text.
    fn flush(&mut self) {
        let mut spans = std::mem::take(&mut self.spans);
        // Trailing spaces and breaks of the paragraph go.
        while let Some(last) = spans.last_mut() {
            let trimmed = last.text.trim_end_matches([' ', '\n']).len();
            last.text.truncate(trimmed);
            if last.text.is_empty() {
                spans.pop();
            } else {
                break;
            }
        }
        if let Some(first) = spans.first_mut() {
            let start = first.text.len() - first.text.trim_start_matches([' ', '\n']).len();
            first.text.drain(..start);
        }
        if spans.iter().all(|span| span.text.is_empty()) {
            return;
        }
        if self.in_item
            && let Some((_, items)) = self.list.as_mut()
        {
            match items.last_mut() {
                Some(item) => item.extend(spans),
                None => items.push(spans),
            }
            return;
        }
        self.emit(Block::Paragraph(spans));
    }

    fn open(&mut self, name: &str, attrs: &[(String, String)], closed: bool) {
        let attr = |key: &str| attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        let itemtype = attr("itemtype").unwrap_or_default();
        match name {
            "br" => self.line_break(),
            "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.flush(),
            "blockquote" => {
                self.flush();
                self.quotes.push(Vec::new());
            }
            "pre" => {
                self.flush();
                self.code = Some(String::new());
            }
            "ul" | "ol" => {
                self.flush();
                self.list = Some((name == "ol", Vec::new()));
            }
            "li" => {
                self.flush();
                if let Some((_, items)) = self.list.as_mut() {
                    items.push(Vec::new());
                }
                self.in_item = true;
            }
            "img" => {
                if itemtype.ends_with("/Emoji") || attr("class").is_some_and(|c| c.contains("emoji")) {
                    if let Some(alt) = attr("alt") {
                        let skip = std::mem::take(&mut self.skip);
                        self.push_text(alt);
                        self.skip = skip;
                    }
                } else if let Some(src) = attr("src").filter(|src| src.starts_with("https://")) {
                    self.flush();
                    let number = |key: &str| attr(key).and_then(|v| v.trim_end_matches("px").parse::<f32>().ok());
                    self.emit(Block::Image {
                        url: src.to_owned(),
                        width: number("width").unwrap_or(0.0),
                        height: number("height").unwrap_or(0.0),
                    });
                }
            }
            "style" | "script" | "title" => {
                if !closed {
                    self.skip += 1;
                }
            }
            // Skype's emoticons: `<ss type="wave">(wave)</ss>`.
            "ss" if !closed => {
                let emoji = attr("type").and_then(|code| {
                    let code = code.to_ascii_lowercase();
                    EMOTICONS.iter().find(|(name, _)| *name == code).map(|(_, emoji)| *emoji)
                });
                if let Some(emoji) = emoji {
                    self.push_text(emoji);
                    self.skip += 1;
                }
                self.emoticons.push(emoji.is_some());
            }
            _ if closed => {}
            _ => {
                let mut style = self.style();
                match name {
                    "b" | "strong" => style.bold = true,
                    "i" | "em" => style.italic = true,
                    "s" | "strike" | "del" => style.strike = true,
                    "u" | "ins" => style.underline = true,
                    "code" => style.code = true,
                    "a" => style.link = attr("href").map(str::to_owned),
                    "span" if itemtype.ends_with("/Mention") => style.mention = true,
                    "span" if attr("class").is_some_and(|class| class.contains("emoticon")) => {
                        // The picture inside carries the emoji; the span's
                        // own text repeats it as a shortcode.
                        self.styles.push((name.to_owned(), style));
                        self.skip += 1;
                        return;
                    }
                    _ => {}
                }
                self.styles.push((name.to_owned(), style));
            }
        }
    }

    fn close(&mut self, name: &str) {
        match name {
            "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => self.flush(),
            "blockquote" => {
                self.flush();
                if let Some(blocks) = self.quotes.pop()
                    && !blocks.is_empty()
                {
                    self.emit(Block::Quote(blocks));
                }
            }
            "pre" => {
                if let Some(code) = self.code.take() {
                    self.emit(Block::Code(code.trim_matches('\n').to_owned()));
                }
            }
            "li" => {
                self.flush();
                self.in_item = false;
            }
            "ul" | "ol" => {
                self.flush();
                self.in_item = false;
                if let Some((ordered, items)) = self.list.take() {
                    let items: Vec<Vec<Span>> = items.into_iter().filter(|item| !item.is_empty()).collect();
                    if !items.is_empty() {
                        self.emit(Block::List { ordered, items });
                    }
                }
            }
            "style" | "script" | "title" => self.skip = self.skip.saturating_sub(1),
            "ss" => {
                if self.emoticons.pop() == Some(true) {
                    self.skip = self.skip.saturating_sub(1);
                }
            }
            _ => {
                if let Some(index) = self.styles.iter().rposition(|(open, _)| open == name) {
                    let (_, style) = &self.styles[index];
                    let skipped = name == "span" && self.skip > 0 && !style.mention && index == self.styles.len() - 1;
                    self.styles.truncate(index);
                    if skipped {
                        self.skip -= 1;
                    }
                }
            }
        }
    }

    fn token(&mut self, token: Token) {
        match token {
            Token::Text(text) => self.push_text(&text),
            Token::Open { name, attrs, closed } => self.open(&name, &attrs, closed),
            Token::Close(name) => self.close(&name),
        }
    }

    fn finish(mut self) -> Vec<Block> {
        if let Some(code) = self.code.take() {
            self.emit(Block::Code(code));
        }
        self.close("ul");
        self.flush();
        while let Some(blocks) = self.quotes.pop() {
            if !blocks.is_empty() {
                self.emit(Block::Quote(blocks));
            }
        }
        self.blocks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .map(|block| {
                let mut out = String::new();
                block_text(block, &mut out);
                out
            })
            .collect()
    }

    #[test]
    fn paragraphs_breaks_and_entities() {
        let blocks = parse("<p>Hola&nbsp;&amp; adiós<br>segunda</p><p>  otra   línea </p>");
        assert_eq!(text(&blocks), ["Hola\u{a0}& adiós\nsegunda", "otra línea"]);
    }

    #[test]
    fn styles_links_and_mentions() {
        let blocks = parse(
            r#"<p><b>neg</b> <i>cur</i> <a href="https://x.y">link</a> <span itemtype="http://schema.skype.com/Mention" itemid="0">Ana</span></p>"#,
        );
        let Block::Paragraph(spans) = &blocks[0] else { panic!("{blocks:?}") };
        assert!(spans[0].style.bold);
        assert!(spans.iter().any(|s| s.text == "cur" && s.style.italic));
        assert!(spans.iter().any(|s| s.text == "link" && s.style.link.as_deref() == Some("https://x.y")));
        assert!(spans.iter().any(|s| s.text == "Ana" && s.style.mention));
    }

    #[test]
    fn emoji_pictures_become_their_character() {
        let blocks = parse(
            r#"<p>ok <span class="animated-emoticon-50-cool" title="Cool" type="(cool)"><img itemscope itemtype="http://schema.skype.com/Emoji" itemid="cool" src="https://statics/cool.png" alt="😎" style="width:20px"></span> fin</p>"#,
        );
        assert_eq!(text(&blocks), ["ok 😎 fin"]);
    }

    #[test]
    fn quotes_code_lists_and_images() {
        let blocks = parse(
            r#"<blockquote><p>citado</p></blockquote><pre>let x = 1;
x</pre><ul><li>uno</li><li>dos</li></ul><p><img itemtype="http://schema.skype.com/AMSImage" src="https://api.asm.skype.com/v1/objects/0-x/views/imgo" width="200" height="100"></p>"#,
        );
        assert!(matches!(&blocks[0], Block::Quote(inner) if inner.len() == 1));
        assert_eq!(blocks[1], Block::Code("let x = 1;\nx".into()));
        assert!(matches!(&blocks[2], Block::List { ordered: false, items } if items.len() == 2));
        assert!(matches!(&blocks[3], Block::Image { width, .. } if *width == 200.0));
    }

    #[test]
    fn replies_round_trip() {
        let reply = Reply {
            id: "1797704110188".into(),
            name: "Victor Fernandez".into(),
            mri: "8:victor141516".into(),
            time: 1_797_704_110_188,
            preview: "Mensaje original".into(),
        };
        let mention = Mention { name: "Ana Pérez".into(), mri: "8:ana".into() };
        let html = compose_with("hola @Ana Pérez", Some(&reply), std::slice::from_ref(&mention));
        let blocks = parse(&html);
        assert_eq!(blocks[0], Block::Reply(reply));
        let Block::Paragraph(spans) = &blocks[1] else { panic!("{blocks:?}") };
        assert!(spans.iter().any(|s| s.text == "Ana Pérez" && s.style.mention));
        assert!(mentions_property(&[mention]).contains("\"mri\":\"8:ana\""));
    }

    #[test]
    fn skype_emoticons_become_emoji() {
        assert_eq!(emoticons("(wave) hola (like)"), "👋 hola 👍");
        assert_eq!(emoticons("(unknown) (no cierra"), "(unknown) (no cierra");
        assert_eq!(emoticons("f(x) = (y)"), "f(x) = 👍");
        assert_eq!(plain(r#"<ss type="wave">(wave)</ss> y <ss type="raro">(raro)</ss>"#), "👋 y (raro)");
    }

    #[test]
    fn composing_escapes_and_breaks_lines() {
        assert_eq!(compose("a < b\nc & d\n"), "<p>a &lt; b<br>c &amp; d</p>");
        assert_eq!(plain(&compose("x\ny")), "x\ny");
        assert_eq!(
            compose("**negrita** y _cursiva_ ~~no~~ `a<b` * suelto 2*3"),
            "<p><b>negrita</b> y <i>cursiva</i> <s>no</s> <code>a&lt;b</code> * suelto 2*3</p>"
        );
        assert_eq!(compose("**_ambas_**"), "<p><b><i>ambas</i></b></p>");
        assert_eq!(compose("mi_variable_larga"), "<p>mi_variable_larga</p>");
        assert_eq!(compose("hola (wave)"), "<p>hola 👋</p>");
    }

    #[test]
    fn links_become_anchors_and_cards() {
        // Underscores in an address are not italics, and the sentence's
        // full stop stays out of it.
        assert_eq!(
            compose("mira https://x.y/a_b_c."),
            "<p>mira <a href=\"https://x.y/a_b_c\" rel=\"noreferrer noopener\" title=\"https://x.y/a_b_c\" target=\"_blank\">https://x.y/a_b_c</a>.</p>"
        );
        assert_eq!(first_link("ver (https://a.b/c) y https://d.e"), Some("https://a.b/c"));
        assert_eq!(first_link("nohttps://a.b ni http://"), None);

        // What rteams attaches reads back as the same card.
        let card = LinkCard {
            url: "https://github.com/victor141516".into(),
            title: "victor141516 - Overview".into(),
            description: "185 repositories".into(),
            image: Some(("https://urlp.asm.skype.com/v1/url/image/Thumbnail?url=x".into(), 240.0, 240.0)),
        };
        let links = serde_json::Value::String(links_property(&card));
        assert_eq!(link_cards(&links, &serde_json::Value::Null), vec![card]);
        // Previews turned off by the sender are left out.
        let off = serde_json::json!([{"url": "https://a.b", "previewenabled": false, "preview": {"title": "A"}}]);
        assert!(link_cards(&off, &serde_json::Value::Null).is_empty());
    }
}
