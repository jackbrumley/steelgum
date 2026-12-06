//! What a game tells the runner before anything loads: its declaration,
//! its simulation step, its window and its own command-line flags.

use std::ffi::OsStr;
use std::time::Duration;

use steelgum::declaration::{DeclarationBuilder, DeclarationError, GameDeclaration};
use steelgum::input::InputConfig;

use super::cli::FlagSpec;
use super::session::Project;

/// A game command: runs instead of the game, then the process exits.
pub type CommandHandler = Box<dyn Fn(Option<&OsStr>, Option<&Project>) -> Result<(), String>>;

/// The default simulation step: 60 ticks a second.
const DEFAULT_STEP: Duration = Duration::from_nanos(16_666_667);
const DEFAULT_WINDOW: (u32, u32) = (1280, 720);
/// Capture keeps screenshots small enough to return inline.
const CAPTURE_WINDOW: (u32, u32) = (960, 540);

/// Filled in by [`super::GamePlugin::setup`].
pub struct GameSetup {
    declaration: DeclarationBuilder,
    pub(crate) version: Option<(String, String)>,
    pub(crate) step: Duration,
    pub(crate) title: Option<String>,
    pub(crate) window: (u32, u32),
    pub(crate) capture_window: (u32, u32),
    pub(crate) default_input: Option<InputConfig>,
    /// The camera profile a bundled game ships, as JSON text.
    pub(crate) default_camera: Option<&'static str>,
    pub(crate) input_context: Option<String>,
    pub(crate) player_bindings: Option<String>,
    pub(crate) commands: Vec<(FlagSpec, CommandHandler)>,
    /// The render layers the runner's sun lights.
    pub(crate) sun_layers: Vec<usize>,
    pub(crate) options: Vec<FlagSpec>,
    /// The runner's character controller, when the game uses it.
    #[cfg(feature = "character")]
    pub(crate) characters: Option<super::character::CharacterSetup>,
}

impl Default for GameSetup {
    fn default() -> Self {
        let mut declaration = DeclarationBuilder::default();
        // Every runner renders captures offscreen and publishes the state of
        // the scene logic and camera it runs.
        declaration
            .offscreen(true)
            .state(steelgum::logic::MOVERS_STATE)
            .state(steelgum::logic::TRIGGERS_STATE)
            .state(steelgum::interaction::AVAILABLE_STATE)
            .state(steelgum::interaction::PROGRESS_STATE)
            .state(steelgum::camera::RIG_STATE)
            .state(steelgum::camera::FOV_MODE_STATE)
            .state(steelgum::camera::EYE_STATE)
            .state(steelgum::camera::INSIDE_SUBJECT_STATE);
        Self {
            declaration,
            version: None,
            step: DEFAULT_STEP,
            title: None,
            window: DEFAULT_WINDOW,
            capture_window: CAPTURE_WINDOW,
            default_input: None,
            default_camera: None,
            input_context: None,
            player_bindings: None,
            commands: Vec::new(),
            sun_layers: vec![0],
            options: Vec::new(),
            #[cfg(feature = "character")]
            characters: None,
        }
    }
}

impl GameSetup {
    /// The game declaration: shot fields, published state and the reserved sections.
    pub fn declare(&mut self) -> &mut DeclarationBuilder {
        &mut self.declaration
    }

    /// What `--version` prints: `NAME VERSION`.
    pub fn version(&mut self, name: &str, version: &str) -> &mut Self {
        self.version = Some((name.to_owned(), version.to_owned()));
        self
    }

    /// The fixed simulation step. Playtests and captures advance exactly
    /// one step per frame.
    pub fn fixed_step(&mut self, step: Duration) -> &mut Self {
        self.step = step;
        self
    }

    /// The window title. The default is the project name.
    pub fn title(&mut self, title: &str) -> &mut Self {
        self.title = Some(title.to_owned());
        self
    }

    /// The window size in play.
    pub fn window_size(&mut self, width: u32, height: u32) -> &mut Self {
        self.window = (width, height);
        self
    }

    /// Input actions the game ships for projects whose `steelgum.json`
    /// has no `input` section, such as starter projects that play a bundled
    /// game. A project's own `input` section replaces them.
    pub fn default_input(&mut self, input: InputConfig) -> &mut Self {
        self.default_input = Some(input);
        self
    }

    /// The camera profile a bundled game ships, as the text of a
    /// `steelgum.camera-profile` document, for projects that list none, such
    /// as starter projects that play the game. A project's own profile
    /// replaces it. The runner checks it when the game starts.
    pub fn default_camera(&mut self, profile: &'static str) -> &mut Self {
        self.default_camera = Some(profile);
        self
    }

    /// The input context live at the start. The default is the first declared one.
    pub fn input_context(&mut self, context: &str) -> &mut Self {
        self.input_context = Some(context.to_owned());
        self
    }

    /// The render layers the scene's sun lights. The default is layer 0,
    /// where scenes draw; add a layer such as a shadow-only one.
    pub fn sun_layers(&mut self, layers: &[usize]) -> &mut Self {
        self.sun_layers = layers.to_vec();
        self
    }

    /// Apply the player's own key bindings in play, from `input.json` in
    /// the game's per-user configuration folder named `game`, such as
    /// `~/.config/groundsector/input.json`. `game` is the game's ID:
    /// lower-case letters, digits and hyphens. The runner then provides
    /// `PlayerBindingsFile` for a rebind screen to save to.
    pub fn player_bindings(&mut self, game: &str) -> &mut Self {
        self.player_bindings = Some(game.to_owned());
        self
    }

    /// Drive the game's `Character` entities with the runner's character
    /// controller, and declare the character state it publishes
    /// (`character.stance`, `character.motion`, `character.tier`,
    /// `character.speed`, `character.stamina` and `character.grounded`).
    #[cfg(feature = "character")]
    pub fn characters(&mut self) -> &mut Self {
        if self.characters.is_none() {
            super::character::declare(&mut self.declaration);
            self.characters = Some(super::character::CharacterSetup::default());
        }
        self
    }

    /// A character profile the game ships for projects that list no
    /// `steelgum.character-profile` document with this `data_documents`
    /// ID, such as starter projects that play a bundled game. A project's
    /// own document replaces it. Turns on [`Self::characters`].
    #[cfg(feature = "character")]
    pub fn default_character_profile(
        &mut self,
        id: &str,
        profile: steelgum::character::CharacterProfile,
    ) -> &mut Self {
        self.characters();
        if let Some(characters) = &mut self.characters {
            characters.defaults.insert(id.to_owned(), profile);
        }
        self
    }

    /// A command that runs instead of the game, such as an export. It is
    /// work no engine tool covers yet; port it into Steelgum when one does.
    pub fn command(
        &mut self,
        flag: &str,
        value: Option<&str>,
        help: &str,
        handler: impl Fn(Option<&OsStr>, Option<&Project>) -> Result<(), String> + 'static,
    ) -> &mut Self {
        self.commands
            .push((spec(flag, value, help), Box::new(handler)));
        self
    }

    /// An option the game reads from [`super::RunOptions`] while it runs.
    pub fn option(&mut self, flag: &str, value: Option<&str>, help: &str) -> &mut Self {
        self.options.push(spec(flag, value, help));
        self
    }

    /// The game's declaration with the runner's own commands added: the
    /// `input-set-mode` command for a game with input.
    pub(crate) fn declaration(&mut self) -> Result<GameDeclaration, DeclarationError> {
        if self.default_input.is_some() || self.player_bindings.is_some() {
            self.declaration.command(steelgum::input::SET_MODE_COMMAND);
        }
        self.declaration.build()
    }

    pub(crate) fn command_specs(&self) -> Vec<FlagSpec> {
        self.commands.iter().map(|(spec, _)| spec.clone()).collect()
    }

    /// Flags the runner owns or the game declared twice.
    pub(crate) fn flag_problems(&self) -> Vec<String> {
        let mut seen = std::collections::BTreeSet::new();
        let reserved = [
            "--scene",
            "--headless",
            "--playtest",
            "--capture",
            "--capture-dir",
            super::cli::TIME_OF_DAY_FLAG,
            steelgum::playtest::TRACE_STATE_FLAG,
            "--help",
            "--version",
            steelgum::declaration::DESCRIBE_FLAG,
            steelgum::capture::INTERFACE_FLAG,
        ];
        self.commands
            .iter()
            .map(|(spec, _)| spec)
            .chain(&self.options)
            .filter_map(|spec| {
                let flag = spec.flag.as_str();
                if !flag.starts_with("--") || flag.len() < 3 {
                    Some(format!("game flag {flag:?} must start with --"))
                } else if reserved.contains(&flag) {
                    Some(format!("game flag {flag} is one the runner owns"))
                } else if !seen.insert(flag) {
                    Some(format!("game flag {flag} is declared twice"))
                } else {
                    None
                }
            })
            .collect()
    }
}

fn spec(flag: &str, value: Option<&str>, help: &str) -> FlagSpec {
    FlagSpec {
        flag: flag.to_owned(),
        value: value.map(str::to_owned),
        help: help.to_owned(),
    }
}
