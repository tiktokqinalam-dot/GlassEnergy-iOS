use egui::{
    Rect, TextureId,
    epaint::{ImageData, Primitive},
    pos2,
};
use glass_energy::{
    monitor::Monitor,
    ui::{GlassApp, setup_style},
};
use std::{collections::HashMap, fs::File, io::BufWriter};
fn main() {
    let width = if std::env::args().any(|v| v == "--small") {
        1040usize
    } else {
        1280usize
    };
    let height = if std::env::args().any(|v| v == "--short") {
        740usize
    } else if std::env::args().any(|v| v == "--small") {
        970usize
    } else {
        860usize
    };
    let dir = std::env::temp_dir().join("glass-rust-preview");
    let monitor = Monitor::new(dir, true).unwrap();
    let ctx = egui::Context::default();
    setup_style(&ctx, &monitor.config);
    let mut app = GlassApp::new(monitor);
    let flags: Vec<String> = std::env::args().collect();
    app.acrylic = flags.iter().any(|v| v == "--acrylic");
    app.settings.dark = !flags.iter().any(|v| v == "--light");
    setup_style(&ctx, &app.settings);
    if flags.iter().any(|v| v == "--disconnected") {
        let mut s = app.monitor.state.lock().unwrap();
        s.demo = false;
        s.values.clear();
        s.last_update = None;
        s.status = "Подключение".into();
        s.error = "Ожидаем подключение инвертора".into();
    }
    if flags.iter().any(|v| v == "--saved-servers") {
        for (name, url) in [
            (
                "Домашняя станция",
                "https://server.example:42721/v1/snapshot",
            ),
            (
                "Резервный сервер",
                "https://backup.example:42721/v1/snapshot",
            ),
        ] {
            let config = glass_energy::cloud::CloudConfig {
                url: url.into(),
                token: "a".repeat(43),
                certificate_sha256: "b".repeat(64),
                enabled: true,
            };
            glass_energy::cloud::remember(&mut app.settings.connection_history, &config, name);
        }
    }
    if flags.iter().any(|v| v == "--full-battery") {
        let mut s = app.monitor.state.lock().unwrap();
        for (key, value) in [
            ("battery_percent", 100.),
            ("battery_voltage", 28.2),
            ("battery_average_power", 0.),
            ("grid_power", 446.),
            ("output_power", 399.),
        ] {
            s.values.insert(key.into(), value);
        }
    }
    if flags.iter().any(|v| v == "--chart-check") {
        let mut s = app.monitor.state.lock().unwrap();
        let end = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs_f64();
        s.history = (0..1200)
            .filter(|i| !((350..850).contains(i)))
            .map(|i| glass_energy::monitor::Sample {
                ts: end - 3600. + i as f64 * 3.,
                load: 350. + 35. * (i as f64 / 20.).sin(),
                voltage:26.5-i as f64*0.0002,
                soc:Some(80.-i as f64*0.01),
                battery:-450.+20.*(i as f64/30.).sin(),
                ..Default::default()
            })
            .collect();
    }
    if flags.iter().any(|v| v == "--warning-check") {
        app.monitor
            .state
            .lock()
            .unwrap()
            .faults
            .insert("warning_code".into(), 65.);
    }
    if flags.iter().any(|v|v=="--history"){app.preview_tab("history");}
    if flags.iter().any(|v|v=="--settings"){app.preview_tab("settings");}
    if flags.iter().any(|v|v=="--details"){app.preview_tab("device");}
    let mut textures: HashMap<TextureId, egui::ColorImage> = HashMap::new();
    let mut shapes = vec![];
    let mut ppp = 1.;
    for frame_number in 0..5 {
        let click = if flags.iter().any(|v| v == "--details") {
            pos2(width as f32 - 90., 228.)
        } else if flags.iter().any(|v|v=="--history") {
            pos2(90.,225.)
        } else {
            pos2(90., 365.)
        };
        let input = egui::RawInput {
            time: Some(frame_number as f64 * 0.25),
            screen_rect: Some(Rect::from_min_max(
                pos2(0., 0.),
                pos2(width as f32, height as f32),
            )),
            events: if false && flags.iter().any(|v| v == "--settings" || v == "--details" || v == "--history")
                && frame_number > 0
            {
                vec![
                    egui::Event::PointerMoved(click),
                    egui::Event::PointerButton {
                        pos: click,
                        button: egui::PointerButton::Primary,
                        pressed: frame_number == 1,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            } else {
                vec![]
            },
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| app.show(ctx));
        for (id, delta) in output.textures_delta.set {
            let ImageData::Color(image) = delta.image;
            if let Some([ox, oy]) = delta.pos {
                let target = textures.get_mut(&id).unwrap();
                for y in 0..image.size[1] {
                    for x in 0..image.size[0] {
                        target.pixels[(oy + y) * target.size[0] + ox + x] =
                            image.pixels[y * image.size[0] + x];
                    }
                }
            } else {
                textures.insert(id, (*image).clone());
            }
        }
        shapes = output.shapes;
        ppp = output.pixels_per_point;
    }
    let jobs = ctx.tessellate(shapes, ppp);
    let background = if flags.iter().any(|v| v == "--white") {
        [255., 255., 255., 255.]
    } else {
        [0., 0., 0., 255.]
    };
    let mut pixels = vec![background; width * height];
    for job in jobs {
        let Primitive::Mesh(mesh) = job.primitive else {
            continue;
        };
        let tex = &textures[&mesh.texture_id];
        for triangle in mesh.indices.chunks_exact(3) {
            let a = mesh.vertices[triangle[0] as usize];
            let b = mesh.vertices[triangle[1] as usize];
            let c = mesh.vertices[triangle[2] as usize];
            let pa = a.pos * ppp;
            let pb = b.pos * ppp;
            let pc = c.pos * ppp;
            let minx =
                pa.x.min(pb.x)
                    .min(pc.x)
                    .max(job.clip_rect.left() * ppp)
                    .floor()
                    .max(0.) as usize;
            let maxx =
                pa.x.max(pb.x)
                    .max(pc.x)
                    .min(job.clip_rect.right() * ppp)
                    .ceil()
                    .min(width as f32) as usize;
            let miny =
                pa.y.min(pb.y)
                    .min(pc.y)
                    .max(job.clip_rect.top() * ppp)
                    .floor()
                    .max(0.) as usize;
            let maxy =
                pa.y.max(pb.y)
                    .max(pc.y)
                    .min(job.clip_rect.bottom() * ppp)
                    .ceil()
                    .min(height as f32) as usize;
            let denom = (pb.y - pc.y) * (pa.x - pc.x) + (pc.x - pb.x) * (pa.y - pc.y);
            if denom.abs() < 0.00001 {
                continue;
            }
            let colors = [a.color.to_array(), b.color.to_array(), c.color.to_array()];
            for y in miny..maxy {
                for x in minx..maxx {
                    let fx = x as f32 + 0.5;
                    let fy = y as f32 + 0.5;
                    let u = ((pb.y - pc.y) * (fx - pc.x) + (pc.x - pb.x) * (fy - pc.y)) / denom;
                    let v = ((pc.y - pa.y) * (fx - pc.x) + (pa.x - pc.x) * (fy - pc.y)) / denom;
                    let w = 1. - u - v;
                    if u < 0. || v < 0. || w < 0. {
                        continue;
                    }
                    let uv = a.uv.to_vec2() * u + b.uv.to_vec2() * v + c.uv.to_vec2() * w;
                    let tx = (uv.x * tex.size[0] as f32)
                        .floor()
                        .clamp(0., (tex.size[0] - 1) as f32) as usize;
                    let ty = (uv.y * tex.size[1] as f32)
                        .floor()
                        .clamp(0., (tex.size[1] - 1) as f32) as usize;
                    let texture = tex.pixels[ty * tex.size[0] + tx].to_array();
                    let mut src = [0f32; 4];
                    for i in 0..4 {
                        src[i] = (colors[0][i] as f32 * u
                            + colors[1][i] as f32 * v
                            + colors[2][i] as f32 * w)
                            * texture[i] as f32
                            / 255.;
                    }
                    let dst = &mut pixels[y * width + x];
                    for i in 0..4 {
                        dst[i] = src[i] + dst[i] * (1. - src[3] / 255.);
                    }
                }
            }
        }
    }
    let data: Vec<u8> = pixels
        .into_iter()
        .flat_map(|p| p.into_iter().map(|v| v.clamp(0., 255.) as u8))
        .collect();
    let path = std::env::args().nth(1).unwrap_or("preview.png".into());
    let file = BufWriter::new(File::create(&path).unwrap());
    let mut encoder = png::Encoder::new(file, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&data)
        .unwrap();
    println!("Rendered {path}");
}
