//! The interaction prompt HUD widget: a HUD screen's `interaction_prompt`
//! shows the available interaction at a corner or the centre of the window,
//! moved by its offset, naming the key currently bound to its action, such
//! as `[E]  Pull lever`.
//!
//! It draws on its own render layer with its own 2D camera over the game's
//! cameras, so a game adds nothing for it. Offscreen captures retarget
//! that camera like the game's, so shots show the prompt too.

use bevy::camera::visibility::RenderLayers;
use bevy::prelude::*;
use bevy::sprite::Anchor;
use bevy::window::PrimaryWindow;
use steelgum::interaction::Available;
use steelgum::project::{InteractionPrompt, PromptAnchor, prompt_text};

use super::logic::SceneLogic;
use crate::input::InputActions;

/// Layer 31 is the FPS overlay's; the prompt sits just below it.
const PROMPT_LAYER: RenderLayers = RenderLayers::layer(30);
const PROMPT_CAMERA_ORDER: isize = 99;
const SCREEN_INSET: f32 = 24.;
const FONT_SIZE: f32 = 20.;
const TEXT_COLOR: Color = Color::srgb(0.93, 0.96, 0.94);

/// The prompt text entity.
#[derive(Component, Clone, Debug)]
pub struct PromptWidget {
    placement: InteractionPrompt,
}

/// Show the project's interaction prompt widget, if a HUD screen declares one.
pub(crate) fn plugin(app: &mut App, widget: Option<&InteractionPrompt>) {
    let Some(widget) = widget else {
        return;
    };
    let placement = widget.clone();
    app.add_systems(Startup, move |commands: Commands| {
        spawn(commands, placement.clone());
    })
    .add_systems(PostUpdate, show);
}

fn spawn(mut commands: Commands, placement: InteractionPrompt) {
    let anchor = text_anchor(placement.anchor);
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
        PromptWidget { placement },
        Text2d::default(),
        TextFont {
            font_size: FontSize::Px(FONT_SIZE),
            ..default()
        },
        TextColor(TEXT_COLOR),
        anchor,
        Transform::default(),
        PROMPT_LAYER,
        Visibility::Hidden,
    ));
}

/// The prompt for an interaction, naming the first key bound to its action.
pub fn prompt_label(input: &InputActions, available: &Available) -> String {
    let map = input.map();
    let key = map
        .action_by_uuid(available.action)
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
        let point = position(&widget.placement, size);
        if transform.translation.truncate() != point {
            transform.translation = point.extend(0.);
        }
    }
}

/// Where the prompt sits in a window of `size`, in 2D camera coordinates
/// (origin at the centre, y up): its anchor point, a corner inset from the
/// edges or the centre, moved by its offset, which counts y down.
fn position(placement: &InteractionPrompt, size: Vec2) -> Vec2 {
    let half = (size / 2. - Vec2::splat(SCREEN_INSET)).max(Vec2::ZERO);
    let anchor = match placement.anchor {
        PromptAnchor::TopLeft => Vec2::new(-half.x, half.y),
        PromptAnchor::TopRight => half,
        PromptAnchor::BottomLeft => -half,
        PromptAnchor::BottomRight => Vec2::new(half.x, -half.y),
        PromptAnchor::Center => Vec2::ZERO,
    };
    let [right, down] = placement.offset;
    // Offsets are whole logical pixels up to MAX_PROMPT_OFFSET, exact in f32.
    anchor + Vec2::new(right as f32, -(down as f32))
}

fn text_anchor(anchor: PromptAnchor) -> Anchor {
    match anchor {
        PromptAnchor::TopLeft => Anchor::TOP_LEFT,
        PromptAnchor::TopRight => Anchor::TOP_RIGHT,
        PromptAnchor::BottomLeft => Anchor::BOTTOM_LEFT,
        PromptAnchor::BottomRight => Anchor::BOTTOM_RIGHT,
        PromptAnchor::Center => Anchor::CENTER,
    }
}

#[cfg(test)]
mod tests {
    use steelgum::input::{InputConfig, InputMap};

    use super::*;

    #[test]
    fn the_prompt_names_the_bound_key_and_a_hold() {
        let config: InputConfig = serde_json::from_value(serde_json::json!({
            "contexts": [{"id": "play", "uuid": "01900000-0000-7000-8000-0000000000c1", "label": "Play"}],
            "actions": [
                {"id": "use", "uuid": "01900000-0000-7000-8000-000000000102", "label": "Use", "context": "01900000-0000-7000-8000-0000000000c1", "bindings": ["KeyE", "KeyF"], "mode": "hold"},
                {"id": "board", "uuid": "01900000-0000-7000-8000-000000000103", "label": "Board", "context": "01900000-0000-7000-8000-0000000000c1", "bindings": [], "mode": "hold"}
            ]
        }))
        .unwrap();
        let map = InputMap::new(config).unwrap();
        let context = map.context("play").unwrap();
        let input = InputActions::new(map, context);
        let mut available = Available {
            object: "lever".into(),
            action: steelgum::Uuid::parse("01900000-0000-7000-8000-000000000102").unwrap(),
            prompt: "Pull lever".into(),
            hold_seconds: None,
        };
        assert_eq!(prompt_label(&input, &available), "[E]  Pull lever");
        available.action = steelgum::Uuid::parse("01900000-0000-7000-8000-000000000103").unwrap();
        available.hold_seconds = Some(1.);
        assert_eq!(
            prompt_label(&input, &available),
            "Hold [Unbound]  Pull lever"
        );
    }

    #[test]
    fn corners_sit_inside_the_window_and_offsets_move_down_and_right() {
        let size = Vec2::new(800., 600.);
        let at = |anchor, offset| position(&InteractionPrompt { anchor, offset }, size);
        assert_eq!(
            at(PromptAnchor::BottomLeft, [0, 0]),
            Vec2::new(-376., -276.)
        );
        assert_eq!(at(PromptAnchor::TopRight, [0, 0]), Vec2::new(376., 276.));
        // Below a centred reticle.
        assert_eq!(at(PromptAnchor::Center, [0, 48]), Vec2::new(0., -48.));
        assert_eq!(at(PromptAnchor::TopLeft, [10, 20]), Vec2::new(-366., 256.));
    }
}
