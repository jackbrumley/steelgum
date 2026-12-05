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

## Removed

| Crate | Pulled in by | How |
| --- | --- | --- |
| `blake3` C and assembly | `bevy_asset`, `bevy_animation` | `steelgum-bevy` names `blake3` with its `pure` feature, which Cargo's feature unification applies to every build that includes `steelgum-bevy`. On x86-64 blake3 then uses its Rust SSE2, SSE4.1 and AVX2 intrinsics and drops AVX-512; on aarch64 it uses portable Rust instead of NEON C. `deny.toml` (`bans.features`, `exact`) fails any workspace where `pure` is missing. The `cc` crate is still a build dependency: on x86 the build script still probes the C compiler for AVX-512 flags, but it compiles and links no C. Without a C compiler the probe only warns. Done 2026-12-05 |
| `ring` C and assembly cryptography | `rustls` through `ureq` in `steelgum-update`, for the update check's HTTPS | Jack's direction on 2026-12-05: "remove ring in the updater, keep it strict and use strictness to drive outcomes". `ureq` now builds with `rustls-no-provider` and `rustls-webpki-roots`, and `crates/steelgum-update/src/tls.rs` hands every request the pure-Rust `rustls-rustcrypto` provider (RustCrypto's AES-GCM, ChaCha20-Poly1305, X25519, P-256, P-384, Ed25519 and RSA). Certificates are verified against the compiled-in Mozilla roots in `webpki-roots`; the platform verifier was not used because it binds the Windows and macOS certificate APIs. `deny.toml` bans `ring`, `aws-lc-rs`, `aws-lc-sys` and `aws-lc-fips-sys` in every workspace. `rustls-rustcrypto` is still a pre-release (0.1.0-pre.0) whose README warns against production use. The switch follows Jack's direction despite that warning; move to its stable release when one ships. Tests in `src/tls_tests.rs` pin the provider, the roots and the suites `api.github.com` needs, and run an in-memory TLS 1.3 handshake. `ring` still appears as a `Cargo.lock` entry, because `rustls-webpki` names it in a weak `ring?/alloc` feature, but it is never resolved or built (`cargo tree -i ring` prints nothing). Done 2026-12-05 |

## Approved choices

| Need | Choice | Approved |
| --- | --- | --- |
| Voice codec | `opus-rs`, pure Rust, behind `steelgum-net::voice` so it can be replaced if it fails bit-exact tests; not `libopus` | 2026-12-05 |
| MikkTSpace tangents for normal maps | Steelgum's own safe copy of `bevy_mikktspace` 1.0.0 in `crates/steelgum-model/src/tangents/mikktspace/`, under `#![forbid(unsafe_code)]`. `bevy_mikktspace` is MIT OR Apache-2.0; Steelgum uses it under MIT, whose notice is in `tangents/mikktspace.rs`. The algorithm comes from Morten S. Mikkelsen's C reference under the zlib licence, whose notice stays in every file with the alterations marked. Not `bevy_mikktspace` itself (no Bevy crate in the Bevy-free crates) and not gltf-rs `mikktspace` 0.3, machine-translated `unsafe` code unmaintained since 2022, which `deny.toml` bans. Output is bit-identical to `bevy_mikktspace` on the test surface, the fixtures and the Groundsector models | 2026-12-06 |
