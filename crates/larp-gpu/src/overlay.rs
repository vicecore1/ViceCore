//! Panels of text the layer draws over the frame it presents: the settings
//! menu (`larp_hle::settings`) in the middle, the performance panel
//! ([`perf`]) in the top left corner, and the pipelines' progress
//! (`crate::pipeline`) in the middle of the top, each shown and hidden on
//! its own.
//! Drawn on the host side, at the output size, after the title's frame is
//! copied into the swap chain's buffer.
//!
//! A panel is opaque. It is drawn into pixels on the processor once per
//! change of its content, into an upload buffer of its own, and each
//! present while it shows copies that buffer into the back buffer
//! (`CopyTextureRegion`), on either path a picture reaches the swap chain
//! by (`Host::present`, and frame generation's own presents). With none
//! shown, the present reads one flag and nothing else is done; nothing runs
//! on the recording threads.

mod arabic;
pub mod bench;
mod font;
pub mod perf;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The colour of a span of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Heading,
    Text,
    Dim,
    /// A value as it stands.
    Value,
    /// A value fixed elsewhere (by the environment).
    Fixed,
    /// "Takes effect at once".
    Now,
    /// "Takes effect at the next start".
    Later,
    /// A colour of its own (the performance panel's memory pools).
    Rgb([u8; 3]),
}

/// What a row is, which sets its height and its background.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Band {
    Plain,
    /// The panel's title row.
    Title,
    /// The row the cursor is on.
    Selected,
    /// A thin row with a line across.
    Rule,
    /// A bar graph across the row, oldest bar first, the newest against
    /// the right margin: each bar's height (255 the row's) and colour.
    /// Its spans are not drawn.
    Bars(Vec<(u8, Tone)>),
    /// A row of two lines' height whose first span is drawn at twice the
    /// size (each of its characters takes two columns); the other spans
    /// stand on its baseline.
    Head,
    /// A thin bar across the row, `thick` pixels high before scaling, a
    /// pixel below the row's top: a dim track, the parts laid on it from
    /// the left (each's length in 65,535ths of the track, and its colour),
    /// and a light mark across the row's height at `mark` (the same
    /// scale). The row is three pixels higher than the bar. Its spans are
    /// not drawn.
    Meter { parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8 },
}

/// Text at a column of the panel's grid.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub column: u16,
    pub text: String,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub band: Band,
    pub spans: Vec<Span>,
}

/// A panel: rows of spans on a grid `columns` characters wide (what is
/// past the edge is cut).
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub columns: u16,
    pub rows: Vec<Row>,
}

/// A place a panel is drawn at, each with a panel of its own: the middle
/// of the output (the menu's, [`show`]), its top left corner
/// ([`show_in_corner`]), and the middle of its top ([`show_at_top`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Middle = 0,
    Corner = 1,
    Top = 2,
}

const PLACES: [Place; 3] = [Place::Middle, Place::Corner, Place::Top];

/// A place's panel: whether it shows, and the panel with its number (one
/// more at each show, over all places).
struct Slot {
    shown: AtomicBool,
    panel: Mutex<Option<(u64, Panel)>>,
}

static SLOTS: [Slot; 3] = [const { Slot { shown: AtomicBool::new(false), panel: Mutex::new(None) } }; 3];
/// Whether any panel shows: the one thing the present reads while none does.
static SHOWN: AtomicBool = AtomicBool::new(false);
/// Held while a place's flag and [`SHOWN`] change together, so that one
/// place hiding does not clear [`SHOWN`] while the other is being shown.
static CHANGING: Mutex<()> = Mutex::new(());
static NUMBER: AtomicU64 = AtomicU64::new(0);

fn put(place: Place, panel: Panel) {
    let slot = &SLOTS[place as usize];
    let number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
    *slot.panel.lock().unwrap_or_else(|e| e.into_inner()) = Some((number, panel));
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    slot.shown.store(true, Ordering::Release);
    SHOWN.store(true, Ordering::Release);
}

fn take_away(place: Place) {
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    SLOTS[place as usize].shown.store(false, Ordering::Release);
    SHOWN.store(SLOTS.iter().any(|s| s.shown.load(Ordering::Acquire)), Ordering::Release);
}

/// Shows `panel` in the middle from the next present on, in place of the
/// one shown there.
pub fn show(panel: Panel) {
    put(Place::Middle, panel);
}

/// Shows no panel in the middle from the next present on.
pub fn hide() {
    take_away(Place::Middle);
}

/// Shows `panel` in the top left corner from the next present on, in place
/// of the one shown there.
pub(crate) fn show_in_corner(panel: Panel) {
    put(Place::Corner, panel);
}

/// Shows no panel in the corner from the next present on.
pub(crate) fn hide_corner() {
    take_away(Place::Corner);
}

/// Shows `panel` in the middle of the top from the next present on, in
/// place of the one shown there.
pub(crate) fn show_at_top(panel: Panel) {
    put(Place::Top, panel);
}

/// Shows no panel at the top from the next present on.
pub(crate) fn hide_top() {
    take_away(Place::Top);
}

/// Whether a panel is to be drawn.
pub(crate) fn shown() -> bool {
    SHOWN.load(Ordering::Acquire)
}

/// A cell of the grid before scaling: the smoothed glyph (10 x 18) and a
/// pixel of space on either side and below it.
const CELL_W: u32 = 12;
const GLYPH_H: u32 = 18;
/// Rows' heights before scaling, and the panel's margin.
const ROW_H: u32 = 26;
const TITLE_H: u32 = 34;
const RULE_H: u32 = 12;
const MARGIN: u32 = 20;

/// How a panel is drawn: the scale of its pixels, and its spacing before
/// scaling.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    /// Pixels of the picture for one before scaling; need not be whole.
    scale: f32,
    /// Around the rows, and between the panel's sides and its text.
    margin: u32,
    /// A plain row's height.
    row: u32,
    /// A line around the panel.
    border: bool,
}

impl Look {
    /// The settings menu's, at a whole scale.
    fn menu(scale: u32) -> Look {
        Look { scale: scale as f32, margin: MARGIN, row: ROW_H, border: true }
    }

    /// The corner panel's: closer set, with no line around it.
    fn corner(scale: f32) -> Look {
        Look { scale, margin: 12, row: 22, border: false }
    }

    /// A length before scaling, in the picture's pixels.
    fn px(&self, v: u32) -> u32 {
        (v as f32 * self.scale).round() as u32
    }
}

// Vice Sunset Rose-Gold + Deep Plum-Obsidian glass in-game Hub palette (matches Launcher UI).
const BG_TOP: [u8; 3] = [20, 13, 30];
const BG_BOTTOM: [u8; 3] = [11, 8, 18];
const BORDER: [u8; 3] = [240, 86, 137];
const BORDER_INNER: [u8; 3] = [64, 32, 58];
const TITLE_TOP: [u8; 3] = [38, 18, 44];
const TITLE_BOTTOM: [u8; 3] = [24, 13, 31];
const SELECTED_TOP: [u8; 3] = [74, 28, 58];
const SELECTED_BOTTOM: [u8; 3] = [48, 19, 41];
const SELECTED_ACCENT: [u8; 3] = [255, 174, 104];
const RULE: [u8; 3] = [68, 38, 66];
const TRACK_BG: [u8; 3] = [28, 18, 38];
const MARK: [u8; 3] = [255, 246, 240];

#[inline]
fn lerp_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        (f32::from(a[0]) + (f32::from(b[0]) - f32::from(a[0])) * t).round() as u8,
        (f32::from(a[1]) + (f32::from(b[1]) - f32::from(a[1])) * t).round() as u8,
        (f32::from(a[2]) + (f32::from(b[2]) - f32::from(a[2])) * t).round() as u8,
    ]
}

fn tone(tone: Tone) -> [u8; 3] {
    match tone {
        Tone::Heading => [255, 248, 244],
        Tone::Text => [236, 224, 232],
        Tone::Dim => [164, 146, 162],
        Tone::Value => [255, 190, 136],
        Tone::Fixed => [253, 224, 71],
        Tone::Now => [134, 239, 172],
        Tone::Later => [244, 114, 182],
        Tone::Rgb(colour) => colour,
    }
}

fn row_height(band: &Band, look: &Look) -> u32 {
    match band {
        Band::Title => TITLE_H,
        Band::Rule => RULE_H,
        Band::Bars(_) | Band::Head => 2 * look.row,
        Band::Meter { thick, .. } => u32::from(*thick) + 3,
        Band::Plain | Band::Selected => look.row,
    }
}

/// Where the first row starts before scaling: a title row against the
/// border, any other a margin below it.
fn top(panel: &Panel, look: &Look) -> u32 {
    if panel.rows.first().is_some_and(|r| r.band == Band::Title) { 1 } else { look.margin }
}

/// The panel's size in pixels before scaling.
fn size(panel: &Panel, look: &Look) -> (u32, u32) {
    let width = 2 * look.margin + u32::from(panel.columns) * CELL_W;
    let height = top(panel, look) + look.margin + panel.rows.iter().map(|r| row_height(&r.band, look)).sum::<u32>();
    (width, height)
}

/// The largest whole scale at which the menu's panel fits the output, from
/// one for each 1080 rows of it; 0 if it does not fit at 1.
fn scale(panel: &Panel, width: u32, height: u32) -> u32 {
    let (w, h) = size(panel, &Look::menu(1));
    let mut s = (height / 1080).max(1);
    while s > 0 && (w * s > width || h * s > height) {
        s -= 1;
    }
    s
}

/// A panel drawn: `width` x `height` pixels, RGB, rows top to bottom.
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<[u8; 3]>,
}

/// Draws `panel` as `look` has it with smooth obsidian-glass gradients, modern
/// anti-aliased TrueType typography (zero 5x9 bitmap pixelation on Windows),
/// smooth Vice-City accent bars, and crisp meters/graphs.
fn raster(panel: &Panel, look: Look) -> Picture {
    let (w, h) = size(panel, &look);
    let px = |v: u32| look.px(v);
    let (width, height) = (px(w).max(1), px(h).max(1));
    let one = px(1).max(1);
    let mut pixels = vec![BG_TOP; (width * height) as usize];
    // Smooth vertical obsidian-glass background gradient (no flat retro rectangle).
    let h_denom = height.saturating_sub(1).max(1) as f32;
    for y in 0..height {
        let c = lerp_rgb(BG_TOP, BG_BOTTOM, y as f32 / h_denom);
        let row = (y * width) as usize;
        pixels[row..row + width as usize].fill(c);
    }
    let fill = |pixels: &mut [[u8; 3]], x0: u32, y0: u32, x1: u32, y1: u32, colour: [u8; 3]| {
        let (x0, x1) = (x0.min(width), x1.min(width));
        for y in y0..y1.min(height) {
            let row = (y * width) as usize;
            if x0 < x1 {
                pixels[row + x0 as usize..row + x1 as usize].fill(colour);
            }
        }
    };
    let fill_vgrad = |pixels: &mut [[u8; 3]], x0: u32, y0: u32, x1: u32, y1: u32, top_c: [u8; 3], bot_c: [u8; 3]| {
        let (x0, x1) = (x0.min(width), x1.min(width));
        let y1 = y1.min(height);
        let span = y1.saturating_sub(y0).saturating_sub(1).max(1) as f32;
        for y in y0..y1 {
            let c = lerp_rgb(top_c, bot_c, (y - y0) as f32 / span);
            let row = (y * width) as usize;
            if x0 < x1 {
                pixels[row + x0 as usize..row + x1 as usize].fill(c);
            }
        }
    };
    // Subtle crisp frame (outer cyan-slate rim + soft 1px inner bevel).
    if look.border {
        fill(&mut pixels, 0, 0, width, one, BORDER);
        fill(&mut pixels, 0, height - one, width, height, BORDER);
        fill(&mut pixels, 0, 0, one, height, BORDER);
        fill(&mut pixels, width - one, 0, width, height, BORDER);
        if width > 4 * one && height > 4 * one {
            fill(&mut pixels, one, one, width - one, 2 * one, BORDER_INNER);
            fill(&mut pixels, one, height - 2 * one, width - one, height - one, BORDER_INNER);
            fill(&mut pixels, one, one, 2 * one, height - one, BORDER_INNER);
            fill(&mut pixels, width - 2 * one, one, width - one, height - one, BORDER_INNER);
        }
    } else if width > 2 * one && height > 2 * one {
        // Subtle 1px dark-glass edge on F3/Top HUD cards so they look polished instead of raw cutouts.
        fill(&mut pixels, 0, 0, width, one, BORDER_INNER);
        fill(&mut pixels, 0, height - one, width, height, BORDER_INNER);
        fill(&mut pixels, 0, 0, one, height, BORDER_INNER);
        fill(&mut pixels, width - one, 0, width, height, BORDER_INNER);
    }
    let mut y = top(panel, &look);
    // Text spans to render after backgrounds:
    // (row_idx, span_idx, is_head, column, top_y, box_h, big, heading_style, text, colour).
    let mut texts: Vec<(usize, usize, bool, u32, u32, u32, u32, bool, &str, [u8; 3])> = Vec::new();
    for (row_idx, row) in panel.rows.iter().enumerate() {
        let rh = row_height(&row.band, &look);
        let (y0, y1) = (px(y), px(y + rh));
        match &row.band {
            Band::Title => {
                fill_vgrad(&mut pixels, one, y0, width - one, y1, TITLE_TOP, TITLE_BOTTOM);
                // Signature Vice-City cyan -> violet -> magenta top accent stripe.
                let stripe_h = px(3).max(2).min(y1.saturating_sub(y0));
                let span_w = width.saturating_sub(2 * one).max(1);
                for x in one..width.saturating_sub(one) {
                    let t = (x - one) as f32 / span_w as f32;
                    let c = if t < 0.5 {
                        lerp_rgb([6, 182, 212], [139, 92, 246], t * 2.0)
                    } else {
                        lerp_rgb([139, 92, 246], [236, 72, 153], (t - 0.5) * 2.0)
                    };
                    fill(&mut pixels, x, y0, x + 1, (y0 + stripe_h).min(height), c);
                }
                if y1 > one {
                    fill(&mut pixels, one, y1 - one, width - one, y1, BORDER_INNER);
                }
            }
            Band::Selected => {
                let left_x = px(look.margin / 2);
                let right_x = width.saturating_sub(left_x);
                fill_vgrad(&mut pixels, left_x, y0, right_x, y1, SELECTED_TOP, SELECTED_BOTTOM);
                let accent_w = px(3).max(2);
                fill(&mut pixels, left_x, y0, (left_x + accent_w).min(width), y1, SELECTED_ACCENT);
                if y1 > y0 + one {
                    fill(
                        &mut pixels,
                        left_x + accent_w,
                        y0,
                        right_x,
                        y0 + 1,
                        lerp_rgb(SELECTED_TOP, SELECTED_ACCENT, 0.25),
                    );
                }
            }
            Band::Rule => {
                let line = px(y + rh / 2);
                fill(&mut pixels, px(look.margin), line, width - px(look.margin), line + one, RULE);
            }
            Band::Bars(bars) => {
                let (left, right) = (look.margin, w - look.margin);
                let base = y + rh - 1;
                fill(&mut pixels, px(left), px(base), px(right), y1, RULE);
                let shown = bars.len().min(((right - left) / 3) as usize);
                let mut x = right - shown as u32 * 3;
                for &(tall, tone_of) in &bars[bars.len() - shown..] {
                    let bar = (u32::from(tall) * (rh - 2) / 255).max(u32::from(tall > 0));
                    let col_c = tone(tone_of);
                    let dim_c = lerp_rgb(BG_BOTTOM, col_c, 0.52);
                    let bx0 = px(x);
                    let bx1 = px(x + 2).max(bx0 + 1);
                    let by0 = px(base - bar);
                    let by1 = px(base);
                    fill_vgrad(&mut pixels, bx0, by0, bx1, by1, col_c, dim_c);
                    fill(
                        &mut pixels,
                        bx0,
                        by0,
                        bx1,
                        (by0 + one).min(by1),
                        lerp_rgb(col_c, [255, 255, 255], 0.30),
                    );
                    x += 3;
                }
                y += rh;
                continue;
            }
            Band::Meter { parts, mark, thick } => {
                let (left, right) = (px(look.margin), px(w - look.margin));
                let (top_m, bottom_m) = (px(y + 1), px(y + 1 + u32::from(*thick)));
                let bottom_m = bottom_m.max(top_m + 2);
                fill(&mut pixels, left, top_m, right, bottom_m, TRACK_BG);
                let along = |at: u64| left + (at * u64::from(right - left) / u64::from(u16::MAX)) as u32;
                let mut at = 0u64;
                for &(len, colour) in parts {
                    let next = (at + u64::from(len)).min(u64::from(u16::MAX));
                    let hi = lerp_rgb(colour, [255, 255, 255], 0.18);
                    let lo = lerp_rgb(colour, [0, 0, 0], 0.18);
                    fill_vgrad(&mut pixels, along(at), top_m, along(next), bottom_m, hi, lo);
                    at = next;
                }
                if let Some(mark) = mark {
                    let x = along(u64::from(*mark)).min(right - one);
                    fill(&mut pixels, x, y0, x + one, y1, MARK);
                }
                y += rh;
                continue;
            }
            Band::Plain | Band::Head => {}
        }
        let head = row.band == Band::Head;
        let is_title = row.band == Band::Title;
        for (n, span) in row.spans.iter().enumerate() {
            let (big, at, box_h) = if head {
                if n == 0 {
                    (2, y, rh)
                } else {
                    (1, y + rh.saturating_sub(look.row), look.row)
                }
            } else if is_title {
                (1, y + 3, rh.saturating_sub(4))
            } else {
                (1, y, rh)
            };
            let heading_style = is_title || (head && n == 0) || span.tone == Tone::Heading;
            texts.push((
                row_idx,
                n,
                head,
                u32::from(span.column),
                at,
                box_h,
                big,
                heading_style,
                span.text.as_str(),
                tone(span.tone),
            ));
        }
        y += rh;
    }
    let is_zh_tw = larp_core::i18n::language() == "zh-TW";
    let mut last_row_idx = usize::MAX;
    let mut row_right_edge_px: u32 = 0;
    for (row_idx, span_idx, is_head, column, top_y, box_h, big, heading_style, text, colour) in texts {
        if row_idx != last_row_idx {
            last_row_idx = row_idx;
            row_right_edge_px = px(look.margin);
        }
        if text.trim().is_empty() {
            continue;
        }
        let max_cols = u32::from(panel.columns).saturating_sub(column);
        if max_cols == 0 {
            continue;
        }
        let span_cols = larp_core::i18n::display_width(text) as u32;
        let right_inset_cols = if !look.border && column > 0 {
            if column + span_cols == u32::from(panel.columns) {
                Some(0u32)
            } else if column + span_cols + 1 == u32::from(panel.columns) {
                Some(1u32)
            } else {
                None
            }
        } else {
            None
        };
        let left = look.margin + column * CELL_W;
        let mut x0 = px(left);
        let y0 = px(top_y);
        let box_h_px = px(box_h).max(1);
        let avail_w_px = if let Some(inset_cols) = right_inset_cols {
            let right_edge = width.saturating_sub(px(look.margin + inset_cols * CELL_W));
            right_edge.saturating_sub(row_right_edge_px + px(4)).max(px(max_cols * CELL_W).min(width))
        } else if is_head && span_idx > 0 {
            x0 = row_right_edge_px + px(7);
            width.saturating_sub(px(look.margin)).saturating_sub(x0)
        } else {
            px(max_cols * CELL_W).min(width.saturating_sub(x0))
        };
        let style = if heading_style { font::SpanStyle::Heading } else { font::SpanStyle::Body };

        // Primary Windows path: render the entire text span via anti-aliased TrueType GDI
        // (smooth modern font + native Uniscribe Arabic shaping — zero 5x9 bitmap pixelation).
        if let Some((drawn_w, mask)) = font::rasterize_span(text, avail_w_px.max(1), box_h_px, style, is_zh_tw) {
            if let Some(inset_cols) = right_inset_cols {
                let right_edge = width.saturating_sub(px(look.margin + inset_cols * CELL_W));
                let flush_x = right_edge.saturating_sub(drawn_w);
                x0 = flush_x.max(row_right_edge_px + px(4)).min(width.saturating_sub(drawn_w));
            }
            let x1 = (x0 + drawn_w).min(width);
            let y1 = (y0 + box_h_px).min(height);
            for py in y0..y1 {
                let my = (py - y0) as usize;
                let row_off = (py * width) as usize;
                let mask_off = my * drawn_w as usize;
                for px_x in x0..x1 {
                    let alpha = mask[mask_off + (px_x - x0) as usize];
                    if alpha > 0 {
                        let cover = f32::from(alpha) / 255.0;
                        let at = row_off + px_x as usize;
                        let under = pixels[at];
                        pixels[at] = std::array::from_fn(|n| {
                            (f32::from(under[n]) + (f32::from(colour[n]) - f32::from(under[n])) * cover).round() as u8
                        });
                    }
                }
            }
            row_right_edge_px = row_right_edge_px.max(x1);
            continue;
        }

        // Non-Windows fallback (kept for cross-platform builds).
        let glyph_top_y = top_y + box_h.saturating_sub(GLYPH_H * big) / 2;
        let shaped = arabic::shape_for_overlay(text);
        let mut col = column;
        for c in shaped.chars() {
            let cw = larp_core::i18n::char_width(c) as u32 * big;
            if col + cw > u32::from(panel.columns) {
                break;
            }
            if c == ' ' {
                col += cw;
                continue;
            }
            if c.is_ascii() {
                let glyph = font::glyph(c);
                let left = look.margin + col * CELL_W + big;
                let k = look.scale * big as f32;
                let (gx0, gy0) = (px(left), px(glyph_top_y));
                let gx1 = px(left + glyph[0].len() as u32 * big).min(width);
                let gy1 = px(glyph_top_y + GLYPH_H * big).min(height);
                for py in gy0..gy1 {
                    let (v0, v1) = ((py - gy0) as f32 / k, (py + 1 - gy0) as f32 / k);
                    for px_x in gx0..gx1 {
                        let (u0, u1) = ((px_x - gx0) as f32 / k, (px_x + 1 - gx0) as f32 / k);
                        let mut cover = 0.0f32;
                        for gy in (v0 as usize)..glyph.len().min(v1.ceil() as usize) {
                            let tall = v1.min(gy as f32 + 1.0) - v0.max(gy as f32);
                            for gx in (u0 as usize)..glyph[gy].len().min(u1.ceil() as usize) {
                                if glyph[gy][gx] {
                                    cover += tall * (u1.min(gx as f32 + 1.0) - u0.max(gx as f32));
                                }
                            }
                        }
                        let cover = (cover / ((u1 - u0) * (v1 - v0))).clamp(0.0, 1.0);
                        if cover > 0.0 {
                            let at = (py * width + px_x) as usize;
                            let under = pixels[at];
                            pixels[at] = std::array::from_fn(|n| {
                                (f32::from(under[n]) + (f32::from(colour[n]) - f32::from(under[n])) * cover).round() as u8
                            });
                        }
                    }
                }
            } else {
                let left = look.margin + col * CELL_W;
                let (cx0, cy0) = (px(left), px(glyph_top_y));
                let cell_w_px = px(cw * CELL_W).max(1);
                let cell_h_px = px(GLYPH_H * big).max(1);
                if let Some(mask) = font::rasterize_unicode(c, cell_w_px, cell_h_px, is_zh_tw) {
                    let cx1 = (cx0 + cell_w_px).min(width);
                    let cy1 = (cy0 + cell_h_px).min(height);
                    for py in cy0..cy1 {
                        let my = (py - cy0) as usize;
                        for px_x in cx0..cx1 {
                            let mx = (px_x - cx0) as usize;
                            let alpha = mask[my * cell_w_px as usize + mx];
                            if alpha > 0 {
                                let cover = f32::from(alpha) / 255.0;
                                let at = (py * width + px_x) as usize;
                                let under = pixels[at];
                                pixels[at] = std::array::from_fn(|n| {
                                    (f32::from(under[n]) + (f32::from(colour[n]) - f32::from(under[n])) * cover).round()
                                        as u8
                                });
                            }
                        }
                    }
                }
            }
            col += cw;
        }
    }
    Picture {
        width,
        height,
        pixels,
    }
}

/// How a back buffer's texel is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Texel {
    Rgba8,
    Bgra8,
    Rgb10a2,
    /// Four half floats; the colours are made linear.
    Rgba16f,
}

impl Texel {
    pub(crate) fn bytes(self) -> usize {
        if self == Texel::Rgba16f { 8 } else { 4 }
    }
}

/// An f32 in [0, 1] as an IEEE half (normal values and zero only).
fn half(v: f32) -> u16 {
    if v <= 0.0 {
        return 0;
    }
    let bits = v.to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    if exp <= 0 {
        return 0;
    }
    ((exp as u16) << 10) | ((bits >> 13) & 0x3FF) as u16
}

/// Writes `picture` into `to`, rows `pitch` bytes apart, as `texel`s.
/// The colours are display values: stored as they are in the eight- and
/// ten-bit formats (which the title's frame fills with display values),
/// made linear for the float one.
///
/// # Safety
/// `to` must be writable for `pitch * picture.height` bytes, and `pitch`
/// at least `picture.width * texel.bytes()`.
pub(crate) unsafe fn encode(picture: &Picture, texel: Texel, to: *mut u8, pitch: usize) {
    let linear = |v: u8| {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    for y in 0..picture.height as usize {
        let row = &picture.pixels[y * picture.width as usize..(y + 1) * picture.width as usize];
        // SAFETY: inside the caller's rows.
        let out = unsafe { to.add(y * pitch) };
        for (x, &[r, g, b]) in row.iter().enumerate() {
            // SAFETY: as above; `x` is below the width.
            unsafe {
                match texel {
                    Texel::Rgba8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([r, g, b, 255]),
                    Texel::Bgra8 => out
                        .add(4 * x)
                        .cast::<[u8; 4]>()
                        .write_unaligned([b, g, r, 255]),
                    Texel::Rgb10a2 => {
                        let ten = |v: u8| u32::from(v) * 1023 / 255;
                        let v = ten(r) | ten(g) << 10 | ten(b) << 20 | 3 << 30;
                        out.add(4 * x).cast::<u32>().write_unaligned(v);
                    }
                    Texel::Rgba16f => {
                        let v = [half(linear(r)), half(linear(g)), half(linear(b)), half(1.0)];
                        out.add(8 * x).cast::<[u16; 4]>().write_unaligned(v);
                    }
                }
            }
        }
    }
}

/// The panel to draw at `place`: its number, its picture and the look it
/// was drawn with (`look_of` gives it, or none if the panel does not fit),
/// unless it is the one numbered `drawn`. Drawn outside the place's lock,
/// which [`show`] takes.
fn picture(place: Place, drawn: u64, look_of: impl FnOnce(&Panel) -> Option<Look>) -> Option<(u64, Picture, Look)> {
    let (number, panel) = {
        let panel = SLOTS[place as usize].panel.lock().unwrap_or_else(|e| e.into_inner());
        let (number, panel) = panel.as_ref()?;
        if *number == drawn {
            return None;
        }
        (*number, panel.clone())
    };
    let look = look_of(&panel)?;
    Some((number, raster(&panel, look), look))
}

pub(crate) use copy::{record, supports_format};

/// The copy of the drawn panel into the back buffer (D3D12).
mod copy {
    use std::sync::Mutex;

    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    use super::{Look, PLACES, Panel, Place, SLOTS, Texel, encode, picture, scale, size};

    /// A place's drawn panel: an upload buffer laid out as a texture of the
    /// back buffer's format, for one output, and the number of the panel in
    /// it. A changed panel is drawn into a new buffer; the one before lives
    /// on with the lists that copy from it.
    struct Drawn {
        output: (u32, u32, i32),
        buffer: Option<(ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT)>,
        number: u64,
        /// How far the picture stands in from the output's edges (the
        /// corner's panel).
        inset: u32,
    }

    /// Between the corner's panel and the output's edges, before scaling.
    const CORNER_INSET: u32 = 16;

    /// The scale the corner's panel is drawn at: the monitor's scale for
    /// text (its DPI over 96) times how much the picture is stretched into
    /// the window, so that the panel is as large on the screen as the
    /// system's setting asks of text. At 96 DPI it is 3/4: the font's lines
    /// are 18 pixels, a little above the system's own text. In eighths, so
    /// that the panel's edges fall the same from one drawing to the next.
    fn corner_scale(back_height: u32) -> f32 {
        const AT_96_DPI: f32 = 0.75;
        let (dpi, client_height) = crate::host::shown_dpi().unwrap_or((96, back_height));
        let stretch = if client_height > 0 { back_height as f32 / client_height as f32 } else { 1.0 };
        let stepped = ((dpi as f32 / 96.0 * AT_96_DPI * stretch * 8.0).round() / 8.0).clamp(0.5, 4.0);
        // Snap near-integer scales (e.g. 1.125 at 150% DPI on 1440p) to exact whole
        // pixels so glyph strokes and 1 px meter tracks stay razor-sharp.
        let nearest = stepped.round();
        if nearest >= 1.0 && (stepped - nearest).abs() <= 0.125 {
            nearest
        } else {
            stepped
        }
    }

    static DRAWN: [Mutex<Option<Drawn>>; 3] = [const { Mutex::new(None) }; 3];

    fn texel(format: DXGI_FORMAT) -> Option<Texel> {
        Some(match format {
            DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => Texel::Rgba8,
            DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => Texel::Bgra8,
            DXGI_FORMAT_R10G10B10A2_UNORM => Texel::Rgb10a2,
            DXGI_FORMAT_R16G16B16A16_FLOAT => Texel::Rgba16f,
            _ => return None,
        })
    }

    pub(crate) fn supports_format(format: DXGI_FORMAT) -> bool {
        texel(format).is_some()
    }

    /// Records into `list` the copies of the panels shown into `back` (in
    /// the copy-destination state, `width` x `height` of `format`), drawing
    /// a panel first if it changed. Returns the buffers copied from, which
    /// the caller keeps until the list has run; `None` if nothing was
    /// recorded.
    pub(crate) fn record(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        width: u32,
        height: u32,
    ) -> Option<Vec<ID3D12Resource>> {
        let texel = texel(format)?;
        let buffers: Vec<ID3D12Resource> = PLACES
            .iter()
            .filter(|&&place| SLOTS[place as usize].shown.load(std::sync::atomic::Ordering::Acquire))
            .filter_map(|&place| record_one(host, list, back, format, texel, width, height, place))
            .collect();
        (!buffers.is_empty()).then_some(buffers)
    }

    /// [`record`] for the panel at `place`.
    #[allow(clippy::too_many_arguments)]
    fn record_one(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        texel: Texel,
        width: u32,
        height: u32,
        place: Place,
    ) -> Option<ID3D12Resource> {
        let mut drawn = DRAWN[place as usize].lock().unwrap_or_else(|e| e.into_inner());
        let output = (width, height, format.0);
        if drawn.as_ref().is_some_and(|d| d.output != output) {
            *drawn = None;
        }
        let d = drawn.get_or_insert_with(|| Drawn { output, buffer: None, number: 0, inset: 0 });
        let look_of = |panel: &Panel| match place {
            Place::Middle => {
                let s = scale(panel, width, height);
                (s > 0).then(|| Look::menu(s))
            }
            Place::Corner | Place::Top => {
                let mut s = corner_scale(height);
                loop {
                    let look = Look::corner(s);
                    let (w, h) = size(panel, &look);
                    if look.px(w + 2 * CORNER_INSET) <= width && look.px(h + 2 * CORNER_INSET) <= height {
                        break Some(look);
                    }
                    if s <= 0.5 {
                        break None;
                    }
                    s = ((s - 0.125) * 8.0).round() / 8.0;
                }
            }
        };
        if let Some((number, picture, look)) = picture(place, d.number, look_of) {
            let pitch = (picture.width as u64 * texel.bytes() as u64)
                .next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT));
            let (resource, data) = host.upload_buffer(crate::hostmem::Pool::Upload, pitch * u64::from(picture.height))?;
            let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: format,
                    Width: picture.width,
                    Height: picture.height,
                    Depth: 1,
                    RowPitch: pitch as u32,
                },
            };
            // SAFETY: the new buffer, mapped, is `pitch` bytes a row for the
            // picture's rows, and nothing reads it yet.
            unsafe { encode(&picture, texel, data, pitch as usize) };
            d.buffer = Some((resource, footprint));
            d.number = number;
            d.inset = if place == Place::Middle { 0 } else { look.px(CORNER_INSET) };
        }
        let (buffer, footprint) = d.buffer.as_ref()?;
        let f = footprint.Footprint;
        let inset = d.inset;
        if f.Width + inset > width || f.Height + inset > height {
            return None;
        }
        let (x, y) = match place {
            Place::Middle => ((width - f.Width) / 2, (height - f.Height) / 2),
            Place::Corner => (inset, inset),
            Place::Top => ((width - f.Width) / 2, inset),
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: a borrowed pointer the location never releases.
            pResource: unsafe { std::mem::transmute_copy(buffer) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: *footprint },
        };
        let to = D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: as above.
            pResource: unsafe { std::mem::transmute_copy(back) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        // SAFETY: an open list; the back buffer is a copy destination and
        // holds the footprint at (x, y); the caller keeps the buffer until
        // the list has run.
        unsafe { list.CopyTextureRegion(&to, x, y, 0, &from, None) };
        Some(buffer.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corner_perf_overlay_renders_clean_descenders_and_flush_right_values() {
        const COLS: u16 = 38;
        let pair = |l: &str, lt: Tone, r: &str, rt: Tone| Row {
            band: Band::Plain,
            spans: vec![
                Span { column: 0, text: l.to_owned(), tone: lt },
                Span { column: COLS.saturating_sub(r.chars().count() as u16), text: r.to_owned(), tone: rt },
            ],
        };
        let panel = Panel {
            columns: COLS,
            rows: vec![
                pair("Intel Core i5-13400F", Tone::Text, "3.5 GB  22.4 ms", Tone::Value),
                pair("16 GB RAM", Tone::Text, "83%  13.3 GB", Tone::Value),
                pair("Radeon RX 6700 XT", Tone::Text, "100%   7.7 GB", Tone::Value),
                pair("session", Tone::Dim, "0:03:23", Tone::Value),
                Row {
                    band: Band::Head,
                    spans: vec![
                        Span { column: 0, text: "45".to_owned(), tone: Tone::Heading },
                        Span { column: 5, text: "(90)".to_owned(), tone: Tone::Rgb([132, 204, 148]) },
                        Span { column: 10, text: "fps".to_owned(), tone: Tone::Dim },
                        Span { column: COLS - 7, text: "22.4 ms".to_owned(), tone: Tone::Value },
                    ],
                },
                pair("1% low", Tone::Dim, " 36 fps  27.8 ms", Tone::Value),
                pair("0.1% low", Tone::Dim, " 30 fps  33.3 ms", Tone::Value),
                pair("longest", Tone::Dim, " 26 fps  38.5 ms", Tone::Dim),
                pair("GPU", Tone::Dim, "100%  1.4 MB/frame", Tone::Value),
                pair("VRAM", Tone::Dim, "7.7 / 9.1 / 9.7 GB", Tone::Value),
                Row { band: Band::Meter { parts: vec![(14000, [255, 146, 72]), (9000, [112, 132, 162]), (8000, [86, 156, 255])], mark: Some(58000), thick: 4 }, spans: vec![] },
                pair("texture objects", Tone::Rgb([255, 146, 72]), "1.9 GB", Tone::Text),
                Row { band: Band::Meter { parts: vec![(14000, [255, 146, 72])], mark: None, thick: 2 }, spans: vec![] },
                pair("named by no pool", Tone::Dim, "1.1 GB", Tone::Text),
                Row { band: Band::Meter { parts: vec![(8000, [84, 92, 110])], mark: None, thick: 2 }, spans: vec![] },
                pair("ray tracing", Tone::Rgb([255, 98, 124]), "464 MB", Tone::Text),
                Row { band: Band::Meter { parts: vec![(4000, [255, 98, 124])], mark: None, thick: 2 }, spans: vec![] },
                pair("fed graphics heap", Tone::Rgb([236, 206, 76]), "174 MB", Tone::Text),
                Row { band: Band::Meter { parts: vec![(2000, [236, 206, 76])], mark: None, thick: 2 }, spans: vec![] },
                pair("frame generation", Tone::Rgb([244, 124, 206]), "106 MB", Tone::Text),
                Row { band: Band::Meter { parts: vec![(1200, [244, 124, 206])], mark: None, thick: 2 }, spans: vec![] },
                pair("PROFILE", Tone::Dim, "SERIES S", Tone::Value),
                pair("RT", Tone::Dim, "on", Tone::Rgb([132, 204, 148])),
                pair("upscaler", Tone::Dim, "FSR 4 (4.1.2)", Tone::Rgb([132, 204, 148])),
                pair("mode", Tone::Dim, "quality 1.50x", Tone::Value),
                pair("resolution", Tone::Dim, "1280x720 > 1920x1080", Tone::Value),
                pair("frame gen", Tone::Dim, "FSR 3 (3.1.6) 2x", Tone::Rgb([132, 204, 148])),
                pair("DLSS 5", Tone::Dim, "Compute 75%", Tone::Rgb([132, 204, 148])),
                pair("pipelines", Tone::Dim, "52193", Tone::Value),
            ],
        };
        let pic = raster(&panel, Look::corner(0.75));
        assert!(pic.width > 300 && pic.height > 400);
        // Verify TrueType rasterization fits inside tight 1080p corner row height without panics.
        #[cfg(windows)]
        for h in [14u32, 16, 17, 22, 26] {
            let (w, mask) = font::rasterize_span("ray tracing · frame gen · pipelines · queued", 340, h, font::SpanStyle::Body, false)
                .expect("GDI span rasterization must succeed");
            assert!(w > 0 && mask.len() == (w * h) as usize);
            assert!(mask.iter().any(|&a| a > 128), "span must render visible glyphs at height {h}");
        }
        if let Ok(path) = std::env::var("LARP_DUMP_OVERLAY_PREVIEW") {
            let mut ppm = format!("P6\n{} {}\n255\n", pic.width, pic.height).into_bytes();
            for &[r, g, b] in &pic.pixels {
                ppm.extend_from_slice(&[r, g, b]);
            }
            let _ = std::fs::write(path, ppm);
        }
    }
}
