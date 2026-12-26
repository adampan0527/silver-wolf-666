//! Large Neighborhood Search refinement with semantic suffix repair and deferred ultimate shifting.

use super::{
    MAX_ROLLOUT_STEPS,
    eval::{EvalScore, primary_boss_unbroken},
    is_ultimate,
    nrpa::{PolicyMap, pick_policy_action},
    policy::{
        RolloutPolicy, planner_action_priority, policy_action_key, pruned_actions,
        rollout_with_learned, rollout_with_policy,
    },
    record_victory, same_choice,
};
use crate::{Action, Battle, BattleError, Command, Outcome, VictorySearch};

const MAX_REPAIR_MISMATCHES: usize = 3;
const EVENT_LOOKAHEAD_STEPS: usize = 8;

#[derive(Clone, Copy)]
pub(super) enum UltTrigger {
    AfterSteps(usize),
    FirstEventWindow { max_lookahead: usize },
}

#[derive(Clone)]
pub(super) struct DeferredUlt {
    pub(super) actor_id: String,
    pub(super) action: Action,
    pub(super) orig_target_id: Option<String>,
    pub(super) trigger: UltTrigger,
    pub(super) start_wave: usize,
    pub(super) start_boss_broken: bool,
}

pub(super) struct RepairCtx<'a> {
    pub(super) learned: &'a PolicyMap,
    pub(super) fallback_policy: RolloutPolicy,
    pub(super) total_hp: u64,
}

pub(super) fn run_lns_refinement(
    start: &Battle<'_>,
    policy: RolloutPolicy,
    learned: &PolicyMap,
    total_hp: u64,
    result: &mut VictorySearch,
) -> Result<(), BattleError> {
    let ctx = RepairCtx {
        learned,
        fallback_policy: policy,
        total_hp,
    };
    let mut resume_cursor = 0_usize;

    while result.evaluated < result.budget {
        let Some(base_commands) = result.victory.as_ref().map(|v| v.commands.clone()) else {
            break;
        };
        if let Some(improved_at) =
            lns_one_step_pass(start, &base_commands, resume_cursor, &ctx, result)?
        {
            resume_cursor = improved_at.saturating_sub(2);
            continue;
        }
        if result.evaluated >= result.budget {
            break;
        }
        if let Some(improved_at) =
            super::burst::run_single_burst_pass(start, &base_commands, &ctx, result)?
        {
            resume_cursor = improved_at.saturating_sub(2);
            continue;
        }
        if result.evaluated >= result.budget {
            break;
        }
        if let Some(improved_at) = lns_ult_shift_pass(start, &base_commands, &ctx, result)? {
            resume_cursor = improved_at.saturating_sub(2);
            continue;
        }
        if result.evaluated >= result.budget {
            break;
        }
        if let Some(improved_at) = lns_two_step_pass(start, &base_commands, &ctx, result)? {
            resume_cursor = improved_at.saturating_sub(2);
            continue;
        }
        break;
    }
    Ok(())
}

fn lns_one_step_pass(
    start: &Battle<'_>,
    base_commands: &[Command],
    resume_cursor: usize,
    ctx: &RepairCtx<'_>,
    result: &mut VictorySearch,
) -> Result<Option<usize>, BattleError> {
    let len = base_commands.len();
    if len == 0 {
        return Ok(None);
    }
    let start_best_av = result.victory.as_ref().map_or(u64::MAX, |v| v.av_micros);
    let cursor = resume_cursor.min(len - 1);
    let mut states = snapshot_states(start, base_commands, result)?;
    if states.is_empty() {
        return Ok(None);
    }
    let valid_len = states.len();

    for offset in 0..valid_len {
        let step_idx = (cursor + offset) % valid_len;
        if result.evaluated >= result.budget {
            break;
        }
        let (battle, base_cmd) = (&states[step_idx], &base_commands[step_idx]);
        let prefix = &base_commands[..step_idx];
        let suffix = &base_commands[step_idx + 1..];
        let (actions, _) = pruned_actions(battle);
        for alt in actions {
            if same_choice(&alt, base_cmd) || result.evaluated >= result.budget {
                continue;
            }
            let mut next = battle.clone();
            result.evaluated += 1;
            next.apply(&alt)?;
            let mut branch_prefix = Vec::with_capacity(prefix.len() + 1);
            branch_prefix.extend_from_slice(prefix);
            branch_prefix.push(alt.clone());
            if next.outcome == Outcome::Victory {
                record_victory(result, next.av_micros, branch_prefix);
            } else if within_av_bound(&next, result) {
                replay_suffix_with_repair(next.clone(), &branch_prefix, suffix, ctx, None, result)?;
                if within_av_bound(&next, result) && result.evaluated < result.budget {
                    run_secondary_rollout(next.clone(), &branch_prefix, ctx, result)?;
                }
                if (is_ultimate(alt.action) || is_ultimate(base_cmd.action))
                    && within_av_bound(&next, result)
                    && result.evaluated < result.budget
                {
                    let comp = complementary_policy(ctx.fallback_policy);
                    rollout_with_policy(next, &branch_prefix, comp, ctx.total_hp, result, true)?;
                }
            }
            if improved_over(result, start_best_av) {
                return Ok(Some(step_idx));
            }
        }
    }
    states.clear();
    Ok(None)
}

fn lns_ult_shift_pass(
    start: &Battle<'_>,
    base_commands: &[Command],
    ctx: &RepairCtx<'_>,
    result: &mut VictorySearch,
) -> Result<Option<usize>, BattleError> {
    let start_best_av = result.victory.as_ref().map_or(u64::MAX, |v| v.av_micros);
    let mut battle = start.clone();
    let mut prefix = Vec::with_capacity(base_commands.len());

    for (step_idx, base_cmd) in base_commands.iter().enumerate() {
        if battle.outcome != Outcome::Ongoing || result.evaluated >= result.budget {
            break;
        }
        if is_ultimate(base_cmd.action) {
            let (actions, _) = pruned_actions(&battle);
            let mut non_ults: Vec<Command> = actions
                .into_iter()
                .filter(|cmd| !is_ultimate(cmd.action))
                .collect();
            non_ults.sort_by_key(|cmd| planner_action_priority(&battle, cmd));
            non_ults.truncate(2);

            let suffix = &base_commands[step_idx + 1..];
            for alt in non_ults {
                if result.evaluated >= result.budget {
                    break;
                }
                let mut next = battle.clone();
                result.evaluated += 1;
                next.apply(&alt)?;
                if next.outcome == Outcome::Victory {
                    prefix.push(alt);
                    record_victory(result, next.av_micros, prefix.clone());
                    prefix.pop();
                    if improved_over(result, start_best_av) {
                        return Ok(Some(step_idx));
                    }
                    continue;
                }
                if !within_av_bound(&next, result) {
                    continue;
                }
                let start_wave = next.wave_index;
                let start_boss_broken = !primary_boss_unbroken(&next);
                prefix.push(alt);
                for trigger in [
                    UltTrigger::AfterSteps(1),
                    UltTrigger::AfterSteps(2),
                    UltTrigger::FirstEventWindow {
                        max_lookahead: EVENT_LOOKAHEAD_STEPS,
                    },
                ] {
                    if result.evaluated >= result.budget {
                        break;
                    }
                    let deferred = DeferredUlt {
                        actor_id: base_cmd.actor_id.clone(),
                        action: base_cmd.action,
                        orig_target_id: base_cmd.target_id.clone(),
                        trigger,
                        start_wave,
                        start_boss_broken,
                    };
                    replay_suffix_with_repair(
                        next.clone(),
                        &prefix,
                        suffix,
                        ctx,
                        Some(deferred),
                        result,
                    )?;
                    if improved_over(result, start_best_av) {
                        return Ok(Some(step_idx));
                    }
                }
                prefix.pop();
            }
        }
        if result.evaluated >= result.budget {
            break;
        }
        result.evaluated += 1;
        battle.apply(base_cmd)?;
        prefix.push(base_cmd.clone());
    }
    Ok(None)
}

fn lns_two_step_pass(
    start: &Battle<'_>,
    base_commands: &[Command],
    ctx: &RepairCtx<'_>,
    result: &mut VictorySearch,
) -> Result<Option<usize>, BattleError> {
    let start_best_av = result.victory.as_ref().map_or(u64::MAX, |v| v.av_micros);
    let mut battle = start.clone();
    let mut prefix = Vec::with_capacity(base_commands.len());

    for (step_idx, base_cmd) in base_commands.iter().enumerate() {
        if battle.outcome != Outcome::Ongoing || result.evaluated >= result.budget {
            break;
        }
        let suffix = &base_commands[step_idx + 1..];
        let (first_actions, _) = pruned_actions(&battle);
        for a1 in first_actions {
            if same_choice(&a1, base_cmd) || result.evaluated >= result.budget {
                continue;
            }
            let mut b1 = battle.clone();
            result.evaluated += 1;
            b1.apply(&a1)?;
            if !within_av_bound(&b1, result) {
                continue;
            }
            prefix.push(a1);
            let (second_actions, _) = pruned_actions(&b1);
            for a2 in second_actions {
                if result.evaluated >= result.budget {
                    break;
                }
                let mut b2 = b1.clone();
                result.evaluated += 1;
                b2.apply(&a2)?;
                prefix.push(a2);
                if b2.outcome == Outcome::Victory {
                    record_victory(result, b2.av_micros, prefix.clone());
                } else if within_av_bound(&b2, result) {
                    let rem_suffix = if suffix.is_empty() { &[] } else { &suffix[1..] };
                    replay_suffix_with_repair(b2.clone(), &prefix, rem_suffix, ctx, None, result)?;
                    if within_av_bound(&b2, result) && result.evaluated < result.budget {
                        run_secondary_rollout(b2, &prefix, ctx, result)?;
                    }
                }
                prefix.pop();
                if improved_over(result, start_best_av) {
                    return Ok(Some(step_idx));
                }
            }
            prefix.pop();
        }
        if result.evaluated >= result.budget {
            break;
        }
        result.evaluated += 1;
        battle.apply(base_cmd)?;
        prefix.push(base_cmd.clone());
    }
    Ok(None)
}

/// Replays `base_suffix` semantically by `(actor_id, action, target_id)` with optional deferred
/// ultimate injection, 1-2 step lookahead realignment, and policy fallback after repeated mismatches.
pub(super) fn replay_suffix_with_repair(
    mut battle: Battle<'_>,
    prefix: &[Command],
    base_suffix: &[Command],
    ctx: &RepairCtx<'_>,
    mut deferred: Option<DeferredUlt>,
    result: &mut VictorySearch,
) -> Result<(), BattleError> {
    let mut suffix = Vec::with_capacity(base_suffix.len() + 8);
    let mut cursor = 0_usize;
    let mut mismatches = 0_usize;
    let mut keeps_turn_repairs = 0_usize;
    let mut steps_elapsed = 0_usize;

    for _ in 0..MAX_ROLLOUT_STEPS {
        if battle.outcome != Outcome::Ongoing || result.evaluated >= result.budget {
            break;
        }
        if result
            .victory
            .as_ref()
            .is_some_and(|best| battle.av_micros >= best.av_micros)
        {
            break;
        }
        let legal = battle.legal_actions();
        if legal.is_empty() {
            break;
        }

        if let Some(cmd) = try_inject_deferred(&battle, &legal, &mut deferred, steps_elapsed) {
            // Skip duplicate event-window rollouts already covered by fixed delays 1 and 2.
            if matches!(cmd, InjectResult::SkipDuplicate) {
                return Ok(());
            }
            if let InjectResult::Command(chosen) = cmd {
                result.evaluated += 1;
                battle.apply(&chosen)?;
                suffix.push(chosen);
                steps_elapsed += 1;
                continue;
            }
        }

        let chosen = if mismatches < MAX_REPAIR_MISMATCHES && cursor < base_suffix.len() {
            if let Some((cmd, next_cursor)) = find_realigned(&battle, &legal, base_suffix, cursor) {
                cursor = next_cursor;
                keeps_turn_repairs = 0;
                Some(cmd)
            } else {
                let picked = pick_repair_action(&battle, ctx);
                if picked
                    .as_ref()
                    .is_some_and(|cmd| is_keeps_turn_command(&battle, cmd))
                    && keeps_turn_repairs < 20
                {
                    keeps_turn_repairs += 1;
                } else {
                    mismatches += 1;
                    cursor += 1;
                }
                picked
            }
        } else {
            pick_repair_action(&battle, ctx)
        };

        let Some(command) = chosen else {
            break;
        };
        result.evaluated += 1;
        battle.apply(&command)?;
        suffix.push(command);
        steps_elapsed += 1;
    }

    if battle.outcome == Outcome::Victory {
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

pub(super) enum InjectResult {
    Command(Command),
    SkipDuplicate,
}

pub(super) fn try_inject_deferred(
    battle: &Battle<'_>,
    legal: &[Command],
    deferred: &mut Option<DeferredUlt>,
    steps_elapsed: usize,
) -> Option<InjectResult> {
    let spec = deferred.as_ref()?;
    let ready = match spec.trigger {
        UltTrigger::AfterSteps(delay) => {
            if steps_elapsed + 1 < delay {
                return None;
            }
            true
        }
        UltTrigger::FirstEventWindow { max_lookahead } => {
            if steps_elapsed >= max_lookahead {
                *deferred = None;
                return None;
            }
            let wave_changed = battle.wave_index > spec.start_wave;
            let broke_boss = !spec.start_boss_broken && !primary_boss_unbroken(battle);
            wave_changed || broke_boss
        }
    };
    if !ready {
        return None;
    }
    let is_event = matches!(spec.trigger, UltTrigger::FirstEventWindow { .. });
    if is_event && (steps_elapsed == 0 || steps_elapsed == 1) {
        return Some(InjectResult::SkipDuplicate);
    }
    let cmd = find_deferred_command(battle, legal, spec)?;
    *deferred = None;
    Some(InjectResult::Command(cmd))
}

fn find_deferred_command(
    battle: &Battle<'_>,
    legal: &[Command],
    spec: &DeferredUlt,
) -> Option<Command> {
    if let Some(exact) = legal.iter().find(|cmd| {
        cmd.actor_id == spec.actor_id
            && cmd.action == spec.action
            && cmd.target_id == spec.orig_target_id
    }) {
        return Some(exact.clone());
    }
    legal
        .iter()
        .filter(|cmd| cmd.actor_id == spec.actor_id && cmd.action == spec.action)
        .min_by_key(|cmd| planner_action_priority(battle, cmd))
        .cloned()
}

pub(super) fn is_keeps_turn_command(battle: &Battle<'_>, cmd: &Command) -> bool {
    battle
        .allies()
        .find(|&unit| battle.plan.units[unit].id == cmd.actor_id)
        .and_then(|actor| battle.mechanics(actor))
        .is_some_and(|rules| rules.keeps_turn(cmd.action))
}

pub(super) fn find_realigned(
    battle: &Battle<'_>,
    legal: &[Command],
    base_suffix: &[Command],
    cursor: usize,
) -> Option<(Command, usize)> {
    let mut start_cursor = cursor;
    if let Some(ord) = battle.ordinary_actor
        && battle
            .mechanics(ord)
            .is_some_and(|rules| rules.keeps_turn(Action::Skill))
        && let Some(first) = base_suffix.get(start_cursor)
        && first.action == Action::Skill
        && first.actor_id == battle.plan.units[ord].id
        && !legal.iter().any(|cmd| same_choice(cmd, first))
    {
        let actor_id = first.actor_id.as_str();
        while base_suffix
            .get(start_cursor)
            .is_some_and(|cmd| cmd.actor_id == actor_id && cmd.action == Action::Skill)
        {
            start_cursor += 1;
        }
    }
    for lookahead in 0..=2 {
        let Some(candidate) = base_suffix.get(start_cursor + lookahead) else {
            break;
        };
        if let Some(matched) = legal.iter().find(|cmd| same_choice(cmd, candidate)) {
            return Some((matched.clone(), start_cursor + lookahead + 1));
        }
    }
    None
}

fn pick_repair_action(battle: &Battle<'_>, ctx: &RepairCtx<'_>) -> Option<Command> {
    if !ctx.learned.is_empty()
        && let Some(cmd) = pick_policy_action(battle, ctx.learned)
    {
        return Some(cmd);
    }
    battle
        .legal_actions()
        .into_iter()
        .min_by_key(|cmd| policy_action_key(battle, cmd, ctx.fallback_policy))
}

fn run_secondary_rollout(
    battle: Battle<'_>,
    prefix: &[Command],
    ctx: &RepairCtx<'_>,
    result: &mut VictorySearch,
) -> Result<(), BattleError> {
    if !ctx.learned.is_empty() {
        rollout_with_learned(battle, prefix, ctx.learned, result)?;
    } else {
        rollout_with_policy(
            battle,
            prefix,
            ctx.fallback_policy,
            ctx.total_hp,
            result,
            true,
        )?;
    }
    Ok(())
}

pub(super) fn snapshot_states<'a>(
    start: &Battle<'a>,
    commands: &[Command],
    result: &mut VictorySearch,
) -> Result<Vec<Battle<'a>>, BattleError> {
    let mut states = Vec::with_capacity(commands.len());
    let mut battle = start.clone();
    for cmd in commands {
        if battle.outcome != Outcome::Ongoing || result.evaluated >= result.budget {
            break;
        }
        states.push(battle.clone());
        result.evaluated += 1;
        battle.apply(cmd)?;
    }
    Ok(states)
}

pub(super) fn complementary_policy(policy: RolloutPolicy) -> RolloutPolicy {
    match policy {
        RolloutPolicy::HoldUltUnbroken => RolloutPolicy::BreakFocus,
        _ => RolloutPolicy::HoldUltUnbroken,
    }
}

pub(super) fn within_av_bound(battle: &Battle<'_>, result: &VictorySearch) -> bool {
    battle.outcome == Outcome::Ongoing
        && result
            .victory
            .as_ref()
            .is_none_or(|best| battle.av_micros < best.av_micros)
}

pub(super) fn improved_over(result: &VictorySearch, previous_av: u64) -> bool {
    result
        .victory
        .as_ref()
        .is_some_and(|best| best.av_micros < previous_av)
}

/// Semantically replays `template` on `start` with optional deferred ultimate shifting and
/// repairs any mismatched step via `ctx`, respecting `av_bound` and `budget_rem`.
pub(super) fn evaluate_template_on_battle(
    mut battle: Battle<'_>,
    template: &[Command],
    ctx: &RepairCtx<'_>,
    mut deferred: Option<DeferredUlt>,
    av_bound: u64,
    budget_rem: &mut u32,
) -> Result<(EvalScore, Vec<Command>), BattleError> {
    let mut commands = Vec::with_capacity(template.len() + 8);
    let mut cursor = 0_usize;
    let mut mismatches = 0_usize;
    let mut keeps_turn_repairs = 0_usize;
    let mut steps_elapsed = 0_usize;
    let mut budget_exhausted = false;

    for _ in 0..MAX_ROLLOUT_STEPS {
        if battle.outcome != Outcome::Ongoing || battle.av_micros >= av_bound {
            break;
        }
        if *budget_rem == 0 {
            budget_exhausted = true;
            break;
        }
        let legal = battle.legal_actions();
        if legal.is_empty() {
            break;
        }
        if let Some(cmd) = try_inject_deferred(&battle, &legal, &mut deferred, steps_elapsed) {
            if matches!(cmd, InjectResult::SkipDuplicate) {
                return Ok((EvalScore::aborted_from(&battle), commands));
            }
            if let InjectResult::Command(chosen) = cmd {
                *budget_rem -= 1;
                battle.apply(&chosen)?;
                commands.push(chosen);
                steps_elapsed += 1;
                continue;
            }
        }
        let chosen = if mismatches < MAX_REPAIR_MISMATCHES && cursor < template.len() {
            if let Some((cmd, next_cursor)) = find_realigned(&battle, &legal, template, cursor) {
                cursor = next_cursor;
                keeps_turn_repairs = 0;
                Some(cmd)
            } else {
                let picked = pick_repair_action(&battle, ctx);
                if picked
                    .as_ref()
                    .is_some_and(|cmd| is_keeps_turn_command(&battle, cmd))
                    && keeps_turn_repairs < 20
                {
                    keeps_turn_repairs += 1;
                } else {
                    mismatches += 1;
                    cursor += 1;
                }
                picked
            }
        } else {
            pick_repair_action(&battle, ctx)
        };
        let Some(command) = chosen else {
            break;
        };
        *budget_rem -= 1;
        battle.apply(&command)?;
        commands.push(command);
        steps_elapsed += 1;
    }

    let score = if battle.outcome == Outcome::Victory {
        EvalScore::victory(battle.av_micros)
    } else if budget_exhausted {
        EvalScore::aborted_from(&battle)
    } else {
        EvalScore::completed_non_victory(&battle, ctx.total_hp)
    };
    Ok((score, commands))
}

/// Evaluates `ctx.learned` closed-loop on `start`, respecting `av_bound` and `budget_rem`.
pub(super) fn evaluate_policy_on_battle(
    mut battle: Battle<'_>,
    ctx: &RepairCtx<'_>,
    av_bound: u64,
    budget_rem: &mut u32,
) -> Result<(EvalScore, Vec<Command>), BattleError> {
    let mut commands = Vec::with_capacity(64);
    let mut budget_exhausted = false;
    for _ in 0..MAX_ROLLOUT_STEPS {
        if battle.outcome != Outcome::Ongoing || battle.av_micros >= av_bound {
            break;
        }
        if *budget_rem == 0 {
            budget_exhausted = true;
            break;
        }
        let Some(command) = pick_repair_action(&battle, ctx) else {
            break;
        };
        *budget_rem -= 1;
        battle.apply(&command)?;
        commands.push(command);
    }
    let score = if battle.outcome == Outcome::Victory {
        EvalScore::victory(battle.av_micros)
    } else if budget_exhausted {
        EvalScore::aborted_from(&battle)
    } else {
        EvalScore::completed_non_victory(&battle, ctx.total_hp)
    };
    Ok((score, commands))
}

#[cfg(test)]
pub(super) fn test_replay_suffix(
    battle: Battle<'_>,
    prefix: &[Command],
    base_suffix: &[Command],
    result: &mut VictorySearch,
) -> Result<(), BattleError> {
    let empty = PolicyMap::new();
    let ctx = RepairCtx {
        learned: &empty,
        fallback_policy: RolloutPolicy::GreedyLowHp,
        total_hp: 1_000,
    };
    replay_suffix_with_repair(battle, prefix, base_suffix, &ctx, None, result)
}

#[cfg(test)]
pub(super) fn test_find_deferred_command(
    battle: &Battle<'_>,
    legal: &[Command],
    actor_id: &str,
    action: Action,
    orig_target_id: Option<&str>,
) -> Option<Command> {
    let spec = DeferredUlt {
        actor_id: actor_id.to_owned(),
        action,
        orig_target_id: orig_target_id.map(str::to_owned),
        trigger: UltTrigger::AfterSteps(1),
        start_wave: battle.wave_index,
        start_boss_broken: false,
    };
    find_deferred_command(battle, legal, &spec)
}
