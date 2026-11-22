//! GPUI presentation for the dependency-free reference renderer.
use std::{cell::Cell, rc::Rc};

use gpui::{AnyElement, PathBuilder, canvas, div, point, prelude::*, px, rgb};
use steelgum::preview::{PreviewCamera, boxes};

use super::{View, camera::Orbit, frame::FrameInput};

pub(super) fn element(
    view: View,
    orbit: Rc<Cell<Orbit>>,
    record_bounds: impl Fn(gpui::Bounds<gpui::Pixels>, f32) + 'static,
) -> AnyElement {
    let background = color(super::frame::effective_environment(&view).background);
    div()
        .size_full()
        .bg(background)
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    record_bounds(bounds, window.scale_factor());
                    let [width, height] = [bounds.size.width.0, bounds.size.height.0];
                    if width < 1. || height < 1. {
                        return;
                    }
                    let frame = FrameInput::new(&view, orbit.get(), [width as u32, height as u32]);
                    let camera = PreviewCamera {
                        eye: frame.camera.position.to_array(),
                        clip_from_world: frame
                            .camera
                            .clip_from_world(frame.size)
                            .transpose()
                            .to_cols_array_2d(),
                    };
                    let faces = boxes(
                        &camera,
                        frame.visible_objects(),
                        frame.environment,
                        frame.flat_lighting(),
                    );
                    let screen = |[x, y]: [f32; 2]| {
                        bounds.origin
                            + point(px((1. + x) * width * 0.5), px((1. - y) * height * 0.5))
                    };
                    for face in faces {
                        let mut path = PathBuilder::fill();
                        path.move_to(screen(face.points[0]));
                        for &point in &face.points[1..] {
                            path.line_to(screen(point));
                        }
                        path.close();
                        if let Ok(path) = path.build() {
                            window.paint_path(path, color(face.color));
                        }
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

fn color([r, g, b]: [u8; 3]) -> gpui::Rgba {
    rgb((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b))
}
