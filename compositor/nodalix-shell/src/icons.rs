// SPDX-License-Identifier: GPL-3.0-or-later
//! Application icons: found in the icon theme and drawn at the size they are shown.

use std::path::{Path, PathBuf};

use resvg::{tiny_skia, usvg};

/// The folders of a theme that hold application icons, the sharpest first.
const FOLDERS: [&str; 10] = [
    "scalable/apps",
    "apps/scalable",
    "512x512/apps",
    "256x256/apps",
    "128x128/apps",
    "96x96/apps",
    "apps/96",
    "64x64/apps",
    "apps/64",
    "48x48/apps",
];

/// Nodalix Cristal is the base theme. Nodalix Plano is an explicit overlay.
const GLASS: &str = "Nodalix-Icons";

/// A theme, what it says it inherits from, and `hicolor`, in the order they are searched.
pub fn themes(chosen: Option<String>, data_dirs: &[PathBuf]) -> Vec<String> {
    let chosen = chosen.filter(|id| !id.trim().is_empty()).or_else(|| {
        data_dirs
            .iter()
            .any(|dir| dir.join("icons").join(GLASS).join("index.theme").is_file())
            .then(|| GLASS.to_owned())
    });
    let mut all: Vec<String> = chosen.into_iter().collect();
    let mut index = 0;
    while let Some(theme) = all.get(index).cloned() {
        index += 1;
        let inherited = data_dirs.iter().find_map(|dir| {
            let text =
                std::fs::read_to_string(dir.join("icons").join(&theme).join("index.theme")).ok()?;
            text.lines()
                .find_map(|line| line.strip_prefix("Inherits="))
                .map(str::to_owned)
        });
        let fallback = if theme.starts_with("Nodalix-Icons-") {
            GLASS
        } else {
            ""
        };
        for parent in inherited.as_deref().unwrap_or(fallback).split(',') {
            let parent = parent.trim();
            if !parent.is_empty() && parent != "hicolor" && !all.iter().any(|known| known == parent)
            {
                all.push(parent.to_owned());
            }
        }
    }
    if !all.iter().any(|theme| theme == "hicolor") {
        all.push("hicolor".to_owned());
    }
    all
}

/// The file of an icon: a path as it is, a name looked up in `themes` and then in `pixmaps`.
pub fn find(name: &str, data_dirs: &[PathBuf], themes: &[String]) -> Option<PathBuf> {
    find_in(name, data_dirs, themes, &FOLDERS)
}

/// Also search the theme's non-application contexts for shell controls.
pub fn system(name: &str, data_dirs: &[PathBuf], themes: &[String]) -> Option<PathBuf> {
    let folders = [
        "scalable/apps",
        "apps/scalable",
        "scalable/places",
        "scalable/status",
        "scalable/actions",
        "places/scalable",
        "status/scalable",
        "actions/scalable",
    ];
    find_in(name, data_dirs, themes, &folders)
}

fn find_in(
    name: &str,
    data_dirs: &[PathBuf],
    themes: &[String],
    folders: &[&str],
) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.is_absolute() {
        return direct.is_file().then(|| direct.to_owned());
    }
    let files = [format!("{name}.svg"), format!("{name}.png")];
    let in_folder = |folder: PathBuf| {
        files
            .iter()
            .map(|file| folder.join(file))
            .find(|path| path.is_file())
    };
    themes
        .iter()
        .find_map(|theme| {
            data_dirs.iter().find_map(|dir| {
                let theme = dir.join("icons").join(theme);
                folders
                    .iter()
                    .find_map(|folder| in_folder(theme.join(folder)))
            })
        })
        .or_else(|| {
            data_dirs
                .iter()
                .find_map(|dir| in_folder(dir.join("pixmaps")))
        })
}

/// The icon drawn into a square of `side` pixels, with its colours multiplied by its alpha.
pub fn render(path: &Path, side: u32) -> Option<Vec<u8>> {
    render_with(path, side, crate::theme::icon_style())
}

/// Render with an explicit appearance, including previews for another style.
pub fn render_with(path: &Path, side: u32, style: nodalix_accent::icons::Style) -> Option<Vec<u8>> {
    let mut data = std::fs::read(path).ok()?;
    nodalix_accent::icons::apply(path, &mut data, style);
    let mut square = tiny_skia::Pixmap::new(side, side)?;
    let fit = |width: f32, height: f32| {
        let scale = side as f32 / width.max(height);
        tiny_skia::Transform::from_row(
            scale,
            0.0,
            0.0,
            scale,
            (side as f32 - width * scale) / 2.0,
            (side as f32 - height * scale) / 2.0,
        )
    };
    if path.extension().is_some_and(|e| e == "png") {
        let picture = tiny_skia::Pixmap::decode_png(&data).ok()?;
        let paint = tiny_skia::PixmapPaint {
            quality: tiny_skia::FilterQuality::Bicubic,
            ..tiny_skia::PixmapPaint::default()
        };
        let place = fit(picture.width() as f32, picture.height() as f32);
        square.draw_pixmap(0, 0, picture.as_ref(), &paint, place, None);
    } else {
        let tree = usvg::Tree::from_data(
            &data,
            &usvg::Options::default(),
            &usvg::Resolvers::default(),
        )
        .ok()?;
        let place = fit(tree.size().width(), tree.size().height());
        resvg::render(&tree, place, &mut square.as_mut());
    }
    // A picture this cannot draw comes out empty: better no icon than a blank space.
    let pixels = square.take();
    pixels
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[3] != 0)
        .then_some(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inherited_themes_are_searched_before_the_common_one() {
        let root = std::env::temp_dir().join(format!("nodalix-themes-{}", std::process::id()));
        for (theme, parents) in [("Dark", "Base,hicolor"), ("Base", "Dark")] {
            let folder = root.join("icons").join(theme);
            std::fs::create_dir_all(&folder).expect("a folder");
            let index = format!("[Icon Theme]\nName={theme}\nInherits={parents}\n");
            std::fs::write(folder.join("index.theme"), index).expect("a file");
        }
        let found = themes(Some("Dark".into()), std::slice::from_ref(&root));
        assert_eq!(found, ["Dark", "Base", "hicolor"]);
        assert_eq!(themes(None, &[]), ["hicolor"]);
        std::fs::remove_dir_all(root).expect("cleaned up");
    }

    #[test]
    fn the_shell_prefers_cristal_until_another_theme_is_selected() {
        let root = std::env::temp_dir().join(format!("nodalix-glass-shell-{}", std::process::id()));
        let dirs = std::slice::from_ref(&root);
        let flat = "Nodalix-Icons-Flat";
        for (style, parents) in [
            (GLASS, "Adwaita,hicolor"),
            (flat, "Nodalix-Icons,Adwaita,hicolor"),
        ] {
            let dir = root.join("icons").join(style);
            std::fs::create_dir_all(dir.join("apps/scalable")).unwrap();
            std::fs::write(
                dir.join("index.theme"),
                format!("[Icon Theme]\nInherits={parents}\n"),
            )
            .unwrap();
            std::fs::write(dir.join("apps/scalable/os.nodalix.Editor.svg"), style).unwrap();
        }
        for (selected, expected) in [
            (None, GLASS),
            (Some(" "), GLASS),
            (Some(flat), flat),
            (Some("Nodalix-Icons-Missing"), GLASS),
        ] {
            let order = themes(selected.map(str::to_owned), dirs);
            let path = find("os.nodalix.Editor", dirs, &order).unwrap();
            assert!(path.starts_with(root.join("icons").join(expected)));
            assert_eq!(order.last().unwrap(), "hicolor");
        }
        assert_eq!(themes(Some("Custom".into()), dirs), ["Custom", "hicolor"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn flat_inherits_both_trash_states_and_can_override_the_grid() {
        let root = std::env::temp_dir().join(format!("nodalix-controls-{}", std::process::id()));
        let dirs = std::slice::from_ref(&root);
        let themes = ["Flat".to_owned(), "Glass".to_owned()];
        for (folder, name) in [
            ("Flat/apps/scalable", "view-app-grid"),
            ("Glass/scalable/places", "user-trash"),
            ("Glass/scalable/status", "user-trash-full"),
        ] {
            let folder = root.join("icons").join(folder);
            std::fs::create_dir_all(&folder).unwrap();
            let file = folder.join(format!("{name}.svg"));
            std::fs::write(&file, "").unwrap();
            assert_eq!(system(name, dirs, &themes), Some(file));
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_installed_theme_can_render_the_three_dock_controls() {
        if let Some(root) = std::env::var_os("NODALIX_TEST_ICON_DATA") {
            let dirs = [PathBuf::from(root)];
            for style in ["Nodalix-Icons", "Nodalix-Icons-Flat"] {
                let themes = themes(Some(style.into()), &dirs);
                for name in ["view-app-grid", "user-trash", "user-trash-full"] {
                    let file = system(name, &dirs, &themes).expect("missing dock control");
                    assert!(
                        render(&file, 64).is_some(),
                        "unreadable dock control: {name}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_themed_icon_wins_over_the_plain_one_and_is_drawn_to_size() {
        let root = std::env::temp_dir().join(format!("nodalix-icons-{}", std::process::id()));
        let themed = root.join("icons/Porcelana/scalable/apps");
        let plain = root.join("icons/hicolor/scalable/apps");
        for dir in [&themed, &plain] {
            std::fs::create_dir_all(dir).expect("a folder");
        }
        let red = r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4"><rect width="8" height="4" fill="#ff0000"/></svg>"##;
        std::fs::write(themed.join("app.svg"), red).expect("a file");
        std::fs::write(plain.join("app.svg"), red).expect("a file");
        let themes = ["Porcelana".to_owned(), "hicolor".to_owned()];
        let found = find("app", std::slice::from_ref(&root), &themes).expect("found");
        assert!(found.starts_with(&themed));
        assert_eq!(find("other", std::slice::from_ref(&root), &themes), None);

        let pixels = render(&found, 16).expect("drawn");
        let pixel = |x: usize, y: usize| &pixels[(y * 16 + x) * 4..(y * 16 + x) * 4 + 4];
        // Twice as wide as tall: centred, with clear bands above and below.
        assert_eq!(pixel(8, 8), [255, 0, 0, 255]);
        assert_eq!(pixel(8, 1), [0, 0, 0, 0]);

        let empty = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/>"#;
        std::fs::write(themed.join("empty.svg"), empty).expect("a file");
        assert_eq!(render(&themed.join("empty.svg"), 16), None);
        std::fs::remove_dir_all(root).expect("cleaned up");
    }
}
