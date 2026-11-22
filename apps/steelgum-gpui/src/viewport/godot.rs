//! Optional LibGodot worker. The editor supplies scene and camera snapshots and
//! paints the worker's RGBA frames without transferring input to its window.
use std::{
    cell::{Cell, RefCell},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};
use gpui::{AnyElement, Corners, RenderImage, canvas, div, prelude::*};

use super::{View, camera::Orbit, external::snapshot_at};
use crate::{
    settings::RenderScale,
    ui::{note, tokens::SPACE_4},
};

// The worker protocol rejects dimensions larger than this (see host.cpp).
const MAX_FRAME_SIDE: u32 = 2048;
const MAX_MOVING_FRAME_SIDE: u32 = 960;
const CAMERA_SETTLE_TIME: Duration = Duration::from_millis(140);

#[derive(Default)]
pub(super) struct Preview {
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    worker: Option<Worker>,
    displayed: Option<Frame>,
    failure: Option<String>,
    motion: CameraMotion,
}

#[derive(Default)]
struct CameraMotion {
    orbit: Option<Orbit>,
    settle_at: Option<Instant>,
    wake_at: Option<Instant>,
}

impl CameraMotion {
    fn update(&mut self, orbit: Orbit, now: Instant) -> (bool, Option<Duration>) {
        if self.orbit.replace(orbit).is_some_and(|last| last != orbit) {
            self.settle_at = Some(now + CAMERA_SETTLE_TIME);
        }
        let remaining = self
            .settle_at
            .and_then(|deadline| deadline.checked_duration_since(now))
            .filter(|remaining| !remaining.is_zero());
        let wake_after = remaining.filter(|_| self.wake_at.is_none_or(|wake| wake <= now));
        if let Some(delay) = wake_after {
            self.wake_at = Some(now + delay);
        }
        (remaining.is_some(), wake_after)
    }
}

#[derive(Clone)]
struct Request {
    view: View,
    orbit: Orbit,
    size: [u32; 2],
    moving: bool,
}

impl Request {
    fn same_as(&self, other: &Self) -> bool {
        self.size == other.size
            && self.moving == other.moving
            && self.orbit == other.orbit
            && self.view.same_transform_context(&other.view)
            && self.view.same_rendering(&other.view)
            && self.view.environment == other.view.environment
            && self.view.quality == other.view.quality
    }
}

struct Frame {
    request: Request,
    image: Arc<RenderImage>,
}

type Reply = Arc<Mutex<Option<Result<Frame>>>>;

struct Worker {
    child: Option<Child>,
    _project: tempfile::TempDir,
    requests: async_channel::Sender<Request>,
    reply: Reply,
    last: Option<Request>,
}

impl Worker {
    fn start(ready: async_channel::Sender<()>) -> Result<Self> {
        let executable = std::env::current_exe()?;
        let runtime = executable
            .parent()
            .context("Could not find Steelgum’s executable folder")?
            .join("libgodot");
        let host = runtime_file(&runtime, "host", "STEELGUM_LIBGODOT_HOST")?;
        let library = runtime_file(&runtime, "libgodot.so", "STEELGUM_LIBGODOT")?;
        let project = tempfile::tempdir()?;
        fs::write(
            project.path().join("project.godot"),
            include_str!("../../../../tools/libgodot-probe/project.godot"),
        )?;
        fs::write(
            project.path().join("renderer.gd"),
            include_str!("../../../../tools/libgodot-probe/renderer.gd"),
        )?;
        let mut child = Command::new(&host)
            .arg(library)
            .arg(project.path())
            .arg("--worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .with_context(|| {
                format!("Could not start {}", std::path::Path::new(&host).display())
            })?;
        let input = child.stdin.take().expect("piped worker stdin");
        let output = child.stdout.take().expect("piped worker stdout");

        let (requests, incoming) = async_channel::bounded(1);
        let reply: Reply = Arc::default();
        let writes = Arc::clone(&reply);
        std::thread::spawn(move || {
            if let Err(error) = run_worker(input, output, incoming, &writes, &ready) {
                publish(&writes, &ready, Err(error));
            }
        });
        Ok(Self {
            child: Some(child),
            _project: project,
            requests,
            reply,
            last: None,
        })
    }

    fn submit(&mut self, request: Request) {
        if self
            .last
            .as_ref()
            .is_some_and(|last| last.same_as(&request))
        {
            return;
        }
        let last = request.clone();
        // Keep the latest camera pose while the worker renders the current frame.
        if self.requests.force_send(request).is_ok() {
            self.last = Some(last);
        }
    }

    fn take_reply(&self) -> Option<Result<Frame>> {
        self.reply.lock().ok()?.take()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

fn publish(reply: &Reply, ready: &async_channel::Sender<()>, frame: Result<Frame>) {
    if let Ok(mut latest) = reply.lock() {
        *latest = Some(frame);
    }
    let _ = ready.try_send(());
}

fn run_worker(
    mut input: impl Write,
    mut output: impl Read,
    incoming: async_channel::Receiver<Request>,
    reply: &Reply,
    ready: &async_channel::Sender<()>,
) -> Result<()> {
    let mut magic = [0; 8];
    output
        .read_exact(&mut magic)
        .context("Godot closed before starting. Check the launch terminal for renderer errors.")?;
    ensure!(&magic == b"SGRGBA01", "Unsupported Godot renderer protocol");
    let mut index = 0_u32;
    while let Ok(request) = incoming.recv_blocking() {
        let image = render(&mut input, &mut output, &request, index)?;
        index = index.wrapping_add(1);
        publish(reply, ready, Ok(Frame { request, image }));
    }
    Ok(())
}

fn render(
    input: &mut impl Write,
    output: &mut impl Read,
    request: &Request,
    index: u32,
) -> Result<Arc<RenderImage>> {
    #[derive(serde::Serialize)]
    struct Scene {
        width: u32,
        height: u32,
        antialias: bool,
        #[serde(flatten)]
        snapshot: super::external::Snapshot,
    }

    let [width, height] = request.size;
    let body = serde_json::to_vec(&Scene {
        width,
        height,
        antialias: !request.moving,
        snapshot: snapshot_at(&request.view, request.orbit, request.size),
    })?;
    ensure!(
        body.len() <= 8 * 1024 * 1024,
        "Scene exceeds the current Godot preview limit"
    );
    for value in [body.len() as u32, width, height] {
        input.write_all(&value.to_le_bytes())?;
    }
    input.write_all(&body)?;
    input.flush()?;
    read_frame(output, index, request.size)
}

fn read_frame(
    output: &mut impl Read,
    index: u32,
    [width, height]: [u32; 2],
) -> Result<Arc<RenderImage>> {
    let mut read = || {
        let mut value = [0; 4];
        output.read_exact(&mut value)?;
        Ok::<_, std::io::Error>(u32::from_le_bytes(value))
    };
    ensure!(
        [read()?, read()?, read()?] == [index, width, height],
        "Godot frame header did not match the request"
    );
    let mut pixels = vec![0; (width * height * 4) as usize];
    output.read_exact(&mut pixels)?;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let image = image::RgbaImage::from_raw(width, height, pixels)
        .context("Invalid Godot frame dimensions")?;
    Ok(Arc::new(RenderImage::new([image::Frame::new(image)])))
}

impl Preview {
    pub fn displayed_camera(&self, view: &View) -> Option<Orbit> {
        let state = self.state.borrow();
        state.worker.as_ref()?;
        let displayed = state.displayed.as_ref()?;
        displayed
            .request
            .view
            .same_transform_context(view)
            .then_some(displayed.request.orbit)
    }

    pub fn stop(&self) {
        let mut state = self.state.borrow_mut();
        state.worker = None;
        state.failure = None;
        state.motion = CameraMotion::default();
    }

    pub fn element(
        self: &Rc<Self>,
        view: View,
        orbit: Rc<Cell<Orbit>>,
        paused: Rc<Cell<bool>>,
        ready: async_channel::Sender<()>,
        record_bounds: impl Fn(gpui::Bounds<gpui::Pixels>, f32) + 'static,
    ) -> AnyElement {
        let preview = Rc::clone(self);
        let issue = self.state.borrow().failure.clone();
        div()
            .size_full()
            .when_some(issue, |panel, error| panel.child(note(error).p(SPACE_4)))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        let device_scale = window.scale_factor();
                        record_bounds(bounds, device_scale);
                        if paused.get() {
                            return;
                        }
                        let mut state = preview.state.borrow_mut();
                        if state.failure.is_some() {
                            return;
                        }
                        if state.worker.is_none() {
                            match Worker::start(ready.clone()) {
                                Ok(worker) => state.worker = Some(worker),
                                Err(error) => {
                                    state.failure = Some(format!("{error:#}"));
                                    let _ = ready.try_send(());
                                    return;
                                }
                            }
                        }
                        let physical_pixels = [bounds.size.width.0, bounds.size.height.0]
                            .map(|length| (length * device_scale).round() as u32);
                        let camera = orbit.get();
                        let (moving, wake_after) = state.motion.update(camera, Instant::now());
                        if let Some(delay) = wake_after {
                            let background = cx.background_executor();
                            let timer = background.timer(delay);
                            let ready = ready.clone();
                            background
                                .spawn(async move {
                                    timer.await;
                                    let _ = ready.try_send(());
                                })
                                .detach();
                        }
                        let size = preview_size(physical_pixels, view.quality.render_scale, moving);
                        let worker = state.worker.as_mut().expect("worker initialized above");
                        worker.submit(Request {
                            view: view.clone(),
                            orbit: camera,
                            size,
                            moving,
                        });
                        if let Some(result) = worker.take_reply() {
                            match result {
                                Ok(frame) => {
                                    if let Some(old) = state.displayed.replace(frame) {
                                        let _ = window.drop_image(old.image);
                                    }
                                }
                                Err(error) => {
                                    state.failure = Some(format!("Godot preview: {error:#}"));
                                    state.worker = None;
                                    let _ = ready.try_send(());
                                    return;
                                }
                            }
                        }
                        if let Some(frame) = &state.displayed
                            && frame.request.view.same_transform_context(&view)
                            && let Err(error) = window.paint_image(
                                bounds,
                                bounds,
                                Corners::default(),
                                Arc::clone(&frame.image),
                                0,
                                false,
                            )
                        {
                            state.failure =
                                Some(format!("Could not display the Godot frame: {error:#}"));
                            state.worker = None;
                            let _ = ready.try_send(());
                        }
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }
}

fn preview_size(pixels: [u32; 2], render_scale: RenderScale, moving: bool) -> [u32; 2] {
    let mut scaled = render_scale.target_size(pixels);
    let limit = if moving {
        scaled = RenderScale::ThreeQuarters.target_size(scaled);
        MAX_MOVING_FRAME_SIDE
    } else {
        MAX_FRAME_SIDE
    };
    let [width, height] = scaled;
    let longest = width.max(height).max(limit);
    [width, height].map(|side| {
        let side = u64::from(side) * u64::from(limit);
        ((side / u64::from(longest)) as u32).max(2)
    })
}

fn runtime_file(directory: &Path, name: &str, variable: &str) -> Result<PathBuf> {
    let path = std::env::var_os(variable).map_or_else(|| directory.join(name), PathBuf::from);
    ensure!(
        path.is_file(),
        "Godot runtime file is missing at {}. Set {variable} to its location.",
        path.display()
    );
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_size_uses_render_scale_before_the_worker_limit() {
        assert_eq!(
            preview_size([1920, 1080], RenderScale::Full, false),
            [1920, 1080]
        );
        assert_eq!(
            preview_size([3840, 2160], RenderScale::Half, false),
            [1920, 1080]
        );
        assert_eq!(
            preview_size([3840, 2160], RenderScale::Full, false),
            [2048, 1152]
        );
        assert_eq!(
            preview_size([2160, 3840], RenderScale::Full, false),
            [1152, 2048]
        );
        assert_eq!(
            preview_size([3840, 2160], RenderScale::Full, true),
            [960, 540]
        );
        assert_eq!(
            preview_size([960, 640], RenderScale::Full, true),
            [720, 480]
        );
        assert_eq!(preview_size([1, 0], RenderScale::Half, true), [2, 2]);
    }

    #[test]
    fn camera_motion_reschedules_one_wake_to_restore_full_quality() {
        let mut motion = CameraMotion::default();
        let mut camera = Orbit::default();
        let start = Instant::now();
        let first_move = start + Duration::from_millis(10);
        let next_move = first_move + Duration::from_millis(50);
        assert_eq!(motion.update(camera, start), (false, None));
        camera.rotate(1., 0.);
        assert_eq!(
            motion.update(camera, first_move),
            (true, Some(CAMERA_SETTLE_TIME))
        );
        camera.rotate(1., 0.);
        assert_eq!(motion.update(camera, next_move), (true, None));
        assert_eq!(
            motion.update(camera, first_move + CAMERA_SETTLE_TIME),
            (true, Some(next_move - first_move)),
        );
        assert_eq!(
            motion.update(camera, next_move + CAMERA_SETTLE_TIME),
            (false, None)
        );
    }
}
