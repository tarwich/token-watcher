use fontdue::{Font, FontSettings};
use tiny_skia::{
    Color, FillRule, Paint, PathBuilder, Pixmap, PremultipliedColorU8, Transform,
};

use crate::types::{ProviderUsage, Snapshot};

// Designed at 2x for retina menubar. Render larger than the menubar
// height so macOS downsamples for crispness, and so we have visible
// pixels-to-spare per row.
const SCALE: f32 = 2.0;
const HEIGHT: f32 = 22.0 * SCALE;
const PAD_X: f32 = 2.0 * SCALE;
const ROW_H: f32 = HEIGHT / 2.0;
const LABEL_FONT: f32 = 10.0 * SCALE;
const NUM_FONT: f32 = 11.0 * SCALE;
const SHAPE_RADIUS: f32 = 2.6 * SCALE;

// X positions within each row.
const X_LABEL: f32 = PAD_X;
const X_DOT: f32 = X_LABEL + 22.0 * SCALE;
const X_PCT_SHORT: f32 = X_DOT + 6.0 * SCALE;
const X_TRI: f32 = X_PCT_SHORT + 23.0 * SCALE;
const X_PCT_LONG: f32 = X_TRI + 6.0 * SCALE;

const COLOR_TEXT: (u8, u8, u8) = (235, 235, 240);
const COLOR_LABEL: (u8, u8, u8) = (164, 164, 168);
const COLOR_GOOD: (u8, u8, u8) = (48, 209, 88);
const COLOR_WARN: (u8, u8, u8) = (255, 159, 10);
const COLOR_CRIT: (u8, u8, u8) = (255, 69, 58);

const FONT_PATHS: [&str; 3] = [
    "/System/Library/Fonts/SFCompact.ttf",
    "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
    "/Library/Fonts/Arial Bold.ttf",
];

fn load_font() -> Result<Font, String> {
    for path in FONT_PATHS {
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        if let Ok(f) = Font::from_bytes(bytes, FontSettings::default()) {
            return Ok(f);
        }
    }
    Err("no usable system font found".into())
}

pub struct Renderer {
    font: Font,
}

impl Renderer {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            font: load_font()?,
        })
    }

    pub fn render(&self, snap: &Snapshot) -> Option<Vec<u8>> {
        // Size the pixmap to the actual content width so macOS doesn't
        // draw its active-state highlight over a bunch of empty space.
        let right = self
            .row_right_edge(snap.claude.as_ref())
            .max(self.row_right_edge(snap.codex.as_ref()));
        let width = ((right + PAD_X).ceil() as u32).max(40);
        let mut pixmap = Pixmap::new(width, HEIGHT as u32)?;
        pixmap.fill(Color::TRANSPARENT);

        self.draw_row(&mut pixmap, 0.0, "CLA", snap.claude.as_ref());
        self.draw_row(&mut pixmap, ROW_H, "CDX", snap.codex.as_ref());

        pixmap.encode_png().ok()
    }

    fn measure(&self, text: &str, size: f32) -> f32 {
        text.chars()
            .map(|c| self.font.rasterize(c, size).0.advance_width)
            .sum()
    }

    fn row_right_edge(&self, u: Option<&ProviderUsage>) -> f32 {
        let Some(u) = u else {
            return X_DOT + self.measure("—", NUM_FONT);
        };
        let long_str = u
            .long
            .as_ref()
            .map(|w| fmt_pct(w.used_percent))
            .unwrap_or_else(|| String::new());
        if long_str.is_empty() {
            let short_str = u
                .short
                .as_ref()
                .map(|w| fmt_pct(w.used_percent))
                .unwrap_or_else(|| "—".into());
            return X_PCT_SHORT + self.measure(&short_str, NUM_FONT);
        }
        X_PCT_LONG + self.measure(&long_str, NUM_FONT)
    }

    fn draw_row(
        &self,
        pixmap: &mut Pixmap,
        y_offset: f32,
        label: &str,
        usage: Option<&ProviderUsage>,
    ) {
        // Baseline near the visual bottom of the row so cap-height fills it.
        let baseline_y = y_offset + ROW_H * 0.82;
        let shape_y = y_offset + ROW_H * 0.55;

        self.draw_text(
            pixmap,
            label,
            X_LABEL,
            baseline_y,
            LABEL_FONT,
            COLOR_LABEL,
        );

        let Some(u) = usage else {
            self.draw_text(pixmap, "—", X_DOT, baseline_y, NUM_FONT, COLOR_LABEL);
            return;
        };

        if let Some(short) = &u.short {
            let pct = short.used_percent;
            let color = severity_color(pct);
            draw_dot(pixmap, X_DOT + SHAPE_RADIUS, shape_y, SHAPE_RADIUS, color);
            self.draw_text(
                pixmap,
                &fmt_pct(pct),
                X_PCT_SHORT,
                baseline_y,
                NUM_FONT,
                COLOR_TEXT,
            );
        }

        if let Some(long) = &u.long {
            let pct = long.used_percent;
            let pace_pct = expected_pct(long.window_minutes, long.resets_at);
            let over_pace = pace_pct.map_or(false, |p| pct > p);
            let color = severity_color(pct);
            let tri_color = if over_pace { COLOR_CRIT } else { color };
            draw_triangle(
                pixmap,
                X_TRI + SHAPE_RADIUS,
                shape_y,
                SHAPE_RADIUS,
                over_pace,
                tri_color,
            );
            self.draw_text(
                pixmap,
                &fmt_pct(pct),
                X_PCT_LONG,
                baseline_y,
                NUM_FONT,
                COLOR_TEXT,
            );
        }
    }

    fn draw_text(
        &self,
        pixmap: &mut Pixmap,
        text: &str,
        x: f32,
        baseline_y: f32,
        size: f32,
        color: (u8, u8, u8),
    ) {
        let mut pen_x = x;
        for ch in text.chars() {
            let (metrics, bitmap) = self.font.rasterize(ch, size);
            // glyph top-left in pixmap coords
            let gx = pen_x + metrics.xmin as f32;
            let gy = baseline_y - (metrics.height as f32 + metrics.ymin as f32);
            blit_alpha(
                pixmap,
                &bitmap,
                metrics.width,
                metrics.height,
                gx.round() as i32,
                gy.round() as i32,
                color,
            );
            pen_x += metrics.advance_width;
        }
    }
}

fn fmt_pct(pct: f64) -> String {
    // Keep the menubar width sane even when the user's plan limits are
    // way off (e.g. unconfigured Claude plan showing 1986%).
    if pct >= 1000.0 {
        format!("{:.1}k%", pct / 1000.0)
    } else {
        format!("{:.0}%", pct)
    }
}

fn severity_color(pct: f64) -> (u8, u8, u8) {
    if pct >= 90.0 {
        COLOR_CRIT
    } else if pct >= 70.0 {
        COLOR_WARN
    } else {
        COLOR_GOOD
    }
}

fn expected_pct(window_minutes: Option<u64>, resets_at: Option<i64>) -> Option<f64> {
    let win = window_minutes? as f64;
    let resets = resets_at? as f64;
    let now = crate::types::now_secs() as f64;
    let elapsed_min = (win * 60.0 - (resets - now)) / 60.0;
    if elapsed_min <= 0.0 {
        return Some(0.0);
    }
    Some((elapsed_min / win) * 100.0)
}

fn draw_dot(pixmap: &mut Pixmap, cx: f32, cy: f32, r: f32, color: (u8, u8, u8)) {
    let mut pb = PathBuilder::new();
    pb.push_circle(cx, cy, r);
    let path = pb.finish().unwrap();
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.0, color.1, color.2, 255);
    paint.anti_alias = true;
    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

fn draw_triangle(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    r: f32,
    up: bool,
    color: (u8, u8, u8),
) {
    let mut pb = PathBuilder::new();
    if up {
        pb.move_to(cx, cy - r);
        pb.line_to(cx + r, cy + r);
        pb.line_to(cx - r, cy + r);
    } else {
        pb.move_to(cx, cy + r);
        pb.line_to(cx + r, cy - r);
        pb.line_to(cx - r, cy - r);
    }
    pb.close();
    let path = pb.finish().unwrap();
    let mut paint = Paint::default();
    paint.set_color_rgba8(color.0, color.1, color.2, 255);
    paint.anti_alias = true;
    pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
}

fn blit_alpha(
    pixmap: &mut Pixmap,
    bitmap: &[u8],
    bw: usize,
    bh: usize,
    dx: i32,
    dy: i32,
    color: (u8, u8, u8),
) {
    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let pixels = pixmap.pixels_mut();
    for row in 0..bh as i32 {
        let py = dy + row;
        if py < 0 || py >= ph {
            continue;
        }
        for col in 0..bw as i32 {
            let px = dx + col;
            if px < 0 || px >= pw {
                continue;
            }
            let alpha = bitmap[(row as usize) * bw + (col as usize)];
            if alpha == 0 {
                continue;
            }
            let idx = (py * pw + px) as usize;
            let dst = pixels[idx];
            let src = blend_over(color.0, color.1, color.2, alpha, dst);
            pixels[idx] = src;
        }
    }
}

fn blend_over(
    sr: u8,
    sg: u8,
    sb: u8,
    sa: u8,
    dst: PremultipliedColorU8,
) -> PremultipliedColorU8 {
    // Source-over blend, output premultiplied.
    let a = sa as u32;
    let inv_a = 255 - a;
    let pre_r = (sr as u32 * a + 127) / 255;
    let pre_g = (sg as u32 * a + 127) / 255;
    let pre_b = (sb as u32 * a + 127) / 255;
    let out_r = (pre_r + (dst.red() as u32 * inv_a + 127) / 255).min(255) as u8;
    let out_g = (pre_g + (dst.green() as u32 * inv_a + 127) / 255).min(255) as u8;
    let out_b = (pre_b + (dst.blue() as u32 * inv_a + 127) / 255).min(255) as u8;
    let out_a = (a + (dst.alpha() as u32 * inv_a + 127) / 255).min(255) as u8;
    PremultipliedColorU8::from_rgba(out_r, out_g, out_b, out_a)
        .unwrap_or_else(|| PremultipliedColorU8::from_rgba(0, 0, 0, 0).unwrap())
}
