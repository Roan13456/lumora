//! Physical key positions. Linux evdev codes and PC set-1 scancodes are the same
//! for the main block, so one table serves both systems.

/// Center of a key in the keyboard's 0..1 space, or None if unknown.
pub fn position(code: u16) -> Option<(f32, f32)> {
    // (first code, count, row, first column in key units)
    const RUNS: [(u16, u16, f32, f32); 8] = [
        (59, 10, 0.0, 2.0),  // F1-F10
        (87, 2, 0.0, 12.0),  // F11, F12
        (2, 13, 1.0, 1.0),   // 1 .. = Backspace
        (15, 13, 2.0, 0.3),  // Tab Q .. ]
        (30, 12, 3.0, 1.8),  // A .. ' `
        (44, 10, 4.0, 2.3),  // Z .. /
        (103, 1, 4.0, 15.5), // Up
        (71, 3, 2.0, 17.0),  // keypad 7 8 9
    ];
    const SINGLE: [(u16, f32, f32); 23] = [
        (1, 0.0, 0.0),
        (41, 1.0, 0.0),
        (43, 2.0, 13.5),
        (28, 3.0, 13.2),
        (58, 3.0, 0.4),
        (42, 4.0, 0.6),
        (54, 4.0, 13.0),
        (29, 5.0, 0.2),
        (125, 5.0, 2.2),
        (56, 5.0, 3.4),
        (57, 5.0, 6.5),
        (100, 5.0, 10.0),
        (97, 5.0, 13.0),
        (105, 5.0, 14.5),
        (108, 5.0, 15.5),
        (106, 5.0, 16.5),
        (75, 3.0, 17.0),
        (76, 3.0, 18.0),
        (77, 3.0, 19.0),
        (79, 4.0, 17.0),
        (80, 4.0, 18.0),
        (81, 4.0, 19.0),
        (96, 4.5, 20.0),
    ];
    let (row, col) = SINGLE.iter().find(|k| k.0 == code).map(|k| (k.1, k.2)).or_else(|| {
        RUNS.iter().find(|r| (r.0..r.0 + r.1).contains(&code)).map(|r| (r.2, r.3 + (code - r.0) as f32))
    })?;
    Some(((col + 0.5) / 21.0, (row + 0.5) / 6.0))
}

#[cfg(test)]
mod tests {
    use super::position;
    #[test]
    fn layout_is_plausible() {
        let (qx, qy) = position(16).unwrap();
        let (px, py) = position(25).unwrap();
        let (zx, zy) = position(44).unwrap();
        assert!(qx < px && qy == py && zy > qy && zx < px);
        assert!((0..256).filter_map(position).all(|(x, y)| (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)));
    }
}
