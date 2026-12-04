use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, ensure};
use gpui::GpuCanvasContext;
use gpui_wgpu::WgpuRenderer;

use super::{Orbit, Renderer, View, presentation, screenshot};
use crate::viewport::PendingScreenshot;

pub(super) const GPU_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_QUEUED_CAPTURES: usize = 4;

#[derive(Clone)]
pub(super) struct FrameRequest {
    pub view: View,
    pub viewport_size: [u32; 2],
    pub orbit: Orbit,
}

impl FrameRequest {
    fn render_size(&self) -> [u32; 2] {
        self.view
            .quality
            .render_scale
            .target_size(self.viewport_size)
    }

    fn same_frame(&self, other: &Self) -> bool {
        self.viewport_size == other.viewport_size
            && self.orbit == other.orbit
            && self.view.same_transform_context(&other.view)
            && self.view.same_rendering(&other.view)
            && self.view.environment == other.view.environment
            && self.view.quality == other.view.quality
            && self.view.preview == other.view.preview
            && self.view.active_handle == other.view.active_handle
            && self.view.event_position == other.view.event_position
    }
}

pub(super) struct Frame {
    pub request: FrameRequest,
    pub image: presentation::Texture,
}

type CaptureReply = mpsc::Sender<Result<screenshot::Readback>>;

enum Work {
    Draw(FrameRequest),
    Capture(FrameRequest, CaptureReply),
}

#[derive(Default)]
struct State {
    request: Option<FrameRequest>,
    captures: VecDeque<(FrameRequest, CaptureReply)>,
    latest: Option<Arc<Frame>>,
    frames: u64,
    stopped: bool,
    error: Option<String>,
}

#[derive(Default)]
struct Mailbox {
    state: Mutex<State>,
    ready: Condvar,
}

impl Mailbox {
    fn next(&self) -> Option<Work> {
        let mut state = self.state.lock().expect("viewport mailbox poisoned");
        loop {
            if state.stopped {
                return None;
            }
            if let Some((request, reply)) = state.captures.pop_front() {
                return Some(Work::Capture(request, reply));
            }
            if let Some(request) = state.request.take() {
                return Some(Work::Draw(request));
            }
            state = self.ready.wait(state).expect("viewport mailbox poisoned");
        }
    }
}

pub(super) struct Worker {
    mailbox: Arc<Mailbox>,
    last_request: Option<FrameRequest>,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
}

impl Worker {
    pub fn start(gpu: &mut GpuCanvasContext, wake: async_channel::Sender<()>) -> Result<Self> {
        let device = gpu.try_device::<WgpuRenderer>();
        #[cfg(all(test, target_os = "linux"))]
        let device = device.or_else(|| gpu.try_device::<gpui_wgpu::WgpuHeadlessRenderer>());
        let (device, queue) =
            device.ok_or_else(|| anyhow!("GPUI is not using the wgpu renderer"))?;
        let mailbox = Arc::new(Mailbox::default());
        let (requests, worker_device, worker_queue) = (
            Arc::clone(&mailbox),
            Arc::clone(&device),
            Arc::clone(&queue),
        );
        std::thread::Builder::new()
            .name("Steelgum viewport".into())
            .spawn(move || {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    render(&requests, worker_device, worker_queue, &wake)
                }));
                let error = match result {
                    Ok(Ok(())) => return,
                    Ok(Err(error)) => format!("{error:#}"),
                    Err(panic) => panic
                        .downcast_ref::<String>()
                        .map(String::as_str)
                        .or_else(|| panic.downcast_ref::<&str>().copied())
                        .unwrap_or("The render thread panicked")
                        .to_owned(),
                };
                eprintln!("Viewport could not render: {error}");
                let mut state = requests.state.lock().expect("viewport mailbox poisoned");
                state.stopped = true;
                state.error = Some(error);
                state.captures.clear();
                state.request = None;
                let _ = wake.try_send(());
            })
            .context("Could not start the viewport render thread")?;
        Ok(Self {
            mailbox,
            last_request: None,
            device,
            queue,
        })
    }

    pub fn request(&mut self, request: FrameRequest) {
        if self
            .last_request
            .as_ref()
            .is_some_and(|previous| previous.same_frame(&request))
        {
            return;
        }
        let mut state = self
            .mailbox
            .state
            .lock()
            .expect("viewport mailbox poisoned");
        if !state.stopped {
            self.last_request = Some(request.clone());
            // Input arriving during a render supersedes the waiting frame.
            state.request = Some(request);
            self.mailbox.ready.notify_one();
        }
    }

    pub fn latest(&self) -> Option<Arc<Frame>> {
        self.mailbox
            .state
            .lock()
            .expect("viewport mailbox poisoned")
            .latest
            .clone()
    }

    pub fn discard_pending(&mut self) {
        let mut state = self
            .mailbox
            .state
            .lock()
            .expect("viewport mailbox poisoned");
        state.request = None;
        self.last_request = None;
        for (_, reply) in state.captures.drain(..) {
            let _ = reply.send(Err(anyhow!("The scene preview is paused")));
        }
    }

    pub fn waiting_for(&self, presented: Option<&Frame>) -> bool {
        self.last_request
            .as_ref()
            .is_some_and(|request| presented.is_none_or(|frame| !frame.request.same_frame(request)))
    }

    pub fn error(&self) -> Option<String> {
        self.mailbox
            .state
            .lock()
            .expect("viewport mailbox poisoned")
            .error
            .clone()
    }

    pub fn frames(&self) -> u64 {
        self.mailbox
            .state
            .lock()
            .expect("viewport mailbox poisoned")
            .frames
    }

    pub fn capture(&self, frame: Arc<Frame>) -> PendingScreenshot {
        let device = Arc::clone(&self.device);
        let queue = Arc::clone(&self.queue);
        Box::new(move || {
            let copy = screenshot::Readback::start(&device, &queue, &frame.image.texture)?;
            drop(frame);
            copy.png()
        })
    }

    pub fn capture_framed(&self, request: FrameRequest) -> Result<PendingScreenshot> {
        let (reply, capture) = mpsc::channel();
        let mut state = self
            .mailbox
            .state
            .lock()
            .expect("viewport mailbox poisoned");
        ensure!(!state.stopped, "The viewport render thread stopped");
        ensure!(
            state.captures.len() < MAX_QUEUED_CAPTURES,
            "Too many viewport captures are queued"
        );
        state.captures.push_back((request, reply));
        self.mailbox.ready.notify_one();
        Ok(Box::new(move || {
            capture
                .recv_timeout(GPU_TIMEOUT)
                .context("The viewport did not render the capture")??
                .png()
        }))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let mut state = self
            .mailbox
            .state
            .lock()
            .expect("viewport mailbox poisoned");
        state.stopped = true;
        state.captures.clear();
        state.request = None;
        self.mailbox.ready.notify_one();
    }
}

fn render(
    mailbox: &Mailbox,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    wake: &async_channel::Sender<()>,
) -> Result<()> {
    let mut renderer = None;
    let mut presentation = presentation::Presentation::default();
    while let Some(work) = mailbox.next() {
        let request = match &work {
            Work::Draw(request) | Work::Capture(request, _) => request,
        };
        let size = request.render_size();
        let renderer = match &mut renderer {
            Some(renderer) => renderer,
            slot @ None => slot.insert(Renderer::new(
                Arc::clone(&device),
                Arc::clone(&queue),
                size,
            )?),
        };
        presentation.wait_for_room(&device)?;
        renderer.render_frame(&request.view, size, request.orbit)?;
        let rendered = renderer.texture()?;
        ensure!(
            rendered.texture().width() == size[0] && rendered.texture().height() == size[1],
            "The viewport returned an image with the wrong dimensions"
        );
        match work {
            Work::Draw(request) => {
                let image = presentation.publish(&device, &queue, rendered.texture())?;
                let mut state = mailbox.state.lock().expect("viewport mailbox poisoned");
                state.latest = Some(Arc::new(Frame { request, image }));
                state.frames += 1;
                let _ = wake.try_send(());
            }
            Work::Capture(_, reply) => {
                // A framed capture never replaces the published viewport texture.
                let _ = reply.send(screenshot::Readback::start(
                    &device,
                    &queue,
                    rendered.texture(),
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn visible_request<'a>(
    frame: &'a Option<Arc<Frame>>,
    view: &View,
    size: [u32; 2],
) -> Option<&'a FrameRequest> {
    let displayed = &frame.as_ref()?.request;
    (displayed.viewport_size == size
        && Arc::ptr_eq(&displayed.view.review, &view.review)
        && displayed.view.same_rendering(view)
        && displayed.view.quality.hide_editor_overlays == view.quality.hide_editor_overlays
        && displayed.view.before == view.before
        && displayed.view.top_down == view.top_down
        && displayed.view.focus == view.focus)
        .then_some(displayed)
}
