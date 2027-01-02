#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod changelog;
mod documents;
mod explorer_ops;
mod icons;
mod lsp;
mod projects;
mod runtime;
mod settings;
mod templates;
mod theme;
mod tools;
mod workspace;

fn main() -> eframe::Result {
    let mut window_size = [1440.0, 900.0];
    let mut is_capture = false;
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--window-size" => {
                let requested = args.next().and_then(|value| {
                    let (width, height) = value.split_once('x')?;
                    let width = width.parse::<u32>().ok()?;
                    let height = height.parse::<u32>().ok()?;
                    if !(960..=8192).contains(&width) || !(640..=8192).contains(&height) {
                        return None;
                    }
                    Some([width as f32, height as f32])
                });
                if let Some(requested) = requested {
                    window_size = requested;
                } else {
                    window_size = [1440.0, 900.0];
                    eprintln!(
                        "Black Hole: --window-size requer LARGURAxALTURA entre 960x640 e 8192x8192. Usando 1440x900."
                    );
                }
            }
            "--screenshot" => {
                is_capture = true;
                args.next();
            }
            "--open" | "--stdin-line" => {
                args.next();
            }
            "--run-on-start" => {}
            _ => (),
        }
    }
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("Black Hole IDE")
        .with_icon(icons::window_icon())
        .with_inner_size(window_size)
        .with_min_inner_size([960.0, 640.0]);
    if is_capture {
        viewport = viewport.with_active(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Black Hole",
        options,
        Box::new(|cc| Ok(Box::new(app::BlackHoleApp::new(cc)))),
    )
}
