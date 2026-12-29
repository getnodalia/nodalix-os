//! The search provider the Shell asks while the person types in the overview: it finds apps that
//! are not installed yet (`org.gnome.Shell.SearchProvider2`, on the name the previous Store used).
//!
//! It is a process of its own, `nodalix-store --search-provider`, started by D-Bus when the Shell
//! first asks, and it quits when nobody has asked for a while. It opens no window: it answers from
//! the small index the Store leaves behind each time it reads its catalogues.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;

use glib::variant::ToVariant;
use serde_json::{json, Value};
use tienda_core::catalog::{fold, Catalog};
use tienda_core::model::{Icon, Source};

const BUS_NAME: &str = "os.nodalix.Store.SearchProvider";
const OBJECT_PATH: &str = "/os/nodalix/Store/SearchProvider";
const IDLE_SECONDS: u64 = 45;
/// The overview has room for a few.
const RESULTS: usize = 6;
/// Fewer letters than this find half the catalogue.
const LEAST: usize = 3;

const INTERFACE: &str = r#"
<node>
  <interface name="org.gnome.Shell.SearchProvider2">
    <method name="GetInitialResultSet">
      <arg type="as" name="terms" direction="in"/>
      <arg type="as" name="results" direction="out"/>
    </method>
    <method name="GetSubsearchResultSet">
      <arg type="as" name="previous_results" direction="in"/>
      <arg type="as" name="terms" direction="in"/>
      <arg type="as" name="results" direction="out"/>
    </method>
    <method name="GetResultMetas">
      <arg type="as" name="identifiers" direction="in"/>
      <arg type="aa{sv}" name="metas" direction="out"/>
    </method>
    <method name="ActivateResult">
      <arg type="s" name="identifier" direction="in"/>
      <arg type="as" name="terms" direction="in"/>
      <arg type="u" name="timestamp" direction="in"/>
    </method>
    <method name="LaunchSearch">
      <arg type="as" name="terms" direction="in"/>
      <arg type="u" name="timestamp" direction="in"/>
    </method>
  </interface>
</node>"#;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub summary: String,
    /// A picture's path or an icon theme name; empty for the Store's own icon.
    pub icon: String,
}

/// Where the index is kept.
pub fn path() -> PathBuf {
    glib::user_cache_dir().join("nodalix/store-search.json")
}

/// What is worth offering in the overview: apps that are not installed. The installed ones are
/// already there with their own menu entries.
pub fn index(catalog: &Catalog) -> String {
    let entries: Vec<Value> = catalog
        .apps()
        .iter()
        .filter(|app| !app.installed && !matches!(app.source(), Source::Web | Source::System))
        .map(|app| {
            let icon = match &app.icon {
                Icon::File(path) => path.to_string_lossy().into_owned(),
                Icon::Theme(name) => name.clone(),
                Icon::Suite(_) | Icon::None => String::new(),
            };
            json!([app.id, app.name, app.summary, icon])
        })
        .collect();
    Value::Array(entries).to_string()
}

pub fn load(text: &str) -> Vec<Entry> {
    let Ok(Value::Array(rows)) = serde_json::from_str(text) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let field = |at: usize| row.get(at)?.as_str().map(String::from);
            Some(Entry {
                id: field(0)?,
                name: field(1)?,
                summary: field(2)?,
                icon: field(3)?,
            })
        })
        .collect()
}

/// The ids every term is found in, those whose name begins with the first term before the rest.
pub fn find<S: AsRef<str>>(entries: &[Entry], terms: &[S]) -> Vec<String> {
    let terms: Vec<String> = terms.iter().map(|t| fold(t.as_ref())).collect();
    if terms.iter().map(|t| t.chars().count()).sum::<usize>() < LEAST {
        return Vec::new();
    }
    let mut found: Vec<(u8, usize, &Entry)> = entries
        .iter()
        .filter_map(|entry| {
            let name = fold(&entry.name);
            let summary = fold(&entry.summary);
            let rank = if name.starts_with(&terms[0]) {
                0
            } else if terms.iter().all(|t| name.contains(t)) {
                1
            } else {
                2
            };
            terms
                .iter()
                .all(|t| name.contains(t) || summary.contains(t))
                .then_some((rank, name.len(), entry))
        })
        .collect();
    found.sort_by_key(|(rank, length, _)| (*rank, *length));
    found
        .into_iter()
        .take(RESULTS)
        .map(|(_, _, entry)| entry.id.clone())
        .collect()
}

fn meta(entry: &Entry) -> HashMap<String, glib::Variant> {
    let mut meta = HashMap::new();
    meta.insert("id".to_owned(), entry.id.to_variant());
    meta.insert("name".to_owned(), entry.name.to_variant());
    meta.insert("description".to_owned(), entry.summary.to_variant());
    let icon = if entry.icon.is_empty() {
        "os.nodalix.Store"
    } else {
        &entry.icon
    };
    // A path or a theme name, both of which `gicon` reads.
    meta.insert("gicon".to_owned(), icon.to_variant());
    meta
}

/// Opens the Store on what `argument` asks for.
fn open(argument: String) {
    let program = std::env::current_exe().unwrap_or_else(|_| "nodalix-store".into());
    match std::process::Command::new(program).arg(argument).spawn() {
        // A child that is never waited for stays a zombie after it exits.
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(error) => eprintln!("nodalix-store: {error}"),
    }
}

/// Answers one call of the provider. `Err` is a D-Bus error message.
fn call(
    entries: &[Entry],
    method: &str,
    parameters: &glib::Variant,
) -> Result<Option<glib::Variant>, String> {
    let bad = || format!("{method}: unexpected arguments");
    match method {
        "GetInitialResultSet" => {
            let (terms,) = parameters.get::<(Vec<String>,)>().ok_or_else(bad)?;
            Ok(Some((find(entries, &terms),).to_variant()))
        }
        "GetSubsearchResultSet" => {
            let (_previous, terms) = parameters
                .get::<(Vec<String>, Vec<String>)>()
                .ok_or_else(bad)?;
            // Only the best few were answered before, so the longer words are asked anew.
            Ok(Some((find(entries, &terms),).to_variant()))
        }
        "GetResultMetas" => {
            let (ids,) = parameters.get::<(Vec<String>,)>().ok_or_else(bad)?;
            let metas: Vec<_> = ids
                .iter()
                .filter_map(|id| entries.iter().find(|e| &e.id == id))
                .map(meta)
                .collect();
            Ok(Some((metas,).to_variant()))
        }
        "ActivateResult" => {
            let (id, _terms, _time) = parameters
                .get::<(String, Vec<String>, u32)>()
                .ok_or_else(bad)?;
            open(format!("store:{id}"));
            Ok(None)
        }
        "LaunchSearch" => {
            let (terms, _time) = parameters.get::<(Vec<String>, u32)>().ok_or_else(bad)?;
            open(format!("search:{}", terms.join(" ")));
            Ok(None)
        }
        other => Err(format!("unknown method {other}")),
    }
}

/// Runs the provider until it has been idle for a while.
pub fn run() -> ExitCode {
    match serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("nodalix-store: {error}");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> Result<(), glib::Error> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    let entries = std::fs::read_to_string(path())
        .map(|text| load(&text))
        .unwrap_or_default();
    let asked = Rc::new(RefCell::new(std::time::Instant::now()));
    let node = gio::DBusNodeInfo::for_xml(INTERFACE)?;
    let interface = node
        .lookup_interface("org.gnome.Shell.SearchProvider2")
        .expect("the interface is written above");
    let touched = asked.clone();
    bus.register_object(OBJECT_PATH, &interface)
        .method_call(move |_, _, _, _, method, parameters, invocation| {
            *touched.borrow_mut() = std::time::Instant::now();
            match call(&entries, method, &parameters) {
                Ok(reply) => invocation.return_value(reply.as_ref()),
                Err(error) => {
                    invocation.return_dbus_error("org.freedesktop.DBus.Error.InvalidArgs", &error)
                }
            }
        })
        .build()?;
    let main = glib::MainLoop::new(None, false);
    let lost = main.clone();
    gio::bus_own_name_on_connection(
        &bus,
        BUS_NAME,
        gio::BusNameOwnerFlags::NONE,
        |_, _| {},
        move |_, _| lost.quit(),
    );
    let idle = main.clone();
    glib::timeout_add_seconds_local(5, move || {
        if asked.borrow().elapsed().as_secs() < IDLE_SECONDS {
            return glib::ControlFlow::Continue;
        }
        idle.quit();
        glib::ControlFlow::Break
    });
    main.run();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, name: &str, summary: &str) -> Entry {
        Entry {
            id: id.into(),
            name: name.into(),
            summary: summary.into(),
            icon: String::new(),
        }
    }

    #[test]
    fn names_come_before_summaries_and_short_words_find_nothing() {
        let entries = [
            entry("a", "Image Viewer", "Look at a paint"),
            entry("b", "Paint", "Draw"),
            entry("c", "My Paint Box", "Colours"),
        ];
        assert_eq!(find(&entries, &["paint"]), ["b", "c", "a"]);
        assert_eq!(find(&entries, &["pa"]), Vec::<String>::new());
        assert_eq!(find(&entries, &["paint", "box"]), ["c"]);
    }

    #[test]
    fn a_broken_index_is_an_empty_one() {
        assert!(load("not json").is_empty());
        assert!(load("[[1, 2]]").is_empty());
        let read = load(r#"[["a","A","s",""]]"#);
        assert_eq!(read, [entry("a", "A", "s")]);
    }

    #[test]
    fn the_shell_gets_ids_and_what_to_show_for_them() {
        let entries = [entry("b", "Paint", "Draw")];
        let terms = (vec!["paint".to_string()],).to_variant();
        let found = call(&entries, "GetInitialResultSet", &terms)
            .unwrap()
            .unwrap();
        assert_eq!(found.get::<(Vec<String>,)>().unwrap().0, ["b"]);
        let ids = (vec!["b".to_string(), "gone".to_string()],).to_variant();
        let metas = call(&entries, "GetResultMetas", &ids).unwrap().unwrap();
        assert_eq!(metas.type_().as_str(), "(aa{sv})");
        assert!(call(&entries, "GetInitialResultSet", &ids.child_value(0)).is_err());
    }
}
