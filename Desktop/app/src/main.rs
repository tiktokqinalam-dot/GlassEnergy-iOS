#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(windows)]
fn main() -> eframe::Result {
    use glass_energy::{
        monitor::{Monitor, data_directory},
        ui::{GlassApp, setup_style},
    };
    let demo = std::env::args().any(|arg| arg == "--demo");
    if !demo && !claim_instance() { return Ok(()); }
    let smoke = std::env::args().any(|arg|arg=="--smoke-test");
    let monitor = match Monitor::new(data_directory(), demo) {
        Ok(m) => m,
        Err(e) => {
            show_error(&e.to_string());
            return Ok(());
        }
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Glass Energy")
            .with_inner_size([1280., 860.])
            .with_min_inner_size([1000., 720.])
            .with_decorations(false)
            .with_transparent(true),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Glass Energy",
        options,
        Box::new(move |cc| {
            setup_style(&cc.egui_ctx, &monitor.config);
            let mut app = GlassApp::new(monitor);
            app.acrylic = enable_acrylic(cc, app.settings.dark);
            app.monitor.spawn();
            Ok(Box::new(NativeApp {app,smoke,started:std::time::Instant::now()}))
        }),
    )
}
#[cfg(windows)]
struct NativeApp {app:glass_energy::ui::GlassApp,smoke:bool,started:std::time::Instant}
#[cfg(windows)]
impl eframe::App for NativeApp {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.app.show(ctx);
        if self.smoke && self.started.elapsed().as_secs()>=3 {ctx.send_viewport_cmd(egui::ViewportCommand::Close);ctx.request_repaint();}
    }
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::TRANSPARENT.to_array()
    }
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.app
            .monitor
            .stop
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}
#[cfg(windows)]
fn enable_acrylic(cc: &eframe::CreationContext<'_>, dark: bool) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: isize, attribute: u32, value: *const i32, size: u32) -> i32;
    }
    if let Ok(handle) = cc.window_handle() {
        if let RawWindowHandle::Win32(win) = handle.as_raw() {
            let rounded = 2;
            let backdrop = 3;
            let dark_mode = i32::from(dark);
            unsafe {
                DwmSetWindowAttribute(win.hwnd.get(), 20, &dark_mode, 4);
                DwmSetWindowAttribute(win.hwnd.get(), 33, &rounded, 4);
                return DwmSetWindowAttribute(win.hwnd.get(), 38, &backdrop, 4) == 0;
            }
        }
    }
    false
}
#[cfg(windows)]
fn show_error(text: &str) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(hwnd: isize, text: *const u16, title: *const u16, flags: u32) -> i32;
    }
    let message: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let title: Vec<u16> = "Glass Energy".encode_utf16().chain(Some(0)).collect();
    unsafe {
        MessageBoxW(0, message.as_ptr(), title.as_ptr(), 0x10);
    }
}
#[cfg(not(windows))]
fn main() {
    eprintln!(
        "Glass Energy is a native Windows application. Use cargo test --lib for portable protocol checks."
    );
}

#[cfg(windows)]
fn claim_instance()->bool {
    #[link(name="kernel32")]
    unsafe extern "system" {fn CreateMutexW(attributes:*const std::ffi::c_void,owner:i32,name:*const u16)->isize;fn GetLastError()->u32;}
    #[link(name="user32")]
    unsafe extern "system" {fn FindWindowW(class:*const u16,title:*const u16)->isize;fn ShowWindow(window:isize,command:i32)->i32;fn SetForegroundWindow(window:isize)->i32;}
    let name:Vec<u16>="GlassEnergy.Desktop".encode_utf16().chain(Some(0)).collect();
    unsafe {
        let handle=CreateMutexW(std::ptr::null(),0,name.as_ptr());
        if handle!=0 && GetLastError()==183 {
            let title:Vec<u16>="Glass Energy".encode_utf16().chain(Some(0)).collect();
            let window=FindWindowW(std::ptr::null(),title.as_ptr());
            if window!=0{ShowWindow(window,9);SetForegroundWindow(window);}
            return false;
        }
    }
    true
}
