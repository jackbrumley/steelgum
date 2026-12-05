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
| `ring` | `rustls` through `ureq` in `steelgum-update` | C and assembly cryptography for HTTPS | Still present: no pure-Rust provider is ready for production (see below). Jack approved the replacement on 2026-12-05 |

### Why `ring` stays (checked 2026-12-05)

The updater makes one HTTPS request, to `api.github.com`. Its chain today is
all ECDSA (`*.github.com` P-256, Sectigo DV E36, Sectigo Root E46, USERTrust
ECC) over TLS 1.3 with X25519. The pure-Rust rustls providers on crates.io:

| Provider | State | Verdict |
| --- | --- | --- |
| `rustls-rustcrypto` 0.1.0-pre.0 (RustCrypto organisation) | No stable release. Its README says "USE THIS AT YOUR OWN RISK! DO NOT USE THIS IN PRODUCTION". Builds on pre-release RustCrypto crates (`rsa` 0.10, `p256` 0.14, `digest` 0.11) | Not ready |
| `rustls-pure` 0.15.6 | First published 2026-10-22, one maintainer, about 5,000 downloads, unaudited. TLS 1.3 only, no RSA signature verification, so it fails on any chain with an RSA signature | Not ready; GitHub moving to an RSA certificate would break the updater |
| `rustls-graviola` 0.4.6 (by the rustls author) | Needs no C compiler, but its core is formally verified assembly from s2n-bignum in Rust `asm!`. x86-64 needs AVX2, ADX and BMI2 (about 2014 CPUs and later). Its README says "very new, so exercise due caution" | Not pure Rust: assembly would need its own approval row |

Revisit when `rustls-rustcrypto` publishes a stable release without the
production warning. Then configure ureq with `rustls-no-provider` and pass the
provider through `TlsConfig`, keep `webpki-roots`, and add a test that the
agent's provider is the RustCrypto one.

## Removed

| Crate | Pulled in by | How |
| --- | --- | --- |
| `blake3` C and assembly | `bevy_asset`, `bevy_animation` | `steelgum-bevy` names `blake3` with its `pure` feature, which Cargo's feature unification applies to every build that includes `steelgum-bevy`. On x86-64 blake3 then uses its Rust SSE2, SSE4.1 and AVX2 intrinsics and drops AVX-512; on aarch64 it uses portable Rust instead of NEON C. `deny.toml` (`bans.features`, `exact`) fails any workspace where `pure` is missing. The `cc` crate is still a build dependency: on x86 the build script still probes the C compiler for AVX-512 flags, but it compiles and links no C. Without a C compiler the probe only warns. Done 2026-12-05 |

## Approved choices

| Need | Choice | Approved |
| --- | --- | --- |
| Voice codec | `opus-rs`, pure Rust, behind `steelgum-net::voice` so it can be replaced if it fails bit-exact tests; not `libopus` | 2026-12-05 |
