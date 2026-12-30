//! The sidebar's icons, drawn by the app itself.
//!
//! Named icons come from the computer's icon theme, so they looked different on every system and
//! didn't match each other. These share one grid, stroke and set of corners, and need no theme or
//! SVG loader. The page being shown gets the filled version.

use gtk::cairo::{Context, Error, FillRule, LineCap, LineJoin};
use gtk::prelude::*;
use gtk4 as gtk;
use std::f64::consts::{PI, TAU};

/// Icons are drawn on a square this wide, whatever size they are shown at.
const GRID: f64 = 24.0;
const STROKE: f64 = 1.8;
const STROKE_ACTIVE: f64 = 2.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavIcon {
    Discover,
    Search,
    Library,
    Upload,
    Settings,
    Collapse,
    Expand,
}

/// Creates a widget showing `icon` in the text colour of its surroundings.
pub fn new(icon: NavIcon, size: i32) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(size)
        .content_height(size)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    set_icon(&area, icon);
    area
}

pub fn set_icon(area: &gtk::DrawingArea, icon: NavIcon) {
    area.set_draw_func(move |area, cr, width, height| {
        let color = area.color();
        cr.set_source_rgba(
            color.red().into(),
            color.green().into(),
            color.blue().into(),
            color.alpha().into(),
        );
        let scale = f64::from(width.min(height)) / GRID;
        cr.scale(scale, scale);
        // Cairo keeps its own error state; a failed icon only stays blank
        let _ = draw(cr, icon, area.has_css_class("active"));
    });
}

/// Switches between the outlined and the filled version.
pub fn set_active(area: &gtk::DrawingArea, active: bool) {
    if active {
        area.add_css_class("active");
    } else {
        area.remove_css_class("active");
    }
    area.queue_draw();
}

fn draw(cr: &Context, icon: NavIcon, active: bool) -> Result<(), Error> {
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    cr.set_line_width(STROKE);
    cr.set_fill_rule(FillRule::EvenOdd);
    match icon {
        NavIcon::Discover => {
            // A compass
            circle(cr, 12.0, 12.0, 9.0);
            polygon(cr, &[(16.2, 7.8), (13.7, 13.7), (7.8, 16.2), (10.3, 10.3)]);
            if active {
                cr.fill()?;
                // The rim is stroked too, so the filled icon is as big as the outline
                circle(cr, 12.0, 12.0, 9.0);
            }
            cr.stroke()
        }
        NavIcon::Search => {
            cr.set_line_width(if active { STROKE_ACTIVE } else { STROKE });
            circle(cr, 10.8, 10.8, 7.3);
            line(cr, &[(16.2, 16.2), (21.0, 21.0)]);
            cr.stroke()
        }
        NavIcon::Library => {
            // Records on a shelf, the last one leaning
            cr.set_line_width(if active { STROKE_ACTIVE } else { STROKE });
            line(cr, &[(4.0, 3.5), (4.0, 20.5)]);
            line(cr, &[(9.3, 3.5), (9.3, 20.5)]);
            polygon(cr, &[(14.6, 4.6), (17.4, 3.7), (21.6, 19.2), (18.8, 20.1)]);
            if active {
                cr.fill_preserve()?;
            }
            cr.stroke()
        }
        NavIcon::Upload => {
            cr.set_line_width(if active { STROKE_ACTIVE } else { STROKE });
            line(cr, &[(12.0, 15.5), (12.0, 3.8)]);
            line(cr, &[(7.2, 8.4), (12.0, 3.6), (16.8, 8.4)]);
            cr.new_sub_path();
            cr.move_to(3.5, 15.5);
            cr.line_to(3.5, 18.0);
            cr.arc_negative(6.0, 18.0, 2.5, PI, PI / 2.0);
            cr.line_to(18.0, 20.5);
            cr.arc_negative(18.0, 18.0, 2.5, PI / 2.0, 0.0);
            cr.line_to(20.5, 15.5);
            cr.stroke()
        }
        NavIcon::Settings => {
            gear(cr);
            circle(cr, 12.0, 12.0, 3.0);
            if active {
                cr.fill()?;
                gear(cr);
            }
            cr.stroke()
        }
        NavIcon::Collapse => {
            line(cr, &[(14.5, 6.0), (8.5, 12.0), (14.5, 18.0)]);
            cr.stroke()
        }
        NavIcon::Expand => {
            line(cr, &[(9.5, 6.0), (15.5, 12.0), (9.5, 18.0)]);
            cr.stroke()
        }
    }
}

fn circle(cr: &Context, x: f64, y: f64, radius: f64) {
    cr.new_sub_path();
    cr.arc(x, y, radius, 0.0, TAU);
    cr.close_path();
}

fn line(cr: &Context, points: &[(f64, f64)]) {
    cr.new_sub_path();
    for &(x, y) in points {
        cr.line_to(x, y);
    }
}

fn polygon(cr: &Context, points: &[(f64, f64)]) {
    line(cr, points);
    cr.close_path();
}

fn gear(cr: &Context) {
    const TEETH: u32 = 8;
    const ROOT: f64 = 7.0;
    const TIP: f64 = 9.4;
    let pitch = TAU / f64::from(TEETH);
    cr.new_sub_path();
    for tooth in 0..TEETH {
        let middle = f64::from(tooth) * pitch - PI / 2.0;
        cr.arc(
            12.0,
            12.0,
            TIP,
            middle - pitch * 0.17,
            middle + pitch * 0.17,
        );
        cr.arc(
            12.0,
            12.0,
            ROOT,
            middle + pitch * 0.32,
            middle + pitch * 0.68,
        );
    }
    cr.close_path();
}
