//! Where things fall on the map: the Web Mercator world as a square of side 1, east to the right
//! and south downwards, as the tiles are cut.

/// The latitude at which the square ends.
pub const EDGE: f64 = 85.051_128_78;

pub fn project(latitude: f64, longitude: f64) -> (f64, f64) {
    let latitude = latitude.clamp(-EDGE, EDGE).to_radians();
    let x = (longitude + 180.0) / 360.0;
    let y = (1.0 - (latitude.tan() + 1.0 / latitude.cos()).ln() / std::f64::consts::PI) / 2.0;
    (x, y)
}

/// The latitude and longitude of a point of the square; east and west wrap around.
pub fn unproject(x: f64, y: f64) -> (f64, f64) {
    let longitude = x.rem_euclid(1.0) * 360.0 - 180.0;
    let n = std::f64::consts::PI * (1.0 - 2.0 * y.clamp(0.0, 1.0));
    (n.sinh().atan().to_degrees(), longitude)
}

/// A tile: how deep, then its column and row.
pub type Tile = (u8, u32, u32);

/// The tiles that cover the box from `(left, top)` to `(right, bottom)` at depth `z`, the ones
/// nearest its middle first. Each comes with the column it is drawn at, which is outside the
/// world when the box goes around it.
pub fn covering(z: u8, left: f64, top: f64, right: f64, bottom: f64) -> Vec<(i64, Tile)> {
    let side = 1_i64 << z.min(30);
    let cell = |at: f64| (at * side as f64).floor() as i64;
    let (from, to) = (cell(left), cell(right));
    let (first, last) = (cell(top).max(0), cell(bottom).min(side - 1));
    let middle = (
        (left + right) / 2.0 * side as f64,
        (top + bottom) / 2.0 * side as f64,
    );
    let mut found = Vec::new();
    // A window is a few tiles across: more would mean a wrong box.
    for column in from..=to.min(from.saturating_add(64)) {
        for row in first..=last.min(first.saturating_add(64)) {
            let tile = (z, column.rem_euclid(side) as u32, row as u32);
            found.push((column, tile));
        }
    }
    let far = |(column, tile): &(i64, Tile)| {
        let x = *column as f64 + 0.5 - middle.0;
        let y = f64::from(tile.2) + 0.5 - middle.1;
        x * x + y * y
    };
    found.sort_by(|a, b| far(a).total_cmp(&far(b)));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_goes_there_and_back() {
        for (latitude, longitude) in [(40.4168, -3.7038), (-33.87, 151.21), (0.0, 0.0)] {
            let (x, y) = project(latitude, longitude);
            let (back_latitude, back_longitude) = unproject(x, y);
            assert!((back_latitude - latitude).abs() < 1e-9);
            assert!((back_longitude - longitude).abs() < 1e-9);
        }
        assert_eq!(project(0.0, 0.0), (0.5, 0.5));
        assert!(project(90.0, 0.0).1.abs() < 1e-6);
    }

    #[test]
    fn a_box_is_covered_from_its_middle() {
        let found = covering(2, 0.3, 0.3, 0.7, 0.7);
        assert_eq!(found.len(), 4);
        assert!(found
            .iter()
            .all(|(_, (z, x, y))| *z == 2 && *x < 4 && *y < 4));
        // Past the date line the columns wrap; above the world there is nothing.
        let found = covering(1, -0.2, -0.5, 0.2, 0.2);
        assert_eq!(found.len(), 2);
        assert!(found.contains(&(-1, (1, 1, 0))));
        assert_eq!(covering(0, 0.1, 0.1, 0.9, 0.9), [(0, (0, 0, 0))]);
    }
}
