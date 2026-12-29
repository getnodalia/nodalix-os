// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared with the session compositor. Keep this module independent of the UI and Smithay.
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
};

pub fn path() -> Option<PathBuf> {
    let absolute = |key| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let root =
        absolute("XDG_CONFIG_HOME").or_else(|| absolute("HOME").map(|p| p.join(".config")))?;
    Some(root.join("nodalix/screens.conf"))
}

/// A missing profile is normal. Bound the read even if the file grows.
pub fn read(path: &Path) -> io::Result<Option<String>> {
    let meta = match path.metadata() {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !meta.is_file() || meta.len() > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut input = String::new();
    std::fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_string(&mut input)?;
    if input.len() as u64 > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Some(input))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub vertical: bool,
    pub align: Align,
    pub ports: Vec<(String, Option<f64>)>,
}

pub const LIMIT: u64 = 16 * 1024;

impl Profile {
    /// Reject the whole file on error so a typo cannot reorder just one port.
    pub fn parse(input: &str) -> Option<Self> {
        if input.len() as u64 > LIMIT {
            return None;
        }
        let mut lines = input
            .lines()
            .map(|line| line.split('#').next().unwrap_or_default().trim())
            .filter(|line| !line.is_empty());
        let mut header = lines.next()?.split_whitespace();
        let vertical = match header.next()? {
            "row" => false,
            "column" => true,
            _ => return None,
        };
        let align = match header.next()? {
            "start" => Align::Start,
            "center" => Align::Center,
            "end" => Align::End,
            _ => return None,
        };
        if header.next().is_some() {
            return None;
        }
        let mut ports: Vec<(String, Option<f64>)> = Vec::new();
        for line in lines {
            let mut fields = line.split_whitespace();
            let name = fields.next()?;
            if name.len() > 64
                || !name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                || ports.len() >= 64
                || ports.iter().any(|(port, _)| port == name)
            {
                return None;
            }
            let scale = match fields.next() {
                None | Some("auto") => None,
                Some(value) => Some(valid_scale(value)?),
            };
            if fields.next().is_some() {
                return None;
            }
            ports.push((name.to_owned(), scale));
        }
        Some(Self {
            vertical,
            align,
            ports,
        })
    }

    pub fn rank(&self, name: &str) -> usize {
        self.ports
            .iter()
            .position(|(port, _)| port == name)
            .unwrap_or(self.ports.len())
    }
    pub fn scale(&self, name: &str) -> Option<f64> {
        self.ports
            .get(self.rank(name))
            .and_then(|(_, scale)| *scale)
    }

    /// Work in the compositor's already rounded logical sizes. Adjacent
    /// screens share an edge even with different fractional scales.
    pub fn offsets(&self, sizes: &[(i32, i32)]) -> Vec<(i32, i32)> {
        let dimensions = |&size: &(i32, i32)| {
            if self.vertical {
                return (size.1, size.0);
            }
            size
        };
        let span = sizes.iter().map(|s| dimensions(s).1).max().unwrap_or(0);
        let mut offset = 0;
        sizes
            .iter()
            .map(|s| {
                let (length, cross) = dimensions(s);
                let spare = span - cross;
                let gap = match self.align {
                    Align::Start => 0,
                    Align::Center => spare / 2,
                    Align::End => spare,
                };
                let at = if self.vertical {
                    (gap, offset)
                } else {
                    (offset, gap)
                };
                offset += length;
                at
            })
            .collect()
    }
}

pub fn valid_scale(value: &str) -> Option<f64> {
    value
        .parse::<f64>()
        .ok()
        .filter(|scale| (0.5..=4.0).contains(scale))
}
