use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use steelgum::dependencies::{DependencyId, Overrides};
use steelgum_platform::error_chain::ErrorChain;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Shadows {
    Off,
    Low,
    #[default]
    High,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RenderScale {
    Half,
    ThreeQuarters,
    #[default]
    Full,
}

impl RenderScale {
    #[cfg(any(target_os = "linux", windows))]
    pub(crate) fn target_size(self, pixels: [u32; 2]) -> [u32; 2] {
        let numerator = match self {
            Self::Half => 2,
            Self::ThreeQuarters => 3,
            Self::Full => 4,
        };
        pixels.map(|pixels| (u64::from(pixels) * numerator / 4).max(1) as u32)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub(crate) struct ViewportQuality {
    pub shadows: Shadows,
    pub render_scale: RenderScale,
    pub flat_lighting: bool,
    pub show_grid: bool,
    pub hide_editor_overlays: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LookSensitivity {
    Half,
    #[default]
    ThreeQuarters,
    Full,
    OneAndQuarter,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LookDirection {
    #[default]
    GrabScene,
    MouseLook,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub(crate) struct LookSettings {
    pub sensitivity: LookSensitivity,
    pub direction: LookDirection,
}

impl LookSettings {
    #[cfg(any(target_os = "linux", windows, test))]
    pub(crate) fn multiplier(self) -> f32 {
        let sensitivity = match self.sensitivity {
            LookSensitivity::Half => 0.5,
            LookSensitivity::ThreeQuarters => 0.75,
            LookSensitivity::Full => 1.,
            LookSensitivity::OneAndQuarter => 1.25,
        };
        match self.direction {
            LookDirection::GrabScene => -sensitivity,
            LookDirection::MouseLook => sensitivity,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MovementSpeed {
    Slow,
    #[default]
    Normal,
    Fast,
    VeryFast,
}

impl MovementSpeed {
    #[cfg(any(target_os = "linux", windows, test))]
    pub(crate) fn units_per_second(self, boosted: bool) -> f32 {
        let speed = match self {
            Self::Slow => 12.,
            Self::Normal => 18.,
            Self::Fast => 24.,
            Self::VeryFast => 36.,
        };
        if boosted { speed * 8. } else { speed }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum InspectionZoom {
    #[default]
    Two,
    Four,
    Six,
    Eight,
}

impl InspectionZoom {
    #[cfg(any(target_os = "linux", windows, test))]
    pub(crate) fn magnification(self) -> f32 {
        match self {
            Self::Two => 2.,
            Self::Four => 4.,
            Self::Six => 6.,
            Self::Eight => 8.,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub(crate) struct ViewportSettings {
    pub quality: ViewportQuality,
    pub look: LookSettings,
    pub movement_speed: MovementSpeed,
    pub camera_collision: bool,
    pub inspection_zoom: InspectionZoom,
    pub show_fps: bool,
}

impl Default for ViewportSettings {
    fn default() -> Self {
        Self {
            quality: ViewportQuality::default(),
            look: LookSettings::default(),
            movement_speed: MovementSpeed::default(),
            camera_collision: false,
            inspection_zoom: InspectionZoom::default(),
            show_fps: true,
        }
    }
}

/// What coding agents on this computer may do through `steelgum --mcp`.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub(crate) struct AgentSettings {
    pub mcp_enabled: bool,
    /// Whether agents may open and switch the window's project.
    pub open_projects: bool,
}

/// Settings → Setup: where to find dependencies installed outside the
/// usual places, and which optional ones the launch check stays quiet about.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default)]
pub(crate) struct SetupSettings {
    /// The path set with "Set path…" for each dependency.
    pub paths: Overrides,
    /// Optional dependencies the person chose not to hear about at launch.
    /// The features that need one still name it when they cannot run.
    pub dismissed: BTreeSet<DependencyId>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Settings {
    pub viewport: ViewportSettings,
    pub agents: AgentSettings,
    pub setup: SetupSettings,
}

impl Settings {
    pub(crate) fn path() -> Result<PathBuf> {
        Ok(crate::user_dirs::config()?.join("settings.json"))
    }

    pub(crate) fn load(path: &Path) -> Result<(Self, Option<String>)> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok((Self::default(), None));
            }
            Err(error) => {
                return Err(error).with_context(|| format!("Could not read {}", path.display()));
            }
        };
        match serde_json::from_slice(&bytes) {
            Ok(settings) => Ok((settings, None)),
            Err(error) => {
                let backup = path.with_extension(format!(
                    "json.invalid-{}",
                    chrono::Utc::now().format("%Y%m%d-%H%M%S%.9f")
                ));
                std::fs::rename(path, &backup).with_context(|| {
                    format!("Could not back up invalid settings from {}", path.display())
                })?;
                let message = format!(
                    "Steelgum restored default settings and backed up invalid settings to {}",
                    backup.display()
                );
                steelgum_platform::log::warn(format_args!("{message}: {}", ErrorChain(&error)));
                Ok((Self::default(), Some(message)))
            }
        }
    }

    /// Read agent access without the editor's recovery, which renames invalid files.
    pub(crate) fn agent_access(path: &Path) -> Result<AgentSettings> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice::<Self>(&bytes)
                .map(|settings| settings.agents)
                .with_context(|| {
                    format!(
                        "Could not read {}. Open Steelgum to repair it.",
                        path.display()
                    )
                }),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(AgentSettings::default()),
            Err(error) => Err(error).with_context(|| format!("Could not read {}", path.display())),
        }
    }

    /// Read Settings → Setup without the editor's recovery, for the command
    /// line and the MCP server, which must not move an invalid file.
    pub(crate) fn setup(path: &Path) -> Result<SetupSettings> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice::<Self>(&bytes)
                .map(|settings| settings.setup)
                .with_context(|| {
                    format!(
                        "Could not read {}. Open Steelgum to repair it.",
                        path.display()
                    )
                }),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(SetupSettings::default()),
            Err(error) => Err(error).with_context(|| format!("Could not read {}", path.display())),
        }
    }

    pub(crate) fn save(&self, path: &Path) -> Result<()> {
        let save = || -> Result<()> {
            let mut text = serde_json::to_vec_pretty(self)?;
            text.push(b'\n');
            steelgum::file_edit::replace_local_state(path, &text)?;
            Ok(())
        };
        save().with_context(|| format!("Could not save {}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_missing_fields_use_defaults() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("settings.json");
        assert_eq!(
            Settings::load(&path)?.0.viewport,
            ViewportSettings::default()
        );
        let settings = Settings {
            viewport: ViewportSettings {
                quality: ViewportQuality {
                    shadows: Shadows::Off,
                    render_scale: RenderScale::ThreeQuarters,
                    flat_lighting: true,
                    show_grid: true,
                    hide_editor_overlays: true,
                },
                look: LookSettings {
                    sensitivity: LookSensitivity::Half,
                    direction: LookDirection::MouseLook,
                },
                movement_speed: MovementSpeed::VeryFast,
                camera_collision: true,
                inspection_zoom: InspectionZoom::Six,
                show_fps: false,
            },
            agents: AgentSettings {
                mcp_enabled: true,
                open_projects: true,
            },
            setup: SetupSettings {
                paths: Overrides::from([(DependencyId::Blender, PathBuf::from("/opt/blender"))]),
                dismissed: BTreeSet::from([DependencyId::Alsa]),
            },
        };
        settings.save(&path)?;
        assert_eq!(Settings::load(&path)?.0.setup, settings.setup);
        assert_eq!(Settings::setup(&path)?, settings.setup);
        let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        assert_eq!(saved["setup"]["paths"]["blender"], "/opt/blender");
        assert_eq!(saved["setup"]["dismissed"][0], "alsa");
        assert_eq!(Settings::load(&path)?.0.viewport, settings.viewport);
        assert!(Settings::agent_access(&path)?.mcp_enabled);
        assert!(Settings::load(&path)?.0.agents.open_projects);
        assert_eq!(settings.viewport.look.multiplier(), 0.5);
        std::fs::write(&path, r#"{"viewport":{"quality":{"shadows":"low"}}}"#)?;
        let viewport = Settings::load(&path)?.0.viewport;
        assert_eq!(viewport.quality.shadows, Shadows::Low);
        assert_eq!(viewport.quality.render_scale, RenderScale::Full);
        assert_eq!(viewport.look.multiplier(), -0.75);
        assert_eq!(viewport.movement_speed.units_per_second(false), 18.);
        assert_eq!(viewport.movement_speed.units_per_second(true), 144.);
        assert!(!viewport.camera_collision);
        assert_eq!(viewport.inspection_zoom.magnification(), 2.);
        assert!(viewport.show_fps);
        assert!(!viewport.quality.flat_lighting && !viewport.quality.show_grid);
        assert!(!Settings::agent_access(&path)?.mcp_enabled);
        assert!(!Settings::load(&path)?.0.agents.open_projects);
        Ok(())
    }

    #[test]
    fn retired_renderer_choice_keeps_the_other_settings() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("settings.json");
        // Earlier versions saved a preview renderer. Bevy is now the only one.
        std::fs::write(
            &path,
            r#"{"viewport":{"renderer":"godot","show_fps":false},"agents":{"mcp_enabled":true}}"#,
        )?;
        let (settings, notice) = Settings::load(&path)?;
        assert!(notice.is_none());
        assert!(!settings.viewport.show_fps);
        assert!(settings.agents.mcp_enabled);
        Ok(())
    }

    #[test]
    fn malformed_settings_are_backed_up() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("settings.json");
        std::fs::write(&path, b"invalid settings")?;
        let (settings, notice) = Settings::load(&path)?;
        assert_eq!(settings.viewport, ViewportSettings::default());
        assert!(!path.exists());
        let backup = directory.path().read_dir()?.next().unwrap()?.path();
        assert_eq!(std::fs::read(&backup)?, b"invalid settings");
        assert!(notice.unwrap().contains(&backup.display().to_string()));
        Ok(())
    }

    #[test]
    fn agent_access_is_off_by_default_and_reports_invalid_settings() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("settings.json");
        assert!(!Settings::agent_access(&path)?.mcp_enabled);
        std::fs::write(&path, b"invalid settings")?;
        assert!(Settings::agent_access(&path).is_err());
        assert!(
            path.exists(),
            "the MCP server must not move the settings file"
        );
        Ok(())
    }
}
