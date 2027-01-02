/// Estimate a hero's maximum HP from class and armour upgrade rank (`0..=4`),
/// clamping at least to `current_hp.ceil()` when buffs or quirks raise current HP.
pub fn estimate_max_hp(
    class_id: &str,
    armour_rank: usize,
    current_hp: Option<f32>,
) -> Option<f32> {
    let table: Option<[f32; 5]> = match class_id {
        "abomination" => Some([26.0, 31.0, 36.0, 41.0, 46.0]),
        "antiquarian" => Some([17.0, 20.0, 23.0, 26.0, 29.0]),
        "arbalest" | "musketeer" => Some([27.0, 32.0, 37.0, 42.0, 47.0]),
        "bounty_hunter" => Some([25.0, 30.0, 35.0, 40.0, 45.0]),
        "crusader" => Some([33.0, 40.0, 47.0, 54.0, 61.0]),
        "flagellant" => Some([22.0, 26.0, 30.0, 34.0, 38.0]),
        "grave_robber" => Some([20.0, 24.0, 28.0, 32.0, 36.0]),
        "hellion" => Some([26.0, 31.0, 36.0, 41.0, 46.0]),
        "highwayman" => Some([23.0, 28.0, 33.0, 38.0, 43.0]),
        "houndmaster" => Some([21.0, 25.0, 29.0, 33.0, 37.0]),
        "jester" => Some([19.0, 23.0, 27.0, 31.0, 35.0]),
        "leper" => Some([35.0, 42.0, 49.0, 56.0, 63.0]),
        "man_at_arms" => Some([31.0, 37.0, 43.0, 49.0, 55.0]),
        "occultist" => Some([19.0, 23.0, 27.0, 31.0, 35.0]),
        "plague_doctor" => Some([22.0, 26.0, 30.0, 34.0, 38.0]),
        "shieldbreaker" => Some([20.0, 24.0, 28.0, 32.0, 36.0]),
        "vestal" => Some([24.0, 29.0, 34.0, 39.0, 44.0]),
        _ => None,
    };
    let rank = armour_rank.min(4);
    match (table, current_hp) {
        (Some(t), Some(cur)) => Some(t[rank].max(cur.ceil())),
        (Some(t), None) => Some(t[rank]),
        (None, Some(cur)) => Some(cur.ceil().max(30.0)),
        (None, None) => None,
    }
}
