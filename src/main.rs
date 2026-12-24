mod actions;
mod app;
mod buttons;
mod config;
mod device;
mod hidpp;
mod login;
mod model;
mod scene;
mod theme;
mod tray;
mod update;

use eframe::egui;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        // Print everything the attached Logitech devices report about themselves.
        Some("--probe") => {
            hidpp::probe();
            return Ok(());
        }
        // --render out.png [width height] [yaw,pitch ...]   (offscreen, for development)
        Some("--render") => {
            render(&args);
            return Ok(());
        }
        // --icon out.png   (the app icon, rendered from the same model)
        Some("--icon") => {
            let path = args.get(1).cloned().unwrap_or_else(|| "icon.png".into());
            scene::render_png(&path, 1024, 1024, &[(50.0, 32.0)], 1, (0, 0, 0), (scene::BODY, scene::ACCENT), &[], 39.0, true);
            return Ok(());
        }
        // --glyph out.png   (the menu bar icon, enlarged, for development)
        Some("--glyph") => {
            let path = args.get(1).cloned().unwrap_or_else(|| "glyph.png".into());
            let size = 216;
            let file = std::fs::File::create(&path).expect("create the image file");
            let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), size, size);
            encoder.set_color(png::ColorType::Rgba);
            encoder.write_header().and_then(|mut w| w.write_image_data(&tray::glyph(size))).expect("write the image");
            return Ok(());
        }
        Some("--selftest") => {
            actions::selftest();
            return Ok(());
        }
        _ => {}
    }

    // --hidden is how the login entry starts us: running, with no window in the way.
    let hidden = args.iter().any(|a| a == "--hidden");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("MX Driver")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([980.0, 640.0])
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false),
        ..Default::default()
    };
    eframe::run_native("MX Driver", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, hidden)))))
}

fn render(args: &[String]) {
    let path = args.get(1).cloned().unwrap_or_else(|| "render.png".into());
    let w: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(700);
    let h: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(560);
    let mut views: Vec<(f32, f32)> = args
        .iter()
        .skip(4)
        .filter_map(|s| {
            let (a, b) = s.split_once(',')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        })
        .collect();
    if views.is_empty() {
        views = vec![(-55.0, 28.0), (40.0, 30.0), (-90.0, 8.0), (0.0, 80.0), (180.0, 20.0), (90.0, 10.0)];
    }
    let cols = if views.len() > 1 { 2 } else { 1 };
    let env = |k: &str| std::env::var(k).ok().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let anchors: Vec<glam::Vec3> =
        if env("ANCHORS") == 1 { model::PARTS.iter().map(|p| p.anchor).collect() } else { Vec::new() };
    let body = std::env::var("BODY").ok().and_then(|s| u32::from_str_radix(&s, 16).ok()).unwrap_or(scene::BODY);
    let dist = std::env::var("DIST").ok().and_then(|s| s.parse().ok()).unwrap_or(scene::DEFAULT_DIST);
    scene::render_png(&path, w, h, &views, cols, (0, env("SEL") as u8, 0), (body, scene::ACCENT), &anchors, dist, false);
}
