//! Turning the view: the body's facing and pitch, and the head on top of
//! them while free look is held.

use super::motor::Intent;
use super::profile::{FreeLook, Look};

/// Where the character looks: the body's yaw and pitch, and the head's
/// turn from them, all in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct View {
    pub yaw: f32,
    pub pitch: f32,
    /// `[yaw left, pitch up]` of the head from the body.
    pub head: [f32; 2],
}

/// Apply one tick's look to `view`. Under free look the head turns and the
/// body keeps its facing; otherwise the head eases back and the body turns.
pub(super) fn turn(look: &Look, intent: &Intent, seconds: f32, view: &mut View) {
    let Look::Free {
        degrees_per_pixel,
        pitch_degrees: [low, high],
        free_look,
    } = look
    else {
        return;
    };
    let scale = degrees_per_pixel * intent.look_scale;
    let [yaw, pitch] = intent.look_degrees;
    let [right, down] = intent.look_pixels;
    let turn = [yaw - right * scale, pitch - down * scale];
    // The view's total pitch stays within the look's limits.
    let total = |view: &View, head: f32| head.clamp(low - view.pitch, high - view.pitch);
    match free_look {
        FreeLook::Held {
            yaw_degrees,
            pitch_degrees: [head_low, head_high],
            ..
        } if intent.free_look => {
            view.head[0] = (view.head[0] + turn[0]).clamp(-yaw_degrees, *yaw_degrees);
            let head = (view.head[1] + turn[1]).clamp(*head_low, *head_high);
            view.head[1] = total(view, head);
        }
        _ => {
            let kept = match free_look {
                FreeLook::Held {
                    return_per_second, ..
                } => (-return_per_second * seconds).exp(),
                FreeLook::None => 0.,
            };
            view.yaw = (view.yaw + turn[0]).rem_euclid(360.);
            view.pitch = (view.pitch + turn[1]).clamp(*low, *high);
            view.head[0] *= kept;
            view.head[1] = total(view, view.head[1] * kept);
        }
    }
}
