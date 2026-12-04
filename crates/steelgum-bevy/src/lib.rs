//! Optional Steelgum features for Bevy game runners.

#[cfg(feature = "audio")]
pub mod audio;
#[cfg(feature = "offscreen-capture")]
pub mod capture;
#[cfg(feature = "fps-overlay")]
mod fps;
#[cfg(feature = "fps-overlay")]
pub use fps::FpsOverlayPlugin;

#[cfg(feature = "input-actions")]
pub mod input;
#[cfg(feature = "live-reload")]
pub mod live_reload;
#[cfg(feature = "runner")]
pub mod runner;
#[cfg(feature = "scene-rendering")]
pub mod scene;
