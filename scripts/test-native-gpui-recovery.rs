// Pure in-memory substitutes for the Windows types used by GPUI's recovery methods.
// test-native-gpui-recovery.py extracts the implementations from the pinned source.
#![allow(dead_code, non_snake_case)]

mod recovery {
    use std::{
        cell::{Cell, RefCell},
        future::Future,
        rc::{Rc, Weak},
        sync::Arc,
        task::{Context, Poll, Waker},
        time::Duration,
    };

    include!("actual.rs");

    mod log {
        macro_rules! info {
            ($($arg:tt)*) => {
                ()
            };
        }
        pub(super) use info;
        pub(super) use info as error;
    }

    type Result<T> = std::result::Result<T, &'static str>;
    trait Report<T> {
        fn context(self, _: &'static str) -> Self;
        fn log_err(self) -> Option<T>;
    }
    impl<T> Report<T> for Result<T> {
        fn context(self, _: &'static str) -> Self {
            self
        }
        fn log_err(self) -> Option<T> {
            self.ok()
        }
    }

    type HWND = u32;
    const BUFFER_COUNT: u32 = 2;
    const RENDER_TARGET_FORMAT: u32 = 1;
    fn DXGI_SWAP_CHAIN_FLAG(flags: u32) -> u32 {
        flags
    }
    pub(crate) struct DevicePixels(i32);
    pub(crate) struct Size<T> {
        width: T,
        height: T,
    }
    fn size(width: i32, height: i32) -> Size<DevicePixels> {
        Size {
            width: DevicePixels(width),
            height: DevicePixels(height),
        }
    }
    pub(crate) struct Scene;
    struct DirectXAtlas(Cell<u32>);
    pub(crate) trait PlatformAtlas {}
    impl PlatformAtlas for DirectXAtlas {}
    impl DirectXAtlas {
        fn new(device: &u32, _: &DeviceContext) -> Self {
            Self(Cell::new(*device))
        }
        fn handle_device_lost(&self, device: &u32, _: &DeviceContext) {
            self.0.set(*device);
        }
    }

    #[derive(Clone)]
    struct DeviceContext;
    impl DeviceContext {
        unsafe fn OMSetRenderTargets(&self, _: Option<&[Option<Lease>; 1]>, _: Option<()>) {}
        unsafe fn ClearState(&self) {}
        unsafe fn Flush(&self) {}
    }
    #[derive(Clone)]
    pub(crate) struct DirectXDevices {
        device: u32,
        device_context: DeviceContext,
        fault: Rc<Cell<Option<&'static str>>>,
        attempts: Rc<Cell<usize>>,
    }
    type DirectXRendererDevices = DirectXDevices;
    fn device(id: u32) -> DirectXDevices {
        DirectXDevices {
            device: id,
            device_context: DeviceContext,
            fault: Rc::default(),
            attempts: Rc::default(),
        }
    }
    impl DirectXDevices {
        fn check(&self, point: &'static str) -> Result<()> {
            if self.fault.get() == Some(point) {
                Err(point)
            } else {
                Ok(())
            }
        }
    }

    // DXGI requires the previous target AND all its views to be released.
    struct Lease(Rc<Cell<usize>>);
    impl Drop for Lease {
        fn drop(&mut self) {
            self.0.set(self.0.get().checked_sub(1).unwrap());
        }
    }
    struct SwapChain(DirectXDevices, Rc<Cell<usize>>);
    impl SwapChain {
        fn lease(&self) -> Lease {
            self.1.set(self.1.get() + 1);
            Lease(self.1.clone())
        }
        unsafe fn ResizeBuffers(&self, _: u32, _: u32, _: u32, _: u32, _: u32) -> Result<()> {
            assert_eq!(self.1.get(), 0);
            self.0.check("resize")
        }
    }
    fn create_resources(
        devices: &DirectXDevices,
        chain: &SwapChain,
        width: u32,
        height: u32,
    ) -> Result<(Lease, [Option<Lease>; 1], (), (), (), (), (u32, u32))> {
        let target = chain.lease();
        devices.check("view")?;
        let view = chain.lease();
        devices.check("intermediate")?;
        Ok((target, [Some(view)], (), (), (), (), (width, height)))
    }
    struct DirectXResources {
        swap_chain: SwapChain,
        width: u32,
        height: u32,
        render_target: Option<Lease>,
        render_target_view: [Option<Lease>; 1],
        path_intermediate_texture: (),
        path_intermediate_srv: (),
        path_intermediate_msaa_texture: (),
        path_intermediate_msaa_view: (),
        viewport: (u32, u32),
    }
    struct WindowSurface {
        devices: DirectXDevices,
        resources: DirectXResources,
    }
    impl WindowSurface {
        fn new(
            _: HWND,
            devices: &DirectXDevices,
            _: bool,
            atlas: Arc<DirectXAtlas>,
            w: u32,
            h: u32,
        ) -> Result<Self> {
            assert_eq!(atlas.0.get(), devices.device);
            devices.attempts.set(devices.attempts.get() + 1);
            devices.check("swap_chain")?;
            let mut resources = DirectXResources {
                swap_chain: SwapChain(devices.clone(), Rc::default()),
                width: 0,
                height: 0,
                render_target: None,
                render_target_view: [None],
                path_intermediate_texture: (),
                path_intermediate_srv: (),
                path_intermediate_msaa_texture: (),
                path_intermediate_msaa_view: (),
                viewport: (0, 0),
            };
            resources.recreate_resources(devices, w, h)?;
            devices.check("composition")?;
            Ok(Self {
                devices: devices.clone(),
                resources,
            })
        }
        fn draw(&mut self, _: &Scene) -> Result<()> {
            let r = &self.resources;
            assert_eq!(r.swap_chain.1.get(), 2);
            assert!(r.render_target_view[0].is_some());
            assert_eq!(r.viewport, (r.width, r.height));
            Ok(())
        }
    }

    #[test]
    fn incomplete_resize_never_draws_or_skips_retry() {
        for failure in ["resize", "view", "intermediate"] {
            for width in [1, 1920] {
                let gpu = device(1);
                let mut renderer = DirectXRenderer::new(7, &gpu, false).unwrap();
                let leases = renderer
                    .surface
                    .as_ref()
                    .unwrap()
                    .resources
                    .swap_chain
                    .1
                    .clone();
                gpu.fault.set(Some(failure));
                assert!(renderer.resize(size(1920, 1)).is_err());
                assert!(renderer.draw(&Scene).is_err());
                assert_eq!(leases.get(), 0);
                assert!(renderer.resize(size(width, 1)).is_err());
                gpu.fault.set(None);
                renderer.draw(&Scene).unwrap();
                assert_eq!(
                    renderer.surface.as_ref().unwrap().resources.viewport,
                    (width as u32, 1)
                );
                drop(renderer);
                assert_eq!(leases.get(), 0);
            }
        }
    }

    #[test]
    fn device_loss_after_resize_failure_survives_repeated_rebuild_and_drop() {
        for failure in ["swap_chain", "view", "intermediate", "composition"] {
            let first = device(1);
            let mut renderer = DirectXRenderer::new(1, &first, true).unwrap();
            first.fault.set(Some("resize"));
            assert!(renderer.resize(size(320, 240)).is_err());
            let second = device(2);
            second.fault.set(Some(failure));
            renderer.handle_device_lost(&second);
            for _ in 0..5 {
                assert!(renderer.prepare_surface().is_err());
                assert!(renderer.surface.is_none());
            }
            renderer.handle_device_lost(&device(3));
            renderer.draw(&Scene).unwrap();
            assert_eq!(
                renderer.surface.as_ref().unwrap().resources.viewport,
                (320, 240)
            );
            renderer.handle_device_lost(&second);
            assert!(renderer.draw(&Scene).is_err());
            drop(renderer);
        }
    }

    struct GPUState(u32);
    struct DirectWriteTextSystem(Cell<u32>);
    impl DirectWriteTextSystem {
        fn install_gpu_state(&self, text: GPUState) {
            self.0.set(text.0);
        }
    }
    thread_local! {
        static DRIVER_FAILURE: Cell<Option<&'static str>> = const { Cell::new(None) };
        static DRIVER_ATTEMPTS: Cell<u32> = const { Cell::new(0) };
    }
    impl DirectXDevices {
        fn new() -> Result<Self> {
            DRIVER_ATTEMPTS.set(DRIVER_ATTEMPTS.get() + 1);
            if DRIVER_FAILURE.get() == Some("device") {
                return Err("device");
            }
            Ok(device(9))
        }
    }
    impl GPUState {
        fn new(devices: &DirectXDevices) -> Result<Self> {
            if DRIVER_FAILURE.get() == Some("text") {
                return Err("text");
            }
            Ok(Self(devices.device))
        }
    }
    #[test]
    fn incomplete_platform_replacement_is_not_published() {
        for failure in ["device", "text"] {
            DRIVER_FAILURE.set(Some(failure));
            DRIVER_ATTEMPTS.set(0);
            assert!(recover_gpu_device().is_none());
            assert_eq!(DRIVER_ATTEMPTS.get(), 5);
        }
        DRIVER_FAILURE.set(None);
        let (gpu, text) = recover_gpu_device().unwrap();
        assert_eq!(gpu.device, text.0);
    }

    struct PlatformState {
        directx_devices: DirectXDevices,
        recovery_windows: Vec<Weak<WindowsWindowInner>>,
    }
    struct WindowsPlatformInner {
        state: RefCell<PlatformState>,
    }
    struct BackgroundExecutor(RefCell<Box<dyn FnMut(Duration)>>);
    impl BackgroundExecutor {
        async fn timer(&self, interval: Duration) {
            self.0.borrow_mut()(interval);
        }
    }
    struct WindowsWindowInner {
        hwnd: HWND,
        destroyed: Cell<bool>,
        rebuild_scene: Cell<bool>,
        state: RefCell<WindowState>,
    }
    struct WindowState {
        renderer: DirectXRenderer,
        callbacks: Callbacks,
    }
    struct Callbacks {
        request_frame: Option<Box<dyn FnMut(RequestFrameOptions)>>,
    }
    struct RequestFrameOptions {
        require_presentation: bool,
        force_render: bool,
    }
    struct Success;
    impl Success {
        fn ok(self) -> Result<()> {
            Ok(())
        }
    }
    unsafe fn ValidateRect(_: Option<HWND>, _: Option<()>) -> Success {
        Success
    }

    fn window(id: HWND) -> Rc<WindowsWindowInner> {
        Rc::new(WindowsWindowInner {
            hwnd: id,
            destroyed: Cell::new(false),
            rebuild_scene: Cell::new(false),
            state: RefCell::new(WindowState {
                renderer: DirectXRenderer::new(id, &device(1), false).unwrap(),
                callbacks: Callbacks {
                    request_frame: None,
                },
            }),
        })
    }
    fn platform(windows: &[&Rc<WindowsWindowInner>]) -> Rc<WindowsPlatformInner> {
        Rc::new(WindowsPlatformInner {
            state: RefCell::new(PlatformState {
                directx_devices: device(1),
                recovery_windows: windows.iter().map(|window| Rc::downgrade(window)).collect(),
            }),
        })
    }
    fn recover(
        platform: &WindowsPlatformInner,
        devices: &DirectXDevices,
        timer: impl FnMut(Duration) + 'static,
    ) {
        let text = DirectWriteTextSystem(Cell::new(1));
        let timer = BackgroundExecutor(RefCell::new(Box::new(timer)));
        let work =
            platform.install_gpu_recovery(&timer, &text, devices.clone(), GPUState(devices.device));
        let mut work = std::pin::pin!(work);
        let mut cx = Context::from_waker(Waker::noop());
        assert_eq!(work.as_mut().poll(&mut cx), Poll::Ready(()));
        assert_eq!(text.0.get(), devices.device);
        assert_eq!(
            platform.state.borrow().directx_devices.device,
            devices.device
        );
    }

    #[test]
    fn callbacks_can_mutate_registry_and_close_a_later_target() {
        let first = window(7);
        let victim = window(8);
        let reused = window(8);
        let expired = window(9);
        let ui = platform(&[&first, &victim, &expired]);
        drop(expired);
        victim.state.borrow_mut().callbacks.request_frame = Some(Box::new(|_| panic!("stale")));
        reused.state.borrow_mut().callbacks.request_frame = Some(Box::new(|_| panic!("reused")));
        let registered = Rc::downgrade(&ui);
        let old = victim.clone();
        let new = reused.clone();
        first.state.borrow_mut().callbacks.request_frame = Some(Box::new(move |frame| {
            assert!(frame.force_render);
            old.destroyed.set(true);
            let ui = registered.upgrade().unwrap();
            ui.state
                .borrow_mut()
                .recovery_windows
                .push(Rc::downgrade(&new));
        }));
        recover(&ui, &device(2), |delay| assert_eq!(delay.as_millis(), 200));
        assert!(victim.destroyed.get());
        assert_eq!(reused.state.borrow().renderer.devices.device, 1);
    }

    #[test]
    fn closed_during_retry_and_reused_before_force_draw() {
        let old = window(11);
        let reused = window(11);
        let ui = platform(&[&old]);
        old.state.borrow_mut().callbacks.request_frame = Some(Box::new(|_| panic!("closed")));
        let count = Rc::new(Cell::new(0));
        let drawn = count.clone();
        reused.state.borrow_mut().callbacks.request_frame = Some(Box::new(move |frame| {
            assert!(frame.force_render);
            drawn.set(drawn.get() + 1);
        }));
        let replacement = device(2);
        replacement.fault.set(Some("composition"));
        let registration = ui.clone();
        recover(&ui, &replacement, move |delay| {
            if delay.as_millis() == 100 {
                old.destroyed.set(true);
                registration
                    .state
                    .borrow_mut()
                    .recovery_windows
                    .push(Rc::downgrade(&reused));
            }
        });
        assert_eq!(replacement.attempts.get(), 1);
        assert_eq!(count.get(), 1);
    }

    #[test]
    fn failed_recovery_is_bounded_and_a_minimized_window_rebuilds_on_restore() {
        let minimized = window(1);
        let ui = platform(&[&minimized]);
        let next = device(2);
        next.fault.set(Some("swap_chain"));
        let delays = Rc::new(RefCell::new(vec![]));
        let observed = delays.clone();
        recover(&ui, &next, move |delay| {
            observed.borrow_mut().push(delay.as_millis())
        });
        assert_eq!(delays.borrow().as_slice(), &[100, 100, 100, 100, 200]);
        assert_eq!(next.attempts.get(), 5);
        assert!(minimized.rebuild_scene.get());
        next.fault.set(None);
        let frames = Rc::new(RefCell::new(vec![]));
        let received = frames.clone();
        minimized.state.borrow_mut().callbacks.request_frame = Some(Box::new(move |frame| {
            received.borrow_mut().push(frame.force_render);
        }));
        minimized.draw_window(1, false);
        minimized.state.borrow_mut().renderer.draw(&Scene).unwrap();
        minimized.draw_window(1, false);
        assert_eq!(frames.borrow().as_slice(), &[true, false]);
        assert_eq!(next.attempts.get(), 6);
    }

    #[test]
    fn transient_failure_recovers_and_a_paint_during_the_delay_uses_a_new_scene() {
        let visible = window(3);
        let ui = platform(&[&visible]);
        let next = device(2);
        next.fault.set(Some("composition"));
        let frames = Rc::new(RefCell::new(vec![]));
        let received = frames.clone();
        visible.state.borrow_mut().callbacks.request_frame = Some(Box::new(move |frame| {
            received.borrow_mut().push(frame.force_render);
        }));
        let active = visible.clone();
        let good = next.clone();
        recover(&ui, &next, move |delay| {
            if delay.as_millis() == 100 {
                good.fault.set(None);
            } else {
                active.draw_window(3, false);
                active.state.borrow_mut().renderer.draw(&Scene).unwrap();
            }
        });
        visible.draw_window(3, false);
        assert_eq!(frames.borrow().as_slice(), &[true, true, false]);
        assert_eq!(next.attempts.get(), 2);
    }
}
