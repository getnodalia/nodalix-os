//! Where this computer is, asked of GeoClue. The desktop decides whether an app may know: with
//! location services off, or the app refused, this says why.

use std::time::Duration;

use gio::prelude::*;
use glib::variant::ObjectPath;

const BUS: &str = "org.freedesktop.GeoClue2";
const CLIENT: &str = "org.freedesktop.GeoClue2.Client";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fix {
    pub latitude: f64,
    pub longitude: f64,
    /// Metres.
    pub accuracy: f64,
}

/// How close we need to know.
#[derive(Clone, Copy, Debug)]
pub enum Accuracy {
    City = 4,
    Exact = 8,
}

async fn call(
    bus: &gio::DBusConnection,
    path: &str,
    interface: &str,
    method: &str,
    parameters: Option<glib::Variant>,
) -> Result<glib::Variant, glib::Error> {
    bus.call_future(
        Some(BUS),
        path,
        interface,
        method,
        parameters.as_ref(),
        None,
        gio::DBusCallFlags::NONE,
        10_000,
    )
    .await
}

async fn get(
    bus: &gio::DBusConnection,
    path: &str,
    interface: &str,
    name: &str,
) -> Result<glib::Variant, glib::Error> {
    let reply = call(
        bus,
        path,
        "org.freedesktop.DBus.Properties",
        "Get",
        Some((interface, name).to_variant()),
    )
    .await?;
    reply
        .child_value(0)
        .as_variant()
        .ok_or_else(|| glib::Error::new(gio::IOErrorEnum::Failed, "not a property"))
}

async fn set(
    bus: &gio::DBusConnection,
    path: &str,
    name: &str,
    value: glib::Variant,
) -> Result<(), glib::Error> {
    call(
        bus,
        path,
        "org.freedesktop.DBus.Properties",
        "Set",
        Some((CLIENT, name, value).to_variant()),
    )
    .await
    .map(drop)
}

/// Asks once. `desktop_id` is the app's id, which the desktop shows when it asks for permission.
pub async fn locate(desktop_id: &str, accuracy: Accuracy) -> Result<Fix, glib::Error> {
    let bus = gio::bus_get_future(gio::BusType::System).await?;
    let manager = "/org/freedesktop/GeoClue2/Manager";
    let client = call(
        &bus,
        manager,
        "org.freedesktop.GeoClue2.Manager",
        "GetClient",
        None,
    )
    .await?
    .child_value(0);
    let client = client
        .str()
        .ok_or_else(|| glib::Error::new(gio::IOErrorEnum::Failed, "no client"))?
        .to_string();
    set(&bus, &client, "DesktopId", desktop_id.to_variant()).await?;
    set(
        &bus,
        &client,
        "RequestedAccuracyLevel",
        (accuracy as u32).to_variant(),
    )
    .await?;
    call(&bus, &client, CLIENT, "Start", None).await?;
    let fix = wait_for_fix(&bus, &client).await;
    // Stopping only saves power; failing to is not worth reporting.
    let _ = call(&bus, &client, CLIENT, "Stop", None).await;
    fix
}

async fn wait_for_fix(bus: &gio::DBusConnection, client: &str) -> Result<Fix, glib::Error> {
    for _ in 0..60 {
        let path = get(bus, client, CLIENT, "Location").await?;
        let path = path.str().unwrap_or("/").to_string();
        if path != "/" && ObjectPath::try_from(path.clone()).is_ok() {
            let number = |name| {
                let path = path.clone();
                async move {
                    get(bus, &path, "org.freedesktop.GeoClue2.Location", name)
                        .await?
                        .get::<f64>()
                        .ok_or_else(|| glib::Error::new(gio::IOErrorEnum::Failed, "not a number"))
                }
            };
            return Ok(Fix {
                latitude: number("Latitude").await?,
                longitude: number("Longitude").await?,
                accuracy: number("Accuracy").await?,
            });
        }
        glib::timeout_future(Duration::from_millis(250)).await;
    }
    Err(glib::Error::new(
        gio::IOErrorEnum::TimedOut,
        "no position arrived",
    ))
}
