#![windows_subsystem = "windows"]

mod app;

fn main() -> Result<(), slint::PlatformError> {
    // Managers spawn onto tokio; keep a runtime entered on the UI thread.
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let _guard = rt.enter();
    app::run()
}
