// SPDX-License-Identifier: GPL-3.0-or-later
//! The only privileged boundary of the graphical installer.
use super::Drive;
use nodalix_nui::ui::Context;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};

pub(super) const MIB: u64 = 1 << 20;
pub(super) const BOOT: u64 = 2048;

pub(super) fn usable(disk: &Drive) -> u64 {
    (disk.bytes / MIB).saturating_sub(BOOT + 5)
}

pub(super) fn eligible(disk: &Drive) -> bool {
    !disk.live
        && !disk.read_only
        && !disk.external
        && !disk.mounted
        && usable(disk) >= 32 * 1024
        && ["sd", "vd", "xvd", "nvme", "mmcblk"]
            .iter()
            .any(|prefix| disk.name.starts_with(prefix))
        && disk
            .name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

pub(super) fn sequence(disk: &Drive) -> Option<u64> {
    if !eligible(disk) {
        return None;
    }
    std::fs::read_to_string(format!("/sys/class/block/{}/diskseq", disk.name))
        .ok()?
        .trim()
        .parse()
        .ok()
        .filter(|n| *n > 0)
}

#[derive(Default)]
pub(super) struct Account {
    pub name: String,
    pub password: String,
    pub repeat: String,
    pub encrypted: bool,
    pub key: String,
    pub key_repeat: String,
}

fn wipe(text: &mut String) {
    std::mem::take(text).into_bytes().fill(0);
}

impl Drop for Account {
    fn drop(&mut self) {
        self.clear();
    }
}

fn valid(value: &str) -> bool {
    value.len() <= 128
        && value.chars().count() >= 12
        && !value.trim().is_empty()
        && !value.chars().any(char::is_control)
}

impl Account {
    pub fn clear_keys(&mut self) {
        wipe(&mut self.key);
        wipe(&mut self.key_repeat);
    }

    pub fn clear(&mut self) {
        wipe(&mut self.password);
        wipe(&mut self.repeat);
        self.clear_keys();
    }

    pub fn issue(&self) -> Option<&'static str> {
        let reserved = [
            "root", "daemon", "bin", "sys", "nobody", "nodalix", "guest", "systemd", "dbus", "gdm",
            "polkitd", "ftp", "mail", "http", "avahi", "uuidd", "git",
        ];
        if self.name.is_empty() {
            Some("El nombre de usuario empieza por una letra minúscula. La contraseña debe tener al menos 12 caracteres.")
        } else if !self.name.starts_with(|c: char| c.is_ascii_lowercase())
            || self.name.len() > 31
            || !self
                .name
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_'))
            || reserved.contains(&self.name.as_str())
        {
            Some("Elige otro nombre de usuario. Empieza por una letra minúscula y usa hasta 31 letras de a a z, números, guiones o guiones bajos.")
        } else if !valid(&self.password) {
            Some("Usa al menos 12 caracteres y un máximo de 128 bytes, sin saltos de línea.")
        } else if self.password != self.repeat {
            Some("Las contraseñas de la cuenta deben coincidir.")
        } else if self.encrypted && (!valid(&self.key) || self.key == self.password) {
            Some("Elige una clave distinta de la contraseña, de al menos 12 caracteres y hasta 128 bytes.")
        } else if self.encrypted && self.key != self.key_repeat {
            Some("Las claves de cifrado deben coincidir.")
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Event {
    Progress(usize),
    Error(&'static str),
    Complete,
}

pub(super) const STEPS: [&str; 4] = [
    "Verificando la imagen y el disco",
    "Comprobando los repositorios",
    "Preparando las particiones",
    "Instalando el sistema, la cuenta y el escritorio",
];
const FAILURE: &str =
    "La instalación se ha interrumpido. Comprueba la red y el disco antes de volver a intentarlo.";

fn interpret(line: &str) -> Event {
    match line {
        "verify" => Event::Progress(0),
        "network" => Event::Progress(1),
        "partition" => Event::Progress(2),
        "system" => Event::Progress(3),
        "complete" => Event::Complete,
        "error disk" | "error confirm" => {
            Event::Error("El disco ha cambiado o está en uso. Actualiza la lista de discos.")
        }
        "error account" | "error encryption" => {
            Event::Error("Revisa el nombre de usuario y las claves de la cuenta y el disco.")
        }
        "error layout" => {
            Event::Error("Este reparto de espacio no es compatible con el modo de arranque.")
        }
        "error config" | "error profile" => Event::Error(
            "El instalador no pudo verificar la configuración o los componentes de la ISO.",
        ),
        "error busy" => {
            Event::Error("Hay otra instalación o un destino montado. Reinicia desde la ISO.")
        }
        "error incomplete" => Event::Error("Falta verificar el arranque, la cuenta o los archivos instalados. No reinicies desde el disco."),
        "error mount" => {
            Event::Error("No se pudieron montar las particiones del disco de destino.")
        }
        "error sync" => {
            Event::Error("Falló la comprobación de la hora o de las claves de los repositorios.")
        }
        "error base" => Event::Error(
            "No se pudo instalar el sistema base. Comprueba la conexión y el espacio disponible.",
        ),
        "error bootloader" => {
            Event::Error("No se pudo instalar el gestor de arranque. No reinicies desde el disco.")
        }
        "error netconfig" => Event::Error("No se pudo configurar la red del sistema instalado."),
        "error users" => Event::Error("No se pudo configurar la cuenta en el sistema instalado."),
        "error desktop" => Event::Error("No se pudieron instalar las dependencias del escritorio."),
        "error deploy" => Event::Error(
            "No se pudo completar la instalación de los paquetes y la sesión de Nodalix.",
        ),
        "error packages" => Event::Error("Falló la instalación o la verificación de los paquetes de Nodalix."),
        "error migration" => Event::Error("No se pudo configurar la sesión del escritorio de Nodalix."),
        "error hardware" => Event::Error("No se pudo completar la configuración del hardware."),
        "error fstab" => {
            Event::Error("No se pudo guardar la tabla de montaje. No reinicies desde el disco.")
        }
        "error network" => {
            Event::Error("No se pudo acceder a los repositorios. Revisa la conexión a Internet.")
        }
        _ => Event::Error(FAILURE),
    }
}

fn execute(data: &mut [u8], send: impl Fn(Event)) -> std::io::Result<Event> {
    let mut child = Command::new("/usr/bin/sudo")
        .args(["-n", "/usr/local/bin/nodalix-install", "--nodui"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let written = child.stdin.take().unwrap().write_all(data);
    data.fill(0);
    let mut result = Event::Error(FAILURE);
    let mut next = 0;
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        match interpret(&line?) {
            Event::Progress(n) if n == next => {
                next += 1;
                send(Event::Progress(n));
            }
            Event::Complete if next == STEPS.len() => {
                result = Event::Complete;
                break;
            }
            Event::Error(e) => {
                result = Event::Error(e);
                break;
            }
            _ => break,
        }
    }
    let success = child.wait()?.success();
    written?;
    if result == Event::Complete && !success {
        return Ok(Event::Error(FAILURE));
    }
    Ok(result)
}

pub(super) fn start(ctx: Context, mut data: Vec<u8>) -> Receiver<Event> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let send = |event| {
            let _ = tx.send(event);
            ctx.request_repaint();
        };
        let result = execute(&mut data, send);
        data.fill(0);
        send(result.unwrap_or(Event::Error(FAILURE)));
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn install_failures_identify_the_phase_without_echoing_details() {
        for phase in [
            "mount",
            "sync",
            "base",
            "bootloader",
            "netconfig",
            "users",
            "desktop",
            "deploy",
            "packages",
            "migration",
            "hardware",
            "fstab",
        ] {
            assert!(matches!(
                interpret(&format!("error {phase}")),
                Event::Error(message) if message != FAILURE
            ));
        }
        assert_eq!(
            interpret("error base private-output"),
            Event::Error(FAILURE)
        );
    }

    #[test]
    fn credentials_must_match_and_encryption_is_independent() {
        let mut a = Account::default();
        a.password = "a long test value".into();
        a.repeat = a.password.clone();
        for bad in ["root", "nodalix", "x\ny", "a b", "--bad", "A", "a/b", ""] {
            a.name = bad.into();
            assert!(a.issue().is_some());
        }
        a.name = "ana-2".into();
        assert_eq!(a.issue(), None);
        a.encrypted = true;
        a.key = a.password.clone();
        a.key_repeat = a.key.clone();
        assert!(a.issue().is_some());
        a.key = "another long value".into();
        assert!(a.issue().is_some());
        a.key_repeat = a.key.clone();
        assert_eq!(a.issue(), None);
        a.clear();
        assert!(a.key.is_empty() && a.password.is_empty() && a.issue().is_some());
        assert_eq!(interpret("unexpected output"), Event::Error(FAILURE));
    }
}
