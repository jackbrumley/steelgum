//! Notices over the scene view: what the person should know about the
//! frame they see, such as bound models drawn as boxes because they could
//! not be loaded. The renderer writes them with each frame
//! (`Painter::notices`), and the log has the same lines.

use gpui::{Div, div, prelude::*};

use super::scene_frame::SceneFrame;
use crate::ui::tokens::{ERROR, RADIUS_SMALL, SHELL, SPACE_2, TYPE_CAPTION};

/// A bar of the frame's notices along the top of the view, or nothing when
/// it has none.
pub(super) fn notice_bar(frame: Option<&SceneFrame>) -> Option<Div> {
    let notices = &frame?.notices;
    if notices.is_empty() {
        return None;
    }
    Some(
        div()
            .absolute()
            .top(SPACE_2)
            .left(SPACE_2)
            .right(SPACE_2)
            .p(SPACE_2)
            .rounded(RADIUS_SMALL)
            .bg(SHELL)
            .text_size(TYPE_CAPTION)
            .text_color(ERROR)
            .flex()
            .flex_col()
            .children(notices.iter().map(|notice| div().child(notice.clone()))),
    )
}
