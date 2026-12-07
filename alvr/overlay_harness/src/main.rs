//! ALVR overlay test harness: runs the overlay client UI (`alvr_overlay_client`) as a desktop
//! OpenXR app with a fake PC server, so the UI can be driven and inspected on Meta XR Simulator
//! (and by AI agents through Meta XR Operator) without a headset or a streaming session.
//!
//! Usage: alvr_overlay_harness [--persist <dir>]
//!   --persist <dir>  load/save overlay layout and prefs there (default: fresh state every run)

mod fake_server;
mod harness;
mod test_pattern;
mod tools;
#[cfg(windows)]
mod xr_app;
#[cfg(windows)]
mod xr_tools;

#[cfg(windows)]
fn main() {
    use std::sync::{Arc, atomic::AtomicBool};

    alvr_common::log::set_max_level(alvr_common::log::LevelFilter::Info);
    struct StderrLogger;
    impl alvr_common::log::Log for StderrLogger {
        fn enabled(&self, _: &alvr_common::log::Metadata) -> bool {
            true
        }
        fn log(&self, record: &alvr_common::log::Record) {
            eprintln!("[{}] {}", record.level(), record.args());
        }
        fn flush(&self) {}
    }
    alvr_common::log::set_logger(&StderrLogger).ok();

    let mut args = std::env::args().skip(1);
    let mut storage_dir = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--persist" => storage_dir = args.next().map(Into::into),
            other => {
                eprintln!(
                    "unknown argument {other}\nusage: alvr_overlay_harness [--persist <dir>]"
                );
                std::process::exit(2);
            }
        }
    }

    let quit = Arc::new(AtomicBool::new(false));
    if let Err(e) = xr_app::run(xr_app::Options { storage_dir }, quit) {
        eprintln!("error: {e:?}");
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("alvr_overlay_harness currently supports Windows (D3D11) only");
    std::process::exit(1);
}
