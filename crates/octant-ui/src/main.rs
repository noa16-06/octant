use octant_ui::{link::Socket, App};

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_app_id("octant")
            .with_title("Octant")
            .with_inner_size([1120.0, 760.0])
            .with_min_inner_size([940.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "octant",
        options,
        Box::new(|context| {
            octant_ui::theme::apply(&context.egui_ctx);
            Ok(Box::new(App::new(Box::new(Socket::default()))))
        }),
    )
}
