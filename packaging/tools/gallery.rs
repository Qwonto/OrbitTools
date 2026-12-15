//! Optional Linux source-art preview. Not compiled into installer EXEs.
//! rustc --edition=2021 -O tools/gallery.rs -o /tmp/gallery && /tmp/gallery docs/artwork.png
use std::ffi::{c_char, c_int, c_void, CString};
use std::ptr::NonNull;
#[path = "../art.rs"]
#[allow(dead_code)]
mod art;
type Raw = *mut c_void;
#[link(name = "libcairo.so.2", kind = "dylib", modifiers = "+verbatim")]
extern "C" {
    fn cairo_image_surface_create_for_data(
        data: *mut u8,
        format: c_int,
        width: c_int,
        height: c_int,
        stride: c_int,
    ) -> Raw;
    fn cairo_surface_destroy(surface: Raw);
    fn cairo_surface_write_to_png(surface: Raw, filename: *const c_char) -> c_int;
    fn cairo_create(surface: Raw) -> Raw;
    fn cairo_destroy(ctx: Raw);
    fn cairo_set_source_rgb(ctx: Raw, r: f64, g: f64, b: f64);
    fn cairo_select_font_face(ctx: Raw, name: *const c_char, slant: c_int, weight: c_int);
    fn cairo_set_font_size(ctx: Raw, pt: f64);
    fn cairo_move_to(ctx: Raw, x: f64, y: f64);
    fn cairo_show_text(ctx: Raw, txt: *const c_char);
    fn cairo_status(ctx: Raw) -> c_int;
}
fn main() {
    let output = CString::new(std::env::args().nth(1).expect("provide output PNG")).unwrap();
    let skip = std::env::args()
        .nth(2)
        .map(|s| s.parse::<usize>().unwrap())
        .unwrap_or(0);
    let rows: Vec<_> = include_str!("../assets/apps.tsv")
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .skip(skip)
        .take(10)
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .collect();
    let cols = if rows.len() % 5 == 0 {
        5
    } else if rows.len() % 4 == 0 {
        4
    } else {
        3
    };
    let (cell_w, cell_h) = (286, 254);
    let margin = 42;
    let (w, h) = (
        margin * 2 + cols * cell_w,
        margin * 2 + rows.len().div_ceil(cols) * cell_h + 89,
    );
    let mut surface = vec![0u8; w * h * 4];
    for bg in surface.chunks_exact_mut(4) {
        bg.copy_from_slice(&[26, 19, 16, 255]);
    }
    let mut labels = vec![
        (
            "Orbit Tools".to_owned(),
            margin,
            margin + 43,
            47.,
            [243, 246, 255],
            true,
        ),
        (
            "INSTALLER   /   ARTWORK".to_owned(),
            w - margin - 205,
            margin + 31,
            15.,
            [157, 163, 183],
            false,
        ),
    ];
    for (i, row) in rows.iter().enumerate() {
        let x = margin + (i % cols) * cell_w;
        let y = margin + 89 + (i / cols) * cell_h;
        let accent: [u8; 3] =
            std::array::from_fn(|j| u8::from_str_radix(&row[3][j * 2..j * 2 + 2], 16).unwrap());
        let img = art::render(i + skip, accent, art::W, art::H, 550., 87., 1.);
        for line in 0..art::H {
            let offset = ((line + y) * w + x) * 4;
            let source = (line * art::W + art::W - cell_w + 6) * 4;
            let len = (cell_w - 12) * 4;
            surface[offset..offset + len].copy_from_slice(&img[source..source + len]);
        }
        labels.push((
            format!("{:02}", i + skip + 1),
            x + 12,
            y + 27,
            15.,
            accent,
            false,
        ));
        labels.push((
            row[1].to_owned(),
            x + 12,
            y + 205,
            22.,
            [237, 240, 249],
            true,
        ));
    }
    // SAFETY: uncompressed 32-bit image layout, all backing bytes outlive the image and context.
    unsafe {
        let canvas = NonNull::new(cairo_image_surface_create_for_data(
            surface.as_mut_ptr(),
            1,
            w as i32,
            h as i32,
            (w * 4) as i32,
        ))
        .unwrap()
        .as_ptr();
        let ctx = NonNull::new(cairo_create(canvas)).unwrap().as_ptr();
        for (text, x, y, pt, rgb, bold) in labels {
            let face = CString::new(if bold {
                "DejaVu Sans"
            } else {
                "DejaVu Sans Mono"
            })
            .unwrap();
            let text = CString::new(text).unwrap();
            cairo_select_font_face(ctx, face.as_ptr(), 0, bold as i32);
            cairo_set_font_size(ctx, pt);
            let [r, g, b] = rgb.map(|c| f64::from(c) / 255.);
            cairo_set_source_rgb(ctx, r, g, b);
            cairo_move_to(ctx, x as f64, y as f64);
            cairo_show_text(ctx, text.as_ptr());
        }
        assert_eq!(cairo_status(ctx), 0);
        cairo_destroy(ctx);
        assert_eq!(cairo_surface_write_to_png(canvas, output.as_ptr()), 0);
        cairo_surface_destroy(canvas);
    }
}
