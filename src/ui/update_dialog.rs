//! Offers a new version and installs it.

use gtk::glib;
use gtk4 as gtk;
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::updates::{self, Installation, Package, ReadOnly, Update};

thread_local! {
    /// The daily check and the button in Settings may find the same version.
    static IS_OPEN: Cell<bool> = const { Cell::new(false) };
}

/// Tells about `update`. `restart` gets the new program once it is installed.
pub fn show(parent: &impl IsA<gtk::Widget>, update: Update, restart: impl Fn(PathBuf) + 'static) {
    if IS_OPEN.replace(true) {
        return;
    }
    let dialog = adw::AlertDialog::builder()
        .heading(format!("Version {} is available", update.version))
        .body(match update.package {
            Some(_) => format!(
                "You have version {}. SoundCloud restarts to finish the update.",
                updates::VERSION
            ),
            None => format!(
                "You have version {}. This version has to be downloaded from its page.",
                updates::VERSION
            ),
        })
        .build();
    if !update.notes.is_empty() {
        dialog.set_extra_child(Some(&notes(&update.notes)));
    }
    dialog.add_responses(&[("later", "Later")]);
    if update.package.is_some() {
        dialog.add_response("update", "Update");
        dialog.set_response_appearance("update", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("update"));
    } else {
        dialog.add_response("page", "Open page");
        dialog.set_response_appearance("page", adw::ResponseAppearance::Suggested);
    }
    dialog.set_close_response("later");

    let parent = parent.upcast_ref::<gtk::Widget>().clone();
    let restart: Rc<dyn Fn(PathBuf)> = Rc::new(restart);
    dialog.connect_response(None, {
        let parent = parent.clone();
        move |_, response| {
            IS_OPEN.set(false);
            match (response, &update.package) {
                ("update", Some(package)) => {
                    install(
                        &parent,
                        package.clone(),
                        &update.version,
                        Rc::clone(&restart),
                    );
                }
                ("page", _) => open_page(),
                _ => {}
            }
        }
    });
    dialog.present(Some(&parent));
}

fn notes(notes: &[String]) -> gtk::ScrolledWindow {
    let list = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .build();
    for note in notes {
        list.append(
            &gtk::Label::builder()
                .label(note)
                .css_classes(["player-artist"])
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .xalign(0.0)
                .build(),
        );
    }
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(220)
        .child(&list)
        .build()
}

fn open_page() {
    let _ = gtk::gio::AppInfo::launch_default_for_uri(
        updates::DOWNLOAD_PAGE,
        None::<&gtk::gio::AppLaunchContext>,
    );
}

fn install(parent: &gtk::Widget, package: Package, version: &str, restart: Rc<dyn Fn(PathBuf)>) {
    IS_OPEN.set(true);
    let bar = gtk::ProgressBar::new();
    let dialog = adw::AlertDialog::builder()
        .heading(format!("Downloading version {version}"))
        .body(progress_text(0, package.size))
        .extra_child(&bar)
        .build();
    dialog.add_response("cancel", "Cancel");
    dialog.set_close_response("cancel");

    let received = Arc::new(AtomicU64::new(0));
    let download = {
        let (package, received) = (package.clone(), Arc::clone(&received));
        tokio::spawn(async move {
            let installation = tokio::task::spawn_blocking(Installation::begin).await??;
            if let Err(e) = installation.download(&package, &received).await {
                installation.discard();
                return Err(e);
            }
            anyhow::Ok(installation)
        })
    };
    let stop = download.abort_handle();
    dialog.connect_response(None, move |_, _| stop.abort());
    dialog.present(Some(parent));

    // Ends with the download, whose handle is the only other owner of the count
    glib::timeout_add_local(Duration::from_millis(100), {
        let (dialog, bar, size) = (dialog.downgrade(), bar.clone(), package.size);
        let received = Arc::downgrade(&received);
        move || {
            let (Some(dialog), Some(received)) = (dialog.upgrade(), received.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            let received = received.load(Ordering::Relaxed);
            bar.set_fraction((received as f64 / size.max(1) as f64).min(1.0));
            dialog.set_body(&progress_text(received, size));
            glib::ControlFlow::Continue
        }
    });
    drop(received);

    let (parent, version) = (parent.clone(), version.to_string());
    glib::spawn_future_local(async move {
        let result = match download.await {
            Err(e) if e.is_cancelled() => {
                IS_OPEN.set(false);
                let _ = tokio::task::spawn_blocking(updates::discard_download).await;
                return;
            }
            Err(e) => Err(e.into()),
            Ok(Err(e)) => Err(e),
            Ok(Ok(installation)) => {
                // From here on it takes seconds, and stopping halfway would gain nothing
                dialog.set_heading(Some(&format!("Installing version {version}")));
                dialog.set_body("SoundCloud restarts in a moment.");
                dialog.set_response_enabled("cancel", false);
                dialog.set_can_close(false);
                bar.set_fraction(1.0);
                tokio::task::spawn_blocking(move || {
                    let result = installation.install(&package, &version);
                    if result.is_err() {
                        installation.discard();
                    }
                    result
                })
                .await
                .unwrap_or_else(|e| Err(e.into()))
            }
        };
        IS_OPEN.set(false);
        match result {
            Ok(program) => restart(program),
            Err(e) => {
                tracing::warn!("Could not update: {e:#}");
                dialog.force_close();
                show_failure(&parent, &e);
            }
        }
    });
}

fn progress_text(received: u64, size: u64) -> String {
    let megabytes = |bytes: u64| bytes as f64 / 1_000_000.0;
    format!("{:.0} of {:.0} MB", megabytes(received), megabytes(size))
}

fn show_failure(parent: &gtk::Widget, error: &anyhow::Error) {
    let reason = if error.is::<ReadOnly>() {
        error.to_string()
    } else if error.is::<reqwest::Error>() {
        "The download was interrupted. Check your connection and try again.".to_string()
    } else {
        format!("{error}. Your current version still works.")
    };
    let dialog = adw::AlertDialog::builder()
        .heading("The update wasn't installed")
        .body(reason)
        .build();
    dialog.add_responses(&[("close", "Close"), ("page", "Open download page")]);
    dialog.set_close_response("close");
    dialog.connect_response(Some("page"), |_, _| open_page());
    dialog.present(Some(parent));
}
