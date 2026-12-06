//! The render thread behind a live view. A [`Worker`] owns one [`Painter`],
//! which draws one kind of content (a scene, or an Asset Studio subject)
//! into a texture on GPUI's own device. The newest request replaces a
//! waiting one, and each drawn frame is published for the canvas to sample.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, ensure};
use gpui::GpuCanvasContext;
use gpui_wgpu::WgpuRenderer;

use super::{presentation, screenshot};
use crate::viewport::PendingScreenshot;
use steelgum_platform::error_chain::ErrorChain;

pub(super) const GPU_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_QUEUED_CAPTURES: usize = 4;

/// What a painter is asked to draw.
pub(super) trait Request: Clone + Send + Sync + 'static {
    /// Pixels to render, after the quality's render scale.
    fn render_size(&self) -> [u32; 2];
    /// Whether two requests draw the same image, so the second needs no render.
    fn same_frame(&self, other: &Self) -> bool;
}

/// Draws one kind of content with Bevy on the shared GPU device. It is
/// created on the render thread and never leaves it.
pub(super) trait Painter: Sized {
    type Request: Request;

    fn new(device: Arc<wgpu::Device>, queue: Arc<wgpu::Queue>, size: [u32; 2]) -> Result<Self>;

    /// Draw `request` at `size` pixels and return the rendered texture.
    fn paint(&mut self, request: &Self::Request, size: [u32; 2]) -> Result<wgpu::TextureView>;

    /// What the person should know about the last frame, such as content
    /// drawn in a fallback form, each naming what and why.
    fn notices(&self) -> Vec<String>;
}

pub(super) struct Frame<R> {
    pub request: R,
    pub image: presentation::Texture,
    /// The painter's notices for this frame, shown over the view.
    pub notices: Vec<String>,
}

type CaptureReply = mpsc::Sender<Result<screenshot::Readback>>;

enum Work<R> {
    Draw(R),
    Capture(R, CaptureReply),
}

struct State<R> {
    request: Option<R>,
    captures: VecDeque<(R, CaptureReply)>,
    latest: Option<Arc<Frame<R>>>,
    frames: u64,
    stopped: bool,
    error: Option<String>,
}

impl<R> Default for State<R> {
    fn default() -> Self {
        Self {
            request: None,
            captures: VecDeque::new(),
            latest: None,
            frames: 0,
            stopped: false,
            error: None,
        }
    }
}

struct Mailbox<R> {
    state: Mutex<State<R>>,
    ready: Condvar,
}

impl<R> Default for Mailbox<R> {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            ready: Condvar::new(),
        }
    }
}

impl<R> Mailbox<R> {
    /// The state, even after a panic on another thread poisoned the lock:
    /// the render thread records its own failure, so the data stays usable.
    fn lock(&self) -> MutexGuard<'_, State<R>> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn next(&self) -> Option<Work<R>> {
        let mut state = self.lock();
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
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }
}

pub(super) struct Worker<P: Painter> {
    mailbox: Arc<Mailbox<P::Request>>,
    last_request: Option<P::Request>,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
}

impl<P: Painter> Worker<P> {
    pub fn start(gpu: &mut GpuCanvasContext, wake: async_channel::Sender<()>) -> Result<Self> {
        let device = gpu.try_device::<WgpuRenderer>();
        #[cfg(all(test, target_os = "linux"))]
        let device = device.or_else(|| gpu.try_device::<gpui_wgpu::WgpuHeadlessRenderer>());
        let (device, queue) =
            device.ok_or_else(|| anyhow!("GPUI is not using the wgpu renderer"))?;
        let mailbox = Arc::new(Mailbox::<P::Request>::default());
        let (requests, worker_device, worker_queue) = (
            Arc::clone(&mailbox),
            Arc::clone(&device),
            Arc::clone(&queue),
        );
        std::thread::Builder::new()
            .name("Steelgum viewport".into())
            .spawn(move || {
                let result = catch_unwind(AssertUnwindSafe(|| {
                    render::<P>(&requests, worker_device, worker_queue, &wake)
                }));
                let message = match result {
                    Ok(Ok(())) => return,
                    Ok(Err(error)) => ErrorChain(error.as_ref()).to_string(),
                    Err(panic) => panic
                        .downcast_ref::<String>()
                        .map(String::as_str)
                        .or_else(|| panic.downcast_ref::<&str>().copied())
                        .unwrap_or("The render thread panicked")
                        .to_owned(),
                };
                steelgum_platform::log::error(format_args!("Viewport could not render: {message}"));
                let mut state = requests.lock();
                state.stopped = true;
                state.error = Some(message);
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

    pub fn request(&mut self, request: P::Request) {
        if self
            .last_request
            .as_ref()
            .is_some_and(|previous| previous.same_frame(&request))
        {
            return;
        }
        let mut state = self.mailbox.lock();
        if !state.stopped {
            self.last_request = Some(request.clone());
            // Input arriving during a render supersedes the waiting frame.
            state.request = Some(request);
            self.mailbox.ready.notify_one();
        }
    }

    pub fn latest(&self) -> Option<Arc<Frame<P::Request>>> {
        self.mailbox.lock().latest.clone()
    }

    pub fn discard_pending(&mut self) {
        let mut state = self.mailbox.lock();
        state.request = None;
        self.last_request = None;
        for (_, reply) in state.captures.drain(..) {
            let _ = reply.send(Err(anyhow!("The preview is paused")));
        }
    }

    pub fn waiting_for(&self, presented: Option<&Frame<P::Request>>) -> bool {
        self.last_request
            .as_ref()
            .is_some_and(|request| presented.is_none_or(|frame| !frame.request.same_frame(request)))
    }

    pub fn error(&self) -> Option<String> {
        self.mailbox.lock().error.clone()
    }

    pub fn frames(&self) -> u64 {
        self.mailbox.lock().frames
    }

    pub fn capture(&self, frame: Arc<Frame<P::Request>>) -> PendingScreenshot {
        let device = Arc::clone(&self.device);
        let queue = Arc::clone(&self.queue);
        Box::new(move || {
            let copy = screenshot::Readback::start(&device, &queue, &frame.image.texture)?;
            drop(frame);
            copy.png()
        })
    }

    pub fn capture_framed(&self, request: P::Request) -> Result<PendingScreenshot> {
        let (reply, capture) = mpsc::channel();
        let mut state = self.mailbox.lock();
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

impl<P: Painter> Drop for Worker<P> {
    fn drop(&mut self) {
        let mut state = self.mailbox.lock();
        state.stopped = true;
        state.captures.clear();
        state.request = None;
        self.mailbox.ready.notify_one();
    }
}

fn render<P: Painter>(
    mailbox: &Mailbox<P::Request>,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    wake: &async_channel::Sender<()>,
) -> Result<()> {
    let mut painter: Option<P> = None;
    let mut presentation = presentation::Presentation::default();
    while let Some(work) = mailbox.next() {
        let request = match &work {
            Work::Draw(request) | Work::Capture(request, _) => request,
        };
        let size = request.render_size();
        let painter = match &mut painter {
            Some(painter) => painter,
            slot @ None => slot.insert(P::new(Arc::clone(&device), Arc::clone(&queue), size)?),
        };
        presentation.wait_for_room(&device)?;
        let rendered = painter.paint(request, size)?;
        ensure!(
            rendered.texture().width() == size[0] && rendered.texture().height() == size[1],
            "The viewport returned an image with the wrong dimensions"
        );
        match work {
            Work::Draw(request) => {
                let image = presentation.publish(&device, &queue, rendered.texture())?;
                let notices = painter.notices();
                let mut state = mailbox.lock();
                state.latest = Some(Arc::new(Frame {
                    request,
                    image,
                    notices,
                }));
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
