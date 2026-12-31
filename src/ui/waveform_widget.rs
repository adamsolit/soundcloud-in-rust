use crate::ui::Callback;
use gtk4 as gtk;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::{Cell, RefCell};
use std::f64::consts::PI;
use std::rc::Rc;

/// Bars are drawn on whole pixels so they stay crisp instead of blurring across two columns.
const BAR_WIDTH: f64 = 3.0;
const BAR_STEP: f64 = 5.0;
/// How close (px) the pointer must be to a bookmark to show its name.
const BOOKMARK_HOVER_PX: f64 = 7.0;
/// How long the timeline takes to grow under the pointer.
const GROW_MS: u32 = 160;
/// How much bigger the timeline is under the pointer.
const GROWN_SCALE: f64 = 1.25;
/// How far the timeline reaches out on each side under the pointer. Less than the gap to its
/// neighbours, and the same as the negative margin of `.waveform-canvas` in `theme.css`.
const GROW_SIDE: f64 = 7.0;
/// Free space above and below the bars together, for the comment dots.
const BAR_MARGIN: f64 = 8.0;

/// White at a given opacity; the whole widget is monochrome.
fn ink(cr: &gtk::cairo::Context, alpha: f64) {
    cr.set_source_rgba(1.0, 1.0, 1.0, alpha);
}

/// Reduces samples to one height (0..1) per bar. Each bar covers a bucket of samples and blends its
/// peak with its average: sampling single points would drop peaks and make the shape flicker while
/// resizing.
fn bar_heights(samples: &[f32], bars: usize) -> Vec<f64> {
    if samples.is_empty() {
        return vec![0.3; bars];
    }
    (0..bars)
        .map(|i| {
            let start = (i * samples.len() / bars).min(samples.len() - 1);
            let end = ((i + 1) * samples.len() / bars).clamp(start + 1, samples.len());
            let bucket = &samples[start..end];
            let peak = bucket.iter().copied().fold(0.0f32, f32::max);
            let mean = bucket.iter().sum::<f32>() / bucket.len() as f32;
            // The exponent opens up the dynamics of loud, heavily compressed tracks
            f64::from(peak * 0.55 + mean * 0.45)
                .powf(1.9)
                .clamp(0.06, 1.0)
        })
        .collect()
}

/// Space left free on each side of the timeline.
fn side_inset(grown: f64) -> f64 {
    GROW_SIDE * (1.0 - grown)
}

/// Which moment of the track, 0 to 1, is drawn at `x`.
fn fraction_at(x: f64, width: f64, grown: f64) -> f64 {
    let side = side_inset(grown);
    ((x - side) / (width - 2.0 * side).max(1.0)).clamp(0.0, 1.0)
}

fn rounded_rect(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

pub struct WaveformWidget {
    drawing_area: gtk::DrawingArea,
    samples: Rc<RefCell<Vec<f32>>>,
    /// Bar heights for the current samples and width; recomputed only when either changes.
    bars: Rc<RefCell<Vec<f64>>>,
    progress: Rc<RefCell<f64>>,
    is_dragging: Rc<Cell<bool>>,
    /// Where the pointer is, in pixels from the widget's edge.
    hover_pos: Rc<RefCell<Option<f64>>>,
    duration_ms: Rc<RefCell<u64>>,
    comments: Rc<RefCell<Vec<(f64, String)>>>,
    bookmarks: Rc<RefCell<Vec<BookmarkMarker>>>,
    seek_callback: Callback<dyn Fn(f64)>,
}

impl WaveformWidget {
    /// `height` is the timeline at rest. The room it needs to grow under the pointer is kept free
    /// all the time, so nothing around it moves.
    pub fn new(height: i32) -> Self {
        // Even, so that both sides get whole pixels
        let growth = ((f64::from(height) - BAR_MARGIN) * (GROWN_SCALE - 1.0) / 2.0).round() * 2.0;
        let drawing_area = gtk::DrawingArea::builder()
            .content_height(height + growth as i32)
            .hexpand(true)
            .css_classes(["waveform-canvas"])
            .build();

        // Default wave profile
        let default_samples: Vec<f32> = (0..100)
            .map(|i| {
                let x = i as f32 / 100.0;
                0.2 + 0.6 * (x * std::f32::consts::PI).sin() * (0.8 + 0.2 * (x * 30.0).cos().abs())
            })
            .collect();

        let samples = Rc::new(RefCell::new(default_samples));
        let bars: Rc<RefCell<Vec<f64>>> = Rc::default();
        let progress = Rc::new(RefCell::new(0.0));
        let is_dragging = Rc::new(Cell::new(false));
        let hover_pos = Rc::new(RefCell::new(None));
        let duration_ms = Rc::new(RefCell::new(0u64));
        let comments = Rc::new(RefCell::new(Vec::new()));
        let bookmarks: Rc<RefCell<Vec<BookmarkMarker>>> = Rc::new(RefCell::new(Vec::new()));
        let seek_callback: Callback<dyn Fn(f64)> = Rc::new(RefCell::new(None));

        // Setup draw function
        let samples_clone = Rc::clone(&samples);
        let bars_clone = Rc::clone(&bars);
        let progress_clone = Rc::clone(&progress);
        let hover_clone = Rc::clone(&hover_pos);
        let duration_clone = Rc::clone(&duration_ms);
        let comments_clone = Rc::clone(&comments);
        let bookmarks_clone = Rc::clone(&bookmarks);

        // 0 at rest, 1 fully grown
        let grown = Rc::new(Cell::new(0.0));
        let grown_draw = Rc::clone(&grown);

        let mut pill_font_desc = gtk::pango::FontDescription::from_string(crate::fonts::FAMILIES);
        pill_font_desc.set_weight(gtk::pango::Weight::Semibold);
        pill_font_desc.set_absolute_size(11.0 * gtk::pango::SCALE as f64);

        drawing_area.set_draw_func(move |area, cr, width_i, height_i| {
            let rest_w = width_i as f64 - 2.0 * GROW_SIDE;
            let full = height_i as f64;
            if rest_w <= 10.0 || full - growth <= 5.0 {
                return;
            }
            let grown = grown_draw.get();
            let h = full - growth * (1.0 - grown);
            let scale = 1.0 + (GROWN_SCALE - 1.0) * grown;
            let bar_width = BAR_WIDTH * scale;
            let top = ((full - h) / 2.0).round();
            let side = side_inset(grown);
            let w = width_i as f64 - 2.0 * side;
            cr.translate(side, top);

            let progress_x = *progress_clone.borrow() * w;
            let hover_x = hover_clone.borrow().map(|x: f64| (x - side).clamp(0.0, w));

            // The same bars, spread over the grown length
            let step = BAR_STEP * w / rest_w;
            let bar_count = (rest_w / BAR_STEP).floor() as usize;
            let mut bars = bars_clone.borrow_mut();
            if bars.len() != bar_count {
                *bars = bar_heights(&samples_clone.borrow(), bar_count);
            }

            // Rounded bars around a centre line, leaving room for the comment dots
            let max_height = h - BAR_MARGIN;
            let centre = (full / 2.0).round() - top;
            let moving = grown > 0.0 && grown < 1.0;
            let draw_bars = |from_x: f64, to_x: f64, alpha: f64| {
                let first = (from_x / step).ceil().max(0.0) as usize;
                let last = ((to_x / step).ceil().max(0.0) as usize).min(bars.len());
                ink(cr, alpha);
                for (i, value) in bars.iter().enumerate().take(last).skip(first) {
                    // An even height keeps both ends on whole pixels; while growing, that would jump
                    let half = value * max_height / 2.0;
                    let half = if moving { half } else { half.round() }.max(bar_width / 2.0);
                    rounded_rect(
                        cr,
                        // Thicker around its own middle, so it still marks the same moment
                        i as f64 * step - (bar_width - BAR_WIDTH) / 2.0,
                        centre - half,
                        bar_width,
                        half * 2.0,
                        bar_width / 2.0,
                    );
                }
                let _ = cr.fill();
            };

            // Played, then what a click would play up to, then the rest
            let preview_end = hover_x.unwrap_or(progress_x).max(progress_x);
            draw_bars(0.0, progress_x, 1.0);
            draw_bars(progress_x, preview_end, 0.5);
            draw_bars(preview_end, w, 0.22);

            // Comments: small dots along the bottom edge
            ink(cr, 0.55);
            for (fraction, _) in comments_clone.borrow().iter() {
                cr.arc(fraction * w, h - 2.0, 1.5 * scale, 0.0, 2.0 * PI);
                let _ = cr.fill();
            }

            // Bookmarks: a flag on a hairline, outlined so it reads on played bars too
            let bookmarks = bookmarks_clone.borrow();
            let hovered_bookmark = hover_x.and_then(|x| nearest_bookmark(x, w, &bookmarks));
            for (fraction, _, id) in bookmarks.iter() {
                let x = (fraction * w).round().clamp(4.0, w - 4.0);
                let active = hovered_bookmark.is_some_and(|b| b.2 == *id);
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.75);
                cr.rectangle(x - 1.0, 0.0, 3.0, h);
                let _ = cr.fill();
                ink(cr, if active { 1.0 } else { 0.7 });
                cr.rectangle(x, 0.0, 1.0, h);
                let _ = cr.fill();
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.75);
                let radius = if active { 4.0 } else { 3.0 } * scale;
                cr.arc(x + 0.5, 4.0, radius + 1.0, 0.0, 2.0 * PI);
                let _ = cr.fill();
                ink(cr, 1.0);
                cr.arc(x + 0.5, 4.0, radius, 0.0, 2.0 * PI);
                let _ = cr.fill();
            }

            // Hover line with a time (and bookmark name) pill beside it
            let Some(hover_x) = hover_x else { return };
            ink(cr, 0.9);
            cr.rectangle(hover_x.round().min(w - 1.0), 0.0, 1.0, h);
            let _ = cr.fill();

            let dur = *duration_clone.borrow();
            if dur == 0 {
                return;
            }
            let position_ms = (hover_x / w * dur as f64) as u64;
            let text = format_hover_pill_text(position_ms, hovered_bookmark.map(|b| b.1.as_str()));
            let layout = area.create_pango_layout(Some(&text));
            layout.set_font_description(Some(&pill_font_desc));
            let (_, logical) = layout.pixel_extents();
            let pill_w = f64::from(logical.width()) + 12.0;
            let pill_h = (f64::from(logical.height()) + 4.0).min(h);
            // Beside the line, flipping sides at the right edge, so it never covers the pointer
            let pill_x = if hover_x + 8.0 + pill_w <= w {
                hover_x + 8.0
            } else {
                (hover_x - 8.0 - pill_w).max(0.0)
            }
            .round();
            rounded_rect(cr, pill_x, 0.0, pill_w, pill_h, 6.0);
            cr.set_source_rgba(0.96, 0.96, 0.96, 1.0);
            let _ = cr.fill();
            cr.set_source_rgb(0.07, 0.07, 0.07);
            cr.move_to(pill_x + 6.0, (pill_h - f64::from(logical.height())) / 2.0);
            pangocairo::functions::show_layout(cr, &layout);
        });

        // Grows under the pointer and stays grown while scrubbing outside it
        let area = drawing_area.downgrade();
        let grown_step = Rc::clone(&grown);
        let animation = adw::TimedAnimation::builder()
            .widget(&drawing_area)
            .value_from(0.0)
            .value_to(0.0)
            .duration(GROW_MS)
            .easing(adw::Easing::EaseOutCubic)
            .target(&adw::CallbackAnimationTarget::new(move |value| {
                grown_step.set(value);
                if let Some(area) = area.upgrade() {
                    area.queue_draw();
                }
            }))
            .build();
        let grown_now = Rc::clone(&grown);
        let grow = Rc::new(move |up: bool| {
            let to = if up { 1.0 } else { 0.0 };
            if animation.value_to() != to {
                animation.set_value_from(grown_now.get());
                animation.set_value_to(to);
                animation.play();
            }
        });
        let motion_ctrl = gtk::EventControllerMotion::new();

        // Unified Click + Drag Gesture (fires seek cleanly once on release, prevents double-seek & timer fight while scrubbing)
        let drag_gesture = gtk::GestureDrag::new();
        let drag_start_x = Rc::new(RefCell::new(0.0));

        let drag_start_x_begin = Rc::clone(&drag_start_x);
        let da_drag_begin = drawing_area.clone();
        let prog_drag_begin = Rc::clone(&progress);
        let grown_begin = Rc::clone(&grown);
        let is_drag_begin = Rc::clone(&is_dragging);
        drag_gesture.connect_drag_begin(move |gesture, start_x, _start_y| {
            // Scrubbing must not also drag the window (mini player)
            gesture.set_state(gtk::EventSequenceState::Claimed);
            *drag_start_x_begin.borrow_mut() = start_x;
            is_drag_begin.set(true);
            let width = da_drag_begin.width() as f64;
            if width > 0.0 {
                let pct = fraction_at(start_x, width, grown_begin.get());
                *prog_drag_begin.borrow_mut() = pct;
                da_drag_begin.queue_draw();
            }
        });

        let da_drag_update = drawing_area.clone();
        let prog_drag_update = Rc::clone(&progress);
        let grown_update = Rc::clone(&grown);
        let hover_drag_update = Rc::clone(&hover_pos);
        let drag_start_x_update = Rc::clone(&drag_start_x);
        drag_gesture.connect_drag_update(move |_gesture, offset_x, _offset_y| {
            let width = da_drag_update.width() as f64;
            if width > 0.0 {
                let current_x = *drag_start_x_update.borrow() + offset_x;
                let pct = fraction_at(current_x, width, grown_update.get());
                *prog_drag_update.borrow_mut() = pct;
                *hover_drag_update.borrow_mut() = Some(current_x);
                da_drag_update.queue_draw();
            }
        });

        let da_drag_end = drawing_area.clone();
        let prog_drag_end = Rc::clone(&progress);
        let seek_drag_end = Rc::clone(&seek_callback);
        let drag_start_x_end = Rc::clone(&drag_start_x);
        let grown_end = Rc::clone(&grown);
        let is_drag_end = Rc::clone(&is_dragging);
        let settle = {
            let (motion, grow) = (motion_ctrl.clone(), Rc::clone(&grow));
            let (hover, area) = (Rc::clone(&hover_pos), drawing_area.clone());
            Rc::new(move || {
                if !motion.contains_pointer() {
                    *hover.borrow_mut() = None;
                    grow(false);
                    area.queue_draw();
                }
            })
        };
        let settle_cancel = Rc::clone(&settle);
        drag_gesture.connect_drag_end(move |_gesture, offset_x, _offset_y| {
            is_drag_end.set(false);
            let grown_at_release = grown_end.get();
            settle();
            let width = da_drag_end.width() as f64;
            if width > 0.0 {
                let current_x = *drag_start_x_end.borrow() + offset_x;
                let pct = fraction_at(current_x, width, grown_at_release);
                *prog_drag_end.borrow_mut() = pct;
                da_drag_end.queue_draw();
                if let Some(ref cb) = *seek_drag_end.borrow() {
                    cb(pct);
                }
            }
        });

        let is_drag_cancel = Rc::clone(&is_dragging);
        drag_gesture.connect_cancel(move |_gesture, _seq| {
            is_drag_cancel.set(false);
            settle_cancel();
        });
        drawing_area.add_controller(drag_gesture);

        // Hover line
        let grow_enter = Rc::clone(&grow);
        motion_ctrl.connect_enter(move |_, _, _| grow_enter(true));
        let da_motion = drawing_area.clone();
        let hover_motion = Rc::clone(&hover_pos);

        motion_ctrl.connect_motion(move |_ctrl, x, _y| {
            let width = da_motion.width() as f64;
            if width > 0.0 {
                *hover_motion.borrow_mut() = Some(x);
                da_motion.queue_draw();
            }
        });

        let da_leave = drawing_area.clone();
        let hover_leave = Rc::clone(&hover_pos);
        let is_drag_leave = Rc::clone(&is_dragging);
        motion_ctrl.connect_leave(move |_ctrl| {
            if is_drag_leave.get() {
                return;
            }
            grow(false);
            *hover_leave.borrow_mut() = None;
            da_leave.queue_draw();
        });
        drawing_area.add_controller(motion_ctrl);

        Self {
            drawing_area,
            samples,
            bars,
            progress,
            is_dragging,
            hover_pos,
            duration_ms,
            comments,
            bookmarks,
            seek_callback,
        }
    }

    pub fn widget(&self) -> &gtk::DrawingArea {
        &self.drawing_area
    }

    /// Where a moment of the track, 0 to 1, is drawn at rest, in pixels from the widget's edge.
    pub fn x_of(&self, fraction: f64) -> f64 {
        let length = f64::from(self.drawing_area.width()) - 2.0 * GROW_SIDE;
        GROW_SIDE + fraction * length
    }

    pub fn set_duration_ms(&self, ms: u64) {
        *self.duration_ms.borrow_mut() = ms;
        self.drawing_area.queue_draw();
    }

    pub fn set_samples(&self, new_samples: Vec<f32>) {
        *self.samples.borrow_mut() = new_samples;
        self.bars.borrow_mut().clear();
        self.drawing_area.queue_draw();
    }

    pub fn set_progress(&self, prog: f64) {
        if self.is_dragging.get() {
            return;
        }
        let clamped = prog.clamp(0.0, 1.0);
        let mut curr = self.progress.borrow_mut();
        let w = self.drawing_area.width() as f64;
        if w > 0.0 {
            let old_px = (*curr * w).round();
            let new_px = (clamped * w).round();
            if old_px == new_px {
                *curr = clamped;
                return; // Has not moved by even 1 visual pixel on screen
            }
        }
        *curr = clamped;
        self.drawing_area.queue_draw();
    }

    pub fn set_comments(&self, comment_list: Vec<(f64, String)>) {
        *self.comments.borrow_mut() = comment_list;
        self.drawing_area.queue_draw();
    }

    pub fn set_bookmarks(&self, bookmark_list: Vec<BookmarkMarker>) {
        *self.bookmarks.borrow_mut() = bookmark_list;
        self.drawing_area.queue_draw();
    }

    pub fn connect_seek<F>(&self, callback: F)
    where
        F: Fn(f64) + 'static,
    {
        *self.seek_callback.borrow_mut() = Some(Box::new(callback));
    }
}

type BookmarkMarker = (f64, String, i64);

/// The bookmark under the pointer, if any.
fn nearest_bookmark(x: f64, width: f64, bookmarks: &[BookmarkMarker]) -> Option<&BookmarkMarker> {
    bookmarks
        .iter()
        .map(|b| ((b.0 * width - x).abs(), b))
        .filter(|(distance, _)| *distance <= BOOKMARK_HOVER_PX)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, b)| b)
}

fn format_hover_pill_text(position_ms: u64, bookmark: Option<&str>) -> String {
    let time = crate::models::track::format_milliseconds(position_ms);
    let Some(note) = bookmark else {
        return time;
    };
    let note = if note.chars().count() > 28 {
        format!("{}…", note.chars().take(27).collect::<String>().trim_end())
    } else {
        note.to_string()
    };
    // LRM anchors the timestamp left while FSI/PDI isolates RTL/mixed bookmark names.
    format!("\u{200E}{time}  \u{2068}{note}\u{2069}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_pill_uses_the_same_time_format_as_the_rest_of_the_app() {
        assert_eq!(format_hover_pill_text(4_600_000, None), "1:16:40");
        assert_eq!(format_hover_pill_text(65_000, None), "1:05");
    }

    #[test]
    fn hover_pill_isolates_and_shortens_arabic_bookmark_names() {
        let note = "بداية المقطع الثاني والختام الطويل جدا";
        let rendered = format_hover_pill_text(65_000, Some(note));
        assert!(rendered.starts_with("\u{200E}1:05  \u{2068}بداية المقطع"));
        assert!(rendered.ends_with("…\u{2069}"));
    }

    #[test]
    fn clicks_hit_what_is_drawn_whether_grown_or_not() {
        assert_eq!(fraction_at(GROW_SIDE, 514.0, 0.0), 0.0);
        assert_eq!(fraction_at(514.0 - GROW_SIDE, 514.0, 0.0), 1.0);
        assert_eq!(fraction_at(0.0, 514.0, 1.0), 0.0);
        assert_eq!(fraction_at(514.0, 514.0, 1.0), 1.0);
        assert_eq!(fraction_at(257.0, 514.0, 0.4), 0.5);
        assert_eq!(fraction_at(-20.0, 514.0, 0.4), 0.0);
    }

    #[test]
    fn bookmarks_are_matched_by_pixel_distance() {
        let marks = vec![(0.0, "start".to_string(), 1), (1.0, "end".to_string(), 2)];
        let at = |x| nearest_bookmark(x, 1000.0, &marks).map(|b| b.2);
        assert_eq!(at(0.0), Some(1));
        assert_eq!(at(6.0), Some(1));
        assert_eq!(at(20.0), None);
        assert_eq!(at(1000.0), Some(2));
    }

    #[test]
    fn bars_keep_peaks_and_match_the_requested_count() {
        let mut samples = vec![0.1f32; 1800];
        samples[901] = 1.0; // a single loud sample
        let bars = bar_heights(&samples, 300);
        assert_eq!(bars.len(), 300);
        assert!(bars[150] > bars[10] * 3.0);
        assert_eq!(bar_heights(&[0.5, 1.0], 6).len(), 6);
        assert_eq!(bar_heights(&[], 4), vec![0.3; 4]);
    }
}
