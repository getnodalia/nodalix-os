pub mod about;
pub mod accessibility;
pub mod accounts;
pub mod addresses;
pub mod appearance;
pub mod applications;
pub mod backgrounds;
pub mod bluetooth;
pub mod cloud;
pub mod color;
pub mod datetime;
pub mod desktop;
pub mod displays;
pub mod keyboard;
pub mod localsend;
pub mod multitasking;
mod native_displays;
pub mod network;
pub mod notifications;
pub mod pointing;
pub mod power;
pub mod printers;
pub mod privacy;
pub mod proxy;
pub mod region;
pub mod sharing;
pub mod sound;
pub mod storage;
pub mod updates;
pub mod users;
pub mod vpn;
pub mod wifi;

use crate::app::Page;
use crate::bg::Bg;

/// The page called `id`. An id that is no page gets About.
pub fn build(id: &str, bg: &Bg) -> Box<dyn Page> {
    match id {
        "appearance" => Box::new(appearance::Appearance::new(bg)),
        "desktop" => Box::new(desktop::Desktop::new()),
        "updates" => Box::new(updates::Updates::new(bg)),
        "network" => Box::new(network::Network::new(bg)),
        "wifi" => Box::new(wifi::Wifi::new(bg)),
        "bluetooth" => Box::new(bluetooth::Bluetooth::new(bg)),
        "sharing" => Box::new(sharing::Sharing::new(bg)),
        "localsend" => Box::new(localsend::LocalSend::new(bg)),
        "online-accounts" => Box::new(accounts::Accounts::new(bg)),
        "cloud" => Box::new(cloud::Cloud::new(bg)),
        "display" if native_displays::active() => Box::new(native_displays::Native::new(bg)),
        "display" => Box::new(displays::Displays::new(bg)),
        "sound" => Box::new(sound::Sound::new(bg)),
        "power" => Box::new(power::Power::new(bg)),
        "keyboard" => Box::new(keyboard::Keyboard::new(bg)),
        "mouse" => Box::new(pointing::Pointing::new()),
        "printers" => Box::new(printers::Printers::new(bg)),
        "color" => Box::new(color::Color::new(bg)),
        "notifications" => Box::new(notifications::Notifications::new()),
        "multitasking" => Box::new(multitasking::Multitasking::new()),
        "storage" => Box::new(storage::Storage::new(bg)),
        "applications" => Box::new(applications::Applications::new()),
        "privacy" => Box::new(privacy::Privacy::new()),
        "accessibility" => Box::new(accessibility::Accessibility::new()),
        "datetime" => Box::new(datetime::DateTime::new(bg)),
        "region" => Box::new(region::Region::new(bg)),
        "users" => Box::new(users::Users::new(bg)),
        _ => Box::new(about::About::new()),
    }
}
