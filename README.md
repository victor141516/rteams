<p align="center">
  <img src="assets/app/rteams.png" alt="rteams icon" width="128" height="128">
</p>

<h1 align="center">rteams</h1>

<p align="center">
  <strong>A fast, native Microsoft Teams client written in Rust.</strong>
</p>

<p align="center">
  Teams' chat, without a browser engine underneath.
</p>

## Same Teams, Less Weight

The official app is a browser in disguise. rteams draws Teams' chat itself
with [egui](https://www.egui.rs), speaks the same services as
teams.live.com, and opens in a blink. It is made for **personal Microsoft
accounts** (Teams free / Teams for home); **work and school accounts**
(teams.microsoft.com) can sign in too, but that side is new and has not
been tried against a real organization yet.

## Features

- ⚡ Native. egui/eframe (glow), tokio and [fastframe](https://github.com/crmne/fastframe); no Electron, no webview.
- 🎨 Familiar. Teams' dark theme and layout: the app rail (Activity and Chat, with the unread count), the chat list with Favorites and Chats, the Unread / Meeting chats / Unmuted filters, your chat with yourself.
- 🗂️ Chat options from each chat's "⋯" or right-click: mark as read or unread, favorite, mute, hide (until its next message).
- 🆕 New chats (Ctrl+N): look people up by name or email; your chat with them opens if you have one.
- 🟢 Presence on pictures (available, busy, away, offline) and a profile card when you click someone's picture.
- 💬 Chats as Teams draws them: bubbles grouped by sender (yours at the right in Teams' purple), pictures, day and time separators, "Now chatting with …", call and meeting lines ("Meeting ended: 1h 11s"), people joining.
- ✍️ Rich text. Bold, italic, strikethrough, code, quotes, lists, links, mentions and emoji; Skype's `(wave)` emoticons; the composer takes `**bold**`, `_italic_`, `~~strike~~` and `` `code` ``.
- 👍 Reactions: Teams' four from the hover bar, more from its picker or the right-click menu, or toggle any reaction on a message.
- ↩️ Replies with Teams' quote, `@` mentions in group and meeting chats, and "Mark as unread" from a message.
- 🖼️ Images: send them from the composer, by pasting (Ctrl+V) or by dropping them on the window; shared files and images show in the bubbles.
- 🔗 Link previews: the cards Teams attaches show under the message, and your messages get one for their first link.
- ✏️ Edit (or ↑ in an empty composer) and delete your messages, copy any message's text.
- 🔴 Real time over Trouter, Teams' push socket: new and edited messages, typing, read marks from your other devices, with catch-up after reconnecting.
- ✅ Read marks: what you open is marked read, and the "Sent" mark on your newest message.
- 🪟 The window's buttons live in the top bar, as in Teams' desktop app (or keep the system title bar, from your picture's menu).

## Download

Builds for Windows, Linux and macOS (Apple silicon and Intel) come from the
release workflow: pushing a `v*` tag publishes them on GitHub Releases.

- **Windows**: unzip and run `rteams.exe`.
- **Linux**: untar and run `rteams`; `rteams.desktop` and `rteams.png` are included for your launcher.
- **macOS**: unzip and move `Rteams.app` to Applications. The app is ad-hoc signed, so the first time right-click it and choose **Open**.

## Signing In

Press **Sign in with a personal account** (or **with a work or school
account**) and rteams opens Microsoft's sign-in page in your browser with a
code to type there: Microsoft's own sign-in, so passwords, passkeys and
two-step verification all work. rteams signs in as Teams' own native apps
do (the OAuth device code flow for the Teams client), so the browser stays
signed in on its own. An organization can block this kind of sign-in with
its conditional access rules; then only its admins can let rteams in.

Only the refresh token is kept, in your config folder:

| OS | Path |
|---|---|
| Windows | `%APPDATA%\victor141516\rteams\config\account.json` |
| Linux | `~/.config/rteams/account.json` |
| macOS | `~/Library/Application Support/com.victor141516.rteams/account.json` |

"Sign out" in your picture's menu deletes it.

## Building

```sh
cargo run --release
```

Rust 1.98 is pinned in `rust-toolchain.toml` (fastframe needs it). On Linux
install the usual windowing and TLS headers first (`libssl-dev`,
`libxkbcommon-dev`, `libwayland-dev`, `libx11-dev`, `libgl1-mesa-dev`,
`libfontconfig1-dev`).

For development, `RTEAMS_SNAPSHOT=out.png` saves a picture of the window once
the open chat has loaded and exits, without taking the keyboard focus (and
without marking anything read):

```sh
RTEAMS_SNAPSHOT=out.png RTEAMS_CHAT=borja RTEAMS_SIZE=1400x900 cargo run
```

See `src/snapshot.rs` for the other `RTEAMS_*` settings (a draft, a message's
hover bar with `RTEAMS_HOVER=last`, editing with `RTEAMS_SHOW=edit`, the
emoji and your picture's menu).

## Not Yet

Calls and meetings, sending files other than images, group chats you start,
Teams' communities and search beyond the chat list are not in rteams yet.

## Note

rteams is an unofficial client and is not affiliated with Microsoft. It uses
the same services as the teams.live.com tab, with your own account. Noto
Color Emoji (OFL) and Fluent UI System Icons (MIT) are bundled; their
licences are in `assets/`.
