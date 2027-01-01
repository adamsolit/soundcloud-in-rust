//! A picture that is scaled to the size it is shown at once, instead of in every frame.
//!
//! Scaling costs a graphics card nothing. Without one it is most of the work of scrolling a page
//! full of covers.

use gtk::cairo::{Context, Filter, Format, ImageSurface};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene};
use gtk4 as gtk;
use std::cell::{Cell, RefCell};

thread_local! {
    static WITHOUT_GRAPHICS_CARD: Cell<bool> = const { Cell::new(false) };
}

/// Call when the window turns out to be drawn without the graphics card.
pub fn enable() {
    WITHOUT_GRAPHICS_CARD.set(true);
}

/// What to show for `texture`: itself, or a version that is cheap to draw by the processor.
pub fn paintable(texture: &gdk::Texture) -> gdk::Paintable {
    let fitted: Fitted = glib::Object::new();
    fitted.imp().source.replace(Some(texture.clone()));
    fitted.upcast()
}

/// The size in pixels, and the texture of that size.
type Scaled = (i32, i32, gdk::Texture);

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Fitted {
        pub source: RefCell<Option<gdk::Texture>>,
        scaled: RefCell<Option<Scaled>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Fitted {
        const NAME: &'static str = "CloudPulseFitted";
        type Type = super::Fitted;
        type Interfaces = (gdk::Paintable,);
    }

    impl ObjectImpl for Fitted {}

    impl PaintableImpl for Fitted {
        fn flags(&self) -> gdk::PaintableFlags {
            gdk::PaintableFlags::STATIC_SIZE | gdk::PaintableFlags::STATIC_CONTENTS
        }

        fn intrinsic_width(&self) -> i32 {
            self.source.borrow().as_ref().map_or(0, |t| t.width())
        }

        fn intrinsic_height(&self) -> i32 {
            self.source.borrow().as_ref().map_or(0, |t| t.height())
        }

        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            let source = self.source.borrow();
            let Some(source) = source.as_ref() else {
                return;
            };
            if !WITHOUT_GRAPHICS_CARD.get() {
                source.snapshot(snapshot, width, height);
                return;
            }
            let scale = crate::ui::icons::display_scale();
            let pixels = |size: f64| (size * scale).round().max(1.0) as i32;
            let (w, h) = (pixels(width), pixels(height));
            let mut scaled = self.scaled.borrow_mut();
            if !scaled.as_ref().is_some_and(|s| (s.0, s.1) == (w, h)) {
                *scaled = shrink(source, w, h).map(|texture| (w, h, texture));
            }
            match (scaled.as_ref(), snapshot.downcast_ref::<gtk::Snapshot>()) {
                (Some((_, _, texture)), Some(snapshot)) => {
                    let bounds = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
                    snapshot.append_texture(texture, &bounds);
                }
                _ => source.snapshot(snapshot, width, height),
            }
        }
    }
}

glib::wrapper! {
    pub struct Fitted(ObjectSubclass<imp::Fitted>) @implements gdk::Paintable;
}

/// Returns `None` if the picture would not get smaller.
fn shrink(source: &gdk::Texture, width: i32, height: i32) -> Option<gdk::Texture> {
    let (full_width, full_height) = (source.width(), source.height());
    if width >= full_width || height >= full_height {
        return None;
    }
    let stride = Format::ARgb32.stride_for_width(full_width as u32).ok()?;
    let mut pixels = vec![0u8; stride as usize * full_height as usize];
    source.download(&mut pixels, stride as usize);
    let full =
        ImageSurface::create_for_data(pixels, Format::ARgb32, full_width, full_height, stride)
            .ok()?;
    let mut small = ImageSurface::create(Format::ARgb32, width, height).ok()?;
    {
        let cr = Context::new(&small).ok()?;
        cr.scale(
            f64::from(width) / f64::from(full_width),
            f64::from(height) / f64::from(full_height),
        );
        cr.set_source_surface(&full, 0.0, 0.0).ok()?;
        let pattern = cr.source();
        pattern.set_filter(Filter::Good);
        pattern.set_extend(gtk::cairo::Extend::Pad); // No see-through edges
        cr.paint().ok()?;
    }
    small.flush();
    let stride = small.stride() as usize;
    let bytes = glib::Bytes::from(&small.data().ok()?[..]);
    Some(
        gdk::MemoryTexture::new(
            width,
            height,
            gdk::MemoryFormat::B8g8r8a8Premultiplied,
            &bytes,
            stride,
        )
        .upcast(),
    )
}
