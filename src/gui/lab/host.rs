//! Both backends feed the same GPUI window interface. Never present the target.
use super::*;
use gpui::{AsyncApp, Size};
use std::future::Future;
use std::time::Instant as Wall;

struct Blank;
impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub enum Driver<'a> {
    Native(&'a mut AsyncApp),
    Wgpu(&'a mut HeadlessAppContext),
}
impl Driver<'_> {
    // Both contexts use TestPlatform. Bind the GPUI test event helpers to the
    // existing AppCell so they exercise the window that renders the evidence.
    pub fn visual(&self, win: AnyWindowHandle) -> Result<gpui::VisualTestContext> {
        let Self::Wgpu(app) = self else {
            anyhow::bail!("requires a GPUI TestWindow")
        };
        let mut test = gpui::TestAppContext::single();
        test.app = app.app.clone();
        test.background_executor = app.background_executor.clone();
        test.foreground_executor = app.foreground_executor.clone();
        Ok(gpui::VisualTestContext::from_window(win, &test))
    }
    pub fn update<R>(
        &mut self,
        win: AnyWindowHandle,
        f: impl FnOnce(&mut Window, &mut App) -> R,
    ) -> Result<R> {
        match self {
            Self::Native(cx) => cx.update_window(win, |_, w, cx| f(w, cx)),
            Self::Wgpu(cx) => cx.update_window(win, |_, w, cx| f(w, cx)),
        }
    }
    pub fn config(&mut self, cfg: &Display) {
        let configure = |cx: &mut App| cx.set_reduce_motion(!cfg.motion);
        match self {
            Self::Native(cx) => cx.update(configure),
            Self::Wgpu(cx) => cx.update(configure),
        }
    }
    pub async fn pump(&mut self, ms: u64) {
        let duration = Duration::from_millis(ms);
        match self {
            Self::Native(cx) => cx.background_executor().timer(duration).await,
            Self::Wgpu(cx) => {
                cx.run_until_parked();
                cx.advance_clock(duration);
                cx.run_until_parked();
            }
        }
    }
    pub async fn open(&mut self, cfg: &Display) -> Result<AnyWindowHandle> {
        let dims = cfg.dims();
        let win: AnyWindowHandle = match self {
            Self::Native(cx) => {
                let opts = WindowOptions {
                    show: false,
                    focus: false,
                    ..options("UI Lab", Bounds::new(point(raw(0.), raw(0.)), dims))
                };
                cx.open_window(opts, |_, cx| cx.new(|_| Blank))
                    .await?
                    .into()
            }
            Self::Wgpu(cx) => {
                let window = cx.open_window(dims, |_, cx| cx.new(|_| Blank))?;
                cx.simulate_window_scale_factor_change(window.into(), cfg.scale);
                window.into()
            }
        };
        if let Err(e) = self.resize(win, dims).await {
            self.close(win);
            return Err(e);
        }
        let scale = self.update(win, |w, _| w.scale_factor())?;
        if scale != cfg.scale {
            self.close(win);
            anyhow::bail!("measured DPI {scale}, requested {}", cfg.scale)
        }
        Ok(win)
    }
    pub fn close(&mut self, win: AnyWindowHandle) {
        let _ = self.update(win, |w, _| w.remove_window());
    }
    pub async fn resize(&mut self, win: AnyWindowHandle, want: Size<Pixels>) -> Result<()> {
        if self.update(win, |w, _| w.viewport_size())? != want {
            match self {
                Self::Native(_) => self.update(win, |w, _| w.resize(want))?,
                Self::Wgpu(_) => self.visual(win)?.simulate_resize(want),
            }
        }
        let start = Wall::now();
        for _ in 0..100 {
            self.pump(5).await;
            let got = self.update(win, |w, _| w.viewport_size())?;
            if got == want {
                return Ok(());
            }
            if start.elapsed() > Duration::from_secs(3) {
                break;
            }
        }
        let got = self.update(win, |w, _| w.viewport_size())?;
        anyhow::bail!("viewport timeout, wanted {want:?}, got {got:?}")
    }
}

pub(super) struct Headless {
    pub app: HeadlessAppContext,
    // Keep GPUI's Windows text services alive until the test platform drops.
    #[cfg(windows)]
    _platform: gpui_platform_windows::WindowsPlatform,
}

pub(super) fn headless() -> Result<Headless> {
    use gpui_renderer_wgpu::WgpuHeadlessRenderer;
    // The Windows build requests the DirectWrite family name for Phosphor.
    // Using a different shaper here can substitute unrelated private-use glyphs.
    #[cfg(windows)]
    let platform = gpui_platform_windows::WindowsPlatform::new(false)?;
    #[cfg(windows)]
    let text = gpui::Platform::text_system(&platform);
    #[cfg(not(windows))]
    let text = Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("DejaVu Sans"));
    let mut app = HeadlessAppContext::with_platform(text, Arc::new(()), || {
        Ok(Some(Box::new(WgpuHeadlessRenderer::new()?)))
    });
    app.update(skin::load_faces);
    Ok(Headless {
        app,
        #[cfg(windows)]
        _platform: platform,
    })
}

pub fn launch(wgpu: bool, suite: Suite) -> Result<(usize, usize)> {
    if wgpu {
        let mut host = headless()?;
        // All headless steps advance the GPUI dispatcher synchronously.
        let mut driver = Driver::Wgpu(&mut host.app);
        let mut task = std::pin::pin!(suite.run(&mut driver));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        match task.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(r) => r,
            _ => anyhow::bail!("Unexpected native await on headless driver"),
        }
    } else {
        let result = Arc::new(Mutex::new(None));
        let out = result.clone();
        application()
            .with_quit_mode(QuitMode::Explicit)
            .run(move |cx| {
                skin::load_faces(cx);
                cx.spawn(async move |cx| {
                    let r = suite.run(&mut Driver::Native(cx)).await;
                    *out.lock().unwrap() = Some(r);
                    cx.update(|cx| cx.quit());
                })
                .detach();
            });
        let r = result
            .lock()
            .unwrap()
            .take()
            .context("GPUI exited before the last checkpoint")?;
        r
    }
}
