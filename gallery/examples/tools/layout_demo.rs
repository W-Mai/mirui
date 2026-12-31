use mirui::prelude::*;
use mirui::render::texture::{ColorFormat, Texture};
use mirui::render::{DrawCommand, Renderer, SwRenderer};
use mirui::types::Transform;
use mirui::ui::layout::{LayoutId, LayoutTree};
use sdl2::event::Event;
use sdl2::keyboard::Keycode;
use sdl2::pixels::PixelFormatEnum;

const W: u32 = 480;
const H: u32 = 320;

const COLORS: &[Color] = &[
    Color {
        r: 88,
        g: 166,
        b: 255,
        a: 255,
    },
    Color {
        r: 63,
        g: 185,
        b: 80,
        a: 255,
    },
    Color {
        r: 248,
        g: 81,
        b: 73,
        a: 255,
    },
    Color {
        r: 210,
        g: 168,
        b: 255,
        a: 255,
    },
    Color {
        r: 227,
        g: 179,
        b: 65,
        a: 255,
    },
];

fn draw_node(
    renderer: &mut SwRenderer,
    tree: &LayoutTree,
    id: LayoutId,
    clip: &Rect,
    depth: usize,
) {
    if depth > 0 {
        let color = COLORS[(depth - 1) % COLORS.len()];
        let command = DrawCommand::Fill {
            area: tree.rect(id),
            transform: Transform::IDENTITY,
            quad: None,
            color,
            radius: Fixed::ZERO,
            opa: 220,
        };
        renderer
            .draw_request(&mirui::render::DrawRequest::new(&command, *clip))
            .unwrap();
    }
    let children: Vec<LayoutId> = tree.children(id).collect();
    for child in children {
        draw_node(renderer, tree, child, clip, depth + 1);
    }
}

fn main() {
    // Build layout tree
    let mut tree = LayoutTree::new(LayoutStyle {
        direction: FlexDirection::Column,
        justify: JustifyContent::SpaceBetween,
        padding: Padding::px(20),
        width: Dimension::px(W as i32),
        height: Dimension::px(H as i32),
        ..Default::default()
    });
    let root = tree.root();

    // Top row: 3 equal boxes
    let top_row = tree.add_child(
        root,
        LayoutStyle {
            direction: FlexDirection::Row,
            justify: JustifyContent::SpaceBetween,
            height: Dimension::px(80),
            ..Default::default()
        },
    );
    for _ in 0..3 {
        tree.add_child(
            top_row,
            LayoutStyle {
                width: Dimension::px(130),
                height: Dimension::px(80),
                ..Default::default()
            },
        );
    }

    // Bottom row: grow
    let bottom_row = tree.add_child(
        root,
        LayoutStyle {
            direction: FlexDirection::Row,
            justify: JustifyContent::FlexStart,
            height: Dimension::px(160),
            ..Default::default()
        },
    );
    tree.add_child(
        bottom_row,
        LayoutStyle {
            grow: Fixed::from_f32(1.0),
            height: Dimension::px(160),
            ..Default::default()
        },
    );
    tree.add_child(
        bottom_row,
        LayoutStyle {
            grow: Fixed::from_f32(2.0),
            height: Dimension::px(160),
            ..Default::default()
        },
    );

    tree.compute(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(W as i32),
        Fixed::from_int(H as i32),
    );

    // Render
    let mut buf = vec![0u8; (W * H * 4) as usize];
    let clip = Rect {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        w: Fixed::from_int(W as i32),
        h: Fixed::from_int(H as i32),
    };
    let mut renderer = SwRenderer::new(
        Texture::new(&mut buf, W as u16, H as u16, ColorFormat::RGBA8888)
            .expect("valid pixel storage"),
    );

    // Background
    let background = DrawCommand::Fill {
        area: clip,
        transform: Transform::IDENTITY,
        quad: None,
        color: Color::rgb(30, 30, 46),
        radius: Fixed::ZERO,
        opa: 255,
    };
    renderer
        .draw_request(&mirui::render::DrawRequest::new(&background, clip))
        .unwrap();

    draw_node(&mut renderer, &tree, root, &clip, 0);
    renderer.flush().expect("submit drawing");

    // SDL window
    let sdl = sdl2::init().unwrap();
    let video = sdl.video().unwrap();
    let window = video
        .window("mirui - layout", W, H)
        .position_centered()
        .build()
        .unwrap();
    let mut canvas = window.into_canvas().build().unwrap();
    let tc = canvas.texture_creator();
    let mut texture = tc
        .create_texture_streaming(PixelFormatEnum::RGBA32, W, H)
        .unwrap();
    texture.update(None, &buf, (W * 4) as usize).unwrap();
    canvas.copy(&texture, None, None).unwrap();
    canvas.present();

    let mut event_pump = sdl.event_pump().unwrap();
    'running: loop {
        for event in event_pump.poll_iter() {
            match event {
                Event::Quit { .. }
                | Event::KeyDown {
                    keycode: Some(Keycode::Escape),
                    ..
                } => break 'running,
                _ => {}
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
}
