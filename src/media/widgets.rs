use super::*;
use std::fmt::Write;
mod clocks;

pub(crate) const WIDGET_PREVIEW_SCALE: f32 = 2.;

const ICONS: [&str; 3] = [
    "M-5 -5H5V5H-5ZM-2 -2H2V2H-2ZM-2 -7V-5M2 -7V-5M-2 5V7M2 5V7M-7 -2H-5M-7 2H-5M5 -2H7M5 2H7",
    "M0 -7C-2 -3.8 -5 -.3 -5 2A5 5 0 0 0 5 2C5 -.3 2 -3.8 0 -7ZM-2.4 2Q-2 4 0 4.4",
    "M-9 -6H-7V6M-7 -4H7V4H-7M-4 6H3M-4.3 0A1.8 1.8 0 1 1 -.7 0A1.8 1.8 0 1 1 -4.3 0M1 0A1.8 1.8 0 1 1 4.6 0A1.8 1.8 0 1 1 1 0",
];
const STAR: &str = "M0 -7Q.55 -.7 5 0Q.55 .7 0 7Q-.55 .7 -5 0Q-.55 -.7 0 -7Z";

fn relic(svg: &mut String, width: f32, height: f32, opacity: f32) {
    let (x, y) = (width / 2., height / 2.);
    let (right, bottom) = (width - 8., height - 26.);
    write!(svg,r##"<path d="M{x} 12Q{} 12 8 26V{bottom}Q{} {} {x} {}Q{} {} {right} {bottom}V26Q{} 12 {x} 12Z" fill="#100d19" fill-opacity="{opacity}" stroke="#e8bd80" stroke-width=".74"/>"##,x-30.,x-30.,height-12.,height-12.,x+30.,height-12.,x+30.).unwrap();
    for (cy, flip) in [(16., 1), (height - 16., -1)] {
        write!(svg,r##"<g transform="translate({x} {cy}) scale(1 {flip})" stroke="#e8bd80" stroke-width=".85">"##).unwrap();
        for mirror in [1, -1] {
            write!(svg,r##"<g transform="scale({mirror} 1)">
                <path d="M0 -2C8 -2 8 -10 8 -13C11 -6 9 -.8 3 1C12 -2 18 -10 25 -5C18 -6 18 -1 12 0C19 -1 22 2 26 0M4 2Q10 3 12 10Q7 9 4 2"/>
                <path d="M10 -1Q17 -7 20 -5M12 1Q17 5 22 4" stroke="#fff0cf" stroke-width=".65"/>
                <path d="M{} 35V14Q{} 7 {} 6" opacity=".7" stroke-width=".65"/></g>"##,x-12.,x-16.,x-30.).unwrap();
        }
        write!(svg,r##"<path d="M0 -11L4 -5L0 1L-4 -5Z" fill="#311720"/><path transform="translate(0 -5) scale(.6)" d="{STAR}" stroke="none" fill="#fff0cf"/></g>"##).unwrap();
    }
    for cx in [8., right] {
        write!(svg,r##"<g transform="translate({cx} {y})"><path d="M0 -8L5 0L0 8L-5 0Z" fill="#180f18" stroke="#e8bd80" stroke-width=".8"/><path transform="scale(.65)" d="{STAR}" fill="#fff0cf"/></g>"##).unwrap();
    }
}

fn plate(w: &Widget, svg: &mut String) {
    let (width, height) = w.size();
    let opacity = w.opacity as f32 / 100.;
    match w.style {
        RELIC=> relic(svg,width,height,opacity),
        PULSE=>write!(svg,r##"<rect x="1" y="1" width="{}" height="{}" rx="17" fill="#0b0e17" fill-opacity="{opacity}" stroke="#e1eaff" stroke-opacity=".24" stroke-width=".8"/>"##,width-2.,height-2.).unwrap(),
        SPINE=>write!(svg,r##"<defs><linearGradient id="rail"><stop stop-color="#05070f"/><stop offset=".67" stop-color="#06070e" stop-opacity=".8"/><stop offset="1" stop-color="#06070e" stop-opacity="0"/></linearGradient></defs><rect width="{width}" height="{height}" rx="8" fill="url(#rail)" opacity="{opacity}"/>"##).unwrap(),
        _=>return,
    }
    let (cols, rows) = w.grid();
    if w.style == SPINE {
        for col in 0..cols {
            let x = w.center(col).0 - 36.;
            write!(
                svg,
                r##"<path d="M{x} 6V{}" stroke="#d4e6fa" stroke-width=".8" opacity=".3"/>"##,
                height - 6.
            )
            .unwrap();
        }
        return;
    }
    for i in 0..w.slots.len() {
        let (x, y) = w.center(i);
        let half = w.pitch() / 2.;
        for (cx, cy, angle) in [(x, y + half, 0), (x + half, y, 90)] {
            if (angle == 0 && i / cols + 1 >= rows)
                || (angle == 90 && (i % cols + 1 >= cols || i + 1 == w.slots.len()))
            {
                continue;
            }
            write!(
                svg,
                r#"<g transform="translate({cx} {cy}) rotate({angle})">"#
            )
            .unwrap();
            if w.style == RELIC {
                write!(svg,r##"<path d="M-29 0H-10M10 0H29" stroke="#e8bd80" stroke-width=".6" opacity=".8"/><path d="{STAR}" fill="#fff0cf"/><path d="M-9 -2l1.4 2 -1.4 2 -1.4 -2ZM9 -2l1.4 2 -1.4 2 -1.4 -2Z" fill="#e8bd80"/>"##).unwrap();
            } else {
                svg.push_str(r##"<path d="M-32 0H32" stroke="#c4d6fc" stroke-width=".65" stroke-opacity=".25"/>"##);
            }
            svg.push_str("</g>");
        }
    }
}

fn orbit(svg: &mut String, c: &str, fill: f32, opacity: u8) {
    write!(
        svg,
        r##"<circle r="38" fill="#080a13" fill-opacity="{}"/>"##,
        opacity as f32 / 100.
    )
    .unwrap();
    for (arc, color) in [(1., "#413b45"), (fill, c)] {
        if arc <= 0. {
            continue;
        }
        let end = (135. + arc * 270.).to_radians();
        write!(
            svg,
            r#"<path d="M-25.456 25.456A36 36 0 {} 1 {} {}" stroke="{color}" stroke-width="3"/>"#,
            u8::from(arc > 2. / 3.),
            36. * end.cos(),
            36. * end.sin()
        )
        .unwrap();
    }
    for j in 0..=30 {
        let (len, weight) = if j % 5 == 0 { (3.1, 1.) } else { (1.4, 0.6) };
        let color = if fill > 0. && j as f32 <= fill * 30. {
            c
        } else {
            "#8b8790"
        };
        write!(svg,r#"<path transform="rotate({})" d="M0 -30v{len}" stroke="{color}" stroke-width="{weight}"/>"#,-135+j*9).unwrap();
    }
}

fn pulse(svg: &mut String, s: &Snapshot, slot: &Slot, i: usize, c: &str, seconds: u8) {
    let index = slot.sensor as usize;
    let end = s.trends.last().map_or(0, |p| p.ms);
    let span = seconds as u64 * 1000;
    let readings = || s.trends.iter().filter(|p| end.saturating_sub(p.ms) <= span);
    let latest = s.temperatures()[index];
    let (min, max) = readings()
        .filter_map(|p| p.values[index])
        .chain(latest)
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), t| {
            (lo.min(t), hi.max(t))
        });
    if !min.is_finite() {
        return;
    }
    let mid = (min + max) / 2.;
    let y = |v: f32| 20. - (v - mid) * 20. / (max - min).max(10.);
    write!(svg,r##"<defs><linearGradient id="g{i}" x1="0" x2="0" y1="0" y2="1"><stop stop-color="{c}" stop-opacity=".36"/><stop offset="1" stop-color="{c}" stop-opacity="0"/></linearGradient></defs>"##).unwrap();
    let mut path = String::new();
    let (mut start, mut last) = (0., 0.);
    // Finish each run at a missing reading instead of connecting across the gap.
    for point in readings()
        .map(|p| p.values[index].map(|v| (33. - 66. * (end - p.ms) as f32 / span as f32, y(v))))
        .chain([None])
    {
        if let Some((x, y)) = point {
            if path.is_empty() {
                start = x;
                path.push('M');
            } else {
                path.push('L');
            }
            write!(path, "{x} {y}").unwrap();
            last = x;
        } else if !path.is_empty() {
            if last > start {
                write!(svg,r#"<path d="{path}V40H{start}Z" fill="url(#g{i})"/><path d="{path}" stroke="{c}" stroke-width="1.25"/>"#).unwrap();
            }
            path.clear();
        }
    }
    if let Some(v) = latest {
        write!(svg, r#"<circle cx="33" cy="{}" r="2.1" fill="{c}"/>"#, y(v)).unwrap();
    }
}

// SVG provides scalable geometry. Use Silah's GDI font path for the values so
// the same installed typeface is used in the picker, editor and OLED overlay.
struct Run<'a> {
    text: String,
    family: &'a str,
    color: [u8; 3],
    x: f32,
    y: f32,
    size: f32,
    max_width: f32,
    left: bool,
}
impl Run<'_> {
    fn draw(&self, img: &mut RgbaImage, scale: f32) -> io::Result<()> {
        // GDI may select a bitmap at preview size and substitute an outline
        // face at larger sizes. Make the decision at the same size for both
        // destinations, then reuse the preview ink for bitmap fonts.
        let (mut mask, mut ink, bitmap) =
            measured_mask(self.family, self.size * WIDGET_PREVIEW_SCALE, &self.text)?;
        let fit_scale = if bitmap { WIDGET_PREVIEW_SCALE } else { scale };
        if fit_scale != WIDGET_PREVIEW_SCALE {
            (mask, ink) = text_mask(self.family, self.size * fit_scale, &self.text)?;
        }
        let factor = (self.max_width * fit_scale / ink.width.max(1) as f32)
            .min(self.size * fit_scale * 0.9 / ink.height.max(1) as f32);
        if factor < 1. {
            (mask, ink) = text_mask(self.family, self.size * fit_scale * factor, &self.text)?;
        }
        if ink.width == 0 || ink.height == 0 {
            return Ok(());
        }
        if fit_scale != scale {
            let extent = |n: u32| (n as f32 * scale / fit_scale).round().max(1.) as u32;
            let crop = imageops::crop_imm(&mask, ink.x, ink.y, ink.width, ink.height);
            let filter = if scale > fit_scale {
                imageops::FilterType::Nearest
            } else {
                imageops::FilterType::Triangle
            };
            mask = imageops::resize(&*crop, extent(ink.width), extent(ink.height), filter);
            ink = image::math::Rect {
                x: 0,
                y: 0,
                width: mask.width(),
                height: mask.height(),
            };
        }
        let [r, g, b] = self.color;
        let cropped = RgbaImage::from_fn(ink.width, ink.height, |x, y| {
            Rgba([r, g, b, mask[(x + ink.x, y + ink.y)][0]])
        });
        let x = self.x * scale
            - if self.left {
                0.
            } else {
                ink.width as f32 * 0.5
            };
        imageops::overlay(
            img,
            &cropped,
            x.round() as i64,
            (self.y * scale - ink.height as f32 * 0.5).round() as i64,
        );
        Ok(())
    }
}

// The outer caps stay fixed when spacing increases. Center the ink between
// their tips and the divider stars, leaving the frame and grid untouched.
fn reading_layout(w: &Widget, i: usize) -> (f32, f32, f32) {
    let (x, y) = w.center(i);
    if w.style != RELIC {
        return (x, y, 0.);
    }
    let (cols, rows) = w.grid();
    let row = i / cols;
    let half = w.pitch() * 0.5;
    let top = if row == 0 { 26. } else { y - half + 7. };
    let bottom = if row + 1 == rows {
        w.size().1 - 26.
    } else {
        y + half - 7.
    };
    // Ease the icon and value apart as the usable height grows from 70 to 82.
    let space = ((bottom - top - 70.) / 12.).clamp(0., 1.);
    (x, (top + bottom) * 0.5, space)
}

pub(crate) fn widget_image(
    w: &Widget,
    font: &str,
    s: &Snapshot,
    scale: f32,
) -> io::Result<RgbaImage> {
    let mut image = widget_texture(w, font, s, scale)?;
    // Fade the finished artwork once, including overlapping text and frame.
    // RGBA here is straight alpha. The editor tints its cached texture instead.
    let alpha = u16::from(w.alpha());
    if alpha < 255 {
        for pixel in image.pixels_mut() {
            pixel[3] = ((u16::from(pixel[3]) * alpha + 127) / 255) as u8;
        }
    }
    Ok(image)
}

pub(crate) fn widget_texture(
    w: &Widget,
    font: &str,
    s: &Snapshot,
    scale: f32,
) -> io::Result<RgbaImage> {
    let (width, height) = w.size();
    let scale = scale.clamp(0.5, w.max_scale());
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" fill="none" stroke-linejoin="round" stroke-linecap="round">"#
    );
    let mut runs = Vec::with_capacity(w.slots.len() * 2);
    if w.is_clock() {
        clocks::face(w, font, local_minute(), &mut svg, &mut runs);
        let mut img = rasterize(svg, runs, width, height, scale)?;
        if w.style == FLIP {
            clocks::fold(&mut img, w, scale);
        }
        return Ok(img);
    }
    plate(w, &mut svg);
    for (i, slot) in w.slots.iter().enumerate() {
        let (x, y, space) = reading_layout(w, i);
        let idx = slot.sensor as usize;
        let value = s.temperatures()[idx];
        let [r, g, b, _] = rgba(&slot.accent);
        let c = format!("#{r:02x}{g:02x}{b:02x}");
        write!(svg, r#"<g transform="translate({x} {y})">"#).unwrap();
        match w.style {
            ORBIT => orbit(
                &mut svg,
                &c,
                (value.unwrap_or_default().round_ties_even() / slot.limit as f32).clamp(0., 1.),
                w.opacity,
            ),
            SPINE => write!(
                svg,
                r#"<path d="M-36 -17V17" stroke="{c}" stroke-width="2.5"/>"#
            )
            .unwrap(),
            PULSE => pulse(&mut svg, s, slot, i, &c, w.seconds),
            _ => {}
        }
        let left = matches!(w.style, SPINE | PULSE);
        let (ix, iy, lx, ly, vx, vy, sz, max_width) = match w.style {
            RELIC => (
                0.,
                if w.labels { -23. - 3. * space } else { -16. },
                0.,
                if w.icons { -3. } else { -17. },
                0.,
                match (w.icons, w.labels) {
                    (true, true) => 20. + 2. * space,
                    (true, false) => 16.,
                    (false, false) => 0.,
                    _ => 12.,
                },
                31.,
                66.,
            ),
            SPINE => (
                -18.,
                -18.,
                if w.icons { -6. } else { -24. },
                -18.,
                -24.,
                if w.icons || w.labels { 10. } else { 0. },
                37.,
                66.,
            ),
            ORBIT => (
                0.,
                32.,
                0.,
                -11.,
                0.,
                if w.labels { 8. } else { 0. },
                25.,
                49.,
            ),
            _ => (
                -26.,
                -33.,
                if w.icons { -12. } else { -35. },
                -33.,
                -33.,
                if w.icons || w.labels { -6. } else { -14. },
                30.,
                66.,
            ),
        };
        if w.icons {
            let icon_scale = if w.style == RELIC {
                // Equalize the narrower drop and the shorter graphics card.
                let scale = if w.labels { 1.25 + 0.19 * space } else { 2.1 };
                scale * [1., 1.07, 1.1][idx]
            } else if w.style == PULSE {
                [1.32, 1.45, 1.32][idx]
            } else {
                0.86
            };
            write!(svg,r#"<path transform="translate({ix} {iy}) scale({icon_scale})" d="{}" stroke="{c}" stroke-width="1.2"/>"#,ICONS[idx]).unwrap();
        }
        if w.labels {
            // Relic's side diamonds reach 33 units from center. Leave three
            // units of clearance even when LIQUID fills the entire line.
            let (size, max_width) = match w.style {
                RELIC => (if w.icons { 19. } else { 22. }, 60.),
                PULSE => (17., if w.icons { 51. } else { 70. }),
                ORBIT => (9.5, 42.),
                _ => (11., 55.),
            };
            runs.push(Run {
                text: SENSORS[idx].to_uppercase(),
                family: "Segoe UI Bold",
                color: [r, g, b],
                x: x + lx,
                y: y + ly,
                size,
                max_width,
                left,
            });
        }
        let suffix = ["°", "°C", ""][w.units as usize];
        let text = value.map_or_else(|| "—".into(), |v| format!("{v:.0}{suffix}"));
        runs.push(Run {
            text,
            family: font,
            color: if w.style == RELIC {
                [255, 240, 207]
            } else {
                [255; 3]
            },
            x: x + vx,
            y: y + vy,
            size: sz,
            max_width,
            left,
        });
        svg.push_str("</g>");
    }
    rasterize(svg, runs, width, height, scale)
}

fn rasterize(
    mut svg: String,
    runs: Vec<Run<'_>>,
    width: f32,
    height: f32,
    scale: f32,
) -> io::Result<RgbaImage> {
    svg.push_str("</svg>");
    let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &Default::default())
        .map_err(io::Error::other)?;
    let mut px = resvg::tiny_skia::Pixmap::new(
        (width * scale).round() as u32,
        (height * scale).round() as u32,
    )
    .ok_or_else(|| io::Error::other("Invalid widget size"))?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut px.as_mut(),
    );
    let mut img = RgbaImage::new(px.width(), px.height());
    for (dest, src) in img.pixels_mut().zip(px.pixels()) {
        let p = src.demultiply();
        *dest = Rgba([p.red(), p.green(), p.blue(), p.alpha()]);
    }
    for run in runs {
        run.draw(&mut img, scale)?;
    }
    Ok(img)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overall_opacity_fades_every_style_without_repainting_its_background() {
        let legacy: Widget = serde_json::from_str(r#"{"Style":3,"Opacity":42}"#).unwrap();
        assert_eq!((legacy.widget_opacity, legacy.opacity), (100, 42));
        let sample = Snapshot {
            cpu: Some(58.),
            ..Default::default()
        };
        for style in RELIC..=CREST {
            let mut spec = Widget::new(style, 1);
            spec.opacity = 42;
            spec.widget_opacity = 50;
            let json = serde_json::to_vec(&spec).unwrap();
            let restored: Widget = serde_json::from_slice(&json).unwrap();
            assert_eq!(spec, restored);
            let font = Widget::font(style);
            let faded = widget_image(&restored, font, &sample, 1.).unwrap();
            assert_eq!(faded.pixels().map(|p| p[3]).max(), Some(128));
            if !spec.is_clock() {
                let full = widget_texture(&spec, font, &sample, 1.).unwrap();
                for (before, after) in full.pixels().zip(faded.pixels()) {
                    assert_eq!(before.0[..3], after.0[..3]);
                    assert_eq!(
                        after[3],
                        (u16::from(before[3]) * 128 + 127).div_euclid(255) as u8
                    );
                }
            }
            spec.widget_opacity = 0;
            assert!(
                widget_image(&spec, font, &sample, 1.)
                    .unwrap()
                    .pixels()
                    .all(|p| p[3] == 0)
            );
        }
    }

    #[test]
    fn clocks_and_pulse_render_in_both_orientations() {
        let mut board = RgbaImage::from_pixel(1280, 900, Rgba([19, 28, 34, 255]));
        let mut data = Snapshot {
            cpu: Some(58.),
            liquid: Some(29.),
            gpu: Some(46.),
            ..Default::default()
        };
        data.trends = (0..=30)
            .map(|i| TemperatureSample {
                ms: i * 1000,
                values: [
                    Some(56. + (i % 6) as f32),
                    Some(28. + (i % 2) as f32),
                    Some(42. + (i % 7) as f32),
                ],
            })
            .collect();
        for style in FLIP..=CREST {
            let mut spec = Widget::new(style, 1);
            let x = 20 + i64::from(style - FLIP) * 420;
            for layout in 0..2 {
                spec.layout = layout;
                spec.clock_24h = layout == 1;
                let face = widget_image(&spec, Widget::font(style), &data, 2.).unwrap();
                assert_eq!(
                    face.dimensions(),
                    if layout == 0 { (400, 200) } else { (200, 400) }
                );
                assert!(face.pixels().any(|p| p[0] > 150 && p[3] > 220));
                imageops::overlay(
                    &mut board,
                    &face,
                    x + 100 * i64::from(layout),
                    12 + 213 * i64::from(layout),
                );
            }
        }
        let mut pulse = Widget::new(PULSE, 3);
        pulse.layout = 1;
        let img = widget_image(&pulse, Widget::font(PULSE), &data, 2.14757).unwrap();
        assert_eq!(img.dimensions(), (627, 215));
        imageops::overlay(&mut board, &img, 326, 656);
        if let Some(path) = std::env::var_os("SILAH_WIDGET_PROOF") {
            board.save(path).unwrap();
        }
    }

    #[test]
    fn relic_centers_outer_readings_in_the_available_space() {
        let mut w = Widget::new(RELIC, 3);
        w.gap = 36;
        assert_eq!(reading_layout(&w, 0).1, 70.5);
        assert_eq!(reading_layout(&w, 1).1, w.center(1).1);
        assert_eq!(reading_layout(&w, 2).1, w.size().1 - 70.5);
        w.layout = 1;
        for i in 0..3 {
            assert_eq!(reading_layout(&w, i).1, w.center(i).1);
        }
    }

    #[test]
    fn relic_sensor_modes_render_legible_distinct_icons_and_labels() {
        let mut w = Widget::new(RELIC, 3);
        w.gap = 36;
        w.opacity = 51;
        for slot in &mut w.slots {
            slot.accent = "#E88080".into();
        }
        let data = Snapshot {
            cpu: Some(65.),
            liquid: Some(28.),
            gpu: Some(47.),
            ..Default::default()
        };
        let scale = 2.67;
        let mut board = RgbaImage::from_pixel(888, 1020, Rgba([34, 20, 31, 255]));
        for (col, (icons, labels)) in [(true, true), (true, false), (false, true), (false, false)]
            .into_iter()
            .enumerate()
        {
            w.icons = icons;
            w.labels = labels;
            let img = widget_image(&w, "Cambria", &data, scale).unwrap();
            if icons || labels {
                imageops::overlay(&mut board, &img, 25 + col as i64 * 296, 24);
            }
            for i in 0..3 {
                let (x, y, _) = reading_layout(&w, i);
                // Isolate sensor ink by excluding both the frame and value.
                let has_ink = |dy: i32| {
                    (-30..=30).any(|dx| {
                        let [r, g, b, _] = img[(
                            ((x + dx as f32) * scale) as u32,
                            ((y + dy as f32) * scale) as u32,
                        )]
                            .0;
                        r > 110 && r > g.saturating_add(35) && r > b
                    })
                };
                let rows = (-36..-12).filter(|&dy| has_ink(dy)).count();
                if icons {
                    assert!(rows >= 18, "sensor {i} icon only spans {rows} rows");
                } else if !labels {
                    assert_eq!(rows, 0);
                }
                if labels {
                    let middle = if icons { -3 } else { -17 };
                    assert!((middle - 7..middle + 7).filter(|&dy| has_ink(dy)).count() >= 10);
                }
            }
        }
        if let Some(path) = std::env::var_os("SILAH_RELIC_PROOF") {
            board.save(path).unwrap();
        }
    }

    #[test]
    fn relic_labels_stay_readable_inside_the_side_diamonds() {
        let mut w = Widget::new(RELIC, 3);
        w.gap = 0;
        // Isolate the label ink from the gold frame and the ivory value.
        for slot in &mut w.slots {
            slot.accent = "#00FF00".into();
        }
        for scale in [0.75, 1., 2., 2.67, 3.] {
            for icons in [true, false] {
                w.icons = icons;
                let img = widget_image(&w, "Georgia", &Snapshot::default(), scale).unwrap();
                for i in 0..3 {
                    let (cx, cy, _) = reading_layout(&w, i);
                    let top = ((cy - if icons { 12. } else { 29. }) * scale).round() as u32;
                    let bottom = ((cy + 6.) * scale).round() as u32;
                    let mut first = bottom;
                    let mut last = top;
                    for y in top..bottom {
                        for x in 0..img.width() {
                            let [r, g, _, a] = img[(x, y)].0;
                            if g > r && a > 100 {
                                first = first.min(y);
                                last = last.max(y);
                                assert!(
                                    (x as f32 + 0.5 - cx * scale).abs() < 32. * scale,
                                    "sensor {i} reaches the ornament at {scale}×"
                                );
                            }
                        }
                    }
                    assert!(
                        last as f32 - first as f32 + 1. >= 10. * scale,
                        "sensor {i} too small at {scale}×"
                    );
                }
            }
        }
    }

    #[test]
    fn widgets_use_the_live_overlay_and_fit_the_oled_payload() {
        let mut data = Snapshot {
            cpu: Some(45.),
            gpu: Some(39.),
            liquid: Some(28.),
            ..Default::default()
        };
        data.record_temperatures();
        let mut scene = Scene::default();
        for style in RELIC..=PULSE {
            let mut layer = Layer::new_widget(Widget::new(style, 3));
            assert!(layer.live() && !layer.uses_font());
            layer.x += style as f32 * 520.;
            scene.layers.push(layer);
        }
        let png = encode(&scene, &data, true).unwrap();
        assert!(png.len() <= LIMIT);
        let screen = image::load_from_memory(&png).unwrap().into_rgba8();
        assert_eq!(screen.dimensions(), (H, W));
        let preview = render(&scene, &data, true, false).unwrap();
        assert!(screen == imageops::rotate90(&preview));
        assert!(screen.pixels().any(|pixel| pixel[3] == 0));
        assert!(screen.pixels().any(|pixel| pixel[3] == 255));
        assert!(encode(&scene, &data, false).unwrap().len() <= LIMIT);
        let old = scene
            .layers
            .iter()
            .map(|l| l.label(&data))
            .collect::<Vec<_>>();
        data.sample += 1;
        assert_eq!(scene.layers[0].label(&data), old[0]);
        assert_ne!(scene.layers[3].label(&data), old[3]);
        data.cpu = None;
        for (layer, previous) in scene.layers.iter().zip(old).take(3) {
            assert_ne!(layer.label(&data), previous);
        }
    }

    #[test]
    fn render_all_styles_with_live_data() {
        let mut data = Snapshot::default();
        for i in 0..=30 {
            data.trends.push(TemperatureSample {
                ms: i * 1000,
                values: [
                    Some(45. + ((i as f32) * 0.6).sin() * 4.),
                    Some(28.),
                    Some(38. + (i % 7) as f32),
                ],
            });
        }
        data.cpu = Some(45.);
        data.liquid = Some(28.);
        data.gpu = Some(38.);
        data.trends.last_mut().unwrap().values = data.temperatures();
        let mut board = RgbaImage::from_pixel(900, 680, Rgba([49, 34, 51, 255]));
        for style in RELIC..=PULSE {
            let w = Widget::new(style, 3);
            let img = widget_image(&w, Widget::font(style), &data, 2.).unwrap();
            assert!(img.pixels().any(|p| p[3] == 255));
            assert!(img.pixels().any(|p| p[3] == 0));
            assert_ne!(
                img,
                widget_image(&w, Widget::font(style), &Snapshot::default(), 2.).unwrap()
            );
            imageops::overlay(&mut board, &img, 20 + i64::from(style) * 220, 20);
        }
        if let Some(path) = std::env::var_os("SILAH_WIDGET_PROOF") {
            board.save(path).unwrap();
        }
    }
}
