use super::*;
use std::collections::HashSet;

pub(super) type Stock = HashMap<String, i32>;

impl LootUnits {
    fn neg(self) -> Self {
        Self {
            heirloom: -self.heirloom,
            wealth: -self.wealth,
        }
    }
}

// Derived ordering also ranks marginal gains on residual edges. Coverage
// counts safe stops for FastestQuest or required loot units for BountyRaid.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct RewardScore {
    coverage: i64,
    loot: LootUnits,
    secret_key: i64,
    tie_break: i64,
}

impl CurioOutcome {
    fn score(self) -> RewardScore {
        RewardScore {
            loot: self.loot,
            secret_key: i64::from(self.is_secret_key),
            ..RewardScore::ZERO
        }
    }
}

impl RewardScore {
    const ZERO: Self = Self {
        coverage: 0,
        loot: LootUnits::ZERO,
        secret_key: 0,
        tie_break: 0,
    };

    fn has_positive_gain(self) -> bool {
        Self {
            tie_break: 0,
            ..self
        } > Self::ZERO
    }

    fn add(self, rhs: Self) -> Self {
        Self {
            coverage: self.coverage + rhs.coverage,
            loot: self.loot.add(rhs.loot),
            secret_key: self.secret_key + rhs.secret_key,
            tie_break: self.tie_break + rhs.tie_break,
        }
    }

    fn neg(self) -> Self {
        Self {
            coverage: -self.coverage,
            loot: self.loot.neg(),
            secret_key: -self.secret_key,
            tie_break: -self.tie_break,
        }
    }
}

struct Item {
    node: usize,
    prof: CurioYieldProfile,
    coverage_weight: i64,
}

#[derive(Clone)]
struct ResidualEdge {
    to: usize,
    rev: usize,
    rem_cap: i32,
    weight: RewardScore,
    supply_id: Option<&'static str>,
}

/// Maximum-gain matching over the item-to-supply network. Compare each
/// interaction against the bare outcome, including any loot it would forfeit.
fn match_supplies(items: &[Item], available_supplies: &Stock) -> Vec<Option<&'static str>> {
    let k = items.len();
    if k == 0 {
        return Vec::new();
    }

    let mut supply_ids: Vec<&'static str> = Vec::new();
    let mut supply_idx_of: HashMap<&'static str, usize> = HashMap::new();
    for item in items {
        for (sup_id, _) in [item.prof.rec, item.prof.alt].into_iter().flatten() {
            if !supply_idx_of.contains_key(sup_id) {
                let idx = supply_ids.len();
                supply_ids.push(sup_id);
                supply_idx_of.insert(sup_id, idx);
            }
        }
    }
    if supply_ids.is_empty() {
        return vec![None; k];
    }

    let s_cnt = supply_ids.len();
    let src = 0usize;
    let item_base = 1usize;
    let sup_base = 1 + k;
    let sink = 1 + k + s_cnt;
    let num_v = sink + 1;

    let mut adj: Vec<Vec<ResidualEdge>> = vec![Vec::new(); num_v];
    let add_edge = |adj: &mut [Vec<ResidualEdge>],
                    u: usize,
                    v: usize,
                    cap: i32,
                    weight: RewardScore,
                    supply_id: Option<&'static str>| {
        let u_rev = adj[v].len();
        let v_rev = adj[u].len();
        adj[u].push(ResidualEdge {
            to: v,
            rev: u_rev,
            rem_cap: cap,
            weight,
            supply_id,
        });
        adj[v].push(ResidualEdge {
            to: u,
            rev: v_rev,
            rem_cap: 0,
            weight: weight.neg(),
            supply_id: None,
        });
    };

    for (i, item) in items.iter().enumerate() {
        add_edge(&mut adj, src, item_base + i, 1, RewardScore::ZERO, None);

        let base = item.prof.bare;
        let mut added_sup: Option<&'static str> = None;
        for (is_rec, opt) in [(true, item.prof.rec), (false, item.prof.alt)] {
            let Some((sup_id, out)) = opt else {
                continue;
            };
            if added_sup == Some(sup_id) {
                continue;
            }
            added_sup = Some(sup_id);

            // An upgrade to a safe bare interaction adds loot but no new stop.
            let extra_stop = i64::from(out.is_actionable()) - i64::from(base.is_actionable());
            let delta = RewardScore {
                coverage: item.coverage_weight * extra_stop,
                tie_break: ((k - i) * 2 + usize::from(is_rec)) as i64,
                ..out.score().add(base.score().neg())
            };
            if delta.has_positive_gain() {
                let s_idx = supply_idx_of[sup_id];
                add_edge(
                    &mut adj,
                    item_base + i,
                    sup_base + s_idx,
                    1,
                    delta,
                    Some(sup_id),
                );
            }
        }
    }

    for (s_idx, &sup_id) in supply_ids.iter().enumerate() {
        let stock = available_supplies.get(sup_id).copied().unwrap_or(0).max(0);
        if stock > 0 {
            add_edge(
                &mut adj,
                sup_base + s_idx,
                sink,
                stock,
                RewardScore::ZERO,
                None,
            );
        }
    }

    // Successive maximum-gain augmenting paths via Bellman-Ford DP
    for _ in 0..k {
        let mut best: Vec<Option<RewardScore>> = vec![None; num_v];
        let mut prev: Vec<Option<(usize, usize)>> = vec![None; num_v];
        best[src] = Some(RewardScore::ZERO);

        for _round in 0..num_v.saturating_sub(1) {
            let mut changed = false;
            for u in 0..num_v {
                let Some(cur_score) = best[u] else {
                    continue;
                };
                for (ei, edge) in adj[u].iter().enumerate() {
                    if edge.rem_cap <= 0 {
                        continue;
                    }
                    let cand = cur_score.add(edge.weight);
                    if best[edge.to].is_none_or(|b| cand > b) {
                        best[edge.to] = Some(cand);
                        prev[edge.to] = Some((u, ei));
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }

        let Some(sink_gain) = best[sink] else {
            break;
        };
        if sink_gain <= RewardScore::ZERO {
            break;
        }

        let mut cur = sink;
        while let Some((u, ei)) = prev[cur] {
            let rev = adj[u][ei].rev;
            adj[u][ei].rem_cap -= 1;
            adj[cur][rev].rem_cap += 1;
            cur = u;
        }
    }

    let mut assigned = vec![None; k];
    for i in 0..k {
        for edge in &adj[item_base + i] {
            if let Some(sup_id) = edge.supply_id
                && edge.rem_cap == 0
            {
                assigned[i] = Some(sup_id);
                break;
            }
        }
    }
    assigned
}

fn supply_display_order(id: &str) -> usize {
    match id {
        "skeleton_key" => 0,
        "shovel" => 1,
        "holy_water" => 2,
        "medicinal_herbs" => 3,
        "antivenom" => 4,
        "bandage" => 5,
        "torch" => 6,
        "the_blood" => 7,
        "dog_treats" => 8,
        "laudanum" => 9,
        "the_cure" => 10,
        "aegis_scale" | "snake_scale" => 11,
        "firewood" => 12,
        "food" => 13,
        _ => 99,
    }
}

/// Merge consumers of scarce supplies into disjoint groups. A target
/// using a key or shovel can couple otherwise independent choices.
fn competition_groups(ctx: &PlannerContext, targets: &[usize], stock: &Stock) -> Vec<u128> {
    let mut consumers = HashMap::new();
    let mut independent = 0u128;
    for (bit, &node) in targets.iter().enumerate() {
        independent |= 1u128 << bit;
        let p = ctx.nodes[node].profile;
        for (id, _) in [p.rec, p.alt].into_iter().flatten() {
            *consumers.entry(id).or_insert(0u128) |= 1 << bit;
        }
    }
    let mut groups = Vec::new();
    for (id, mut mask) in consumers {
        let count = stock.get(id).copied().unwrap_or(0);
        if count <= 0 || count >= mask.count_ones() as i32 {
            continue;
        }
        independent &= !mask;
        groups.retain(|&other| {
            if mask & other == 0 {
                true
            } else {
                mask |= other;
                false
            }
        });
        groups.push(mask);
    }
    while independent != 0 {
        groups.push(independent.isolate_lowest_one());
        independent &= independent - 1;
    }
    groups
}

fn group_weight(ctx: &PlannerContext, targets: &[usize], stock: &Stock, mask: u128) -> i64 {
    let items: Vec<_> = targets
        .iter()
        .enumerate()
        .filter(|(i, _)| mask & (1u128 << i) != 0)
        .map(|(_, &node)| Item {
            node,
            prof: ctx.nodes[node].profile,
            coverage_weight: 0,
        })
        .collect();
    items
        .iter()
        .zip(match_supplies(&items, stock))
        .map(|(item, s)| item.prof.outcome_for(s).routing_weight())
        .sum()
}

/// Both solvers price the same set of stops against the remaining inventory.
/// Cache only the local masks actually queried. Large maps never allocate a
/// table of size 2^n, and changing one branch does not reprice unrelated loot.
pub(super) fn routing_value<'a>(
    ctx: &'a PlannerContext,
    targets: &'a [usize],
    stock: &'a Stock,
) -> impl FnMut(u128) -> i64 + 'a {
    let groups = competition_groups(ctx, targets, stock);
    let mut cache = HashMap::new();
    move |covered| {
        groups
            .iter()
            .map(|&group| {
                let local = group & covered;
                if local == 0 {
                    return 0;
                }
                *cache
                    .entry(local)
                    .or_insert_with(|| group_weight(ctx, targets, stock, local))
            })
            .sum()
    }
}

pub(super) fn subset_routing_weights(
    ctx: &PlannerContext,
    targets: &[usize],
    stock: &Stock,
) -> Vec<i64> {
    (0..1u128 << targets.len())
        .map(routing_value(ctx, targets, stock))
        .collect()
}

#[derive(Default)]
pub(super) struct Allocation {
    pub chosen: HashMap<usize, (CurioOutcome, Option<&'static str>)>,
    pub expected_units: LootUnits,
    pub total_routing_weight: i64,
    pub demand: HashMap<String, usize>,
    pub deficits: Vec<usize>,
}

impl Allocation {
    pub fn usages(&self, snap: &ExpeditionSnapshot, loc: &GameLocalization) -> Vec<SupplyUsage> {
        let mut usages: Vec<_> = self
            .demand
            .iter()
            .map(|(id, &needed)| SupplyUsage {
                id: id.clone(),
                needed,
                name_zh: loc.supply_name(id),
                in_stock: snap.supply_count(id),
            })
            .collect();
        usages.sort_by(|a, b| {
            (supply_display_order(&a.id), &a.id).cmp(&(supply_display_order(&b.id), &b.id))
        });
        usages
    }
}

pub(super) fn reserve(
    ctx: &PlannerContext,
    nodes: &[usize],
    quests: &QuestMap,
    obstacles: usize,
) -> (Stock, HashMap<String, usize>) {
    let mut stock: Stock = ctx
        .snap
        .supplies
        .iter()
        .map(|(k, v)| (k.clone(), v.amount.max(0)))
        .collect();
    let mut demand = HashMap::new();
    let mut take = |id: &str, amount: usize| {
        *demand.entry(id.to_owned()).or_default() += amount;
        if let Some(left) = stock.get_mut(id) {
            *left = (*left - amount as i32).max(0);
        }
    };
    for node in nodes {
        if let Some(id) = quests
            .get(node)
            .filter(|q| q.kind == WaypointKind::Quest)
            .and_then(|q| q.recommended_supply.as_deref())
        {
            take(id, 1);
        }
    }
    if obstacles > 0 {
        take("shovel", obstacles);
    }
    (stock, demand)
}

pub(super) fn allocate_path_interactions(
    ctx: &PlannerContext,
    mode: PlanMode,
    path: &[usize],
    quests: &QuestMap,
    quotas: &[BranchQuota],
) -> Allocation {
    let mut seen = HashSet::new();
    let unique: Vec<_> = path.iter().copied().filter(|&n| seen.insert(n)).collect();
    let obstacles = path
        .iter()
        .skip(1)
        .copied()
        .filter(|&n| ctx.is_obstacle(n))
        .collect::<HashSet<_>>()
        .len();
    let (stock, demand) = reserve(ctx, &unique, quests, obstacles);
    let mut items: Vec<_> = unique
        .iter()
        .copied()
        .filter(|&n| ctx.nodes[n].profile.has_any_action())
        .map(|node| Item {
            node,
            prof: ctx.nodes[node].profile,
            coverage_weight: i64::from(mode == PlanMode::FastestQuest),
        })
        .collect();

    // Retry only deficient branches. Protect just enough of the already
    // funded stops in each quota so surplus cannot monopolize scarce stock.
    let mut best = None;
    for _ in 0..=quotas.len() {
        let mut alloc = Allocation {
            demand: demand.clone(),
            ..Default::default()
        };
        for (item, supply) in items.iter().zip(match_supplies(&items, &stock)) {
            let outcome = item.prof.outcome_for(supply);
            if !outcome.is_actionable() {
                continue;
            }
            if let Some(id) = supply {
                *alloc.demand.entry(id.into()).or_default() += 1;
            }
            alloc.chosen.insert(item.node, (outcome, supply));
            alloc.expected_units = alloc.expected_units.add(outcome.loot);
            alloc.total_routing_weight += outcome.routing_weight();
        }
        let mut bonus = HashMap::new();
        for quota in quotas {
            let mut missing = quota.required;
            for &node in &quota.nodes {
                if missing > 0 && alloc.chosen.contains_key(&node) {
                    missing = missing.saturating_sub(ctx.bounty_loot_units(node));
                    *bonus.entry(node).or_insert(0) += 1;
                }
            }
            alloc.deficits.push(missing);
            if missing > 0 {
                for &node in &quota.nodes {
                    if !alloc.chosen.contains_key(&node) {
                        *bonus.entry(node).or_insert(0) += 1;
                    }
                }
            }
        }
        let loss = alloc.deficits.iter().sum::<usize>();
        if loss == 0 {
            return alloc;
        }
        if best.as_ref().is_some_and(|(prev, _)| *prev <= loss) {
            break;
        }
        best = Some((loss, alloc));
        for item in &mut items {
            item.coverage_weight += bonus.get(&item.node).copied().unwrap_or(0)
                * ctx.bounty_loot_units(item.node) as i64;
        }
    }
    best.unwrap().1
}

pub(super) fn allocate_and_trim_path(
    ctx: &PlannerContext,
    mode: PlanMode,
    mut path: Vec<usize>,
    quests: &QuestMap,
    quotas: &[BranchQuota],
) -> (Vec<usize>, Allocation) {
    loop {
        let alloc = allocate_path_interactions(ctx, mode, &path, quests, quotas);
        let mut stops: HashSet<_> = quests.keys().chain(alloc.chosen.keys()).copied().collect();
        let mut kept = Vec::new();
        let mut segment = HashMap::new();
        let mut last_stop = 0;
        for &node in &path {
            if let Some(&pos) = segment.get(&node) {
                for removed in kept.drain(pos + 1..) {
                    segment.remove(&removed);
                }
            } else {
                kept.push(node);
            }
            if stops.remove(&node) {
                last_stop = kept.len() - 1;
                segment.clear();
            }
            segment.insert(node, kept.len() - 1);
        }
        // Reprice the remaining tail after erasing a loop. A shovel freed
        // there can make a previously empty stop on the tail worthwhile.
        if kept.len() == path.len() && !kept.last().is_some_and(|n| quests.contains_key(n)) {
            let tail = last_stop + 1;
            let end = kept
                .iter()
                .enumerate()
                .skip(tail)
                .rfind(|&(_, &n)| ctx.is_obstacle(n))
                .map_or(tail, |(i, _)| i);
            kept.truncate(end);
        }
        if kept.len() == path.len() {
            return (path, alloc);
        }
        path = kept;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::demo::build_demo_expedition;

    fn outcome(h: i64, w: i64) -> CurioOutcome {
        CurioOutcome::items(LootUnits {
            heirloom: h * LootUnits::SCALE,
            wealth: w * LootUnits::SCALE,
        })
    }
    fn locked(id: &'static str, h: i64, w: i64) -> CurioYieldProfile {
        CurioYieldProfile {
            rec: Some((id, outcome(h, w))),
            ..CurioYieldProfile::EMPTY
        }
    }

    #[test]
    fn residual_reassignment_and_independent_components_use_remaining_stock() {
        let snap = build_demo_expedition();
        let mut ctx = PlannerContext::new(&snap);
        ctx.nodes[0].profile = locked("skeleton_key", 5, 0);
        ctx.nodes[0].profile.alt = Some(("shovel", outcome(4, 0)));
        ctx.nodes[1].profile = locked("skeleton_key", 3, 0);
        ctx.nodes[2].profile = locked("shovel", 0, 100);
        ctx.nodes[3].profile = locked("torch", 0, 2);
        ctx.nodes[4].profile = locked("torch", 0, 1);
        let stock = Stock::from([
            ("skeleton_key".into(), 1),
            ("shovel".into(), 1),
            ("torch".into(), 1),
        ]);
        let v = subset_routing_weights(&ctx, &[0, 1, 2, 3, 4], &stock);
        assert_eq!(v[1], 5000);
        assert_eq!(v[3], 7000);
        // Heirloom priority overrides the higher linear routing weight.
        assert_eq!(v[7], 7000);
        assert_eq!(v[31], 7200);
        assert_eq!(v[16], 100);
        assert_eq!(
            subset_routing_weights(&ctx, &[0, 1], &Stock::new()),
            [0, 0, 0, 0]
        );
    }

    #[test]
    fn secret_key_only_breaks_equal_loot_ties() {
        let mut snap = build_demo_expedition();
        snap.supplies.get_mut("skeleton_key").unwrap().amount = 1;
        let mut ctx = PlannerContext::new(&snap);
        let secret = ctx.graph.node_at("sec0", 0).unwrap();
        ctx.nodes[0].profile = locked("skeleton_key", 0, 1);
        let choose = |path: &[usize]| {
            allocate_path_interactions(&ctx, PlanMode::SafeMaxProfit, path, &QuestMap::new(), &[])
        };
        assert_eq!(choose(&[secret]).chosen[&secret].1, Some("skeleton_key"));
        let a = choose(&[secret, 0]);
        assert_eq!(a.chosen[&secret].1, None);
        assert_eq!(a.chosen[&0].1, Some("skeleton_key"));
    }

    #[test]
    fn quest_and_obstacle_reservations_precede_loot_and_trimming_frees_a_shovel() {
        let snap = build_demo_expedition();
        let mut ctx = PlannerContext::new(&snap);
        ctx.nodes[1].profile = locked("shovel", 1, 0);
        ctx.nodes[2].profile = CurioYieldProfile::EMPTY;
        ctx.nodes[3].content = TileContent::Obstacle;
        let quests = QuestMap::from([(
            0,
            TargetSpec {
                kind: WaypointKind::Quest,
                title: String::new(),
                detail: String::new(),
                recommended_supply: Some("shovel".into()),
            },
        )]);
        let path = vec![2, 3, 2, 1, 0];
        let mode = PlanMode::SafeMaxProfit;
        let a = allocate_path_interactions(&ctx, mode, &path, &quests, &[]);
        assert!(a.chosen.is_empty());
        assert_eq!(a.demand["shovel"], 2);
        let (trimmed, alloc) = allocate_and_trim_path(&ctx, mode, path, &quests, &[]);
        assert_eq!(trimmed, [2, 1, 0]);
        assert_eq!(alloc.chosen[&1].1, Some("shovel"));
        assert_eq!(alloc.demand["shovel"], 2);
        let a = allocate_path_interactions(&ctx, mode, &[3, 2, 3, 2, 3], &quests, &[]);
        assert_eq!(a.demand["shovel"], 1);
    }

    #[test]
    fn deficient_branch_gets_a_key_instead_of_a_sibling_surplus() {
        let snap = build_demo_expedition();
        let mut ctx = PlannerContext::new(&snap);
        let rooms = ["rm_a", "rm_b", "rm_c"].map(|id| ctx.graph.node_at(id, 0).unwrap());
        let [a, b, c] = rooms;
        for (i, &n) in rooms.iter().enumerate() {
            ctx.nodes[n].profile = locked("skeleton_key", 3 - i as i64, 0);
        }
        let quotas = [
            BranchQuota {
                nodes: vec![a, b],
                required: 2,
            },
            BranchQuota {
                nodes: vec![c],
                required: 2,
            },
        ];
        let alloc = allocate_path_interactions(
            &ctx,
            PlanMode::BountyRaid,
            &rooms,
            &QuestMap::new(),
            &quotas,
        );
        assert_eq!(alloc.deficits, [0, 0]);
        assert!(alloc.chosen.contains_key(&a) && alloc.chosen.contains_key(&c));
        assert_eq!(alloc.demand["skeleton_key"], 2);
    }
    #[test]
    fn reprice_tail_after_erasing_a_shovel_loop() {
        let mut snap = build_demo_expedition();
        snap.supplies.get_mut("shovel").unwrap().amount = 1;
        let mut ctx = PlannerContext::new(&snap);
        ctx.nodes[2].profile = CurioYieldProfile::EMPTY;
        ctx.nodes[3].content = TileContent::Obstacle;
        ctx.nodes[1].profile = locked("shovel", 1, 0);
        for path in [vec![2, 3, 2, 1], vec![2, 1, 0]] {
            ctx.nodes[0].content = TileContent::Obstacle;
            let (kept, alloc) =
                allocate_and_trim_path(&ctx, PlanMode::SafeMaxProfit, path, &QuestMap::new(), &[]);
            assert_eq!(kept, [2, 1]);
            assert_eq!(alloc.chosen[&1].1, Some("shovel"));
        }
    }
}
