# Notices

## Mero Chat

Mero Chat, Copyright (c) 2026 Amr Hassan, is a fork of
[Whatsapp-rs](https://github.com/Daniel-Geron/Whatsapp-rs), Copyright (c) Daniel Geron,
released under the MIT License. The original licence text is kept in [LICENSE](LICENSE).

The fork renames the application, replaces its icon and its About screen, and adds the
Windows packaging. The interface, the Win32/egui backend, the store, the protocol wiring
and the demo mode come from Whatsapp-rs.

## whatsapp-rust

The WhatsApp multi-device protocol (pairing, Signal end-to-end encryption, history sync,
media) comes from [whatsapp-rust](https://github.com/oxidezap/whatsapp-rust),
Copyright (c) 2025 Joao Lucas de Oliveira Lopes, MIT License.

## Patched crates

`patches/egui-text.rs` and `patches/whatsapp-rust-pdo.rs` are appended by `build.ps1` to
the published `egui` 0.38.0 and `whatsapp-rust` 0.8.0 sources in `vendor/`, as the upstream
project does. Both crates are MIT or MIT/Apache-2.0 licensed.

## No Meta assets

This repository contains no code, logos, wordmarks, images, sounds or fonts from WhatsApp's
applications. The icon in `src/icon.rs` is an original drawing. "WhatsApp" is a trademark of
WhatsApp LLC and is used only to describe which service this client connects to.
