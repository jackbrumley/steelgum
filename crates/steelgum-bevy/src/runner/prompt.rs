//! The interaction prompt HUD widget: a HUD screen's `interaction_prompt`
//! shows the available interaction at a corner of the window, naming the
//! key currently bound to its action, such as `[E]  Pull lever`.
//!
//! It draws on its own render layer with its own 2D camera over the game's
//! cameras, so a game adds nothing for it. Offscreen captures retarget
//! that camera like the game's, so shots show the prompt too.

use bevy::camera::visibility::RenderLayers;
use bevy::prelude::*;
use bevy::sprite::Anchor;
use bevy::window::PrimaryWindow;
use steelgum::interaction::Available;
use steelgum::project::{HudAnchor, InteractionPrompt, prompt_text};

use super::logic::SceneLogic;
use crate::input::InputActions;

/// Layer 31 is the FPS overlay's; the prompt sits just below it.
const PROMPT_LAYER: RenderLayers = RenderLayers::layer(30);
const PROMPT_CAMERA_ORDER: isize = 99;
const SCREEN_INSET: f32 = 24.;
const FONT_SIZE: f32 = 20.;
const TEXT_COLOR: Color = Color::srgb(0.93, 0.96, 0.94);

/// The prompt text entity.
#[derive(Component, Clone, Copy, Debug)]
pub struct PromptWidget {
    anchor: HudAnchor,
}

/// Show the project's interaction prompt widget, if a HUD screen declares one.
pub(crate) fn plugin(app: &mut App, widget: Option<&InteractionPrompt>) {
    let Some(widget) = widget else {
        return;
    };
    let anchor = widget.anchor;
    app.add_systems(Startup, move |commands: Commands| spawn(commands, anchor))
        .add_systems(PostUpdate, show);
}

fn spawn(mut commands: Commands, anchor: HudAnchor) {
    commands.spawn((
        Camera2d,
        Camera {
            order: PROMPT_CAMERA_ORDER,
            clear_color: ClearColorConfig::None,
            ..default()
        },
        PROMPT_LAYER,
    ));
    commands.spawn((
        PromptWidget { anchor },
        Text2d::default(),
        TextFont {
            font_size: FontSize::Px(FONT_SIZE),
            ..default()
        },
        TextColor(TEXT_COLOR),
        text_anchor(anchor),
        Transform::default(),
        PROMPT_LAYER,
        Visibility::Hidden,
    ));
}

/// The prompt for an interaction, naming the first key bound to its action.
pub fn prompt_label(input: &InputActions, available: &Available) -> String {
    let map = input.map();
    let key = map
        .action(&available.action)
        .ok()
        .and_then(|action| map.bindings(action).first())
        .map_or_else(|| "Unbound".to_owned(), |binding| binding.player_label());
    prompt_text(&key, &available.prompt, available.hold_seconds.is_some())
}

fn show(
    logic: Option<Res<SceneLogic>>,
    input: Option<Res<InputActions>>,
    window: Query<&Window, With<PrimaryWindow>>,
    mut widgets: Query<(&PromptWidget, &mut Text2d, &mut Visibility, &mut Transform)>,
) {
    let label = match (&logic, &input) {
        (Some(logic), Some(input)) => logic
            .available()
            .map(|available| prompt_label(input, available)),
        _ => None,
    };
    let size = window.single().map_or(Vec2::ZERO, |window| {
        Vec2::new(window.width(), window.height())
    });
    for (widget, mut text, mut visibility, mut transform) in &mut widgets {
        let Some(label) = &label else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        if &text.0 != label {
            text.0.clone_from(label);
        }
        let corner = corner(widget.anchor, size);
        if transform.translation.truncate() != corner {
            transform.translation = corner.extend(0.);
        }
    }
}

/// The corner of a window of `size`, inset, in 2D camera coordinates.
fn corner(anchor: HudAnchor, size: Vec2) -> Vec2 {
    let half = (size / 2. - Vec2::splat(SCREEN_INSET)).max(Vec2::ZERO);
    match anchor {
        HudAnchor::TopLeft => Vec2::new(-half.x, half.y),
        HudAnchor::TopRight => half,
        HudAnchor::BottomLeft => -half,
        HudAnchor::BottomRight => Vec2::new(half.x, -half.y),
    }
}

fn text_anchor(anchor: HudAnchor) -> Anchor {
    match anchor {
        HudAnchor::TopLeft => Anchor::TOP_LEFT,
        HudAnchor::TopRight => Anchor::TOP_RIGHT,
        HudAnchor::BottomLeft => Anchor::BOTTOM_LEFT,
        HudAnchor::BottomRight => Anchor::BOTTOM_RIGHT,
    }
}

#[cfg(test)]
mod tests {
    use steelgum::input::{InputConfig, InputMap};

    use super::*;

    #[test]
    fn the_prompt_names_the_bound_key_and_a_hold() {
        let config: InputConfig = serde_json::from_value(serde_json::json!({
            "contexts": [{"id": "play", "label": "Play"}],
            "actions": [
                {"id": "use", "label": "Use", "context": "play", "bindings": ["KeyE", "KeyF"]},
                {"id": "board", "label": "Board", "context": "play", "bindings": []}
            ]
        }))
        .unwrap();
        let map = InputMap::new(config).unwrap();
        let context = map.context("play").unwrap();
        let input = InputActions::new(map, context);
        let mut available = Available {
            object: "lever".into(),
            action: "use".into(),
            prompt: "Pull lever".into(),
            hold_seconds: None,
        };
        assert_eq!(prompt_label(&input, &available), "[E]  Pull lever");
        available.action = "board".into();
        available.hold_seconds = Some(1.);
        assert_eq!(
            prompt_label(&input, &available),
            "Hold [Unbound]  Pull lever"
        );
    }

    #[test]
    fn corners_sit_inside_the_window() {
        let size = Vec2::new(800., 600.);
        assert_eq!(corner(HudAnchor::BottomLeft, size), Vec2::new(-376., -276.));
        assert_eq!(corner(HudAnchor::TopRight, size), Vec2::new(376., 276.));
    }
}
