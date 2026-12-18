mod app;
#[cfg(target_os = "macos")]
mod native_menu;
mod shortcuts;

fn main() -> eframe::Result {
    let mut path = None;
    let mut software = false;
    for arg in std::env::args_os().skip(1) {
        if arg == "--software" {
            software = true;
        } else if arg == "--help" || arg == "-h" {
            println!(
                "voir — a quiet, fast image viewer\n\nUsage: voir [--software] [IMAGE]\n\n--software  Select a CPU rendering adapter (e.g. Mesa lavapipe).\n\nDrop an image or press Ctrl+O to open. Ctrl+, edits keyboard shortcuts."
            );
            return Ok(());
        } else if path.is_none() {
            path = Some(std::path::PathBuf::from(arg));
        } else {
            eprintln!("Usage: voir [--software] [IMAGE]");
            return Ok(());
        }
    }
    let _ = rayon::ThreadPoolBuilder::new()
        .num_threads(std::thread::available_parallelism().map_or(2, |n| n.get().min(4)))
        .build_global();
    let mut options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("voir")
            // Matches assets/voir.desktop, so desktops show the launcher's name and icon.
            .with_app_id("voir")
            // wgpu chooses the surface alpha mode once, when creating the window.
            .with_transparent(true)
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size(app::MIN_WINDOW)
            .with_drag_and_drop(true),
        ..Default::default()
    };
    if software {
        options.wgpu_options.wgpu_setup = eframe::egui_wgpu::WgpuSetup::CreateNew(
            eframe::egui_wgpu::WgpuSetupCreateNew {
                power_preference: eframe::wgpu::PowerPreference::LowPower,
                native_adapter_selector: Some(std::sync::Arc::new(|adapters, _surface| {
                    adapters.iter().find(|a| a.get_info().device_type == eframe::wgpu::DeviceType::Cpu).cloned().ok_or_else(|| "No CPU rendering adapter found. Install Mesa lavapipe (Vulkan software renderer).".into())
                })),
                ..eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle()
            },
        );
    }
    eframe::run_native(
        "voir",
        options,
        Box::new(move |cc| Ok(Box::new(app::Voir::new(cc, path)))),
    )
}
