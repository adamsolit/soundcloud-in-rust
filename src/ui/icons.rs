//! The app's own icons, drawn in code.
//!
//! Named icons come from the computer's icon theme, so they looked different on every system and
//! didn't match each other. These share one grid, stroke and set of corners, and need no theme or
//! SVG loader. GTK colours them like its own symbolic icons, so stylesheets keep working.

use gtk::cairo::{Context, Error, FillRule, Format, ImageSurface, LineCap, LineJoin};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene};
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

/// Icons are drawn on a square this wide, whatever size they are shown at.
const GRID: f64 = 24.0;
const STROKE: f64 = 1.8;
const STROKE_FILLED: f64 = 2.4;
/// The size of an icon inside a button.
const BUTTON_ICON: i32 = 18;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Discover,
    Search,
    Library,
    Upload,
    Settings,
    Collapse,
    Expand,
    Back,
    Mail,
    Bell,
    Person,
    /// A person on a round background, for an account without a picture.
    Avatar,
    Refresh,
    Play,
    Star,
    Add,
    Remove,
    Trash,
    Download,
    Queue,
    Details,
    Copy,
    Note,
    Playlist,
    Pause,
    Check,
    Close,
    Shuffle,
    Edit,
    Send,
    History,
    Bookmark,
    Warning,
    Previous,
    Next,
    Repeat,
    RepeatOne,
    More,
    List,
    Muted,
    VolumeLow,
    VolumeMedium,
    VolumeHigh,
    PlayNext,
    Sort,
    /// Shrinks the window to the mini player.
    Shrink,
    /// Brings the full window back.
    Grow,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct IconPaintable {
        /// The icon and whether it is the filled version.
        pub icon: Cell<Option<(Icon, bool)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for IconPaintable {
        const NAME: &'static str = "CloudPulseIcon";
        type Type = super::IconPaintable;
        type Interfaces = (gdk::Paintable, gtk::SymbolicPaintable);
    }

    impl ObjectImpl for IconPaintable {}

    impl PaintableImpl for IconPaintable {
        fn flags(&self) -> gdk::PaintableFlags {
            gdk::PaintableFlags::STATIC_SIZE | gdk::PaintableFlags::STATIC_CONTENTS
        }

        fn intrinsic_width(&self) -> i32 {
            GRID as i32
        }

        fn intrinsic_height(&self) -> i32 {
            GRID as i32
        }

        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            self.snapshot_symbolic(snapshot, width, height, &[gdk::RGBA::WHITE]);
        }
    }

    impl SymbolicPaintableImpl for IconPaintable {
        fn snapshot_symbolic(
            &self,
            snapshot: &gdk::Snapshot,
            width: f64,
            height: f64,
            colors: &[gdk::RGBA],
        ) {
            let (Some((icon, filled)), Some(color), Some(snapshot)) = (
                self.icon.get(),
                colors.first(),
                snapshot.downcast_ref::<gtk::Snapshot>(),
            ) else {
                return;
            };
            let Some(shape) = shape(icon, filled, width, height) else {
                return;
            };
            let bounds = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
            snapshot.push_mask(gtk::gsk::MaskMode::Alpha);
            snapshot.append_texture(&shape, &bounds);
            snapshot.pop();
            snapshot.append_color(color, &bounds);
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    pub struct IconPaintable(ObjectSubclass<imp::IconPaintable>)
        @implements gdk::Paintable, gtk::SymbolicPaintable;
}

/// An icon, whether it is the filled version, and its size in physical pixels.
type ShapeKey = (Icon, bool, i32, i32);

thread_local! {
    static SHAPES: RefCell<HashMap<ShapeKey, gdk::Texture>> = RefCell::default();
    static SCALE: Cell<f64> = const { Cell::new(1.0) };
}

/// Draws icons for the display scale of `window` from now on.
pub fn follow_scale(window: &impl IsA<gtk::Window>) {
    window
        .upcast_ref::<gtk::Window>()
        .connect_realize(|window| {
            let Some(surface) = window.surface() else {
                return;
            };
            set_scale(surface.scale());
            surface.connect_scale_notify(|surface| set_scale(surface.scale()));
        });
}

/// How many physical pixels make up one of GTK's.
pub fn display_scale() -> f64 {
    SCALE.get()
}

fn set_scale(scale: f64) {
    if scale > 0.0 && SCALE.replace(scale) != scale {
        SHAPES.with_borrow_mut(HashMap::clear);
        let all: Vec<_> = PAINTABLES.with_borrow(|all| all.values().cloned().collect());
        for paintable in all {
            paintable.invalidate_contents();
        }
    }
}

/// The icon in white. It is drawn once per size and kept: GTK draws vector content again and sends
/// it to the graphics card in every frame that includes it, and many Windows drivers make every
/// frame include the whole window.
fn shape(icon: Icon, filled: bool, width: f64, height: f64) -> Option<gdk::Texture> {
    let scale = SCALE.get();
    let pixels = |size: f64| (size * scale).ceil().clamp(1.0, 2048.0) as i32;
    let key = (icon, filled, pixels(width), pixels(height));
    if let Some(shape) = SHAPES.with_borrow(|shapes| shapes.get(&key).cloned()) {
        return Some(shape);
    }
    let (w, h) = (key.2, key.3);
    let mut surface = ImageSurface::create(Format::ARgb32, w, h).ok()?;
    {
        let cr = Context::new(&surface).ok()?;
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.scale(f64::from(w) / width, f64::from(h) / height);
        let size = width.min(height);
        cr.translate((width - size) / 2.0, (height - size) / 2.0);
        cr.scale(size / GRID, size / GRID);
        // Cairo keeps its own error state; a failed icon only stays blank
        let _ = draw(&cr, icon, filled);
    }
    surface.flush();
    let stride = surface.stride() as usize;
    let data = surface.data().ok()?;
    let texture = gdk::MemoryTexture::new(
        w,
        h,
        gdk::MemoryFormat::B8g8r8a8Premultiplied,
        &glib::Bytes::from(&data[..]),
        stride,
    )
    .upcast::<gdk::Texture>();
    SHAPES.with_borrow_mut(|shapes| shapes.insert(key, texture.clone()));
    Some(texture)
}

thread_local! {
    static PAINTABLES: RefCell<HashMap<(Icon, bool), IconPaintable>> = RefCell::default();
}

/// The outlined or filled version of `icon`, shared by everything showing it.
pub fn paintable(icon: Icon, filled: bool) -> IconPaintable {
    PAINTABLES.with_borrow_mut(|all| {
        all.entry((icon, filled))
            .or_insert_with(|| {
                let paintable: IconPaintable = glib::Object::new();
                paintable.imp().icon.set(Some((icon, filled)));
                paintable
            })
            .clone()
    })
}

/// An image of the outlined `icon`, in the text colour of its surroundings.
pub fn image(icon: Icon, size: i32) -> gtk::Image {
    gtk::Image::builder()
        .paintable(&paintable(icon, false))
        .pixel_size(size)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build()
}

pub fn set_on_image(image: &gtk::Image, icon: Icon, filled: bool) {
    image.set_paintable(Some(&paintable(icon, filled)));
}

/// Shows `icon` as the only content of `button`.
pub fn set_on_button(button: &gtk::Button, icon: Icon, filled: bool) {
    let image = button
        .child()
        .and_downcast::<gtk::Image>()
        .unwrap_or_else(|| {
            let image = image(icon, BUTTON_ICON);
            button.set_child(Some(&image));
            button.add_css_class("image-button");
            image
        });
    set_on_image(&image, icon, filled);
}

/// Gives a search entry the app's own icons.
pub fn replace_search_icons(entry: &gtk::SearchEntry) {
    // GTK builds the entry with a search icon first and a clear icon last
    for (child, icon) in [
        (entry.first_child(), Icon::Search),
        (entry.last_child(), Icon::Close),
    ] {
        if let Some(image) = child.and_downcast::<gtk::Image>() {
            set_on_image(&image, icon, false);
            image.set_pixel_size(16);
        }
    }
}

/// Changes the size of the icon put on `button` by `set_on_button`.
pub fn resize_on_button(button: &gtk::Button, size: i32) {
    if let Some(image) = button.child().and_downcast::<gtk::Image>() {
        image.set_pixel_size(size);
    }
}

fn draw(cr: &Context, icon: Icon, filled: bool) -> Result<(), Error> {
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
    cr.set_line_width(STROKE);
    cr.set_fill_rule(FillRule::EvenOdd);
    match icon {
        Icon::Discover => {
            // A compass
            circle(cr, 12.0, 12.0, 9.0);
            polygon(cr, &[(16.2, 7.8), (13.7, 13.7), (7.8, 16.2), (10.3, 10.3)]);
            if filled {
                cr.fill()?;
                // The rim is stroked too, so the filled icon is as big as the outline
                circle(cr, 12.0, 12.0, 9.0);
            }
            cr.stroke()
        }
        Icon::Search => {
            cr.set_line_width(if filled { STROKE_FILLED } else { STROKE });
            circle(cr, 10.8, 10.8, 7.3);
            line(cr, &[(16.2, 16.2), (21.0, 21.0)]);
            cr.stroke()
        }
        Icon::Library => {
            // Records on a shelf, the last one leaning
            cr.set_line_width(if filled { STROKE_FILLED } else { STROKE });
            line(cr, &[(4.0, 3.5), (4.0, 20.5)]);
            line(cr, &[(9.3, 3.5), (9.3, 20.5)]);
            polygon(cr, &[(14.6, 4.6), (17.4, 3.7), (21.6, 19.2), (18.8, 20.1)]);
            if filled {
                cr.fill_preserve()?;
            }
            cr.stroke()
        }
        Icon::Upload => {
            cr.set_line_width(if filled { STROKE_FILLED } else { STROKE });
            line(cr, &[(12.0, 15.5), (12.0, 3.8)]);
            line(cr, &[(7.2, 8.4), (12.0, 3.6), (16.8, 8.4)]);
            tray(cr);
            cr.stroke()
        }
        Icon::Settings => {
            gear(cr);
            circle(cr, 12.0, 12.0, 3.0);
            if filled {
                cr.fill()?;
                gear(cr);
            }
            cr.stroke()
        }
        Icon::Collapse => {
            line(cr, &[(14.5, 6.0), (8.5, 12.0), (14.5, 18.0)]);
            cr.stroke()
        }
        Icon::Expand => {
            line(cr, &[(9.5, 6.0), (15.5, 12.0), (9.5, 18.0)]);
            cr.stroke()
        }
        Icon::Back => {
            line(cr, &[(20.0, 12.0), (4.5, 12.0)]);
            line(cr, &[(11.0, 5.5), (4.5, 12.0), (11.0, 18.5)]);
            cr.stroke()
        }
        Icon::Mail => {
            rounded_box(cr, 3.0, 5.2, 18.0, 13.8, 2.6);
            line(cr, &[(3.8, 7.2), (12.0, 13.2), (20.2, 7.2)]);
            cr.stroke()
        }
        Icon::Bell => {
            cr.new_sub_path();
            cr.move_to(4.5, 17.0);
            cr.curve_to(6.0, 15.2, 6.5, 13.5, 6.5, 9.0);
            cr.arc(12.0, 9.0, 5.5, PI, TAU);
            cr.curve_to(17.5, 13.5, 18.0, 15.2, 19.5, 17.0);
            cr.close_path();
            cr.new_sub_path();
            cr.move_to(9.8, 20.4);
            cr.curve_to(10.8, 21.6, 13.2, 21.6, 14.2, 20.4);
            cr.stroke()
        }
        Icon::Person => {
            person(cr);
            cr.stroke()
        }
        Icon::Avatar => {
            cr.push_group();
            circle(cr, 12.0, 12.0, 12.0);
            cr.fill()?;
            cr.pop_group_to_source()?;
            cr.paint_with_alpha(0.14)?;
            cr.set_source_rgb(0.86, 0.86, 0.86);
            cr.translate(12.0, 12.0);
            cr.scale(0.58, 0.58);
            cr.translate(-12.0, -12.4);
            cr.set_line_width(STROKE_FILLED);
            person(cr);
            cr.stroke()
        }
        Icon::Refresh => {
            cr.new_sub_path();
            cr.arc(12.0, 12.0, 8.4, 0.1, TAU - 0.42);
            line(cr, &[(20.4, 3.6), (20.4, 8.6), (15.4, 8.6)]);
            cr.stroke()
        }
        Icon::Play => {
            polygon(cr, &[(7.5, 4.8), (19.0, 12.0), (7.5, 19.2)]);
            if filled {
                cr.fill_preserve()?;
            }
            cr.stroke()
        }
        Icon::Star => {
            let points: Vec<_> = (0..10)
                .map(|corner| {
                    let radius = if corner % 2 == 0 { 9.4 } else { 4.4 };
                    let angle = f64::from(corner) * PI / 5.0 - PI / 2.0;
                    (12.0 + radius * angle.cos(), 12.7 + radius * angle.sin())
                })
                .collect();
            polygon(cr, &points);
            if filled {
                cr.fill_preserve()?;
            }
            cr.stroke()
        }
        Icon::Add => {
            line(cr, &[(12.0, 5.0), (12.0, 19.0)]);
            line(cr, &[(5.0, 12.0), (19.0, 12.0)]);
            cr.stroke()
        }
        Icon::Remove => {
            line(cr, &[(5.0, 12.0), (19.0, 12.0)]);
            cr.stroke()
        }
        Icon::Trash => {
            line(cr, &[(4.0, 6.5), (20.0, 6.5)]);
            line(cr, &[(9.0, 6.5), (9.6, 3.5), (14.4, 3.5), (15.0, 6.5)]);
            line(cr, &[(6.0, 6.5), (7.0, 20.5), (17.0, 20.5), (18.0, 6.5)]);
            line(cr, &[(10.2, 11.0), (10.2, 16.2)]);
            line(cr, &[(13.8, 11.0), (13.8, 16.2)]);
            cr.stroke()
        }
        Icon::Download => {
            line(cr, &[(12.0, 3.5), (12.0, 15.2)]);
            line(cr, &[(7.2, 10.6), (12.0, 15.4), (16.8, 10.6)]);
            tray(cr);
            cr.stroke()
        }
        Icon::Queue => {
            line(cr, &[(3.5, 6.0), (20.5, 6.0)]);
            line(cr, &[(3.5, 12.0), (12.5, 12.0)]);
            line(cr, &[(3.5, 18.0), (10.0, 18.0)]);
            line(cr, &[(17.0, 12.5), (17.0, 20.5)]);
            line(cr, &[(13.0, 16.5), (21.0, 16.5)]);
            cr.stroke()
        }
        Icon::Details => {
            circle(cr, 12.0, 12.0, 9.0);
            line(cr, &[(12.0, 11.4), (12.0, 16.4)]);
            line(cr, &[(12.0, 7.7), (12.0, 7.8)]);
            cr.stroke()
        }
        Icon::Copy => {
            rounded_box(cr, 9.0, 9.0, 11.5, 11.5, 2.6);
            cr.new_sub_path();
            cr.arc(6.1, 12.4, 2.6, PI / 2.0, PI);
            cr.arc(6.1, 6.1, 2.6, PI, PI * 1.5);
            cr.arc(12.4, 6.1, 2.6, PI * 1.5, TAU);
            cr.stroke()
        }
        Icon::Note => {
            circle(cr, 6.6, 17.6, 3.0);
            circle(cr, 17.4, 15.6, 3.0);
            line(cr, &[(9.6, 17.6), (9.6, 5.4), (20.4, 3.4), (20.4, 15.6)]);
            cr.stroke()
        }
        Icon::Playlist => {
            line(cr, &[(3.5, 5.5), (20.5, 5.5)]);
            line(cr, &[(3.5, 11.0), (12.5, 11.0)]);
            line(cr, &[(3.5, 16.5), (9.5, 16.5)]);
            circle(cr, 15.2, 18.0, 2.6);
            line(cr, &[(17.8, 18.0), (17.8, 10.4), (21.0, 11.8)]);
            cr.stroke()
        }
        Icon::Pause => {
            rounded_box(cr, 6.0, 4.8, 4.0, 14.4, 1.2);
            rounded_box(cr, 14.0, 4.8, 4.0, 14.4, 1.2);
            if filled {
                cr.fill_preserve()?;
            }
            cr.stroke()
        }
        Icon::Check => {
            line(cr, &[(4.5, 12.6), (9.8, 17.8), (19.5, 6.8)]);
            cr.stroke()
        }
        Icon::Close => {
            line(cr, &[(6.0, 6.0), (18.0, 18.0)]);
            line(cr, &[(18.0, 6.0), (6.0, 18.0)]);
            cr.stroke()
        }
        Icon::Shuffle => {
            cr.new_sub_path();
            cr.move_to(3.0, 17.0);
            cr.curve_to(11.0, 17.0, 11.0, 7.0, 20.5, 7.0);
            cr.new_sub_path();
            cr.move_to(3.0, 7.0);
            cr.curve_to(6.0, 7.0, 7.8, 8.4, 9.2, 10.0);
            cr.new_sub_path();
            cr.move_to(13.2, 14.4);
            cr.curve_to(14.8, 16.0, 16.8, 17.0, 20.5, 17.0);
            line(cr, &[(17.8, 4.0), (20.8, 7.0), (17.8, 10.0)]);
            line(cr, &[(17.8, 14.0), (20.8, 17.0), (17.8, 20.0)]);
            cr.stroke()
        }
        Icon::Edit => {
            // A pencil
            polygon(
                cr,
                &[
                    (4.0, 20.0),
                    (5.0, 15.6),
                    (16.4, 4.2),
                    (19.8, 7.6),
                    (8.4, 19.0),
                ],
            );
            line(cr, &[(13.6, 7.0), (17.0, 10.4)]);
            cr.stroke()
        }
        Icon::Send => {
            // A paper plane
            polygon(cr, &[(20.8, 3.2), (14.4, 20.8), (10.6, 13.4), (3.2, 9.6)]);
            line(cr, &[(10.6, 13.4), (20.8, 3.2)]);
            cr.stroke()
        }
        Icon::History => {
            circle(cr, 12.0, 12.0, 9.0);
            line(cr, &[(12.0, 6.8), (12.0, 12.0), (15.6, 14.2)]);
            cr.stroke()
        }
        Icon::Bookmark => {
            polygon(
                cr,
                &[
                    (6.0, 3.5),
                    (18.0, 3.5),
                    (18.0, 20.5),
                    (12.0, 15.8),
                    (6.0, 20.5),
                ],
            );
            cr.stroke()
        }
        Icon::Warning => {
            polygon(cr, &[(12.0, 3.6), (21.4, 20.0), (2.6, 20.0)]);
            line(cr, &[(12.0, 9.8), (12.0, 14.2)]);
            line(cr, &[(12.0, 17.0), (12.0, 17.1)]);
            cr.stroke()
        }
        Icon::Previous | Icon::Next => {
            if icon == Icon::Previous {
                cr.translate(GRID, 0.0);
                cr.scale(-1.0, 1.0);
            }
            polygon(cr, &[(5.5, 6.0), (14.8, 12.0), (5.5, 18.0)]);
            if filled {
                cr.fill_preserve()?;
            }
            line(cr, &[(18.7, 6.0), (18.7, 18.0)]);
            cr.stroke()
        }
        Icon::Repeat | Icon::RepeatOne => {
            line(cr, &[(17.4, 3.0), (20.6, 6.2), (17.4, 9.4)]);
            cr.new_sub_path();
            cr.move_to(20.2, 6.2);
            cr.arc_negative(7.0, 9.7, 3.5, PI * 1.5, PI);
            cr.line_to(3.5, 11.2);
            line(cr, &[(6.6, 14.6), (3.4, 17.8), (6.6, 21.0)]);
            cr.new_sub_path();
            cr.move_to(3.8, 17.8);
            cr.arc_negative(17.0, 14.3, 3.5, PI / 2.0, 0.0);
            cr.line_to(20.5, 12.8);
            if icon == Icon::RepeatOne {
                cr.stroke()?;
                cr.set_line_width(1.5);
                line(cr, &[(10.3, 10.7), (12.4, 9.2), (12.4, 14.9)]);
            }
            cr.stroke()
        }
        Icon::More => {
            for x in [5.0, 12.0, 19.0] {
                circle(cr, x, 12.0, 1.7);
            }
            cr.fill()
        }
        Icon::List => {
            for y in [6.0, 12.0, 18.0] {
                line(cr, &[(8.5, y), (20.5, y)]);
                line(cr, &[(4.0, y), (4.0, y + 0.1)]);
            }
            cr.stroke()
        }
        Icon::Muted | Icon::VolumeLow | Icon::VolumeMedium | Icon::VolumeHigh => {
            polygon(
                cr,
                &[
                    (3.0, 9.4),
                    (6.6, 9.4),
                    (11.4, 5.2),
                    (11.4, 18.8),
                    (6.6, 14.6),
                    (3.0, 14.6),
                ],
            );
            if icon == Icon::Muted {
                line(cr, &[(15.6, 9.4), (20.8, 14.6)]);
                line(cr, &[(20.8, 9.4), (15.6, 14.6)]);
            }
            if matches!(icon, Icon::VolumeMedium | Icon::VolumeHigh) {
                cr.new_sub_path();
                cr.arc(11.4, 12.0, 4.8, -0.75, 0.75);
            }
            if icon == Icon::VolumeHigh {
                cr.new_sub_path();
                cr.arc(11.4, 12.0, 9.0, -0.8, 0.8);
            }
            cr.stroke()
        }
        Icon::PlayNext => {
            line(cr, &[(3.5, 6.0), (11.0, 6.0)]);
            line(cr, &[(3.5, 12.0), (20.5, 12.0)]);
            line(cr, &[(3.5, 18.0), (20.5, 18.0)]);
            polygon(cr, &[(15.0, 2.8), (20.5, 6.0), (15.0, 9.2)]);
            cr.stroke()
        }
        Icon::Sort => {
            line(cr, &[(3.5, 7.0), (12.5, 7.0)]);
            line(cr, &[(3.5, 12.0), (10.0, 12.0)]);
            line(cr, &[(3.5, 17.0), (7.5, 17.0)]);
            line(cr, &[(17.2, 5.0), (17.2, 19.0)]);
            line(cr, &[(13.8, 15.6), (17.2, 19.0), (20.6, 15.6)]);
            cr.stroke()
        }
        Icon::Shrink => {
            line(cr, &[(20.0, 4.0), (14.0, 10.0)]);
            line(cr, &[(14.0, 4.8), (14.0, 10.0), (19.2, 10.0)]);
            line(cr, &[(4.0, 20.0), (10.0, 14.0)]);
            line(cr, &[(10.0, 19.2), (10.0, 14.0), (4.8, 14.0)]);
            cr.stroke()
        }
        Icon::Grow => {
            line(cr, &[(14.0, 10.0), (20.0, 4.0)]);
            line(cr, &[(14.8, 4.0), (20.0, 4.0), (20.0, 9.2)]);
            line(cr, &[(10.0, 14.0), (4.0, 20.0)]);
            line(cr, &[(9.2, 20.0), (4.0, 20.0), (4.0, 14.8)]);
            cr.stroke()
        }
    }
}

/// The open box under an upload or download arrow.
fn tray(cr: &Context) {
    cr.new_sub_path();
    cr.move_to(3.5, 15.5);
    cr.line_to(3.5, 18.0);
    cr.arc_negative(6.0, 18.0, 2.5, PI, PI / 2.0);
    cr.arc_negative(18.0, 18.0, 2.5, PI / 2.0, 0.0);
    cr.line_to(20.5, 15.5);
}

fn person(cr: &Context) {
    circle(cr, 12.0, 8.0, 4.2);
    cr.new_sub_path();
    cr.move_to(4.2, 20.5);
    cr.curve_to(4.2, 16.8, 7.4, 15.2, 12.0, 15.2);
    cr.curve_to(16.6, 15.2, 19.8, 16.8, 19.8, 20.5);
}

fn rounded_box(cr: &Context, x: f64, y: f64, width: f64, height: f64, radius: f64) {
    let (right, bottom) = (x + width - radius, y + height - radius);
    let (left, top) = (x + radius, y + radius);
    cr.new_sub_path();
    cr.arc(left, top, radius, PI, PI * 1.5);
    cr.arc(right, top, radius, PI * 1.5, TAU);
    cr.arc(right, bottom, radius, 0.0, PI / 2.0);
    cr.arc(left, bottom, radius, PI / 2.0, PI);
    cr.close_path();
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
