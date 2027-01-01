//! Makes the mouse wheel glide.
//!
//! GTK scrolls smoothly with a touchpad, but moves the page a whole step at once for every notch of
//! a wheel. Here a notch only moves the *target*, and the page follows it like a weight on a spring.
//! Touchpads keep GTK's own scrolling, which already tracks the fingers and coasts.

use gtk::prelude::*;
use gtk::{gdk, glib};
use gtk4 as gtk;
use std::cell::RefCell;
use std::rc::Rc;

/// How quickly the page catches up with the wheel, per second. Lower floats longer: 18 settles in
/// about 0.4 seconds.
const STIFFNESS: f64 = 18.0;
/// How far a notch goes, compared with GTK's own step.
const NOTCH_SCALE: f64 = 1.25;
/// Frames further apart than this count as this long, so a stall doesn't become a jump.
const MAX_FRAME_SECONDS: f64 = 0.05;
const FIRST_FRAME_SECONDS: f64 = 1.0 / 60.0;

/// A critically damped spring: it eases in, eases out and never overshoots.
#[derive(Clone, Copy, Debug)]
struct Glide {
    position: f64,
    target: f64,
    velocity: f64,
}

impl Glide {
    fn at(position: f64) -> Self {
        Self {
            position,
            target: position,
            velocity: 0.0,
        }
    }

    /// Moves the target, keeping the current speed so quick notches blend into one motion.
    fn push(&mut self, distance: f64, min: f64, max: f64) {
        // Turning back responds at once instead of first finishing the old direction
        if distance * (self.target - self.position) < 0.0 {
            *self = Self::at(self.position);
        }
        self.target = (self.target + distance).clamp(min, max);
    }

    /// The exact solution for `seconds` of motion, so the path is the same at any frame rate.
    fn advance(&mut self, seconds: f64) {
        let offset = self.position - self.target;
        let pull = self.velocity + STIFFNESS * offset;
        let decay = (-STIFFNESS * seconds).exp();
        self.position = self.target + (offset + pull * seconds) * decay;
        self.velocity = (self.velocity - STIFFNESS * pull * seconds) * decay;
    }

    fn is_settled(&self) -> bool {
        (self.position - self.target).abs() < 0.5 && self.velocity.abs() < 10.0
    }
}

struct Running {
    glide: Glide,
    /// What the glide last scrolled to. Anything else means the page was moved by other means.
    shown: f64,
    last_frame: Option<i64>,
}

#[derive(Clone)]
struct Axis {
    adjustment: gtk::Adjustment,
    running: Rc<RefCell<Option<Running>>>,
}

impl Axis {
    fn new(adjustment: gtk::Adjustment) -> Self {
        Self {
            adjustment,
            running: Rc::default(),
        }
    }

    fn can_scroll(&self) -> bool {
        self.max() > self.adjustment.lower()
    }

    fn max(&self) -> f64 {
        self.adjustment.upper() - self.adjustment.page_size()
    }

    /// Scrolls by wheel notches.
    fn scroll(&self, scroller: &gtk::ScrolledWindow, notches: f64) {
        let distance = notches * NOTCH_SCALE * self.adjustment.page_size().powf(2.0 / 3.0);
        let (min, max) = (self.adjustment.lower(), self.max());
        let value = self.adjustment.value();

        let mut running = self.running.borrow_mut();
        if let Some(current) = running.as_mut() {
            if was_moved(current.shown, value) {
                current.glide = Glide::at(value);
                current.shown = value;
            }
            current.glide.push(distance, min, max);
            return;
        }
        let mut glide = Glide::at(value);
        glide.push(distance, min, max);
        *running = Some(Running {
            glide,
            shown: value,
            last_frame: None,
        });
        drop(running);

        let axis = self.clone();
        scroller.add_tick_callback(move |_, clock| axis.frame(clock.frame_time()));
    }

    fn frame(&self, now: i64) -> glib::ControlFlow {
        let value = {
            let mut running = self.running.borrow_mut();
            let Some(current) = running.as_mut() else {
                return glib::ControlFlow::Break;
            };
            // The scrollbar, a touchpad or a page change took over
            if was_moved(current.shown, self.adjustment.value()) {
                *running = None;
                return glib::ControlFlow::Break;
            }
            let seconds = current.last_frame.map_or(FIRST_FRAME_SECONDS, |last| {
                ((now - last) as f64 / 1_000_000.0).clamp(0.0, MAX_FRAME_SECONDS)
            });
            current.last_frame = Some(now);
            current.glide.advance(seconds);
            if current.glide.is_settled() {
                let target = current.glide.target;
                *running = None;
                target
            } else {
                current.shown = current.glide.position;
                current.shown
            }
        };
        // Outside the borrow: this runs every handler listening to the scroll position
        self.adjustment.set_value(value);
        if self.running.borrow().is_some() {
            glib::ControlFlow::Continue
        } else {
            glib::ControlFlow::Break
        }
    }
}

fn was_moved(shown: f64, value: f64) -> bool {
    (shown - value).abs() > 0.5
}

/// Makes the mouse wheel glide in `scroller`. Its child may be set before or after.
pub fn attach(scroller: &gtk::ScrolledWindow) {
    listen(scroller);
    scroller.connect_child_notify(listen);
}

/// Listens on the child, whose handlers run before the scroller's own, so GTK never sees the
/// notches handled here.
fn listen(scroller: &gtk::ScrolledWindow) {
    let Some(child) = scroller.child() else {
        return;
    };
    let vertical = Axis::new(scroller.vadjustment());
    let horizontal = Axis::new(scroller.hadjustment());
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
    let weak = scroller.downgrade();
    wheel.connect_scroll(move |wheel, dx, dy| {
        let Some(scroller) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        if wheel.unit() != gdk::ScrollUnit::Wheel || !scroller.settings().is_gtk_enable_animations()
        {
            return glib::Propagation::Proceed;
        }
        let modifiers = wheel.current_event_state();
        if modifiers.contains(gdk::ModifierType::CONTROL_MASK) {
            return glib::Propagation::Proceed;
        }
        // Shift turns the wheel sideways, as everywhere in GTK
        let (dx, dy) = if modifiers.contains(gdk::ModifierType::SHIFT_MASK) {
            (dy, dx)
        } else {
            (dx, dy)
        };
        // A plain wheel also moves a strip that only goes sideways
        let (dx, dy) = if dx == 0.0 && !vertical.can_scroll() {
            (dy, 0.0)
        } else {
            (dx, dy)
        };
        let mut handled = false;
        for (axis, notches) in [(&horizontal, dx), (&vertical, dy)] {
            if notches != 0.0 && axis.can_scroll() {
                axis.scroll(&scroller, notches);
                handled = true;
            }
        }
        if handled {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    child.add_controller(wheel);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(glide: &mut Glide, seconds: f64, fps: f64) -> Vec<f64> {
        (0..(seconds * fps).round() as usize)
            .map(|_| {
                glide.advance(1.0 / fps);
                glide.position
            })
            .collect()
    }

    #[test]
    fn one_notch_glides_to_its_target_without_overshooting() {
        let mut glide = Glide::at(0.0);
        glide.push(70.0, 0.0, 1000.0);
        let path = run(&mut glide, 1.0, 60.0);
        assert!(path[0] < 5.0, "starts gently: {}", path[0]);
        assert!(path.windows(2).all(|p| p[1] >= p[0]));
        assert!(path.iter().all(|p| *p <= 70.0));
        assert!(glide.is_settled());
    }

    #[test]
    fn the_path_does_not_depend_on_the_frame_rate() {
        let mut slow = Glide::at(0.0);
        let mut fast = Glide::at(0.0);
        slow.push(70.0, 0.0, 1000.0);
        fast.push(70.0, 0.0, 1000.0);
        run(&mut slow, 0.2, 30.0);
        run(&mut fast, 0.2, 240.0);
        assert!((slow.position - fast.position).abs() < 1e-6);
    }

    #[test]
    fn quick_notches_add_up_and_stop_at_the_end() {
        let mut glide = Glide::at(0.0);
        glide.push(70.0, 0.0, 100.0);
        run(&mut glide, 0.1, 60.0);
        let speed = glide.velocity;
        glide.push(70.0, 0.0, 100.0);
        assert_eq!(glide.velocity, speed);
        assert_eq!(glide.target, 100.0);
        assert!(run(&mut glide, 1.0, 60.0).iter().all(|p| *p <= 100.0));
    }

    #[test]
    fn turning_back_responds_at_once() {
        let mut glide = Glide::at(500.0);
        glide.push(300.0, 0.0, 1000.0);
        run(&mut glide, 0.1, 60.0);
        let turned_at = glide.position;
        glide.push(-70.0, 0.0, 1000.0);
        assert!(run(&mut glide, 1.0, 60.0).iter().all(|p| *p <= turned_at));
        assert!((glide.position - (turned_at - 70.0)).abs() < 0.5);
    }
}
