# Native dependencies

Steelgum is pure Rust unless there is a really good reason not to. Every
dependency that compiles or links C, C++ or assembly, or binds a native
system library, is listed here with its reason. A new entry needs Jack's
explicit approval, recorded with its date in the **Approved** column.

Check a change with `cargo tree --locked -e normal` in each workspace and look
for `-sys` crates and crates built with `cc` or `cmake`. Prefer a pure-Rust
alternative when one is mature enough.

## Operating system and driver bindings

These load or link libraries that the operating system or GPU driver
provides. No pure-Rust replacement exists, because the library is the
platform's interface.

| Crate | Pulled in by | Why | Approved |
| --- | --- | --- | --- |
| `ash`, `libloading` | `wgpu-hal`, GPUI | Load the Vulkan loader at run time to reach the GPU driver | 2026-12-05 |
| `renderdoc-sys` | `wgpu-hal` | RenderDoc capture API declarations, loaded only when RenderDoc is attached | 2026-12-05 |
| `wayland-sys` | `winit`, GPUI (`ashpd`, `smithay-client-toolkit`) | The Wayland display protocol on Linux | 2026-12-05 |
| `alsa`, `alsa-sys` | `cpal` through `rodio` and `bevy_audio` | Linux audio output | 2026-12-05 |
| `yeslogic-fontconfig-sys` | GPUI's `zed-font-kit` | Find system fonts on Linux | 2026-12-05 |
| `freetype-sys` | GPUI's `zed-font-kit` | Rasterise fonts on Linux | 2026-12-05 |

## Replaceable with pure Rust

| Crate | Pulled in by | Why it is native | Pure-Rust option |
| --- | --- | --- | --- |
| `ring` | `rustls` through `ureq` in `steelgum-update` | C and assembly cryptography for HTTPS | `rustls` with a RustCrypto provider (`rustls-rustcrypto`); Jack approved the replacement on 2026-12-05 |
| `blake3` | `bevy_animation` and other Bevy crates | Optional C and assembly SIMD paths | Its pure-Rust mode, if it has one; Jack approved switching on 2026-12-05 |

## Approved choices

| Need | Choice | Approved |
| --- | --- | --- |
| Voice codec | `opus-rs`, pure Rust, behind `steelgum-net::voice` so it can be replaced if it fails bit-exact tests; not `libopus` | 2026-12-05 |
