//! Unity's `com.canonical.Unity.LauncherEntry` signal, which some docks read
//! (Ubuntu Dock and Dash to Dock, KDE's task manager, Plank) to draw a count
//! on an app's icon. Shed sends a bench's launcher the number of things at
//! work in it (`[desktop] icon_marks_launchers`, an experiment): the count
//! shows while it is above zero. Docks clear it when Shed's connection to the
//! session bus ends. Linux only, with feature `launcher-entry`; elsewhere
//! [`update`] does nothing.

/// The signal's app URI and properties for a launcher (its app ID) with
/// `busy` things at work.
pub fn entry(app_id: &str, busy: u32) -> (String, i64, bool) {
    (format!("application://{app_id}.desktop"), busy as i64, busy > 0)
}

/// Sends the launcher's count. Blocks on the session bus: call it off the
/// UI thread. A bus that cannot be reached is given up on, once.
pub fn update(app_id: &str, busy: u32) {
    #[cfg(all(target_os = "linux", feature = "launcher-entry"))]
    {
        use std::collections::HashMap;
        use std::sync::{Mutex, OnceLock};
        use zbus::zvariant::Value;

        static BUS: OnceLock<Mutex<Option<zbus::blocking::Connection>>> = OnceLock::new();
        let bus = BUS.get_or_init(|| {
            Mutex::new(match zbus::blocking::Connection::session() {
                Ok(c) => Some(c),
                Err(e) => {
                    tracing::warn!("no session bus for launcher counts: {e}");
                    None
                }
            })
        });
        let bus = bus.lock().unwrap_or_else(|e| e.into_inner());
        let Some(bus) = bus.as_ref() else { return };
        let (uri, count, visible) = entry(app_id, busy);
        let mut props: HashMap<&str, Value> = HashMap::new();
        props.insert("count", Value::from(count));
        props.insert("count-visible", Value::from(visible));
        let path = format!("/dev/shed/launcher/{:08x}", crate::fnv(app_id));
        if let Err(e) = bus.emit_signal(None::<&str>, path.as_str(), "com.canonical.Unity.LauncherEntry", "Update", &(uri, props)) {
            tracing::warn!("cannot send the launcher count of {app_id}: {e}");
        }
    }
    #[cfg(not(all(target_os = "linux", feature = "launcher-entry")))]
    let _ = (app_id, busy);
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_launchers_count_goes_by_its_desktop_entry() {
        assert_eq!(super::entry("dev.shed.bench.api", 2), ("application://dev.shed.bench.api.desktop".into(), 2, true));
        assert!(!super::entry("dev.shed.bench.api", 0).2);
    }
}
