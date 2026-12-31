//! The icon in the system tray, shown while the app may run without a window.
//!
//! Linux desktops share one protocol for this: a StatusNotifierItem on the session bus, with its
//! menu published as a `dbusmenu`. Only what tray hosts actually use is implemented.

use mpris_server::zbus::{
    self, ObjectPath, OwnedVariant, Structure, Variant, fdo, interface,
    object_server::SignalEmitter,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::UnboundedSender;
use tracing::{info, warn};

use crate::mpris::MprisCommand;

const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";

/// Menu entries by id; ids start at 1 because 0 is the menu itself.
const MENU: [Option<(&str, MprisCommand)>; 6] = [
    Some(("Show SoundCloud", MprisCommand::Raise)),
    Some(("Play / Pause", MprisCommand::PlayPause)),
    Some(("Next Track", MprisCommand::Next)),
    Some(("Previous Track", MprisCommand::Previous)),
    None,
    Some(("Quit", MprisCommand::Quit)),
];

type Properties = HashMap<String, OwnedVariant>;
/// Icon name, icon pixels, title, text.
type ToolTip = (String, Vec<(i32, i32, Vec<u8>)>, String, String);

struct Item {
    commands: UnboundedSender<MprisCommand>,
    playing: Arc<Mutex<String>>,
}

#[interface(name = "org.kde.StatusNotifierItem", crate = "mpris_server::zbus")]
impl Item {
    fn activate(&self, _x: i32, _y: i32) {
        let _ = self.commands.send(MprisCommand::Raise);
    }

    /// Middle click.
    fn secondary_activate(&self, _x: i32, _y: i32) {
        let _ = self.commands.send(MprisCommand::PlayPause);
    }

    fn context_menu(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: String) {}

    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        "soundcloud"
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        "SoundCloud"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        "soundcloud"
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'static> {
        ObjectPath::from_static_str_unchecked(MENU_PATH)
    }

    #[zbus(property)]
    fn tool_tip(&self) -> ToolTip {
        let playing = self.playing.lock().unwrap().clone();
        (String::new(), Vec::new(), "SoundCloud".to_string(), playing)
    }

    #[zbus(signal)]
    async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

struct Menu {
    commands: UnboundedSender<MprisCommand>,
}

fn entry_properties(id: i32) -> Properties {
    let text = |value: &str| OwnedVariant::from(zbus::Str::from(value.to_string()));
    let entry = usize::try_from(id - 1).ok().and_then(|i| MENU.get(i));
    match entry {
        Some(Some((label, _))) => HashMap::from([("label".to_string(), text(label))]),
        Some(None) => HashMap::from([("type".to_string(), text("separator"))]),
        None => HashMap::from([("children-display".to_string(), text("submenu"))]),
    }
}

#[interface(name = "com.canonical.dbusmenu", crate = "mpris_server::zbus")]
impl Menu {
    #[allow(clippy::type_complexity)]
    fn get_layout(
        &self,
        parent: i32,
        _depth: i32,
        _names: Vec<String>,
    ) -> fdo::Result<(u32, (i32, Properties, Vec<OwnedVariant>))> {
        let failed = |e: zbus::Error| fdo::Error::Failed(e.to_string());
        let mut children = Vec::new();
        if parent == 0 {
            for id in 1..=MENU.len() as i32 {
                let entry = Structure::builder()
                    .add_field(id)
                    .add_field(entry_properties(id))
                    .add_field(Vec::<Variant>::new())
                    .build()
                    .map_err(failed)?;
                children.push(OwnedVariant::try_from(Variant::from(entry)).map_err(failed)?);
            }
        }
        Ok((1, (parent, entry_properties(parent), children)))
    }

    fn get_group_properties(&self, ids: Vec<i32>, _names: Vec<String>) -> Vec<(i32, Properties)> {
        let all = 0..=MENU.len() as i32;
        all.filter(|id| ids.is_empty() || ids.contains(id))
            .map(|id| (id, entry_properties(id)))
            .collect()
    }

    fn get_property(&self, id: i32, name: String) -> fdo::Result<OwnedVariant> {
        entry_properties(id)
            .remove(&name)
            .ok_or_else(|| fdo::Error::InvalidArgs(format!("No property {name}")))
    }

    fn event(&self, id: i32, kind: String, _data: OwnedVariant, _time: u32) {
        if kind == "clicked"
            && let Some(Some((_, command))) = usize::try_from(id - 1).ok().and_then(|i| MENU.get(i))
        {
            let _ = self.commands.send(command.clone());
        }
    }

    fn event_group(&self, events: Vec<(i32, String, OwnedVariant, u32)>) -> Vec<i32> {
        for (id, kind, data, time) in events {
            self.event(id, kind, data, time);
        }
        Vec::new()
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(signal)]
    async fn layout_updated(
        emitter: &SignalEmitter<'_>,
        revision: u32,
        parent: i32,
    ) -> zbus::Result<()>;
}

/// A tray icon. It disappears when this is dropped.
pub struct Tray {
    connection: zbus::Connection,
    playing: Arc<Mutex<String>>,
    shown: Arc<AtomicBool>,
    watch: tokio::task::JoinHandle<()>,
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.watch.abort();
        let connection = self.connection.clone();
        tokio::spawn(async move {
            let _ = connection.close().await;
        });
    }
}

impl Tray {
    pub async fn start(commands: UnboundedSender<MprisCommand>) -> zbus::Result<Self> {
        let playing: Arc<Mutex<String>> = Arc::default();
        let shown = Arc::new(AtomicBool::new(false));
        let connection = zbus::connection::Builder::session()
            .serve_at(
                ITEM_PATH,
                Item {
                    commands: commands.clone(),
                    playing: Arc::clone(&playing),
                },
            )
            .serve_at(MENU_PATH, Menu { commands })
            .build()
            .await?;
        register(&connection, &shown).await;
        let watch = tokio::spawn(follow_watcher(connection.clone(), Arc::clone(&shown)));
        Ok(Self {
            connection,
            playing,
            shown,
            watch,
        })
    }

    /// Whether a tray took the icon. Some desktops have none.
    pub fn is_shown(&self) -> bool {
        self.shown.load(Ordering::Relaxed)
    }

    pub async fn set_playing(&self, text: String) {
        *self.playing.lock().unwrap() = text;
        if let Ok(emitter) = SignalEmitter::new(&self.connection, ITEM_PATH) {
            let _ = Item::new_tool_tip(&emitter).await;
        }
    }
}

async fn register(connection: &zbus::Connection, shown: &AtomicBool) {
    let Some(name) = connection.unique_name().map(|name| name.to_string()) else {
        return;
    };
    let result = connection
        .call_method(
            Some(WATCHER),
            "/StatusNotifierWatcher",
            Some(WATCHER),
            "RegisterStatusNotifierItem",
            &(name),
        )
        .await;
    shown.store(result.is_ok(), Ordering::Relaxed);
    match result {
        Ok(_) => info!("Tray icon registered"),
        Err(e) => warn!("No system tray available: {}", e),
    }
}

/// Registers again whenever the desktop's tray restarts.
async fn follow_watcher(connection: zbus::Connection, shown: Arc<AtomicBool>) {
    use futures_util::StreamExt;

    let Ok(bus) = fdo::DBusProxy::new(&connection).await else {
        return;
    };
    let Ok(mut changes) = bus
        .receive_name_owner_changed_with_args(&[(0, WATCHER)])
        .await
    else {
        return;
    };
    while let Some(change) = changes.next().await {
        let Ok(args) = change.args() else { continue };
        if args.new_owner().is_some() {
            register(&connection, &shown).await;
        } else {
            shown.store(false, Ordering::Relaxed);
        }
    }
}
