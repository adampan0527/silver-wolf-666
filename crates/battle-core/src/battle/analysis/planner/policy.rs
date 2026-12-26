//! Practical action priority, baseline rollout policies, and symmetry-aware target pruning.

use std::cmp::Reverse;

use super::{
    MAX_ROLLOUT_STEPS,
    eval::{
        EvalScore, enemy_active_dr_bp, has_major_vulnerability_debuff, primary_boss, team_low_hp,
    },
    is_ultimate, record_victory,
};
use crate::{
    Action, Battle, BattleError, Command, DamageKind,
    battle::{CombatPath, VictorySearch, analysis::offensive_priority},
    fixture::{Effect, Element, Target},
};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum RolloutPolicy {
    GreedyLowHp,
    GreedyBoss,
    HoldUltUnbroken,
    BreakFocus,
}

pub(super) const ALL_POLICIES: [RolloutPolicy; 4] = [
    RolloutPolicy::GreedyLowHp,
    RolloutPolicy::GreedyBoss,
    RolloutPolicy::HoldUltUnbroken,
    RolloutPolicy::BreakFocus,
];

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct EnemySignature {
    tier: u8,
    hp_quartile: u8,
    tough_bucket: u8,
    weak_match: bool,
    debuff_dr_flags: u8,
    mark_tier: u8,
}

pub(super) fn run_baseline_policies(
    start: &Battle<'_>,
    total_hp: u64,
    result: &mut VictorySearch,
) -> Result<RolloutPolicy, BattleError> {
    let mut best_policy = RolloutPolicy::GreedyLowHp;
    let mut best_score = EvalScore::worst();
    for policy in ALL_POLICIES {
        if result.evaluated >= result.budget {
            break;
        }
        let score = rollout_with_policy(start.clone(), &[], policy, total_hp, result, false)?;
        if score.key() < best_score.key() {
            best_score = score;
            best_policy = policy;
        }
    }
    Ok(best_policy)
}

/// Practical action priority layered on top of `offensive_priority` without altering `calculate_dpr`.
pub(super) fn planner_action_priority(battle: &Battle<'_>, command: &Command) -> u8 {
    let base = offensive_priority(battle, command);
    let Some(actor) = ally_index_by_id(battle, &command.actor_id) else {
        return base;
    };
    let Ok(checked) = battle.check_action(actor, command.action) else {
        return base;
    };
    let path = battle.plan.units[actor].combat_type.map(|kind| kind.path);
    let deals_damage = checked.ability.effects.iter().any(Effect::deals_damage);

    if team_low_hp(battle)
        && is_sustain_ally_action(
            checked.ability.target,
            checked.ability.effects,
            deals_damage,
            path,
        )
    {
        return base.min(1);
    }

    if path == Some(CombatPath::Harmony)
        && matches!(checked.ability.target, Target::Ally | Target::OtherAlly)
        && let Some(target) = command
            .target_id
            .as_deref()
            .and_then(|id| ally_index_by_id(battle, id))
    {
        return harmony_target_priority(battle, target, base);
    }

    base
}

fn is_sustain_ally_action(
    target: Target,
    effects: &[Effect],
    deals_damage: bool,
    path: Option<CombatPath>,
) -> bool {
    if deals_damage
        || !matches!(
            target,
            Target::Ally | Target::OtherAlly | Target::AllAllies | Target::SelfOnly
        )
    {
        return false;
    }
    let explicit_sustain = effects
        .iter()
        .any(|effect| matches!(effect, Effect::Heal(_) | Effect::Shield { .. }));
    explicit_sustain
        || matches!(path, Some(CombatPath::Abundance | CombatPath::Preservation))
        || (path == Some(CombatPath::Remembrance) && matches!(target, Target::AllAllies))
}

fn harmony_target_priority(battle: &Battle<'_>, target: usize, base: u8) -> u8 {
    let carries: Vec<usize> = battle
        .allies()
        .filter(|&ally| battle.is_targetable(ally) && is_carry(battle, ally))
        .collect();
    if carries.is_empty() {
        return base;
    }
    if !is_carry(battle, target) {
        return base.saturating_add(2);
    }
    if base >= 4 {
        let best_carry = carries
            .into_iter()
            .max_by_key(|&ally| carry_score(battle, ally));
        if best_carry == Some(target) {
            return 2;
        }
    }
    base
}

fn is_carry(battle: &Battle<'_>, unit: usize) -> bool {
    let path = battle.plan.units[unit].combat_type.map(|kind| kind.path);
    if matches!(
        path,
        Some(CombatPath::Harmony | CombatPath::Abundance | CombatPath::Preservation)
    ) {
        return false;
    }
    if path == Some(CombatPath::Remembrance) {
        let skill_info = battle.plan.units[unit].kit.ability_info(Action::Skill);
        let non_damaging_all_allies = skill_info
            .is_some_and(|(target, deals_dmg)| !deals_dmg && matches!(target, Target::AllAllies));
        let grants_true_damage = battle.mechanics(unit).is_some_and(|rules| {
            battle
                .allies()
                .any(|ally| rules.memosprite_true_damage_bp(battle, unit, ally) > 0)
        });
        if non_damaging_all_allies || grants_true_damage {
            return false;
        }
    }
    true
}

fn carry_score(battle: &Battle<'_>, unit: usize) -> (u32, u32, Reverse<usize>) {
    let stats = &battle.plan.units[unit].stats;
    let crit_value = stats.crit_rate_bp.saturating_add(stats.crit_damage_bp / 2);
    let break_value = stats.break_effect_bp.saturating_mul(2);
    let summon_bonus =
        if battle.memosprite(unit).is_some() || battle.units[unit].summon_turn.is_some() {
            5_000
        } else {
            0
        };
    let offense_scalar = stats
        .attack
        .saturating_mul(2)
        .max(stats.hp)
        .max(stats.defense.saturating_mul(2));
    (
        crit_value.max(break_value).saturating_add(summon_bonus),
        offense_scalar,
        Reverse(unit),
    )
}

pub(super) fn rollout_with_policy(
    mut battle: Battle<'_>,
    prefix: &[Command],
    policy: RolloutPolicy,
    total_hp: u64,
    result: &mut VictorySearch,
    prune_by_best: bool,
) -> Result<EvalScore, BattleError> {
    let mut suffix = Vec::new();
    let mut budget_exhausted = false;
    for _ in 0..MAX_ROLLOUT_STEPS {
        if battle.outcome != crate::Outcome::Ongoing
            || (prune_by_best
                && result
                    .victory
                    .as_ref()
                    .is_some_and(|best| battle.av_micros >= best.av_micros))
        {
            break;
        }
        if result.evaluated >= result.budget {
            budget_exhausted = true;
            break;
        }
        let actions = battle.legal_actions();
        let Some(command) = actions
            .into_iter()
            .min_by_key(|cmd| policy_action_key(&battle, cmd, policy))
        else {
            break;
        };
        result.evaluated += 1;
        battle.apply(&command)?;
        suffix.push(command);
    }

    if battle.outcome == crate::Outcome::Victory {
        let av = battle.av_micros;
        if result
            .victory
            .as_ref()
            .is_none_or(|best| av < best.av_micros)
        {
            let mut full = Vec::with_capacity(prefix.len() + suffix.len());
            full.extend_from_slice(prefix);
            full.extend(suffix);
            record_victory(result, av, full);
        }
        return Ok(EvalScore::victory(av));
    }

    if budget_exhausted {
        return Ok(EvalScore::aborted_from(&battle));
    }

    Ok(EvalScore::completed_non_victory(&battle, total_hp))
}

pub(super) fn rollout_with_learned(
    mut battle: Battle<'_>,
    prefix: &[Command],
    learned: &super::nrpa::PolicyMap,
    result: &mut VictorySearch,
) -> Result<(), BattleError> {
    let mut suffix = Vec::new();
    for _ in 0..MAX_ROLLOUT_STEPS {
        if battle.outcome != crate::Outcome::Ongoing || result.evaluated >= result.budget {
            break;
        }
        if result
            .victory
            .as_ref()
            .is_some_and(|best| battle.av_micros >= best.av_micros)
        {
            break;
        }
        let Some(command) = super::nrpa::pick_policy_action(&battle, learned) else {
            break;
        };
        result.evaluated += 1;
        battle.apply(&command)?;
        suffix.push(command);
    }
    if battle.outcome == crate::Outcome::Victory {
        let av = battle.av_micros;
        if result
            .victory
            .as_ref()
            .is_none_or(|best| av < best.av_micros)
        {
            let mut full = Vec::with_capacity(prefix.len() + suffix.len());
            full.extend_from_slice(prefix);
            full.extend(suffix);
            record_victory(result, av, full);
        }
    }
    Ok(())
}

pub(super) fn policy_action_key(
    battle: &Battle<'_>,
    command: &Command,
    policy: RolloutPolicy,
) -> (u8, u64) {
    let base_prio = planner_action_priority(battle, command);
    let target_enemy = enemy_index(battle, command);
    let target_ally = command
        .target_id
        .as_deref()
        .and_then(|id| ally_index_by_id(battle, id));

    if team_low_hp(battle)
        && base_prio <= 1
        && let Some(ally) = target_ally
    {
        let max_hp = u64::from(battle.effective_max_hp(ally)).max(1);
        let ratio = u64::from(battle.units[ally].hp).saturating_mul(1_000) / max_hp;
        return (base_prio, ratio);
    }

    match policy {
        RolloutPolicy::GreedyLowHp => {
            let hp = target_enemy.map_or(u64::MAX, |u| u64::from(battle.units[u].hp));
            (base_prio, hp)
        }
        RolloutPolicy::GreedyBoss => {
            let inv_max_hp = target_enemy.map_or(u64::MAX, |u| {
                u64::MAX - u64::from(battle.effective_max_hp(u))
            });
            (base_prio, inv_max_hp)
        }
        RolloutPolicy::HoldUltUnbroken => {
            let prio = if should_hold_ult_unbroken(battle, command, base_prio) {
                10
            } else {
                base_prio
            };
            let target_key = target_enemy.map_or(u64::MAX, |u| {
                let t = battle.units[u].toughness;
                if t > 0 {
                    u64::from(t)
                } else {
                    1_000_000_u64.saturating_sub(u64::from(battle.units[u].hp).min(999_999))
                }
            });
            (prio, target_key)
        }
        RolloutPolicy::BreakFocus => {
            let target_key = target_enemy.map_or(u64::MAX, |u| {
                let t = battle.units[u].toughness;
                if t > 0 {
                    u64::from(t)
                } else {
                    1_000_000_u64.saturating_sub(u64::from(battle.effective_max_hp(u)).min(999_999))
                }
            });
            (base_prio, target_key)
        }
    }
}

/// Delays only pure burst ultimates against unbroken bosses; exempts supports, sustains,
/// weakness-ignoring breakers, strong matching-weakness breakers, and low-multiplier Nihility debuffers.
pub(super) fn should_hold_ult_unbroken(
    battle: &Battle<'_>,
    command: &Command,
    base_prio: u8,
) -> bool {
    if !is_ultimate(command.action) || base_prio != 0 {
        return false;
    }
    let Some(boss) = primary_boss(battle) else {
        return false;
    };
    if battle.units[boss].toughness == 0 {
        return false;
    }
    let Some(actor) = ally_index_by_id(battle, &command.actor_id) else {
        return false;
    };
    let Ok(checked) = battle.check_action(actor, command.action) else {
        return false;
    };
    if !matches!(checked.ability.target, Target::Enemy | Target::AllEnemies) {
        return false;
    }
    let effects = checked.ability.effects;
    if !effects.iter().any(Effect::deals_damage) {
        return false;
    }
    let ignores_weakness = battle
        .mechanics(actor)
        .is_some_and(|rules| rules.ignores_weakness(Some(command.action), DamageKind::Direct))
        || battle.toughness_support(actor).1 > 0;
    if ignores_weakness {
        return false;
    }
    if !battle.units[boss].enemy_state.toughness_locked
        && effects
            .iter()
            .any(|&effect| effect_breaks_boss(battle, boss, effect))
    {
        return false;
    }
    let path = battle.plan.units[actor].combat_type.map(|kind| kind.path);
    if path == Some(CombatPath::Nihility) && effect_multiplier_sum(effects) < 20_000 {
        return false;
    }
    true
}

fn effect_breaks_boss(battle: &Battle<'_>, boss: usize, effect: Effect) -> bool {
    match effect {
        Effect::Hit {
            element, toughness, ..
        }
        | Effect::WideHit {
            element, toughness, ..
        }
        | Effect::MaxHpHit {
            element, toughness, ..
        }
        | Effect::BlastAdjacent {
            element, toughness, ..
        }
        | Effect::MaxHpBlastAdjacent {
            element, toughness, ..
        } => toughness >= 20 && battle.has_weakness(boss, element),
        Effect::RandomHits {
            element,
            toughness,
            count,
            ..
        } => toughness.saturating_mul(u16::from(count)) >= 20 && battle.has_weakness(boss, element),
        Effect::RepeatingSingleHits {
            element,
            toughness,
            initial_hits,
            ..
        } => {
            toughness.saturating_mul(u16::from(initial_hits)) >= 20
                && battle.has_weakness(boss, element)
        }
        _ => false,
    }
}

fn effect_multiplier_sum(effects: &[Effect]) -> u32 {
    effects.iter().fold(0_u32, |acc, &effect| {
        let add = match effect {
            Effect::Hit { multiplier_bp, .. }
            | Effect::MaxHpHit { multiplier_bp, .. }
            | Effect::BlastAdjacent { multiplier_bp, .. }
            | Effect::MaxHpBlastAdjacent { multiplier_bp, .. } => u32::from(multiplier_bp),
            Effect::WideHit { multiplier_bp, .. } => multiplier_bp,
            Effect::RandomHits {
                multiplier_bp,
                count,
                ..
            } => u32::from(multiplier_bp).saturating_mul(u32::from(count)),
            Effect::RepeatingSingleHits {
                multiplier_bp,
                initial_hits,
                ..
            } => u32::from(multiplier_bp).saturating_mul(u32::from(initial_hits)),
            _ => 0,
        };
        acc.saturating_add(add)
    })
}

/// Keeps all ally/untargeted actions and prunes redundant enemy targets per `(actor, action)`
/// using coarse signatures and unordered neighbor symmetry for Blast attacks.
pub(super) fn pruned_actions(battle: &Battle<'_>) -> (Vec<Command>, bool) {
    let raw_actions = battle.legal_actions();
    let filtered: Vec<Command> = raw_actions
        .iter()
        .filter(|cmd| {
            !(cmd.action == Action::Skill
                && ally_index_by_id(battle, &cmd.actor_id).is_some_and(|actor| {
                    battle
                        .mechanics(actor)
                        .is_some_and(|rules| rules.planner_skill_is_redundant(battle, actor))
                }))
        })
        .cloned()
        .collect();
    let (actions, pruned_redundant) = if !filtered.is_empty() && filtered.len() < raw_actions.len()
    {
        (filtered, true)
    } else {
        (raw_actions, false)
    };
    let living: Vec<usize> = battle
        .enemies()
        .filter(|&unit| battle.units[unit].hp > 0 && battle.is_targetable(unit))
        .collect();
    let (mut kept, enemy_pruned) = if living.len() <= 3 {
        (actions, false)
    } else {
        prune_enemy_actions(battle, actions, &living)
    };
    let did_prune = pruned_redundant || enemy_pruned;
    kept.sort_by_key(|command| {
        let prio = planner_action_priority(battle, command);
        let tie = target_sort_key(battle, command);
        (prio, Reverse(is_ultimate(command.action)), tie)
    });
    (kept, did_prune)
}

fn prune_enemy_actions(
    battle: &Battle<'_>,
    actions: Vec<Command>,
    living: &[usize],
) -> (Vec<Command>, bool) {
    let original_len = actions.len();
    let mut kept = Vec::with_capacity(original_len);
    let mut enemy_groups: Vec<(&str, Action, Vec<usize>)> = Vec::new();
    let mut grouped_commands: Vec<Vec<Command>> = Vec::new();

    for cmd in actions {
        let Some(target_idx) = enemy_index(battle, &cmd) else {
            kept.push(cmd);
            continue;
        };
        if let Some(pos) = enemy_groups
            .iter()
            .position(|(actor_id, action, _)| *actor_id == cmd.actor_id && *action == cmd.action)
        {
            enemy_groups[pos].2.push(target_idx);
            grouped_commands[pos].push(cmd);
        } else {
            let actor_id_str = battle.plan.units
                [ally_index_by_id(battle, &cmd.actor_id).unwrap_or(0)]
            .id
            .as_str();
            enemy_groups.push((actor_id_str, cmd.action, vec![target_idx]));
            grouped_commands.push(vec![cmd]);
        }
    }

    for ((actor_id, action, targets), cmds) in enemy_groups.into_iter().zip(grouped_commands) {
        let chosen = select_group_targets(battle, actor_id, action, living, &targets);
        for cmd in cmds {
            if let Some(idx) = enemy_index(battle, &cmd)
                && chosen.contains(&idx)
            {
                kept.push(cmd);
            }
        }
    }

    let did_prune = kept.len() < original_len;
    (kept, did_prune)
}

fn select_group_targets(
    battle: &Battle<'_>,
    actor_id: &str,
    action: Action,
    living: &[usize],
    targets: &[usize],
) -> Vec<usize> {
    let Some(actor) = ally_index_by_id(battle, actor_id) else {
        return targets.to_vec();
    };
    let checked = battle.check_action(actor, action).ok();
    let is_blast = checked.as_ref().is_some_and(|checked| {
        checked.ability.effects.iter().any(|effect| {
            matches!(
                effect,
                Effect::BlastAdjacent { .. }
                    | Effect::MaxHpBlastAdjacent { .. }
                    | Effect::DirectedAttack { adjacent: true }
                    | Effect::DirectedRadiusAttack { .. }
            )
        })
    });
    let attack_element = checked
        .as_ref()
        .and_then(|c| c.ability.effects.iter().find_map(effect_element))
        .or_else(|| battle.plan.units[actor].combat_type.map(|k| k.element));
    let ignores_weak = battle
        .mechanics(actor)
        .is_some_and(|rules| rules.ignores_weakness(Some(action), DamageKind::Direct))
        || battle.toughness_support(actor).1 > 0;

    let sig_of = |unit: usize| enemy_signature(battle, unit, attack_element, ignores_weak);
    let mut keep = Vec::new();
    let mut push_unique = |unit: usize| {
        if targets.contains(&unit) && !keep.contains(&unit) {
            keep.push(unit);
        }
    };

    if let Some(&boss) = living.iter().max_by_key(|&&u| battle.effective_max_hp(u)) {
        push_unique(boss);
    }
    if let Some(&lowest_hp) = living.iter().min_by_key(|&&u| battle.units[u].hp) {
        push_unique(lowest_hp);
    }
    if let Some(&lowest_t) = living
        .iter()
        .filter(|&&u| battle.units[u].toughness > 0)
        .min_by_key(|&&u| battle.units[u].toughness)
    {
        push_unique(lowest_t);
    }
    if let Some(&broken_boss) = living
        .iter()
        .filter(|&&u| battle.units[u].toughness == 0)
        .max_by_key(|&&u| battle.units[u].hp)
    {
        push_unique(broken_boss);
    }
    if let Some(&weak_low_t) = living
        .iter()
        .filter(|&&u| battle.units[u].toughness > 0 && sig_of(u).weak_match)
        .min_by_key(|&&u| battle.units[u].toughness)
    {
        push_unique(weak_low_t);
    }
    if let Some(&marked) = living
        .iter()
        .filter(|&&u| sig_of(u).mark_tier > 0)
        .max_by_key(|&&u| sig_of(u).mark_tier)
    {
        push_unique(marked);
    }

    if is_blast {
        let mut seen_triples: Vec<(
            EnemySignature,
            Option<EnemySignature>,
            Option<EnemySignature>,
        )> = Vec::new();
        for &unit in &keep {
            seen_triples.push(blast_triple(living, unit, &sig_of));
        }
        for &unit in targets {
            let triple = blast_triple(living, unit, &sig_of);
            if !seen_triples.contains(&triple) {
                seen_triples.push(triple);
                keep.push(unit);
            }
        }
    } else {
        let mut seen_sigs: Vec<EnemySignature> = keep.iter().map(|&u| sig_of(u)).collect();
        for &unit in targets {
            let sig = sig_of(unit);
            if !seen_sigs.contains(&sig) {
                seen_sigs.push(sig);
                keep.push(unit);
            }
        }
    }

    keep
}

fn blast_triple(
    living: &[usize],
    center: usize,
    sig_of: &impl Fn(usize) -> EnemySignature,
) -> (
    EnemySignature,
    Option<EnemySignature>,
    Option<EnemySignature>,
) {
    let pos = living.iter().position(|&u| u == center);
    let left = pos
        .and_then(|i| i.checked_sub(1))
        .map(|i| sig_of(living[i]));
    let right = pos.and_then(|i| living.get(i + 1)).map(|&u| sig_of(u));
    let (lo, hi) = if left <= right {
        (left, right)
    } else {
        (right, left)
    };
    (sig_of(center), lo, hi)
}

fn enemy_signature(
    battle: &Battle<'_>,
    unit: usize,
    attack_element: Option<Element>,
    ignores_weak: bool,
) -> EnemySignature {
    let state = &battle.units[unit];
    let max_hp = u64::from(battle.effective_max_hp(unit)).max(1);
    let weak_match =
        ignores_weak || attack_element.is_some_and(|element| battle.has_weakness(unit, element));
    let debuff_dr_flags = u8::from(has_major_vulnerability_debuff(battle, unit))
        | (u8::from(enemy_active_dr_bp(battle, unit) >= 2_500) << 1)
        | (u8::from(
            state.enemy_state.barrier_active
                || state.enemy_state.guarded_by.is_some()
                || state.enemy_state.toughness_locked,
        ) << 2);
    let mark_tier = (state.the_herta_interpretation / 10).min(5)
        + u8::from(state.crimson_knots > 0) * 8
        + u8::from(state.black_swan.arcana.is_some()) * 16
        + u8::from(state.enemy_state.performance_points > 0) * 32;
    EnemySignature {
        tier: (battle.plan.units[unit].kit.max_toughness() / 30).min(255) as u8,
        hp_quartile: ((u64::from(state.hp) * 4) / max_hp).min(4) as u8,
        tough_bucket: if state.toughness == 0 {
            0
        } else if state.toughness <= 30 {
            1
        } else {
            2
        },
        weak_match,
        debuff_dr_flags,
        mark_tier,
    }
}

fn effect_element(effect: &Effect) -> Option<Element> {
    match *effect {
        Effect::Hit { element, .. }
        | Effect::WideHit { element, .. }
        | Effect::MaxHpHit { element, .. }
        | Effect::BlastAdjacent { element, .. }
        | Effect::MaxHpBlastAdjacent { element, .. }
        | Effect::RandomHits { element, .. }
        | Effect::RepeatingSingleHits { element, .. } => Some(element),
        _ => None,
    }
}

fn target_sort_key(battle: &Battle<'_>, command: &Command) -> u32 {
    if let Some(enemy) = enemy_index(battle, command) {
        return battle.units[enemy].hp;
    }
    if let Some(id) = command.target_id.as_deref()
        && let Some(ally) = ally_index_by_id(battle, id)
    {
        let max_hp = u64::from(battle.effective_max_hp(ally)).max(1);
        return (u64::from(battle.units[ally].hp).saturating_mul(1_000) / max_hp) as u32;
    }
    u32::MAX
}

pub(super) fn enemy_index(battle: &Battle<'_>, command: &Command) -> Option<usize> {
    let id = command.target_id.as_deref()?;
    battle
        .enemies()
        .find(|&unit| battle.plan.units[unit].id == id)
}

pub(super) fn ally_index_by_id(battle: &Battle<'_>, id: &str) -> Option<usize> {
    battle
        .allies()
        .find(|&unit| battle.plan.units[unit].id == id)
}

trait KitAbilityInfo {
    fn ability_info(&self, action: Action) -> Option<(Target, bool)>;
}

impl KitAbilityInfo for crate::battle::Kit {
    fn ability_info(&self, action: Action) -> Option<(Target, bool)> {
        match self {
            crate::battle::Kit::Ally(kit) => kit
                .ability(action)
                .map(|a| (a.target, a.effects.iter().any(Effect::deals_damage))),
            crate::battle::Kit::Official(kit) => kit
                .ability(action)
                .map(|(a, _)| (a.target, a.effects.iter().any(Effect::deals_damage))),
            _ => None,
        }
    }
}
