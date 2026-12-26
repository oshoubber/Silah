use super::*;

fn digits(minute: u16, full: bool) -> [u16; 2] {
    let h = minute / 60;
    [if full { h } else { (h + 11) % 12 + 1 }, minute % 60]
}

// Continue the hinge through the printed digits, leaving the badge clear.
pub(super) fn fold(img: &mut RgbaImage, w: &Widget, scale: f32) {
    let half = (0.7 * scale).max(0.5);
    for i in [50., 150.] {
        let (x, y) = if w.layout == 1 { (50., i) } else { (i, 50.) };
        let mid = y * scale;
        for row in (mid - half).floor() as u32..(mid + half).ceil() as u32 {
            let cover = (mid + half).min(row as f32 + 1.) - (mid - half).max(row as f32);
            let shade = 1. - 0.82 * cover * w.opacity as f32 / 100.;
            for column in ((x - 34.) * scale) as u32..((x + 34.) * scale) as u32 {
                for channel in &mut img[(column, row)].0[..3] {
                    *channel = (*channel as f32 * shade).round() as u8;
                }
            }
        }
    }
}

pub(super) fn face<'a>(
    w: &Widget,
    font: &'a str,
    minute: u16,
    svg: &mut String,
    runs: &mut Vec<Run<'a>>,
) {
    let (width, height) = w.size();
    let [r, g, b, _] = rgba(&w.slots[0].accent);
    let c = format!("#{r:02x}{g:02x}{b:02x}");
    let opacity = w.opacity as f32 / 100.;
    if w.style == FLIP {
        svg.push_str(r##"<defs><linearGradient id="flap" x1="0" y1="0" x2="0" y2="1">
        <stop stop-color="#343e51"/><stop offset=".49" stop-color="#151c29"/>
        <stop offset=".51" stop-color="#242c3b"/><stop offset="1" stop-color="#0c101a"/></linearGradient></defs>"##);
    }
    for (i, n) in digits(minute, w.clock_24h).into_iter().enumerate() {
        let center = 50. + i as f32 * 100.;
        let (x, y) = if w.layout == 1 {
            (50., center)
        } else {
            (center, 50.)
        };
        write!(svg, r#"<g transform="translate({x} {y})">"#).unwrap();
        let (size, max_width) = match w.style {
            FLIP => {
                write!(svg,r##"<rect x="-46" y="-41" width="92" height="82" rx="11" fill="url(#flap)" fill-opacity="{opacity}" stroke="{c}" stroke-opacity=".48"/>
                <path d="M-39 0H39" stroke="#05080e" stroke-width="2" opacity="{opacity}"/>
                <path d="M-43 -5V5 M43 -5V5" stroke="{c}" stroke-width="2.2"/>"##).unwrap();
                (60., 65.)
            }
            HALO => {
                let total = if i == 0 {
                    if w.clock_24h { 24. } else { 12. }
                } else {
                    60.
                };
                let fraction = if i == 0 {
                    ((minute as f32 / 60.) % total) / total
                } else {
                    n as f32 / total
                };
                let sweep = fraction * std::f32::consts::TAU;
                let (dx, dy) = (37. * sweep.sin(), -37. * sweep.cos());
                let large = u8::from(fraction > 0.5);
                write!(
                    svg,
                    r##"<circle r="46" fill="#07191e" fill-opacity="{opacity}"/>
                <circle r="37" stroke="{c}" stroke-width="3" opacity=".22"/>
                <path d="M0 -37 A37 37 0 {large} 1 {dx} {dy}" stroke="{c}" stroke-width="3.2"/>
                <circle cx="{dx}" cy="{dy}" r="5" fill="{c}" fill-opacity=".28"/>
                <circle cx="{dx}" cy="{dy}" r="2.6" fill="#f0ffff"/>"##
                )
                .unwrap();
                for mark in 0..12 {
                    write!(svg,r#"<path transform="rotate({})" d="M0 -42V-44" stroke="{c}" stroke-width="1.4" opacity=".8"/>"#,mark*30).unwrap();
                }
                (44., 54.)
            }
            _ => {
                write!(svg,r##"<path d="M-41 -23Q-27 -37 0 -38Q27 -37 41 -23V23Q27 37 0 38Q-27 37 -41 23Z" fill="#190f18" fill-opacity="{opacity}" stroke="{c}" stroke-width="1.25"/>"##).unwrap();
                for flip in [1, -1] {
                    write!(svg,r##"<g transform="scale(1 {flip})" stroke="{c}">
                       <path d="M-37 -14V-21Q-27 -31 -12 -32M37 -14V-21Q27 -31 12 -32"/>
                       <path d="M-25 -36Q-16 -44 -6 -36L0 -46L6 -36Q16 -44 25 -36Q14 -38 6 -33L0 -27L-6 -33Q-14 -38 -25 -36Z" fill="#241423"/>
                       <path d="M0 -42L3 -36L0 -31L-3 -36Z" fill="{c}"/>
                       <path d="M-32 -26Q-20 -24 -12 -29Q-22 -31 -32 -26M32 -26Q20 -24 12 -29Q22 -31 32 -26"/>
                    </g>"##).unwrap();
                }
                (47., 61.)
            }
        };
        svg.push_str("</g>");
        runs.push(Run {
            text: format!("{n:02}"),
            family: font,
            color: if i == 0 || w.style == CREST {
                [255, 248, 235]
            } else {
                [r, g, b]
            },
            x,
            y,
            size,
            max_width,
            left: false,
        });
    }
    let (x, y) = (width / 2., height / 2.);
    write!(svg, r#"<g transform="translate({x} {y})">"#).unwrap();
    if !w.clock_24h {
        write!(svg,r##"<rect x="-14" y="-9" width="28" height="18" rx="6" fill="#101723" stroke="{c}" stroke-width=".9"/>"##).unwrap();
        runs.push(Run {
            text: if minute < 720 { "AM" } else { "PM" }.into(),
            family: "Segoe UI Bold",
            color: [r, g, b],
            x,
            y,
            size: 12.,
            max_width: 21.,
            left: false,
        });
    } else if w.style == CREST {
        write!(svg, r#"<path d="{STAR}" fill="{c}"/>"#).unwrap();
    } else {
        let angle = if w.layout == 1 { 90 } else { 0 };
        write!(svg,r#"<g transform="rotate({angle})" fill="{c}"><circle cy="-5" r="2.3"/><circle cy="5" r="2.3"/></g>"#).unwrap();
    }
    svg.push_str("</g>");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flip_digits_match_editor_proportions_at_fractional_oled_scale() {
        let clock = Widget::new(FLIP, 1);
        for font in ["8514oem", "Fixedsys"] {
            // Some Windows images substitute an outline font for legacy faces.
            if !measured_mask(font, 120., "05").unwrap().2 {
                continue;
            }
            let mut runs = Vec::new();
            face(&clock, font, 17 * 60 + 16, &mut String::new(), &mut runs);
            for run in &runs[..2] {
                let bounds = |scale: f32| {
                    let mut image = RgbaImage::new(
                        (200. * scale).round() as u32,
                        (100. * scale).round() as u32,
                    );
                    run.draw(&mut image, scale).unwrap();
                    let (mut left, mut top, mut right, mut bottom) =
                        (image.width(), image.height(), 0, 0);
                    for (x, y, p) in image.enumerate_pixels() {
                        if p[3] != 0 {
                            left = left.min(x);
                            top = top.min(y);
                            right = right.max(x + 1);
                            bottom = bottom.max(y + 1);
                        }
                    }
                    assert!(left < right && top < bottom);
                    [(right - left) as f32, (bottom - top) as f32]
                };
                let preview = bounds(WIDGET_PREVIEW_SCALE);
                for scale in [3., 3.4860744] {
                    let oled = bounds(scale);
                    for i in 0..2 {
                        let expected = preview[i] * scale / WIDGET_PREVIEW_SCALE;
                        assert!(
                            (expected - oled[i]).abs() <= 1.,
                            "{font} {}: preview {preview:?}, OLED {oled:?}",
                            run.text
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn midnight_noon_and_day_end() {
        assert_eq!(digits(0, false), [12, 0]);
        assert_eq!(digits(0, true), [0, 0]);
        assert_eq!(digits(720, false), [12, 0]);
        assert_eq!(digits(1439, true), [23, 59]);
        assert_eq!(digits(1439, false), [11, 59]);
    }
}
