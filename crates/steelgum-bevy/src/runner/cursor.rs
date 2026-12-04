//! Who owns the mouse pointer: the player's view or the game's screens.
//!
//! In play the runner grabs and hides the cursor when play starts, releases
//! it when the window loses focus or a game screen opens, grabs it again
//! when the screen closes, and after a release waits for a click in the
//! window. Clicks over an open screen arrive as [`PointerClick`] messages
//! with the pointer's window position, and the click that grabs the cursor
//! is used up, so neither reaches the game's input actions as a shot or a
//! press. Games read [`CursorCapture::playing`] instead of the window's
//! grab mode, and never read raw mouse buttons for any of this.
//!
//! A game tells the runner when one of its screens opens or closes with
//! [`CursorCapture::set_screen_open`], and gives the cursor back without a
//! screen, such as on a pause key with no pause menu, with
//! [`CursorCapture::release`]. Captures, playtests and headless runs never
//! grab the person's pointer, and their play input is always live.

use bevy::input::InputSystems;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

use crate::input::InputActionsSystems;

/// Where the pointer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorState {
    /// A capture, playtest or headless run: nothing is grabbed and play
    /// input is always live.
    Scripted,
    /// Play has not started: the first focused frame with no screen open
    /// grabs the cursor.
    Starting,
    /// Grabbed and hidden: the player is playing.
    Captured,
    /// Free and visible over an open game screen, which gets the clicks.
    OverScreen,
    /// Free after focus loss or a release; a click in the window grabs it.
    AwaitingClick,
}

/// What a frame's click did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClickUse {
    /// No click, or a click that is the game's own play input.
    None,
    /// The click grabbed the cursor and is used up.
    Grabbed,
    /// The click landed on an open screen.
    OnScreen,
}

/// The cursor's owner. See the module documentation.
#[derive(Clone, Debug, Resource)]
pub struct CursorCapture {
    state: CursorState,
    screen_open: bool,
}

impl CursorCapture {
    fn new(state: CursorState) -> Self {
        Self {
            state,
            screen_open: false,
        }
    }

    pub fn state(&self) -> CursorState {
        self.state
    }

    /// Whether the game should read play input: in a scripted run, or
    /// while the cursor is grabbed.
    pub fn playing(&self) -> bool {
        matches!(self.state, CursorState::Scripted | CursorState::Captured)
    }

    /// Say whether one of the game's screens, such as a menu, is open. The
    /// cursor is freed for it from the next frame, and grabbed again when
    /// the last one closes.
    pub fn set_screen_open(&mut self, open: bool) {
        self.screen_open = open;
    }

    /// Free the cursor until the player clicks in the window.
    pub fn release(&mut self) {
        if self.state != CursorState::Scripted {
            self.state = CursorState::AwaitingClick;
        }
    }

    /// One frame of play: the window's focus and whether the primary
    /// button was just pressed.
    fn step(&mut self, focused: bool, clicked: bool) -> ClickUse {
        let (state, click) = match self.state {
            CursorState::Scripted => (CursorState::Scripted, ClickUse::None),
            _ if self.screen_open => (CursorState::OverScreen, on_screen(focused && clicked)),
            _ if !focused => (CursorState::AwaitingClick, ClickUse::None),
            CursorState::Starting | CursorState::OverScreen => {
                (CursorState::Captured, ClickUse::None)
            }
            CursorState::AwaitingClick if clicked => (CursorState::Captured, ClickUse::Grabbed),
            unchanged => (unchanged, ClickUse::None),
        };
        self.state = state;
        click
    }
}

fn on_screen(clicked: bool) -> ClickUse {
    if clicked {
        ClickUse::OnScreen
    } else {
        ClickUse::None
    }
}

/// A primary-button click over an open game screen, at the pointer's
/// position in window coordinates (logical pixels from the top left).
#[derive(Clone, Copy, Debug, Message, PartialEq)]
pub struct PointerClick {
    pub position: Vec2,
}

/// Owns the cursor in play; in every other mode, reports it as scripted.
///
/// The runner adds it for every game. A game's own tests can add it to a bare
/// `App` to drive the real grab and [`PointerClick`] path through the window's
/// focus and mouse input, as play does.
pub struct CursorPlugin {
    /// Whether the run takes live input, so the cursor is grabbed for play.
    pub play: bool,
}

impl Plugin for CursorPlugin {
    fn build(&self, app: &mut App) {
        plugin(app, self.play);
    }
}

fn plugin(app: &mut App, play: bool) {
    app.add_message::<PointerClick>();
    if !play {
        app.insert_resource(CursorCapture::new(CursorState::Scripted));
        return;
    }
    app.insert_resource(CursorCapture::new(CursorState::Starting))
        .add_systems(
            PreUpdate,
            follow_pointer
                .after(InputSystems)
                .before(InputActionsSystems),
        );
}

fn follow_pointer(
    mut capture: ResMut<CursorCapture>,
    mut windows: Query<(&Window, &mut CursorOptions), With<PrimaryWindow>>,
    mut mouse: ResMut<ButtonInput<MouseButton>>,
    mut clicks: MessageWriter<PointerClick>,
) {
    let Ok((window, mut cursor)) = windows.single_mut() else {
        return;
    };
    let clicked = mouse.just_pressed(MouseButton::Left);
    let used = capture.step(window.focused, clicked);
    match used {
        ClickUse::None => {}
        ClickUse::Grabbed => mouse.reset(MouseButton::Left),
        ClickUse::OnScreen => {
            mouse.reset(MouseButton::Left);
            if let Some(position) = window.cursor_position() {
                clicks.write(PointerClick { position });
            }
        }
    }
    let grabbed = capture.state() == CursorState::Captured;
    let grab_mode = if grabbed {
        CursorGrabMode::Locked
    } else {
        CursorGrabMode::None
    };
    if cursor.grab_mode != grab_mode {
        cursor.grab_mode = grab_mode;
        cursor.visible = !grabbed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_grabs_at_start_and_screens_and_focus_free_the_cursor() {
        let mut capture = CursorCapture::new(CursorState::Starting);
        assert_eq!(capture.step(false, false), ClickUse::None);
        assert_eq!(capture.state(), CursorState::AwaitingClick);
        let mut capture = CursorCapture::new(CursorState::Starting);
        capture.step(true, false);
        assert_eq!(capture.state(), CursorState::Captured);
        assert!(capture.playing());
        // A click while playing is the game's own input.
        assert_eq!(capture.step(true, true), ClickUse::None);

        capture.set_screen_open(true);
        assert_eq!(capture.step(true, false), ClickUse::None);
        assert_eq!(capture.state(), CursorState::OverScreen);
        assert!(!capture.playing());
        assert_eq!(capture.step(true, true), ClickUse::OnScreen);
        capture.set_screen_open(false);
        capture.step(true, false);
        assert_eq!(capture.state(), CursorState::Captured);

        capture.step(false, false);
        assert_eq!(capture.state(), CursorState::AwaitingClick);
        capture.step(true, false);
        assert_eq!(capture.state(), CursorState::AwaitingClick);
        assert_eq!(capture.step(true, true), ClickUse::Grabbed);
        assert_eq!(capture.state(), CursorState::Captured);

        capture.release();
        assert_eq!(capture.state(), CursorState::AwaitingClick);
    }

    #[test]
    fn a_main_menu_at_start_keeps_the_cursor_free_until_it_closes() {
        let mut capture = CursorCapture::new(CursorState::Starting);
        capture.set_screen_open(true);
        capture.step(true, false);
        assert_eq!(capture.state(), CursorState::OverScreen);
        capture.set_screen_open(false);
        capture.step(true, false);
        assert_eq!(capture.state(), CursorState::Captured);
    }

    #[test]
    fn scripted_runs_never_grab_and_always_play() {
        let mut capture = CursorCapture::new(CursorState::Scripted);
        capture.set_screen_open(true);
        capture.release();
        assert_eq!(capture.step(false, true), ClickUse::None);
        assert_eq!(capture.state(), CursorState::Scripted);
        assert!(capture.playing());
    }

    #[test]
    fn the_grabbing_click_and_screen_clicks_do_not_reach_input_actions() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<MouseButton>>();
        plugin(&mut app, true);
        let mut window = Window {
            focused: true,
            ..default()
        };
        window.set_cursor_position(Some(Vec2::new(40., 30.)));
        let entity = app
            .world_mut()
            .spawn((window, CursorOptions::default(), PrimaryWindow))
            .id();
        app.world_mut().resource_mut::<CursorCapture>().release();
        let press = |app: &mut App| {
            let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
            mouse.reset(MouseButton::Left);
            mouse.press(MouseButton::Left);
        };
        press(&mut app);
        app.update();
        let cursor = app.world().get::<CursorOptions>(entity).expect("cursor");
        assert_eq!(cursor.grab_mode, CursorGrabMode::Locked);
        assert!(!cursor.visible);
        let mouse = app.world().resource::<ButtonInput<MouseButton>>();
        assert!(!mouse.just_pressed(MouseButton::Left));

        app.world_mut()
            .resource_mut::<CursorCapture>()
            .set_screen_open(true);
        app.update();
        press(&mut app);
        app.update();
        let clicks: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<PointerClick>>()
            .drain()
            .collect();
        assert_eq!(
            clicks,
            [PointerClick {
                position: Vec2::new(40., 30.)
            }]
        );
        let cursor = app.world().get::<CursorOptions>(entity).expect("cursor");
        assert_eq!(cursor.grab_mode, CursorGrabMode::None);
        assert!(cursor.visible);
    }
}
