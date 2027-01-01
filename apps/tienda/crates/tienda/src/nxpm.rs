//! NXPM over the session bus, asked without blocking: it installs, removes and updates.

use glib::variant::{ToVariant, Variant};
use tienda_core::catalog::Row;

const NAME: &str = "os.nodalix.Nxpm";
const PATH: &str = "/os/nodalix/Nxpm";
const INTERFACE: &str = "os.nodalix.Nxpm1";
/// Looking for updates asks several servers.
const PATIENCE: i32 = 180_000;

#[derive(Clone)]
pub struct Nxpm {
    bus: gio::DBusConnection,
}

/// What a transaction is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Transaction {
    pub state: String,
    pub progress: f64,
    pub message: String,
    pub error: String,
}

impl Transaction {
    pub fn over(&self) -> bool {
        matches!(self.state.as_str(), "succeeded" | "failed" | "cancelled")
    }
}

/// A `a{sv}` dictionary's value, whatever box it came in.
fn lookup<T: glib::variant::FromVariant>(dict: &Variant, key: &str) -> Option<T> {
    (0..dict.n_children()).find_map(|i| {
        let entry = dict.child_value(i);
        (entry.child_value(0).str() == Some(key))
            .then(|| entry.child_value(1).as_variant())
            .flatten()
            .and_then(|v| v.get::<T>())
    })
}

pub fn row(dict: &Variant) -> Row {
    let text = |key: &str| lookup::<String>(dict, key).unwrap_or_default();
    Row {
        id: text("id"),
        name: text("name"),
        source: text("source"),
        summary: text("summary"),
        version: text("version"),
        available_version: text("available_version"),
        kind: text("kind"),
        installed: lookup(dict, "installed").unwrap_or(false),
        update: lookup(dict, "update").unwrap_or(false),
        appstream_id: text("appstream_id"),
        icon_name: text("icon_name"),
        size: lookup::<u64>(dict, "size").unwrap_or(0),
        unpublished: lookup(dict, "unpublished").unwrap_or(false),
    }
}

pub fn transaction(dict: &Variant) -> Transaction {
    let text = |key: &str| lookup::<String>(dict, key).unwrap_or_default();
    Transaction {
        state: text("state"),
        progress: lookup(dict, "progress").unwrap_or(0.0),
        message: text("message"),
        error: text("error"),
    }
}

/// NXPM's reason, without D-Bus's preamble.
fn reason(mut error: glib::Error) -> String {
    gio::DBusError::strip_remote_error(&mut error);
    plain(error.message())
}

/// An unexpected failure inside NXPM arrives as a whole Python traceback; its last line is what
/// says anything.
fn plain(message: &str) -> String {
    if !message.contains("Traceback (most recent call last)") {
        return message.to_string();
    }
    let last = message.lines().rev().find(|l| !l.trim().is_empty());
    format!("NXPM: {}", last.unwrap_or_default().trim())
}

impl Nxpm {
    pub fn connect() -> Result<Self, String> {
        gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
            .map(|bus| Self { bus })
            .map_err(reason)
    }

    async fn call(&self, method: &str, arguments: Option<Variant>) -> Result<Variant, String> {
        self.bus
            .call_future(
                Some(NAME),
                PATH,
                INTERFACE,
                method,
                arguments.as_ref(),
                None,
                gio::DBusCallFlags::NONE,
                PATIENCE,
            )
            .await
            .map_err(reason)
    }

    async fn rows(&self, method: &str, arguments: Option<Variant>) -> Result<Vec<Row>, String> {
        let reply = self.call(method, arguments).await?;
        let list = reply.child_value(0);
        Ok((0..list.n_children())
            .map(|i| row(&list.child_value(i)))
            .collect())
    }

    pub async fn catalog(&self, source: &str) -> Result<Vec<Row>, String> {
        self.rows("ListCatalog", Some((source,).to_variant())).await
    }

    /// Like `catalog`, after NXPM has asked the makers what they have published.
    pub async fn check_catalog(&self, source: &str) -> Result<Vec<Row>, String> {
        self.rows("CheckCatalog", Some((source,).to_variant()))
            .await
    }

    pub async fn installed(&self, source: &str) -> Result<Vec<Row>, String> {
        self.rows("ListInstalled", Some((source,).to_variant()))
            .await
    }

    pub async fn updates(&self) -> Result<Vec<Row>, String> {
        self.rows("ListUpdates", None).await
    }

    /// Starts a change and answers the transaction to follow.
    pub async fn start(&self, method: &str, arguments: Option<Variant>) -> Result<String, String> {
        let reply = self.call(method, arguments).await?;
        reply
            .child_value(0)
            .get::<String>()
            .ok_or_else(|| "NXPM answered without a transaction".to_string())
    }

    pub async fn transaction(&self, id: &str) -> Result<Transaction, String> {
        let reply = self
            .call("GetTransaction", Some((id,).to_variant()))
            .await?;
        Ok(transaction(&reply.child_value(0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_traceback_is_told_by_its_last_line() {
        let traceback =
            "Traceback (most recent call last):\n  File \"x\", line 1\nValueError: no Flatpak\n\n";
        assert_eq!(plain(traceback), "NXPM: ValueError: no Flatpak");
        assert_eq!(plain("Not enough space."), "Not enough space.");
    }

    #[test]
    fn reads_nxpms_dictionaries() {
        let dict = glib::VariantDict::new(None);
        dict.insert("id", "nodalia:brujula");
        dict.insert("installed", true);
        dict.insert("size", 7u64);
        dict.insert("progress", 0.5f64);
        dict.insert("state", "running");
        let dict = dict.end();
        let row = row(&dict);
        assert_eq!(row.id, "nodalia:brujula");
        assert!(row.installed);
        assert_eq!(row.size, 7);
        let transaction = transaction(&dict);
        assert_eq!(transaction.progress, 0.5);
        assert!(!transaction.over());
    }
}
