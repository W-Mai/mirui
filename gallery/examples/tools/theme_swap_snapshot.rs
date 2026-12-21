//! Renders the theme_swap layout to a PNG without opening an SDL window.

extern crate alloc;

use mirui::prelude::*;
use mirui::render::sw::SwRenderer;
use mirui::render::texture::ColorFormat;
use mirui::surface::FramebufferAccess;
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::Viewport;
use mirui::ui::Theme;
use mirui::ui::layout::FlexDirection;
use mirui::ui::render_system;
use mirui::ui::widgets::{Button, Checkbox, ProgressBar, Slider, Switch, TabBar, Text, TextInput};

use std::env;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;

const ACCENT: ColorToken = ColorToken::custom("accent");

fn dark_with_accent() -> Theme {
    Theme::dark().with(ACCENT, Color::rgb(255, 200, 60))
}

#[compose]
fn theme_panel() {
    ui! {
        Row (height: 44) {
            Button (
                grow: 1,
                height: 36,
                border_radius: 6,
                text_color: ColorToken::OnPrimary,
                normal_color: Color::rgb(40, 50, 70),
                pressed_color: Color::rgb(20, 25, 35)
            ) {
                Text ("Dark")
            } on Tap(|_| false)
            Button (
                grow: 1,
                height: 36,
                border_radius: 6,
                text_color: ColorToken::OnPrimary,
                normal_color: Color::rgb(0, 100, 200),
                pressed_color: Color::rgb(0, 70, 150)
            ) {
                Text ("Light")
            } on Tap(|_| false)
            Button (
                grow: 1,
                height: 36,
                border_radius: 6,
                text_color: ColorToken::OnPrimary,
                normal_color: Color::rgb(255, 105, 180),
                pressed_color: Color::rgb(200, 70, 140)
            ) {
                Text ("Custom")
            } on Tap(|_| false)
        }
    };

    ui! {
        Column (grow: 1) {
            Row (height: 28, align: AlignItems::Center) {
                View (width: 90) {
                    Text ("Slider")
                }
                Slider (
                    min: Fixed::ZERO,
                    max: Fixed::from_int(100),
                    grow: 1,
                    height: 20
                )
            }
            Row (height: 36, align: AlignItems::Center) {
                View (width: 90) {
                    Text ("Switch")
                }
                Switch (frame: (56, 28))
            }
            Row (height: 36, align: AlignItems::Center) {
                View (width: 90) {
                    Text ("Checkbox")
                }
                Checkbox (frame: 24, border_radius: 4)
            }
            Row (height: 28, align: AlignItems::Center) {
                View (width: 90) {
                    Text ("Progress")
                }
                ProgressBar (
                    value: Fixed::from_ratio(3, 5),
                    grow: 1,
                    height: 12,
                    border_radius: 6
                )
            }
            Row (height: 36, align: AlignItems::Center) {
                View (width: 90) {
                    Text ("Input")
                }
                TextInput (grow: 1, height: 28)
            }
            Row (height: 24, align: AlignItems::Center) {
                View (width: 90) {
                    Text ("Tabs")
                }
                TabBar (count: 3, grow: 1, height: 24) {
                    Spacer ()
                    Spacer ()
                    Spacer ()
                }
            }
        }
    };
}

fn main() {
    let out_path: PathBuf = env::args().nth(1).map(PathBuf::from).unwrap_or_else(|| {
        let dir = env::var("MIRUI_SNAPSHOT_DIR").unwrap_or_else(|_| ".local/screenshots".into());
        std::fs::create_dir_all(&dir).ok();
        let mut p = PathBuf::from(dir);
        p.push("theme_swap.png");
        p
    });

    let width: u16 = 480;
    let height: u16 = 320;

    let backend = FramebufSurface::builder(width, height, |_, _| {})
        .format(ColorFormat::RGBA8888)
        .build();
    let mut app: App<_, _> = App::new(backend);
    app.with_theme(dark_with_accent());

    let root = app
        .spawn_root()
        .ignore_safe_area()
        .bg_color(ColorToken::Surface)
        .layout(LayoutStyle {
            direction: FlexDirection::Column,
            width: Dimension::px(width as i32),
            height: Dimension::px(height as i32),
            padding: Padding::all(12),
            ..Default::default()
        })
        .id();

    app.compose(root, theme_panel());

    let world = &mut app.world;
    let viewport = Viewport::new(width, height, Fixed::ONE);
    render_system::try_update_layout(world, root, &viewport).expect("prepare snapshot layout");
    {
        let tex = app.backend.framebuffer();
        let mut renderer = SwRenderer::new(tex);
        renderer.viewport = viewport;
        render_system::render(world, root, &viewport, &mut renderer).unwrap();
    }

    let tex = app.backend.framebuffer();
    let pixel_view = tex.read_pixels().expect("read pixels");
    let pixels = pixel_view.bytes();
    let stride = pixel_view.stride();

    let ppm_path = out_path.with_extension("ppm");
    {
        let f = File::create(&ppm_path).expect("create ppm");
        let mut w = BufWriter::new(f);
        write!(w, "P6\n{width} {height}\n255\n").expect("ppm header");
        for y in 0..(height as usize) {
            for x in 0..(width as usize) {
                let i = y * stride + x * 4;
                w.write_all(&[pixels[i], pixels[i + 1], pixels[i + 2]])
                    .expect("ppm pixel");
            }
        }
    }

    let status = std::process::Command::new("python3")
        .args([
            "-c",
            &format!(
                "from PIL import Image; Image.open(r'{}').save(r'{}')",
                ppm_path.display(),
                out_path.display()
            ),
        ])
        .status();
    match status {
        Ok(s) if s.success() => {
            let _ = std::fs::remove_file(&ppm_path);
            eprintln!("saved {}", out_path.display());
        }
        _ => {
            eprintln!("PIL conversion failed; PPM left at {}", ppm_path.display());
        }
    }
}
