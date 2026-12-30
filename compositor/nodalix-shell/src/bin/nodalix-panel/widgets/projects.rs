// SPDX-License-Identifier: GPL-3.0-or-later
//! Opening a design never involves a shell. Only trusted, built-in adapters
//! can request a file. The launcher and the path are resolved again on use.
use super::{
    feeds::{self, Program},
    nodalia::{self, Role},
};
use serde_json::{Value, json};
use std::{
    fs::OpenOptions,
    io::Write,
    os::unix::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Intent {
    New,
    Open,
    Folder,
    Recent(PathBuf),
    Workspace(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    pub intent: Intent,
}

#[derive(Default)]
pub struct Actions {
    pub request: Option<Request>,
    pub busy: Option<String>,
    pub notice: Option<(String, &'static str, Instant)>,
}

impl Actions {
    pub fn ask(&mut self, id: &str, intent: Intent) {
        if self.busy.is_none() {
            self.request = Some(Request {
                id: id.into(),
                intent,
            });
        } else {
            self.notice = Some((id.into(), "Hay un selector abierto", Instant::now()));
        }
    }
    pub fn status(&self, id: &str) -> Option<&'static str> {
        if self.busy.as_deref() == Some(id) {
            return Some("Abriendo…");
        }
        self.notice.as_ref().and_then(|(app, msg, start)| {
            (id == app && start.elapsed() < Duration::from_secs(8)).then_some(*msg)
        })
    }
}

/// Preserve positional fields, including Flatpak's @@u %U @@ wrapper. A
/// file name is never interpolated into other text or interpreted as flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Slot {
    #[default]
    Append,
    Field(usize, bool),
    Unsupported,
}
impl Slot {
    pub fn parse(desktop: &str, exec: &[String]) -> Self {
        let mut section = false;
        let mut line = "";
        for row in desktop.lines().map(str::trim) {
            if row.starts_with('[') {
                section = row == "[Desktop Entry]";
            }
            if section
                && let Some((key, value)) = row.split_once('=')
                && key.trim() == "Exec"
            {
                line = value.trim();
            }
        }
        let mut result = Self::Append;
        let mut fields = 0;
        for token in line.split_ascii_whitespace() {
            if matches!(token, "%u" | "%U" | "%f" | "%F") {
                fields += 1;
                let marker = "__NODALIX_WIDGET_PATH__";
                let mut args = nodalix_shell::apps::arguments(&line.replace(token, marker));
                let Some(i) = args.iter().position(|v| v == marker) else {
                    return Self::Unsupported;
                };
                args.remove(i);
                if i == 0 || args != exec || fields != 1 || line.contains(marker) {
                    return Self::Unsupported;
                }
                result = Self::Field(i, matches!(token, "%u" | "%U"));
            }
        }
        if fields == 0
            && ["%u", "%U", "%f", "%F"]
                .iter()
                .any(|field| line.contains(field))
        {
            return Self::Unsupported;
        }
        result
    }
}
type Outcome<T> = Result<T, &'static str>;
const UNSUPPORTED: &str = "Lanzador no compatible";
const INVALID: &str = "Formato no compatible";
const CHOOSER: &str = "Selector no disponible";

fn command(app: &Program, path: &Path) -> Outcome<Vec<String>> {
    let mut args = app.exec.clone();
    if args.is_empty()
        || !path.is_absolute()
        || args
            .iter()
            .any(|a| matches!(a.as_str(), "-c" | "-lc" | "--command"))
    {
        return Err(UNSUPPORTED);
    }
    let (i, uri) = match app.slot {
        Slot::Append => (args.len(), false),
        Slot::Field(i, uri) if i > 0 && i <= args.len() => (i, uri),
        _ => return Err(UNSUPPORTED),
    };
    let text = path.to_str().filter(|s| !s.contains('\0')).ok_or(INVALID)?;
    let value = if uri {
        use std::fmt::Write;
        let mut uri = String::from("file://");
        for byte in text.bytes() {
            if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
                uri.push(byte as char);
            } else {
                let _ = write!(uri, "%{byte:02X}");
            }
        }
        uri
    } else {
        text.into()
    };
    args.insert(i, value);
    Ok(args)
}

pub fn folders(id: &str) -> bool {
    nodalia::key(id) == "vortia" || editor(id)
}
pub(super) fn editor(id: &str) -> bool {
    matches!(
        nodalia::key(id).as_str(),
        "codigo"
            | "code-insiders"
            | "cursor"
            | "com.cursor.cursor"
            | "sublime_text"
            | "sublime-text"
            | "com.sublimetext.four"
            | "windsurf"
            | "org.kde.kate"
            | "kate"
            | "code"
            | "vscode"
            | "code-oss"
            | "codium"
            | "zed"
            | "dev.zed.zed"
            | "com.visualstudio.code"
            | "com.vscodium.codium"
    )
}

pub fn starter(id: &str) -> Option<&'static str> {
    Some(match nodalia::key(id).as_str() {
        "pluma" | "inkscape" | "org.inkscape.inkscape" => "svg",
        "torno" => "torno",
        "forja" | "librecad" | "org.librecad.librecad" | "qcad" => "dxf",
        "openscad" | "org.openscad.openscad" => "scad",
        "texstudio" | "org.texstudio.texstudio" | "texmaker" | "kile" | "org.kde.kile" => "tex",
        "trama" => "trama",
        "anima" => "anima",
        "papel" => "pdf",
        "letra" | "libreoffice-writer" => "docx",
        "lamina" | "libreoffice-impress" => "pptx",
        "celdas" | "libreoffice-calc" => "xlsx",
        "lienzo" | "krita" | "org.kde.krita" | "gimp" | "gimp-3.0" | "org.gimp.gimp" => "png",
        "vortia" => "caso",
        _ if editor(id) => "md",
        _ if matches!(nodalia::role(id), Role::Files(_, ["md", ..])) => "md",
        _ if matches!(nodalia::role(id), Role::Files(_, ["txt", ..])) => "txt",
        _ => return None,
    })
}

fn template(ext: &str, name: &str) -> Outcome<Vec<u8>> {
    let bytes:&[u8]=match ext {
        "docx"=>include_bytes!("templates/blank.docx"),
        "xlsx"=>include_bytes!("templates/blank.xlsx"),
        "pptx"=>include_bytes!("templates/blank.pptx"),
        "png"=>include_bytes!("templates/blank.png"),
        "pdf"=>include_bytes!("templates/blank.pdf"),
        "svg"=>br#"<svg xmlns="http://www.w3.org/2000/svg" width="1920" height="1080" viewBox="0 0 1920 1080"></svg>"#,
        "dxf"=>b"0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nENDSEC\n0\nEOF\n",
        "torno"=>return Ok(json!({"format":"solidcraft/1","name":name,"units":"mm","params":[],"features":[]}).to_string().into_bytes()),
        "trama"=>return Ok(json!({"format":"figcraft","version":1,"imageIndex":[],"name":name,
            "pages":[1],"current_page":1,"next_id":2,"nodes":{"1":{"id":1,"name":"Página 1","type":"page","children":[],"width":0,"height":0}}}).to_string().into_bytes()),
        "anima"=>return Ok(json!({"format":"anicraft","version":3,"generator":"Nodalix","paths":[],"document":{
            "stage":{"width":1920,"height":1080,"fps":24,"background":{"r":1,"g":1,"b":1,"a":1}},
            "scenes":[{"name":"Escena 1","timeline":{"layers":[{"id":1,"name":"Capa 1","kind":"Normal","visible":true,"locked":false,
            "outline":false,"color":{"r":0.2,"g":0.5,"b":1,"a":1},"keyframes":[{"start":0,"duration":1,"elements":[],"label":""}]}]}}],
            "library":[],"next_id":2}}).to_string().into_bytes()),
        "tex"=>br"\documentclass{article}
\begin{document}
\section{Proyecto}

\end{document}
",
        "scad"=>b"ancho = 40;\nalto = 12;\nfondo = 24;\ncube([ancho, fondo, alto], center = true);\n",
        "txt"=>b"\n",
        "md"=>b"# Proyecto\n\n",
        _=>return Err(INVALID),
    };
    Ok(bytes.to_vec())
}

fn question(id: &str, app: &str, intent: &Intent, types: &[&str]) -> Outcome<Value> {
    let new = *intent == Intent::New;
    let folder = *intent == Intent::Folder;
    let kind = if new {
        let ext = starter(id).ok_or(INVALID)?;
        json!({"Save":{"name":format!("Sin título.{ext}")}})
    } else {
        json!({"Open":{"multiple":false,"directory":folder}})
    };
    let verb = if new {
        "Crear"
    } else if folder {
        "Abrir carpeta"
    } else {
        "Abrir"
    };
    // Archivador matches glob patterns case-sensitively.
    let filters = if new || folder {
        vec![]
    } else {
        let rules: Vec<_> = types
            .iter()
            .map(|ext| {
                let mut glob = String::from("*.");
                for c in ext.chars() {
                    if c.is_ascii_alphabetic() {
                        glob.push_str(&format!("[{c}{}]", c.to_ascii_uppercase()));
                    } else {
                        glob.push(c);
                    }
                }
                json!({"Glob":glob})
            })
            .collect();
        vec![json!({"name":app,"rules":rules})]
    };
    Ok(
        json!({"app_id":id,"parent":"","title":format!("{verb} · {app}"),"kind":kind,
        "accept_label":verb,"modal":false,"filters":filters,"current_filter":if filters.is_empty(){None}else{Some(0)},
        "choices":[],"folder":null}),
    )
}

fn answer(bytes: &[u8]) -> Outcome<Option<PathBuf>> {
    let output = std::str::from_utf8(bytes).map_err(|_| CHOOSER)?;
    for line in output.lines().rev() {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if value == "Cancelled" {
            return Ok(None);
        }
        let Some(paths) = value["Chosen"]["paths"].as_array() else {
            continue;
        };
        if paths.len() != 1 {
            return Err(CHOOSER);
        }
        let data = serde_json::from_value::<Vec<u8>>(paths[0].clone()).map_err(|_| CHOOSER)?;
        let text = String::from_utf8(data).map_err(|_| "Nombre no compatible")?;
        if text.contains('\0') || !Path::new(&text).is_absolute() {
            return Err(INVALID);
        }
        return Ok(Some(text.into()));
    }
    Err(CHOOSER)
}

fn choose(question: Value) -> Outcome<Option<PathBuf>> {
    let mut child = Command::new("nodalix-archivador")
        .arg("--choose")
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| CHOOSER)?;
    let sent = child
        .stdin
        .take()
        .is_some_and(|mut input| input.write_all(question.to_string().as_bytes()).is_ok());
    let output = child.wait_with_output().map_err(|_| CHOOSER)?;
    if !sent || !output.status.success() {
        return Err(CHOOSER);
    }
    answer(&output.stdout)
}

fn prepare(app: &Program, intent: &Intent, mut path: PathBuf) -> Outcome<Vec<String>> {
    let Role::Files(_, types) = nodalia::role(&app.id) else {
        return Err(INVALID);
    };
    if !path.is_absolute() {
        return Err(INVALID);
    }
    if let Intent::Workspace(selected) = intent {
        if selected != &path
            || !editor(&app.id)
            || path.ancestors().any(Path::is_symlink)
            || feeds::head(&path).is_none()
        {
            return Err("Repositorio no disponible");
        }
        return command(app, &path);
    }
    if *intent == Intent::Folder {
        if !folders(&app.id) || !path.is_dir() {
            return Err("Carpeta no disponible");
        }
        if nodalia::key(&app.id) == "vortia" && !path.join("system/controlDict").is_file() {
            return Err("Elige una carpeta de caso");
        }
        return command(app, &path);
    }
    if *intent == Intent::New {
        let ext = starter(&app.id).ok_or(INVALID)?;
        if path.extension().is_none() {
            path.set_extension(ext);
        }
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(ext))
        {
            return Err("Conserva la extensión propuesta");
        }
        let args = command(app, &path)?;
        let name = path.file_stem().and_then(|s| s.to_str()).ok_or(INVALID)?;
        let bytes = template(ext, name)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    "Ya existe. Elige otro nombre"
                } else {
                    "No se pudo crear el archivo"
                }
            })?;
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|_| "Escritura incompleta. Revisa el disco")?;
        return Ok(args);
    }
    if nodalia::extension(&path, types).is_none() {
        return Err(INVALID);
    }
    if !path.is_file() {
        return Err("Archivo no disponible");
    }
    if matches!(intent, Intent::Recent(_)) && path.ancestors().any(Path::is_symlink) {
        return Err("El archivo ha cambiado");
    }
    command(app, &path)
}

impl Request {
    /// Called only on a worker. Cancellation never writes or launches anything.
    pub fn run(&self) -> Outcome<()> {
        let Role::Files(_, types) = nodalia::role(&self.id) else {
            return Err(INVALID);
        };
        let current = || {
            feeds::catalog()
                .into_iter()
                .find(|a| a.id == self.id)
                .ok_or("Aplicación no instalada")
        };
        let app = current()?;
        let args = if self.intent == Intent::New && nodalia::key(&self.id) == "vortia" {
            let mut args = app.exec.clone();
            let index = match app.slot {
                Slot::Append => args.len(),
                Slot::Field(index, _) if index <= args.len() => index,
                _ => return Err(UNSUPPORTED),
            };
            args.insert(index, "--new".into());
            args
        } else {
            let path = if let Intent::Recent(p) | Intent::Workspace(p) = &self.intent {
                p.clone()
            } else {
                let Some(p) = choose(question(&self.id, &app.name, &self.intent, types)?)? else {
                    return Ok(());
                };
                if current()? != app {
                    return Err("La aplicación ha cambiado");
                }
                p
            };
            prepare(&app, &self.intent, path)?
        };
        let (exec, args) = args.split_first().ok_or(UNSUPPORTED)?;
        let mut child = Command::new(exec)
            .args(args)
            .process_group(0)
            .spawn()
            .map_err(|_| "No se pudo abrir la aplicación")?;
        std::thread::spawn(move || child.wait());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };
    // The Linux job supplies an isolated XDG catalogue and a save destination.
    // Use real pointer events, replacing only the modal path selection.
    #[test]
    fn installed_widget_roundtrip() {
        use crate::widgets::{Board, Kind, tests::screen};
        let Ok(id) = std::env::var("NODALIX_WIDGET_TEST_APP") else {
            return;
        };
        let report = PathBuf::from(std::env::var_os("NODALIX_WIDGET_REPORT").unwrap());
        let path = report.with_file_name(format!("Proyecto número 1.{}", starter(&id).unwrap()));
        let mut board = Board::default();
        board.data.apps = feeds::catalog();
        board.layout.order = vec![Kind::App(id.clone())];
        let app = board
            .data
            .apps
            .iter()
            .find(|app| app.id == id)
            .expect("installed desktop entry")
            .clone();
        let click = screen(688.);
        let mut commands = Vec::new();
        for (x, y, intent) in [
            (92., 276., Intent::New),
            (231., 276., Intent::Open),
            (120., 209., Intent::Recent(path.clone())),
        ] {
            assert!(click(&mut board, x, y).is_none());
            let request = board.actions.request.take().expect("widget action");
            assert_eq!(request.id, id);
            assert_eq!(request.intent, intent);
            commands.push(prepare(&app, &request.intent, path.clone()).unwrap());
            assert!(path.metadata().unwrap().len() > 0);
            board.data.files = vec![path.clone()];
        }
        assert_eq!(commands[0], commands[1]);
        assert_eq!(commands[1], commands[2]);
        fs::write(report, json!({"path":path,"commands":commands}).to_string()).unwrap();
    }

    fn program(id: &str, exec: &str) -> Program {
        let desktop = format!(
            "[Desktop Entry]\nType=Application\nName=Demo\nExec={exec}\n[Desktop Action Private]\nExec=elsewhere %f"
        );
        let entry = nodalix_shell::apps::parse(&desktop, "es").unwrap();
        Program {
            id: id.into(),
            name: entry.name,
            icon: String::new(),
            group: String::new(),
            slot: Slot::parse(&desktop, &entry.exec),
            exec: entry.exec,
            actions: vec![],
        }
    }

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("nodalix-projects-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn launcher_honours_file_uri_and_flatpak_slots_without_interpolation() {
        let path = Path::new("/Fotos/ño #1% $(a).png");
        let app = program(
            "org.kde.krita",
            "flatpak run --file-forwarding org.kde.krita @@u %U @@",
        );
        assert_eq!(
            command(&app, path).unwrap(),
            [
                "flatpak",
                "run",
                "--file-forwarding",
                "org.kde.krita",
                "@@u",
                "file:///Fotos/%C3%B1o%20%231%25%20%24%28a%29.png",
                "@@"
            ]
        );
        let app = program("lienzo", r#""/Apps con espacios/Lienzo" --flag %F --end"#);
        assert_eq!(
            command(&app, path).unwrap(),
            [
                "/Apps con espacios/Lienzo",
                "--flag",
                path.to_str().unwrap(),
                "--end"
            ]
        );
        let app = program("os.nodalix.nxpm.lienzo", "lienzo");
        assert_eq!(
            command(&app, path).unwrap(),
            ["lienzo", path.to_str().unwrap()]
        );
        for line in ["sh -c %f", "test %F %U", "test --path=%f"] {
            assert_eq!(command(&program("lienzo", line), path), Err(UNSUPPORTED));
        }
    }

    #[test]
    fn chooser_round_trip_filters_case_and_rejects_bad_answers() {
        let open = question("torno", "Torno", &Intent::Open, &["3mf", "stl"]).unwrap();
        assert_eq!(open["kind"]["Open"]["directory"], false);
        assert_eq!(open["filters"][0]["rules"][0]["Glob"], "*.3[mM][fF]");
        assert_eq!(
            question("torno", "Torno", &Intent::New, &[]).unwrap()["kind"]["Save"]["name"],
            "Sin título.torno"
        );
        assert_eq!(
            question("codigo", "Código", &Intent::Folder, &[]).unwrap()["kind"]["Open"]["directory"],
            true
        );
        let path = "/Modelos/Soporte número 2.stl";
        let reply = json!({"Chosen":{"paths":[path.as_bytes()],"choices":[],"filter":0}});
        assert_eq!(
            answer(format!("diagnostic\n{reply}\n").as_bytes()),
            Ok(Some(path.into()))
        );
        assert_eq!(answer(br#""Cancelled""#), Ok(None));
        for value in [
            json!([[45, 45, 97]]),
            json!([[47, 0, 97]]),
            json!([[47, 255]]),
            json!([[47], [47]]),
            json!([]),
        ] {
            assert!(answer(json!({"Chosen":{"paths":value}}).to_string().as_bytes()).is_err());
        }
    }

    #[test]
    fn templates_create_private_documents_without_overwriting_or_following_links() {
        let root = folder("create");
        for id in [
            "torno",
            "pluma",
            "lienzo",
            "anima",
            "trama",
            "forja",
            "codigo",
            "letra",
            "lamina",
            "celdas",
            "papel",
            "org.inkscape.Inkscape",
            "org.kde.krita",
            "dev.zed.Zed",
            "os.nodalix.nxpm.vscode",
            "libreoffice-calc",
            "org.openscad.OpenSCAD",
            "org.texstudio.TeXstudio",
            "io.typora.Typora",
            "org.kde.Kate",
            "org.gnome.TextEditor",
            "org.librecad.librecad",
            "geany",
            "cursor",
        ] {
            let app = program(id, "editor %F");
            let ext = starter(id).unwrap();
            let name = format!("Mi \"proyecto\" {id}");
            let path = root.join(format!("{name}.{ext}"));
            let args = prepare(&app, &Intent::New, path.clone()).unwrap();
            assert_eq!(args, ["editor", path.to_str().unwrap()]);
            assert_eq!(prepare(&app, &Intent::Open, path.clone()).unwrap(), args);
            let bytes = fs::read(&path).unwrap();
            assert!(!bytes.is_empty());
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
            if matches!(ext, "torno" | "trama" | "anima") {
                let data = serde_json::from_slice::<Value>(&bytes).unwrap();
                assert!(data["format"].is_string());
                if ext != "anima" {
                    assert_eq!(data["name"], name);
                }
            }
            fs::write(&path, "keep").unwrap();
            assert!(prepare(&app, &Intent::New, path.clone()).is_err());
            assert_eq!(fs::read(&path).unwrap(), b"keep");
        }
        let app = program("torno", "torno");
        let target = root.join("base.torno");
        assert!(prepare(&app, &Intent::New, root.join("base")).is_ok());
        let link = root.join("symlink.torno");
        symlink(&target, &link).unwrap();
        assert!(prepare(&app, &Intent::New, link.clone()).is_err());
        assert!(prepare(&app, &Intent::Recent(link.clone()), link).is_err());
        assert!(prepare(&app, &Intent::Open, root.join("missing.torno")).is_err());
        assert!(prepare(&app, &Intent::New, root.join("wrong.svg")).is_err());
        assert!(!root.join("wrong.svg").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn git_buttons_recheck_the_directory_and_app() {
        let root = folder("workspaces");
        let project = root.join("Proyecto uno");
        fs::create_dir_all(project.join(".git")).unwrap();
        let app = program("codigo", "codigo %F");
        let open =
            |app: &Program, dir: &Path| prepare(app, &Intent::Workspace(dir.into()), dir.into());
        assert!(open(&app, &project).is_err());
        fs::write(project.join(".git/HEAD"), "ref: refs/heads/main").unwrap();
        assert_eq!(open(&app, &project).unwrap()[1], project.to_str().unwrap());
        assert!(open(&program("torno", "torno"), &project).is_err());
        let link = root.join("link");
        symlink(&project, &link).unwrap();
        assert!(open(&app, &link).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn folders_are_only_available_to_folder_aware_launchers() {
        let dir = folder("folders");
        let vortia = program("vortia", "vortia-app %F");
        assert!(prepare(&vortia, &Intent::Folder, dir.clone()).is_err());
        fs::create_dir(dir.join("system")).unwrap();
        fs::write(dir.join("system/controlDict"), "").unwrap();
        for app in [
            vortia,
            program("codigo", "codigo"),
            program("code", "code %F"),
        ] {
            assert_eq!(
                prepare(&app, &Intent::Folder, dir.clone()).unwrap()[1],
                dir.to_str().unwrap()
            );
        }
        assert!(prepare(&program("torno", "torno"), &Intent::Folder, dir.clone()).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn third_party_adapters_are_specific_to_the_installed_app() {
        for (id, ext) in [
            ("org.blender.Blender", "blend"),
            ("org.freecad.FreeCAD", "fcstd"),
            ("com.visualstudio.code", "rs"),
            ("org.kde.kdenlive", "kdenlive"),
            ("org.gimp.GIMP", "xcf"),
            ("org.audacityteam.Audacity", "aup3"),
            ("libreoffice-impress", "pptx"),
        ] {
            let Role::Files(_, types) = nodalia::role(id) else {
                panic!("{id}")
            };
            assert!(types.contains(&ext));
        }
        assert_eq!(nodalia::role("org.videolan.VLC"), Role::Player("VLC"));
        assert_eq!(nodalia::role("com.spotify.Client"), Role::Player("Spotify"));
        assert_eq!(nodalia::role("not.blender"), Role::Generic);
        assert!(starter("blender").is_none());
    }
}
