<div align="center">
  <img src="docs/mero-chat-icon.png" alt="Mero Chat" width="96">
  <h1>Mero Chat</h1>
  <p><strong>A fast, native WhatsApp client for Windows, written in Rust.</strong></p>
  <p>No Electron, no WebView, no browser engine, no GPU driver: one small <code>mero-chat.exe</code> that links to your phone the way WhatsApp Web does.</p>
</div>

> [!WARNING]
> **Unofficial.** Mero Chat is not made, endorsed or supported by WhatsApp or Meta, and it is not affiliated with them. WhatsApp's Terms of Service do not allow unofficial clients, so using one may get your number restricted or banned. Use it at your own risk, and never test it with a number you cannot afford to lose.

## What it is

Mero Chat is a native Windows desktop client for WhatsApp. It pairs with your phone as a linked device, the same way WhatsApp Web does, and everything is end-to-end encrypted between your phone, your contacts and this computer. Messages are stored only on your PC, in `%APPDATA%\MeroChat`.

The window is the familiar two-pane layout: your chats on the left with search, unread counts and last-message previews, the open conversation on the right with its bubbles, ticks, date separators and composer, and the side rail for chats, calls, status and settings.

## Install

`MeroChat-Setup-<version>.exe` or `MeroChat-<version>.msi` from the releases page. It installs for the current user, so it needs no administrator rights.

## Portable

`MeroChat-<version>-portable.zip` runs from any folder with no installer and no admin. Unzip it anywhere and keep `portable.txt` beside `mero-chat.exe`: everything the app saves, chats, media and the linked-device session, goes in a `data` folder next to the exe instead of `%APPDATA%\MeroChat`. Move the whole folder, to a USB stick or another PC, and it opens with the session intact. Delete the folder and nothing is left behind: a portable copy never adds itself to Windows' startup list and never registers the URL protocol. Without `portable.txt` (or a `data` folder beside the exe) the app uses `%APPDATA%\MeroChat`, as the installed copy does.

## Build from source

Needs Rust and the MSVC C++ build tools:

```powershell
.\build.ps1 -Command build       # target\release\mero-chat.exe
.\build.ps1 -Command build -Dist # smaller, fully optimised
```

`build.ps1` first makes `vendor\` from two published crates with the small patches in `patches\`, then builds.

## Licence and attribution

MIT. Mero Chat is a fork of [Whatsapp-rs](https://github.com/Daniel-Geron/Whatsapp-rs) by Daniel Geron (MIT), which is where the interface, the Windows backend and most of this code come from. The WhatsApp protocol (pairing, Signal encryption, history sync, media) comes from [whatsapp-rust](https://github.com/oxidezap/whatsapp-rust) (MIT). See [NOTICE.md](NOTICE.md) and [LICENSE](LICENSE).

The app icon is an original drawing generated in code: a green tile, a white chat bubble and a green M. No WhatsApp logos, wordmarks, images, sounds or other assets are included, and "WhatsApp" appears here only to say which service this client connects to. WhatsApp is a trademark of WhatsApp LLC.
